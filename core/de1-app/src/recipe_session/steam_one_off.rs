//! A Steam step's grams or seconds set for this cup (settings-layering §2.8,
//! #1207). They stand in for the step's in the DE1's packet
//! ([`crate::packet_sync`]): the recipe and the person's own steam time are
//! never written, and are back once the step, or its cup, is over.
use de1_domain::{MOVED_ON, SteamSetTo};

use super::*;

impl CremaCore {
    /// Set Steam step `step_id` of run `run_id` to `to` for this cup; `None`
    /// goes back to the recipe's (the card's ↺). Unlike a run action it is
    /// taken while a shot or a pour runs, and while the DE1 sleeps: the time
    /// goes out once the DE1 is idle.
    ///
    /// # Errors
    /// Refused: not this device's run, the run or the step moved on, the step
    /// is steaming, a value it doesn't take, or an earlier change is still
    /// being saved. Nothing changes then.
    pub fn recipe_set_steam_step(
        &mut self,
        run_id: &str,
        step_id: &str,
        to: Option<SteamSetTo>,
        at: RunNow,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        let picked = self.recipe_picked.as_ref().map(|p| &p.doc.id);
        let waits = (self.user_session.recipe_run.as_ref()).is_some_and(|run| {
            run.disarmed() && run.run_id() == run_id && picked == Some(&run.doc().id)
        });
        if run_id.is_empty() || waits {
            return self.set_waiting_steam(step_id, to, at);
        }
        self.recipe_input_is_local()?;
        if self.recipe_close_waits() {
            return Err(RecipeActionError::refused(MOVED_ON));
        }
        if self.recipe_write_behind.is_none() && !self.pending_recipe_handoffs.is_empty() {
            return Err(RecipeActionError::refused(STILL_SAVING));
        }
        // Its Start was accepted: the DE1's steam has the numbers it runs.
        if self.starting_mode() == Some(ActiveMode::Steam)
            && self
                .overlay_steam()
                .is_some_and(|p| p.run_id == run_id && p.step_id == step_id)
        {
            return Err(RecipeActionError::refused(
                de1_domain::PickRefusal::Steam.message(),
            ));
        }
        let standing_g = self.standing_milk_g();
        let now = self.clock.max(ms_to_duration(at.mono_ms));
        // A tap stamped before the clock moved on counts as now.
        let late_ms = duration_to_ms(now).saturating_sub(at.mono_ms);
        let at = RunNow {
            mono_ms: at.mono_ms + late_ms,
            // 0 is "unknown" and stays so.
            wall_ms: if at.wall_ms == 0 {
                0
            } else {
                at.wall_ms + late_ms
            },
        };
        self.change_recipe_run(|run| run.set_steam_step(run_id, step_id, to, standing_g, at))
            .unwrap_or_else(|| Err(MOVED_ON.to_owned()))
            .map_err(RecipeActionError::refused)?;
        self.note_wall_clock(now, at.wall_ms);
        self.clock = now;
        if self
            .overlay_steam()
            .is_some_and(|p| p.run_id == run_id && p.step_id == step_id)
        {
            self.steam_milk.timers.drop_top_up();
        }
        let output = self.steam_hotwater_targets_changed();
        // This checkpoint holds it all.
        self.steam_milk.save_owed = false;
        Ok(RecipeHandChange::Checkpoint {
            change: Box::new(self.recipe_local_checkpoint(at)?),
            output,
        })
    }

    /// The same on the picked recipe, before any Start arms it: its ready
    /// card has no run id, or the one milk that waits already gave it. The
    /// value waits for the arm as milk does after a pick's Undo, and the DE1
    /// hears nothing.
    fn set_waiting_steam(
        &mut self,
        step_id: &str,
        to: Option<SteamSetTo>,
        at: RunNow,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        let old = self.user_session.recipe_run.as_ref();
        // One still armed or in progress has an id to set it by.
        let over = old.is_none_or(|run| match run.phase() {
            RunPhase::Ended => true,
            RunPhase::Parked => {
                (self.recipe_picked.as_ref()).is_some_and(|p| p.doc.id != run.doc().id)
            }
            _ => false,
        });
        let free = over
            && !self.read_only
            && !self.recipe_close_waits()
            && self.user_session.recipe_prepared.is_none();
        let Some(picked) = self.recipe_picked.as_ref().filter(|_| free) else {
            return Err(RecipeActionError::refused(MOVED_ON));
        };
        let doc = picked.doc.clone();
        let standing_g = self.standing_milk_g();
        let run =
            RecipeRun::with_waiting_steam(doc, new_run_id(), old, step_id, to, standing_g, at)
                .map_err(RecipeActionError::refused)?;
        self.attribute_locally();
        self.set_recipe_run(Some(run));
        Ok(RecipeHandChange::Observed(Vec::new()))
    }

    /// Checkpoint what a weigh changed on a Steam step set for this cup, so a
    /// restart finds the newest of the two. A run nobody set a step of saves
    /// none.
    pub(crate) fn save_steam_steps(&mut self) {
        if !std::mem::take(&mut self.steam_milk.save_owed)
            || self.read_only
            || !self.user_session.recipe_attribution
        {
            return;
        }
        if let Some(run) = self.user_session.recipe_run.as_ref() {
            self.queue_run_checkpoint(run.run_id().to_owned(), Vec::new(), self.clock);
        }
    }
}
