//! App-owned DE1 **idle sleep** — the "Sleep after" timer.
//!
//! A stock DE1 has no sleep timer of its own that Crema can rely on: with the
//! user-presence feature flag set, the firmware only drops to the
//! `UserNotPresent` substate after a few idle minutes; it never goes to Sleep
//! (de1app `binary.tcl:2114-2122`, reaprime's heartbeat design notes). In
//! every reference app **the app** puts the machine to sleep after an idle
//! period, and this module is Crema's version of that timer:
//!
//! | app | setting | default |
//! |---|---|---|
//! | de1app | `screen_saver_delay`, "Cool down after" | 60 min |
//! | Decenza | `autoSleepMinutes` | 60 min |
//! | decaid / reaprime | `sleepTimeoutMinutes` | 30 min |
//!
//! Crema defaults to [`DEFAULT_IDLE_SLEEP_MIN`] (30, as decaid; de1app and
//! Decenza use 60) and offers [`IDLE_SLEEP_CHOICES_MIN`].
//!
//! [`IdleSleepPolicy`] is a plain, clock-free state machine: every input that
//! needs a time carries the shell's `now_ms` (one monotonic-ish clock per
//! shell), and the orchestrator (`CremaCore::idle_sleep`) turns its decisions
//! into the Sleep write, the throttled `UserPresent` poke and the events.
//!
//! ## What counts as activity
//!
//! Touches, keys and navigation in Crema; commands sent; the app returning to
//! the foreground; mirror relay activity; the machine entering, running or
//! leaving any non-idle state (espresso, steam, hot water, flush, descale,
//! clean, …); a shot, a profile upload, a guided brew or a maintenance cycle
//! in progress; a machine woken from sleep (a GHC tap restarts the timer);
//! the first report on a new link that finds the machine awake (what
//! happened while the link was down is unknown, so a reconnect is a possible
//! wake, as in decaid and Decenza).
//! **Scale weight is not activity**, as in all three reference apps.
//!
//! ## When the timer expires
//!
//! Sleep is sent once, and only from a sleepable state (Idle, SchedIdle, or
//! Refill when the firmware honours a sleep there — see
//! [`sleep_request_latches_in_refill`]) with the link up. When it can't be
//! sent yet (link down or reconnecting, state not yet known, the Refill
//! latch), the policy keeps trying on every tick
//! ([`IDLE_SLEEP_TICK_MS`]) until it can, or until activity restarts the
//! countdown. de1app (`show_going_to_sleep_page` → `delay_screen_saver`) and
//! decaid (`_onSleepTimeout` → `_resetSleepTimer`) re-arm a whole timeout
//! instead; retrying on the tick sleeps the machine as soon as the block
//! clears rather than a full period later, with the same guards.
//!
//! Once Sleep is sent the policy waits for the machine to report
//! Sleep / GoingToSleep and then stays quiet until the machine wakes. It never
//! re-sends after a sleep that landed, and never sends while the link is
//! down (the Decenza `fed2ed0b` / `5c3efc90` lesson: one Sleep per idle
//! episode). A Sleep the machine never confirms gets one retry after
//! [`IDLE_SLEEP_CONFIRM_MS`], only if the machine is still resting with no
//! work in progress (the same check as the first send); after that the
//! countdown re-arms in full.
//!
//! ## A wake nobody is watching
//!
//! A wake Crema sends from a headless window with no screen in front
//! ([`IdleSleepPolicy::note_unattended_wake`]) is put back to sleep by this
//! same timer, never by a shell timer (X36): the user's "Sleep after", or
//! [`UNATTENDED_SLEEP_CAP_MIN`] when that is Never, counted like any other
//! episode (use moves it on, work pins it): 120 min from the last use, not
//! from the wake. The cap stands in for an unconfigured timer too, so a
//! shell that hasn't sent `Configure` yet can't leave the DE1 awake. It ends
//! when the machine next sleeps, when someone uses Crema's screen
//! ([`IdleSleepPolicy::note_attended`]: "normal rules resume"), and, for a
//! wake that never took, after [`UNATTENDED_WAKE_TAKE_MS`] of ready link.
//! A link drop doesn't end it: a wake written just before the drop may
//! have taken, and the machine reporting awake on the reconnect is that
//! wake, so it keeps the cap (otherwise Never would leave it awake with
//! nobody there). A machine reporting asleep on the reconnect shows the
//! wake didn't take, which ends it. [`IdleSleepPolicy::sleep_due_ms`] is
//! when it will.

use de1_protocol::{MachineState, SubState, sleep_request_latches_in_refill};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The idle-sleep choices offered in Settings, minutes. `0` is "Never".
pub const IDLE_SLEEP_CHOICES_MIN: [u32; 6] = [0, 15, 30, 60, 90, 120];

/// The default idle-sleep timeout, minutes — decaid's `sleepTimeoutMinutes`
/// default, and the delay Crema's old screensaver-coupled sleep defaulted to
/// (de1app `screen_saver_delay` and Decenza `autoSleepMinutes` use 60).
pub const DEFAULT_IDLE_SLEEP_MIN: u32 = 30;

/// The old Android screensaver delay's default, minutes. A stored saver of
/// exactly this is indistinguishable from one the user never touched, so it
/// carries nothing over (see [`idle_sleep_minutes_from_saver`]).
pub const LEGACY_SAVER_DEFAULT_MIN: u32 = 30;

/// How often the shells tick the policy, ms — also the retry cadence while
/// an expired timer is blocked. Expiry is computed from timestamps, so a
/// late tick (a throttled background tab, a dozing phone) fires on arrival
/// rather than losing the elapsed time.
pub const IDLE_SLEEP_TICK_MS: u64 = 30_000;

/// How long to wait for the machine to report Sleep after the policy sent
/// it before allowing the one retry, ms.
pub const IDLE_SLEEP_CONFIRM_MS: u64 = 60_000;

/// Sleep sends per idle episode before giving up and re-arming the
/// countdown: the first one plus one bounded retry.
pub const IDLE_SLEEP_MAX_ATTEMPTS: u8 = 2;

/// Minimum spacing between `UserPresent` pokes, ms (de1app writes it at most
/// once per 30 s on page loads; reaprime throttles to 5 s).
pub const PRESENCE_THROTTLE_MS: u64 = 30_000;

/// The Bengle firmware's ceiling for its own inactivity timeout (MMR
/// `InactivitySleepTimeout`), minutes — de1app `set_sleep_timeout_minutes`
/// and decaid `kFirmwareMaxSleepTimeoutMinutes` both clamp to 240.
pub const BENGLE_MAX_SLEEP_TIMEOUT_MIN: u32 = 240;

/// "Sleep after" for a wake nobody is watching while the user's choice is
/// Never, minutes (X36): Crema woke the DE1 with no screen, so Crema sleeps
/// it.
pub const UNATTENDED_SLEEP_CAP_MIN: u32 = 120;

