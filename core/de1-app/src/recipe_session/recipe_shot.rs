//! This cup's dose, yield and milk for a recipe with one Shot step (#1494,
//! X88). The rule, the words and the card are
//! [`de1_domain::recipe_shot_cup`]'s; here is which recipe the values are for,
//! whether they can still change, and the calls that change them.
//!
//! - **One set.** The values are this cup's `changes`, marked as the step's
//!   ([`de1_domain::RecipeShotCup`]). They are set on the recipe picked on
//!   Brew, before Start arms it, and are its run's from then on: the prepare,
//!   the stop target, the rows, the chip, Save and Done all read that set.
//! - **The DE1 hears of them with the step.** While the step isn't prepared
//!   they are not part of the desired profile, so setting them sends nothing.
//! - **They lock with the shot.** From the moment its Start is accepted, or
//!   its flow is seen, nothing changes them: no setter, Reset, weigh or
//!   remote. A start that fails or is cancelled frees them, and so does Redo
//!   when the DE1 was lost during the shot.
//!
//! - **One answer.** What the shot runs is worked out in one place,
//!   [`CremaCore::effective_shot`], from what the person set, the weigh and the
//!   profile as they are, so it doesn't matter which came last. The card, the
//!   rows, the water, the prepare, Start's checks, the stop and Save read it.
//!   From an accepted Start nothing it goes by moves; what a finished shot ran
//!   is the run's ([`de1_domain::RecipeRun::set_shot_target`]).
//!
//! A recipe with no Shot step or several, or one whose profile isn't known
//! here, has none of this: its cup is as it always was.
use std::collections::BTreeMap;
use std::time::Duration;

use de1_domain::session::ActiveMode;
use de1_domain::{
    BrewDefaults, CremaProfile, CupEndReason, CupEvent, CupField, CupInputs, CupMilkItem, CupState,
    DoseReading, EndedCup, RecipeShotSet, RecipeShotView, ResolveCup, ResolvedCup, ResolvedRecipe,
    SHOT_CUP_NAMELESS, SHOT_DOSE_LOCKED, SHOT_DOSE_OTHER_RECIPE, SavedShot, SavedSteam,
    ShotDoseInput, SteamSetTo, ViewUnits, one_shot_step, recipe_shot_view, resolve_cup,
    settle_recipe_shot, shot_cup_weighed, shot_dose_error, shot_to_save,
};

use super::*;

/// The one Shot of the recipe picked on Brew, with the profile it would run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PickedShot {
    pub(super) recipe_id: String,
    pub(super) step_id: String,
    /// The profile an arm would freeze for it.
    pub(super) profile: CremaProfile,
    /// That, with the step's values.
    body: CremaProfile,
}

/// [`CremaCore::recipe_shot_to_save`]'s answer.
pub(super) struct ShotToSave {
    pub(super) step_id: String,
    pub(super) changes: CupChanges,
    pub(super) profile: CremaProfile,
    /// As [`de1_domain::ShotOneOffs::as_ratio`].
    pub(super) as_ratio: bool,
}

/// What the recipe's one Shot runs for this cup: every number of it that is
/// shown, sent, checked or saved comes from here.
#[derive(Debug, Clone)]
pub(crate) struct EffectiveShot {
    pub(crate) scope: ShotScope,
    /// This cup, in order for the shot: another recipe's or a profile's
    /// changes are left out.
    cup: CupState,
    /// The changes are this step's.
    ours: bool,
    /// The weigh it takes.
    reading: Option<DoseReading>,
    /// Its dose is the scale's.
    weighed: bool,
    /// Nothing changes it any more.
    locked: bool,
}

impl EffectiveShot {
    /// The changes on [`ShotScope::body`], over the shell's `shell`.
    pub(crate) fn changes(&self, shell: &CupChanges) -> CupChanges {
        crate::cup::shot_changes(
            &self.cup.changes,
            self.cup.dose_typed_seq,
            &self.scope.saved,
            self.reading.as_ref(),
            shell,
        )
    }

