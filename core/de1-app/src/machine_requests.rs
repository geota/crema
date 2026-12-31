//! Machine state requests on their way to the DE1 (F16a): the firmware's
//! profile-download guard, the maintenance "Run now" gate, and the wake hint
//! the shells use to tick the core between their once-a-second ticks.
//!
//! **Profile-download guard** (BC 9788201734; reaprime
//! `ConnectionTimings.profileDownloadGuard`, 500 ms). The DE1 holds
//! `ProfileDownloadInProgress` while a profile downloads and for a short
//! window after the last frame write; a state request inside it is aborted to
//! HeaterDown after preinfuse. So every request — the user's and the core's
//! own — waits while a profile upload is in flight and for
//! [`PROFILE_DOWNLOAD_GUARD`] after it completes. It is **held**: the latest
//! held request replaces an earlier one, and it goes out on the first tick
//! past the window ([`Event::WakeAt`] asks for that tick). A held
//! maintenance release (the cold-maintenance workaround) waits the same way.
//!
//! **Idle is never held.** A Stop must reach the DE1 at once whatever is
//! pending — a group-head shot can start while a profile uploads — so an Idle
//! request bypasses the guard and drops any held request.
//!
//! **A held request is for the machine as it was.** The machine state is
//! recorded when a request is held; if the machine has left that state by
//! the release (a shot started at the group head, a steam session, sleep),
//! the request is dropped, not sent — sending it would bounce the machine
//! through Idle and stop what it is doing — and a maintenance request held
//! from Idle or Sleep can't go out from any other state, so the Run-now gate
//! holds at the release too. A request held longer than
//! [`MAX_HOLD`] (an upload waiting for the machine model) is dropped too.
//! The user's own requests report each of these as
//! [`Event::MachineRequestDropped`]; [`Event::MachineRequestHeld`] tells
//! them one is waiting.
//!
//! **Run-now gate.** The app may request a maintenance cycle (descale, clean,
//! air purge, steam rinse) only with the machine in Idle or Sleep
//! ([`de1_domain::maintenance_request_allowed`], the calibration guard's
//! rule); any other request is refused with
//! [`Event::MachineRequestRefused`] and nothing is written.
//!
//! **Start policy** (#653, #808). A user's flow request (espresso, steam, hot
//! water, flush) always goes out, whatever [`CremaCore::start_policy`] says,
//! as de1app's `start_*` send theirs (`de1plus/machine.tcl`): on a machine
//! that starts flows only from its group head it lights the matching button,
//! and the firmware waits for the press (UL compliance). Only what the core
//! starts by itself (the post-steam purge, the pre-shot flush) waits for a
//! known `AppStart`
//! ([`StartPolicy::core_may_start`](de1_domain::StartPolicy::core_may_start)).
//! An app steam, hot water or flush that a known `AppStart` machine didn't
//! report within [`FLOW_ENTRY_TIMEOUT`](crate::FLOW_ENTRY_TIMEOUT) ends in
//! [`Event::FlowNotEntered`]; on any other machine it gets one quiet
//! [`Event::StartHint`] then, waits
//! [`GROUP_HEAD_PRESS_WAIT`](crate::GROUP_HEAD_PRESS_WAIT), holding machine
//! writes, and ends quietly in [`Event::GroupHeadNotPressed`].
//!
//! **Request gate** (`.scratch/machine-control/DESIGN.md` §3.7). Every
//! machine-state write, the user's and the core's, goes through
//! [`CremaCore::request_state`], the only place one is built (bar the firmware
//! flash's own Sleep). A mirror sends none. Idle with a flow session open, and
//! the user's Idle to a machine that isn't asleep, is [`Command::Stop`], which
//! a shell sends on its urgent lane; a session closing,
//! a link drop and a reset send [`Command::CancelStop`]. The core alone never
//! bounces a flow through Idle, never sleeps a session, and runs maintenance
//! only from Idle or Sleep; a start may bounce its own flush and the flow that
//! ran when Start was tapped. A request released from the guard keeps its
//! standing: it goes out only in the state it was made in.
//!
//! **Wake hint.** Whenever the earliest deadline the core is waiting for
//! changes, it emits [`Event::WakeAt`] with that time (the shell's clock, the
//! one it passes to `on_tick`). The shell keeps one one-shot timer, replaced
//! by each hint, that calls `on_tick` then.

use std::time::Duration;

use de1_domain::{is_run_now_state, maintenance_request_allowed};
use de1_protocol::{MachineState, StateInfo, requested_state};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::one_use::{Prepared, PreparedFor};
use crate::{Command, CoreOutput, CremaCore, Event, WriteTarget};

/// How long after a profile upload completes the DE1 still aborts a state
/// request (BC 9788201734; reaprime `ConnectionTimings.profileDownloadGuard`).
pub const PROFILE_DOWNLOAD_GUARD: Duration = Duration::from_millis(500);

/// The longest a request waits out the guard before it is dropped (an upload
/// that waits for the machine model can take ~10 s).
pub const MAX_HOLD: Duration = Duration::from_secs(3);

/// Why a held machine state request was dropped instead of sent.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum MachineRequestDrop {
    /// The machine left the state it was in when the request was made (a
    /// shot started at the group head, for one).
    StateChanged {
        /// The state it was in.
        from: Option<MachineState>,
        /// The state it is in now.
        to: MachineState,
    },
    /// The profile took longer than [`MAX_HOLD`] to load.
    TookTooLong,
    /// The DE1's link was lost first.
    LinkLost,
}

/// Why a machine state request was refused before it reached the DE1.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum MachineRequestRefusal {
    /// A maintenance cycle needs the machine in Idle or Sleep.
    MachineNotIdle {
        /// The state the machine last reported.
        state: MachineState,
    },
    /// No machine state has been reported yet (fail closed).
    MachineStateUnknown,
    /// The hot water after a shot was asked for a moment ago and may still
    /// start (#864).
    AlreadyStarting,
}

