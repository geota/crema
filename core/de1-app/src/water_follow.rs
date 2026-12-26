//! The hot water that starts by itself after a shot (#864,
//! `planning/specs/shot-water.md`). One question is answered here: does this
//! physical shot still allow one automatic water request?
//!
//! `Off` → `Armed` (the shot runs) → `Countdown` (the DE1 went Idle after
//! Crema's stop) → prepared → `Requested` (let out) → `Unresolved` (no water
//! in 5 s). Nothing here is saved. Every way out is final: only the next
//! shot arms again.
//!
//! - **Armed** by a shot that claimed its Shot step with a Water step right
//!   behind it, with the setting on, on a machine that may have it
//!   ([`de1_domain::water_follow`]), with a cup scale and auto-tare. Not by
//!   a start that came from elsewhere ([`StartOrigin`](crate::shot_start::StartOrigin)).
//! - **Any tap cancels** on entry, whatever it then does or is refused for:
//!   Stop, a start, either scale-button action, any action on the run. So do
//!   a moved cup, any state but Idle, a lost link, and a tare.
//! - **Asked twice.** [`CremaCore::follow_shot_allows`] is read as the
//!   request is prepared and again as its write leaves the shell's queue
//!   ([`crate::one_use`]).
//! - **Waiting is no exit.** The shot's save, an upload and the packet's
//!   confirmation may finish up to the end of the window. They never move it.
//! - **On its way.** From the moment it is let out until the DE1 shows what
//!   it did with it, no settings packet, profile or calibration goes out:
//!   the DE1 may still act on a late request, and nothing yet proves that it
//!   dropped one. A start of the user's own ends that wait after 5 s, and
//!   any state but Idle ends it at once.
//!
//! A shell turns it on only for a session with a screen, never for a
//! headless window. Nothing turns it on yet (#864's PR 4).

use std::time::Duration;

use de1_domain::water_follow::{
    CupWatch, FOLLOW_DELAY, FOLLOW_ENTRY, FOLLOW_WINDOW, MachineFacts, follow_class, follow_offered,
};
use de1_domain::{FlowClaim, MachineSession, RunAction, RunActionKind, StepKind};
use de1_protocol::{MachineState, MmrRegister};

use crate::shot_start::StartOrigin;
use crate::water_limit::WaterLimitClaim;
use crate::{CoreOutput, CremaCore, StopReason};

/// The setting, what the DE1 said of itself, and the state machine.
#[derive(Debug, Default)]
pub(crate) struct WaterFollow {
    on: bool,
    may_try: bool,
    facts: MachineFacts,
    state: Follow,
}

#[derive(Debug, Default)]
enum Follow {
    #[default]
    Off,
    Armed(FollowShot),
    Countdown {
        shot: FollowShot,
        /// The DE1's first Idle report after the shot.
        since: Duration,
        /// The one request was made.
        prepared: bool,
    },
    /// Let out: the DE1 has until this time to start water.
    Requested(Duration),
    Unresolved,
}

/// The one physical shot, and what is known of it so far.
#[derive(Debug)]
struct FollowShot {
    claim: FlowClaim,
    water_step: String,
    cup: CupWatch,
    /// When Crema's weight or volume stop was decided.
    stopped_at: Option<Duration>,
    settled_g: Option<f32>,
    /// The shot's id, once its run counted it.
    counted: Option<String>,
}

impl WaterFollow {
    const fn shot_mut(&mut self) -> Option<&mut FollowShot> {
        match &mut self.state {
            Follow::Armed(shot) | Follow::Countdown { shot, .. } => Some(shot),
            Follow::Off | Follow::Requested(_) | Follow::Unresolved => None,
        }
    }

    /// The new link's facts are its own.
    pub(crate) fn new_link(&mut self) {
        self.facts = MachineFacts::default();
        self.state = Follow::Off;
    }

