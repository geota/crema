//! This cup's words (#662), so both shells print the same thing:
//!
//! - the line a profile pick shows when it cleared this cup's changes
//!   ("Blooming · this cup's 40 g, 94 °C cleared", with Undo);
//! - the "This cup" chip in Brew's header and its list ([`cup_view`]);
//! - the reset lines on Brew's ready card ("Back to 36 g · 93 °C for next
//!   cup · Save", the unsaved or auto-saved grind).
//!
//! Values are listed dose, yield (or ratio), brew temperature, pre-infusion;
//! at most three, then "and N more". Weights and temperatures follow the
//! user's units.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::brew_layers::{Level, ResolvedCup, SourceNote, Sourced};
use crate::crema_profile::BrewDefaults;
use crate::cup_end::{CupEndReason, CupField, EndedCup};
use crate::effective_profile::CupChanges;
use crate::recipe_quick_save::SavedSteam;
use crate::recipe_shot_cup::shot_keeps;
use crate::steam_input::{SteamSetTo, SteamStepView};
use crate::units::{celsius_to_fahrenheit, grams_to_oz};
use crate::yield_target::YieldTarget;

/// How many values a line names before "and N more".
pub const CUP_LINE_MAX_VALUES: usize = 3;

/// What [`cup_cleared_line`] reads.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupClearedInput {
    /// The profile picked (empty for none, or an unnamed one).
    pub profile_name: String,
    /// The changes the pick cleared (`CupEnded::ended`).
    pub ended: CupChanges,
    /// The hand brew's typed dose it cleared, grams (`CupEnded::brew_g`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew_g: Option<f32>,
    /// The recipe's Steam steps it cleared (`CupEnded::steam`).
    #[typeshare(serialized_as = "Option<Json>")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steam: Vec<SavedSteam>,
    /// `"C"` or `"F"` (anything else reads as `"C"`).
    pub temp_unit: String,
    /// `"g"` or `"oz"` (anything else reads as `"g"`).
    pub weight_unit: String,
}

/// The line, or none when nothing was cleared (the usual pick message).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupClearedLine {
    /// "Blooming · this cup's 40 g, 94 °C cleared".
    pub line: Option<String>,
}

/// One decimal at most, with no trailing ".0".
pub(crate) fn num(v: f32, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// `g` in the weight unit `unit`: "18.5 g", "0.65 oz".
#[must_use]
pub fn weight(g: f32, unit: &str) -> String {
    if unit == "oz" {
        format!("{} oz", num(grams_to_oz(g), 2))
    } else {
        format!("{} g", num(g, 1))
    }
}

pub(crate) fn temp(c: f32, unit: &str) -> String {
    if unit == "F" {
        format!("{} \u{b0}F", num(celsius_to_fahrenheit(c), 1))
    } else {
        format!("{} \u{b0}C", num(c, 1))
    }
}

/// `changes` as words, in the line's order.
#[must_use]
pub fn cup_values(changes: &CupChanges, temp_unit: &str, weight_unit: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(d) = changes.dose {
        out.push(format!("{} dose", weight(d, weight_unit)));
    }
    if let Some(y) = changes.yield_g {
        out.push(weight(y, weight_unit));
    } else if let Some(r) = changes.ratio {
        out.push(format!("1:{}", num(r, 1)));
    }
    if let Some(t) = changes.brew_temp {
        out.push(temp(t, temp_unit));
    }
    if let Some(p) = changes.preinf {
        out.push(format!("{} s pre-infusion", num(p, 0)));
    }
    out
}

/// [`cup_values`] joined: "40 g, 94 °C", or "a, b, c and 2 more".
#[must_use]
pub fn cup_values_text(values: &[String]) -> String {
    joined(values, ", ")
}

/// `values` joined by `sep`, at most [`CUP_LINE_MAX_VALUES`], then "and N more".
fn joined(values: &[String], sep: &str) -> String {
    let shown = values
        .iter()
        .take(CUP_LINE_MAX_VALUES)
        .cloned()
        .collect::<Vec<_>>()
        .join(sep);
    match values.len().saturating_sub(CUP_LINE_MAX_VALUES) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The pick's line when it cleared this cup's changes; `None` when nothing
/// was cleared.
#[must_use]
pub fn cup_cleared_line(input: &CupClearedInput) -> Option<String> {
    let mut values = cup_values(&input.ended, &input.temp_unit, &input.weight_unit);
    if let Some(g) = input.brew_g {
        let brew = format!("{} dose", weight(g, &input.weight_unit));
        if values.first() != Some(&brew) {
            values.insert(0, brew);
        }
    }
    values.extend(
        (input.steam.iter())
            .map(|s| CupMilkItem::of(&s.step_id, s.set, &input.weight_unit).words()),
    );
    if values.is_empty() {
        return None;
    }
    let text = cup_values_text(&values);
    Some(match input.profile_name.trim() {
        "" => format!("This cup\u{2019}s {text} cleared"),
        name => format!("{name} \u{b7} this cup\u{2019}s {text} cleared"),
    })
}

/// [`cup_cleared_line`] over JSON: a [`CupClearedInput`] in, a
/// [`CupClearedLine`] out.
///
/// # Errors
/// On malformed input.
pub fn cup_cleared_line_json(input_json: &str) -> Result<String, String> {
    let input: CupClearedInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&CupClearedLine {
        line: cup_cleared_line(&input),
    })
    .map_err(|e| e.to_string())
}

/// Brew's grind for the ready card and the chip's list: the shell formats
/// the grind with the grinder's scale.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupGrindInput {
    /// Brew's grind, as the dial shows it.
    pub grind: String,
    /// The bag on Brew.
    pub bag_name: String,
    /// The grind saved to the bag for this grinder, as shown; `None` = none.
    pub saved: Option<String>,
    /// The last kept shot saved it to the bag (Settings' auto-save).
    pub auto_saved: bool,
}

