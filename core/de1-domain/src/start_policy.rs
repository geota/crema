//! Whether the app may start a flow on this DE1, and what to show when it
//! may not (#653).
//!
//! A DE1 whose group-head controller (GHC) is required ignores app starts by
//! design (UL compliance): espresso, steam, hot water and flush start only
//! from the buttons on the group head. The rule is de1app's `ghc_required`
//! (`de1plus/vars.tcl:3740-3755`), which gates `start_espresso`,
//! `start_steam`, `start_water` and `start_flush` (`de1plus/machine.tcl`):
//!
//! - a `GhcInfo` (MMR `0x80381C`) of 0, 1, 2 or 4 is [`StartPolicy::AppStart`];
//! - any other value is [`StartPolicy::GroupHeadOnly`];
//! - only the word's low byte counts ([`ghc_byte`]): de1app's
//!   `ghc_is_installed` is Data0 alone, an unsigned char
//!   (`bluetooth.tcl:2898`, `de1_comms.tcl:372`), and Decenza reads `d[4]`
//!   (`de1device.cpp:1224`), so `0x100` is 0 and starts from the app;
//! - not read yet is [`StartPolicy::Unknown`], which behaves as `AppStart`,
//!   as in de1app (`ghc_is_installed` defaults to 0, so `ghc_required()` is 0
//!   until the word is read) and Decenza (`de1device.h`: `m_isHeadless =
//!   true`, "Defaulting false would brick every start button until the GHC
//!   MMR read returns — and forever if that read is ever slow or dropped";
//!   restored on every disconnect) (#811).
//!
//! The policy changes no screen and holds back no tap (#808): a user's flow
//! tap always sends its request, as de1app's `start_espresso`,
//! `start_steam`, `start_water` and `start_flush` do on every machine
//! (`de1plus/machine.tcl:800-816, 867-883, 1073-1097, 1140-1156`): the go-idle
//! bounce, then the flow state. The firmware enforces the group-head press
//! (UL compliance); on a machine that needs it the request lights the
//! matching button and the machine waits for the press. The policy decides
//! only:
//!
//! - what the core starts by itself (the post-steam purge, the pre-shot
//!   flush): only a known [`StartPolicy::AppStart`]
//!   ([`StartPolicy::core_may_start`]). Neither de1app nor Decenza starts a
//!   flow by itself on a group-head machine;
//! - how long a request waits for the flow to begin, holding machine writes,
//!   and how a slow start is worded: under a known `AppStart` 5 s and
//!   [`FLOW_NOT_ENTERED_MESSAGE`] with Try again; otherwise the walk to the
//!   group head, with the quiet [`start_hint`] ([`StartPolicy::may_wait_for_press`]).
//!
//! Maintenance cycles keep their own "GHC fitted" rule
//! ([`crate::cold_maintenance`]).

use de1_protocol::state::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Whether the app may start a flow (espresso, steam, hot water, flush).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StartPolicy {
    /// The app may start flows.
    AppStart,
    /// The machine starts flows only from its group head: an app request
    /// lights the matching button, and the machine waits for the press.
    GroupHeadOnly,
    /// `GhcInfo` hasn't been read yet. Behaves as `AppStart` (de1app,
    /// Decenza).
    #[default]
    Unknown,
}

impl StartPolicy {
    /// Whether the core may start a flow by itself (not a user's tap: the
    /// post-steam purge, the pre-shot flush): only a known `AppStart`. On a
    /// group-head machine it would light a button nobody asked for, and an
    /// unread word may be one (#811's machine never answers the read).
    #[must_use]
    pub const fn core_may_start(self) -> bool {
        matches!(self, Self::AppStart)
    }

    /// Whether a flow request may be waiting for a group-head press: anything
    /// but a known `AppStart`. The request then waits the walk to the machine
    /// and holds machine writes meanwhile, and a slow start gets the quiet
    /// [`start_hint`] instead of "didn't start".
    #[must_use]
    pub const fn may_wait_for_press(self) -> bool {
        !matches!(self, Self::AppStart)
    }
}

