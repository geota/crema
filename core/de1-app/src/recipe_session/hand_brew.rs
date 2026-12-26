//! A hand brew for the tests that only need a recipe going on this device:
//! armed on an open route and moved on by taps, as the shells do it.
use de1_domain::{
    CaptureAuthority, MigrateCtx, RecipeFacts, RunAction, RunActionKind, RunArm, migrate_recipe,
};

use super::{ActionOrigin, RecipeHandChange};
use crate::{CoreOutput, CremaCore, ms_to_duration};

impl CremaCore {
    /// Arm the hand brew `recipe_json` (a `BrewRecipe`).
    pub(crate) fn arm_hand_brew(&mut self, recipe_json: &str) {
        let authority = CaptureAuthority {
            generation: 1,
            epoch: "epoch:test".into(),
        };
        let at = self.recipe_now(self.clock);
        if !self.recipe_write_behind() {
            self.recipe_open_route(authority.clone(), None, at).unwrap();
        }
        let raw = serde_json::from_str(recipe_json).unwrap();
        let doc = migrate_recipe(&raw, MigrateCtx::default()).unwrap();
        self.recipe_attributed_arm(
            doc,
            RunArm::default(),
            &RecipeFacts::default(),
            &authority,
            at,
        )
        .unwrap();
    }

    /// Tap `kind` on it at `at_ms`; its changes count as stored. What the
    /// tap sends.
    pub(crate) fn tap_hand_brew(&mut self, kind: RunActionKind, at_ms: u64) -> CoreOutput {
        let run = self.user_session.recipe_run.as_ref().unwrap();
        let action = RunAction {
            run_id: run.run_id().to_owned(),
            step_id: (kind == RunActionKind::Next)
                .then(|| self.recipe_run_view().and_then(|v| v.current).unwrap()),
            action: kind,
        };
        let at = self.recipe_now(ms_to_duration(at_ms));
        let change = self
            .recipe_action(action, &ActionOrigin::LocalTap, at, None, None)
            .unwrap();
        self.pending_recipe_handoffs.clear();
        match change {
            RecipeHandChange::Observed(_) => CoreOutput::default(),
            RecipeHandChange::Checkpoint { output, .. } | RecipeHandChange::Machine(output) => {
                output
            }
        }
    }

    /// Take it off, as a pick of something else does.
    pub(crate) fn drop_hand_brew(&mut self) {
        self.set_recipe_run(None);
    }
}
