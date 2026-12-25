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
    Due, MachineSchedule, SCHEDULE_GRACE_MS, ScheduleAction, firmware_wake_windows,
    seconds_since_sunday,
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

/// [`SCHEDULE_GRACE_MS`] on the core's clock.
const SCHEDULE_GRACE: Duration = Duration::from_millis(SCHEDULE_GRACE_MS.unsigned_abs());

/// The first firmware whose scheduled wake (`SchedIdle`) works (de1app
/// `machine.tcl:1248-1251`).
pub(crate) const SCHED_IDLE_MIN_FIRMWARE: u32 = 1293;

/// The schedule's alarm (B1-4), as the shell armed it: what it carries to
/// prove it may still wake the machine ([`CremaCore::schedule_alarm`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleTicket {
    /// The wake occurrence it was armed for, local ms
    /// ([`schedule_next_due`](de1_domain::schedule_next_due)).
    pub occurrence_ms: i64,
    /// The instant the shell resolved it to in its zone, UTC ms (the end of
    /// the gap for a time a spring-forward skips).
    pub due_utc_ms: i64,
    /// The schedule revision it was armed under
    /// ([`CremaCore::set_schedule_revision`]).
    pub revision: u64,
    /// The DE1 it was armed for (the shell's device id).
    pub machine: String,
}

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
            let late = u64::try_from(local_ms.saturating_sub(occurrence_ms)).unwrap_or(0);
            if !self.schedule_overruled(late) {
                let _ = self.ask_power(
                    action,
                    PowerSource::Schedule { occurrence_ms },
                    PowerDeadline::Local {
                        until: local_ms + SCHEDULE_GRACE_MS,
                        core: self.clock + SCHEDULE_GRACE,
                    },
                    false,
                );
            }
        }
        self.admit_power(Some(local_ms), None, &mut out);
        self.schedule_hold = self.in_bengle_window(local_ms);
        self.check_bengle_found_awake();
        self.bengle_push_timeout();
        self.maybe_push_bengle_schedule(local_ms, &mut out);
        self.maybe_resync_bengle_clock(local_ms, &mut out);
        out
    }

    /// The schedule's alarm (B1-4, session-holder deep dive §7.4): a shell
    /// that armed `ticket` hands it over when it fires, at local `local_ms`,
    /// UTC `utc_ms` and core clock `now`, in a session it may just have
    /// started for it. Nothing is asked unless the ticket still holds:
    ///
    /// - armed under the schedule revision the shell last committed (an
    ///   edit since, even one undone, makes it stale);
    /// - inside the grace after its instant, by the UTC clock.
    ///
    /// Then the schedule decides as the tick does: the runner fires what is
    /// due at this instant by the tick's own selection and tie rule, over
    /// the occurrences its latch has not seen
    /// ([`ScheduleRunner::alarm`](de1_domain::wake_schedule::ScheduleRunner::alarm)),
    /// so the later of several times a spring-forward skipped wins, a sleep
    /// due after the wake wins, and each occurrence fires once whichever of
    /// the tick and the alarm gets there first. A wake becomes the same power
    /// intent the tick asks ([`PowerSource::Schedule`]), bound to the
    /// ticket's DE1 (it goes out only to that machine, seen as a classic
    /// one), with its deadline on the core's clock at the instant plus the
    /// grace. Neither asks over a user's or unattended ask made after the
    /// instant. A schedule wake already standing is the answer. Otherwise,
    /// with nothing to wake, [`HeadlessOutcome::Gone`](crate::HeadlessOutcome::Gone)
    /// and no intent. Nothing on a read-only mirror.
    pub fn schedule_alarm(
        &mut self,
        ticket: &ScheduleTicket,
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
        let late = utc_ms
            .checked_sub(ticket.due_utc_ms)
            .filter(|late| (0..=SCHEDULE_GRACE_MS).contains(late));
        let standing = self.power_intent().filter(|i| {
            i.action == PowerAction::Wake && matches!(i.source, PowerSource::Schedule { .. })
        });
        let asked = match (late, standing) {
            _ if self.power_auth.schedule_revision != Some(ticket.revision) => None,
            (None, _) => None,
            (Some(_), Some(intent)) => Some(intent.id),
            (Some(late), None) => self.alarm_ask(ticket, late, local_ms, &mut out),
        };
        let Some(id) = asked else {
            return HeadlessAnswer {
                outcome: HeadlessOutcome::Gone,
                intent: None,
                out,
            };
        };
        let outcome = self.admit_power(Some(local_ms), None, &mut out).outcome();
        let intent = self.power_intent().filter(|i| i.id == id).map(|i| i.id);
        HeadlessAnswer {
            outcome,
            intent,
            out,
        }
    }

    /// The alarm's occurrence, `late` ms after its instant: what the
    /// runner fires there, and the wake's intent if it is one.
    fn alarm_ask(
        &mut self,
        ticket: &ScheduleTicket,
        late: i64,
        local_ms: i64,
        out: &mut CoreOutput,
    ) -> Option<u32> {
        // A spring-forward the alarm was resolved across: the local clock
        // ran on further than the UTC one since the occurrence.
        let jump = local_ms
            .saturating_sub(ticket.occurrence_ms)
            .saturating_sub(late);
        let (due, occurrence_ms) = self.schedule_runner.alarm(&self.schedule, local_ms, jump)?;
        out.events.push(Event::ScheduleDue {
            action: due.action(),
        });
        let late_ms = u64::try_from(late).unwrap_or(0);
        if due != Due::Wake || self.schedule_overruled(late_ms) {
            return None;
        }
        let instant = self.clock.saturating_sub(Duration::from_millis(late_ms));
        let id = self.ask_power(
            PowerAction::Wake,
            PowerSource::Schedule { occurrence_ms },
            PowerDeadline::Core(instant + SCHEDULE_GRACE),
            false,
        )?;
        self.power_auth.machine = Some((id, ticket.machine.trim().to_uppercase()));
        Some(id)
    }

    /// A schedule occurrence that came due `late_ms` ago yields to a user's
    /// or unattended ask made since (B1-4 review 6): ordered by when the
    /// occurrence was due, not when it reached the core.
    fn schedule_overruled(&self, late_ms: u64) -> bool {
        let instant = self.clock.saturating_sub(Duration::from_millis(late_ms));
        self.power_auth
            .last_attended_ask
            .is_some_and(|asked| asked >= instant)
    }

    /// The occurrence latch (B1-4), local ms: the latest wake and sleep
    /// occurrence fired, by the tick or the alarm. A shell keeps it across a
    /// restart ([`restore_schedule_latch`](Self::restore_schedule_latch)) and
    /// reads it after each [`Event::ScheduleDue`].
    pub fn schedule_latch(&self) -> (Option<i64>, Option<i64>) {
        self.schedule_runner.latch()
    }

    /// Restore a latch kept from an earlier run: an occurrence it holds
    /// never fires again. It only moves on.
    pub fn restore_schedule_latch(&mut self, wake: Option<i64>, sleep: Option<i64>) {
        self.schedule_runner.restore_latch(wake, sleep);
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

    /// The link drops at `down` and comes back at `up` with the machine
    /// reporting `state`; the schedule and idle ticks run all along.
    fn away(core: &mut CremaCore, down: i64, up: i64, state: u8) -> Vec<i64> {
        let ms = |t: i64| u64::try_from(t - MONDAY).unwrap();
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, ms(down));
        let (sleeps, _) = run_idle(core, down, up);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, ms(up));
        state_at(core, state, up);
        sleeps
    }

    /// #1029 (1026-8): a Bengle asleep when the link dropped wakes itself
    /// for its 07:00-08:00 window while Crema is away, and Crema is back
    /// only after the schedule's grace, so no wake intent is left to note
    /// it. Found awake in its window, the wake is unattended all the same:
    /// with Never the window's hold keeps it awake and the cap sleeps it
    /// 2 h after the window. Found awake after the window, it is not known
    /// to be the window's, and Never holds. A model read after the first
    /// report is waited for.
    #[test]
    fn a_bengle_found_awake_in_its_window_after_the_grace_gets_the_cap() {
        for (back, capped, model_late) in [
            (7 * H + 20 * 60_000, true, false),
            (7 * H + 20 * 60_000, true, true),
            (8 * H + 20 * 60_000, false, false),
        ] {
            let mut core = bengle(0);
            let mut s = wake_only();
            s.wakes[0].keep_awake_min = Some(60);
            core.idle_sleep(IdleSleepInput::Configure { minutes: 0 }, 0);
            core.set_machine_schedule(s, MONDAY);
            if model_late {
                // A new link reads the model after its first state report.
                core.de1_machine_model = None;
            }
            let mut sleeps = away(&mut core, MONDAY + 6 * H, MONDAY + back, 2);
            assert!(sleeps.is_empty(), "nothing sent while away: {sleeps:?}");
            if model_late {
                tick_at(&mut core, MONDAY + back + 1_000);
                core.de1_machine_model = Some(128);
            }
            let (later, blocked) = run_idle(&mut core, MONDAY + back + 60_000, MONDAY + 12 * H);
            sleeps.extend(later);
            assert_eq!(blocked, 0);
            if capped {
                assert_eq!(sleeps.len(), 1, "{sleeps:?}");
                let after_window = (sleeps[0] - MONDAY - 8 * H) / 60_000;
                assert!(
                    (119..=122).contains(&after_window),
                    "slept {after_window} min after the window"
                );
            } else {
                assert!(
                    sleeps.is_empty(),
                    "found awake after its window: {sleeps:?}"
                );
            }
        }
    }

    /// #1029 (1026-8): a Bengle found awake in its window that sleeps again
    /// before the next tick (someone slept it) is not left with a cap
    /// waiting: a wake at the group head soon after is the user's, and
    /// Never holds.
    #[test]
    fn a_bengle_asleep_again_by_the_tick_gets_no_cap() {
        let mut core = bengle(0);
        let mut s = wake_only();
        s.wakes[0].keep_awake_min = Some(60);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 0 }, 0);
        core.set_machine_schedule(s, MONDAY);
        let back = MONDAY + 7 * H + 20 * 60_000;
        let mut sleeps = away(&mut core, MONDAY + 6 * H, back, 2);
        state_at(&mut core, 0, back + 20_000);
        let (later, _) = run_idle(&mut core, back + 60_000, back + 120_000);
        sleeps.extend(later);
        // Woken again at the group head a minute later.
        state_at(&mut core, 2, back + 120_000);
        let (later, _) = run_idle(&mut core, back + 180_000, MONDAY + 14 * H);
        sleeps.extend(later);
        assert!(sleeps.is_empty(), "{sleeps:?}");
    }

    /// #1104 review 2: Crema is back after the grace and finds the Bengle
    /// asleep (its window's wake didn't happen, or it was slept), and the
    /// user wakes it at the group head before the next tick; or Crema finds
    /// it awake and the user touches Crema's screen before the tick. Either
    /// way the wake is the user's: Never holds.
    #[test]
    fn a_users_wake_or_touch_before_the_tick_keeps_never() {
        for touched in [false, true] {
            let mut core = bengle(0);
            let mut s = wake_only();
            s.wakes[0].keep_awake_min = Some(60);
            core.idle_sleep(IdleSleepInput::Configure { minutes: 0 }, 0);
            core.set_machine_schedule(s, MONDAY);
            let back = MONDAY + 7 * H + 20 * 60_000;
            let found = if touched { 2 } else { 0 };
            let mut sleeps = away(&mut core, MONDAY + 6 * H, back, found);
            if touched {
                core.idle_sleep(
                    IdleSleepInput::Activity {
                        kind: IdleActivity::Touch,
                    },
                    u64::try_from(back + 10_000 - MONDAY).unwrap(),
                );
            } else {
                // Woken at the group head.
                state_at(&mut core, 2, back + 10_000);
            }
            let (later, _) = run_idle(&mut core, back + 60_000, MONDAY + 14 * H);
            sleeps.extend(later);
            assert!(sleeps.is_empty(), "touched={touched}: {sleeps:?}");
        }
    }

    /// #1029 (1026-8): a link that flaps inside the window, the Bengle
    /// awake on both sides and in use at Crema's screen, is no new wake:
    /// Never holds.
    #[test]
    fn a_bengle_seen_awake_before_a_drop_in_its_window_keeps_never() {
        let mut core = bengle(2);
        let mut s = wake_only();
        s.wakes[0].keep_awake_min = Some(60);
        core.idle_sleep(IdleSleepInput::Configure { minutes: 0 }, 0);
        core.set_machine_schedule(s, MONDAY);
        run_idle(&mut core, MONDAY + 7 * H, MONDAY + 7 * H + 2 * 60_000);
        // Used at the screen after the window began: attended (X36a).
        core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            u64::try_from(7 * H + 2 * 60_000).unwrap(),
        );
        run_idle(
            &mut core,
            MONDAY + 7 * H + 2 * 60_000,
            MONDAY + 7 * H + 5 * 60_000,
        );
        let mut sleeps = away(
            &mut core,
            MONDAY + 7 * H + 5 * 60_000,
            MONDAY + 7 * H + 10 * 60_000,
            2,
        );
        let (later, _) = run_idle(&mut core, MONDAY + 7 * H + 11 * 60_000, MONDAY + 12 * H);
        sleeps.extend(later);
        assert!(sleeps.is_empty(), "{sleeps:?}");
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
        core.set_de1_link_id(MACHINE);
        core.set_machine_schedule(wake_only(), MONDAY);
        let out = tick_at(&mut core, MONDAY + 7 * H);
        assert_eq!(state_writes(&out).len(), 1);
        assert!(state_writes(&tick_at(&mut core, MONDAY + 7 * H + M)).is_empty());
        let relink = |core: &mut CremaCore, at: i64| {
            core.de1_link_lost();
            core.idle_sleep(IdleSleepInput::Link { ready: false }, 0);
            core.reset();
            core.set_de1_link_id(MACHINE);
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

    /// The DE1 the alarm was armed for.
    const MACHINE: &str = "AA:BB:CC:DD:EE:01";
    /// The schedule revision the alarm was armed under.
    const REV: u64 = 7;

    /// A core on a ready link (machine in `state`) to the alarm's classic
    /// DE1, with the alarm's revision committed.
    fn armed(state: u8) -> CremaCore {
        let mut core = linked(state);
        classic(&mut core);
        core
    }

    /// The link is to the alarm's DE1, a classic one; the revision holds.
    fn classic(core: &mut CremaCore) {
        core.set_de1_link_id(MACHINE);
        core.de1_machine_model = Some(1);
        core.set_schedule_revision(REV);
    }

    fn ticket(occurrence: i64, due: i64) -> crate::ScheduleTicket {
        crate::ScheduleTicket {
            occurrence_ms: occurrence,
            due_utc_ms: due,
            revision: REV,
            machine: MACHINE.to_lowercase(),
        }
    }

    /// The alarm at local `local` (UTC = local here) for `occurrence`
    /// resolved to `due`, with the core's clock in step.
    fn alarm_at(
        core: &mut CremaCore,
        occurrence: i64,
        due: i64,
        local: i64,
    ) -> crate::HeadlessAnswer {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.schedule_alarm(
            &ticket(occurrence, due),
            local,
            local,
            Duration::from_millis(since),
        )
    }

    /// A state report at local `local`; its output.
    fn report_at(core: &mut CremaCore, state: u8, local: i64) -> CoreOutput {
        let since = u64::try_from(local - MONDAY).unwrap();
        core.on_notification(Source::De1State, &[state, 0], since)
    }

    fn intent_occurrence(core: &CremaCore) -> Option<i64> {
        core.power_intent().and_then(|i| match i.source {
            crate::power::PowerSource::Schedule { occurrence_ms } => Some(occurrence_ms),
            _ => None,
        })
    }

    /// The backstop's event (B1-4 review 4) goes with a wake nobody
    /// watches, never with the user's own.
    #[test]
    fn only_an_unattended_wake_arms_the_sleep_backstop() {
        let unattended = Event::UnattendedWake {
            cap_min: de1_domain::idle_sleep::UNATTENDED_SLEEP_CAP_MIN,
        };
        let mut core = armed(0);
        let (outcome, out) = core.headless_wake(Duration::from_secs(1), false);
        assert_eq!(outcome, crate::HeadlessOutcome::Sent);
        assert!(!out.events.contains(&unattended), "the user's wake");
        let mut core = armed(0);
        let (outcome, out) = core.headless_wake(Duration::from_secs(1), true);
        assert_eq!(outcome, crate::HeadlessOutcome::Sent);
        assert!(out.events.contains(&unattended));
    }

    /// A process the alarm started: its prefs load rebases the runner past
    /// the occurrence, so the tick never fires it, but the alarm hands it
    /// over once, as the schedule's own wake (SchedIdle, unattended).
    #[test]
    fn the_alarm_hands_its_occurrence_over_once_after_a_cold_start() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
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
        assert!(answer.out.events.contains(&Event::UnattendedWake {
            cap_min: de1_domain::idle_sleep::UNATTENDED_SLEEP_CAP_MIN
        }));
        assert!(answer.out.events.contains(&Event::ScheduleDue {
            action: ScheduleAction::Wake
        }));
        assert_eq!(core.schedule_latch(), (Some(due), None));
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
        let mut core = armed(0);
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
    /// with the machine's first report, inside the grace after the
    /// occurrence's instant only (the core's clock: a handover late in the
    /// grace doesn't extend it, B1-4 review 5).
    #[test]
    fn the_alarm_waits_for_the_link_within_the_grace_after_its_instant() {
        let due = MONDAY + 7 * H;
        for (handover, report, wakes) in [
            (due + 2_000, due + 60_000, true),
            (due + 2_000, due + SCHEDULE_GRACE_MS + 60_000, false),
            // Handed over 9 min late; the grace still ends at 07:10.
            (due + 9 * M, due + SCHEDULE_GRACE_MS - 1_000, true),
            (due + 9 * M, due + SCHEDULE_GRACE_MS + 1_000, false),
        ] {
            let mut core = CremaCore::new();
            classic(&mut core);
            core.set_machine_schedule(wake_only(), due + 1_000);
            let answer = alarm_at(&mut core, due, due, handover);
            assert_eq!(answer.outcome, crate::HeadlessOutcome::NotReady);
            assert!(answer.intent.is_some());
            core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
            let out = report_at(&mut core, 0, report);
            assert_eq!(
                state_writes(&out).len(),
                usize::from(wakes),
                "handover {handover}, report {report}"
            );
        }
    }

    /// The zone moved an hour back after the handover: the local clock says
    /// 06:11, but the grace ran out on the core's clock (B1-4 review 5).
    #[test]
    fn a_zone_change_after_the_handover_never_extends_the_grace() {
        let due = MONDAY + 7 * H;
        let mut core = CremaCore::new();
        classic(&mut core);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let _ = alarm_at(&mut core, due, due, due + 2_000);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        let later = due + 11 * M;
        let since = u64::try_from(later - MONDAY).unwrap();
        core.on_notification(Source::De1State, &[0, 0], since);
        let out = core.schedule_tick(later - H, later, Duration::from_millis(since));
        assert!(state_writes(&out).is_empty());
    }

    /// What the alarm refuses, asking nothing: an alarm armed under another
    /// revision, early or past its grace, a schedule with no wake due
    /// (moved, turned off, a sleep time since), a mirror.
    #[test]
    fn the_alarm_refuses_what_is_not_due() {
        let due = MONDAY + 7 * H;
        let refused = |edit: &dyn Fn(&mut CremaCore) -> (i64, i64, i64)| {
            let mut core = armed(0);
            core.set_machine_schedule(wake_only(), MONDAY);
            let (occurrence, at, local) = edit(&mut core);
            let answer = alarm_at(&mut core, occurrence, at, local);
            assert!(state_writes(&answer.out).is_empty());
            assert!(answer.intent.is_none());
            answer.outcome
        };
        let gone = crate::HeadlessOutcome::Gone;
        // The schedule changed since the alarm was armed (B1-4 review 7):
        // turned off and on again, the same 07:00.
        assert_eq!(
            refused(&|core| {
                core.set_schedule_revision(REV + 2);
                (due, due, due + 1_000)
            }),
            gone
        );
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
        // Early, and past the grace.
        assert_eq!(refused(&|_| (due, due, due - 1)), gone);
        assert_eq!(refused(&|_| (due, due, due + SCHEDULE_GRACE_MS + 1)), gone);
        // A sleep time at 07:05 has come since: the tick would sleep.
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
        // A refusal before the schedule decides latches nothing: the same
        // occurrence, on time, wakes.
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), due + 1_000);
        assert!(alarm_at(&mut core, due, due, due - 1).intent.is_none());
        assert_eq!(core.schedule_latch(), (None, None));
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, due + 2_000).out).len(),
            1
        );
    }

    /// The grace's edge: on the dot of it still wakes.
    #[test]
    fn the_alarm_wakes_up_to_the_end_of_its_grace() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let last = due + SCHEDULE_GRACE_MS;
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, last).out).len(),
            1
        );
    }

    /// The alarm's wake goes out only to its own DE1, known as a classic
    /// one (B1-4 review 1): another DE1 or a Bengle on the link ends it; an
    /// id or model not known yet waits for it.
    #[test]
    fn the_alarm_wakes_only_the_machine_it_was_armed_for() {
        let due = MONDAY + 7 * H;
        let run = |link: Option<&str>, model: Option<u32>| {
            let mut core = linked(0);
            core.set_schedule_revision(REV);
            if let Some(link) = link {
                core.set_de1_link_id(link);
            }
            core.de1_machine_model = model;
            core.set_machine_schedule(wake_only(), due + 1_000);
            let answer = alarm_at(&mut core, due, due, due + 2_000);
            (core, answer)
        };
        let (core, other) = run(Some("AA:BB:CC:DD:EE:02"), Some(1));
        assert!(state_writes(&other.out).is_empty());
        assert_eq!(other.outcome, crate::HeadlessOutcome::Gone);
        assert!(core.power_intent().is_none(), "ended, not waiting");
        let (_, bengle) = run(Some(MACHINE), Some(128));
        assert!(state_writes(&bengle.out).is_empty());
        assert_eq!(bengle.outcome, crate::HeadlessOutcome::Gone);
        for (link, model) in [(None, Some(1)), (Some(MACHINE), None)] {
            let (mut core, waiting) = run(link, model);
            assert!(state_writes(&waiting.out).is_empty());
            assert_eq!(waiting.outcome, crate::HeadlessOutcome::NotReady);
            // Known now: the next admission (a tick) sends it.
            core.set_de1_link_id(MACHINE);
            core.de1_machine_model = Some(1);
            assert_eq!(state_writes(&tick_at(&mut core, due + 3_000)).len(), 1);
        }
        // A reset forgets the link's id: a new link must say it again.
        let (mut core, _) = run(Some(MACHINE), Some(1));
        core.reset();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        core.de1_machine_model = Some(1);
        assert!(state_writes(&report_at(&mut core, 0, due + 3_000)).is_empty());
        assert!(state_writes(&tick_at(&mut core, due + 4_000)).is_empty());
    }

    /// A user's Sleep asked after the occurrence's instant, before the late
    /// alarm got there, stands: the occurrence yields, and is spent, so the
    /// tick doesn't wake either (B1-4 review 6).
    #[test]
    fn a_late_alarm_never_overrules_a_newer_users_ask() {
        let due = MONDAY + 7 * H;
        let mut core = armed(2);
        core.set_machine_schedule(wake_only(), MONDAY);
        let since = |local: i64| Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
        let _ = core.ask_headless_sleep_until(since(due + 5_000), None);
        let answer = alarm_at(&mut core, due, due, due + 10_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&answer.out).is_empty());
        assert!(state_writes(&tick_at(&mut core, due + 30_000)).is_empty());
        // An ask before the instant doesn't hold it back.
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let _ = core.ask_headless_sleep_until(since(due - 5_000), None);
        let answer = alarm_at(&mut core, due, due, due + 10_000);
        assert_eq!(state_writes(&answer.out).len(), 1);
    }

    /// The alarm's own instant bounds it on the UTC clock, whatever the
    /// local clock says: an alarm before its instant (the zone moved east
    /// since it was armed) or past its grace (moved west) wakes nothing and
    /// fires nothing.
    #[test]
    fn the_alarm_holds_only_inside_its_own_window() {
        let due = MONDAY + 7 * H;
        let since = |local: i64| Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
        for (what, utc_due, utc_now) in [
            ("an hour early", due + H, due + 1_000),
            ("three hours late", due - 3 * H, due + 1_000),
        ] {
            let mut core = armed(0);
            core.set_machine_schedule(wake_only(), due - 5 * M);
            let local = due + 1_000;
            let answer = core.schedule_alarm(&ticket(due, utc_due), local, utc_now, since(local));
            assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone, "{what}");
            assert!(state_writes(&answer.out).is_empty(), "{what}");
            assert_eq!(core.schedule_latch(), (None, None), "{what}: nothing fired");
        }
    }

    /// An ask made at the very instant of the occurrence also overrules it.
    #[test]
    fn an_ask_at_the_instant_itself_overrules_the_alarm() {
        let due = MONDAY + 7 * H;
        let mut core = armed(2);
        core.set_machine_schedule(wake_only(), MONDAY);
        let since = |local: i64| Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
        let _ = core.ask_headless_sleep_until(since(due), None);
        let answer = alarm_at(&mut core, due, due, due + 10_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&answer.out).is_empty());
    }

    /// An unattended wake (the widget's, nobody watching) asked since the
    /// instant overrules the schedule's too: the schedule never takes it over.
    #[test]
    fn a_newer_unattended_ask_overrules_the_alarm() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let since = |local: i64| Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
        let (_, out) = core.headless_wake(since(due + 5_000), true);
        assert_eq!(state_writes(&out).len(), 1);
        let answer = alarm_at(&mut core, due, due, due + 10_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert_eq!(answer.intent, None, "not adopted");
        assert!(!answer.out.events.contains(&Event::ScheduleWoke));
    }

    /// The alarm adopts only the schedule's own standing wake, never a
    /// user's: that one is the user's, and it overrules the occurrence.
    #[test]
    fn the_alarm_never_adopts_a_users_wake() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let since = |local: i64| Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
        let (_, out) = core.headless_wake(since(due + 5_000), false);
        assert_eq!(state_writes(&out).len(), 1);
        assert!(
            core.power_intent().is_some(),
            "standing until the machine reports"
        );
        let answer = alarm_at(&mut core, due, due, due + 10_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert_eq!(answer.intent, None);
    }

    /// The alarm widens its grace by the local clock's jump, not by how late
    /// it came: a sleep just outside the grace stays outside it.
    #[test]
    fn lateness_never_widens_the_alarms_window() {
        let due = MONDAY + 7 * H;
        let mut s = wake_only();
        s.sleeps.push(SleepTime {
            hour: 6,
            minute: 52,
            days: vec![],
            enabled: true,
        });
        let mut core = armed(0);
        core.set_machine_schedule(s, due - 5 * M);
        // Nine minutes late: the 06:52 sleep is 17 minutes old.
        let answer = alarm_at(&mut core, due, due, due + 9 * M);
        assert_eq!(state_writes(&answer.out).len(), 1);
        assert_eq!(
            core.schedule_latch(),
            (Some(due), None),
            "the sleep isn't fired"
        );
    }

    /// One rule whichever trigger comes first: a sleep later than the wake
    /// wins, even when it already fired (a rebase left the wake unfired),
    /// so the wake's late alarm doesn't wake the machine after it.
    #[test]
    fn a_later_fired_sleep_wins_over_the_wakes_late_alarm() {
        let due = MONDAY + 7 * H;
        let mut s = wake_only();
        s.sleeps.push(SleepTime {
            hour: 7,
            minute: 1,
            days: vec![],
            enabled: true,
        });
        let mut core = armed(2);
        core.set_machine_schedule(s, due + 30_000); // past the wake
        let out = tick_at(&mut core, due + M + 10_000);
        assert!(out.events.contains(&Event::ScheduleDue {
            action: ScheduleAction::Sleep
        }));
        let answer = alarm_at(&mut core, due, due, due + M + 20_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&answer.out).is_empty());
    }

    /// Admitted at transport entry only as it was prepared: a firmware
    /// build learned in between changes what the wake must write
    /// (SchedIdle from 1293), so the prepared Idle is refused.
    #[test]
    fn a_wake_whose_target_changed_since_it_was_prepared_is_refused() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.de1_firmware_build = None;
        core.set_power_transport_admission(true);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let answer = alarm_at(&mut core, due, due, due + 2_000);
        assert_eq!(
            state_writes(&answer.out),
            vec![vec![MachineState::Idle as u8]]
        );
        let token = admission(&answer.out).unwrap();
        core.de1_firmware_build = Some(1293);
        assert!(!core.accept_power(&token, secs(7 * 3_600 + 3)));
    }

    /// The same order for the tick: a user's ask between the occurrence and
    /// the tick that finds it wins.
    #[test]
    fn a_late_tick_never_overrules_a_newer_users_ask() {
        let due = MONDAY + 7 * H;
        let mut core = armed(2);
        core.set_machine_schedule(wake_only(), MONDAY);
        let _ = tick_at(&mut core, due - 30_000);
        let since = Duration::from_millis(u64::try_from(due + 5_000 - MONDAY).unwrap());
        let _ = core.ask_headless_sleep_until(since, None);
        report_at(&mut core, 0, due + 6_000);
        assert!(state_writes(&tick_at(&mut core, due + 30_000)).is_empty());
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
        let mut core = armed(0);
        core.set_machine_schedule(s, MONDAY);
        let gap_end = MONDAY + 3 * H;
        let utc = gap_end - H;
        // The tick before the jump, then at 03:00 with the offset an hour on.
        let _ = core.schedule_tick(MONDAY + 2 * H - 30_000, utc - 30_000, secs(1));
        let ticked = core.schedule_tick(gap_end, utc, secs(2));
        assert_eq!(state_writes(&ticked).len(), 1);
        let answer =
            core.schedule_alarm(&ticket(MONDAY + 2 * H + 15 * M, utc), gap_end, utc, secs(3));
        assert!(state_writes(&answer.out).is_empty());
        assert!(answer.intent.is_some(), "the tick's 02:45 wake");
    }

    /// Spring forward with 02:10 wake, 02:20 sleep and 02:40 wake: all are
    /// due at 03:00. The alarm was armed for 02:10, but it fires what the
    /// tick would, the later wake (B1-4 review 10).
    #[test]
    fn the_alarm_fires_the_latest_time_a_spring_forward_skipped() {
        let mut s = wake_only();
        s.wakes[0].hour = 2;
        s.wakes[0].minute = 10;
        let mut later = s.wakes[0].clone();
        later.minute = 40;
        s.wakes.push(later);
        s.sleeps.push(SleepTime {
            hour: 2,
            minute: 20,
            days: vec![],
            enabled: true,
        });
        let mut core = armed(0);
        core.set_machine_schedule(s, MONDAY + 3 * H);
        let gap_end_utc = MONDAY + 2 * H; // local 03:00, the offset 1 h larger
        let answer = core.schedule_alarm(
            &ticket(MONDAY + 2 * H + 10 * M, gap_end_utc),
            MONDAY + 3 * H,
            gap_end_utc,
            secs(1),
        );
        assert_eq!(state_writes(&answer.out).len(), 1);
        assert_eq!(intent_occurrence(&core), Some(MONDAY + 2 * H + 40 * M));
        assert_eq!(
            core.schedule_latch(),
            (Some(MONDAY + 2 * H + 40 * M), Some(MONDAY + 2 * H + 20 * M))
        );
    }

    /// A sleep in the same minute as the wake: the wake, as the tick does.
    #[test]
    fn the_alarm_wins_a_tie_with_a_sleep_time() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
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

    /// The same tie in a running session, the alarm first: it latches the
    /// sleep it beat, so the next tick doesn't sleep the machine it woke
    /// (B1-4 review 9).
    #[test]
    fn the_alarm_first_in_a_running_session_keeps_the_tie_rule() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        let mut s = wake_only();
        s.sleeps.push(SleepTime {
            hour: 7,
            minute: 0,
            days: vec![],
            enabled: true,
        });
        core.set_machine_schedule(s, MONDAY);
        let _ = tick_at(&mut core, due - 30_000);
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, due + 1_000).out).len(),
            1
        );
        report_at(&mut core, 2, due + 2_000);
        assert!(state_writes(&tick_at(&mut core, due + 30_000)).is_empty());
        assert!(core.power_intent().is_none());
    }

    /// Spring forward: 02:30 doesn't exist, so the shell armed the alarm for
    /// the gap's end, 03:00 local. It is 30 min past the occurrence on the
    /// local clock but on time, so it wakes.
    #[test]
    fn the_alarm_for_a_time_the_clock_skipped_wakes_at_the_gap_end() {
        let occurrence = MONDAY + 2 * H + 30 * M;
        let gap_end_utc = MONDAY + 2 * H; // local 03:00, the offset 1 h larger
        let mut core = armed(0);
        let mut s = wake_only();
        s.wakes[0].hour = 2;
        s.wakes[0].minute = 30;
        core.set_machine_schedule(s, MONDAY + 3 * H);
        let answer = core.schedule_alarm(
            &ticket(occurrence, gap_end_utc),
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
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), due + 1_000);
        assert_eq!(
            state_writes(&alarm_at(&mut core, due, due, due + 2_000).out).len(),
            1
        );
        state_at(&mut core, 2, due + 3_000);
        core.reset();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 4_000);
        classic(&mut core);
        state_at(&mut core, 0, due + 5_000);
        let answer = alarm_at(&mut core, due, due, due + 6_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&answer.out).is_empty());
    }

    /// A new process (a new core) with the latch the shell kept: the
    /// alarm a clock set back re-armed for the same occurrence, and the
    /// tick in the second pass of a repeated hour, fire nothing (B1-4
    /// review 3).
    #[test]
    fn a_restored_latch_spans_a_new_process() {
        let due = MONDAY + 7 * H;
        let mut first = armed(0);
        first.set_machine_schedule(wake_only(), due + 1_000);
        assert_eq!(
            state_writes(&alarm_at(&mut first, due, due, due + 2_000).out).len(),
            1
        );
        let (wake, sleep) = first.schedule_latch();
        let mut core = armed(0);
        core.restore_schedule_latch(wake, sleep);
        core.set_machine_schedule(wake_only(), due - 5 * M);
        let answer = alarm_at(&mut core, due, due, due + 3_000);
        assert_eq!(answer.outcome, crate::HeadlessOutcome::Gone);
        assert!(state_writes(&tick_at(&mut core, due + 4_000)).is_empty());
        // The fall-back variant: 01:30 fired in the first pass; a new core
        // started at the second 01:10 never fires it again.
        let at = MONDAY + H + 30 * M;
        let mut s = wake_only();
        s.wakes[0].hour = 1;
        s.wakes[0].minute = 30;
        let mut first = armed(0);
        first.set_machine_schedule(s.clone(), MONDAY);
        assert_eq!(state_writes(&first.schedule_tick(at, at, secs(1))).len(), 1);
        let (wake, sleep) = first.schedule_latch();
        let mut core = armed(0);
        core.restore_schedule_latch(wake, sleep);
        core.set_machine_schedule(s, MONDAY + H + 10 * M);
        let out = core.schedule_tick(at, at + H, secs(2));
        assert!(state_writes(&out).is_empty(), "the second 01:30");
        // Restoring an older latch never moves it back.
        core.restore_schedule_latch(Some(MONDAY), None);
        assert_eq!(core.schedule_latch(), (wake, sleep));
    }

    /// The kept latch holds sleeps too: a sleep the old process fired is
    /// never fired again by a new one.
    #[test]
    fn a_restored_latch_holds_a_fired_sleep() {
        let at = MONDAY + 22 * H;
        let sleep_due = |out: &CoreOutput| {
            out.events.contains(&Event::ScheduleDue {
                action: ScheduleAction::Sleep,
            })
        };
        let mut first = armed(2);
        first.set_machine_schedule(schedule(), at - 5 * M);
        assert!(sleep_due(&tick_at(&mut first, at + 1_000)));
        let (wake, sleep) = first.schedule_latch();
        assert_eq!(sleep, Some(at));
        let mut core = armed(2);
        core.restore_schedule_latch(wake, sleep);
        core.set_machine_schedule(schedule(), at - 5 * M);
        assert!(!sleep_due(&tick_at(&mut core, at + 2_000)));
    }

    /// The alarm widens its grace by a clock jump only as far as the tick
    /// does (two hours): an occurrence three hours back in local time after
    /// a bigger zone change is not fired.
    #[test]
    fn the_alarm_widens_its_grace_no_further_than_the_tick() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), due - 5 * M);
        let local = due + 3 * H + 1_000;
        let answer = core.schedule_alarm(
            &ticket(due, due),
            local,
            due + 1_000,
            Duration::from_millis(u64::try_from(local - MONDAY).unwrap()),
        );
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

    // ── Properties (B1-4 review round 1) ──────────────────────────────────

    /// A small deterministic generator for the property runs.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// A random every-day schedule: 1-3 wakes and 0-2 sleeps in 06:00-08:00.
    fn random_schedule(rng: &mut Rng) -> MachineSchedule {
        let time = |rng: &mut Rng| {
            let m = 6 * 60 + rng.below(120);
            (u8::try_from(m / 60).unwrap(), u8::try_from(m % 60).unwrap())
        };
        let mut s = wake_only();
        s.wakes.clear();
        for _ in 0..=rng.below(3) {
            let (hour, minute) = time(rng);
            s.wakes.push(WakeTime {
                hour,
                minute,
                days: vec![],
                enabled: true,
                keep_awake_min: None,
            });
        }
        for _ in 0..rng.below(3) {
            let (hour, minute) = time(rng);
            s.sleeps.push(SleepTime {
                hour,
                minute,
                days: vec![],
                enabled: true,
            });
        }
        s
    }

    /// One rule (B1-4 review B): at any instant, from the same state, the
    /// alarm fires exactly what the tick fires.
    #[test]
    fn property_the_alarm_and_the_tick_select_alike() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..2_000 {
            let s = random_schedule(&mut rng);
            let at = MONDAY + 6 * H + i64::try_from(rng.below(150 * 60)).unwrap() * 1_000;
            let mut ticker = de1_domain::wake_schedule::ScheduleRunner::default();
            let mut alarm = ticker.clone();
            let ticked = ticker.tick(&s, at, at);
            let ticked = ticked.map(|due| (due, ticker.occurrence(due).unwrap()));
            assert_eq!(alarm.alarm(&s, at, 0), ticked, "{s:?} at {at}");
            assert_eq!(alarm.latch(), ticker.latch());
        }
    }

    /// Each occurrence wakes the machine at most once, whatever mix of
    /// ticks, alarms (repeated, late, early) and new processes that restore
    /// the kept latch reaches it.
    #[test]
    fn property_an_occurrence_wakes_at_most_once() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for _ in 0..300 {
            let s = random_schedule(&mut rng);
            let mut core = armed(0);
            core.set_machine_schedule(s.clone(), MONDAY);
            let mut woken: Vec<i64> = Vec::new();
            let mut local = MONDAY + 6 * H;
            while local < MONDAY + 8 * H + 20 * M {
                local += i64::try_from(1 + rng.below(90)).unwrap() * 1_000;
                let since = Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
                let out = match rng.below(6) {
                    0 => {
                        // A new process: the kept latch, a fresh core.
                        let (wake, sleep) = core.schedule_latch();
                        core = armed(0);
                        core.restore_schedule_latch(wake, sleep);
                        core.set_machine_schedule(s.clone(), local);
                        CoreOutput::default()
                    }
                    1 | 2 => {
                        // An alarm for some wake time near now.
                        let w = &s.wakes[usize::try_from(rng.below(s.wakes.len() as u64)).unwrap()];
                        let occ = MONDAY + (i64::from(w.hour) * 60 + i64::from(w.minute)) * M;
                        core.schedule_alarm(&ticket(occ, occ), local, local, since)
                            .out
                    }
                    _ => core.schedule_tick(local, local, since),
                };
                if !state_writes(&out).is_empty() {
                    let occ = intent_occurrence(&core).expect("a schedule wake");
                    assert!(!woken.contains(&occ), "{occ} woke twice: {s:?}");
                    woken.push(occ);
                    // The machine wakes, then someone puts it back to sleep.
                    let since = u64::try_from(local - MONDAY).unwrap();
                    core.on_notification(Source::De1State, &[2, 0], since + 1);
                    core.on_notification(Source::De1State, &[0, 0], since + 2);
                }
            }
        }
    }

    /// A bound wake writes only to its own classic DE1, whatever the link
    /// turns out to be (B1-4 review A).
    #[test]
    fn property_a_bound_wake_writes_only_to_its_machine() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let due = MONDAY + 7 * H;
        let ids = [MACHINE, "AA:BB:CC:DD:EE:02", ""];
        let models = [None, Some(1), Some(2), Some(128)];
        for _ in 0..500 {
            let mut core = linked(0);
            core.set_schedule_revision(REV);
            core.set_machine_schedule(wake_only(), due + 1_000);
            let mut wrote = false;
            let mut local = due + 1_000;
            let answer = alarm_at(&mut core, due, due, local);
            let mut outs = vec![answer.out];
            for _ in 0..6 {
                local += 1_000;
                let id = ids[usize::try_from(rng.below(3)).unwrap()];
                let model = models[usize::try_from(rng.below(4)).unwrap()];
                core.set_de1_link_id(id);
                core.de1_machine_model = model;
                outs.push(report_at(&mut core, 0, local));
                let wrote_now = outs.iter().any(|o| !state_writes(o).is_empty());
                if wrote_now && !wrote {
                    assert_eq!(id, MACHINE);
                    assert!(model.is_some_and(|m| !de1_protocol::is_bengle_model(m)));
                    wrote = true;
                }
            }
        }
    }

    // ── Admission at transport entry (B1-4 review D) ──────────────────────

    /// The token an output names for its power write.
    fn admission(out: &CoreOutput) -> Option<String> {
        out.events.iter().find_map(|e| match e {
            Event::PowerAdmission { token } => Some(token.clone()),
            _ => None,
        })
    }

    /// With transport admission on, the schedule's wake is prepared, not
    /// accounted: it counts once the shell accepts it at transport entry,
    /// and a token whose intent ended since is refused there.
    #[test]
    fn a_wake_is_admitted_again_at_transport_entry() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.set_power_transport_admission(true);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let answer = alarm_at(&mut core, due, due, due + 2_000);
        assert_eq!(state_writes(&answer.out).len(), 1);
        let token = admission(&answer.out).expect("prepared");
        let id = answer.intent.unwrap();
        assert_eq!(core.power_status(id), crate::PowerStatus::Waiting);
        assert!(core.accept_power(&token, secs(7 * 3_600 + 3)));
        assert_eq!(core.power_status(id), crate::PowerStatus::Sent);
        assert!(!core.accept_power(&token, secs(7 * 3_600 + 4)), "once");

        // Queued behind another write, its intent cancelled meanwhile.
        let mut core = armed(0);
        core.set_power_transport_admission(true);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let answer = alarm_at(&mut core, due, due, due + 2_000);
        let token = admission(&answer.out).unwrap();
        core.cancel_power(answer.intent.unwrap());
        assert!(!core.accept_power(&token, secs(7 * 3_600 + 3)));

        // Or the machine woke by another hand meanwhile.
        let mut core = armed(0);
        core.set_power_transport_admission(true);
        core.set_machine_schedule(wake_only(), due + 1_000);
        let answer = alarm_at(&mut core, due, due, due + 2_000);
        let token = admission(&answer.out).unwrap();
        report_at(&mut core, 2, due + 3_000);
        assert!(!core.accept_power(&token, secs(7 * 3_600 + 4)));
    }

    /// #1029 (1027-5): the scheduled wake binds to the first link that
    /// reports, and waits there for the DE1's model (the alarm's) or the
    /// next tick (the tick's). That link dropping meanwhile keeps it: it
    /// goes out on the next link, once, inside the grace, and not to a
    /// machine found awake there.
    #[test]
    fn a_scheduled_wake_not_out_yet_survives_a_link_drop() {
        let due = MONDAY + 7 * H;
        for alarm in [true, false] {
            for (back, found, expected) in [
                (due + 60_000, 0, 1),
                (due + 60_000, 2, 0),
                (due + SCHEDULE_GRACE_MS + 60_000, 0, 0),
            ] {
                let mut core = armed(0);
                core.set_machine_schedule(wake_only(), due - 60_000);
                drop_link(&mut core, due - 30_000);
                if alarm {
                    alarm_at(&mut core, due, due, due + 1_000);
                } else {
                    tick_at(&mut core, due + 1_000);
                }
                // A link that reports Sleep and drops before the wake.
                core.de1_machine_model = None;
                link_up(&mut core, due + 5_000, MACHINE);
                let out = report_at(&mut core, 0, due + 6_000);
                assert!(state_writes(&out).is_empty());
                drop_link(&mut core, due + 7_000);
                core.de1_machine_model = Some(1);
                link_up(&mut core, back, MACHINE);
                let mut sent = state_writes(&report_at(&mut core, found, back + 1_000)).len();
                for at in [2_000, 3_000, 40_000] {
                    sent += state_writes(&tick_at(&mut core, back + at)).len();
                }
                assert_eq!(
                    sent,
                    expected,
                    "alarm={alarm} back={} found={found}",
                    back - due
                );
            }
        }
    }

    /// The tick's wake, asked with the link down, that a link to one DE1
    /// took up never goes to another. A link that dropped before it was
    /// ready, its DE1 not named, took nothing up: the wake stands for the
    /// next, as it was asked.
    #[test]
    fn a_scheduled_wake_kept_across_a_drop_stays_with_its_machine() {
        const OTHER: &str = "AA:BB:CC:DD:EE:99";
        let due = MONDAY + 7 * H;
        for (first, next, expected) in [
            (Some(MACHINE), MACHINE, 1),
            (Some(MACHINE), OTHER, 0),
            (None, MACHINE, 1),
        ] {
            let mut core = armed(0);
            core.set_machine_schedule(wake_only(), due - 60_000);
            drop_link(&mut core, due - 30_000);
            tick_at(&mut core, due + 1_000);
            if let Some(machine) = first {
                link_up(&mut core, due + 5_000, machine);
            }
            let out = report_at(&mut core, 0, due + 6_000);
            assert!(state_writes(&out).is_empty());
            drop_link(&mut core, due + 7_000);
            link_up(&mut core, due + 60_000, next);
            let mut sent = state_writes(&report_at(&mut core, 0, due + 61_000)).len();
            sent += state_writes(&tick_at(&mut core, due + 62_000)).len();
            assert_eq!(sent, expected, "{first:?} then {next}");
        }
    }

    /// The grace runs on the core's clock too: a wall clock set back while
    /// the link is down doesn't let the wake go out late (#1029).
    #[test]
    fn a_clock_set_back_does_not_extend_a_wakes_grace() {
        let due = MONDAY + 7 * H;
        for (after, expected) in [(9 * M, 1), (11 * M, 0)] {
            let mut core = armed(0);
            core.set_machine_schedule(wake_only(), due - 60_000);
            drop_link(&mut core, due - 30_000);
            tick_at(&mut core, due);
            link_up(&mut core, due + after, MACHINE);
            report_at(&mut core, 0, due + after);
            // The wall clock went back 30 min; the core's didn't.
            let local = due + after - 30 * M;
            let since = Duration::from_millis(u64::try_from(due + after - MONDAY).unwrap());
            let out = core.schedule_tick(local, local, since);
            assert_eq!(state_writes(&out).len(), expected, "{after} ms after");
        }
    }

    fn drop_link(core: &mut CremaCore, local: i64) {
        let since = u64::try_from(local - MONDAY).unwrap();
        let _ = core.on_tick(since);
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, since);
    }

    /// A link to `machine` is ready at local `local`.
    fn link_up(core: &mut CremaCore, local: i64, machine: &str) {
        let since = u64::try_from(local - MONDAY).unwrap();
        let _ = core.on_tick(since);
        core.set_de1_link_id(machine);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, since);
    }

    /// The same for the tick's own wake and the idle timer's sleep: every
    /// write the fence admits, one mechanism.
    #[test]
    fn every_power_write_is_admitted_at_transport_entry() {
        let due = MONDAY + 7 * H;
        let mut core = armed(0);
        core.set_power_transport_admission(true);
        core.set_machine_schedule(wake_only(), MONDAY);
        let out = tick_at(&mut core, due + 1_000);
        assert_eq!(state_writes(&out).len(), 1);
        let token = admission(&out).expect("the tick's wake, prepared");
        // A newer user ask the other way supersedes it before it went out.
        let since = Duration::from_millis(u64::try_from(due + 2_000 - MONDAY).unwrap());
        let _ = core.ask_headless_sleep_until(since, None);
        assert!(!core.accept_power(&token, since));
        // Off: the write is accounted where it is made, as before.
        let mut core = armed(0);
        core.set_machine_schedule(wake_only(), MONDAY);
        let out = tick_at(&mut core, due + 1_000);
        assert!(admission(&out).is_none());
        assert_eq!(state_writes(&out).len(), 1);
    }

    /// Whatever happens between preparation and transport entry, an
    /// accepted write belongs to the intent standing then, on the machine
    /// it was prepared for.
    #[test]
    fn property_an_accepted_write_has_a_standing_intent() {
        let mut rng = Rng(0xdead_beef_cafe_f00d);
        let due = MONDAY + 7 * H;
        for _ in 0..500 {
            let mut core = armed(0);
            core.set_power_transport_admission(true);
            core.set_machine_schedule(wake_only(), due + 1_000);
            let answer = alarm_at(&mut core, due, due, due + 2_000);
            let token = admission(&answer.out).unwrap();
            let mut local = due + 2_000;
            for _ in 0..rng.below(3) {
                local += 500;
                let since = Duration::from_millis(u64::try_from(local - MONDAY).unwrap());
                match rng.below(5) {
                    0 => core.cancel_power(answer.intent.unwrap()),
                    1 => {
                        let _ = core.ask_headless_sleep_until(since, None);
                    }
                    2 => {
                        report_at(&mut core, 2, local);
                    }
                    3 => {
                        core.reset();
                    }
                    _ => {
                        core.set_de1_link_id("AA:BB:CC:DD:EE:02");
                    }
                }
            }
            let since = Duration::from_millis(u64::try_from(local + 500 - MONDAY).unwrap());
            if core.accept_power(&token, since) {
                let intent = core.power_intent().expect("standing");
                assert_eq!(Some(intent.id), answer.intent);
            }
        }
    }
}
