//! The current recipe run, and the one way to change it.
//!
//! [`RunSlot`]'s run is private to this file, so every change goes through
//! [`CremaCore::set_recipe_run`] or [`CremaCore::change_recipe_run`], and
//! both then drop a runner's Start the run has left
//! ([`drop_left_start`](CremaCore::drop_left_start)) and a lower water limit
//! whose step it has left (`water_limit`). A change that skipped
//! that could leave a pour, a steam or a shot to begin on its own later,
//! with no new tap.
use de1_domain::RecipeRun;

use crate::CremaCore;

/// The current recipe run: read anywhere, changed only through [`CremaCore`].
#[derive(Debug, Clone, Default)]
pub(crate) struct RunSlot(Option<RecipeRun>);

impl RunSlot {
    pub(crate) const fn as_ref(&self) -> Option<&RecipeRun> {
        self.0.as_ref()
    }

    pub(crate) const fn is_some(&self) -> bool {
        self.0.is_some()
    }

    /// The run for its cup's dose only (`cup_dose`), which can't leave a Start.
    pub(super) const fn for_dose(&mut self) -> Option<&mut RecipeRun> {
        self.0.as_mut()
    }

    /// The run for the profiles it follows only (`shot_prepare`), while it
    /// is armed: it has no Start to leave.
    pub(super) const fn following(&mut self) -> Option<&mut RecipeRun> {
        self.0.as_mut()
    }

    /// Set a run up directly, past the rule above.
    #[cfg(test)]
    pub(crate) const fn for_test(&mut self) -> &mut Option<RecipeRun> {
        &mut self.0
    }
}

impl CremaCore {
    /// The run was armed for its next cup with a recipe saved from Brew
    /// (`brew_save`): that one's Shot profiles are the frozen ones now.
    fn recipe_run_took_recipe(&mut self) {
        let run = self.user_session.recipe_run.0.as_mut();
        if let Some(profiles) = run.and_then(RecipeRun::take_shot_profiles) {
            self.recipe_took_profiles(profiles);
        }
        self.recipe_follow_picked();
    }

    /// Replace the recipe run, or clear it. The last run the old one closed
    /// stays for the remotes ([`recipe_relay_fields`](Self::recipe_relay_fields)).
    pub(crate) fn set_recipe_run(&mut self, run: Option<RecipeRun>) {
        let old = std::mem::replace(&mut self.user_session.recipe_run.0, run);
        if let Some(last) = old.and_then(|old| old.last_run()) {
            self.user_session.recipe_last_run = Some(last);
        }
        self.recipe_run_took_recipe();
        self.recipe_fill_brew_dose();
        self.drop_left_start();
        self.expire_water_limit();
        self.follow_run_changed();
        self.flow_cal_follow_run();
    }

    /// Change the recipe run in place; `None` when there is none.
    pub(crate) fn change_recipe_run<R>(
        &mut self,
        change: impl FnOnce(&mut RecipeRun) -> R,
    ) -> Option<R> {
        let changed = self.user_session.recipe_run.0.as_mut().map(change)?;
        self.recipe_run_took_recipe();
        self.recipe_fill_brew_dose();
        self.drop_left_start();
        self.expire_water_limit();
        self.follow_run_changed();
        self.flow_cal_follow_run();
        Some(changed)
    }
}
