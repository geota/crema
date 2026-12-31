//! The app's shot start, the post-steam auto-purge and the group-head banner
//! (F16b). Both shells used to run the start sequence themselves
//! (`ShotStartSequence.kt`, `start-sequence.ts`); every input was already a
//! core event, so the sequence lives here, like
//! [`maintenance_run`](crate::maintenance_run).
//!
//! **Start** ([`CremaCore::start_shot`]). Refused at once — nothing is
//! written — when a start is pending, a shot is running, the machine starts
//! shots only from its group head or its `GhcInfo` hasn't been read
//! ([`CremaCore::start_policy`], #653), the profile has more steps than the
//! DE1 holds, require-scale is on with no scale for a shot that stops on
//! weight, a firmware flash holds the link, or no machine state is known.
//! Otherwise it is accepted and runs:
//!
//! 1. **Sync**: the profile with the Quick Controls overrides becomes the
//!    desired profile (F7); the start waits for [`Event::ProfileSyncHolds`] of
//!    its fingerprint, at most [`START_UPLOAD_TIMEOUT`].
//! 2. **Pre-flush** (the `pre_flush` setting): a `HotWaterRinse`, then our
//!    flush's end, at most [`PRESHOT_FLUSH_TIMEOUT`]. A flush that didn't begin
//!    within [`PRESHOT_FLUSH_ENTRY_TIMEOUT`] of its write ends the start: the
//!    request may be lost, and the machine may be doing something else by
//!    now. A flush
//!    that ended outside Idle (a group-head button took the machine elsewhere)
//!    does not start the shot, and neither does the ceiling while another flow
//!    is running.
//! 3. **Espresso**: requested, then [`ESPRESSO_ENTRY_TIMEOUT`] for the machine
//!    to report it (a GHC-only machine ignores app starts).
//!
//! Each request goes through the profile-download guard
//! ([`machine_requests`](crate::machine_requests)). A user's request
//! ([`CremaCore::request_machine_state`]) cancels the start, as does a link
//! drop or a reset. Espresso reported before our request means the shot was
//! started at the group head: the start stands down. Progress is reported as
//! [`Event::ShotStartProgress`] and the end as [`Event::ShotStartEnded`]; a
//! shell shows "starting" between acceptance and the end.
//!
//! **Scale gate.** The shot's weight target is the Quick Controls yield if
//! set, else the profile's (the stop-at-weight precedence). With
//! stop-on-weight on, a target and no scale, the start is refused when
//! require-scale is on, otherwise it goes on with [`Event::StartNotice`].
//!
//! **Auto-purge** (the `steam_purge` setting): [`AUTO_PURGE_DELAY`] after a
//! steam session ends, one `HotWaterRinse` — only from Idle, with no start
//! pending and no request held, on the core that holds the DE1 (never a
//! read-only mirror), and only when the machine takes app starts (the start
//! policy is `AppStart`; a group-head-only machine would ignore it). A start
//! or a user's request disarms it.
//!
//! **Didn't start** (#653). An app steam, hot water or flush request that went
//! out but that the machine didn't report within [`FLOW_ENTRY_TIMEOUT`] (the
//! same as espresso's) ends in one [`Event::FlowNotEntered`]. Entering that
//! flow, or any other new flow, settles it; so do the user's next request, a
//! start, a link drop and a reset.
//!
//! **Group-head banner.** When a shot starts that this core did not start, the
//! steps only an app start runs were skipped: [`Event::GroupHeadStartUnchecked`]
//! lists those that applied — no scale for a weight stop, the pre-shot flush,
//! a profile upload still pending. It never stops the shot or writes
//! anything. A read-only mirror never emits it.

use std::time::Duration;

use de1_domain::{CremaProfile, CupChanges, profile_bounds::MAX_PROFILE_STEPS};
use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::machine_requests::{Initiator, MAX_HOLD};
use crate::profile_sync::DesiredFrom;
use crate::{CoreOutput, CremaCore, Event, ms_to_duration};

/// How long a start waits for the DE1 to hold its profile.
pub const START_UPLOAD_TIMEOUT: Duration = Duration::from_secs(15);
/// The ceiling on the pre-shot flush before Espresso is requested anyway (the
/// backstop when its end is missed).
pub const PRESHOT_FLUSH_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a start waits for its pre-shot flush to begin, from the write.
/// Generous until a hardware run measures it (a DE1 waking from Sleep may be
/// slow), since this reaches nightly users first.
pub const PRESHOT_FLUSH_ENTRY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a start waits for the machine to report Espresso after the
/// request.
pub const ESPRESSO_ENTRY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an app steam, hot water or flush request waits for the machine to
/// report it, from the write: the same as espresso's. The write's time is the
/// core's clock (`request_machine_state` takes none): the last notification
/// or tick, so at most one shell tick (1 s) before the tap. The watch can end
/// up to that much early, never late; a real entry takes well under it.
pub const FLOW_ENTRY_TIMEOUT: Duration = ESPRESSO_ENTRY_TIMEOUT;

/// How long a flow request waits for its flow to begin on a machine that may
/// be waiting for its group-head press (anything but a known `AppStart`,
/// #808, #811): the walk to the machine. It holds machine writes meanwhile
/// (review-739), and ends quietly. A known `AppStart` machine answers within
/// [`FLOW_ENTRY_TIMEOUT`].
pub const GROUP_HEAD_PRESS_WAIT: Duration = Duration::from_secs(60);
/// The wait before a post-steam auto-purge, so a shot started straight away
/// wins the group.
pub const AUTO_PURGE_DELAY: Duration = Duration::from_millis(1_500);

/// Where an app start of a shot came from, for what may follow the shot by
/// itself (#864). It goes with the start, delayed or held, into the shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOrigin {
    /// A tap in this app, or a press on its scale.
    Here,
    /// A remote, or nobody said. Never taken for a tap here.
    Elsewhere,
}

impl StartOrigin {
    /// A shell's own word on it.
    #[must_use]
    pub const fn tapped_here(here: bool) -> Self {
        if here { Self::Here } else { Self::Elsewhere }
    }
}

/// The link was lost before the start asked for Espresso.
const START_LOST_LINK: &str = "The DE1 lost its connection, so the shot wasn’t started.";

/// Why [`CremaCore::start_shot`] refused a start.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum StartRefusal {
    /// A start is already pending.
    AlreadyStarting,
    /// A shot is already running.
    ShotRunning,
    /// The profile has more steps than the DE1 holds.
    TooManySteps {
        /// The profile's name.
        name: String,
        /// Its step count.
        count: u32,
    },
    /// Require-scale is on, the shot stops on weight and no scale is
    /// connected.
    ScaleRequired,
    /// A firmware flash holds the link.
    FirmwareLocked,
    /// The machine has not reported its state (not connected yet).
    NotConnected,
}

impl StartRefusal {
    /// One sentence for the user.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::AlreadyStarting => "A shot is already starting".to_owned(),
            Self::ShotRunning => "A shot is already running".to_owned(),
            Self::TooManySteps { name, count } => {
                let name = if name.is_empty() {
                    "Untitled profile"
                } else {
                    name
                };
                let max = u32::from(MAX_PROFILE_STEPS);
                format!(
                    "“{name}” has {count} steps; the DE1 runs at most {max}. Remove {} in the profile editor to brew it.",
                    count.saturating_sub(max)
                )
            }
            Self::ScaleRequired => {
                "Shot not started — no scale connected, and “Require scale to start” is on"
                    .to_owned()
            }
            Self::FirmwareLocked => "Shot not started — a firmware update is running".to_owned(),
            Self::NotConnected => "Shot not started — the machine isn’t connected".to_owned(),
        }
    }
}

/// Where an accepted start stands.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum StartPhase {
    /// Waiting for the DE1 to hold the shot's profile.
    Syncing,
    /// The pre-shot flush is running.
    Flushing,
    /// Espresso was requested; waiting for the machine to report it.
    Requested,
}

/// How a start ended.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum StartEnd {
    /// The machine reported Espresso after our request.
    Started,
    /// The profile upload failed (the core keeps retrying it).
    UploadFailed,
    /// The DE1 did not confirm the profile within [`START_UPLOAD_TIMEOUT`].
    UploadTimedOut,
    /// The pre-shot flush ended outside Idle.
    FlushLeftIdle {
        /// Where the machine went.
        state: MachineState,
    },
    /// The pre-shot flush did not begin within
    /// [`PRESHOT_FLUSH_ENTRY_TIMEOUT`].
    FlushNotEntered,
    /// The machine did not report Espresso within [`ESPRESSO_ENTRY_TIMEOUT`].
    NotEntered,
    /// On a machine that may be waiting for its group-head press, Espresso
    /// didn't begin within [`GROUP_HEAD_PRESS_WAIT`], or the machine went to
    /// sleep first (#808): the start ends quietly, releasing what it held.
    NotPressed,
    /// A user's request, a link drop or a reset cancelled it.
    Cancelled,
    /// The shot was started at the group head first.
    StoodDown,
    /// Another flow began after Start was tapped (steam or hot water at the
    /// group head, say): the start won't stop it.
    OtherFlowStarted {
        /// The flow that began.
        state: MachineState,
    },
}

impl StartEnd {
    /// The sentence to tell the user, when there is one.
    #[must_use]
    pub fn message(&self) -> Option<String> {
        match self {
            Self::UploadFailed => Some(
                "The profile did not upload, so the shot was not started. Try again, or reload the profile."
                    .to_owned(),
            ),
            Self::UploadTimedOut => Some("Profile upload timed out — shot not started".to_owned()),
            Self::FlushLeftIdle { .. } => {
                Some("Shot not started — the machine left the flush".to_owned())
            }
            Self::FlushNotEntered => {
                Some("Shot not started — the pre-shot flush didn’t begin".to_owned())
            }
            Self::NotEntered => {
                Some("The machine didn’t start the shot — start it on the machine".to_owned())
            }
            Self::OtherFlowStarted { .. } => {
                Some("Shot not started — the machine started something else".to_owned())
            }
            Self::Started | Self::Cancelled | Self::StoodDown | Self::NotPressed => None,
        }
    }
}

