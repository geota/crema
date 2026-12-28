//! This cup (#659, settings-layering §2.4): the one-off changes for the next
//! cup, the profile they were set on, the dose reading, and when they end.
//!
//! The rule is [`de1_domain::cup_end`]'s pure state machine; this module runs
//! it on the core's own events, so both shells get one lifecycle:
//!
//! - **Set.** [`CremaCore::set_cup_value`] sets or clears one value at a
//!   time, normalised against the active profile (a change equal to the
//!   profile's own is no change). There is no all-fields setter, so a shell
//!   can't pin values it never touched (#662's Android payload). On a
//!   maintenance profile it is refused: the cup is set aside.
//! - **Applied.** While the cup's profile is the desired one, its changes go
//!   over the shell's Quick Controls into the desired profile
//!   ([`CremaCore::set_desired_profile`]): the upload, the stop targets and
//!   the shot's dose lock all see them. A maintenance profile (`Cleaning`,
//!   `Calibrate`) sets the cup aside: its run applies none of them.
//! - **Ended.** A kept shot (`ShotCompleted`, disposition `Record`) ends what
//!   it ran (the cup at its stop; a change made in the drip settle is the
//!   next cup's), and spends a dose reading from before its start. Save
//!   ([`CremaCore::cup_saved`], with the saved profile), Reset
//!   ([`CremaCore::reset_cup`], or ↺ on the last value) and a profile change
//!   end it too, each with [`Event::CupEnded`]; [`CremaCore::undo_cup_end`]
//!   restores all of it until the next change, end or shot start, or says
//!   why not ([`CremaCore::cup_undo_refusal`]). A recipe with one shot keeps
//!   its cup until it is Done (#1494); Done's Save then writes the run's own
//!   record of it ([`CremaCore::recipe_done_save`]). An aborted shot,
//!   a pick that keeps the profile, the DE1 sleeping (O3), a DE1 disconnect
//!   ([`CremaCore::reset`]) and a reload leave it.
//! - **Persisted.** Every change emits [`Event::CupChanged`]; the shell saves
//!   [`CremaCore::cup_json`] and seeds it back with
//!   [`CremaCore::load_cup_json`]. Its times (typed dose, reading, last
//!   change) are wall-clock Unix ms the shell passes in, for the "Set
//!   yesterday" chip; which dose is newest is the order they arrived in (a
//!   persisted sequence), so a wall clock that steps can't swap them.

use std::time::Duration;

use de1_domain::{
    BeverageType, BrewDefaults, CUP_UNDO_WINDOW, CremaProfile, CupChanges, CupEndReason, CupEvent,
    CupField, CupInputs, CupState, CupUndoRefusal, CupView, CupViewInput, CupViewRequest,
    DoseReading, EndedCup, RecipeRun, RecipeShotSet, ResolvedCup, SavedShot, SavedSteam,
    ShotDisposition, YieldMode, YieldTarget, cup_dose, cup_view, normalize_cup_changes,
    resolve_cup, switch_yield_mode,
};

use crate::profile_sync::DesiredFrom;
use crate::{CoreOutput, CremaCore, Event};

/// A `Cleaning` or `Calibrate` profile: it sets the cup aside.
fn is_maintenance(profile: &CremaProfile) -> bool {
    matches!(
        profile.beverage_type,
        BeverageType::Cleaning | BeverageType::Calibrate
    )
}

/// The cup as persisted: the Undo set lives only until the next change, end
/// or shot start, so it isn't kept across a restart.
fn persisted(cup: &CupState) -> CupState {
    CupState {
        last_ended: None,
        ..cup.clone()
    }
}

/// The values of `before` that `after` no longer has (the yield and ratio as
/// one).
fn dropped_from(before: CupChanges, after: CupChanges) -> CupChanges {
    let gone = |b: Option<f32>, a: Option<f32>| if a.is_none() { b } else { None };
    let mut d = CupChanges {
        dose: gone(before.dose, after.dose),
        brew_temp: gone(before.brew_temp, after.brew_temp),
        preinf: gone(before.preinf, after.preinf),
        ..CupChanges::default()
    };
    if after.yield_target().is_none() {
        d.yield_g = before.yield_g;
        d.ratio = before.ratio;
    }
    d
}

/// `first`, with the values it lacks taken from `rest` (the yield and ratio
/// as one).
fn with_gaps_from(first: CupChanges, rest: CupChanges) -> CupChanges {
    let mut c = CupChanges {
        dose: first.dose.or(rest.dose),
        brew_temp: first.brew_temp.or(rest.brew_temp),
        preinf: first.preinf.or(rest.preinf),
        ..first
    };
    if first.yield_target().is_none() {
        c.yield_g = rest.yield_g;
        c.ratio = rest.ratio;
    }
    c
}

/// The running shot's facts for this cup's end.
#[derive(Debug, Clone)]
pub(crate) struct ShotCup {
    /// The profile it runs, and whether it is a maintenance one.
    profile_id: Option<String>,
    maintenance: bool,
    /// When it started, on the core's clock.
    started_at: Duration,
    /// The cup's changes at its stop; `None` until it stops.
    at_stop: Option<CupChanges>,
}

/// What a shot runs with, applied to its profile once: this cup's `changes`
/// (their dose typed at `typed_seq`) over what Save made the recipe's, over
/// the shell's. The dose is the last one typed or weighed.
pub(crate) fn shot_changes(
    changes: &CupChanges,
    typed_seq: Option<u64>,
    saved: &SavedShot,
    reading: Option<&DoseReading>,
    shell: &CupChanges,
) -> CupChanges {
    let (typed, seq) = if changes.dose.is_some() {
        (changes.dose, typed_seq)
    } else {
        let seq = saved.dose_seq.filter(|_| saved.changes.dose.is_some());
        (saved.changes.dose, seq)
    };
    CupChanges {
        dose: cup_dose(typed, seq, reading).map(|(g, _)| g),
        ..changes.over(&saved.changes)
    }
    .over(shell)
}

