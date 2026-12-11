//! The one wake / sleep intent (#1026 and #1027 reviews): what Crema last
//! asked of the machine's power, from any source, until the machine shows it.
//!
//! Every wake or sleep Crema asks for by itself or for the user goes through
//! [`PowerIntent`]: the power button and a notification or widget
//! ([`PowerSource::User`]), a headless window's wake nobody watches
//! ([`PowerSource::Unattended`]), and a schedule occurrence
//! ([`PowerSource::Schedule`]). One path runs them all:
//!
//! - **Supersede** ([`CremaCore::ask_power`]): at most one intent stands, and
//!   a newer ask replaces it whatever its source. It is recorded at the
//!   moment of the ask, with the link down too, so an older one can never go
//!   out after it (#1027 review 4). The same direction again keeps what
//!   already went out for it, so two asks inside one round trip write once.
//! - **Resolve** ([`CremaCore::settle_power`]): only what the machine reports
//!   settles it. Asleep answers a sleep and awake a wake, whoever sent it
//!   (#1026 review 2), and the machine leaving the other way by another
//!   hand (a flow started under a sleep, a sleep under a wake) drops it.
//!   While a command for an older intent may still be on its way, the next
//!   report is that command's: it can answer the new intent but never
//!   overrule it, so a Sleep reversed into a Wake waits for the Sleep's
//!   report and then wakes the machine.
//! - **Admit** ([`CremaCore::admit_power`]): one fence just before any wake
//!   or sleep command goes out, on every ask, tick and state report: the
//!   intent is still current and inside its deadline, the link is ready with
//!   the machine's state seen on it, no other state write is contended
//!   ([`CremaCore::state_write_contended`]), no headless write waits for its
//!   report, no firmware flash holds the DE1, and the machine is where the
//!   command makes sense (asleep for a wake; idle with nothing in progress
//!   for a sleep). One write per link: on the link it went out on, the
//!   machine's report is the answer; a wake lost with its link goes out once
//!   more on the next, within the deadline, to a machine seen asleep there
//!   (#1026 review 3). A sleep never goes out twice: lost with its link, it
//!   is dropped, so it can't undo a wake at the machine's button.
//!
//! An intent binds to the link it was asked on (or, asked with no link, to
//! the next one): that link dropping drops it unless its write went out and
//! may be the one lost (#1027 review 3). Someone at Crema's screen drops a
//! pending sleep: presence vetoes sleeping the machine, as it restarts the
//! idle countdown. While an intent stands, the idle-sleep countdown is
//! pinned, so the timer never doubles a sleep or undoes a wake: this
//! replaces the idle policy's own "app sleep" flag, whose stale retry slept
//! a machine woken right after (#1026 review 4, #1027 review 1). A read-only
//! mirror never touches the intent.

use std::time::Duration;

use de1_protocol::MachineState;

use crate::headless::HeadlessOutcome;
use crate::machine_requests::Initiator;
use crate::schedule::SCHED_IDLE_MIN_FIRMWARE;
use crate::{CoreOutput, CremaCore, Event};

/// The most times one wake's command goes out: once, and once more on a
/// later link if the first was lost with its link before the machine showed
/// it (#1026 review 3). A sleep goes out once.
pub(crate) const POWER_MAX_SENDS: u8 = 2;

/// How long a user's ask stands with no deadline of its own: long enough for
/// a reconnect or the end of an upload's guard, short enough that a sleep
/// asked minutes ago never lands on a machine someone has gone back to.
pub(crate) const POWER_ASK_TTL: Duration = Duration::from_secs(60);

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
}

/// When an intent runs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerDeadline {
    /// On the core's clock.
    Core(Duration),
    /// On the local wall clock (a schedule's grace: a laptop that slept
    /// through it must not wake the machine late). Checked only where the
    /// local time is known, the tick; nothing goes out where it can't be.
    Local(i64),
}

/// See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PowerIntent {
    pub(crate) action: PowerAction,
    pub(crate) source: PowerSource,
    deadline: PowerDeadline,
    /// The link generation it binds to; `None`: the next link.
    link: Option<u32>,
    /// A command for an older intent may still be on its way: the next
    /// report is its answer, not this intent's overruling.
    await_report: bool,
    /// The link generation its command last went out on.
    sent_on: Option<u32>,
    /// How many times its command went out.
    sends: u8,
}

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
            Self::Gone => HeadlessOutcome::NotReady,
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

impl CremaCore {
    /// The intent standing, if any.
    pub(crate) fn power_intent(&self) -> Option<PowerIntent> {
        self.power_intent
    }