    /// The setting and the build's one fact outlive a DE1 reset.
    pub(crate) fn across_reset(&self) -> Self {
        Self {
            on: self.on,
            may_try: self.may_try,
            ..Self::default()
        }
    }

    pub(crate) fn note_fact(&mut self, register: MmrRegister, value: u32) {
        match register {
            MmrRegister::GhcInfo => self.facts.ghc_info = Some(value),
            MmrRegister::FirmwareVersion => self.facts.firmware = Some(value),
            MmrRegister::MachineModel => self.facts.model = Some(value),
            _ => {}
        }
    }
}

impl CremaCore {
    /// "Hot water after the shot": off by default. Off, no shot leads to
    /// water and no packet differs from before.
    pub fn set_water_follow(&mut self, on: bool) {
        self.water_follow.on = on;
        if !on {
            self.cancel_water_follow();
            self.release_water_limit();
        }
    }

    /// This build may try the water on a class of machine that hasn't passed
    /// its test on hardware. One fixed fact of the build, off unless said.
    pub fn set_may_try_untested_water(&mut self, may: bool) {
        self.water_follow.may_try = may;
    }

    /// The machine may have it, by what it said on this link.
    pub(crate) fn machine_may_have_follow_water(&self) -> bool {
        follow_class(&self.water_follow.facts)
            .is_some_and(|class| follow_offered(class, self.water_follow.may_try))
    }

    /// Everything but the shot itself.
    fn follow_allowed(&self) -> bool {
        self.water_follow.on
            && self.machine_may_have_follow_water()
            && self.power_auth.transport_admission
            && self.user_session.auto_tare
            && self.user_session.recipe_attribution
            && self.scale_operational()
            && !self.read_only
            && !self.firmware_locks_writes()
    }

    /// Something the user did, or anything else that ends it for good. One
    /// already let out can't be taken back.
    pub(crate) fn cancel_water_follow(&mut self) {
        if self.water_follow.shot_mut().is_some() {
            self.water_follow.state = Follow::Off;
            if self.prepared_water_until().is_some() {
                self.invalidate_prepared_state();
            }
        }
    }

    /// Let out, and the DE1 may yet start it within its time: another start
    /// is ignored.
    pub(crate) fn follow_requested(&self) -> bool {
        matches!(self.water_follow.state, Follow::Requested(_))
    }

    /// Let out, and the DE1 hasn't shown what it did with it.
    pub(crate) fn follow_on_its_way(&self) -> bool {
        matches!(
            self.water_follow.state,
            Follow::Requested(_) | Follow::Unresolved
        )
    }

    /// The user starts something of their own: whether it may go. It ends
    /// the wait for a request that started nothing.
    pub(crate) fn follow_gives_way(&mut self) -> bool {
        self.cancel_water_follow();
        if self.follow_requested() {
            return false;
        }
        self.water_follow.state = Follow::Off;
        true
    }

    /// A shot began and claimed its step, or didn't: arm for it or not.
    pub(crate) fn follow_shot_started(&mut self) {
        // Read whether the setting is on or not: it is this start's.
        let origin = self.starter.take_asked();
        self.water_follow.state = Follow::Off;
        let elsewhere = origin == Some(StartOrigin::Elsewhere);
        if elsewhere
            || self.shot_began_unseen
            || !self.follow_allowed()
            || !self.follow_stop_is_set()
        {
            return;
        }
        let Some(claim) = self.recipe_shot_claim.clone() else {
            return;
        };
        let water_step = self.user_session.recipe_run.as_ref().and_then(|run| {
            let steps = &run.doc().steps;
            let shot = steps.iter().position(|s| s.id == claim.run_ref().step_id)?;
            let next = steps.get(shot + 1)?;
            matches!(next.kind, StepKind::Water(_)).then(|| next.id.clone())
        });
        if let Some(water_step) = water_step {
            self.water_follow.state = Follow::Armed(FollowShot {
                claim,
                water_step,
                cup: CupWatch::default(),
                stopped_at: None,
                settled_g: None,
                counted: None,
            });
        }
    }

