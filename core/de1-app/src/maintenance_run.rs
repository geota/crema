//! Maintenance-cycle orchestration: the cold-maintenance workaround for old
//! DE1 firmware and the progress the shells show for a running cycle.
//!
//! The pure rules live in [`de1_domain::cold_maintenance`]; this module is
//! the sans-IO state machine that applies them to the notification stream.
//!
//! **Cold workaround** (Decenza `b1ceab8c` `requestMaintenanceState`, de1app
//! `de1_send_pre_maintenance_profile`, decaid
//! `_prepareColdMaintenanceWorkaround`). On firmware below build 1356 — or an
//! unread build, which counts as old — a Descale / Clean / AirPurge request
//! on a GHC machine (an unread GHC register counts as fitted, Decenza
//! `d5f405fb`) that is still heating is silently dropped. So instead of
//! the state write, [`CremaCore::request_machine_state`] uploads the one-frame
//! 1 °C profile, zeroes the tank threshold, and HOLDS the request
//! ([`MaintenancePhase::WaitingForPreheat`]). It is released
//! ([`MaintenancePhase::Requested`]) once the cold profile's upload has
//! completed AND a state notification shows the machine no longer heating,
//! whichever comes last. The upload can wait for the machine model or fail;
//! if it fails, is cancelled, or another upload replaces the cold profile,
//! the request is never sent and the run ends [`MaintenancePhase::Failed`]
//! (de1app and Decenza send the request after their profile write; running
//! the cycle on the brew profile is what the workaround exists to prevent).
//! On firmware ≥ 1356 the request stays the plain single write it always was.
//!
//! **Progress.** Whoever started it (the app or the GHC), a cycle is followed
//! from the machine entering the state ([`MaintenancePhase::Running`]) to
//! leaving it ([`MaintenancePhase::Finished`]); a descale reports its step,
//! fraction and seconds left from the fixed 720 s schedule
//! ([`de1_domain::DescaleTracker`]), recomputed on every notification and
//! tick, emitted only when a whole second (or step / cycle / phase) moves. A
//! descale that leaves well short of the schedule was stopped at the machine
//! and ends [`MaintenancePhase::Cancelled`] (Decenza `755c72da`).
//!
//! **Cancel / disconnect.** [`CremaCore::cancel_maintenance`] drops a held
//! request, or asks a running cycle to stop (Idle). A DE1 link drop or reset
//! drops a held request (`Cancelled`) and stops following a running cycle,
//! which goes on without Crema ([`MaintenancePhase::Ended`]). A cycle already
//! under way when the link comes up is followed from there.

use std::time::Duration;

use de1_domain::{
    DescaleEnding, MaintenanceFailure, MaintenancePhase, cold_maintenance_profile,
    is_machine_heating, is_maintenance_state, needs_cold_workaround,
};
use de1_protocol::{MachineState, MmrRegister, StateInfo};

use crate::machine_requests::{Guard, Initiator};
use crate::{CoreOutput, CremaCore, Event, mmr_write_command};

/// How long a released (cold-workaround) request may wait for the machine to
/// enter the state before the core gives up on it and reports `Cancelled`,
/// so the shell's progress row cannot hang on a request the firmware refused.
pub(crate) const MAINTENANCE_ENTRY_TIMEOUT: Duration = Duration::from_secs(15);

/// The cycle the core is following.
#[derive(Debug, Clone)]
pub(crate) struct MaintenanceRun {
    /// The maintenance state.
    state: MachineState,
    /// Where it stands.
    phase: MaintenancePhase,
    /// The 1 °C profile was loaded for it.
    cold: bool,
    /// The 1 °C profile's upload completed (a held request waits for it).
    cold_loaded: bool,
    /// The user cancelled while it was running — its exit reports
    /// `Cancelled`, not `Finished`.
    cancelled: bool,
    /// When the held request was released (`Requested`).
    requested_at: Option<Duration>,
    /// Why it ended `Failed`.
    failure: Option<MaintenanceFailure>,
    /// The last values reported, for edge-triggering.
    reported: Option<(MaintenancePhase, u8, u32, u8)>,
}

impl MaintenanceRun {
    fn new(state: MachineState, phase: MaintenancePhase, cold: bool) -> Self {
        Self {
            state,
            phase,
            cold,
            cold_loaded: false,
            cancelled: false,
            requested_at: None,
            failure: None,
            reported: None,
        }
    }
}