/// The guard's bookkeeping.
#[derive(Debug, Default)]
pub(crate) struct RequestGuard {
    /// When the last profile upload completed.
    upload_completed_at: Option<Duration>,
    /// The request waiting out the guard.
    held: Option<Held>,
    /// The deadline the last [`Event::WakeAt`] asked for.
    wake_sent: Option<Duration>,
    /// A steam rinse this core asked for, so a `Steam` report is read as it.
    steam_rinse: Option<SteamRinseIntent>,
    /// The one request prepared for the shell's queued write ([`crate::one_use`]).
    prepared: Option<Prepared>,
}

/// How long a requested steam rinse may take to start: past this, a `Steam`
/// report is steam again (the request was lost, or the machine refused it).
pub const STEAM_RINSE_ENTER_WINDOW: Duration = Duration::from_secs(5);

/// A steam rinse this core wrote, followed through its life so that a
/// firmware answering it with `Steam` (DE1 build 1359, seen on hardware) is
/// still a rinse: no steam session, no clog check, no post-steam purge.
/// Ported from Decenza `063464fb` (GPL-3.0), which keeps the app's purge
/// intent the same way. A `Steam` nobody asked for (the group head's) is
/// steam as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SteamRinseIntent {
    /// Written at this time; the machine hasn't entered it yet. An Idle or
    /// Sleep report (the machine before it moves) keeps it, for
    /// [`STEAM_RINSE_ENTER_WINDOW`].
    Requested(Duration),
    /// The rinse is running: `Steam` and `SteamRinse` keep it, any other
    /// state ends it.
    Underway,
}

impl CremaCore {
    /// Read `info` as the steam rinse this core asked for, if one stands: a
    /// `Steam` report becomes `SteamRinse`, before the sessions, monitors and
    /// shells see it. Advances the intent on every state report.
    pub(crate) fn read_requested_rinse(&mut self, mut info: StateInfo) -> StateInfo {
        let intent = match self.request_guard.steam_rinse {
            Some(SteamRinseIntent::Requested(at))
                if self.clock >= at + STEAM_RINSE_ENTER_WINDOW =>
            {
                None
            }
            other => other,
        };
        let next = match (intent, info.state) {
            (None, _) => None,
            (Some(_), MachineState::Steam | MachineState::SteamRinse) => {
                Some(SteamRinseIntent::Underway)
            }
            (
                Some(requested @ SteamRinseIntent::Requested(_)),
                MachineState::Idle | MachineState::Sleep,
            ) => Some(requested),
            (Some(_), _) => None,
        };
        self.request_guard.steam_rinse = next;
        if next.is_some() && info.state == MachineState::Steam {
            info.state = MachineState::SteamRinse;
        }
        info
    }

    /// A state write went out: a steam rinse starts its intent, an Idle
    /// (a stop or a cancel) leaves it as it is — a pending one keeps its
    /// window, so a late `Steam` still counts as the rinse but a cancelled
    /// request that never started lapses — and any other request supersedes
    /// it.
    pub(crate) fn note_state_written(&mut self, state: MachineState) {
        // A flow or a maintenance cycle on its way: no flow-calibration write
        // until a report shows the machine took it (#674).
        if is_flow_state(state) {
            self.follow_start_written();
        }
        if !matches!(state, MachineState::Idle | MachineState::Sleep) {
            let from = self.last_state.map(|s| s.state);
            self.flow_cal.requested = Some((state, from, self.clock + self.request_hold()));
        }
        self.request_guard.steam_rinse = match (state, self.request_guard.steam_rinse) {
            (MachineState::SteamRinse, _) => Some(SteamRinseIntent::Requested(self.clock)),
            (MachineState::Idle, intent) => intent,
            _ => None,
        };
    }

    /// The link is gone: a rinse asked for on it is over.
    pub(crate) fn forget_steam_rinse(&mut self) {
        self.request_guard.steam_rinse = None;
    }
}

/// The states the DE1 enters only from Idle, and in which water flows.
fn is_flow_state(state: MachineState) -> bool {
    matches!(
        state,
        MachineState::Espresso
            | MachineState::Steam
            | MachineState::HotWater
            | MachineState::HotWaterRinse
    )
}

/// Who asked for a machine state request, for the request gate
/// ([`CremaCore::request_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Initiator {
    /// The user: a control, or one relayed from a peer.
    User,
    /// The app's own shot start: its flush and its Espresso, which may bounce
    /// the flow that was running when the user tapped Start.
    Start,
    /// The core on its own: a stop, a skip, the purge, idle sleep or a
    /// maintenance release.
    Core,
}

/// How a request's write leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Leaves {
    /// Now, and counted as sent.
    Now,
    /// Only prepared ([`crate::one_use`]), and not counted yet. `admission`:
    /// the token the shell asks with; `None`, the asker's own call admits it.
    Prepared { admission: Option<String> },
}

/// A request waiting out the guard.
#[derive(Debug, Clone, Copy)]
struct Held {
    state: MachineState,
    /// The machine state when it was held.
    from: Option<MachineState>,
    /// When it was held.
    at: Duration,
    /// Who asked for it.
    initiator: Initiator,
    /// The power intent it carries (the power button's Sleep, or a wake of
    /// a sleeping machine): it dies with it.
    intent: Option<u32>,
}

/// Where the guard stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guard {
    /// Requests go out now.
    Clear,
    /// A profile upload is in flight: requests wait for it.
    Uploading,
    /// Requests wait until this time.
    Until(Duration),
}

/// The one machine-state write: the requested-state characteristic.
/// `admission`: see [`Command::WriteCharacteristic`].
pub(crate) fn push_requested_state(
    state: MachineState,
    admission: Option<String>,
    out: &mut CoreOutput,
) {
    out.commands.push(Command::WriteCharacteristic {
        target: WriteTarget::De1RequestedState,
        data: vec![requested_state(state)],
        token: admission,
    });
}

impl CremaCore {
    /// Where the profile-download guard stands at the core's clock.
    pub(crate) fn guard(&self) -> Guard {
        if self.profile_upload_in_progress() {
            return Guard::Uploading;
        }
        match self.request_guard.upload_completed_at {
            Some(at) if self.clock < at + PROFILE_DOWNLOAD_GUARD => {
                Guard::Until(at + PROFILE_DOWNLOAD_GUARD)
            }
            _ => Guard::Clear,
        }
    }