impl CremaCore {
    /// Set (`Some`) or clear (`None`, ↺) one of this cup's values, on the
    /// profile now desired. Clearing the last value is a Reset
    /// ([`Event::CupEnded`]); a value equal to the profile's own is no change.
    /// The desired profile, its upload and the stop targets follow at once.
    /// `wall_ms` is the wall clock (Unix ms): the typed dose's time, which
    /// the newest-dose rule compares with a reading's, across restarts.
    ///
    /// With a recipe of one Shot step on Brew it is that step's
    /// ([`set_recipe_shot`](Self::set_recipe_shot)).
    ///
    /// Refused (no change, no output) on a maintenance profile: the cup is
    /// set aside there, and a Cleaning run takes no one-offs. And once a
    /// recipe's shot was started, or has no profile ([`cup_change_refusal`](Self::cup_change_refusal)
    /// has the words).
    pub fn set_cup_value(
        &mut self,
        field: CupField,
        value: Option<f32>,
        now: Duration,
        wall_ms: u64,
    ) -> CoreOutput {
        if let Some(shot) = self.recipe_shot_scope() {
            let set = RecipeShotSet::Value { field, value };
            return self
                .set_recipe_shot(&shot.recipe_id, &shot.step_id, set, now, wall_ms)
                .unwrap_or_default();
        }
        if self.no_profile_for_shot() {
            return CoreOutput::default();
        }
        let desired = self.profile_sync.desired_profile().map(|(p, _)| p);
        if desired.is_some_and(is_maintenance) {
            return CoreOutput::default();
        }
        let profile_id = desired.map(|p| p.id.clone());
        self.note_wall_clock(now, wall_ms);
        self.cup_event(
            &CupEvent::SetValue {
                field,
                value,
                profile_id,
                maintenance: false,
                now_ms: wall_ms,
            },
            now,
        )
    }

    /// A paired remote's relayed cup change (`AdjustCup`, #663): each value
    /// it carries goes through [`set_cup_value`](Self::set_cup_value), as the
    /// hub's own Brew screen sets it, so the same normalisation applies. A
    /// remote sends only what its user changed; `None` is left alone. Refused
    /// while a recipe owns the values
    /// ([`remote_cup_refusal`](Self::remote_cup_refusal)).
    pub fn adjust_cup(&mut self, changes: &CupChanges, now: Duration, wall_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.remote_cup_refusal().is_some() {
            return out;
        }
        for (field, value) in [
            (CupField::Dose, changes.dose),
            (CupField::Yield, changes.yield_g),
            (CupField::Ratio, changes.ratio),
            (CupField::BrewTemp, changes.brew_temp),
            (CupField::Preinf, changes.preinf),
        ] {
            if let Some(v) = value.filter(|v| v.is_finite()) {
                let o = self.set_cup_value(field, Some(v), now, wall_ms);
                out.events.extend(o.events);
                out.commands.extend(o.commands);
            }
        }
        out
    }

    /// The `g | 1:x` toggle (#662): this cup's yield in `mode`, keeping the
    /// number (to grams only while they fit [`de1_domain::cup_yield_max_g`],
    /// else the cup stays a ratio, X15) ([`de1_domain::switch_yield_mode`]): grams → ratio stores
    /// yield ÷ dose, ratio → grams the resolved grams. Already in `mode`:
    /// nothing changes. The value goes through [`set_cup_value`](Self::set_cup_value),
    /// so one equal to the profile's own is no change.
    pub fn set_cup_yield_mode(
        &mut self,
        mode: YieldMode,
        defaults: &BrewDefaults,
        now: Duration,
        wall_ms: u64,
    ) -> CoreOutput {
        let cup = self.resolved_cup(defaults);
        let current = match cup.yield_target {
            YieldTarget::Grams(_) => YieldMode::Grams,
            YieldTarget::Ratio(_) => YieldMode::Ratio,
        };
        if current == mode {
            return CoreOutput::default();
        }
        match switch_yield_mode(cup.yield_target, Some(cup.dose.value), cup.yield_g.value) {
            YieldTarget::Ratio(r) => self.set_cup_value(CupField::Ratio, Some(r), now, wall_ms),
            // Past what a grams yield may hold here, the cup stays a ratio
            // (X15): switching never shortens the shot (#806 review).
            YieldTarget::Grams(g) if g > de1_domain::cup_yield_max_g() + 0.05 => {
                CoreOutput::default()
            }
            YieldTarget::Grams(g) => self.set_cup_value(CupField::Yield, Some(g), now, wall_ms),
        }
    }

    /// Whether the last cup end's Undo is still open at wall time `now_ms`
    /// ([`CUP_UNDO_WINDOW`]); open when either wall time is unknown, as the
    /// Undo itself judges on the core's clock.
    pub(crate) fn cup_undo_open_at_wall(&self, now_ms: u64) -> bool {
        let Some(at) = self.cup_ended_at else {
            return true;
        };
        let ended_ms = self.wall_ms_at(at);
        if ended_ms == 0 || now_ms == 0 {
            return true;
        }
        u128::from(now_ms.saturating_sub(ended_ms)) <= CUP_UNDO_WINDOW.as_millis()
    }

    /// The JSON face of [`set_cup_yield_mode`](Self::set_cup_yield_mode):
    /// `mode` is `"grams"` or `"ratio"`, `defaults_json` a `BrewDefaults`.
    pub fn set_cup_yield_mode_json(
        &mut self,
        mode: &str,
        defaults_json: &str,
        now_ms: u64,
        wall_ms: u64,
    ) -> CoreOutput {
        let parsed =
            serde_json::from_value::<YieldMode>(serde_json::Value::String(mode.to_owned()))
                .and_then(|m| serde_json::from_str::<BrewDefaults>(defaults_json).map(|d| (m, d)));
        match parsed {
            Ok((m, d)) => self.set_cup_yield_mode(m, &d, crate::ms_to_duration(now_ms), wall_ms),
            Err(e) => CoreOutput {
                events: vec![Event::DecodeError {
                    message: format!("cup yield mode {mode:?}: {e}"),
                }],
                commands: Vec::new(),
            },
        }
    }

    /// The JSON face of [`adjust_cup`](Self::adjust_cup): a `CupChanges`.
    /// A malformed change is one [`Event::DecodeError`] and sets nothing.
    pub fn adjust_cup_json(&mut self, changes_json: &str, now_ms: u64, wall_ms: u64) -> CoreOutput {
        match serde_json::from_str::<CupChanges>(changes_json) {
            Ok(changes) => self.adjust_cup(&changes, crate::ms_to_duration(now_ms), wall_ms),
            Err(e) => CoreOutput {
                events: vec![Event::DecodeError {
                    message: format!("relayed cup change parse failed: {e}"),
                }],
                commands: Vec::new(),
            },
        }
    }

