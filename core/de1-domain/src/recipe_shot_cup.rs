//! This cup's dose and yield for a recipe's one Shot step (#1494, X88): how
//! the yield follows the dose, what Save writes, and the words both shells
//! show. The hand brew's are [`crate::brew_dose`].
//!
//! The values are this cup's [`CupChanges`](crate::CupChanges), marked as the
//! step's by [`RecipeShotCup`]; everything that reads a cup reads them. Here
//! the ones that follow are filled in ([`settle_recipe_shot`]):
//!
//! - A **typed** dose scales a grams yield by the recipe's own ratio, worked
//!   out from its own dose and yield, never from a rounded or scaled number. A
//!   ratio recipe's yield follows by itself.
//! - A **weighed** dose goes by the recipe's own mode: grams stay, a ratio
//!   follows. A newer weigh replaces the typed dose and its choice.
//! - "Keep 36 g" and "Scale to 40 g" turn that round, until the dose goes back
//!   to the recipe's by ↺ or a weigh. A yield the person set wins over all.
//! - With no usable dose or yield of its own, nothing scales.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bounds::quick_control_bounds;
use crate::brew_layers::{DoseReading, ResolvedCup, cup_dose};
use crate::crema_profile::CremaProfile;
use crate::cup_end::{CupField, CupState, RecipeShotCup};
use crate::cup_lines::{num, weight};
use crate::effective_profile::{CupChanges, cup_yield_max_g, normalize_cup_changes};
use crate::hot_water::HotWaterClamp;
use crate::recipe::{RecipeDoc, RecipeStep, StepKind, WaterAmountKind};
use crate::recipe_rules::{CupDoseFrom, ResolvedRecipe};
use crate::recipe_view::ViewUnits;
use crate::yield_target::{YieldTarget, resolve_yield_g};

/// Why a value of a shot that was started is refused.
pub const SHOT_DOSE_LOCKED: &str = "The shot has started, so it can\u{2019}t change now";
/// Why a value for a recipe that isn't on Brew any more is refused.
pub const SHOT_DOSE_OTHER_RECIPE: &str = "Another recipe is picked now";
/// Why a remote's change that names no recipe is refused while one is on Brew.
pub const SHOT_CUP_NAMELESS: &str = "Change this cup on the recipe\u{2019}s card";
/// What − and + move the dose by, grams.
pub const SHOT_DOSE_STEP_G: f32 = 0.5;

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

fn usable(v: f32) -> bool {
    v.is_finite() && v > 0.0
}

/// The one Shot step of `doc`; `None` for a recipe with none, or several.
#[must_use]
pub fn one_shot_step(doc: &RecipeDoc) -> Option<&RecipeStep> {
    let mut shots = (doc.steps.iter()).filter(|s| matches!(s.kind, StepKind::Shot(_)));
    shots.next().filter(|_| shots.next().is_none())
}

/// The step's own yield, grams, at its own dose.
fn own_yield(own: &CremaProfile) -> f32 {
    resolve_yield_g(own.own_yield_target(), Some(own.dose), own.yield_out)
}

/// The step's own ratio at `dose`, grams; `None` with nothing to work it out
/// from.
fn scaled_yield(own: &CremaProfile, dose: f32) -> Option<f32> {
    let ratio = match own.own_yield_target() {
        YieldTarget::Ratio(r) => r,
        YieldTarget::Grams(g) if usable(own.dose) => g / own.dose,
        YieldTarget::Grams(_) => return None,
    };
    let g = own_yield(own);
    (usable(ratio) && usable(g) && usable(dose))
        .then(|| resolve_yield_g(YieldTarget::Ratio(ratio), Some(dose), g).min(cup_yield_max_g()))
}