    /// A profile upload completed at `now`: the guard window opens.
    pub(crate) fn note_upload_completed(&mut self, now: Duration, out: &mut CoreOutput) {
        self.request_guard.upload_completed_at = Some(now);
        self.emit_wake(out);
    }

    /// The Run-now gate: `Some` (the refusal) when `state` is a maintenance
    /// cycle and the machine is not in Idle or Sleep.
    pub(crate) fn refuse_run_now(&self, state: MachineState) -> Option<CoreOutput> {
        if !is_run_now_state(state) {
            return None;
        }
        let current = self.last_state.map(|info| info.state);
        if maintenance_request_allowed(current) {
            return None;
        }
        let reason = current.map_or(MachineRequestRefusal::MachineStateUnknown, |state| {
            MachineRequestRefusal::MachineNotIdle { state }
        });
        let mut out = CoreOutput::default();
        out.events
            .push(Event::MachineRequestRefused { state, reason });
        Some(out)
    }

    /// Send `state` through the guard: Idle at once (dropping a held
    /// request), anything else at once when the guard is clear, else held,
    /// carrying power intent `intent` if any. A user's held or dropped
    /// request is reported. `Some(true)`: it went out; `Some(false)`: held;
    /// `None`: refused.
    pub(crate) fn issue_state_request(
        &mut self,
        state: MachineState,
        initiator: Initiator,
        intent: Option<u32>,
        out: &mut CoreOutput,
    ) -> Option<bool> {
        self.invalidate_prepared_state();
        let issued = if state == MachineState::Idle || self.guard() == Guard::Clear {
            self.clear_held_request();
            self.request_state(state, initiator, out).then_some(true)
        } else {
            // A runner Start binds the request it holds after this.
            self.recipe_pour_binding = None;
            self.request_guard.held = Some(Held {
                state,
                from: self.last_state.map(|info| info.state),
                at: self.clock,
                initiator,
                intent,
            });
            if initiator == Initiator::User {
                out.events.push(Event::MachineRequestHeld { state });
            }
            Some(false)
        };
        self.emit_wake(out);
        issued
    }

    /// A held request goes out once the guard is clear — unless the machine
    /// has moved on or it waited longer than [`MAX_HOLD`]. Run on every tick
    /// and whenever an upload ends. (A maintenance request passed the Run-now
    /// gate when it was held; with the machine still in that state, the gate
    /// still passes, and any other state drops it here.)
    /// A remote's Start stops waiting once its tap is too old: a held pour or
    /// steam here, a shot at any stage before its first write.
    pub(crate) fn drive_held_request(&mut self, out: &mut CoreOutput) {
        if self.start_expired(self.recipe_shot_binding.as_ref()) {
            self.drop_left_start();
            self.report_left_start(out);
        }
        if let Some(held) = self.request_guard.held {
            let current = self.last_state.map(|info| info.state);
            let clear = self.guard() == Guard::Clear;
            let drop = if current != held.from {
                current.map(|to| MachineRequestDrop::StateChanged {
                    from: held.from,
                    to,
                })
            } else if !clear && self.clock >= held.at + MAX_HOLD
                || self.start_expired(self.recipe_pour_binding.as_ref())
            {
                Some(MachineRequestDrop::TookTooLong)
            } else {
                None
            };
            if let Some(reason) = drop {
                self.take_held_request();
                if held.initiator == Initiator::User {
                    out.events.push(Event::MachineRequestDropped {
                        state: held.state,
                        reason,
                    });
                }
            } else if clear && !self.held_start_holds(held) {
                // A runner Start for a run or step since replaced: it goes
                // no further (`origins`).
                self.drop_left_start();
                self.report_left_start(out);
            } else if clear {
                // A runner Start's pour or steam, if it is bound, retries as the
                // runner's Start, never as this request.
                self.recipe_flow_request = self.recipe_pour_binding.take().is_some();
                if held.state == MachineState::Espresso {
                    // Espresso goes out: the start is the machine's now.
                    self.recipe_shot_binding = None;
                }
                self.clear_held_request();
                // The release keeps the request's standing: the machine is
                // still in the state it was tapped in (a change drops it, and
                // the user hears), so the user's intent still stands. A power
                // intent it carries is still current (it would have taken
                // the request with it).
                let sent = self.request_state(held.state, held.initiator, out);
                self.recipe_flow_request = false;
                if let Some(id) = held.intent {
                    self.power_request_issued(id, sent.then_some(true));
                }
                // The profile sync waited for it — but not after a flow
                // state: the last state report still reads Idle, and an
                // upload must not chase a machine entering Steam (F7.5). The
                // next state report or tick decides.
                if !is_flow_state(held.state) {
                    self.drive_profile_sync(out);
                }
            }
        }
        self.emit_wake(out);
    }

    /// The request gate (`DESIGN.md` §3.7): every machine-state write goes
    /// through here, and only here builds one. Returns whether anything was
    /// sent.
    ///
    /// - A mirror sends nothing, whoever asked.
    /// - A flow state the core starts by itself (the post-steam purge) only
    ///   on a known `AppStart`
    ///   ([`StartPolicy::core_may_start`](de1_domain::StartPolicy::core_may_start));
    ///   the user's and a start's go out under every policy (#808).
    /// - Idle with a flow session open is [`Command::Stop`], and so is the
    ///   user's Idle with none (X60), unless the machine sleeps: that Idle
    ///   is a wake, a plain write.
    /// - Sleep with a session open only from the user (the power button).
    /// - A maintenance cycle only from Idle or Sleep.
    /// - A flow state from Idle is written; from anything else it goes via
    ///   Idle first (the DE1 only enters a flow state from Idle). Bouncing
    ///   another flow needs the user, or a start bouncing its own flush or the
    ///   flow that ran when Start was tapped; the core alone never does, and a
    ///   start refused here is over.
    pub(crate) fn request_state(
        &mut self,
        state: MachineState,
        initiator: Initiator,
        out: &mut CoreOutput,
    ) -> bool {
        self.request_state_inner(state, initiator, out, Leaves::Now)
    }

    /// Shared admission fence for delayed one-way commands (notification
    /// sleep, headless sleep and wake, the schedule's wake and sleep). No
    /// core state request or shot may be pending.
    pub(crate) fn quiet_dispatch_ready(&self) -> bool {
        !self.read_only
            && self.link.state_seen
            && !self.link.headless_written
            && self.idle_sleep.link_ready()
            && !self.state_write_contended()
            && !self.firmware_locks_writes()
    }

