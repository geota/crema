//! The one wake / sleep intent (#1026 and #1027 reviews): what Crema last
//! asked of the machine's power, from any source, until the machine shows it.
//! It is the only thing that writes power.
//!
//! Every wake or sleep Crema asks for by itself or for the user goes through
//! [`PowerIntent`]: every Wake button ([`CremaCore::request_wake`]), the
//! power button's sleep, and a notification or widget
//! ([`PowerSource::User`]), a headless window's wake nobody watches
//! ([`PowerSource::Unattended`]), a schedule occurrence
//! ([`PowerSource::Schedule`]) and the idle-sleep timer
//! ([`PowerSource::Idle`]). One path runs them all:
//!
//! - **Supersede** ([`CremaCore::ask_power`]): at most one intent stands, and
//!   a newer ask replaces it whatever its source. It is recorded at the
//!   moment of the ask, with the link down too, so an older one can never go
//!   out after it (#1027 review 4). Each ask has its own id, so withdrawing
//!   one never touches another (#1027b review 9); the same direction again
//!   inherits what already went out for the one it replaces, so two asks
//!   inside one round trip write once.
//! - **Resolve** ([`CremaCore::settle_power`]): only what the machine reports
//!   settles it. Asleep answers a sleep and awake a wake, whoever sent it
//!   (#1026 review 2), and the machine leaving the other way by another
//!   hand (a flow started under a sleep, a sleep under a wake) drops it.
//!   A command the other way that is still on its way ([`PowerFlight`]) is
//!   waited out first: until the machine shows that command's effect, or
//!   [`POWER_EFFECT_WAIT`] passes, no report settles the newer intent, so
//!   an older command's report or a substate change never answers it; the
//!   report showing the effect may answer it but never overrules it
//!   (#1027b review 5). A Sleep reversed into a Wake waits for the Sleep to
//!   land, then wakes the machine.
//! - **Admit** ([`CremaCore::admit_power`]): one fence just before any wake
//!   or sleep command goes out, on every ask, tick and state report, and
//!   again at a guarded sleep's transport entry
//!   ([`CremaCore::accept_power_prepared`], #1027b review 2-4): the intent
//!   is still current and inside its deadline, the link is ready with the
//!   machine's state seen on it, no other state write is contended
//!   ([`CremaCore::state_write_contended`]), no command the other way is on
//!   its way, no headless write waits for its report, no firmware flash
//!   holds the DE1, and the machine is where the command makes sense
//!   (asleep for a wake; resting with nothing in progress for a sleep). One
//!   write per link: on the link it went out on, the machine's report is the
//!   answer; a wake lost with its link goes out once more on the next,
//!   within the deadline, to a machine seen asleep there (#1026 review 3).
//!   A sleep never goes out twice: lost with its link, it is dropped, so it
//!   can't undo a wake at the machine's button.
//!
//! Everything held or prepared for an intent belongs to it and dies with it
//! (#1027b review 2, 3, 7): the power button's request waiting out a
//! profile upload's guard, and a guarded sleep's prepared command. An
//! intent binds to the link that is up when it is asked (or, asked with no
//! link, to the next one), state report or not (#1027b review 8): that link
//! dropping drops a sleep, and leaves a wake to the next link within its
//! deadline, if that link is to the same DE1 (#1027 review 3, #1029).
//! Someone at Crema's screen drops a pending sleep:
//! presence vetoes sleeping the machine, as it restarts the idle countdown.
//! While an intent stands, the idle-sleep countdown is pinned, so the timer
//! never doubles a sleep or undoes a wake, and the timer's own Sleep is an
//! intent too, sent once and never retried (#1027b review 6; decaid never
//! resends a sleep). A read-only mirror never touches the intent.
//!
//! How each intent ended is kept for the last few
//! ([`CremaCore::power_status`]): a headless window forwards each ask at once
//! and renders what became of it, holding nothing of its own (#1027 review
//! 2). A *guarded* intent (a headless sleep on a shell that admits it again
//! at transport entry) never goes out unprompted: only through the asking
//! shell's call with its token ([`CremaCore::admit_headless_sleep`]), so the
//! queued command can't outlive the state it was admitted on (#1027 review
//! 10).
//!
//! A shell whose writes queue before they reach the machine (Android's BLE
//! lane) turns on transport admission
//! ([`CremaCore::set_transport_admission`], B1-4 review 2): every
//! wake or sleep the fence admits is then prepared, as a guarded sleep's
//! is, and its output names the token ([`Command::WriteCharacteristic`]'s `token`).
//! The shell accepts it at transport entry ([`CremaCore::accept_request`]),
//! where the fence runs again, so a write queued behind another can't go
//! out after its intent ended.
//!
//! The schedule's alarm (B1-4) brings its own authority: its intent goes
//! out only to the DE1 the alarm was armed for, seen as a classic one on
//! this link ([`CremaCore::set_de1_link_id`]); its deadline is the
//! occurrence's instant plus the grace on the core's clock; and no
//! schedule occurrence is asked over a user's or unattended ask made after
//! its instant (see [`CremaCore::schedule_alarm`]).

use std::time::Duration;

use de1_protocol::{MachineState, is_bengle_model};
use serde::{Deserialize, Serialize};

use crate::headless::HeadlessOutcome;
use crate::machine_requests::Initiator;
use crate::schedule::SCHED_IDLE_MIN_FIRMWARE;
use crate::{CoreOutput, CremaCore, Event};
use de1_domain::idle_sleep::UNATTENDED_SLEEP_CAP_MIN;

/// The most times one wake's command goes out: once, and once more on a
/// later link if the first was lost with its link before the machine showed
/// it (#1026 review 3). A sleep goes out once.
pub(crate) const POWER_MAX_SENDS: u8 = 2;

/// How long a user's ask stands with no deadline of its own: long enough for
/// a reconnect or the end of an upload's guard, short enough that a sleep
/// asked minutes ago never lands on a machine someone has gone back to.
pub(crate) const POWER_ASK_TTL: Duration = Duration::from_secs(60);

/// How long a wake or sleep command waits to show its effect (the machine
/// reporting awake, or asleep) before a newer intent the other way stops
/// waiting for it: the DE1 reports a power change within a second, so a
/// command silent this long was lost.
pub(crate) const POWER_EFFECT_WAIT: Duration = Duration::from_secs(10);

/// How many ended intents [`CremaCore::power_status`] remembers.
const POWER_ENDS_KEPT: usize = 8;

/// How an intent ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerEnd {
    /// The machine showed it. `sent`: its command went out (else the
    /// machine was already there, or got there by another hand).
    Answered { sent: bool },
    /// The machine went the other way by another hand.
    Overruled,
    /// A newer ask replaced it, or a schedule edit removed it.
    Superseded,
    /// Its link dropped before the machine showed it: a sleep, sent or
    /// not, or a wake already sent twice, or one whose next link is to
    /// another DE1 (or one the core can't name). Or its DE1 was forgotten or
    /// replaced ([`CremaCore::set_remembered_de1`]).
    LinkLost,
    /// Someone at Crema's screen (a sleep only).
    Attended,
    /// Its deadline passed.
    Expired,
    /// Its asker withdrew it, or the request carrying it was dropped.
    Cancelled,
}

/// What became of an intent ([`CremaCore::power_status`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerStatus {
    /// It stands, its command not out yet.
    Waiting,
    /// It stands, its command out, the machine's answer due.
    Sent,
    /// It ended.
    Ended(PowerEnd),
    /// Not known (never asked, or ended too long ago).
    Unknown,
}

/// Wake or sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerAction {
    Wake,
    Sleep,
}

/// Who asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerSource {
    /// The user: the power button, a notification, the widget.
    User,
    /// A headless window's wake nobody is watching (X36's cap applies).
    Unattended,
    /// A schedule occurrence, local ms: an edit keeps the intent while the
    /// schedule still has it (#1026 review 1). Unattended too.
    Schedule { occurrence_ms: i64 },
    /// The idle-sleep timer ("Sleep after").
    Idle,
}

/// When an intent runs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerDeadline {
    /// On the core's clock.
    Core(Duration),
    /// On the local wall clock (a schedule's grace: a laptop that slept
    /// through it must not wake the machine late), checked only where the
    /// local time is known, the tick; nothing goes out where it can't be.
    /// On the core's clock too, so a wall clock set back can't extend it
    /// (#1029).
    Local { until: i64, core: Duration },
}

/// See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PowerIntent {
    /// Its id, for [`CremaCore::power_status`]: one per ask.
    pub(crate) id: u32,
    pub(crate) action: PowerAction,
    /// Goes out only through a call with its token (see the module docs).
    guarded: bool,
    pub(crate) source: PowerSource,
    deadline: PowerDeadline,
    /// The link generation it binds to; `None`: the next link.
    link: Option<u32>,
    /// The link generation its command last went out on.
    sent_on: Option<u32>,
    /// How many times its command went out.
    sends: u8,
    /// A Wake someone tapped: its running out is said
    /// ([`Event::WakeExpired`]).
    tapped: bool,
}

/// The last wake or sleep command written, until the machine shows its
/// effect, its link drops, or [`POWER_EFFECT_WAIT`] passes. It outlives the
/// intent that sent it: a newer intent the other way waits it out (see the
/// module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PowerFlight {
    action: PowerAction,
    link: u32,
    until: Duration,
}