/// A non-blocking notice about a start.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum StartCheck {
    /// The shot stops on weight but no scale is connected: the weight stop is
    /// off.
    NoScale,
    /// The shot stops on weight, no scale is connected, and the opt-in flow
    /// estimate stops it instead.
    FlowEstimate,
    /// The pre-shot flush did not run (a group-head start).
    PreFlushSkipped,
    /// The profile upload had not finished: the machine runs the profile it
    /// held before.
    ProfilePending,
}

impl StartCheck {
    /// One sentence for the user.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::NoScale => "No scale connected, so the weight stop is off for this shot",
            Self::FlowEstimate => "No scale. Stopping on the flow estimate",
            Self::PreFlushSkipped => "Started on the machine, so the pre-shot flush didn’t run",
            Self::ProfilePending => {
                "The profile hadn’t finished loading, so the machine is running the previous one"
            }
        }
    }
}

/// One line of the group-head banner.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartNoticeLine {
    /// Which check.
    pub check: StartCheck,
    /// Its sentence.
    pub message: String,
}

impl From<StartCheck> for StartNoticeLine {
    fn from(check: StartCheck) -> Self {
        Self {
            check,
            message: check.message().to_owned(),
        }
    }
}

/// What [`CremaCore::start_shot`] returns: whether the start was accepted, why
/// not, and the output (the first requests, events).
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StartShotResult {
    /// The start runs.
    pub accepted: bool,
    /// Why it was refused.
    pub refusal: Option<StartRefusal>,
    /// The refusal's sentence.
    pub message: Option<String>,
    /// Events and BLE writes.
    pub output: CoreOutput,
}

/// The start's settings, latched from the shell's.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StartSettings {
    pub(crate) pre_flush: bool,
    pub(crate) require_scale: bool,
    pub(crate) steam_purge: bool,
}

/// An accepted start.
#[derive(Debug, Clone)]
struct Start {
    phase: Phase,
    /// The flow running when Start was tapped, which the start may bounce
    /// through Idle: the user asked. Cleared once the machine leaves it, so a
    /// flow begun after the tap is never bounced.
    from: Option<MachineState>,
    /// The start's own flush began, so the ceiling may bounce it.
    own_flush: bool,
}

#[derive(Debug, Clone)]
enum Phase {
    /// Waiting for the DE1 to hold `fingerprint`.
    Syncing {
        fingerprint: String,
        until: Duration,
    },
    /// Our flush was requested; `started` once it began. It must begin by
    /// `enter_by`, which is set from the write; until the write goes out it
    /// allows for the request's longest hold, so a dropped request ends the
    /// start too. `until` is the ceiling on the flush itself.
    Flushing {
        started: bool,
        enter_by: Duration,
        until: Duration,
    },
    /// Espresso requested at `since`; `waits` and `hinted` as a
    /// [`FlowEntry`]'s.
    Requested {
        since: Duration,
        waits: bool,
        hinted: bool,
    },
}

/// What a start's deadline does.
enum Due {
    Espresso,
    End(StartEnd),
    /// The quiet hint for a start waiting for its group-head press.
    Hint,
}

/// An app steam, hot water or flush request that went out at `since`,
/// waiting for the machine to report it; `waits` if it may be waiting for a
/// group-head press (the policy at the request, so a read landing mid-wait
/// changes nothing); `hinted` once the quiet hint went out.
#[derive(Debug, Clone, Copy)]
struct FlowEntry {
    state: MachineState,
    since: Duration,
    waits: bool,
    hinted: bool,
    /// Offer Try again: not for a recipe's machine Start
    /// (`CremaCore::recipe_flow_request`), nor a top-up's steam.
    retry: bool,
}

/// The start, the purge and the flow-entry watch (link-only).
#[derive(Debug, Default)]
pub(crate) struct ShotStarter {
    start: Option<Start>,
    purge_at: Option<Duration>,
    flow_entry: Option<FlowEntry>,
    /// A start dropped where no output was at hand
    /// ([`drop_left_start`](CremaCore::drop_left_start)): its end, for the
    /// next output ([`report_left_start`](CremaCore::report_left_start)).
    left: Vec<Event>,
    /// A recipe's start ended without a shot: a weigh held for it is let go
    /// ([`CremaCore::release_unused_weigh`]).
    weigh_waits: bool,
    /// Who asked for the Espresso not written yet.
    asking: Option<StartOrigin>,
    /// An Espresso was written, and no flow has begun since: who asked. A
    /// shot that starts with none was started at the group head.
    asked: Option<StartOrigin>,
}

impl ShotStarter {
    /// An Espresso was asked for: it replaces one not written yet.
    pub(crate) fn ask(&mut self, origin: StartOrigin) {
        self.asking = Some(origin);
    }

    /// The Espresso was written. With an earlier one unanswered, the shot
    /// could be either's: from elsewhere if one of them was.
    pub(crate) fn asked(&mut self) {
        let new = self.asking.take().unwrap_or(StartOrigin::Elsewhere);
        self.asked = match self.asked {
            Some(StartOrigin::Elsewhere) => self.asked,
            _ => Some(new),
        };
    }

    /// A shot began: who asked for it.
    pub(crate) fn take_asked(&mut self) -> Option<StartOrigin> {
        self.asked.take()
    }
}

impl CremaCore {
    /// Start an espresso shot with `profile` and the Quick Controls overrides
    /// `qc` — see the module docs. `profile` is the saved one, as the shell's
    /// library has it.
    pub fn start_shot(
        &mut self,
        profile: &CremaProfile,
        qc: &CupChanges,
        now: Duration,
    ) -> StartShotResult {
        self.start_shot_from(profile, qc, now, StartOrigin::Elsewhere)
    }

    /// [`start_shot`](Self::start_shot), saying where it was tapped.
    pub fn start_shot_from(
        &mut self,
        profile: &CremaProfile,
        qc: &CupChanges,
        now: Duration,
        origin: StartOrigin,
    ) -> StartShotResult {
        self.start_shot_for(profile, Some(qc), now, None, origin)
    }

    /// [`start_shot`](Self::start_shot), for the recipe step `binding` was
    /// tapped on if it came from the runner. `shell_qc` is what a shell sent
    /// with its saved `profile`. `None` when the start is the core's own and
    /// `profile` came from its state: the shell's last overrides then stand.
    /// A core caller has none to give: the desired profile's carry this cup's
    /// changes, which would outlive the cup as the shell's (#700).
    pub(crate) fn start_shot_for(
        &mut self,
        profile: &CremaProfile,
        shell_qc: Option<&CupChanges>,
        now: Duration,
        binding: Option<crate::recipe_session::StartBinding>,
        origin: StartOrigin,
    ) -> StartShotResult {
        self.cancel_water_follow(None);
        self.invalidate_prepared_state();
        self.clock = self.clock.max(now);
        let saved = shell_qc.map(|_| profile);
        let qc = &shell_qc.copied().unwrap_or(self.user_session.shell_qc);
        // Every check reads the profile this shot runs: a prepared recipe
        // step's layered body, its targets included (`shot_prepare`).
        // This cup's changes go over the start's Quick Controls (#659): the
        // checks go by the yield the shot will stop at.
        let (ref profile, merged) = self.next_shot(profile, qc);
        let mut out = CoreOutput::default();
        if let Some(refusal) = self.start_refusal(profile, &merged) {
            return StartShotResult {
                accepted: false,
                message: Some(refusal.message()),
                refusal: Some(refusal),
                output: self.gate_read_only(out),
            };
        }
        // Accepted: this start replaces any earlier one, and its binding.
        // A refused start (AlreadyStarting) leaves the pending one bound.
        self.report_left_start(&mut out);
        self.follow_gives_way();
        // What it runs stays as it is from here, and so does an Undo of it.
        self.settle_recipe_cup();
        self.expire_cup_undo(self.clock);
        self.starter.ask(origin);
        self.recipe_shot_binding = binding;
        if self.stops_on_weight(profile, &merged) && !self.scale_link().is_fresh() {
            out.events.push(Event::StartNotice {
                notice: self.no_scale_check().into(),
            });
        }
        self.starter.purge_at = None;
        self.starter.flow_entry = None;
        // The newer intent wins: a request still waiting out the guard (Steam
        // tapped during an upload) would go out and then be stopped by the
        // shot's Espresso.
        self.drop_held_request();
        self.drop_attended_wake();
        // A start is the user doing something (the idle-sleep timer).
        self.idle_sleep.note_activity();
        self.starter.start = Some(Start {
            phase: Phase::Syncing {
                fingerprint: String::new(),
                until: self.clock + START_UPLOAD_TIMEOUT,
            },
            from: self
                .last_state
                .map(|info| info.state)
                .filter(|s| s.is_flow_state()),
            own_flush: false,
        });
        // A start doesn't wait for the dial's settle (`DESIGN.md` §3.10),
        // and is the user there: a profile a resume restored uploads now.
        self.profile_sync.attended();
        let desired = self.set_desired_profile_as(
            Some(profile),
            qc,
            self.clock,
            false,
            DesiredFrom::Pick { saved },
        );
        out.events.extend(desired.events);
        out.commands.extend(desired.commands);
        let status = self.profile_sync_status();
        if status.holds_desired() {
            self.start_after_sync(&mut out);
        } else if let Some(Start {
            phase: Phase::Syncing { fingerprint, .. },
            ..
        }) = self.starter.start.as_mut()
        {
            *fingerprint = status.desired.unwrap_or_default();
            out.events.push(Event::ShotStartProgress {
                phase: StartPhase::Syncing,
            });
        }
        self.emit_wake(&mut out);
        StartShotResult {
            accepted: true,
            refusal: None,
            message: None,
            output: self.gate_read_only(out),
        }
    }

