//! Settings copy both shells show word for word (#782): a setting whose
//! words state a limit of the core's own rules lives here, so web and
//! Android can't drift apart from each other or from the rule.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// [`setting_copy`]'s input: which setting.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingCopyInput {
    /// The setting's key, as `CommonSettings` names it in JSON
    /// (`flowEstimateStop`), or the name of a steam text that is no setting's
    /// (`steamOneFlow`).
    pub setting: String,
}

/// A setting row's title and the line under it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingCopy {
    /// The row's title.
    pub title: String,
    /// The line under it.
    pub sub: String,
}

/// "Stop on estimated weight without a scale" (#588). With no qualifying
/// ledger the no-scale stop assumes the most the puck and group can keep
/// (#753 step 1b), so it stops a little late. It can't know a dose typed
/// lower than the real one, which reads as less held back.
const FLOW_ESTIMATE_STOP: (&str, &str) = (
    "Stop on estimated weight without a scale",
    "With no scale connected, estimate the cup from the machine's flow, less what the \
     puck and group hold back, and stop at the weight target. It shows as “est.” Until \
     enough shots are weighed with a scale, it stops a little late to be safe. A dose \
     entered lower than the real one can still stop early. The volume limit then follows \
     Volume stop with scale.",
);

/// "Wake machine with screensaver" (#1077, #1088): a tap wakes only the
/// idle timer's sleep ([`crate::SaverPresence::tap_wakes`]).
const WAKE_MACHINE_WITH_SAVER: (&str, &str) = (
    "Wake machine with screensaver",
    "Tapping the screensaver also wakes the DE1 when Crema's idle timer put it to \
     sleep, and it starts heating. A sleep chosen at the machine, with the power \
     button or by the schedule stays. Off: a tap only dismisses the screensaver.",
);

/// Brew's note for milk weighed on a DE1 with no calibration (#848). A
/// Calibrate button sits beside it.
const STEAM_NOT_CALIBRATED: (&str, &str) = ("Steam time not set", "This DE1 isn't calibrated.");

/// The calibration sheet's milk row with no jug on the scale (#848).
const STEAM_CALIBRATION_MILK: (&str, &str) = (
    "Milk",
    "Put the jug of milk on the scale, or type the milk's weight.",
);

/// Settings' "Add a flow" with one flow calibrated (#848): there is nothing to
/// interpolate with, and the core never extrapolates. The shell puts the flow
/// in for `{flow}`, to one decimal.
const STEAM_ONE_FLOW: (&str, &str) = (
    "Add a flow",
    "Calibrated at {flow} ml/s only. At other flows, Crema keeps the time you set.",
);

/// The row on a scale Crema can turn off, for either role (X109). The scale
/// stays off when the DE1 wakes: nothing can turn it on over Bluetooth.
const SCALE_OFF_ON_SLEEP: (&str, &str) = (
    "Turn the scale off when the DE1 sleeps",
    "Turn it on again at the scale, and Crema reconnects to it.",
);

/// The copy for `setting`, or `None` for a setting whose words the shells
/// still own.
#[must_use]
pub fn setting_copy(setting: &str) -> Option<SettingCopy> {
    let (title, sub) = match setting {
        "flowEstimateStop" => FLOW_ESTIMATE_STOP,
        "wakeMachineWithSaver" => WAKE_MACHINE_WITH_SAVER,
        "steamNotCalibrated" => STEAM_NOT_CALIBRATED,
        "steamCalibrationMilk" => STEAM_CALIBRATION_MILK,
        "steamOneFlow" => STEAM_ONE_FLOW,
        "scaleOffOnSleep" => SCALE_OFF_ON_SLEEP,
        _ => return None,
    };
    Some(SettingCopy {
        title: title.to_owned(),
        sub: sub.to_owned(),
    })
}

/// JSON-bridged [`setting_copy`]: a [`SettingCopyInput`] JSON in, a
/// [`SettingCopy`] JSON out.
///
/// # Errors
/// The parse error on a malformed `input_json`, or "no copy for …" for a
/// setting with none.
pub fn setting_copy_json(input_json: &str) -> Result<String, String> {
    let input: SettingCopyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let copy =
        setting_copy(&input.setting).ok_or_else(|| format!("no copy for {}", input.setting))?;
    serde_json::to_string(&copy).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_no_scale_stop_states_its_limits() {
        let copy = setting_copy("flowEstimateStop").expect("copy");
        assert_eq!(copy.title, "Stop on estimated weight without a scale");
        assert!(copy.sub.contains("a little late to be safe"));
        assert!(
            copy.sub
                .contains("lower than the real one can still stop early")
        );
    }

    #[test]
    fn the_saver_wake_says_only_the_idle_timers_sleep_wakes() {
        let copy = setting_copy("wakeMachineWithSaver").expect("copy");
        assert_eq!(copy.title, "Wake machine with screensaver");
        assert!(copy.sub.contains("when Crema's idle timer put it to sleep"));
        assert!(
            copy.sub
                .contains("with the power button or by the schedule stays")
        );
        assert!(
            copy.sub
                .ends_with("Off: a tap only dismisses the screensaver.")
        );
    }

    #[test]
    fn the_steam_texts_say_what_crema_does_without_a_calibration() {
        let text = |key| setting_copy(key).map(|c| (c.title, c.sub)).expect(key);
        let is = |key, title: &str, sub: &str| {
            assert_eq!(text(key), (title.to_owned(), sub.to_owned()));
        };
        is(
            "steamNotCalibrated",
            "Steam time not set",
            "This DE1 isn't calibrated.",
        );
        is(
            "steamCalibrationMilk",
            "Milk",
            "Put the jug of milk on the scale, or type the milk's weight.",
        );
        // The shells replace `{flow}`.
        is(
            "steamOneFlow",
            "Add a flow",
            "Calibrated at {flow} ml/s only. At other flows, Crema keeps the time you set.",
        );
    }

    #[test]
    fn a_setting_with_no_copy_is_an_error() {
        assert_eq!(setting_copy("autoTare"), None);
        assert!(setting_copy_json(r#"{"setting":"autoTare"}"#).is_err());
        assert!(setting_copy_json(r#"{"name":"flowEstimateStop"}"#).is_err());
    }
}
