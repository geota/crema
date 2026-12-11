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
//!   window is the Bengle's keep-awake: idle sleep holds off inside it (X18),
//!   and its sleep times still run.
//! - **Every machine** is also driven from [`CremaCore::schedule_tick`], which
//!   the shells reach through [`CremaCore::presence_tick`] while Crema runs
//!   (their idle-sleep tick): open, or
//!   on Android kept connected in the background while plugged in. A wake
//!   writes SchedIdle (Idle below firmware 1293) to a
//!   sleeping machine, as de1app does (`de1plus/machine.tcl:1243-1258`) and
//!   decaid (`presence_controller.dart:515`); it never pushes or changes the
//!   profile, so the user's selection stays. After it, the idle "Sleep
//!   after" sleeps the machine, as after any wake (decision X36: the
//!   schedule has no sleep rule of its own). A sleep time writes Sleep to an
//!   idle machine with nothing in progress.
//!
//! A due time becomes the core's one power intent
//! ([`crate::power`]), as a user's wake or sleep does, and the newest of
//! them wins: it waits out a busy or unreachable machine within the grace,
//! only the machine's reported state settles it, and a write lost with the
//! link goes out once more on the next (#1026 review). The shells drive the
//! schedule and the idle sleep through one entry,
//! [`CremaCore::presence_tick`], in that order, so neither shell can race
//! them differently.
//!
//! Only an authoritative core runs it, like the idle sleep.

use std::collections::VecDeque;
use std::time::Duration;

use de1_domain::idle_sleep::IdleSleepInput;
use de1_domain::wake_schedule::{
    MachineSchedule, SCHEDULE_GRACE_MS, ScheduleAction, firmware_wake_windows, seconds_since_sunday,
};
use de1_protocol::{MachineState, MmrRegister, is_bengle_model};

use crate::power::{PowerAction, PowerDeadline, PowerSource};
use crate::{CoreOutput, CremaCore, Event, HeadlessAnswer, HeadlessOutcome, mmr_write_command};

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

impl CremaCore {
    /// Set the user's schedule at local wall-clock `local_ms` (Unix ms plus
    /// the zone's offset). Times already past never fire; a Bengle gets its
    /// windows as soon as it is idle.
    ///
    /// The same schedule again is a no-op: the shells re-push it with every
    /// settings push (start-up, a reconnect, a restore), and a wake waiting
    /// out a reconnect must not be dropped by it. A real edit keeps the wake
    /// or sleep still waiting only while the edited schedule still has its
    /// occurrence (#954, #1026 review 1): editing another time leaves the
    /// 07:00 wake that waits for the link, however many edits there are,
    /// while removing, moving or disabling it drops it.
    pub fn set_machine_schedule(&mut self, schedule: MachineSchedule, local_ms: i64) -> CoreOutput {
        if self.schedule == schedule {
            return CoreOutput::default();
        }
        self.schedule_runner.rebase(local_ms);
        self.power_schedule_edited(|action, at| {
            schedule.occurs_at(
                match action {
                    PowerAction::Wake => ScheduleAction::Wake,
                    PowerAction::Sleep => ScheduleAction::Sleep,
                },
                at,
            )
        });
        self.schedule = schedule;
        // The hold follows the new schedule at once, not a tick later (review
        // of #867).
        self.schedule_hold = self.in_bengle_window(local_ms);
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
        if let Some(due) = self.schedule_runner.tick(&self.schedule, local_ms, utc_ms) {
            out.events.push(Event::ScheduleDue {
                action: due.action(),
            });
            // The occurrence's own time, not the runner's watermark (which a
            // later edit moves).
            let occurrence_ms = self.schedule_runner.occurrence(due).unwrap_or(local_ms);
            let action = match due.action() {
                ScheduleAction::Wake => PowerAction::Wake,
                ScheduleAction::Sleep => PowerAction::Sleep,
            };
            let _ = self.ask_power(
                action,
                PowerSource::Schedule { occurrence_ms },
                PowerDeadline::Local(local_ms + SCHEDULE_GRACE_MS),
                false,
            );
        }
        self.admit_power(Some(local_ms), None, &mut out);
        self.schedule_hold = self.in_bengle_window(local_ms);
        self.bengle_push_timeout();
        self.maybe_push_bengle_schedule(local_ms, &mut out);
        self.maybe_resync_bengle_clock(local_ms, &mut out);
        out
    }

