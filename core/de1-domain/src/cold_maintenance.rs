//! Maintenance requests (Descale / Clean / AirPurge) on firmware that drops
//! them while cold, and the descale progress schedule.
//!
//! Two pure halves, ported from Decenza `b1ceab8c` (`de1device.cpp`), which the
//! orchestrator (`de1-app`) drives sans-IO:
//!
//! 1. **The cold-maintenance gate.** DE1 firmware below build
//!    [`COLD_MAINTENANCE_MIN_FIRMWARE_BUILD`] silently DROPS a Descale, Clean
//!    or AirPurge request on a GHC machine while it is still heating — the
//!    button does nothing and reports nothing. The workaround (de1app
//!    `de1_send_pre_maintenance_profile` / `onestep_cold`, decaid
//!    `_prepareColdMaintenanceWorkaround`, Decenza
//!    `applyColdMaintenanceWorkaround`) loads a one-frame profile whose goal is
//!    1 °C with a 0 °C tank target, so the machine stops preheating, then sends
//!    the state. de1app and decaid wait a fixed second; Decenza waits for the
//!    machine to report it has left preheat — an event, not a timer, so a slow
//!    machine is not raced. Crema follows Decenza.
//!
//! 2. **The descale schedule.** The DE1 runs each descale step for a FIXED
//!    time — Decenza measured it on firmware 1358 over two full descales that
//!    agreed to a tenth of a second (720.1 s / 720.2 s):
//!
//!    | step              | seconds |
//!    |-------------------|---------|
//!    | `DescaleInit`     | 30      |
//!    | `DescaleFillGroup`| 30      |
//!    | `DescaleReturn`   | 120     |
//!    | `DescaleGroup`    | 120     |
//!    | `DescaleSteam`    | 420     |
//!
//!    So descale progress is a schedule resynced at every substate boundary,
//!    not an estimate. [`DescaleTracker`] mirrors Decenza's
//!    `updateDescaleProgress`: progress is capped below 1.0 so 100 % only
//!    shows once the machine actually leaves Descale.

use std::time::Duration;

use de1_protocol::{MachineState, StateInfo, SubState};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::profile::{BeverageType, Profile, ProfileStep, Pump, TempSensor, Transition};

/// First DE1 firmware build that honours a cold maintenance request (Decenza
/// `kColdMaintenanceMinFirmwareBuild`, decaid
/// `_kColdMaintenancePromotionMinFwBuild`). Below it the firmware drops
/// Descale / Clean / AirPurge while the machine is heating.
pub const COLD_MAINTENANCE_MIN_FIRMWARE_BUILD: u32 = 1356;

/// Title of the throwaway profile the workaround loads.
pub const COLD_MAINTENANCE_PROFILE_TITLE: &str = "Crema cold maintenance";

/// The three requestable states the cold workaround covers.
#[must_use]
pub fn is_maintenance_state(state: MachineState) -> bool {
    matches!(
        state,
        MachineState::Descale | MachineState::Clean | MachineState::AirPurge
    )
}

/// The cycles the app's Settings "Run now" buttons (and any app request)
/// start: descale, clean, air purge and steam rinse. The app may request one
/// only while [`maintenance_request_allowed`].
#[must_use]
pub fn is_run_now_state(state: MachineState) -> bool {
    is_maintenance_state(state) || state == MachineState::SteamRinse
}

/// Whether the app may request a maintenance cycle ([`is_run_now_state`])
/// with the machine in `current`: Idle or Sleep only, the calibration guard's
/// rule. The firmware refuses a cycle mid-shot or mid-steam, and an unknown
/// state fails closed. Both shells enable their "Run now" buttons with it;
/// the core refuses any other request.
#[must_use]
pub fn maintenance_request_allowed(current: Option<MachineState>) -> bool {
    matches!(current, Some(MachineState::Idle | MachineState::Sleep))
}

/// [`maintenance_request_allowed`] for the bridges: the machine state by its
/// name (`"Idle"`, `"Sleep"`, …; `None` or an unknown name = unknown).
#[must_use]
pub fn maintenance_request_allowed_by_name(state: Option<&str>) -> bool {
    let state = state.and_then(|name| {
        serde_json::from_value::<MachineState>(serde_json::Value::String(name.to_owned())).ok()
    });
    maintenance_request_allowed(state)
}