    /// The same, for the values with where each comes from.
    pub(crate) fn inputs(&self, defaults: &BrewDefaults) -> CupInputs {
        let dose = self.cup.changes.dose;
        CupInputs {
            changes: self.cup.changes,
            dose_typed_seq: self.cup.dose_typed_seq.filter(|_| dose.is_some()),
            // A weigh from before a dose that Save made the recipe's.
            dose_reading: self
                .reading
                .filter(|r| dose.is_some() || self.scope.saved.dose_seq < Some(r.seq)),
            profile: Some(self.scope.own.clone()),
            defaults: *defaults,
        }
    }

    pub(crate) fn resolved(&self, defaults: &BrewDefaults) -> ResolvedCup {
        resolve_cup(&self.inputs(defaults))
    }

    /// It is Shot step `step_id` of `recipe_id`.
    pub(crate) fn is(&self, recipe_id: &str, step_id: &str) -> bool {
        self.scope.recipe_id == recipe_id && self.scope.step_id == step_id
    }

    /// Its run is armed or in progress.
    pub(crate) fn in_run(&self) -> bool {
        self.scope.in_run
    }

    /// The person typed its dose.
    pub(crate) fn dose_typed(&self) -> bool {
        self.cup.changes.dose.is_some()
    }

    /// With the weigh `reading`, whoever it is for.
    pub(crate) fn weighed_as(self, reading: Option<DoseReading>) -> Self {
        Self { reading, ..self }
    }
}

/// The Shot step this cup's values are for now.
#[derive(Debug, Clone)]
pub(crate) struct ShotScope {
    pub(crate) recipe_id: String,
    pub(crate) step_id: String,
    /// The profile it runs, with the step's values.
    pub(crate) body: CremaProfile,
    /// What Save made the recipe's while its run goes on.
    saved: SavedShot,
    /// The step's own values: its body, with what Save made the recipe's.
    pub(crate) own: CremaProfile,
    /// Its run is armed or in progress.
    in_run: bool,
}

/// [`CremaCore::set_recipe_shot_json`]'s request: a value (`null` clears it),
/// or the choice.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecipeShotRequest {
    recipe_id: String,
    step_id: String,
    #[serde(default)]
    field: Option<CupField>,
    #[serde(default)]
    value: Option<f32>,
    #[serde(default)]
    keep_yield: Option<bool>,
}

/// A Steam step at `to`, for the chip's list and the Done card.
fn milk_item(step_id: &str, to: SteamSetTo, unit: &str) -> CupMilkItem {
    let (label, value) = match to {
        SteamSetTo::MilkG(g) => ("Milk", de1_domain::cup_lines::weight(g, unit)),
        SteamSetTo::SteamS(s) => ("Steam", format!("{} s", s.round())),
    };
    CupMilkItem {
        step_id: step_id.to_owned(),
        label: label.to_owned(),
        value,
    }
}

impl CremaCore {
    /// The picked recipe is stored as `was` now, or was before: its own values
    /// have moved under this cup's. With no run armed that is all the core
    /// hears of Brew's Save, and of its Undo: the values it wrote are over,
    /// and are this cup's again once the recipe is back as it was.
    pub(super) fn picked_shot_stored(&mut self, was: Option<PickedShot>, out: &mut CoreOutput) {
        if self.picked_shot == was {
            return;
        }
        let before = self.user_session.cup.clone();
        let undone = self.picked_shot_saved.take().filter(|p| {
            Some(p) == self.picked_shot.as_ref()
                && before.changes.is_empty()
                && before.last_ended.as_ref().and_then(|e| e.reason) == Some(CupEndReason::Saved)
        });
        if undone.is_some() {
            self.user_session.cup.apply(&CupEvent::Undo);
        }
        self.settle_recipe_cup();
        let cup = &mut self.user_session.cup;
        if undone.is_none() && !before.changes.is_empty() && cup.changes.is_empty() {
            *cup = before.clone();
            cup.apply(&CupEvent::Saved);
            self.cup_ended_at = Some(self.clock);
            self.picked_shot_saved = was;
        }
        if self.user_session.cup != before {
            out.events.push(Event::CupChanged);
        }
    }

