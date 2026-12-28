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
use de1_domain::{
    MOVED_ON, QuickSaveRecipe, RecipeCupSave, SavedShot, ShotOneOffs, brew_temp_anchor,
    is_builtin_recipe, recipe_done_save, recipe_quick_save,
};

use super::*;

impl CremaCore {
    /// What Save writes to `stored`, the armed recipe as the library has it.
    /// `None` when that recipe isn't armed here, or none of this cup's values
    /// is one of its steps'. A dose typed for its hand brew needs no run: the
    /// recipe only has to be picked. Nor does the dose or yield of its one
    /// Shot step, nor milk set before Start (#1494).
    ///
    /// Nor does a built-in drink's Shot (#1488): this cup's values on the
    /// profile it would run go to a copy.
    ///
    /// With nothing for such a drink, or for a recipe of one Shot, the answer
    /// is the recipe unchanged, so while one is on Brew a Save never writes a
    /// profile: what the cup shows then, weighed beans say, is nobody's to
    /// keep.
    #[must_use]
    pub fn recipe_quick_save(&self, stored: &RecipeDoc) -> Option<QuickSaveRecipe> {
        if self.read_only {
            return None;
        }
        let run = self
            .recipe_selected_run()
            .filter(|run| run.doc().id == stored.id)
            .filter(|run| run.phase() != RunPhase::Parked || self.recipe_is_picked(stored));
        let brew = self.brew_dose_to_save(stored);
        let drink = self.built_in_drink_on_brew(stored);
        let cup = &self.user_session.cup;
        let prepared = self
            .user_session
            .recipe_prepared
            .as_ref()
            .filter(|_| run.is_some());
        let own = self.recipe_shot_to_save(stored);
        let one = own.as_ref().map(|s| ShotOneOffs {
            step_id: &s.step_id,
            changes: s.made.to_save(),
            anchor_c: s.made.anchor_c,
            as_ratio: s.made.as_ratio,
        });
        let recipe_only = drink || self.one_shot_on_brew(stored);
        // Milk set before Start is held by a run that isn't armed.
        let waiting = (self.user_session.recipe_run.as_ref()).filter(|r| {
            run.is_none() && r.doc().id == stored.id && !self.steam_left_on_brew().is_empty()
        });
        if run.is_none() && brew.is_none() && waiting.is_none() && !recipe_only {
            return None;
        }
        let shot = one.or_else(|| {
            prepared
                // A recipe's one Shot has its own, above, or nothing.
                .filter(|p| {
                    cup.recipe_shot.is_none() && self.cup_applies(Some(p.profile_id.as_str()))
                })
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
                        anchor_c: brew_temp_anchor(
                            self.user_session.recipe_shot_profiles.get(&p.step_id)?,
                        ),
                        as_ratio: false,
                    })
                })
        });
        let going = run.is_some_and(|r| matches!(r.phase(), RunPhase::Running | RunPhase::Paused));
        let kept = |save: QuickSaveRecipe| QuickSaveRecipe {
            keep_run: (save.copy && going).then_some(true),
            ..save
        };
        if !recipe_only {
            return recipe_quick_save(stored, run.or(waiting), shot.as_ref(), brew.as_ref())
                .map(kept);
        }
        // A finished run's profile is let go: the values are the next cup's.
        let run = run.filter(|run| prepared.is_some() || run.phase() != RunPhase::Done);
        let shot = shot.or_else(|| {
            let doc = run.map_or(stored, RecipeRun::doc);
            self.waiting_drink_one_offs(doc)
                .filter(|_| drink && prepared.is_none())
        });
        let save = recipe_quick_save(stored, run.or(waiting), shot.as_ref(), brew.as_ref())
            .or_else(|| {
                Some(QuickSaveRecipe {
                    id: stored.id.clone(),
                    name: stored.name.trim().to_owned(),
                    doc: serde_json::to_value(stored).ok()?,
                    copy: is_builtin_recipe(&stored.id),
                    cup: serde_json::to_value(RecipeCupSave::default()).ok()?,
                    ..QuickSaveRecipe::default()
                })
            })?;
        Some(QuickSaveRecipe {
            recipe_only: Some(true),
            ..kept(save)
        })
    }

    /// What the Done card's Save writes to `stored`, the recipe on Brew as the
    /// library has it: the cup that is Done, from the run's own record of it
    /// ([`DoneCup`](de1_domain::DoneCup)). What was set or weighed since is the
    /// next cup's, and no part of it. `None` when it has nothing to write, once
    /// that cup has gone ([`RecipeRun::done_cup`]), and for a recipe with no
    /// Shot step or several.
    #[must_use]
    pub fn recipe_done_save(&self, stored: &RecipeDoc) -> Option<QuickSaveRecipe> {
        let run = self.recipe_selected_run().filter(|_| !self.read_only)?;
        let done =
            (run.done_cup(self.wall_ms_at(self.clock))).filter(|done| done.doc.id == stored.id)?;
        let save = recipe_done_save(stored, done, run.run_id())?;
        Some(QuickSaveRecipe {
            recipe_only: Some(true),
            ..save
        })
    }

    /// The recipe the next cup is made from, `id`'s as it is stored.
    pub(crate) fn next_cup_of(&self, id: &str) -> Option<&RecipeDoc> {
        let picked = self.recipe_picked.as_ref().map(|p| &p.doc);
        let run = self.recipe_selected_run().map(RecipeRun::doc);
        [picked, run].into_iter().flatten().find(|doc| doc.id == id)
    }

    fn recipe_is_picked(&self, doc: &RecipeDoc) -> bool {
        self.recipe_picked
            .as_ref()
            .is_some_and(|p| p.doc.id == doc.id)
    }

    /// Whether `stored` is a built-in drink and Brew shows it.
    fn built_in_drink_on_brew(&self, stored: &RecipeDoc) -> bool {
        de1_domain::is_builtin_drink(&stored.id) && self.recipe_on_brew(stored)
    }

    /// Whether `stored` has one Shot, whose values this cup's are, and Brew
    /// shows it, whether its profile is known or not.
    fn one_shot_on_brew(&self, stored: &RecipeDoc) -> bool {
        de1_domain::one_shot_step(stored).is_some() && self.recipe_on_brew(stored)
    }

    /// Picked, or its run armed or in progress.
    fn recipe_on_brew(&self, stored: &RecipeDoc) -> bool {
        self.recipe_is_picked(stored)
            || self.recipe_selected_run().is_some_and(|run| {
                run.doc().id == stored.id
                    && !matches!(run.phase(), RunPhase::Done | RunPhase::Parked)
            })
    }

    /// This cup's values for the Shot of `doc`, while the DE1 holds no step of
    /// a recipe: the ones set on the profile that Shot names.
    fn waiting_drink_one_offs<'a>(&'a self, doc: &'a RecipeDoc) -> Option<ShotOneOffs<'a>> {
        let (profile, _) = self.profile_sync.desired_profile()?;
        let cup = &self.user_session.cup;
        let step = doc.steps.iter().find(|s| {
            matches!(&s.kind, StepKind::Shot(shot)
                if matches!(&shot.profile, ProfileChoice::Profile { id, .. } if *id == profile.id))
        })?;
        let typed = cup.changes.dose.filter(|_| self.cup_weigh_dose().is_none());
        cup.applies_to(Some(&profile.id)).then_some(ShotOneOffs {
            step_id: &step.id,
            changes: CupChanges {
                dose: typed,
                ..cup.changes
            },
            anchor_c: brew_temp_anchor(profile),
            as_ratio: false,
        })
    }

    /// The Shot step prepared on the DE1, if a recipe has one.
    pub(crate) fn recipe_prepared_step(&self) -> Option<String> {
        let prepared = self.user_session.recipe_prepared.as_ref();
        prepared.map(|p| p.step_id.clone())
    }

    /// The library holds `recipe` now: the one [`Self::recipe_quick_save`]
    /// planned with `cup`, or with `undo` the one from before it. Before any
    /// Start this moves the milk that waited; the dose and yield follow the
    /// pick ([`Self::picked_shot_stored`]).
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
        if armed_run_id.as_deref() == Some(cup.run_id.as_str()) {
            self.change_recipe_run(|run| run.done_cup_saved(!undo));
        }
        if cup.done && armed_run_id.as_deref() == Some(cup.run_id.as_str()) {
            // The last cup's values: the one armed since is of the new recipe.
            let (doc, profiles) = (&recipe, &shot_profiles);
            let took = self.change_recipe_run(|run| run.take_recipe(doc, profiles));
            if took != Some(true) {
                self.change_recipe_run(|run| run.set_next_recipe(recipe, shot_profiles));
            }
            return self.recipe_saved_change(output, now);
        }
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
                    // A made shot's values were its record's: this cup may
                    // have others since.
                    let run = self.user_session.recipe_run.as_ref()?;
                    let made = run.made_shot(id).map(|made| made.dose_typed_seq);
                    let saved = self.cup_saved_to_step(*wrote, &mut output);
                    let of_made = |dose_seq| SavedShot {
                        changes: *wrote,
                        dose_seq,
                    };
                    Some((id.clone(), saved.or(made.map(of_made))?))
                });
            self.change_recipe_run(|run| run.values_saved(shot, &cup.steam));
        }
        self.change_recipe_run(|run| run.set_next_recipe(recipe, shot_profiles));
        self.recipe_saved_change(output, now)
    }

    fn recipe_saved_change(
        &mut self,
        mut output: CoreOutput,
        now: Duration,
    ) -> Result<RecipeHandChange, RecipeActionError> {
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
