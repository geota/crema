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
//! The policy decides what the app shows, not what it sends (#808): a user's
//! flow tap always sends its request, as de1app's `start_espresso`,
//! `start_steam`, `start_water` and `start_flush` do on every machine
//! (`de1plus/machine.tcl:800-816, 867-883, 1073-1097, 1140-1156`): the go-idle
//! bounce, then the flow state, then the group-head message on a machine that
//! needs it. The firmware enforces the press (UL compliance); the request
//! lights the matching button. So under `GroupHeadOnly` the shells keep the
//! buttons and draw [`press_prompt`] after a tap. Only what isn't a user's tap
//! (the post-steam purge) waits for [`StartPolicy::app_may_start`].
//! Maintenance cycles keep their own "GHC fitted" rule
//! ([`crate::cold_maintenance`]).

use de1_protocol::state::{MachineState, SubState};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Whether the app may start a flow (espresso, steam, hot water, flush).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StartPolicy {
    /// The app may start flows.
    AppStart,
    /// The machine starts flows only from its group head: an app request
    /// lights the matching button, and the app shows the press prompt.
    GroupHeadOnly,
    /// `GhcInfo` hasn't been read yet. Behaves as `AppStart` (de1app,
    /// Decenza).
    #[default]
    Unknown,
}

impl StartPolicy {
    /// Whether a flow the app starts by itself (not a user's tap: the
    /// post-steam purge) starts on this machine: not under
    /// [`StartPolicy::GroupHeadOnly`], where it would light a button nobody
    /// asked for. `Unknown` behaves as `AppStart`.
    #[must_use]
    pub const fn app_may_start(self) -> bool {
        !matches!(self, Self::GroupHeadOnly)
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

/// What the app shows instead of Start on a machine that starts `state` only
/// from its group head: the button to press, the sentence, and whether a
/// press would work now.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PressPrompt {
    /// The group-head button's name, as printed on the machine: "Espresso",
    /// "Steam", "Water" or "Flush". A shell may set it in bold.
    pub button: String,
    /// The whole sentence: "Press Espresso on the group head".
    pub message: String,
    /// A press would work now (the machine reports Idle and ready): the
    /// prompt pulses. Otherwise it is static and shows [`Self::reason`].
    pub live: bool,
    /// Why a press won't work yet ("Heating", "Asleep", …), when not `live`.
    pub reason: Option<String>,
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

/// "Press Steam on the group head" for an app-started flow, else `None`.
#[must_use]
pub fn press_message(state: MachineState) -> Option<String> {
    group_head_button(state).map(|button| format!("Press {button} on the group head"))
}

/// Why a group-head press won't start a flow now, or `None` when it will:
/// the machine must report Idle and ready.
#[must_use]
pub const fn press_blocker(
    machine_state: Option<MachineState>,
    substate: Option<SubState>,
) -> Option<&'static str> {
    match (machine_state, substate) {
        (None, _) => Some("Not connected"),
        (Some(MachineState::Idle), Some(SubState::Ready)) => None,
        (
            Some(MachineState::Idle),
            Some(SubState::Heating | SubState::FinalHeating | SubState::Stabilising),
        ) => Some("Heating"),
        (Some(MachineState::Idle), _) => Some("Not ready"),
        (Some(MachineState::Sleep | MachineState::GoingToSleep), _) => Some("Asleep"),
        (Some(MachineState::Refill), _) => Some("Refilling"),
        (Some(_), _) => Some("Busy"),
    }
}

/// What the app shows after a tap on `state`'s button under `policy`, with
/// the machine as it reports now (the request went out and lit the button,
/// #808): "Press … on the group head", live when a press would work. `None`
/// when the machine takes the app's start (`AppStart`, or `Unknown`, which
/// behaves as it) or `state` isn't an app-started flow. de1app shows its
/// `ghc_message` page at the same point (`de1plus/machine.tcl:1044`).
#[must_use]
pub fn press_prompt(
    state: MachineState,
    policy: StartPolicy,
    machine_state: Option<MachineState>,
    substate: Option<SubState>,
) -> Option<PressPrompt> {
    let button = group_head_button(state)?;
    if policy != StartPolicy::GroupHeadOnly {
        return None;
    }
    let reason = press_blocker(machine_state, substate);
    Some(PressPrompt {
        button: button.to_owned(),
        message: format!("Press {button} on the group head"),
        live: reason.is_none(),
        reason: reason.map(str::to_owned),
    })
}

/// [`press_prompt`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PressPromptInput {
    /// The flow the app would start.
    pub state: MachineState,
    /// The start policy the shell shows (`StartPolicyChanged`).
    pub policy: StartPolicy,
    /// The machine's state, `null` before it first reports.
    pub machine_state: Option<MachineState>,
    /// The machine's substate, `null` before it first reports.
    pub substate: Option<SubState>,
}

/// JSON-bridged [`press_prompt`]: a [`PressPromptInput`] JSON in, a JSON
/// [`PressPrompt`] (or `null`) out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn press_prompt_json(input_json: &str) -> Result<String, String> {
    let input: PressPromptInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&press_prompt(
        input.state,
        input.policy,
        input.machine_state,
        input.substate,
    ))
    .map_err(|e| e.to_string())
}

