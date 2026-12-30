//! The one-way wake and sleep of a headless window (session-holder deep dive
//! §7.3; #821's design check): Crema woke with no screen, nobody is
//! watching, so each call does only the one thing it names, and only when
//! that is plainly safe.
//!
//! - [`CremaCore::headless_wake`] writes a wake only to a machine whose last
//!   reported state on this link is Sleep or GoingToSleep. An awake machine
//!   gets no write at all, so an unattended wake can never stop a shot,
//!   steam or a maintenance cycle the way Stop's Idle would.
//! - [`CremaCore::headless_sleep`] writes Sleep only to a resting machine
//!   (Idle, SchedIdle, or a Refill the firmware sleeps from directly) with
//!   nothing in progress: no shot starting, no shot session, nothing
//!   pouring, no maintenance cycle and no refill Sleep would latch behind.
//!
//! Each call is an ask: it becomes the core's one power intent
//! ([`crate::power`]), superseding whatever stood (a scheduled wake, an
//! earlier tap the other way), and goes out at once if the fence admits it.
//! Otherwise it waits, within [`POWER_ASK_TTL`], for the link to be ready
//! and its first state report, for an earlier write the other way to show
//! its effect (two triggers inside that round trip write once; the last
//! one's direction wins), for a profile upload and its guard, and the core sends it itself
//! on the report or tick that admits it ([`HeadlessOutcome::NotReady`] and
//! [`HeadlessOutcome::Busy`] say why it waits). It refuses while a firmware
//! flash holds the DE1, and never acts on a read-only mirror. They write as
//! the core's own requests ([`Initiator::Core`](crate::machine_requests::Initiator)):
//! nothing bounces a running flow, and unlike the power button's path
//! (`request_machine_state`) neither cancels a pending start. Only what the
//! machine reports settles an ask, and while it stands the idle-sleep timer
//! waits, so it never doubles a sleep or undoes a wake. The timer starts a
//! new episode when the machine reports it woke, so "Sleep after" runs from
//! the wake (X36). An unattended wake with "Sleep after" set to Never
//! sleeps after
//! [`UNATTENDED_SLEEP_CAP_MIN`](de1_domain::idle_sleep::UNATTENDED_SLEEP_CAP_MIN)
//! instead of never (X36), and [`CremaCore::idle_sleep_due_ms`] says when
//! the timer will sleep it.
//!
//! The wake goes to Idle, not the schedule's SchedIdle: it is the user's,
//! and every Wake button's is the same one
//! ([`CremaCore::request_wake`], #1301).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::power::{POWER_ASK_TTL, PowerAction, PowerDeadline, PowerEnd, PowerSource, PowerStatus};
use crate::{CoreOutput, CremaCore};

/// What a [`CremaCore::headless_wake`] or [`CremaCore::headless_sleep`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeadlessOutcome {
    /// The write went out.
    Sent,
    /// Nothing to do: the machine is already awake (for a wake) or already
    /// asleep (for a sleep). No write.
    AlreadyThere,
    /// Waiting, as the core's intent: no ready link yet, no state reported
    /// on it yet, a write still waiting for the report after it, or (a
    /// sleep only) a profile upload or its guard in the way. The core sends
    /// it itself once it can, within its deadline.
    NotReady,
    /// A firmware flash holds the DE1 (the ask waits it out, within its
    /// deadline).
    FirmwareUpdate,
    /// Waiting, as the core's intent: the machine is doing something a
    /// sleep would interrupt (a sleep only), or a shot or a state request is
    /// on its way.
    Busy,
    /// A read-only mirror never writes to the machine.
    ReadOnly,
    /// The ask is no longer current (answered, replaced, dropped or run
    /// out): see [`CremaCore::power_status`].
    Gone,
}

/// One headless ask's answer, with the intent it became.
#[derive(Debug)]
pub struct HeadlessAnswer {
    pub outcome: HeadlessOutcome,
    /// The intent's id for [`CremaCore::power_status`]; `None` when nothing
    /// was recorded (a read-only mirror) or it was answered at once.
    pub intent: Option<u32>,
    pub out: CoreOutput,
}

impl HeadlessAnswer {
    fn pair(self) -> (HeadlessOutcome, CoreOutput) {
        (self.outcome, self.out)
    }
}

