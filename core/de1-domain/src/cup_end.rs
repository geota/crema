//! When this cup's one-off changes end (settings-layering §2.4, O3, #659):
//! the pure state machine `de1-app`'s cup state runs, and the shared
//! conformance suite replays ([`cup_end_json`]).
//!
//! A one-off is about this cup on this profile. The cup **ends** (its changes
//! cleared, a [`CupEnded`] returned for the reset line, Save and Undo) on:
//! - a kept shot: `ShotCompleted` with disposition `Record` ([`CupEndReason::Done`]),
//!   which also spends the dose reading;
//! - Save, after the write ([`CupEndReason::Saved`]);
//! - Reset, or ↺ on the last value ([`CupEndReason::Reset`]);
//! - a change of the cup's profile ([`CupEndReason::ProfileChanged`]).
//!
//! The cup **stays** on an aborted or skipped shot, a bag or grinder pick that
//! keeps the profile (the shell sends no profile pick then), the DE1 going to
//! sleep (O3: nothing here hears it), and a reload (the state is persisted).
//! A **maintenance profile** (`Cleaning`, `Calibrate`) sets the cup aside: its
//! run applies none of the changes and clears none, and they come back when
//! the cup's profile returns. Another drink profile picked instead is a
//! profile change.
//!
//! A dial-in plan is a profile pick followed by setting this cup from the
//! shot, so the pick's end never clears the dial-in values.
//!
//! The last ended set is kept for [`CupEvent::Undo`] until the next end or the
//! next shot start, and for at most [`CUP_UNDO_WINDOW`] (X20).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::brew_layers::DoseReading;
use crate::effective_profile::{CupChanges, set_ratio_override, set_yield_override};
use crate::recipe_quick_save::SavedSteam;
use crate::shot::ShotDisposition;

/// How long a cup end's Undo lasts, at most (X20, owner 2026-12-04): the
/// next change, end or shot start closes it sooner.
pub const CUP_UNDO_WINDOW: Duration = Duration::from_secs(30);

/// One value of this cup.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CupField {
    /// Dose, grams.
    Dose,
    /// Yield, grams (clears a ratio).
    Yield,
    /// Yield as a ratio (clears a grams yield).
    Ratio,
    /// Brew temperature, °C.
    BrewTemp,
    /// Pre-infusion, seconds.
    Preinf,
}

/// Why this cup's changes ended.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CupEndReason {
    /// A kept shot completed.
    Done,
    /// Save wrote them to their owner.
    Saved,
    /// Reset, or ↺ on the last value.
    Reset,
    /// The cup's profile changed.
    ProfileChanged,
}

/// What an end cleared: the reset line names it, and Save and Undo use it.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupEnded {
    /// Why the cup ended.
    pub reason: CupEndReason,
    /// The changes it cleared.
    pub ended: CupChanges,
    /// The hand brew's typed dose it cleared, grams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_g: Option<f32>,
}

/// Why the last end can't be undone now.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CupUndoRefusal {
    /// The words for the person.
    pub message: String,
    /// It can be again once the shot that was started ends without one: the
    /// Undo stays on offer.
    pub waits: bool,
}

/// An ended set, kept for Undo.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EndedCup {
    /// The changes.
    pub changes: CupChanges,
    /// The profile they were set on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// When the dose was typed, Unix ms.
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_typed_at_ms: Option<u64>,
    /// The typed dose's place in the dose order.
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_typed_seq: Option<u64>,
    /// When a value last changed, Unix ms.
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_at_ms: Option<u64>,
    /// Why it ended (#662: the reset line follows a kept shot only). `None`
    /// on a set saved before #662.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<CupEndReason>,
    /// The dose typed for a hand brew.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew: Option<BrewTyped>,
    /// The recipe's Shot step the changes were for; `None` = a profile's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_shot: Option<RecipeShotCup>,
    /// The recipe [`Self::steam`] is of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steam_recipe_id: Option<String>,
    /// The Steam steps Reset all put back to the recipe, or that the cup made
    /// had set, with what they had.
    #[typeshare(serialized_as = "Option<Json>")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steam: Vec<SavedSteam>,
}

/// The recipe's Shot step [`CupState::changes`] are for (#1494), and how their
/// yield follows the dose ([`crate::recipe_shot_cup`]). Set on the picked recipe
/// before it is armed, they are its run's once it is, until Done.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeShotCup {
    /// The recipe.
    pub recipe_id: String,
    /// Its Shot step.
    pub step_id: String,
    /// "Keep 36 g" (`true`) or "Scale to 40 g" (`false`), as the person chose;
    /// `None`: a typed dose scales the yield, a weighed one goes by the
    /// recipe's own mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_yield: Option<bool>,
    /// The person set the yield or ratio itself. Else what `changes` has
    /// follows from the dose.
    pub yield_set: bool,
    /// The place of the last typed dose or choice in the dose order
    /// ([`CupState::seq`]): a newer weigh replaces both.
    #[typeshare(serialized_as = "U64")]
    pub seq: u64,
    /// The dose in `changes` is a weigh's, kept when its time was up: nobody
    /// typed it, so it is never saved, and it goes when the weigh is used.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dose_weighed: bool,
}

/// What [`CupEvent::SetRecipeShot`] sets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "set", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RecipeShotSet {
    /// One value; `None` clears it (↺).
    Value {
        /// The value.
        field: CupField,
        /// Its new value.
        value: Option<f32>,
    },
    /// "Keep 36 g" (`true`), or "Scale to 40 g" (`false`).
    KeepYield {
        /// Keep the recipe's yield.
        keep: bool,
    },
}

/// A dose typed for a hand brew (#1215): this cup's, for one recipe. It isn't
/// the espresso cup's typed dose ([`CupChanges::dose`]), which belongs to a
/// profile.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewTyped {
    /// The dose, grams.
    pub g: f32,
    /// Its place in this cup's dose order ([`CupState::seq`]): a newer weigh
    /// for the brew wins.
    #[typeshare(serialized_as = "U64")]
    pub seq: u64,
    /// The recipe it was typed for.
    pub recipe_id: String,
    /// The recipe's own dose, grams.
    pub recipe_g: f32,
    /// The water stays as the recipe has it.
    #[serde(default)]
    pub keep_water: bool,
    /// The recipe has this dose now (a Save wrote it): no change any more,
    /// unless an Undo puts the recipe's own back.
    #[serde(default)]
    pub saved: bool,
    /// When it was typed, Unix ms.
    #[typeshare(serialized_as = "U64")]
    pub at_ms: u64,
}