/// This cup's dose is the scale's: an unspent weigh, or what it left when its
/// time was up.
#[must_use]
pub fn shot_cup_weighed(cup: &CupState, weigh: Option<DoseReading>) -> bool {
    let left = (cup.recipe_shot.as_ref()).is_some_and(|s| s.dose_weighed);
    let reading = weigh.filter(|r| !r.spent);
    (left && cup.changes.dose.is_some())
        || cup_dose(cup.changes.dose, cup.dose_typed_seq, reading.as_ref())
            .is_some_and(|(_, weighed)| weighed)
}

/// What a recipe's one Shot was started with, as the person meant it: their
/// changes, the weigh it took and which was which. The run keeps it with the
/// shot's result, for as long as that result: the card, Save and the Done card
/// read it, whatever is set or weighed since.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MadeShot {
    pub changes: CupChanges,
    pub dose_typed_seq: Option<u64>,
    /// How the yield followed the dose; `None` with nothing set.
    pub shot: Option<RecipeShotCup>,
    /// The weigh it took, unspent as it was then.
    pub reading: Option<DoseReading>,
    /// As [`crate::ShotOneOffs::as_ratio`].
    pub as_ratio: bool,
    /// As [`crate::ShotOneOffs::anchor_c`].
    pub anchor_c: f32,
}

impl MadeShot {
    /// It as a cup of its own.
    #[must_use]
    pub fn cup(&self) -> CupState {
        CupState {
            changes: self.changes,
            dose_typed_seq: self.dose_typed_seq,
            recipe_shot: self.shot.clone(),
            dose_reading: self.reading,
            ..CupState::default()
        }
    }

    /// What Save writes of it.
    #[must_use]
    pub fn to_save(&self) -> CupChanges {
        let cup = self.cup();
        shot_to_save(&cup, shot_cup_weighed(&cup, self.reading))
    }
}

/// Put `cup`'s changes for a recipe's step in order after one of them, the
/// weigh or the recipe changed: what a newer weigh replaced goes, what equals
/// `own` (the step's body, with what Save made the recipe's) is no change, and
/// the yield that follows the dose is filled in. `weigh`: the dose scale's
/// reading, when it is this shot's. A no-op for a profile's.
pub fn settle_recipe_shot(own: &CremaProfile, cup: &mut CupState, weigh: Option<DoseReading>) {
    let Some(mut shot) = cup.recipe_shot.take() else {
        return;
    };
    let reading = weigh.filter(|r| !r.spent);
    if reading.is_some_and(|r| r.seq > shot.seq) {
        cup.changes.dose = None;
        shot.keep_yield = None;
    }
    if shot.dose_weighed && reading.is_none() {
        // The weigh was used, and what it left with it.
        cup.changes.dose = None;
    }
    let bounds = quick_control_bounds();
    cup.changes.dose = (cup.changes.dose)
        .filter(|g| usable(*g))
        .map(|g| bounds.dose_g.clamp_or(g, g))
        // Over a weigh, the recipe's own is a choice too.
        .filter(|g| reading.is_some() || !same(*g, own.dose));
    if cup.changes.dose.is_none() {
        cup.dose_typed_at_ms = None;
        cup.dose_typed_seq = None;
        shot.dose_weighed = false;
    }
    let dose = cup_dose(cup.changes.dose, cup.dose_typed_seq, reading.as_ref());
    let weighed = shot.dose_weighed || dose.is_some_and(|(_, weighed)| weighed);
    let dose = dose.map_or(own.dose, |(g, _)| g);
    let grams = own.yield_mode.is_grams();
    let n = normalize_cup_changes(
        own,
        &CupChanges {
            dose: Some(dose),
            ..cup.changes
        },
    );
    cup.changes.brew_temp = n.brew_temp;
    cup.changes.preinf = n.preinf;
    if shot.yield_set {
        cup.changes.yield_g = n.yield_g;
        cup.changes.ratio = n.ratio;
        if n.yield_target().is_none() {
            // The recipe's own, set by hand: kept, whatever the dose would do.
            shot.yield_set = false;
            shot.keep_yield = grams.then_some(true);
        }
    }
    if !shot.yield_set {
        cup.changes.yield_g = None;
        cup.changes.ratio = None;
        if !same(dose, own.dose) {
            let follows = shot.keep_yield.map_or(!grams || !weighed, |keep| !keep);
            let target = match (grams, follows) {
                (true, true) => scaled_yield(own, dose),
                (false, false) => Some(own_yield(own)).filter(|g| usable(*g)),
                _ => None,
            };
            cup.changes.yield_g = target.filter(|g| !grams || !same(*g, own_yield(own)));
        }
    }
    if cup.changes.is_empty() {
        cup.profile_id = None;
        cup.changed_at_ms = None;
        // "Keep 36 g" holds while the dose passes the recipe's own, and a
        // choice about a weigh as long as the weigh.
        if shot.keep_yield.is_none() {
            return;
        }
    }
    cup.recipe_shot = Some(shot);
}

