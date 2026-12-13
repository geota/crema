//! A hot-water pour counted for a recipe's Water step (§3.9), through the
//! same flow claim a shot takes: its physical start claims the step
//! ([`CremaCore::recipe_flow_claim`]), its `WaterSessionCompleted` finishes
//! that exact claim (`flow_ended_claimed`), and a reset loses it
//! (`flow_lost_claimed`, the step left Unconfirmed). A pour has no history
//! row of its own, so its transition queues as a rowless session handoff,
//! in order with shot captures.
use super::*;

impl CremaCore {
    /// A hot-water pour began: claim the Water step it counts for. A start
    /// first seen mid-pour claims nothing, as for a shot.
    pub(crate) fn recipe_water_started(&mut self, now: Duration) {
        self.recipe_water_lost();
        if !self.user_session.recipe_attribution
            || self.read_only
            || self.began_unseen()
            || self.recipe_close_waits()
        {
            return;
        }
        self.recipe_water_claim = self.recipe_flow_claim(MachineSession::Water, now);
    }

    /// Leave run `run_id` with only its close waiting for the user's End or
    /// Mark done (the history's facts), and save that at once: a
    /// session-only checkpoint, so a restart finds it close-pending.
    pub(crate) fn recipe_enter_close_pending(&mut self, run_id: String, now: Duration) {
        self.user_session.recipe_close_pending = Some(run_id.clone());
        if self.read_only || !self.user_session.recipe_attribution {
            return;
        }
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Session(Box::new(
                RecipeSessionChange {
                    run_id,
                    events: Vec::new(),
                    open_run: None,
                    session_json: String::new(),
                    released_shots: Vec::new(),
                    summary_row: None,
                    brew_debit: None,
                    session_only: true,
                },
            )));
        self.seal_recipe_handoff(now);
    }

    /// The run's last pour completed and its close waits for Mark done.
    pub(crate) fn recipe_close_waits(&self) -> bool {
        self.user_session.recipe_run.as_ref().is_some_and(|run| {
            self.user_session.recipe_close_pending.as_deref() == Some(run.run_id())
        })
    }

    /// The claimed pour has no completion (a reset, or a start whose end was
    /// missed): its step is left Unconfirmed, never counted.
    pub(crate) fn recipe_water_lost(&mut self) {
        if let Some(claim) = self.recipe_water_claim.take()
            && let Some(run) = self.user_session.recipe_run.as_mut()
        {
            run.flow_lost_claimed(&claim, MachineSession::Water);
        }
    }

    /// The claimed pour completed: its step is done and the run moves on.
    /// A pour that closes the run records the close the core can prove
    /// ([`recipe_core_close_row`](Self::recipe_core_close_row)). A close that
    /// needs what only the shell knows is left pending: the pour has
    /// poured, so the overlay is off and no later pour counts for the step,
    /// and Mark done closes the run with those facts.
    pub(crate) fn recipe_water_completed(
        &mut self,
        ran: Duration,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let Some(claim) = self.recipe_water_claim.take() else {
            return;
        };
        let at = self.recipe_now(now);
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return;
        };
        let mut candidate = run.clone();
        let mut events = candidate.flow_ended_claimed(
            &claim,
            &FlowEnd {
                kind: MachineSession::Water,
                id: format!("water:{}", claim.started_ms()),
                kept: true,
                ran_s: Some(ran.as_secs_f32()),
                weighed_g: None,
                previous_profile: false,
                started_ms: claim.started_ms(),
            },
            at,
        );
        if events.is_empty() {
            return;
        }
        let mut summary_row = None;
        let mut closed_id = None;
        if let Some(closed) = events.iter_mut().find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        }) {
            let Some(row) = self.recipe_core_close_row(run, closed) else {
                // The run keeps the step current, its pour spent.
                self.recipe_enter_close_pending(run.run_id().to_owned(), now);
                return;
            };
            summary_row = row;
            closed_id = Some(closed.record.id.clone());
        }
        let session_only = closed_id.is_none();
        let run_id = closed_id.unwrap_or_else(|| candidate.run_id().to_owned());
        let ended = events
            .iter()
            .any(|event| matches!(event, RunEvent::CupEnded));
        self.user_session.recipe_run = Some(candidate);
        if ended {
            // The run's close ends its cup, as a hand step's close does.
            self.cup_recipe_end_at(self.user_session.cup.changes, now, out);
        }
        self.refresh_armed_recipe_brew_selections();
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Session(Box::new(
                RecipeSessionChange {
                    run_id,
                    events,
                    open_run: None,
                    session_json: String::new(),
                    released_shots: Vec::new(),
                    summary_row,
                    brew_debit: None,
                    session_only,
                },
            )));
        self.seal_recipe_handoff(now);
    }

    /// The row a close the core makes on its own records, as a resume's
    /// close finds it, or `None` when only the shell's facts can say:
    /// - a hand brew: its row, recovered from the selections frozen at arm;
    /// - the run's shots own its group: no row, they are its rows;
    /// - no shot ran: the run-only row, its group provably empty.
    ///
    /// A shot that ran but owns nothing, or a live hand brew (whose row
    /// takes the bag), needs the history's or the shell's facts.
    /// `run` is the run before the close, `closed` its close.
    pub(crate) fn recipe_core_close_row(
        &self,
        run: &RecipeRun,
        closed: &mut de1_domain::RunClosed,
    ) -> Option<Option<Box<StoredShot>>> {
        if run.doc().brew.is_some() {
            let selections = self.user_session.recipe_brew_selections.as_ref()?;
            return closed
                .recovered_brew_row(selections)
                .map(|r| Some(Box::new(r)));
        }
        if run
            .open_projection()
            .is_some_and(|open| !open.shots.is_empty())
        {
            return Some(None);
        }
        if !run.no_shot_ran() {
            return None;
        }
        closed.record.summary_shot_id = Some(de1_domain::new_shot_id());
        closed
            .record
            .run_only_row_for_empty_group(Duration::from_millis(closed.duration_ms))
            .map(|r| Some(Box::new(r)))
    }

    /// The DE1 went to sleep: an armed recipe that needs it parks (§3.12),
    /// so its overlay comes off and no pour or shot after the wake counts
    /// for it until it is armed again. The parking is checkpointed.
    pub(crate) fn recipe_de1_slept(&mut self, now: Duration) {
        if self.read_only {
            return;
        }
        let Some(run) = self.user_session.recipe_run.as_mut() else {
            return;
        };
        let events = run.de1_slept();
        if events.is_empty() || !self.user_session.recipe_attribution {
            return;
        }
        let run_id = run.run_id().to_owned();
        self.pending_recipe_handoffs
            .push_back(PendingRecipeHandoff::Session(Box::new(
                RecipeSessionChange {
                    run_id,
                    events,
                    open_run: None,
                    session_json: String::new(),
                    released_shots: Vec::new(),
                    summary_row: None,
                    brew_debit: None,
                    session_only: true,
                },
            )));
        self.seal_recipe_handoff(now);
    }
}
