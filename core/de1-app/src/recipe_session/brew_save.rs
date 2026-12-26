//! Brew's Save on an armed recipe (settings-layering §2.9, #1390). The plan
//! puts each of this cup's values on its step
//! ([`de1_domain::recipe_quick_save`]); the shell stores the recipe, then
//! tells the core.
//!
//! Neither the Save nor its Undo ever changes what this cup runs, in any
//! phase: not a number, not the profile's fingerprint. They change the stored
//! recipe, what the next cup is armed with, and what counts as changed. The
//! values move from the cup's one-offs to a layer under them, kept by the run
//! ([`RecipeRun::values_saved`]) and resolved with them
//! ([`CremaCore::cup_qc`]).
use de1_domain::{MOVED_ON, QuickSaveRecipe, RecipeCupSave, ShotOneOffs, recipe_quick_save};

use super::*;

impl CremaCore {
    /// What Save writes to `stored`, the armed recipe as the library has it.
    /// `None` when that recipe isn't armed here, or none of this cup's values
    /// is one of its steps'. A dose typed for its hand brew needs no run: the
    /// recipe only has to be picked.
    #[must_use]
    pub fn recipe_quick_save(&self, stored: &RecipeDoc) -> Option<QuickSaveRecipe> {
        if self.read_only {
            return None;
        }
        let run = self
            .recipe_selected_run()
            .filter(|run| run.doc().id == stored.id);
        let brew = self.brew_dose_to_save(stored);
        if run.is_none() && brew.is_none() {
            return None;
        }
        let cup = &self.user_session.cup;
        let prepared = self.user_session.recipe_prepared.as_ref();
        let shot = prepared
            .filter(|p| cup.applies_to(Some(p.profile_id.as_str())))
            .and_then(|p| {
                // Weighed beans are this cup's only, and so is the typed dose
                // a weigh leaves behind when its time is up.
                let typed = cup.changes.dose.filter(|_| self.cup_weigh_dose().is_none());
                Some(ShotOneOffs {
                    step_id: &p.step_id,
                    changes: CupChanges {
                        dose: typed,
                        ..cup.changes
                    },
                    profile: self.user_session.recipe_shot_profiles.get(&p.step_id)?,
                })
            });
        recipe_quick_save(stored, run, shot.as_ref(), brew.as_ref())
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
        // An Undo also finds a run that ended since: a tap arms it again.
        let armed = (self.user_session.recipe_run.as_ref())
            .filter(|_| self.user_session.recipe_attribution && !self.recipe_close_waits());
        if armed.map(|run| &run.doc().id) != Some(&recipe.id) {
            return Err(RecipeActionError::refused(MOVED_ON));
        }
        let armed_run_id = armed.map(|run| run.run_id().to_owned());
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
        // Another cup's by now: only the next recipe changes.
        let ours = armed_run_id.as_deref() == Some(cup.run_id.as_str());
        let prepared = self.recipe_prepared_step();
        let on_step = |id: &String| ours && Some(id) == prepared.as_ref();
        if !ours {
        } else if undo {
            let shot = cup.shot.as_ref().is_some_and(|(id, _)| on_step(id))
                && self.cup_unsaved_from_step(&mut output);
            self.change_recipe_run(|run| run.values_unsaved(shot));
        } else {
            let shot = (cup.shot.as_ref())
                .filter(|(id, _)| on_step(id))
                .and_then(|(id, wrote)| {
                    Some((id.clone(), self.cup_saved_to_step(*wrote, &mut output)?))
                });
            self.change_recipe_run(|run| run.values_saved(shot, &cup.steam));
        }
        self.change_recipe_run(|run| run.set_next_recipe(recipe, shot_profiles));
        // The Steam card shows what is set for this cup.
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