/// Beans weighed for a hand brew that takes more than a shot's dose (#1216).
/// Gone once the brew ends, its recipe is left, or a newer weigh counts.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewReading {
    /// The weighed dose, grams.
    pub g: f32,
    /// Its place in this cup's dose order ([`CupState::seq`]).
    #[typeshare(serialized_as = "U64")]
    pub seq: u64,
    /// The recipe it was weighed for: no other one gets it.
    pub recipe_id: String,
}

/// This cup: its one-off changes, the profile they were set on, the dose
/// reading, and the last ended set.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupState {
    /// The one-off changes.
    pub changes: CupChanges,
    /// The profile they were set on; they apply only while it is active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// When the dose was typed, Unix ms (wall clock), for display only.
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_typed_at_ms: Option<u64>,
    /// The typed dose's place in the dose order: the newer of it and a
    /// reading wins (by [`seq`](Self::seq), never the wall clock).
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_typed_seq: Option<u64>,
    /// The dose order so far: each typed dose and each reading takes the
    /// next number, persisted with the cup, so "newest" survives a restart
    /// and a wall clock that steps.
    #[typeshare(serialized_as = "U64")]
    #[serde(skip_serializing_if = "is_zero")]
    pub seq: u64,
    /// The dose scale's reading (#664). It survives every pick, and a kept
    /// shot spends it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_reading: Option<DoseReading>,
    /// A weigh made during a shot (#664), for the next one: its place in the
    /// dose order is taken when it was weighed, so a dose typed after it
    /// still wins, and it becomes [`dose_reading`](Self::dose_reading) when
    /// that shot completes ([`CupEvent::ReleaseHeld`]). Persisted with the
    /// cup, so a restart mid-shot keeps it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_reading: Option<DoseReading>,
    /// A weigh over the Quick Controls range (#1216), for one recipe's hand
    /// brew. A slot of its own: nothing that reads this cup's dose sees it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew_reading: Option<BrewReading>,
    /// The dose typed for a recipe's hand brew (#1215).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew_typed: Option<BrewTyped>,
    /// The recipe's Shot step the changes are for; `None` = the profile
    /// [`profile_id`](Self::profile_id) on its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_shot: Option<RecipeShotCup>,
    /// When a value last changed, Unix ms (the "Set yesterday" chip, L4-2).
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_at_ms: Option<u64>,
    /// The last ended set, for Undo, until the next end or shot start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_ended: Option<EndedCup>,
}

/// What happens to this cup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CupEvent {
    /// Set (`Some`) or clear (`None`, ↺) one value, on the profile now
    /// active. Clearing the last value is a Reset.
    SetValue {
        /// The value.
        field: CupField,
        /// Its new value; `None` clears it.
        value: Option<f32>,
        /// The active profile's id.
        profile_id: Option<String>,
        /// The active profile is a maintenance one: the cup is set aside
        /// and the set is refused.
        #[serde(default)]
        maintenance: bool,
        /// Now, Unix ms (wall clock).
        now_ms: u64,
    },
    /// Set or clear a value of a recipe's one Shot step for this cup (#1494).
    /// Changes of anything else end first. The caller settles what follows
    /// from the dose ([`crate::recipe_shot_cup::settle_recipe_shot`]).
    SetRecipeShot {
        /// The recipe.
        recipe_id: String,
        /// Its Shot step.
        step_id: String,
        /// The profile the step runs.
        profile_id: String,
        /// What to set.
        set: RecipeShotSet,
        /// Now, Unix ms.
        now_ms: u64,
    },
    /// The dose scale's reading for a recipe's one Shot step is too old to
    /// count as weighed: its grams stay as the step's dose
    /// ([`RecipeShotCup::dose_weighed`]).
    WeighKept {
        /// The recipe.
        recipe_id: String,
        /// Its Shot step.
        step_id: String,
        /// The profile the step runs.
        profile_id: String,
        /// Now, Unix ms.
        now_ms: u64,
    },
    /// Another recipe, or a profile, is picked: the changes of a recipe's
    /// step end. `to_shot`: the pick is a recipe with one Shot step, whose
    /// values this cup's are from now on, so a profile's end too.
    RecipeShotLeft {
        /// The pick is a recipe with one Shot step.
        to_shot: bool,
        /// The hand brew's typed dose was for the recipe left too: it ends
        /// with them, for one Undo.
        brew_left: bool,
    },
    /// The dose scale weighed `g` grams.
    Weigh {
        /// The reading, grams.
        g: f32,
        /// Now, Unix ms.
        now_ms: u64,
    },
    /// The dose scale weighed `g` grams for the hand brew of `recipe_id`,
    /// more than a shot's dose.
    WeighBrew {
        /// The reading, grams.
        g: f32,
        /// The recipe it is for.
        recipe_id: String,
        /// The reading of the same beans before the last were added, by its
        /// `seq`: it was never a dose.
        replaces: Option<u64>,
    },
    /// The recipe the brew's weigh or typed dose was for is no longer picked.
    BrewLeft,
    /// A dose typed for the hand brew of `recipe_id` (#1215); `None` ends it.
    TypeBrew {
        /// The dose, grams.
        g: Option<f32>,
        /// The recipe it is for.
        recipe_id: String,
        /// That recipe's own dose, grams.
        recipe_g: f32,
        /// Keep the recipe's water.
        keep_water: bool,
        /// Now, Unix ms.
        now_ms: u64,
    },
    /// The recipe `recipe_id` is stored with a dose of `recipe_g` now.
    BrewRecipeDose {
        /// The recipe.
        recipe_id: String,
        /// Its own dose, grams.
        recipe_g: f32,
    },
    /// The dose scale weighed `g` grams during a shot: held for the next
    /// one, its place in the dose order taken now.
    WeighHeld {
        /// The reading, grams.
        g: f32,
        /// Now, Unix ms.
        now_ms: u64,
    },
    /// The shot a weigh was held for completed (or ended unfinished): the
    /// held weigh is the reading now.
    ReleaseHeld,
    /// Following stopped filling the dose ("Fill Brew's dose" off): a held
    /// weigh is let go.
    DropHeld,
    /// A profile was picked (a profile pick, a bag pick that loads its
    /// linked profile, a dial-in plan's pick).
    ProfilePicked {
        /// Its id; `None` = no profile, which changes nothing.
        profile_id: Option<String>,
        /// A `Cleaning` or `Calibrate` profile: the cup is set aside.
        maintenance: bool,
    },
    /// A recipe moved on to another Shot step: the one-offs were the last
    /// step's (settings-layering §2.14), even on the same profile.
    RecipeStepChanged,
    /// A shot started: the Undo window closes.
    ShotStarted,
    /// A shot completed.
    ShotCompleted {
        /// Its disposition: only `Record` is a kept shot.
        disposition: ShotDisposition,
        /// The profile it ran.
        profile_id: Option<String>,
        /// It ran a maintenance profile.
        maintenance: bool,
        /// The changes as they were at the shot's stop: what this cup ran,
        /// and all a kept shot ends. A value changed after the stop (during
        /// the drip settle) is the next cup's and stays. `None` = the
        /// changes now.
        #[serde(default)]
        at_stop: Option<CupChanges>,
        /// The dose reading was taken before the shot started: only then
        /// does a kept shot spend it (a weigh during the shot is the next
        /// cup's).
        #[serde(default = "yes")]
        reading_before_start: bool,
    },
    /// The owning recipe run ended. Its component shots use up only the
    /// weigh they ran with (#861), not the cup: the runner's one close does. Use the state at the run's actual
    /// ending boundary, even if its final shot was assembled after settling.
    RecipeEnded {
        /// Changes to end; a newer edit stays for the next cup.
        at_end: CupChanges,
        /// The reading that belongs to the ended cup, by persisted dose
        /// order. Never spend a newer or held reading by accident.
        reading_seq: Option<u64>,
    },
    /// Save wrote the changes to their owner.
    Saved,
    /// Save wrote `wrote` to a recipe's step: the values still as written
    /// end, and one changed since stays (settings-layering §2.9).
    SavedToStep {
        /// What Save wrote.
        wrote: CupChanges,
    },
    /// Reset all.
    Reset,
    /// Restore the last ended set.
    Undo,
}

