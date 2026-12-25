//! What a press of a button on the scale itself does (`scale-buttons.md`,
//! #672): the stored map and its defaults. The core's dispatch
//! (`de1-app` `scale_buttons.rs`) looks a press up here.
//!
//! The map is keyed by `(model, role, button, long, context)`. The model is
//! the scale's `Scale::label()` ("Skale II", "Decent Scale"), which is the
//! same on both shells, where device ids are not; there is no per-device
//! override. A missing entry falls back to the defaults: circle / O = Tare,
//! square / [] = Nothing. A [`ButtonContext::Manual`] entry overrides the
//! [`ButtonContext::Any`] one while a guided brew runs ("During a recipe",
//! default "Same as above").

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Which scale a press came from (dual scale, #664).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ScaleRole {
    /// The scale under the cup.
    #[default]
    Cup,
    /// The dose scale: it weighs the beans, and has no say in the shot.
    Dose,
}

/// The actions a role's buttons may be set to (both shells' pickers read
/// this). The dose scale isn't at the cup, so it never gets the shot's start
/// or stop (Start / stop shot, Stop running), Next step or the cup scale's
/// shot timer (#664, `dual-scale.md`).
#[must_use]
pub fn button_actions_for(role: ScaleRole) -> Vec<ButtonAction> {
    BUTTON_ACTIONS
        .into_iter()
        .filter(|a| role == ScaleRole::Cup || offered_on_dose(*a))
        .collect()
}

/// [`button_actions_for`] over JSON (the bridges and the conformance suite):
/// `{ "role": "dose" }` in, the actions' array out.
///
/// # Errors
///
/// A message when the input doesn't parse.
pub fn button_actions_for_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Input {
        role: ScaleRole,
    }
    let input: Input =
        serde_json::from_str(input_json).map_err(|e| format!("button actions: {e}"))?;
    serde_json::to_string(&button_actions_for(input.role)).map_err(|e| e.to_string())
}

/// Whether the dose scale's buttons may do `action` (see
/// [`button_actions_for`]).
#[must_use]
pub const fn offered_on_dose(action: ButtonAction) -> bool {
    !matches!(
        action,
        ButtonAction::StartStopShot
            | ButtonAction::StopRunning
            | ButtonAction::NextStep
            | ButtonAction::ScaleTimer
    )
}

/// When a map entry applies.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ButtonContext {
    /// Always, unless a [`Manual`](Self::Manual) entry overrides it.
    #[default]
    Any,
    /// While a guided brew session is running or paused ("During a recipe").
    Manual,
}

/// What a press does, in the picker's order: the useful ones, then (after a
/// divider) the scale timer, wake / sleep and nothing.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ButtonAction {
    /// Tare the scale. Refused mid-shot.
    Tare,
    /// From Idle, start the shot the Coffee button would; in Espresso (or
    /// while a start is pending), stop it.
    StartStopShot,
    /// Stop espresso, steam, hot water, flush or a maintenance cycle. Never
    /// starts anything.
    StopRunning,
    /// Next, on a recipe's hand step. Elsewhere it does nothing.
    NextStep,
    /// Start or stop the scale's own timer.
    ScaleTimer,
    /// Wake a sleeping DE1, or put an awake one to sleep (not mid-shot).
    WakeSleep,
    /// Nothing. An action a newer build added reads as this too, so the rest
    /// of the map still loads.
    #[serde(other)]
    Nothing,
}

/// The picker's order (`scale-buttons.md` decision 2); the divider goes
/// before [`ButtonAction::ScaleTimer`].
pub const BUTTON_ACTIONS: [ButtonAction; 7] = [
    ButtonAction::Tare,
    ButtonAction::StartStopShot,
    ButtonAction::StopRunning,
    ButtonAction::NextStep,
    ButtonAction::ScaleTimer,
    ButtonAction::WakeSleep,
    ButtonAction::Nothing,
];

