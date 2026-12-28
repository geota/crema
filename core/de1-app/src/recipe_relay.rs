//! A hub's recipes for its remotes (recipes-unified §7.1): the config
//! snapshot's recipe fields, and a remote's `setActiveRecipe`. The wire views
//! and the remote's reader are [`de1_domain::recipe_relay`].
use std::sync::Arc;

use de1_domain::recipe_pick::{PickOrigin, PickRequest, PickTarget, PickVerdict};
use de1_domain::{
    RECIPE_FIELDS_MAX_BYTES, RecipeDoc, RecipeRelayFields, RecipeRun, RecipeSaveTarget,
    RecipeStatus, RelayRecipePick, needs_de1, recipe_hub_menu, recipe_relay_refusal, recipe_status,
    relayed_run_view,
};
use serde::Deserialize;
use serde_json::Value;

use crate::CremaCore;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FieldsInput {
    records: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PickInput {
    id: String,
    /// The remote's relay token.
    remote: String,
    /// This hub's name, for a refusal the remote shows.
    hub: String,
    records: Vec<Value>,
}

impl CremaCore {
    /// The snapshot's recipe fields: the hub's menu from its stored recipe
    /// `records`, and the run, the last run and the lock from this core's own
    /// state. Equal between two calls unless something a remote shows
    /// changed.
    ///
    /// A run of a recipe that doesn't use the DE1 stays here (O1); its lock
    /// goes out, so a remote knows why it can't pick. Never more than
    /// [`RECIPE_FIELDS_MAX_BYTES`].
    pub fn recipe_relay_fields(&mut self, records: &[Value]) -> RecipeRelayFields {
        let shown = self
            .user_session
            .recipe_run
            .as_ref()
            .is_some_and(|run| needs_de1(run.doc()));
        let recipe_run = self
            .recipe_run_view()
            .filter(|_| shown)
            .map(|view| relayed_run_view(view, self.user_session.recipe_relayed_run.as_ref()));
        self.user_session.recipe_relayed_run.clone_from(&recipe_run);
        let last_run = self
            .user_session
            .recipe_run
            .as_ref()
            .and_then(RecipeRun::last_run)
            .or_else(|| self.user_session.recipe_last_run.clone());
        RecipeRelayFields {
            recipe_menu: Some(recipe_hub_menu(records)),
            recipe_run,
            last_run: last_run.map(Arc::unwrap_or_clone),
            pick_lock: self.pick_lock(),
            recipe_save: self.recipe_save_target(records),
            water_pour: self.relayed_water_pour(),
        }
        .fitted(RECIPE_FIELDS_MAX_BYTES)
    }

    /// The armed recipe, else the picked one, while this cup has values of its
    /// steps: the one the hub's own Save would write.
    fn recipe_save_target(&self, records: &[Value]) -> Option<RecipeSaveTarget> {
        let run = self.user_session.recipe_run.as_ref();
        let save = [
            run.map(RecipeRun::doc),
            self.recipe_picked.as_ref().map(|p| &p.doc),
        ]
        .into_iter()
        .flatten()
        .find_map(|doc| {
            if de1_domain::is_builtin_recipe(&doc.id) {
                // The hub's rows are the stored ones: a built-in isn't there.
                return self.recipe_quick_save(doc);
            }
            let stored = records.iter().find(|r| r["id"] == doc.id.as_str())?;
            self.recipe_quick_save(&RecipeDoc::from_value(stored.clone()).ok()?)
        })?;
        Some(RecipeSaveTarget {
            name: save.name,
            changed: save.changed,
            copy: save.copy,
            recipe_only: save.recipe_only,
        })
    }

    /// [`Self::recipe_relay_fields`] over JSON: `{ records }` in, the fields
    /// out, to embed in the snapshot as they are.
    ///
    /// # Errors
    /// The JSON parse error string on a malformed input.
    pub fn recipe_relay_fields_json(&mut self, input_json: &str) -> Result<String, String> {
        let input: FieldsInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.recipe_relay_fields(&input.records)).map_err(|e| e.to_string())
    }

    /// What the run says outside Crema: Home Assistant's recipe sensors and
    /// event (§7.4). Only of a recipe that uses the DE1.
    #[must_use]
    pub fn recipe_status(&self) -> RecipeStatus {
        let run = self.user_session.recipe_run.as_ref();
        let view = run
            .filter(|run| needs_de1(run.doc()))
            .and_then(|_| self.recipe_run_view());
        let last = run
            .and_then(RecipeRun::last_run)
            .or_else(|| self.user_session.recipe_last_run.clone());
        recipe_status(view.as_ref(), last.as_deref())
    }

    /// [`Self::recipe_status`] as JSON.
    ///
    /// # Errors
    /// The JSON error string.
    pub fn recipe_status_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.recipe_status()).map_err(|e| e.to_string())
    }

    /// A remote's `setActiveRecipe` on this hub (§7.1): refused when the
    /// recipe isn't one a remote picks ([`recipe_relay_refusal`]), else the
    /// pick gate's answer ([`Self::pick`]), the same as for a pick made here.
    ///
    /// It decides and changes nothing; the shell applies an allowed pick as
    /// its own picker does, before it does anything else. A pick arms: it
    /// never starts the machine or a step.
    #[must_use]
    pub fn relay_recipe_pick(
        &self,
        id: &str,
        remote: &str,
        hub: &str,
        records: &[Value],
    ) -> RelayRecipePick {
        if let Some(message) = recipe_relay_refusal(records, id, hub) {
            return RelayRecipePick::Refused { message };
        }
        match self.pick(&PickRequest {
            target: PickTarget::Recipe,
            id: id.to_owned(),
            origin: PickOrigin::Relay(remote.to_owned()),
            bag_changes_profile: None,
        }) {
            PickVerdict::Refused { message, .. } => RelayRecipePick::Refused { message },
            PickVerdict::Allowed {
                run_effect,
                offer_undo,
            } => RelayRecipePick::Allowed {
                run_effect,
                offer_undo,
            },
        }
    }

    /// [`Self::relay_recipe_pick`] over JSON: `{ id, remote, hub, records }`
    /// in, a [`RelayRecipePick`] out.
    ///
    /// # Errors
    /// The JSON parse error string on a malformed input.
    pub fn relay_recipe_pick_json(&self, input_json: &str) -> Result<String, String> {
        let i: PickInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.relay_recipe_pick(&i.id, &i.remote, &i.hub, &i.records))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "recipe_relay_tests.rs"]
mod tests;