impl CremaCore {
    /// Start the cold workaround for `state` when the gate says so — see the
    /// module docs. Returns `true` when the request was HELD (the caller must
    /// not write the state); `false` for a plain request.
    pub(crate) fn begin_cold_maintenance(
        &mut self,
        state: MachineState,
        out: &mut CoreOutput,
    ) -> bool {
        if !needs_cold_workaround(
            state,
            self.de1_firmware_build,
            self.de1_ghc_info,
            self.last_state,
        ) {
            return false;
        }
        // Like de1app's code-built `onestep_cold`: no default flow limit.
        let Ok(upload) = self.upload_profile_with(&cold_maintenance_profile(), self.clock, false)
        else {
            // The fixed profile always assembles; if it ever did not, a plain
            // request is better than none.
            return false;
        };
        if !self.profile_upload_in_progress() {
            // Not reached today: the only refusal is a firmware flash, and
            // `request_machine_state` refuses before calling this. Kept so an
            // upload that ever fails to start sends a plain request rather
            // than holding one nothing would release (C3 #13).
            out.commands.extend(upload.commands);
            out.events.extend(upload.events);
            return false;
        }
        // Its tail ack writes 0, like the immediate write below — never the
        // active profile's tank value mid-cycle (also when the upload still
        // waits for the machine model).
        self.override_upload_tank(0);
        out.commands.extend(upload.commands);
        out.events.extend(upload.events);
        // The 0 °C tank target the reference profiles carry (decaid
        // `tankTemperature: 0`, Decenza `setTankDesiredWaterTemperature(0)`).
        out.commands
            .extend(mmr_write_command(MmrRegister::TankTempThreshold, 0, 4).commands);
        self.maintenance = Some(MaintenanceRun::new(
            state,
            MaintenancePhase::WaitingForPreheat,
            true,
        ));
        self.report_maintenance(self.clock, out);
        true
    }

    /// The cold profile's upload completed: a held request goes out now if
    /// the machine has already left preheat, else on the first packet that
    /// shows it has. Runs from the upload's tail ack.
    pub(crate) fn cold_maintenance_profile_loaded(&mut self, now: Duration, out: &mut CoreOutput) {
        let guard_clear = self.guard() == Guard::Clear;
        let Some(run) = self.maintenance.as_mut() else {
            return;
        };
        if run.phase != MaintenancePhase::WaitingForPreheat || !run.cold {
            return;
        }
        run.cold_loaded = true;
        if guard_clear
            && self
                .last_state
                .is_some_and(|info| !is_machine_heating(info))
            && let Some(state) = release_held(Some(run), now)
        {
            self.request_state(state, Initiator::Core, out);
        }
        // Just loaded, so the profile-download guard is open: ask for the
        // tick that releases it.
        self.emit_wake(out);
    }

    /// A held request is ready to go (its cold profile is in and the machine
    /// has left preheat) and only the profile-download guard keeps it — the
    /// wake hint's deadline covers it.
    pub(crate) fn maintenance_waits_for_guard(&self) -> bool {
        self.maintenance.as_ref().is_some_and(|run| {
            run.phase == MaintenancePhase::WaitingForPreheat && run.cold && run.cold_loaded
        }) && self
            .last_state
            .is_some_and(|info| !is_machine_heating(info))
    }

    /// An upload failed or was cancelled. A held request still waiting for
    /// its cold profile will never get it: end the run
    /// [`MaintenancePhase::Failed`] without sending the request.
    pub(crate) fn cold_maintenance_upload_failed(&mut self, out: &mut CoreOutput) {
        if self.maintenance.as_ref().is_some_and(|run| {
            run.phase == MaintenancePhase::WaitingForPreheat && run.cold && !run.cold_loaded
        }) {
            self.fail_maintenance(MaintenanceFailure::ColdProfileNotLoaded, out);
        }
    }

    /// Another upload is starting: it replaces the cold profile a held
    /// request waits on (or has already loaded), so the request must not be
    /// sent — end the run [`MaintenancePhase::Failed`] with
    /// [`MaintenanceFailure::ProfileReplaced`]. Runs before the new upload
    /// aborts a cold upload still in flight, so the reason is the
    /// replacement, not the abort.
    pub(crate) fn cold_maintenance_profile_replaced(&mut self, out: &mut CoreOutput) {
        if self
            .maintenance
            .as_ref()
            .is_some_and(|run| run.phase == MaintenancePhase::WaitingForPreheat && run.cold)
        {
            self.fail_maintenance(MaintenanceFailure::ProfileReplaced, out);
        }
    }

    /// A maintenance cycle is held, requested or running (not yet ended).
    pub(crate) fn maintenance_in_progress(&self) -> bool {
        self.maintenance.as_ref().is_some_and(|run| {
            matches!(
                run.phase,
                MaintenancePhase::WaitingForPreheat
                    | MaintenancePhase::Requested
                    | MaintenancePhase::Running
            )
        })
    }

    /// A new state request supersedes a maintenance request still held for
    /// preheat — otherwise it would fire later, unasked.
    pub(crate) fn supersede_held_maintenance(&mut self, out: &mut CoreOutput) {
        if self
            .maintenance
            .as_ref()
            .is_some_and(|run| run.phase == MaintenancePhase::WaitingForPreheat)
        {
            self.finish_maintenance(MaintenancePhase::Cancelled, self.clock, out);
        }
    }

