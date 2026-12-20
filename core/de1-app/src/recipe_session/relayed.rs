//! A remote's taps on this hub's recipe run (`recipes-unified.md` §3.8,
//! §7.1; M6): `recipeStep` and `endRecipe`, decoded and applied here and
//! nowhere else.
//!
//! The hub's shell hands over the `control` frame as it came. This is the
//! only place that mints a [`RelayToken`], so no shell can pass off a tap of
//! its own making as a remote's. Whether the remote may control this hub at
//! all is the relay's check, before the frame gets here.
//!
//! **Nothing a remote sends late ever acts**, by two rules:
//! - **The run and step it names.** A tap is a compare-and-set: once the run
//!   left that step, or another run took its place, it is refused with
//!   [`de1_domain::MOVED_ON`]. So a second tap on a step the first one ended
//!   never ends the next.
//! - **Its age.** A stalled link can hold a frame for longer than the remote
//!   waits for an answer, with the same step still current at the end of it.
//!   Each tap carries the time it was made on this hub's clock, and one older
//!   than [`RELAY_TAP_MAX_AGE_MS`] is refused, as is one from further ahead
//!   than [`RELAY_TAP_MAX_AHEAD_MS`].
//!
//! A tap within that age counts as made now: the clock moves on with every
//! notification while the tap waits for the store.
//!
//! What it may ask is what the hub's own runner offers, under the same
//! refusals: a Start never runs while a flow does, and is dropped if the run
//! moves on while it waits ([`super::origins`]). Nobody may be standing at
//! the machine, so a remote's Start has rules of its own on top:
//! - only on a DE1 known to start from the app: it never arms the group head;
//! - only on the running recipe's current step. `start` begins the recipe,
//!   whatever its first step, and asks the DE1 for nothing;
//! - one at a time, and never longer than its tap is fresh.
//!
//! Pause, Resume and "Not part of this recipe" have no wire form.
use de1_domain::{BrewDebitBag, MOVED_ON, RunAction, RunActionKind, RunNow, needs_de1};
use de1_relay_app::command::{RecipeStepAction, RecipeTap};
use de1_relay_app::{Decoded, RelayCommand, decode_command};

use super::{ActionOrigin, RecipeActionError, RecipeHandChange, RelayToken};
use crate::{CremaCore, duration_to_ms};

/// The oldest a remote's tap may be when the hub applies it. Less than the
/// 5 s a remote waits for an answer, so one it has given up on never acts.
/// A Start it makes wait is dropped at the same age ([`super::origins`]).
pub const RELAY_TAP_MAX_AGE_MS: u64 = 3_000;

/// How far ahead of the hub's clock a tap may be: what a remote's reading of
/// that clock can be off by. Further ahead, its age means nothing.
pub const RELAY_TAP_MAX_AHEAD_MS: u64 = 1_000;

impl CremaCore {
    /// Decode a remote's `recipeStep` or `endRecipe` and apply it to this
    /// hub's run at `at`, as the same tap on the hub's own runner. See the
    /// module docs.
    ///
    /// # Errors
    /// [`RecipeActionError::Refused`] with the message for the remote's
    /// user: a malformed, late or stale tap, or one the run refuses. Nothing
    /// changes and nothing is sent. [`RecipeActionError::Failed`] for any
    /// other method, or when the change couldn't be captured.
    pub fn hub_apply_relay_command(
        &mut self,
        method: &str,
        args: &str,
        at: RunNow,
        bag: Option<&BrewDebitBag>,
        group_evidence: Option<&de1_history::capture::RecipeCaptureGroupEvidence>,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        let (tap, kind) = match decode_command(method, args) {
            Decoded::Valid(RelayCommand::RecipeStep { tap, action }) => (tap, run_action(action)),
            Decoded::Valid(RelayCommand::EndRecipe { tap }) => (tap, RunActionKind::End),
            Decoded::Valid(_) => return Err("Not a recipe step command".into()),
            Decoded::Invalid(reason) => return Err(RecipeActionError::refused(reason)),
        };
        let clock_ms = duration_to_ms(self.clock);
        let late_ms = clock_ms.saturating_sub(at.mono_ms);
        let now = RunNow {
            mono_ms: at.mono_ms + late_ms,
            // 0 is "unknown" and stays so.
            wall_ms: if at.wall_ms == 0 {
                0
            } else {
                at.wall_ms + late_ms
            },
        };
        if now.mono_ms.saturating_sub(tap.tapped_ms) > RELAY_TAP_MAX_AGE_MS
            || tap.tapped_ms.saturating_sub(now.mono_ms) > RELAY_TAP_MAX_AHEAD_MS
        {
            return Err(RecipeActionError::refused("That tap came too late"));
        }
        self.relay_tap_is_current(&tap, kind)?;
        let action = RunAction {
            run_id: tap.run,
            step_id: Some(tap.step),
            action: kind,
        };
        // One read ahead of this clock counts from now.
        let fresh_until = tap
            .tapped_ms
            .min(now.mono_ms)
            .saturating_add(RELAY_TAP_MAX_AGE_MS);
        let origin = ActionOrigin::Relayed(RelayToken::mint(fresh_until));
        self.recipe_action(action, &origin, now, bag, group_evidence)
    }

    /// The tap's run is the one this hub relays, and a start or a Redo
    /// names the step the run is on: the run checks the step of every other
    /// action, but takes a Start without one, and a Redo on the step before.
    fn relay_tap_is_current(
        &self,
        tap: &RecipeTap,
        kind: RunActionKind,
    ) -> Result<(), RecipeActionError> {
        let moved_on = || RecipeActionError::refused(MOVED_ON);
        let run = self
            .user_session
            .recipe_run
            .as_ref()
            // A recipe that doesn't use the DE1 stays on this device (O1).
            .filter(|run| run.run_id() == tap.run && needs_de1(run.doc()))
            .ok_or_else(moved_on)?;
        if matches!(kind, RunActionKind::Start | RunActionKind::StartMachine)
            && let Some(i) = run.active_index()
            && run.doc().steps[i].id != tap.step
        {
            return Err(moved_on());
        }
        // A remote's Redo is for the step it shows. The run would read one
        // on a later step as the done step before, which the hub's own Redo
        // means: a tap from before a Mark done there would undo it.
        if kind == RunActionKind::Redo
            && run
                .current_index()
                .is_none_or(|i| run.doc().steps[i].id != tap.step)
        {
            return Err(moved_on());
        }
        Ok(())
    }
}

/// Whether `method` and `args` are a well-formed remote Start on a machine
/// step: the one relayed tap that needs no history cut (X62).
pub(super) fn is_relayed_start_machine(method: &str, args: &str) -> bool {
    matches!(
        decode_command(method, args),
        Decoded::Valid(RelayCommand::RecipeStep {
            action: RecipeStepAction::StartMachine,
            ..
        })
    )
}

fn run_action(action: RecipeStepAction) -> RunActionKind {
    match action {
        RecipeStepAction::Next => RunActionKind::Next,
        RecipeStepAction::Skip => RunActionKind::Skip,
        RecipeStepAction::Back => RunActionKind::Back,
        RecipeStepAction::Redo => RunActionKind::Redo,
        RecipeStepAction::Done => RunActionKind::MarkDone,
        RecipeStepAction::Start => RunActionKind::Start,
        RecipeStepAction::StartMachine => RunActionKind::StartMachine,
    }
}