/// Whether the connected DE1's firmware drops a cold maintenance request.
///
/// **An unknown build counts as old** — the same call Decenza and decaid make
/// (Decenza `firmwareBuildNumber()` is 0 until the MMR read lands; decaid
/// `int.tryParse(version) ?? 0`). Not a coin flip: a machine new enough to
/// honour a cold request is new enough to report its build, so a missing
/// build is itself evidence of an old or unhealthy machine. And the costs are
/// lopsided: assuming new on an old machine reproduces the silent drop this
/// exists to remove, while assuming old on a new machine only loads a
/// throwaway profile and waits for preheat to end — the cycle still runs, and
/// the shell re-uploads the real profile afterwards.
#[must_use]
pub fn firmware_drops_cold_requests(firmware_build: Option<u32>) -> bool {
    firmware_build.is_none_or(|build| build < COLD_MAINTENANCE_MIN_FIRMWARE_BUILD)
}

/// True while the machine is still coming up to temperature — the window in
/// which old firmware discards a maintenance request (Decenza
/// `isMachineHeating`: state `Busy`, or substate `Heating` / `FinalHeating` /
/// `Stabilising`, which the machine also reports from Idle).
#[must_use]
pub fn is_machine_heating(info: StateInfo) -> bool {
    info.state == MachineState::Busy
        || matches!(
            info.substate,
            SubState::Heating | SubState::FinalHeating | SubState::Stabilising
        )
}

/// Whether a request for `requested` must go through the cold workaround
/// instead of a plain state write.
///
/// All of: a maintenance state, firmware that drops cold requests (unknown
/// counts as old — see [`firmware_drops_cold_requests`]), a Group Head
/// Controller fitted, and the machine currently heating. `ghc_info` is the raw
/// MMR `GhcInfo` word; a non-zero low byte is "fitted" (de1app
/// `ghc_is_installed` is Data0, Decenza `d[4]`; see
/// [`crate::start_policy::ghc_byte`]); a zero low byte is headless.
///
/// **An unread GHC register counts as fitted**, as Decenza does since
/// `d5f405fb` (`de1device.cpp`: `ghcPresent = !m_ghcStatusKnown ||
/// !isHeadless()`). The register is read in the connect-time MMR sweep, so a
/// Descale / Clean tapped in the first seconds after connecting can arrive
/// before it lands. The costs are the same lopsided ones as for an unknown
/// firmware build (see [`firmware_drops_cold_requests`]): guessing "fitted" on
/// a headless machine only loads a throwaway profile and waits for preheat,
/// while guessing "headless" on a GHC machine below build 1356 lets the
/// firmware drop the request silently.
#[must_use]
pub fn needs_cold_workaround(
    requested: MachineState,
    firmware_build: Option<u32>,
    ghc_info: Option<u32>,
    current: Option<StateInfo>,
) -> bool {
    is_maintenance_state(requested)
        && firmware_drops_cold_requests(firmware_build)
        && ghc_info.is_none_or(|ghc| crate::start_policy::ghc_byte(ghc) != 0)
        && current.is_some_and(is_machine_heating)
}

/// The one-frame profile the workaround loads: goal 1 °C on the coffee
/// sensor, pressure 0, one second, tank target 0 — the frame de1app
/// (`binary.tcl` `onestep_cold`) and decaid (`_onestepColdProfile`) send.
#[must_use]
pub fn cold_maintenance_profile() -> Profile {
    Profile {
        yield_mode: crate::yield_target::YieldMode::Grams,
        target_ratio: 0.0,
        id: String::new(),
        title: COLD_MAINTENANCE_PROFILE_TITLE.to_owned(),
        notes: "Loaded so old DE1 firmware accepts a cold Descale / Clean / AirPurge request."
            .to_owned(),
        steps: vec![ProfileStep {
            name: "cold maintenance".to_owned(),
            pump: Pump::Pressure,
            target: 0.0,
            temperature_c: 1.0,
            temp_sensor: TempSensor::Coffee,
            transition: Transition::Fast,
            duration_seconds: 1.0,
            exit: None,
            volume_limit_ml: 0,
            limiter: None,
            weight: None,
        }],
        preinfuse_step_count: 0,
        minimum_pressure: 0.0,
        maximum_flow: 0.0,
        max_total_volume_ml: 0,
        target_weight: 0.0,
        dose: 0.0,
        author: "crema".to_owned(),
        beverage_type: BeverageType::Cleaning,
        tank_temperature: 0.0,
        version: "2".to_owned(),
    }
}