    /// [`start_shot`](Self::start_shot) from JSON (a library `CremaProfile`
    /// and an optional `CupChanges`), for the bridges. `picked_json`: what the
    /// shell's selection gives Brew's recipe now, `{recipeId, shotProfiles}`,
    /// which an armed run that follows it takes first. A malformed payload is
    /// one [`Event::DecodeError`] and no start.
    pub fn start_shot_json(
        &mut self,
        profile_json: &str,
        qc_json: Option<&str>,
        picked_json: Option<&str>,
        now_ms: u64,
        origin: StartOrigin,
    ) -> StartShotResult {
        let parsed = serde_json::from_str::<CremaProfile>(profile_json)
            .map_err(|e| format!("profile JSON parse failed: {e}"))
            .and_then(|p| {
                de1_domain::parse_cup_changes(qc_json)
                    .map(|qc| (p, qc))
                    .map_err(|e| format!("overrides JSON parse failed: {e}"))
            })
            .and_then(|(p, qc)| {
                picked_json
                    .map(serde_json::from_str)
                    .transpose()
                    .map(|picked| (p, qc, picked))
                    .map_err(|e| format!("picked recipe JSON parse failed: {e}"))
            });
        match parsed {
            Ok((profile, qc, picked)) => {
                if let Some(picked) = picked {
                    self.recipe_follow_start(picked);
                }
                self.start_shot_from(&profile, &qc, ms_to_duration(now_ms), origin)
            }
            Err(message) => {
                let mut output = CoreOutput::default();
                output.events.push(Event::DecodeError { message });
                StartShotResult {
                    output,
                    ..StartShotResult::default()
                }
            }
        }
    }

    /// A start is pending (from acceptance to its end).
    pub fn shot_starting(&self) -> bool {
        self.starter.start.is_some()
    }

    /// Latch the start settings: the pre-shot flush, require-scale and the
    /// post-steam auto-purge. Kept across [`reset`](Self::reset).
    pub fn set_start_settings(&mut self, pre_flush: bool, require_scale: bool, steam_purge: bool) {
        self.user_session.start_settings = StartSettings {
            pre_flush,
            require_scale,
            steam_purge,
        };
        if !steam_purge {
            self.starter.purge_at = None;
        }
    }

    /// Why a start can't be accepted now, if so. It needs a state from this
    /// link: one accepted while the DE1 is away would wait for the profile
    /// and go out on the next link (X82).
    fn start_refusal(&self, profile: &CremaProfile, qc: &CupChanges) -> Option<StartRefusal> {
        let current = self
            .last_state
            .filter(|_| self.link.state_seen)
            .map(|info| info.state);
        if self.firmware_locks_writes() {
            Some(StartRefusal::FirmwareLocked)
        } else if self.starter.start.is_some() || self.follow_requested() {
            Some(StartRefusal::AlreadyStarting)
        } else if current == Some(MachineState::Espresso) {
            Some(StartRefusal::ShotRunning)
        } else if current.is_none() {
            Some(StartRefusal::NotConnected)
        } else if profile.segments.len() > usize::from(MAX_PROFILE_STEPS) {
            Some(StartRefusal::TooManySteps {
                name: profile.name.clone(),
                count: u32::try_from(profile.segments.len()).unwrap_or(u32::MAX),
            })
        } else if self.user_session.start_settings.require_scale
            && self.stops_on_weight(profile, qc)
            && !self.scale_link().is_fresh()
        {
            Some(StartRefusal::ScaleRequired)
        } else {
            None
        }
    }

    /// Whether this shot stops on weight: stop-on-weight on, the yield dot on
    /// and a target, resolved as the stop itself will be once `profile` with
    /// `qc` is the desired one ([`target_yield`](crate::target_yield)): a
    /// dialled yield of 0 is no target.
    fn stops_on_weight(&self, profile: &CremaProfile, qc: &CupChanges) -> bool {
        let qc = de1_domain::normalize_cup_changes(profile, qc);
        self.user_session.stop_on_weight
            && !self.user_session.weight_target_disabled
            && crate::target_yield(profile, &qc, None).is_some()
    }

    /// The DE1 holds the start's profile: the pre-flush, or Espresso.
    fn start_after_sync(&mut self, out: &mut CoreOutput) {
        if !self.recipe_start_still_bound(out) {
            return;
        }
        // The pre-flush is the core's own flow: only on a machine known to
        // take the app's start. A group-head machine would light Flush and
        // need two presses (#808), and neither de1app nor Decenza has a
        // pre-shot flush to follow there.
        if self.user_session.start_settings.pre_flush && self.start_policy().core_may_start() {
            self.set_start_phase(
                Phase::Flushing {
                    started: false,
                    enter_by: self.clock + MAX_HOLD + PRESHOT_FLUSH_ENTRY_TIMEOUT,
                    until: self.clock + PRESHOT_FLUSH_TIMEOUT,
                },
                out,
            );
            let _ =
                self.issue_state_request(MachineState::HotWaterRinse, Initiator::Start, None, out);
        } else {
            self.request_start_espresso(out);
        }
    }

    fn request_start_espresso(&mut self, out: &mut CoreOutput) {
        if !self.recipe_start_still_bound(out) {
            return;
        }
        self.set_start_phase(
            Phase::Requested {
                since: self.clock,
                waits: self.start_policy().may_wait_for_press(),
                hinted: false,
            },
            out,
        );
        let issued = self.issue_state_request(MachineState::Espresso, Initiator::Start, None, out);
        if issued != Some(false) {
            // Sent: the start is the machine's now. Held, it stays bound
            // until the guard lets it out (`drive_held_request`).
            self.recipe_shot_binding = None;
        }
    }

    fn set_start_phase(&mut self, phase: Phase, out: &mut CoreOutput) {
        let reported = match phase {
            Phase::Syncing { .. } => StartPhase::Syncing,
            Phase::Flushing { .. } => StartPhase::Flushing,
            Phase::Requested { .. } => StartPhase::Requested,
        };
        if let Some(start) = self.starter.start.as_mut() {
            start.phase = phase;
            out.events
                .push(Event::ShotStartProgress { phase: reported });
        }
    }

    /// End the pending start with `end`.
    fn end_start(&mut self, end: StartEnd, out: &mut CoreOutput) {
        let message = end.message();
        self.end_start_saying(end, message, out);
    }

    fn end_start_saying(&mut self, end: StartEnd, message: Option<String>, out: &mut CoreOutput) {
        // No shot after all: a weigh since its Start is this cup's. Not in
        // this output, which may be a Stop's.
        let no_shot = !matches!(end, StartEnd::Started | StartEnd::StoodDown);
        if no_shot && self.recipe_shot_starting() {
            self.cup_undo_waited();
        }
        self.starter.weigh_waits =
            no_shot && (self.starter.weigh_waits || self.recipe_shot_starting());
        self.report_left_start(out);
        self.recipe_shot_binding = None;
        if self.starter.start.take().is_some() {
            out.events.push(Event::ShotStartEnded { end, message });
        }
    }

    /// A recipe's start ended with no shot: beans weighed since it are this
    /// cup's. On the tick, or with the next state the DE1 reports.
    pub(crate) fn release_unused_weigh(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.starter.weigh_waits && self.shot_cup.is_none() && !self.recipe_shot_starting() {
            self.starter.weigh_waits = false;
            if self.user_session.cup.held_reading.is_some() {
                self.dose_shot_completed(now, out);
            }
        }
    }

    /// A user's request (or a link drop, a reset) cancels a pending start,
    /// disarms the purge and settles the flow-entry watch.
    pub(crate) fn cancel_start(&mut self, out: &mut CoreOutput) {
        self.starter.purge_at = None;
        self.starter.flow_entry = None;
        self.end_start(StartEnd::Cancelled, out);
    }

    /// The user's `state` request was written: watch for steam, hot water or
    /// a flush to begin within [`flow_entry_wait`](Self::flow_entry_wait).
    pub(crate) fn note_flow_requested(&mut self, state: MachineState) {
        if matches!(
            state,
            MachineState::Steam | MachineState::HotWater | MachineState::HotWaterRinse
        ) {
            self.starter.flow_entry = Some(FlowEntry {
                state,
                since: self.clock,
                waits: self.start_policy().may_wait_for_press(),
                hinted: false,
                // A top-up's 5 s lapse: a later try would steam for the full
                // time (#848).
                retry: !(self.recipe_flow_request
                    || (state == MachineState::Steam && self.steam_milk.timers.topping_up())),
            });
        }
    }

    /// How long a flow request waits for its flow to begin: the machine's
    /// answer ([`FLOW_ENTRY_TIMEOUT`]) on a known `AppStart`, else (`waits`)
    /// the walk to the group head ([`GROUP_HEAD_PRESS_WAIT`], #808, #811).
    const fn flow_entry_wait(waits: bool) -> Duration {
        if waits {
            GROUP_HEAD_PRESS_WAIT
        } else {
            FLOW_ENTRY_TIMEOUT
        }
    }