impl CremaCore {
    /// Wake a sleeping DE1, one way, at the core's `now`: see the module
    /// docs. `unattended`: nobody is watching (no Crema screen in front),
    /// so with "Sleep after" set to Never this wake sleeps after
    /// [`UNATTENDED_SLEEP_CAP_MIN`](de1_domain::idle_sleep::UNATTENDED_SLEEP_CAP_MIN) (X36).
    pub fn headless_wake(
        &mut self,
        now: Duration,
        unattended: bool,
    ) -> (HeadlessOutcome, CoreOutput) {
        self.headless_wake_until(now, unattended, None).pair()
    }

    /// [`headless_wake`](Self::headless_wake) standing until the core's
    /// `until` (default [`POWER_ASK_TTL`] from `now`): a headless window's
    /// own deadline.
    pub fn headless_wake_until(
        &mut self,
        now: Duration,
        unattended: bool,
        until: Option<Duration>,
    ) -> HeadlessAnswer {
        let source = if unattended {
            PowerSource::Unattended
        } else {
            PowerSource::User
        };
        self.headless_ask(now, PowerAction::Wake, source, false, None, until)
    }

    /// A user's Wake, whatever button, screen or device it comes from
    /// (#1301): the one-way wake, attended. It is written only to a DE1
    /// still asleep at the write, else nothing goes out and nothing is
    /// stopped: Stop's Idle ([`CremaCore::request_machine_state`]) is never
    /// a Wake. It waits as any ask does, and a Stop, a sleep or a start
    /// after it drops it
    /// ([`drop_attended_wake`](Self::drop_attended_wake)). Refused while a
    /// firmware flash holds the DE1, as every user request is.
    pub fn request_wake(&mut self) -> HeadlessAnswer {
        if let Some(out) = self.refuse_if_firmware_locked("request_wake") {
            return HeadlessAnswer {
                outcome: HeadlessOutcome::FirmwareUpdate,
                intent: None,
                out,
            };
        }
        self.idle_sleep.note_activity();
        self.forget_lost_power();
        let mut answer = self.headless_wake_until(self.clock, false, None);
        if let Some(id) = answer.intent {
            self.note_wake_tapped(id);
        }
        self.tell_wake_pending(&mut answer.out);
        self.emit_wake(&mut answer.out);
        answer
    }

    /// Put an idle DE1 to sleep, one way, at the core's `now`: see the
    /// module docs. Unguarded: the core sends it itself once admitted.
    pub fn headless_sleep(&mut self, now: Duration) -> (HeadlessOutcome, CoreOutput) {
        self.headless_sleep_until(now, None).pair()
    }

    /// [`headless_sleep`](Self::headless_sleep) standing until the core's
    /// `until` (default [`POWER_ASK_TTL`] from `now`), with the intent it
    /// became, so its asker can withdraw it ([`CremaCore::cancel_power`]).
    pub fn headless_sleep_until(
        &mut self,
        now: Duration,
        until: Option<Duration>,
    ) -> HeadlessAnswer {
        self.headless_ask(
            now,
            PowerAction::Sleep,
            PowerSource::User,
            false,
            None,
            until,
        )
    }

    /// Ask a guarded one-way sleep standing until the core's `until`
    /// (default [`POWER_ASK_TTL`] from `now`), writing nothing: it goes out
    /// only through its asker's
    /// [`admit_headless_sleep`](Self::admit_headless_sleep), so a shell that
    /// must authorize it (a notification's receipt, #1027b review 1) asks
    /// at once and authorizes at each admission. Answered at once if the
    /// machine already sleeps.
    pub fn ask_headless_sleep_until(
        &mut self,
        now: Duration,
        until: Option<Duration>,
    ) -> HeadlessAnswer {
        self.headless_ask(
            now,
            PowerAction::Sleep,
            PowerSource::User,
            true,
            None,
            until,
        )
    }

    /// Prepare a guarded one-way sleep through the same intent and fence:
    /// the shell accepts the prepared command at transport entry
    /// ([`accept_headless_sleep`](Self::accept_headless_sleep)), which alone
    /// records the sleep. Not admitted now, it goes out only through
    /// [`admit_headless_sleep`](Self::admit_headless_sleep) with the same
    /// token, never on its own (see [`crate::power`]).
    pub fn prepare_headless_sleep(
        &mut self,
        token: String,
        now: Duration,
    ) -> (HeadlessOutcome, CoreOutput) {
        self.prepare_headless_sleep_until(token, now, None).pair()
    }

