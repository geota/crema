//! Scheduled wake and sleep — the orchestrator half of
//! [`de1_domain::wake_schedule`], whose module docs carry the rules, the
//! Bengle registers and the reference-app sources.
//!
//! - **A Bengle** gets the schedule as firmware wake windows: on the model
//!   read, on every schedule change, with the clock re-sent every 30 minutes.
//!   It wakes with Crema closed.
//! - **Every machine** is also driven from [`CremaCore::schedule_tick`], which
//!   the shells call while Crema runs (with their idle-sleep tick, and on
//!   Android's alarm). A wake writes Idle to a sleeping machine; it never
//!   pushes or changes the profile, so the user's selection stays. A sleep
//!   writes Sleep to an idle machine with nothing in progress. A wake's
//!   keep-awake window pins the idle-sleep countdown.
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

impl CremaCore {
    /// Set the user's schedule at local wall-clock `local_ms` (Unix ms plus
    /// the zone's offset). Times already past never fire; a Bengle gets its
    /// windows now.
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
        self.schedule = schedule;
        let out = self.bengle_wake_schedule_write(local_ms);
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
    /// `now`: a due wake or sleep, the keep-awake window, and the Bengle
    /// clock re-sync. Empty on a read-only mirror.
    pub fn schedule_tick(&mut self, local_ms: i64, now: Duration) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.read_only {
            return out;
        }
        self.clock = self.clock.max(now);
        if let Some(end) = self.schedule_shot_ended.take() {
            let ago = i64::try_from(now.saturating_sub(end).as_millis()).unwrap_or(0);
            self.schedule_runner.shot_ended(local_ms - ago);
        }
        if let Some(action) = self.schedule_runner.tick(&self.schedule, local_ms) {
            out.events.push(Event::ScheduleDue { action });
            match action {
                ScheduleAction::Wake => {
                    self.schedule_pending_wake_until = Some(local_ms + SCHEDULE_GRACE_MS);
                }
                ScheduleAction::Sleep => {
                    self.schedule_pending_wake_until = None;
                    self.schedule_sleep(&mut out);
                }
            }
        }
        self.schedule_wake_if_due(local_ms, &mut out);
        // A Bengle that connected since the last push gets its windows.
        if self.bengle_link_ready() && !self.schedule_pushed {
            let write = self.bengle_wake_schedule_write(local_ms);
            out.events.extend(write.events);
            out.commands.extend(write.commands);
        }
        self.schedule_keep_awake = self.schedule_runner.keeping_awake(local_ms);
        if self.bengle_link_ready()
            && self
                .machine_clock_synced_at
                .is_none_or(|at| now.saturating_sub(at) >= MACHINE_CLOCK_RESYNC)
            && let Some(write) = self.machine_clock_write(local_ms)
        {
            self.machine_clock_synced_at = Some(now);
            out.commands.extend(write.commands);
        }
        out
    }

    /// A wake that came while the link was down or the machine not yet
    /// reported goes out once it can, within the grace.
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
        if matches!(state, MachineState::Sleep | MachineState::GoingToSleep)
            && self.request_state(MachineState::Idle, Initiator::Core, out)
        {
            out.events.push(Event::ScheduleWoke);
        }
    }

    /// A due sleep: only an idle machine with nothing in progress.
    fn schedule_sleep(&mut self, out: &mut CoreOutput) {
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
        if self.request_state(MachineState::Sleep, Initiator::Core, out) {
            out.events.push(Event::ScheduleSlept);
        }
    }

    /// A shot ended at the core's `now`: the after-shot sleep counts from it.
    pub(crate) fn schedule_on_shot_ended(&mut self, now: Duration) {
        self.schedule_shot_ended = Some(now);
    }

    /// A known Bengle on a ready link.
    fn bengle_link_ready(&self) -> bool {
        self.de1_machine_model.is_some_and(is_bengle_model) && self.idle_sleep.link_ready()
    }

    /// The Bengle's `SetLocalTimeOfWeek` (`0x8038C0`) write, or `None` off a
    /// Bengle or during a flash.
    fn machine_clock_write(&self, local_ms: i64) -> Option<CoreOutput> {
        if !self.de1_machine_model.is_some_and(is_bengle_model) || self.firmware_locks_writes() {
            return None;
        }
        Some(mmr_write_command(
            MmrRegister::SetLocalTimeOfWeek,
            seconds_since_sunday(local_ms),
            4,
        ))
    }

    /// Push the schedule to a Bengle, as decaid `pushFirmwareWakeSchedule`
    /// (`wake_schedule_capability.dart:11-26`) and de1app `set_wake_schedule`
    /// (`de1_comms.tcl:1502-1548`) do: `ScheduleControl = 0` (clear and
    /// disable), the clock, one `ScheduleEntry` per window, then
    /// `ScheduleControl = 1` when there is any. Empty off a known Bengle, on a
    /// link that isn't ready, or during a flash.
    pub(crate) fn bengle_wake_schedule_write(&mut self, local_ms: i64) -> CoreOutput {
        let mut out = CoreOutput::default();
        if !self.bengle_link_ready() {
            return out;
        }
        if let Some(locked) = self.refuse_if_firmware_locked("wake_schedule") {
            return locked;
        }
        let windows = firmware_wake_windows(&self.schedule);
        out.commands
            .extend(mmr_write_command(MmrRegister::ScheduleControl, 0, 4).commands);
        out.commands.extend(
            mmr_write_command(
                MmrRegister::SetLocalTimeOfWeek,
                seconds_since_sunday(local_ms),
                4,
            )
            .commands,
        );
        for w in &windows {
            out.commands
                .extend(mmr_write_command(MmrRegister::ScheduleEntry, w.pack(), 4).commands);
        }
        if !windows.is_empty() {
            out.commands
                .extend(mmr_write_command(MmrRegister::ScheduleControl, 1, 4).commands);
        }
        self.machine_clock_synced_at = Some(self.clock);
        self.schedule_pushed = true;
        out
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::wake_schedule::{MachineSchedule, SleepTime, WakeTime};

    use crate::{Command, CremaCore, Event, Source, WriteTarget};

    /// Monday 2026-11-30 00:00, local.
    const MONDAY: i64 = 1_795_996_800_000;
    const H: i64 = 3_600_000;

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
            sleep_after_shot_min: None,
        }
    }

    fn state_writes(out: &crate::CoreOutput) -> Vec<Vec<u8>> {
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

    fn mmr_writes(out: &crate::CoreOutput) -> Vec<(u32, u32)> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrWrite,
                    data,
                } => {
                    let addr = u32::from_be_bytes([0, data[1], data[2], data[3]]);
                    let v = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
                    Some((addr, v))
                }
                _ => None,
            })
            .collect()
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

    #[test]
    fn a_wake_time_wakes_a_sleeping_machine_once_and_leaves_the_profile() {
        let mut core = linked(0); // Sleep
        core.set_machine_schedule(schedule(), MONDAY);
        let before = core.schedule_tick(MONDAY + 7 * H - 1000, std::time::Duration::from_secs(1));
        assert!(state_writes(&before).is_empty());
        let out = core.schedule_tick(MONDAY + 7 * H + 1000, std::time::Duration::from_secs(2));
        assert_eq!(state_writes(&out).len(), 1, "one Idle write");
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
        let again = core.schedule_tick(MONDAY + 7 * H + 60_000, std::time::Duration::from_secs(3));
        assert!(state_writes(&again).is_empty());
    }

    #[test]
    fn a_sleep_time_sleeps_an_idle_machine_only() {
        let mut core = linked(2); // Idle
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 22 * H + 1000, std::time::Duration::from_secs(1));
        assert_eq!(state_writes(&out).len(), 1);
        assert!(out.events.contains(&Event::ScheduleSlept));
        // Pouring: no sleep.
        let mut core = linked(4);
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 22 * H + 1000, std::time::Duration::from_secs(1));
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn a_mirror_never_acts() {
        let mut core = linked(0);
        core.set_read_only(true);
        core.set_machine_schedule(schedule(), MONDAY);
        let out = core.schedule_tick(MONDAY + 7 * H + 1000, std::time::Duration::from_secs(1));
        assert!(out.commands.is_empty());
    }

    /// The push order and values decaid's `bengle_wake_schedule_test.dart`
    /// checks: clear, clock, each entry, enable.
    #[test]
    fn a_bengle_gets_clear_clock_entries_enable() {
        let mut core = linked(2);
        core.de1_machine_model = Some(128);
        let out = core.set_machine_schedule(schedule(), MONDAY + 8 * H + 30 * 60_000);
        let sow = 86_400 + 8 * 3600 + 30 * 60;
        assert_eq!(
            mmr_writes(&out),
            vec![
                (0x80_38C8, 0),
                (0x80_38C0, sow),
                (0x80_38C4, (1 << 22) | (420 << 11) | 450),
                (0x80_38C8, 1),
            ]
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

    #[test]
    fn the_after_shot_sleep_counts_from_the_shot() {
        let mut core = linked(2);
        let mut s = schedule();
        s.sleeps.clear();
        s.sleep_after_shot_min = Some(10);
        core.set_machine_schedule(s, MONDAY);
        core.schedule_on_shot_ended(std::time::Duration::from_secs(100));
        let early = core.schedule_tick(
            MONDAY + 12 * H,
            std::time::Duration::from_secs(100 + 9 * 60),
        );
        assert!(state_writes(&early).is_empty());
        let out = core.schedule_tick(
            MONDAY + 12 * H + 60_000,
            std::time::Duration::from_secs(100 + 10 * 60),
        );
        assert_eq!(state_writes(&out).len(), 1);
    }
}