    /// How long a state request Crema wrote holds machine writes (flow
    /// calibration, the gate's `requesting`) while the machine still reports
    /// Idle or Sleep: [`REQUEST_HOLD`](crate::flow_cal_writes::REQUEST_HOLD)
    /// on a known `AppStart`, else the whole [`GROUP_HEAD_PRESS_WAIT`], so no
    /// write lands as the user presses (review-739). The one rule for both
    /// the hold and the wait.
    pub(crate) fn request_hold(&self) -> Duration {
        if self.start_policy().may_wait_for_press() {
            GROUP_HEAD_PRESS_WAIT
        } else {
            crate::flow_cal_writes::REQUEST_HOLD
        }
    }

    /// The next deadline of a wait that began at `since`: the quiet hint's,
    /// then the wait's end.
    const fn wait_deadline(since: Duration, waits: bool, hinted: bool) -> Duration {
        if waits && !hinted {
            since.saturating_add(FLOW_ENTRY_TIMEOUT)
        } else {
            since.saturating_add(Self::flow_entry_wait(waits))
        }
    }

    /// The quiet hint for `state`, not begun after [`FLOW_ENTRY_TIMEOUT`] on a
    /// machine that may be waiting for its group-head press (#808, #811):
    /// worded for the policy at the request (a read that landed as
    /// `AppStart` since words it as unread).
    fn start_hint(&self, state: MachineState, out: &mut CoreOutput) {
        let policy = match self.start_policy() {
            de1_domain::StartPolicy::AppStart => de1_domain::StartPolicy::Unknown,
            other => other,
        };
        if let Some(message) = de1_domain::start_hint(state, policy) {
            out.events.push(Event::StartHint { state, message });
        }
    }

    /// A runner Start bound to its run and step (`origins`) that no longer
    /// holds (the run or the step was replaced, or the run deactivated)
    /// is cancelled before anything is sent: false then.
    fn recipe_start_still_bound(&mut self, out: &mut CoreOutput) -> bool {
        if self.shot_binding_holds() {
            return true;
        }
        self.drop_left_start();
        self.report_left_start(out);
        false
    }

    /// The runner's shot start, if one is bound, still addresses its step.
    pub(crate) fn shot_binding_holds(&self) -> bool {
        self.recipe_start_binding_holds(
            self.recipe_shot_binding.as_ref(),
            de1_domain::MachineSession::Shot,
        )
    }

    /// The shot's half of [`drop_left_start`](Self::drop_left_start). Nothing
    /// is bound for a plain Start, or once Espresso went out.
    pub(crate) fn drop_left_shot_start(&mut self) {
        if !self.shot_binding_holds() {
            let mut ended = CoreOutput::default();
            self.cancel_start(&mut ended);
            self.starter.left = ended.events;
        }
    }

    /// Tell the shells of a start dropped since the last output. It runs
    /// before any new start's progress, and on the tick at the latest.
    pub(crate) fn report_left_start(&mut self, out: &mut CoreOutput) {
        out.events.append(&mut self.starter.left);
    }

    /// A start is running, at any stage.
    pub(crate) fn start_running(&self) -> bool {
        self.starter.start.is_some()
    }

    /// A start waits, or went out and the DE1 hasn't begun it yet: a shot's
    /// at any stage, any request held behind the guard, a steam, water or
    /// flush request.
    pub(crate) fn start_under_way(&self) -> bool {
        self.start_running() || self.request_held() || self.starter.flow_entry.is_some()
    }

    /// What the start on its way makes, if one is
    /// ([`start_under_way`](Self::start_under_way)). A held power request
    /// makes nothing.
    pub(crate) fn starting_mode(&self) -> Option<de1_domain::session::ActiveMode> {
        if self.start_running() {
            return Some(de1_domain::session::ActiveMode::Espresso);
        }
        self.held_state()
            .or_else(|| self.starter.flow_entry.map(|entry| entry.state))
            .and_then(de1_domain::session::ActiveMode::of)
    }

    /// A start is past its sync stage: the profile sync must not upload.
    pub(crate) fn start_past_sync(&self) -> bool {
        self.starter
            .start
            .as_ref()
            .is_some_and(|s| !matches!(s.phase, Phase::Syncing { .. }))
    }

    /// The program the DE1 holds turned out to be the wrong one for this
    /// machine ([`crate::first_step`]). A start whose first request (the
    /// pre-flush or Espresso) still waits out the profile-download guard takes
    /// it back and waits for the right upload, which sends it anew. Once
    /// written, or with the machine gone from where it was tapped, it goes on.
    pub(crate) fn start_back_to_sync(&mut self, out: &mut CoreOutput) {
        let status = self.profile_sync_status();
        if status.holds_desired() || !self.start_past_sync() || !self.start_request_held() {
            return;
        }
        let Some(fingerprint) = status.desired else {
            return;
        };
        self.withdraw_start_request();
        self.set_start_phase(
            Phase::Syncing {
                fingerprint,
                until: self.clock + START_UPLOAD_TIMEOUT,
            },
            out,
        );
    }

    /// The profile sync reports the DE1 holds `fingerprint`. Too late for a
    /// start whose wait is over: the next tick ends it.
    pub(crate) fn start_on_sync_holds(&mut self, fingerprint: &str, out: &mut CoreOutput) {
        let waiting = self.starter.start.as_ref().is_some_and(
            |s| matches!(&s.phase, Phase::Syncing { fingerprint: f, until } if f == fingerprint && self.clock < *until),
        );
        if waiting {
            self.start_after_sync(out);
        }
    }

    /// A start waits for its profile to reach the DE1. Not one being made:
    /// it has no fingerprint yet, and sees for itself what the DE1 holds.
    pub(crate) fn start_awaits_sync(&self) -> bool {
        self.starter.start.as_ref().is_some_and(
            |s| matches!(&s.phase, Phase::Syncing { fingerprint, .. } if !fingerprint.is_empty()),
        )
    }

    /// The sync upload of `fingerprint` failed or was refused: a start waiting
    /// for that profile is over. An older upload's failure is not its own.
    pub(crate) fn start_on_sync_failed(&mut self, fingerprint: &str, out: &mut CoreOutput) {
        let waiting = self.starter.start.as_ref().is_some_and(
            |s| matches!(&s.phase, Phase::Syncing { fingerprint: f, .. } if f == fingerprint),
        );
        if waiting {
            self.end_start(StartEnd::UploadFailed, out);
        }
    }

    /// The flush request went out: the entry clock starts now.
    pub(crate) fn start_on_flush_written(&mut self) {
        self.note_start_flush_sent();
        let deadline = self.clock + PRESHOT_FLUSH_ENTRY_TIMEOUT;
        if let Some(Start {
            phase: Phase::Flushing { enter_by, .. },
            ..
        }) = self.starter.start.as_mut()
        {
            *enter_by = deadline;
        }
    }

    /// `WaterSessionStarted(Flush)`: our flush began.
    pub(crate) fn start_on_flush_started(&mut self) {
        if let Some(Start {
            phase: Phase::Flushing { started, .. },
            own_flush,
            ..
        }) = self.starter.start.as_mut()
        {
            *started = true;
            *own_flush = true;
        }
    }

