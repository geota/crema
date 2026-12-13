//! Scheduled wake and sleep: per-weekday wake times and sleep times. After a
//! wake, the idle "Sleep after" sleeps the machine, as after any other wake
//! (decision X36, `de1_app::idle_sleep`).
//!
//! **Where it runs.** A Bengle runs wake windows in its own firmware, so it
//! wakes with Crema closed. Crema pushes them as de1app and decaid do:
//!
//! - de1app `set_wake_schedule` (`de1plus/de1_comms.tcl:1502-1548`): clear,
//!   then one entry per window, then enable, Bengle only (`:1503-1505`).
//! - decaid `pushFirmwareWakeSchedule`
//!   (`lib/src/models/device/impl/de1/unified_de1/wake_schedule_capability.dart:11-26`),
//!   called for a `BengleInterface` only (`presence_controller.dart:386-389`).
//!
//! The registers are decaid `BengleMmr` (`bengle_mmr.dart:70-100`):
//!
//! | Register | Address | Meaning |
//! |---|---|---|
//! | `SetLocalTimeOfWeek` | `0x8038C0` | seconds since Sunday 00:00, local |
//! | `ScheduleEntry` | `0x8038C4` | one window, `(dow << 22) \| (startMin << 11) \| endMin` |
//! | `ScheduleControl` | `0x8038C8` | 0 clears and disables, 1 enables |
//!
//! `dow` is 0 = Sunday … 6 = Saturday. Minutes are after local midnight, the
//! end exclusive, at most 1440. Up to 32 windows. The packing is decaid
//! `FirmwareWakeWindow.pack` (`firmware_wake_window.dart:18`) and de1app's
//! `(dow << 22) | (t << 11) | endm` (`de1_comms.tcl:1522`). A window lasts
//! the wake's keep-awake minutes, or the firmware's 240-minute maximum sleep
//! timeout when none is set, split at midnight into the next day's window
//! (decaid `translateWakeSchedules`, `firmware_wake_window.dart:42-79`). The
//! clock is re-sent every 30 minutes (de1app `machine_clock_resync`,
//! `de1_comms.tcl:1476-1484`).
//!
//! A classic DE1 has no wake window, so the app wakes it: the shells tick
//! [`ScheduleRunner`] while Crema runs, and it says when a wake or a sleep is
//! due. That works only while Crema is open (on Android, also kept connected
//! in the background while plugged in), and the shells say so.
//!
//! **Times are local.** The shells pass local wall-clock milliseconds: Unix
//! ms plus the zone's offset now. Days run ISO 1 = Monday … 7 = Sunday; an
//! empty list is every day (decaid's rule, `firmware_wake_window.dart:57-59`).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The firmware's window table size (decaid `kFirmwareMaxWakeWindows`,
/// `firmware_wake_window.dart:3`; de1app `$count >= 32`, `de1_comms.tcl:1518`).
pub const FIRMWARE_MAX_WAKE_WINDOWS: usize = 32;

/// A window's length when the wake sets none, minutes (decaid
/// `kFirmwareMaxSleepTimeoutMinutes`, `firmware_wake_window.dart:5`).
pub const FIRMWARE_DEFAULT_WINDOW_MIN: u32 = 240;

/// How late a wake or sleep may still fire, ms: a tick that arrives late (a
/// throttled tab, a dozing phone) still acts,
/// but a machine the app reaches an hour later is not woken for a time long
/// past.
pub const SCHEDULE_GRACE_MS: i64 = 10 * 60_000;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const WEEK_S: i64 = 7 * 86_400;

/// One wake time.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeTime {
    /// Hour, 0–23.
    pub hour: u8,
    /// Minute, 0–59.
    pub minute: u8,
    /// ISO weekdays, 1 = Monday … 7 = Sunday; empty = every day.
    #[serde(default)]
    pub days: Vec<u8>,
    /// Whether this time is on.
    pub enabled: bool,
    /// A Bengle's firmware window length, minutes, ending earlier at the
    /// next scheduled sleep. `None` = the firmware default,
    /// [`FIRMWARE_DEFAULT_WINDOW_MIN`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_awake_min: Option<u32>,
}

/// One sleep time.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepTime {
    /// Hour, 0–23.
    pub hour: u8,
    /// Minute, 0–59.
    pub minute: u8,
    /// ISO weekdays; empty = every day.
    #[serde(default)]
    pub days: Vec<u8>,
    /// Whether this time is on.
    pub enabled: bool,
}

/// The user's schedule.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineSchedule {
    /// The master switch.
    pub enabled: bool,
    /// Wake times.
    #[serde(default)]
    pub wakes: Vec<WakeTime>,
    /// Sleep times.
    #[serde(default)]
    pub sleeps: Vec<SleepTime>,
}

/// One firmware wake window.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareWakeWindow {
    /// 0 = Sunday … 6 = Saturday.
    pub dow: u8,
    /// Start, minutes after local midnight.
    pub start_min: u16,
    /// End, minutes after local midnight, exclusive, at most 1440.
    pub end_min: u16,
}

impl FirmwareWakeWindow {
    /// The `ScheduleEntry` word: `(dow << 22) | (startMin << 11) | endMin`.
    #[must_use]
    pub fn pack(self) -> u32 {
        (u32::from(self.dow) << 22) | (u32::from(self.start_min) << 11) | u32::from(self.end_min)
    }
}

fn valid_time(hour: u8, minute: u8) -> bool {
    hour < 24 && minute < 60
}