impl CupState {
    /// Whether the changes apply on the profile `profile_id` run on its own:
    /// there are none, or they were set on it. A recipe step's never do.
    #[must_use]
    pub fn applies_to(&self, profile_id: Option<&str>) -> bool {
        self.changes.is_empty()
            || (self.recipe_shot.is_none() && self.profile_id.as_deref() == profile_id)
    }

    /// The changes are for Shot step `step_id` of recipe `recipe_id`.
    #[must_use]
    pub fn is_for_step(&self, recipe_id: &str, step_id: &str) -> bool {
        (self.recipe_shot.as_ref())
            .is_some_and(|s| s.recipe_id == recipe_id && s.step_id == step_id)
    }

    /// End the cup for `reason`: keep the set for Undo and clear it. `None`
    /// when there was nothing to end.
    fn end(&mut self, reason: CupEndReason) -> Option<CupEnded> {
        let recipe_shot = self.recipe_shot.take();
        if self.changes.is_empty() {
            return None;
        }
        let ended = self.changes;
        self.last_ended = Some(EndedCup {
            changes: ended,
            profile_id: self.profile_id.take(),
            dose_typed_at_ms: self.dose_typed_at_ms.take(),
            dose_typed_seq: self.dose_typed_seq.take(),
            changed_at_ms: self.changed_at_ms.take(),
            reason: Some(reason),
            recipe_shot,
            ..EndedCup::default()
        });
        self.changes = CupChanges::default();
        Some(CupEnded {
            reason,
            ended,
            brew_g: None,
        })
    }

    /// A kept shot ran `ran` (the changes at its stop), or Save wrote it: end
    /// the values still as they were then, and keep what changed since, which is the next cup's. The
    /// yield and ratio count as one value. A cup already ended in between
    /// (a Reset or Save in the drip settle) has nothing left as it ran: then
    /// nothing ends and the Undo set stays.
    fn end_as_were(&mut self, reason: CupEndReason, ran: CupChanges) -> Option<CupEnded> {
        let now = self.changes;
        let pair = |c: &CupChanges| (c.yield_g, c.ratio);
        let same = |a: Option<f32>, b: Option<f32>| a.is_some() && a == b;
        let mut ended = CupChanges::default();
        let mut next = now;
        if same(ran.dose, now.dose) {
            ended.dose = now.dose;
            next.dose = None;
        }
        if same(ran.brew_temp, now.brew_temp) {
            ended.brew_temp = now.brew_temp;
            next.brew_temp = None;
        }
        if same(ran.preinf, now.preinf) {
            ended.preinf = now.preinf;
            next.preinf = None;
        }
        if now.yield_target().is_some() && pair(&ran) == pair(&now) {
            ended.yield_g = now.yield_g;
            ended.ratio = now.ratio;
            next.yield_g = None;
            next.ratio = None;
        }
        if ended.is_empty() {
            return None;
        }
        self.last_ended = Some(EndedCup {
            changes: ended,
            profile_id: self.profile_id.clone(),
            dose_typed_at_ms: self.dose_typed_at_ms,
            dose_typed_seq: self.dose_typed_seq,
            changed_at_ms: self.changed_at_ms,
            reason: Some(reason),
            recipe_shot: self.recipe_shot.clone(),
            ..EndedCup::default()
        });
        self.changes = next;
        if next.dose.is_none() {
            self.dose_typed_at_ms = None;
            self.dose_typed_seq = None;
        }
        if next.is_empty() {
            self.profile_id = None;
            self.changed_at_ms = None;
            self.recipe_shot = None;
        }
        Some(CupEnded {
            reason,
            ended,
            brew_g: None,
        })
    }

