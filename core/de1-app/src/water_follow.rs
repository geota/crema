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
//!   dropped one. A start the user asks for ends that wait after 5 s, and
//!   any state but Idle ends it at once.
//! - **Water that starts late** stops at the amounts it was let out for, or
//!   at once, counting for no step, if the user ended it meanwhile (a Stop, a
//!   scale button, End) or its step is over. That holds for [`FOLLOW_LATE`],
//!   or until the DE1 leaves Idle, the link is lost or a start of the user's
//!   own goes out; a refused one changes nothing. Until then both scale
//!   buttons mean Stop. Later water is an ordinary group-head start.
//! - **Crema stopped the shot** if the DE1 first reported the end after
//!   Crema decided to stop it, and acknowledged that Stop, both within
//!   [`STOP_ANSWER_MAX`]. The order of those two answers proves nothing: a real
//!   DE1 gives them 14 to 32 ms apart. So a Stop pressed at the machine in that
//!   same moment counts as Crema's (X95); a cup taken then still ends it.
//! - **A cup is there** only if the shot put coffee on the scale, over a zero
//!   that stood all through it.
//!
//! A shell turns it on only for a session with a screen, never for a
//! headless window. The setting alone never does it: the machine's class
//! must have passed, or the build be one that may try it.
//!
//! **What the screens show** is [`CremaCore::water_follow_view`], in the
//! run's view, so a remote sees it too. [`Event::WaterFollowChanged`] says
//! when to read it again.

use std::time::Duration;

use de1_domain::hot_water::HotWaterTarget;
use de1_domain::scale_trust::WeightAuthority;
use de1_domain::session::is_wind_down;
use de1_domain::water_follow::{
    CUP_PROOF_G, CupWatch, FOLLOW_DELAY, FOLLOW_ENTRY, FOLLOW_LATE, FOLLOW_WINDOW, FollowClass,
    FollowWait, MachineFacts, STOP_ANSWER_MAX, TRIAL_DELAYS_S, WaterFollowSetting, follow_class,
    follow_offered, follow_setting,
};
use de1_domain::{
    FlowClaim, MachineSession, RecipeDoc, RecipeRunView, RunAction, RunActionKind, RunPhase,
    StepKind, ViewUnits, WaterFollowKind, WaterFollowView, water_countdown_line,
};
use de1_protocol::{MachineState, MmrRegister, StateInfo};

use crate::shot_start::StartOrigin;
use crate::water_limit::WaterLimitClaim;
use crate::{CoreOutput, CremaCore, Event, StopReason};

/// The setting, what the DE1 said of itself, and the state machine.
#[derive(Debug, Default)]
pub(crate) struct WaterFollow {
    on: bool,
    may_try: bool,
    /// The trial's own delay. Nothing but a build that may try reads it.
    trial_delay: Option<Duration>,
    facts: MachineFacts,
    state: Follow,
    stop: Option<StopProof>,
    /// Why the last shot's water waits, for the card.
    waiting: Option<Waiting>,
    /// What the shells were last told ([`Event::WaterFollowChanged`]).
    told: Option<Shown>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    run_id: String,
    step_id: String,
    why: FollowWait,
    class: FollowClass,
}

/// What decides the words on the screens.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    before_start: Option<(FollowClass, bool)>,
    kind: Option<WaterFollowKind>,
    waiting: Option<Waiting>,
    setting: WaterFollowSetting,
}

/// Whether Crema's own stop is what ended the shot. All on the clock of the
/// DE1's reports, so the order in which the core hears of them doesn't matter.
#[derive(Debug, Clone, Copy)]
struct StopProof {
    decided: Duration,
    /// When the DE1 acknowledged the first write of it.
    written: Option<Duration>,
    /// When its first report of the shot's end came.
    ended: Option<Duration>,
}

impl StopProof {
    /// `None` until the DE1 has reported the end and acknowledged the Stop.
    fn ended_the_shot(self) -> Option<bool> {
        let until = self.decided + STOP_ANSWER_MAX;
        let ended = self.ended?;
        if ended <= self.decided || ended > until {
            return Some(false);
        }
        Some(self.written? <= until)
    }

