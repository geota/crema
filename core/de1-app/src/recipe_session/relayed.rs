//! A remote's taps on this hub's recipe run (`recipes-unified.md` §3.8,
//! §7.1; M6): `recipeStep`, `endRecipe`, `setSteamStep` (#1207),
//! `setBrewDose` (#1215) and `setShotStep` (#1494), decoded and applied here and nowhere else.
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
//!
//! A remote's plain Coffee, Steam and Hot water (X61) carry the time they
//! were tapped too, and the hub's shell asks
//! [`CremaCore::hub_relay_start_refusal`] right before it runs one: refused
//! while this hub's recipe is running or paused, where the remote's step
//! button names its step, and when as late as a tap would be. Every other
//! command, and every start made on the hub, is as before.
use de1_domain::{
    BrewDebitBag, CupField, MOVED_ON, RecipeRun, RecipeShotSet, RunAction, RunActionKind, RunNow,
    RunPhase, SteamSetTo, needs_de1,
};
use de1_relay_app::command::{BrewDoseSet, RecipeStepAction, RecipeTap, ShotStepSet, SteamStepSet};
use de1_relay_app::{Decoded, RelayCommand, decode_command};

use super::{ActionOrigin, RecipeActionError, RecipeHandChange, RelayToken};
use crate::{CremaCore, duration_to_ms, ms_to_duration};

/// The oldest a remote's tap may be when the hub applies it. Less than the
/// 5 s a remote waits for an answer, so one it has given up on never acts.
/// A Start it makes wait is dropped at the same age ([`super::origins`]).
pub const RELAY_TAP_MAX_AGE_MS: u64 = 3_000;

/// How far ahead of the hub's clock a tap may be: what a remote's reading of
/// that clock can be off by. Further ahead, its age means nothing.
pub const RELAY_TAP_MAX_AHEAD_MS: u64 = 1_000;

/// A tap older than [`RELAY_TAP_MAX_AGE_MS`], or further ahead than
/// [`RELAY_TAP_MAX_AHEAD_MS`].
pub const RELAY_TAP_TOO_LATE: &str = "That tap came too late";

/// A remote's plain start while this hub's recipe runs (X61).
pub const RELAY_START_FROM_RECIPE: &str = "Start it from the recipe";

/// `tapped_ms` is too old, or too far ahead, at `now_ms`.
fn tap_too_late(tapped_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(tapped_ms) > RELAY_TAP_MAX_AGE_MS
        || tapped_ms.saturating_sub(now_ms) > RELAY_TAP_MAX_AHEAD_MS
}

impl CremaCore {
    /// Decode a remote's `recipeStep`, `endRecipe`, `setSteamStep`,
    /// `setBrewDose` or `setShotStep` and apply it to this hub's run at `at`,
    /// as the same tap on the hub's own screens. See the module docs.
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
        enum Ask {
            Act(RunActionKind),
            Steam(Option<SteamSetTo>),
            Dose(Option<BrewDoseSet>),
            Shot(ShotStepSet),
            Edit,
        }
        let (tap, ask) = match decode_command(method, args) {
            Decoded::Valid(RelayCommand::RecipeStep { tap, action }) => {
                (tap, run_action(action).map_or(Ask::Edit, Ask::Act))
            }
            Decoded::Valid(RelayCommand::EndRecipe { tap }) => (tap, Ask::Act(RunActionKind::End)),
            Decoded::Valid(RelayCommand::SetSteamStep { tap, set }) => {
                (tap, Ask::Steam(set.map(steam_set)))
            }
            Decoded::Valid(RelayCommand::SetBrewDose { tap, set }) => (tap, Ask::Dose(set)),
            Decoded::Valid(RelayCommand::SetShotStep { tap, set }) => (tap, Ask::Shot(set)),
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
        if tap_too_late(tap.tapped_ms, now.mono_ms) {
            return Err(RecipeActionError::refused(RELAY_TAP_TOO_LATE));
        }
        let kind = match ask {
            Ask::Act(kind) => kind,
            // It starts nothing, so it takes no token.
            Ask::Steam(to) => {
                self.relay_tap_run(&tap)?;
                return self.recipe_set_steam_step(&tap.run, &tap.step, to, now);
            }
            Ask::Dose(set) => {
                let recipe_id = self.relay_tap_run(&tap)?.doc().id.clone();
                return self.recipe_set_brew_dose(&recipe_id, set, now);
            }
            Ask::Shot(set) => {
                let recipe_id = self.relay_tap_run(&tap)?.doc().id.clone();
                return self.recipe_set_shot_step(&recipe_id, &tap.step, set, now);
            }
            Ask::Edit => {
                self.relay_tap_run(&tap)?;
                let out = self.recipe_editor_opened(ms_to_duration(now.mono_ms));
                return Ok(RecipeHandChange::Machine(out));
            }
        };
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

    /// Why this hub doesn't run a remote's plain Coffee, Steam or Hot water
    /// tapped at `tapped_ms` on its clock (X61), asked right before it would
    /// run at `at_mono_ms` (the core's clock if that is later), or `None` to
    /// run it:
    /// - while a recipe the remote sees (one that uses the DE1) is running or
    ///   paused here: [`RELAY_START_FROM_RECIPE`]. An armed recipe doesn't
    ///   refuse it;
    /// - when the tap is as late as a recipe tap would be refused for:
    ///   [`RELAY_TAP_TOO_LATE`].
    #[must_use]
    pub fn hub_relay_start_refusal(&self, tapped_ms: u64, at_mono_ms: u64) -> Option<&'static str> {
        let recipe_runs = self.user_session.recipe_run.as_ref().is_some_and(|run| {
            matches!(run.phase(), RunPhase::Running | RunPhase::Paused) && needs_de1(run.doc())
        });
        if recipe_runs {
            return Some(RELAY_START_FROM_RECIPE);
        }
        let now_ms = at_mono_ms.max(duration_to_ms(self.clock));
        tap_too_late(tapped_ms, now_ms).then_some(RELAY_TAP_TOO_LATE)
    }