/// The hand brew's part of [`CupViewInput`]: a recipe with one is on Brew.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupBrewInput {
    /// "Dose", or "Pour-over dose" beside a shot's.
    pub label: String,
    /// The dose typed for it, while it can still change.
    pub typed_g: Option<f32>,
    /// When it was typed, Unix ms.
    #[typeshare(serialized_as = "Option<U64>")]
    pub typed_at_ms: Option<u64>,
    /// A typed dose ended with the last cup: what the next one goes back to.
    pub back_g: Option<f32>,
    /// The recipe pulls a shot too, so the espresso cup's values count.
    pub shot: bool,
}

/// What [`cup_view`] reads.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupViewInput {
    /// The next cup, as the core resolves it.
    pub cup: ResolvedCup,
    /// When a value of this cup last changed, Unix ms.
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(default)]
    pub changed_at_ms: Option<u64>,
    /// The last ended set, while its Undo window is open.
    #[serde(default)]
    pub ended: Option<EndedCup>,
    /// The Steam steps the cup that is Done had set, with what the recipe has
    /// for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended_milk: Vec<CupMilkItem>,
    /// Brew's grind, when there is a bag; `None` = no grind line.
    #[serde(default)]
    pub grind: Option<CupGrindInput>,
    /// The hand brew on Brew (#1215); `None` = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew: Option<CupBrewInput>,
    /// The recipe's Steam steps set for this cup (#1494).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub milk: Vec<CupMilkItem>,
    /// On a remote, the hub's pending Steam step (`SteamMilkView.step`): what
    /// is set on it joins `milk`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_steam: Option<SteamStepView>,
    /// Now, Unix ms.
    #[typeshare(serialized_as = "U64")]
    pub now_ms: u64,
    /// The device's offset from UTC, minutes (for "Set yesterday").
    #[serde(default)]
    pub tz_offset_min: i32,
    /// `"C"` or `"F"`.
    #[serde(default)]
    pub temp_unit: String,
    /// `"g"` or `"oz"`.
    #[serde(default)]
    pub weight_unit: String,
}

/// One of this cup's changed values, for the chip's list (each with ↺).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupItem {
    /// The value's field (↺ clears it).
    pub field: CupField,
    /// "Dose", "Yield", "Ratio", "Brew temp", "Pre-infusion".
    pub label: String,
    /// "40 g", "1:2.2", "94 °C", "8 s".
    pub value: String,
}

/// The hand brew's typed dose in the chip's list.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupBrewItem {
    /// "Dose", or "Pour-over dose".
    pub label: String,
    /// "20 g".
    pub value: String,
}

/// A recipe's Steam step set for this cup, in the chip's list; ↺ sets the step
/// back (`recipe_set_steam_step` with none).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupMilkItem {
    /// The Steam step.
    pub step_id: String,
    /// "Milk", or "Steam" for one by time.
    pub label: String,
    /// "150 g", "25 s".
    pub value: String,
}