/// The DE1's fixed descale schedule — see the module docs.
pub const DESCALE_SCHEDULE: [(SubState, u16); 5] = [
    (SubState::DescaleInit, 30),
    (SubState::DescaleFillGroup, 30),
    (SubState::DescaleReturn, 120),
    (SubState::DescaleGroup, 120),
    (SubState::DescaleSteam, 420),
];

/// Total length of one descale cycle, seconds (720).
pub const DESCALE_TOTAL_SECONDS: u16 = {
    let mut total = 0;
    let mut i = 0;
    while i < DESCALE_SCHEDULE.len() {
        total += DESCALE_SCHEDULE[i].1;
        i += 1;
    }
    total
};

/// Progress never reaches 1.0 from the schedule alone (Decenza caps at 0.999).
const PROGRESS_CAP: f32 = 0.999;

/// Seconds of the schedule completed before step `index` begins.
fn seconds_before(index: usize) -> u16 {
    DESCALE_SCHEDULE.iter().take(index).map(|(_, s)| s).sum()
}

/// 0-based position of `substate` in [`DESCALE_SCHEDULE`].
fn step_position(substate: SubState) -> Option<usize> {
    DESCALE_SCHEDULE.iter().position(|(s, _)| *s == substate)
}

/// One descale progress reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DescaleProgress {
    /// 1-based step in the schedule (`1..=5`), `0` when not in a step.
    pub step_index: u8,
    /// Fraction done, `0.0..=0.999`.
    pub progress: f32,
    /// Whole seconds left in the cycle.
    pub seconds_remaining: u32,
    /// Which pass of the five steps this is (the firmware can run them more
    /// than once; a step number that goes backwards starts a new cycle).
    pub cycle: u8,
}

/// Descale step tracker — Decenza's `m_descaleTimer` / `m_descaleStepStartMs`
/// / `m_descaleCycle` as a sans-IO struct fed state notifications and read at
/// any timestamp.
#[derive(Debug, Clone, Default)]
pub struct DescaleTracker {
    /// When the machine entered Descale; `None` outside a descale.
    started: Option<Duration>,
    /// When the current step began.
    step_started: Duration,
    /// Pass counter, from 1.
    cycle: u8,
    /// The descale was already under way when first seen, and no step has
    /// begun since: how far into its step it was isn't known.
    joined: bool,
    /// Seconds of the schedule done when the machine last left a step: at
    /// least, at most. They differ only for a `joined` step.
    reached: (f32, f32),
}

/// How a descale ended ([`DescaleTracker::ending`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescaleEnding {
    /// It ran its schedule.
    Complete,
    /// It ended well short of the schedule: someone stopped it.
    StoppedEarly,
    /// It was joined too late to tell.
    Unknown,
}

/// The share of the schedule a descale must have run to count as complete.
/// Every descale takes the same time, so one that ends well short of it was
/// stopped (Decenza `755c72da`). The margin (72 s) only allows for a step
/// running a little short.
const COMPLETE_FRACTION: f32 = 0.9;

impl DescaleTracker {
    /// How the descale that just ended did. Only a machine seen leaving
    /// Descale says so; a dropped link doesn't.
    #[must_use]
    pub fn ending(&self) -> DescaleEnding {
        let enough = f32::from(DESCALE_TOTAL_SECONDS) * COMPLETE_FRACTION;
        let (least, most) = self.reached;
        if least >= enough {
            DescaleEnding::Complete
        } else if most < enough {
            DescaleEnding::StoppedEarly
        } else {
            DescaleEnding::Unknown
        }
    }

    /// The machine left `substate` at `now`: note how far the schedule got.
    fn leave_step(&mut self, substate: SubState, now: Duration) {
        let Some(position) = step_position(substate) else {
            return;
        };
        let before = f32::from(seconds_before(position));
        let step_seconds = f32::from(DESCALE_SCHEDULE[position].1);
        let elapsed = now
            .saturating_sub(self.step_started)
            .as_secs_f32()
            .min(step_seconds);
        let most = if self.joined { step_seconds } else { elapsed };
        self.reached = (before + elapsed, before + most);
    }