/// How long a press's outcome pill shows, ms (`scale-buttons.md`,
/// Feedback).
pub const BUTTON_PILL_MS: u32 = 2_500;
/// How long a pill with an action button (Set up, Wake) shows, ms.
pub const BUTTON_PILL_WITH_ACTION_MS: u32 = 6_000;
/// The "During a recipe" row's choice that stores no `Manual` entry, so the
/// main action applies.
pub const SAME_AS_ABOVE: &str = "Same as above";

/// How long the outcome pill shows, ms: longer when it carries an action
/// button. Both shells read it from here.
#[must_use]
pub const fn button_pill_ms(with_action: bool) -> u32 {
    if with_action {
        BUTTON_PILL_WITH_ACTION_MS
    } else {
        BUTTON_PILL_MS
    }
}

/// One stored mapping. Kept in [`crate::CommonSettings::scale_buttons`], so a
/// backup carries it and it applies on either shell.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ButtonMapEntry {
    /// The scale model, `Scale::label()`.
    pub model: String,
    /// The scale's role.
    #[serde(default)]
    pub role: ScaleRole,
    /// `1` = circle / O, `2` = square / [].
    pub button: u8,
    /// A long press.
    #[serde(default)]
    pub long: bool,
    /// When it applies.
    #[serde(default)]
    pub context: ButtonContext,
    /// What it does.
    pub action: ButtonAction,
}

/// A press looked up in the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedAction {
    /// What the press does.
    pub action: ButtonAction,
    /// The action came from a stored entry, not the defaults.
    pub stored: bool,
}

/// The default for a press with no entry: circle / O = Tare, square / [] =
/// Nothing (owner decision 1); every long press = Nothing.
#[must_use]
pub const fn default_button_action(button: u8, long: bool) -> ButtonAction {
    match (button, long) {
        (1, false) => ButtonAction::Tare,
        _ => ButtonAction::Nothing,
    }
}