impl CupMilkItem {
    /// Steam step `step_id` at `to`.
    #[must_use]
    pub fn of(step_id: &str, to: SteamSetTo, unit: &str) -> Self {
        let (label, value) = match to {
            SteamSetTo::MilkG(g) => ("Milk", weight(g, unit)),
            SteamSetTo::SteamS(s) => ("Steam", format!("{} s", s.round())),
        };
        Self {
            step_id: step_id.to_owned(),
            label: label.to_owned(),
            value,
        }
    }

    /// "150 g milk", "25 s steam".
    fn words(&self) -> String {
        match self.label.as_str() {
            "Milk" => format!("{} milk", self.value),
            _ => format!("{} steam", self.value),
        }
    }
}

/// What a ready-card line's button does.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CupLineAction {
    /// Save: the ended values to the profile, or the grind to the bag.
    Save,
    /// Undo the grind's auto-save.
    Undo,
}

/// What a ready-card line is about.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CupLineKind {
    /// The values the next cup goes back to after a kept shot.
    BackTo,
    /// Brew's grind.
    Grind,
}

/// A line on Brew's ready card for the next cup.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupLine {
    /// What it is about.
    pub kind: CupLineKind,
    /// "Back to 36 g · 93 °C for next cup".
    pub text: String,
    /// Its button.
    pub action: CupLineAction,
}

/// The chip, its list and the ready card's lines.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupView {
    /// "This cup · 40 g · 94 °C" ("Set yesterday · …" when the changes are
    /// from an earlier day); `None` = no chip (no changes).
    pub chip: Option<String>,
    /// One line per changed value.
    pub items: Vec<CupItem>,
    /// The hand brew's typed dose, listed first; ↺ ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_item: Option<CupBrewItem>,
    /// The recipe's Steam steps set for this cup, listed last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub milk_items: Vec<CupMilkItem>,
    /// The unsaved grind, for the list ("Reset leaves it"); `None` = saved.
    pub grind_item: Option<String>,
    /// The ready card's lines.
    pub lines: Vec<CupLine>,
}

/// The note on the list's grind line: Reset all doesn't touch the grind.
pub const CUP_GRIND_RESET_NOTE: &str = "Reset leaves it";

/// A value this cup set, not a weighed reading.
fn set_here<T: Copy>(s: &Sourced<T>) -> Option<T> {
    (s.from == Level::Cup && s.note != Some(SourceNote::Weighed)).then_some(s.value)
}

/// The day `ms` falls on, at `tz_offset_min`.
fn local_day(ms: u64, tz_offset_min: i32) -> i64 {
    let local = i64::try_from(ms).unwrap_or(i64::MAX) + i64::from(tz_offset_min) * 60_000;
    local.div_euclid(86_400_000)
}

