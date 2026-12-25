//! The core-applied Shot prepare (`recipes-unified.md` §3.6, M3, M10).
//!
//! The run freezes the profile each Shot step runs at arm (§3.5). When a
//! Shot step becomes the one the next shot counts for
//! ([`RecipeRun::pending_shot`]), the core prepares it: the desired profile
//! becomes the step's **layered body**, its frozen profile with the step's
//! values applied ([`ShotStep::cup_changes`], `effective_crema_profile`),
//! and [`Event::StoreSelection`] tells the shell to store the profile key.
//! The profile sync uploads it as for any desired change.
//!
//! - **One owned layer.** The cup stack is: the saved profile, then the
//!   recipe step, then the shell's Quick Controls and this cup's one-offs
//!   (settings-layering §2.1). Because the step's values are in the body,
//!   everything above resolves through them: a one-off is normalised
//!   against the step's value, not the saved profile's; `resolved_cup`
//!   shows the step's; and a grams or ratio target above replaces the
//!   step's target whole, never field by field. The layer has one owner
//!   record, [`PreparedShot`] (the step and its profile id), kept in the
//!   session snapshot. Every arm, end and unprepare takes the layer off
//!   through it, re-adopting the saved profile: the last body the shell sent
//!   for it (an edit saved meanwhile), else the frozen one.
//! - **One-offs belong to their step.** When the prepared step changes,
//!   even on the same profile id, this cup's one-offs end (§2.14).
//! - **The frozen body is pinned.** While a step is prepared, a desired
//!   change carrying its profile id (the shell's resend, a library edit, the
//!   cup's own refresh) adopts the layered body, never the body it carries.
//! - **Only a pick of another profile ends the run** (a user's pick, a shot
//!   started on another profile, the hub's). The cup's own refresh never
//!   counts as a pick. A run only armed is disarmed: nothing was made, so
//!   it leaves no History row (X69). A started one ends as Partial with
//!   [`end_reason::PROFILE_CHANGED`] once none of its flows is in flight, so
//!   a shot's capture is queued before the close. If the core can't prove
//!   the close's history row, the run is deactivated anyway (no flow
//!   counts, nothing is prepared) and only its close waits for the user's
//!   End or Mark done, as R7's close does. Decenza deactivates its recipe
//!   the same way when the loaded profile is not the recipe's
//!   (`MainController`'s `recipeReady`).
//! - **Nothing is uploaded unattended (M10).** A step is prepared once. A
//!   resume restores the owner record from the snapshot (a step whose shot
//!   is done included) and puts the layered body back as state alone: the
//!   upload waits for a changed profile or a start.
//!
//! [`end_reason::PROFILE_CHANGED`]: de1_domain::recipe_run::end_reason::PROFILE_CHANGED
use super::*;
use de1_domain::{CremaProfile, StoredBrewSelection};

