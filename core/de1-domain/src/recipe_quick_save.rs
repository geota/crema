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
use crate::brew_dose::{BrewDose, brew_dose_edits};
use crate::crema_profile::CremaProfile;
use crate::effective_profile::{CupChanges, brew_temp_anchor};
use crate::recipe::{ProfileChoice, RecipeDoc, ShotStep, StepKind};
use crate::recipe_edit::{RecipeEditOp, StepField, recipe_dirty, recipe_edits};
use crate::recipe_rules::CupDoseFrom;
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
    /// The stored one is a built-in: Save asks for a name and stores
    /// [`Self::doc`] as the person's own copy (#1215).
    pub copy: bool,
    /// It is a built-in with a Shot (#1488), or a recipe with one Shot (#1494):
    /// "Save to profile instead…" isn't offered, and nothing here writes the
    /// profile. Absent is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_only: Option<bool>,
    /// A copy, and this drink isn't finished: the copy is stored, and Brew
    /// stays on the drink. Absent is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_run: Option<bool>,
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
    #[serde(default)]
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
    /// The yield is a ratio recipe's own grams, kept with another dose
    /// ("Keep 36 g"): it is stored as the ratio that gives them.
    pub as_ratio: bool,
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
fn shot_fields(shot: &ShotOneOffs<'_>) -> Vec<StepField> {
    let (changes, profile) = (&shot.changes, shot.profile);
    let ratio = match (changes.yield_g, changes.dose) {
        (Some(g), Some(d)) if shot.as_ratio && d > 0.0 => Some(YieldTarget::Ratio(g / d)),
        _ => None,
    };
    // The step keeps an offset; the dial's tenths, without what the
    // subtraction adds.
    let offset = |c: f32| ((c - brew_temp_anchor(profile)) * 100.0).round() / 100.0;
    [
        changes.dose.map(|g| StepField::ShotDoseG { g: Some(g) }),
        ratio
            .or(changes.yield_target())
            .map(|target| StepField::ShotYield {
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

/// What Save writes to `stored`, the recipe picked on Brew, as it is in the
/// library now. `run` is its run, if one is armed; `brew` the dose typed for
/// its hand brew. `None` when this cup has nothing for it: Save then does what
/// it does with no recipe armed. A built-in's is a copy, which needs no run:
/// `shot` is then this cup's values on the profile its Shot would run.
#[must_use]
pub fn recipe_quick_save(
    stored: &RecipeDoc,
    run: Option<&RecipeRun>,
    shot: Option<&ShotOneOffs<'_>>,
    brew: Option<&BrewDose>,
) -> Option<QuickSaveRecipe> {
    let copy = is_builtin_recipe(&stored.id);
    // A built-in's copy is of the drink this cup runs: its Shot stays on the
    // profile the run took, whatever the bag links since (#1488).
    let stored = match (run, shot) {
        (Some(run), Some(_)) if copy && run.doc().id == stored.id => run.doc(),
        _ => stored,
    };
    let brew = brew.filter(|b| b.from == CupDoseFrom::Typed && !b.saved && stored.brew.is_some());
    let run = run.filter(|r| r.doc().id == stored.id);
    let step = |doc: &RecipeDoc, id: &str| {
        let found = doc.steps.iter().find(|s| s.id == id);
        found.map(|s| s.kind.clone())
    };
    let mut cup = RecipeCupSave {
        run_id: run.map(|r| r.run_id().to_owned()).unwrap_or_default(),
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
        && let Some(ran) = run.map(RecipeRun::doc).or(Some(stored))
        && let Some(StepKind::Shot(had)) = step(ran, shot.step_id)
        && let Some(StepKind::Shot(now)) = step(stored, shot.step_id)
        && same_profile(&had, &now)
        && !shot.changes.is_empty()
    {
        for field in shot_fields(shot) {
            put(shot.step_id, field);
        }
        cup.shot = Some((shot.step_id.to_owned(), shot.changes));
    }
    for (doc, (id, set)) in run.iter().flat_map(|r| r.steam_set().map(|s| (r.doc(), s))) {
        let (Some(StepKind::Steam(had)), Some(StepKind::Steam(now))) =
            (step(doc, id), step(stored, id))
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
    if let Some(brew) = brew {
        ops.extend(brew_dose_edits(stored, brew.g, brew.keep_water));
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
        copy,
        recipe_only: None,
        keep_run: None,
        cup: serde_json::to_value(&cup).ok()?,
    })
}