/// The chip, the list and the ready card's lines for the next cup (#662,
/// the "This cup" indicator).
#[must_use]
pub fn cup_view(input: &CupViewInput) -> CupView {
    let cup = &input.cup;
    let (tu, wu) = (input.temp_unit.as_str(), input.weight_unit.as_str());
    let ratio = match cup.yield_target {
        YieldTarget::Ratio(r) => Some(r),
        YieldTarget::Grams(_) => None,
    };
    let yield_here = set_here(&cup.yield_g);
    let brew = input.brew.as_ref();
    // Beside a hand brew alone, the espresso cup's values do nothing.
    let espresso = brew.is_none_or(|b| b.shot);
    let changes = if espresso {
        CupChanges {
            dose: set_here(&cup.dose),
            yield_g: yield_here.filter(|_| ratio.is_none()),
            ratio: yield_here.and(ratio),
            brew_temp: set_here(&cup.brew_temp),
            preinf: set_here(&cup.preinf),
        }
    } else {
        CupChanges::default()
    };
    let brew_item = brew.and_then(|b| {
        Some(CupBrewItem {
            label: b.label.clone(),
            value: weight(b.typed_g?, wu),
        })
    });
    let mut items = Vec::new();
    if let Some(d) = changes.dose {
        items.push(CupItem {
            field: CupField::Dose,
            label: "Dose".into(),
            value: weight(d, wu),
        });
    }
    if let Some(y) = changes.yield_g {
        items.push(CupItem {
            field: CupField::Yield,
            label: "Yield".into(),
            value: weight(y, wu),
        });
    }
    if let Some(r) = changes.ratio {
        items.push(CupItem {
            field: CupField::Ratio,
            label: "Ratio".into(),
            value: format!("1:{}", num(r, 1)),
        });
    }
    if let Some(t) = changes.brew_temp {
        items.push(CupItem {
            field: CupField::BrewTemp,
            label: "Brew temp".into(),
            value: temp(t, tu),
        });
    }
    if let Some(p) = changes.preinf {
        items.push(CupItem {
            field: CupField::Preinf,
            label: "Pre-infusion".into(),
            value: format!("{} s", num(p, 0)),
        });
    }
    let mut milk_items = input.milk.clone();
    if let Some(step) = &input.hub_steam
        && let Some(set) = step.set_to()
        && milk_items.iter().all(|m| m.step_id != step.step_id)
    {
        milk_items.push(CupMilkItem::of(&step.step_id, set, &input.weight_unit));
    }
    let any = brew_item.is_some() || !items.is_empty() || !milk_items.is_empty();
    let chip = any.then(|| {
        let brewed = brew_item.iter().map(|i| i.value.clone());
        let values: Vec<String> = brewed
            .chain(items.iter().map(|i| i.value.clone()))
            .chain(milk_items.iter().map(CupMilkItem::words))
            .collect();
        let at = [
            input.changed_at_ms.filter(|_| !items.is_empty()),
            brew.and_then(|b| b.typed_at_ms.filter(|_| brew_item.is_some())),
        ];
        let today = local_day(input.now_ms, input.tz_offset_min);
        let head = match at
            .into_iter()
            .flatten()
            .max()
            .map(|at| today - local_day(at, input.tz_offset_min))
        {
            Some(1) => "Set yesterday",
            Some(d) if d > 1 => "Set earlier",
            _ => "This cup",
        };
        format!("{head} \u{b7} {}", joined(&values, " \u{b7} "))
    });

    let mut lines = Vec::new();
    let mut values = Vec::new();
    if let Some(g) = brew.and_then(|b| b.back_g) {
        values.push(format!("{} dose", weight(g, wu)));
    }
    if let Some(e) = input
        .ended
        .as_ref()
        .filter(|e| espresso && e.reason == Some(CupEndReason::Done))
    {
        // Each line offers Save: only what it would write.
        let kept = (e.recipe_shot.as_ref()).map_or(e.changes, |s| shot_keeps(s, &e.changes));
        let back = CupChanges {
            dose: kept.dose.map(|_| cup.dose.value),
            yield_g: kept.yield_target().map(|_| cup.yield_g.value),
            ratio: None,
            brew_temp: kept.brew_temp.map(|_| cup.brew_temp.value),
            preinf: kept.preinf.map(|_| cup.preinf.value),
        };
        if e.recipe_shot.is_some() && (back.dose.is_some() || back.yield_g.is_some()) {
            // A recipe's shot reads as its row does.
            let (d, y) = (weight(cup.dose.value, wu), weight(cup.yield_g.value, wu));
            values.push(format!("{d} \u{2192} {y}"));
        } else {
            if let Some(d) = back.dose {
                values.push(format!("{} dose", weight(d, wu)));
            }
            if let Some(y) = back.yield_g {
                values.push(weight(y, wu));
            }
        }
        if let Some(t) = back.brew_temp {
            values.push(temp(t, tu));
        }
        if let Some(p) = back.preinf {
            values.push(format!("{} s pre-infusion", num(p, 0)));
        }
    }
    values.extend(input.ended_milk.iter().map(CupMilkItem::words));
    if !values.is_empty() {
        lines.push(CupLine {
            kind: CupLineKind::BackTo,
            text: format!("Back to {} for next cup", joined(&values, " \u{b7} ")),
            action: CupLineAction::Save,
        });
    }
    let mut grind_item = None;
    if let Some(g) = input.grind.as_ref().filter(|g| !g.grind.trim().is_empty()) {
        let bag = g.bag_name.trim();
        if g.auto_saved {
            lines.push(CupLine {
                kind: CupLineKind::Grind,
                text: format!("Grind {} saved to {bag}", g.grind),
                action: CupLineAction::Undo,
            });
        } else if g.saved.as_deref() != Some(g.grind.as_str()) {
            let text = match g.saved.as_deref() {
                Some(s) => format!("Grind {} isn\u{2019}t saved to {bag} (saved {s})", g.grind),
                None => format!("Grind {} isn\u{2019}t saved to {bag}", g.grind),
            };
            grind_item = Some(text.clone());
            lines.push(CupLine {
                kind: CupLineKind::Grind,
                text,
                action: CupLineAction::Save,
            });
        }
    }
    CupView {
        chip,
        items,
        brew_item,
        milk_items,
        grind_item,
        lines,
    }
}