    /// Something in flight that a Sleep or a wake the core sends by itself
    /// could race: a shot or a start on its way, a state request the machine
    /// hasn't shown taken yet, a held request, a profile upload and its
    /// guard window. The one predicate behind every core-initiated state
    /// write: the quiet commands above, the schedule, and the idle sleep,
    /// whose countdown it pins (#1026 review 6). The last report may still
    /// say Idle while one of these is on its way.
    pub(crate) fn state_write_contended(&self) -> bool {
        self.session.is_some()
            || self.shot_starting()
            || self.state_request_outstanding()
            || self.request_held()
            || self.guard() != Guard::Clear
    }

    /// Build the usual request, but defer its write accounting until the
    /// shell reaches transport entry. Only one such quiet command can stand.
    /// The caller binds its own immutable receipt to this preparation.
    /// `shell_asks`: the write names the token, for the shell to ask with.
    pub(crate) fn prepare_guarded_state(
        &mut self,
        state: MachineState,
        token: String,
        intent: u32,
        shell_asks: bool,
        out: &mut CoreOutput,
    ) -> bool {
        let admission = shell_asks.then(|| token.clone());
        if !matches!(
            state,
            MachineState::Sleep | MachineState::Idle | MachineState::SchedIdle
        ) || !self.quiet_dispatch_ready()
            || !self.request_state_inner(
                state,
                Initiator::Core,
                out,
                Leaves::Prepared { admission },
            )
        {
            return false;
        }
        self.set_prepared(Prepared {
            state,
            token,
            whom: PreparedFor::Power(intent),
        });
        true
    }

    pub(crate) fn set_prepared(&mut self, prepared: Prepared) {
        self.request_guard.prepared = Some(prepared);
    }

    /// Whom the request under `token` was prepared for, if it still stands.
    pub(crate) fn prepared_for(&self, token: &str) -> Option<PreparedFor> {
        self.request_guard
            .prepared
            .as_ref()
            .filter(|p| p.token == token)
            .map(|p| p.whom)
    }

    /// The deadline of a prepared water, if that is what stands.
    pub(crate) fn prepared_water_until(&self) -> Option<Duration> {
        match self.request_guard.prepared.as_ref()?.whom {
            PreparedFor::Water { until } => Some(until),
            PreparedFor::Power(_) => None,
        }
    }

    /// The wake or sleep prepared under `token`, if that is the preparation.
    pub(crate) fn prepared_target(&self, token: &str) -> Option<MachineState> {
        self.request_guard
            .prepared
            .as_ref()
            .filter(|p| p.token == token && matches!(p.whom, PreparedFor::Power(_)))
            .map(|p| p.state)
    }

    /// Consume only the matching preparation. The caller reruns its fence
    /// before accounting; this never builds another write.
    pub(crate) fn take_prepared_state(&mut self, state: MachineState, token: &str) -> bool {
        if !self
            .request_guard
            .prepared
            .as_ref()
            .is_some_and(|p| p.state == state && p.token == token)
        {
            return false;
        }
        self.invalidate_prepared_state();
        true
    }

    /// Power intent `intent` ended: what was prepared for it goes with it,
    /// and what was held for it too with `held`.
    pub(crate) fn drop_requests_of(&mut self, intent: u32, held: bool) {
        if self
            .request_guard
            .prepared
            .as_ref()
            .is_some_and(|p| p.whom == PreparedFor::Power(intent))
        {
            self.invalidate_prepared_state();
        }
        if held
            && self
                .request_guard
                .held
                .is_some_and(|held| held.intent == Some(intent))
        {
            self.clear_held_request();
        }
    }

    /// A prepared command waits for the shell's final admission: nothing
    /// else goes out ahead of it.
    pub(crate) fn state_prepared(&self) -> bool {
        self.request_guard.prepared.is_some()
    }

    pub(crate) fn invalidate_prepared_state(&mut self) {
        self.request_guard.prepared = None;
    }

    fn request_state_inner(
        &mut self,
        state: MachineState,
        initiator: Initiator,
        out: &mut CoreOutput,
        leaves: Leaves,
    ) -> bool {
        self.invalidate_prepared_state();
        if self.read_only {
            return false;
        }
        // What the core starts by itself waits for a machine known to take
        // the app's start: on a group-head machine it would light a button
        // nobody asked for (#808), and an unread word may be one (#811).
        if is_flow_state(state)
            && initiator == Initiator::Core
            && !self.start_policy().core_may_start()
        {
            return false;
        }
        let current = self.last_state.map(|info| info.state);
        let session_open = self.session.is_some();
        // The user's Stop goes on the urgent lane, ahead of a profile upload
        // or anything else queued, with a session open or not: the run may
        // have ended under the finger, and a Stop is never delayed (X60).
        // Idle to a sleeping machine is a wake, a plain write.
        let asleep = matches!(
            current,
            Some(MachineState::Sleep | MachineState::GoingToSleep)
        );
        if state == MachineState::Idle
            && (session_open || (initiator == Initiator::User && !asleep))
        {
            out.commands.push(Command::Stop);
            self.note_state_written(state);
            return true;
        }
        if state == MachineState::Sleep && session_open && initiator != Initiator::User {
            return false;
        }
        if is_run_now_state(state) && !maintenance_request_allowed(current) {
            return false;
        }
        // A flow goes out as de1app's `start_espresso`, `start_steam`,
        // `start_water` and `start_flush` send it on every machine, a
        // group-head one included (`de1plus/machine.tcl:800-816, 867-883,
        // 1073-1097, 1140-1156`): the go-idle bounce unless the machine is
        // known Idle, then the flow state (#808). From Sleep the bounce wakes
        // it (#811); on a group-head machine the flow state lights the
        // matching button, and the firmware waits for the press. decaid
        // (d86e830d) writes the requested state the same way whatever the
        // GHC (`unified_de1.dart:363-368`) and documents the firmware's side:
        // a remote start on an active-GHC machine "only arms the ready state,
        // shown as a white group-head indication" (`doc/device-notes/de1.md:
        // 56-62`). Decenza sends starts only when headless.
        if is_flow_state(state) && current != Some(MachineState::Idle) {
            if let Some(running) = current.filter(|s| s.is_flow_state())
                && !self.may_bounce(running, initiator)
            {
                if initiator == Initiator::Start {
                    self.start_refused_by_flow(running, out);
                }
                return false;
            }
            push_requested_state(MachineState::Idle, None, out);
        }
        // The pending packet goes between the Idle bounce and the pour, so
        // "change the profile, then tap Hot water" pours the new target. It
        // arms nothing: the stop is armed from the state notification, for
        // every initiator.
        if state == MachineState::HotWater {
            self.drive_shot_settings_for_pour(out);
        }
        let account = leaves == Leaves::Now;
        let admission = match leaves {
            Leaves::Now => None,
            Leaves::Prepared { admission } => admission,
        };
        push_requested_state(state, admission, out);
        if state == MachineState::SkipToNext {
            self.note_step_skipped(initiator);
        }
        if state == MachineState::Espresso {
            self.starter.asked();
        }
        if account {
            self.note_state_written(state);
            if state == MachineState::HotWaterRinse {
                self.start_on_flush_written();
            }
            if initiator == Initiator::User {
                self.note_flow_requested(state);
            }
        }
        true
    }

