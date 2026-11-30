//! Scheduled wake and sleep — the orchestrator half of
//! [`de1_domain::wake_schedule`], whose module docs carry the rules, the
//! Bengle registers and the reference-app sources.
//!
//! - **A Bengle** gets the schedule as firmware wake windows, and keeps it
//!   with Crema closed. A push goes out only while the machine is Idle or
//!   asleep, so it never queues ahead of a user's Stop; it counts as landed
//!   once the shell reports every write delivered
//!   ([`CremaCore::on_mmr_write_result`]), and a failed one is rewritten whole
//!   after 2 s, up to 3 times (decaid `presence_controller.dart:353-382`).
//!   An unchanged table is not pushed again (`:396-401`). The clock is
//!   re-sent every 30 minutes.
//! - **Every machine** is also driven from [`CremaCore::schedule_tick`], which
//!   the shells call while Crema runs (with their idle-sleep tick): open, or
//!   on Android kept connected in the background while plugged in. A wake
//!   writes SchedIdle (Idle below firmware 1293) to a
//!   sleeping machine, as de1app does (`de1plus/machine.tcl:1243-1258`) and
//!   decaid (`presence_controller.dart:515`); it never pushes or changes the
//!   profile, so the user's selection stays. A wake always ends in sleep
//!   (decision B1-sleep): 30 minutes after the machine's last use, or after
//!   the wake if it isn't used, and by 2 hours after it at most, both set per
//!   wake. A sleep writes Sleep to an idle machine with nothing in progress.
//!   Both wait out a busy or unreachable machine within the grace.
//!
//! Only an authoritative core runs it, like the idle sleep.

use std::time::Duration;

use de1_domain::wake_schedule::{
    MachineSchedule, SCHEDULE_GRACE_MS, ScheduleAction, firmware_wake_windows, seconds_since_sunday,
};
use de1_protocol::{MachineState, MmrRegister, is_bengle_model};

use crate::machine_requests::Initiator;
use crate::{CoreOutput, CremaCore, Event, mmr_write_command};

/// How often the Bengle's clock is re-sent (de1app `machine_clock_resync`,
/// `de1plus/de1_comms.tcl:1476-1484`: every 30 minutes).
pub(crate) const MACHINE_CLOCK_RESYNC: Duration = Duration::from_secs(30 * 60);

/// Pushes before giving up until the schedule or the link changes (decaid
/// `_maxFirmwareSyncAttempts`, `presence_controller.dart:353`).
pub(crate) const BENGLE_PUSH_ATTEMPTS: u8 = 3;

/// The wait before rewriting a failed push (decaid `_firmwareSyncRetryDelay`,
/// `presence_controller.dart:355`).
pub(crate) const BENGLE_PUSH_RETRY: Duration = Duration::from_secs(2);

/// A push whose writes the shell hasn't answered in this long counts as
/// failed.
pub(crate) const BENGLE_PUSH_TIMEOUT: Duration = Duration::from_secs(10);

/// The first firmware whose scheduled wake (`SchedIdle`) works (de1app
/// `machine.tcl:1248-1251`).
pub(crate) const SCHED_IDLE_MIN_FIRMWARE: u32 = 1293;

/// The schedule registers, by address.
const SCHEDULE_REGISTERS: [MmrRegister; 3] = [
    MmrRegister::SetLocalTimeOfWeek,
    MmrRegister::ScheduleEntry,
    MmrRegister::ScheduleControl,
];

/// A Bengle push in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlight {
    /// The packed windows it writes.
    windows: Vec<u32>,
    /// Writes not yet answered.
    pending: u32,
    /// One of them failed.
    failed: bool,
    /// When it went out.
    sent_at: Duration,
}