    /// Apply one event; the end it caused, if any.
    pub fn apply(&mut self, event: &CupEvent) -> Option<CupEnded> {
        match event {
            CupEvent::SetValue {
                field,
                value,
                profile_id,
                maintenance,
                now_ms,
            } => self.set_value(*field, *value, profile_id.as_deref(), *maintenance, *now_ms),
            CupEvent::SetRecipeShot {
                recipe_id,
                step_id,
                profile_id,
                set,
                now_ms,
            } => self.set_recipe_shot(recipe_id, step_id, profile_id, *set, *now_ms),
            CupEvent::WeighKept {
                recipe_id,
                step_id,
                profile_id,
                now_ms,
            } => self.weigh_kept(recipe_id, step_id, profile_id, *now_ms),
            CupEvent::RecipeShotLeft { to_shot, brew_left } => {
                let left = self.recipe_shot.is_some() || *to_shot;
                let ended = left.then(|| self.end(CupEndReason::ProfileChanged));
                if !*brew_left {
                    return ended.flatten();
                }
                self.brew_reading = None;
                let brew = self.brew_typed.take().filter(|b| !b.saved);
                self.with_brew(CupEndReason::ProfileChanged, ended.flatten(), brew)
            }
            CupEvent::Weigh { g, now_ms } => {
                if g.is_finite() && *g > 0.0 {
                    self.weigh_ends_undo();
                    self.seq += 1;
                    self.brew_reading = None;
                    self.dose_reading = Some(DoseReading {
                        g: *g,
                        at_ms: *now_ms,
                        seq: self.seq,
                        spent: false,
                    });
                }
                None
            }
            CupEvent::WeighBrew {
                g,
                recipe_id,
                replaces,
            } => {
                if g.is_finite() && *g > 0.0 {
                    let same = |r: &mut DoseReading| !r.spent && Some(r.seq) == *replaces;
                    self.dose_reading.take_if(same);
                    self.held_reading.take_if(same);
                    self.seq += 1;
                    self.brew_reading = Some(BrewReading {
                        g: *g,
                        seq: self.seq,
                        recipe_id: recipe_id.clone(),
                    });
                }
                None
            }
            CupEvent::BrewLeft => {
                self.brew_reading = None;
                self.end_brew(CupEndReason::ProfileChanged)
            }
            CupEvent::TypeBrew {
                g: None, recipe_id, ..
            } => {
                let theirs = |b: &BrewTyped| b.recipe_id == *recipe_id;
                if self.brew_typed.as_ref().is_some_and(theirs) {
                    self.end_brew(CupEndReason::Reset)
                } else {
                    None
                }
            }
            CupEvent::TypeBrew {
                g: Some(g),
                recipe_id,
                recipe_g,
                keep_water,
                now_ms,
            } => {
                if g.is_finite() && *g > 0.0 {
                    self.last_ended = None;
                    self.seq += 1;
                    self.brew_typed = Some(BrewTyped {
                        g: *g,
                        seq: self.seq,
                        recipe_id: recipe_id.clone(),
                        recipe_g: *recipe_g,
                        keep_water: *keep_water,
                        saved: false,
                        at_ms: *now_ms,
                    });
                }
                None
            }
            CupEvent::BrewRecipeDose {
                recipe_id,
                recipe_g,
            } => {
                let same = |a: f32, b: f32| (a - b).abs() < 0.05;
                self.brew_typed.take_if(|b| {
                    if b.recipe_id != *recipe_id {
                        return false;
                    }
                    let (is_typed, is_own) = (same(*recipe_g, b.g), same(*recipe_g, b.recipe_g));
                    if b.saved && !is_typed && !is_own {
                        // Edited since the Save: the recipe's own dose stands.
                        return true;
                    }
                    b.saved = is_typed && !is_own;
                    if !b.saved {
                        b.recipe_g = *recipe_g;
                    }
                    false
                });
                None
            }
            CupEvent::WeighHeld { g, now_ms } => {
                if g.is_finite() && *g > 0.0 {
                    self.seq += 1;
                    self.held_reading = Some(DoseReading {
                        g: *g,
                        at_ms: *now_ms,
                        seq: self.seq,
                        spent: false,
                    });
                }
                None
            }
            CupEvent::DropHeld => {
                self.held_reading = None;
                None
            }
            CupEvent::ReleaseHeld => {
                // A weigh since (after a reset or a relaunch) is newer: it
                // stays, and the held one goes.
                if let Some(held) = self.held_reading.take()
                    && self.dose_reading.is_none_or(|r| held.seq > r.seq)
                {
                    self.weigh_ends_undo();
                    self.dose_reading = Some(held);
                    self.brew_reading.take_if(|b| b.seq < held.seq);
                }
                None
            }
            CupEvent::ProfilePicked {
                profile_id: Some(id),
                maintenance,
            } => {
                if self.applies_to(Some(id)) || *maintenance || self.recipe_shot.is_some() {
                    // The same profile, a maintenance run (set aside), or a
                    // recipe step's changes, which end when it is left.
                    None
                } else {
                    self.end(CupEndReason::ProfileChanged)
                }
            }
            CupEvent::ProfilePicked {
                profile_id: None, ..
            } => None,
            CupEvent::RecipeStepChanged => self.end(CupEndReason::ProfileChanged),
            CupEvent::ShotStarted => {
                self.last_ended = None;
                None
            }
            CupEvent::ShotCompleted {
                disposition,
                profile_id,
                maintenance,
                at_stop,
                reading_before_start,
            } => {
                // A profile's shot while a recipe is picked ran none of the
                // recipe's changes, but may have used the weigh.
                let recipes = self.recipe_shot.is_some();
                if *disposition != ShotDisposition::Record
                    || *maintenance
                    || !(recipes || self.applies_to(profile_id.as_deref()))
                {
                    return None;
                }
                if *reading_before_start && let Some(reading) = &mut self.dose_reading {
                    reading.spent = true;
                }
                if recipes {
                    return None;
                }
                self.end_as_were(CupEndReason::Done, at_stop.unwrap_or(self.changes))
            }
            CupEvent::RecipeEnded {
                at_end,
                reading_seq,
            } => {
                if let Some(reading) = &mut self.dose_reading
                    && Some(reading.seq) == *reading_seq
                {
                    reading.spent = true;
                }
                self.brew_reading.take_if(|b| Some(b.seq) == *reading_seq);
                // It can't be typed while its brew runs, so it was this one's.
                let brew = self.brew_typed.take().filter(|b| !b.saved);
                let ended = self.end_as_were(CupEndReason::Done, *at_end);
                if self.changes.is_empty() {
                    // "Keep 36 g" was that cup's.
                    self.recipe_shot = None;
                }
                self.with_brew(CupEndReason::Done, ended, brew)
            }
            CupEvent::Saved => self.end(CupEndReason::Saved),
            CupEvent::SavedToStep { wrote } => self.end_as_were(CupEndReason::Saved, *wrote),
            CupEvent::Reset => {
                let brew = self.brew_typed.take().filter(|b| !b.saved);
                let ended = self.end(CupEndReason::Reset);
                self.with_brew(CupEndReason::Reset, ended, brew)
            }
            CupEvent::Undo => {
                if let Some(e) = self.last_ended.take() {
                    // A hand brew's dose or milk alone leaves the espresso
                    // cup as it is.
                    let espresso = e.brew.is_none() && e.steam.is_empty();
                    if espresso || !e.changes.is_empty() {
                        self.changes = e.changes;
                        self.profile_id = e.profile_id;
                        self.dose_typed_at_ms = e.dose_typed_at_ms;
                        self.dose_typed_seq = e.dose_typed_seq;
                        self.changed_at_ms = e.changed_at_ms;
                        self.recipe_shot = e.recipe_shot;
                    }
                    if e.brew.is_some() {
                        self.brew_typed = e.brew;
                    }
                }
                None
            }
        }
    }