    /// A skip went out: the running shot records the step it leaves, and the
    /// weight it was for when Crema sent it by itself. A retry for the same
    /// step is the same skip.
    fn note_step_skipped(&mut self, initiator: Initiator) {
        if self.shot_started.is_none() {
            return;
        }
        let Some((step, grams)) = self.step_weight.current_step() else {
            return;
        };
        if self.shot_step_skips.iter().all(|s| s.step != step) {
            self.shot_step_skips
                .push(de1_domain::step_endings::StepSkip {
                    step,
                    grams: grams.filter(|_| initiator == Initiator::Core),
                });
        }
    }

    /// Whether `initiator` may bounce the `running` flow through Idle.
    fn may_bounce(&self, running: MachineState, initiator: Initiator) -> bool {
        match initiator {
            Initiator::User => true,
            Initiator::Start => self.start_may_bounce(running),
            Initiator::Core => false,
        }
    }

    /// The request waiting out the guard carries power intent `intent`.
    pub(crate) fn holds_request_of(&self, intent: u32) -> bool {
        self.request_guard
            .held
            .is_some_and(|held| held.intent == Some(intent))
    }

    /// A request is waiting out the guard.
    pub(crate) fn request_held(&self) -> bool {
        self.request_guard.held.is_some()
    }

    /// The state the held request asks for.
    pub(crate) fn held_state(&self) -> Option<MachineState> {
        self.request_guard.held.map(|held| held.state)
    }

    /// The held request is dropped (the link is gone, the machine moved
    /// on, it waited too long, or something supersedes it): the power intent
    /// it carries ends with it.
    ///
    /// For a lost link, the person whose request it was is told.
    pub(crate) fn held_request_lost_link(&mut self, out: &mut CoreOutput) {
        if let Some(held) = self.request_guard.held
            && held.initiator == Initiator::User
        {
            out.events.push(Event::MachineRequestDropped {
                state: held.state,
                reason: MachineRequestDrop::LinkLost,
            });
        }
        self.drop_held_request();
    }

    /// [`held_request_lost_link`](Self::held_request_lost_link) without a
    /// word: a reset, or something that supersedes it.
    pub(crate) fn drop_held_request(&mut self) {
        self.invalidate_prepared_state();
        self.request_guard.wake_sent = None;
        self.take_held_request();
    }

    /// The held request still addresses its run and step, when a runner's
    /// Start is what is held: a shot's Espresso or pre-shot flush, a pour or
    /// a steam. A shot's goes no further than its start, either.
    fn held_start_holds(&self, held: Held) -> bool {
        if held.initiator == Initiator::Start {
            return self.start_running() && self.shot_binding_holds();
        }
        let kind = match held.state {
            MachineState::Steam => de1_domain::MachineSession::Steam,
            _ => de1_domain::MachineSession::Water,
        };
        self.recipe_start_binding_holds(self.recipe_pour_binding.as_ref(), kind)
    }

    /// The recipe run just changed (`run_slot`): a runner's Start not yet
    /// sent for a step it left (Skip, Back, Pause, End, another run) is
    /// dropped now, so coming back to that step takes a new tap. A request
    /// the machine itself moved on from is left to
    /// [`drive_held_request`](Self::drive_held_request), which says why.
    pub(crate) fn drop_left_start(&mut self) {
        if let Some(held) = self.request_guard.held
            && held.from == self.last_state.map(|info| info.state)
            && !self.held_start_holds(held)
        {
            self.drop_held_request();
        }
        self.drop_left_shot_start();
    }

    /// Nothing is held any more, so no runner's Start is bound to it either:
    /// left behind, a remote's would ask for a tick in the past for good. The
    /// only place that empties the slot.
    fn clear_held_request(&mut self) -> Option<Held> {
        self.recipe_pour_binding = None;
        self.request_guard.held.take()
    }

    /// Drop the held request, and the power intent it carries.
    fn take_held_request(&mut self) {
        if let Some(id) = self.clear_held_request().and_then(|held| held.intent) {
            self.power_request_issued(id, None);
        }
    }

