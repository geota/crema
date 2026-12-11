//! Whether the app holds the screen awake (#615: one meaning for "Keep screen
//! on").
//!
//! Both shells call [`holds_screen`] on every input change and map the answer
//! to their platform hold (web's Screen Wake Lock, Android's
//! `FLAG_KEEP_SCREEN_ON`). The rule:
//!
//! - the "Keep screen on" setting (`keep_screen_on_brew`) holds it while a
//!   shot runs, or while the DE1 runs water: a shot, steam, hot water or a
//!   flush ([`MachineState::is_flow_state`]);
//! - a live recipe run holds it whatever the setting, as the run says
//!   (`run_holds_screen`: today the guided brew's answer, later recipes-unified's
//!   `run_holds().screen`, which owns the long-step threshold, #636);
//! - a firmware flash holds it (the user must see the power-cycle step);
//! - the idle-display policy (#961, X41 as amended 2026-12-09, "Keep screen
//!   awake") holds it as [`idle_display`] decides. Crema only holds the
//!   screen on; the device turns it off once nothing holds it.
//!
//! Every flag is required, so a shell can't get an answer by leaving one
//! out; `machineState` is `null` (or absent) before the DE1 first reports.

use de1_protocol::state::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// [`holds_screen`]'s input: what the shell sees now.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenHoldInput {
    /// The "Keep screen on" setting (`CommonSettings::keep_screen_on_brew`).
    pub setting_on: bool,
    /// A shot is in progress (the snapshot's `shotInProgress`).
    pub shot_running: bool,
    /// The DE1's machine state, or `None` before the first report.
    pub machine_state: Option<MachineState>,
    /// A live recipe run wants the screen (the guided brew's answer today).
    pub run_holds_screen: bool,
    /// A firmware flash is running.
    pub firmware_flashing: bool,
    /// The idle display policy holds the screen, independently of the saver.
    pub idle_holds_screen: bool,
}

/// Whether to hold the screen awake now: see the module docs.
#[must_use]
pub fn holds_screen(input: &ScreenHoldInput) -> bool {
    let machine_runs =
        input.shot_running || input.machine_state.is_some_and(MachineState::is_flow_state);
    (input.setting_on && machine_runs)
        || input.run_holds_screen
        || input.firmware_flashing
        || input.idle_holds_screen
}

/// JSON-bridged [`holds_screen`]: a [`ScreenHoldInput`] JSON in, a JSON
/// boolean out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// missing a field.
pub fn holds_screen_json(input_json: &str) -> Result<String, String> {
    let input: ScreenHoldInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&holds_screen(&input)).map_err(|e| e.to_string())
}

/// "Keep screen awake" (X41, amended 2026-12-09): how long the visible app
/// holds the screen on after the last activity. Crema never turns the screen
/// off; once the hold ends, the device's own timeout does.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeepAwakeMode {
    /// Hold until the screensaver shows, then release. With no saver set
    /// (Never), nothing to wait for: no hold.
    UntilSaver,
    /// Hold for [`KeepScreenAwake::minutes`] after the last activity. With a
    /// saver set, the hold lasts at least until the saver shows.
    Minutes,
    /// Hold while the app is visible.
    Always,
    /// No hold: the device setting decides.
    Device,
}

/// The stored "Keep screen awake" choice. `minutes` is kept whatever the
/// mode, so a custom duration survives switching away and back.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeepScreenAwake {
    pub mode: KeepAwakeMode,
    /// Minutes for [`KeepAwakeMode::Minutes`]; zero reads as one.
    pub minutes: u32,
}

/// Display-only idle choices. Both the saver and the hold count from the same
/// activity. The shell supplies elapsed monotonic time, not a wall-clock
/// timestamp.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IdleDisplayInput {
    #[typeshare(serialized_as = "U64")]
    pub idle_ms: u64,
    /// Zero means the saver never starts on the idle clock.
    pub screensaver_after_min: u32,
    pub keep_awake: KeepScreenAwake,
    /// The saver is on screen now, whatever showed it (its idle deadline or
    /// the machine going to sleep).
    pub saver_showing: bool,
}