    /// Both are known: by how much the stop was ahead of the end.
    fn told(self) -> Option<Event> {
        let (written, ended) = (self.written?, self.ended?);
        let millis = |d: Duration| i32::try_from(d.as_millis()).unwrap_or(i32::MAX);
        Some(Event::ShotStopTimed {
            ahead_ms: if written < ended {
                millis(ended - written)
            } else {
                -millis(written - ended)
            },
        })
    }
}

#[derive(Debug, Default)]
enum Follow {
    #[default]
    Off,
    Armed(FollowShot),
    Countdown {
        shot: FollowShot,
        /// The delay after the DE1's first Idle report ends here.
        opens: Duration,
        /// The one request was made.
        prepared: bool,
    },
    /// Let out: the DE1 has a few seconds to start water.
    Requested(Asked),
    /// It didn't, and may yet.
    Unresolved(Asked),
}

/// What was let out, kept until the DE1 shows what it did with it.
#[derive(Debug, Clone)]
struct Asked {
    /// The DE1 has until this time to start water.
    until: Duration,
    /// Its run and step, and what the card says if it doesn't start.
    shot: Waiting,
    settled_g: Option<f32>,
    /// The amounts it was let out for: a late start stops at these.
    target: Option<HotWaterTarget>,
    /// Something ended it after it was let out: a late start is stopped.
    withdrawn: bool,
    /// What the scale reads over the shot's own weight.
    cup: CupWatch,
    /// The scale showed the cup gone within its time to start: water that
    /// starts within it is stopped. Later, a new cup may stand there.
    cup_moved: bool,
    /// From here on, water that starts is no longer taken for it.
    late: Duration,
    /// Other writes wait for it, until the user asks for a start.
    holds: bool,
}

/// The one physical shot, and what is known of it so far.
#[derive(Debug)]
struct FollowShot {
    claim: FlowClaim,
    water_step: String,
    class: FollowClass,
    cup: CupWatch,
    /// When Crema's weight or volume stop was decided.
    stopped_at: Option<Duration>,
    settled_g: Option<f32>,
    /// The shot's id, once its run counted it.
    counted: Option<String>,
}

impl FollowShot {
    fn waiting(&self, why: FollowWait) -> Waiting {
        Waiting {
            run_id: self.claim.run_ref().run_id.clone(),
            step_id: self.water_step.clone(),
            why,
            class: self.class,
        }
    }
}

impl WaterFollow {
    const fn shot_mut(&mut self) -> Option<&mut FollowShot> {
        match &mut self.state {
            Follow::Armed(shot) | Follow::Countdown { shot, .. } => Some(shot),
            Follow::Off | Follow::Requested(..) | Follow::Unresolved(_) => None,
        }
    }

    const fn asked(&self) -> Option<&Asked> {
        match &self.state {
            Follow::Requested(asked) | Follow::Unresolved(asked) => Some(asked),
            Follow::Off | Follow::Armed(_) | Follow::Countdown { .. } => None,
        }
    }

    /// From the DE1's first Idle report to the request.
    fn delay(&self) -> Duration {
        self.trial_delay
            .filter(|_| self.may_try)
            .unwrap_or(FOLLOW_DELAY)
    }

    /// The link is gone, and with it the water. The new link's facts are its
    /// own.
    pub(crate) fn new_link(&mut self) {
        self.facts = MachineFacts::default();
        self.end(Some(FollowWait::LinkLost));
        self.state = Follow::Off;
        self.stop = None;
    }

    /// The setting and the build's one fact outlive a DE1 reset, and so do
    /// the words on the card.
    pub(crate) fn across_reset(&mut self) -> Self {
        self.new_link();
        Self {
            on: self.on,
            may_try: self.may_try,
            trial_delay: self.trial_delay,
            waiting: self.waiting.take(),
            told: self.told.take(),
            ..Self::default()
        }
    }