    /// The earliest time the core needs a tick for.
    pub(crate) fn next_deadline(&self) -> Option<Duration> {
        let waiting = self.request_guard.held.is_some() || self.maintenance_waits_for_guard();
        let guard = match (waiting, self.guard()) {
            (true, Guard::Until(at)) => Some(at),
            // Clear already: as soon as possible.
            (true, Guard::Clear) => Some(self.clock),
            _ => None,
        };
        // A held request's hold limit.
        let limit = self.request_guard.held.map(|held| held.at + MAX_HOLD);
        let guard = match (guard, limit) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let guard = match (guard, self.remote_start_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let guard = match (guard, self.shot_start_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let guard = match (guard, self.stop_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // A scale button's pending LCD-off (`scale_buttons`).
        let guard = match (guard, self.scale_buttons.deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // The start policy's GhcInfo re-read (`ghc_read`).
        let guard = match (guard, self.ghc_read_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // A settling or retrying desired profile uploads at its deadline, one
        // held by a wake when that ends (#768).
        let guard = match (guard, self.profile_upload_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // A grinder's handshake held by a firmware flash (#969).
        let guard = match (guard, self.held_handshake_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // A tapped Wake that ran out is said on time (#1301).
        let guard = match (guard, self.tapped_wake_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // The water after a shot (#864).
        let guard = match (guard, self.follow_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // A session's silent scale link turns dead on time (#706).
        match (guard, self.scale_dead_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// A tick arrived: ask again for the next deadline, even an unchanged
    /// one — the shell's timer may have fired early against the core's clock,
    /// and a request must not wait for the next regular tick.
    pub(crate) fn rearm_wake(&mut self, out: &mut CoreOutput) {
        self.request_guard.wake_sent = None;
        self.emit_wake(out);
    }

    /// Emit [`Event::WakeAt`] when the earliest deadline changed.
    pub(crate) fn emit_wake(&mut self, out: &mut CoreOutput) {
        let next = self.next_deadline();
        if next == self.request_guard.wake_sent {
            return;
        }
        self.request_guard.wake_sent = next;
        if let Some(at) = next {
            out.events.push(Event::WakeAt {
                at_ms: at.as_secs_f64() * 1000.0,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use de1_domain::{BrewDefaults, blank_profile, to_wire};
    use de1_protocol::{MachineState, requested_state};

    use super::*;
    use crate::Source;

    const IDLE: [u8; 2] = [2, 0];
    const ESPRESSO: [u8; 2] = [4, 4];

    fn state_writes(out: &CoreOutput) -> Vec<u8> {
        out.state_requests()
    }

    fn wakes(out: &CoreOutput) -> Vec<f64> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::WakeAt { at_ms } => Some(*at_ms),
                _ => None,
            })
            .collect()
    }

    fn held(out: &CoreOutput) -> Vec<MachineState> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::MachineRequestHeld { state } => Some(*state),
                _ => None,
            })
            .collect()
    }

    /// An idle, model-known core with a profile upload in flight (started at
    /// `at_ms`); returns the upload's writes.
    fn uploading(at_ms: u64) -> (CremaCore, CoreOutput) {
        let mut core = CremaCore::new_app_start(1);
        let _ = core.on_notification(Source::De1State, &IDLE, at_ms);
        let profile = to_wire(&blank_profile(&BrewDefaults::default()));
        let upload = core
            .upload_profile(&profile, Duration::from_millis(at_ms))
            .unwrap();
        assert!(core.profile_upload_in_progress());
        (core, upload)
    }

    /// Ack every write of `upload` at `at_ms`: the upload completes then.
    fn complete(core: &mut CremaCore, upload: &CoreOutput, at_ms: u64) -> CoreOutput {
        let mut last = CoreOutput::default();
        for c in &upload.commands {
            if let Command::WriteCharacteristic { target, data, .. } = c {
                let source = match target {
                    WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                    WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                    _ => continue,
                };
                last = core.on_notification(source, data, at_ms);
            }
        }
        assert!(!core.profile_upload_in_progress());
        last
    }

    /// AC-F16.2: a request during an upload waits for it and the 500 ms
    /// after; one inside the window waits for the rest of it. The core asks
    /// for the tick that releases it (AC-F16.1).
    #[test]
    fn f16_2_requests_wait_out_the_profile_download_guard() {
        let (mut core, upload) = uploading(1_000);
        let out = core.request_machine_state(MachineState::Steam);
        assert_eq!(
            state_writes(&out),
            Vec::<u8>::new(),
            "held during the upload"
        );
        assert_eq!(held(&out), vec![MachineState::Steam]);
        assert_eq!(
            wakes(&out),
            vec![4_000.0],
            "its hold limit, while it uploads"
        );
        let done = complete(&mut core, &upload, 1_200);
        assert_eq!(wakes(&done), vec![1_700.0], "the guard's end");
        assert!(state_writes(&core.on_tick(1_699)).is_empty());
        assert_eq!(
            state_writes(&core.on_tick(1_700)),
            vec![requested_state(MachineState::Steam)]
        );
        // Inside the window of a later upload's completion.
        let (mut core, upload) = uploading(5_000);
        let _ = complete(&mut core, &upload, 5_100);
        let _ = core.on_tick(5_300);
        let out = core.request_machine_state(MachineState::HotWater);
        assert!(state_writes(&out).is_empty());
        assert_eq!(
            state_writes(&core.on_tick(5_600)),
            vec![requested_state(MachineState::HotWater)]
        );
        // Past the window: at once.
        let out = core.request_machine_state(MachineState::Steam);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Steam)]
        );
        assert!(held(&out).is_empty());
    }

    /// AC-F16.2: the latest held request wins, and the wake hint is not
    /// repeated for the same deadline.
    #[test]
    fn f16_2_a_newer_request_replaces_a_held_one() {
        let (mut core, upload) = uploading(1_000);
        let _ = complete(&mut core, &upload, 1_100);
        let first = core.request_machine_state(MachineState::Steam);
        let second = core.request_machine_state(MachineState::HotWater);
        assert!(state_writes(&first).is_empty() && state_writes(&second).is_empty());
        assert!(wakes(&second).is_empty(), "same deadline, no second hint");
        assert_eq!(
            state_writes(&core.on_tick(1_600)),
            vec![requested_state(MachineState::HotWater)]
        );
        assert!(state_writes(&core.on_tick(2_600)).is_empty(), "sent once");
    }

    /// AC-F16.2 (lead's guarantee): Idle is never held — not behind an
    /// upload, not behind the window — and drops a held request, also when a
    /// group-head shot started during the upload.
    #[test]
    fn f16_2_idle_is_never_held() {
        let (mut core, upload) = uploading(1_000);
        let _ = core.request_machine_state(MachineState::Steam);
        // A shot started at the group head while the profile uploads.
        let _ = core.on_notification(Source::De1State, &ESPRESSO, 1_050);
        let out = core.request_machine_state(MachineState::Idle);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Idle)],
            "Stop goes out at once"
        );
        assert!(held(&out).is_empty());
        let _ = complete(&mut core, &upload, 1_100);
        assert!(
            state_writes(&core.on_tick(1_700)).is_empty(),
            "the held Steam was dropped"
        );
        // Inside the window too.
        let (mut core, upload) = uploading(3_000);
        let _ = complete(&mut core, &upload, 3_100);
        let out = core.request_machine_state(MachineState::Idle);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Idle)]
        );
    }