    /// End the hand brew's typed dose for `reason`, with Undo.
    fn end_brew(&mut self, reason: CupEndReason) -> Option<CupEnded> {
        let brew = self.brew_typed.take().filter(|b| !b.saved)?;
        self.with_brew(reason, None, Some(brew))
    }

    /// `ended` with the hand brew's typed dose that ended with it.
    fn with_brew(
        &mut self,
        reason: CupEndReason,
        ended: Option<CupEnded>,
        brew: Option<BrewTyped>,
    ) -> Option<CupEnded> {
        let Some(brew) = brew else { return ended };
        // With no other value ended, an older set is no longer the last one.
        let last = self.last_ended.take().filter(|_| ended.is_some());
        self.last_ended = Some(EndedCup {
            reason: Some(reason),
            brew: Some(brew.clone()),
            ..last.unwrap_or_default()
        });
        Some(CupEnded {
            reason,
            ended: ended.map(|e| e.ended).unwrap_or_default(),
            brew_g: Some(brew.g),
        })
    }

    /// `steam`, the Steam steps of `recipe_id` set for this cup, ended for
    /// `reason` too: with the values that `ended` just now, for one Undo.
    pub fn steam_ended(
        &mut self,
        reason: CupEndReason,
        recipe_id: String,
        steam: Vec<SavedSteam>,
        ended: bool,
    ) {
        let last = self.last_ended.take().filter(|_| ended);
        self.last_ended = Some(EndedCup {
            reason: Some(reason),
            steam_recipe_id: Some(recipe_id),
            steam,
            ..last.unwrap_or_default()
        });
    }

    /// The weigh's time is up: its grams stay as the step's dose, still
    /// known as the scale's.
    fn weigh_kept(
        &mut self,
        recipe_id: &str,
        step_id: &str,
        profile_id: &str,
        now_ms: u64,
    ) -> Option<CupEnded> {
        let r = self.dose_reading.filter(|r| !r.spent)?;
        let set = RecipeShotSet::Value {
            field: CupField::Dose,
            value: Some(r.g),
        };
        let ended = self.set_recipe_shot(recipe_id, step_id, profile_id, set, now_ms);
        if let Some(shot) = &mut self.recipe_shot {
            shot.dose_weighed = true;
        }
        ended
    }

    /// A weigh is newer than the end of a recipe's values: their Undo would
    /// bring back a dose under it, or only the rest. A Save's is its own.
    fn weigh_ends_undo(&mut self) {
        self.last_ended
            .take_if(|e| e.recipe_shot.is_some() && e.reason != Some(CupEndReason::Saved));
    }

    /// `changes` with `field` set to `value`.
    fn put(&mut self, field: CupField, value: Option<f32>, now_ms: u64) {
        let c = self.changes;
        self.changes = match field {
            CupField::Dose => CupChanges { dose: value, ..c },
            CupField::Yield => set_yield_override(&c, value),
            CupField::Ratio => set_ratio_override(&c, value),
            CupField::BrewTemp => CupChanges {
                brew_temp: value,
                ..c
            },
            CupField::Preinf => CupChanges { preinf: value, ..c },
        };
        if field == CupField::Dose {
            self.dose_typed_at_ms = value.map(|_| now_ms);
            self.dose_typed_seq = value.map(|_| {
                self.seq += 1;
                self.seq
            });
        }
    }