    /// A stop of this session was decided. Only Crema's weight or volume
    /// stop leads on; the cup is watched from here.
    pub(crate) fn follow_stop_decided(&mut self, reason: StopReason, now: Duration) {
        let offset_g = self.pre_shot_zero_offset_g + self.saw_zero_offset_g;
        let Follow::Armed(shot) = &mut self.water_follow.state else {
            return;
        };
        if matches!(reason, StopReason::Weight | StopReason::Volume) {
            shot.stopped_at.get_or_insert(now);
            shot.cup.start(offset_g);
        } else {
            self.cancel_water_follow();
        }
    }

    /// The cup scale read `g`, before any filter.
    pub(crate) fn follow_cup_reading(&mut self, g: f32, at: Duration) {
        if let Some(shot) = self.water_follow.shot_mut() {
            shot.cup.reading(g, at);
        }
    }

    /// A tare went out. The shot's own come before its stop.
    pub(crate) fn follow_tared(&mut self) {
        if self
            .water_follow
            .shot_mut()
            .is_some_and(|shot| shot.cup.started())
        {
            self.cancel_water_follow();
        }
    }

    /// The shot's drip settled at `final_g`, if a scale measured it.
    pub(crate) fn follow_shot_settled(&mut self, final_g: Option<f32>) {
        if let Some(shot) = self.water_follow.shot_mut() {
            shot.settled_g = final_g;
        }
    }

    /// The shot of `claim` is recorded as `id`. `counted`: its run took it.
    /// Its water's lower limit goes out from here on.
    pub(crate) fn follow_shot_recorded(&mut self, claim: &FlowClaim, id: &str, counted: bool) {
        let limit = match self.water_follow.shot_mut() {
            Some(shot) if counted && shot.claim == *claim => {
                shot.counted = Some(id.to_owned());
                WaterLimitClaim {
                    run_id: claim.run_ref().run_id.clone(),
                    step_id: shot.water_step.clone(),
                }
            }
            _ => return self.cancel_water_follow(),
        };
        self.claim_water_limit(limit);
        self.follow_run_changed();
    }

    /// The run changed: a shot it counted still leads to its Water step, or
    /// it is over. Coming back to that step doesn't bring it back.
    pub(crate) fn follow_run_changed(&mut self) {
        if self.water_follow.shot_mut().is_some() && !self.follow_run_leads_on() {
            self.cancel_water_follow();
        }
    }

    fn follow_run_leads_on(&self) -> bool {
        let (Follow::Armed(shot) | Follow::Countdown { shot, .. }) = &self.water_follow.state
        else {
            return false;
        };
        let run_id = &shot.claim.run_ref().run_id;
        let Some(run) = self
            .user_session
            .recipe_run
            .as_ref()
            .filter(|run| run.run_id() == run_id)
        else {
            return false;
        };
        shot.counted.is_none()
            || run.start_flow(&RunAction {
                run_id: run_id.clone(),
                step_id: Some(shot.water_step.clone()),
                action: RunActionKind::StartMachine,
            }) == Ok(MachineSession::Water)
    }

    /// A state report, after everything else has read it.
    pub(crate) fn follow_on_state(
        &mut self,
        state: MachineState,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        match &self.water_follow.state {
            Follow::Off => {}
            Follow::Armed(_) if state == MachineState::Espresso => {}
            Follow::Armed(shot) => {
                // A report no later than the stop can't be its answer: the
                // shot had ended by itself.
                let ours = state == MachineState::Idle
                    && shot.stopped_at.is_some_and(|stopped| now > stopped);
                match std::mem::take(&mut self.water_follow.state) {
                    Follow::Armed(shot) if ours => {
                        self.water_follow.state = Follow::Countdown {
                            shot,
                            since: now,
                            prepared: false,
                        };
                    }
                    _ => {}
                }
                self.emit_wake(out);
            }
            _ if state == MachineState::Idle => {}
            Follow::Countdown { .. } => self.cancel_water_follow(),
            Follow::Requested(_) | Follow::Unresolved => self.water_follow.state = Follow::Off,
        }
    }