    /// A held request is for this link: a drop discards it.
    #[test]
    fn a_link_drop_discards_a_held_request() {
        let (mut core, upload) = uploading(1_000);
        let _ = complete(&mut core, &upload, 1_100);
        let _ = core.request_machine_state(MachineState::Steam);
        let _ = core.de1_link_lost();
        let _ = core.on_notification(Source::De1State, &IDLE, 1_200);
        assert!(state_writes(&core.on_tick(2_000)).is_empty());
    }

    /// An upload that fails leaves nothing to wait for: the held request goes
    /// out on the tick asked for at once.
    #[test]
    fn a_failed_upload_releases_a_held_request() {
        let (mut core, _upload) = uploading(1_000);
        let _ = core.request_machine_state(MachineState::Steam);
        let out = core.cancel_profile_upload();
        assert_eq!(wakes(&out), vec![1_000.0], "a tick now");
        assert_eq!(
            state_writes(&core.on_tick(1_001)),
            vec![requested_state(MachineState::Steam)]
        );
    }

    /// AC-F16.4: a maintenance cycle only from Idle or Sleep; otherwise a
    /// refusal and nothing written.
    #[test]
    fn f16_4_maintenance_requests_need_idle_or_sleep() {
        let mut core = CremaCore::new_app_start(1);
        for state in [
            MachineState::Descale,
            MachineState::Clean,
            MachineState::AirPurge,
            MachineState::SteamRinse,
        ] {
            let out = core.request_machine_state(state);
            assert!(out.commands.is_empty(), "{state:?}");
            assert!(out.events.contains(&Event::MachineRequestRefused {
                state,
                reason: MachineRequestRefusal::MachineStateUnknown
            }));
        }
        let _ = core.on_notification(Source::De1State, &ESPRESSO, 1_000);
        let out = core.request_machine_state(MachineState::SteamRinse);
        assert!(out.commands.is_empty());
        assert!(out.events.contains(&Event::MachineRequestRefused {
            state: MachineState::SteamRinse,
            reason: MachineRequestRefusal::MachineNotIdle {
                state: MachineState::Espresso
            }
        }));
        // Idle and Sleep are allowed (SteamRinse is a plain write).
        for packet in [IDLE, [0, 0]] {
            let _ = core.on_notification(Source::De1State, &packet, 2_000);
            let out = core.request_machine_state(MachineState::SteamRinse);
            assert!(
                state_writes(&out).contains(&requested_state(MachineState::SteamRinse)),
                "{packet:?}"
            );
        }
        // Other requests are not gated.
        let _ = core.on_notification(Source::De1State, &ESPRESSO, 3_000);
        assert!(
            !core
                .request_machine_state(MachineState::Idle)
                .commands
                .is_empty()
        );
    }