/// Look up a press: the `context` entry when it is
/// [`Manual`](ButtonContext::Manual) and one is stored, else the
/// [`Any`](ButtonContext::Any) entry, else the default. Should the list hold
/// duplicates, the last one wins (the most recent edit is appended last).
#[must_use]
pub fn resolve_button_action(
    entries: &[ButtonMapEntry],
    model: &str,
    role: ScaleRole,
    button: u8,
    long: bool,
    context: ButtonContext,
) -> ResolvedAction {
    let find = |ctx: ButtonContext| {
        entries.iter().rev().find(|e| {
            e.model == model
                && e.role == role
                && e.button == button
                && e.long == long
                && e.context == ctx
        })
    };
    let entry = match context {
        ButtonContext::Manual => find(ButtonContext::Manual).or_else(|| find(ButtonContext::Any)),
        ButtonContext::Any => find(ButtonContext::Any),
    };
    match entry {
        Some(e) => ResolvedAction {
            action: e.action,
            stored: true,
        },
        None => ResolvedAction {
            action: default_button_action(button, long),
            stored: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(button: u8, context: ButtonContext, action: ButtonAction) -> ButtonMapEntry {
        ButtonMapEntry {
            model: "Skale II".to_owned(),
            role: ScaleRole::Cup,
            button,
            long: false,
            context,
            action,
        }
    }

    fn look(entries: &[ButtonMapEntry], button: u8, context: ButtonContext) -> ResolvedAction {
        resolve_button_action(entries, "Skale II", ScaleRole::Cup, button, false, context)
    }

    #[test]
    fn the_pill_stays_longer_with_an_action() {
        assert_eq!(button_pill_ms(false), 2_500);
        assert_eq!(button_pill_ms(true), 6_000);
    }

    #[test]
    fn defaults_are_tare_and_nothing() {
        let tare = look(&[], 1, ButtonContext::Any);
        assert_eq!((tare.action, tare.stored), (ButtonAction::Tare, false));
        let square = look(&[], 2, ButtonContext::Manual);
        assert_eq!(
            (square.action, square.stored),
            (ButtonAction::Nothing, false)
        );
        assert_eq!(default_button_action(1, true), ButtonAction::Nothing);
    }

    #[test]
    fn a_manual_entry_overrides_any_only_during_a_recipe() {
        let entries = [
            entry(2, ButtonContext::Any, ButtonAction::StartStopShot),
            entry(2, ButtonContext::Manual, ButtonAction::NextStep),
        ];
        assert_eq!(
            look(&entries, 2, ButtonContext::Any).action,
            ButtonAction::StartStopShot
        );
        assert_eq!(
            look(&entries, 2, ButtonContext::Manual).action,
            ButtonAction::NextStep
        );
        // "Same as above": no Manual entry falls back to Any.
        assert_eq!(
            look(&entries[..1], 2, ButtonContext::Manual).action,
            ButtonAction::StartStopShot
        );
    }

    #[test]
    fn entries_for_another_model_or_press_do_not_apply() {
        let mut other = entry(1, ButtonContext::Any, ButtonAction::WakeSleep);
        other.model = "Decent Scale".to_owned();
        let mut long = entry(1, ButtonContext::Any, ButtonAction::WakeSleep);
        long.long = true;
        assert_eq!(
            look(&[other, long], 1, ButtonContext::Any).action,
            ButtonAction::Tare
        );
    }

    #[test]
    fn the_map_round_trips_as_camel_case_json() {
        let e = entry(2, ButtonContext::Manual, ButtonAction::StartStopShot);
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(
            json,
            r#"{"model":"Skale II","role":"cup","button":2,"long":false,"context":"manual","action":"startStopShot"}"#
        );
        assert_eq!(serde_json::from_str::<ButtonMapEntry>(&json).unwrap(), e);
        // role, long and context may be omitted.
        let short: ButtonMapEntry =
            serde_json::from_str(r#"{"model":"Skale II","button":1,"action":"tare"}"#).unwrap();
        assert_eq!(short, entry(1, ButtonContext::Any, ButtonAction::Tare));
    }

    #[test]
    fn an_action_from_a_newer_build_reads_as_nothing() {
        let e: ButtonMapEntry =
            serde_json::from_str(r#"{"model":"Skale II","button":2,"action":"openGarage"}"#)
                .unwrap();
        assert_eq!(e, entry(2, ButtonContext::Any, ButtonAction::Nothing));
        // A stored Nothing: the press is quiet, not "not set up".
        let r = look(&[e], 2, ButtonContext::Any);
        assert_eq!((r.action, r.stored), (ButtonAction::Nothing, true));
    }

    #[test]
    fn dose_role_never_offers_start_stop() {
        let dose = button_actions_for(ScaleRole::Dose);
        assert!(!dose.contains(&ButtonAction::StartStopShot));
        assert!(!dose.contains(&ButtonAction::NextStep));
        assert!(!dose.contains(&ButtonAction::ScaleTimer));
        assert!(!dose.contains(&ButtonAction::StopRunning));
        assert!(dose.contains(&ButtonAction::Tare));
        assert!(dose.contains(&ButtonAction::Nothing));
        assert_eq!(button_actions_for(ScaleRole::Cup), BUTTON_ACTIONS.to_vec());
        // The dose scale's defaults are the cup's: circle tares, square does
        // nothing.
        let none: [ButtonMapEntry; 0] = [];
        let r = resolve_button_action(
            &none,
            "Decent Scale",
            ScaleRole::Dose,
            1,
            false,
            ButtonContext::Any,
        );
        assert_eq!(r.action, ButtonAction::Tare);
        let r = resolve_button_action(
            &none,
            "Decent Scale",
            ScaleRole::Dose,
            2,
            false,
            ButtonContext::Any,
        );
        assert_eq!(r.action, ButtonAction::Nothing);
    }
}