/// What decides, beyond the fence's machine checks, whether an intent may
/// go out (B1-4). Kept across a reset, like the intent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PowerAuthority {
    /// The schedule revision the shell last committed
    /// ([`CremaCore::set_schedule_revision`]): an alarm armed under another
    /// is stale.
    pub(crate) schedule_revision: Option<u64>,
    /// When the last user or unattended ask was recorded, core clock: a
    /// schedule occurrence due before it never overrules it.
    pub(crate) last_attended_ask: Option<Duration>,
    /// The intent an alarm bound to its machine: its id and the machine's
    /// id (upper case).
    pub(crate) machine: Option<(u32, String)>,
    /// The wake kept across a link drop: its intent's id and the DE1 that
    /// link was to. It goes out only to that one (#1029).
    kept: Option<(u32, String)>,
    /// The DE1 this device is paired with (upper case): what an ask with no
    /// link is for.
    remembered: Option<String>,
    /// The shell admits every prepared request at transport entry
    /// ([`crate::one_use`]).
    pub(crate) transport_admission: bool,
    /// The last transport token's number.
    tokens: u32,
    /// A tapped Wake ran out: [`Event::WakeExpired`] is owed.
    wake_expired: bool,
    /// What [`Event::WakePending`] last said.
    wake_told: bool,
}

/// What [`Event::WakeExpired`] says.
const WAKE_EXPIRED: &str = "The DE1 didn’t wake. Try again.";

/// What [`CremaCore::admit_power`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Admit {
    /// The command went out now.
    Sent,
    /// The machine already shows it: the intent is done.
    Answered,
    /// No intent stands (none asked, or it ran out).
    Gone,
    /// It waits, for this reason.
    Wait(HeadlessOutcome),
}

impl Admit {
    /// The headless API's answer for one ask.
    pub(crate) fn outcome(self) -> HeadlessOutcome {
        match self {
            Self::Sent => HeadlessOutcome::Sent,
            Self::Answered => HeadlessOutcome::AlreadyThere,
            Self::Gone => HeadlessOutcome::Gone,
            Self::Wait(outcome) => outcome,
        }
    }
}

fn asleep(state: MachineState) -> bool {
    matches!(state, MachineState::Sleep | MachineState::GoingToSleep)
}

/// Doing something: neither resting nor asleep (the idle sleep's `active`).
fn working(state: MachineState) -> bool {
    !asleep(state)
        && !matches!(
            state,
            MachineState::Idle | MachineState::SchedIdle | MachineState::Refill
        )
}

/// The machine shows `action`'s effect.
fn shows(action: PowerAction, state: MachineState) -> bool {
    match action {
        PowerAction::Wake => !asleep(state),
        PowerAction::Sleep => asleep(state),
    }
}

impl CremaCore {
    /// The intent standing, if any.
    pub(crate) fn power_intent(&self) -> Option<PowerIntent> {
        self.power_intent
    }

    /// What became of intent `id`.
    pub fn power_status(&self, id: u32) -> PowerStatus {
        if let Some(intent) = self.power_intent.filter(|i| i.id == id) {
            return if intent.sent_on.is_some() {
                PowerStatus::Sent
            } else {
                PowerStatus::Waiting
            };
        }
        self.power_ends
            .iter()
            .rev()
            .find(|(ended, _)| *ended == id)
            .map_or(PowerStatus::Unknown, |(_, end)| PowerStatus::Ended(*end))
    }

    /// The asker withdraws intent `id` (a headless window ending): nothing
    /// of it goes out after. Another intent is left alone.
    pub fn cancel_power(&mut self, id: u32) {
        if !self.read_only && self.power_intent.is_some_and(|i| i.id == id) {
            self.end_power(PowerEnd::Cancelled);
        }
    }

    /// The intent standing ends, `why`, with everything held or prepared
    /// for it. A request held for it that the machine answered or overruled
    /// is left to its release, which drops it on the state change it saw and
    /// tells the user so.
    pub(crate) fn end_power(&mut self, why: PowerEnd) {
        if let Some(intent) = self.power_intent.take() {
            if self
                .power_auth
                .machine
                .as_ref()
                .is_some_and(|(of, _)| *of == intent.id)
            {
                self.power_auth.machine = None;
            }
            if self
                .power_auth
                .kept
                .as_ref()
                .is_some_and(|(of, _)| *of == intent.id)
            {
                self.power_auth.kept = None;
            }
            let by_state = matches!(why, PowerEnd::Answered { .. } | PowerEnd::Overruled);
            self.drop_requests_of(intent.id, !by_state);
            if self.power_ends.len() == POWER_ENDS_KEPT {
                self.power_ends.pop_front();
            }
            self.power_ends.push_back((intent.id, why));
        }
    }

    /// The link that is up, state report or not: what an ask binds to.
    fn current_link(&self) -> Option<u32> {
        self.idle_sleep.link_ready().then_some(self.link.generation)
    }

    /// The ready link's generation, with the machine's state seen on it:
    /// what a command goes out on.
    fn ready_link(&self) -> Option<u32> {
        self.current_link().filter(|_| self.link.state_seen)
    }

    /// A command the other way from `action` is still on its way: see the
    /// module docs.
    fn power_behind(&self, action: PowerAction) -> bool {
        self.power_flight.is_some_and(|f| {
            f.action != action && f.link == self.link.generation && self.clock < f.until
        })
    }

    /// A wake or sleep Crema sent on this link may still take effect, with
    /// its intent standing or withdrawn.
    pub(crate) fn power_in_flight(&self) -> bool {
        self.power_flight
            .is_some_and(|f| f.link == self.link.generation && self.clock < f.until)
    }

    /// A wake Crema sent on this link is still going: until when, at the
    /// latest. `None` once the machine reports awake, the link drops or
    /// [`POWER_EFFECT_WAIT`] passes. It goes by the last state report, not by
    /// the flight alone: the report that ends it reaches the profile sync
    /// before [`settle_power`](Self::settle_power).
    pub(crate) fn waking_until(&self) -> Option<Duration> {
        self.power_flight
            .filter(|f| {
                f.action == PowerAction::Wake
                    && f.link == self.link.generation
                    && self.clock < f.until
                    && self.last_state.is_some_and(|i| asleep(i.state))
            })
            .map(|f| f.until)
    }

    /// Record a new intent, superseding whatever stood (see the module
    /// docs). `guarded`: see the module docs. Its id; `None`, recording
    /// nothing, on a read-only mirror, or for a wake while a start tapped
    /// from Sleep is held: that start wakes the machine itself, and a wake
    /// never cancels one.
    pub(crate) fn ask_power(
        &mut self,
        action: PowerAction,
        source: PowerSource,
        deadline: PowerDeadline,
        guarded: bool,
    ) -> Option<u32> {
        if action == PowerAction::Wake && self.held_start_wakes() {
            return None;
        }
        self.record_power(action, source, deadline, guarded)
    }

    /// A held request carries the wake that stands.
    fn held_start_wakes(&self) -> bool {
        self.power_intent
            .is_some_and(|i| i.action == PowerAction::Wake && self.holds_request_of(i.id))
    }

    /// [`ask_power`](Self::ask_power), or the intent a user's own request
    /// carries, which replaces a held one.
    fn record_power(
        &mut self,
        action: PowerAction,
        source: PowerSource,
        deadline: PowerDeadline,
        guarded: bool,
    ) -> Option<u32> {
        if self.read_only {
            return None;
        }
        self.drop_prepared_water();
        let prev = self.power_intent;
        let mut next = PowerIntent {
            id: 0,
            action,
            guarded,
            source,
            deadline,
            link: self.current_link(),
            sent_on: None,
            sends: 0,
            tapped: false,
        };
        if let Some(p) = prev.filter(|p| p.action == action) {
            // The same direction again: what already went out for it counts.
            next.link = p.link.or(next.link);
            next.sent_on = p.sent_on;
            next.sends = p.sends;
            next.tapped = p.tapped;
        }
        self.end_power(PowerEnd::Superseded);
        self.power_seq = self.power_seq.wrapping_add(1);
        next.id = self.power_seq;
        self.power_intent = Some(next);
        if matches!(source, PowerSource::User | PowerSource::Unattended) {
            self.power_auth.last_attended_ask = Some(self.clock);
        }
        Some(next.id)
    }

    /// A user's wake or sleep that goes out as the power button's own
    /// request (`request_machine_state`): it supersedes, and the request
    /// carries it ([`power_request_issued`](Self::power_request_issued)).
    pub(crate) fn ask_user_power(&mut self, action: PowerAction) -> Option<u32> {
        let deadline = PowerDeadline::Core(self.clock + POWER_ASK_TTL);
        self.record_power(action, PowerSource::User, deadline, false)
    }

    /// A Stop, a start or a cancel after a wake someone asked for: that wake
    /// goes no further (#1301). A schedule's own wake stands.
    pub(crate) fn drop_attended_wake(&mut self) {
        if !self.read_only
            && self.power_intent.is_some_and(|i| {
                i.action == PowerAction::Wake
                    && matches!(i.source, PowerSource::User | PowerSource::Unattended)
            })
        {
            self.end_power(PowerEnd::Superseded);
        }
    }

    /// Intent `id` is a Wake someone tapped.
    pub(crate) fn note_wake_tapped(&mut self, id: u32) {
        if let Some(intent) = self.power_intent.as_mut().filter(|i| i.id == id) {
            intent.tapped = true;
        }
    }

