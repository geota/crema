//! A recipe pick's grinder settings (#861, recipes-unified §2.2 and §3.5,
//! owner decision X58).
//!
//! A recipe keeps settings per grinder **model** (a catalogue id). When a
//! person picks the recipe, the entry for the active grinder's model wins
//! over the bag's settings, field by field
//! ([`resolve_grinder_settings`]), and the result is one
//! [`GrinderApplyTarget`] for the core's apply queue. A bag pick keeps
//! sending the bag's own settings, also while a recipe is selected.
//!
//! **One pick, one submission.** The caller passes the bag and the grinder
//! as they are *after* the pick, and hands every answer, also one with no
//! target, to the queue (`CremaCore::grinder_pick_recipe`): that cancels
//! what the pick before left waiting. A pick that also changes the bag must
//! not submit the bag selection's own settings
//! (`BagSelection::grinder_apply`) as well.
//!
//! **No target for** a recipe with no settings for the active grinder's
//! model, a model Crema can't set, no active grinder, or a pick nobody made
//! ([`PickOrigin::Headless`]). A paired remote's pick is a person's: the hub
//! sets its grinder.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::bag_grind::{grind_family, saved_grind};
use crate::bean::Bean;
use crate::grinder::{Grinder, active_grinder};
use crate::grinder_catalogue::catalogue_entry;
use crate::grinder_settings::{
    GrinderApplyTarget, GrinderSyncSettings, coerce_grinder_settings, grinder_settable_for,
    grinder_settings_well_formed, resolve_grinder_settings,
};
use crate::recipe::RecipeDoc;
use crate::recipe_pick::PickOrigin;

/// What [`recipe_grinder_apply`] reads besides the recipe.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeGrinderInput {
    /// The recipe picked, as stored.
    doc: Value,
    /// Who picked it: required, as for the pick gate.
    pub origin: PickOrigin,
    /// The bag on Brew after the pick.
    #[serde(default)]
    pub bag: Option<Bean>,
    /// The grinder records.
    pub grinders: Vec<Grinder>,
    /// The active grinder after the pick.
    #[serde(default)]
    pub active_grinder_id: Option<String>,
}

/// What a recipe pick does to the grinder: at most one of the three is set.
/// None: the recipe has no grinder settings, so there is nothing to say.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeGrinderPick {
    /// What to send.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<GrinderApplyTarget>,
    /// Its settings are for this grinder model (its name), not for the
    /// active grinder: nothing is sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_model: Option<String>,
    /// Its settings for the active grinder's model (this name) have a value
    /// Crema can't read, such as a negative speed (an imported file): none
    /// of them is sent, rather than the rest filled in from the bag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<String>,
}

/// Whether a person picked it.
fn picked_by_a_person(origin: &PickOrigin) -> bool {
    match origin {
        PickOrigin::Picker
        | PickOrigin::Favourite
        | PickOrigin::MakeAgain
        | PickOrigin::SaveAsNew
        | PickOrigin::BeansSetActive
        | PickOrigin::ProfilesLoad
        | PickOrigin::Relay(_) => true,
        PickOrigin::Headless(_) => false,
    }
}

/// What picking a recipe does to the grinder (see the module docs).
#[must_use]
pub fn recipe_grinder_apply(doc: &RecipeDoc, input: &RecipeGrinderInput) -> RecipeGrinderPick {
    let none = RecipeGrinderPick::default();
    if !picked_by_a_person(&input.origin) {
        return none;
    }
    let settable = |model: &str| grinder_settable_for(Some(model)).is_some();
    let grinder = active_grinder(&input.grinders, input.active_grinder_id.as_deref());
    let model = grinder.and_then(|g| g.preset_id.as_deref());
    if let Some(model) = model.filter(|m| settable(m))
        && doc.grinder_settings.iter().any(|g| {
            g.grinder_model == model
                && !grinder_settings_well_formed(&Value::Object(g.settings.clone()))
        })
    {
        return RecipeGrinderPick {
            unreadable: catalogue_entry(model).map(|g| g.name()),
            ..none
        };
    }
    let held: Vec<(&str, GrinderSyncSettings)> = doc
        .grinder_settings
        .iter()
        .filter_map(|g| {
            let settings = coerce_grinder_settings(&Value::Object(g.settings.clone()))
                .filter(|s| !s.is_empty())?;
            Some((g.grinder_model.as_str(), settings))
        })
        .collect();
    let Some(shown) = held.iter().find(|(m, _)| settable(m)) else {
        return none;
    };
    let ours = grinder.and_then(|g| {
        let model = g.preset_id.as_deref()?;
        let (_, settings) = held.iter().find(|(m, _)| *m == model && settable(m))?;
        Some((g, model, settings))
    });
    let Some((grinder, model, recipe)) = ours else {
        return RecipeGrinderPick {
            other_model: catalogue_entry(shown.0).map(|g| g.name()),
            ..none
        };
    };
    let family = doc
        .brew
        .as_ref()
        .and_then(|b| grind_family(Some(&b.method)));
    let bag = input.bag.as_ref().and_then(|bag| {
        let settings = saved_grind(bag, &grinder.id, family.as_deref())?
            .settings
            .as_ref()?;
        Some((bag.id.as_str(), settings))
    });
    let alone = resolve_grinder_settings(Some(recipe), None);
    let settings = resolve_grinder_settings(Some(recipe), bag.map(|(_, s)| s));
    RecipeGrinderPick {
        target: Some(GrinderApplyTarget {
            // Only a bag that fills something in binds the target to it.
            bean_id: bag
                .filter(|_| settings != alone)
                .map(|(id, _)| id.to_owned())
                .unwrap_or_default(),
            grinder_id: grinder.id.clone(),
            grinder_name: grinder.name.clone(),
            family,
            recipe_id: Some(doc.id.clone()),
            model: Some(model.to_owned()),
            settings,
        }),
        other_model: None,
        unreadable: None,
    }
}

/// [`recipe_grinder_apply`] over JSON: a [`RecipeGrinderInput`] in, a
/// [`RecipeGrinderPick`] out.
///
/// # Errors
/// The error string on a malformed input or a recipe this build can't read.
pub fn recipe_grinder_apply_json(input_json: &str) -> Result<String, String> {
    let input: RecipeGrinderInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc.clone()).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_grinder_apply(&doc, &input)).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "recipe_grinder_tests.rs"]
mod tests;
