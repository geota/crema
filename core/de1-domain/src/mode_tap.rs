//! Brew's Steam, Hot water and Flush buttons (owner decision X60), and its
//! Coffee button ([`coffee_tap`], #1299).
//!
//! A button does what it showed when the person touched it: the run's Stop
//! if it showed one, its start otherwise. The shells capture what it showed
//! at touch-down and decide at release, so a run that ends under a finger
//! on its Stop can't turn the tap into a new start.
//!
//! A start does nothing for [`MODE_START_HOLD_MS`] after a run ends (a shot,
//! steam, hot water or a flush: [`MachineState::is_flow_state`] going
//! false). A Stop is never held back or delayed. The group head's own
//! buttons don't come through here and don't change.
//!
//! [`MachineState::is_flow_state`]: de1_protocol::state::MachineState::is_flow_state

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// How long after a run ends a Brew button's start does nothing, ms.
pub const MODE_START_HOLD_MS: u32 = 1_000;

/// [`mode_tap`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModeTapInput {
    /// The button showed its run's Stop when it was touched.
    pub showed_stop: bool,
    /// How long ago the machine last left a run, ms, on the shell's
    /// monotonic clock; `null` when no run has ended since the app started.
    pub since_run_end_ms: Option<f64>,
}

/// What a Brew button's tap does.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModeTap {
    /// Stop the run (an Idle request).
    Stop,
    /// Start the button's run.
    Start,
    /// Nothing: a run ended too recently for a start.
    Nothing,
}

/// What a Brew button's tap does: see the module docs. A time that isn't a
/// number counts as too recent, so a start fails closed; a Stop never does.
#[must_use]
pub fn mode_tap(input: &ModeTapInput) -> ModeTap {
    if input.showed_stop {
        return ModeTap::Stop;
    }
    let held = input
        .since_run_end_ms
        .is_some_and(|ms| ms.is_nan() || ms < f64::from(MODE_START_HOLD_MS));
    if held {
        ModeTap::Nothing
    } else {
        ModeTap::Start
    }
}

/// JSON-bridged [`mode_tap`]: a [`ModeTapInput`] JSON in, a [`ModeTap`] JSON
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// missing a field.
pub fn mode_tap_json(input_json: &str) -> Result<String, String> {
    let input: ModeTapInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&mode_tap(&input)).map_err(|e| e.to_string())
}

/// What Brew's Coffee button shows: Stop before Wake, Wake before Coffee.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoffeeButton {
    /// A shot runs or is starting.
    Stop,
    /// The DE1 is asleep.
    Wake,
    /// Neither: a tap starts a shot.
    Coffee,
}

/// [`coffee_tap`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CoffeeTapInput {
    /// What the button showed when it was touched.
    pub showed: CoffeeButton,
    /// The DE1 is asleep now.
    pub asleep: bool,
}

/// What a tap on Brew's Coffee button does.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoffeeTap {
    /// Stop the shot, or cancel its start.
    Stop,
    /// Wake the DE1, and start nothing.
    Wake,
    /// Start a shot.
    Start,
    /// Nothing: the DE1 is already awake.
    Nothing,
}

/// What a tap on Brew's Coffee button does (#1299). A sleeping DE1 is only
/// woken, never asked for a shot, so no start check (a missing scale, say)
/// gets in the way. A wake is an Idle request, which would stop a run, so a
/// Wake touched just as the machine woke does nothing.
#[must_use]
pub fn coffee_tap(input: &CoffeeTapInput) -> CoffeeTap {
    match (input.showed, input.asleep) {
        (CoffeeButton::Stop, _) => CoffeeTap::Stop,
        (CoffeeButton::Wake | CoffeeButton::Coffee, true) => CoffeeTap::Wake,
        (CoffeeButton::Wake, false) => CoffeeTap::Nothing,
        (CoffeeButton::Coffee, false) => CoffeeTap::Start,
    }
}

/// JSON-bridged [`coffee_tap`]: a [`CoffeeTapInput`] JSON in, a
/// [`CoffeeTap`] JSON out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn coffee_tap_json(input_json: &str) -> Result<String, String> {
    let input: CoffeeTapInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&coffee_tap(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coffee_tap_only_wakes_a_sleeping_machine() {
        let tap = |showed, asleep| coffee_tap(&CoffeeTapInput { showed, asleep });
        assert_eq!(tap(CoffeeButton::Wake, true), CoffeeTap::Wake);
        assert_eq!(tap(CoffeeButton::Coffee, true), CoffeeTap::Wake);
        // A wake is an Idle request: never to a machine that may be running.
        assert_eq!(tap(CoffeeButton::Wake, false), CoffeeTap::Nothing);
        assert_eq!(tap(CoffeeButton::Coffee, false), CoffeeTap::Start);
        assert_eq!(tap(CoffeeButton::Stop, false), CoffeeTap::Stop);
        assert_eq!(tap(CoffeeButton::Stop, true), CoffeeTap::Stop);
    }

    #[test]
    fn the_coffee_tap_bridge_speaks_the_shells_names() {
        assert_eq!(
            coffee_tap_json(r#"{"showed":"wake","asleep":true}"#).as_deref(),
            Ok(r#""wake""#)
        );
        assert!(coffee_tap_json(r#"{"showed":"wake"}"#).is_err());
    }

    fn tap(showed_stop: bool, since_run_end_ms: Option<f64>) -> ModeTap {
        mode_tap(&ModeTapInput {
            showed_stop,
            since_run_end_ms,
        })
    }

    #[test]
    fn a_stop_is_never_held_back() {
        for since in [
            None,
            Some(0.0),
            Some(999.9),
            Some(1_000.0),
            Some(f64::NAN),
            Some(-5.0),
        ] {
            assert_eq!(tap(true, since), ModeTap::Stop, "{since:?}");
        }
    }

    #[test]
    fn a_start_waits_a_second_after_a_run_ends() {
        assert_eq!(tap(false, None), ModeTap::Start);
        assert_eq!(tap(false, Some(0.0)), ModeTap::Nothing);
        assert_eq!(tap(false, Some(999.9)), ModeTap::Nothing);
        assert_eq!(tap(false, Some(1_000.0)), ModeTap::Start);
        assert_eq!(tap(false, Some(60_000.0)), ModeTap::Start);
    }

    #[test]
    fn a_time_that_is_not_a_number_holds_the_start() {
        assert_eq!(tap(false, Some(f64::NAN)), ModeTap::Nothing);
        assert_eq!(tap(false, Some(-1.0)), ModeTap::Nothing);
    }

    #[test]
    fn the_json_bridge_speaks_the_shells_names() {
        assert_eq!(
            mode_tap_json(r#"{"showedStop":false,"sinceRunEndMs":250.5}"#).as_deref(),
            Ok(r#""nothing""#)
        );
        assert_eq!(
            mode_tap_json(r#"{"showedStop":true,"sinceRunEndMs":null}"#).as_deref(),
            Ok(r#""stop""#)
        );
        assert_eq!(
            mode_tap_json(r#"{"showedStop":false,"sinceRunEndMs":null}"#).as_deref(),
            Ok(r#""start""#)
        );
        assert!(mode_tap_json(r#"{"sinceRunEndMs":null}"#).is_err());
    }
}