/// Each listed ISO day once, in the order given; every day when the list is
/// empty. Out-of-range days are dropped, so a list of only those is no day
/// (decaid `firmware_wake_window.dart:57-62`).
fn days_or_all(days: &[u8]) -> Vec<u8> {
    if days.is_empty() {
        return (1..=7).collect();
    }
    let mut out = Vec::new();
    for d in days.iter().copied().filter(|d| (1..=7).contains(d)) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// The schedule's firmware windows (decaid `translateWakeSchedules`): each
/// enabled wake on each of its days, its keep-awake minutes long (240 when
/// unset), carried past midnight into the next day's window. Nothing when the
/// schedule is off. At most [`FIRMWARE_MAX_WAKE_WINDOWS`]: the first ones, as
/// de1app and decaid push them ([`firmware_wake_window_plan`] counts the rest).
#[must_use]
pub fn firmware_wake_windows(schedule: &MachineSchedule) -> Vec<FirmwareWakeWindow> {
    firmware_wake_window_plan(schedule).windows
}

/// What a Bengle is sent and what it can't hold (#678): the first
/// [`FIRMWARE_MAX_WAKE_WINDOWS`] firmware entries, and how many more the
/// schedule makes. An entry is a window or a wake's after-midnight half, so a
/// wake can be half kept.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareWakeWindowPlan {
    pub windows: Vec<FirmwareWakeWindow>,
    /// Entries past the cap, left out of the push. The editor says so.
    pub dropped: u32,
    /// How many entries a Bengle holds ([`FIRMWARE_MAX_WAKE_WINDOWS`]).
    pub cap: u32,
}

#[allow(clippy::cast_possible_truncation)]
const FIRMWARE_CAP: u32 = FIRMWARE_MAX_WAKE_WINDOWS as u32;

/// The firmware entries for `schedule`, capped, with the count left out.
#[must_use]
pub fn firmware_wake_window_plan(schedule: &MachineSchedule) -> FirmwareWakeWindowPlan {
    let mut windows = Vec::new();
    let mut dropped = 0u32;
    if !schedule.enabled {
        return FirmwareWakeWindowPlan {
            windows,
            dropped,
            cap: FIRMWARE_CAP,
        };
    }
    for wake in schedule.wakes.iter().filter(|w| w.enabled) {
        if !valid_time(wake.hour, wake.minute) {
            continue;
        }
        let keep = wake
            .keep_awake_min
            .filter(|m| *m > 0)
            .unwrap_or(FIRMWARE_DEFAULT_WINDOW_MIN);
        let start = u32::from(wake.hour) * 60 + u32::from(wake.minute);
        for iso in days_or_all(&wake.days) {
            // The window ends at the next scheduled sleep when that comes
            // first, so the firmware never holds the machine awake against
            // Crema's own Sleep (de1app sends its D_Scheduler wakes as
            // [t, t+1) for the same reason, `de1_comms.tcl:1512-1514`).
            let duration =
                minutes_to_next_sleep(schedule, iso, start).map_or(keep, |m| m.min(keep));
            // ISO 7 (Sunday) is firmware 0, as decaid's `dartDay % 7`.
            let mut dow = iso % 7;
            let mut day_start = start;
            let mut remaining = duration;
            while remaining > 0 {
                let end = (day_start + remaining).min(1440);
                if windows.len() < FIRMWARE_MAX_WAKE_WINDOWS {
                    windows.push(FirmwareWakeWindow {
                        dow,
                        start_min: u16::try_from(day_start).unwrap_or(0),
                        end_min: u16::try_from(end).unwrap_or(1440),
                    });
                } else {
                    dropped += 1;
                }
                remaining -= end - day_start;
                day_start = 0;
                dow = (dow + 1) % 7;
            }
        }
    }
    FirmwareWakeWindowPlan {
        windows,
        dropped,
        cap: FIRMWARE_CAP,
    }
}

/// [`firmware_wake_window_plan`] over JSON: a [`MachineSchedule`] in, the
/// plan out.
///
/// # Errors
/// The JSON parse error string on a malformed `schedule_json`.
pub fn firmware_wake_window_plan_json(schedule_json: &str) -> Result<String, String> {
    let s: MachineSchedule = serde_json::from_str(schedule_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&firmware_wake_window_plan(&s)).map_err(|e| e.to_string())
}

/// Minutes from ISO day `iso` at `start_min` to the next enabled sleep time,
/// within a week; `None` when there is none.
fn minutes_to_next_sleep(schedule: &MachineSchedule, iso: u8, start_min: u32) -> Option<u32> {
    const WEEK_MIN: u32 = 7 * 1440;
    let from = (u32::from(iso) - 1) * 1440 + start_min;
    schedule
        .sleeps
        .iter()
        .filter(|s| s.enabled && valid_time(s.hour, s.minute))
        .flat_map(|s| {
            let at = u32::from(s.hour) * 60 + u32::from(s.minute);
            days_or_all(&s.days)
                .into_iter()
                .map(move |d| (u32::from(d) - 1) * 1440 + at)
        })
        .map(|t| (t + WEEK_MIN - from) % WEEK_MIN)
        .filter(|m| *m > 0)
        .min()
}