    /// [`prepare_headless_sleep`](Self::prepare_headless_sleep) standing
    /// until the core's `until` (default [`POWER_ASK_TTL`] from `now`).
    pub fn prepare_headless_sleep_until(
        &mut self,
        token: String,
        now: Duration,
        until: Option<Duration>,
    ) -> HeadlessAnswer {
        self.headless_ask(
            now,
            PowerAction::Sleep,
            PowerSource::User,
            true,
            Some(&token),
            until,
        )
    }

    /// Admit guarded sleep `intent` now, prepared under `token` as
    /// [`prepare_headless_sleep`](Self::prepare_headless_sleep) does. Never
    /// records an ask: [`HeadlessOutcome::Gone`] once the intent is no longer
    /// current ([`HeadlessOutcome::AlreadyThere`] if the machine answered it).
    pub fn admit_headless_sleep(
        &mut self,
        intent: u32,
        token: &str,
        now: Duration,
    ) -> (HeadlessOutcome, CoreOutput) {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        if self.read_only {
            return (HeadlessOutcome::ReadOnly, out);
        }
        if !self
            .power_intent()
            .is_some_and(|i| i.id == intent && i.action == PowerAction::Sleep)
        {
            let answered = matches!(
                self.power_status(intent),
                PowerStatus::Ended(PowerEnd::Answered { .. })
            );
            return (
                if answered {
                    HeadlessOutcome::AlreadyThere
                } else {
                    HeadlessOutcome::Gone
                },
                out,
            );
        }
        let outcome = self.admit_power(None, Some(token), &mut out).outcome();
        (outcome, out)
    }

    /// Final admission for the already-prepared command, not a second write:
    /// the preparation is consumed, and the fence runs again for the intent
    /// it was prepared for, deadline included. A state transition, new
    /// request, the intent ending or a lost link invalidates the token.
    pub fn accept_headless_sleep(&mut self, token: &str, now: Duration) -> bool {
        self.clock = self.clock.max(now);
        self.accept_power_prepared(token)
    }

    /// One ask: record the intent (superseding any), then the fence.
    /// `prepare`: a guarded sleep's token, to admit it now.
    fn headless_ask(
        &mut self,
        now: Duration,
        action: PowerAction,
        source: PowerSource,
        guarded: bool,
        prepare: Option<&str>,
        until: Option<Duration>,
    ) -> HeadlessAnswer {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        let deadline = PowerDeadline::Core(until.unwrap_or(self.clock + POWER_ASK_TTL));
        let Some(id) = self.ask_power(action, source, deadline, guarded) else {
            return HeadlessAnswer {
                outcome: if self.read_only {
                    HeadlessOutcome::ReadOnly
                } else {
                    // A held start wakes it: this ask adds nothing.
                    HeadlessOutcome::NotReady
                },
                intent: None,
                out,
            };
        };
        let outcome = self.admit_power(None, prepare, &mut out).outcome();
        let intent = self.power_intent().filter(|i| i.id == id).map(|i| i.id);
        HeadlessAnswer {
            outcome,
            intent,
            out,
        }
    }

