//! When the screensaver shows, when it goes, and when a tap on it wakes the
//! DE1 (SS3, #841). Both shells feed it; the rules were Android's
//! (`SleepRules.kt`, `PresenceController.kt`, `SaverAppearance.kt`, #977,
//! #1077) and live here so the web saver follows the same ones.
//!
//! Everything is pure: the shell passes a monotonic clock in milliseconds
//! (`SystemClock.elapsedRealtime`, `performance.now`), never a wall clock,
//! for the attribution windows.
//!
//! - **Raise on sleep:** a live awake to asleep transition raises the saver,
//!   unless the app asked for that sleep (the power button, the schedule) or
//!   a firmware flash holds the display. The first report after connect does
//!   not (Decenza's startup grace).
//! - **A recipe run in progress holds it off (#1400):** no sleep raises it, and
//!   the shell takes a showing one down when `RunHolds::saver` comes on.
//! - **Dismiss on wake:** the machine waking while the saver shows dismisses
//!   it, unless the schedule woke it (no one is at the machine).
//! - **Dismiss on a shot or flow:** a shot, steam, hot water or a flush
//!   beginning while the saver shows dismisses it, wherever it was started.
//!   Nothing is sent to the DE1.
//! - **Tap wakes only the idle timer's sleep (#1077):** with "Wake machine
//!   with screensaver" on and the link up, a tap wakes a machine the app's
//!   own idle timer put to sleep. A sleep someone chose (a GHC tap, the power
//!   button, the schedule, one in place at connect) stays. Leaving the tab or
//!   the app is never a tap: the shells only call [`SaverPresence::tap_wakes`]
//!   from a real tap on the saver.

use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// How long after the app's own Sleep (the idle timer's, the power button's,
/// the schedule's) or the schedule's wake a state report is still taken for
/// it. Android's `APP_SLEEP_WINDOW_MS`.
pub const SAVER_ATTRIBUTION_WINDOW_MS: u64 = 15_000;

/// The newest photos a slideshow keeps from a folder or an import. The
/// count it shows still includes the older ones.
pub const SAVER_PHOTO_CAP: u32 = 500;

/// The size cap of the cache of downscaled photos.
pub const SAVER_CACHE_BYTES: u64 = 150 * 1024 * 1024;

/// Sleep and its `GoingToSleep` run-up both count as "the machine is down".
fn is_asleep(state: Option<MachineState>) -> bool {
    matches!(
        state,
        Some(MachineState::Sleep | MachineState::GoingToSleep)
    )
}

/// A shot, steam, hot water or a flush.
fn is_flow(state: MachineState) -> bool {
    use MachineState::{Espresso, HotWater, HotWaterRinse, Steam};
    matches!(state, Espresso | Steam | HotWater | HotWaterRinse)
}

/// `at` (a mark, `None` = none) is within the attribution window before `now`.
/// A clock that went backwards is not.
fn fresh(at: Option<u64>, now_ms: u64) -> bool {
    at.is_some_and(|at| now_ms >= at && now_ms - at < SAVER_ATTRIBUTION_WINDOW_MS)
}

/// What a machine state report does to the saver.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaverChange {
    /// Nothing.
    Keep,
    /// Show the saver.
    Raise,
    /// Hide it: someone woke the machine, or a shot or flow began.
    Dismiss,
}

/// The marks the saver rules need, one per display. Not persisted: a reload
/// starts with none, so no sleep is the idle timer's until it sends one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaverPresence {
    /// The last sleep the app asked for, until spent on a sleep transition.
    app_sleep_at: Option<u64>,
    /// The idle timer's last Sleep, until spent on a sleep transition.
    idle_sleep_at: Option<u64>,
    /// The schedule's last wake, until spent on a wake transition.
    scheduled_wake_at: Option<u64>,
    /// The sleep the machine is in now is one the idle timer sent.
    sleep_from_idle_timer: bool,
}

impl SaverPresence {
    /// A new display: no marks.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The app asked the DE1 to sleep (the power button, a mirrored peer, the
    /// schedule's sleep): the sleep that follows is deliberate, not idle, and
    /// doesn't raise the saver.
    pub fn app_sleep_requested(&mut self, now_ms: u64) {
        self.app_sleep_at = Some(now_ms);
    }