/// How long an unattended wake has to take (the machine reporting it woke)
/// before it is forgotten, ms on the idle-sleep clock from the first tick
/// after it with the link ready: a lost wake mustn't put the cap on
/// someone's wake at the group head hours later. Time with the link down
/// doesn't count, and a reconnect starts the window again, so a wake whose
/// report a link drop cut off still gets it on the reconnect.
pub const UNATTENDED_WAKE_TAKE_MS: u64 = 120_000;

/// What the shell saw the user do. Every kind restarts the countdown the
/// same way; the kind is for diagnostics.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdleActivity {
    /// A touch or pointer press anywhere in Crema.
    Touch,
    /// A key press.
    Key,
    /// A screen / route change.
    Navigation,
    /// A command the shell sent outside the core's own request paths.
    Command,
    /// The app returned to the foreground.
    Foreground,
    /// A mirrored peer relayed a command or activity to this primary.
    Mirror,
}

/// One input to the idle-sleep timer, as the shells send it over the
/// `idle_sleep_json` facade. Adjacently tagged like `Event`:
/// `{"type":"Tick"}`, `{"type":"Configure","content":{"minutes":60}}`.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum IdleSleepInput {
    /// The user's timeout, minutes (`0` = Never). Sent at startup and on
    /// every change.
    Configure {
        /// Timeout in minutes; `0` turns the timer off.
        minutes: u32,
    },
    /// The user did something in Crema.
    Activity {
        /// What they did.
        kind: IdleActivity,
    },
    /// The DE1 link became ready (`true`) or went away / is reconnecting
    /// (`false`).
    Link {
        /// Whether writes can reach the machine now.
        ready: bool,
    },
    /// The periodic check, every [`IDLE_SLEEP_TICK_MS`] and whenever the
    /// shell regains the CPU (a tab turning visible, the app resuming).
    Tick,
}

/// Why an expired timer could not send Sleep yet.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdleSleepBlock {
    /// The DE1 link is down or reconnecting.
    LinkDown,
    /// No machine state has been reported on this link yet.
    StateUnknown,
    /// The machine is in Refill and the firmware would latch the request
    /// and sleep right after the next refill instead (firmware below
    /// 1357, or a Bengle).
    RefillLatch,
}

/// What a [`IdleSleepPolicy::tick`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleSleepAction {
    /// Nothing to do.
    None,
    /// Send Sleep now. `attempt` is 1 for the first send of an idle episode,
    /// 2 for the one retry of an unconfirmed send.
    Sleep {
        /// Which send of this episode this is.
        attempt: u8,
    },
    /// The timer has expired but Sleep can't be sent yet; retried on every
    /// tick. Reported once per reason change.
    Blocked {
        /// Why.
        reason: IdleSleepBlock,
        /// The machine state when blocked, when known.
        state: Option<MachineState>,
    },
    /// Sleep was sent [`IDLE_SLEEP_MAX_ATTEMPTS`] times and the machine
    /// never reported it; the countdown re-armed in full.
    Unconfirmed,
}

/// Snap any minute count to the nearest of [`IDLE_SLEEP_CHOICES_MIN`]. `0`
/// stays "Never"; a tie goes to the longer choice (the machine stays warm a
/// little longer rather than sleeping sooner than before).
#[must_use]
pub fn snap_idle_sleep_minutes(minutes: u32) -> u32 {
    if minutes == 0 {
        return 0;
    }
    let mut best = IDLE_SLEEP_CHOICES_MIN[1];
    for &choice in &IDLE_SLEEP_CHOICES_MIN[1..] {
        if minutes.abs_diff(choice) <= minutes.abs_diff(best) {
            best = choice;
        }
    }
    best
}

/// The idle-sleep timeout for a user upgrading from the screensaver-coupled
/// sleep (Android's "Screensaver" N minutes + "Sleep machine with
/// screensaver"). Only a value the user actually chose carries over: a saver
/// changed from its old default ([`LEGACY_SAVER_DEFAULT_MIN`]) to N minutes,
/// with the coupling on, becomes an idle sleep of N, snapped to a choice.
/// Everyone else — the saver at its default or off, or the coupling off —
/// gets [`DEFAULT_IDLE_SLEEP_MIN`].
#[must_use]
pub fn idle_sleep_minutes_from_saver(saver_min: i32, sleep_with_saver: bool) -> u32 {
    match u32::try_from(saver_min) {
        Ok(min) if min > 0 && min != LEGACY_SAVER_DEFAULT_MIN && sleep_with_saver => {
            snap_idle_sleep_minutes(min)
        }
        _ => DEFAULT_IDLE_SLEEP_MIN,
    }
}

/// Where the current idle episode stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Counting down from the last activity.
    Counting,
    /// Sleep was sent at `at_ms`; waiting for the machine to report it.
    Requested { at_ms: u64, attempts: u8 },
    /// The machine reported Sleep / GoingToSleep (whoever caused it).
    Asleep,
}

/// Where an unattended wake ([`IdleSleepPolicy::note_unattended_wake`])
/// stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unattended {
    /// No unattended wake in this episode.
    No,
    /// The wake went out; the machine hasn't reported it woke yet.
    /// `since_ms`: the first tick after it (or after the reconnect) with
    /// the link ready, from which it has [`UNATTENDED_WAKE_TAKE_MS`] to
    /// take. `dropped`: the link dropped since the wake, so the next report
    /// is the reconnect's, made long after the wake could have landed: a
    /// machine still asleep then means it didn't take.
    Sent {
        since_ms: Option<u64>,
        dropped: bool,
    },
    /// The machine woke from it: the cap holds until it sleeps.
    Awake,
}

/// States the machine is put to sleep from. Refill is one of them unless the
/// firmware would latch the request (checked separately).
fn sleepable(state: MachineState) -> bool {
    matches!(
        state,
        MachineState::Idle | MachineState::SchedIdle | MachineState::Refill
    )
}

fn asleep(state: MachineState) -> bool {
    matches!(state, MachineState::Sleep | MachineState::GoingToSleep)
}

/// "The machine is doing something": any state that is neither a resting
/// state nor asleep — espresso, steam, hot water, flush, steam rinse, air
/// purge, descale, clean, calibration, boot-loader, an error, … Being in one
/// pins the countdown; leaving one restarts it.
fn active(state: MachineState) -> bool {
    !sleepable(state) && !asleep(state)
}