/// What of a step's `changes` can be kept past its cup: a yield that followed
/// weighed beans is this cup's only. With no dose typed, nothing but a weigh
/// moves a yield that nobody set, whether the shot has used the weigh or not.
#[must_use]
pub fn shot_keeps(shot: &RecipeShotCup, changes: &CupChanges) -> CupChanges {
    let mut keeps = *changes;
    if !shot.yield_set && keeps.dose.is_none() {
        keeps.yield_g = None;
        keeps.ratio = None;
    }
    keeps
}

/// What Save writes of `cup`'s changes for the step: weighed beans are this
/// cup's only, and so is a yield that follows them.
#[must_use]
pub fn shot_to_save(cup: &CupState, weighed: bool) -> CupChanges {
    let mut changes = cup.changes;
    if weighed {
        changes.dose = None;
    }
    let shot = cup.recipe_shot.as_ref();
    shot.map_or(changes, |s| shot_keeps(s, &changes))
}

/// Why `value` can't be `field` of a shot, in words; `None` if it can.
#[must_use]
pub fn shot_dose_error(field: CupField, value: f32) -> Option<String> {
    let bounds = quick_control_bounds();
    let within = |min: f32, max: f32| value.is_finite() && value >= min && value <= max;
    match field {
        CupField::Dose if !within(bounds.dose_g.min, bounds.dose_g.max) => Some(format!(
            "The dose can be {} to {} g",
            num(bounds.dose_g.min, 1),
            num(bounds.dose_g.max, 1)
        )),
        CupField::Yield if !within(bounds.override_yield_g.min, cup_yield_max_g()) => {
            Some(format!(
                "The yield can be {} to {} g",
                num(bounds.override_yield_g.min, 1),
                num(cup_yield_max_g(), 1)
            ))
        }
        CupField::Ratio if !usable(value) => Some("The ratio must be more than 0".to_owned()),
        CupField::BrewTemp | CupField::Preinf if !value.is_finite() => {
            Some("That isn\u{2019}t a number".to_owned())
        }
        _ => None,
    }
}

/// The line's button that keeps or scales the yield.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotYieldAction {
    /// "Keep 36 g", or "Scale to 40 g".
    pub label: String,
    /// What it sets.
    pub keep_yield: bool,
}

/// The hot water that follows the shot.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotWaterFollows {
    /// "Hot water 120 g · 160 g in the cup".
    pub line: String,
    /// "3 × the shot is 270 g · limited to 250 g".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
}