    /// The app's idle timer sent Sleep (`IdleSleepRequested`). The sleep that
    /// follows raises the saver, and a tap may wake it.
    pub fn idle_sleep_sent(&mut self, now_ms: u64) {
        self.idle_sleep_at = Some(now_ms);
    }

    /// The schedule woke the DE1 (`ScheduleWoke`): the wake that follows
    /// leaves the saver up.
    pub fn schedule_woke(&mut self, now_ms: u64) {
        self.scheduled_wake_at = Some(now_ms);
    }

    /// The sleep the machine is in now is the idle timer's.
    #[must_use]
    pub fn sleep_is_idle_timers(&self) -> bool {
        self.sleep_from_idle_timer
    }

    /// A machine state report: `prev` is the state shown until now (`None`
    /// before the first report on this link). `flash_holds` is a firmware
    /// flash's own Sleep, `run_holds` a recipe run in progress
    /// (`RunHolds::saver`); `saver_showing` whether the saver is up.
    pub fn machine_state(
        &mut self,
        prev: Option<MachineState>,
        next: MachineState,
        now_ms: u64,
        flash_holds: bool,
        run_holds: bool,
        saver_showing: bool,
    ) -> SaverChange {
        let asleep = is_asleep(Some(next));
        let was_asleep = is_asleep(prev);
        // Whose sleep this is, for the tap. The mark is spent on the first
        // sleep after it, so a later GHC sleep is never taken for it.
        if asleep && !was_asleep {
            self.sleep_from_idle_timer = fresh(self.idle_sleep_at.take(), now_ms);
        } else if !asleep {
            self.sleep_from_idle_timer = false;
        }
        if !flash_holds && prev.is_some() && asleep && !was_asleep {
            // Spent only on a real awake to asleep transition: an unrelated
            // report between the write and the sleep keeps it.
            let asked = fresh(self.app_sleep_at.take(), now_ms);
            if !asked && !run_holds {
                return SaverChange::Raise;
            }
        } else if !asleep && saver_showing {
            let woken = was_asleep && !fresh(self.scheduled_wake_at.take(), now_ms);
            if woken || (is_flow(next) && prev != Some(next)) {
                return SaverChange::Dismiss;
            }
        }
        SaverChange::Keep
    }

    /// Whether a tap on the saver also wakes the DE1: "Wake machine with
    /// screensaver" on, the link up, the machine asleep (not still going to
    /// sleep), and the sleep the idle timer's.
    #[must_use]
    pub fn tap_wakes(
        &self,
        wake_with_saver: bool,
        de1_ready: bool,
        state: Option<MachineState>,
    ) -> bool {
        wake_with_saver
            && de1_ready
            && state == Some(MachineState::Sleep)
            && self.sleep_from_idle_timer
    }
}

/// What keeps the idle saver away when its deadline passes (de1app and
/// Decenza never interrupt these). The deadline is retried, not restarted.
#[typeshare]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SaverBusyInput {
    /// A firmware flash runs or holds the link.
    pub flash_holds: bool,
    pub shot_running: bool,
    pub profile_uploading: bool,
    /// `RunHolds::saver`: a recipe run in progress, hand-only runs included.
    pub run_holds_saver: bool,
    pub machine_state: Option<MachineState>,
}

/// The idle saver waits while any of these runs.
#[must_use]
pub fn saver_busy(input: &SaverBusyInput) -> bool {
    use MachineState::{Clean, Descale, Espresso, HotWater, HotWaterRinse, Steam};
    input.flash_holds
        || input.shot_running
        || input.profile_uploading
        || input.run_holds_saver
        || matches!(
            input.machine_state,
            Some(Espresso | Steam | HotWater | HotWaterRinse | Descale | Clean)
        )
}

/// JSON bridge for [`saver_busy`].
///
/// # Errors
/// Invalid input JSON.
pub fn saver_busy_json(input_json: &str) -> Result<String, String> {
    let input: SaverBusyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&saver_busy(&input)).map_err(|e| e.to_string())
}

/// After this long without a touch the saver falls back to the dim clock.
pub const SAVER_LONG_IDLE_MS: u64 = 2 * 60 * 60_000;
/// The overlay card moves to the opposite corner every this long (D6).
pub const SAVER_CORNER_SWAP_MS: u64 = 30 * 60_000;
/// Optional overlay rows rotate this often.
pub const SAVER_ROW_ROTATE_MS: u64 = 20_000;
/// The card drifts up to this far each way, in dp / CSS px.
pub const SAVER_DRIFT: i64 = 12;