    /// What Save writes for the one Shot of `stored`, armed or only picked:
    /// `None` when this cup's changes aren't its.
    pub(super) fn recipe_shot_to_save(&self, stored: &RecipeDoc) -> Option<ShotToSave> {
        let shot = self
            .effective_shot()
            .filter(|s| s.scope.recipe_id == stored.id && s.ours)?;
        let changes = shot_to_save(&shot.cup, shot.weighed);
        let (scope, cup) = (shot.scope, shot.cup);
        let profile = if scope.in_run {
            self.user_session.recipe_shot_profiles.get(&scope.step_id)?
        } else {
            &self.picked_shot.as_ref()?.profile
        };
        let kept = cup.recipe_shot.as_ref().is_some_and(|s| !s.yield_set);
        Some(ShotToSave {
            as_ratio: kept && !scope.own.yield_mode.is_grams() && changes.yield_g.is_some(),
            profile: profile.clone(),
            step_id: scope.step_id,
            changes,
        })
    }

    /// The picked recipe's one Shot, from what the shell sent with the pick.
    pub(super) fn picked_shot_of(
        doc: &RecipeDoc,
        profiles: &BTreeMap<String, CremaProfile>,
    ) -> Option<PickedShot> {
        let step = one_shot_step(doc)?;
        Some(PickedShot {
            recipe_id: doc.id.clone(),
            step_id: step.id.clone(),
            profile: profiles.get(&step.id)?.clone(),
            body: shot_prepare::step_profile(doc, profiles, &step.id)?,
        })
    }

    /// The run whose Shot Brew shows: in progress, or armed and picked.
    fn run_on_brew(&self) -> Option<&RecipeRun> {
        self.recipe_selected_run().filter(|run| {
            let picked = self.recipe_picked.as_ref();
            matches!(run.phase(), RunPhase::Running | RunPhase::Paused)
                || (run.phase() == RunPhase::Armed
                    && picked.is_none_or(|p| p.doc.id == run.doc().id))
        })
    }

    /// The Shot step this cup's values are for: the run's, else the picked
    /// recipe's. `None` with a profile on Brew, for a recipe with none or
    /// several, one whose profile isn't known, and on a mirror.
    pub(crate) fn recipe_shot_scope(&self) -> Option<ShotScope> {
        if self.read_only {
            return None;
        }
        if let Some(run) = self.run_on_brew() {
            let step = one_shot_step(run.doc())?;
            let body = self.recipe_step_profile(&step.id)?;
            let saved = run.saved_shot(&step.id).unwrap_or_default();
            return Some(ShotScope {
                recipe_id: run.doc().id.clone(),
                step_id: step.id.clone(),
                own: de1_domain::effective_crema_profile(&body, &saved.changes),
                body,
                saved,
                in_run: true,
            });
        }
        self.picked_shot.as_ref().map(|p| ShotScope {
            recipe_id: p.recipe_id.clone(),
            step_id: p.step_id.clone(),
            body: p.body.clone(),
            saved: SavedShot::default(),
            own: p.body.clone(),
            in_run: false,
        })
    }

    /// What the one Shot of the recipe on Brew runs for this cup; `None` as
    /// [`Self::recipe_shot_scope`].
    pub(crate) fn effective_shot(&self) -> Option<EffectiveShot> {
        let scope = self.recipe_shot_scope()?;
        let ours = self.cup_is_for(&scope);
        let locked = self.recipe_shot_locked(&scope);
        let cup = &self.user_session.cup;
        let mut cup = CupState {
            // Beans weighed once it was made are the next shot's.
            dose_reading: self
                .recipe_shot_weigh(&scope)
                .filter(|_| !(ours && self.shot_made(&scope))),
            ..if ours {
                cup.clone()
            } else {
                CupState::default()
            }
        };
        let reading = cup.dose_reading;
        if !locked {
            settle_recipe_shot(&scope.own, &mut cup, reading);
        }
        Some(EffectiveShot {
            weighed: shot_cup_weighed(&cup, reading),
            scope,
            cup,
            ours,
            reading,
            locked,
        })
    }