    /// The JSON face of [`set_cup_value`](Self::set_cup_value) the bridges
    /// export: `field` is a `CupField` spelling (`"dose"`, `"yield"`,
    /// `"ratio"`, `"brewTemp"`, `"preinf"`). An unknown field comes back as
    /// one [`Event::DecodeError`] and changes nothing.
    pub fn set_cup_value_json(
        &mut self,
        field: &str,
        value: Option<f32>,
        now_ms: u64,
        wall_ms: u64,
    ) -> CoreOutput {
        match serde_json::from_value::<CupField>(serde_json::Value::String(field.to_owned())) {
            Ok(field) => self.set_cup_value(field, value, crate::ms_to_duration(now_ms), wall_ms),
            Err(e) => CoreOutput {
                events: vec![Event::DecodeError {
                    message: format!("cup field {field:?}: {e}"),
                }],
                commands: Vec::new(),
            },
        }
    }

    /// The dose scale weighed `g` grams for this cup (#664 calls it), at
    /// wall-clock `wall_ms`. The newer of it and a typed dose wins; a kept
    /// shot that started after it spends it.
    pub fn set_cup_dose_reading(&mut self, g: f32, now: Duration, wall_ms: u64) -> CoreOutput {
        self.note_wall_clock(now, wall_ms);
        let seq = self.user_session.cup.seq;
        let out = self.cup_event(&CupEvent::Weigh { g, now_ms: wall_ms }, now);
        if self
            .user_session
            .cup
            .dose_reading
            .is_some_and(|r| r.seq > seq)
        {
            self.user_session.cup_reading_at = Some(now);
        }
        out
    }