    /// The ready link's generation, with the machine's state seen on it.
    fn ready_link(&self) -> Option<u32> {
        (self.link.state_seen && self.idle_sleep.link_ready()).then_some(self.link.generation)
    }

    /// Record a new intent, superseding whatever stood (see the module
    /// docs). `false`, recording nothing, on a read-only mirror.
    pub(crate) fn ask_power(
        &mut self,
        action: PowerAction,
        source: PowerSource,
        deadline: PowerDeadline,
    ) -> bool {
        if self.read_only {
            return false;
        }
        let prev = self.power_intent.take();
        let in_flight = self.link.headless_written || prev.is_some_and(|p| p.sent_on.is_some());
        let mut next = PowerIntent {
            action,
            source,
            deadline,
            link: self.ready_link(),
            await_report: in_flight,
            sent_on: None,
            sends: 0,
        };
        if let Some(p) = prev.filter(|p| p.action == action) {
            // The same direction again: what already went out for it counts.
            next.link = p.link.or(next.link);
            next.await_report = p.await_report;
            next.sent_on = p.sent_on;
            next.sends = p.sends;
        }
        self.power_intent = Some(next);
        true
    }

    /// A user's wake or sleep that went out another way (the power button's
    /// request): it supersedes, and counts as sent on this link.
    pub(crate) fn note_power_sent(&mut self, action: PowerAction) {
        let deadline = PowerDeadline::Core(self.clock + POWER_ASK_TTL);
        if self.ask_power(action, PowerSource::User, deadline)
            && let Some(link) = self.ready_link()
        {
            self.mark_power_sent(link);
        }
    }

