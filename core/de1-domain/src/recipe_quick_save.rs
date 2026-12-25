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
    /// This cup's one-offs, and the Shot step they went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<(String, CupChanges)>,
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

/// `changes` as a Shot step's fields.
fn shot_fields(changes: &CupChanges, profile: &CremaProfile) -> Vec<StepField> {
    // The step keeps an offset; the dial's tenths, without what the
    // subtraction adds.
    let offset = |c: f32| ((c - brew_temp_anchor(profile)) * 100.0).round() / 100.0;
    [
        changes.dose.map(|g| StepField::ShotDoseG { g: Some(g) }),
        changes.yield_target().map(|target| StepField::ShotYield {
            yield_target: Some(target),
        }),
        changes
            .brew_temp
            .map(|c| StepField::TempOffsetC { c: Some(offset(c)) }),
        changes.preinf.map(|s| StepField::PreinfS { s: Some(s) }),
    ]
    .into_iter()
    .flatten()
    .collect()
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
    let mut ops = Vec::new();
    let mut put = |id: &str, field| {
        ops.push(RecipeEditOp::SetStepField {
            id: id.to_owned(),
            field,
        });
    };
    if let Some(shot) = shot
        && let Some(StepKind::Shot(had)) = step(run.doc(), shot.step_id)
        && let Some(StepKind::Shot(now)) = step(stored, shot.step_id)
        && same_profile(&had, &now)
        && !shot.changes.is_empty()
    {
        for field in shot_fields(&shot.changes, shot.profile) {
            put(shot.step_id, field);
        }
        cup.shot = Some((shot.step_id.to_owned(), shot.changes));
    }
    for (id, set) in run.steam_set() {
        let (Some(StepKind::Steam(had)), Some(StepKind::Steam(now))) =
            (step(run.doc(), id), step(stored, id))
        else {
            continue;
        };
        let field = match set {
            SteamSetTo::MilkG(g) if had.milk_g.is_some() && now.milk_g.is_some() => {
                StepField::MilkG { g: Some(g) }
            }
            SteamSetTo::SteamS(s) if had.milk_g.is_none() && now.milk_g.is_none() => {
                StepField::SteamS { s: Some(s) }
            }
            _ => continue,
        };
        put(id, field);
        cup.steam.push(SavedSteam {
            step_id: id.to_owned(),
            set,
        });
    }
    if ops.is_empty() {
        return None;
    }
    let edit = recipe_edits(
        stored.clone(),
        ops,
        &RecipeFacts::default(),
        &ViewUnits::default(),
    );
    if edit.refused.is_some() {
        return None;
    }
    let json = |doc: &RecipeDoc| serde_json::to_value(doc).ok();
    let doc = json(&edit.doc)?;
    let changed = recipe_dirty(json(stored)?, doc.clone());
    if !changed && cup.shot.is_none() {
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