/// The owner record of the recipe step layer: the Shot step prepared on the
/// DE1, and the profile id it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreparedShot {
    pub(crate) step_id: String,
    pub(crate) profile_id: String,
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
    /// or on its Done card; not ended, and not waiting for its close.
    pub(super) fn recipe_selected_run(&self) -> Option<&RecipeRun> {
        self.user_session.recipe_run.as_ref().filter(|run| {
            self.user_session.recipe_attribution
                && run.phase() != RunPhase::Ended
                && !self.recipe_close_waits()
        })
    }

    /// Step `step_id`'s layered body: its frozen profile with the step's
    /// values applied. `None` for a step with no frozen profile.
    pub(super) fn recipe_step_profile(&self, step_id: &str) -> Option<CremaProfile> {
        let run = self.user_session.recipe_run.as_ref()?;
        let StepKind::Shot(step) = &run.doc().steps.iter().find(|s| s.id == step_id)?.kind else {
            return None;
        };
        let body = self.user_session.recipe_shot_profiles.get(step_id)?;
        Some(de1_domain::effective_crema_profile(
            body,
            &step.cup_changes(body),
        ))
    }

    /// What the prepared Shot step's shot runs to, grams: the desired
    /// profile's target. While the hand brew's weigh waits for the brew, the
    /// cup holds it as its dose, and the shot won't run it.
    fn recipe_shot_yield(&self) -> Option<f32> {
        let run = self.user_session.recipe_run.as_ref();
        if self.cup_brew_dose().is_none() || !run.is_some_and(RecipeRun::brew_dose_open) {
            return self.desired_target_yield();
        }
        let (profile, qc) = self.profile_sync.desired_profile()?;
        let qc = CupChanges { dose: None, ..*qc };
        crate::target_yield(profile, &qc, None)
    }

    /// The target the running shot stops at now, given to the run, whose step
    /// keeps the last one: called at the shot's start, and on every change of
    /// the desired profile, which a yield changed for this cup is.
    pub(crate) fn recipe_note_shot_target(&mut self) {
        if self.recipe_shot_claim.is_none() || self.shot_started.is_none() {
            return;
        }
        let g = self.effective_target_weight().unwrap_or(0.0);
        let held = self
            .user_session
            .recipe_run
            .as_ref()
            .and_then(RecipeRun::shot_target_g);
        if held != Some(g) {
            self.change_recipe_run(|run| run.set_shot_target(g));
        }
    }

    /// What each Shot step would run to: the desired profile's target for the
    /// prepared one, the step's own body's for the others. The run reads it
    /// for the steps still to do, and those whose shot left no target.
    pub(crate) fn recipe_shot_previews(&self) -> BTreeMap<String, f32> {
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return BTreeMap::new();
        };
        let prepared = self.user_session.recipe_prepared.as_ref();
        run.doc()
            .steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::Shot(_)))
            .filter_map(|s| {
                let body = self
                    .recipe_step_profile(&s.id)
                    .filter(|_| prepared.is_none_or(|p| p.step_id != s.id));
                // A step with no frozen profile runs what the DE1 holds.
                let g = match body {
                    Some(body) => {
                        let saved = run.saved_shot(&s.id).unwrap_or_default();
                        crate::target_yield(&body, &saved.changes, None)
                    }
                    None => self.recipe_shot_yield(),
                }?;
                Some((s.id.clone(), g))
            })
            .collect()
    }

    /// `profile` as a desired change adopts it: the prepared step's layered
    /// body when it carries the step's profile id (the pin), else itself.
    pub(crate) fn recipe_pinned(&self, profile: &CremaProfile) -> CremaProfile {
        self.user_session
            .recipe_prepared
            .as_ref()
            .filter(|p| p.profile_id == profile.id)
            .and_then(|p| self.recipe_step_profile(&p.step_id))
            .unwrap_or_else(|| profile.clone())
    }

    /// The effective profile the next shot on `profile` runs: the prepared
    /// step's layered body when `profile` is its profile, else `profile`.
    /// Every start check reads it (the missing-scale warning, Require
    /// Scale), as the start's adopt does.
    /// The pending Shot step counts first: a start before the tick that
    /// prepares it runs its body all the same.
    pub(crate) fn next_shot_profile(&self, profile: &CremaProfile) -> CremaProfile {
        self.recipe_selected_run()
            .and_then(RecipeRun::pending_shot)
            .and_then(|pending| self.recipe_step_profile(&pending.step_id))
            .filter(|body| body.id == profile.id)
            .unwrap_or_else(|| self.recipe_pinned(profile))
    }

    /// A pick of `profile`: another profile than the prepared step's ends
    /// the run (see the module docs). `saved`, the body the shell sent for
    /// the step's own, is kept for when the layer comes off.
    pub(crate) fn recipe_profile_picked(
        &mut self,
        profile: Option<&CremaProfile>,
        saved: Option<&CremaProfile>,
    ) {
        if let (Some(prepared), Some(profile)) = (&self.user_session.recipe_prepared, profile) {
            if prepared.profile_id == profile.id {
                if let Some(saved) = saved {
                    self.user_session.recipe_sent_profile = Some(saved.clone());
                }
            } else {
                self.user_session.recipe_end_requested = true;
            }
        }
    }

    /// The owner record, for the session snapshot.
    pub(crate) fn recipe_prepared_record(&self) -> Option<PreparedShot> {
        self.user_session.recipe_prepared.clone()
    }

    /// A resume: the owner record is the pending Shot step's, which the
    /// tick before the snapshot may have prepared after it was written, or
    /// when every Shot step is done, the snapshot's (`saved`). The layered
    /// body goes back on a desired profile with its id as state alone
    /// (M10).
    pub(crate) fn recipe_resumed_prepared(&mut self, saved: Option<PreparedShot>) {
        let pending = self.recipe_selected_run().map(RecipeRun::pending_shot);
        let record = match pending {
            None => None,
            Some(Some(pending)) => self
                .user_session
                .recipe_shot_profiles
                .get(&pending.step_id)
                .map(|profile| PreparedShot {
                    profile_id: profile.id.clone(),
                    step_id: pending.step_id,
                }),
            Some(None) => saved,
        }
        .filter(|p| self.recipe_step_profile(&p.step_id).is_some());
        self.user_session.recipe_prepared = record;
        self.user_session.recipe_end_requested = false;
        let desired = self.profile_sync.desired_profile().map(|(p, _)| p.clone());
        if let (Some(desired), Some(prepared)) = (&desired, &self.user_session.recipe_prepared)
            && desired.id != prepared.profile_id
        {
            // The shell's send came first, with another profile: that is a
            // pick of it, which ends the run (its flows allowing).
            self.user_session.recipe_end_requested = true;
            return;
        }
        let body = match desired {
            // The shell's send came first: put the layer back on it.
            Some(desired) => self.recipe_pinned(&desired),
            // It comes next, and with the step's profile id adopts the same.
            None => match &self.user_session.recipe_prepared {
                Some(p) => match self.recipe_step_profile(&p.step_id) {
                    Some(body) => body,
                    None => return,
                },
                None => return,
            },
        };
        if self.user_session.recipe_prepared.is_some() {
            let qc = self.cup_qc(Some(&body));
            self.restore_desired_profile(&body, &qc);
        }
    }

    /// Prepare the pending Shot step, or end the run a pick asked to end —
    /// see the module docs. Run before anything uploads: on every tick and
    /// on every desired-profile change.
    pub(crate) fn drive_recipe_prepare(&mut self, out: &mut CoreOutput) {
        self.recipe_note_shot_target();
        if self.read_only {
            return;
        }
        if std::mem::take(&mut self.user_session.recipe_step_stale) {
            self.push_scale_dose(out);
            self.drive_shot_settings(out, false);
            self.emit_wake(out);
        }
        if self.user_session.recipe_end_requested {
            self.end_recipe_on_foreign_pick(out);
            return;
        }
        let Some(run) = self.recipe_selected_run() else {
            self.recipe_unprepare();
            return;
        };
        let Some(pending) = run.pending_shot() else {
            // The last Shot step is done: its values stay until the run ends.
            return;
        };
        let recipe_id = run.doc().id.clone();
        let Some(body) = self.recipe_step_profile(&pending.step_id) else {
            // A step with no frozen profile runs what the DE1 holds.
            self.recipe_unprepare();
            return;
        };
        if self
            .user_session
            .recipe_prepared
            .as_ref()
            .is_some_and(|p| p.step_id == pending.step_id)
        {
            return;
        }
        self.user_session.recipe_prepared = Some(PreparedShot {
            step_id: pending.step_id,
            profile_id: body.id.clone(),
        });
        // Another profile's: an edit made from now on wouldn't reach it.
        self.user_session
            .recipe_sent_profile
            .take_if(|sent| sent.id != body.id);
        // This cup's one-offs were the last step's (§2.14).
        self.cup_recipe_step_changed(out);
        let qc = self.cup_qc(Some(&body));
        let fingerprint = de1_domain::effective_profile_fingerprint(
            &body,
            &de1_domain::normalize_cup_changes(&body, &qc),
        )
        .unwrap_or_default();
        let held = self
            .profile_sync
            .desired_profile()
            .map(|(p, _)| p.id.clone());
        let same = held.as_deref() == Some(body.id.as_str())
            && self.profile_sync.desired_fingerprint() == Some(fingerprint.as_str());
        // The step's layered body is always adopted: it is what this cup's
        // changes go over from now on. The fingerprint only says whether
        // anything is to upload.
        self.adopt_desired_profile(Some(&body), &qc);
        if same {
            // Already what the DE1 is to hold: nothing to upload (M10).
            return;
        }
        out.events.push(Event::StoreSelection {
            stored: StoredBrewSelection {
                active_profile_id: Some(body.id.clone()),
                active_recipe_id: Some(recipe_id),
            },
        });
        // As `set_desired_profile` does: the scale's dose and the packet's
        // group target follow before the upload; the settle needs a wake.
        self.push_scale_dose(out);
        self.drive_shot_settings(out, false);
        self.emit_wake(out);
    }

    /// The run was armed for its next cup with the recipe Brew's Save stored:
    /// `profiles` are its Shot steps' frozen ones, and the prepared step's
    /// body is its. State alone: what the DE1 and the scale hear follows on
    /// the next drive.
    pub(super) fn recipe_took_profiles(&mut self, profiles: BTreeMap<String, CremaProfile>) {
        self.user_session.recipe_shot_profiles = profiles;
        let Some(prepared) = self.user_session.recipe_prepared.clone() else {
            return;
        };
        self.user_session.recipe_step_stale = true;
        let desired = self.profile_sync.desired_profile().map(|(p, _)| &p.id);
        match self.recipe_step_profile(&prepared.step_id) {
            Some(body) if body.id == prepared.profile_id => {
                if desired == Some(&body.id) {
                    let qc = self.cup_qc(Some(&body));
                    self.adopt_desired_profile(Some(&body), &qc);
                }
            }
            // The step is gone, or another profile's.
            _ => self.recipe_unprepare(),
        }
    }

    /// Take the recipe step layer off through its owner record: a desired
    /// profile still the step's goes back to the saved one, as last sent
    /// (else its frozen body), with this cup's changes. The upload follows
    /// on the next drive.
    pub(crate) fn recipe_unprepare(&mut self) {
        let sent = self.user_session.recipe_sent_profile.take();
        let Some(prepared) = self.user_session.recipe_prepared.take() else {
            return;
        };
        if self
            .profile_sync
            .desired_profile()
            .is_none_or(|(p, _)| p.id != prepared.profile_id)
        {
            return;
        }
        let frozen = self
            .user_session
            .recipe_shot_profiles
            .get(&prepared.step_id);
        if let Some(body) = sent
            .filter(|sent| sent.id == prepared.profile_id)
            .or_else(|| frozen.cloned())
        {
            let qc = self.cup_qc(Some(&body));
            self.adopt_desired_profile(Some(&body), &qc);
        }
    }

    /// Leave an armed run for another pick (X69): it ends with nothing made,
    /// its waiting Start and its values on the DE1 go, and an entry of its
    /// own keeps a relaunch from arming it again. Whether there was one.
    pub(crate) fn recipe_disarm(&mut self, out: &mut CoreOutput) -> bool {
        let Some((run_id, true)) =
            self.change_recipe_run(|run| (run.run_id().to_owned(), run.disarm()))
        else {
            return false;
        };
        self.user_session.recipe_end_requested = false;
        self.user_session.recipe_close_pending = None;
        self.report_left_start(out);
        if self.user_session.recipe_prepared.is_some() {
            // This cup's one-offs were that step's (§2.14).
            self.cup_recipe_step_changed(out);
        }
        self.recipe_unprepare();
        self.queue_session_handoff(RecipeSessionChange {
            run_id,
            events: Vec::new(),
            open_run: None,
            session_json: String::new(),
            released_shots: Vec::new(),
            summary_row: None,
            brew_debit: None,
            session_only: true,
            brew_draft: None,
            run_only_if_no_rows: false,
            note: None,
        });
        self.seal_recipe_handoff(self.clock);
        true
    }

    /// A pick of another profile: disarm a run only armed
    /// ([`recipe_disarm`](Self::recipe_disarm)), or end a started one as
    /// Partial once none of its
    /// flows is in flight (a shot until it is captured, a pour or a
    /// steam until it completes), so its capture is queued before the close.
    ///
    /// The close carries the row the core can prove
    /// ([`recipe_core_close_row`](Self::recipe_core_close_row)). When it
    /// can't, the run is deactivated all the same: it is no longer
    /// selected, so no flow counts for it and nothing is prepared, and only
    /// its close waits for the user's End or Mark done with the history's
    /// facts. A parked run stays parked.
    fn end_recipe_on_foreign_pick(&mut self, out: &mut CoreOutput) {
        if self.recipe_shot_claim.is_some() || self.recipe_rowless_claim.is_some() {
            return;
        }
        self.user_session.recipe_end_requested = false;
        if self.recipe_selected_run().is_some() && self.recipe_disarm(out) {
            return;
        }
        // The picked profile is desired now: the layer's record goes.
        self.user_session.recipe_prepared = None;
        self.user_session.recipe_sent_profile = None;
        let Some(run) = self.recipe_selected_run() else {
            return;
        };
        let now = self.clock;
        let mut candidate = run.clone();
        let mut events = candidate.end_profile_changed(self.recipe_now(now));
        let Some(closed) = events.iter_mut().find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        }) else {
            return;
        };
        let Some(summary_row) = self.recipe_core_close_row(run, closed) else {
            // Deactivated: its close ends the recipe and arms no next cup,
            // so nothing prepares over the profile just picked.
            let run_id = run.run_id().to_owned();
            self.change_recipe_run(RecipeRun::hold_rearm);
            self.recipe_enter_close_pending(run_id, now);
            self.report_left_start(out);
            return;
        };
        let closed_id = closed.record.id.clone();
        self.set_recipe_run(Some(candidate));
        self.report_left_start(out);
        if events
            .iter()
            .any(|event| matches!(event, RunEvent::CupEnded))
        {
            self.cup_recipe_end_at(self.user_session.cup.changes, now, out);
        }
        self.refresh_armed_recipe_brew_selections();
        self.queue_session_handoff(RecipeSessionChange {
            run_id: closed_id,
            events,
            open_run: None,
            session_json: String::new(),
            released_shots: Vec::new(),
            summary_row,
            brew_debit: None,
            session_only: false,
            brew_draft: None,
            run_only_if_no_rows: false,
            note: None,
        });
        self.seal_recipe_handoff(now);
    }
}

#[cfg(test)]
#[path = "shot_prepare_tests.rs"]
mod tests;