    /// Fold one state transition (`prev` → `next`) observed at `now`. `prev`
    /// is `None` for a link's first state: a descale then is one already
    /// under way.
    pub fn on_state(&mut self, prev: Option<StateInfo>, next: StateInfo, now: Duration) {
        let prev_state = prev.map(|p| p.state);
        if self.started.is_some()
            && let Some(prev) = prev
            && prev.state == MachineState::Descale
            && prev != next
        {
            self.leave_step(prev.substate, now);
        }
        if next.state == MachineState::Descale {
            if prev_state != Some(MachineState::Descale) {
                self.started = Some(now);
                self.step_started = now;
                self.cycle = 1;
                self.joined = prev.is_none();
                let most = if self.joined {
                    DESCALE_TOTAL_SECONDS
                } else {
                    0
                };
                self.reached = (0.0, f32::from(most));
            } else if let Some(prev) = prev
                && prev.substate != next.substate
                && self.started.is_some()
            {
                // Only a step-to-step move that does not advance counts as a
                // new cycle; the drop to Ready at the end is an ending.
                let wrapped = matches!(
                    (step_position(prev.substate), step_position(next.substate)),
                    (Some(from), Some(to)) if to <= from
                );
                if wrapped {
                    self.cycle = self.cycle.saturating_add(1);
                }
                self.step_started = now;
                self.joined &= step_position(next.substate).is_none();
            }
        } else {
            self.started = None;
        }
    }

    /// Progress at `now` for the machine's `current` state, or `None` when
    /// not descaling.
    #[must_use]
    pub fn progress(&self, current: StateInfo, now: Duration) -> Option<DescaleProgress> {
        self.started?;
        if current.state != MachineState::Descale {
            return None;
        }
        let Some(position) = step_position(current.substate) else {
            // Descale/Ready at the very start or end: no progress, rather
            // than a stale figure.
            return Some(DescaleProgress {
                step_index: 0,
                progress: 0.0,
                seconds_remaining: 0,
                cycle: self.cycle,
            });
        };
        let step_seconds = DESCALE_SCHEDULE[position].1;
        let step_elapsed = now
            .saturating_sub(self.step_started)
            .as_secs_f32()
            .clamp(0.0, f32::from(step_seconds));
        let done = f32::from(seconds_before(position)) + step_elapsed;
        let total = f32::from(DESCALE_TOTAL_SECONDS);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let seconds_remaining = (total - done).round().max(0.0) as u32;
        #[allow(clippy::cast_possible_truncation)]
        let step_index = (position + 1) as u8;
        Some(DescaleProgress {
            step_index,
            progress: (done / total).clamp(0.0, PROGRESS_CAP),
            seconds_remaining,
            cycle: self.cycle,
        })
    }
}

/// Where a maintenance cycle the core is following stands — carried by
/// `Event::MaintenanceProgress`.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaintenancePhase {
    /// Old firmware, machine heating: the 1 °C profile is uploading and the
    /// request is held until that upload has completed AND the machine
    /// reports it has left preheat.
    WaitingForPreheat,
    /// The held request has been sent; waiting for the machine to enter the
    /// state.
    Requested,
    /// The machine is in the maintenance state.
    Running,
    /// The machine left the maintenance state: a descale after its full
    /// schedule, any other cycle whenever it did (only a descale has a known
    /// length).
    Finished,
    /// Cancelled by the user or by another state request, dropped by a DE1
    /// link drop before it began, or a descale stopped early at the machine.
    Cancelled,
    /// It was running, and the core can't tell whether it finished: the DE1
    /// link dropped, or Crema connected too late in a descale to know.
    Ended,
    /// The 1 °C cold-maintenance profile did not load (its upload failed,
    /// was cancelled, or another upload replaced it), so the held request
    /// was never sent: running the cycle on the brew profile is what the
    /// workaround exists to prevent. The user can start it again. Why is in
    /// the event's [`MaintenanceFailure`].
    Failed,
}

/// Why a held cold-maintenance request ended [`MaintenancePhase::Failed`] —
/// carried by `Event::MaintenanceProgress` so the shells can say what
/// happened.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaintenanceFailure {
    /// The 1 °C profile's upload failed or was cancelled.
    ColdProfileNotLoaded,
    /// Another upload (the user picked a profile or started a shot) replaced
    /// the 1 °C profile before the cycle could start (while the machine was
    /// still heating, or while the cold profile was still loading).
    ProfileReplaced,
}

#[cfg(test)]
mod tests {

    /// AC-F16.4 (domain): Idle or Sleep only; unknown fails closed; the
    /// bridges' by-name face agrees.
    #[test]
    fn f16_4_maintenance_requests_need_idle_or_sleep() {
        assert!(maintenance_request_allowed(Some(MachineState::Idle)));
        assert!(maintenance_request_allowed(Some(MachineState::Sleep)));
        for state in [
            MachineState::Espresso,
            MachineState::Steam,
            MachineState::Descale,
        ] {
            assert!(!maintenance_request_allowed(Some(state)), "{state:?}");
        }
        assert!(!maintenance_request_allowed(None));
        assert!(maintenance_request_allowed_by_name(Some("Idle")));
        assert!(maintenance_request_allowed_by_name(Some("Sleep")));
        assert!(!maintenance_request_allowed_by_name(Some("Espresso")));
        assert!(!maintenance_request_allowed_by_name(Some("nonsense")));
        assert!(!maintenance_request_allowed_by_name(None));
        assert!(is_run_now_state(MachineState::SteamRinse));
        assert!(!is_run_now_state(MachineState::Steam));
    }
    use super::*;