/// The saver's appearance clock, one frame a minute or so.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverFrameInput {
    /// Local minute of the day, 0 to 1439.
    pub minute_of_day: u32,
    /// Wall-clock minutes since the epoch (the drift's step).
    #[typeshare(serialized_as = "I64")]
    pub epoch_minute: i64,
    /// Since the last touch (the display idle clock), ms.
    #[typeshare(serialized_as = "U64")]
    pub idle_ms: u64,
    /// Since the saver showed, ms.
    #[typeshare(serialized_as = "U64")]
    pub visible_ms: u64,
    pub night_on: bool,
    /// Night hours, minutes of the day; equal means none.
    pub night_start: u32,
    pub night_end: u32,
}

/// How the saver draws this frame.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverFrame {
    /// Night hours or long idle: any background falls back to the dim clock.
    pub dim_clock: bool,
    /// The card sits in the opposite corner this half hour.
    pub swap_corner: bool,
    /// The card's drift, dp / CSS px, each in `-12..=12`.
    pub drift_x: i32,
    pub drift_y: i32,
    /// Which window of the optional rows shows (`visible_ms / 20 s`).
    #[typeshare(serialized_as = "U64")]
    pub rotation: u64,
}

/// Night hours and the long-idle fallback. Idle time comes from the display
/// idle clock; frames and clock updates never advance or reset it.
#[must_use]
pub fn saver_dims(minute: u32, idle_ms: u64, night_on: bool, start: u32, end: u32) -> bool {
    if idle_ms >= SAVER_LONG_IDLE_MS {
        return true;
    }
    if !night_on || start == end {
        return false;
    }
    if start < end {
        (start..end).contains(&minute)
    } else {
        minute >= start || minute < end
    }
}

/// Drift, corner swap and night for one frame.
#[must_use]
pub fn saver_frame(input: &SaverFrameInput) -> SaverFrame {
    let span = 2 * SAVER_DRIFT + 1;
    let drift = |k: i64| {
        let step = input.epoch_minute.wrapping_mul(k).rem_euclid(span) - SAVER_DRIFT;
        i32::try_from(step).unwrap_or(0)
    };
    SaverFrame {
        dim_clock: saver_dims(
            input.minute_of_day,
            input.idle_ms,
            input.night_on,
            input.night_start,
            input.night_end,
        ),
        swap_corner: (input.visible_ms / SAVER_CORNER_SWAP_MS) % 2 == 1,
        drift_x: drift(37),
        drift_y: drift(53),
        rotation: input.visible_ms / SAVER_ROW_ROTATE_MS,
    }
}

