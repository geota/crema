//! Whether the app may start a flow on this DE1, and what to show when it
//! may not (#653).
//!
//! A DE1 whose group-head controller (GHC) is required ignores app starts by
//! design (UL compliance): espresso, steam, hot water and flush start only
//! from the buttons on the group head. The rule is de1app's `ghc_required`
//! (`de1plus/vars.tcl:3740-3755`), which gates `start_espresso`,
//! `start_steam`, `start_water` and `start_flush` (`de1plus/machine.tcl`):
//!
//! - a `GhcInfo` word (MMR `0x80381C`) of 0, 1, 2 or 4 is [`StartPolicy::AppStart`];
//! - any other value is [`StartPolicy::GroupHeadOnly`];
//! - not read yet is [`StartPolicy::Unknown`], which fails closed: the app
//!   draws the press prompt, as for `GroupHeadOnly`, until the read lands.
//!
//! The core holds the policy (`CremaCore::start_policy` in `de1-app`) and
//! refuses every app start unless it is `AppStart`; the shells draw
//! [`press_prompt`] in the slot where Start was. Stop and Idle are never
//! gated: the app may always stop a flow. Maintenance cycles keep their own
//! "GHC fitted" rule ([`crate::cold_maintenance`]).

use de1_protocol::state::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Whether the app may start a flow (espresso, steam, hot water, flush).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StartPolicy {
    /// The app may start flows.
    AppStart,
    /// The machine starts flows only from its group head: the app shows the
    /// press prompt and sends no start.
    GroupHeadOnly,
    /// `GhcInfo` hasn't been read yet. Fails closed, like `GroupHeadOnly`.
    #[default]
    Unknown,
}

impl StartPolicy {
    /// Whether an app start may be sent: only under [`StartPolicy::AppStart`].
    #[must_use]
    pub const fn app_may_start(self) -> bool {
        matches!(self, Self::AppStart)
    }
}

/// The start policy for a `GhcInfo` word, `None` before it is read: see the
/// module docs.
#[must_use]
pub const fn start_policy(ghc_info: Option<u32>) -> StartPolicy {
    match ghc_info {
        None => StartPolicy::Unknown,
        Some(0 | 1 | 2 | 4) => StartPolicy::AppStart,
        Some(_) => StartPolicy::GroupHeadOnly,
    }
}

/// [`start_policy`]'s input: the raw `GhcInfo` word, `null` before it is read.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartPolicyInput {
    /// The raw MMR `GhcInfo` word, or `None` before the read lands.
    pub ghc_info: Option<u32>,
}

/// JSON-bridged [`start_policy`]: a [`StartPolicyInput`] JSON in, a JSON
/// [`StartPolicy`] string out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`. An absent
/// `ghcInfo` is `null` (not read yet).
pub fn start_policy_json(input_json: &str) -> Result<String, String> {
    let input: StartPolicyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&start_policy(input.ghc_info)).map_err(|e| e.to_string())
}

/// What the app shows instead of Start on a machine that starts `state` only
/// from its group head: the button to press, and the sentence.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PressPrompt {
    /// The group-head button's name, as printed on the machine: "Espresso",
    /// "Steam", "Water" or "Flush". A shell may set it in bold.
    pub button: String,
    /// The whole sentence: "Press Espresso on the group head".
    pub message: String,
}

/// The group-head button that starts `state`, or `None` for a state the app
/// doesn't start (Idle, Sleep, maintenance).
#[must_use]
pub const fn group_head_button(state: MachineState) -> Option<&'static str> {
    match state {
        MachineState::Espresso => Some("Espresso"),
        MachineState::Steam => Some("Steam"),
        MachineState::HotWater => Some("Water"),
        MachineState::HotWaterRinse => Some("Flush"),
        _ => None,
    }
}

/// The press prompt for `state` — "Press Steam on the group head" — or `None`
/// for a state that isn't an app-started flow.
#[must_use]
pub fn press_prompt(state: MachineState) -> Option<PressPrompt> {
    group_head_button(state).map(|button| PressPrompt {
        button: button.to_owned(),
        message: format!("Press {button} on the group head"),
    })
}

/// [`press_prompt`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PressPromptInput {
    /// The flow the app would start.
    pub state: MachineState,
}