/// Seconds since Sunday 00:00 for local wall-clock `local_ms` (decaid
/// `localSecondsSinceSunday`, `firmware_wake_window.dart:34-40`; de1app
/// `set_machine_clock`, `de1_comms.tcl:1461-1474`).
#[must_use]
pub fn seconds_since_sunday(local_ms: i64) -> u32 {
    // 1970-01-01 was a Thursday: day 0 is 4 days after a Sunday.
    let s = local_ms.div_euclid(1000);
    let since_sunday = (s + 4 * 86_400).rem_euclid(WEEK_S);
    u32::try_from(since_sunday).unwrap_or(0)
}

/// The ISO weekday (1 = Monday … 7 = Sunday) of local `local_ms`.
fn iso_weekday(local_ms: i64) -> u8 {
    // Day 0 (1970-01-01) was a Thursday, ISO 4.
    let day = local_ms.div_euclid(DAY_MS);
    u8::try_from((day + 3).rem_euclid(7) + 1).unwrap_or(1)
}

/// Whether `hour:minute` on one of `days` occurs exactly at local `at_ms`.
fn occurs_at(hour: u8, minute: u8, days: &[u8], at_ms: i64) -> bool {
    valid_time(hour, minute)
        && at_ms.rem_euclid(DAY_MS) == (i64::from(hour) * 60 + i64::from(minute)) * MINUTE_MS
        && days_or_all(days).contains(&iso_weekday(at_ms))
}

impl MachineSchedule {
    /// Whether this schedule, as it stands, has an enabled `action` time
    /// occurring at local `at_ms`: an edit keeps a due wake or sleep still
    /// waiting for the machine only if so (#954, #1026 review 1). It reads
    /// the occurrence itself, never the runner's watermark, so it gives the
    /// same answer after any number of edits.
    #[must_use]
    pub fn occurs_at(&self, action: ScheduleAction, at_ms: i64) -> bool {
        if !self.enabled {
            return false;
        }
        match action {
            ScheduleAction::Wake => self
                .wakes
                .iter()
                .any(|w| w.enabled && occurs_at(w.hour, w.minute, &w.days, at_ms)),
            ScheduleAction::Sleep => self
                .sleeps
                .iter()
                .any(|s| s.enabled && occurs_at(s.hour, s.minute, &s.days, at_ms)),
        }
    }
}

/// The latest occurrence of `hour:minute` on one of `days` at or before
/// `local_ms`, within the last week.
fn last_occurrence(hour: u8, minute: u8, days: &[u8], local_ms: i64) -> Option<i64> {
    if !valid_time(hour, minute) {
        return None;
    }
    let days = days_or_all(days);
    let midnight = local_ms.div_euclid(DAY_MS).checked_mul(DAY_MS)?;
    let at = (i64::from(hour) * 60 + i64::from(minute)) * MINUTE_MS;
    (0..8)
        .filter_map(|back| midnight.checked_sub(back * DAY_MS)?.checked_add(at))
        .filter(|t| *t <= local_ms && days.contains(&iso_weekday(*t)))
        .max()
}

/// The next occurrence of a valid local time strictly after `local_ms`.
fn next_occurrence(hour: u8, minute: u8, days: &[u8], local_ms: i64) -> Option<i64> {
    if !valid_time(hour, minute) {
        return None;
    }
    let days = days_or_all(days);
    let midnight = local_ms.div_euclid(DAY_MS).checked_mul(DAY_MS)?;
    let at = (i64::from(hour) * 60 + i64::from(minute)) * MINUTE_MS;
    (0..8)
        .filter_map(|ahead| midnight.checked_add(ahead * DAY_MS)?.checked_add(at))
        .find(|t| *t > local_ms && days.contains(&iso_weekday(*t)))
}

/// The earliest enabled wake strictly after `now_local_ms`. Its local
/// timestamp is also the occurrence identity: duplicate rows for the same
/// minute coalesce. The shell resolves it to a UTC instant in its zone.
#[must_use]
pub fn schedule_next_due(schedule: &MachineSchedule, now_local_ms: i64) -> Option<i64> {
    if !schedule.enabled {
        return None;
    }
    schedule
        .wakes
        .iter()
        .filter(|w| w.enabled)
        .filter_map(|w| next_occurrence(w.hour, w.minute, &w.days, now_local_ms))
        .min()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduleQuery {
    schedule: MachineSchedule,
    now_local_ms: i64,
}

/// JSON bridge for [`schedule_next_due`].
///
/// # Errors
/// Malformed query JSON.
pub fn schedule_next_due_json(input: &str) -> Result<String, String> {
    let query: ScheduleQuery = serde_json::from_str(input).map_err(|e| e.to_string())?;
    serde_json::to_string(&schedule_next_due(&query.schedule, query.now_local_ms))
        .map_err(|e| e.to_string())
}

/// What the schedule asks for now.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleAction {
    /// Wake the machine (a wake time came).
    Wake,
    /// Put the machine to sleep (a sleep time came).
    Sleep,
}

/// What came due at a [`ScheduleRunner::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// A wake time.
    Wake,
    /// A sleep time: it waits for a busy machine within the grace only.
    ClockSleep,
}

impl Due {
    /// The action the shells are told about.
    #[must_use]
    pub fn action(self) -> ScheduleAction {
        match self {
            Self::Wake => ScheduleAction::Wake,
            Self::ClockSleep => ScheduleAction::Sleep,
        }
    }
}