/// The idle-sleep state machine. See the module docs.
#[derive(Debug, Clone)]
pub struct IdleSleepPolicy {
    /// The timeout, minutes; `None` until the shell configures it (inert),
    /// `Some(0)` = Never.
    minutes: Option<u32>,
    /// The user's countdown runs from here: the last use, or the last
    /// reconnect that found the machine awake.
    last_activity_ms: Option<u64>,
    /// The unattended cap runs from here: the last use (activity, work, the
    /// wake itself), never a reconnect, so a flapping link can't hold an
    /// unattended wake awake for good (#1026 review 5).
    last_use_ms: Option<u64>,
    /// Activity the orchestrator saw without a shell timestamp (a command,
    /// a profile upload, a machine-state transition) — stamped at the next
    /// tick.
    activity_pending: bool,
    /// A reconnect found the machine awake: the user's countdown restarts at
    /// the next tick (#954); the cap's doesn't.
    reconnect_pending: bool,
    /// A Sleep the app sent outside this policy (power button, quit) —
    /// adopted at the next tick so the timer never sends a second one. An
    /// intent the machine's Sleep report resolves: a Sleep seen first
    /// consumes it, so a wake right after starts a clean countdown with no
    /// stale retry (#1026 review 4).
    app_sleep_pending: bool,
    state: Option<(MachineState, SubState)>,
    link_ready: bool,
    firmware_build: Option<u32>,
    machine_model: Option<u32>,
    phase: Phase,
    reported_block: Option<IdleSleepBlock>,
    last_presence_ms: Option<u64>,
    unattended: Unattended,
}

impl Default for IdleSleepPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl IdleSleepPolicy {
    /// An unconfigured, link-down policy. Inert until [`configure`](Self::configure).
    #[must_use]
    pub fn new() -> Self {
        Self {
            minutes: None,
            last_activity_ms: None,
            last_use_ms: None,
            activity_pending: false,
            reconnect_pending: false,
            app_sleep_pending: false,
            state: None,
            link_ready: false,
            firmware_build: None,
            machine_model: None,
            phase: Phase::Counting,
            reported_block: None,
            last_presence_ms: None,
            unattended: Unattended::No,
        }
    }

    /// The configured timeout, minutes (`None` = not configured yet).
    #[must_use]
    pub fn minutes(&self) -> Option<u32> {
        self.minutes
    }

    /// Whether the link is up, as last reported.
    #[must_use]
    pub fn link_ready(&self) -> bool {
        self.link_ready
    }

    /// Set the timeout, minutes (`0` = Never). Returns whether it changed.
    /// A change restarts the countdown, so turning the timer on (or
    /// shortening it) never sleeps the machine the moment it's set.
    pub fn configure(&mut self, minutes: u32) -> bool {
        if self.minutes == Some(minutes) {
            return false;
        }
        self.minutes = Some(minutes);
        self.activity_pending = true;
        self.reported_block = None;
        true
    }

