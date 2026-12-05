//! Scheduled wake and sleep — the orchestrator half of
//! [`de1_domain::wake_schedule`], whose module docs carry the rules, the
//! Bengle registers and the reference-app sources.
//!
//! - **A Bengle** gets the schedule as firmware wake windows, and keeps it
//!   with Crema closed. A push goes out only while the machine is Idle or
//!   asleep and no clock write is unanswered, so it never queues ahead of a
//!   user's Stop; it counts as landed once the shell reports every write
//!   delivered ([`CremaCore::on_mmr_write_result`]), and a failed one is
//!   rewritten whole after 2 s, up to 3 times (decaid
//!   `presence_controller.dart:353-382`). Each push and each clock write is
//!   its own batch: an answer for a batch that timed out or was replaced is
//!   ignored. An unchanged table is not pushed again (`:396-401`). The clock
//!   is re-sent every 30 minutes, also up to 3 tries 2 s apart. The firmware
//!   window is the Bengle's keep-awake: Crema's after-use sleep rule doesn't
//!   run on one, its sleep times do.
//! - **Every machine** is also driven from [`CremaCore::schedule_tick`], which
//!   the shells call while Crema runs (with their idle-sleep tick): open, or
//!   on Android kept connected in the background while plugged in. A wake
//!   writes SchedIdle (Idle below firmware 1293) to a
//!   sleeping machine, as de1app does (`de1plus/machine.tcl:1243-1258`) and
//!   decaid (`presence_controller.dart:515`); it never pushes or changes the
//!   profile, so the user's selection stays. A wake that woke a classic DE1
//!   always ends in sleep (decision B1-sleep): 30 minutes after the
//!   machine's last use (a state change, leaving sleep, a touch in Crema),
//!   or after the wake if it isn't used, and by 2 hours after it at most,
//!   both set per wake. Any sleep, by any hand, ends that rule. A sleep
//!   writes Sleep to an idle machine with nothing in progress. A wake and a
//!   sleep time wait out a busy or unreachable machine within the grace; a
//!   sleep rule (after the wake, after the last shot) waits until the
//!   machine is free, across a reconnect.
//!
//! Only an authoritative core runs it, like the idle sleep.

use std::collections::VecDeque;
use std::time::Duration;

use de1_domain::wake_schedule::{
    Due, MachineSchedule, SCHEDULE_GRACE_MS, ScheduleAction, firmware_wake_windows,
    seconds_since_sunday,
};
use de1_protocol::{MachineState, MmrRegister, is_bengle_model};

use crate::machine_requests::Initiator;
use crate::{CoreOutput, CremaCore, Event, mmr_write_command};

/// How often the Bengle's clock is re-sent (de1app `machine_clock_resync`,
/// `de1plus/de1_comms.tcl:1476-1484`: every 30 minutes).
pub(crate) const MACHINE_CLOCK_RESYNC: Duration = Duration::from_secs(30 * 60);

/// Pushes (and clock writes) before giving up until the schedule or the
/// link changes (decaid `_maxFirmwareSyncAttempts`,
/// `presence_controller.dart:353`).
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

/// The most unanswered schedule writes remembered: three full tables.
const MAX_UNANSWERED: usize = 3 * 40;

/// A Bengle push in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlight {
    /// Its batch.
    batch: u32,
    /// The packed windows it writes.
    windows: Vec<u32>,
    /// Writes not yet answered.
    pending: u32,
    /// One of them failed.
    failed: bool,
    /// When it went out.
    sent_at: Duration,
}

/// A clock-only write in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClockInFlight {
    /// Its batch.
    batch: u32,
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
    /// A clock-only write in flight.
    clock: Option<ClockInFlight>,
    /// Failed clock-only writes since the clock last landed.
    clock_attempts: u8,
    /// No clock-only write before this.
    clock_retry_at: Option<Duration>,
    /// The last batch's number.
    batch: u32,
    /// Every schedule write the shell hasn't answered, oldest first, with its
    /// batch: an answer is matched to its write, so one for a batch that
    /// timed out or was replaced never counts for the current one.
    unanswered: VecDeque<(Vec<u8>, u32)>,
}

impl BengleScheduleSync {
    /// Start a batch of `frames`; its number.
    fn send(&mut self, frames: impl IntoIterator<Item = Vec<u8>>) -> u32 {
        self.batch = self.batch.wrapping_add(1);
        for frame in frames {
            self.unanswered.push_back((frame, self.batch));
        }
        while self.unanswered.len() > MAX_UNANSWERED {
            self.unanswered.pop_front();
        }
        self.batch
    }

    /// A push failed: retry it whole after the wait.
    fn push_failed(&mut self, now: Duration) {
        self.in_flight = None;
        self.attempts = self.attempts.saturating_add(1);
        self.retry_at = Some(now + BENGLE_PUSH_RETRY);
    }

    /// A clock-only write failed: retry it after the wait.
    fn clock_failed(&mut self, now: Duration) {
        self.clock = None;
        self.clock_attempts = self.clock_attempts.saturating_add(1);
        self.clock_retry_at = Some(now + BENGLE_PUSH_RETRY);
    }

    /// The clock landed at `now`.
    fn clock_landed(&mut self, now: Duration) {
        self.clock_synced_at = Some(now);
        self.clock_attempts = 0;
        self.clock_retry_at = None;
    }
}