/// Idle display decision. Required brew, recipe and flash holds are separate.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdleDisplayDecision {
    /// True from the saver deadline on. The shell still applies its existing
    /// saver activity/busy guards.
    pub saver_due: bool,
    /// Passed to `holds_screen`; the visible app holds only while this is true
    /// or a required hold applies. The OS alone blanks the display.
    pub idle_holds_screen: bool,
    /// Delay to the end of a timed hold, while it is ahead. The end of
    /// [`KeepAwakeMode::UntilSaver`] is the saver showing, which the shell
    /// reports through `saver_showing`, not a delay.
    #[typeshare(serialized_as = "Option<U64>")]
    pub hold_ends_in_ms: Option<u64>,
}

/// "Keep screen awake" shortcuts, minutes (X41). Any other time is allowed.
pub const KEEP_AWAKE_PRESETS_MIN: [u32; 3] = [5, 10, 30];

/// The minutes a timed hold runs: at least one, and never ending before the
/// saver starts (`saver_min`, zero for none).
#[must_use]
pub fn keep_awake_effective_minutes(minutes: u32, saver_min: u32) -> u32 {
    minutes.max(saver_min).max(1)
}

/// The timed "Keep screen awake" choices to offer, ascending: the presets
/// that don't end before the saver starts, plus the chosen time (as it runs)
/// when it is none of them. `chosen` is `None` unless a time is chosen.
#[must_use]
pub fn keep_awake_minute_choices(saver_min: u32, chosen: Option<u32>) -> Vec<u32> {
    let mut out: Vec<u32> = KEEP_AWAKE_PRESETS_MIN
        .into_iter()
        .filter(|&m| m >= saver_min)
        .collect();
    if let Some(m) = chosen.map(|m| keep_awake_effective_minutes(m, saver_min))
        && !out.contains(&m)
    {
        out.push(m);
        out.sort_unstable();
    }
    out
}

/// Order is app, then saver, then dark: with a saver set, no hold ends before
/// the saver shows. Saver frames, clock updates, night hours and dimming are
/// not activity, so they never restart `idle_ms`.
#[must_use]
pub fn idle_display(input: &IdleDisplayInput) -> IdleDisplayDecision {
    let elapsed = input.idle_ms;
    let saver_at =
        (input.screensaver_after_min > 0).then(|| u64::from(input.screensaver_after_min) * 60_000);
    // With a saver set, any hold lasts until it shows (also past its deadline
    // while a busy guard keeps it away).
    let until_saver = saver_at.is_some() && !input.saver_showing;
    let (idle_holds_screen, hold_ends_in_ms) = match input.keep_awake.mode {
        KeepAwakeMode::Device => (false, None),
        KeepAwakeMode::Always => (true, None),
        KeepAwakeMode::UntilSaver => (until_saver, None),
        KeepAwakeMode::Minutes => {
            // A timed hold never ends before the saver starts.
            let ends_at = u64::from(keep_awake_effective_minutes(
                input.keep_awake.minutes,
                input.screensaver_after_min,
            )) * 60_000;
            let ahead = (ends_at > elapsed).then(|| ends_at - elapsed);
            (ahead.is_some() || until_saver, ahead)
        }
    };
    IdleDisplayDecision {
        saver_due: saver_at.is_some_and(|at| elapsed >= at),
        idle_holds_screen,
        hold_ends_in_ms,
    }
}