    /// Cancel the maintenance cycle the core is following: a held or
    /// just-released request is dropped (`Cancelled`); a running cycle is
    /// asked to stop with an Idle request and reports `Cancelled` when the
    /// machine leaves the state. Empty when nothing is being followed.
    ///
    /// Refused while a firmware upload is in progress.
    pub fn cancel_maintenance(&mut self) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("cancel_maintenance") {
            return out;
        }
        self.drop_attended_wake();
        let mut out = CoreOutput::default();
        let Some(phase) = self.maintenance.as_ref().map(|run| run.phase) else {
            return out;
        };
        match phase {
            MaintenancePhase::WaitingForPreheat | MaintenancePhase::Requested => {
                self.finish_maintenance(MaintenancePhase::Cancelled, self.clock, &mut out);
                // A released request may already be on its way in: stop it.
                if phase == MaintenancePhase::Requested {
                    self.request_state(MachineState::Idle, Initiator::User, &mut out);
                }
            }
            MaintenancePhase::Running => {
                if let Some(run) = self.maintenance.as_mut() {
                    run.cancelled = true;
                }
                self.request_state(MachineState::Idle, Initiator::User, &mut out);
            }
            MaintenancePhase::Finished
            | MaintenancePhase::Cancelled
            | MaintenancePhase::Ended
            | MaintenancePhase::Failed => {}
        }
        self.gate_read_only(out)
    }

    /// Fold a state transition into the followed cycle. Called from
    /// `handle_state` after `last_state` is committed.
    pub(crate) fn advance_maintenance(
        &mut self,
        info: StateInfo,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        // Release a held request on the first packet showing the machine is
        // no longer heating (Decenza `flushPendingMaintenanceState`), once the
        // cold profile is in and the profile-download guard is clear.
        if !is_machine_heating(info)
            && self.guard() == Guard::Clear
            && let Some(state) = release_held(self.maintenance.as_mut(), now)
        {
            self.request_state(state, Initiator::Core, out);
        }
        if is_maintenance_state(info.state) {
            let carried_cold = self
                .maintenance
                .as_ref()
                .is_some_and(|run| run.state == info.state && run.cold);
            let already_running = self.maintenance.as_ref().is_some_and(|run| {
                run.state == info.state && run.phase == MaintenancePhase::Running
            });
            if !already_running {
                self.maintenance = Some(MaintenanceRun::new(
                    info.state,
                    MaintenancePhase::Running,
                    carried_cold,
                ));
            }
        } else if let Some(run) = self
            .maintenance
            .as_ref()
            .filter(|run| run.phase == MaintenancePhase::Running)
        {
            // Only a descale has a known length. How long a Clean or an
            // AirPurge runs isn't known, so nothing tells one was cut short.
            let phase = if run.cancelled {
                MaintenancePhase::Cancelled
            } else if run.state == MachineState::Descale {
                match self.descale.ending() {
                    DescaleEnding::Complete => MaintenancePhase::Finished,
                    DescaleEnding::StoppedEarly => MaintenancePhase::Cancelled,
                    DescaleEnding::Unknown => MaintenancePhase::Ended,
                }
            } else {
                MaintenancePhase::Finished
            };
            self.finish_maintenance(phase, now, out);
            return;
        }
        self.report_maintenance(now, out);
    }

    /// Per-notification / per-tick upkeep: the released-request timeout and
    /// the descale countdown.
    pub(crate) fn update_maintenance(&mut self, now: Duration, out: &mut CoreOutput) {
        // A held request kept only by the profile-download guard goes out once
        // the guard clears.
        if self.maintenance_waits_for_guard()
            && self.guard() == Guard::Clear
            && let Some(state) = release_held(self.maintenance.as_mut(), now)
        {
            self.request_state(state, Initiator::Core, out);
        }
        let Some(run) = self.maintenance.as_ref() else {
            return;
        };
        if run.phase == MaintenancePhase::Requested
            && run
                .requested_at
                .is_some_and(|at| now.saturating_sub(at) >= MAINTENANCE_ENTRY_TIMEOUT)
        {
            self.finish_maintenance(MaintenancePhase::Cancelled, now, out);
            return;
        }
        self.report_maintenance(now, out);
    }

    /// The DE1 link dropped or the core is resetting: whatever cycle is being
    /// followed is over as far as the core can know.
    pub(crate) fn abandon_maintenance(&mut self, out: &mut CoreOutput) {
        if let Some(run) = &self.maintenance {
            let phase = if run.phase == MaintenancePhase::Running && !run.cancelled {
                MaintenancePhase::Ended
            } else {
                MaintenancePhase::Cancelled
            };
            self.finish_maintenance(phase, self.clock, out);
        }
        self.descale = de1_domain::DescaleTracker::default();
    }

    /// End a held cycle [`MaintenancePhase::Failed`] for `reason`.
    fn fail_maintenance(&mut self, reason: MaintenanceFailure, out: &mut CoreOutput) {
        if let Some(run) = self.maintenance.as_mut() {
            run.failure = Some(reason);
        }
        self.finish_maintenance(MaintenancePhase::Failed, self.clock, out);
    }

    /// End the followed cycle with a terminal `phase`, re-asserting the tank
    /// threshold the 1 °C profile zeroed.
    fn finish_maintenance(&mut self, phase: MaintenancePhase, now: Duration, out: &mut CoreOutput) {
        let Some(run) = self.maintenance.as_mut() else {
            return;
        };
        run.phase = phase;
        let cold = run.cold;
        self.report_maintenance(now, out);
        self.maintenance = None;
        if cold && let Some(tank) = self.tank_temp_threshold_c {
            out.commands.extend(
                mmr_write_command(MmrRegister::TankTempThreshold, u32::from(tank), 4).commands,
            );
        }
    }

    /// Emit [`Event::MaintenanceProgress`] when the reading moved.
    fn report_maintenance(&mut self, now: Duration, out: &mut CoreOutput) {
        let descale = self
            .last_state
            .and_then(|info| self.descale.progress(info, now));
        let Some(run) = self.maintenance.as_mut() else {
            return;
        };
        let is_descale = run.state == MachineState::Descale;
        let (step_index, progress, seconds_remaining, cycle) = match (run.phase, descale) {
            (MaintenancePhase::Finished, _) if is_descale => (0, 1.0, 0, 0),
            (MaintenancePhase::Running, Some(p)) if is_descale => {
                (p.step_index, p.progress, p.seconds_remaining, p.cycle)
            }
            _ => (0, 0.0, 0, 0),
        };
        let key = (run.phase, step_index, seconds_remaining, cycle);
        if run.reported == Some(key) {
            return;
        }
        run.reported = Some(key);
        #[allow(clippy::cast_possible_truncation)]
        let step_count = if is_descale {
            de1_domain::DESCALE_SCHEDULE.len() as u8
        } else {
            0
        };
        out.events.push(Event::MaintenanceProgress {
            state: run.state,
            phase: run.phase,
            step_index,
            step_count,
            progress,
            seconds_remaining,
            cycle,
            cold_workaround: run.cold,
            failure: run.failure,
        });
    }
}