/// What a shell shows when the app asked for steam, hot water or a flush and
/// the machine didn't report it in time (`FLOW_ENTRY_TIMEOUT` in `de1-app`),
/// next to a Try again.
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
                start_policy(ghc).app_may_start(),
                want != StartPolicy::GroupHeadOnly
            );
        }
        // Every value below 64 outside {0, 1, 2, 4} is group-head only.
        for v in 0..64_u32 {
            let app = matches!(v, 0 | 1 | 2 | 4);
            assert_eq!(start_policy(Some(v)).app_may_start(), app, "{v}");
        }
    }

    /// #811: unread behaves as AppStart (de1app, Decenza); only a read that
    /// says the GHC is required holds back what the app starts by itself.
    #[test]
    fn unknown_behaves_as_app_start() {
        assert!(StartPolicy::Unknown.app_may_start());
        assert!(!StartPolicy::GroupHeadOnly.app_may_start());
        assert_eq!(StartPolicy::default(), StartPolicy::Unknown);
    }

    #[test]
    fn press_prompts_name_the_group_head_button() {
        let ready = |s| {
            press_prompt(
                s,
                StartPolicy::GroupHeadOnly,
                Some(MachineState::Idle),
                Some(SubState::Ready),
            )
        };
        for (state, button) in [
            (MachineState::Espresso, "Espresso"),
            (MachineState::Steam, "Steam"),
            (MachineState::HotWater, "Water"),
            (MachineState::HotWaterRinse, "Flush"),
        ] {
            let message = format!("Press {button} on the group head");
            assert_eq!(
                ready(state),
                Some(PressPrompt {
                    button: button.to_owned(),
                    message: message.clone(),
                    live: true,
                    reason: None,
                }),
                "{state:?}"
            );
            assert_eq!(press_message(state), Some(message));
        }
        for s in [
            MachineState::Idle,
            MachineState::Sleep,
            MachineState::Descale,
            MachineState::Clean,
            MachineState::SteamRinse,
        ] {
            assert_eq!(ready(s), None, "{s:?}");
            assert_eq!(press_message(s), None, "{s:?}");
        }
    }

    /// The prompt pulses only when a press will work: Idle and ready.
    /// Otherwise it says why not.
    #[test]
    fn the_prompt_is_live_only_when_idle_and_ready() {
        use MachineState as M;
        use SubState as S;
        let cases = [
            (Some(M::Idle), Some(S::Ready), None),
            (Some(M::Idle), Some(S::Heating), Some("Heating")),
            (Some(M::Idle), Some(S::FinalHeating), Some("Heating")),
            (Some(M::Idle), Some(S::Stabilising), Some("Heating")),
            (Some(M::Idle), Some(S::RefillStopped), Some("Not ready")),
            (Some(M::Idle), None, Some("Not ready")),
            (Some(M::Sleep), Some(S::Ready), Some("Asleep")),
            (Some(M::GoingToSleep), Some(S::Ready), Some("Asleep")),
            (Some(M::Refill), Some(S::Ready), Some("Refilling")),
            (Some(M::Steam), Some(S::Steaming), Some("Busy")),
            (Some(M::Espresso), Some(S::Pouring), Some("Busy")),
            (None, None, Some("Not connected")),
        ];
        for (machine, sub, reason) in cases {
            let p = press_prompt(
                MachineState::Steam,
                StartPolicy::GroupHeadOnly,
                machine,
                sub,
            )
            .unwrap();
            assert_eq!(p.reason.as_deref(), reason, "{machine:?} {sub:?}");
            assert_eq!(p.live, reason.is_none(), "{machine:?} {sub:?}");
            assert_eq!(p.message, "Press Steam on the group head");
        }
    }

    /// Only a group-head machine gets the prompt; AppStart and Unknown (which
    /// behaves as it) draw none.
    #[test]
    fn the_prompt_follows_the_policy() {
        let idle = (Some(MachineState::Idle), Some(SubState::Ready));
        for state in [MachineState::Espresso, MachineState::Steam] {
            for policy in [StartPolicy::AppStart, StartPolicy::Unknown] {
                assert_eq!(press_prompt(state, policy, idle.0, idle.1), None);
            }
            assert!(press_prompt(state, StartPolicy::GroupHeadOnly, idle.0, idle.1).is_some());
        }
        assert_eq!(
            press_prompt(MachineState::Idle, StartPolicy::Unknown, idle.0, idle.1),
            None
        );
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
            press_prompt_json(
                r#"{"state":"HotWater","policy":"GroupHeadOnly","machineState":"Idle","substate":"Ready"}"#
            )
                .unwrap(),
            r#"{"button":"Water","message":"Press Water on the group head","live":true,"reason":null}"#
        );
        assert_eq!(
            press_prompt_json(
                r#"{"state":"Idle","policy":"GroupHeadOnly","machineState":null,"substate":null}"#
            )
            .unwrap(),
            "null"
        );
        assert!(press_prompt_json("{}").is_err());
    }
}