/// A recipe's one shot on its card, for this cup.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeShotView {
    /// The Shot step: what a change names.
    pub step_id: String,
    /// This cup's dose, grams.
    pub dose_g: f32,
    /// This cup's yield, grams.
    pub yield_g: f32,
    /// The yield as it is set, for the sheet's `g | 1:x`.
    pub yield_target: YieldTarget,
    /// "→ 40 g 1:2", beside the stepper.
    pub result: String,
    /// The badge.
    pub from: CupDoseFrom,
    /// The dose, and the yield, differ from the recipe's: draw them changed.
    pub dose_changed: bool,
    pub yield_changed: bool,
    /// It can still change. Else show [`Self::locked_line`].
    pub open: bool,
    /// The dose stepper's range and step, grams.
    pub min_g: f32,
    pub max_g: f32,
    pub step_g: f32,
    /// "Yield follows: 40 g · 1:2", "Yield stays 36 g", "Weighed · Yield stays
    /// 36 g"; `None` with the recipe's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// Keep or scale the yield, while a changed dose makes them differ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_action: Option<ShotYieldAction>,
    /// "Back to 18 g", "Back to 17.8 g weighed": clears the typed dose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_label: Option<String>,
    /// The hot water that follows this shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<ShotWaterFollows>,
    /// "20 g → 40 g for this cup", once a changed one can't change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_line: Option<String>,
    /// The dose, and the row that opens the yield, for a screen reader:
    /// "Change shot dose, 18 grams", "Change shot yield, 36 grams".
    pub dose_label: String,
    pub yield_label: String,
}

/// What [`recipe_shot_view`] reads.
#[derive(Debug, Clone, Copy)]
pub struct ShotDoseInput<'a> {
    pub doc: &'a RecipeDoc,
    pub step_id: &'a str,
    /// The recipe for this cup, its water worked out.
    pub resolved: &'a ResolvedRecipe,
    /// The step's own values: [`settle_recipe_shot`]'s `own`.
    pub own: &'a CremaProfile,
    /// The shot this cup makes.
    pub cup: &'a ResolvedCup,
    /// This cup's changes, when they are this step's.
    pub shot: Option<&'a RecipeShotCup>,
    pub weighed: bool,
    /// The weigh a typed dose stands over, grams.
    pub weighed_g: Option<f32>,
    /// Grams the shot poured, once it did.
    pub poured_g: Option<f32>,
    pub open: bool,
    pub units: &'a ViewUnits,
}

/// The hot water behind the shot that follows it, and what it makes.
fn water_follows(input: &ShotDoseInput<'_>, shot_g: f32) -> Option<ShotWaterFollows> {
    let w = |g: f32| weight(g, &input.units.weight);
    let steps = || input.doc.steps.iter().zip(&input.resolved.steps);
    let behind = || steps().skip_while(|(s, _)| s.id != input.step_id).skip(1);
    let mut follows = 0.0;
    let mut limit = None;
    let mut waters = 0.0;
    for (step, r) in steps() {
        if let (StepKind::Water(_), Some((g, _))) = (&step.kind, r.water_pours()) {
            waters += g;
        }
    }
    for (step, r) in behind() {
        let StepKind::Water(water) = &step.kind else {
            continue;
        };
        let (WaterAmountKind::TimesShot(x), Some(asked), Some((g, clamp))) =
            (water.amount.amount, r.water_g, r.water_pours())
        else {
            continue;
        };
        follows += g;
        if let Some(clamp) = clamp {
            let how = match clamp {
                HotWaterClamp::Capped => "limited",
                HotWaterClamp::RaisedToMinimum => "raised",
            };
            limit = Some(format!(
                "{} \u{d7} the shot is {} \u{b7} {how} to {}",
                num(x, 1),
                w(asked),
                w(g)
            ));
        }
    }
    if follows <= 0.0 {
        return None;
    }
    // Milk, ice and a hand brew aren't weighed here: no total then.
    let all = input.doc.brew.is_none()
        && (input.doc.steps.iter()).all(|s| match &s.kind {
            StepKind::Shot(_) => true,
            StepKind::Water(w) => !matches!(w.amount.amount, WaterAmountKind::VolumeMl(_)),
            _ => false,
        });
    let water = format!("Hot water {}", w(follows));
    Some(ShotWaterFollows {
        line: if all {
            format!("{water} \u{b7} {} in the cup", w(shot_g + waters))
        } else {
            water
        },
        limit,
    })
}