/// The clock-free runner: fires each due wake and sleep time once. What
/// sleeps the machine after a wake is the idle "Sleep after" (X36), not the
/// schedule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleRunner {
    /// The latest wake occurrence fired, local ms.
    fired_wake: Option<i64>,
    /// The latest sleep occurrence fired, local ms.
    fired_sleep: Option<i64>,
    /// The occurrence latch (B1-4): the latest wake occurrence that fired,
    /// by the tick or by the alarm ([`alarm`](Self::alarm)), local
    /// ms. Unlike `fired_wake`, an edit's or a start's
    /// [`rebase`](Self::rebase) never moves it, so the alarm a process was
    /// started for can still hand its occurrence over after the start
    /// rebased past it, and an occurrence that fired never fires again: not
    /// from the other trigger, and not in a clock that went back (a DST
    /// rollback with an edit inside the repeated hour, #1029 1026-9).
    latched_wake: Option<i64>,
    /// The same latch for sleeps.
    latched_sleep: Option<i64>,
    /// The last tick's offset of the local clock from UTC, ms: an offset that
    /// grows (a spring-forward, a zone change) widens the grace by the jump,
    /// so a time inside the skipped hour still fires. A clock that merely
    /// ran on (a laptop waking from sleep) widens nothing.
    last_offset: Option<i64>,
}

/// The most a forward clock jump widens the grace, ms.
const MAX_JUMP_MS: i64 = 2 * 60 * MINUTE_MS;

impl ScheduleRunner {
    /// Start counting from `local_ms`: occurrences before it never fire.
    /// Called when the runner first runs and on every edit, so turning a
    /// schedule on at 7:05 doesn't wake a machine for 7:00.
    pub fn rebase(&mut self, local_ms: i64) {
        self.fired_wake = Some(local_ms);
        self.fired_sleep = Some(local_ms);
    }

    /// The schedule's alarm (B1-4) at local `local_ms`: what the tick would
    /// fire there, by the same selection and tie rule, over the occurrences
    /// the latch has not seen (not the watermark: a start rebases past the
    /// occurrence its alarm was armed for). `jump_ms`: how far the local
    /// clock jumped forward between the alarm's occurrence and its instant
    /// (a spring-forward the alarm was resolved across), which widens the
    /// grace as a tick seeing the jump does. Latches what it fires, the sleep
    /// a wake beats included, as the tick does. The occurrence fired, with
    /// what it is.
    pub fn alarm(
        &mut self,
        schedule: &MachineSchedule,
        local_ms: i64,
        jump_ms: i64,
    ) -> Option<(Due, i64)> {
        if !schedule.enabled {
            return None;
        }
        let grace = SCHEDULE_GRACE_MS + jump_ms.clamp(0, MAX_JUMP_MS);
        let (wake, sleep) = select(
            schedule,
            local_ms,
            grace,
            self.latched_wake,
            self.latched_sleep,
        );
        self.fire(wake, sleep)
    }

    /// The occurrence latch: the latest wake and sleep occurrence fired,
    /// local ms, for the shell to keep across a restart
    /// ([`restore_latch`](Self::restore_latch)).
    #[must_use]
    pub fn latch(&self) -> (Option<i64>, Option<i64>) {
        (self.latched_wake, self.latched_sleep)
    }

    /// Restore a latch kept from an earlier run (B1-4): an occurrence it
    /// holds never fires again, whatever the clock does. It only moves on.
    pub fn restore_latch(&mut self, wake: Option<i64>, sleep: Option<i64>) {
        self.latched_wake = self.latched_wake.max(wake);
        self.latched_sleep = self.latched_sleep.max(sleep);
    }

    /// Fire the latest due `wake` and `sleep` occurrences: both latch, and
    /// a wake and a sleep due together resolve to the later of the two (a
    /// tie: the wake).
    fn fire(&mut self, wake: Option<i64>, sleep: Option<i64>) -> Option<(Due, i64)> {
        if let Some(s) = sleep {
            self.fired_sleep = self.fired_sleep.max(Some(s));
            self.latched_sleep = self.latched_sleep.max(Some(s));
        }
        if let Some(occ) = wake {
            self.fired_wake = self.fired_wake.max(Some(occ));
            self.latched_wake = self.latched_wake.max(Some(occ));
            if sleep.is_none_or(|s| occ >= s) {
                return Some((Due::Wake, occ));
            }
        }
        sleep.map(|s| (Due::ClockSleep, s))
    }

    /// The occurrence (local ms) that `due`, just returned by
    /// [`tick`](Self::tick), fired for.
    #[must_use]
    pub fn occurrence(&self, due: Due) -> Option<i64> {
        match due {
            Due::Wake => self.fired_wake,
            Due::ClockSleep => self.fired_sleep,
        }
    }

    /// What is due at local `local_ms` (UTC `utc_ms`), at most one thing. A
    /// wake and a sleep due together resolve to the later of the two.
    pub fn tick(&mut self, schedule: &MachineSchedule, local_ms: i64, utc_ms: i64) -> Option<Due> {
        let offset = local_ms - utc_ms;
        let jump = self
            .last_offset
            .map_or(0, |last| (offset - last).clamp(0, MAX_JUMP_MS));
        self.last_offset = Some(offset);
        if !schedule.enabled {
            return None;
        }
        let grace = SCHEDULE_GRACE_MS + jump;
        // Past the watermark and the latch (see `latched_wake`).
        let (wake, sleep) = select(
            schedule,
            local_ms,
            grace,
            self.fired_wake.max(self.latched_wake),
            self.fired_sleep.max(self.latched_sleep),
        );
        self.fire(wake, sleep).map(|(due, _)| due)
    }
}