    /// The schedule's alarm (B1-4, session-holder deep dive §7.4): a shell
    /// that armed an alarm for wake occurrence `occurrence_ms` (local ms,
    /// [`schedule_next_due`](de1_domain::schedule_next_due)) at UTC
    /// `due_utc_ms` hands it over when it fires, at local `local_ms`, UTC
    /// `utc_ms` and core clock `now`, in a session it may just have started
    /// for it. The occurrence becomes the same power intent a tick firing it
    /// asks ([`PowerSource::Schedule`], the grace as its deadline), through
    /// the same fence, so it waits for the link and the machine's first
    /// report and goes out as the tick's would: SchedIdle to a machine
    /// asleep, unattended (X36).
    ///
    /// Only once per occurrence (the runner's latch): if the tick fired it
    /// already, or the alarm came twice, the schedule's wake standing for it
    /// (or a later one) is the answer, and with none standing nothing is
    /// asked ([`HeadlessOutcome::Gone`](crate::HeadlessOutcome::Gone)). Gone
    /// too when the schedule no longer has it or it is no longer due
    /// ([`MachineSchedule::alarm_due`](de1_domain::wake_schedule::MachineSchedule::alarm_due)).
    /// Nothing on a read-only mirror.
    pub fn schedule_alarm(
        &mut self,
        occurrence_ms: i64,
        due_utc_ms: i64,
        local_ms: i64,
        utc_ms: i64,
        now: Duration,
    ) -> HeadlessAnswer {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        if self.read_only {
            return HeadlessAnswer {
                outcome: HeadlessOutcome::ReadOnly,
                intent: None,
                out,
            };
        }
        let standing = self.power_intent().filter(|i| {
            i.action == PowerAction::Wake
                && matches!(i.source, PowerSource::Schedule { occurrence_ms: o } if o >= occurrence_ms)
        });
        let id = match standing {
            Some(intent) => intent.id,
            None => {
                let asked = if self
                    .schedule
                    .alarm_due(occurrence_ms, due_utc_ms, local_ms, utc_ms)
                    && self.schedule_runner.latch_wake(occurrence_ms)
                {
                    self.ask_power(
                        PowerAction::Wake,
                        PowerSource::Schedule { occurrence_ms },
                        PowerDeadline::Local(local_ms + SCHEDULE_GRACE_MS),
                        false,
                    )
                } else {
                    None
                };
                let Some(id) = asked else {
                    return HeadlessAnswer {
                        outcome: HeadlessOutcome::Gone,
                        intent: None,
                        out,
                    };
                };
                out.events.push(Event::ScheduleDue {
                    action: ScheduleAction::Wake,
                });
                id
            }
        };
        let outcome = self.admit_power(Some(local_ms), None, &mut out).outcome();
        let intent = self.power_intent().filter(|i| i.id == id).map(|i| i.id);
        HeadlessAnswer {
            outcome,
            intent,
            out,
        }
    }

    /// The shells' one periodic tick: the schedule at local `local_ms`, UTC
    /// `utc_ms` and core clock `now` ([`schedule_tick`](Self::schedule_tick)),
    /// then the idle sleep at the shell's idle-sleep clock `idle_now_ms`
    /// ([`idle_sleep`](Self::idle_sleep) `Tick`), always in that order: a
    /// wake due on the tick the idle countdown runs out wins, and a Bengle's
    /// window holds the countdown from its first minute (#1026 review 7).
    pub fn presence_tick(
        &mut self,
        local_ms: i64,
        utc_ms: i64,
        now: Duration,
        idle_now_ms: u64,
    ) -> CoreOutput {
        let mut out = self.schedule_tick(local_ms, utc_ms, now);
        let idle = self.idle_sleep(IdleSleepInput::Tick, idle_now_ms);
        out.commands.extend(idle.commands);
        out.events.extend(idle.events);
        out
    }

    /// Local `local_ms` falls in a window the current schedule pushes to this
    /// Bengle (the first
    /// [`FIRMWARE_MAX_WAKE_WINDOWS`](de1_domain::wake_schedule::FIRMWARE_MAX_WAKE_WINDOWS),
    /// what the firmware holds). A window split at midnight is its own
    /// next-day entry.
    pub(crate) fn in_bengle_window(&self, local_ms: i64) -> bool {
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

    /// The idle-sleep tick holds off inside a Bengle's scheduled wake window
    /// (X18; a classic DE1's wake has no window of its own, X36):
    /// "not due", never "blocked", and its countdown starts over when the
    /// window ends, so it never fires the instant the hold lets go.
    ///
    /// A scheduled wake still waiting needs no hold of its own: it waits
    /// only on a machine asleep or not yet seen, which the idle sleep never
    /// sleeps, and the machine seen awake answers it and starts the
    /// countdown over ([`presence_tick`](Self::presence_tick)).
    pub(crate) fn schedule_holds_idle_sleep(&self) -> bool {
        self.schedule_hold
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

    use de1_domain::wake_schedule::{
        MachineSchedule, SCHEDULE_GRACE_MS, ScheduleAction, SleepTime, WakeTime,
    };
    use de1_protocol::MachineState;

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
            }],
            sleeps: vec![SleepTime {
                hour: 22,
                minute: 0,
                days: vec![],
                enabled: true,
            }],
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