    /// `scope`'s shot was made: another step of its run is next.
    fn shot_made(&self, scope: &ShotScope) -> bool {
        scope.in_run
            && !self.shot_going()
            && self.recipe_selected_run().is_some_and(|run| {
                !run.shot_unsettled()
                    && run
                        .pending_shot()
                        .is_none_or(|pending| pending.step_id != scope.step_id)
            })
    }

    /// A shot was asked for, runs, or settles its result.
    fn shot_going(&self) -> bool {
        self.starting_mode() == Some(ActiveMode::Espresso)
            || self
                .flow_lock()
                .is_some_and(|lock| lock.reason == PickLockReason::Shot)
    }

    /// The shot going is a profile's, from the group head, with the recipe
    /// picked and no run armed: none of the recipe's values are in it.
    pub(crate) fn shot_going_without(&self, scope: &ShotScope) -> bool {
        !scope.in_run && self.shot_going()
    }

    /// `scope`'s shot was started, or is done, or another one is going:
    /// nothing changes its values.
    pub(crate) fn recipe_shot_locked(&self, scope: &ShotScope) -> bool {
        self.shot_going()
            || (scope.in_run
                && self.recipe_selected_run().is_none_or(|run| {
                    // The DE1 was lost during it: it may still be pouring.
                    run.shot_unsettled()
                        || run
                            .pending_shot()
                            .is_none_or(|pending| pending.step_id != scope.step_id)
                }))
    }

    /// A recipe's shot was asked for and hasn't begun: a weigh is the next
    /// cup's already.
    pub(crate) fn recipe_shot_starting(&self) -> bool {
        self.starting_mode() == Some(ActiveMode::Espresso)
            && self.recipe_shot_scope().is_some_and(|s| s.in_run)
    }

    /// Why this cup's values can't change now, in words; `None` when they
    /// can. For a change that comes without its recipe: Quick Controls and
    /// Reset all.
    #[must_use]
    pub fn cup_change_refusal(&self) -> Option<String> {
        if self.cup_locked() {
            Some(SHOT_DOSE_LOCKED.to_owned())
        } else if self.no_profile_for_shot() {
            Some(de1_domain::NO_PROFILE_ISSUE.to_owned())
        } else {
            None
        }
    }

    /// Why a remote's `adjustCup` or `resetCup` is refused; `None` with a
    /// profile on Brew. They name no recipe, and the one the remote shows may
    /// not be the one picked here: `setShotStep` names it.
    #[must_use]
    pub fn remote_cup_refusal(&self) -> Option<String> {
        self.cup_change_refusal().or_else(|| {
            let shot = self.recipe_shot_scope();
            shot.map(|_| SHOT_CUP_NAMELESS.to_owned())
        })
    }

    /// This cup's values are what the recipe's shot started with.
    pub(crate) fn cup_locked(&self) -> bool {
        self.recipe_shot_scope()
            .is_some_and(|scope| self.recipe_shot_locked(&scope))
    }

    /// The recipe on Brew has one Shot that takes Brew's profile, and there is
    /// none. Its Start is refused, and so is a value: it would be a change of
    /// a profile's cup, in place of the recipe's.
    pub(crate) fn no_profile_for_shot(&self) -> bool {
        if self.read_only {
            return false;
        }
        let (doc, profiles) = if let Some(run) = self.run_on_brew() {
            (run.doc(), &self.user_session.recipe_shot_profiles)
        } else if let Some(super::PickedRecipe {
            doc,
            shot_profiles: Some(profiles),
        }) = self.recipe_picked.as_deref()
        {
            (doc, profiles)
        } else {
            return false;
        };
        one_shot_step(doc).is_some_and(|step| {
            matches!(&step.kind, StepKind::Shot(shot) if shot_prepare::takes_brews_profile(doc, shot))
                && !profiles.contains_key(&step.id)
        })
    }

    /// This cup's changes are for `scope`'s step.
    fn cup_is_for(&self, scope: &ShotScope) -> bool {
        self.user_session
            .cup
            .is_for_step(&scope.recipe_id, &scope.step_id)
    }