/// The latest enabled wake and sleep occurrence at or before `local_ms`,
/// at most `grace` old and past its floor: what the tick and the alarm fire.
/// A wake with a later sleep in that window, fired or not, is not due: the
/// later of the two wins, whichever trigger comes first (B1-4).
fn select(
    schedule: &MachineSchedule,
    local_ms: i64,
    grace: i64,
    wake_floor: Option<i64>,
    sleep_floor: Option<i64>,
) -> (Option<i64>, Option<i64>) {
    let due = |occ: Option<i64>, floor: Option<i64>| {
        occ.filter(|t| local_ms - t <= grace && floor.is_none_or(|f| *t > f))
    };
    let wake = schedule
        .wakes
        .iter()
        .filter(|w| w.enabled)
        .filter_map(|w| {
            due(
                last_occurrence(w.hour, w.minute, &w.days, local_ms),
                wake_floor,
            )
        })
        .max();
    let sleeps = || {
        schedule
            .sleeps
            .iter()
            .filter(|s| s.enabled)
            .filter_map(|s| last_occurrence(s.hour, s.minute, &s.days, local_ms))
    };
    let sleep = sleeps().filter_map(|s| due(Some(s), sleep_floor)).max();
    let latest_sleep = sleeps().filter_map(|s| due(Some(s), None)).max();
    let wake = wake.filter(|w| latest_sleep.is_none_or(|s| *w >= s));
    (wake, sleep)
}