    /// `WaterSessionCompleted(Flush)`: our flush ended — Espresso if the
    /// machine is back in Idle, else the start is over.
    pub(crate) fn start_on_flush_completed(&mut self, out: &mut CoreOutput) {
        let ours = self
            .starter
            .start
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Flushing { started: true, .. }));
        if !ours {
            return;
        }
        match self.last_state.map(|info| info.state) {
            Some(MachineState::Idle) => self.request_start_espresso(out),
            Some(state) => self.end_start(StartEnd::FlushLeftIdle { state }, out),
            None => self.end_start(StartEnd::Cancelled, out),
        }
    }

    /// Whether a pending start may bounce the `running` flow: its own flush,
    /// or the flow that ran when Start was tapped.
    pub(crate) fn start_may_bounce(&self, running: MachineState) -> bool {
        self.starter.start.as_ref().is_some_and(|s| {
            s.from == Some(running)
                || (running == MachineState::HotWaterRinse
                    && (s.own_flush || matches!(s.phase, Phase::Flushing { .. })))
        })
    }

    /// The request gate refused the start's request: another flow runs.
    pub(crate) fn start_refused_by_flow(&mut self, state: MachineState, out: &mut CoreOutput) {
        self.end_start(StartEnd::OtherFlowStarted { state }, out);
    }

    /// The machine entered `state` (from `prev`): Espresso ends a requested
    /// start, makes an earlier one stand down, and — when this core did not
    /// start the shot — raises the group-head banner. Any other flow begun
    /// after the tap, bar the start's own flush, ends the start.
    pub(crate) fn start_on_state_entry(
        &mut self,
        prev: Option<MachineState>,
        state: MachineState,
        out: &mut CoreOutput,
    ) {
        if let Some(start) = self.starter.start.as_mut()
            && start.from.is_some_and(|from| from != state)
        {
            start.from = None;
        }
        // The requested flow began, or another one did, or the machine went to
        // sleep: nothing to report.
        let asleep = matches!(state, MachineState::Sleep | MachineState::GoingToSleep)
            && prev != Some(state);
        if self.starter.flow_entry.is_some_and(|entry| {
            entry.state == state || (state.is_flow_state() && prev != Some(state)) || asleep
        }) {
            self.starter.flow_entry = None;
        }
        // Whatever was asked for, the machine did something else.
        if state != MachineState::Espresso
            && (asleep || (state.is_flow_state() && prev != Some(state)))
        {
            self.starter.asked = None;
        }
        // A start waiting for its group-head press ends quietly when the
        // machine goes to sleep: the lit button went out with it.
        if asleep
            && self
                .starter
                .start
                .as_ref()
                .is_some_and(|s| matches!(s.phase, Phase::Requested { waits: true, .. }))
        {
            self.end_start(StartEnd::NotPressed, out);
            return;
        }
        // The start's own flush ending somewhere else is the flush's end to
        // judge (`FlushLeftIdle`), not a new flow.
        let own_flush_ended = prev == Some(MachineState::HotWaterRinse)
            && self
                .starter
                .start
                .as_ref()
                .is_some_and(|s| matches!(s.phase, Phase::Flushing { started: true, .. }));
        if state != MachineState::Espresso && state.is_flow_state() && prev != Some(state) {
            if !own_flush_ended && !self.start_may_bounce(state) {
                self.end_start(StartEnd::OtherFlowStarted { state }, out);
            }
            return;
        }
        if state != MachineState::Espresso || prev == Some(MachineState::Espresso) {
            return;
        }
        let requested = self
            .starter
            .start
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Requested { .. }));
        if requested {
            self.end_start(StartEnd::Started, out);
            return;
        }
        self.end_start(StartEnd::StoodDown, out);
        self.starter.purge_at = None;
        if !self.read_only {
            self.group_head_banner(out);
        }
    }

    /// The no-scale notice: the flow estimate's when its leg will stop the
    /// shot, else that the weight stop is off.
    fn no_scale_check(&self) -> StartCheck {
        if self.resolved_legs().flow_weight.is_some() {
            StartCheck::FlowEstimate
        } else {
            StartCheck::NoScale
        }
    }

    /// The checks a group-head start skipped that applied.
    fn group_head_banner(&self, out: &mut CoreOutput) {
        let mut notices = Vec::new();
        if self.weight_intent().is_some() && !self.scale_link().is_fresh() {
            notices.push(self.no_scale_check().into());
        }
        if self.user_session.start_settings.pre_flush {
            notices.push(StartCheck::PreFlushSkipped.into());
        }
        let sync = self.profile_sync_status();
        if sync.desired.is_some() && !sync.holds_desired() {
            notices.push(StartCheck::ProfilePending.into());
        }
        if !notices.is_empty() {
            out.events.push(Event::GroupHeadStartUnchecked { notices });
        }
    }

    /// A steam session was seen ending on the live link: arm the post-steam
    /// purge.
    pub(crate) fn arm_auto_purge(&mut self, out: &mut CoreOutput) {
        if self.user_session.start_settings.steam_purge
            && !self.read_only
            && self.start_policy().core_may_start()
            && self.starter.start.is_none()
            && self.starter.purge_at.is_none()
        {
            self.starter.purge_at = Some(self.clock + AUTO_PURGE_DELAY);
            self.emit_wake(out);
        }
    }

    /// Per-tick: the start's deadlines and the purge.
    pub(crate) fn drive_shot_start(&mut self, now: Duration, out: &mut CoreOutput) {
        let due = self.starter.start.as_ref().and_then(|s| match s.phase {
            Phase::Syncing { until, .. } if now >= until => {
                Some(Due::End(StartEnd::UploadTimedOut))
            }
            Phase::Flushing {
                started: false,
                enter_by,
                ..
            } if now >= enter_by => Some(Due::End(StartEnd::FlushNotEntered)),
            // The flush ceiling: Espresso anyway (the flush's end was missed),
            // unless that would bounce another flow.
            Phase::Flushing {
                started: true,
                until,
                ..
            } if now >= until => Some(self.flush_ceiling_due()),
            Phase::Requested { since, waits, .. }
                if now >= since + Self::flow_entry_wait(waits) =>
            {
                Some(Due::End(if waits {
                    StartEnd::NotPressed
                } else {
                    StartEnd::NotEntered
                }))
            }
            Phase::Requested {
                since,
                waits: true,
                hinted: false,
            } if now >= since + FLOW_ENTRY_TIMEOUT => Some(Due::Hint),
            _ => None,
        });
        match due {
            Some(Due::Espresso) => self.request_start_espresso(out),
            Some(Due::End(end)) => self.end_start(end, out),
            Some(Due::Hint) => {
                if let Some(Start {
                    phase: Phase::Requested { hinted, .. },
                    ..
                }) = self.starter.start.as_mut()
                {
                    *hinted = true;
                }
                self.start_hint(MachineState::Espresso, out);
            }
            None => {}
        }
        if self.starter.purge_at.is_some_and(|at| now >= at) {
            self.starter.purge_at = None;
            let idle = self.last_state.map(|info| info.state) == Some(MachineState::Idle);
            // A policy that changed since the arm is the request gate's.
            if idle && self.starter.start.is_none() && !self.request_held() {
                let _ = self.issue_state_request(
                    MachineState::HotWaterRinse,
                    Initiator::Core,
                    None,
                    out,
                );
            }
        }
        if let Some(entry) = self.starter.flow_entry {
            // Missed the entry report but there now: it started.
            let entered = self.last_state.map(|info| info.state) == Some(entry.state);
            let waits = entry.waits;
            if now >= entry.since + Self::flow_entry_wait(waits) {
                self.starter.flow_entry = None;
                if !entered {
                    if waits {
                        // Maybe a lit group-head button nobody pressed: the
                        // wait ends quietly, nothing to try again (#808).
                        out.events
                            .push(Event::GroupHeadNotPressed { state: entry.state });
                    } else {
                        out.events.push(Event::FlowNotEntered {
                            state: entry.state,
                            message: de1_domain::FLOW_NOT_ENTERED_MESSAGE.to_owned(),
                            retry: entry.retry,
                        });
                    }
                }
            } else if waits && !entry.hinted && !entered && now >= entry.since + FLOW_ENTRY_TIMEOUT
            {
                if let Some(e) = self.starter.flow_entry.as_mut() {
                    e.hinted = true;
                }
                self.start_hint(entry.state, out);
            }
        }
    }

    /// The flush ceiling is a core request, so it never bounces a flow that
    /// isn't its own flush.
    fn flush_ceiling_due(&self) -> Due {
        match self.last_state.map(|info| info.state) {
            Some(state) if state.is_flow_state() && state != MachineState::HotWaterRinse => {
                Due::End(StartEnd::FlushLeftIdle { state })
            }
            _ => Due::Espresso,
        }
    }

    /// The start's, the purge's and the flow-entry watch's next deadline,
    /// for the wake hint.
    pub(crate) fn shot_start_deadline(&self) -> Option<Duration> {
        let start = self.starter.start.as_ref().map(|s| match s.phase {
            Phase::Flushing {
                started: false,
                enter_by,
                ..
            } => enter_by,
            Phase::Syncing { until, .. } | Phase::Flushing { until, .. } => until,
            Phase::Requested {
                since,
                waits,
                hinted,
            } => Self::wait_deadline(since, waits, hinted),
        });
        let flow_entry = self
            .starter
            .flow_entry
            .map(|entry| Self::wait_deadline(entry.since, entry.waits, entry.hinted));
        [start, self.starter.purge_at, flow_entry]
            .into_iter()
            .flatten()
            .min()
    }

    /// The link was lost: the start is over, the purge is off. One whose
    /// Espresso the core never asked for ends here, unseen by the shell, so
    /// the person is told; a shell tells of an Espresso write it dropped.
    pub(crate) fn shot_start_lost_link(&mut self, out: &mut CoreOutput) {
        let asked = self
            .starter
            .start
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Requested { .. }))
            && !self.request_held();
        self.starter.purge_at = None;
        self.starter.flow_entry = None;
        let message = (!asked).then(|| START_LOST_LINK.to_owned());
        self.end_start_saying(StartEnd::Cancelled, message, out);
    }

    /// The core is resetting: the start is over, the purge is off.
    pub(crate) fn abandon_shot_start(&mut self, out: &mut CoreOutput) {
        self.cancel_start(out);
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::{BrewDefaults, ConnectSweepSettings, CupChanges, blank_profile};
    use de1_protocol::{StateInfo, requested_state};

    use super::*;
    use crate::{Command, Source, WriteTarget};

    const IDLE: [u8; 2] = [2, 0];
    const ESPRESSO: [u8; 2] = [4, 4];
    const FLUSH: [u8; 2] = [15, 5];
    const STEAM: [u8; 2] = [5, 7];

    fn state_writes(out: &CoreOutput) -> Vec<u8> {
        out.state_requests()
    }

    fn phases(out: &CoreOutput) -> Vec<StartPhase> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::ShotStartProgress { phase } => Some(*phase),
                _ => None,
            })
            .collect()
    }

    fn end_message(out: &CoreOutput) -> Option<&str> {
        out.events.iter().find_map(|e| match e {
            Event::ShotStartEnded { message, .. } => message.as_deref(),
            _ => None,
        })
    }

    fn ends(out: &CoreOutput) -> Vec<StartEnd> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::ShotStartEnded { end, .. } => Some(end.clone()),
                _ => None,
            })
            .collect()
    }

    fn banner(out: &CoreOutput) -> Option<Vec<StartCheck>> {
        out.events.iter().find_map(|e| match e {
            Event::GroupHeadStartUnchecked { notices } => {
                Some(notices.iter().map(|n| n.check).collect())
            }
            _ => None,
        })
    }

    fn uploads(out: &CoreOutput) -> bool {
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

    fn profile(yield_out: f32) -> CremaProfile {
        let mut p = blank_profile(&BrewDefaults::default());
        p.yield_out = yield_out;
        p
    }

    /// [`profile`] with other frames for the DE1.
    fn hotter(yield_out: f32) -> CremaProfile {
        let mut p = profile(yield_out);
        for step in &mut p.segments {
            step.temp += 1.0;
        }
        p
    }

    fn report(core: &mut CremaCore, packet: [u8; 2], at_ms: u64) -> CoreOutput {
        core.on_notification(Source::De1State, &packet, at_ms)
    }

    /// Ack every profile write in `writes` at `at_ms`.
    fn ack(core: &mut CremaCore, writes: &CoreOutput, at_ms: u64) -> CoreOutput {
        let mut all = CoreOutput::default();
        for c in &writes.commands {
            if let Command::WriteCharacteristic { target, data, .. } = c {
                let source = match target {
                    WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                    WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                    _ => continue,
                };
                let out = core.on_notification(source, data, at_ms);
                all.events.extend(out.events);
                all.commands.extend(out.commands);
            }
        }
        all
    }

    /// A connected, idle, settled core (model known, the connect sweep run),
    /// with stop-on-weight off unless a test turns it on.
    fn connected(pre_flush: bool) -> CremaCore {
        let mut core = CremaCore::new_app_start(1);
        core.set_stop_on_weight(false);
        core.set_start_settings(pre_flush, false, false);
        let _ = report(&mut core, IDLE, 1_000);
        let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
        core
    }

    fn start(core: &mut CremaCore, p: &CremaProfile, at_ms: u64) -> StartShotResult {
        core.start_shot(p, &CupChanges::default(), Duration::from_millis(at_ms))
    }

    /// AC-F16.5: sync → guard → pre-flush → Espresso → started.
    #[test]
    fn f16_5_a_start_syncs_guards_flushes_and_requests_espresso() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        assert!(r.accepted);
        assert!(core.shot_starting());
        assert_eq!(phases(&r.output), vec![StartPhase::Syncing]);
        assert!(uploads(&r.output), "the shot's profile goes to the DE1");
        // The upload lands: the flush is next, held by the download guard.
        let done = ack(&mut core, &r.output, 2_200);
        assert_eq!(phases(&done), vec![StartPhase::Flushing]);
        assert!(state_writes(&done).is_empty(), "inside the guard");
        assert_eq!(
            state_writes(&core.on_tick(2_700)),
            vec![requested_state(MachineState::HotWaterRinse)]
        );
        // Our flush runs and ends in Idle: Espresso.
        let _ = report(&mut core, FLUSH, 3_000);
        let out = report(&mut core, IDLE, 8_000);
        assert_eq!(phases(&out), vec![StartPhase::Requested]);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Espresso)]
        );
        let out = report(&mut core, ESPRESSO, 8_300);
        assert_eq!(ends(&out), vec![StartEnd::Started]);
        assert_eq!(banner(&out), None, "an app start has no banner");
        assert!(!core.shot_starting());
    }

    /// #808, #811: on a machine that may be waiting for its group-head press
    /// (a group-head machine, or one whose word never landed) the start skips
    /// the pre-shot flush (the core's own flow, only on a known `AppStart`),
    /// sends Espresso after the sync, and waits [`GROUP_HEAD_PRESS_WAIT`]: one
    /// quiet `StartHint` at 5 s, then `NotPressed`, with no message.
    #[test]
    fn a_start_that_may_wait_for_the_press_hints_then_ends_quietly() {
        for ghc in [Some(3), None] {
            let policy = de1_domain::start_policy(ghc);
            let mut core = connected(true);
            core.set_ghc_info_for_test(ghc);
            let r = start(&mut core, &profile(36.0), 2_000);
            assert!(r.accepted);
            let done = ack(&mut core, &r.output, 2_200);
            assert_eq!(
                phases(&done),
                vec![StartPhase::Requested],
                "{ghc:?}: no flush"
            );
            let mut writes = state_writes(&done);
            writes.extend(state_writes(&core.on_tick(2_700)));
            assert_eq!(writes, vec![requested_state(MachineState::Espresso)]);
            let mut all = vec![];
            let mut hinted = vec![];
            for t in (3_000..=60_000).step_by(1_000) {
                let out = core.on_tick(t);
                all.extend(ends(&out));
                hinted.extend(out.events.iter().filter_map(|e| match e {
                    Event::StartHint { state, message } => Some((t, *state, message.clone())),
                    _ => None,
                }));
            }
            assert!(all.is_empty(), "{ghc:?}: still waiting at 60 s: {all:?}");
            assert!(core.start_running(), "the start holds sync and writes");
            assert_eq!(
                hinted,
                vec![(
                    8_000,
                    MachineState::Espresso,
                    de1_domain::start_hint(MachineState::Espresso, policy).unwrap()
                )],
                "{ghc:?}: one hint, 5 s after the request"
            );
            let end = core.on_tick(63_000);
            assert_eq!(ends(&end), vec![StartEnd::NotPressed]);
            assert!(!core.start_running(), "NotPressed releases what it held");
            assert!(
                !end.events
                    .iter()
                    .any(|e| matches!(e, Event::FlowNotEntered { .. } | Event::StartHint { .. })),
                "{end:?}"
            );
            assert_eq!(StartEnd::NotPressed.message(), None);
            // Pressed in time: started.
            let mut core = connected(true);
            core.set_ghc_info_for_test(ghc);
            let r = start(&mut core, &profile(36.0), 2_000);
            let _ = ack(&mut core, &r.output, 2_200);
            let _ = core.on_tick(2_700);
            assert_eq!(
                ends(&report(&mut core, ESPRESSO, 40_000)),
                vec![StartEnd::Started]
            );
        }
    }

    /// The pre-shot flush is the core's own flow: it runs only on a machine
    /// known to take the app's start (review-739: pinned, so a change here is
    /// deliberate). Neither de1app nor Decenza has one to follow.
    #[test]
    fn the_pre_shot_flush_runs_only_on_a_known_app_start() {
        for (ghc, flushes) in [
            (Some(0), true),
            (Some(4), true),
            (None, false),
            (Some(3), false),
        ] {
            let mut core = connected(true);
            core.set_ghc_info_for_test(ghc);
            let r = start(&mut core, &profile(36.0), 2_000);
            let done = ack(&mut core, &r.output, 2_200);
            assert_eq!(
                phases(&done) == vec![StartPhase::Flushing],
                flushes,
                "{ghc:?}: {done:?}"
            );
        }
    }

    /// review-739: an app-start machine whose GhcInfo read is slow loses
    /// the pre-flush on the shot started before it lands, and has it back
    /// on the next start once the read says `AppStart`.
    #[test]
    fn the_pre_flush_returns_once_a_slow_read_lands_as_app_start() {
        let mut core = connected(true);
        core.set_ghc_info_for_test(None);
        let r = start(&mut core, &profile(36.0), 2_000);
        let done = ack(&mut core, &r.output, 2_200);
        assert_eq!(
            phases(&done),
            vec![StartPhase::Requested],
            "unread: no flush"
        );
        let _ = core.on_notification(
            Source::De1MmrRead,
            &crate::mmr_reply(de1_protocol::MmrRegister::GhcInfo, 0),
            3_000,
        );
        let _ = report(&mut core, ESPRESSO, 4_000);
        let _ = report(&mut core, IDLE, 40_000);
        let r = start(&mut core, &hotter(38.0), 50_000);
        assert!(r.accepted);
        let done = ack(&mut core, &r.output, 50_200);
        assert_eq!(
            phases(&done),
            vec![StartPhase::Flushing],
            "read as AppStart: the flush"
        );
    }

    /// review-739: Coffee's wait mode is the policy at its request: a read
    /// landing as `AppStart` mid-wait neither ends it at 5 s as "not
    /// entered" nor hints twice.
    #[test]
    fn coffees_wait_keeps_its_mode_when_the_read_lands() {
        let mut core = connected(false);
        core.set_ghc_info_for_test(None);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_200);
        let _ = core.on_tick(2_700);
        let _ = core.on_notification(
            Source::De1MmrRead,
            &crate::mmr_reply(de1_protocol::MmrRegister::GhcInfo, 0),
            4_000,
        );
        let mut all = vec![];
        let mut hints = 0;
        for t in (5_000..=60_000).step_by(1_000) {
            let out = core.on_tick(t);
            all.extend(ends(&out));
            hints += out
                .events
                .iter()
                .filter(|e| matches!(e, Event::StartHint { .. }))
                .count();
        }
        assert!(all.is_empty(), "{all:?}");
        assert_eq!(hints, 1);
        assert_eq!(ends(&core.on_tick(63_000)), vec![StartEnd::NotPressed]);
    }

    /// review-739 (2): a start waiting for its press keeps the profile sync
    /// held, so a press never pulls a half-written profile. A profile change
    /// meanwhile uploads only once the wait ends.
    #[test]
    fn a_waiting_start_holds_a_profile_change_until_it_ends() {
        let mut core = connected(false);
        core.set_ghc_info_for_test(Some(3));
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_200);
        let _ = core.on_tick(2_700);
        let edit = core.set_desired_profile_settled(
            Some(&hotter(36.0)),
            &CupChanges::default(),
            Duration::from_millis(10_000),
        );
        assert!(!uploads(&edit), "no upload while the button is lit");
        for t in (11_000..=60_000).step_by(1_000) {
            assert!(!uploads(&core.on_tick(t)), "no upload at {t}");
        }
        let end = core.on_tick(63_000);
        assert_eq!(ends(&end), vec![StartEnd::NotPressed]);
        let mut uploaded = uploads(&end);
        for t in (63_500..=70_000).step_by(500) {
            uploaded |= uploads(&core.on_tick(t));
        }
        assert!(uploaded, "the edit goes out once the wait ends");
    }

    /// A start waiting for its press ends quietly when the machine goes to
    /// sleep: the lit button went out with it.
    #[test]
    fn a_waiting_start_ends_quietly_when_the_machine_sleeps() {
        let mut core = connected(false);
        core.set_ghc_info_for_test(None);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_200);
        let _ = core.on_tick(2_700);
        let out = report(&mut core, [0, 0], 20_000);
        assert_eq!(ends(&out), vec![StartEnd::NotPressed]);
        assert!(!core.start_running());
    }

    /// AC-F16.5: a profile the DE1 already holds skips the wait, not the
    /// guard.
    #[test]
    fn f16_5_a_held_profile_skips_the_wait_but_not_the_guard() {
        let mut core = connected(false);
        let p = profile(36.0);
        let first = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        let _ = ack(&mut core, &first, 1_600);
        let r = start(&mut core, &p, 1_700);
        assert_eq!(phases(&r.output), vec![StartPhase::Requested]);
        assert!(
            state_writes(&r.output).is_empty(),
            "the guard runs to 2 100"
        );
        assert_eq!(
            state_writes(&core.on_tick(2_100)),
            vec![requested_state(MachineState::Espresso)]
        );
        // Long after an upload: at once.
        let _ = report(&mut core, ESPRESSO, 2_200);
        let _ = report(&mut core, IDLE, 30_000);
        let r = start(&mut core, &p, 31_000);
        assert_eq!(
            state_writes(&r.output),
            vec![requested_state(MachineState::Espresso)]
        );
    }

    /// AC-F16.5: a failed upload, or one the DE1 never confirms, ends it.
    #[test]
    fn f16_5_upload_failure_and_timeout_end_the_start() {
        let mut core = connected(false);
        let _ = start(&mut core, &profile(36.0), 2_000);
        let out = core.cancel_profile_upload();
        assert_eq!(ends(&out), vec![StartEnd::UploadFailed]);
        // From Steam the sync waits (busy): 15 s later the start gives up.
        let mut core = connected(false);
        let _ = report(&mut core, STEAM, 1_500);
        let r = start(&mut core, &profile(36.0), 2_000);
        assert!(r.accepted && !uploads(&r.output));
        assert!(ends(&core.on_tick(16_999)).is_empty());
        assert_eq!(ends(&core.on_tick(17_000)), vec![StartEnd::UploadTimedOut]);
    }

    /// AC-F16.5: the flush must end in Idle; the ceiling still starts.
    #[test]
    fn f16_5_the_flush_must_end_in_idle() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let _ = core.on_tick(2_600);
        let _ = report(&mut core, FLUSH, 3_000);
        let out = report(&mut core, STEAM, 6_000);
        assert_eq!(
            ends(&out),
            vec![StartEnd::FlushLeftIdle {
                state: MachineState::Steam
            }]
        );
        assert!(!state_writes(&out).contains(&requested_state(MachineState::Espresso)));
        // A missed flush end: Espresso at the 30 s ceiling, via Idle because
        // the machine last reported its flush.
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let _ = core.on_tick(2_600); // the flush goes out
        let _ = report(&mut core, FLUSH, 3_000);
        // 30 s from the flush stage (entered at the upload's end, 2 100).
        assert!(state_writes(&core.on_tick(32_099)).is_empty());
        assert_eq!(
            state_writes(&core.on_tick(32_100)),
            vec![
                requested_state(MachineState::Idle),
                requested_state(MachineState::Espresso)
            ]
        );
    }

    /// #318: the start's flush is lost and steam starts at the group head.
    /// Steam is a flow begun after the tap, so the start ends at once and
    /// writes nothing, and steam carries on.
    #[test]
    fn a_flush_that_never_began_ends_the_start_without_a_write() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let flush = core.on_tick(2_600);
        assert_eq!(
            state_writes(&flush),
            vec![requested_state(MachineState::HotWaterRinse)]
        );
        let out = report(&mut core, STEAM, 4_000);
        assert_eq!(
            ends(&out),
            vec![StartEnd::OtherFlowStarted {
                state: MachineState::Steam
            }]
        );
        assert!(state_writes(&out).is_empty());
        assert!(!core.shot_starting());
        assert!(state_writes(&core.on_tick(40_000)).is_empty());
    }

    /// Steam starts while the flush waits out the guard: its request is
    /// dropped, never written, and the start still ends.
    #[test]
    fn a_dropped_flush_request_ends_the_start_without_a_write() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let out = report(&mut core, STEAM, 2_300);
        assert_eq!(
            ends(&out),
            vec![StartEnd::OtherFlowStarted {
                state: MachineState::Steam
            }]
        );
        assert!(state_writes(&core.on_tick(2_600)).is_empty());
        assert!(state_writes(&core.on_tick(15_100)).is_empty());
    }

    /// A flush that never began with nothing else happening still ends 10 s
    /// after its write.
    #[test]
    fn a_lost_flush_with_the_machine_idle_ends_after_its_entry_timeout() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let _ = core.on_tick(2_600);
        assert!(ends(&core.on_tick(12_599)).is_empty());
        let out = core.on_tick(12_600);
        assert_eq!(ends(&out), vec![StartEnd::FlushNotEntered]);
        assert!(state_writes(&out).is_empty());
    }

    #[test]
    fn a_flush_that_never_began_tells_the_user() {
        let message = StartEnd::FlushNotEntered.message();
        assert!(message.is_some_and(|m| m.starts_with("Shot not started")));
    }

    #[test]
    fn the_wake_hint_asks_for_the_flush_entry_deadline() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let _ = core.on_tick(2_600);
        assert_eq!(
            core.shot_start_deadline(),
            Some(Duration::from_millis(12_600))
        );
        let _ = report(&mut core, FLUSH, 3_000);
        assert_eq!(
            core.shot_start_deadline(),
            Some(Duration::from_millis(32_100))
        );
    }

    /// Leaving the flush normally ends the start first, so this guards a
    /// missed report: the core must not bounce a foreign flow on what it last
    /// knew.
    #[test]
    fn the_flush_ceiling_refuses_to_bounce_another_flow() {
        let mut core = connected(true);
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let _ = core.on_tick(2_600);
        let _ = report(&mut core, FLUSH, 3_000);
        core.last_state = StateInfo::parse(&STEAM, None).ok();
        let out = core.on_tick(32_100);
        assert_eq!(
            ends(&out),
            vec![StartEnd::FlushLeftIdle {
                state: MachineState::Steam
            }]
        );
        assert!(state_writes(&out).is_empty());
    }

    /// AC-F16.5: a user's request cancels the start; its upload still lands,
    /// but no Espresso follows.
    #[test]
    fn f16_5_a_user_request_cancels_the_start() {
        let mut core = connected(false);
        let r = start(&mut core, &profile(36.0), 2_000);
        let out = core.request_machine_state(MachineState::Idle);
        assert_eq!(ends(&out), vec![StartEnd::Cancelled]);
        assert_eq!(
            state_writes(&out),
            vec![requested_state(MachineState::Idle)]
        );
        let done = ack(&mut core, &r.output, 2_200);
        assert!(phases(&done).is_empty());
        assert!(state_writes(&core.on_tick(3_000)).is_empty(), "no Espresso");
        // A link drop too.
        let mut core = connected(false);
        let _ = start(&mut core, &profile(36.0), 2_000);
        let lost = core.de1_link_lost();
        assert_eq!(ends(&lost), vec![StartEnd::Cancelled]);
        assert_eq!(end_message(&lost), Some(START_LOST_LINK));
        let mut core = connected(false);
        let _ = start(&mut core, &profile(36.0), 2_000);
        let ended = core.reset();
        assert_eq!(ends(&ended), vec![StartEnd::Cancelled]);
        assert_eq!(end_message(&ended), None, "our own disconnect");
        // Espresso asked for: the shell knows whether that write went out.
        let mut core = connected(false);
        let r = start(&mut core, &profile(36.0), 2_000);
        let done = ack(&mut core, &r.output, 2_200);
        let asked = [state_writes(&done), state_writes(&core.on_tick(3_000))].concat();
        assert_eq!(asked, vec![requested_state(MachineState::Espresso)]);
        assert_eq!(end_message(&core.de1_link_lost()), None);
    }

    /// AC-F16.5: one start at a time, and the other refusals.
    #[test]
    fn f16_5_one_start_at_a_time() {
        let mut core = connected(false);
        assert!(start(&mut core, &profile(36.0), 2_000).accepted);
        let second = start(&mut core, &profile(36.0), 2_100);
        assert_eq!(second.refusal, Some(StartRefusal::AlreadyStarting));
        assert!(second.output.commands.is_empty());
        let _ = core.request_machine_state(MachineState::Idle);
        let _ = report(&mut core, ESPRESSO, 3_000);
        assert_eq!(
            start(&mut core, &profile(36.0), 3_100).refusal,
            Some(StartRefusal::ShotRunning)
        );
        let mut fresh = CremaCore::new_app_start(1);
        assert_eq!(
            start(&mut fresh, &profile(36.0), 0).refusal,
            Some(StartRefusal::NotConnected)
        );
        let mut core = connected(false);
        let mut long = profile(36.0);
        let seg = long.segments[0].clone();
        long.segments = vec![seg; 21];
        let r = start(&mut core, &long, 2_000);
        assert_eq!(
            r.refusal,
            Some(StartRefusal::TooManySteps {
                name: long.name.clone(),
                count: 21
            })
        );
        assert!(r.message.unwrap().contains("Remove 1"));
    }

    /// AC-F16.5: Espresso before our request means a group-head start.
    #[test]
    fn f16_5_espresso_before_our_request_stands_down() {
        let mut core = connected(false);
        let _ = start(&mut core, &profile(36.0), 2_000);
        let out = report(&mut core, ESPRESSO, 2_100);
        assert_eq!(ends(&out), vec![StartEnd::StoodDown]);
        assert!(state_writes(&out).is_empty());
    }

    /// AC-F16.5: a machine that ignores the request (GHC-only) frees the
    /// start after 5 s.
    #[test]
    fn f16_5_espresso_not_entered_in_5_s_fails() {
        let mut core = connected(false);
        let p = profile(36.0);
        let first = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_100),
        );
        let _ = ack(&mut core, &first, 1_200);
        let r = start(&mut core, &p, 5_000);
        assert_eq!(
            state_writes(&r.output),
            vec![requested_state(MachineState::Espresso)]
        );
        assert!(ends(&core.on_tick(9_999)).is_empty());
        let out = core.on_tick(10_000);
        assert_eq!(ends(&out), vec![StartEnd::NotEntered]);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ShotStartEnded { message: Some(m), .. } if m.contains("start it on the machine")
        )));
    }

    /// AC-F16.6: the scale gate uses the stop-at-weight target: the profile's
    /// 36 g, and none with a Quick Controls yield of 0, as the stop has it.
    #[test]
    fn f16_6_the_scale_gate_uses_saws_target() {
        let zero = CupChanges {
            yield_g: Some(0.0),
            ..CupChanges::default()
        };
        let own = CupChanges::default();
        // Require-scale: refused, nothing written.
        let mut core = connected(false);
        core.set_stop_on_weight(true);
        core.set_start_settings(false, true, false);
        let r = core.start_shot(&profile(36.0), &own, Duration::from_millis(2_000));
        assert_eq!(r.refusal, Some(StartRefusal::ScaleRequired));
        assert!(r.output.commands.is_empty());
        // Off: a notice, and the start runs.
        core.set_start_settings(false, false, false);
        let r = core.start_shot(&profile(36.0), &own, Duration::from_millis(2_100));
        assert!(r.accepted);
        assert!(r.output.events.contains(&Event::StartNotice {
            notice: StartCheck::NoScale.into()
        }));
        // With the flow estimate opted in, the notice says it stops the shot.
        let mut core = connected(false);
        core.set_stop_on_weight(true);
        core.set_flow_estimate_stop(true);
        core.set_test_profile_yield(Some(36.0));
        let r = core.start_shot(&profile(36.0), &own, Duration::from_millis(2_000));
        assert!(r.accepted);
        assert!(
            r.output.events.contains(&Event::StartNotice {
                notice: StartCheck::FlowEstimate.into()
            }),
            "{:?}",
            r.output.events
        );
        // No target: no check, and the shot doesn't stop on weight.
        for (p, qc) in [(profile(0.0), own), (profile(36.0), zero)] {
            let mut core = connected(false);
            core.set_stop_on_weight(true);
            core.set_start_settings(false, true, false);
            let r = core.start_shot(&p, &qc, Duration::from_millis(2_000));
            assert!(r.accepted);
            assert!(
                !r.output
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::StartNotice { .. }))
            );
            assert_eq!(core.weight_intent(), None);
        }
    }

    fn steam_session(core: &mut CremaCore, end_ms: u64) -> CoreOutput {
        let _ = report(core, STEAM, end_ms - 5_000);
        report(core, IDLE, end_ms)
    }

    /// AC-F16.3: 1.5 s after steam, once, only from Idle.
    #[test]
    fn f16_3_auto_purge_fires_from_idle_once() {
        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        let out = steam_session(&mut core, 10_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::WakeAt { at_ms } if (*at_ms - 11_500.0).abs() < 0.5))
        );
        // A second steam end inside the delay doesn't arm a second purge.
        let _ = steam_session(&mut core, 11_000 + 5_000);
        assert!(state_writes(&core.on_tick(11_499)).is_empty());
        assert_eq!(
            state_writes(&core.on_tick(11_500)),
            vec![requested_state(MachineState::HotWaterRinse)]
        );
        assert!(state_writes(&core.on_tick(30_000)).is_empty(), "once");
        // Off: nothing.
        let mut core = connected(false);
        let _ = steam_session(&mut core, 10_000);
        assert!(state_writes(&core.on_tick(12_000)).is_empty());
    }

    /// AC-F16.3: the purge stands down for a start, a request or another
    /// state.
    #[test]
    fn f16_3_auto_purge_stands_down_for_a_start_or_another_state() {
        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        let _ = steam_session(&mut core, 10_000);
        let _ = start(&mut core, &profile(36.0), 10_500);
        assert!(
            !state_writes(&core.on_tick(11_500))
                .contains(&requested_state(MachineState::HotWaterRinse))
        );
        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        let _ = steam_session(&mut core, 10_000);
        let _ = report(&mut core, STEAM, 10_800);
        assert!(
            state_writes(&core.on_tick(11_500)).is_empty(),
            "not from Steam"
        );
        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        let _ = steam_session(&mut core, 10_000);
        let _ = core.request_machine_state(MachineState::Sleep);
        assert!(
            !state_writes(&core.on_tick(11_500))
                .contains(&requested_state(MachineState::HotWaterRinse))
        );
    }

    /// X82: steam that ended while the link was down sends no late flush. The
    /// reconnect only closes the record. One seen ending on the new link does.
    #[test]
    fn steam_that_ended_with_the_link_down_never_purges() {
        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        let _ = report(&mut core, STEAM, 5_000);
        let _ = core.de1_link_lost();
        let out = report(&mut core, IDLE, 20_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::SteamSessionCompleted { .. })),
            "the record closes"
        );
        assert_eq!(core.starter.purge_at, None);
        assert!(state_writes(&core.on_tick(22_000)).is_empty());

        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        let _ = report(&mut core, STEAM, 5_000);
        let _ = core.de1_link_lost();
        let _ = report(&mut core, STEAM, 6_000);
        let _ = report(&mut core, IDLE, 20_000);
        assert!(core.starter.purge_at.is_some());
    }

    /// AC-F16.3: a read-only mirror never purges.
    #[test]
    fn f16_3_a_mirror_never_purges() {
        let mut core = connected(false);
        core.set_start_settings(false, false, true);
        core.set_read_only(true);
        let _ = steam_session(&mut core, 10_000);
        assert_eq!(core.starter.purge_at, None, "a mirror never arms it");
        assert!(state_writes(&core.on_tick(12_000)).is_empty());
    }

    /// Validation P3 (F16b): a start drops a request still held — Steam tapped
    /// during an upload, then Coffee: the newer intent wins.
    #[test]
    fn a_start_drops_a_held_request() {
        let mut core = connected(false);
        let p = profile(36.0);
        let first = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        let _ = core.request_machine_state(MachineState::Steam); // held behind the upload
        // Coffee with the dial moved: the start waits for its own profile,
        // after the one uploading now.
        let dialled = CupChanges {
            brew_temp: Some(p.segments[0].temp + 1.0),
            ..CupChanges::default()
        };
        let r = core.start_shot(&p, &dialled, Duration::from_millis(1_600));
        assert!(r.accepted);
        let done = ack(&mut core, &first, 1_700);
        let mut writes = state_writes(&done);
        writes.extend(state_writes(&core.on_tick(2_200)));
        assert!(
            !writes.contains(&requested_state(MachineState::Steam)),
            "Steam never goes out: {writes:?}"
        );
    }

    /// Validation P3 (F16b): a start ends only on its own upload's failure.
    #[test]
    fn an_older_uploads_failure_does_not_end_the_start() {
        let mut core = connected(false);
        let p = profile(36.0);
        // The dial's upload is in flight when Coffee is tapped with another
        // brew temperature: the start waits for its own profile.
        let _ = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        let dialled = CupChanges {
            brew_temp: Some(p.segments[0].temp + 1.0),
            ..CupChanges::default()
        };
        let r = core.start_shot(&p, &dialled, Duration::from_millis(1_600));
        assert!(r.accepted);
        let out = core.cancel_profile_upload(); // the dial's upload fails
        assert!(
            ends(&out).is_empty(),
            "not the start's upload: {:?}",
            ends(&out)
        );
        assert!(core.shot_starting());
    }

    /// AC-F16.7: a group-head start lists the checks it skipped that applied.
    #[test]
    fn f16_7_a_group_head_start_lists_the_checks_it_skipped() {
        // No scale for a weight stop, the pre-flush, a profile upload pending.
        let mut core = connected(true);
        core.set_stop_on_weight(true);
        core.set_test_profile_yield(Some(36.0));
        let p = profile(36.0);
        let _ = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        let out = report(&mut core, ESPRESSO, 2_000);
        assert_eq!(
            banner(&out),
            Some(vec![
                StartCheck::NoScale,
                StartCheck::PreFlushSkipped,
                StartCheck::ProfilePending
            ])
        );
        assert!(out.commands.is_empty(), "it never writes");
        // Nothing applies: no banner.
        let mut core = connected(false);
        let first = core.set_desired_profile_settled(
            Some(&p),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        let _ = ack(&mut core, &first, 1_600);
        assert_eq!(banner(&report(&mut core, ESPRESSO, 2_000)), None);
    }

    /// AC-F16.7: never for an app start, never on a mirror.
    #[test]
    fn f16_7_an_app_start_or_a_mirror_shows_no_banner() {
        let mut core = connected(true);
        core.set_stop_on_weight(true);
        core.set_test_profile_yield(Some(36.0));
        let r = start(&mut core, &profile(36.0), 2_000);
        let _ = ack(&mut core, &r.output, 2_100);
        let _ = core.on_tick(2_600);
        let _ = report(&mut core, FLUSH, 3_000);
        let _ = report(&mut core, IDLE, 6_000);
        assert_eq!(banner(&report(&mut core, ESPRESSO, 6_200)), None);
        let mut core = connected(true);
        core.set_read_only(true);
        assert_eq!(banner(&report(&mut core, ESPRESSO, 2_000)), None);
    }

    /// The settings survive a reset, like the stop targets.
    #[test]
    fn start_settings_survive_a_reset() {
        let mut core = connected(true);
        core.set_start_settings(true, true, true);
        let _ = core.reset();
        let s = core.user_session.start_settings;
        assert!(s.pre_flush && s.require_scale && s.steam_purge);
    }
}