/// What a shell asks the app core's `cup_view` for: what the core doesn't hold.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupViewRequest {
    /// Settings › Brew defaults, the level under a profile.
    pub defaults: BrewDefaults,
    /// Brew's grind, when there is a bag.
    #[serde(default)]
    pub grind: Option<CupGrindInput>,
    /// Now, Unix ms.
    #[typeshare(serialized_as = "U64")]
    pub now_ms: u64,
    /// The device's offset from UTC, minutes.
    #[serde(default)]
    pub tz_offset_min: i32,
    /// `"C"` or `"F"`.
    #[serde(default)]
    pub temp_unit: String,
    /// `"g"` or `"oz"`.
    #[serde(default)]
    pub weight_unit: String,
}

/// [`cup_view`] over JSON: a [`CupViewInput`] in, a [`CupView`] out.
///
/// # Errors
/// On malformed input.
pub fn cup_view_json(input_json: &str) -> Result<String, String> {
    let input: CupViewInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&cup_view(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, ended: CupChanges) -> Option<String> {
        cup_cleared_line(&CupClearedInput {
            brew_g: None,
            profile_name: name.into(),
            ended,
            steam: Vec::new(),
            temp_unit: "C".into(),
            weight_unit: "g".into(),
        })
    }

    #[test]
    fn a_pick_names_what_it_cleared() {
        let ended = CupChanges {
            yield_g: Some(40.0),
            brew_temp: Some(94.0),
            ..CupChanges::default()
        };
        assert_eq!(
            line("Blooming", ended).as_deref(),
            Some("Blooming \u{b7} this cup\u{2019}s 40 g, 94 \u{b0}C cleared")
        );
    }

    #[test]
    fn nothing_cleared_is_the_usual_message() {
        assert_eq!(line("Blooming", CupChanges::default()), None);
    }

    #[test]
    fn more_than_three_values_say_how_many_more() {
        let ended = CupChanges {
            dose: Some(18.5),
            ratio: Some(2.26),
            brew_temp: Some(93.5),
            preinf: Some(8.0),
            ..CupChanges::default()
        };
        assert_eq!(
            line("", ended).as_deref(),
            Some("This cup\u{2019}s 18.5 g dose, 1:2.3, 93.5 \u{b0}C and 1 more cleared")
        );
    }

    #[test]
    fn the_users_units() {
        let ended = CupChanges {
            yield_g: Some(36.0),
            brew_temp: Some(100.0),
            ..CupChanges::default()
        };
        let got = cup_cleared_line(&CupClearedInput {
            brew_g: None,
            profile_name: "A".into(),
            ended,
            steam: Vec::new(),
            temp_unit: "F".into(),
            weight_unit: "oz".into(),
        });
        assert_eq!(
            got.as_deref(),
            Some("A \u{b7} this cup\u{2019}s 1.27 oz, 212 \u{b0}F cleared")
        );
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;
    use crate::brew_layers::{CupInputs, resolve_cup};
    use crate::{BrewDefaults, CremaProfile};

    const DAY: u64 = 86_400_000;
    /// Noon UTC on a fixed day.
    const NOW: u64 = 20_000 * DAY + DAY / 2;

    fn profile() -> CremaProfile {
        CremaProfile {
            id: "p".into(),
            yield_out: 36.0,
            ..crate::blank_profile(&BrewDefaults::default())
        }
    }

    fn view(
        changes: CupChanges,
        ended: Option<EndedCup>,
        grind: Option<CupGrindInput>,
        changed_at: Option<u64>,
    ) -> CupView {
        let p = profile();
        let cup = resolve_cup(&CupInputs {
            profile: Some(p),
            changes,
            defaults: BrewDefaults::default(),
            ..CupInputs::default()
        });
        cup_view(&CupViewInput {
            milk: Vec::new(),
            hub_steam: None,
            brew: None,
            cup,
            changed_at_ms: changed_at,
            ended,
            ended_milk: Vec::new(),
            grind,
            now_ms: NOW,
            tz_offset_min: 0,
            temp_unit: "C".into(),
            weight_unit: "g".into(),
        })
    }

    fn done(changes: CupChanges) -> Option<EndedCup> {
        Some(EndedCup {
            changes,
            reason: Some(CupEndReason::Done),
            ..EndedCup::default()
        })
    }

    #[test]
    fn the_chip_names_this_cups_values() {
        let v = view(
            CupChanges {
                yield_g: Some(40.0),
                brew_temp: Some(94.0),
                ..CupChanges::default()
            },
            None,
            None,
            Some(NOW - 60_000),
        );
        assert_eq!(
            v.chip.as_deref(),
            Some("This cup \u{b7} 40 g \u{b7} 94 \u{b0}C")
        );
        assert_eq!(
            v.items
                .iter()
                .map(|i| (i.field, i.value.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (CupField::Yield, "40 g"),
                (CupField::BrewTemp, "94 \u{b0}C")
            ]
        );
        assert!(v.lines.is_empty());
    }

    #[test]
    fn no_changes_no_chip() {
        let v = view(CupChanges::default(), None, None, None);
        assert_eq!(v.chip, None);
        assert!(v.items.is_empty());
    }

    #[test]
    fn changes_from_an_earlier_day_say_so() {
        let ch = CupChanges {
            yield_g: Some(40.0),
            ..CupChanges::default()
        };
        assert_eq!(
            view(ch, None, None, Some(NOW - DAY)).chip.as_deref(),
            Some("Set yesterday \u{b7} 40 g")
        );
        assert_eq!(
            view(ch, None, None, Some(NOW - 3 * DAY)).chip.as_deref(),
            Some("Set earlier \u{b7} 40 g")
        );
        // Late last night at UTC+2 is still today there.
        let late = NOW - DAY / 2 - 60 * 60_000; // 23:00 UTC the day before
        let mut input_view = view(ch, None, None, Some(late));
        assert_eq!(
            input_view.chip.as_deref(),
            Some("Set yesterday \u{b7} 40 g")
        );
        let cup = resolve_cup(&CupInputs {
            profile: Some(profile()),
            changes: ch,
            ..CupInputs::default()
        });
        input_view = cup_view(&CupViewInput {
            milk: Vec::new(),
            hub_steam: None,
            brew: None,
            cup,
            changed_at_ms: Some(late),
            ended: None,
            ended_milk: Vec::new(),
            grind: None,
            now_ms: NOW,
            tz_offset_min: 120,
            temp_unit: "C".into(),
            weight_unit: "g".into(),
        });
        assert_eq!(input_view.chip.as_deref(), Some("This cup \u{b7} 40 g"));
    }

    #[test]
    fn kept_shot_shows_reset_line() {
        // One value.
        let v = view(
            CupChanges::default(),
            done(CupChanges {
                yield_g: Some(40.0),
                ..CupChanges::default()
            }),
            None,
            None,
        );
        assert_eq!(v.chip, None, "the italics clear: no chip");
        assert_eq!(v.lines.len(), 1);
        assert_eq!(v.lines[0].text, "Back to 36 g for next cup");
        assert_eq!(v.lines[0].action, CupLineAction::Save);
        // Three.
        let three = CupChanges {
            yield_g: Some(40.0),
            brew_temp: Some(94.0),
            dose: Some(19.0),
            ..CupChanges::default()
        };
        let v = view(CupChanges::default(), done(three), None, None);
        assert_eq!(
            v.lines[0].text,
            "Back to 18 g dose \u{b7} 36 g \u{b7} 93 \u{b0}C for next cup"
        );
        // Four values (a ratio and grams are one): three, then "and 1 more".
        let four = CupChanges {
            preinf: Some(12.0),
            ..three
        };
        let v = view(CupChanges::default(), done(four), None, None);
        assert!(
            v.lines[0].text.ends_with(" and 1 more for next cup"),
            "{}",
            v.lines[0].text
        );
    }

    #[test]
    fn five_values_say_and_2_more() {
        let values: Vec<String> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(
            joined(&values, " \u{b7} "),
            "a \u{b7} b \u{b7} c and 2 more"
        );
    }

    #[test]
    fn only_a_kept_shot_shows_back_to() {
        for reason in [
            CupEndReason::Saved,
            CupEndReason::Reset,
            CupEndReason::ProfileChanged,
        ] {
            let e = Some(EndedCup {
                changes: CupChanges {
                    yield_g: Some(40.0),
                    ..CupChanges::default()
                },
                reason: Some(reason),
                ..EndedCup::default()
            });
            assert!(
                view(CupChanges::default(), e, None, None).lines.is_empty(),
                "{reason:?}"
            );
        }
    }

    #[test]
    fn unsaved_grind_never_says_back_to() {
        let g = CupGrindInput {
            grind: "13.5".into(),
            bag_name: "Guji".into(),
            saved: Some("14".into()),
            auto_saved: false,
        };
        let v = view(CupChanges::default(), None, Some(g), None);
        assert_eq!(v.lines.len(), 1);
        assert_eq!(
            v.lines[0].text,
            "Grind 13.5 isn\u{2019}t saved to Guji (saved 14)"
        );
        assert_eq!(v.lines[0].action, CupLineAction::Save);
        assert_eq!(
            v.grind_item.as_deref(),
            Some("Grind 13.5 isn\u{2019}t saved to Guji (saved 14)")
        );
        // Saved: no line.
        let same = CupGrindInput {
            saved: Some("13.5".into()),
            ..CupGrindInput {
                grind: "13.5".into(),
                bag_name: "Guji".into(),
                saved: None,
                auto_saved: false,
            }
        };
        assert!(
            view(CupChanges::default(), None, Some(same), None)
                .lines
                .is_empty()
        );
    }

    #[test]
    fn auto_saved_grind_offers_undo() {
        let g = CupGrindInput {
            grind: "13.5".into(),
            bag_name: "Guji".into(),
            saved: Some("13.5".into()),
            auto_saved: true,
        };
        let v = view(CupChanges::default(), None, Some(g), None);
        assert_eq!(v.lines[0].text, "Grind 13.5 saved to Guji");
        assert_eq!(v.lines[0].action, CupLineAction::Undo);
        assert_eq!(v.grind_item, None);
    }

    #[test]
    fn a_weighed_dose_is_not_counted() {
        let p = profile();
        let cup = resolve_cup(&CupInputs {
            profile: Some(p),
            dose_reading: Some(crate::brew_layers::DoseReading {
                g: 18.4,
                at_ms: 1,
                seq: 1,
                spent: false,
            }),
            ..CupInputs::default()
        });
        let v = cup_view(&CupViewInput {
            milk: Vec::new(),
            hub_steam: None,
            brew: None,
            cup,
            changed_at_ms: None,
            ended: None,
            ended_milk: Vec::new(),
            grind: None,
            now_ms: NOW,
            tz_offset_min: 0,
            temp_unit: "C".into(),
            weight_unit: "g".into(),
        });
        assert_eq!(v.chip, None);
    }

    /// A remote has the hub's Steam step (#1494): milk or seconds alone make
    /// the chip, and a step as the recipe has it makes none.
    #[test]
    fn a_remotes_chip_has_the_hubs_milk() {
        use crate::steam_input::{SteamStepTime, SteamTimeSource};
        let of = |set_milk_g, set_s| {
            let step = SteamStepView {
                step_id: "s_steam001".into(),
                milk_g: None,
                container_id: None,
                set_milk_g,
                set_s,
                time: SteamStepTime {
                    seconds: Some(29.0),
                    source: SteamTimeSource::Planned,
                    not_set: None,
                    needed_s: None,
                    finish_c: 60.0,
                    backstop_s: None,
                },
                on_de1: true,
            };
            let v = cup_view(&CupViewInput {
                milk: Vec::new(),
                hub_steam: Some(step),
                brew: None,
                cup: resolve_cup(&CupInputs {
                    profile: Some(profile()),
                    ..CupInputs::default()
                }),
                changed_at_ms: None,
                ended: None,
                ended_milk: Vec::new(),
                grind: None,
                now_ms: NOW,
                tz_offset_min: 0,
                temp_unit: "C".into(),
                weight_unit: "g".into(),
            });
            let ids: Vec<String> = v.milk_items.into_iter().map(|m| m.step_id).collect();
            (v.chip, ids)
        };
        let id = vec!["s_steam001".to_owned()];
        let milk = Some("This cup \u{b7} 150 g milk".to_owned());
        assert_eq!(of(Some(150.0), None), (milk, id.clone()));
        let steam = Some("This cup \u{b7} 25 s steam".to_owned());
        assert_eq!(of(None, Some(25.0)), (steam, id));
        assert_eq!(of(None, None), (None, Vec::new()));
    }
}