/// JSON-bridged [`press_prompt`]: a [`PressPromptInput`] JSON in, a JSON
/// [`PressPrompt`] (or `null`) out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn press_prompt_json(input_json: &str) -> Result<String, String> {
    let input: PressPromptInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&press_prompt(input.state)).map_err(|e| e.to_string())
}

/// What a shell shows when the app asked for steam, hot water or a flush and
/// the machine didn't report it in time (`FLOW_ENTRY_TIMEOUT` in `de1-app`),
/// next to a Try again.
pub const FLOW_NOT_ENTERED_MESSAGE: &str = "Didn’t start · press it on the machine";

#[cfg(test)]
mod tests {
    use super::*;

    /// The issue's table: de1app `ghc_required` over the edge values.
    #[test]
    fn start_policy_follows_de1app() {
        let cases = [
            (None, StartPolicy::Unknown),
            (Some(0), StartPolicy::AppStart),
            (Some(1), StartPolicy::AppStart),
            (Some(2), StartPolicy::AppStart),
            (Some(3), StartPolicy::GroupHeadOnly),
            (Some(4), StartPolicy::AppStart),
            (Some(5), StartPolicy::GroupHeadOnly),
            (Some(8), StartPolicy::GroupHeadOnly),
            (Some(0xFFFF_FFFF), StartPolicy::GroupHeadOnly),
        ];
        for (ghc, want) in cases {
            assert_eq!(start_policy(ghc), want, "{ghc:?}");
            assert_eq!(
                start_policy(ghc).app_may_start(),
                want == StartPolicy::AppStart
            );
        }
        // Every value below 64 outside {0, 1, 2, 4} is group-head only.
        for v in 0..64_u32 {
            let app = matches!(v, 0 | 1 | 2 | 4);
            assert_eq!(start_policy(Some(v)).app_may_start(), app, "{v}");
        }
    }

    #[test]
    fn unknown_fails_closed() {
        assert!(!StartPolicy::Unknown.app_may_start());
        assert!(!StartPolicy::GroupHeadOnly.app_may_start());
        assert_eq!(StartPolicy::default(), StartPolicy::Unknown);
    }

    #[test]
    fn press_prompts_name_the_group_head_button() {
        let prompt = |s| press_prompt(s).map(|p| (p.button, p.message));
        assert_eq!(
            prompt(MachineState::Espresso),
            Some((
                "Espresso".to_owned(),
                "Press Espresso on the group head".to_owned()
            ))
        );
        assert_eq!(
            prompt(MachineState::Steam),
            Some((
                "Steam".to_owned(),
                "Press Steam on the group head".to_owned()
            ))
        );
        assert_eq!(
            prompt(MachineState::HotWater),
            Some((
                "Water".to_owned(),
                "Press Water on the group head".to_owned()
            ))
        );
        assert_eq!(
            prompt(MachineState::HotWaterRinse),
            Some((
                "Flush".to_owned(),
                "Press Flush on the group head".to_owned()
            ))
        );
        for s in [
            MachineState::Idle,
            MachineState::Sleep,
            MachineState::Descale,
            MachineState::Clean,
            MachineState::SteamRinse,
        ] {
            assert_eq!(press_prompt(s), None, "{s:?}");
        }
    }

    #[test]
    fn json_bridges() {
        assert_eq!(
            start_policy_json(r#"{"ghcInfo":null}"#).unwrap(),
            r#""Unknown""#
        );
        assert_eq!(
            start_policy_json(r#"{"ghcInfo":3}"#).unwrap(),
            r#""GroupHeadOnly""#
        );
        assert_eq!(
            start_policy_json(r#"{"ghcInfo":4}"#).unwrap(),
            r#""AppStart""#
        );
        assert_eq!(start_policy_json("{}").unwrap(), r#""Unknown""#);
        assert!(start_policy_json(r#"{"ghc":0}"#).is_err());
        assert!(start_policy_json(r#"{"ghcInfo":-1}"#).is_err());
        assert_eq!(
            press_prompt_json(r#"{"state":"HotWater"}"#).unwrap(),
            r#"{"button":"Water","message":"Press Water on the group head"}"#
        );
        assert_eq!(press_prompt_json(r#"{"state":"Idle"}"#).unwrap(), "null");
        assert!(press_prompt_json("{}").is_err());
    }
}