    /// Run on every tick and notification: the exits nothing announces, the
    /// request once it may go, and the end of the wait for it.
    pub(crate) fn drive_water_follow(&mut self, out: &mut CoreOutput) {
        let queued = self.prepared_water_until().is_some();
        match &mut self.water_follow.state {
            Follow::Off | Follow::Unresolved => {}
            Follow::Requested(until) => {
                if self.clock >= *until {
                    self.water_follow.state = Follow::Unresolved;
                }
            }
            Follow::Armed(shot) => {
                let watched = shot.cup.started();
                if !self.follow_allowed() || (watched && !self.follow_cup_is_still()) {
                    self.cancel_water_follow();
                }
            }
            Follow::Countdown {
                since, prepared, ..
            } => {
                let (opens, until) = (*since + FOLLOW_DELAY, *since + FOLLOW_DELAY + FOLLOW_WINDOW);
                let dropped = *prepared && !queued;
                if dropped
                    || self.clock > until
                    || !self.follow_allowed()
                    || !self.follow_cup_is_still()
                    || !self.follow_run_leads_on()
                {
                    self.cancel_water_follow();
                } else if !self.follow_is_prepared()
                    && self.clock >= opens
                    && self.prepare_follow_water(until, out)
                    && let Follow::Countdown { prepared, .. } = &mut self.water_follow.state
                {
                    *prepared = true;
                }
            }
        }
    }

    const fn follow_is_prepared(&self) -> bool {
        matches!(
            self.water_follow.state,
            Follow::Countdown { prepared: true, .. }
        )
    }

    fn follow_cup_is_still(&self) -> bool {
        matches!(
            &self.water_follow.state,
            Follow::Armed(shot) | Follow::Countdown { shot, .. } if shot.cup.still(self.clock)
        )
    }

    /// The shot allows the water now: read at both ends, with the slot's own
    /// rules ([`crate::one_use`]).
    pub(crate) fn follow_shot_allows(&self) -> bool {
        #[cfg(test)]
        if self.follow_water_override {
            return true;
        }
        let Follow::Countdown { shot, since, .. } = &self.water_follow.state else {
            return false;
        };
        let near = shot.settled_g.is_some_and(|g| shot.cup.near(g));
        let saved = shot
            .counted
            .as_ref()
            .is_some_and(|id| !self.recipe_shot_waits(id));
        self.clock >= *since + FOLLOW_DELAY
            && self.follow_allowed()
            && self.link.state_seen
            && self.follow_run_leads_on()
            && self.follow_cup_is_still()
            && near
            && saved
            && self.recipe_saves_refusal().is_none()
            && !self.recipe_close_waits()
            && self
                .hot_water_target()
                .is_some_and(|t| t.stop_weight_g.is_some())
            && self.water_limit_held()
    }

    /// The shell asked at the head of its queue, and heard yes or no: either
    /// is final.
    pub(crate) fn follow_answered(&mut self, yes: bool) {
        if matches!(self.water_follow.state, Follow::Countdown { .. }) {
            self.water_follow.state = if yes {
                Follow::Requested(self.clock + FOLLOW_ENTRY)
            } else {
                Follow::Off
            };
        }
    }

    /// The next time this needs a tick.
    pub(crate) fn follow_deadline(&self) -> Option<Duration> {
        match &self.water_follow.state {
            Follow::Off | Follow::Armed(_) | Follow::Unresolved => None,
            Follow::Countdown { since, .. } => {
                let opens = *since + FOLLOW_DELAY;
                Some(if self.clock < opens {
                    opens
                } else {
                    opens + FOLLOW_WINDOW + Duration::from_millis(1)
                })
            }
            Follow::Requested(until) => Some(*until),
        }
    }
}
