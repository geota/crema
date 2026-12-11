//! The core-applied Shot prepare (`recipes-unified.md` §3.6, M3, M10).
//!
//! The run freezes the profile each Shot step runs at arm (§3.5). When a
//! Shot step becomes the one the next shot counts for
//! ([`RecipeRun::pending_shot`]), the core makes its profile the desired one
//! with the step's values ([`ShotStep::cup_changes`]) and emits
//! [`Event::StoreSelection`], which the shell writes verbatim. The step's
//! values are a level of their own, under this cup's and the shell's
//! Quick Controls ([`CremaCore::cup_qc_over`]), so a shell re-sending the
//! profile keeps them; they stay while the run is selected and go when it
//! ends. The profile sync uploads as for any desired change.
//!
//! - **A foreign profile ends the run.** Once a step is prepared, a desired
//!   profile with another id (a pick, a shot started on another profile,
//!   the hub's) ends the run as Partial, "The DE1's profile was changed
//!   elsewhere" ([`end_reason::PROFILE_CHANGED`]), once none of its flows
//!   is in flight.
//!   Decenza deactivates its recipe the same way when the loaded profile is
//!   not the recipe's (`MainController`'s `recipeReady`).
//! - **Nothing is prepared twice.** A step is prepared once, when it
//!   becomes pending, and not at all when the desired profile already has
//!   its fingerprint. A resume prepares nothing (M10): the step stays as
//!   prepared before the restart, so a headless wake uploads nothing.
//!
//! [`end_reason::PROFILE_CHANGED`]: de1_domain::recipe_run::end_reason::PROFILE_CHANGED
use super::*;
use de1_domain::{CremaProfile, ShotStep, StoredBrewSelection};

/// The Shot step the core prepared, and the profile it runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PreparedShot {
    step_id: String,
    profile_id: String,
    step: ShotStep,
}

/// Every frozen profile is for a Shot step of `doc`, and the one it names.
pub(super) fn check_shot_profiles(
    doc: &RecipeDoc,
    profiles: &BTreeMap<String, CremaProfile>,
) -> Result<(), String> {
    for (step_id, profile) in profiles {
        let Some(StepKind::Shot(shot)) =
            doc.steps.iter().find(|s| &s.id == step_id).map(|s| &s.kind)
        else {
            return Err("A profile for no Shot step of this recipe".into());
        };
        if let ProfileChoice::Profile { id, .. } = &shot.profile
            && *id != profile.id
        {
            return Err("A Shot step's profile is not the one it names".into());
        }
    }
    Ok(())
}

impl CremaCore {
    /// The attributed run, while it is selected: armed, in progress, parked
    /// or on its Done card, but not ended.
    fn recipe_selected_run(&self) -> Option<&RecipeRun> {
        self.user_session
            .recipe_run
            .as_ref()
            .filter(|run| self.user_session.recipe_attribution && run.phase() != RunPhase::Ended)
    }

    /// The pending Shot step, with its frozen profile (`None` inside when
    /// the arm gave it none).
    fn recipe_pending_shot(&self) -> Option<(PreparedShot, Option<CremaProfile>)> {
        let pending = self.recipe_selected_run()?.pending_shot()?;
        let profile = self
            .user_session
            .recipe_shot_profiles
            .get(&pending.step_id)
            .cloned();
        Some((
            PreparedShot {
                step_id: pending.step_id,
                profile_id: profile.as_ref().map(|p| p.id.clone()).unwrap_or_default(),
                step: pending.step,
            },
            profile,
        ))
    }

    /// The prepared step's values for `profile`, the recipe level under this
    /// cup's changes (settings-layering §2.1): only for the step's own
    /// profile, and only while its run is selected.
    pub(crate) fn recipe_shot_changes(&self, profile: &CremaProfile) -> Option<CupChanges> {
        let prepared = self.user_session.recipe_prepared.as_ref()?;
        (prepared.profile_id == profile.id && self.recipe_selected_run().is_some())
            .then(|| prepared.step.cup_changes(profile))
    }

    /// A resume: the pending step counts as prepared, and nothing is
    /// uploaded for it (M10).
    pub(crate) fn recipe_resumed_prepared(&mut self) {
        self.user_session.recipe_prepared = self
            .recipe_pending_shot()
            .filter(|(_, profile)| profile.is_some())
            .map(|(prepared, _)| prepared);
    }

