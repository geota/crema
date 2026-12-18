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
    /// (`flowEstimateStop`).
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
     puck and group hold back, and stop at the weight target, shown as ≈ g est. Until \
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

/// The copy for `setting`, or `None` for a setting whose words the shells
/// still own.
#[must_use]
pub fn setting_copy(setting: &str) -> Option<SettingCopy> {
    let (title, sub) = match setting {
        "flowEstimateStop" => FLOW_ESTIMATE_STOP,
        "wakeMachineWithSaver" => WAKE_MACHINE_WITH_SAVER,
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
    fn a_setting_with_no_copy_is_an_error() {
        assert_eq!(setting_copy("autoTare"), None);
        assert!(setting_copy_json(r#"{"setting":"autoTare"}"#).is_err());
        assert!(setting_copy_json(r#"{"name":"flowEstimateStop"}"#).is_err());
    }
}