/// What this link's Bengle holds of the schedule. A new link (a core reset)
/// starts from nothing known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BengleScheduleSync {
    /// The packed windows the Bengle confirmed holding.
    confirmed: Option<Vec<u32>>,
    /// A push in flight.
    in_flight: Option<InFlight>,
    /// Failed pushes of the windows wanted now.
    attempts: u8,
    /// No push before this.
    retry_at: Option<Duration>,
    /// When the clock last landed.
    clock_synced_at: Option<Duration>,
    /// Clock-only writes not yet answered.
    clock_pending: u32,
    /// When the last clock-only write went out.
    clock_sent_at: Option<Duration>,
}

impl CremaCore {
    /// Set the user's schedule at local wall-clock `local_ms` (Unix ms plus
    /// the zone's offset). Times already past never fire; a Bengle gets its
    /// windows as soon as it is idle.
    ///
    /// The same schedule again is a no-op: the shells re-push it with every
    /// settings push (start-up, a reconnect, a restore), and a wake waiting
    /// out a reconnect must not be dropped by it.
    pub fn set_machine_schedule(&mut self, schedule: MachineSchedule, local_ms: i64) -> CoreOutput {
        if self.schedule == schedule {
            return CoreOutput::default();
        }
        self.schedule_runner.rebase(local_ms);
        self.schedule_pending_wake_until = None;
        self.schedule_pending_sleep_until = None;
        self.schedule = schedule;
        // New windows get their own attempts.
        self.bengle_schedule.attempts = 0;
        self.bengle_schedule.retry_at = None;
        let mut out = CoreOutput::default();
        self.maybe_push_bengle_schedule(local_ms, &mut out);
        self.gate_read_only(out)
    }

    /// [`set_machine_schedule`](Self::set_machine_schedule) from JSON. An
    /// unparseable schedule yields one [`Event::DecodeError`].
    pub fn set_machine_schedule_json(&mut self, schedule_json: &str, local_ms: i64) -> CoreOutput {
        match serde_json::from_str::<MachineSchedule>(schedule_json) {
            Ok(s) => self.set_machine_schedule(s, local_ms),
            Err(e) => {
                let mut out = CoreOutput::default();
                out.events.push(Event::DecodeError {
                    message: format!("machine schedule JSON parse failed: {e}"),
                });
                out
            }
        }
    }