    /// This cup's changes are for the Shot step prepared on the DE1, which
    /// runs `profile_id`.
    pub(crate) fn cup_is_for_prepared(&self, profile_id: Option<&str>) -> bool {
        let session = &self.user_session;
        let (Some(prepared), Some(run)) = (&session.recipe_prepared, session.recipe_run.as_ref())
        else {
            return false;
        };
        Some(prepared.profile_id.as_str()) == profile_id
            && session.cup.is_for_step(&run.doc().id, &prepared.step_id)
    }

    /// The step prepared on the DE1 is a recipe's one Shot: a profile's own
    /// changes aren't its.
    fn one_shot_prepared(&self, profile_id: Option<&str>) -> bool {
        let session = &self.user_session;
        let (Some(prepared), Some(run)) = (&session.recipe_prepared, session.recipe_run.as_ref())
        else {
            return false;
        };
        Some(prepared.profile_id.as_str()) == profile_id
            && one_shot_step(run.doc()).is_some()
            && self.run_on_brew().is_some()
    }

    /// This cup's changes are what a shot on the desired `profile_id` runs.
    pub(crate) fn cup_applies(&self, profile_id: Option<&str>) -> bool {
        let cup = &self.user_session.cup;
        if cup.recipe_shot.is_some() {
            return self.cup_is_for_prepared(profile_id);
        }
        cup.applies_to(profile_id) && !self.one_shot_prepared(profile_id)
    }

    /// The weigh `scope`'s shot would take: none while a hand brew of the same
    /// recipe is still to have it.
    fn recipe_shot_weigh(&self, scope: &ShotScope) -> Option<DoseReading> {
        let brews = if scope.in_run {
            self.brew_waits_on_cup_dose()
        } else {
            (self.picked_brew.as_ref()).is_some_and(|b| b.weighs && self.typed_for(b).is_none())
        };
        self.user_session.cup.dose_reading.filter(|_| !brews)
    }

    /// The scale's reading, if there is one, is for `scope`'s shot.
    pub(crate) fn recipe_shot_weighs(&self, scope: &ShotScope) -> bool {
        self.recipe_shot_weigh(scope).is_some()
    }

    /// Keep this cup's changes for a recipe's Shot as [`Self::effective_shot`]
    /// puts them in order, after anything they go by changed: what is saved
    /// with the cup, and what an accepted Start runs. Not once it was: they
    /// are what it runs.
    pub(crate) fn settle_recipe_cup(&mut self) {
        let Some(shot) = self.effective_shot().filter(|s| s.ours && !s.locked) else {
            return;
        };
        self.user_session.cup = CupState {
            dose_reading: self.user_session.cup.dose_reading,
            ..shot.cup
        };
    }

    /// The run was moved by a tap. A shot that Redo or Back opened again
    /// begins with the beans weighed since, so what the DE1 is to hold follows
    /// before its Start shows.
    pub(super) fn recipe_shot_reopened(&mut self, out: &mut CoreOutput) {
        let before = self.user_session.cup.clone();
        self.settle_recipe_cup();
        if self.user_session.cup != before {
            out.events.push(Event::CupChanged);
            self.refresh_cup_targets(self.clock, out);
        }
    }

    /// The Shot step a change names, while it is the one on Brew.
    fn recipe_shot_named(&self, recipe_id: &str, step_id: &str) -> Result<ShotScope, String> {
        self.recipe_shot_scope()
            .filter(|s| s.recipe_id == recipe_id && s.step_id == step_id)
            .ok_or_else(|| {
                let why = if self.no_profile_for_shot() {
                    de1_domain::NO_PROFILE_ISSUE
                } else {
                    SHOT_DOSE_OTHER_RECIPE
                };
                why.to_owned()
            })
    }

    /// Reset all ([`Self::reset_cup`]) from a remote that names the Shot step
    /// it shows.
    ///
    /// # Errors
    /// The words: another recipe is on Brew, or its shot has started and no
    /// milk is left to put back.
    pub(super) fn reset_recipe_cup(
        &mut self,
        recipe_id: &str,
        step_id: &str,
        now: Duration,
    ) -> Result<CoreOutput, String> {
        let scope = self.recipe_shot_named(recipe_id, step_id)?;
        if self.recipe_shot_locked(&scope) && self.cup_milk_items("g").is_empty() {
            return Err(SHOT_DOSE_LOCKED.to_owned());
        }
        Ok(self.reset_cup(now))
    }

