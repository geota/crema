//! This cup's dose for a hand brew (#1215, `planning/designs/brew-dose`): the
//! dose a run or a ready card holds, the words both shells show for it, and
//! the edits that make it the recipe's.
//!
//! A typed dose keeps the recipe's ratio, in grams and ratio recipes alike,
//! unless the person keeps the water. A weighed one follows the recipe's own
//! mode. [`resolve_steps`] does the arithmetic; nothing here repeats it.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::container::Target;
use crate::cup_lines::{num, weight};
use crate::recipe::{HandWaterTarget, RecipeDoc, StepGroup, StepKind};
use crate::recipe_edit::{BrewChange, RecipeEditOp, StepField};
use crate::recipe_rules::{CupDoseFrom, ResolveCup, ResolvedRecipe, resolve_steps};
use crate::recipe_view::ViewUnits;
use crate::yield_target::YieldTarget;

/// The smallest and largest dose a hand brew takes, grams: the recipe
/// editor's range.
pub const BREW_DOSE_MIN_G: f32 = 1.0;
/// See [`BREW_DOSE_MIN_G`].
pub const BREW_DOSE_MAX_G: f32 = 200.0;
/// What − and + move it by, grams.
pub const BREW_DOSE_STEP_G: f32 = 0.5;

/// Why a typed dose is refused once the hand steps have begun.
pub const BREW_DOSE_LOCKED: &str = "The brew has started, so its coffee can\u{2019}t change now";
/// Why a typed dose for a recipe that isn't on Brew any more is refused.
pub const BREW_DOSE_OTHER_RECIPE: &str = "Another recipe is picked now";

/// This cup's dose for a hand brew, when it isn't just the recipe's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewDose {
    pub g: f32,
    /// [`CupDoseFrom::Scale`] or [`CupDoseFrom::Typed`].
    pub from: CupDoseFrom,
    /// "Keep 250 g": the recipe's water with a typed dose.
    pub keep_water: bool,
    /// The weigh a typed dose stands over.
    pub weighed_g: Option<f32>,
    /// Save made a typed dose the recipe's.
    pub saved: bool,
}

impl BrewDose {
    /// `g` grams off the scale.
    #[must_use]
    pub const fn weighed(g: f32) -> Self {
        Self {
            g,
            from: CupDoseFrom::Scale,
            keep_water: false,
            weighed_g: None,
            saved: false,
        }
    }

    /// `cup`'s, if the person typed it.
    #[must_use]
    pub(crate) fn typed_in(cup: &ResolveCup) -> Option<Self> {
        let g = cup.dose_g.filter(|_| cup.dose_from == CupDoseFrom::Typed)?;
        Some(Self {
            g,
            from: cup.dose_from,
            keep_water: cup.keep_water,
            weighed_g: cup.weighed_g,
            saved: cup.dose_saved,
        })
    }

    /// `dose` as `cup`'s; `None` = the recipe's.
    pub fn put(dose: Option<Self>, cup: &mut ResolveCup) {
        cup.dose_g = dose.map(|d| d.g);
        cup.dose_from = dose.map_or(CupDoseFrom::Recipe, |d| d.from);
        cup.keep_water = dose.is_some_and(|d| d.keep_water);
        cup.weighed_g = dose.and_then(|d| d.weighed_g);
        cup.dose_saved = dose.is_some_and(|d| d.saved);
    }
}

/// `g` as a dose a person may type: in range, to a tenth.
#[must_use]
pub fn typed_brew_dose(g: f32) -> Option<f32> {
    let g = (g * 10.0).round() / 10.0;
    (BREW_DOSE_MIN_G..=BREW_DOSE_MAX_G)
        .contains(&g)
        .then_some(g)
}

/// The hand brew's first step: until it begins, its dose can be typed. Unlike
/// a weigh ([`crate::recipe_brew_dose_step`]), a typed number says whose it
/// is, so a Shot step may come first.
#[must_use]
pub fn recipe_brew_step(doc: &RecipeDoc) -> Option<usize> {
    let brew = doc.brew.as_ref()?;
    if matches!(brew.water.target, HandWaterTarget::VolumeMl(_)) {
        // Nothing here has a weight to follow the dose.
        return None;
    }
    doc.steps.iter().position(|s| s.group() == StepGroup::Hand)
}

/// The line's button that keeps or scales the water.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewWaterAction {
    /// "Keep 250 g", or "Scale to 333 g".
    pub label: String,
    /// What it sets.
    pub keep_water: bool,
}

/// The dose stepper on a recipe's card, or its line on the runner.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewDoseView {
    /// "Dose", or "Pour-over dose" when the recipe has a shot too.
    pub label: String,
    /// Grams.
    pub g: f32,
    /// The water it makes, grams.
    pub water_g: f32,
    /// The badge.
    pub from: CupDoseFrom,
    /// It can still change: show the stepper. Else show [`Self::locked_line`].
    pub open: bool,
    /// The stepper's range and step, grams.
    pub min_g: f32,
    pub max_g: f32,
    pub step_g: f32,
    /// "Water follows: 333 g · 1:16.7"; `None` with the recipe's dose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// Keep or scale the water, for a typed dose that changes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_action: Option<BrewWaterAction>,
    /// "Back to 15 g", "Back to 16.2 g weighed": ends the typed dose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_label: Option<String>,
    /// "Coffee 20 g · typed for this cup", once it can't change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_line: Option<String>,
}