    /// A shot still leading to water no longer does. `why`: what the card
    /// says on its Water step; `None` when the user went on to something
    /// else, which also ends an earlier shot's words.
    fn end(&mut self, why: Option<FollowWait>) {
        match (std::mem::take(&mut self.state), why) {
            (Follow::Armed(shot) | Follow::Countdown { shot, .. }, Some(why)) => {
                self.waiting = Some(shot.waiting(why));
            }
            (Follow::Requested(asked), Some(why)) => {
                self.waiting = Some(Waiting { why, ..asked.shot });
            }
            (was, Some(_)) => self.state = was,
            (_, None) => self.waiting = None,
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
            self.withdraw_water_follow(None);
            self.release_water_limit();
        }
    }

    /// The trial's delay in seconds, one of [`TRIAL_DELAYS_S`]; anything else
    /// is the usual one. It does nothing in a build that may not try.
    pub fn set_water_trial_delay(&mut self, seconds: Option<u32>) {
        self.water_follow.trial_delay = seconds
            .filter(|s| TRIAL_DELAYS_S.contains(s))
            .map(|s| Duration::from_secs(s.into()));
    }

    /// The row of "Hot water after the shot" in Settings.
    #[must_use]
    pub fn water_follow_setting(&self) -> WaterFollowSetting {
        follow_setting(&self.water_follow.facts, self.water_follow.may_try)
    }