    /// When a tapped Wake runs out, just past its deadline: a tick then says
    /// so on time.
    pub(crate) fn tapped_wake_deadline(&self) -> Option<Duration> {
        self.power_intent
            .filter(|i| i.tapped)
            .and_then(|i| match i.deadline {
                PowerDeadline::Core(until) => Some(until + Duration::from_millis(1)),
                PowerDeadline::Local { .. } => None,
            })
    }

    /// Say that a tapped Wake ran out, once.
    pub(crate) fn say_wake_expired(&mut self, out: &mut CoreOutput) {
        if std::mem::take(&mut self.power_auth.wake_expired) {
            out.events.push(Event::WakeExpired {
                message: WAKE_EXPIRED.to_owned(),
            });
        }
    }

    /// Say when a tapped Wake starts or stops being under way.
    pub(crate) fn tell_wake_pending(&mut self, out: &mut CoreOutput) {
        let pending = self.power_intent.is_some_and(|i| i.tapped);
        if std::mem::replace(&mut self.power_auth.wake_told, pending) != pending {
            out.events.push(Event::WakePending { pending });
        }
    }

    /// Before a user's new Wake: a command that went out and showed nothing
    /// within [`POWER_EFFECT_WAIT`] was lost, so it no longer counts as
    /// sent, and this tap writes again.
    pub(crate) fn forget_lost_power(&mut self) {
        let on_its_way = self
            .power_flight
            .is_some_and(|f| f.link == self.link.generation && self.clock < f.until);
        if self.read_only || on_its_way {
            return;
        }
        self.link.headless_written = false;
        if let Some(intent) = self.power_intent.as_mut() {
            intent.sent_on = None;
        }
    }

    /// The request carrying intent `id` went out (`sent`), or is held
    /// behind the upload guard (it goes out, or is dropped, with the
    /// release), or was refused (`None`: it ends).
    pub(crate) fn power_request_issued(&mut self, id: u32, sent: Option<bool>) {
        if self.power_intent.is_none_or(|i| i.id != id) {
            return;
        }
        match sent {
            Some(true) => {
                if let Some(link) = self.current_link() {
                    self.mark_power_sent(link);
                }
            }
            Some(false) => {}
            None => self.end_power(PowerEnd::Cancelled),
        }
    }

    fn mark_power_sent(&mut self, link: u32) {
        if let Some(intent) = self.power_intent.as_mut() {
            intent.link = Some(link);
            intent.sent_on = Some(link);
            intent.sends = intent.sends.saturating_add(1);
            self.power_flight = Some(PowerFlight {
                action: intent.action,
                link,
                until: self.clock + POWER_EFFECT_WAIT,
            });
        }
    }

    /// Settle the intent against the machine's state, `prev` → `state` on
    /// this link (`prev` `None` for the first report on a link). `report`:
    /// a state report (else the fence re-checking the last one).
    pub(crate) fn settle_power(
        &mut self,
        prev: Option<MachineState>,
        state: MachineState,
        report: bool,
    ) -> bool {
        if self.read_only {
            return false;
        }
        // The command on its way shows its effect: this report is its
        // answer, which may answer the intent but never overrule it.
        let mut may_overrule = true;
        if report
            && let Some(flight) = self.power_flight
            && (flight.link != self.link.generation || shows(flight.action, state))
        {
            self.power_flight = None;
            may_overrule = false;
        }
        let Some(mut intent) = self.power_intent else {
            return false;
        };
        // A wake binds only to a link that is up: one that drops while still
        // being set up, its DE1 not named yet, leaves it as it was asked.
        if report && (intent.action == PowerAction::Sleep || self.current_link().is_some()) {
            intent.link.get_or_insert(self.link.generation);
            self.power_intent = Some(intent);
        }
        if self.power_behind(intent.action) {
            return false;
        }
        let moved = prev.filter(|p| *p != state && may_overrule);
        let (answered, overruled) = match intent.action {
            PowerAction::Wake => (
                !asleep(state),
                moved.is_some_and(|p| !asleep(p)) && asleep(state),
            ),
            PowerAction::Sleep => (
                asleep(state),
                moved.is_some_and(|p| !working(p)) && working(state),
            ),
        };
        if !(answered || overruled) {
            return false;
        }
        self.end_power(if answered {
            PowerEnd::Answered {
                sent: intent.sent_on.is_some(),
            }
        } else {
            PowerEnd::Overruled
        });
        if answered && intent.action == PowerAction::Wake {
            // The wake is when the countdown starts over, whoever woke the
            // machine: a countdown that ran out on that tick must not sleep
            // it (#1026 review 7).
            self.idle_sleep.note_activity();
            if let PowerSource::Schedule { occurrence_ms } = intent.source
                && intent.sent_on.is_none()
                && self.in_bengle_window(occurrence_ms)
            {
                // A Bengle woke itself for its window: unattended too (X36).
                // The window's hold (X18) pins the countdown; the cap counts
                // after it. Accepted (#954 item 4): a Bengle someone woke or
                // is using before its window gets the cap too. Work pins the
                // countdown, so it only sleeps 2 h idle after the window
                // instead of never.
                self.idle_sleep.note_unattended_wake();
            }
        }
        answered
    }

    /// The fence (see the module docs): the intent, the link and the state
    /// its command would go out on and to, if it may go out now; else what
    /// the intent's ask hears. `local_ms`: the local wall clock where known
    /// (the tick).
    fn power_fence(
        &mut self,
        local_ms: Option<i64>,
    ) -> Result<(PowerIntent, u32, MachineState), Admit> {
        if self.read_only {
            return Err(Admit::Wait(HeadlessOutcome::ReadOnly));
        }
        self.power_expire(local_ms);
        let Some(intent) = self.power_intent else {
            return Err(Admit::Gone);
        };
        // A deadline this call can't check (local time unknown off the
        // tick) admits nothing now.
        if matches!(intent.deadline, PowerDeadline::Local { .. }) && local_ms.is_none() {
            return Err(Admit::Wait(HeadlessOutcome::NotReady));
        }
        let (Some(link), Some(state)) = (self.ready_link(), self.last_state.map(|i| i.state))
        else {
            return Err(Admit::Wait(HeadlessOutcome::NotReady));
        };
        self.power_machine_check(intent.id)?;
        self.power_kept_check(intent.id)?;
        if self.firmware_locks_writes() {
            return Err(Admit::Wait(HeadlessOutcome::FirmwareUpdate));
        }
        if self.settle_power(None, state, false) {
            return Err(Admit::Answered);
        }
        let Some(intent) = self.power_intent else {
            return Err(Admit::Gone);
        };
        if self.power_behind(intent.action)
            || intent.sent_on == Some(link)
            || self.link.headless_written
            || self.state_prepared()
        {
            return Err(Admit::Wait(HeadlessOutcome::NotReady));
        }
        if self.state_write_contended() {
            // Only a profile upload's guard: soon. Anything else: busy.
            let only_guard = self.session.is_none()
                && !self.shot_starting()
                && !self.state_request_outstanding()
                && !self.request_held();
            return Err(Admit::Wait(if only_guard {
                HeadlessOutcome::NotReady
            } else {
                HeadlessOutcome::Busy
            }));
        }
        let target = match intent.action {
            // Not answered, so asleep. SchedIdle from firmware 1293 for the
            // schedule's (de1app `machine.tcl:1248-1254`; decaid
            // `presence_controller.dart:515`); a user's wake is the power
            // button's Idle.
            PowerAction::Wake => match intent.source {
                PowerSource::Schedule { .. }
                    if self
                        .de1_firmware_build
                        .is_some_and(|b| b >= SCHED_IDLE_MIN_FIRMWARE) =>
                {
                    MachineState::SchedIdle
                }
                _ => MachineState::Idle,
            },
            // A resting machine with nothing in progress only: a flow, a
            // cycle, or a refill Sleep would latch behind waits (a Refill
            // the firmware sleeps from directly is resting, as for the idle
            // timer; `sleep_blocked` has the latch).
            PowerAction::Sleep => {
                if !matches!(
                    state,
                    MachineState::Idle | MachineState::SchedIdle | MachineState::Refill
                ) || self.idle_sleep_busy()
                    || self.sleep_blocked()
                {
                    return Err(Admit::Wait(HeadlessOutcome::Busy));
                }
                MachineState::Sleep
            }
        };
        Ok((intent, link, target))
    }

    /// Write the intent's command if the fence admits it now. `local_ms`:
    /// the local wall clock where known (the tick). `prepare`: a guarded
    /// sleep's token, binding the command to the shell's final admission at
    /// transport entry ([`accept_power_prepared`](Self::accept_power_prepared))
    /// instead of accounting it here; only for its asker's call.
    pub(crate) fn admit_power(
        &mut self,
        local_ms: Option<i64>,
        prepare: Option<&str>,
        out: &mut CoreOutput,
    ) -> Admit {
        let fence = self.power_fence(local_ms);
        self.say_wake_expired(out);
        let (intent, link, target) = match fence {
            Ok(admitted) => admitted,
            Err(admit) => return admit,
        };
        if let Some(token) = prepare.filter(|_| target == MachineState::Sleep) {
            return if self.prepare_guarded_state(target, token.to_owned(), intent.id, false, out) {
                Admit::Sent
            } else {
                Admit::Wait(HeadlessOutcome::Busy)
            };
        }
        if intent.guarded {
            // Only through its asker's call, with the token.
            return Admit::Wait(HeadlessOutcome::NotReady);
        }
        if self.power_auth.transport_admission {
            // Accounted at transport entry (`accept_power`), where the
            // fence runs again; its events go with the write.
            let token = format!("power-{}-{}", intent.id, self.next_token_number());
            if !self.prepare_guarded_state(target, token, intent.id, true, out) {
                return Admit::Wait(HeadlessOutcome::Busy);
            }
            Self::power_events(intent, out);
            return Admit::Sent;
        }
        if !self.request_state(target, Initiator::Core, out) {
            return Admit::Wait(HeadlessOutcome::Busy);
        }
        Self::power_events(intent, out);
        self.power_sent(link);
        Admit::Sent
    }