    /// The profile sync starts no upload while a request is held: the request
    /// goes first.
    #[test]
    fn f16_2_no_upload_starts_while_a_request_is_held() {
        let (mut core, upload) = uploading(1_000);
        let _ = complete(&mut core, &upload, 1_100);
        let _ = core.request_machine_state(MachineState::Sleep);
        let _ = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 1_200);
        let profile = blank_profile(&BrewDefaults::default());
        let out = core.set_desired_profile_settled(
            Some(&profile),
            &de1_domain::CupChanges::default(),
            Duration::from_millis(1_300),
        );
        assert!(!core.profile_upload_in_progress(), "{:?}", out.events);
        let out = core.on_tick(1_600);
        assert_eq!(state_writes(&out)[0], requested_state(MachineState::Sleep));
        assert!(core.profile_upload_in_progress(), "then the sync uploads");
    }

    /// Validation P1 (F16a): a request held from Idle is dropped, not sent,
    /// when the machine has left Idle by the release — a shot started at the
    /// group head must not be bounced through Idle. One case per state.
    #[test]
    fn f16_2_a_held_request_never_stops_a_group_head_shot() {
        for state in [
            MachineState::Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
            MachineState::Sleep,
        ] {
            let (mut core, upload) = uploading(1_000);
            let out = core.request_machine_state(state);
            assert!(state_writes(&out).is_empty(), "{state:?} held");
            // The user presses Espresso at the group head.
            let _ = core.on_notification(Source::De1State, &ESPRESSO, 1_100);
            let done = complete(&mut core, &upload, 1_200);
            let mut writes = state_writes(&done);
            let release = core.on_tick(1_700);
            writes.extend(state_writes(&release));
            writes.extend(state_writes(&core.on_tick(5_000)));
            assert!(
                writes.is_empty(),
                "{state:?}: nothing written, got {writes:?}"
            );
            assert!(
                release.events.contains(&Event::MachineRequestDropped {
                    state,
                    reason: MachineRequestDrop::StateChanged {
                        from: Some(MachineState::Idle),
                        to: MachineState::Espresso,
                    },
                }),
                "{state:?}: {:?}",
                release.events
            );
        }
    }

    /// A held request goes with the link it was made on, and the user is told.
    #[test]
    fn a_held_request_is_dropped_with_the_link() {
        let (mut core, _) = uploading(1_000);
        let _ = core.request_machine_state(MachineState::Steam);
        let dropped = Event::MachineRequestDropped {
            state: MachineState::Steam,
            reason: MachineRequestDrop::LinkLost,
        };
        assert!(core.de1_link_lost().events.contains(&dropped));
        assert!(!core.de1_link_lost().events.contains(&dropped), "told once");
        let back = core.on_notification(Source::De1State, &[2, 0], 1_500);
        assert!(state_writes(&back).is_empty());
        assert!(
            !state_writes(&core.on_tick(5_000)).contains(&requested_state(MachineState::Steam))
        );
    }

    /// Validation P2 (F16a): a request is held at most 3 s; then it is dropped
    /// and the user told, not sent by surprise later.
    #[test]
    fn f16_2_a_long_hold_is_dropped_after_3_s() {
        let (mut core, upload) = uploading(1_000);
        let _ = core.request_machine_state(MachineState::Steam);
        assert!(
            core.on_tick(3_999)
                .events
                .iter()
                .all(|e| !matches!(e, Event::MachineRequestDropped { .. }))
        );
        let out = core.on_tick(4_000);
        assert!(out.events.contains(&Event::MachineRequestDropped {
            state: MachineState::Steam,
            reason: MachineRequestDrop::TookTooLong,
        }));
        let _ = complete(&mut core, &upload, 9_000);
        assert!(
            state_writes(&core.on_tick(10_000)).is_empty(),
            "never sent later"
        );
    }

    /// Validation P3 (F16a): a tick before the deadline asks for it again, so a
    /// shell timer that fired early can't strand a held request.
    #[test]
    fn an_early_tick_asks_for_the_deadline_again() {
        let (mut core, upload) = uploading(1_000);
        let _ = complete(&mut core, &upload, 1_100);
        let first = core.request_machine_state(MachineState::Steam);
        assert_eq!(wakes(&first), vec![1_600.0]);
        assert_eq!(wakes(&core.on_tick(1_500)), vec![1_600.0], "asked again");
        assert_eq!(
            state_writes(&core.on_tick(1_600)),
            vec![requested_state(MachineState::Steam)]
        );
    }

    /// The core's own requests (a shot start's, the purge's) are not reported
    /// to the user as held or dropped.
    #[test]
    fn only_the_users_requests_are_reported() {
        let (mut core, _upload) = uploading(1_000);
        let mut out = CoreOutput::default();
        let _ =
            core.issue_state_request(MachineState::HotWaterRinse, Initiator::Core, None, &mut out);
        assert!(held(&out).is_empty());
        let _ = core.on_notification(Source::De1State, &ESPRESSO, 1_100);
        let out = core.on_tick(1_200);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::MachineRequestDropped { .. }))
        );
        assert!(state_writes(&out).is_empty());
    }

    /// Validation P2 (F16): releasing a held flow request starts no profile
    /// upload in the same output — the last report still reads Idle, and the
    /// header must not chase a machine entering Steam (F7.5).
    #[test]
    fn releasing_a_flow_request_starts_no_upload_with_it() {
        use de1_domain::{ConnectSweepSettings, CupChanges};
        let mut core = CremaCore::new_app_start(1);
        let _ = core.on_notification(Source::De1State, &IDLE, 1_000);
        let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
        let p = blank_profile(&BrewDefaults::default());
        let upload = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_100),
        );
        assert!(core.profile_upload_in_progress());
        let _ = core.request_machine_state(MachineState::Steam); // held
        // The dial moves: a new desired profile, waiting for the upload.
        let dialled = CupChanges {
            brew_temp: Some(p.segments[0].temp + 1.0),
            ..CupChanges::default()
        };
        let _ = core.set_desired_profile_settled(Some(&p), &dialled, Duration::from_millis(1_200));
        let done = complete(&mut core, &upload, 1_300);
        assert!(!uploads_header(&done), "the held request goes first");
        let release = core.on_tick(1_800);
        assert_eq!(
            state_writes(&release),
            vec![requested_state(MachineState::Steam)]
        );
        assert!(!uploads_header(&release), "no header chasing Steam");
    }

    fn uploads_header(out: &CoreOutput) -> bool {
        out.commands.iter().any(|c| {
            matches!(
                c,
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileHeader,
                    ..
                }
            )
        })
    }

    /// #1027b review 7: the power button's Sleep held behind the guard is
    /// its power intent's, not sent until released, and dies with it:
    /// someone at the screen, or a newer wake, and it never goes out. Not
    /// superseded, it goes out on the release and counts as sent then.
    #[test]
    fn a_held_sleep_dies_with_its_power_intent() {
        use de1_domain::idle_sleep::{IdleActivity, IdleSleepInput};

        use crate::PowerStatus;
        let sleep = requested_state(MachineState::Sleep);
        for attended in [true, false] {
            let (mut core, upload) = uploading(1_000);
            core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
            let out = core.request_machine_state(MachineState::Sleep);
            assert!(state_writes(&out).is_empty(), "held");
            let id = core.power_intent().expect("asked").id;
            assert_eq!(
                core.power_status(id),
                PowerStatus::Waiting,
                "held, not sent"
            );
            if attended {
                core.idle_sleep(
                    IdleSleepInput::Activity {
                        kind: IdleActivity::Touch,
                    },
                    1_100,
                );
            } else {
                let _ = core.headless_wake(Duration::from_millis(1_100), false);
            }
            let mut writes = state_writes(&complete(&mut core, &upload, 1_200));
            writes.extend(state_writes(&core.on_tick(1_700)));
            writes.extend(state_writes(&core.on_tick(5_000)));
            assert!(!writes.contains(&sleep), "attended {attended}: {writes:?}");
        }
        let (mut core, upload) = uploading(1_000);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
        let _ = core.request_machine_state(MachineState::Sleep);
        let id = core.power_intent().expect("asked").id;
        let mut writes = state_writes(&complete(&mut core, &upload, 1_200));
        writes.extend(state_writes(&core.on_tick(1_700)));
        assert_eq!(writes, vec![sleep], "released");
        assert_eq!(core.power_status(id), PowerStatus::Sent);
        // Dropped for holding too long, its intent ends with it: the fence
        // never sends it after the guard.
        let (mut core, upload) = uploading(1_000);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
        let _ = core.request_machine_state(MachineState::Sleep);
        let id = core.power_intent().expect("asked").id;
        let out = core.on_tick(4_000);
        assert!(out.events.contains(&Event::MachineRequestDropped {
            state: MachineState::Sleep,
            reason: MachineRequestDrop::TookTooLong,
        }));
        assert_eq!(
            core.power_status(id),
            PowerStatus::Ended(crate::PowerEnd::Cancelled)
        );
        let mut writes = state_writes(&complete(&mut core, &upload, 9_000));
        writes.extend(state_writes(&core.on_tick(10_000)));
        assert!(writes.is_empty(), "never sent later: {writes:?}");
    }
}