/// A held request whose cold profile is in: `Requested`, with its entry
/// timeout running from `now`. Returns the state to request.
fn release_held(run: Option<&mut MaintenanceRun>, now: Duration) -> Option<MachineState> {
    let run = run?;
    if run.phase == MaintenancePhase::WaitingForPreheat && run.cold_loaded {
        run.phase = MaintenancePhase::Requested;
        run.requested_at = Some(now);
        Some(run.state)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::{DescaleBoiler, MaintenanceFailure, MaintenancePhase};

    /// The 24-bit big-endian address bytes an MMR packet carries.
    fn addr_bytes(register: MmrRegister) -> [u8; 3] {
        let [_, a, b, c] = register.address().to_be_bytes();
        [a, b, c]
    }
    use de1_protocol::{MachineState, MmrRegister, requested_state};

    use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

    fn mmr_packet(register: MmrRegister, value: u32) -> [u8; de1_protocol::MMR_PACKET_LEN] {
        let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
        packet[1..4].copy_from_slice(&addr_bytes(register));
        packet[4..8].copy_from_slice(&value.to_le_bytes());
        packet
    }

    /// A core connected to a GHC machine at `build` (None = never read),
    /// idle and heating.
    fn heating_core(build: Option<u32>) -> CremaCore {
        let mut core = CremaCore::new_with_model(1);
        if let Some(build) = build {
            let _ = core.on_notification(
                Source::De1MmrRead,
                &mmr_packet(MmrRegister::FirmwareVersion, build),
                0,
            );
        }
        let _ = core.on_notification(Source::De1MmrRead, &mmr_packet(MmrRegister::GhcInfo, 3), 0);
        let _ = core.on_notification(Source::De1State, &[2, 1], 1_000); // Idle / Heating
        core
    }

    fn state_writes(out: &CoreOutput) -> Vec<u8> {
        out.state_requests()
    }

    fn uploads_profile(out: &CoreOutput) -> bool {
        out.commands.iter().any(|c| {
            matches!(
                c,
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileHeader,
                    ..
                }
            )
        })
    }

    fn tank_writes(out: &CoreOutput) -> Vec<u8> {
        let addr = addr_bytes(MmrRegister::TankTempThreshold);
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrWrite,
                    data,
                    ..
                } if data[1..4] == addr => Some(data[4]),
                _ => None,
            })
            .collect()
    }

    /// (phase, step_index, seconds_remaining, cold) of every progress event.
    fn progress(out: &CoreOutput) -> Vec<(MaintenancePhase, u8, u32, bool)> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::MaintenanceProgress {
                    phase,
                    step_index,
                    seconds_remaining,
                    cold_workaround,
                    ..
                } => Some((*phase, *step_index, *seconds_remaining, *cold_workaround)),
                _ => None,
            })
            .collect()
    }

    /// The `failure` of every progress event.
    fn failures(out: &CoreOutput) -> Vec<Option<MaintenanceFailure>> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::MaintenanceProgress { failure, .. } => Some(*failure),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_request_before_the_ghc_read_still_takes_the_cold_path() {
        // Decenza d5f405fb: a Descale tapped right after connecting, before
        // the GhcInfo MMR reply lands, must not go out as a plain write that
        // firmware < 1356 drops.
        let mut core = CremaCore::new_with_model(1);
        let _ = core.on_notification(
            Source::De1MmrRead,
            &mmr_packet(MmrRegister::FirmwareVersion, 1355),
            0,
        );
        let _ = core.on_notification(Source::De1State, &[2, 1], 1_000); // Idle / Heating
        let out = core.request_machine_state(MachineState::Descale);
        assert!(uploads_profile(&out), "the 1 °C profile is uploaded");
        assert!(state_writes(&out).is_empty(), "the request is held");
    }

    #[test]
    fn a_headless_machine_gets_the_plain_write() {
        let mut core = CremaCore::new_with_model(1);
        let _ = core.on_notification(
            Source::De1MmrRead,
            &mmr_packet(MmrRegister::FirmwareVersion, 1355),
            0,
        );
        let _ = core.on_notification(Source::De1MmrRead, &mmr_packet(MmrRegister::GhcInfo, 0), 0);
        let _ = core.on_notification(Source::De1State, &[2, 1], 1_000);
        let out = core.request_machine_state(MachineState::Descale);
        assert!(!uploads_profile(&out));
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Descale)]
        );
    }

    #[test]
    fn firmware_1355_holds_the_request_behind_the_cold_profile() {
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        let out = &start;
        assert!(uploads_profile(out), "the 1 °C profile is uploaded");
        assert_eq!(tank_writes(out), vec![0], "tank target zeroed");
        assert!(state_writes(out).is_empty(), "the request is held");
        assert_eq!(
            progress(out),
            vec![(MaintenancePhase::WaitingForPreheat, 0, 0, true)]
        );
        // Still heating: nothing goes out.
        let out = core.on_notification(Source::De1State, &[2, 2], 2_000); // FinalHeating
        assert!(state_writes(&out).is_empty());
        // Preheat over, but the cold profile is not in yet: still held
        // (round-2 verification V3 #4).
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert!(state_writes(&out).is_empty(), "waits for the cold profile");
        // The cold profile's tail ack opens the firmware's profile-download
        // guard (F16): the request goes out 500 ms later, on the tick the
        // core asks for.
        let out = ack_profile_writes(&mut core, &start, 3_100);
        assert!(state_writes(&out).is_empty(), "inside the download guard");
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::WakeAt { at_ms } if (*at_ms - 3_600.0).abs() < 0.5)),
            "{:?}",
            out.events
        );
        assert!(state_writes(&core.on_tick(3_599)).is_empty());
        let out = core.on_tick(3_600);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Descale)]
        );
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Requested, 0, 0, true)]
        );
        // The machine enters Descale: Running, cold flag carried.
        let out = core.on_notification(Source::De1State, &[10, 8], 4_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Running, 1, 720, true)]
        );
    }

    #[test]
    fn firmware_1356_sends_a_plain_request() {
        let mut core = heating_core(Some(1356));
        let out = core.request_machine_state(MachineState::Descale);
        assert!(!uploads_profile(&out));
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Descale)]
        );
        assert!(progress(&out).is_empty());
        // Clean and AirPurge too.
        for state in [MachineState::Clean, MachineState::AirPurge] {
            let out = core.request_machine_state(state);
            assert!(!uploads_profile(&out));
            assert_eq!(state_writes(&out), vec![requested_state(state)]);
        }
    }

    #[test]
    fn unknown_firmware_counts_as_old() {
        let mut core = heating_core(None);
        let out = core.request_machine_state(MachineState::Clean);
        assert!(uploads_profile(&out));
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn a_warm_machine_on_old_firmware_gets_a_plain_request() {
        let mut core = heating_core(Some(1300));
        let _ = core.on_notification(Source::De1State, &[2, 0], 2_000); // Idle / Ready
        let out = core.request_machine_state(MachineState::AirPurge);
        assert!(!uploads_profile(&out));
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::AirPurge)]
        );
    }

    #[test]
    fn descale_countdown_follows_the_schedule_and_is_edge_triggered() {
        let mut core = heating_core(Some(1358));
        let _ = core.on_notification(Source::De1State, &[10, 8], 10_000); // DescaleInit
        let out = core.on_tick(10_400);
        assert!(progress(&out).is_empty(), "no new whole second yet");
        let out = core.on_tick(25_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Running, 1, 705, false)]
        );
        // Boundary resync: FillGroup at t=40 s → 690 s left.
        let out = core.on_notification(Source::De1State, &[10, 9], 40_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Running, 2, 690, false)]
        );
        // Water-level notifications advance it between boundaries.
        let out = core.on_notification(Source::De1WaterLevels, &[10, 0, 5, 0], 50_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Running, 2, 680, false)]
        );
        // Leaving Descale after 50 s: stopped at the group head.
        let out = core.on_notification(Source::De1State, &[2, 0], 60_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, false)]
        );
        let out = core.on_tick(61_000);
        assert!(progress(&out).is_empty());
    }

    /// The descale steps' substates from `first`, on schedule from `at_ms`;
    /// when the last one ends.
    fn run_steps(core: &mut CremaCore, first: usize, at_ms: u64) -> u64 {
        let mut at = at_ms;
        for (i, (_, seconds)) in de1_domain::DESCALE_SCHEDULE.iter().enumerate().skip(first) {
            let substate = 8 + u8::try_from(i).unwrap();
            let _ = core.on_notification(Source::De1State, &[10, substate], at);
            at += u64::from(*seconds) * 1_000;
        }
        at
    }

    fn phases(out: &CoreOutput) -> Vec<MaintenancePhase> {
        progress(out).into_iter().map(|p| p.0).collect()
    }

    #[test]
    fn a_descale_that_ran_its_schedule_finishes() {
        let mut core = heating_core(Some(1358));
        let end = run_steps(&mut core, 0, 10_000);
        let _ = core.on_notification(Source::De1State, &[10, 0], end); // Descale / Ready
        let out = core.on_notification(Source::De1State, &[2, 0], end + 500);
        assert_eq!(phases(&out), vec![MaintenancePhase::Finished]);
    }

    #[test]
    fn a_clean_has_no_known_length_and_finishes_whenever_it_leaves() {
        let mut core = heating_core(Some(1358));
        let _ = core.on_notification(Source::De1State, &[18, 0], 10_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 15_000);
        assert_eq!(phases(&out), vec![MaintenancePhase::Finished]);
    }

    #[test]
    fn a_link_dropped_mid_descale_and_back_never_says_finished_or_stopped() {
        // Back in the same step, which the core saw before the drop.
        let mut core = heating_core(Some(1358));
        let _ = run_steps(&mut core, 0, 10_000);
        let out = core.de1_link_lost();
        assert_eq!(phases(&out), vec![MaintenancePhase::Ended]);
        let out = core.on_notification(Source::De1State, &[10, 12], 400_000);
        assert_eq!(phases(&out), vec![MaintenancePhase::Running]);
        let out = core.on_notification(Source::De1State, &[2, 0], 420_000);
        assert_eq!(phases(&out), vec![MaintenancePhase::Ended]);
        // Back after it was over: nothing to say.
        let mut core = heating_core(Some(1358));
        let _ = run_steps(&mut core, 0, 10_000);
        let _ = core.de1_link_lost();
        let out = core.on_notification(Source::De1State, &[2, 0], 900_000);
        assert!(phases(&out).is_empty());
    }

    #[test]
    fn connecting_during_a_descale_follows_it_without_a_wrong_ending() {
        // In the last step: it may be nearly done.
        let mut core = CremaCore::new_with_model(1);
        let out = core.on_notification(Source::De1State, &[10, 12], 1_000);
        assert_eq!(phases(&out), vec![MaintenancePhase::Running]);
        let out = core.on_notification(Source::De1State, &[2, 0], 60_000);
        assert_eq!(phases(&out), vec![MaintenancePhase::Ended]);
        // Before it, then on schedule to the end.
        let mut core = CremaCore::new_with_model(1);
        let end = run_steps(&mut core, 2, 1_000);
        let out = core.on_notification(Source::De1State, &[2, 0], end);
        assert_eq!(phases(&out), vec![MaintenancePhase::Finished]);
        // Started at the group head while the link was down from Idle.
        let mut core = heating_core(Some(1358));
        let _ = core.de1_link_lost();
        let _ = core.on_notification(Source::De1State, &[10, 12], 500_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 520_000);
        assert_eq!(phases(&out), vec![MaintenancePhase::Ended]);
    }

    #[test]
    fn cancel_while_held_drops_the_request() {
        let mut core = heating_core(Some(1355));
        let _ = core.request_machine_state(MachineState::Descale);
        let out = core.cancel_maintenance();
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, true)]
        );
        // Preheat ending later sends nothing.
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn cancel_while_running_asks_for_idle_and_reports_cancelled_on_exit() {
        let mut core = heating_core(Some(1358));
        let _ = core.on_notification(Source::De1State, &[10, 8], 10_000);
        let out = core.cancel_maintenance();
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Idle)]
        );
        let out = core.on_notification(Source::De1State, &[2, 0], 11_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, false)]
        );
    }

    #[test]
    fn another_request_supersedes_a_held_one() {
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        let out = core.request_machine_state(MachineState::Sleep);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, true)]
        );
        // The cold profile is still downloading: the Sleep waits out the
        // profile-download guard (F16), then goes out — the Descale never.
        assert!(state_writes(&out).is_empty());
        let out = ack_profile_writes(&mut core, &start, 2_000);
        assert!(state_writes(&out).is_empty());
        assert_eq!(
            state_writes(&core.on_tick(2_500)),
            vec![requested_state(MachineState::Sleep)]
        );
    }

    #[test]
    fn a_dropped_link_ends_the_following_and_drops_a_held_request() {
        let mut core = heating_core(Some(1358));
        let _ = core.on_notification(Source::De1State, &[10, 12], 10_000); // DescaleSteam
        let out = core.de1_link_lost();
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Ended, 0, 0, false)],
            "the descale goes on without Crema"
        );
        // And a held cold request is dropped by a reset too.
        let mut core = heating_core(Some(1355));
        let _ = core.request_machine_state(MachineState::Clean);
        let out = core.reset();
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, true)]
        );
    }

    #[test]
    fn a_released_request_the_machine_never_honours_times_out() {
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        let _ = ack_profile_writes(&mut core, &start, 1_500);
        let _ = core.on_notification(Source::De1State, &[2, 0], 2_000);
        let out = core.on_tick(2_000 + 14_000);
        assert!(progress(&out).is_empty());
        let out = core.on_tick(2_000 + 15_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, true)]
        );
    }

    #[test]
    fn a_cold_cycle_restores_the_swept_tank_threshold() {
        let mut core = heating_core(Some(1355));
        core.tank_temp_threshold_c = Some(30);
        let _ = core.request_machine_state(MachineState::Descale);
        let _ = core.on_notification(Source::De1State, &[2, 0], 2_000);
        let _ = core.on_notification(Source::De1State, &[10, 8], 3_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 9_000);
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Cancelled, 0, 0, true)]
        );
        assert_eq!(tank_writes(&out), vec![30]);
    }

    #[test]
    fn the_cold_profiles_tail_ack_writes_tank_zero_not_the_user_setting() {
        // The completion write (cohort review 02 P2-3) must not restore the
        // user's tank threshold while the cold cycle runs.
        let mut core = heating_core(Some(1355));
        core.tank_temp_threshold_c = Some(30);
        let start = core.request_machine_state(MachineState::Descale);
        let last = ack_profile_writes(&mut core, &start, 1_000);
        assert!(
            last.events
                .iter()
                .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
        );
        assert_eq!(tank_writes(&last), vec![0]);
    }

    /// Ack every profile write in `out` as the shells do; the last output.
    fn ack_profile_writes(core: &mut CremaCore, out: &CoreOutput, now_ms: u64) -> CoreOutput {
        let mut last = CoreOutput::default();
        for c in &out.commands {
            if let Command::WriteCharacteristic { target, data, .. } = c {
                let source = match target {
                    WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                    WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                    _ => continue,
                };
                last = core.on_notification(source, data, now_ms);
            }
        }
        last
    }

    #[test]
    fn the_cold_profile_goes_out_without_a_default_limiter_frame() {
        // Cohort review 2026-10-28 #2 N4 / #6 #7: de1app `onestep_cold` and
        // decaid `_onestepColdProfile` send header, one frame, tail — the
        // default 8 ml/s limiter is for brews, not this firmware workaround.
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        let frames: Vec<u8> = start
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileFrame,
                    data,
                    ..
                } => Some(data[0]),
                _ => None,
            })
            .collect();
        assert_eq!(
            frames,
            vec![0, 1],
            "frame 0, then the tail; no 32+ extension"
        );
    }

    #[test]
    fn a_cold_request_before_the_model_waits_and_still_writes_tank_zero() {
        // The upload waits for the MachineModel reply (no guessed encoding);
        // the cold profile's 0 °C tank override must survive the wait and
        // must not become the value the end of the cycle restores.
        let mut core = CremaCore::new();
        let _ = core.on_notification(
            Source::De1MmrRead,
            &mmr_packet(MmrRegister::FirmwareVersion, 1355),
            0,
        );
        let _ = core.on_notification(Source::De1MmrRead, &mmr_packet(MmrRegister::GhcInfo, 1), 0);
        let _ = core.on_notification(Source::De1State, &[2, 1], 1_000); // Idle / Heating
        core.tank_temp_threshold_c = Some(30);
        let start = core.request_machine_state(MachineState::Descale);
        assert!(!uploads_profile(&start), "waits for the model");
        assert!(state_writes(&start).is_empty(), "the request is held");
        let released = core.on_notification(
            Source::De1MmrRead,
            &mmr_packet(MmrRegister::MachineModel, 1),
            1_100,
        );
        assert!(uploads_profile(&released));
        assert!(
            !released.commands.iter().any(|c| matches!(
                c,
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileFrame,
                    data,
                    ..
                } if data[0] >= 32
            )),
            "the parked cold profile still goes out without a default limiter"
        );
        let last = ack_profile_writes(&mut core, &released, 1_200);
        assert_eq!(tank_writes(&last), vec![0]);
        assert_eq!(core.tank_temp_threshold_c, Some(30));
    }

    #[test]
    fn a_cold_profile_loaded_while_still_heating_waits_for_preheat_to_end() {
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Clean);
        let loaded = ack_profile_writes(&mut core, &start, 1_500);
        assert!(
            loaded
                .events
                .iter()
                .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
        );
        assert!(state_writes(&loaded).is_empty(), "still heating");
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Clean)]
        );
        assert_eq!(
            progress(&out),
            vec![(MaintenancePhase::Requested, 0, 0, true)]
        );
    }

    #[test]
    fn a_cold_upload_that_never_gets_the_model_fails_the_cycle_without_sending_it() {
        // Round-2 verification V3 #4: firmware < 1356, Descale tapped before
        // the MachineModel reply. The parked cold upload fails after 10 s; the
        // DE1 still holds the brew profile, so the held request must never go
        // out — it used to be released on the first non-heating packet.
        let mut core = CremaCore::new();
        let _ = core.on_notification(
            Source::De1MmrRead,
            &mmr_packet(MmrRegister::FirmwareVersion, 1355),
            0,
        );
        let _ = core.on_notification(Source::De1MmrRead, &mmr_packet(MmrRegister::GhcInfo, 1), 0);
        let _ = core.on_notification(Source::De1State, &[2, 1], 1_000); // Idle / Heating
        core.tank_temp_threshold_c = Some(30);
        let start = core.request_machine_state(MachineState::Descale);
        assert!(!uploads_profile(&start), "waits for the model");
        // Preheat ends while the upload still waits: nothing goes out.
        let out = core.on_notification(Source::De1State, &[2, 0], 2_000);
        assert!(state_writes(&out).is_empty());
        // The model never arrives.
        let out = core.on_tick(1_000 + 10_000);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ProfileUploadFailed {
                reason: crate::ProfileUploadFailure::MachineModelUnknown
            }
        )));
        assert_eq!(progress(&out), vec![(MaintenancePhase::Failed, 0, 0, true)]);
        assert!(
            state_writes(&out).is_empty(),
            "never runs on the brew profile"
        );
        assert_eq!(
            tank_writes(&out),
            vec![30],
            "the zeroed tank target is restored"
        );
        // A late model reply starts nothing and sends nothing.
        let late = core.on_notification(
            Source::De1MmrRead,
            &mmr_packet(MmrRegister::MachineModel, 1),
            12_000,
        );
        assert!(!uploads_profile(&late));
        assert!(state_writes(&late).is_empty());
    }

    #[test]
    fn a_failed_or_cancelled_cold_upload_fails_the_cycle() {
        // A write that never reached the DE1.
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        let out = core.profile_write_failed(1_500, start.started_upload_id());
        assert_eq!(progress(&out), vec![(MaintenancePhase::Failed, 0, 0, true)]);
        assert_eq!(
            failures(&out),
            vec![Some(MaintenanceFailure::ColdProfileNotLoaded)]
        );
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert!(state_writes(&out).is_empty());
        // The shell's upload backstop.
        let mut core = heating_core(Some(1355));
        let _ = core.request_machine_state(MachineState::Descale);
        let out = core.cancel_profile_upload();
        assert_eq!(progress(&out), vec![(MaintenancePhase::Failed, 0, 0, true)]);
        assert_eq!(
            failures(&out),
            vec![Some(MaintenanceFailure::ColdProfileNotLoaded)]
        );
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn another_upload_replacing_the_cold_profile_fails_the_held_cycle() {
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        let _ = ack_profile_writes(&mut core, &start, 1_500);
        // The user activates a brew profile while the machine still heats.
        let brew = de1_domain::cold_maintenance_profile();
        let out = core
            .upload_profile(&brew, std::time::Duration::from_millis(1_600))
            .unwrap();
        assert_eq!(progress(&out), vec![(MaintenancePhase::Failed, 0, 0, true)]);
        assert_eq!(
            failures(&out),
            vec![Some(MaintenanceFailure::ProfileReplaced)]
        );
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn replacing_a_cold_upload_still_in_flight_reports_the_replacement() {
        // Round-3 clean check C1 P3-1: the user picks a profile (or starts a
        // shot) while the cold profile is still uploading. The new upload
        // aborts the cold one, but the cycle ended because of the user's
        // upload, not a load failure, and the shells must say so.
        let mut core = heating_core(Some(1355));
        let _ = core.request_machine_state(MachineState::Descale);
        let brew = de1_domain::cold_maintenance_profile();
        let out = core
            .upload_profile(&brew, std::time::Duration::from_millis(1_600))
            .unwrap();
        assert_eq!(progress(&out), vec![(MaintenancePhase::Failed, 0, 0, true)]);
        assert_eq!(
            failures(&out),
            vec![Some(MaintenanceFailure::ProfileReplaced)]
        );
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ProfileUploadFailed {
                reason: crate::ProfileUploadFailure::Aborted
            }
        )));
        assert!(uploads_profile(&out), "the user's upload goes out");
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn only_a_failed_cycle_carries_a_reason() {
        let mut core = heating_core(Some(1355));
        let start = core.request_machine_state(MachineState::Descale);
        assert_eq!(failures(&start), vec![None]);
        let out = core.cancel_maintenance();
        assert_eq!(failures(&out), vec![None]);
    }

    fn boiler(out: &CoreOutput) -> Vec<DescaleBoiler> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::DescaleBoilerChanged { boiler } => Some(*boiler),
                _ => None,
            })
            .collect()
    }

    /// An idle telemetry packet with the steam boiler at `steam_c`.
    fn steam_sample(steam_c: u8) -> [u8; 19] {
        let mut packet = [0u8; 19];
        packet[18] = steam_c;
        packet
    }

    #[test]
    fn the_shells_hear_when_the_boiler_is_cool_enough_to_descale() {
        let mut core = heating_core(Some(1358));
        // The machine holds a 150 °C steam target.
        let settings = de1_protocol::ShotSettings {
            steam_temp_c: 150.0,
            ..de1_protocol::ShotSettings::default()
        };
        let _ = core.on_notification(Source::De1ShotSettings, &settings.encode(), 1_500);
        let out = core.on_notification(Source::De1ShotSample, &steam_sample(150), 2_000);
        assert_eq!(boiler(&out), vec![DescaleBoiler::HeaterOn]);
        let out = core.on_notification(Source::De1ShotSample, &steam_sample(149), 2_250);
        assert!(boiler(&out).is_empty(), "only a change is told");
        // Too hot only advises: the descale still goes out.
        assert_eq!(
            state_writes(&core.request_machine_state(MachineState::Descale)),
            vec![requested_state(MachineState::Descale)]
        );
        // Asleep, the heater is off and the boiler cools.
        let _ = core.on_notification(Source::De1State, &[0, 0], 3_000);
        let mut told = Vec::new();
        for i in 0..6_u8 {
            let at = 4_000 + u64::from(i) * 25_000;
            told.extend(boiler(&core.on_notification(
                Source::De1ShotSample,
                &steam_sample(149 - i),
                at,
            )));
        }
        assert_eq!(told[0], DescaleBoiler::Cooling { minutes_left: None });
        assert!(matches!(
            told[1],
            DescaleBoiler::Cooling {
                minutes_left: Some(_)
            }
        ));
        // The link's end takes the reading with it.
        assert_eq!(boiler(&core.de1_link_lost()), vec![DescaleBoiler::Unknown]);
        let out = core.on_notification(Source::De1ShotSample, &steam_sample(40), 200_000);
        assert_eq!(boiler(&out), vec![DescaleBoiler::Cool]);
        // So does a sleeping DE1 that stops reporting.
        assert_eq!(boiler(&core.on_tick(230_000)), vec![DescaleBoiler::Unknown]);
    }
}
