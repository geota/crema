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
        if !self.user_session.recipe_attribution || self.read_only || self.began_unseen() {
            return;
        }
        self.recipe_water_claim = self.recipe_flow_claim(MachineSession::Water, now);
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
    /// A pour that closes the run records the close as a hand step's close
    /// would: with no row when the run's shots own the group, or with the
    /// run-only row when the recipe has no shot steps and no hand brew. A
    /// close that needs what only the shell knows (a hand brew's bag, or
    /// whether a shot-step group has rows) is not guessed: the step is left
    /// Unconfirmed, and Mark done closes it with those facts.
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
        let Some(run) = self.user_session.recipe_run.as_mut() else {
            return;
        };
        let before = run.open_projection();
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
            let owned = before.as_ref().is_some_and(|open| !open.shots.is_empty());
            if run.doc().brew.is_some() || !owned {
                closed.record.summary_shot_id = Some(de1_domain::new_shot_id());
                let row = (run.doc().brew.is_none())
                    .then(|| {
                        closed
                            .record
                            .run_only_row(Duration::from_millis(closed.duration_ms))
                    })
                    .flatten();
                let Some(row) = row else {
                    run.flow_lost_claimed(&claim, MachineSession::Water);
                    return;
                };
                summary_row = Some(Box::new(row));
            }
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
}