    /// [`Self::set_brew_dose`] from a remote, with the run's checkpoint.
    fn recipe_set_brew_dose(
        &mut self,
        recipe_id: &str,
        set: Option<BrewDoseSet>,
        at: RunNow,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        self.recipe_input_is_local()?;
        let output = self
            .set_brew_dose(
                recipe_id,
                set.map(|s| f32::from(s.tenths_g) / 10.0),
                set.and_then(|s| s.keep_water),
                ms_to_duration(at.mono_ms),
                at.wall_ms,
            )
            .map_err(RecipeActionError::refused)?;
        Ok(RecipeHandChange::Checkpoint {
            change: Box::new(self.recipe_local_checkpoint(at)?),
            output,
        })
    }

    /// [`Self::set_recipe_shot`] from a remote, with the run's checkpoint.
    fn recipe_set_shot_step(
        &mut self,
        recipe_id: &str,
        step_id: &str,
        set: ShotStepSet,
        at: RunNow,
    ) -> Result<RecipeHandChange, RecipeActionError> {
        self.recipe_input_is_local()?;
        let grams = |tenths: Option<u16>| tenths.map(|t| f32::from(t) / 10.0);
        let value = |field, value| Some(RecipeShotSet::Value { field, value });
        let set = match set {
            ShotStepSet::Dose(g) => value(CupField::Dose, grams(g)),
            ShotStepSet::Yield(g) => value(CupField::Yield, grams(g)),
            ShotStepSet::Ratio(r) => value(CupField::Ratio, Some(f32::from(r) / 100.0)),
            ShotStepSet::KeepYield(keep) => Some(RecipeShotSet::KeepYield { keep }),
            ShotStepSet::Reset => None,
        };
        let now = ms_to_duration(at.mono_ms);
        let output = match set {
            Some(set) => self.set_recipe_shot(recipe_id, step_id, set, now, at.wall_ms),
            None => self.reset_recipe_cup(recipe_id, step_id, now),
        }
        .map_err(RecipeActionError::refused)?;
        Ok(RecipeHandChange::Checkpoint {
            change: Box::new(self.recipe_local_checkpoint(at)?),
            output,
        })
    }

    /// The run the tap names, while it is the one this hub relays.
    fn relay_tap_run(&self, tap: &RecipeTap) -> Result<&RecipeRun, RecipeActionError> {
        self.user_session
            .recipe_run
            .as_ref()
            // A recipe that doesn't use the DE1 stays on this device (O1).
            .filter(|run| run.run_id() == tap.run && needs_de1(run.doc()))
            .ok_or_else(|| RecipeActionError::refused(MOVED_ON))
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
        let run = self.relay_tap_run(tap)?;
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

fn steam_set(set: SteamStepSet) -> SteamSetTo {
    match set {
        SteamStepSet::MilkG(g) => SteamSetTo::MilkG(f32::from(g)),
        SteamStepSet::SteamS(s) => SteamSetTo::SteamS(f32::from(s)),
    }
}

/// `None` for an editor that opened: no action of the run's.
fn run_action(action: RecipeStepAction) -> Option<RunActionKind> {
    Some(match action {
        RecipeStepAction::Next => RunActionKind::Next,
        RecipeStepAction::Skip => RunActionKind::Skip,
        RecipeStepAction::Back => RunActionKind::Back,
        RecipeStepAction::Redo => RunActionKind::Redo,
        RecipeStepAction::Done => RunActionKind::MarkDone,
        RecipeStepAction::Start => RunActionKind::Start,
        RecipeStepAction::StartMachine => RunActionKind::StartMachine,
        RecipeStepAction::Edit => return None,
    })
}