    fn info(state: MachineState, substate: SubState) -> StateInfo {
        StateInfo { state, substate }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn firmware_gate_1355_old_1356_new_unknown_old() {
        assert!(firmware_drops_cold_requests(Some(1355)));
        assert!(!firmware_drops_cold_requests(Some(1356)));
        assert!(!firmware_drops_cold_requests(Some(1358)));
        assert!(firmware_drops_cold_requests(None));
    }

    #[test]
    fn workaround_needs_maintenance_ghc_and_heating() {
        let heating = Some(info(MachineState::Idle, SubState::Heating));
        assert!(needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            Some(3),
            heating
        ));
        assert!(needs_cold_workaround(
            MachineState::AirPurge,
            None,
            Some(1),
            heating
        ));
        // ≥ 1356 → plain.
        assert!(!needs_cold_workaround(
            MachineState::Clean,
            Some(1356),
            Some(3),
            heating
        ));
        // Not a maintenance state.
        assert!(!needs_cold_workaround(
            MachineState::Espresso,
            Some(1355),
            Some(3),
            heating
        ));
        // Headless → plain.
        assert!(!needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            Some(0),
            heating
        ));
        // Only the low byte counts (de1app Data0, Decenza d[4]): a high byte
        // alone is still headless, a low byte with high bits set is fitted.
        for word in [0x100, 0x0100_0000, 0x8000_0000] {
            assert!(
                !needs_cold_workaround(MachineState::Descale, Some(1355), Some(word), heating),
                "{word:#x}"
            );
        }
        assert!(needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            Some(0x8000_0003),
            heating
        ));
        // Warm machine.
        assert!(!needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            Some(3),
            Some(info(MachineState::Idle, SubState::Ready))
        ));
        // Busy counts as heating.
        assert!(needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            Some(3),
            Some(info(MachineState::Busy, SubState::Ready))
        ));
    }

    #[test]
    fn unread_ghc_counts_as_fitted() {
        // Decenza d5f405fb: a request that beats the GHC_INFO read must still
        // take the cold path on old firmware, or the firmware drops it.
        let heating = Some(info(MachineState::Idle, SubState::Heating));
        for requested in [
            MachineState::Descale,
            MachineState::Clean,
            MachineState::AirPurge,
        ] {
            assert!(
                needs_cold_workaround(requested, Some(1355), None, heating),
                "{requested:?}"
            );
            assert!(
                needs_cold_workaround(requested, None, None, heating),
                "{requested:?}"
            );
        }
        // Still plain on new firmware, on a warm machine, and once the read
        // says headless.
        assert!(!needs_cold_workaround(
            MachineState::Descale,
            Some(1356),
            None,
            heating
        ));
        assert!(!needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            None,
            Some(info(MachineState::Idle, SubState::Ready))
        ));
        assert!(!needs_cold_workaround(
            MachineState::Descale,
            Some(1355),
            Some(0),
            heating
        ));
    }

    #[test]
    fn cold_profile_is_one_frame_at_one_degree_with_no_tank_target() {
        let profile = cold_maintenance_profile();
        assert_eq!(profile.steps.len(), 1);
        assert!((profile.steps[0].temperature_c - 1.0).abs() < f32::EPSILON);
        assert!((profile.steps[0].duration_seconds - 1.0).abs() < f32::EPSILON);
        assert!(profile.tank_temperature.abs() < f32::EPSILON);
        assert!(profile.assemble().is_ok());
    }

    #[test]
    fn schedule_totals_720_seconds() {
        assert_eq!(DESCALE_TOTAL_SECONDS, 720);
    }

    #[test]
    fn progress_follows_the_schedule_and_resyncs_at_boundaries() {
        let mut t = DescaleTracker::default();
        let idle = info(MachineState::Idle, SubState::Ready);
        let s1 = info(MachineState::Descale, SubState::DescaleInit);
        t.on_state(Some(idle), s1, secs(100));
        let p = t.progress(s1, secs(115)).unwrap();
        assert_eq!(p.step_index, 1);
        assert_eq!(p.seconds_remaining, 705);
        // Clamped to the step's 30 s even if the boundary is late.
        assert_eq!(t.progress(s1, secs(200)).unwrap().seconds_remaining, 690);
        // Boundary into DescaleSteam resyncs: 300 s done before it.
        let s5 = info(MachineState::Descale, SubState::DescaleSteam);
        t.on_state(Some(s1), s5, secs(400));
        let p = t.progress(s5, secs(400)).unwrap();
        assert_eq!(p.step_index, 5);
        assert_eq!(p.seconds_remaining, 420);
        // Capped below 1.0 at the end of the last step.
        let p = t.progress(s5, secs(10_000)).unwrap();
        assert!(p.progress < 1.0 && p.progress >= 0.999 - f32::EPSILON);
        assert_eq!(p.seconds_remaining, 0);
        assert_eq!(p.cycle, 1);
        // Steam back to FillGroup = a new cycle.
        let s2 = info(MachineState::Descale, SubState::DescaleFillGroup);
        t.on_state(Some(s5), s2, secs(10_001));
        assert_eq!(t.progress(s2, secs(10_001)).unwrap().cycle, 2);
        // Leaving Descale ends tracking.
        t.on_state(Some(s2), idle, secs(10_002));
        assert!(t.progress(idle, secs(10_002)).is_none());
    }

    const STEPS: [SubState; 5] = [
        SubState::DescaleInit,
        SubState::DescaleFillGroup,
        SubState::DescaleReturn,
        SubState::DescaleGroup,
        SubState::DescaleSteam,
    ];

    /// A descale first seen in step `from` (`prev` before it), following the
    /// schedule from second 0 there and leaving `left` seconds into the last
    /// step it reaches, `to`.
    fn ending(prev: Option<StateInfo>, from: usize, to: usize, left: u64) -> DescaleEnding {
        let mut t = DescaleTracker::default();
        let mut now = 100;
        let mut prev = prev;
        for (i, &substate) in STEPS.iter().enumerate().take(to + 1).skip(from) {
            let next = info(MachineState::Descale, substate);
            t.on_state(prev, next, secs(now));
            prev = Some(next);
            now += if i == to {
                left
            } else {
                u64::from(DESCALE_SCHEDULE[i].1)
            };
        }
        // The DE1 shows Ready before it leaves Descale.
        let ready = info(MachineState::Descale, SubState::Ready);
        t.on_state(prev, ready, secs(now));
        t.on_state(
            Some(ready),
            info(MachineState::Idle, SubState::Ready),
            secs(now + 1),
        );
        t.ending()
    }

    #[test]
    fn a_descale_well_short_of_its_schedule_was_stopped() {
        let idle = Some(info(MachineState::Idle, SubState::Ready));
        assert_eq!(ending(idle, 0, 4, 420), DescaleEnding::Complete);
        // 90 % of 720 s is 648 s: 348 s into the last step.
        assert_eq!(ending(idle, 0, 4, 348), DescaleEnding::Complete);
        assert_eq!(ending(idle, 0, 4, 347), DescaleEnding::StoppedEarly);
        assert_eq!(ending(idle, 0, 0, 5), DescaleEnding::StoppedEarly);
        assert_eq!(ending(idle, 0, 3, 9_000), DescaleEnding::StoppedEarly);
    }

    #[test]
    fn a_descale_joined_under_way_is_only_judged_when_it_can_be() {
        // Joined in the last step: it may have just begun or be nearly done.
        assert_eq!(ending(None, 4, 4, 5), DescaleEnding::Unknown);
        assert_eq!(ending(None, 4, 4, 348), DescaleEnding::Complete);
        // Any earlier step leaves it short, however far in it was.
        assert_eq!(ending(None, 3, 3, 5), DescaleEnding::StoppedEarly);
        // A step seen to begin puts it back on the schedule.
        assert_eq!(ending(None, 3, 4, 420), DescaleEnding::Complete);
        assert_eq!(ending(None, 3, 4, 20), DescaleEnding::StoppedEarly);
        // Joined between steps, as it ends.
        let mut t = DescaleTracker::default();
        let ready = info(MachineState::Descale, SubState::Ready);
        t.on_state(None, ready, secs(1));
        t.on_state(
            Some(ready),
            info(MachineState::Idle, SubState::Ready),
            secs(2),
        );
        assert_eq!(t.ending(), DescaleEnding::Unknown);
    }
}