    /// An intent bound to its machine (the schedule's alarm) goes out only
    /// to that DE1, seen as a classic one: it waits until the link's id and
    /// the model are known, and ends for another DE1 or a Bengle (B1-4
    /// review 1).
    fn power_machine_check(&mut self, id: u32) -> Result<(), Admit> {
        let Some(want) = self
            .power_auth
            .machine
            .as_ref()
            .filter(|(of, _)| *of == id)
            .map(|(_, machine)| machine.clone())
        else {
            return Ok(());
        };
        let other = self.de1_link_id.as_ref().is_some_and(|l| *l != want);
        let bengle = self.de1_machine_model.is_some_and(is_bengle_model);
        if other || bengle {
            self.end_power(PowerEnd::Cancelled);
            return Err(Admit::Gone);
        }
        if self.de1_link_id.is_none() || self.de1_machine_model.is_none() {
            return Err(Admit::Wait(HeadlessOutcome::NotReady));
        }
        Ok(())
    }

    /// A wake kept across a link drop goes out only to the DE1 that link was
    /// to; another, or one the shell didn't name, ends it.
    fn power_kept_check(&mut self, id: u32) -> Result<(), Admit> {
        let other =
            self.power_auth.kept.as_ref().is_some_and(|(of, machine)| {
                *of == id && self.de1_link_id.as_ref() != Some(machine)
            });
        if other {
            self.end_power(PowerEnd::LinkLost);
            return Err(Admit::Gone);
        }
        Ok(())
    }

    /// The next transport token's number.
    pub(crate) fn next_token_number(&mut self) -> u32 {
        self.power_auth.tokens = self.power_auth.tokens.wrapping_add(1);
        self.power_auth.tokens
    }

    /// [`accept_power`](Self::accept_power) with `latest`, the state byte the
    /// link last reported, which it can know before the core does (a report
    /// waits its turn). Refused when it isn't where the command makes sense,
    /// however old the core's own report is, or isn't known yet: the intent
    /// stands, and goes out from the next report or tick that finds it so. A
    /// token another preparation replaced changes nothing.
    pub(crate) fn accept_power_at(
        &mut self,
        token: &str,
        now: Duration,
        latest: Option<u8>,
    ) -> bool {
        let Some(target) = self.prepared_target(token) else {
            return false;
        };
        let there = match (target, latest) {
            (MachineState::Sleep, Some(byte)) => [
                MachineState::Idle,
                MachineState::SchedIdle,
                MachineState::Refill,
            ]
            .iter()
            .any(|s| *s as u8 == byte),
            (_, Some(byte)) => [MachineState::Sleep, MachineState::GoingToSleep]
                .iter()
                .any(|s| *s as u8 == byte),
            _ => false,
        };
        if !there {
            self.invalidate_prepared_state();
            return false;
        }
        self.accept_power(token, now)
    }

    /// The shell's final admission, at transport entry, for the power write
    /// its write named `token` ([`Command::WriteCharacteristic`]'s `token`): the
    /// fence runs again for the intent it was prepared for. False, the
    /// write dropped, once that intent ended, the machine moved, or a newer
    /// request or a lost link invalidated it.
    pub(crate) fn accept_power(&mut self, token: &str, now: Duration) -> bool {
        self.clock = self.clock.max(now);
        self.accept_power_prepared(token)
    }

    /// The DE1 this link is to (the shell's device id, its Bluetooth
    /// address, or the browser's; empty: unknown). Set on every link before it
    /// is said to be ready; the link's end and a reset forget it. The DE1 it
    /// names is the paired one from here on: whether that replaced another
    /// ([`set_remembered_de1`](Self::set_remembered_de1)).
    pub fn set_de1_link_id(&mut self, id: &str) -> bool {
        let named = id.trim().to_uppercase();
        self.de1_link_id = (!named.is_empty()).then_some(named);
        // Steam data of a DE1 with no readable serial is kept under it.
        self.steam_milk_link_id();
        // A mirror's link is to its hub's DE1, not the one paired here.
        !self.read_only && self.de1_link_id.is_some() && self.set_remembered_de1(id)
    }

    /// The DE1 this device is paired with (empty: none, or forgotten). When
    /// it takes the place of another, the wake or sleep that stands was asked
    /// of that one, whoever asked it: it ends here, and nothing of it reaches
    /// the next DE1. Returns whether it did take another's place.
    pub fn set_remembered_de1(&mut self, id: &str) -> bool {
        let id = id.trim().to_uppercase();
        let next = (!id.is_empty()).then_some(id);
        let prev = std::mem::replace(&mut self.power_auth.remembered, next);
        let gone = prev.is_some() && prev != self.power_auth.remembered;
        if gone && !self.read_only {
            self.end_power(PowerEnd::LinkLost);
        }
        gone
    }

    /// The schedule revision the shell committed (B1-4): bumped by every
    /// change to the schedule, so an alarm armed before one is refused.
    pub fn set_schedule_revision(&mut self, revision: u64) {
        self.power_auth.schedule_revision = Some(revision);
    }

    /// Drop the intent once its deadline has passed, as far as it can be
    /// checked: a local deadline only with `local_ms`.
    pub(crate) fn power_expire(&mut self, local_ms: Option<i64>) {
        if self.read_only {
            return;
        }
        let clock = self.clock;
        let expired = self.power_intent.is_some_and(|i| match i.deadline {
            PowerDeadline::Core(until) => clock > until,
            PowerDeadline::Local { until, core } => {
                clock > core || local_ms.is_some_and(|local| local > until)
            }
        });
        if expired {
            self.power_auth.wake_expired |= self.power_intent.is_some_and(|i| i.tapped);
            self.end_power(PowerEnd::Expired);
        }
    }

    /// The intent's command went out on `link`.
    fn power_sent(&mut self, link: u32) {
        self.link.headless_written = true;
        self.mark_power_sent(link);
        let Some(intent) = self.power_intent else {
            return;
        };
        // Nobody may come (X36, B1-sleep): with Sleep after = Never, an
        // unattended wake still sleeps after the cap.
        if intent.action == PowerAction::Wake && intent.source != PowerSource::User {
            self.idle_sleep.note_unattended_wake();
        }
    }

    /// What the shells hear of `intent`'s command, in the output that
    /// carries it.
    fn power_events(intent: PowerIntent, out: &mut CoreOutput) {
        match (intent.action, intent.source) {
            (PowerAction::Wake, PowerSource::Schedule { .. }) => {
                out.events.push(Event::ScheduleWoke)
            }
            (PowerAction::Sleep, PowerSource::Schedule { .. }) => {
                out.events.push(Event::ScheduleSlept);
            }
            (PowerAction::Sleep, PowerSource::Idle) => {
                out.events.push(Event::IdleSleepRequested);
            }
            _ => {}
        }
        if intent.action == PowerAction::Wake && intent.source != PowerSource::User {
            out.events.push(Event::UnattendedWake {
                cap_min: UNATTENDED_SLEEP_CAP_MIN,
            });
        }
    }

    /// The shell's final admission for a prepared Sleep (`token`), at
    /// transport entry: the preparation is consumed whatever follows, then
    /// the same fence as [`admit_power`](Self::admit_power) runs again
    /// (deadline included). Accounts the write.
    pub(crate) fn accept_power_prepared(&mut self, token: &str) -> bool {
        // A preparation is the current intent's: it ends with its intent.
        let Some(prepared) = self.prepared_target(token) else {
            return false;
        };
        if !self.take_prepared_state(prepared, token) {
            return false;
        }
        // A local deadline was checked where the write was prepared, on the
        // tick; a core deadline and everything else are checked here again.
        let local = self.power_intent.and_then(|i| match i.deadline {
            PowerDeadline::Local { until, .. } => Some(until),
            PowerDeadline::Core(_) => None,
        });
        match self.power_fence(local) {
            Ok((_, link, target)) if target == prepared => {
                self.note_state_written(target);
                self.power_sent(link);
                true
            }
            _ => false,
        }
    }

    /// A state report (before `last_state` takes it). The first on a link
    /// that finds the machine awake, last seen asleep or never, may be a
    /// Bengle that woke itself for its window while Crema was away; the
    /// next schedule tick, with the local clock and the model, decides
    /// ([`check_bengle_found_awake`](Self::check_bengle_found_awake)). It
    /// is decided from the state found then: a machine found asleep and
    /// woken after is someone's wake, and one that sleeps before the tick
    /// is no longer that wake (#1104 review 2). A machine last seen awake
    /// (a link that flapped) is not one either: its wake was judged when it
    /// was seen, and a reconnect never restarts the cap.
    pub(crate) fn note_report_for_found_wake(&mut self, first_on_link: bool, state: MachineState) {
        if first_on_link {
            self.bengle_found_awake =
                !asleep(state) && self.last_state.is_none_or(|s| asleep(s.state));
        } else if asleep(state) {
            self.bengle_found_awake = false;
        }
    }