/// The card's shot for this cup.
#[must_use]
pub fn recipe_shot_view(input: &ShotDoseInput<'_>) -> RecipeShotView {
    let w = |g: f32| weight(g, &input.units.weight);
    let (dose, out) = (input.cup.dose.value, input.cup.yield_g.value);
    let (own_dose, own_out) = (input.own.dose, own_yield(input.own));
    let (dose_changed, yield_changed) = (!same(dose, own_dose), !same(out, own_out));
    let typed = dose_changed && !input.weighed;
    let set = input.shot.is_some_and(|s| s.yield_set);
    let ratio = (usable(dose) && usable(out)).then(|| format!("1:{}", num(out / dose, 1)));
    let with_ratio = |sep: &str| match &ratio {
        Some(r) => format!("{}{sep}{r}", w(out)),
        None => w(out),
    };
    let line = (input.open && (dose_changed || yield_changed || input.weighed)).then(|| {
        let said = if set && yield_changed {
            format!("Yield {}", with_ratio(" \u{b7} "))
        } else if yield_changed {
            format!("Yield follows: {}", with_ratio(" \u{b7} "))
        } else {
            format!("Yield stays {}", w(out))
        };
        if input.weighed {
            format!("Weighed \u{b7} {said}")
        } else {
            said
        }
    });
    let yield_action = (input.open && dose_changed)
        .then(|| {
            let keeps = yield_changed && !set;
            let to = if keeps {
                own_out
            } else {
                scaled_yield(input.own, dose)?
            };
            let verb = if keeps { "Keep" } else { "Scale to" };
            (usable(to) && w(to) != w(out)).then(|| ShotYieldAction {
                label: format!("{verb} {}", w(to)),
                keep_yield: keeps,
            })
        })
        .flatten();
    let changed = dose_changed || yield_changed;
    let spoken = |g: f32| match input.units.weight.as_str() {
        "oz" => w(g).replace(" oz", " ounces"),
        _ => format!("{} grams", num(g, 1)),
    };
    let bounds = quick_control_bounds();
    RecipeShotView {
        step_id: input.step_id.to_owned(),
        dose_g: dose,
        yield_g: out,
        yield_target: input.cup.yield_target,
        result: format!("\u{2192} {}", with_ratio(" ")),
        from: if input.weighed {
            CupDoseFrom::Scale
        } else if typed {
            CupDoseFrom::Typed
        } else {
            CupDoseFrom::Recipe
        },
        dose_changed,
        yield_changed,
        open: input.open,
        min_g: bounds.dose_g.min,
        max_g: bounds.dose_g.max,
        step_g: SHOT_DOSE_STEP_G,
        line,
        yield_action,
        back_label: match input.weighed_g {
            _ if !input.open || input.weighed => None,
            Some(g) => Some(format!("Back to {} weighed", w(g))),
            None => typed.then(|| format!("Back to {}", w(own_dose))),
        },
        water: water_follows(input, input.poured_g.unwrap_or(out)),
        locked_line: (!input.open && changed)
            .then(|| format!("{} \u{2192} {} for this cup", w(dose), w(out))),
        dose_label: format!("Change shot dose, {}", spoken(dose)),
        yield_label: format!("Change shot yield, {}", spoken(out)),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettleInput {
    own: CremaProfile,
    state: CupState,
    events: Vec<crate::cup_end::CupEvent>,
}

/// [`settle_recipe_shot`] over JSON, for the conformance vectors: `{ own,
/// state, events }` in, each event applied and settled as the core does, the
/// [`CupState`] after out.
///
/// # Errors
/// On malformed input.
pub fn settle_recipe_shot_json(input_json: &str) -> Result<String, String> {
    let mut input: SettleInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    for event in &input.events {
        input.state.apply(event);
        let weigh = input.state.dose_reading;
        settle_recipe_shot(&input.own, &mut input.state, weigh);
    }
    serde_json::to_string(&input.state).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "recipe_shot_cup_tests.rs"]
mod tests;
