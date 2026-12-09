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
//! - the idle-display policy (#961, X41) holds it until its screen-off
//!   deadline, independently of the saver. System default adds no hold.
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

/// Display-only idle choices. Both deadlines count from the same activity.
/// The shell supplies elapsed monotonic time, not a wall-clock timestamp.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IdleDisplayInput {
    #[typeshare(serialized_as = "U64")]
    pub idle_ms: u64,
    /// Zero means the saver never starts on the idle clock.
    pub screensaver_after_min: u32,
    /// None follows the system timeout, zero means Never, positive means
    /// release the app's idle hold after this many minutes.
    pub screen_off_after_min: Option<u32>,
}

/// Idle display decision. Required brew, recipe and flash holds are separate.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdleDisplayDecision {
    /// True at the saver deadline, unless the finite screen-off deadline won.
    /// The shell still applies its existing saver activity/busy guards.
    pub saver_due: bool,
    /// Passed to `holds_screen`; the visible app holds only while this is true
    /// or a required hold applies. The OS alone blanks the display.
    pub idle_holds_screen: bool,
    /// Delay to the next idle hold transition, if the finite deadline is ahead.
    #[typeshare(serialized_as = "Option<U64>")]
    pub screen_off_in_ms: Option<u64>,
}

#[must_use]
pub fn idle_display(input: &IdleDisplayInput) -> IdleDisplayDecision {
    let elapsed = input.idle_ms;
    let finite_off_at = input
        .screen_off_after_min
        .filter(|&minutes| minutes > 0)
        .map(|minutes| u64::from(minutes) * 60_000);
    let screen_expired = finite_off_at.is_some_and(|deadline| elapsed >= deadline);
    IdleDisplayDecision {
        saver_due: input.screensaver_after_min > 0
            && elapsed >= u64::from(input.screensaver_after_min) * 60_000
            && !screen_expired,
        idle_holds_screen: input.screen_off_after_min.is_some() && !screen_expired,
        screen_off_in_ms: finite_off_at
            .filter(|&deadline| deadline > elapsed)
            .map(|deadline| deadline - elapsed),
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
}