    /// When the idle-sleep timer will next sleep the DE1, on the shell's
    /// idle-sleep clock: what a headless window shows and arms its deadlines
    /// from. `None` with nothing due. See
    /// [`IdleSleepPolicy::sleep_due_ms`](de1_domain::idle_sleep::IdleSleepPolicy::sleep_due_ms).
    pub fn idle_sleep_due_ms(&self) -> Option<u64> {
        // A sleep on its way: nothing is due.
        if self
            .power_intent()
            .is_some_and(|i| i.action == PowerAction::Sleep)
        {
            return None;
        }
        self.idle_sleep.sleep_due_ms()
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::idle_sleep::IdleSleepInput;
    use de1_domain::{BrewDefaults, ConnectSweepSettings, CupChanges, blank_profile};
    use de1_protocol::{MachineState, requested_state};

    use super::*;
    use crate::{Command, Source};

    /// When the tests ask: after every report they send.
    const T: Duration = Duration::from_secs(2);

    const SLEEP: [u8; 2] = [0, 0];
    const GOING_TO_SLEEP: [u8; 2] = [1, 0];
    const IDLE: [u8; 2] = [2, 0];
    const BUSY: [u8; 2] = [3, 0];
    const ESPRESSO: [u8; 2] = [4, 5];
    const STEAM: [u8; 2] = [5, 7];
    const DESCALE: [u8; 2] = [10, 0];
    const SCHED_IDLE: [u8; 2] = [21, 0];

    /// A core on a ready link whose DE1 last reported `state`.
    fn linked(state: [u8; 2]) -> CremaCore {
        let mut core = CremaCore::new();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        core.on_notification(Source::De1State, &state, 10);
        core
    }

    /// The machine states `out` requests, in order (a Stop counts as Idle).
    fn requested(out: &CoreOutput) -> Vec<u8> {
        out.state_requests()
    }

    fn byte(state: MachineState) -> u8 {
        requested_state(state)
    }

    fn no_stop(out: &CoreOutput) -> bool {
        !out.commands.iter().any(|c| matches!(c, Command::Stop))
    }

    #[test]
    fn a_wake_goes_only_to_a_sleeping_machine() {
        for asleep in [SLEEP, GOING_TO_SLEEP] {
            let mut core = linked(asleep);
            let (outcome, out) = core.headless_wake(T, true);
            assert_eq!(outcome, HeadlessOutcome::Sent, "{asleep:?}");
            assert_eq!(
                requested(&out),
                vec![byte(MachineState::Idle)],
                "{asleep:?}"
            );
            assert!(no_stop(&out));
        }
    }

    #[test]
    fn an_awake_machine_gets_no_write_whatever_it_is_doing() {
        for awake in [IDLE, SCHED_IDLE, ESPRESSO, STEAM, DESCALE] {
            let mut core = linked(awake);
            let (outcome, out) = core.headless_wake(T, true);
            assert_eq!(outcome, HeadlessOutcome::AlreadyThere, "{awake:?}");
            assert!(out.commands.is_empty(), "{awake:?}: nothing written");
        }
    }

    #[test]
    fn nothing_goes_out_before_a_ready_link_has_reported_a_state() {
        // No link at all.
        let mut core = CremaCore::new();
        assert_eq!(core.headless_wake(T, true).0, HeadlessOutcome::NotReady);
        assert_eq!(core.headless_sleep(T).0, HeadlessOutcome::NotReady);
        // A ready link, no report on it yet.
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        assert_eq!(core.headless_wake(T, true).0, HeadlessOutcome::NotReady);
        // The first report on the link: the last ask (the wake, recorded
        // when asked) goes out with it, once.
        let out = core.on_notification(Source::De1State, &SLEEP, 10);
        assert_eq!(requested(&out), vec![byte(MachineState::Idle)]);
        assert_eq!(core.headless_wake(T, true).0, HeadlessOutcome::NotReady);
    }

    #[test]
    fn a_dropped_link_waits_for_the_next_report() {
        let mut core = linked(SLEEP);
        let _ = core.de1_link_lost();
        let (outcome, out) = core.headless_wake(T, true);
        assert_eq!(
            outcome,
            HeadlessOutcome::NotReady,
            "the old report is for a link that's gone"
        );
        assert!(out.commands.is_empty());
    }

    /// The first-report-after-READY gate: the report from before a drop is
    /// stale (the machine may have woken and started steam meanwhile), so a
    /// link that is back up waits for its own first report.
    #[test]
    fn a_reconnect_waits_for_its_first_report() {
        let mut core = linked(SLEEP);
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 20);
        let (outcome, out) = core.headless_wake(T, true);
        assert_eq!(
            outcome,
            HeadlessOutcome::NotReady,
            "the Sleep is from the old link"
        );
        assert!(out.commands.is_empty());
        let mut core = linked(IDLE);
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 20);
        let (outcome, out) = core.headless_sleep(T);
        assert_eq!(
            outcome,
            HeadlessOutcome::NotReady,
            "the Idle is from the old link"
        );
        assert!(out.commands.is_empty());
        // Its first report: the sleep asked for goes out with it.
        let out = core.on_notification(Source::De1State, &IDLE, 30);
        assert_eq!(requested(&out), vec![byte(MachineState::Sleep)]);
    }

    /// Two triggers before the machine answers write once: the second waits
    /// for the report after the first write.
    #[test]
    fn a_second_call_before_the_report_writes_nothing() {
        let mut core = linked(SLEEP);
        assert_eq!(core.headless_wake(T, true).0, HeadlessOutcome::Sent);
        let (outcome, out) = core.headless_wake(T, false);
        assert_eq!(outcome, HeadlessOutcome::NotReady);
        assert!(out.commands.is_empty(), "one wake");
        let (outcome, out) = core.headless_sleep(T);
        assert_eq!(outcome, HeadlessOutcome::NotReady);
        assert!(out.commands.is_empty(), "no sleep behind the wake yet");
        // The machine's answer to the wake: the last ask, the sleep, goes
        // out after it (the last intent wins), and only then.
        let out = core.on_notification(Source::De1State, &IDLE, 20);
        assert_eq!(requested(&out), vec![byte(MachineState::Sleep)]);
        core.on_notification(Source::De1State, &GOING_TO_SLEEP, 30);
        assert_eq!(core.headless_sleep(T).0, HeadlessOutcome::AlreadyThere);

        let mut core = linked(IDLE);
        assert_eq!(core.headless_sleep(T).0, HeadlessOutcome::Sent);
        let (outcome, out) = core.headless_sleep(T);
        assert_eq!(outcome, HeadlessOutcome::NotReady);
        assert!(out.commands.is_empty(), "one sleep");
        // A drop before the answer: a sleep is never sent again (someone
        // may have woken the machine at its button meanwhile), so the next
        // link's first report, still Idle, gets nothing.
        let _ = core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 20);
        let out = core.on_notification(Source::De1State, &IDLE, 30);
        assert!(requested(&out).is_empty());
        assert!(core.power_intent().is_none());
    }

    #[test]
    fn a_firmware_flash_refuses_both() {
        let mut core = linked(SLEEP);
        core.firmware_lock_override = true;
        let (outcome, out) = core.headless_wake(T, true);
        assert_eq!(outcome, HeadlessOutcome::FirmwareUpdate);
        assert!(out.commands.is_empty());
        let mut core = linked(IDLE);
        core.firmware_lock_override = true;
        assert_eq!(core.headless_sleep(T).0, HeadlessOutcome::FirmwareUpdate);
    }

    #[test]
    fn a_read_only_mirror_never_writes() {
        let mut core = linked(SLEEP);
        core.read_only = true;
        let (outcome, out) = core.headless_wake(T, true);
        assert_eq!(outcome, HeadlessOutcome::ReadOnly);
        assert!(out.commands.is_empty());
        let mut core = linked(IDLE);
        core.read_only = true;
        assert_eq!(core.headless_sleep(T).0, HeadlessOutcome::ReadOnly);
    }

    #[test]
    fn a_sleep_goes_only_to_an_idle_machine() {
        for idle in [IDLE, SCHED_IDLE] {
            let mut core = linked(idle);
            let (outcome, out) = core.headless_sleep(T);
            assert_eq!(outcome, HeadlessOutcome::Sent, "{idle:?}");
            assert_eq!(requested(&out), vec![byte(MachineState::Sleep)], "{idle:?}");
        }
    }

    #[test]
    fn prepared_sleep_accounts_only_on_matching_admission() {
        let mut core = linked(IDLE);
        let (outcome, out) = core.prepare_headless_sleep("notice-a".into(), T);
        assert_eq!(outcome, HeadlessOutcome::Sent);
        assert_eq!(requested(&out), vec![byte(MachineState::Sleep)]);
        assert!(!core.link.headless_written);
        assert!(!core.accept_headless_sleep("other-notice", T));
        assert!(!core.link.headless_written);
        assert!(core.accept_headless_sleep("notice-a", T));
        assert!(core.link.headless_written);
        assert!(!core.accept_headless_sleep("notice-a", T));
    }

    #[test]
    fn prepared_sleep_requires_current_quiet_state() {
        for busy in [BUSY, ESPRESSO, STEAM, DESCALE] {
            let mut core = linked(IDLE);
            assert_eq!(
                core.prepare_headless_sleep("notice-a".into(), T).0,
                HeadlessOutcome::Sent
            );
            let _ = core.on_notification(Source::De1State, &busy, 2_100);
            assert!(!core.accept_headless_sleep("notice-a", T));
            assert!(!core.link.headless_written);
        }
    }

    #[test]
    fn a_newer_state_request_supersedes_prepared_sleep() {
        let mut core = linked(IDLE);
        assert_eq!(
            core.prepare_headless_sleep("notice-a".into(), T).0,
            HeadlessOutcome::Sent
        );
        let _ = core.request_machine_state(MachineState::Idle);
        assert!(!core.accept_headless_sleep("notice-a", T));
        assert!(!core.link.headless_written);
    }

    #[test]
    fn prepared_sleep_does_not_survive_a_link_or_authority_change() {
        let mut core = linked(IDLE);
        assert_eq!(
            core.prepare_headless_sleep("notice-a".into(), T).0,
            HeadlessOutcome::Sent
        );
        core.idle_sleep(IdleSleepInput::Link { ready: false }, 2_100);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 2_200);
        assert!(!core.accept_headless_sleep("notice-a", T));
        assert_eq!(
            core.prepare_headless_sleep("notice-b".into(), T).0,
            HeadlessOutcome::Sent
        );
        core.set_read_only(true);
        core.set_read_only(false);
        assert!(!core.accept_headless_sleep("notice-b", T));
        assert!(!core.link.headless_written);
    }

    #[test]
    fn a_sleep_never_interrupts_anything() {
        // Busy: neither a flow (no session) nor maintenance (no refill
        // latch), so only the Idle/SchedIdle gate itself stops it.
        for busy in [ESPRESSO, STEAM, DESCALE, BUSY] {
            let mut core = linked(busy);
            let (outcome, out) = core.headless_sleep(T);
            assert_eq!(outcome, HeadlessOutcome::Busy, "{busy:?}");
            assert!(out.commands.is_empty(), "{busy:?}: nothing written");
        }
    }

    #[test]
    fn a_sleep_waits_out_a_pending_start() {
        let mut core = CremaCore::new_with_model(1);
        core.set_stop_on_weight(false);
        core.set_start_settings(false, false, false);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 0);
        let _ = core.on_notification(Source::De1State, &IDLE, 1_000);
        let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
        let started = core.start_shot(
            &blank_profile(&BrewDefaults::default()),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        assert!(
            started.accepted && core.shot_starting(),
            "{:?}",
            started.message
        );
        let (outcome, out) = core.headless_sleep(T);
        assert_eq!(outcome, HeadlessOutcome::Busy);
        assert!(out.commands.is_empty());
    }

    #[test]
    fn a_sleep_waits_out_a_profile_upload_as_its_intent() {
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
        assert!(core.profile_upload_in_progress(), "the upload is running");
        let (outcome, out) = core.headless_sleep(Duration::from_millis(1_700));
        assert_eq!(outcome, HeadlessOutcome::NotReady);
        assert!(out.state_requests().is_empty());
        // It waits as the core's power intent, bounded by its deadline and
        // dropped by anything newer, never as a held request.
        assert!(!core.request_held());
        assert!(core.power_intent().is_some());
    }

    #[test]
    fn a_sleep_never_lands_behind_a_refill() {
        // Idle in RefillStopped, firmware unread: older firmware latches the
        // Sleep and sends it after the refill.
        let mut core = linked([2, 0x11]);
        let (outcome, out) = core.headless_sleep(T);
        assert_eq!(outcome, HeadlessOutcome::Busy);
        assert!(out.commands.is_empty());
    }

    #[test]
    fn an_asleep_machine_gets_no_second_sleep() {
        for asleep in [SLEEP, GOING_TO_SLEEP] {
            let mut core = linked(asleep);
            let (outcome, out) = core.headless_sleep(T);
            assert_eq!(outcome, HeadlessOutcome::AlreadyThere, "{asleep:?}");
            assert!(out.commands.is_empty());
        }
    }

    #[test]
    fn the_outcome_round_trips_through_json() {
        for outcome in [
            HeadlessOutcome::Sent,
            HeadlessOutcome::AlreadyThere,
            HeadlessOutcome::NotReady,
            HeadlessOutcome::FirmwareUpdate,
            HeadlessOutcome::Busy,
            HeadlessOutcome::ReadOnly,
        ] {
            let json = serde_json::to_string(&outcome).unwrap();
            assert_eq!(
                serde_json::from_str::<HeadlessOutcome>(&json).unwrap(),
                outcome
            );
        }
    }
}