    /// Run the schedule at local wall-clock `local_ms` and the core's clock
    /// `now`: a due wake or sleep, the keep-awake window, and the Bengle push
    /// and clock re-sync. Empty on a read-only mirror.
    pub fn schedule_tick(&mut self, local_ms: i64, now: Duration) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.read_only {
            return out;
        }
        self.clock = self.clock.max(now);
        let to_local = |at: Duration| {
            local_ms - i64::try_from(now.saturating_sub(at).as_millis()).unwrap_or(0)
        };
        if let Some(end) = self.schedule_shot_ended.take() {
            self.schedule_runner.shot_ended(to_local(end));
        }
        if let Some(at) = self.schedule_activity_at.take() {
            self.schedule_runner.activity(to_local(at));
        }
        let mono_ms = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        if let Some(action) = self.schedule_runner.tick(&self.schedule, local_ms, mono_ms) {
            out.events.push(Event::ScheduleDue { action });
            match action {
                ScheduleAction::Wake => {
                    self.schedule_pending_sleep_until = None;
                    self.schedule_pending_wake_until = Some(local_ms + SCHEDULE_GRACE_MS);
                }
                ScheduleAction::Sleep => {
                    self.schedule_pending_wake_until = None;
                    self.schedule_pending_sleep_until = Some(local_ms + SCHEDULE_GRACE_MS);
                }
            }
        }
        self.schedule_wake_if_due(local_ms, &mut out);
        self.schedule_sleep_if_due(local_ms, &mut out);
        self.bengle_push_timeout();
        self.maybe_push_bengle_schedule(local_ms, &mut out);
        self.maybe_resync_bengle_clock(local_ms, &mut out);
        out
    }

    /// A wake waiting for the link or the machine's state goes out once it
    /// can, within the grace.
    fn schedule_wake_if_due(&mut self, local_ms: i64, out: &mut CoreOutput) {
        let Some(until) = self.schedule_pending_wake_until else {
            return;
        };
        if local_ms > until {
            self.schedule_pending_wake_until = None;
            return;
        }
        let Some(state) = self.last_state.map(|info| info.state) else {
            return;
        };
        if !self.idle_sleep.link_ready() || self.firmware_locks_writes() {
            return;
        }
        self.schedule_pending_wake_until = None;
        // SchedIdle from firmware 1293 (de1app `machine.tcl:1248-1254`; decaid
        // `presence_controller.dart:515`): a scheduled wake, not a user's.
        let target = if self
            .de1_firmware_build
            .is_some_and(|b| b >= SCHED_IDLE_MIN_FIRMWARE)
        {
            MachineState::SchedIdle
        } else {
            MachineState::Idle
        };
        if matches!(state, MachineState::Sleep | MachineState::GoingToSleep)
            && self.request_state(target, Initiator::Core, out)
        {
            out.events.push(Event::ScheduleWoke);
        }
    }

    /// A due sleep goes out once the machine is idle with nothing in
    /// progress, within the grace.
    fn schedule_sleep_if_due(&mut self, local_ms: i64, out: &mut CoreOutput) {
        let Some(until) = self.schedule_pending_sleep_until else {
            return;
        };
        if local_ms > until {
            self.schedule_pending_sleep_until = None;
            return;
        }
        let idle = matches!(
            self.last_state.map(|info| info.state),
            Some(MachineState::Idle | MachineState::SchedIdle)
        );
        if !idle
            || !self.idle_sleep.link_ready()
            || self.idle_sleep_busy()
            || self.firmware_locks_writes()
        {
            return;
        }
        self.schedule_pending_sleep_until = None;
        if self.request_state(MachineState::Sleep, Initiator::Core, out) {
            out.events.push(Event::ScheduleSlept);
        }
    }

    /// A shot ended at the core's `now`: the after-shot sleep counts from it.
    pub(crate) fn schedule_on_shot_ended(&mut self, now: Duration) {
        self.schedule_shot_ended = Some(now);
    }

    /// A machine state report: entering or leaving anything but idle or
    /// asleep is someone using the machine, so a pending after-shot sleep
    /// starts over.
    pub(crate) fn schedule_on_machine_state(
        &mut self,
        prev: Option<MachineState>,
        state: MachineState,
        now: Duration,
    ) {
        let resting = |s: MachineState| {
            matches!(
                s,
                MachineState::Idle
                    | MachineState::SchedIdle
                    | MachineState::Sleep
                    | MachineState::GoingToSleep
            )
        };
        if !resting(state) || prev.is_some_and(|p| !resting(p)) {
            self.schedule_activity_at = Some(now);
        }
    }

    /// A known Bengle on a ready link.
    fn bengle_link_ready(&self) -> bool {
        self.de1_machine_model.is_some_and(is_bengle_model) && self.idle_sleep.link_ready()
    }

    /// The machine is idle or asleep: a schedule write can't queue ahead of
    /// anything the user does.
    fn bengle_idle(&self) -> bool {
        matches!(
            self.last_state.map(|info| info.state),
            Some(
                MachineState::Idle
                    | MachineState::SchedIdle
                    | MachineState::Sleep
                    | MachineState::GoingToSleep
            )
        )
    }

    /// The shell's answer for one MMR write it sent (`data` as the core
    /// emitted it, `ok` = delivered). Only the schedule registers are
    /// tracked: a push lands when all its writes did, and fails if any
    /// didn't.
    pub fn on_mmr_write_result(&mut self, data: &[u8], ok: bool) -> CoreOutput {
        let Some(address) = data
            .get(1..4)
            .map(|a| u32::from_be_bytes([0, a[0], a[1], a[2]]))
        else {
            return CoreOutput::default();
        };
        if !SCHEDULE_REGISTERS.iter().any(|r| r.address() == address) {
            return CoreOutput::default();
        }
        let now = self.clock;
        let sync = &mut self.bengle_schedule;
        if let Some(flight) = sync.in_flight.as_mut() {
            flight.pending = flight.pending.saturating_sub(1);
            flight.failed |= !ok;
            if flight.pending == 0 {
                let flight = sync.in_flight.take().expect("checked above");
                if flight.failed {
                    sync.attempts = sync.attempts.saturating_add(1);
                    sync.retry_at = Some(now + BENGLE_PUSH_RETRY);
                } else {
                    sync.confirmed = Some(flight.windows);
                    sync.attempts = 0;
                    sync.retry_at = None;
                    sync.clock_synced_at = Some(now);
                }
            }
        } else if sync.clock_pending > 0 {
            sync.clock_pending -= 1;
            if ok {
                sync.clock_synced_at = Some(now);
            }
        }
        CoreOutput::default()
    }

    /// A push the shell never answered counts as failed.
    fn bengle_push_timeout(&mut self) {
        let now = self.clock;
        let sync = &mut self.bengle_schedule;
        if sync
            .in_flight
            .as_ref()
            .is_some_and(|f| now.saturating_sub(f.sent_at) >= BENGLE_PUSH_TIMEOUT)
        {
            sync.in_flight = None;
            sync.attempts = sync.attempts.saturating_add(1);
            sync.retry_at = Some(now + BENGLE_PUSH_RETRY);
        }
        if sync.clock_pending > 0
            && sync
                .clock_sent_at
                .is_some_and(|at| now.saturating_sub(at) >= BENGLE_PUSH_TIMEOUT)
        {
            sync.clock_pending = 0;
        }
    }

    /// Push the schedule to an idle Bengle when it doesn't hold it yet, as
    /// decaid `pushFirmwareWakeSchedule` (`wake_schedule_capability.dart:11-26`)
    /// and de1app `set_wake_schedule` (`de1_comms.tcl:1502-1548`) do:
    /// `ScheduleControl = 0` (clear and disable), the clock, one
    /// `ScheduleEntry` per window, then `ScheduleControl = 1` when there is
    /// any. A retry rewrites the whole table.
    fn maybe_push_bengle_schedule(&mut self, local_ms: i64, out: &mut CoreOutput) {
        if !self.bengle_link_ready() || !self.bengle_idle() || self.firmware_locks_writes() {
            return;
        }
        let windows: Vec<u32> = firmware_wake_windows(&self.schedule)
            .iter()
            .map(|w| w.pack())
            .collect();
        let now = self.clock;
        let sync = &self.bengle_schedule;
        if sync.in_flight.is_some()
            || sync.confirmed.as_ref() == Some(&windows)
            || sync.attempts >= BENGLE_PUSH_ATTEMPTS
            || sync.retry_at.is_some_and(|at| now < at)
        {
            return;
        }
        let mut writes = vec![
            mmr_write_command(MmrRegister::ScheduleControl, 0, 4),
            mmr_write_command(
                MmrRegister::SetLocalTimeOfWeek,
                seconds_since_sunday(local_ms),
                4,
            ),
        ];
        writes.extend(
            windows
                .iter()
                .map(|w| mmr_write_command(MmrRegister::ScheduleEntry, *w, 4)),
        );
        if !windows.is_empty() {
            writes.push(mmr_write_command(MmrRegister::ScheduleControl, 1, 4));
        }
        let pending = u32::try_from(writes.len()).unwrap_or(u32::MAX);
        for w in writes {
            out.commands.extend(w.commands);
        }
        self.bengle_schedule.in_flight = Some(InFlight {
            windows,
            pending,
            failed: false,
            sent_at: now,
        });
    }

    /// Re-send the clock to an idle Bengle every 30 minutes, once its table
    /// landed (de1app `machine_clock_resync`, `de1_comms.tcl:1476-1484`).
    fn maybe_resync_bengle_clock(&mut self, local_ms: i64, out: &mut CoreOutput) {
        let now = self.clock;
        let sync = &self.bengle_schedule;
        if !self.bengle_link_ready()
            || !self.bengle_idle()
            || self.firmware_locks_writes()
            || sync.confirmed.is_none()
            || sync.in_flight.is_some()
            || sync.clock_pending > 0
            || sync
                .clock_synced_at
                .is_some_and(|at| now.saturating_sub(at) < MACHINE_CLOCK_RESYNC)
        {
            return;
        }
        out.commands.extend(
            mmr_write_command(
                MmrRegister::SetLocalTimeOfWeek,
                seconds_since_sunday(local_ms),
                4,
            )
            .commands,
        );
        self.bengle_schedule.clock_pending = 1;
        self.bengle_schedule.clock_sent_at = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use de1_domain::wake_schedule::{MachineSchedule, SleepTime, WakeTime};

    use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

    /// Monday 2026-11-30 00:00, local.
    const MONDAY: i64 = 1_795_996_800_000;
    const H: i64 = 3_600_000;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn schedule() -> MachineSchedule {
        MachineSchedule {
            enabled: true,
            wakes: vec![WakeTime {
                hour: 7,
                minute: 0,
                days: vec![1],
                enabled: true,
                keep_awake_min: Some(30),
                sleep_after_use_min: None,
                sleep_cap_min: None,
            }],
            sleeps: vec![SleepTime {
                hour: 22,
                minute: 0,
                days: vec![],
                enabled: true,
            }],
            sleep_after_shot_min: None,
        }
    }

    fn state_writes(out: &CoreOutput) -> Vec<Vec<u8>> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1RequestedState,
                    data,
                } => Some(data.clone()),
                _ => None,
            })
            .collect()
    }

    fn mmr_frames(out: &CoreOutput) -> Vec<Vec<u8>> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrWrite,
                    data,
                } => Some(data.clone()),
                _ => None,
            })
            .collect()
    }

    fn mmr_writes(out: &CoreOutput) -> Vec<(u32, u32)> {
        mmr_frames(out)
            .iter()
            .map(|data| {
                let addr = u32::from_be_bytes([0, data[1], data[2], data[3]]);
                let v = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
                (addr, v)
            })
            .collect()
    }

    /// Answer every MMR write in `out`, all `ok`, or failing the `fail`th.
    fn answer(core: &mut CremaCore, out: &CoreOutput, fail: Option<usize>) {
        for (i, f) in mmr_frames(out).iter().enumerate() {
            core.on_mmr_write_result(f, fail != Some(i));
        }
    }

    /// A core on a ready link with the machine in `state` (`[state, substate]`).
    fn linked(state: u8) -> CremaCore {
        let mut core = CremaCore::new();
        core.idle_sleep(
            de1_domain::idle_sleep::IdleSleepInput::Link { ready: true },
            0,
        );
        core.on_notification(Source::De1State, &[state, 0], 10);
        core
    }

    fn bengle(state: u8) -> CremaCore {
        let mut core = linked(state);
        core.de1_machine_model = Some(128);
        core
    }

    #[test]
    fn a_wake_time_wakes_a_sleeping_machine_once_and_leaves_the_profile() {
        let mut core = linked(0); // Sleep
        core.set_machine_schedule(schedule(), MONDAY);
        assert!(state_writes(&core.schedule_tick(MONDAY + 7 * H - 1000, secs(1))).is_empty());
        let out = core.schedule_tick(MONDAY + 7 * H + 1000, secs(2));
        assert_eq!(state_writes(&out).len(), 1, "one state write");
        assert!(out.events.contains(&Event::ScheduleWoke));
        assert!(
            out.commands.iter().all(|c| !matches!(
                c,
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileFrame | WriteTarget::De1ProfileHeader,
                    ..
                }
            )),
            "no profile push"
        );
        assert!(state_writes(&core.schedule_tick(MONDAY + 7 * H + 60_000, secs(3))).is_empty());
    }

    /// de1app `machine.tcl:1248-1254`: SchedIdle from firmware 1293, Idle
    /// below.
    #[test]
    fn the_wake_is_sched_idle_from_firmware_1293() {
        let wake_byte = |build: Option<u32>| {
            let mut core = linked(0);
            core.de1_firmware_build = build;
            core.set_machine_schedule(schedule(), MONDAY);
            state_writes(&core.schedule_tick(MONDAY + 7 * H + 1000, secs(2)))[0][0]
        };
        let sched_idle = de1_protocol::MachineState::SchedIdle as u8;
        let idle = de1_protocol::MachineState::Idle as u8;
        assert_eq!(wake_byte(Some(1293)), sched_idle);
        assert_eq!(wake_byte(Some(1352)), sched_idle);
        assert_eq!(wake_byte(Some(1292)), idle);
        assert_eq!(wake_byte(None), idle);
    }

    /// B1-sleep through the core: a classic wake with no use sleeps the
    /// machine 30 minutes later, whatever the Bengle window length.
    #[test]
    fn a_classic_wake_sleeps_30_minutes_after_if_unused() {
        let mut core = linked(0);
        let mut s = schedule();
        s.wakes[0].keep_awake_min = None; // the Bengle window: 4 h
        s.sleeps.clear();
        core.set_machine_schedule(s, MONDAY);
        core.schedule_tick(MONDAY + 7 * H + 1000, secs(2));
        core.on_notification(Source::De1State, &[2, 0], 3_000); // awake
        assert!(
            state_writes(&core.schedule_tick(MONDAY + 7 * H + 29 * 60_000, secs(1740))).is_empty()
        );
        let out = core.schedule_tick(MONDAY + 7 * H + 30 * 60_000, secs(1800));
        assert_eq!(state_writes(&out).len(), 1);
        assert!(out.events.contains(&Event::ScheduleSlept));
    }

    /// A 22:00 sleep during a shot sleeps once the machine is idle again.
    #[test]
    fn a_sleep_blocked_by_a_shot_goes_out_when_it_ends() {
        let mut core = linked(4); // Espresso
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 22 * H + 1000, secs(1));
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::ScheduleDue { .. }))
        );
        assert!(state_writes(&out).is_empty(), "not during the shot");
        core.on_notification(Source::De1State, &[2, 0], 100_000);
        core.post_shot_settle = None;
        let out = core.schedule_tick(MONDAY + 22 * H + 4 * 60_000, secs(240));
        assert_eq!(state_writes(&out).len(), 1);
        assert!(out.events.contains(&Event::ScheduleSlept));
        // Past the grace it is dropped.
        let mut late = linked(4);
        late.set_machine_schedule(schedule(), MONDAY);
        late.schedule_tick(MONDAY + 22 * H + 1000, secs(1));
        late.on_notification(Source::De1State, &[2, 0], 100_000);
        late.post_shot_settle = None;
        assert!(
            state_writes(&late.schedule_tick(MONDAY + 22 * H + 11 * 60_000, secs(660))).is_empty()
        );
    }

    #[test]
    fn a_mirror_never_acts() {
        let mut core = linked(0);
        core.set_read_only(true);
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 7 * H + 1000, secs(1));
        assert!(out.commands.is_empty());
    }

    /// The push order and values decaid's `bengle_wake_schedule_test.dart`
    /// checks: clear, clock, each entry, enable. Landed once every write is
    /// answered; an unchanged table isn't pushed again.
    #[test]
    fn a_bengle_gets_clear_clock_entries_enable() {
        let mut core = bengle(2);
        let out = core.set_machine_schedule(schedule(), MONDAY + 8 * H + 30 * 60_000);
        let sow = 86_400 + 8 * 3600 + 30 * 60;
        // The 07:00 window runs 30 min (its keep-awake), every day's 22:00
        // sleep coming later.
        assert_eq!(
            mmr_writes(&out),
            vec![
                (0x80_38C8, 0),
                (0x80_38C0, sow),
                (0x80_38C4, (1 << 22) | (420 << 11) | 450),
                (0x80_38C8, 1),
            ]
        );
        answer(&mut core, &out, None);
        assert!(
            mmr_writes(&core.schedule_tick(MONDAY + 9 * H, secs(5))).is_empty(),
            "held"
        );
        // A classic DE1 gets no window writes.
        let mut classic = linked(2);
        classic.de1_machine_model = Some(1);
        assert!(mmr_writes(&classic.set_machine_schedule(schedule(), MONDAY)).is_empty());
        // Off: cleared and left disabled.
        let mut off = schedule();
        off.enabled = false;
        assert_eq!(
            mmr_writes(&core.set_machine_schedule(off, MONDAY)),
            vec![(0x80_38C8, 0), (0x80_38C0, 86_400)]
        );
    }

    /// decaid `bengle_wake_schedule_test.dart:133-170`: a retry after a
    /// mid-sequence failure rewrites the whole table.
    #[test]
    fn a_retry_after_a_mid_sequence_failure_converges_to_the_full_rewrite() {
        let mut core = bengle(2);
        let mut s = schedule();
        s.wakes[0].days = vec![1, 3];
        let first = core.set_machine_schedule(s, MONDAY);
        assert_eq!(mmr_frames(&first).len(), 5);
        answer(&mut core, &first, Some(3)); // the second entry fails
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 1000, secs(1))).is_empty(),
            "2 s wait"
        );
        let retry = core.schedule_tick(MONDAY + 3000, secs(3));
        let w = mmr_writes(&retry);
        assert_eq!(w.len(), 5, "the whole table again");
        assert_eq!((w[0], w[4]), ((0x80_38C8, 0), (0x80_38C8, 1)));
        answer(&mut core, &retry, None);
        assert!(mmr_frames(&core.schedule_tick(MONDAY + 10_000, secs(10))).is_empty());
    }

    #[test]
    fn a_bengle_push_gives_up_after_three_failures_and_waits_for_an_idle_machine() {
        let mut core = bengle(4); // pouring
        assert!(
            mmr_frames(&core.set_machine_schedule(schedule(), MONDAY)).is_empty(),
            "not mid-shot"
        );
        core.on_notification(Source::De1State, &[2, 0], 20_000);
        let mut t = 21;
        for _ in 0..3 {
            let out = core.schedule_tick(MONDAY + i64::try_from(t).unwrap() * 1000, secs(t));
            assert!(!mmr_frames(&out).is_empty());
            answer(&mut core, &out, Some(0));
            t += 3;
        }
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 60_000, secs(60))).is_empty(),
            "gave up"
        );
    }

    #[test]
    fn the_after_shot_sleep_counts_from_the_last_use() {
        let mut core = linked(2);
        let mut s = schedule();
        s.sleeps.clear();
        s.sleep_after_shot_min = Some(10);
        core.set_machine_schedule(s, MONDAY);
        core.schedule_on_shot_ended(secs(100));
        assert!(state_writes(&core.schedule_tick(MONDAY + 12 * H, secs(100 + 9 * 60))).is_empty());
        // Steam at the machine, 9.5 min after the shot: the count starts over.
        core.on_notification(Source::De1State, &[5, 0], 100_000 + 570_000);
        core.on_notification(Source::De1State, &[2, 0], 100_000 + 600_000);
        assert!(
            state_writes(&core.schedule_tick(MONDAY + 12 * H + 60_000, secs(100 + 10 * 60)))
                .is_empty()
        );
        // 10 min after the steam ended (local runs with the core's clock).
        assert!(
            state_writes(&core.schedule_tick(MONDAY + 12 * H + 10 * 60_000, secs(100 + 19 * 60)))
                .is_empty()
        );
        let out = core.schedule_tick(MONDAY + 12 * H + 11 * 60_000, secs(100 + 20 * 60));
        assert_eq!(state_writes(&out).len(), 1);
    }
}