    /// The user did something at `now_ms`: restart the countdown. Returns
    /// whether to send a `UserPresent` poke now — only to an idle machine on
    /// a ready link (a poke to a sleeping DE1 is a no-op, reaprime
    /// `fe4be55f`; mid-shot it would contend with the stop write), at most
    /// once per [`PRESENCE_THROTTLE_MS`].
    pub fn activity(&mut self, now_ms: u64) -> bool {
        self.last_activity_ms = Some(now_ms);
        self.last_use_ms = Some(now_ms);
        self.activity_pending = false;
        self.reported_block = None;
        if matches!(self.phase, Phase::Requested { .. }) {
            self.phase = Phase::Counting;
        }
        let idle = self
            .state
            .is_some_and(|(s, _)| matches!(s, MachineState::Idle | MachineState::SchedIdle));
        let due = self
            .last_presence_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= PRESENCE_THROTTLE_MS);
        if self.link_ready && idle && due {
            self.last_presence_ms = Some(now_ms);
            true
        } else {
            false
        }
    }

    /// Activity seen without a timestamp (a command the core built, a
    /// profile upload): stamped at the next tick.
    pub fn note_activity(&mut self) {
        self.activity_pending = true;
    }

    /// The app sent Sleep itself (the power button, sleep-on-quit). The
    /// timer adopts it as this episode's send instead of sending another.
    pub fn note_app_sleep(&mut self) {
        self.app_sleep_pending = true;
    }

    /// Crema sent a wake nobody is watching (a headless window or a
    /// scheduled wake), or a Bengle woke itself for its scheduled window:
    /// this wake sleeps after [`UNATTENDED_SLEEP_CAP_MIN`] when the user's
    /// choice is Never (X36), until the machine next sleeps. A wake that
    /// never takes ([`UNATTENDED_WAKE_TAKE_MS`] of ready link pass with no
    /// awake report) leaves no cap behind; a link drop in between keeps it
    /// waiting for the reconnect's report, and that report showing the
    /// machine still asleep ends it. A machine already awake has the
    /// cap at once, until it sleeps.
    pub fn note_unattended_wake(&mut self) {
        // The cap counts from the wake at the latest (from a later use if
        // any), even for a machine that was already awake.
        self.activity_pending = true;
        self.unattended = match self.state {
            Some((state, _)) if !asleep(state) => Unattended::Awake,
            _ => Unattended::Sent {
                since_ms: None,
                dropped: false,
            },
        };
    }

    /// Someone used Crema's screen: the wake is attended after all, so the
    /// user's own "Sleep after" holds again (X36, §7.3 "normal rules
    /// resume"). A headless window's own "Keep awake" is not this.
    pub fn note_attended(&mut self) {
        self.unattended = Unattended::No;
    }

    /// An unattended wake's cap applies (sent or taken).
    fn unattended(&self) -> bool {
        matches!(self.unattended, Unattended::Sent { .. } | Unattended::Awake)
    }

    /// When this episode's countdown runs out: the user's "Sleep after" from
    /// the last use or reconnect, and for an unattended wake (X36) also
    /// [`UNATTENDED_SLEEP_CAP_MIN`] from the last use, whichever is first.
    /// The cap stands in for Never and for a timer not configured yet, and a
    /// reconnect never moves it (#1026 review 5). `None`: nothing will
    /// sleep it (Never, attended; or unconfigured).
    fn due_ms(&self) -> Option<u64> {
        let user = self
            .minutes
            .filter(|&m| m > 0)
            .zip(self.last_activity_ms)
            .map(|(m, last)| last + u64::from(m) * 60_000);
        let cap = self
            .last_use_ms
            .filter(|_| self.unattended())
            .map(|last| last + u64::from(UNATTENDED_SLEEP_CAP_MIN) * 60_000);
        match (user, cap) {
            (Some(user), Some(cap)) => Some(user.min(cap)),
            (user, cap) => user.or(cap),
        }
    }

    /// When the countdown runs out, on the shell's idle-sleep clock, as of
    /// the last tick or activity: `None` with the timer off or unconfigured,
    /// or once a Sleep went out or the machine is asleep. Work that pins the
    /// countdown moves it on at every tick.
    #[must_use]
    pub fn sleep_due_ms(&self) -> Option<u64> {
        if self.phase != Phase::Counting {
            return None;
        }
        self.due_ms()
    }

    /// The firmware build and machine model, once read — they decide the
    /// Refill latch.
    pub fn set_machine_info(&mut self, firmware_build: Option<u32>, machine_model: Option<u32>) {
        self.firmware_build = firmware_build;
        self.machine_model = machine_model;
    }

    /// A machine state report.
    pub fn machine_state(&mut self, state: MachineState, substate: SubState) {
        let prev = self.state.map(|(s, _)| s);
        self.state = Some((state, substate));
        if asleep(state) {
            // Asleep after the wake took, or asleep on the reconnect after a
            // drop (the wake didn't take): either way the cap ends here, and
            // a later wake at the group head isn't Crema's.
            if matches!(
                self.unattended,
                Unattended::Awake | Unattended::Sent { dropped: true, .. }
            ) {
                self.unattended = Unattended::No;
            }
            // Crema's own Sleep, if one is waiting to be adopted, is done.
            self.app_sleep_pending = false;
            self.phase = Phase::Asleep;
            self.reported_block = None;
            return;
        }
        if matches!(self.unattended, Unattended::Sent { .. }) {
            self.unattended = Unattended::Awake;
        }
        if self.phase == Phase::Asleep {
            // Woken — by Crema, the GHC, or anything else: a new episode.
            self.phase = Phase::Counting;
            self.activity_pending = true;
        } else if prev.is_none() {
            // The first report on a link, awake: what the machine did while
            // the link was down is unknown (slept and woken at the group
            // head, a Bengle's own timeout, a power cycle), so this is a new
            // episode too, never an expired one that sleeps it at once
            // (#954). decaid restarts its timer on the first snapshot after
            // a connect (`presence_controller.dart:176-187`, the state is
            // null on connect) and Decenza on the phase change a disconnect
            // and a reconnect make (`main.qml:577-583`). The unattended
            // cap's start stays where it was.
            self.reconnect_pending = true;
        }
        let was_active = prev.is_some_and(active);
        if active(state) != was_active || (active(state) && prev != Some(state)) {
            self.activity_pending = true;
        }
    }

    /// The link became ready, or went away. Going down forgets the machine
    /// state (stale until the next report) and turns an unconfirmed send
    /// back into a countdown, so a Sleep is never queued across a
    /// disconnect: an expired timer re-sends only once the link is back and
    /// the machine reports a sleepable state. An unattended wake still
    /// waiting for its report keeps waiting, its take window restarting on
    /// the reconnect: the report the drop cut off arrives then (asleep, the
    /// wake is over; awake, it took).
    pub fn link(&mut self, ready: bool) {
        if ready {
            if !self.link_ready {
                self.last_presence_ms = None;
            }
            self.link_ready = true;
            return;
        }
        self.link_ready = false;
        self.state = None;
        if matches!(self.unattended, Unattended::Sent { .. }) {
            self.unattended = Unattended::Sent {
                since_ms: None,
                dropped: true,
            };
        }
        if matches!(self.phase, Phase::Requested { .. }) {
            self.phase = Phase::Counting;
        }
    }

    /// The periodic check. `busy` is the orchestrator's "work that must not
    /// be cut off" — a shot, a profile upload, a guided brew, a maintenance
    /// cycle — which pins the countdown like an active machine state.
    pub fn tick(&mut self, now_ms: u64, busy: bool) -> IdleSleepAction {
        // The take window counts only with the link up (see `link`).
        if let (Unattended::Sent { since_ms, dropped }, true) = (self.unattended, self.link_ready) {
            match since_ms {
                None => {
                    self.unattended = Unattended::Sent {
                        since_ms: Some(now_ms),
                        dropped,
                    }
                }
                Some(t) if now_ms.saturating_sub(t) >= UNATTENDED_WAKE_TAKE_MS => {
                    self.unattended = Unattended::No;
                }
                Some(_) => {}
            }
        }
        // Inert until configured, unless an unattended wake's cap applies.
        if self.minutes.is_none() && !self.unattended() {
            return IdleSleepAction::None;
        }
        if self.app_sleep_pending {
            self.app_sleep_pending = false;
            if self.phase != Phase::Asleep {
                self.phase = Phase::Requested {
                    at_ms: now_ms,
                    attempts: 1,
                };
            }
        }
        // A clock that stepped backwards must not stall the countdown.
        if self.activity_pending
            || busy
            || self.state.is_some_and(|(s, _)| active(s))
            || self.last_use_ms.is_none_or(|t| t > now_ms)
        {
            self.activity_pending = false;
            self.reconnect_pending = false;
            self.last_activity_ms = Some(now_ms);
            self.last_use_ms = Some(now_ms);
            self.reported_block = None;
        } else if self.reconnect_pending || self.last_activity_ms.is_none_or(|t| t > now_ms) {
            self.reconnect_pending = false;
            self.last_activity_ms = Some(now_ms);
            self.reported_block = None;
        }
        let Some(due) = self.due_ms() else {
            return IdleSleepAction::None;
        };
        match self.phase {
            Phase::Asleep => return IdleSleepAction::None,
            Phase::Requested { at_ms, attempts } => {
                if now_ms.saturating_sub(at_ms) < IDLE_SLEEP_CONFIRM_MS {
                    return IdleSleepAction::None;
                }
                if attempts >= IDLE_SLEEP_MAX_ATTEMPTS {
                    self.phase = Phase::Counting;
                    self.last_activity_ms = Some(now_ms);
                    self.last_use_ms = Some(now_ms);
                    return IdleSleepAction::Unconfirmed;
                }
                // The retry checks for work as the first send did: a lost
                // Sleep followed by descale, clean or air purge gets none.
                let working = busy || self.state.is_some_and(|(s, _)| active(s));
                if !working && self.blocker().is_none() {
                    self.phase = Phase::Requested {
                        at_ms: now_ms,
                        attempts: attempts + 1,
                    };
                    return IdleSleepAction::Sleep {
                        attempt: attempts + 1,
                    };
                }
                self.phase = Phase::Counting;
            }
            Phase::Counting => {}
        }
        if now_ms < due {
            return IdleSleepAction::None;
        }
        if self.state.is_some_and(|(s, _)| asleep(s)) {
            self.phase = Phase::Asleep;
            return IdleSleepAction::None;
        }
        if let Some(reason) = self.blocker() {
            if self.reported_block == Some(reason) {
                return IdleSleepAction::None;
            }
            self.reported_block = Some(reason);
            return IdleSleepAction::Blocked {
                reason,
                state: self.state.map(|(s, _)| s),
            };
        }
        self.reported_block = None;
        self.phase = Phase::Requested {
            at_ms: now_ms,
            attempts: 1,
        };
        IdleSleepAction::Sleep { attempt: 1 }
    }

    /// Why Sleep can't be sent right now, if anything.
    fn blocker(&self) -> Option<IdleSleepBlock> {
        if !self.link_ready {
            return Some(IdleSleepBlock::LinkDown);
        }
        // An active state never gets here — it pins the countdown, and a
        // retry checks for it first — so a known state is a sleepable one.
        let Some((state, substate)) = self.state else {
            return Some(IdleSleepBlock::StateUnknown);
        };
        if sleep_request_latches_in_refill(state, substate, self.firmware_build, self.machine_model)
        {
            return Some(IdleSleepBlock::RefillLatch);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    const T0: u64 = 1_000_000_000;

    /// A configured (60 min), linked policy with an Idle machine on new
    /// firmware, its countdown started at `T0`.
    fn ready() -> IdleSleepPolicy {
        let mut p = IdleSleepPolicy::new();
        p.configure(60);
        p.link(true);
        p.set_machine_info(Some(1400), Some(1));
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        p
    }

    /// Tick every 30 s from `from` to `to` inclusive, collecting non-None actions.
    fn run(p: &mut IdleSleepPolicy, from: u64, to: u64) -> Vec<(u64, IdleSleepAction)> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= to {
            let a = p.tick(t, false);
            if a != IdleSleepAction::None {
                out.push((t, a));
            }
            t += IDLE_SLEEP_TICK_MS;
        }
        out
    }

    #[test]
    fn expiry_sends_exactly_one_sleep() {
        let mut p = ready();
        assert_eq!(p.tick(T0 + 59 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
        // The machine confirms; nothing more, however long it stays asleep.
        p.machine_state(MachineState::GoingToSleep, SubState::Ready);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(run(&mut p, T0 + 60 * MIN + 30_000, T0 + 600 * MIN).is_empty());
    }

    /// `ready()` set to Never and asleep at `T0`, then woken by Crema with
    /// nobody watching: the wake goes out at `T0`, the machine reports Idle,
    /// and the next tick stamps it.
    fn unattended_wake() -> IdleSleepPolicy {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        p
    }

    #[test]
    fn never_sleeps_an_unattended_wake_after_the_cap() {
        let mut p = unattended_wake();
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(T0 + cap));
        assert_eq!(
            run(&mut p, T0, T0 + cap),
            vec![(T0 + cap, IdleSleepAction::Sleep { attempt: 1 })]
        );
    }

    /// A Bengle that woke itself for its window (X36): noted while awake,
    /// the cap holds at once and ends when it next sleeps, so a later
    /// button wake is Never again.
    #[test]
    fn a_wake_noted_while_awake_caps_until_the_machine_sleeps() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.machine_state(MachineState::Idle, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(T0 + cap));
        p.machine_state(MachineState::GoingToSleep, SubState::Ready);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0, T0 + 600 * MIN).is_empty());
    }

    #[test]
    fn never_still_means_never_for_an_attended_wake() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0, T0 + 600 * MIN).is_empty());
    }

    #[test]
    fn use_moves_the_unattended_sleep_on() {
        // "Keep awake" counts as use (X36).
        let mut p = unattended_wake();
        p.activity(T0 + 100 * MIN);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(T0 + 100 * MIN + cap));
        assert!(run(&mut p, T0 + 100 * MIN, T0 + 100 * MIN + cap - 1).is_empty());
    }

    #[test]
    fn the_cap_ends_when_the_machine_sleeps() {
        let mut p = unattended_wake();
        p.machine_state(MachineState::GoingToSleep, SubState::Ready);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert_eq!(p.sleep_due_ms(), None);
        // Woken next by the group head: Never again.
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert!(run(&mut p, T0, T0 + 600 * MIN).is_empty());
    }

    #[test]
    fn a_wake_that_never_took_leaves_no_cap() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        // Still asleep (a repeat report), then the link drops and comes
        // back to a machine still asleep: the wake was lost.
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(run(&mut p, T0, T0 + UNATTENDED_WAKE_TAKE_MS).is_empty());
        // Someone wakes it at the group head later: Never holds.
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0 + 10 * MIN, T0 + 600 * MIN).is_empty());
    }

    /// The #1010 review's case: a reconnect that finds the machine still
    /// asleep shows the wake didn't take, so it is over at once. Someone
    /// waking the DE1 at the group head right after (inside a take window
    /// a flapping link would keep restarting) doesn't get the cap.
    #[test]
    fn a_reconnect_to_a_machine_still_asleep_ends_the_wake() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert_eq!(p.tick(T0 + 30_000, false), IdleSleepAction::None);
        // More flaps change nothing.
        p.link(false);
        p.link(true);
        assert_eq!(p.tick(T0 + 60_000, false), IdleSleepAction::None);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0 + 60_000, T0 + 600 * MIN).is_empty());
    }

    /// Without a drop, a Sleep report right after the wake is the one sent
    /// before it landed: the wake still has its take window.
    #[test]
    fn a_sleep_report_before_the_wake_lands_keeps_it_waiting() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0 + 30_000, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(T0 + 30_000 + cap));
    }

    /// The #952 review's case: Sleep after = Never, an unattended wake goes
    /// out, the link drops before the machine reports it woke, and the
    /// reconnect finds it Idle. That is Crema's wake, so the cap holds.
    #[test]
    fn a_link_drop_right_after_an_unattended_wake_keeps_the_cap() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        p.link(false);
        // Down for longer than the take window: it doesn't count.
        let back = T0 + 10 * MIN;
        assert!(run(&mut p, T0 + 30_000, back - 30_000).is_empty());
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(back, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(back + cap));
        assert_eq!(
            run(&mut p, back, back + cap),
            vec![(back + cap, IdleSleepAction::Sleep { attempt: 1 })]
        );
    }

    /// The reconnect's report arrives a little after the link is back: the
    /// take window runs from the reconnect, not from the wake.
    #[test]
    fn the_take_window_restarts_on_the_reconnect() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        // 90 s of ready link, then a drop, then a reconnect.
        assert!(run(&mut p, T0, T0 + 90_000).is_empty());
        p.link(false);
        p.link(true);
        let back = T0 + 5 * MIN;
        assert!(run(&mut p, back, back + UNATTENDED_WAKE_TAKE_MS - 30_000).is_empty());
        p.machine_state(MachineState::Idle, SubState::Ready);
        let at = back + UNATTENDED_WAKE_TAKE_MS;
        assert_eq!(p.tick(at, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(at + cap));
    }

    /// The same drop with a finite "Sleep after": the user's own timeout
    /// runs from the reconnect's wake report, as for any wake.
    #[test]
    fn a_link_drop_after_an_unattended_wake_keeps_a_finite_sleep_after() {
        let mut p = ready();
        p.configure(30);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        p.link(false);
        let back = T0 + 10 * MIN;
        assert!(run(&mut p, T0 + 30_000, back - 30_000).is_empty());
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(back, false), IdleSleepAction::None);
        assert_eq!(p.sleep_due_ms(), Some(back + 30 * MIN));
        assert_eq!(
            run(&mut p, back, back + 30 * MIN),
            vec![(back + 30 * MIN, IdleSleepAction::Sleep { attempt: 1 })]
        );
        // Turned to Never mid-wake, it is still unattended: the cap.
        let mut p = ready();
        p.configure(30);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        p.configure(0);
        assert_eq!(p.tick(back, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(back + cap));
    }

    /// Only someone at Crema's screen lifts the cap, and a drop before the
    /// reconnect doesn't change that (X36, X40).
    #[test]
    fn opening_crema_after_the_reconnect_lifts_the_cap() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        assert!(p.sleep_due_ms().is_some());
        p.note_attended();
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0, T0 + 600 * MIN).is_empty());
    }

    #[test]
    fn a_wake_that_never_reports_is_forgotten_after_two_minutes() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        assert!(run(&mut p, T0, T0 + UNATTENDED_WAKE_TAKE_MS).is_empty());
        // Hours later, someone wakes it at the group head: Never holds.
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0 + 300 * MIN, T0 + 900 * MIN).is_empty());
    }

    #[test]
    fn a_wake_that_takes_in_time_keeps_the_cap() {
        let mut p = ready();
        p.configure(0);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + UNATTENDED_WAKE_TAKE_MS - 1, false),
            IdleSleepAction::None
        );
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(
            p.tick(T0 + UNATTENDED_WAKE_TAKE_MS, false),
            IdleSleepAction::None
        );
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(T0 + UNATTENDED_WAKE_TAKE_MS + cap));
    }

    #[test]
    fn opening_crema_during_the_wake_lifts_the_cap() {
        let mut p = unattended_wake();
        p.note_attended();
        assert_eq!(p.sleep_due_ms(), None);
        assert!(run(&mut p, T0, T0 + 600 * MIN).is_empty());
    }

    #[test]
    fn an_unconfigured_timer_still_sleeps_an_unattended_wake() {
        let mut p = IdleSleepPolicy::new();
        p.link(true);
        p.set_machine_info(Some(1400), Some(1));
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.note_unattended_wake();
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        assert_eq!(p.sleep_due_ms(), Some(T0 + cap));
        assert_eq!(
            run(&mut p, T0, T0 + cap),
            vec![(T0 + cap, IdleSleepAction::Sleep { attempt: 1 })]
        );
        // Without a wake of Crema's, an unconfigured timer stays inert.
        let mut p = IdleSleepPolicy::new();
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        assert_eq!(p.sleep_due_ms(), None);
    }

    #[test]
    fn the_users_own_timeout_wins_over_the_cap() {
        let mut p = unattended_wake();
        p.configure(60);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        assert_eq!(p.sleep_due_ms(), Some(T0 + 60 * MIN));
    }

    #[test]
    fn nothing_is_due_once_a_sleep_went_out() {
        let mut p = ready();
        assert_eq!(p.sleep_due_ms(), Some(T0 + 60 * MIN));
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
        assert_eq!(p.sleep_due_ms(), None);
    }

    #[test]
    fn activity_restarts_the_countdown() {
        let mut p = ready();
        p.activity(T0 + 50 * MIN);
        assert_eq!(p.tick(T0 + 60 * MIN, false), IdleSleepAction::None);
        assert_eq!(p.tick(T0 + 109 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 110 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn untimed_activity_is_stamped_at_the_next_tick() {
        let mut p = ready();
        p.note_activity();
        assert_eq!(p.tick(T0 + 30 * MIN, false), IdleSleepAction::None);
        assert_eq!(p.tick(T0 + 89 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 90 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn blocked_expiry_retries_every_tick_until_it_can_send() {
        let mut p = ready();
        p.machine_state(MachineState::Refill, SubState::RefillStopped);
        p.set_machine_info(Some(1300), Some(1));
        let actions = run(&mut p, T0 + 60 * MIN, T0 + 70 * MIN);
        // Reported once, then retried silently.
        assert_eq!(
            actions,
            vec![(
                T0 + 60 * MIN,
                IdleSleepAction::Blocked {
                    reason: IdleSleepBlock::RefillLatch,
                    state: Some(MachineState::Refill),
                }
            )]
        );
        // Refilled: the next tick sends.
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(
            p.tick(T0 + 70 * MIN + 30_000, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn refill_sleeps_directly_on_firmware_1357_and_up() {
        let mut p = ready();
        p.set_machine_info(Some(1357), Some(1));
        p.machine_state(MachineState::Refill, SubState::RefillStopped);
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn refill_latches_below_1357_unknown_firmware_and_on_bengle() {
        for (build, model) in [
            (Some(1356), Some(1)),
            (None, Some(1)),
            (Some(1400), Some(128)),
        ] {
            let mut p = ready();
            p.set_machine_info(build, model);
            p.machine_state(MachineState::Idle, SubState::RefillStopped);
            assert_eq!(
                p.tick(T0 + 60 * MIN, false),
                IdleSleepAction::Blocked {
                    reason: IdleSleepBlock::RefillLatch,
                    state: Some(MachineState::Idle),
                },
                "{build:?} / {model:?}"
            );
        }
    }

    #[test]
    fn a_confirmed_sleep_is_never_resent() {
        let mut p = ready();
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
        p.machine_state(MachineState::Sleep, SubState::Ready);
        // A link drop and reconnect to the sleeping machine: still quiet.
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(run(&mut p, T0 + 61 * MIN, T0 + 300 * MIN).is_empty());
    }

    #[test]
    fn an_unconfirmed_sleep_gets_one_retry_then_rearms() {
        let mut p = ready();
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
        assert_eq!(p.tick(T0 + 60 * MIN + 30_000, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 61 * MIN, false),
            IdleSleepAction::Sleep { attempt: 2 }
        );
        assert_eq!(p.tick(T0 + 62 * MIN, false), IdleSleepAction::Unconfirmed);
        // A full new countdown, not a send every tick.
        assert!(run(&mut p, T0 + 62 * MIN + 30_000, T0 + 121 * MIN + 30_000).is_empty());
        assert_eq!(
            p.tick(T0 + 122 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    /// A Sleep adopted from the app (a headless Sleep) is lost, then the
    /// machine starts work: no retry lands in the middle of it.
    #[test]
    fn a_retry_never_lands_on_work() {
        for work in [
            MachineState::Busy,
            MachineState::Descale,
            MachineState::Clean,
            MachineState::AirPurge,
        ] {
            let mut p = ready();
            p.note_app_sleep();
            assert_eq!(p.tick(T0 + MIN, false), IdleSleepAction::None, "adopted");
            p.machine_state(work, SubState::Ready);
            assert!(
                run(&mut p, T0 + MIN, T0 + 10 * MIN).is_empty(),
                "{work:?}: no second Sleep"
            );
        }
        // Work the orchestrator holds (a shot, an upload) the same.
        let mut p = ready();
        p.note_app_sleep();
        assert_eq!(p.tick(T0 + MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + MIN + IDLE_SLEEP_CONFIRM_MS, true),
            IdleSleepAction::None,
            "busy: no retry"
        );
        // Back to resting, the countdown runs again in full.
        let restart = T0 + MIN + IDLE_SLEEP_CONFIRM_MS;
        assert!(run(&mut p, restart + 30_000, restart + 59 * MIN).is_empty());
    }

    #[test]
    fn nothing_is_sent_while_disconnected() {
        let mut p = ready();
        p.link(false);
        let actions = run(&mut p, T0 + 60 * MIN, T0 + 200 * MIN);
        assert_eq!(
            actions,
            vec![(
                T0 + 60 * MIN,
                IdleSleepAction::Blocked {
                    reason: IdleSleepBlock::LinkDown,
                    state: None,
                }
            )]
        );
        // Back, but no state yet: still nothing.
        p.link(true);
        assert_eq!(
            p.tick(T0 + 200 * MIN + 30_000, false),
            IdleSleepAction::Blocked {
                reason: IdleSleepBlock::StateUnknown,
                state: None,
            }
        );
        // The reconnect finds it awake: a new episode (#954), so a full
        // "Sleep after" from the reconnect, never a Sleep at once.
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert!(run(&mut p, T0 + 201 * MIN, T0 + 260 * MIN).is_empty());
        assert_eq!(
            p.tick(T0 + 261 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    /// #954 item 1: the link drops mid-countdown; while it is down the DE1
    /// is put to sleep and woken at its button (or a Bengle sleeps on its
    /// own timeout and is woken), so the timer never sees Asleep. The
    /// reconnect comes a minute after that wake, long past "Sleep after"
    /// since the last use Crema saw: the DE1 must not be slept on the next
    /// tick, right after someone woke it.
    #[test]
    fn a_button_wake_the_timer_missed_across_a_drop_is_a_new_episode() {
        for minutes in [15, 60] {
            let mut p = ready();
            p.configure(minutes);
            assert_eq!(p.tick(T0 + 30_000, false), IdleSleepAction::None);
            p.link(false);
            let back = T0 + 30_000 + u64::from(minutes) * MIN + 20 * MIN;
            p.link(true);
            p.machine_state(MachineState::Idle, SubState::Heating);
            let full = u64::from(minutes) * MIN;
            assert!(
                run(&mut p, back, back + full - 30_000).is_empty(),
                "{minutes} min"
            );
            assert_eq!(p.sleep_due_ms(), Some(back + full));
            assert_eq!(
                p.tick(back + full, false),
                IdleSleepAction::Sleep { attempt: 1 }
            );
        }
    }

    /// The same rule never wakes or sleeps an asleep machine: a reconnect
    /// that finds it asleep stays quiet, and its wake later restarts the
    /// countdown as any wake does.
    /// #1026 review 5: a flapping link restarts the user's countdown on
    /// every reconnect (#954), but never the unattended cap: an unattended
    /// wake on Never still sleeps 2 h after its wake, however often the
    /// link comes back in between.
    #[test]
    fn reconnects_never_move_the_unattended_cap() {
        let mut p = unattended_wake();
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        let mut t = T0;
        while t + 10 * MIN < T0 + cap {
            t += 10 * MIN;
            p.link(false);
            p.link(true);
            p.machine_state(MachineState::Idle, SubState::Ready);
            assert_eq!(
                p.tick(t, false),
                IdleSleepAction::None,
                "+{} min",
                (t - T0) / MIN
            );
        }
        assert_eq!(p.sleep_due_ms(), Some(T0 + cap));
        assert_eq!(
            p.tick(T0 + cap, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    /// The same with a finite "Sleep after" on an unattended wake: each
    /// reconnect restarts the user's 60 min, and the cap still bounds it.
    #[test]
    fn the_cap_bounds_a_finite_sleep_after_under_reconnects() {
        let mut p = unattended_wake();
        p.configure(60);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0, false), IdleSleepAction::None);
        let cap = u64::from(UNATTENDED_SLEEP_CAP_MIN) * MIN;
        let mut t = T0;
        let mut slept = None;
        while t < T0 + cap + 30 * MIN {
            t += 30_000;
            if (t - T0).is_multiple_of(40 * MIN) {
                p.link(false);
                p.link(true);
                p.machine_state(MachineState::Idle, SubState::Ready);
            }
            if p.tick(t, false) == (IdleSleepAction::Sleep { attempt: 1 }) {
                slept = Some(t);
                break;
            }
        }
        assert_eq!(slept, Some(T0 + cap));
    }

    /// #1026 review 4: Sleep from Crema's power button, the DE1 confirms it,
    /// and someone wakes it at the group head before the next tick. The
    /// confirmed Sleep consumed the app's request, so the wake starts a
    /// clean countdown: no retry Sleep a minute later.
    #[test]
    fn a_confirmed_app_sleep_leaves_no_stale_retry() {
        let mut p = ready();
        p.note_app_sleep();
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.machine_state(MachineState::Idle, SubState::Heating);
        assert!(run(&mut p, T0 + 30_000, T0 + 60 * MIN).is_empty());
        assert_eq!(
            p.tick(T0 + 60 * MIN + 30_000, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn a_reconnect_to_an_asleep_machine_stays_quiet() {
        let mut p = ready();
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(run(&mut p, T0 + 30_000, T0 + 300 * MIN).is_empty());
        assert_eq!(p.sleep_due_ms(), None);
    }

    #[test]
    fn a_send_lost_to_a_disconnect_is_not_queued() {
        let mut p = ready();
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
        p.link(false);
        assert!(matches!(
            p.tick(T0 + 62 * MIN, false),
            IdleSleepAction::Blocked {
                reason: IdleSleepBlock::LinkDown,
                ..
            }
        ));
    }

    #[test]
    fn never_sleeps_in_an_active_state_and_restarts_after_it() {
        for state in [
            MachineState::Espresso,
            MachineState::Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
            MachineState::SteamRinse,
            MachineState::Descale,
            MachineState::Clean,
            MachineState::AirPurge,
        ] {
            let mut p = ready();
            p.machine_state(state, SubState::Pouring);
            assert!(
                run(&mut p, T0 + 30_000, T0 + 300 * MIN).is_empty(),
                "{state:?}"
            );
            // Back to Idle: the countdown starts from there (stamped at
            // the next tick).
            p.machine_state(MachineState::Idle, SubState::Ready);
            assert_eq!(p.tick(T0 + 301 * MIN, false), IdleSleepAction::None);
            assert_eq!(p.tick(T0 + 360 * MIN, false), IdleSleepAction::None);
            assert_eq!(
                p.tick(T0 + 361 * MIN, false),
                IdleSleepAction::Sleep { attempt: 1 },
                "{state:?}"
            );
        }
    }

    #[test]
    fn never_sleeps_while_busy() {
        // A shot, a profile upload, a guided brew or a maintenance cycle.
        let mut p = ready();
        let mut t = T0;
        while t <= T0 + 300 * MIN {
            assert_eq!(p.tick(t, true), IdleSleepAction::None);
            t += IDLE_SLEEP_TICK_MS;
        }
        assert_eq!(p.tick(T0 + 359 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 360 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn never_is_off() {
        let mut p = ready();
        p.configure(0);
        assert!(run(&mut p, T0, T0 + 1000 * MIN).is_empty());
        // Turning it back on starts a fresh countdown, not an instant sleep.
        p.configure(15);
        assert_eq!(
            p.tick(T0 + 1000 * MIN + 30_000, false),
            IdleSleepAction::None
        );
        assert_eq!(
            p.tick(T0 + 1015 * MIN + 30_000, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn unconfigured_is_inert() {
        let mut p = IdleSleepPolicy::new();
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert!(run(&mut p, T0, T0 + 1000 * MIN).is_empty());
    }

    #[test]
    fn an_external_wake_restarts_the_timer() {
        let mut p = ready();
        assert_eq!(
            p.tick(T0 + 60 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
        p.machine_state(MachineState::Sleep, SubState::Ready);
        // GHC tap at +200 min.
        p.machine_state(MachineState::Idle, SubState::Heating);
        assert_eq!(p.tick(T0 + 200 * MIN, false), IdleSleepAction::None);
        assert_eq!(p.tick(T0 + 259 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 260 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn a_wake_while_disconnected_restarts_on_reconnect() {
        let mut p = ready();
        p.machine_state(MachineState::Sleep, SubState::Ready);
        p.link(false);
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert_eq!(p.tick(T0 + 100 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 + 160 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn an_app_sleep_is_adopted_not_doubled() {
        let mut p = ready();
        // Sleep-on-quit (or the power button) right at expiry.
        p.note_app_sleep();
        assert_eq!(p.tick(T0 + 60 * MIN, false), IdleSleepAction::None);
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(run(&mut p, T0 + 61 * MIN, T0 + 300 * MIN).is_empty());
    }

    #[test]
    fn already_asleep_at_expiry_sends_nothing() {
        let mut p = ready();
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(run(&mut p, T0, T0 + 300 * MIN).is_empty());
    }

    #[test]
    fn a_backwards_clock_does_not_stall_the_countdown() {
        let mut p = ready();
        assert_eq!(p.tick(T0 - 100 * MIN, false), IdleSleepAction::None);
        assert_eq!(
            p.tick(T0 - 40 * MIN, false),
            IdleSleepAction::Sleep { attempt: 1 }
        );
    }

    #[test]
    fn presence_pokes_only_on_activity_throttled_and_never_asleep() {
        let mut p = ready();
        assert!(p.activity(T0 + 1_000));
        assert!(!p.activity(T0 + 10_000), "throttled");
        assert!(p.activity(T0 + 31_000));
        p.machine_state(MachineState::Espresso, SubState::Pouring);
        assert!(!p.activity(T0 + 100_000), "mid-shot");
        p.machine_state(MachineState::Sleep, SubState::Ready);
        assert!(!p.activity(T0 + 200_000), "asleep");
        p.machine_state(MachineState::Idle, SubState::Ready);
        p.link(false);
        assert!(!p.activity(T0 + 300_000), "link down");
        // A fresh link pokes on the first activity, but never by itself.
        p.link(true);
        p.machine_state(MachineState::Idle, SubState::Ready);
        assert!(p.activity(T0 + 300_500));
    }

    #[test]
    fn snapping_to_the_choices() {
        assert_eq!(snap_idle_sleep_minutes(0), 0);
        assert_eq!(snap_idle_sleep_minutes(1), 15);
        assert_eq!(snap_idle_sleep_minutes(20), 15);
        assert_eq!(snap_idle_sleep_minutes(25), 30);
        assert_eq!(snap_idle_sleep_minutes(45), 60, "a tie goes longer");
        assert_eq!(snap_idle_sleep_minutes(50), 60);
        assert_eq!(snap_idle_sleep_minutes(75), 90);
        assert_eq!(snap_idle_sleep_minutes(100), 90);
        assert_eq!(snap_idle_sleep_minutes(110), 120);
        assert_eq!(snap_idle_sleep_minutes(480), 120);
        for c in IDLE_SLEEP_CHOICES_MIN {
            assert_eq!(snap_idle_sleep_minutes(c), c);
        }
    }

    #[test]
    fn migrating_from_the_screensaver_coupling() {
        // A saver the user changed, with the coupling on, carries over.
        assert_eq!(idle_sleep_minutes_from_saver(45, true), 60);
        assert_eq!(idle_sleep_minutes_from_saver(5, true), 15);
        assert_eq!(idle_sleep_minutes_from_saver(60, true), 60);
        assert_eq!(idle_sleep_minutes_from_saver(120, true), 120);
        // The saver at its old default carries nothing: the default.
        assert_eq!(
            idle_sleep_minutes_from_saver(30, true),
            DEFAULT_IDLE_SLEEP_MIN
        );
        // A changed saver with the coupling off: the default.
        assert_eq!(
            idle_sleep_minutes_from_saver(90, false),
            DEFAULT_IDLE_SLEEP_MIN
        );
        // Saver off, or the coupling off: the default.
        assert_eq!(
            idle_sleep_minutes_from_saver(0, true),
            DEFAULT_IDLE_SLEEP_MIN
        );
        assert_eq!(
            idle_sleep_minutes_from_saver(30, false),
            DEFAULT_IDLE_SLEEP_MIN
        );
        assert_eq!(
            idle_sleep_minutes_from_saver(-1, true),
            DEFAULT_IDLE_SLEEP_MIN
        );
    }

    #[test]
    fn inputs_round_trip_as_adjacently_tagged_json() {
        let tick: IdleSleepInput = serde_json::from_str(r#"{"type":"Tick"}"#).unwrap();
        assert_eq!(tick, IdleSleepInput::Tick);
        let cfg: IdleSleepInput =
            serde_json::from_str(r#"{"type":"Configure","content":{"minutes":90}}"#).unwrap();
        assert_eq!(cfg, IdleSleepInput::Configure { minutes: 90 });
        let act: IdleSleepInput =
            serde_json::from_str(r#"{"type":"Activity","content":{"kind":"Touch"}}"#).unwrap();
        assert_eq!(
            act,
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch
            }
        );
        let link: IdleSleepInput =
            serde_json::from_str(r#"{"type":"Link","content":{"ready":true}}"#).unwrap();
        assert_eq!(link, IdleSleepInput::Link { ready: true });
    }
}