    /// A discarded shot gives back the dose reading `seq` it spent (#664):
    /// unspent again, it is this cup's dose for the next shot. A no-op for
    /// any other reading.
    pub(crate) fn cup_unspend_reading(&mut self, seq: u64, now: Duration) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(reading) = &mut self.user_session.cup.dose_reading
            && reading.seq == seq
            && reading.spent
        {
            reading.spent = false;
            out.events.push(Event::CupChanged);
            self.refresh_cup_targets(now, &mut out);
        }
        out
    }

    /// A use that ends no cup took the dose reading `seq` (#861): a recipe's
    /// shot or hand brew with Shot steps still to come. They run their own
    /// doses until the next weigh. A no-op for any other reading.
    pub(crate) fn cup_spend_reading(&mut self, seq: u64, now: Duration) -> CoreOutput {
        let mut out = CoreOutput::default();
        let was = self.run_brew_dose();
        if let Some(reading) = &mut self.user_session.cup.dose_reading
            && reading.seq == seq
            && !reading.spent
        {
            reading.spent = true;
            self.recipe_follow_brew_dose(was);
            out.events.push(Event::CupChanged);
            self.refresh_cup_targets(now, &mut out);
        }
        if self
            .user_session
            .cup
            .brew_reading
            .take_if(|b| b.seq == seq)
            .is_some()
        {
            self.recipe_follow_brew_dose(was);
            out.events.push(Event::CupChanged);
        }
        out
    }

    /// The weigh `seq` is about to be used up: a typed dose that is only its
    /// value, past the 30-minute window ([`cup_weigh_dose`](Self::cup_weigh_dose)),
    /// goes with it. One typed before a weigh that still counts stays: it is
    /// the shot's.
    pub(crate) fn cup_drop_expired_weigh(&mut self, seq: u64) {
        let cup = &mut self.user_session.cup;
        let weigh = cup.dose_reading.filter(|r| r.seq == seq && !r.spent);
        let expired = weigh.is_some_and(|r| {
            cup_dose(cup.changes.dose, cup.dose_typed_seq, Some(&r))
                .is_some_and(|(g, weighed)| !weighed && (g - r.g).abs() < 0.05)
        });
        if !expired {
            return;
        }
        cup.changes.dose = None;
        cup.dose_typed_at_ms = None;
        cup.dose_typed_seq = None;
        if cup.changes.is_empty() {
            cup.profile_id = None;
            cup.changed_at_ms = None;
        }
    }

    /// The unspent reading the running shot began with, by its place in the
    /// dose order: a weigh since its start is the next shot's.
    pub(crate) fn recipe_shot_reading(&self) -> Option<u64> {
        let shot = self.shot_cup.as_ref()?;
        let reading = self.user_session.cup.dose_reading.filter(|r| !r.spent)?;
        self.user_session
            .cup_reading_at
            .is_none_or(|at| at <= shot.started_at)
            .then_some(reading.seq)
    }

    /// The dose scale weighed `g` grams during a shot (#664): held for the
    /// next shot, its place in the dose order taken now.
    pub(crate) fn set_cup_held_reading(
        &mut self,
        g: f32,
        now: Duration,
        wall_ms: u64,
    ) -> CoreOutput {
        self.note_wall_clock(now, wall_ms);
        self.cup_event(&CupEvent::WeighHeld { g, now_ms: wall_ms }, now)
    }

    /// The shot a weigh was held for is over: the held weigh is this cup's
    /// reading now, set at `now` (a kept shot after it spends it).
    pub(crate) fn cup_release_held(&mut self, now: Duration) -> CoreOutput {
        let Some(held) = self.user_session.cup.held_reading else {
            return CoreOutput::default();
        };
        let out = self.cup_event(&CupEvent::ReleaseHeld, now);
        // Only when the held weigh became the reading (a newer one keeps its
        // own time).
        if self
            .user_session
            .cup
            .dose_reading
            .is_some_and(|r| r.seq == held.seq)
        {
            self.user_session.cup_reading_at = Some(now);
        }
        out
    }

    /// Let a held weigh go ("Fill Brew's dose" off).
    pub(crate) fn cup_drop_held(&mut self, now: Duration) -> CoreOutput {
        if self.user_session.cup.held_reading.is_none() {
            return CoreOutput::default();
        }
        self.cup_event(&CupEvent::DropHeld, now)
    }

    /// Reset all of this cup's changes (reason `Reset`, with Undo).
    /// A recipe's milk set for this cup goes back too, unless it steams.
    /// Once the recipe's shot was started its values stay: they are what it
    /// runs ([`cup_change_refusal`](Self::cup_change_refusal)).
    pub fn reset_cup(&mut self, now: Duration) -> CoreOutput {
        let locked = self.cup_locked();
        let mut out = if locked {
            CoreOutput::default()
        } else {
            self.cup_event(&CupEvent::Reset, now)
        };
        let set: Vec<_> = (self.cup_milk_items("g").into_iter())
            .map(|m| (m.step_id, None))
            .collect();
        let was = if self.recipe_selected_run().is_some() {
            self.put_steam_steps(&set, now, &mut out)
        } else {
            self.take_left_steam()
        };
        self.cup_steam_ended(CupEndReason::Reset, was, &mut out);
        out
    }

    /// The Steam steps `was` of the run's recipe ended for `reason` too: with
    /// the values whose end `out` tells, for one Undo.
    pub(crate) fn cup_steam_ended(
        &mut self,
        reason: CupEndReason,
        was: Vec<SavedSteam>,
        out: &mut CoreOutput,
    ) {
        let run = self.user_session.recipe_run.as_ref();
        let Some(recipe_id) = run.map(|r| r.doc().id.clone()).filter(|_| !was.is_empty()) else {
            return;
        };
        let told = out.events.iter_mut().find_map(|e| match e {
            Event::CupEnded { steam, .. } => Some(steam),
            _ => None,
        });
        let cup = &mut self.user_session.cup;
        cup.steam_ended(reason, recipe_id, was.clone(), told.is_some());
        self.cup_ended_at = Some(self.clock);
        match told {
            Some(steam) => *steam = was,
            None => out.events.push(Event::CupEnded {
                reason,
                ended: CupChanges::default(),
                brew_g: None,
                steam: was,
            }),
        }
    }

    /// Save wrote this cup's changes to their owner: end the cup (reason
    /// `Saved`) and make `saved` (the profile as written; `None` = the
    /// desired one, unchanged) the desired profile, in one step, so no
    /// target moves in between, not even mid-shot. Call after the write,
    /// instead of re-sending the saved profile. A shell that re-sent it first
    /// still gets the `CupEnded`: the set the re-send normalised away is the
    /// one saved.
    pub fn cup_saved(&mut self, saved: Option<&CremaProfile>, now: Duration) -> CoreOutput {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        let before = persisted(&self.user_session.cup);
        // What a re-send of the saved profile normalised away was saved too.
        let away = self.cup_normalized_away.take();
        // Only a cup that applies to the saved or the desired profile was
        // saved: one set aside (a maintenance profile is desired, or its own
        // profile isn't) stays (#662).
        let desired = self.profile_sync.desired_profile().map(|(p, _)| p.clone());
        let applies = |p: Option<&CremaProfile>| {
            p.is_some_and(|p| {
                !is_maintenance(p) && self.user_session.cup.applies_to(Some(p.id.as_str()))
            })
        };
        let saves = applies(saved) || applies(desired.as_ref());
        let away = away.filter(|_| saves);
        let ended = if saves {
            self.user_session.cup.apply(&CupEvent::Saved)
        } else {
            None
        };
        let report = match (ended, away) {
            (Some(e), None) => Some((e.ended, self.user_session.cup.last_ended.clone())),
            (Some(e), Some(away)) => {
                let all = with_gaps_from(e.ended, away.changes);
                let undo = self
                    .user_session
                    .cup
                    .last_ended
                    .clone()
                    .map(|u| EndedCup { changes: all, ..u });
                Some((all, undo))
            }
            (None, Some(away)) => Some((away.changes, Some(away))),
            (None, None) => None,
        };
        if let Some((ended, undo)) = report {
            self.user_session.cup.last_ended = undo;
            self.cup_ended_at = Some(self.clock);
            out.events.push(Event::CupEnded {
                reason: de1_domain::CupEndReason::Saved,
                ended,
                brew_g: None,
                steam: Vec::new(),
            });
        }
        if persisted(&self.user_session.cup) != before {
            out.events.push(Event::CupChanged);
        }
        let profile = saved
            .cloned()
            .or_else(|| self.profile_sync.desired_profile().map(|(p, _)| p.clone()));
        if let Some(profile) = profile {
            let shell = self.user_session.shell_qc;
            let o = self.set_desired_profile_as(
                Some(&profile),
                &shell,
                now,
                true,
                DesiredFrom::Pick { saved },
            );
            out.events.extend(o.events);
            out.commands.extend(o.commands);
        }
        out
    }

    /// Save wrote `wrote` to the prepared Shot step: what is still as written
    /// is no one-off any more. What it was, for the layer under them
    /// ([`cup_layer`](Self::cup_layer)).
    pub(crate) fn cup_saved_to_step(
        &mut self,
        wrote: CupChanges,
        out: &mut CoreOutput,
    ) -> Option<SavedShot> {
        let cup = &mut self.user_session.cup;
        let dose_seq = cup.dose_typed_seq;
        let ended = cup.apply(&CupEvent::SavedToStep { wrote })?;
        self.cup_normalized_away = None;
        self.cup_ended_at = Some(self.clock);
        out.events.push(Event::CupEnded {
            reason: ended.reason,
            ended: ended.ended,
            brew_g: None,
            steam: Vec::new(),
        });
        out.events.push(Event::CupChanged);
        Some(SavedShot {
            changes: ended.ended,
            dose_seq,
        })
    }

    /// The Undo of [`cup_saved_to_step`](Self::cup_saved_to_step): the values
    /// are one-offs again, if no shot began and nothing else ended or changed
    /// since, within [`CUP_UNDO_WINDOW`]. Whether they are.
    pub(crate) fn cup_unsaved_from_step(&mut self, out: &mut CoreOutput) -> bool {
        let open = self
            .cup_ended_at
            .is_some_and(|at| self.clock.saturating_sub(at) <= CUP_UNDO_WINDOW);
        let cup = &mut self.user_session.cup;
        let saved =
            cup.last_ended.as_ref().and_then(|e| e.reason) == Some(de1_domain::CupEndReason::Saved);
        let back = open && saved && cup.changes.is_empty();
        if back {
            cup.apply(&CupEvent::Undo);
            out.events.push(Event::CupChanged);
        }
        back
    }

    /// What Save made the recipe's on the prepared Shot step, while it runs
    /// `profile_id`: this cup's values under the one-offs, for as long as the
    /// run goes on with the recipe it was armed with.
    fn cup_layer(&self, profile_id: Option<&str>) -> SavedShot {
        let prepared = self.user_session.recipe_prepared.as_ref();
        prepared
            .filter(|p| Some(p.profile_id.as_str()) == profile_id)
            .and_then(|p| {
                let run = self.user_session.recipe_run.as_ref()?;
                run.saved_shot(&p.step_id)
            })
            .unwrap_or_default()
    }

    /// [`cup_typed_dose`](Self::cup_typed_dose) of the cup as it stands, on
    /// whatever profile it was set.
    pub(crate) fn cup_typed_dose_now(&self) -> (Option<f32>, Option<u64>) {
        let cup = &self.user_session.cup;
        if cup.changes.dose.is_some() {
            return (cup.changes.dose, cup.dose_typed_seq);
        }
        let desired = self.profile_sync.desired_profile();
        self.cup_typed_dose(desired.map(|(p, _)| p.id.as_str()))
    }

    /// `profile` with that layer on it: what a one-off is a change from, and
    /// what a Reset goes back to.
    pub(crate) fn cup_base(&self, profile: &CremaProfile) -> CremaProfile {
        let layer = self.cup_layer(Some(profile.id.as_str())).changes;
        if layer.is_empty() {
            return profile.clone();
        }
        de1_domain::effective_crema_profile(profile, &layer)
    }

    /// This cup's typed dose and its place in the dose order, on
    /// `profile_id`: the one-off, else the one Save made the recipe's.
    pub(crate) fn cup_typed_dose(&self, profile_id: Option<&str>) -> (Option<f32>, Option<u64>) {
        let cup = &self.user_session.cup;
        if cup.changes.dose.is_some() && self.cup_applies(profile_id) {
            return (cup.changes.dose, cup.dose_typed_seq);
        }
        let layer = self.cup_layer(profile_id);
        let seq = layer.dose_seq.filter(|_| layer.changes.dose.is_some());
        (layer.changes.dose, seq)
    }

    /// The JSON face of [`cup_saved`](Self::cup_saved) the bridges export:
    /// `saved_json` is the saved `CremaProfile` (`None` = the desired one). A
    /// malformed profile comes back as one [`Event::DecodeError`] and ends
    /// nothing.
    pub fn cup_saved_json(&mut self, saved_json: Option<&str>, now_ms: u64) -> CoreOutput {
        match saved_json
            .map(serde_json::from_str::<CremaProfile>)
            .transpose()
        {
            Ok(saved) => self.cup_saved(saved.as_ref(), crate::ms_to_duration(now_ms)),
            Err(e) => CoreOutput {
                events: vec![Event::DecodeError {
                    message: format!("saved profile JSON parse failed: {e}"),
                }],
                commands: Vec::new(),
            },
        }
    }

    /// Restore the set the last end cleared (kept until the next change, end
    /// or shot start, and for [`CUP_UNDO_WINDOW`] at most, X20). After a
    /// profile change, the shell picks the old profile back as well, before
    /// or after this: the restored cup waits, set aside, while another
    /// profile is desired, and applies once its own is picked again.
    ///
    /// All of the set comes back, a recipe's milk with it, or nothing does:
    /// [`cup_undo_refusal`](Self::cup_undo_refusal) says why.
    pub fn undo_cup_end(&mut self, now: Duration) -> CoreOutput {
        if self.cup_undo_refusal(now).is_some() {
            if !self.cup_locked() {
                self.expire_cup_undo(now);
            }
            return CoreOutput::default();
        }
        let last = self.user_session.cup.last_ended.as_ref();
        let steam = last.map(|e| e.steam.clone()).unwrap_or_default();
        let mut out = self.cup_event(&CupEvent::Undo, now);
        if steam.is_empty() {
            return out;
        }
        let left = self.user_session.recipe_run.as_ref();
        if left.is_some_and(RecipeRun::disarmed) {
            // The next arm of the recipe takes them.
            self.change_recipe_run(|run| run.leave_steam(&steam));
        } else {
            let steam: Vec<_> = (steam.into_iter())
                .map(|s| (s.step_id, Some(s.set)))
                .collect();
            self.put_steam_steps(&steam, now, &mut out);
        }
        if !out.events.iter().any(|e| matches!(e, Event::CupChanged)) {
            out.events.push(Event::CupChanged);
        }
        out
    }

    /// Why [`undo_cup_end`](Self::undo_cup_end) would bring nothing back, in
    /// words; `None` when it would. The set is a recipe's by name: it goes
    /// back only to the recipe it was for, and not over anything newer.
    #[must_use]
    pub fn cup_undo_refusal(&self, now: Duration) -> Option<CupUndoRefusal> {
        let no = |message: &str, waits| {
            Some(CupUndoRefusal {
                message: message.to_owned(),
                waits,
            })
        };
        let locked = self.cup_locked();
        let open = |at: Duration| locked || now.saturating_sub(at) <= CUP_UNDO_WINDOW;
        let last = self.user_session.cup.last_ended.as_ref();
        let Some(e) = last.filter(|_| self.cup_ended_at.is_none_or(open)) else {
            // A shot that began took it with it.
            let why = if locked {
                de1_domain::SHOT_DOSE_LOCKED
            } else {
                de1_domain::MOVED_ON
            };
            return no(why, false);
        };
        let values = !e.changes.is_empty() || e.brew.is_some();
        if values && locked {
            return no(de1_domain::SHOT_DOSE_LOCKED, true);
        }
        // After a pick the one before it is picked again, before or after.
        if e.reason != Some(CupEndReason::ProfileChanged) && !e.changes.is_empty() {
            let shot = self.recipe_shot_scope();
            let ours = match &e.recipe_shot {
                Some(was) => shot.is_some_and(|s| s.is(&was.recipe_id, &was.step_id)),
                None => shot.is_none(),
            };
            if !ours {
                return no(de1_domain::SHOT_DOSE_OTHER_RECIPE, false);
            }
        }
        if !e.steam.is_empty() && !self.steam_can_return(e) {
            return no(de1_domain::MOVED_ON, false);
        }
        None
    }

    /// The milk of `e` can go back to its recipe's Steam steps, every one: its
    /// run is as another pick left it, or hasn't steamed them yet.
    fn steam_can_return(&self, e: &EndedCup) -> bool {
        let run = self.user_session.recipe_run.as_ref();
        run.is_some_and(|run| {
            e.steam_recipe_id.as_deref() == Some(run.doc().id.as_str())
                && (run.disarmed()
                    || (run.steam_takes(e.steam.iter().map(|s| s.step_id.as_str()))
                        && self.starting_mode() != Some(de1_domain::session::ActiveMode::Steam)))
        })
    }

    /// [`cup_undo_refusal`](Self::cup_undo_refusal) as JSON: a
    /// `CupUndoRefusal`, or `null`.
    #[must_use]
    pub fn cup_undo_refusal_json(&self, now_ms: u64) -> String {
        serde_json::to_string(&self.cup_undo_refusal(crate::ms_to_duration(now_ms)))
            .unwrap_or_else(|_| "null".to_owned())
    }

    /// Past its window the last end can't be undone.
    pub(crate) fn expire_cup_undo(&mut self, now: Duration) {
        if self
            .cup_ended_at
            .is_some_and(|at| now.saturating_sub(at) > CUP_UNDO_WINDOW)
        {
            self.user_session.cup.last_ended = None;
        }
    }

    /// A recipe's start ended without a shot: an Undo that waited for it has
    /// its whole window again.
    pub(crate) fn cup_undo_waited(&mut self) {
        if self.user_session.cup.last_ended.is_some() {
            self.cup_ended_at = Some(self.clock);
        }
    }

    /// This cup as a JSON `CupState`, for the shell to persist on each
    /// [`Event::CupChanged`] until the cup ends.
    pub fn cup_json(&self) -> String {
        serde_json::to_string(&persisted(&self.user_session.cup))
            .unwrap_or_else(|_| "{}".to_owned())
    }

    /// This cup as it is now.
    pub fn cup(&self) -> &CupState {
        &self.user_session.cup
    }

    /// The next cup's values with their sources (#662): `resolve_cup` over
    /// the desired profile, this cup's changes (none while it is set aside on
    /// another or a maintenance profile), its dose reading, and the app
    /// `defaults` the shell keeps (Settings › Brew defaults). What both
    /// shells show; they compute no fallback of their own.
    ///
    /// With a recipe of one Shot step on Brew, armed or only picked, that
    /// step's. A shot from the group head with no run armed is the profile's.
    pub fn resolved_cup(&self, defaults: &BrewDefaults) -> ResolvedCup {
        let shot = self.effective_shot();
        if let Some(shot) = shot.filter(|s| !self.shot_going_without(&s.scope)) {
            return shot.resolved(defaults);
        }
        let profile = self.profile_sync.desired_profile().map(|(p, _)| p.clone());
        resolve_cup(&self.cup_inputs(profile, defaults))
    }

    /// What [`resolved_cup`](Self::resolved_cup) resolves for a shot on
    /// `profile`.
    pub(crate) fn cup_inputs(
        &self,
        profile: Option<CremaProfile>,
        defaults: &BrewDefaults,
    ) -> CupInputs {
        let maintenance = profile.as_ref().is_some_and(is_maintenance);
        let applies = !maintenance && self.cup_applies(profile.as_ref().map(|p| p.id.as_str()));
        let changes = if applies {
            self.user_session.cup.changes
        } else {
            CupChanges::default()
        };
        let layer_seq = self
            .cup_layer(profile.as_ref().map(|p| p.id.as_str()))
            .dose_seq;
        CupInputs {
            changes,
            dose_typed_seq: self
                .user_session
                .cup
                .dose_typed_seq
                .filter(|_| changes.dose.is_some()),
            // A weigh from before a dose that Save made the recipe's.
            dose_reading: self
                .user_session
                .cup
                .dose_reading
                .filter(|r| !maintenance && (changes.dose.is_some() || layer_seq < Some(r.seq))),
            profile: profile.map(|p| self.cup_base(&p)),
            defaults: *defaults,
        }
    }

    /// The JSON face of [`resolved_cup`](Self::resolved_cup): a `BrewDefaults`
    /// JSON in, a `ResolvedCup` JSON out.
    ///
    /// # Errors
    /// The JSON parse error string on malformed defaults.
    pub fn resolved_cup_json(&self, defaults_json: &str) -> Result<String, String> {
        let defaults: BrewDefaults =
            serde_json::from_str(defaults_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.resolved_cup(&defaults)).map_err(|e| e.to_string())
    }

    /// The "This cup" chip, its list and Brew's ready-card lines (#662,
    /// [`de1_domain::cup_view`]) for the next cup as resolved here. The
    /// ended set counts only on the profile it was set on.
    pub fn cup_view(&self, input: &CupViewRequest) -> CupView {
        let cup = self.resolved_cup(&input.defaults);
        let shot = self.recipe_shot_scope();
        let desired = self
            .profile_sync
            .desired_profile()
            .map(|(p, _)| p.id.clone());
        // Its lines offer what Undo brings back: only while Undo can (X20,
        // #806 review), judged on the view's wall clock.
        // Of a recipe with one Shot, its Done card's record says that.
        let done = self.cup_done(input.now_ms).and_then(|done| {
            let next = self.next_cup_of(&done.doc.id)?;
            self.recipe_done_save(next).map(|_| (done, next))
        });
        let last = (self.user_session.cup.last_ended.as_ref())
            // A recipe's changes are its step's (§2.14): with several Shot
            // steps the next cup begins on another one, and what the last
            // had is no "back to", nor a Save, for it.
            .filter(|e| e.reason != Some(de1_domain::CupEndReason::Done) || self.cup_step_back())
            .filter(|_| self.cup_undo_open_at_wall(input.now_ms));
        let ended_milk = done
            .map(|(done, next)| Self::cup_ended_milk(done, next, &input.weight_unit))
            .unwrap_or_default();
        let ended = match done {
            Some((done, _)) => done.shot.as_ref().map(|made| EndedCup {
                changes: made.to_save(),
                recipe_shot: made.shot.clone(),
                reason: Some(CupEndReason::Done),
                ..EndedCup::default()
            }),
            None => last
                .filter(|e| shot.is_none() && e.recipe_shot.is_none())
                .filter(|e| e.profile_id.is_some() && e.profile_id == desired)
                .cloned(),
        };
        cup_view(&CupViewInput {
            cup,
            changed_at_ms: self.user_session.cup.changed_at_ms,
            ended,
            ended_milk,
            grind: input.grind.clone(),
            brew: self.cup_brew_input(input.now_ms),
            milk: self.cup_milk_items(&input.weight_unit),
            hub_steam: None,
            now_ms: input.now_ms,
            tz_offset_min: input.tz_offset_min,
            temp_unit: input.temp_unit.clone(),
            weight_unit: input.weight_unit.clone(),
        })
    }

    /// The step the last ended cup's changes were on is the one shown now.
    fn cup_step_back(&self) -> bool {
        self.cup_ended_step.is_none() || self.cup_ended_step == self.recipe_prepared_step()
    }

    /// The JSON face of [`cup_view`](Self::cup_view): a [`CupViewRequest`]
    /// in, a `CupView` out.
    ///
    /// # Errors
    /// On a malformed request.
    pub fn cup_view_json(&self, input_json: &str) -> Result<String, String> {
        let input: CupViewRequest = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.cup_view(&input)).map_err(|e| e.to_string())
    }

    /// Seed this cup from its persisted blob (`None` = nothing stored). An
    /// unparsable blob starts an empty cup: the changes are one-offs, so
    /// losing them loses no stored data. The desired profile follows.
    pub fn load_cup_json(&mut self, json: Option<&str>, now: Duration) -> CoreOutput {
        let cup = json
            .and_then(|j| serde_json::from_str::<CupState>(j).ok())
            .unwrap_or_default();
        self.seed_session_cup(cup);
        let mut out = CoreOutput::default();
        // A weigh held for a shot (#664) stays held: the machine may still be
        // pouring that shot. It applies at the next completion, or when the
        // core first sees the machine out of Espresso with no shot.
        self.refresh_cup_targets(now, &mut out);
        out
    }

    /// Restore persisted cup state without running profile synchronization.
    /// Session resume is a local-state operation, not a machine command.
    pub(crate) fn seed_session_cup(&mut self, cup: CupState) {
        self.user_session.cup = persisted(&cup);
        self.user_session.cup_reading_at = None;
        self.cup_normalized_away = None;
        self.cup_ended_at = None;
    }

    /// Apply `event` to the cup: emit its end and [`Event::CupChanged`] when
    /// the persisted cup changed, then let the desired profile follow.
    pub(crate) fn cup_event(&mut self, event: &CupEvent, now: Duration) -> CoreOutput {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        let before = persisted(&self.user_session.cup);
        let undo = self.user_session.cup.last_ended.clone();
        let brew_dose = self.run_brew_dose();
        if let Some(ended) = self.user_session.cup.apply(event) {
            self.cup_ended_at = Some(self.clock);
            out.events.push(Event::CupEnded {
                reason: ended.reason,
                ended: ended.ended,
                brew_g: ended.brew_g,
                steam: Vec::new(),
            });
        }
        if self.user_session.cup.last_ended.is_some() && self.user_session.cup.last_ended != undo {
            // One value reset has its Undo too, and ends nothing.
            self.cup_ended_at = Some(self.clock);
        }
        if self.user_session.cup.recipe_shot.is_some() {
            self.settle_recipe_cup();
        } else if let Some(profile) = self.profile_sync.desired_profile().map(|(p, _)| p.clone()) {
            self.normalize_cup(&profile);
        }
        self.recipe_follow_brew_dose(brew_dose);
        if persisted(&self.user_session.cup) != before {
            self.cup_normalized_away = None;
            out.events.push(Event::CupChanged);
            self.refresh_cup_targets(now, &mut out);
        }
        out
    }

    /// Another pick ended this cup's changes (`event`). Were they part of what
    /// the DE1 is to hold, that follows as on a Reset, its stop at once. Values
    /// of a recipe that wasn't prepared were no part of it: nothing is sent.
    pub(crate) fn cup_left(&mut self, event: &CupEvent, now: Duration) -> CoreOutput {
        let desired = self.profile_sync.desired_profile();
        let id = desired.map(|(p, _)| p.id.clone());
        if self.cup_applies(id.as_deref()) {
            return self.cup_event(event, now);
        }
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        let brew_dose = self.run_brew_dose();
        if let Some(ended) = self.user_session.cup.apply(event) {
            self.cup_ended_at = Some(self.clock);
            self.cup_normalized_away = None;
            out.events.push(Event::CupEnded {
                reason: ended.reason,
                ended: ended.ended,
                brew_g: ended.brew_g,
                steam: Vec::new(),
            });
        }
        self.recipe_follow_brew_dose(brew_dose);
        out.events.push(Event::CupChanged);
        out
    }

    /// Re-apply the desired profile with the cup's changes, so the upload
    /// and the stop targets follow the cup.
    pub(crate) fn refresh_cup_targets(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(profile) = self.profile_sync.desired_profile().map(|(p, _)| p.clone()) else {
            return;
        };
        let shell = self.user_session.shell_qc;
        let o =
            self.set_desired_profile_as(Some(&profile), &shell, now, true, DesiredFrom::Refresh);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }

    /// Normalise the cup's changes against `profile` when they apply to it:
    /// a change equal to the profile's own is dropped, judged at the dose
    /// that will run (#735). A typed dose stays while it is older than a
    /// reading, or typed over one.
    fn normalize_cup(&mut self, profile: &CremaProfile) {
        let profile = &self.cup_base(profile);
        let cup = &mut self.user_session.cup;
        if cup.recipe_shot.is_some()
            || cup.changes.is_empty()
            || cup.profile_id.as_deref() != Some(profile.id.as_str())
        {
            return;
        }
        let reading = cup.dose_reading.filter(|r| !r.spent);
        let won = cup_dose(cup.changes.dose, cup.dose_typed_seq, reading.as_ref());
        let mut n = normalize_cup_changes(
            profile,
            &CupChanges {
                dose: won.map(|(g, _)| g),
                ..cup.changes
            },
        );
        n.dose = match won {
            Some((_, true)) => cup.changes.dose,
            Some((g, false)) => n.dose.or(reading.map(|_| g)),
            None => None,
        };
        if n.dose.is_none() {
            cup.dose_typed_at_ms = None;
            cup.dose_typed_seq = None;
        }
        cup.changes = n;
        if cup.changes.is_empty() {
            cup.profile_id = None;
            cup.dose_typed_at_ms = None;
            cup.dose_typed_seq = None;
            cup.changed_at_ms = None;
        }
    }

    /// The desired profile changed (or was re-sent): a different profile
    /// ends the cup, a maintenance one sets it aside, the same one
    /// re-normalises it (an edit of the active profile, or the profile a
    /// Save wrote). Called by
    /// [`set_desired_profile`](Self::set_desired_profile) before it adopts.
    pub(crate) fn cup_profile_picked(
        &mut self,
        profile: Option<&CremaProfile>,
        out: &mut CoreOutput,
    ) {
        let before = persisted(&self.user_session.cup);
        let pending = self.user_session.cup.clone();
        if let Some(ended) = self.user_session.cup.apply(&CupEvent::ProfilePicked {
            profile_id: profile.map(|p| p.id.clone()),
            maintenance: profile.is_some_and(is_maintenance),
        }) {
            self.cup_ended_at = Some(self.clock);
            out.events.push(Event::CupEnded {
                reason: ended.reason,
                ended: ended.ended,
                brew_g: ended.brew_g,
                steam: Vec::new(),
            });
        }
        if let Some(p) = profile {
            self.normalize_cup(p);
        }
        if persisted(&self.user_session.cup) != before {
            // The same profile re-sent, with changes now its own: what was
            // normalised away, for a Save that re-sent first.
            let dropped = dropped_from(pending.changes, self.user_session.cup.changes);
            self.cup_normalized_away = (pending.recipe_shot.is_none()
                && self.user_session.cup.last_ended == pending.last_ended
                && !dropped.is_empty())
            .then(|| EndedCup {
                changes: with_gaps_from(
                    dropped,
                    self.cup_normalized_away
                        .take()
                        .map(|a| a.changes)
                        .unwrap_or_default(),
                ),
                profile_id: pending.profile_id,
                dose_typed_at_ms: pending.dose_typed_at_ms,
                dose_typed_seq: pending.dose_typed_seq,
                changed_at_ms: pending.changed_at_ms,
                reason: Some(de1_domain::CupEndReason::Saved),
                ..EndedCup::default()
            });
            out.events.push(Event::CupChanged);
        }
    }

    /// A recipe moved on to another Shot step: this cup's one-offs were the
    /// last step's and end (settings-layering §2.14), even on the same
    /// profile. No refresh: the prepare adopts the new step next.
    pub(crate) fn cup_recipe_step_changed(&mut self, out: &mut CoreOutput) {
        let before = persisted(&self.user_session.cup);
        if let Some(ended) = self
            .user_session
            .cup
            .apply(&de1_domain::CupEvent::RecipeStepChanged)
        {
            self.cup_ended_at = Some(self.clock);
            out.events.push(Event::CupEnded {
                reason: ended.reason,
                ended: ended.ended,
                brew_g: ended.brew_g,
                steam: Vec::new(),
            });
        }
        if persisted(&self.user_session.cup) != before {
            self.cup_normalized_away = None;
            out.events.push(Event::CupChanged);
        }
    }

    /// The Quick Controls the desired `profile` runs with: this cup's
    /// changes over what Save made the recipe's, over the shell's, while the
    /// cup applies to it. The yield
    /// and ratio move as one (one target at a time). A maintenance profile
    /// takes none of the cup's, not even its reading.
    pub(crate) fn cup_qc(&self, profile: Option<&CremaProfile>) -> CupChanges {
        self.cup_qc_over(profile, &self.user_session.shell_qc)
    }

    /// [`cup_qc`](Self::cup_qc) over the shell's Quick Controls `shell`
    /// (a start's, before they become the desired profile's).
    pub(crate) fn cup_qc_over(
        &self,
        profile: Option<&CremaProfile>,
        shell: &CupChanges,
    ) -> CupChanges {
        let shell = *shell;
        let Some(profile) = profile.filter(|p| !is_maintenance(p)) else {
            return shell;
        };
        let id = Some(profile.id.as_str());
        let cup = &self.user_session.cup;
        if let Some(shot) = self.effective_shot_prepared(id) {
            // Without a dose of its own, the DE1 and the scale have the last
            // weigh, even one that isn't the shot's: beans a hand brew is
            // still to take, or the next cup's.
            let shot = if shot.dose_typed() {
                shot
            } else {
                shot.weighed_as(cup.dose_reading)
            };
            return shot.changes(&shell);
        }
        let changes = if self.cup_applies(id) {
            cup.changes
        } else {
            CupChanges::default()
        };
        shot_changes(
            &changes,
            cup.dose_typed_seq,
            &self.cup_layer(id),
            cup.dose_reading.as_ref(),
            &shell,
        )
    }

    /// A shot started at `now`: remember the profile it runs and when, for
    /// its end, and close the Undo window.
    pub(crate) fn cup_shot_started(&mut self, now: Duration) {
        let (profile_id, maintenance) = self
            .target_source()
            .map(|(p, _)| (Some(p.id.clone()), is_maintenance(p)))
            .unwrap_or((None, false));
        self.shot_cup = Some(ShotCup {
            profile_id,
            maintenance,
            started_at: now,
            at_stop: None,
        });
        self.user_session.cup.apply(&CupEvent::ShotStarted);
    }

    /// The shot stopped (the machine left the espresso): what it ran is the
    /// cup now.
    pub(crate) fn cup_shot_stopped(&mut self) {
        if let Some(shot) = &mut self.shot_cup {
            shot.at_stop = Some(self.user_session.cup.changes);
        }
    }

    /// Freeze the cup facts at a component shot's actual stop, including a
    /// discarded shot whose Undo may close the run later.
    pub(crate) fn recipe_cup_at_stop(&self) -> CupChanges {
        self.shot_cup
            .as_ref()
            .and_then(|s| s.at_stop)
            .unwrap_or(self.user_session.cup.changes)
    }

    pub(crate) fn cup_recipe_end_at(
        &mut self,
        at_end: CupChanges,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let reading_seq = self.user_session.recipe_reading_seq.take();
        self.cup_ended_step = self.recipe_prepared_step();
        let o = self.cup_event(
            &CupEvent::RecipeEnded {
                at_end,
                reading_seq,
            },
            now,
        );
        let run = self.user_session.recipe_run.as_ref();
        if run.is_some_and(|run| de1_domain::one_shot_step(run.doc()).is_some()) {
            // The run has what it made, for its Done card.
            self.user_session.cup.last_ended = None;
        }
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }

    /// A component shot of a recipe: a kept one uses up the weigh it began
    /// with (`spent`), and only the run's actual close can end its cup. Use the old shot's stop facts, not a change during settle,
    /// and the reading owned by that run rather than a newer weigh.
    pub(crate) fn cup_recipe_shot_completed(
        &mut self,
        ended: bool,
        spent: Option<u64>,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let at_end = self.recipe_cup_at_stop();
        self.shot_cup = None;
        if let Some(seq) = spent {
            let o = self.cup_spend_reading(seq, now);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
        }
        if ended {
            self.cup_recipe_end_at(at_end, now, out);
        }
    }

    /// A shot completed with `disposition`: a kept shot on the cup's profile
    /// ends what it ran and spends a reading from before its start.
    pub(crate) fn cup_shot_completed(
        &mut self,
        disposition: ShotDisposition,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let Some(shot) = self.shot_cup.take() else {
            // A completion with no start the core saw: nothing it ran is
            // known, so nothing ends.
            return;
        };
        self.cup_ended_step = None;
        let reading_before_start = self
            .user_session
            .cup_reading_at
            .is_none_or(|at| at <= shot.started_at);
        let o = self.cup_event(
            &CupEvent::ShotCompleted {
                disposition,
                profile_id: shot.profile_id,
                maintenance: shot.maintenance,
                at_stop: shot.at_stop,
                reading_before_start,
            },
            now,
        );
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
}