    fn set_recipe_shot(
        &mut self,
        recipe_id: &str,
        step_id: &str,
        profile_id: &str,
        set: RecipeShotSet,
        now_ms: u64,
    ) -> Option<CupEnded> {
        let ended = if self.is_for_step(recipe_id, step_id) {
            None
        } else {
            self.end(CupEndReason::ProfileChanged)
        };
        if ended.is_none() {
            self.last_ended = None;
        }
        let before = self.clone();
        let mut shot = self.recipe_shot.take().unwrap_or_else(|| RecipeShotCup {
            recipe_id: recipe_id.to_owned(),
            step_id: step_id.to_owned(),
            ..RecipeShotCup::default()
        });
        let mut cleared = false;
        match set {
            RecipeShotSet::KeepYield { keep } => {
                self.seq += 1;
                shot.seq = self.seq;
                shot.yield_set = false;
                shot.keep_yield = Some(keep);
            }
            RecipeShotSet::Value { field, value } => {
                let value = value.filter(|v| v.is_finite());
                cleared = value.is_none();
                match field {
                    CupField::Yield | CupField::Ratio if value.is_some() => {
                        shot.yield_set = true;
                        shot.keep_yield = None;
                    }
                    // ↺ on a yield the person set, else on one that follows:
                    // the recipe's own again.
                    CupField::Yield | CupField::Ratio => {
                        shot.keep_yield = (!std::mem::take(&mut shot.yield_set)
                            && shot.keep_yield.is_none()
                            && before.changes.dose.is_some())
                        .then_some(true);
                        if shot.keep_yield.is_some() {
                            self.seq += 1;
                            shot.seq = self.seq;
                        }
                    }
                    CupField::Dose if cleared => shot.keep_yield = None,
                    _ => {}
                }
                if field == CupField::Dose {
                    shot.dose_weighed = false;
                }
                self.put(field, value, now_ms);
                if field == CupField::Dose && !cleared {
                    shot.seq = self.seq;
                }
            }
        }
        if !shot.yield_set {
            self.changes.yield_g = None;
            self.changes.ratio = None;
        }
        if cleared && self.changes.is_empty() {
            if before.changes.is_empty() {
                // Nothing set, and nothing left: a kept yield goes too.
                *self = before;
                self.recipe_shot = None;
                return ended;
            }
            *self = before;
            return self.end(CupEndReason::Reset);
        }
        if cleared && !before.changes.is_empty() {
            // One value back, the others stay: its Undo is the cup as it was,
            // "Keep 36 g" with it.
            self.last_ended = Some(EndedCup {
                changes: before.changes,
                profile_id: before.profile_id,
                dose_typed_at_ms: before.dose_typed_at_ms,
                dose_typed_seq: before.dose_typed_seq,
                changed_at_ms: before.changed_at_ms,
                reason: Some(CupEndReason::Reset),
                recipe_shot: before.recipe_shot,
                ..EndedCup::default()
            });
        }
        self.recipe_shot = Some(shot);
        self.profile_id = Some(profile_id.to_owned());
        self.changed_at_ms = Some(now_ms);
        ended
    }

    fn set_value(
        &mut self,
        field: CupField,
        value: Option<f32>,
        profile_id: Option<&str>,
        maintenance: bool,
        now_ms: u64,
    ) -> Option<CupEnded> {
        // On a maintenance profile the cup is set aside: it takes no changes
        // and loses none (§2.4).
        if maintenance {
            return None;
        }
        // Changes on another profile (none desired, say) end before this
        // cup starts, with Undo.
        let ended = if self.applies_to(profile_id) {
            None
        } else {
            self.end(CupEndReason::ProfileChanged)
        };
        // A new change closes the Undo window: Undo never overwrites it.
        if ended.is_none() {
            self.last_ended = None;
        }
        let value = value.filter(|v| v.is_finite());
        let before = self.clone();
        self.put(field, value, now_ms);
        if self.changes.is_empty() {
            if value.is_none() && !before.changes.is_empty() {
                // ↺ on the last value: a Reset of what was there.
                *self = before;
                return self.end(CupEndReason::Reset);
            }
            self.profile_id = None;
            self.dose_typed_at_ms = None;
            self.dose_typed_seq = None;
            self.changed_at_ms = None;
        } else {
            self.profile_id = profile_id.map(str::to_owned);
            self.changed_at_ms = Some(now_ms);
        }
        ended
    }
}

fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// What [`cup_end_json`] reads: a cup and the events that happen to it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupEndInput {
    /// The cup before.
    pub state: CupState,
    /// The events, in order.
    pub events: Vec<CupEvent>,
}

/// What [`cup_end_json`] returns: the cup after, and every end on the way.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CupEndOutput {
    /// The cup after.
    pub state: CupState,
    /// The ends, in order.
    pub ended: Vec<CupEnded>,
}