    fn mark_power_sent(&mut self, link: u32) {
        if let Some(intent) = self.power_intent.as_mut() {
            intent.link = Some(link);
            intent.sent_on = Some(link);
            intent.sends = intent.sends.saturating_add(1);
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
        let Some(mut intent) = self.power_intent else {
            return false;
        };
        let mut may_overrule = true;
        if report {
            intent.link.get_or_insert(self.link.generation);
            if intent.await_report {
                intent.await_report = false;
                may_overrule = false;
            }
        } else if intent.await_report {
            return false;
        }
        self.power_intent = Some(intent);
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
        self.power_intent = None;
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

    /// The fence (see the module docs): write the intent's command if it is
    /// admitted now. `local_ms`: the local wall clock where known (the
    /// tick). `prepare`: a notification's token, binding the command to the
    /// shell's final admission at transport entry
    /// ([`accept_power_prepared`](Self::accept_power_prepared)) instead of
    /// accounting it here; only for the call that asks.
    pub(crate) fn admit_power(
        &mut self,
        local_ms: Option<i64>,
        prepare: Option<&str>,
        out: &mut CoreOutput,
    ) -> Admit {
        if self.read_only {
            return Admit::Wait(HeadlessOutcome::ReadOnly);
        }
        self.power_expire(local_ms);
        let Some(intent) = self.power_intent else {
            return Admit::Gone;
        };
        // A deadline this call can't check (local time unknown off the
        // tick) admits nothing now.
        if matches!(intent.deadline, PowerDeadline::Local(_)) && local_ms.is_none() {
            return Admit::Wait(HeadlessOutcome::NotReady);
        }
        let (Some(link), Some(state)) = (self.ready_link(), self.last_state.map(|i| i.state))
        else {
            return Admit::Wait(HeadlessOutcome::NotReady);
        };
        if self.firmware_locks_writes() {
            return Admit::Wait(HeadlessOutcome::FirmwareUpdate);
        }
        if self.settle_power(None, state, false) {
            return Admit::Answered;
        }
        let Some(intent) = self.power_intent else {
            return Admit::Gone;
        };
        if intent.await_report
            || intent.sent_on == Some(link)
            || self.link.headless_written
            || self.state_prepared()
        {
            return Admit::Wait(HeadlessOutcome::NotReady);
        }
        if self.state_write_contended() {
            // Only a profile upload's guard: soon. Anything else: busy.
            let only_guard = self.session.is_none()
                && !self.shot_starting()
                && !self.state_request_outstanding()
                && !self.request_held();
            return Admit::Wait(if only_guard {
                HeadlessOutcome::NotReady
            } else {
                HeadlessOutcome::Busy
            });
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
            // An idle machine with nothing in progress only: a flow, a
            // cycle, or a refill Sleep would latch behind waits.
            PowerAction::Sleep => {
                if !matches!(state, MachineState::Idle | MachineState::SchedIdle)
                    || self.idle_sleep_busy()
                    || self.sleep_blocked()
                {
                    return Admit::Wait(HeadlessOutcome::Busy);
                }
                MachineState::Sleep
            }
        };
        if let Some(token) = prepare.filter(|_| target == MachineState::Sleep) {
            return if self.prepare_guarded_state(target, token.to_owned(), out) {
                Admit::Sent
            } else {
                Admit::Wait(HeadlessOutcome::Busy)
            };
        }
        if !self.request_state(target, Initiator::Core, out) {
            return Admit::Wait(HeadlessOutcome::Busy);
        }
        self.power_sent(link, out);
        Admit::Sent
    }

    /// Drop the intent once its deadline has passed, as far as it can be
    /// checked: a local deadline only with `local_ms`.
    pub(crate) fn power_expire(&mut self, local_ms: Option<i64>) {
        if self.read_only {
            return;
        }
        let clock = self.clock;
        self.power_intent = self.power_intent.filter(|i| match i.deadline {
            PowerDeadline::Core(until) => clock <= until,
            PowerDeadline::Local(until) => local_ms.is_none_or(|local| local <= until),
        });
    }

    /// The intent's command went out on `link`.
    fn power_sent(&mut self, link: u32, out: &mut CoreOutput) {
        self.link.headless_written = true;
        self.mark_power_sent(link);
        let Some(intent) = self.power_intent else {
            return;
        };
        match (intent.action, intent.source) {
            (PowerAction::Wake, PowerSource::Schedule { .. }) => {
                out.events.push(Event::ScheduleWoke)
            }
            (PowerAction::Sleep, PowerSource::Schedule { .. }) => {
                out.events.push(Event::ScheduleSlept);
            }
            _ => {}
        }
        // Nobody may come (X36, B1-sleep): with Sleep after = Never, an
        // unattended wake still sleeps after the cap.
        if intent.action == PowerAction::Wake && intent.source != PowerSource::User {
            self.idle_sleep.note_unattended_wake();
        }
    }

    /// The shell's final admission for a prepared Sleep (`token`), at
    /// transport entry: still the current intent, the prepared command
    /// still standing, and the fence still open. Accounts the write.
    pub(crate) fn accept_power_prepared(&mut self, token: &str) -> bool {
        let current = self
            .power_intent
            .is_some_and(|i| i.action == PowerAction::Sleep && i.sent_on.is_none());
        let state = self.last_state.map(|i| i.state);
        let Some(link) = self.ready_link() else {
            return false;
        };
        if !current
            || !self.take_prepared_state(MachineState::Sleep, token)
            || !self.quiet_dispatch_ready()
            || !matches!(state, Some(MachineState::Idle | MachineState::SchedIdle))
            || self.idle_sleep_busy()
            || self.sleep_blocked()
        {
            return false;
        }
        self.note_state_written(MachineState::Sleep);
        let mut out = CoreOutput::default();
        self.power_sent(link, &mut out);
        true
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

    /// The link is going: an intent bound to it is dropped, unless it is a
    /// wake whose command went out on it and may be the one lost, which
    /// waits for the next link (once), going out only to a machine seen
    /// asleep there. A sleep is never sent again: one that went out unseen
    /// could undo a wake at the machine's button during the drop (decaid
    /// wakes only a machine it sees asleep, and never resends a sleep).
    /// Call before the generation moves on.
    pub(crate) fn power_link_lost(&mut self) {
        if self.read_only {
            return;
        }
        let link = self.link.generation;
        self.power_intent = self.power_intent.and_then(|mut intent| {
            if intent.link != Some(link) {
                return Some(intent);
            }
            if intent.action == PowerAction::Wake
                && intent.sent_on == Some(link)
                && intent.sends < POWER_MAX_SENDS
            {
                intent.link = None;
                intent.await_report = false;
                return Some(intent);
            }
            None
        });
    }

    /// Someone is at Crema's screen: a pending sleep is dropped.
    pub(crate) fn power_attended(&mut self) {
        if !self.read_only
            && self
                .power_intent
                .is_some_and(|i| i.action == PowerAction::Sleep)
        {
            self.power_intent = None;
        }
    }

    /// A schedule edit: a schedule intent stands only while `keep` holds
    /// for its occurrence.
    pub(crate) fn power_schedule_edited(&mut self, keep: impl Fn(PowerAction, i64) -> bool) {
        if self.read_only {
            return;
        }
        self.power_intent = self.power_intent.filter(|i| match i.source {
            PowerSource::Schedule { occurrence_ms } => keep(i.action, occurrence_ms),
            _ => true,
        });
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

    use crate::headless::HeadlessOutcome;
    use crate::{CoreOutput, CremaCore, Source};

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

    fn drop_and_return(core: &mut CremaCore, at_ms: u64) {
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, at_ms);
        let _ = core.on_tick(at_ms);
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
}