    /// Prepare the pending Shot step, or end the run when the DE1 was given
    /// another profile — see the module docs. Run before anything uploads:
    /// on every tick and on every desired-profile change.
    pub(crate) fn drive_recipe_prepare(&mut self, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        self.end_recipe_on_foreign_profile(out);
        if self.recipe_selected_run().is_none() {
            self.recipe_unprepare();
            return;
        }
        let Some((next, profile)) = self.recipe_pending_shot() else {
            // The last Shot step is done: its values stay until the run ends.
            return;
        };
        let Some(profile) = profile else {
            // A step with no frozen profile runs what the DE1 holds.
            self.recipe_unprepare();
            return;
        };
        if self
            .user_session
            .recipe_prepared
            .as_ref()
            .is_some_and(|p| p.step_id == next.step_id && p.profile_id == next.profile_id)
        {
            return;
        }
        self.user_session.recipe_prepared = Some(next);
        // Another profile ends this cup's one-offs, as any pick does.
        self.cup_profile_picked(Some(&profile), out);
        let qc = self.cup_qc(Some(&profile));
        let fingerprint = de1_domain::effective_profile_fingerprint(
            &profile,
            &de1_domain::normalize_cup_changes(&profile, &qc),
        )
        .unwrap_or_default();
        let held = self
            .profile_sync
            .desired_profile()
            .map(|(p, _)| p.id.clone());
        if held.as_deref() == Some(profile.id.as_str())
            && self.profile_sync.desired_fingerprint() == Some(fingerprint.as_str())
        {
            // Already what the DE1 is to hold: nothing to upload (M10).
            return;
        }
        let recipe_id = self.recipe_selected_run().map(|run| run.doc().id.clone());
        self.adopt_desired_profile(Some(&profile), &qc);
        out.events.push(Event::StoreSelection {
            stored: StoredBrewSelection {
                active_profile_id: Some(profile.id.clone()),
                active_recipe_id: recipe_id,
            },
        });
        // As `set_desired_profile` does: the scale's dose and the packet's
        // group target follow before the upload; the settle needs a wake.
        self.push_scale_dose(out);
        self.drive_shot_settings(out, false);
        self.emit_wake(out);
    }

    /// The step's values come off the desired profile: re-adopt it with
    /// this cup's changes alone. The upload follows on the next drive.
    fn recipe_unprepare(&mut self) {
        if self.user_session.recipe_prepared.take().is_none() {
            return;
        }
        if let Some(profile) = self.profile_sync.desired_profile().map(|(p, _)| p.clone()) {
            let qc = self.cup_qc(Some(&profile));
            self.adopt_desired_profile(Some(&profile), &qc);
        }
    }

    /// The desired profile is not the prepared step's: end the run as
    /// Partial once none of its flows is in flight (a shot until it is
    /// captured, a pour until it completes).
    ///
    /// The close carries the row a resume's close would: a hand brew's from
    /// its frozen selections; none when the run's shots are its rows; the
    /// run-only row when no shot ran. A close that needs what only the
    /// history knows (a shot that ran but no longer holds its step) is not
    /// guessed: the run stays for the user to end, and the step's values
    /// stay off the other profile. A parked run stays parked.
    fn end_recipe_on_foreign_profile(&mut self, out: &mut CoreOutput) {
        let Some(prepared) = &self.user_session.recipe_prepared else {
            return;
        };
        if self.recipe_shot_claim.is_some() || self.recipe_water_claim.is_some() {
            return;
        }
        let Some((desired, _)) = self.profile_sync.desired_profile() else {
            return;
        };
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return;
        };
        let brew = run.doc().brew.is_some();
        let owned = run
            .open_projection()
            .is_some_and(|open| !open.shots.is_empty());
        if desired.id == prepared.profile_id
            || !(if brew {
                self.user_session.recipe_brew_selections.is_some()
            } else {
                owned || run.no_shot_ran()
            })
        {
            return;
        }
        let now = self.clock;
        let mut candidate = run.clone();
        let mut events = candidate.end_profile_changed(self.recipe_now(now));
        let Some(closed) = events.iter_mut().find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        }) else {
            return;
        };
        let summary_row = if brew {
            self.user_session
                .recipe_brew_selections
                .as_ref()
                .and_then(|selections| closed.recovered_brew_row(selections))
        } else if owned {
            None
        } else {
            closed.record.summary_shot_id = Some(de1_domain::new_shot_id());
            closed
                .record
                .run_only_row_for_empty_group(Duration::from_millis(closed.duration_ms))
        };
        if (brew || !owned) && summary_row.is_none() {
            return;
        }
        let closed_id = closed.record.id.clone();
        self.user_session.recipe_prepared = None;
        self.user_session.recipe_run = Some(candidate);
        if events
            .iter()
            .any(|event| matches!(event, RunEvent::CupEnded))
        {
            self.cup_recipe_end_at(self.user_session.cup.changes, now, out);
        }
        self.refresh_armed_recipe_brew_selections();
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Session(Box::new(
                RecipeSessionChange {
                    run_id: closed_id,
                    events,
                    open_run: None,
                    session_json: String::new(),
                    released_shots: Vec::new(),
                    summary_row: summary_row.map(Box::new),
                    brew_debit: None,
                    session_only: false,
                },
            )));
        self.seal_recipe_handoff(now);
    }
}

#[cfg(test)]
#[path = "shot_prepare_tests.rs"]
mod tests;