    /// #1029 (1026-8): a Bengle found awake on a link's first report,
    /// inside one of its scheduled wake windows, woke itself for it while
    /// Crema was away (past the schedule's grace, so no intent is left to
    /// note it). That wake is unattended (X36), as one Crema sees is: the
    /// window's hold keeps it awake, and the cap sleeps it after, even with
    /// "Sleep after" Never. Waits for the model; nothing for a classic
    /// DE1 or outside a window.
    pub(crate) fn check_bengle_found_awake(&mut self) {
        if !self.bengle_found_awake || self.de1_machine_model.is_none() {
            return;
        }
        self.bengle_found_awake = false;
        if self.schedule_hold {
            self.idle_sleep.note_unattended_wake();
        }
    }

    /// A state report on this link: settle, then admit.
    pub(crate) fn power_on_report(
        &mut self,
        prev: Option<MachineState>,
        state: MachineState,
        out: &mut CoreOutput,
    ) {
        self.settle_power(prev, state, true);
        self.admit_power(None, None, out);
    }

    /// The link is going: the command on its way with it is forgotten, and
    /// a sleep bound to it is dropped. A wake waits for the next link, inside
    /// its deadline, going out only to the same DE1, seen asleep there: one not
    /// out yet (#1029 1027-5: a sleep's report, the DE1's model or the next
    /// tick was still due) as it stands, and one whose command went out, and
    /// may be the one lost, once more ([`POWER_MAX_SENDS`]). A sleep
    /// is never sent again: one that went out unseen could undo a wake at
    /// the machine's button during the drop (decaid wakes only a machine it
    /// sees asleep, and never resends a sleep). Call before the generation
    /// moves on.
    pub(crate) fn power_link_lost(&mut self) {
        let here = self.de1_link_id.take();
        if self.read_only {
            return;
        }
        self.power_flight = None;
        let link = self.link.generation;
        let Some(intent) = self.power_intent.as_mut() else {
            return;
        };
        let wake = intent.action == PowerAction::Wake;
        // A link whose DE1 was named was up, whether or not it reported.
        if intent.link != Some(link) && !(wake && here.is_some()) {
            return;
        }
        let same = self
            .power_auth
            .kept
            .as_ref()
            .is_none_or(|(_, machine)| here.as_ref() == Some(machine));
        match here {
            Some(machine) if wake && same && intent.sends < POWER_MAX_SENDS => {
                intent.link = None;
                self.power_auth.kept = Some((intent.id, machine));
            }
            _ => self.end_power(PowerEnd::LinkLost),
        }
    }

    /// Someone is at Crema's screen: a pending sleep is dropped.
    pub(crate) fn power_attended(&mut self) {
        if !self.read_only
            && self
                .power_intent
                .is_some_and(|i| i.action == PowerAction::Sleep)
        {
            self.end_power(PowerEnd::Attended);
        }
    }

    /// The idle-sleep timer ran out: its Sleep is an intent like any other,
    /// sent once through the fence and never retried (see the module docs).
    pub(crate) fn idle_power_sleep(&mut self, out: &mut CoreOutput) {
        let deadline = PowerDeadline::Core(self.clock + POWER_ASK_TTL);
        if self
            .ask_power(PowerAction::Sleep, PowerSource::Idle, deadline, false)
            .is_some()
        {
            self.admit_power(None, None, out);
        }
    }

    /// A schedule edit: a schedule intent stands only while `keep` holds
    /// for its occurrence.
    pub(crate) fn power_schedule_edited(&mut self, keep: impl Fn(PowerAction, i64) -> bool) {
        if self.read_only {
            return;
        }
        let dropped = self.power_intent.is_some_and(|i| match i.source {
            PowerSource::Schedule { occurrence_ms } => !keep(i.action, occurrence_ms),
            _ => false,
        });
        if dropped {
            self.end_power(PowerEnd::Superseded);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use de1_domain::idle_sleep::IdleActivity;
    use de1_domain::idle_sleep::IdleSleepInput;
    use de1_domain::wake_schedule::{MachineSchedule, WakeTime};
    use de1_domain::{BrewDefaults, ConnectSweepSettings, CupChanges, blank_profile};
    use de1_protocol::{MachineState, requested_state};

    use super::{PowerEnd, PowerStatus};
    use crate::headless::HeadlessOutcome;
    use crate::{CoreOutput, CremaCore, Source};

    impl CremaCore {
        /// A guarded headless sleep's intent id.
        fn headless_sleep_id(&mut self, now: Duration) -> u32 {
            self.prepare_headless_sleep_until("t".to_owned(), now, None)
                .intent
                .expect("it stands")
        }
    }

    const SLEEP: [u8; 2] = [0, 0];
    const GOING_TO_SLEEP: [u8; 2] = [1, 0];
    const IDLE: [u8; 2] = [2, 0];
    const ESPRESSO: [u8; 2] = [4, 5];
    const MIN: u64 = 60_000;
    const TTL_MS: u64 = super::POWER_ASK_TTL.as_secs() * 1_000;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// A core on a ready link whose DE1 last reported `state`, "Sleep
    /// after" 30 min, both clocks at 1 s.
    fn linked(state: [u8; 2]) -> CremaCore {
        let mut core = CremaCore::new();
        core.idle_sleep(IdleSleepInput::Configure { minutes: 30 }, 1_000);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
        core.on_notification(Source::De1State, &state, 1_000);
        core
    }

    fn report(core: &mut CremaCore, state: [u8; 2], at_ms: u64) -> CoreOutput {
        core.on_notification(Source::De1State, &state, at_ms)
    }

    fn sleeps(out: &CoreOutput) -> usize {
        let sleep = requested_state(MachineState::Sleep);
        out.state_requests().iter().filter(|b| **b == sleep).count()
    }

    fn wakes(out: &CoreOutput) -> usize {
        let idle = requested_state(MachineState::Idle);
        let sched = requested_state(MachineState::SchedIdle);
        out.state_requests()
            .iter()
            .filter(|b| **b == idle || **b == sched)
            .count()
    }

    /// Idle-sleep ticks every 30 s over `[from, to)`, core clock in step:
    /// the Sleeps they wrote.
    fn idle_ticks(core: &mut CremaCore, from: u64, to: u64) -> usize {
        (from..to)
            .step_by(30_000)
            .map(|t| {
                let _ = core.on_tick(t);
                sleeps(&core.idle_sleep(IdleSleepInput::Tick, t))
            })
            .sum()
    }

    const HOME: &str = "AA:BB:CC:DD:EE:01";
    const OTHER: &str = "AA:BB:CC:DD:EE:02";

    /// The link drops and comes back to the same DE1.
    fn drop_and_return(core: &mut CremaCore, at_ms: u64) {
        core.set_de1_link_id(HOME);
        drop_and_link(core, at_ms, HOME);
    }

    /// The link drops, and the next is to `machine` (empty: not named).
    fn drop_and_link(core: &mut CremaCore, at_ms: u64, machine: &str) {
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, at_ms);
        let _ = core.on_tick(at_ms);
        core.set_de1_link_id(machine);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, at_ms);
    }

    /// #1027 review 1 / #1026 review 4, the real core: Sleep, the Sleep
    /// report, a Wake and its Idle report, all before one idle tick. The
    /// confirmed Sleep settled the first ask and the Wake the second: no old
    /// Sleep is retried, and the countdown runs in full from the wake. The
    /// same through the power button and through a notification or widget.
    #[test]
    fn sleep_then_wake_before_a_tick_leaves_no_stale_retry() {
        for button in [true, false] {
            let mut core = linked(IDLE);
            let out = if button {
                core.request_machine_state(MachineState::Sleep)
            } else {
                core.headless_sleep(secs(2)).1
            };
            assert_eq!(sleeps(&out), 1, "button={button}");
            report(&mut core, SLEEP, 3_000);
            let out = if button {
                core.request_machine_state(MachineState::Idle)
            } else {
                core.headless_wake(secs(4), false).1
            };
            assert_eq!(wakes(&out), 1, "button={button}");
            report(&mut core, IDLE, 5_000);
            assert!(core.power_intent().is_none(), "both settled");
            assert_eq!(
                idle_ticks(&mut core, 6_000, 5_000 + 30 * MIN),
                0,
                "button={button}"
            );
            assert_eq!(idle_ticks(&mut core, 5_000 + 30 * MIN, 5_000 + 31 * MIN), 1);
        }
    }

