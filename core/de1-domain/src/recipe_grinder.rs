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
//! **One pick, one set.** The caller passes the bag and the grinder as they
//! are *after* the pick. A pick that also changes the bag sends this target
//! and not the bag selection's own (`BagSelection::grinder_apply`); with no
//! target here, the bag selection's own goes.
//!
//! **Nothing for** a recipe with no settings for the active grinder's model,
//! a model Crema can't set, no active grinder, or a pick nobody made on this
//! device ([`PickOrigin::Headless`], [`PickOrigin::Relay`]).

use serde::Deserialize;
use serde_json::Value;

use crate::bag_grind::{grind_family, saved_grind};
use crate::bean::Bean;
use crate::grinder::{Grinder, active_grinder};
use crate::grinder_settings::{
    GrinderApplyTarget, coerce_grinder_settings, grinder_settable_for, resolve_grinder_settings,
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

/// Whether a person picked it on this device. A remote's pick isn't one yet:
/// its hub sends nothing to the grinder.
fn picked_here(origin: &PickOrigin) -> bool {
    match origin {
        PickOrigin::Picker
        | PickOrigin::Favourite
        | PickOrigin::MakeAgain
        | PickOrigin::SaveAsNew
        | PickOrigin::BeansSetActive
        | PickOrigin::ProfilesLoad => true,
        PickOrigin::Relay(_) | PickOrigin::Headless(_) => false,
    }
}

/// The grinder settings picking a recipe sends, or `None` when it sends none
/// (see the module docs).
#[must_use]
pub fn recipe_grinder_apply(
    doc: &RecipeDoc,
    input: &RecipeGrinderInput,
) -> Option<GrinderApplyTarget> {
    if !picked_here(&input.origin) {
        return None;
    }
    let grinder = active_grinder(&input.grinders, input.active_grinder_id.as_deref())?;
    let model = grinder.preset_id.as_deref()?;
    grinder_settable_for(Some(model))?;
    let recipe = doc
        .grinder_settings
        .iter()
        .find(|g| g.grinder_model == model)
        .and_then(|g| coerce_grinder_settings(&Value::Object(g.settings.clone())))
        .filter(|s| !s.is_empty())?;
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
    let alone = resolve_grinder_settings(Some(&recipe), None);
    let settings = resolve_grinder_settings(Some(&recipe), bag.map(|(_, s)| s));
    Some(GrinderApplyTarget {
        // Only a bag that fills something in binds the target to it.
        bean_id: bag
            .filter(|_| settings != alone)
            .map(|(id, _)| id.to_owned())
            .unwrap_or_default(),
        grinder_id: grinder.id.clone(),
        grinder_name: grinder.name.clone(),
        family,
        recipe_id: Some(doc.id.clone()),
        settings,
    })
}

/// [`recipe_grinder_apply`] over JSON: a [`RecipeGrinderInput`] in, a
/// [`GrinderApplyTarget`] or `null` out.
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