/// The part of the raw `GhcInfo` word the reference apps read: its low byte
/// (de1app `ghc_is_installed` is Data0, an unsigned char; Decenza `d[4]`).
#[must_use]
pub const fn ghc_byte(ghc_info: u32) -> u8 {
    (ghc_info & 0xFF) as u8
}

/// The start policy for a raw `GhcInfo` word, `None` before it is read: see
/// the module docs. Only its low byte counts ([`ghc_byte`]).
#[must_use]
pub const fn start_policy(ghc_info: Option<u32>) -> StartPolicy {
    match ghc_info {
        None => StartPolicy::Unknown,
        Some(word) => match ghc_byte(word) {
            0 | 1 | 2 | 4 => StartPolicy::AppStart,
            _ => StartPolicy::GroupHeadOnly,
        },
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

/// The group-head button that starts `state`, as printed on the machine, or
/// `None` for a state the app doesn't start (Idle, Sleep, maintenance).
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

/// The quiet hint a shell shows when a flow the user asked for hasn't begun
/// after 5 s on a machine that may be waiting for its group-head press
/// ([`StartPolicy::may_wait_for_press`]): no Try again, nothing failed. `None`
/// under a known `AppStart` (which gets [`FLOW_NOT_ENTERED_MESSAGE`]) or for
/// a state the app doesn't start.
#[must_use]
pub fn start_hint(state: MachineState, policy: StartPolicy) -> Option<String> {
    let button = group_head_button(state)?;
    match policy {
        StartPolicy::AppStart => None,
        StartPolicy::GroupHeadOnly => Some(format!("Confirm {button} on the group head")),
        StartPolicy::Unknown => Some(format!(
            "Not started yet · if your DE1 has a group head controller, confirm {button} there"
        )),
    }
}

/// [`start_hint`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartHintInput {
    /// The flow the user asked for.
    pub state: MachineState,
    /// The start policy (`StartPolicyChanged`).
    pub policy: StartPolicy,
}

/// JSON-bridged [`start_hint`]: a [`StartHintInput`] JSON in, a JSON string
/// (or `null`) out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn start_hint_json(input_json: &str) -> Result<String, String> {
    let input: StartHintInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&start_hint(input.state, input.policy)).map_err(|e| e.to_string())
}

/// What a shell shows when the app asked for steam, hot water or a flush on a
/// machine that takes the app's start (a known `AppStart`) and the machine
/// didn't report it in time (`FLOW_ENTRY_TIMEOUT` in `de1-app`), next to a
/// Try again.
pub const FLOW_NOT_ENTERED_MESSAGE: &str = "Didn’t start · press it on the machine";

/// How a shell recovers from "Require scale to start" refusing a start
/// (#637, CP5).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScaleRecovery {
    /// A remembered scale this shell can reconnect on its own: it kicks
    /// that reconnect, and the user tries again in a moment.
    ReconnectRemembered,
    /// Nothing to reconnect: the shell offers Connect (the device chooser
    /// or scan).
    OfferConnect,
}

/// [`scale_required_notice`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaleRequiredInput {
    /// A scale is remembered and this shell can reconnect it without a
    /// chooser (web only where `getDevices()` exists).
    pub reconnectable: bool,
}

/// What both shells show and do when "Require scale to start" refuses a
/// start (`StartRefusal::ScaleRequired`): one recovery and its sentence.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaleRequiredNotice {
    pub recovery: ScaleRecovery,
    pub message: String,
}