/// What the dose is called: the hand brew's by name beside a shot's.
#[must_use]
pub fn brew_dose_label(doc: &RecipeDoc) -> &'static str {
    let shot = doc
        .steps
        .iter()
        .any(|s| matches!(s.kind, StepKind::Shot(_)));
    match doc.brew.as_ref().map(|b| b.method.as_str()) {
        Some("pourover") if shot => "Pour-over dose",
        _ if shot => "Hand brew dose",
        _ => "Dose",
    }
}

/// The dose of `doc`'s hand brew as `cup` has it; `None` without one.
#[must_use]
pub fn brew_dose_view(
    doc: &RecipeDoc,
    resolved: &ResolvedRecipe,
    cup: &ResolveCup,
    open: bool,
    units: &ViewUnits,
) -> Option<BrewDoseView> {
    recipe_brew_step(doc)?;
    let brew = resolved.brew.as_ref()?;
    let w = |g: f32| weight(g, &units.weight);
    // Saved, it is the recipe's own: nothing to go back to.
    let from = if cup.dose_saved {
        CupDoseFrom::Recipe
    } else {
        brew.dose_from
    };
    let own = from == CupDoseFrom::Recipe;
    let typed = from == CupDoseFrom::Typed;
    // Only a grams recipe with a weighed dose, or a kept one, stays.
    let follows = if typed {
        !cup.keep_water
    } else {
        brew.ratio.is_some()
    };
    // Followed, it is the recipe's own, whatever the water was rounded to.
    let own_ratio = match doc.brew.as_ref()?.water.target {
        HandWaterTarget::Mass(YieldTarget::Grams(g)) => g / doc.brew.as_ref()?.dose_g,
        HandWaterTarget::Mass(YieldTarget::Ratio(r)) => r,
        HandWaterTarget::VolumeMl(_) => return None,
    };
    let ratio = if follows {
        own_ratio
    } else {
        brew.water_g / brew.dose_g
    };
    let line = format!(
        "Water {} {} \u{b7} 1:{}",
        if follows { "follows:" } else { "stays" },
        w(brew.water_g),
        num(ratio, 1),
    );
    let water_action = (open && typed)
        .then(|| {
            let other = ResolveCup {
                keep_water: !cup.keep_water,
                ..cup.clone()
            };
            let g = resolve_steps(doc, &other).brew?.water_g;
            let label = if cup.keep_water {
                format!("Scale to {}", w(g))
            } else {
                format!("Keep {}", w(g))
            };
            (w(g) != w(brew.water_g)).then_some(BrewWaterAction {
                label,
                keep_water: !cup.keep_water,
            })
        })
        .flatten();
    let recipe_g = doc.brew.as_ref()?.dose_g;
    let back_label = (open && typed).then(|| match cup.weighed_g {
        Some(g) => format!("Back to {} weighed", w(g)),
        None => format!("Back to {}", w(recipe_g)),
    });
    let source = if typed { "typed" } else { "weighed" };
    Some(BrewDoseView {
        label: brew_dose_label(doc).to_owned(),
        g: brew.dose_g,
        water_g: brew.water_g,
        from,
        open,
        min_g: BREW_DOSE_MIN_G,
        max_g: BREW_DOSE_MAX_G,
        step_g: BREW_DOSE_STEP_G,
        line: (!own).then_some(line),
        water_action,
        back_label,
        locked_line: (!open && !own)
            .then(|| format!("Coffee {} \u{b7} {source} for this cup", w(brew.dose_g))),
    })
}

/// The edits that make `dose_g` `doc`'s own, so its next cup is this one: the
/// water and the Bloom and Pour targets follow it, or with `keep_water` stay.
#[must_use]
pub fn brew_dose_edits(doc: &RecipeDoc, dose_g: f32, keep_water: bool) -> Vec<RecipeEditOp> {
    let brew = |change| RecipeEditOp::SetBrew { change };
    let mut ops = vec![brew(BrewChange::DoseG { g: dose_g })];
    let cup = ResolveCup {
        dose_g: Some(dose_g),
        dose_from: CupDoseFrom::Typed,
        keep_water,
        ..ResolveCup::default()
    };
    let resolved = resolve_steps(doc, &cup);
    let (Some(own), Some(this)) = (&doc.brew, &resolved.brew) else {
        return ops;
    };
    let water = match own.water.target {
        HandWaterTarget::Mass(YieldTarget::Grams(g)) => {
            (this.water_g.to_bits() != g.to_bits()).then_some(YieldTarget::Grams(this.water_g))
        }
        HandWaterTarget::Mass(YieldTarget::Ratio(_)) if keep_water => {
            Some(YieldTarget::Ratio(this.water_g / dose_g))
        }
        _ => None,
    };
    ops.extend(water.map(|water| brew(BrewChange::Water { water })));
    if keep_water {
        return ops;
    }
    for (step, r) in doc.steps.iter().zip(resolved.steps) {
        if let StepKind::Manual(m) = &step.kind
            && let Some(stored) = &m.target
            && let Some(t) = r.target.filter(|t| t.scaled)
        {
            ops.push(RecipeEditOp::SetStepField {
                id: r.id,
                field: StepField::Target {
                    target: Some(Target {
                        g: t.g,
                        ..stored.target
                    }),
                },
            });
        }
    }
    ops
}

#[cfg(test)]
#[path = "brew_dose_tests.rs"]
mod tests;