/// JSON bridge for the display-only idle policy.
///
/// # Errors
/// On malformed input.
pub fn idle_display_json(input_json: &str) -> Result<String, String> {
    let input: IdleDisplayInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&idle_display(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: ScreenHoldInput = ScreenHoldInput {
        setting_on: true,
        shot_running: false,
        machine_state: Some(MachineState::Idle),
        run_holds_screen: false,
        firmware_flashing: false,
        idle_holds_screen: false,
    };

    #[test]
    fn the_setting_holds_only_while_the_machine_runs_water() {
        assert!(!holds_screen(&IDLE));
        assert!(holds_screen(&ScreenHoldInput {
            shot_running: true,
            ..IDLE
        }));
        for state in [
            MachineState::Espresso,
            MachineState::Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
        ] {
            let on = ScreenHoldInput {
                machine_state: Some(state),
                ..IDLE
            };
            assert!(holds_screen(&on), "{state:?}");
            assert!(
                !holds_screen(&ScreenHoldInput {
                    setting_on: false,
                    ..on
                }),
                "{state:?} off"
            );
        }
        for state in [
            MachineState::Sleep,
            MachineState::Busy,
            MachineState::Descale,
            MachineState::Clean,
            MachineState::Refill,
        ] {
            assert!(
                !holds_screen(&ScreenHoldInput {
                    machine_state: Some(state),
                    ..IDLE
                }),
                "{state:?}"
            );
        }
        assert!(!holds_screen(&ScreenHoldInput {
            machine_state: None,
            ..IDLE
        }));
    }

    #[test]
    fn a_run_a_flash_and_the_idle_policy_hold_whatever_the_setting() {
        let off = ScreenHoldInput {
            setting_on: false,
            ..IDLE
        };
        assert!(!holds_screen(&off));
        assert!(holds_screen(&ScreenHoldInput {
            run_holds_screen: true,
            ..off
        }));
        assert!(holds_screen(&ScreenHoldInput {
            firmware_flashing: true,
            ..off
        }));
        assert!(holds_screen(&ScreenHoldInput {
            idle_holds_screen: true,
            ..off
        }));
    }

    #[test]
    fn every_field_is_required() {
        assert!(holds_screen_json("{}").is_err());
        assert!(
            holds_screen_json(
                r#"{"settingOn":true,"shotRunning":true,"machineState":null,"runHoldsScreen":false,"firmwareFlashing":false}"#
            )
            .is_err()
        );
        assert_eq!(
            holds_screen_json(
                r#"{"settingOn":true,"shotRunning":false,"machineState":"Steam","runHoldsScreen":false,"firmwareFlashing":false,"idleHoldsScreen":false}"#
            )
            .unwrap(),
            "true"
        );
    }

    const MIN: u64 = 60_000;

    fn idle(
        idle_ms: u64,
        saver: u32,
        mode: KeepAwakeMode,
        minutes: u32,
        showing: bool,
    ) -> IdleDisplayDecision {
        idle_display(&IdleDisplayInput {
            idle_ms,
            screensaver_after_min: saver,
            keep_awake: KeepScreenAwake { mode, minutes },
            saver_showing: showing,
        })
    }

    #[test]
    fn until_the_saver_holds_until_it_shows_then_releases() {
        let before = idle(30 * MIN - 1, 30, KeepAwakeMode::UntilSaver, 5, false);
        assert!(before.idle_holds_screen && !before.saver_due);
        assert_eq!(before.hold_ends_in_ms, None);
        // Due but kept away by a busy guard: still held.
        let due = idle(30 * MIN, 30, KeepAwakeMode::UntilSaver, 5, false);
        assert!(due.idle_holds_screen && due.saver_due);
        // Showing, on its deadline or early from machine sleep: released.
        assert!(!idle(30 * MIN, 30, KeepAwakeMode::UntilSaver, 5, true).idle_holds_screen);
        assert!(!idle(MIN, 30, KeepAwakeMode::UntilSaver, 5, true).idle_holds_screen);
        // No saver: nothing to wait for.
        assert!(!idle(0, 0, KeepAwakeMode::UntilSaver, 5, false).idle_holds_screen);
    }

    #[test]
    fn a_timed_hold_never_ends_before_the_saver_starts() {
        // 5 min with a 30 min saver holds to the saver, then releases once
        // it shows.
        let early = idle(10 * MIN, 30, KeepAwakeMode::Minutes, 5, false);
        assert!(early.idle_holds_screen);
        assert_eq!(early.hold_ends_in_ms, Some(20 * MIN));
        assert!(!idle(30 * MIN, 30, KeepAwakeMode::Minutes, 5, true).idle_holds_screen);
        // 45 min with a 30 min saver keeps holding under the saver.
        let late = idle(31 * MIN, 30, KeepAwakeMode::Minutes, 45, true);
        assert!(late.idle_holds_screen && late.saver_due);
        assert_eq!(late.hold_ends_in_ms, Some(14 * MIN));
        assert!(!idle(45 * MIN, 30, KeepAwakeMode::Minutes, 45, true).idle_holds_screen);
        // No saver: the minutes alone; zero minutes reads as one.
        assert_eq!(
            idle(0, 0, KeepAwakeMode::Minutes, 10, false).hold_ends_in_ms,
            Some(10 * MIN)
        );
        assert!(!idle(10 * MIN, 0, KeepAwakeMode::Minutes, 10, false).idle_holds_screen);
        assert_eq!(
            idle(0, 0, KeepAwakeMode::Minutes, 0, false).hold_ends_in_ms,
            Some(MIN)
        );
    }

    #[test]
    fn always_holds_and_device_never_does_and_the_saver_still_starts() {
        for showing in [false, true] {
            let always = idle(u64::MAX, 30, KeepAwakeMode::Always, 5, showing);
            assert!(always.idle_holds_screen && always.saver_due);
            assert_eq!(always.hold_ends_in_ms, None);
            let device = idle(30 * MIN, 30, KeepAwakeMode::Device, 5, showing);
            assert!(!device.idle_holds_screen && device.saver_due);
        }
        assert!(!idle(u64::MAX, 0, KeepAwakeMode::Always, 5, false).saver_due);
    }

    #[test]
    fn with_a_saver_no_hold_ends_before_it_shows() {
        for mode in [
            KeepAwakeMode::UntilSaver,
            KeepAwakeMode::Minutes,
            KeepAwakeMode::Always,
        ] {
            for minutes in [0, 1, 5, 29, 30, 31, u32::MAX] {
                for elapsed in [0, 29 * MIN, 30 * MIN, 31 * MIN, 600 * MIN] {
                    assert!(
                        idle(elapsed, 30, mode, minutes, false).idle_holds_screen,
                        "{mode:?} {minutes} {elapsed}"
                    );
                }
            }
        }
    }

    #[test]
    fn timed_choices_never_end_before_the_saver() {
        assert_eq!(keep_awake_minute_choices(0, None), vec![5, 10, 30]);
        assert_eq!(keep_awake_minute_choices(0, Some(10)), vec![5, 10, 30]);
        assert_eq!(keep_awake_minute_choices(0, Some(45)), vec![5, 10, 30, 45]);
        assert_eq!(keep_awake_minute_choices(7, Some(12)), vec![10, 12, 30]);
        assert_eq!(keep_awake_minute_choices(30, None), vec![30]);
        // A time chosen before the saver moved later reads as the saver's.
        assert_eq!(keep_awake_minute_choices(30, Some(5)), vec![30]);
        assert_eq!(keep_awake_minute_choices(45, Some(5)), vec![45]);
        assert_eq!(keep_awake_minute_choices(0, Some(0)), vec![1, 5, 10, 30]);
        assert_eq!(keep_awake_effective_minutes(5, 30), 30);
        assert_eq!(keep_awake_effective_minutes(45, 30), 45);
        assert_eq!(keep_awake_effective_minutes(0, 0), 1);
    }

    #[test]
    fn the_json_bridge_needs_every_field() {
        assert!(
            idle_display_json(r#"{"idleMs":0,"screensaverAfterMin":1,"screenOffAfterMin":null}"#)
                .is_err()
        );
        assert!(idle_display_json(r#"{"idleMs":0,"screensaverAfterMin":1,"keepAwake":{"mode":"later","minutes":1},"saverShowing":false}"#).is_err());
        assert_eq!(
            idle_display_json(r#"{"idleMs":0,"screensaverAfterMin":1,"keepAwake":{"mode":"untilSaver","minutes":5},"saverShowing":false}"#).unwrap(),
            r#"{"saverDue":false,"idleHoldsScreen":true,"holdEndsInMs":null}"#
        );
    }
}