/// The recovery for a refused start: reconnect a remembered scale when the
/// shell can, else offer Connect.
#[must_use]
pub fn scale_required_notice(input: ScaleRequiredInput) -> ScaleRequiredNotice {
    if input.reconnectable {
        ScaleRequiredNotice {
            recovery: ScaleRecovery::ReconnectRemembered,
            message:
                "Shot not started \u{2014} reconnecting the scale\u{2026} try again in a moment"
                    .to_owned(),
        }
    } else {
        ScaleRequiredNotice {
            recovery: ScaleRecovery::OfferConnect,
            message: "Shot not started \u{2014} connect a scale, or turn off \u{201c}Require scale to start\u{201d}"
                .to_owned(),
        }
    }
}

/// [`scale_required_notice`] over JSON: a [`ScaleRequiredInput`] in, a
/// [`ScaleRequiredNotice`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn scale_required_notice_json(input_json: &str) -> Result<String, String> {
    let input: ScaleRequiredInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&scale_required_notice(input)).map_err(|e| e.to_string())
}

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
            // Only the low byte counts, as de1app's Data0 and Decenza's d[4].
            (Some(0x100), StartPolicy::AppStart),
            (Some(0x0100_0000), StartPolicy::AppStart),
            (Some(0x8000_0000), StartPolicy::AppStart),
            (Some(0x8000_0004), StartPolicy::AppStart),
            (Some(0x0000_0103), StartPolicy::GroupHeadOnly),
        ];
        for (ghc, want) in cases {
            assert_eq!(start_policy(ghc), want, "{ghc:?}");
            assert_eq!(
                start_policy(ghc).core_may_start(),
                want == StartPolicy::AppStart
            );
        }
        // Every value below 64 outside {0, 1, 2, 4} is group-head only.
        for v in 0..64_u32 {
            let app = matches!(v, 0 | 1 | 2 | 4);
            assert_eq!(start_policy(Some(v)).core_may_start(), app, "{v}");
        }
    }

    /// #811: an unread word holds back nothing a user asks for, but the core
    /// starts nothing by itself until the read says the app may (review-739:
    /// #811's machine may be group-head only and never answer).
    #[test]
    fn the_core_starts_flows_only_on_a_known_app_start() {
        assert!(StartPolicy::AppStart.core_may_start());
        assert!(!StartPolicy::Unknown.core_may_start());
        assert!(!StartPolicy::GroupHeadOnly.core_may_start());
        assert!(!StartPolicy::AppStart.may_wait_for_press());
        assert!(StartPolicy::Unknown.may_wait_for_press());
        assert!(StartPolicy::GroupHeadOnly.may_wait_for_press());
        assert_eq!(StartPolicy::default(), StartPolicy::Unknown);
    }

    #[test]
    fn the_hint_names_the_group_head_button_and_follows_the_policy() {
        for (state, button) in [
            (MachineState::Espresso, "Espresso"),
            (MachineState::Steam, "Steam"),
            (MachineState::HotWater, "Water"),
            (MachineState::HotWaterRinse, "Flush"),
        ] {
            assert_eq!(group_head_button(state), Some(button));
            assert_eq!(start_hint(state, StartPolicy::AppStart), None);
            assert_eq!(
                start_hint(state, StartPolicy::GroupHeadOnly).as_deref(),
                Some(format!("Confirm {button} on the group head").as_str())
            );
            assert!(
                start_hint(state, StartPolicy::Unknown)
                    .is_some_and(|h| h.contains(&format!("confirm {button} there"))),
                "{state:?}"
            );
        }
        for s in [
            MachineState::Idle,
            MachineState::Sleep,
            MachineState::Descale,
        ] {
            for policy in [StartPolicy::GroupHeadOnly, StartPolicy::Unknown] {
                assert_eq!(start_hint(s, policy), None, "{s:?}");
            }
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
            start_hint_json(r#"{"state":"HotWater","policy":"GroupHeadOnly"}"#).unwrap(),
            r#""Confirm Water on the group head""#
        );
        assert_eq!(
            start_hint_json(r#"{"state":"Steam","policy":"AppStart"}"#).unwrap(),
            "null"
        );
        assert!(start_hint_json("{}").is_err());
    }
}