/// JSON bridge for [`saver_frame`].
///
/// # Errors
/// Invalid input JSON.
pub fn saver_frame_json(input_json: &str) -> Result<String, String> {
    let input: SaverFrameInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&saver_frame(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use MachineState::{Espresso, GoingToSleep, Idle, Sleep, Steam};

    const T: u64 = 1_000_000;

    #[test]
    fn the_photo_limits_match_android_ss2() {
        assert_eq!(SAVER_PHOTO_CAP, 500);
        assert_eq!(SAVER_CACHE_BYTES, 150 * 1024 * 1024);
    }

    #[test]
    fn an_external_sleep_raises_the_saver() {
        let mut p = SaverPresence::new();
        assert_eq!(
            p.machine_state(Some(Idle), GoingToSleep, T, false, false, false),
            SaverChange::Raise
        );
        let mut p = SaverPresence::new();
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T, false, false, false),
            SaverChange::Raise
        );
    }

    #[test]
    fn the_idle_timers_sleep_raises_it_too() {
        let mut p = SaverPresence::new();
        p.idle_sleep_sent(T);
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T + 2_000, false, false, false),
            SaverChange::Raise
        );
        assert!(p.sleep_is_idle_timers());
    }

    #[test]
    fn a_sleep_the_app_asked_for_does_not() {
        let mut p = SaverPresence::new();
        p.app_sleep_requested(T);
        assert_eq!(
            p.machine_state(Some(Idle), GoingToSleep, T + 1, false, false, false),
            SaverChange::Keep
        );
        // Spent: the next external sleep raises.
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T + 2, false, false, false),
            SaverChange::Raise
        );
    }

    #[test]
    fn no_sleep_raises_it_over_a_recipe_run() {
        let mut p = SaverPresence::new();
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T, false, true, false),
            SaverChange::Keep
        );
        // Still the idle timer's sleep, for a tap on a later saver.
        p.machine_state(Some(Sleep), Idle, T + 1, false, true, false);
        p.idle_sleep_sent(T + 2);
        assert_eq!(
            p.machine_state(Some(Idle), GoingToSleep, T + 3, false, true, false),
            SaverChange::Keep
        );
        assert!(p.sleep_is_idle_timers());
        // An app's own sleep during the run is spent on it, not on the next.
        p.machine_state(Some(Sleep), Idle, T + 4, false, true, false);
        p.app_sleep_requested(T + 5);
        p.machine_state(Some(Idle), Sleep, T + 6, false, true, false);
        p.machine_state(Some(Sleep), Idle, T + 7, false, false, false);
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T + 8, false, false, false),
            SaverChange::Raise
        );
    }

    #[test]
    fn a_stale_app_mark_does_not_swallow_a_later_sleep() {
        let mut p = SaverPresence::new();
        p.app_sleep_requested(T);
        let late = T + SAVER_ATTRIBUTION_WINDOW_MS;
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, late, false, false, false),
            SaverChange::Raise
        );
        let mut p = SaverPresence::new();
        p.app_sleep_requested(T);
        let just_in = T + SAVER_ATTRIBUTION_WINDOW_MS - 1;
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, just_in, false, false, false),
            SaverChange::Keep
        );
    }

    #[test]
    fn an_unrelated_report_does_not_spend_the_app_mark() {
        let mut p = SaverPresence::new();
        p.app_sleep_requested(T);
        assert_eq!(
            p.machine_state(Some(Idle), Idle, T + 1, false, false, false),
            SaverChange::Keep
        );
        assert_eq!(
            p.machine_state(Some(Idle), GoingToSleep, T + 2, false, false, false),
            SaverChange::Keep
        );
    }

    #[test]
    fn the_first_report_after_connect_does_not_even_asleep() {
        let mut p = SaverPresence::new();
        assert_eq!(
            p.machine_state(None, Sleep, T, false, false, false),
            SaverChange::Keep
        );
    }

    #[test]
    fn restating_a_sleep_or_waking_does_not_raise() {
        let mut p = SaverPresence::new();
        assert_eq!(
            p.machine_state(Some(GoingToSleep), Sleep, T, false, false, false),
            SaverChange::Keep
        );
        assert_eq!(
            p.machine_state(Some(Sleep), Sleep, T, false, false, false),
            SaverChange::Keep
        );
        assert_eq!(
            p.machine_state(Some(Idle), Espresso, T, false, false, false),
            SaverChange::Keep
        );
    }

    #[test]
    fn a_flash_sleep_does_not_raise_or_spend_the_mark() {
        let mut p = SaverPresence::new();
        p.app_sleep_requested(T);
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T + 1, true, false, false),
            SaverChange::Keep
        );
        assert_eq!(
            p.machine_state(Some(Sleep), Idle, T + 2, false, false, false),
            SaverChange::Keep
        );
        assert_eq!(
            p.machine_state(Some(Idle), Sleep, T + 3, false, false, false),
            SaverChange::Keep
        );
    }

    #[test]
    fn waking_by_hand_dismisses_a_showing_saver() {
        let mut p = SaverPresence::new();
        assert_eq!(
            p.machine_state(Some(Sleep), Idle, T, false, false, true),
            SaverChange::Dismiss
        );
        assert_eq!(
            p.machine_state(Some(GoingToSleep), Idle, T, false, false, true),
            SaverChange::Dismiss
        );
        // Nothing to dismiss.
        assert_eq!(
            p.machine_state(Some(Sleep), Idle, T, false, false, false),
            SaverChange::Keep
        );
    }

    #[test]
    fn a_shot_steam_hot_water_or_a_flush_dismisses_a_showing_saver() {
        use MachineState::{Espresso, HotWater, HotWaterRinse, Steam};
        for flow in [Espresso, Steam, HotWater, HotWaterRinse] {
            let mut p = SaverPresence::new();
            let mut at = |prev, showing| p.machine_state(prev, flow, T, false, false, showing);
            assert_eq!(at(Some(Idle), true), SaverChange::Dismiss, "{flow:?}");
            // One already running as the link comes up.
            assert_eq!(at(None, true), SaverChange::Dismiss, "{flow:?}");
            assert_eq!(at(Some(Idle), false), SaverChange::Keep, "{flow:?}");
            // A later report of the same flow begins nothing.
            assert_eq!(at(Some(flow), true), SaverChange::Keep, "{flow:?}");
            // Its end isn't someone at the machine.
            assert_eq!(
                p.machine_state(Some(flow), Idle, T, false, false, true),
                SaverChange::Keep
            );
            // Straight from the schedule's wake, which alone would keep it up.
            p.schedule_woke(T);
            assert_eq!(
                p.machine_state(Some(Sleep), flow, T, false, false, true),
                SaverChange::Dismiss
            );
        }
    }

    #[test]
    fn the_schedules_wake_leaves_the_saver_up_once() {
        let mut p = SaverPresence::new();
        p.schedule_woke(T);
        assert_eq!(
            p.machine_state(Some(Sleep), Idle, T + 5, false, false, true),
            SaverChange::Keep
        );
        assert_eq!(
            p.machine_state(Some(Sleep), Idle, T + 6, false, false, true),
            SaverChange::Dismiss
        );
        let mut p = SaverPresence::new();
        p.schedule_woke(T);
        let late = T + SAVER_ATTRIBUTION_WINDOW_MS;
        assert_eq!(
            p.machine_state(Some(Sleep), Idle, late, false, false, true),
            SaverChange::Dismiss
        );
    }

    #[test]
    fn a_tap_wakes_only_the_idle_timers_sleep() {
        let mut p = SaverPresence::new();
        p.idle_sleep_sent(T);
        p.machine_state(Some(Idle), GoingToSleep, T + 1_000, false, false, false);
        // Still going to sleep: not yet.
        assert!(!p.tap_wakes(true, true, Some(GoingToSleep)));
        p.machine_state(Some(GoingToSleep), Sleep, T + 3_000, false, false, true);
        assert!(p.tap_wakes(true, true, Some(Sleep)));
        assert!(!p.tap_wakes(false, true, Some(Sleep)), "the setting off");
        assert!(!p.tap_wakes(true, false, Some(Sleep)), "no link");
        assert!(!p.tap_wakes(true, true, Some(Idle)), "already awake");
        assert!(!p.tap_wakes(true, true, None));
    }

    #[test]
    fn a_sleep_someone_chose_stays_asleep_on_a_tap() {
        // A GHC tap: no mark.
        let mut p = SaverPresence::new();
        p.machine_state(Some(Idle), Sleep, T, false, false, false);
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
        // The power button.
        let mut p = SaverPresence::new();
        p.app_sleep_requested(T);
        p.machine_state(Some(Idle), Sleep, T + 1, false, false, false);
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
        // Asleep at connect.
        let mut p = SaverPresence::new();
        p.machine_state(None, Sleep, T, false, false, false);
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
    }

    #[test]
    fn the_idle_mark_is_spent_on_its_sleep_and_times_out() {
        // Too long after the timer's Sleep: someone else's.
        let mut p = SaverPresence::new();
        p.idle_sleep_sent(T);
        p.machine_state(
            Some(Idle),
            Sleep,
            T + SAVER_ATTRIBUTION_WINDOW_MS,
            false,
            false,
            false,
        );
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
        // A clock that went backwards.
        let mut p = SaverPresence::new();
        p.idle_sleep_sent(T);
        p.machine_state(Some(Idle), Sleep, T - 1, false, false, false);
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
        // Spent: woken, then a GHC sleep moments later is not the timer's.
        let mut p = SaverPresence::new();
        p.idle_sleep_sent(T);
        p.machine_state(Some(Idle), Sleep, T + 1, false, false, false);
        assert!(p.tap_wakes(true, true, Some(Sleep)));
        p.machine_state(Some(Sleep), Idle, T + 2, false, false, false);
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
        p.machine_state(Some(Idle), Sleep, T + 3, false, false, false);
        assert!(!p.tap_wakes(true, true, Some(Sleep)));
    }

    #[test]
    fn busy_states_and_holds_keep_the_idle_saver_away() {
        assert!(!saver_busy(&SaverBusyInput::default()));
        assert!(!saver_busy(&SaverBusyInput {
            machine_state: Some(Idle),
            ..Default::default()
        }));
        assert!(!saver_busy(&SaverBusyInput {
            machine_state: Some(Sleep),
            ..Default::default()
        }));
        for state in [
            Espresso,
            Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
            MachineState::Descale,
            MachineState::Clean,
        ] {
            assert!(
                saver_busy(&SaverBusyInput {
                    machine_state: Some(state),
                    ..Default::default()
                }),
                "{state:?}"
            );
        }
        assert!(saver_busy(&SaverBusyInput {
            run_holds_saver: true,
            ..Default::default()
        }));
        assert!(saver_busy(&SaverBusyInput {
            shot_running: true,
            ..Default::default()
        }));
        assert!(saver_busy(&SaverBusyInput {
            flash_holds: true,
            ..Default::default()
        }));
        assert!(saver_busy(&SaverBusyInput {
            profile_uploading: true,
            ..Default::default()
        }));
        let json = saver_busy_json(r#"{"runHoldsSaver":true}"#).unwrap();
        assert_eq!(json, "true");
    }

    fn frame(minute_of_day: u32, idle_ms: u64, visible_ms: u64) -> SaverFrame {
        saver_frame(&SaverFrameInput {
            minute_of_day,
            epoch_minute: 29_000_000,
            idle_ms,
            visible_ms,
            night_on: true,
            night_start: 22 * 60,
            night_end: 6 * 60,
        })
    }

    #[test]
    fn night_hours_and_long_idle_fall_back_to_the_dim_clock() {
        assert!(!frame(12 * 60, 0, 0).dim_clock);
        assert!(frame(23 * 60, 0, 0).dim_clock);
        assert!(frame(3 * 60, 0, 0).dim_clock);
        assert!(!frame(6 * 60, 0, 0).dim_clock);
        assert!(frame(12 * 60, SAVER_LONG_IDLE_MS, 0).dim_clock);
        assert!(!frame(12 * 60, SAVER_LONG_IDLE_MS - 1, 0).dim_clock);
        assert!(!saver_dims(23 * 60, 0, false, 22 * 60, 6 * 60), "night off");
        assert!(!saver_dims(23 * 60, 0, true, 300, 300), "empty night");
        assert!(
            saver_dims(13 * 60, 0, true, 12 * 60, 14 * 60),
            "a daytime window"
        );
        assert!(!saver_dims(14 * 60, 0, true, 12 * 60, 14 * 60));
    }

    #[test]
    fn the_card_swaps_corners_each_half_hour_and_drifts_within_bounds() {
        assert!(!frame(0, 0, 0).swap_corner);
        assert!(!frame(0, 0, SAVER_CORNER_SWAP_MS - 1).swap_corner);
        assert!(frame(0, 0, SAVER_CORNER_SWAP_MS).swap_corner);
        assert!(!frame(0, 0, 2 * SAVER_CORNER_SWAP_MS).swap_corner);
        assert_eq!(frame(0, 0, 41_000).rotation, 2);
        let mut seen = std::collections::BTreeSet::new();
        for m in -100..100_i64 {
            let f = saver_frame(&SaverFrameInput {
                epoch_minute: m,
                ..SaverFrameInput {
                    minute_of_day: 0,
                    epoch_minute: 0,
                    idle_ms: 0,
                    visible_ms: 0,
                    night_on: false,
                    night_start: 0,
                    night_end: 0,
                }
            });
            assert!((-12..=12).contains(&f.drift_x) && (-12..=12).contains(&f.drift_y));
            seen.insert(f.drift_x);
        }
        assert_eq!(seen.len(), 25, "the drift covers its range");
        // Android's offsets: floorMod(minute * 37, 25) - 12.
        let f = saver_frame(&SaverFrameInput {
            minute_of_day: 0,
            epoch_minute: 1,
            idle_ms: 0,
            visible_ms: 0,
            night_on: false,
            night_start: 0,
            night_end: 0,
        });
        assert_eq!((f.drift_x, f.drift_y), (0, -9));
    }
}