/// A schedule from de1app's built-in scheduler (`scheduler_enable`,
/// `scheduler_wake`, `scheduler_sleep`, seconds after midnight, every day;
/// `de1plus/machine.tcl:382-385`): one daily wake that keeps the machine
/// awake for the window. `None` when the file had no wake time.
///
/// de1app's `scheduler_sleep` is not a sleep time. It ends an enforced-awake
/// window that starts at `scheduler_wake`: the scheduled sleep is commented
/// out and its proc logs "OBSOLETE: scheduled sleep is now an enforced awake
/// time" (`de1plus/vars.tcl:211-212`, `:225-228`); the screen saver, which is
/// what sleeps the machine, is held off between wake and sleep
/// (`gui.tcl:921-926`); on a Bengle, [wake, sleep) goes out as a firmware wake
/// window (`de1_comms.tcl:1532-1541`). So the import adds no [`SleepTime`]:
/// one would sleep a classic DE1 at that time every day, even after a wake by
/// hand, and cut a Bengle's firmware window. The window, `window_minutes`
/// (sleep − wake in whole minutes, as `settings_import` counts it), becomes
/// the wake's keep-awake minutes: a Bengle's firmware window. A classic DE1
/// keeps no window of its own: it sleeps by the idle "Sleep after" (X36),
/// and the import plan says so. With no window (no sleep time, or a window
/// of 0) it stays unset, at the firmware default.
#[must_use]
pub fn schedule_from_de1app(
    enabled: Option<bool>,
    wake_hour: Option<u8>,
    wake_minute: Option<u8>,
    window_minutes: Option<u32>,
) -> Option<MachineSchedule> {
    let (hour, minute) = (wake_hour?, wake_minute?);
    let window = window_minutes.filter(|m| *m > 0);
    Some(MachineSchedule {
        enabled: enabled.unwrap_or(false),
        wakes: vec![WakeTime {
            hour,
            minute,
            days: Vec::new(),
            enabled: true,
            keep_awake_min: window,
        }],
        sleeps: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wake(hour: u8, minute: u8, days: &[u8], keep: Option<u32>) -> WakeTime {
        WakeTime {
            hour,
            minute,
            days: days.to_vec(),
            enabled: true,
            keep_awake_min: keep,
        }
    }

    fn schedule(wakes: Vec<WakeTime>, sleeps: Vec<SleepTime>) -> MachineSchedule {
        MachineSchedule {
            enabled: true,
            wakes,
            sleeps,
        }
    }

    /// `n` wakes on every day, an hour each, at 06:00, 08:00, …: 7·n entries.
    fn daily(n: u8) -> Vec<WakeTime> {
        (0..n).map(|i| wake(6 + 2 * i, 0, &[], Some(60))).collect()
    }

    #[test]
    fn windows_over_the_cap_report_the_dropped_count() {
        // 28 + 5 = 33 entries: 32 pushed, 1 dropped.
        let mut wakes = daily(4);
        wakes.push(wake(18, 0, &[1, 2, 3, 4, 5], Some(60)));
        let plan = firmware_wake_window_plan(&schedule(wakes.clone(), vec![]));
        assert_eq!((plan.windows.len(), plan.dropped), (32, 1));
        // 35 + 5 = 40: 8 dropped.
        let mut wakes = daily(5);
        wakes.push(wake(19, 0, &[1, 2, 3, 4, 5], Some(60)));
        let plan = firmware_wake_window_plan(&schedule(wakes, vec![]));
        assert_eq!((plan.windows.len(), plan.dropped), (32, 8));
        assert_eq!(firmware_wake_windows(&schedule(daily(4), vec![])).len(), 28);
        assert_eq!(
            firmware_wake_window_plan(&schedule(daily(4), vec![])).dropped,
            0
        );
    }

    #[test]
    fn a_wake_split_at_midnight_can_be_half_kept() {
        // 28 + 3 = 31 entries, then a Monday 23:00 wake of 2 h: its evening
        // half is entry 32 (kept), its after-midnight half entry 33 (dropped).
        let mut wakes = daily(4);
        wakes.push(wake(18, 0, &[1, 2, 3], Some(60)));
        wakes.push(wake(23, 0, &[1], Some(120)));
        let plan = firmware_wake_window_plan(&schedule(wakes, vec![]));
        assert_eq!(plan.dropped, 1);
        assert_eq!(
            plan.windows[31],
            FirmwareWakeWindow {
                dow: 1,
                start_min: 23 * 60,
                end_min: 1440
            }
        );
    }

    /// decaid `firmware_wake_window_test.dart:86-95`: a disabled wake sends
    /// no window.
    #[test]
    fn a_disabled_wake_sends_no_window() {
        let mut off = wake(7, 0, &[1], Some(60));
        off.enabled = false;
        let s = schedule(vec![off, wake(8, 0, &[1], Some(60))], vec![]);
        assert_eq!(
            firmware_wake_windows(&s),
            vec![FirmwareWakeWindow {
                dow: 1,
                start_min: 480,
                end_min: 540
            }]
        );
    }

    /// A tick with the local clock at UTC (a steady offset).
    fn tick(r: &mut ScheduleRunner, s: &MachineSchedule, at: i64) -> Option<ScheduleAction> {
        r.tick(s, at, at).map(Due::action)
    }

    /// Monday 2026-11-30 00:00, local.
    const MONDAY: i64 = 1_795_996_800_000;
    const H: i64 = 3_600_000;

    #[test]
    fn the_monday_fixture_is_a_monday() {
        assert_eq!(iso_weekday(MONDAY), 1);
        assert_eq!(seconds_since_sunday(MONDAY), 86_400);
        assert_eq!(seconds_since_sunday(MONDAY - 1), 86_399);
        assert_eq!(seconds_since_sunday(MONDAY + 6 * 86_400_000), 0, "Sunday");
    }

    /// decaid `firmware_wake_window.dart:18`: `(dow << 22) | (startMin << 11) | endMin`.
    #[test]
    fn packing_matches_decaid_and_de1app() {
        // Monday 07:00 for 240 min: dow 1, 420..660.
        let w = FirmwareWakeWindow {
            dow: 1,
            start_min: 420,
            end_min: 660,
        };
        assert_eq!(w.pack(), (1 << 22) | (420 << 11) | 660);
        assert_eq!(w.pack(), 0x004D_2294);
        // de1app's D_Scheduler [t, t+1) window, Saturday 23:59.
        let w = FirmwareWakeWindow {
            dow: 6,
            start_min: 1439,
            end_min: 1440,
        };
        assert_eq!(w.pack(), (6 << 22) | (1439 << 11) | 1440);
        assert_eq!(w.pack(), 0x01AC_FDA0);
    }

    /// decaid `translateWakeSchedules`: empty days = every day, 240 min by
    /// default, ISO Sunday is firmware 0, a window past midnight splits.
    #[test]
    fn windows_translate_as_decaid_does() {
        let w = firmware_wake_windows(&schedule(vec![wake(7, 0, &[], None)], vec![]));
        assert_eq!(w.len(), 7);
        assert_eq!(
            w.iter().map(|w| w.dow).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5, 6, 0]
        );
        assert!(w.iter().all(|w| (w.start_min, w.end_min) == (420, 660)));
        // Sunday 23:00 for 120 min: Sunday 1380..1440, then Monday 0..60.
        let w = firmware_wake_windows(&schedule(vec![wake(23, 0, &[7], Some(120))], vec![]));
        assert_eq!(
            w,
            vec![
                FirmwareWakeWindow {
                    dow: 0,
                    start_min: 1380,
                    end_min: 1440
                },
                FirmwareWakeWindow {
                    dow: 1,
                    start_min: 0,
                    end_min: 60
                },
            ]
        );
        // Off, disabled, bad times: nothing. The table holds 32.
        let mut off = schedule(vec![wake(7, 0, &[], None)], vec![]);
        off.enabled = false;
        assert!(firmware_wake_windows(&off).is_empty());
        assert!(firmware_wake_windows(&schedule(vec![wake(24, 0, &[], None)], vec![])).is_empty());
        let many = (0..6).map(|h| wake(h * 4, 0, &[], Some(300))).collect();
        assert_eq!(firmware_wake_windows(&schedule(many, vec![])).len(), 32);
    }

    /// decaid's own cases, `test/models/firmware_wake_window_test.dart:6-129`.
    #[test]
    fn decaids_translate_and_clock_cases() {
        let win = |dow, start_min, end_min| FirmwareWakeWindow {
            dow,
            start_min,
            end_min,
        };
        let one = |w: WakeTime| firmware_wake_windows(&schedule(vec![w], vec![]));
        // :33-40
        assert_eq!(one(wake(6, 0, &[1], Some(30))), vec![win(1, 360, 390)]);
        // :42-50
        assert_eq!(
            one(wake(23, 0, &[1], None)),
            vec![win(1, 1380, 1440), win(2, 0, 180)]
        );
        // :52-60
        assert_eq!(
            one(wake(23, 30, &[1], Some(120))),
            vec![win(1, 1410, 1440), win(2, 0, 90)]
        );
        // :62-75
        assert_eq!(
            one(wake(0, 0, &[1], Some(2880))),
            vec![win(1, 0, 1440), win(2, 0, 1440)]
        );
        // :77-84
        let w = firmware_wake_windows(&schedule(
            vec![
                wake(6, 0, &[7], None),
                wake(7, 0, &[1], None),
                wake(8, 0, &[6], None),
            ],
            vec![],
        ));
        assert_eq!(w.iter().map(|w| w.dow).collect::<Vec<_>>(), vec![0, 1, 6]);
        // :101-113
        assert!(one(wake(25, 0, &[1], None)).is_empty());
        assert!(one(wake(6, 60, &[1], None)).is_empty());
        assert!(one(wake(6, 0, &[0, 8], None)).is_empty());
        // :115-118
        assert_eq!(win(3, 360, 390).pack(), (3 << 22) | (360 << 11) | 390);
        // :120-129
        let five = (0..5).map(|h| wake(6 + h, 0, &[], None)).collect();
        assert_eq!(firmware_wake_windows(&schedule(five, vec![])).len(), 32);
        // :7-15, local 2026-01-14 08:30:15 (a Wednesday) and Sunday 2026-01-11.
        let sunday = 1_768_089_600_000_i64;
        assert_eq!(seconds_since_sunday(sunday), 0);
        assert_eq!(seconds_since_sunday(sunday + 86_399_000), 86_399);
        assert_eq!(
            seconds_since_sunday(sunday + 3 * 86_400_000 + (8 * 3600 + 30 * 60 + 15) * 1000),
            3 * 86_400 + 8 * 3600 + 30 * 60 + 15
        );
    }

    #[test]
    fn a_wake_fires_once_in_its_grace_and_only_on_its_days() {
        let s = schedule(vec![wake(7, 0, &[1, 2, 3, 4, 5], Some(60))], vec![]);
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY);
        assert_eq!(tick(&mut r, &s, MONDAY + 7 * H - 1), None);
        assert_eq!(
            tick(&mut r, &s, MONDAY + 7 * H + 30_000),
            Some(ScheduleAction::Wake)
        );
        assert_eq!(tick(&mut r, &s, MONDAY + 7 * H + 60_000), None, "once");
        // X36: the schedule never sleeps the machine after a wake; the idle
        // "Sleep after" does.
        assert_eq!(
            tick(&mut r, &s, MONDAY + 7 * H + 30 * 60_000 + 30_000),
            None
        );
        assert_eq!(tick(&mut r, &s, MONDAY + 9 * H + 30_000), None);
        // Saturday: not a wake day.
        assert_eq!(tick(&mut r, &s, MONDAY + 5 * 24 * H + 7 * H + 1000), None);
        // Tuesday, 11 minutes late: past the grace.
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY + 24 * H);
        assert_eq!(
            tick(&mut r, &s, MONDAY + 24 * H + 7 * H + 11 * 60_000),
            None
        );
    }

    #[test]
    fn turning_it_on_after_a_wake_time_does_not_wake_for_it() {
        let s = schedule(vec![wake(7, 0, &[], None)], vec![]);
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY + 7 * H + 5 * 60_000);
        assert_eq!(tick(&mut r, &s, MONDAY + 7 * H + 6 * 60_000), None);
        assert_eq!(
            tick(&mut r, &s, MONDAY + 31 * H + 1000),
            Some(ScheduleAction::Wake),
            "the next day"
        );
    }

    #[test]
    fn sleep_times_fire_once() {
        let s = schedule(
            vec![],
            vec![SleepTime {
                hour: 22,
                minute: 30,
                days: vec![],
                enabled: true,
            }],
        );
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY);
        assert_eq!(
            tick(&mut r, &s, MONDAY + 22 * H + 31 * 60_000),
            Some(ScheduleAction::Sleep)
        );
        assert_eq!(tick(&mut r, &s, MONDAY + 22 * H + 32 * 60_000), None);
        assert_eq!(
            tick(&mut r, &s, MONDAY + 46 * H + 31 * 60_000),
            Some(ScheduleAction::Sleep),
            "the next day"
        );
    }

    /// de1app's `scheduler_sleep` ends an enforced-awake window
    /// (`vars.tcl:211-228`): the import keeps the machine awake for the
    /// window and never adds a daily sleep.
    #[test]
    fn de1app_scheduler_imports_an_awake_window_with_no_sleep_time() {
        // scheduler_wake 25500 (07:05), scheduler_sleep 68700 (19:05): 720 min.
        let s = schedule_from_de1app(Some(true), Some(7), Some(5), Some(720)).unwrap();
        assert!(s.enabled);
        assert_eq!(s.wakes, vec![wake(7, 5, &[], Some(720))]);
        assert!(s.sleeps.is_empty(), "no daily sleep from scheduler_sleep");
        assert!(schedule_from_de1app(Some(true), None, None, None).is_none());
        // `scheduler_enable` 0 or absent imports the wake switched off.
        assert!(
            !schedule_from_de1app(None, Some(7), Some(5), Some(720))
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn a_de1app_schedule_with_no_sleep_time_leaves_the_wake_rule_at_defaults() {
        for window in [None, Some(0)] {
            let s = schedule_from_de1app(Some(true), Some(6), Some(30), window).unwrap();
            assert_eq!(s.wakes, vec![wake(6, 30, &[], None)], "{window:?}");
            assert!(s.sleeps.is_empty());
        }
    }

    /// The imported window reaches a Bengle whole: one 720-minute window a
    /// day, not cut by a sleep time, as de1app pushes [wake, sleep)
    /// (`de1_comms.tcl:1532-1541`).
    #[test]
    fn an_imported_de1app_schedule_gives_a_whole_firmware_window_each_day() {
        let s = schedule_from_de1app(Some(true), Some(7), Some(5), Some(720)).unwrap();
        let w = firmware_wake_windows(&s);
        assert_eq!(w.len(), 7);
        for (i, win) in w.iter().enumerate() {
            assert_eq!((win.start_min, win.end_min), (425, 1145), "window {i}");
        }
        let mut days: Vec<u8> = w.iter().map(|x| x.dow).collect();
        days.sort_unstable();
        assert_eq!(days, vec![0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn the_schedule_round_trips_and_omits_what_is_unset() {
        let s = schedule(vec![wake(7, 0, &[1], None)], vec![]);
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            !json.contains("keepAwakeMin")
                && !json.contains("sleepAfterShotMin")
                && !json.contains("sleepAfterUseMin")
                && !json.contains("sleepCapMin"),
            "{json}"
        );
        let back: MachineSchedule = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // Every field set.
        let s = schedule(vec![wake(7, 0, &[1, 2], Some(90))], vec![]);
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""keepAwakeMin":90"#), "{json}");
        let back: MachineSchedule = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // X36: a schedule saved with the removed sleep rules reads, without
        // them (pre-production: settings, not data).
        let old = r#"{"enabled":true,"wakes":[{"hour":7,"minute":0,"days":[1,2],"enabled":true,"keepAwakeMin":90,"sleepAfterUseMin":45,"sleepCapMin":150}],"sleeps":[],"sleepAfterShotMin":20}"#;
        let back: MachineSchedule = serde_json::from_str(old).unwrap();
        assert_eq!(back, s);
    }

    /// Spring forward: the local clock skips 02:00-03:00. A wake at 02:30
    /// fires at the first tick after the jump; fall back repeats 01:00-02:00
    /// and a wake at 01:30 fires once.
    #[test]
    fn dst_transitions_fire_each_wake_once() {
        let s = schedule(vec![wake(2, 30, &[], None)], vec![]);
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY);
        // 01:59:30 local, then 30 s later the clock reads 03:00: the offset
        // from UTC grew by an hour.
        let utc = MONDAY + 2 * H - 30_000;
        assert_eq!(
            r.tick(&s, MONDAY + 2 * H - 30_000, utc).map(Due::action),
            None
        );
        assert_eq!(
            r.tick(&s, MONDAY + 3 * H, utc + 30_000).map(Due::action),
            Some(ScheduleAction::Wake),
            "inside the skipped hour"
        );
        // Without the jump (a steady clock), 30 min late is past the grace.
        let mut steady = ScheduleRunner::default();
        steady.rebase(MONDAY);
        assert_eq!(tick(&mut steady, &s, MONDAY + 3 * H), None);
        // Fall back: 01:30 fires, the clock goes back to 01:00, and 01:30
        // comes round again without firing.
        let s = schedule(vec![wake(1, 30, &[], None)], vec![]);
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY);
        let utc = MONDAY;
        assert_eq!(
            r.tick(&s, MONDAY + H + 30 * 60_000, utc + H + 30 * 60_000)
                .map(Due::action),
            Some(ScheduleAction::Wake)
        );
        assert_eq!(
            r.tick(&s, MONDAY + H, utc + 2 * H).map(Due::action),
            None,
            "back to 01:00"
        );
        assert_eq!(
            r.tick(&s, MONDAY + H + 30 * 60_000, utc + 2 * H + 30 * 60_000)
                .map(Due::action),
            None,
            "01:30 again"
        );
    }

    /// A laptop that slept through the wake resumes 90 minutes late: local
    /// and UTC both ran on, the offset is unchanged, so the grace isn't
    /// widened and the stale wake doesn't fire.
    #[test]
    fn a_laptop_resuming_90_minutes_late_does_not_wake_for_a_stale_time() {
        let s = schedule(vec![wake(7, 0, &[], None)], vec![]);
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY);
        let offset = -8 * H; // Oregon, PST
        assert_eq!(
            r.tick(
                &s,
                MONDAY + 7 * H - 60_000,
                MONDAY + 7 * H - 60_000 - offset
            )
            .map(Due::action),
            None
        );
        let resumed = MONDAY + 8 * H + 29 * 60_000;
        assert_eq!(r.tick(&s, resumed, resumed - offset).map(Due::action), None);
        // A wake that goes out late, inside the grace, still fires.
        let mut r = ScheduleRunner::default();
        r.rebase(MONDAY);
        let late = MONDAY + 7 * H + 9 * 60_000;
        assert_eq!(tick(&mut r, &s, late), Some(ScheduleAction::Wake));
    }

    /// A wake's window ends at the next sleep when it comes first.
    #[test]
    fn a_window_ends_at_the_next_sleep() {
        let s = schedule(
            vec![wake(7, 0, &[1], None)],
            vec![SleepTime {
                hour: 9,
                minute: 0,
                days: vec![1],
                enabled: true,
            }],
        );
        let w = firmware_wake_windows(&s);
        assert_eq!((w[0].start_min, w[0].end_min), (420, 540), "2 h, not 4 h");
        // A sleep after the keep-awake leaves the keep-awake.
        let s = schedule(
            vec![wake(7, 0, &[1], Some(60))],
            vec![SleepTime {
                hour: 22,
                minute: 0,
                days: vec![],
                enabled: true,
            }],
        );
        assert_eq!(firmware_wake_windows(&s)[0].end_min, 480);
    }
}