/// JSON-bridged [`CupState::apply`] over a list of events: a
/// [`CupEndInput`] JSON in, a [`CupEndOutput`] JSON out. The shared
/// conformance suite replays it on every shell.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn cup_end_json(input_json: &str) -> Result<String, String> {
    let input: CupEndInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let mut state = input.state;
    let ended = input.events.iter().filter_map(|e| state.apply(e)).collect();
    serde_json::to_string(&CupEndOutput { state, ended }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(field: CupField, value: f32, profile: &str, now_ms: u64) -> CupEvent {
        CupEvent::SetValue {
            field,
            value: Some(value),
            profile_id: Some(profile.to_owned()),
            maintenance: false,
            now_ms,
        }
    }

    fn pick(profile: &str, maintenance: bool) -> CupEvent {
        CupEvent::ProfilePicked {
            profile_id: Some(profile.to_owned()),
            maintenance,
        }
    }

    fn completed(disposition: ShotDisposition, profile: &str) -> CupEvent {
        CupEvent::ShotCompleted {
            disposition,
            profile_id: Some(profile.to_owned()),
            maintenance: false,
            at_stop: None,
            reading_before_start: true,
        }
    }

    fn dialled() -> CupState {
        let mut cup = CupState::default();
        cup.apply(&set(CupField::Yield, 40.0, "a", 1));
        cup.apply(&set(CupField::BrewTemp, 94.0, "a", 2));
        cup
    }

    #[test]
    fn a_recipe_close_ends_its_cup_and_spends_its_reading() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Weigh { g: 18.6, now_ms: 3 });
        let event = CupEvent::RecipeEnded {
            at_end: cup.changes,
            reading_seq: cup.dose_reading.map(|r| r.seq),
        };
        let ended = cup.apply(&event).unwrap();
        assert_eq!(ended.reason, CupEndReason::Done);
        assert_eq!(ended.ended.yield_g, Some(40.0));
        assert!(cup.changes.is_empty());
        assert!(cup.dose_reading.unwrap().spent);
        assert_eq!(cup.apply(&event), None);
    }

    #[test]
    fn recipe_close_keeps_changes_and_a_weigh_released_after_its_final_flow() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Weigh { g: 18.6, now_ms: 3 });
        let event = CupEvent::RecipeEnded {
            at_end: cup.changes,
            reading_seq: cup.dose_reading.map(|r| r.seq),
        };
        cup.apply(&CupEvent::WeighHeld { g: 19.0, now_ms: 4 });
        cup.apply(&set(CupField::Yield, 42.0, "a", 5));
        // The capture consumes the real shot row after the held reading was
        // released. Its old cup's end cannot spend that newer reading.
        cup.apply(&CupEvent::ReleaseHeld);
        let ended = cup.apply(&event).unwrap();
        assert_eq!(ended.ended.brew_temp, Some(94.0));
        assert_eq!(ended.ended.yield_g, None);
        assert_eq!(cup.changes.yield_g, Some(42.0));
        let reading = cup.dose_reading.unwrap();
        assert_eq!(reading.g, 19.0);
        assert!(!reading.spent);
    }

    #[test]
    fn a_kept_shot_ends_the_cup_and_spends_the_reading() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Weigh { g: 18.6, now_ms: 3 });
        let ended = cup.apply(&completed(ShotDisposition::Record, "a")).unwrap();
        assert_eq!(ended.reason, CupEndReason::Done);
        assert_eq!(ended.ended.yield_g, Some(40.0));
        assert!(cup.changes.is_empty());
        assert!(cup.dose_reading.unwrap().spent);
    }

    #[test]
    fn an_aborted_or_skipped_shot_keeps_the_cup() {
        for d in [
            ShotDisposition::DiscardAborted,
            ShotDisposition::SkipCleaning,
        ] {
            let mut cup = dialled();
            cup.apply(&CupEvent::Weigh { g: 18.6, now_ms: 3 });
            assert_eq!(cup.apply(&completed(d, "a")), None);
            assert_eq!(cup.changes.yield_g, Some(40.0));
            assert!(!cup.dose_reading.unwrap().spent);
        }
    }

    #[test]
    fn a_profile_change_ends_the_cup_and_undo_restores_it() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Weigh { g: 18.6, now_ms: 3 });
        let ended = cup.apply(&pick("b", false)).unwrap();
        assert_eq!(ended.reason, CupEndReason::ProfileChanged);
        assert!(cup.changes.is_empty());
        // The weighed dose survives the pick.
        assert_eq!(cup.dose_reading.unwrap().g, 18.6);
        cup.apply(&pick("a", false));
        cup.apply(&CupEvent::Undo);
        assert_eq!(cup.changes.yield_g, Some(40.0));
        assert_eq!(cup.profile_id.as_deref(), Some("a"));
    }

    #[test]
    fn a_maintenance_profile_sets_the_cup_aside() {
        let mut cup = dialled();
        assert_eq!(cup.apply(&pick("clean", true)), None);
        assert_eq!(
            cup.apply(&CupEvent::ShotCompleted {
                disposition: ShotDisposition::Record,
                profile_id: Some("clean".to_owned()),
                maintenance: true,
                at_stop: None,
                reading_before_start: true,
            }),
            None
        );
        assert_eq!(cup.apply(&pick("a", false)), None);
        assert_eq!(cup.changes.yield_g, Some(40.0));
    }

    #[test]
    fn another_drink_profile_after_maintenance_ends_the_cup() {
        let mut cup = dialled();
        cup.apply(&pick("clean", true));
        let ended = cup.apply(&pick("b", false)).unwrap();
        assert_eq!(ended.reason, CupEndReason::ProfileChanged);
    }

    #[test]
    fn clearing_the_last_value_is_a_reset() {
        let mut cup = CupState::default();
        cup.apply(&set(CupField::Yield, 40.0, "a", 1));
        let ended = cup
            .apply(&CupEvent::SetValue {
                field: CupField::Yield,
                value: None,
                profile_id: Some("a".to_owned()),
                maintenance: false,
                now_ms: 2,
            })
            .unwrap();
        assert_eq!(ended.reason, CupEndReason::Reset);
        assert_eq!(ended.ended.yield_g, Some(40.0));
        cup.apply(&CupEvent::Undo);
        assert_eq!(cup.changes.yield_g, Some(40.0));
    }

    #[test]
    fn clearing_one_of_two_values_is_no_end() {
        let mut cup = dialled();
        let ended = cup.apply(&CupEvent::SetValue {
            field: CupField::Yield,
            value: None,
            profile_id: Some("a".to_owned()),
            maintenance: false,
            now_ms: 3,
        });
        assert_eq!(ended, None);
        assert_eq!(cup.changes.brew_temp, Some(94.0));
    }

    #[test]
    fn a_dial_in_survives_its_own_pick() {
        let mut cup = dialled();
        let ended = cup.apply(&pick("b", false));
        assert_eq!(ended.unwrap().reason, CupEndReason::ProfileChanged);
        cup.apply(&set(CupField::Yield, 42.0, "b", 3));
        assert_eq!(cup.changes.yield_g, Some(42.0));
        assert_eq!(cup.profile_id.as_deref(), Some("b"));
    }

    #[test]
    fn a_set_on_a_maintenance_profile_is_refused_and_keeps_the_cup() {
        let mut cup = dialled();
        cup.apply(&pick("clean", true));
        let on_clean = CupEvent::SetValue {
            field: CupField::Yield,
            value: Some(30.0),
            profile_id: Some("clean".to_owned()),
            maintenance: true,
            now_ms: 3,
        };
        assert_eq!(cup.apply(&on_clean), None);
        assert_eq!(cup.changes.yield_g, Some(40.0));
        assert_eq!(cup.changes.brew_temp, Some(94.0));
        assert_eq!(cup.profile_id.as_deref(), Some("a"));
    }

    #[test]
    fn a_kept_shot_ends_only_what_ran_and_keeps_changes_made_after_its_stop() {
        let mut cup = dialled();
        let at_stop = cup.changes;
        // During the drip settle: the yield for the next cup.
        cup.apply(&set(CupField::Yield, 42.0, "a", 9));
        let ended = cup
            .apply(&CupEvent::ShotCompleted {
                disposition: ShotDisposition::Record,
                profile_id: Some("a".to_owned()),
                maintenance: false,
                at_stop: Some(at_stop),
                reading_before_start: true,
            })
            .unwrap();
        // The 94 °C ran and is still there: it ends. The 40 g was replaced
        // in the settle: the 42 g is the next cup's.
        assert_eq!(ended.ended.yield_g, None);
        assert_eq!(ended.ended.brew_temp, Some(94.0));
        assert_eq!(cup.changes.yield_g, Some(42.0));
        assert_eq!(cup.changes.brew_temp, None);
        assert_eq!(cup.profile_id.as_deref(), Some("a"));
    }

    #[test]
    fn a_weigh_during_the_shot_is_not_spent() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Weigh { g: 18.6, now_ms: 9 });
        cup.apply(&CupEvent::ShotCompleted {
            disposition: ShotDisposition::Record,
            profile_id: Some("a".to_owned()),
            maintenance: false,
            at_stop: None,
            reading_before_start: false,
        });
        assert!(!cup.dose_reading.unwrap().spent);
    }

    #[test]
    fn a_new_change_closes_the_undo_window() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Reset);
        cup.apply(&set(CupField::BrewTemp, 95.0, "a", 5));
        cup.apply(&CupEvent::Undo);
        assert_eq!(cup.changes.brew_temp, Some(95.0));
        assert_eq!(
            cup.changes.yield_g, None,
            "Undo never overwrites a newer change"
        );
    }

    #[test]
    fn a_reset_or_save_in_the_settle_leaves_nothing_for_done_and_keeps_undo() {
        for end in [CupEvent::Reset, CupEvent::Saved] {
            let mut cup = dialled();
            let at_stop = cup.changes;
            assert!(cup.apply(&end).is_some());
            let done = cup.apply(&CupEvent::ShotCompleted {
                disposition: ShotDisposition::Record,
                profile_id: Some("a".to_owned()),
                maintenance: false,
                at_stop: Some(at_stop),
                reading_before_start: true,
            });
            assert_eq!(done, None, "{end:?}: nothing left as it ran");
            cup.apply(&CupEvent::Undo);
            assert_eq!(cup.changes, at_stop, "{end:?}");
            assert_eq!(cup.profile_id.as_deref(), Some("a"), "{end:?}");
        }
    }

    #[test]
    fn the_dose_order_not_the_wall_clock_picks_the_newest() {
        use crate::brew_layers::cup_dose;
        // The clock steps back 2 min, then a weigh over a typed dose.
        let mut cup = CupState::default();
        cup.apply(&set(CupField::Dose, 17.0, "a", 1_000_000));
        cup.apply(&CupEvent::Weigh {
            g: 18.6,
            now_ms: 1_000_000 - 120_000,
        });
        let won = cup_dose(
            cup.changes.dose,
            cup.dose_typed_seq,
            cup.dose_reading.as_ref(),
        );
        assert_eq!(won, Some((18.6, true)));
        // An hour fast for a weigh, corrected, then a typed dose.
        let mut cup = CupState::default();
        cup.apply(&CupEvent::Weigh {
            g: 18.0,
            now_ms: 1_000_000 + 3_600_000,
        });
        cup.apply(&set(CupField::Dose, 19.0, "a", 1_000_000));
        let won = cup_dose(
            cup.changes.dose,
            cup.dose_typed_seq,
            cup.dose_reading.as_ref(),
        );
        assert_eq!(won, Some((19.0, false)));
    }

    #[test]
    fn a_set_on_another_drink_profile_or_none_ends_the_old_cup_first() {
        let mut cup = dialled();
        let ended = cup
            .apply(&CupEvent::SetValue {
                field: CupField::Dose,
                value: Some(17.0),
                profile_id: None,
                maintenance: false,
                now_ms: 5,
            })
            .unwrap();
        assert_eq!(ended.reason, CupEndReason::ProfileChanged);
        assert_eq!(cup.changes.dose, Some(17.0));
        assert_eq!(cup.changes.yield_g, None);
        assert_eq!(cup.profile_id, None);
    }

    #[test]
    fn a_shot_start_closes_the_undo_window() {
        let mut cup = dialled();
        cup.apply(&CupEvent::Reset);
        cup.apply(&CupEvent::ShotStarted);
        cup.apply(&CupEvent::Undo);
        assert!(cup.changes.is_empty());
    }

    #[test]
    fn the_bridge_replays_events() {
        let out = cup_end_json(
            r#"{"events":[
                {"event":"setValue","field":"yield","value":40,"profileId":"a","nowMs":1},
                {"event":"saved"}]}"#,
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ended"][0]["reason"], "saved");
        assert!(cup_end_json("7").is_err());
    }

    #[test]
    fn a_held_weigh_keeps_its_order_so_a_dose_typed_after_it_wins() {
        let mut cup = CupState::default();
        cup.apply(&CupEvent::WeighHeld { g: 14.0, now_ms: 1 });
        assert_eq!(cup.dose_reading, None, "not the reading during the shot");
        cup.apply(&CupEvent::SetValue {
            field: CupField::Dose,
            value: Some(19.0),
            profile_id: Some("a".into()),
            maintenance: false,
            now_ms: 2,
        });
        cup.apply(&CupEvent::ReleaseHeld);
        let reading = cup.dose_reading.expect("released");
        assert_eq!(reading.g, 14.0);
        assert_eq!(
            crate::brew_layers::cup_dose(cup.changes.dose, cup.dose_typed_seq, Some(&reading)),
            Some((19.0, false)),
            "typed after the weigh"
        );
        assert_eq!(cup.held_reading, None);
        // It survives the cup's round trip.
        let mut held = CupState::default();
        held.apply(&CupEvent::WeighHeld { g: 18.0, now_ms: 3 });
        let back: CupState = serde_json::from_str(&serde_json::to_string(&held).unwrap()).unwrap();
        assert_eq!(back.held_reading.map(|r| (r.g, r.seq)), Some((18.0, 1)));
    }
}