    /// A Sleep reversed into a Wake before the Sleep's report: the wake
    /// waits for that report (the machine going to sleep is the old
    /// command, not someone overruling the wake), then goes out, once.
    #[test]
    fn a_sleep_reversed_before_its_report_wakes_after_it() {
        let mut core = linked(IDLE);
        assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::Sent);
        let (outcome, out) = core.headless_wake(secs(3), false);
        assert_eq!(outcome, HeadlessOutcome::NotReady);
        assert!(out.state_requests().is_empty(), "nothing before the report");
        let out = report(&mut core, GOING_TO_SLEEP, 4_000);
        assert_eq!(wakes(&out), 1, "the wake after the sleep's report");
        assert_eq!(wakes(&report(&mut core, SLEEP, 5_000)), 0, "once");
        report(&mut core, IDLE, 6_000);
        assert!(core.power_intent().is_none());
        assert_eq!(idle_ticks(&mut core, 7_000, 6_000 + 30 * MIN), 0);
    }

    /// #1027 review 4: a scheduled wake waits for the link; the user asks
    /// Sleep with the link still down. The ask supersedes the wake at once,
    /// so the reconnect, the tick and the report send no wake: the machine,
    /// found asleep, answers the sleep.
    #[test]
    fn a_users_sleep_asked_offline_supersedes_a_scheduled_wake() {
        const MONDAY: i64 = 1_795_996_800_000;
        const H: i64 = 3_600_000;
        let mut core = linked(SLEEP);
        core.set_machine_schedule(
            MachineSchedule {
                enabled: true,
                wakes: vec![WakeTime {
                    hour: 7,
                    minute: 0,
                    days: vec![],
                    enabled: true,
                    keep_awake_min: None,
                }],
                sleeps: vec![],
            },
            MONDAY,
        );
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, 2_000);
        let tick = |core: &mut CremaCore, local: i64, now: u64| {
            core.presence_tick(local, local, Duration::from_millis(now), now)
        };
        assert_eq!(wakes(&tick(&mut core, MONDAY + 7 * H, 3_000)), 0, "no link");
        assert_eq!(core.headless_sleep(secs(4)).0, HeadlessOutcome::NotReady);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 5_000);
        assert_eq!(wakes(&tick(&mut core, MONDAY + 7 * H + 60_000, 6_000)), 0);
        let out = report(&mut core, SLEEP, 7_000);
        assert_eq!(out.state_requests(), Vec::<u8>::new(), "nothing at all");
        assert!(core.power_intent().is_none(), "the sleep is answered");
        assert_eq!(wakes(&tick(&mut core, MONDAY + 7 * H + 120_000, 8_000)), 0);
    }

    /// The symmetric case: a scheduled sleep waits out a shot; the user asks
    /// a wake (the machine is awake: answered at once). The newer ask
    /// superseded the sleep: the shot ends and nothing sleeps the machine.
    #[test]
    fn a_users_wake_supersedes_a_scheduled_sleep_waiting_on_a_shot() {
        const MONDAY: i64 = 1_795_996_800_000;
        const H: i64 = 3_600_000;
        let mut core = linked(ESPRESSO);
        core.set_machine_schedule(
            MachineSchedule {
                enabled: true,
                wakes: vec![],
                sleeps: vec![de1_domain::wake_schedule::SleepTime {
                    hour: 22,
                    minute: 0,
                    days: vec![],
                    enabled: true,
                }],
            },
            MONDAY,
        );
        let tick = |core: &mut CremaCore, local: i64, now: u64| {
            core.presence_tick(local, local, Duration::from_millis(now), now)
        };
        assert_eq!(
            sleeps(&tick(&mut core, MONDAY + 22 * H, 2_000)),
            0,
            "the shot"
        );
        assert_eq!(
            core.headless_wake(secs(3), false).0,
            HeadlessOutcome::AlreadyThere
        );
        report(&mut core, IDLE, 4_000);
        core.post_shot_settle = None;
        for k in 1u8..=9 {
            let at = MONDAY + 22 * H + i64::from(k) * 60_000;
            assert_eq!(sleeps(&tick(&mut core, at, 4_000 + u64::from(k) * MIN)), 0);
        }
    }

    /// A profile upload running at `now_ms` on an idle, settled machine.
    fn uploading() -> CremaCore {
        let mut core = CremaCore::new_with_model(1);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        let _ = core.on_notification(Source::De1State, &IDLE, 1_000);
        let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
        let _ = core.set_desired_profile(
            Some(&blank_profile(&BrewDefaults::default())),
            &CupChanges::default(),
            Duration::from_millis(1_000),
        );
        let _ = core.on_tick(1_600);
        assert!(core.profile_upload_in_progress());
        core
    }

    /// #1027 review 3: a sleep waiting out an upload is bound to its link:
    /// the link dropping drops it, so the reconnect, finding the machine
    /// idle (someone back at it), sends nothing.
    #[test]
    fn a_waiting_sleep_dies_with_its_link() {
        let mut core = uploading();
        assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::NotReady);
        drop_and_return(&mut core, 3_000);
        assert!(core.power_intent().is_none());
        assert_eq!(sleeps(&report(&mut core, IDLE, 4_000)), 0);
    }

    /// #1027 review 3: someone at Crema's screen (opening it, a touch)
    /// drops a pending sleep.
    #[test]
    fn crema_opened_drops_a_waiting_sleep() {
        for kind in [IdleActivity::Foreground, IdleActivity::Touch] {
            let mut core = uploading();
            assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::NotReady);
            core.idle_sleep(IdleSleepInput::Activity { kind }, 2_500);
            assert!(core.power_intent().is_none(), "{kind:?}");
        }
    }

    /// #1027 review 9: the deadline is part of the fence. A sleep waiting out
    /// an upload whose deadline passes is never written, even when the
    /// machine is free right after.
    #[test]
    fn a_sleep_past_its_deadline_is_never_written() {
        let mut core = linked(IDLE);
        core.firmware_lock_override = true;
        assert_eq!(
            core.headless_sleep(secs(2)).0,
            HeadlessOutcome::FirmwareUpdate
        );
        let _ = core.on_tick(2_000 + TTL_MS + 1);
        core.firmware_lock_override = false;
        let out = report(&mut core, [2, 1], 70_000); // a substate change
        assert_eq!(sleeps(&out), 0);
        assert!(core.power_intent().is_none());
        // Inside it, the same sleep goes out on that report.
        let mut core = linked(IDLE);
        core.firmware_lock_override = true;
        let _ = core.headless_sleep(secs(2));
        core.firmware_lock_override = false;
        assert_eq!(sleeps(&report(&mut core, [2, 1], 30_000)), 1);
    }

    /// While an ask stands, the idle sleep waits: a sent Sleep the machine
    /// hasn't shown yet is never doubled by the timer running out.
    #[test]
    fn the_idle_timer_never_doubles_a_standing_sleep() {
        let mut core = linked(IDLE);
        // 29.5 min of quiet, then a widget Sleep the machine never answers.
        assert_eq!(idle_ticks(&mut core, 1_000, 1_000 + 29 * MIN), 0);
        let at = 1_000 + 29 * MIN;
        assert_eq!(
            core.headless_sleep(Duration::from_millis(at)).0,
            HeadlessOutcome::Sent
        );
        assert_eq!(idle_ticks(&mut core, at, at + TTL_MS), 0);
    }

    /// #1027 review 10: a notification's prepared Sleep waits for the
    /// shell's final admission; no tick or report sends a second, unguarded
    /// one ahead of it.
    #[test]
    fn a_prepared_sleep_goes_out_only_through_its_admission() {
        let mut core = linked(IDLE);
        let (outcome, out) = core.prepare_headless_sleep("t1".to_owned(), secs(2));
        assert_eq!(outcome, HeadlessOutcome::Sent);
        assert_eq!(sleeps(&out), 1, "the prepared command");
        let out = core.presence_tick(0, 0, secs(3), 3_000);
        assert_eq!(sleeps(&out), 0, "nothing ahead of the admission");
        assert!(core.accept_headless_sleep("t1", secs(3)));
        assert_eq!(sleeps(&core.presence_tick(0, 0, secs(4), 4_000)), 0);
    }

    /// #1027 review 10: a guarded sleep waiting out a lock never goes out
    /// on its own, so its command can't be queued unguarded; its asker's
    /// admission sends it, prepared, and the status follows it to the end.
    #[test]
    fn a_guarded_sleep_goes_out_only_through_its_askers_admission() {
        let mut core = linked(IDLE);
        core.firmware_lock_override = true;
        let ask = core.prepare_headless_sleep_until("w1".to_owned(), secs(2), None);
        assert_eq!(ask.outcome, HeadlessOutcome::FirmwareUpdate);
        let id = ask.intent.expect("it stands");
        assert_eq!(core.power_status(id), PowerStatus::Waiting);
        core.firmware_lock_override = false;
        assert_eq!(
            sleeps(&report(&mut core, [2, 1], 3_000)),
            0,
            "not on its own"
        );
        assert_eq!(sleeps(&core.presence_tick(0, 0, secs(4), 4_000)), 0);
        let (outcome, out) = core.admit_headless_sleep(id, "w1", secs(5));
        assert_eq!(outcome, HeadlessOutcome::Sent);
        assert_eq!(sleeps(&out), 1);
        assert!(core.accept_headless_sleep("w1", secs(5)));
        assert_eq!(core.power_status(id), PowerStatus::Sent);
        report(&mut core, SLEEP, 6_000);
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(PowerEnd::Answered { sent: true })
        );
        assert_eq!(
            core.admit_headless_sleep(id, "w1", secs(7)).0,
            HeadlessOutcome::AlreadyThere
        );
    }

    /// An admission names its intent: an older ask's admission never sends
    /// the newer one standing in its place.
    #[test]
    fn an_admission_sends_only_its_own_intent() {
        let mut core = linked(IDLE);
        core.firmware_lock_override = true;
        let old = core.headless_sleep_id(secs(2));
        let _ = core.headless_wake_until(secs(3), false, None);
        let new = core.headless_sleep_id(secs(4));
        assert_ne!(old, new);
        core.firmware_lock_override = false;
        let (outcome, out) = core.admit_headless_sleep(old, "t", secs(5));
        assert_eq!(outcome, HeadlessOutcome::Gone);
        assert!(out.commands.is_empty());
        assert_eq!(
            core.admit_headless_sleep(new, "t", secs(5)).0,
            HeadlessOutcome::Sent
        );
    }

    /// How each intent ended, for the window that asked it.
    #[test]
    fn every_way_an_intent_ends_is_told() {
        // Superseded while its prepared command is queued: Keep awake on
        // an idle machine is answered at once, and the queued Sleep is
        // refused at transport entry.
        let mut core = linked(IDLE);
        let sleep = core.prepare_headless_sleep_until("w".to_owned(), secs(2), None);
        assert_eq!(sleep.outcome, HeadlessOutcome::Sent);
        let sleep = sleep.intent.expect("it stands until accepted");
        let wake = core.headless_wake_until(secs(3), false, None);
        assert_eq!(wake.outcome, HeadlessOutcome::AlreadyThere);
        assert!(!core.accept_headless_sleep("w", secs(3)), "never written");
        assert_eq!(
            core.power_status(sleep),
            PowerStatus::Ended(PowerEnd::Superseded)
        );
        assert_eq!(
            core.admit_headless_sleep(sleep, "w", secs(3)).0,
            HeadlessOutcome::Gone
        );
        // Lost with its link, unsent.
        let mut core = uploading();
        let id = core.headless_sleep_id(secs(2));
        drop_and_return(&mut core, 3_000);
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(PowerEnd::LinkLost)
        );
        // Someone at the screen.
        let mut core = uploading();
        let id = core.headless_sleep_id(secs(2));
        core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            2_500,
        );
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(PowerEnd::Attended)
        );
        // Run out.
        let mut core = uploading();
        let id = core.headless_sleep_id(secs(2));
        let _ = core.on_tick(2_000 + TTL_MS + 1);
        let _ = core.idle_sleep(IdleSleepInput::Tick, 2_000 + TTL_MS + 1);
        assert_eq!(core.power_status(id), PowerStatus::Ended(PowerEnd::Expired));
        // Withdrawn; another's id leaves it alone, an older ask the same
        // way included (#1027b review 9); a mirror withdraws nothing.
        let mut core = uploading();
        let old = core.headless_sleep_id(secs(2));
        let id = core.headless_sleep_id(secs(2));
        assert_ne!(old, id, "one id per ask");
        assert_eq!(
            core.power_status(old),
            PowerStatus::Ended(PowerEnd::Superseded)
        );
        core.cancel_power(old);
        core.cancel_power(id + 1);
        assert_eq!(core.power_status(id), PowerStatus::Waiting);
        core.set_read_only(true);
        core.cancel_power(id);
        assert_eq!(core.power_status(id), PowerStatus::Waiting);
        core.set_read_only(false);
        core.cancel_power(id);
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(PowerEnd::Cancelled)
        );
        assert_eq!(core.power_status(id + 7), PowerStatus::Unknown);
    }

    /// A window's own deadline: a wake asked with the link down stands for
    /// the window's connect time, not the default minute, and none after.
    #[test]
    fn an_ask_stands_until_its_askers_deadline() {
        for (back_ms, wakes_expected) in [(5 * MIN, 1), (11 * MIN, 0)] {
            let mut core = linked(SLEEP);
            let _ = core.de1_link_lost();
            core.idle_sleep(IdleSleepInput::Link { ready: false }, 2_000);
            let until = Duration::from_millis(2_000 + 10 * MIN);
            let ask = core.headless_wake_until(secs(2), true, Some(until));
            assert_eq!(ask.outcome, HeadlessOutcome::NotReady);
            let _ = core.on_tick(back_ms);
            core.idle_sleep(IdleSleepInput::Link { ready: true }, back_ms);
            let out = report(&mut core, SLEEP, back_ms);
            assert_eq!(wakes(&out), wakes_expected, "back at {back_ms}");
        }
    }

    /// A sent Sleep is never sent again: lost with its link, it is dropped,
    /// so a reconnect finding the machine idle (woken at its button during
    /// the drop) gets no Sleep. A wake keeps its one resend.
    #[test]
    fn a_sleep_lost_with_its_link_is_never_resent() {
        let mut core = linked(IDLE);
        assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::Sent);
        drop_and_return(&mut core, 3_000);
        assert!(core.power_intent().is_none());
        assert_eq!(sleeps(&report(&mut core, IDLE, 4_000)), 0);
        assert_eq!(idle_ticks(&mut core, 5_000, 5_000 + 2 * MIN), 0);
    }

    /// A read-only mirror never touches the intent: its asks are refused,
    /// and its activity, schedule edits and link changes leave the
    /// authority's intent as it was.
    #[test]
    fn a_mirror_never_touches_the_intent() {
        let mut core = uploading();
        assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::NotReady);
        let before = core.power_intent();
        core.set_read_only(true);
        assert_eq!(
            core.headless_wake(secs(2), true).0,
            HeadlessOutcome::ReadOnly
        );
        core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            2_500,
        );
        let _ = core.de1_link_lost();
        assert_eq!(core.power_intent(), before);
    }

    /// #1027b review 5: a newer intent behind a command the other way still
    /// on its way waits for that command's own effect. A substate change
    /// answers nothing; the effect's report answers or admits it; a command
    /// that never shows is waited out for [`super::POWER_EFFECT_WAIT`] only.
    #[test]
    fn a_newer_intent_waits_for_the_older_commands_effect() {
        const IDLE_HEATING: [u8; 2] = [2, 1];
        const SLEEP_HEATING: [u8; 2] = [0, 1];
        // A wake behind a sleep.
        let mut core = linked(IDLE);
        assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::Sent);
        let wake = core.headless_wake_until(secs(3), false, None);
        assert_eq!(wake.outcome, HeadlessOutcome::NotReady);
        let wake = wake.intent.expect("it stands");
        let out = report(&mut core, IDLE_HEATING, 3_500);
        assert_eq!(wakes(&out), 0);
        assert_eq!(
            core.power_status(wake),
            PowerStatus::Waiting,
            "a substate change answers nothing"
        );
        let out = report(&mut core, GOING_TO_SLEEP, 4_000);
        assert_eq!(wakes(&out), 1, "woken once the sleep landed");
        // A sleep behind a wake.
        let mut core = linked(SLEEP);
        assert_eq!(core.headless_wake(secs(2), false).0, HeadlessOutcome::Sent);
        let sleep = core
            .ask_headless_sleep_until(secs(3), None)
            .intent
            .expect("it stands");
        let _ = report(&mut core, SLEEP_HEATING, 3_500);
        assert_eq!(core.power_status(sleep), PowerStatus::Waiting);
        assert_eq!(
            core.admit_headless_sleep(sleep, "t", secs(3)).0,
            HeadlessOutcome::NotReady,
            "the wake is still on its way"
        );
        let _ = report(&mut core, IDLE, 4_000);
        let (outcome, out) = core.admit_headless_sleep(sleep, "t", secs(4));
        assert_eq!(
            outcome,
            HeadlessOutcome::Sent,
            "admitted once the wake landed"
        );
        assert_eq!(sleeps(&out), 1);
        // A sleep that never shows: the wake behind it waits it out, then
        // finds the machine awake.
        let mut core = linked(IDLE);
        assert_eq!(core.headless_sleep(secs(2)).0, HeadlessOutcome::Sent);
        let wake = core
            .headless_wake_until(secs(3), false, None)
            .intent
            .expect("it stands");
        let _ = core.on_tick(11_999);
        assert_eq!(core.power_status(wake), PowerStatus::Waiting);
        let out = core.on_tick(12_001);
        assert_eq!(wakes(&out), 0);
        assert_eq!(
            core.power_status(wake),
            PowerStatus::Ended(PowerEnd::Answered { sent: false })
        );
    }

    /// #1027b review 2-4: a preparation belongs to the intent it was made
    /// for and ends with it, so it never blocks the next intent nor goes
    /// out as it; and the transport's final admission reruns the fence,
    /// deadline included.
    #[test]
    fn a_preparation_dies_with_its_intent() {
        // Withdrawn while queued (Crema opened): the next sleep prepares
        // its own, and the old token never sends it.
        let mut core = linked(IDLE);
        let a = core.prepare_headless_sleep_until("a".to_owned(), secs(2), None);
        assert_eq!(a.outcome, HeadlessOutcome::Sent);
        core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            2_500,
        );
        let b = core.prepare_headless_sleep_until("b".to_owned(), secs(3), None);
        assert_eq!(b.outcome, HeadlessOutcome::Sent, "not blocked by a's");
        assert!(!core.accept_headless_sleep("a", secs(3)), "a's is gone");
        assert!(core.accept_headless_sleep("b", secs(3)));
        // Replaced the same way: the older token never sends the newer ask.
        let mut core = linked(IDLE);
        let a = core.prepare_headless_sleep_until("a".to_owned(), secs(2), None);
        assert_eq!(a.outcome, HeadlessOutcome::Sent);
        let b = core
            .ask_headless_sleep_until(secs(3), None)
            .intent
            .expect("it stands");
        assert!(!core.accept_headless_sleep("a", secs(3)));
        assert_eq!(core.power_status(b), PowerStatus::Waiting);
        // Past its deadline at transport entry: refused, and it ends.
        let mut core = linked(IDLE);
        let a = core.prepare_headless_sleep_until("a".to_owned(), secs(2), Some(secs(5)));
        assert_eq!(a.outcome, HeadlessOutcome::Sent);
        assert!(!core.accept_headless_sleep("a", secs(6)));
        assert_eq!(
            core.power_status(a.intent.expect("it stood")),
            PowerStatus::Ended(PowerEnd::Expired)
        );
    }

    /// #1027b review 6: the idle timer's Sleep is an intent, sent once; a
    /// newer wake ends it, and nothing of it is retried afterwards.
    #[test]
    fn the_idle_timers_sleep_is_an_intent_never_retried() {
        let mut core = linked(IDLE);
        let due = 1_000 + 30 * MIN;
        assert_eq!(idle_ticks(&mut core, 1_000, due), 0);
        let out = core.idle_sleep(IdleSleepInput::Tick, due);
        assert_eq!(sleeps(&out), 1);
        assert!(out.events.contains(&crate::Event::IdleSleepRequested));
        let id = core.power_intent().expect("the timer's").id;
        assert_eq!(core.power_status(id), PowerStatus::Sent);
        // Lost: the machine stays idle. The user's wake supersedes it.
        let _ = core.on_tick(due + 1_000);
        let wake = core.headless_wake_until(Duration::from_millis(due + 1_000), false, None);
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(PowerEnd::Superseded)
        );
        assert_ne!(wake.outcome, HeadlessOutcome::Sent);
        // No retry of the old Sleep, before or after the wake is answered.
        assert_eq!(idle_ticks(&mut core, due + 30_000, due + 29 * MIN), 0);
    }

    /// #1027b review 8: a sleep asked on a ready link with no state report
    /// yet binds to that link, and dies with it.
    #[test]
    fn an_ask_binds_to_the_ready_link_before_its_report() {
        let mut core = CremaCore::new();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
        let id = core
            .ask_headless_sleep_until(secs(1), None)
            .intent
            .expect("it stands");
        drop_and_return(&mut core, 2_000);
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(PowerEnd::LinkLost)
        );
        let out = report(&mut core, IDLE, 3_000);
        assert_eq!(sleeps(&out), 0);
    }

    /// Already so since #1031, pinned for #1029 (1027-10): with transport
    /// admission on, the idle timer's own
    /// Sleep is prepared like any other, and refused at transport entry once
    /// a shot started, or someone touched the screen, while it was queued.
    #[test]
    fn a_queued_idle_sleep_is_checked_again_at_transport() {
        let due = 1_000 + 30 * MIN;
        for (change, accepted) in [("none", true), ("shot", false), ("touch", false)] {
            let mut core = linked(IDLE);
            core.set_transport_admission(true);
            assert_eq!(idle_ticks(&mut core, 1_000, due), 0);
            let _ = core.on_tick(due);
            let out = core.idle_sleep(IdleSleepInput::Tick, due);
            assert_eq!(sleeps(&out), 1);
            let token = out.admission().expect("prepared");
            match change {
                "shot" => {
                    report(&mut core, ESPRESSO, due + 500);
                }
                "touch" => {
                    core.idle_sleep(
                        IdleSleepInput::Activity {
                            kind: IdleActivity::Touch,
                        },
                        due + 500,
                    );
                }
                _ => {}
            }
            let at = Duration::from_millis(due + 1_000);
            assert_eq!(core.accept_power(&token, at), accepted, "{change}");
        }
    }

    /// #1029 (1027-5): a Wake asked while a Sleep is on its way waits for
    /// the Sleep's report. The link dropping first keeps it: the reconnect
    /// finds the machine asleep and wakes it, or awake (the Sleep was the one
    /// lost) and sends nothing. Past its deadline it is gone.
    #[test]
    fn a_wake_waiting_on_a_sleep_survives_the_link() {
        for (found, back_ms, expected) in [(SLEEP, 4_000, 1), (IDLE, 4_000, 0), (SLEEP, 70_000, 0)]
        {
            let mut core = linked(IDLE);
            assert_eq!(core.headless_sleep(secs(1)).0, HeadlessOutcome::Sent);
            let ask = core.headless_wake_until(secs(2), false, None);
            assert_eq!(ask.outcome, HeadlessOutcome::NotReady);
            drop_and_return(&mut core, 3_000);
            let id = ask.intent.expect("it stands");
            assert_eq!(core.power_status(id), PowerStatus::Waiting);
            let _ = core.on_tick(back_ms);
            let out = report(&mut core, found, back_ms);
            assert_eq!(wakes(&out), expected, "{found:?} at {back_ms}");
            assert_eq!(sleeps(&out), 0);
            // Once: the report that follows sends no second one.
            assert_eq!(wakes(&report(&mut core, [0, 1], back_ms + 500)), 0);
        }
    }

    /// An ask with no link yet is for the paired DE1: forgetting it, or
    /// linking to another, ends the ask, wake or sleep, whoever made it. The
    /// first pairing, and the same DE1 again, end nothing.
    #[test]
    fn an_ask_never_outlives_its_paired_machine() {
        for sleep in [false, true] {
            for (paired, forget, to, stands) in [
                (HOME, false, HOME, true),
                ("", false, HOME, true),
                (HOME, false, OTHER, false),
                (HOME, true, OTHER, false),
                (HOME, true, HOME, false),
            ] {
                let label = format!("sleep={sleep} {paired:?} forget={forget} to {to:?}");
                let mut core = CremaCore::new();
                core.set_remembered_de1(paired);
                let until = Some(secs(600));
                if sleep {
                    let _ = core.headless_sleep_until(secs(1), until);
                } else {
                    let _ = core.headless_wake_until(secs(1), true, until);
                }
                let id = core.power_intent().expect("it stands").id;
                if forget {
                    assert!(core.set_remembered_de1(""), "{label}");
                }
                assert_eq!(core.set_de1_link_id(to), !stands && !forget, "{label}");
                core.idle_sleep(IdleSleepInput::Link { ready: true }, 2_000);
                let out = report(&mut core, if sleep { IDLE } else { SLEEP }, 3_000);
                assert_eq!(wakes(&out) + sleeps(&out), usize::from(stands), "{label}");
                if !stands {
                    let end = PowerStatus::Ended(PowerEnd::LinkLost);
                    assert_eq!(core.power_status(id), end, "{label}");
                }
            }
        }
    }

    /// A wake kept across a drop is for the DE1 it was asked of: the next
    /// link to another one, or to one the shell didn't name, ends it, waiting
    /// or sent. So does a drop from a link that was never named.
    #[test]
    fn a_kept_wake_never_goes_to_another_machine() {
        for waiting in [true, false] {
            for (from, to, expected) in [
                (HOME, HOME, 1),
                (HOME, OTHER, 0),
                (HOME, "", 0),
                ("", HOME, 0),
                ("", "", 0),
            ] {
                let mut core = linked(if waiting { IDLE } else { SLEEP });
                core.set_de1_link_id(from);
                if waiting {
                    assert_eq!(core.headless_sleep(secs(1)).0, HeadlessOutcome::Sent);
                }
                let id = core
                    .headless_wake_until(secs(2), false, None)
                    .intent
                    .expect("it stands");
                drop_and_link(&mut core, 3_000, to);
                let out = report(&mut core, SLEEP, 4_000);
                let label = format!("waiting={waiting} {from:?} to {to:?}");
                assert_eq!(wakes(&out), expected, "{label}");
                if expected == 0 {
                    let end = PowerStatus::Ended(PowerEnd::LinkLost);
                    assert_eq!(core.power_status(id), end, "{label}");
                    // Back home later: it is gone.
                    drop_and_link(&mut core, 5_000, HOME);
                    assert_eq!(wakes(&report(&mut core, SLEEP, 6_000)), 0, "{label}");
                }
            }
        }
        // Another DE1's link that drops before its first report ends it too,
        // whichever comes next.
        for next in [HOME, OTHER] {
            let mut core = linked(SLEEP);
            core.set_de1_link_id(HOME);
            assert_eq!(wakes(&core.headless_wake(secs(2), false).1), 1);
            drop_and_link(&mut core, 3_000, OTHER);
            drop_and_link(&mut core, 4_000, next);
            assert_eq!(wakes(&report(&mut core, SLEEP, 5_000)), 0, "{next}");
        }
        // A link the shell says nothing of isn't taken for the last one.
        let mut core = linked(SLEEP);
        core.set_de1_link_id(HOME);
        assert_eq!(wakes(&core.headless_wake(secs(2), false).1), 1);
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 3_000);
        assert_eq!(wakes(&report(&mut core, SLEEP, 3_000)), 0);
        // An ended one leaves nothing on the next ask, of another DE1.
        let mut core = linked(SLEEP);
        core.set_de1_link_id(HOME);
        let id = core.headless_wake_until(secs(2), false, None).intent;
        drop_and_link(&mut core, 3_000, OTHER);
        core.cancel_power(id.expect("it stands"));
        assert_eq!(report(&mut core, SLEEP, 4_000).state_requests().len(), 0);
        assert_eq!(wakes(&core.headless_wake(secs(5), false).1), 1);
        drop_and_link(&mut core, 6_000, OTHER);
        assert_eq!(wakes(&report(&mut core, SLEEP, 7_000)), 1);
    }

    /// Already so before #1029, pinned here because a wake can now be kept
    /// without having gone out: a wake that went out on two links is dropped
    /// with the second.
    #[test]
    fn a_wake_sent_twice_is_not_sent_on_a_third_link() {
        let mut core = linked(SLEEP);
        assert_eq!(wakes(&core.headless_wake(secs(2), false).1), 1);
        drop_and_return(&mut core, 3_000);
        assert_eq!(wakes(&report(&mut core, SLEEP, 4_000)), 1);
        drop_and_return(&mut core, 5_000);
        assert_eq!(wakes(&report(&mut core, SLEEP, 6_000)), 0);
        assert!(core.power_intent().is_none());
    }
}
