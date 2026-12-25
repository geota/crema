//! Where Brew's Save puts this cup's values while a recipe is armed
//! (settings-layering §2.9, #1390): on the recipe's own steps.
//!
//! Each value goes to the step it was set on, and nowhere else. Dose, yield,
//! temperature and pre-infusion are the prepared Shot step's: this cup's
//! one-offs end when another step is prepared. A Steam step holds what it was
//! set to itself: grams on a step by milk, seconds on a timed one. Seconds
//! set on a step by milk stay this cup's. The step has no place for them: its
//! milk gives its time, so they would do nothing next time.
//!
//! A step the stored recipe no longer has, or has with another profile, takes
//! nothing.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::brew_builtin::is_builtin_recipe;
use crate::crema_profile::CremaProfile;
use crate::effective_profile::{CupChanges, brew_temp_anchor};
use crate::recipe::{ProfileChoice, RecipeDoc, ShotStep, StepKind};
use crate::recipe_edit::{RecipeEditOp, StepField, recipe_dirty, recipe_edits};
use crate::recipe_run::RecipeRun;
use crate::recipe_validate::RecipeFacts;
use crate::recipe_view::ViewUnits;
use crate::steam_input::SteamSetTo;
use crate::yield_target::YieldTarget;

/// The armed recipe as Save writes it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveRecipe {
    /// Its library id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The recipe with this cup's values in it: what Save stores.
    #[typeshare(serialized_as = "Json")]
    pub doc: Value,
    /// It differs from the stored one; else there is nothing to write.
    pub changed: bool,
    /// What the core is told once it is stored, and once it is undone: a
    /// [`RecipeCupSave`], passed back as it is.
    #[typeshare(serialized_as = "Json")]
    pub cup: Value,
}

/// What a Save wrote from the cup of `run_id`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeCupSave {
    pub run_id: String,
    /// The values, on their steps.
    pub wrote: Vec<RecipeEditOp>,
    /// What the run had there before.
    pub back: Vec<RecipeEditOp>,
    /// The Shot step this cup's one-offs went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_step: Option<String>,
    /// The Steam steps set for this cup.
    pub steam: Vec<SavedSteam>,
}

/// A Steam step's value that a Save wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSteam {
    pub step_id: String,
    pub set: SteamSetTo,
}

/// This cup's one-offs on a Shot step, and the profile it runs.
#[derive(Debug, Clone, Copy)]
pub struct ShotOneOffs<'a> {
    pub step_id: &'a str,
    pub changes: CupChanges,
    pub profile: &'a CremaProfile,
}

fn same_profile(a: &ShotStep, b: &ShotStep) -> bool {
    use ProfileChoice as P;
    match (&a.profile, &b.profile) {
        (P::Profile { id: a, .. }, P::Profile { id: b, .. }) => a == b,
        (P::BeanProfile { .. }, P::BeanProfile { .. }) => true,
        _ => false,
    }
}

/// `changes` as a Shot step's fields, with `had`'s value of each.
fn shot_fields(
    changes: &CupChanges,
    had: &ShotStep,
    profile: &CremaProfile,
) -> Vec<(StepField, StepField)> {
    let mut out = Vec::new();
    if changes.dose.is_some() {
        out.push((
            StepField::ShotDoseG { g: changes.dose },
            StepField::ShotDoseG { g: had.dose_g },
        ));
    }
    let set = changes
        .yield_g
        .map(YieldTarget::Grams)
        .or(changes.ratio.map(YieldTarget::Ratio));
    if set.is_some() {
        out.push((
            StepField::ShotYield { yield_target: set },
            StepField::ShotYield {
                yield_target: had.yield_target.as_ref().map(|y| y.target),
            },
        ));
    }
    if let Some(c) = changes.brew_temp {
        // The step keeps an offset; the dial's tenths, without what the
        // subtraction adds.
        let offset = ((c - brew_temp_anchor(profile)) * 100.0).round() / 100.0;
        out.push((
            StepField::TempOffsetC { c: Some(offset) },
            StepField::TempOffsetC {
                c: had.temp_offset_c,
            },
        ));
    }
    if changes.preinf.is_some() {
        out.push((
            StepField::PreinfS { s: changes.preinf },
            StepField::PreinfS { s: had.preinf_s },
        ));
    }
    out
}

/// What Save writes to `stored`, the recipe `run` runs, as it is in the
/// library now. `None` when this cup has nothing for it, or it is a built-in:
/// Save then does what it does with no recipe armed.
#[must_use]
pub fn recipe_quick_save(
    stored: &RecipeDoc,
    run: &RecipeRun,
    shot: Option<&ShotOneOffs<'_>>,
) -> Option<QuickSaveRecipe> {
    if stored.id != run.doc().id || is_builtin_recipe(&stored.id) {
        return None;
    }
    let step = |doc: &RecipeDoc, id: &str| {
        let found = doc.steps.iter().find(|s| s.id == id);
        found.map(|s| s.kind.clone())
    };
    let mut cup = RecipeCupSave {
        run_id: run.run_id().to_owned(),
        ..RecipeCupSave::default()
    };
    let mut put = |id: &str, fields: Vec<(StepField, StepField)>| {
        for (to, had) in fields {
            let op = |field| RecipeEditOp::SetStepField {
                id: id.to_owned(),
                field,
            };
            cup.wrote.push(op(to));
            cup.back.push(op(had));
        }
    };
    let mut shot_step = None;
    if let Some(shot) = shot
        && let Some(StepKind::Shot(had)) = step(run.cup_doc(), shot.step_id)
        && let Some(StepKind::Shot(now)) = step(stored, shot.step_id)
        && same_profile(&had, &now)
    {
        let fields = shot_fields(&shot.changes, &had, shot.profile);
        if !fields.is_empty() {
            shot_step = Some(shot.step_id.to_owned());
            put(shot.step_id, fields);
        }
    }
    let mut steam = Vec::new();
    for (id, set) in run.steam_set() {
        let (Some(StepKind::Steam(had)), Some(StepKind::Steam(now))) =
            (step(run.cup_doc(), id), step(stored, id))
        else {
            continue;
        };
        let fields = match set {
            SteamSetTo::MilkG(g) if had.milk_g.is_some() && now.milk_g.is_some() => (
                StepField::MilkG { g: Some(g) },
                StepField::MilkG { g: had.milk_g },
            ),
            SteamSetTo::SteamS(s) if had.milk_g.is_none() && now.milk_g.is_none() => (
                StepField::SteamS { s: Some(s) },
                StepField::SteamS { s: had.steam_s },
            ),
            _ => continue,
        };
        put(id, vec![fields]);
        steam.push(SavedSteam {
            step_id: id.to_owned(),
            set,
        });
    }
    if cup.wrote.is_empty() {
        return None;
    }
    cup.shot_step = shot_step;
    cup.steam = steam;
    let edit = recipe_edits(
        stored.clone(),
        cup.wrote.clone(),
        &RecipeFacts::default(),
        &ViewUnits::default(),
    );
    if edit.refused.is_some() {
        return None;
    }
    let json = |doc: &RecipeDoc| serde_json::to_value(doc).ok();
    let doc = json(&edit.doc)?;
    let changed = recipe_dirty(json(stored)?, doc.clone());
    if !changed && cup.shot_step.is_none() {
        // The dials have no step here: they are still the profile's.
        return None;
    }
    Some(QuickSaveRecipe {
        id: stored.id.clone(),
        name: stored.name.trim().to_owned(),
        doc,
        changed,
        cup: serde_json::to_value(&cup).ok()?,
    })
}