/// Asleep or going to sleep.
fn asleep(state: MachineState) -> bool {
    matches!(state, MachineState::Sleep | MachineState::GoingToSleep)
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
        // A running keep-awake whose wake is still there stays (#678).
        self.schedule_runner.rebase_for(&schedule, local_ms);
        if !self.schedule_runner.wake_armed() {
            self.schedule_pending_wake_until = None;
        }
        self.schedule_pending_sleep_until = None;
        self.schedule = schedule;
        // The hold follows the new schedule at once, not a tick later: off,
        // or the running wake removed, holds nothing (review of #867).
        if !self.schedule.enabled || !self.schedule_runner.in_wake_window() {
            self.schedule_hold = false;
        }
        // New windows get their own attempts.
        self.bengle_schedule.attempts = 0;
        self.bengle_schedule.retry_at = None;
        let mut out = CoreOutput::default();
        // A mirror never starts a push (#678): no batch whose writes
        // `gate_read_only` would drop. Leaving read-only, the next tick pushes.
        if !self.read_only {
            self.maybe_push_bengle_schedule(local_ms, &mut out);
        }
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

    /// Run the schedule at local wall-clock `local_ms`, UTC `utc_ms` (Unix
    /// ms: only their difference, the zone's offset, is read, so a clock that
    /// merely ran on while the device slept widens no grace) and the core's
    /// clock `now`: a due wake or sleep, and the Bengle push and clock
    /// re-sync. Empty on a read-only mirror.
    pub fn schedule_tick(&mut self, local_ms: i64, utc_ms: i64, now: Duration) -> CoreOutput {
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
        if std::mem::take(&mut self.schedule_touched) {
            self.schedule_runner.activity(local_ms);
        }
        if let Some(due) = self.schedule_runner.tick(&self.schedule, local_ms, utc_ms) {
            out.events.push(Event::ScheduleDue {
                action: due.action(),
            });
            if due.action() == ScheduleAction::Wake {
                self.schedule_pending_sleep_until = None;
                self.schedule_pending_wake_until = Some(local_ms + SCHEDULE_GRACE_MS);
            } else {
                if self.schedule_pending_wake_until.take().is_some() {
                    self.schedule_runner.wake_missed();
                }
                if due == Due::ClockSleep {
                    self.schedule_pending_sleep_until = Some(local_ms + SCHEDULE_GRACE_MS);
                }
            }
        }
        self.schedule_wake_if_due(local_ms, &mut out);
        self.schedule_sleep_if_due(local_ms, &mut out);
        self.schedule_hold =
            self.schedule_runner.in_wake_window() || self.in_bengle_window(local_ms);
        self.bengle_push_timeout();
        self.maybe_push_bengle_schedule(local_ms, &mut out);
        self.maybe_resync_bengle_clock(local_ms, &mut out);
        out
    }

    /// Local `local_ms` falls in a window the current schedule pushes to this
    /// Bengle (the first
    /// [`FIRMWARE_MAX_WAKE_WINDOWS`](de1_domain::wake_schedule::FIRMWARE_MAX_WAKE_WINDOWS),
    /// what the firmware holds). A window split at midnight is its own
    /// next-day entry.
    fn in_bengle_window(&self, local_ms: i64) -> bool {
        if !self.de1_machine_model.is_some_and(is_bengle_model) {
            return false;
        }
        const DAY_MS: i64 = 86_400_000;
        let day = local_ms.div_euclid(DAY_MS);
        // 1970-01-01 was a Thursday: firmware day 4 (0 = Sunday).
        let dow = u8::try_from((day + 4).rem_euclid(7)).unwrap_or(0);
        let minute = u16::try_from(local_ms.rem_euclid(DAY_MS) / 60_000).unwrap_or(0);
        firmware_wake_windows(&self.schedule)
            .iter()
            .any(|w| w.dow == dow && w.start_min <= minute && minute < w.end_min)
    }

    /// The idle-sleep tick holds off inside a scheduled wake window (X18):
    /// "not due", never "blocked", and its countdown starts over when the
    /// window ends, so it never fires the instant the hold lets go.
    pub(crate) fn schedule_holds_idle_sleep(&self) -> bool {
        self.schedule_hold
    }

    /// A wake waiting for the link or the machine's state goes out once it
    /// can, within the grace. Its sleep rule starts only if it woke the
    /// machine, and on a classic DE1 only.
    fn schedule_wake_if_due(&mut self, local_ms: i64, out: &mut CoreOutput) {
        let Some(until) = self.schedule_pending_wake_until else {
            return;
        };
        if local_ms > until {
            self.schedule_pending_wake_until = None;
            self.schedule_runner.wake_missed();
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
        let bengle = self.de1_machine_model.is_some_and(is_bengle_model);
        if asleep(state) && self.request_state(target, Initiator::Core, out) {
            out.events.push(Event::ScheduleWoke);
            if !bengle {
                self.schedule_runner.woke(local_ms);
                return;
            }
        }
        self.schedule_runner.wake_missed();
    }

    /// A due sleep goes out once the machine is free: idle, with nothing in
    /// progress. A sleep time waits within the grace; a sleep rule as long as
    /// it stays due.
    fn schedule_sleep_if_due(&mut self, local_ms: i64, out: &mut CoreOutput) {
        if self
            .schedule_pending_sleep_until
            .is_some_and(|until| local_ms > until)
        {
            self.schedule_pending_sleep_until = None;
        }
        if self.schedule_pending_sleep_until.is_none()
            && !self
                .schedule_runner
                .rule_sleep_due(&self.schedule, local_ms)
        {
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
            self.schedule_runner.machine_slept();
        }
    }

    /// A shot ended at the core's `now`: the after-shot sleep counts from it.
    pub(crate) fn schedule_on_shot_ended(&mut self, now: Duration) {
        self.schedule_shot_ended = Some(now);
    }

    /// Someone used Crema (a touch, a key, a route change, a relayed
    /// mirror's touch): the after-use sleep counts from the next tick.
    pub(crate) fn schedule_on_user_activity(&mut self) {
        self.schedule_touched = true;
    }

    /// A machine state report. Going to sleep, by any hand, ends the sleep
    /// rules and any sleep waiting. Leaving sleep, or entering or leaving
    /// anything but idle or asleep, is someone using the machine, so a
    /// pending after-shot or after-wake sleep starts over.
    pub(crate) fn schedule_on_machine_state(
        &mut self,
        prev: Option<MachineState>,
        state: MachineState,
        now: Duration,
    ) {
        if asleep(state) {
            if !prev.is_some_and(asleep) {
                self.schedule_runner.machine_slept();
                self.schedule_pending_sleep_until = None;
                self.schedule_shot_ended = None;
                self.schedule_activity_at = None;
                self.schedule_touched = false;
            }
            return;
        }
        let resting = |s: MachineState| {
            matches!(s, MachineState::Idle | MachineState::SchedIdle) || asleep(s)
        };
        let woke = prev.is_some_and(asleep);
        if woke || !resting(state) || prev.is_some_and(|p| !resting(p)) {
            self.schedule_activity_at = Some(now);
        }
    }

    /// The machine model read: a Bengle keeps its own firmware window, so
    /// Crema's after-wake sleep rule doesn't run on one.
    pub(crate) fn schedule_on_machine_model(&mut self, model: u32) {
        if is_bengle_model(model) {
            self.schedule_runner.end_wake_rule();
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
    /// emitted it, `ok` = delivered). Only the schedule writes are tracked,
    /// each against its batch: a push lands when all its writes did, and
    /// fails if any didn't; an answer for a batch that timed out or was
    /// replaced is ignored.
    pub fn on_mmr_write_result(&mut self, data: &[u8], ok: bool) -> CoreOutput {
        let now = self.clock;
        let sync = &mut self.bengle_schedule;
        let Some(i) = sync
            .unanswered
            .iter()
            .position(|(frame, _)| frame.as_slice() == data)
        else {
            return CoreOutput::default();
        };
        let Some((_, batch)) = sync.unanswered.remove(i) else {
            return CoreOutput::default();
        };
        if let Some(flight) = sync.in_flight.as_mut().filter(|f| f.batch == batch) {
            flight.pending = flight.pending.saturating_sub(1);
            flight.failed |= !ok;
            if flight.pending == 0 {
                let flight = sync.in_flight.take().expect("checked above");
                if flight.failed {
                    sync.push_failed(now);
                } else {
                    sync.confirmed = Some(flight.windows);
                    sync.attempts = 0;
                    sync.retry_at = None;
                    sync.clock_landed(now);
                }
            }
        } else if sync.clock.is_some_and(|c| c.batch == batch) {
            if ok {
                sync.clock = None;
                sync.clock_landed(now);
            } else {
                sync.clock_failed(now);
            }
        }
        CoreOutput::default()
    }

    /// A push or clock write the shell never answered counts as failed.
    fn bengle_push_timeout(&mut self) {
        let now = self.clock;
        let sync = &mut self.bengle_schedule;
        if sync
            .in_flight
            .as_ref()
            .is_some_and(|f| now.saturating_sub(f.sent_at) >= BENGLE_PUSH_TIMEOUT)
        {
            sync.push_failed(now);
        }
        if sync
            .clock
            .is_some_and(|c| now.saturating_sub(c.sent_at) >= BENGLE_PUSH_TIMEOUT)
        {
            sync.clock_failed(now);
        }
    }

    /// Push the schedule to an idle Bengle when it doesn't hold it yet, as
    /// decaid `pushFirmwareWakeSchedule` (`wake_schedule_capability.dart:11-26`)
    /// and de1app `set_wake_schedule` (`de1_comms.tcl:1502-1548`) do:
    /// `ScheduleControl = 0` (clear and disable), the clock, one
    /// `ScheduleEntry` per window, then `ScheduleControl = 1` when there is
    /// any. A retry rewrites the whole table. Not while a clock write is
    /// unanswered.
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
            || sync.clock.is_some()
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
        let commands: Vec<_> = writes.into_iter().flat_map(|w| w.commands).collect();
        let frames: Vec<Vec<u8>> = commands.iter().filter_map(mmr_frame).collect();
        let pending = u32::try_from(frames.len()).unwrap_or(u32::MAX);
        let batch = self.bengle_schedule.send(frames);
        out.commands.extend(commands);
        self.bengle_schedule.in_flight = Some(InFlight {
            batch,
            windows,
            pending,
            failed: false,
            sent_at: now,
        });
    }

    /// Re-send the clock to an idle Bengle every 30 minutes, once its table
    /// landed (de1app `machine_clock_resync`, `de1_comms.tcl:1476-1484`). A
    /// failed write is retried after 2 s, up to 3 times.
    fn maybe_resync_bengle_clock(&mut self, local_ms: i64, out: &mut CoreOutput) {
        let now = self.clock;
        let sync = &self.bengle_schedule;
        if !self.bengle_link_ready()
            || !self.bengle_idle()
            || self.firmware_locks_writes()
            || sync.confirmed.is_none()
            || sync.in_flight.is_some()
            || sync.clock.is_some()
            || sync.clock_attempts >= BENGLE_PUSH_ATTEMPTS
            || sync.clock_retry_at.is_some_and(|at| now < at)
            || sync
                .clock_synced_at
                .is_some_and(|at| now.saturating_sub(at) < MACHINE_CLOCK_RESYNC)
        {
            return;
        }
        let commands = mmr_write_command(
            MmrRegister::SetLocalTimeOfWeek,
            seconds_since_sunday(local_ms),
            4,
        )
        .commands;
        let batch = self
            .bengle_schedule
            .send(commands.iter().filter_map(mmr_frame).collect::<Vec<_>>());
        out.commands.extend(commands);
        self.bengle_schedule.clock = Some(ClockInFlight {
            batch,
            sent_at: now,
        });
    }
}

/// An MMR write command's frame, as the shell answers it.
fn mmr_frame(command: &crate::Command) -> Option<Vec<u8>> {
    match command {
        crate::Command::WriteCharacteristic {
            target: crate::WriteTarget::De1MmrWrite,
            data,
        } => Some(data.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use de1_domain::wake_schedule::{MachineSchedule, SCHEDULE_GRACE_MS, SleepTime, WakeTime};

    use de1_domain::idle_sleep::{IdleActivity, IdleSleepInput};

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
        assert!(
            state_writes(&core.schedule_tick(
                MONDAY + 7 * H - 1000,
                MONDAY + 7 * H - 1000,
                secs(1)
            ))
            .is_empty()
        );
        let out = core.schedule_tick(MONDAY + 7 * H + 1000, MONDAY + 7 * H + 1000, secs(2));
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
        assert!(
            state_writes(&core.schedule_tick(
                MONDAY + 7 * H + 60_000,
                MONDAY + 7 * H + 60_000,
                secs(3)
            ))
            .is_empty()
        );
    }

    /// de1app `machine.tcl:1248-1254`: SchedIdle from firmware 1293, Idle
    /// below.
    #[test]
    fn the_wake_is_sched_idle_from_firmware_1293() {
        let wake_byte = |build: Option<u32>| {
            let mut core = linked(0);
            core.de1_firmware_build = build;
            core.set_machine_schedule(schedule(), MONDAY);
            state_writes(&core.schedule_tick(MONDAY + 7 * H + 1000, MONDAY + 7 * H + 1000, secs(2)))
                [0][0]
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
        core.schedule_tick(MONDAY + 7 * H + 1000, MONDAY + 7 * H + 1000, secs(2));
        core.on_notification(Source::De1State, &[2, 0], 3_000); // awake
        assert!(
            state_writes(&core.schedule_tick(
                MONDAY + 7 * H + 29 * 60_000,
                MONDAY + 7 * H + 29 * 60_000,
                secs(1740)
            ))
            .is_empty()
        );
        // 30 min after it woke (07:00:03).
        let out = core.schedule_tick(
            MONDAY + 7 * H + 31 * 60_000,
            MONDAY + 7 * H + 31 * 60_000,
            secs(1860),
        );
        assert_eq!(state_writes(&out).len(), 1);
        assert!(out.events.contains(&Event::ScheduleSlept));
    }

    /// A 22:00 sleep during a shot sleeps once the machine is idle again.
    #[test]
    fn a_sleep_blocked_by_a_shot_goes_out_when_it_ends() {
        let mut core = linked(4); // Espresso
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 22 * H + 1000, MONDAY + 22 * H + 1000, secs(1));
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::ScheduleDue { .. }))
        );
        assert!(state_writes(&out).is_empty(), "not during the shot");
        core.on_notification(Source::De1State, &[2, 0], 100_000);
        core.post_shot_settle = None;
        let out = core.schedule_tick(
            MONDAY + 22 * H + 4 * 60_000,
            MONDAY + 22 * H + 4 * 60_000,
            secs(240),
        );
        assert_eq!(state_writes(&out).len(), 1);
        assert!(out.events.contains(&Event::ScheduleSlept));
        // Past the grace it is dropped.
        let mut late = linked(4);
        late.set_machine_schedule(schedule(), MONDAY);
        late.schedule_tick(MONDAY + 22 * H + 1000, MONDAY + 22 * H + 1000, secs(1));
        late.on_notification(Source::De1State, &[2, 0], 100_000);
        late.post_shot_settle = None;
        assert!(
            state_writes(&late.schedule_tick(
                MONDAY + 22 * H + 11 * 60_000,
                MONDAY + 22 * H + 11 * 60_000,
                secs(660)
            ))
            .is_empty()
        );
    }

    #[test]
    fn a_mirror_never_acts() {
        let mut core = linked(0);
        core.set_read_only(true);
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 7 * H + 1000, MONDAY + 7 * H + 1000, secs(1));
        assert!(out.commands.is_empty());
    }

    /// #678 item 3: a mirror records no Bengle push; leaving read-only, the
    /// next tick pushes the whole table.
    #[test]
    fn a_mirror_records_no_bengle_push() {
        let mut core = bengle(2);
        core.set_read_only(true);
        let out = core.set_machine_schedule(schedule(), MONDAY);
        assert!(out.commands.is_empty());
        assert!(core.bengle_schedule.in_flight.is_none(), "no batch to drop");
        core.set_read_only(false);
        let out = core.schedule_tick(MONDAY + 1000, MONDAY + 1000, secs(1));
        assert!(!mmr_frames(&out).is_empty(), "the full push");
    }

    /// #678 item 4: a day chip changed for next week keeps today's running
    /// keep-awake, which still sleeps the machine 30 min after the wake.
    #[test]
    fn editing_another_day_keeps_the_running_keep_awake() {
        let mut core = linked(0);
        let mut s = wake_only();
        s.wakes[0].days = vec![1]; // Monday
        core.set_machine_schedule(s.clone(), MONDAY);
        tick_at(&mut core, MONDAY + 7 * H + 1000);
        state_at(&mut core, 2, MONDAY + 7 * H + 3000); // awake
        tick_at(&mut core, MONDAY + 7 * H + 5000);
        // 07:10: Tuesday added.
        s.wakes[0].days = vec![1, 2];
        core.set_machine_schedule(s, MONDAY + 7 * H + 10 * 60_000);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 29 * 60_000)).is_empty());
        let out = tick_at(&mut core, MONDAY + 7 * H + 31 * 60_000);
        assert_eq!(state_writes(&out).len(), 1, "the kept rule sleeps it");
    }

    /// #678 item 4: removing the running wake ends its keep-awake; the
    /// machine is the idle sleep's again.
    #[test]
    fn removing_the_running_wake_ends_its_keep_awake() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        tick_at(&mut core, MONDAY + 7 * H + 1000);
        state_at(&mut core, 2, MONDAY + 7 * H + 3000);
        tick_at(&mut core, MONDAY + 7 * H + 5000);
        let mut s = wake_only();
        s.wakes.clear();
        core.set_machine_schedule(s, MONDAY + 7 * H + 10 * 60_000);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 31 * 60_000)).is_empty());
        assert!(!core.schedule_hold, "no hold once the wake is gone");
    }

    /// X18: inside a running wake window idle sleep holds off, and only the
    /// window's own Sleep goes out, once, at its cap.
    #[test]
    fn idle_sleep_holds_off_for_the_whole_wake_window() {
        let mut core = linked(0);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 15 }, 0);
        let mut s = wake_only();
        s.wakes[0].sleep_after_use_min = Some(120);
        s.wakes[0].sleep_cap_min = Some(120);
        core.set_machine_schedule(s, MONDAY);
        tick_at(&mut core, MONDAY + 7 * H + 1000);
        state_at(&mut core, 2, MONDAY + 7 * H + 3000);
        let mut sleeps = 0;
        let mut blocked = 0;
        let mut t = MONDAY + 7 * H + 5000;
        while t < MONDAY + 9 * H + 10 * 60_000 {
            let since = u64::try_from(t - MONDAY).unwrap();
            for out in [
                tick_at(&mut core, t),
                core.idle_sleep(IdleSleepInput::Tick, since),
            ] {
                sleeps += state_writes(&out)
                    .iter()
                    .filter(|w| w.first() == Some(&0))
                    .count();
                blocked += out
                    .events
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            Event::IdleSleepBlocked { .. } | Event::IdleSleepUnconfirmed
                        )
                    })
                    .count();
            }
            if sleeps > 0 {
                assert!(t >= MONDAY + 9 * H, "not before the cap ({t})");
                state_at(&mut core, 0, t + 500); // asleep
            }
            t += 60_000;
        }
        assert_eq!(sleeps, 1, "one Sleep, at the cap");
        assert_eq!(blocked, 0, "a hold is not a blocked sleep");
    }

    /// #678 item 2: during a flash, ticks across a due wake report at most
    /// one lockout and write nothing; a wake still inside its grace
    /// (`SCHEDULE_GRACE_MS`) goes out after the flash.
    #[test]
    fn a_flash_reports_one_lockout_and_ticks_stay_silent() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        core.firmware_flash_restore_awaiting(1358, false, 1_000);
        assert!(core.firmware_locks_writes());
        let mut lockouts = 0;
        for i in 0..10 {
            let out = tick_at(&mut core, MONDAY + 7 * H + i * 20_000);
            assert!(out.commands.is_empty(), "nothing written mid-flash");
            lockouts += out
                .events
                .iter()
                .filter(|e| matches!(e, Event::FirmwareLockoutHit { .. }))
                .count();
        }
        assert!(lockouts <= 1, "{lockouts} lockouts");
        assert!(core.firmware_flash_exit());
        let out = tick_at(&mut core, MONDAY + 7 * H + SCHEDULE_GRACE_MS - 60_000);
        assert_eq!(
            state_writes(&out).len(),
            1,
            "the wake goes out after the flash"
        );
    }

    #[test]
    fn a_wake_past_its_grace_during_a_flash_is_missed() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        core.firmware_flash_restore_awaiting(1358, false, 1_000);
        tick_at(&mut core, MONDAY + 7 * H + 1000);
        assert!(core.firmware_flash_exit());
        let out = tick_at(&mut core, MONDAY + 7 * H + SCHEDULE_GRACE_MS + 60_000);
        assert!(state_writes(&out).is_empty());
    }

    /// One minute of ticks from `from` to `to` (local), schedule and idle
    /// sleep together: the Sleeps sent and the blocked or unconfirmed events.
    fn run_idle(core: &mut CremaCore, from: i64, to: i64) -> (Vec<i64>, usize) {
        let mut sleeps = Vec::new();
        let mut blocked = 0;
        let mut t = from;
        while t < to {
            let since = u64::try_from(t - MONDAY).unwrap();
            let mut slept = false;
            for out in [
                tick_at(core, t),
                core.idle_sleep(IdleSleepInput::Tick, since),
            ] {
                if state_writes(&out).iter().any(|w| w.first() == Some(&0)) {
                    sleeps.push(t);
                    slept = true;
                }
                blocked += out
                    .events
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            Event::IdleSleepBlocked { .. } | Event::IdleSleepUnconfirmed
                        )
                    })
                    .count();
            }
            if slept {
                state_at(core, 0, t + 500); // the machine reports Sleep
            }
            t += 60_000;
        }
        (sleeps, blocked)
    }

    /// A 07:00–08:00 window every day, and Crema last used at 06:59.
    fn windowed(core: &mut CremaCore) {
        let mut s = wake_only();
        s.wakes[0].keep_awake_min = Some(60);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 15 }, 0);
        core.set_machine_schedule(s, MONDAY);
        let at = MONDAY + 6 * H + 59 * 60_000;
        core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            u64::try_from(at - MONDAY).unwrap(),
        );
    }

    /// X18 on a Bengle: inside a pushed window idle sleep holds off (no
    /// Sleep, nothing blocked) and counts down again from the window's end.
    #[test]
    fn a_bengles_pushed_window_holds_idle_sleep() {
        let mut core = bengle(2);
        windowed(&mut core);
        let (sleeps, blocked) = run_idle(&mut core, MONDAY + 7 * H, MONDAY + 8 * H + 20 * 60_000);
        assert_eq!(blocked, 0, "a hold is not a blocked sleep");
        assert_eq!(sleeps.len(), 1, "{sleeps:?}");
        assert!(
            sleeps[0] >= MONDAY + 8 * H + 14 * 60_000,
            "counted from the window's end: {}",
            (sleeps[0] - MONDAY - 8 * H) / 60_000
        );
    }

    /// The same times on a classic DE1 with no wake episode hold nothing.
    #[test]
    fn a_classic_machine_without_an_episode_does_not_hold() {
        let mut core = linked(2);
        core.de1_machine_model = Some(1);
        windowed(&mut core);
        let (sleeps, _) = run_idle(&mut core, MONDAY + 7 * H, MONDAY + 7 * H + 30 * 60_000);
        assert_eq!(sleeps.len(), 1, "{sleeps:?}");
        assert!(
            sleeps[0] <= MONDAY + 7 * H + 16 * 60_000,
            "15 min after the last use"
        );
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
            mmr_writes(&core.schedule_tick(MONDAY + 9 * H, MONDAY + 9 * H, secs(5))).is_empty(),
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

    /// #678 (decaid skips an unchanged table, `presence_controller.dart:396-401`):
    /// an edit that changes no window pushes nothing.
    #[test]
    fn an_edit_that_changes_no_windows_pushes_nothing() {
        let mut core = bengle(2);
        let out = core.set_machine_schedule(schedule(), MONDAY + 8 * H);
        answer(&mut core, &out, None);
        let mut edited = schedule();
        edited.wakes[0].sleep_after_use_min = Some(45); // classic-only rule
        edited.sleep_after_shot_min = Some(20);
        let out = core.set_machine_schedule(edited, MONDAY + 8 * H + 60_000);
        assert!(mmr_writes(&out).is_empty());
        assert!(
            mmr_writes(&core.schedule_tick(MONDAY + 9 * H, MONDAY + 9 * H, secs(5))).is_empty()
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
            mmr_frames(&core.schedule_tick(MONDAY + 1000, MONDAY + 1000, secs(1))).is_empty(),
            "2 s wait"
        );
        let retry = core.schedule_tick(MONDAY + 3000, MONDAY + 3000, secs(3));
        let w = mmr_writes(&retry);
        assert_eq!(w.len(), 5, "the whole table again");
        assert_eq!((w[0], w[4]), ((0x80_38C8, 0), (0x80_38C8, 1)));
        answer(&mut core, &retry, None);
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 10_000, MONDAY + 10_000, secs(10))).is_empty()
        );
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
            let out = core.schedule_tick(
                MONDAY + i64::try_from(t).unwrap() * 1000,
                MONDAY + i64::try_from(t).unwrap() * 1000,
                secs(t),
            );
            assert!(!mmr_frames(&out).is_empty());
            answer(&mut core, &out, Some(0));
            t += 3;
        }
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 60_000, MONDAY + 60_000, secs(60))).is_empty(),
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
        assert!(
            state_writes(&core.schedule_tick(MONDAY + 12 * H, MONDAY + 12 * H, secs(100 + 9 * 60)))
                .is_empty()
        );
        // Steam at the machine, 9.5 min after the shot: the count starts over.
        core.on_notification(Source::De1State, &[5, 0], 100_000 + 570_000);
        core.on_notification(Source::De1State, &[2, 0], 100_000 + 600_000);
        assert!(
            state_writes(&core.schedule_tick(
                MONDAY + 12 * H + 60_000,
                MONDAY + 12 * H + 60_000,
                secs(100 + 10 * 60)
            ))
            .is_empty()
        );
        // 10 min after the steam ended (local runs with the core's clock).
        assert!(
            state_writes(&core.schedule_tick(
                MONDAY + 12 * H + 10 * 60_000,
                MONDAY + 12 * H + 10 * 60_000,
                secs(100 + 19 * 60)
            ))
            .is_empty()
        );
        let out = core.schedule_tick(
            MONDAY + 12 * H + 11 * 60_000,
            MONDAY + 12 * H + 11 * 60_000,
            secs(100 + 20 * 60),
        );
        assert_eq!(state_writes(&out).len(), 1);
    }

    const M: i64 = 60_000;

    /// One tick at local `local` with the core's clock in step (local 0 =
    /// core 0 at `MONDAY`).
    fn tick_at(core: &mut CremaCore, local: i64) -> CoreOutput {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.schedule_tick(local, local, Duration::from_millis(since))
    }

    /// A machine state report at local `local`.
    fn state_at(core: &mut CremaCore, state: u8, local: i64) {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.on_notification(Source::De1State, &[state, 0], since);
    }

    /// A 07:00 wake every day with the default rule, no sleep times.
    fn wake_only() -> MachineSchedule {
        let mut s = schedule();
        s.wakes[0].days.clear();
        s.wakes[0].keep_awake_min = None;
        s.sleeps.clear();
        s
    }

    /// S1: the user woke the machine at 06:50, so the 07:00 wake writes
    /// nothing, starts no rule, and nothing is slept at 07:30.
    #[test]
    fn a_wake_that_woke_nothing_sleeps_nothing() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        state_at(&mut core, 2, MONDAY + 6 * H + 50 * M); // the user wakes it
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert!(state_writes(&out).is_empty());
        assert!(!out.events.contains(&Event::ScheduleWoke));
        for k in 1..=12 {
            let out = tick_at(&mut core, MONDAY + 7 * H + k * 5 * M);
            assert!(
                state_writes(&out).is_empty(),
                "nothing slept at +{} min",
                k * 5
            );
        }
    }

    /// S1: the wake woke it, the user put it to sleep at 07:05 and woke it
    /// at 07:25: that sleep ended the rule, and it isn't slept at 07:30.
    #[test]
    fn a_users_sleep_ends_the_wakes_rule() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert!(out.events.contains(&Event::ScheduleWoke));
        state_at(&mut core, 21, MONDAY + 7 * H + 2_000);
        state_at(&mut core, 0, MONDAY + 7 * H + 5 * M);
        tick_at(&mut core, MONDAY + 7 * H + 6 * M);
        state_at(&mut core, 2, MONDAY + 7 * H + 25 * M);
        for k in 26..=60 {
            let out = tick_at(&mut core, MONDAY + 7 * H + k * M);
            assert!(state_writes(&out).is_empty(), "not slept at 07:{k}");
        }
        // Going to sleep on the machine's own timer ends it too, even when
        // someone brings it straight back up.
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        tick_at(&mut core, MONDAY + 7 * H);
        state_at(&mut core, 21, MONDAY + 7 * H + 2_000);
        state_at(&mut core, 1, MONDAY + 7 * H + 10 * M); // going to sleep...
        state_at(&mut core, 2, MONDAY + 7 * H + 10 * M + 5_000); // ... no, back up
        tick_at(&mut core, MONDAY + 7 * H + 11 * M);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 30 * M)).is_empty());
    }

    /// S2: a descale from 08:55 to 09:20 with the 2 h cap at 09:00: the cap
    /// waits past the 10-minute grace and sleeps the machine once it's done.
    #[test]
    fn the_cap_waits_out_a_descale_and_sleeps_after_it() {
        let mut core = linked(0);
        let mut s = wake_only();
        s.wakes[0].sleep_after_use_min = Some(60);
        core.set_machine_schedule(s, MONDAY);
        tick_at(&mut core, MONDAY + 7 * H);
        state_at(&mut core, 21, MONDAY + 7 * H + 2_000);
        for k in 1..=3 {
            // Steam at 07:30, 08:00, 08:30.
            state_at(&mut core, 5, MONDAY + 7 * H + k * 30 * M);
            state_at(&mut core, 2, MONDAY + 7 * H + k * 30 * M + 60_000);
            tick_at(&mut core, MONDAY + 7 * H + k * 30 * M + 90_000);
        }
        state_at(&mut core, 10, MONDAY + 8 * H + 55 * M); // descale
        let out = tick_at(&mut core, MONDAY + 9 * H);
        assert!(
            out.events.contains(&Event::ScheduleDue {
                action: de1_domain::wake_schedule::ScheduleAction::Sleep
            }),
            "the cap"
        );
        assert!(state_writes(&out).is_empty(), "not mid-descale");
        for k in 1..20 {
            let out = tick_at(&mut core, MONDAY + 9 * H + k * M);
            assert!(state_writes(&out).is_empty());
        }
        state_at(&mut core, 2, MONDAY + 9 * H + 20 * M);
        core.maintenance = None;
        let out = tick_at(&mut core, MONDAY + 9 * H + 20 * M + 30_000);
        assert_eq!(state_writes(&out).len(), 1, "slept once it's done");
        assert!(out.events.contains(&Event::ScheduleSlept));
        assert!(
            state_writes(&tick_at(&mut core, MONDAY + 9 * H + 21 * M)).is_empty(),
            "once"
        );
    }

    /// S2: a wake due while the DE1 is dropping waits across the reset and
    /// goes out on the next link, within the grace.
    #[test]
    fn a_pending_wake_waits_across_a_de1_drop() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
        assert!(
            state_writes(&tick_at(&mut core, MONDAY + 7 * H)).is_empty(),
            "no link"
        );
        core.reset();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        state_at(&mut core, 0, MONDAY + 7 * H + 2 * M);
        let out = tick_at(&mut core, MONDAY + 7 * H + 3 * M);
        assert_eq!(state_writes(&out).len(), 1);
        assert!(out.events.contains(&Event::ScheduleWoke));
    }

    /// S6: a touch in Crema is use: the after-use sleep counts from it.
    #[test]
    fn a_touch_in_crema_restarts_the_after_use_sleep() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        tick_at(&mut core, MONDAY + 7 * H);
        state_at(&mut core, 21, MONDAY + 7 * H + 2_000);
        tick_at(&mut core, MONDAY + 7 * H + 20 * M);
        core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            0,
        );
        tick_at(&mut core, MONDAY + 7 * H + 20 * M + 30_000);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 45 * M)).is_empty());
        let out = tick_at(&mut core, MONDAY + 7 * H + 51 * M);
        assert_eq!(state_writes(&out).len(), 1, "30 min after the touch");
    }

    /// S4: a Bengle keeps its firmware window, so the wake's after-use rule
    /// doesn't run on it; its sleep times still do.
    #[test]
    fn a_bengle_runs_no_after_use_rule_but_keeps_sleep_times() {
        let mut core = bengle(0);
        let mut s = wake_only();
        s.sleeps.push(SleepTime {
            hour: 8,
            minute: 0,
            days: vec![],
            enabled: true,
        });
        let push = core.set_machine_schedule(s, MONDAY);
        answer(&mut core, &push, None);
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert!(out.events.contains(&Event::ScheduleWoke));
        state_at(&mut core, 21, MONDAY + 7 * H + 2_000);
        for k in 1..60 {
            let out = tick_at(&mut core, MONDAY + 7 * H + k * M);
            assert!(state_writes(&out).is_empty(), "07:{k}");
        }
        let out = tick_at(&mut core, MONDAY + 8 * H);
        assert_eq!(state_writes(&out).len(), 1, "the 08:00 sleep time");
    }

    /// S3: a clock re-sync in flight holds back the push of an edit until
    /// it's answered.
    #[test]
    fn a_push_waits_for_an_unanswered_clock_write() {
        let mut core = bengle(2);
        let push = core.set_machine_schedule(schedule(), MONDAY);
        answer(&mut core, &push, None);
        let clock = core.schedule_tick(MONDAY + 31 * M, MONDAY + 31 * M, secs(31 * 60));
        assert_eq!(mmr_writes(&clock).len(), 1, "the 30-minute clock");
        let mut edit = schedule();
        edit.wakes[0].hour = 6;
        let out = core.set_machine_schedule(edit, MONDAY + 31 * M + 1000);
        assert!(
            mmr_frames(&out).is_empty(),
            "not while the clock is unanswered"
        );
        answer(&mut core, &clock, None);
        let out = core.schedule_tick(MONDAY + 32 * M, MONDAY + 32 * M, secs(32 * 60));
        assert_eq!(mmr_frames(&out).len(), 4, "the edit goes out");
    }

    /// S3: answers for a push that timed out don't count for its retry.
    #[test]
    fn a_late_answer_after_a_timeout_does_not_land_the_retry() {
        let mut core = bengle(2);
        let first = core.set_machine_schedule(schedule(), MONDAY);
        assert_eq!(mmr_frames(&first).len(), 4);
        // No answer for 10 s: failed; the retry goes out 2 s later.
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 11_000, MONDAY + 11_000, secs(11))).is_empty()
        );
        let retry = core.schedule_tick(MONDAY + 13_000, MONDAY + 13_000, secs(13));
        assert_eq!(mmr_frames(&retry).len(), 4);
        // The first push's answers arrive late, all delivered: ignored.
        answer(&mut core, &first, None);
        // The retry's own answers: its third write failed.
        answer(&mut core, &retry, Some(2));
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 14_000, MONDAY + 14_000, secs(14))).is_empty()
        );
        let again = core.schedule_tick(MONDAY + 16_000, MONDAY + 16_000, secs(16));
        assert_eq!(
            mmr_frames(&again).len(),
            4,
            "the retry failed, so it's rewritten"
        );
        answer(&mut core, &again, None);
        assert!(
            mmr_frames(&core.schedule_tick(MONDAY + 20_000, MONDAY + 20_000, secs(20))).is_empty()
        );
    }

    /// N2: a failing clock re-sync is retried 2 s apart, 3 times at most.
    #[test]
    fn clock_resyncs_give_up_after_three_failures() {
        let mut core = bengle(2);
        let push = core.set_machine_schedule(schedule(), MONDAY);
        answer(&mut core, &push, None);
        let mut t = 31 * 60;
        let mut sent = 0;
        for _ in 0..10 {
            let local = MONDAY + i64::try_from(t).unwrap() * 1000;
            let out = core.schedule_tick(local, local, secs(t));
            if !mmr_frames(&out).is_empty() {
                sent += 1;
                answer(&mut core, &out, Some(0));
            }
            t += 3;
        }
        assert_eq!(sent, 3);
    }
}
