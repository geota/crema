//! Brew's Save on an armed recipe (settings-layering §2.9, #1390). The plan
//! puts each of this cup's values on its step
//! ([`de1_domain::recipe_quick_save`]); the shell stores the recipe, then
//! tells the core.
//!
//! The run in progress keeps its frozen copy, and its record what that asked
//! for. The values stay what this cup runs: they move from the cup's one-offs
//! to under them, so nothing is left to reset, and the next cup is armed with
//! the recipe as saved.
use de1_domain::{
    MOVED_ON, QuickSaveRecipe, RecipeCupSave, ShotOneOffs, cup_dose, recipe_quick_save,
};

use super::*;

impl CremaCore {
    /// What Save writes to `stored`, the armed recipe as the library has it.
    /// `None` when that recipe isn't armed here, or none of this cup's values
    /// is one of its steps'.
    #[must_use]
    pub fn recipe_quick_save(&self, stored: &RecipeDoc) -> Option<QuickSaveRecipe> {
        if self.read_only {
            return None;
        }
        let run = self.recipe_selected_run()?;
        let cup = &self.user_session.cup;
        let prepared = self.user_session.recipe_prepared.as_ref();
        let shot = prepared
            .filter(|p| cup.applies_to(Some(p.profile_id.as_str())))
            .and_then(|p| {
                // A weigh newer than the typed dose is this cup's only.
                let typed = cup_dose(
                    cup.changes.dose,
                    cup.dose_typed_seq,
                    cup.dose_reading.as_ref(),
                )
                .filter(|(_, weighed)| !weighed);
                Some(ShotOneOffs {
                    step_id: &p.step_id,
                    changes: CupChanges {
                        dose: typed.map(|(g, _)| g),
                        ..cup.changes
                    },
                    profile: self.user_session.recipe_shot_profiles.get(&p.step_id)?,
                })
            });
        recipe_quick_save(stored, run, shot.as_ref())
    }

    /// The Shot step prepared on the DE1, if a recipe has one.
    pub(crate) fn recipe_prepared_step(&self) -> Option<String> {
        let prepared = self.user_session.recipe_prepared.as_ref();
        prepared.map(|p| p.step_id.clone())
    }

    /// The library holds `recipe` now: the one [`Self::recipe_quick_save`]
    /// planned with `cup`, or with `undo` the one from before it.
    ///
    /// # Errors
    /// Refused: the recipe isn't this device's armed one any more, it can't
    /// be run as it is, or an earlier change is still being saved. The run is
    /// as it was then; the library has `recipe` all the same.
    pub fn recipe_saved(
        &mut self,
        recipe: RecipeDoc,
        shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
        facts: &RecipeFacts,
        cup: &RecipeCupSave,
        undo: bool,
        at: RunNow,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        self.recipe_input_is_local()?;
        if self.recipe_write_behind.is_none() && !self.pending_recipe_handoffs.is_empty() {
            return Err(RecipeActionError::refused(STILL_SAVING));
        }
        let selected = self.recipe_selected_run().map(|run| &run.doc().id);
        if selected != Some(&recipe.id) {
            return Err(RecipeActionError::refused(MOVED_ON));
        }
        shot_prepare::check_shot_profiles(&recipe, &shot_profiles)?;
        if let Some(issue) = validate_recipe(&recipe, facts)
            .into_iter()
            .find(|issue| issue.tier != IssueTier::Info)
        {
            return Err(RecipeActionError::refused(issue.text));
        }
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        self.note_wall_clock(now, at.wall_ms);
        self.clock = now;
        let mut output = CoreOutput::default();
        let ours = self.change_recipe_run(|run| {
            let ours = run.run_id() == cup.run_id;
            run.recipe_saved(recipe, shot_profiles, cup, undo);
            ours
        }) == Some(true);
        // The cup's one-offs are the prepared step's: another one's were
        // ended when it was left.
        if ours && cup.shot_step.is_some() && cup.shot_step == self.recipe_prepared_step() {
            if undo {
                self.cup_unsaved_from_step(&mut output);
            } else {
                self.cup_saved_to_step(&mut output);
            }
        }
        self.user_session.recipe_step_stale = true;
        self.drive_recipe_prepare(&mut output);
        self.drive_profile_sync(&mut output);
        self.emit_wake(&mut output);
        let steam = self.steam_hotwater_targets_changed();
        output.events.extend(steam.events);
        output.commands.extend(steam.commands);
        let output = self.gate_read_only(output);
        Ok(RecipeHandChange::Checkpoint {
            change: Box::new(self.recipe_local_checkpoint(self.recipe_now(now))?),
            output,
        })
    }
}