    /// Set (`Some`) or clear a value of Shot step `step_id` of `recipe_id` for
    /// this cup, or keep or scale its yield: from this device or a remote. It
    /// takes effect at once, and starts nothing.
    ///
    /// # Errors
    /// The words for the person: another recipe is on Brew, its shot has
    /// started, or the value is out of range. Nothing changes then.
    pub fn set_recipe_shot(
        &mut self,
        recipe_id: &str,
        step_id: &str,
        set: RecipeShotSet,
        now: Duration,
        wall_ms: u64,
    ) -> Result<CoreOutput, String> {
        let scope = self.recipe_shot_named(recipe_id, step_id)?;
        if self.recipe_shot_locked(&scope) {
            return Err(SHOT_DOSE_LOCKED.to_owned());
        }
        if let RecipeShotSet::Value {
            field,
            value: Some(v),
        } = set
            && let Some(why) = shot_dose_error(field, v)
        {
            return Err(why);
        }
        self.note_wall_clock(now, wall_ms);
        let event = CupEvent::SetRecipeShot {
            recipe_id: scope.recipe_id,
            step_id: scope.step_id,
            profile_id: scope.own.id,
            set,
            now_ms: wall_ms,
        };
        Ok(self.cup_event(&event, now))
    }

    /// The JSON face of [`Self::set_recipe_shot`]: `{ recipeId, stepId, field,
    /// value }` (no `value`: clear it, ↺) or `{ recipeId, stepId, keepYield }`
    /// in, a `CoreOutput` out.
    ///
    /// # Errors
    /// On malformed input, and as [`Self::set_recipe_shot`].
    pub fn set_recipe_shot_json(
        &mut self,
        request: &str,
        now_ms: u64,
        wall_ms: u64,
    ) -> Result<CoreOutput, String> {
        let r: RecipeShotRequest = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let set = match (r.field, r.keep_yield) {
            (Some(field), None) => RecipeShotSet::Value {
                field,
                value: r.value,
            },
            (None, Some(keep)) if r.value.is_none() => RecipeShotSet::KeepYield { keep },
            _ => return Err("a shot change is one value or keepYield".to_owned()),
        };
        let now = ms_to_duration(now_ms);
        self.set_recipe_shot(&r.recipe_id, &r.step_id, set, now, wall_ms)
    }

    /// An editor of the recipe's values was opened, here or on a remote: hot
    /// water that would start by itself (#864) now waits for a Start, even if
    /// nothing is changed. Water already asked for goes on.
    pub fn recipe_editor_opened(&mut self, now: Duration) -> CoreOutput {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        if !self.read_only {
            self.cancel_water_follow(Some(de1_domain::water_follow::FollowWait::Edited));
            self.tell_water_follow(&mut out);
        }
        out
    }

    /// What this cup's shot of `doc`, picked and not armed yet, will run:
    /// its rows, and the water behind it, say so before Start.
    pub(super) fn put_picked_shot(&self, doc: &RecipeDoc, cup: &mut ResolveCup) {
        let shot = self.effective_shot();
        let Some(shot) = shot.filter(|s| s.scope.recipe_id == doc.id && !s.scope.in_run) else {
            return;
        };
        let (scope, shot) = (&shot.scope, shot.resolved(&BrewDefaults::default()));
        if shot.yield_g.value > 0.0 {
            cup.shot_targets
                .insert(scope.step_id.clone(), shot.yield_g.value);
        }
        if shot.dose.from == de1_domain::Level::Cup {
            cup.shot_doses
                .insert(scope.step_id.clone(), shot.dose.value);
        }
    }

