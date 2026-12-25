//! A Steam step's grams or seconds set for this cup (settings-layering §2.8,
//! #1207). They stand in for the step's in the DE1's packet
//! ([`crate::packet_sync`]): the recipe and the person's own steam time are
//! never written, and are back once the step, or its cup, is over.
use de1_domain::{MOVED_ON, SteamOneOff, SteamSetTo};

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
        self.recipe_input_is_local()?;
        if self.recipe_close_waits() {
            return Err(RecipeActionError::refused(MOVED_ON));
        }
        if self.recipe_write_behind.is_none() && !self.pending_recipe_handoffs.is_empty() {
            return Err(RecipeActionError::refused(STILL_SAVING));
        }
        let one_off = to.map(|to| SteamOneOff {
            to,
            standing_g: self.standing_milk_g(),
        });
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
        self.change_recipe_run(|run| run.set_steam_one_off(run_id, step_id, one_off, at))
            .unwrap_or_else(|| Err(MOVED_ON.to_owned()))
            .map_err(RecipeActionError::refused)?;
        self.note_wall_clock(now, at.wall_ms);
        self.clock = now;
        self.steam_step_set(run_id, step_id, to.is_some());
        let output = self.steam_hotwater_targets_changed();
        Ok(RecipeHandChange::Checkpoint {
            change: Box::new(self.recipe_local_checkpoint(at)?),
            output,
        })
    }
}