    /// [`Self::water_follow_setting`] as JSON.
    ///
    /// # Errors
    /// The JSON error string.
    pub fn water_follow_setting_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.water_follow_setting()).map_err(|e| e.to_string())
    }

    /// This build may try the water on a class of machine that hasn't passed
    /// its test on hardware. One fixed fact of the build, off unless said.
    pub fn set_may_try_untested_water(&mut self, may: bool) {
        self.water_follow.may_try = may;
    }

    /// The machine's class, if it may have it, by what it said on this link.
    fn follow_machine(&self) -> Option<FollowClass> {
        follow_class(&self.water_follow.facts)
            .filter(|class| follow_offered(*class, self.water_follow.may_try))
    }

    pub(crate) fn machine_may_have_follow_water(&self) -> bool {
        self.follow_machine().is_some()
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
    /// already let out can't be taken back. `why` is for the card.
    pub(crate) fn cancel_water_follow(&mut self, why: Option<FollowWait>) {
        if self.water_follow.shot_mut().is_some() {
            self.water_follow.end(why);
            if self.prepared_water_until().is_some() {
                self.invalidate_prepared_state();
            }
        } else if why.is_none() {
            self.water_follow.waiting = None;
        }
    }

    /// The user's Stop. A request already let out may still start: the card
    /// says "stopped" once it is clear that it didn't.
    pub(crate) fn stop_water_follow(&mut self) {
        let why = match &self.water_follow.state {
            Follow::Armed(_) => FollowWait::StoppedShot,
            _ => FollowWait::Stopped,
        };
        self.withdraw_water_follow(Some(why));
    }

    /// The user ended it, let out or not: a Stop, a press on the scale, End.
    /// One already let out can't be called back, so the DE1 is stopped if it
    /// still starts it.
    pub(crate) fn withdraw_water_follow(&mut self, why: Option<FollowWait>) {
        self.cancel_water_follow(why);
        // A Stop of theirs may be written next: it is not Crema's own.
        self.water_follow.stop = None;
        if let Follow::Requested(asked) | Follow::Unresolved(asked) = &mut self.water_follow.state {
            asked.withdrawn = true;
            asked.shot.why = why.unwrap_or(asked.shot.why);
        }
    }

    /// What was let out, while water that starts is taken for it.
    fn follow_asked(&self) -> Option<&Asked> {
        self.water_follow
            .asked()
            .filter(|asked| self.clock < asked.late)
    }

    /// Water that starts now is taken for the request.
    pub(crate) fn follow_may_start(&self) -> bool {
        self.follow_asked().is_some()
    }

    /// Let out and withdrawn, or its step is over: the DE1 may not pour it.
    pub(crate) fn follow_is_withdrawn(&self) -> bool {
        self.follow_asked().is_some_and(|asked| {
            asked.withdrawn
                || (asked.cup_moved && self.follow_requested())
                || !self.water_pending_for(&asked.shot.run_id, &asked.shot.step_id)
        })
    }

    /// The amounts of the water that was let out, for the pour that starts.
    pub(crate) fn follow_asked_target(&self) -> Option<HotWaterTarget> {
        self.follow_asked()?.target
    }

    /// Let out, and the DE1 may yet start it within its time: another start
    /// is ignored.
    pub(crate) fn follow_requested(&self) -> bool {
        matches!(self.water_follow.state, Follow::Requested(..))
    }

    /// Let out, and the DE1 hasn't shown what it did with it: other writes
    /// wait.
    pub(crate) fn follow_on_its_way(&self) -> bool {
        self.water_follow.asked().is_some_and(|asked| asked.holds)
    }

    /// The user asks for a start of their own: whether it may go. It ends
    /// the wait for a request that started nothing, even if it is refused.
    pub(crate) fn follow_gives_way(&mut self) -> bool {
        self.cancel_water_follow(None);
        if self.follow_requested() {
            return false;
        }
        if let Follow::Unresolved(asked) = &mut self.water_follow.state {
            asked.holds = false;
        }
        true
    }

    /// A start of the user's own goes to the DE1: water from here on is no
    /// longer taken for the one let out before.
    pub(crate) fn follow_start_written(&mut self) {
        if matches!(self.water_follow.state, Follow::Unresolved(_)) {
            self.water_follow.state = Follow::Off;
        }
    }

    /// A shot began and claimed its step, or didn't: arm for it or not.
    pub(crate) fn follow_shot_started(&mut self) {
        // Read whether the setting is on or not: it is this start's.
        let origin = self.starter.take_asked();
        self.water_follow.state = Follow::Off;
        self.water_follow.waiting = None;
        self.water_follow.stop = None;
        let elsewhere = origin == Some(StartOrigin::Elsewhere);
        if elsewhere
            || self.shot_began_unseen
            || !self.follow_allowed()
            || !self.follow_stop_is_set()
        {
            return;
        }
        let (Some(claim), Some(class)) = (self.recipe_shot_claim.clone(), self.follow_machine())
        else {
            return;
        };
        let water_step = self
            .user_session
            .recipe_run
            .as_ref()
            .and_then(|run| water_behind(run.doc(), &claim.run_ref().step_id));
        if let Some(water_step) = water_step {
            self.water_follow.state = Follow::Armed(FollowShot {
                claim,
                water_step,
                class,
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
        if self.last_state.map(|info| info.state) == Some(MachineState::Espresso) {
            self.water_follow.stop = Some(StopProof {
                decided: now,
                written: None,
                ended: None,
            });
        }
        let offset_g = self.pre_shot_zero_offset_g + self.saw_zero_offset_g;
        // What the scale reads is the coffee's: its zero stood all along.
        let zeroed = self.espresso_authority() == WeightAuthority::Trusted;
        let Follow::Armed(shot) = &mut self.water_follow.state else {
            return;
        };
        let why = if !matches!(reason, StopReason::Weight | StopReason::Volume) {
            FollowWait::ShotEnded
        } else if !zeroed {
            FollowWait::Missed
        } else {
            shot.stopped_at.get_or_insert(now);
            shot.cup.start(offset_g);
            return;
        };
        self.cancel_water_follow(Some(why));
    }

    /// The DE1 acknowledged a write of [`Command::Stop`](crate::Command::Stop)
    /// at `at`, on this link and on the clock of its notifications' stamps
    /// (#864). Never for one that was cancelled, failed or timed out. The
    /// first since Crema decided to stop the shot counts.
    pub fn stop_written(&mut self, at: Duration) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(stop) = self.water_follow.stop.as_mut() else {
            return out;
        };
        if stop.written.is_some() || at <= stop.decided {
            return out;
        }
        stop.written = Some(at);
        out.events.extend(stop.told());
        self.drive_water_follow(&mut out);
        self.emit_wake(&mut out);
        self.gate_read_only(out)
    }

    /// The DE1's first report that the shot winds down, or is over.
    pub(crate) fn follow_shot_ending(
        &mut self,
        info: StateInfo,
        at: Duration,
        out: &mut CoreOutput,
    ) {
        if info.state == MachineState::Espresso && !is_wind_down(info.substate) {
            return;
        }
        match self.water_follow.stop.as_mut() {
            Some(stop) if stop.ended.is_none() => {
                stop.ended = Some(at);
                out.events.extend(stop.told());
            }
            Some(_) => {}
            // By itself or at the machine, also if it then flows on.
            None => {
                if matches!(self.water_follow.state, Follow::Armed(_)) {
                    self.cancel_water_follow(Some(FollowWait::ShotEnded));
                }
            }
        }
    }

    fn follow_stop_was_ours(&self) -> Option<bool> {
        self.water_follow.stop?.ended_the_shot()
    }

    /// The cup scale read `g`, before any filter.
    pub(crate) fn follow_cup_reading(&mut self, g: f32, at: Duration) {
        if let Some(shot) = self.water_follow.shot_mut() {
            shot.cup.reading(g, at);
        } else if let Follow::Requested(asked) = &mut self.water_follow.state {
            asked.cup.reading(g, at);
            if !asked
                .settled_g
                .is_some_and(|settled| asked.cup.near(settled))
            {
                asked.cup_moved = true;
                if !asked.withdrawn {
                    asked.shot.why = FollowWait::CupMoved;
                }
            }
        }
    }

    /// What the user reads when Crema stops water that was let out and then
    /// ended: by them, or by the cup coming off.
    pub(crate) fn follow_stopped_message(&self) -> &'static str {
        if self
            .follow_asked()
            .is_some_and(|asked| asked.cup_moved && !asked.withdrawn)
        {
            "The cup moved as the hot water started, so Crema stopped it. Put it back and start \
             it again if you want it."
        } else {
            "The DE1 started the hot water you had cancelled, so Crema stopped it. Start it again \
             if you want it."
        }
    }

    /// A tare went out. The shot's own come before its stop.
    pub(crate) fn follow_tared(&mut self) {
        if self
            .water_follow
            .shot_mut()
            .is_some_and(|shot| shot.cup.started())
        {
            self.cancel_water_follow(Some(FollowWait::Tared));
        }
    }

    /// The shot's drip settled at `final_g`, if a scale measured it. Without
    /// coffee on the scale nothing shows that there is a cup.
    pub(crate) fn follow_shot_settled(&mut self, final_g: Option<f32>) {
        if !final_g.is_some_and(|g| g >= CUP_PROOF_G) {
            let why = if self.scale_operational() {
                FollowWait::NoCoffee
            } else {
                FollowWait::ScaleLost
            };
            self.cancel_water_follow(Some(why));
        } else if let Some(shot) = self.water_follow.shot_mut() {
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
            // The words of one that ended before stay.
            None => return,
            _ => return self.cancel_water_follow(None),
        };
        self.claim_water_limit(limit);
        self.follow_run_changed();
    }

    /// The run changed: a shot it counted still leads to its Water step, or
    /// it is over. Coming back to that step doesn't bring it back.
    pub(crate) fn follow_run_changed(&mut self) {
        if self.water_follow.shot_mut().is_some() && !self.follow_run_leads_on() {
            self.cancel_water_follow(None);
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
                let opens = now + self.water_follow.delay();
                if !ours {
                    self.cancel_water_follow(Some(FollowWait::ShotEnded));
                } else if let Follow::Armed(shot) = std::mem::take(&mut self.water_follow.state) {
                    self.water_follow.state = Follow::Countdown {
                        shot,
                        opens,
                        prepared: false,
                    };
                }
                self.emit_wake(out);
            }
            _ if state == MachineState::Idle => {}
            Follow::Countdown { .. } => self.cancel_water_follow(Some(FollowWait::Missed)),
            Follow::Requested(_) | Follow::Unresolved(_) => {
                self.water_follow.state = Follow::Off;
            }
        }
        // The water runs, by whatever start: nothing waits.
        if state == MachineState::HotWater {
            self.water_follow.waiting = None;
        }
    }

    /// Run on every tick and notification: the exits nothing announces, the
    /// request once it may go, and the end of the wait for it. Then the
    /// screens are told, if what they show changed.
    pub(crate) fn drive_water_follow(&mut self, out: &mut CoreOutput) {
        let queued = self.prepared_water_until().is_some();
        match &mut self.water_follow.state {
            Follow::Off | Follow::Unresolved(_) => {}
            Follow::Requested(asked) => {
                if self.clock >= asked.until {
                    self.water_follow.waiting = Some(asked.shot.clone());
                    self.water_follow.state = Follow::Unresolved(asked.clone());
                }
            }
            Follow::Armed(shot) => {
                let watched = shot.cup.started();
                if !self.follow_allowed() || (watched && !self.follow_cup_is_still()) {
                    self.cancel_water_follow(self.follow_why_not());
                }
            }
            Follow::Countdown {
                opens, prepared, ..
            } => {
                let (opens, until) = (*opens, *opens + FOLLOW_WINDOW);
                let dropped = *prepared && !queued;
                if dropped
                    || self.clock > until
                    || self.follow_stop_was_ours() == Some(false)
                    || !self.follow_allowed()
                    || !self.follow_cup_is_still()
                    || !self.follow_run_leads_on()
                {
                    self.cancel_water_follow(self.follow_why_not());
                } else if !self.follow_is_prepared()
                    && self.clock >= opens
                    && self.prepare_follow_water(until, out)
                    && let Follow::Countdown { prepared, .. } = &mut self.water_follow.state
                {
                    *prepared = true;
                }
            }
        }
        self.tell_water_follow(out);
    }

    /// The first thing that stands in the way, for the card.
    fn follow_why_not(&self) -> Option<FollowWait> {
        let (Follow::Armed(shot) | Follow::Countdown { shot, .. }) = &self.water_follow.state
        else {
            return None;
        };
        if !self.power_auth.transport_admission {
            Some(FollowWait::LinkLost)
        } else if self.follow_stop_was_ours() == Some(false) {
            Some(FollowWait::ShotEnded)
        } else if !self.scale_operational() || (shot.cup.started() && shot.cup.silent(self.clock)) {
            Some(FollowWait::ScaleLost)
        } else if shot.cup.started()
            && (!shot.cup.still(self.clock) || shot.settled_g.is_some_and(|g| !shot.cup.near(g)))
        {
            Some(FollowWait::CupMoved)
        } else {
            Some(FollowWait::Missed)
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
        let Follow::Countdown { shot, opens, .. } = &self.water_follow.state else {
            return false;
        };
        let near = shot.settled_g.is_some_and(|g| shot.cup.near(g));
        let saved = shot
            .counted
            .as_ref()
            .is_some_and(|id| !self.recipe_shot_waits(id));
        self.clock >= *opens
            && self.follow_stop_was_ours() == Some(true)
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
        if !yes {
            self.cancel_water_follow(self.follow_why_not());
        } else if let Follow::Countdown { shot, .. } = &self.water_follow.state {
            self.water_follow.state = Follow::Requested(Asked {
                until: self.clock + FOLLOW_ENTRY,
                shot: shot.waiting(FollowWait::NotStarted),
                settled_g: shot.settled_g,
                target: self.hot_water_target(),
                withdrawn: false,
                cup: shot.cup,
                cup_moved: false,
                late: self.clock + FOLLOW_LATE,
                holds: true,
            });
        }
    }

    /// The next time this needs a tick.
    pub(crate) fn follow_deadline(&self) -> Option<Duration> {
        match &self.water_follow.state {
            Follow::Off | Follow::Armed(_) | Follow::Unresolved(_) => None,
            Follow::Countdown { opens, .. } => Some(if self.clock < *opens {
                *opens
            } else {
                *opens + FOLLOW_WINDOW + Duration::from_millis(1)
            }),
            Follow::Requested(asked) => Some(asked.until),
        }
    }

    /// What a tap on Start here would lead to: the class, and whether a cup
    /// scale is there. `None`: today's shot, and no words. Start arms the
    /// recipe, so none needs to have run here yet.
    fn follow_before_start(&self) -> Option<(FollowClass, bool)> {
        let class = self.follow_machine()?;
        (self.water_follow.on && self.user_session.auto_tare && !self.read_only)
            .then(|| (class, self.scale_operational()))
    }

    /// The hot water after the shot on `view`, the view of `doc` armed or
    /// running ([`WaterFollowKind`]).
    pub(crate) fn water_follow_view(
        &self,
        view: &RecipeRunView,
        doc: &RecipeDoc,
        units: &ViewUnits,
    ) -> Option<WaterFollowView> {
        if view.phase == RunPhase::Armed {
            let (class, scale) = self.follow_before_start()?;
            let step_id = water_behind(doc, view.current.as_deref()?)?;
            let head = match class {
                FollowClass::GroupHead => "Press Espresso on the group head. ",
                FollowClass::AppStart => "",
            };
            let (kind, body) = if scale {
                let words = "Hot water follows by itself. Leave the cup on the scale, \
                             under both spouts.";
                (WaterFollowKind::Ready, format!("{head}{words}"))
            } else {
                let words = "No cup scale, so the hot water will wait for your tap.";
                (WaterFollowKind::WillWait, words.to_owned())
            };
            return Some(WaterFollowView {
                kind,
                step_id,
                title: None,
                body: Some(body),
                ends_at_ms: None,
            });
        }
        let run_id = view.run_id.as_deref()?;
        let plain = |kind, step_id: &str| WaterFollowView {
            kind,
            step_id: step_id.to_owned(),
            title: None,
            body: None,
            ends_at_ms: None,
        };
        let countdown = |step_id: &str, opens, shot_g| WaterFollowView {
            body: view
                .steps
                .iter()
                .find(|s| s.id == step_id)
                .map(|s| water_countdown_line(s, shot_g, units)),
            ends_at_ms: Some(self.wall_ms_at(opens)).filter(|at| *at > 0),
            ..plain(WaterFollowKind::Countdown, step_id)
        };
        match &self.water_follow.state {
            Follow::Armed(shot) if shot.claim.run_ref().run_id == run_id => {
                return Some(plain(WaterFollowKind::Follows, &shot.water_step));
            }
            Follow::Countdown { shot, opens, .. } if shot.claim.run_ref().run_id == run_id => {
                return Some(countdown(&shot.water_step, *opens, shot.settled_g));
            }
            Follow::Requested(asked) if asked.shot.run_id == run_id => {
                return Some(countdown(
                    &asked.shot.step_id,
                    asked.until.saturating_sub(FOLLOW_ENTRY),
                    asked.settled_g,
                ));
            }
            _ => {}
        }
        let waiting = self.water_follow.waiting.as_ref()?;
        let here = waiting.run_id == run_id
            && view.phase == RunPhase::Running
            && view.current.as_deref() == Some(waiting.step_id.as_str())
            && !view.flow_running;
        let (title, body) = waiting.why.words(waiting.class);
        here.then(|| WaterFollowView {
            title: Some(title.to_owned()),
            body: Some(body.to_owned()),
            ..plain(WaterFollowKind::Waiting, &waiting.step_id)
        })
    }

    /// Say so once when any words of it changed.
    pub(crate) fn tell_water_follow(&mut self, out: &mut CoreOutput) {
        let shown = Shown {
            before_start: self.follow_before_start(),
            kind: match &self.water_follow.state {
                Follow::Off | Follow::Unresolved(_) => None,
                Follow::Armed(_) => Some(WaterFollowKind::Follows),
                Follow::Countdown { .. } | Follow::Requested(_) => Some(WaterFollowKind::Countdown),
            },
            waiting: self.water_follow.waiting.clone(),
            setting: self.water_follow_setting(),
        };
        // Nothing said yet is nothing shown.
        let same = match &self.water_follow.told {
            Some(told) => *told == shown,
            None => {
                shown.before_start.is_none()
                    && shown.kind.is_none()
                    && shown.waiting.is_none()
                    && shown.setting
                        == follow_setting(&MachineFacts::default(), self.water_follow.may_try)
            }
        };
        if !same {
            self.water_follow.told = Some(shown);
            out.events.push(Event::WaterFollowChanged);
        }
    }
}

/// The Water step right behind the Shot step `shot_id` of `doc`.
fn water_behind(doc: &RecipeDoc, shot_id: &str) -> Option<String> {
    let shot = doc.steps.iter().position(|s| s.id == shot_id)?;
    let next = doc.steps.get(shot + 1)?;
    (matches!(doc.steps[shot].kind, StepKind::Shot(_)) && matches!(next.kind, StepKind::Water(_)))
        .then(|| next.id.clone())
}