    /// The one Shot of `doc` on its card, for this cup; `None` when Brew shows
    /// another recipe, or this one has none.
    pub(super) fn recipe_shot_card(
        &self,
        doc: &RecipeDoc,
        resolved: &ResolvedRecipe,
        units: &ViewUnits,
    ) -> Option<RecipeShotView> {
        let shot = self
            .effective_shot()
            .filter(|s| s.scope.recipe_id == doc.id)?;
        let mut cup = shot.resolved(&BrewDefaults::default());
        let (scope, open) = (&shot.scope, !shot.locked);
        let step = resolved.steps.iter().find(|s| s.id == scope.step_id)?;
        if !open {
            // What it runs, or ran, whatever was weighed since.
            cup.dose.value = step.shot_dose_g.unwrap_or(scope.own.dose);
            cup.yield_g.value = step.shot_out_g.unwrap_or(cup.yield_g.value);
        }
        let weigh = shot.reading.filter(|r| !r.spent);
        let run = scope.in_run.then(|| self.recipe_selected_run()).flatten();
        // Under a typed dose only: the weigh is what "Back to" goes back to.
        let typed = shot.dose_typed();
        Some(recipe_shot_view(&ShotDoseInput {
            doc,
            step_id: &scope.step_id,
            resolved,
            own: &scope.own,
            cup: &cup,
            shot: shot.cup.recipe_shot.as_ref(),
            weighed: open && shot.weighed,
            weighed_g: weigh.map(|r| r.g).filter(|_| typed),
            poured_g: run.and_then(|run| run.poured_g(&scope.step_id)),
            open,
            units,
        }))
    }

    /// The Steam steps set for this cup, for the chip and its list.
    pub(crate) fn cup_milk_items(&self, unit: &str) -> Vec<CupMilkItem> {
        let Some(run) = self.run_on_brew().filter(|_| !self.read_only) else {
            return Vec::new();
        };
        run.steam_open()
            .map(|(id, set)| milk_item(id, set, unit))
            .collect()
    }

    /// What the recipe has for the Steam steps the cup that is Done had set:
    /// the next one goes back to that. Only on that recipe.
    pub(crate) fn cup_ended_milk(&self, ended: &EndedCup, unit: &str) -> Vec<CupMilkItem> {
        let Some(run) = self.run_on_brew().filter(|run| {
            !self.read_only && ended.steam_recipe_id.as_deref() == Some(run.doc().id.as_str())
        }) else {
            return Vec::new();
        };
        (ended.steam.iter())
            .filter_map(|was| {
                let step = run.doc().steps.iter().find(|s| s.id == was.step_id)?;
                let StepKind::Steam(own) = &step.kind else {
                    return None;
                };
                let own = match was.set {
                    SteamSetTo::MilkG(_) => SteamSetTo::MilkG(own.milk_g?),
                    SteamSetTo::SteamS(_) => SteamSetTo::SteamS(own.steam_s?),
                };
                (own != was.set).then(|| milk_item(&was.step_id, own, unit))
            })
            .collect()
    }

    /// Set the Steam steps `steam` of the run on Brew; the ones it can't take
    /// any more stay. What the changed ones were.
    pub(crate) fn put_steam_steps(
        &mut self,
        steam: &[(String, Option<SteamSetTo>)],
        now: Duration,
        out: &mut CoreOutput,
    ) -> Vec<SavedSteam> {
        let Some(run) = self.run_on_brew() else {
            return Vec::new();
        };
        let run_id = run.run_id().to_owned();
        let was: Vec<SavedSteam> = run
            .steam_open()
            .map(|(id, set)| SavedSteam {
                step_id: id.to_owned(),
                set,
            })
            .collect();
        // The DE1's steam has these numbers already.
        if self.starting_mode() == Some(ActiveMode::Steam) {
            return Vec::new();
        }
        let standing_g = self.standing_milk_g();
        let at = self.recipe_now(self.clock.max(now));
        let mut changed = Vec::new();
        for (id, to) in steam {
            let done = self
                .change_recipe_run(|run| run.set_steam_step(&run_id, id, *to, standing_g, at))
                .is_some_and(|r| r.is_ok());
            if done {
                changed.extend(was.iter().filter(|s| s.step_id == *id).cloned());
            }
        }
        if !steam.is_empty() {
            let o = self.steam_hotwater_targets_changed();
            out.events.extend(o.events);
            out.commands.extend(o.commands);
            // The run holds them: its checkpoint goes with the next tick.
            self.steam_milk.save_owed = true;
        }
        changed
    }
}