    /// X36: a scheduled wake on a classic DE1 has no sleep rule of its own:
    /// the idle "Sleep after" sleeps it, counted from the wake (a wake is a
    /// new idle episode), and the schedule writes no Sleep.
    #[test]
    fn a_classic_scheduled_wake_sleeps_by_sleep_after() {
        let mut core = linked(0);
        core.de1_machine_model = Some(1);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 15 }, 0);
        core.set_machine_schedule(wake_only(), MONDAY);
        // The timer ticks all night: the wake must start a new episode.
        let (none, _) = run_idle(&mut core, MONDAY + 6 * H, MONDAY + 7 * H);
        assert!(none.is_empty(), "{none:?}");
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert!(out.events.contains(&Event::ScheduleWoke));
        state_at(&mut core, 2, MONDAY + 7 * H + 2_000);
        let (sleeps, blocked) = run_idle(&mut core, MONDAY + 7 * H + 60_000, MONDAY + 9 * H);
        assert_eq!(blocked, 0);
        assert_eq!(sleeps.len(), 1, "{sleeps:?}");
        let after = (sleeps[0] - MONDAY - 7 * H) / 60_000;
        assert!((15..=17).contains(&after), "Sleep after's 15 min: {after}");
    }

    /// X36 with Sleep after = Never: a classic DE1's scheduled wake is
    /// unattended, so the idle timer's cap sleeps it 2 h after the wake
    /// (#947 review must-fix 1). The timer ticks all night first, so the
    /// wake must start a new idle episode. Use at Crema's screen makes the
    /// wake attended (X36a, §7.3 "normal rules resume"): Never holds and it
    /// stays awake. A shell's own command (a window's Keep awake) is not
    /// that: the cap stays, and the use moves its sleep on.
    #[test]
    fn a_classic_scheduled_wake_sleeps_by_the_cap_when_never() {
        for used in [None, Some(IdleActivity::Touch), Some(IdleActivity::Command)] {
            let mut core = linked(0);
            core.de1_machine_model = Some(1);
            core.idle_sleep(IdleSleepInput::Configure { minutes: 0 }, 0);
            core.set_machine_schedule(wake_only(), MONDAY);
            let (none, _) = run_idle(&mut core, MONDAY + 6 * H, MONDAY + 7 * H);
            assert!(none.is_empty(), "{none:?}");
            let out = tick_at(&mut core, MONDAY + 7 * H);
            assert!(out.events.contains(&Event::ScheduleWoke));
            state_at(&mut core, 2, MONDAY + 7 * H + 2_000);
            let (mut sleeps, _) = run_idle(&mut core, MONDAY + 7 * H + 60_000, MONDAY + 8 * H);
            if let Some(kind) = used {
                core.idle_sleep(
                    IdleSleepInput::Activity { kind },
                    u64::try_from(8 * H).unwrap(),
                );
            }
            let (later, blocked) = run_idle(&mut core, MONDAY + 8 * H, MONDAY + 12 * H);
            sleeps.extend(later);
            assert_eq!(blocked, 0);
            match used {
                // Attended: Never again, so no sleep at all.
                Some(IdleActivity::Touch) => {
                    assert!(sleeps.is_empty(), "used at the screen: {sleeps:?}");
                }
                _ => {
                    assert_eq!(sleeps.len(), 1, "used={used:?}: {sleeps:?}");
                    let after = (sleeps[0] - MONDAY - 7 * H) / 60_000;
                    let want = if used.is_some() { 180..=182 } else { 120..=122 };
                    assert!(
                        want.contains(&after),
                        "used={used:?}: slept at +{after} min"
                    );
                }
            }
        }
    }

    /// X36: a Bengle that woke itself for its window is unattended too.
    /// With Never, the window's hold (X18) keeps it awake through the
    /// window, and the cap sleeps it 2 h after the window ends.
    #[test]
    fn a_bengles_own_wake_sleeps_by_the_cap_after_its_window_when_never() {
        let mut core = bengle(0);
        let mut s = wake_only();
        s.wakes[0].keep_awake_min = Some(60);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 0 }, 0);
        core.set_machine_schedule(s, MONDAY);
        let (none, _) = run_idle(&mut core, MONDAY + 6 * H, MONDAY + 7 * H - 60_000);
        assert!(none.is_empty(), "{none:?}");
        // The firmware wakes it at 07:00, before Crema's wake goes out.
        state_at(&mut core, 2, MONDAY + 7 * H - 1_000);
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert!(
            !out.events.contains(&Event::ScheduleWoke),
            "nothing to wake"
        );
        let (sleeps, blocked) = run_idle(&mut core, MONDAY + 7 * H + 60_000, MONDAY + 12 * H);
        assert_eq!(blocked, 0);
        assert_eq!(sleeps.len(), 1, "{sleeps:?}");
        let after_window = (sleeps[0] - MONDAY - 8 * H) / 60_000;
        // The hold stamps the countdown up to its last tick in the window.
        assert!(
            (119..=122).contains(&after_window),
            "slept {after_window} min after the window"
        );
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

    /// One minute of ticks from `from` to `to` (local), through the shells'
    /// one entry ([`CremaCore::presence_tick`]): the Sleeps sent and the
    /// blocked events.
    fn run_idle(core: &mut CremaCore, from: i64, to: i64) -> (Vec<i64>, usize) {
        let mut sleeps = Vec::new();
        let mut blocked = 0;
        let mut t = from;
        while t < to {
            let out = presence_at(core, t);
            blocked += out
                .events
                .iter()
                .filter(|e| matches!(e, Event::IdleSleepBlocked { .. }))
                .count();
            if state_writes(&out).iter().any(|w| w.first() == Some(&0)) {
                sleeps.push(t);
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

    /// The same times on a classic DE1 hold nothing: its wake has no window
    /// of its own (X36).
    #[test]
    fn a_classic_machine_does_not_hold() {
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
        // A second sleep time past the 30-minute window cuts nothing.
        edited.sleeps.push(SleepTime {
            hour: 23,
            minute: 0,
            days: vec![],
            enabled: true,
        });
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

    const M: i64 = 60_000;

    /// One tick at local `local` with the core's clock in step (local 0 =
    /// core 0 at `MONDAY`).
    fn tick_at(core: &mut CremaCore, local: i64) -> CoreOutput {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.schedule_tick(local, local, Duration::from_millis(since))
    }

    /// The shells' one tick at local `local`, both clocks in step.
    fn presence_at(core: &mut CremaCore, local: i64) -> CoreOutput {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.presence_tick(local, local, Duration::from_millis(since), since)
    }

    /// A machine state report at local `local`.
    fn state_at(core: &mut CremaCore, state: u8, local: i64) {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.on_notification(Source::De1State, &[state, 0], since);
    }

    /// A 07:00 wake every day, no sleep times.
    fn wake_only() -> MachineSchedule {
        let mut s = schedule();
        s.wakes[0].days.clear();
        s.wakes[0].keep_awake_min = None;
        s.sleeps.clear();
        s
    }

    /// S1: the user woke the machine at 06:50, so the 07:00 wake writes
    /// nothing, and the schedule sleeps nothing after it. With a finite
    /// "Sleep after" (30 min) the idle sleep alone sleeps it, once, 30 min
    /// after the wake time, where its countdown starts over (#1026 review
    /// 10). With "Sleep after" = Never that wake is the user's, not an
    /// unattended one: no 2 h cap, it stays awake (#954 item 3; a classic
    /// DE1 has no window of its own, X36).
    #[test]
    fn a_wake_that_woke_nothing_sleeps_nothing() {
        for minutes in [30, 0] {
            let mut core = linked(0);
            core.de1_machine_model = Some(1);
            core.idle_sleep(IdleSleepInput::Configure { minutes }, 0);
            core.set_machine_schedule(wake_only(), MONDAY);
            state_at(&mut core, 2, MONDAY + 6 * H + 50 * M); // the user wakes it
            let (sleeps, blocked) = run_idle(&mut core, MONDAY + 6 * H + 50 * M, MONDAY + 7 * H);
            assert!(sleeps.is_empty(), "{minutes}: {sleeps:?}");
            let out = presence_at(&mut core, MONDAY + 7 * H);
            assert!(state_writes(&out).is_empty(), "{minutes}");
            assert!(!out.events.contains(&Event::ScheduleWoke), "{minutes}");
            let (sleeps, more) = run_idle(&mut core, MONDAY + 7 * H + M, MONDAY + 12 * H);
            assert_eq!(blocked + more, 0, "{minutes}");
            if minutes == 0 {
                assert!(sleeps.is_empty(), "Never holds: {sleeps:?}");
                assert_eq!(core.idle_sleep_due_ms(), None);
            } else {
                assert_eq!(sleeps, vec![MONDAY + 7 * H + 30 * M], "one idle Sleep");
            }
        }
    }

    /// #1026 review 7: the idle countdown runs out on the very tick the
    /// 07:00 wake comes due. The one entry runs the schedule first, and the
    /// wake time starts the countdown over: nothing sleeps the machine at
    /// 07:00, and the idle sleep comes a full "Sleep after" later.
    #[test]
    fn a_wake_due_as_the_countdown_runs_out_wins() {
        let mut core = linked(2);
        core.de1_machine_model = Some(1);
        core.set_machine_schedule(wake_only(), MONDAY);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 30 }, 0);
        let (sleeps, _) = run_idle(&mut core, MONDAY + 6 * H + 30 * M, MONDAY + 7 * H);
        assert!(sleeps.is_empty());
        assert_eq!(
            core.idle_sleep_due_ms(),
            Some(u64::try_from(7 * H).unwrap()),
            "due on the wake's tick"
        );
        let (sleeps, _) = run_idle(&mut core, MONDAY + 7 * H, MONDAY + 8 * H);
        assert_eq!(sleeps, vec![MONDAY + 7 * H + 30 * M]);
    }

    /// #1026 review 1: an edit keeps a pending wake however many edits come
    /// before the link does: each compares the occurrence itself, not the
    /// runner's watermark (which the first edit moved to 07:02).
    #[test]
    fn edits_keep_a_pending_wake_however_many() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
        // Due at a tick 30 s past the occurrence.
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 30_000)).is_empty());
        let mut edited = wake_only();
        for (k, hour) in [21, 22, 23].into_iter().enumerate() {
            edited.sleeps = vec![SleepTime {
                hour,
                minute: 0,
                days: vec![],
                enabled: true,
            }];
            let at = MONDAY + 7 * H + (2 + i64::try_from(k).unwrap()) * M;
            core.set_machine_schedule(edited.clone(), at);
        }
        core.reset();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        state_at(&mut core, 0, MONDAY + 7 * H + 5 * M);
        let out = tick_at(&mut core, MONDAY + 7 * H + 6 * M);
        assert!(out.events.contains(&Event::ScheduleWoke));
        assert_eq!(state_writes(&out).len(), 1);
    }

    /// #1026 review 2: the 22:00 sleep finds the machine already asleep (its
    /// idle timer slept it earlier). That answers it: someone waking it at
    /// the group head at 22:04 is left awake.
    #[test]
    fn a_sleep_time_on_a_sleeping_machine_leaves_a_later_wake_alone() {
        let mut core = linked(0);
        core.set_machine_schedule(schedule(), MONDAY);
        let out = tick_at(&mut core, MONDAY + 22 * H);
        assert!(out.events.contains(&Event::ScheduleDue {
            action: ScheduleAction::Sleep
        }));
        assert!(state_writes(&out).is_empty());
        state_at(&mut core, 2, MONDAY + 22 * H + 4 * M); // a button wake
        for k in 5..=12 {
            let out = tick_at(&mut core, MONDAY + 22 * H + k * M);
            assert!(state_writes(&out).is_empty(), "nothing at 22:{k:02}");
        }
    }

    /// #1026 review 3: the 07:00 wake goes out, and the link drops before
    /// the machine shows it. The machine reports Sleep on the next link, so
    /// the wake goes out once more, within the grace; on the link it went
    /// out on, the report is the answer, so it never goes out twice there;
    /// and a third link gets nothing (two writes at most).
    #[test]
    fn a_wake_lost_with_the_link_goes_out_once_more() {
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert_eq!(state_writes(&out).len(), 1);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + M)).is_empty());
        let relink = |core: &mut CremaCore, at: i64| {
            core.de1_link_lost();
            core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
            core.reset();
            core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
            state_at(core, 0, at);
        };
        relink(&mut core, MONDAY + 7 * H + 2 * M);
        let out = tick_at(&mut core, MONDAY + 7 * H + 3 * M);
        assert_eq!(state_writes(&out).len(), 1, "once more on the new link");
        assert!(out.events.contains(&Event::ScheduleWoke));
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 4 * M)).is_empty());
        relink(&mut core, MONDAY + 7 * H + 5 * M);
        assert!(
            state_writes(&tick_at(&mut core, MONDAY + 7 * H + 6 * M)).is_empty(),
            "two writes at most"
        );
        // A machine seen awake answers it: nothing more, ever.
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        assert_eq!(state_writes(&tick_at(&mut core, MONDAY + 7 * H)).len(), 1);
        state_at(&mut core, 21, MONDAY + 7 * H + 10_000);
        relink(&mut core, MONDAY + 7 * H + 2 * M);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + 3 * M)).is_empty());
    }

    /// #1026 review (d): the 22:00 Sleep goes out, and before the machine
    /// shows it someone starts steaming at the group head. That overrules
    /// it: a reconnect within the grace finding the machine idle again gets
    /// no second Sleep.
    #[test]
    fn a_flow_started_after_a_sleep_time_drops_it() {
        let mut core = linked(2);
        core.set_machine_schedule(schedule(), MONDAY);
        let out = tick_at(&mut core, MONDAY + 22 * H);
        assert_eq!(state_writes(&out), vec![vec![0]]);
        state_at(&mut core, 5, MONDAY + 22 * H + 10_000); // Steam
        state_at(&mut core, 2, MONDAY + 22 * H + M);
        core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
        core.reset();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        state_at(&mut core, 2, MONDAY + 22 * H + 2 * M);
        for k in 3..=9 {
            let out = tick_at(&mut core, MONDAY + 22 * H + k * M);
            assert!(state_writes(&out).is_empty(), "nothing at 22:{k:02}");
        }
    }

    /// #1026 review 6: a 22:00 sleep waits out a shot; the shot ends, and the
    /// user asks for steam before the machine reports it. The sleep shares
    /// the fence every core-initiated write has: no Sleep while the steam
    /// request is on its way, though the last report still says Idle.
    #[test]
    fn a_sleep_time_never_races_a_flow_request() {
        let mut core = linked(4); // Espresso
        core.set_machine_schedule(schedule(), MONDAY);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 22 * H)).is_empty());
        state_at(&mut core, 2, MONDAY + 22 * H + M);
        core.post_shot_settle = None;
        let steam = core.request_machine_state(MachineState::Steam);
        assert!(
            !state_writes(&steam).is_empty(),
            "the steam request went out"
        );
        let out = tick_at(&mut core, MONDAY + 22 * H + M + 1000);
        assert!(
            state_writes(&out).is_empty(),
            "no Sleep behind the steam request"
        );
        assert!(core.state_write_contended());
    }

    /// #954 item 2: the 07:00 wake comes due while the DE1 is dropping and
    /// the user edits the schedule at 07:02. An edit that keeps 07:00 (here
    /// it adds an evening sleep time) keeps the wake waiting for the link;
    /// one that moves or disables it, or turns the schedule off, drops it.
    #[test]
    fn an_edit_keeps_a_pending_wake_only_while_the_schedule_has_it() {
        type Edit = fn(&mut MachineSchedule);
        let edits: [(&str, Edit, bool); 4] = [
            (
                "adds a sleep time",
                |s| {
                    s.sleeps.push(SleepTime {
                        hour: 22,
                        minute: 0,
                        days: vec![],
                        enabled: true,
                    });
                },
                true,
            ),
            ("moves the wake", |s| s.wakes[0].minute = 30, false),
            ("disables the wake", |s| s.wakes[0].enabled = false, false),
            ("turns the schedule off", |s| s.enabled = false, false),
        ];
        for (what, edit, kept) in edits {
            let mut core = linked(0);
            core.set_machine_schedule(wake_only(), MONDAY);
            core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
            assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H)).is_empty());
            let mut edited = wake_only();
            edit(&mut edited);
            core.set_machine_schedule(edited, MONDAY + 7 * H + 2 * M);
            core.reset();
            core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
            state_at(&mut core, 0, MONDAY + 7 * H + 3 * M);
            let out = tick_at(&mut core, MONDAY + 7 * H + 4 * M);
            assert_eq!(
                out.events.contains(&Event::ScheduleWoke),
                kept,
                "an edit that {what}"
            );
            assert_eq!(state_writes(&out).len(), usize::from(kept), "{what}");
        }
    }

    /// The same for a sleep time waiting out a busy machine: an edit that
    /// keeps 22:00 keeps it; one that removes it drops it.
    #[test]
    fn an_edit_keeps_a_pending_sleep_only_while_the_schedule_has_it() {
        for keep in [true, false] {
            let mut core = linked(4); // a shot runs at 22:00
            let mut s = wake_only();
            s.sleeps.push(SleepTime {
                hour: 22,
                minute: 0,
                days: vec![],
                enabled: true,
            });
            core.set_machine_schedule(s.clone(), MONDAY);
            assert!(state_writes(&tick_at(&mut core, MONDAY + 22 * H)).is_empty());
            if keep {
                s.wakes[0].hour = 6;
            } else {
                s.sleeps.clear();
            }
            core.set_machine_schedule(s, MONDAY + 22 * H + M);
            state_at(&mut core, 2, MONDAY + 22 * H + 2 * M);
            let out = tick_at(&mut core, MONDAY + 22 * H + 3 * M);
            assert_eq!(
                out.events.contains(&Event::ScheduleSlept),
                keep,
                "keep={keep}"
            );
        }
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

    /// #968: a widget Sleep while the 07:00 wake waits out a DE1 that is
    /// dropping cancels that wake: the user's last ask wins. The window
    /// asks before the reconnect's first report (`NotReady`), and the wake
    /// doesn't go out after it. A read-only mirror's call changes nothing.
    #[test]
    fn a_headless_sleep_drops_a_scheduled_wake_still_waiting() {
        for (read_only, wakes) in [(false, false), (true, true)] {
            let mut core = linked(0);
            core.set_machine_schedule(wake_only(), MONDAY);
            core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
            assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H)).is_empty());
            core.read_only = read_only;
            let (outcome, out) = core.headless_sleep(secs(7 * 3600 + 60));
            assert!(state_writes(&out).is_empty());
            assert_ne!(outcome, crate::HeadlessOutcome::Sent);
            core.read_only = false;
            core.reset();
            core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
            state_at(&mut core, 0, MONDAY + 7 * H + 2 * M);
            let out = tick_at(&mut core, MONDAY + 7 * H + 3 * M);
            assert_eq!(
                out.events.contains(&Event::ScheduleWoke),
                wakes,
                "read_only={read_only}"
            );
        }
    }

    /// S4: a Bengle keeps its firmware window; its sleep times still run.
    #[test]
    fn a_bengle_keeps_sleep_times() {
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

    // ── The alarm's hand-over (B1-4) ─────────────────────────────────────

    /// The alarm at local `local` for the 07:00 occurrence on MONDAY,
    /// resolved to `due` (UTC = local here), with the core's clock in step.
    fn alarm_at(
        core: &mut CremaCore,
        occurrence: i64,
        due: i64,
        local: i64,
    ) -> crate::HeadlessAnswer {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.schedule_alarm(occurrence, due, local, local, Duration::from_millis(since))
    }

    /// A process the alarm started: its prefs load rebases the runner past
    /// the occurrence, so the tick never fires it, but the alarm hands it
    /// over once, as the schedule's own wake (SchedIdle, unattended).
    #[test]
    fn the_alarm_hands_its_occurrence_over_once_after_a_cold_start() {
        let due = MONDAY + 7 * H;
        let mut core = linked(0);
        core.de1_firmware_build = Some(1293);
        core.set_machine_schedule(wake_only(), due + 3_000);
        assert!(
            state_writes(&tick_at(&mut core, due + 4_000)).is_empty(),
            "rebased"
        );
        let answer = alarm_at(&mut core, due, due, due + 5_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Sent);
        assert_eq!(
            state_writes(&answer.out),
            vec![vec![MachineState::SchedIdle as u8]]
        );
        assert!(answer.out.events.contains(&Event::ScheduleWoke));
        assert!(answer.out.events.contains(&Event::ScheduleDue {
            action: ScheduleAction::Wake
        }));
        let id = answer.intent.expect("stands until the machine reports");
        // The same alarm again (or the tick) is the same intent: no write.
        let again = alarm_at(&mut core, due, due, due + 6_000);
        assert_eq!(again.intent, Some(id));
        assert!(state_writes(&again.out).is_empty());
        assert!(state_writes(&tick_at(&mut core, due + 7_000)).is_empty());
        // Answered: the occurrence is latched, nothing is asked again.
        state_at(&mut core, 2, due + 8_000);
        assert!(matches!(
            core.power_status(id),
            crate::PowerStatus::Ended(crate::PowerEnd::Answered { sent: true })
        ));
        state_at(&mut core, 0, due + 9_000);
        let late = alarm_at(&mut core, due, due, due + 10_000);
        assert_eq!(late.outcome, crate::HeadlessOutcome::Gone);
        assert_eq!(late.intent, None);
        assert!(state_writes(&late.out).is_empty());
        assert!(state_writes(&tick_at(&mut core, due + 11_000)).is_empty());
    }

    /// The tick fired the occurrence first: the alarm adopts its intent
    /// and writes nothing more; once it ended, the alarm asks nothing.
    #[test]
    fn the_tick_and_the_alarm_never_wake_twice() {
        let due = MONDAY + 7 * H;
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let ticked = tick_at(&mut core, due + 1_000);
        assert_eq!(state_writes(&ticked).len(), 1);
        let answer = alarm_at(&mut core, due, due, due + 2_000);
        assert!(state_writes(&answer.out).is_empty());
        assert!(answer.intent.is_some(), "the tick's intent, adopted");
        state_at(&mut core, 2, due + 3_000);
        state_at(&mut core, 0, due + 60_000);
        let answer = alarm_at(&mut core, due, due, due + 61_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&answer.out).is_empty());
    }

    /// Asked with no link, the alarm's wake waits in the core and goes out
    /// on the first tick after the machine's report, within the grace only.
    #[test]
    fn the_alarm_waits_for_the_link_within_the_grace() {
        let due = MONDAY + 7 * H;
        for (report, wakes) in [
            (due + 60_000, true),
            (due + SCHEDULE_GRACE_MS + 60_000, false),
        ] {
            let mut core = CremaCore::new();
            core.set_machine_schedule(wake_only(), due + 1_000);
            let answer = alarm_at(&mut core, due, due, due + 2_000);
            assert_eq!(answer.outcome, crate::HeadlessOutcome::NotReady);
            assert!(answer.intent.is_some());
            core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
            state_at(&mut core, 0, report);
            let out = tick_at(&mut core, report + 1_000);
            assert_eq!(
                state_writes(&out).len(),
                usize::from(wakes),
                "report at {report}"
            );
        }
    }

    /// What the alarm refuses, asking and latching nothing: a wake the
    /// schedule no longer has, a schedule turned off, an alarm early or
    /// past its grace, a sleep time due since, a mirror.
    #[test]
    fn the_alarm_refuses_what_is_not_due() {
        let due = MONDAY + 7 * H;
        let refused = |edit: &dyn Fn(&mut CremaCore) -> (i64, i64, i64)| {
            let mut core = linked(0);
            core.set_machine_schedule(wake_only(), MONDAY);
            let (occurrence, at, local) = edit(&mut core);
            let answer = alarm_at(&mut core, occurrence, at, local);
            assert!(state_writes(&answer.out).is_empty());
            assert!(answer.intent.is_none());
            answer.outcome
        };
        let gone = crate::HeadlessOutcome::Gone;
        // Moved to 07:05 since the alarm was armed.
        assert_eq!(
            refused(&|core| {
                let mut s = wake_only();
                s.wakes[0].minute = 5;
                core.set_machine_schedule(s, MONDAY);
                (due, due, due + 1_000)
            }),
            gone
        );
        // Turned off.
        assert_eq!(
            refused(&|core| {
                let mut s = wake_only();
                s.enabled = false;
                core.set_machine_schedule(s, MONDAY);
                (due, due, due + 1_000)
            }),
            gone
        );
        // A day-old occurrence with a fresh instant: the local clock bound.
        assert_eq!(refused(&|_| (due - 24 * H, due, due + 1_000)), gone);
        // Not a wake time at all (07:01).
        assert_eq!(refused(&|_| (due + M, due + M, due + M + 1_000)), gone);
        // Early, and past the grace.
        assert_eq!(refused(&|_| (due, due, due - 1)), gone);
        assert_eq!(refused(&|_| (due, due, due + SCHEDULE_GRACE_MS + 1)), gone);
        // A sleep time at 07:05 has come since.
        assert_eq!(
            refused(&|core| {
                let mut s = wake_only();
                s.sleeps.push(SleepTime {
                    hour: 7,
                    minute: 5,
                    days: vec![],
                    enabled: true,
                });
                core.set_machine_schedule(s, MONDAY);
                (due, due, due + 6 * M)
            }),
            gone
        );
        // A mirror.
        assert_eq!(
            refused(&|core| {
                core.set_read_only(true);
                (due, due, due + 1_000)
            }),
            crate::HeadlessOutcome::ReadOnly
        );
        // A refusal latched nothing: the same occurrence, on time, wakes.
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), due + 1_000);
        assert!(alarm_at(&mut core, due, due, due - 1).intent.is_none());
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, due + 2_000).out).len(),
            1
        );
    }

    /// The grace's edge: on the dot of it still wakes.
    #[test]
    fn the_alarm_wakes_up_to_the_end_of_its_grace() {
        let due = MONDAY + 7 * H;
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let last = due + SCHEDULE_GRACE_MS;
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, last).out).len(),
            1
        );
    }

    /// The tick in a running session fired a later wake for the same
    /// instant (two times a spring-forward skips, both at the gap's end):
    /// the alarm for the earlier one is that wake, not a second.
    #[test]
    fn the_alarm_adopts_the_schedules_wake_for_a_later_occurrence() {
        let mut s = wake_only();
        s.wakes[0].hour = 2;
        s.wakes[0].minute = 15;
        let mut later = s.wakes[0].clone();
        later.minute = 45;
        s.wakes.push(later);
        let mut core = linked(0);
        core.set_machine_schedule(s, MONDAY);
        let gap_end = MONDAY + 3 * H;
        let utc = gap_end - H;
        // The tick before the jump, then at 03:00 with the offset an hour on.
        let _ = core.schedule_tick(MONDAY + 2 * H - 30_000, utc - 30_000, secs(1));
        let ticked = core.schedule_tick(gap_end, utc, secs(2));
        assert_eq!(state_writes(&ticked).len(), 1);
        let answer = core.schedule_alarm(MONDAY + 2 * H + 15 * M, utc, gap_end, utc, secs(3));
        assert!(state_writes(&answer.out).is_empty());
        assert!(answer.intent.is_some(), "the tick's 02:45 wake");
    }

    /// A sleep in the same minute as the wake: the wake, as the tick does.
    #[test]
    fn the_alarm_wins_a_tie_with_a_sleep_time() {
        let due = MONDAY + 7 * H;
        let mut core = linked(0);
        let mut s = wake_only();
        s.sleeps.push(SleepTime {
            hour: 7,
            minute: 0,
            days: vec![],
            enabled: true,
        });
        core.set_machine_schedule(s, due + 1_000);
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, due + 2_000).out).len(),
            1
        );
    }

    /// Spring forward: 02:30 doesn't exist, so the shell armed the alarm for
    /// the gap's end, 03:00 local. It is 30 min past the occurrence on the
    /// local clock but on time, so it wakes.
    #[test]
    fn the_alarm_for_a_time_the_clock_skipped_wakes_at_the_gap_end() {
        let occurrence = MONDAY + 2 * H + 30 * M;
        let gap_end_utc = MONDAY + 2 * H; // local 03:00, the offset 1 h larger
        let mut core = linked(0);
        let mut s = wake_only();
        s.wakes[0].hour = 2;
        s.wakes[0].minute = 30;
        core.set_machine_schedule(s, MONDAY + 3 * H);
        let answer = core.schedule_alarm(
            occurrence,
            gap_end_utc,
            MONDAY + 3 * H,
            gap_end_utc,
            secs(1),
        );
        assert_eq!(state_writes(&answer.out).len(), 1);
    }

    /// The latch survives a new link (a core reset) and the start's rebase.
    #[test]
    fn the_latch_survives_a_new_link() {
        let due = MONDAY + 7 * H;
        let mut core = linked(0);
        core.set_machine_schedule(wake_only(), due + 1_000);
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, due + 2_000).out).len(),
            1
        );
        state_at(&mut core, 2, due + 3_000);
        core.reset();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 4_000);
        state_at(&mut core, 0, due + 5_000);
        let answer = alarm_at(&mut core, due, due, due + 6_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&answer.out).is_empty());
    }

    /// #1029 (1026-9): fall back repeats 01:00-02:00. The 01:30 wake fired
    /// in the first pass; an edit inside the repeated hour rebases the
    /// runner to the second 01:10, and the second 01:30 still doesn't wake
    /// the machine again.
    #[test]
    fn an_edit_inside_a_repeated_hour_never_fires_an_occurrence_twice() {
        let at = MONDAY + H + 30 * M;
        let mut s = wake_only();
        s.wakes[0].hour = 1;
        s.wakes[0].minute = 30;
        let mut core = linked(0);
        core.set_machine_schedule(s.clone(), MONDAY);
        let utc = MONDAY; // UTC = local in the first pass
        assert_eq!(
            state_writes(&core.schedule_tick(at, utc + H + 30 * M, secs(1))).len(),
            1
        );
        state_at(&mut core, 2, at + 1_000);
        state_at(&mut core, 0, at + 2_000);
        // Second pass: local is an hour behind UTC now. An unrelated edit at
        // the second 01:10.
        s.sleeps.push(SleepTime {
            hour: 23,
            minute: 0,
            days: vec![],
            enabled: true,
        });
        core.set_machine_schedule(s, MONDAY + H + 10 * M);
        let out = core.schedule_tick(at, utc + 2 * H + 30 * M, secs(3_600));
        assert!(state_writes(&out).is_empty(), "the second 01:30");
    }

    /// The same for a sleep time: the second 01:30 doesn't sleep a machine
    /// someone woke in the repeated hour.
    #[test]
    fn an_edit_inside_a_repeated_hour_never_fires_a_sleep_twice() {
        let at = MONDAY + H + 30 * M;
        let mut s = wake_only();
        s.wakes.clear();
        s.sleeps.push(SleepTime {
            hour: 1,
            minute: 30,
            days: vec![],
            enabled: true,
        });
        let mut core = linked(2);
        core.set_machine_schedule(s.clone(), MONDAY);
        let utc = MONDAY;
        assert_eq!(
            state_writes(&core.schedule_tick(at, utc + H + 30 * M, secs(1))).len(),
            1
        );
        state_at(&mut core, 0, at + 1_000);
        state_at(&mut core, 2, at + 2_000);
        s.wakes.push(WakeTime {
            hour: 23,
            minute: 0,
            days: vec![],
            enabled: true,
            keep_awake_min: None,
        });
        core.set_machine_schedule(s, MONDAY + H + 10 * M);
        let out = core.schedule_tick(at, utc + 2 * H + 30 * M, secs(3_600));
        assert!(state_writes(&out).is_empty(), "the second 01:30");
    }
}
