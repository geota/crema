//! Keeping the DE1's profile in step with the one the user picked — reaprime's
//! `WorkflowDeviceSync`, owned by the core so both shells run one model.
//!
//! The shell says what it wants on the machine with
//! [`CremaCore::set_desired_profile`]: the active library profile plus the
//! Quick Controls overrides, on every activation, edit, override change and
//! restore. The core remembers the fingerprint of the effective profile it
//! last pushed and uploads (through [`CremaCore::upload_crema_profile`]) when
//! the two differ:
//!
//! - **Connection generation.** The link session is shared with the packet
//!   sync ([`crate::packet_sync`]). A link drop ([`CremaCore::de1_link_lost`])
//!   or teardown ([`CremaCore::reset`]) starts a new generation, forgets what was
//!   pushed and cancels any retry. A completion or failure of an upload from
//!   an older generation is ignored.
//! - **Every connect.** The first on-ready connect sweep of a generation
//!   ([`CremaCore::connect_sweep`]) settles the connection: what was pushed is
//!   forgotten and the desired profile is uploaded, whatever an earlier
//!   connection sent — the DE1 may have been power-cycled or changed by
//!   another app. Within one connection an unchanged profile is never sent
//!   twice.
//! - **Nothing new for the DE1.** The dose and the yield are Crema's own (it
//!   stops the shot), so a change of either moves the fingerprint and not a
//!   byte the DE1 gets. When the upload due would write what this connection's
//!   last one wrote ([`ProfileWrites`]), nothing is sent: the DE1 already
//!   holds the desired profile, and [`Event::ProfileSyncHolds`] says so.
//!   Except for a start already waiting for its profile: it goes on when an
//!   upload lands, never from a tick or a state report in between.
//! - **First-step guard.** Some profiles go out differently to a DE1 whose
//!   firmware can skip a first step ([`crate::first_step`]). A build read
//!   after such an upload, or while it runs, that calls for the other form
//!   counts as a change: nothing is reported as held, a waiting start goes on
//!   waiting, and the profile goes out again.
//! - **Coalescing.** A change while an upload runs waits for it; the latest
//!   desired profile goes out when it finishes.
//! - **Settle.** A changed desired profile waits [`DESIRED_SETTLE`] (500 ms,
//!   de1app's dial debounce) after the last change, on an [`Event::WakeAt`]
//!   deadline, so a run of dial steps uploads once. The shells keep no timer
//!   of their own. A shot start doesn't wait (`DESIGN.md` §3.10).
//! - **Retry.** A failed upload is retried after 3 s, 10 s, then every 30 s
//!   ([`RETRY_DELAYS`]), driven by [`CremaCore::on_tick`]. The first failure
//!   of a streak raises one [`Event::ProfileSyncWarning`]; a success (or a
//!   disconnect) clears it. A profile the core rejects outright (too many
//!   steps) is not retried until the desired profile changes.
//! - **Busy.** Nothing is uploaded while the machine is doing something (a
//!   shot, steam, hot water, a flush, a maintenance cycle the core is
//!   following) or its state is not known yet — after a drop, until this
//!   connection's first `StateInfo`: the upload waits for Idle / Sleep
//!   (Decenza `uploadCurrentProfile` blocks active phases the same way).
//! - **Waking.** Nothing is uploaded while a wake Crema sent is still going
//!   ([`CremaCore::waking_until`], #768): until the DE1 reports awake, or the
//!   wake's own wait runs out. Decenza saw a DE1 not take a profile sent into
//!   its own wake, so its connect upload waits for the DE1 to be awake
//!   (`f38c7ffb`); a pick waits here too. With no wake on its way a sleeping
//!   DE1 still takes its profile. A shot start waits with it, well inside
//!   [`START_UPLOAD_TIMEOUT`](crate::shot_start::START_UPLOAD_TIMEOUT).
//! - **A drop ends the upload.** An upload running when the link drops
//!   cannot finish, so [`CremaCore::de1_link_lost`] fails it at once
//!   (`Aborted`, ignored by the sync as an older generation's) and the
//!   reconnect uploads without waiting for its ack timeout.
//! - **Never persisted.** Nothing here survives the process: after a restart
//!   the next connect uploads.
//! - **Hub only.** A read-only mirror core (a remote) never uploads.
//!
//! [`Event::ProfileSyncHolds`] reports each sync upload that landed, with the
//! fingerprint the DE1 now holds; a shot start waits for its own.

use std::time::Duration;

use de1_domain::{BeverageType, CremaProfile, CupChanges, StepWeightExit};
use de1_protocol::{MachineState, StateInfo};
use typeshare::typeshare;

use crate::packet_sync::LinkSession;
use crate::{CoreOutput, CremaCore, Event, ms_to_duration};

/// Waits before the retries of a failed sync upload: the first three
/// failures, then the last value for every later one (reaprime
/// `WorkflowDeviceSync.retryDelays`).
pub const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// The profile sync's state, as a shell sees it.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSyncStatus {
    /// Fingerprint of the effective profile the shell wants on the DE1, or
    /// `None` with no active profile.
    pub desired: Option<String>,
    /// Fingerprint of what this connection last pushed successfully, or
    /// `None` (nothing yet, or what the DE1 holds is unknown).
    pub last_pushed: Option<String>,
    /// A sync upload is running.
    pub uploading: bool,
    /// A failed upload is waiting for its retry.
    pub retrying: bool,
}

impl ProfileSyncStatus {
    /// The DE1 holds the desired profile.
    #[must_use]
    pub fn holds_desired(&self) -> bool {
        self.desired.is_some() && self.desired == self.last_pushed
    }
}

/// What [`CremaCore::set_desired_profile_json`] returns: the output (an upload
/// it started) and the sync's status after it.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProfileSyncOutput {
    /// Events and BLE writes.
    pub output: CoreOutput,
    /// The sync's status after the call.
    pub status: ProfileSyncStatus,
}

/// The targets a running shot holds to while the desired profile has moved
/// to another id: its profile and Quick Controls (`None` = it ran with none).
#[derive(Debug, Clone)]
pub(crate) struct TargetHold(Option<(CremaProfile, CupChanges)>);

/// The profile the shell wants on the DE1.
#[derive(Debug, Clone)]
struct Desired {
    profile: CremaProfile,
    qc: CupChanges,
    fingerprint: String,
}

impl Desired {
    fn new(profile: &CremaProfile, qc: &CupChanges) -> Self {
        let qc = de1_domain::normalize_cup_changes(profile, qc);
        Self {
            fingerprint: de1_domain::effective_profile_fingerprint(profile, &qc)
                .unwrap_or_default(),
            profile: profile.clone(),
            qc,
        }
    }
}

/// Which sync upload an upload is: carried on the core's in-flight upload so
/// its completion or failure is attributed to the generation that sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncTag {
    generation: u32,
    fingerprint: String,
}

/// All an upload puts on the DE1, and what the core takes from it when it
/// lands: two uploads with equal ones are the same upload.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProfileWrites {
    pub(crate) header: Vec<u8>,
    /// Frames, extension frames and tail, as written.
    pub(crate) frames: Vec<Vec<u8>>,
    /// The tank threshold written after them, °C.
    pub(crate) tank_temp_c: u8,
    pub(crate) title: String,
    pub(crate) beverage_type: BeverageType,
    /// The per-step weight exits, which the app sends, with the thresholds
    /// of the firmware's own exits beside them, unrounded.
    pub(crate) step_weight: StepWeightExit,
    /// Whether the first-step guard is in the frames; `None` for a profile
    /// that takes none (see [`crate::first_step`]).
    pub(crate) guard: Option<bool>,
}

/// What this connection last pushed successfully.
#[derive(Debug, Clone, PartialEq)]
struct Pushed {
    fingerprint: String,
    writes: ProfileWrites,
}

/// The sans-IO decisions; [`CremaCore`] supplies the clock, the machine's
/// readiness and the upload itself.
#[derive(Debug, Default)]
pub(crate) struct ProfileSync {
    desired: Option<Desired>,
    last_pushed: Option<Pushed>,
    /// The sync upload running, if any.
    in_flight: Option<SyncTag>,
    /// Failures since the last success.
    attempt: usize,
    /// When the next retry is due.
    retry_at: Option<Duration>,
    /// A [`Event::ProfileSyncWarning`] is raised.
    warned: bool,
    /// A desired fingerprint the core rejected outright — not retried.
    rejected: Option<String>,
    /// A changed desired profile uploads no sooner than this.
    settle_at: Option<Duration>,
    /// The fingerprint a resume put back with nobody there (a recipe step's
    /// layered body, M10): while it is the desired one it isn't uploaded,
    /// a resend or a reconnect included. A changed desired fingerprint or
    /// a start lifts it.
    quiet: Option<String>,
    /// The machine needs no first-step guard, as of the last
    /// [`CremaCore::refresh_first_step`].
    pub(crate) runs_first_step: bool,
}

/// How long a changed desired profile rests before it uploads: de1app's 0.5 s
/// dial debounce, moved into the core (`DESIGN.md` §3.10).
pub const DESIRED_SETTLE: Duration = Duration::from_millis(500);

impl ProfileSync {
    /// The fingerprint of what this connection last pushed, while it went out
    /// as this machine needs it: a firmware build read since can call for the
    /// same profile with or without its first-step guard. The fingerprint
    /// itself says nothing about the machine.
    fn pushed(&self) -> Option<&String> {
        self.last_pushed
            .as_ref()
            .filter(|p| p.writes.guard.is_none_or(|on| on != self.runs_first_step))
            .map(|p| &p.fingerprint)
    }

    fn status(&self) -> ProfileSyncStatus {
        ProfileSyncStatus {
            desired: self.desired.as_ref().map(|d| d.fingerprint.clone()),
            last_pushed: self.pushed().cloned(),
            uploading: self.in_flight.is_some(),
            retrying: self.retry_at.is_some(),
        }
    }

    /// The desired library profile and its overrides, when this connection
    /// pushed it and the DE1 still holds it — what a shot starting now runs,
    /// first-step guard or not.
    pub(crate) fn held_profile(&self) -> Option<(&CremaProfile, &CupChanges)> {
        let desired = self.desired.as_ref()?;
        (self.last_pushed.as_ref().map(|p| &p.fingerprint) == Some(&desired.fingerprint))
            .then_some((&desired.profile, &desired.qc))
    }

    /// The desired library profile and its overrides, if any: what the stop
    /// targets derive from (`DESIGN.md` §3.10).
    pub(crate) fn desired_profile(&self) -> Option<(&CremaProfile, &CupChanges)> {
        self.desired.as_ref().map(|d| (&d.profile, &d.qc))
    }

    /// The desired effective profile's fingerprint.
    pub(crate) fn desired_fingerprint(&self) -> Option<&str> {
        self.desired.as_ref().map(|d| d.fingerprint.as_str())
    }

    /// A new desired profile at `now`. A changed fingerprint starts a fresh
    /// attempt count (reaprime `_onChange`) and waits [`DESIRED_SETTLE`].
    fn set_desired(&mut self, desired: Option<Desired>, now: Duration) {
        let changed = self.desired.as_ref().map(|d| &d.fingerprint)
            != desired.as_ref().map(|d| &d.fingerprint);
        if self.quiet.as_ref() != desired.as_ref().map(|d| &d.fingerprint) {
            self.quiet = None;
        }
        self.desired = desired;
        if changed {
            self.attempt = 0;
            self.retry_at = None;
            self.rejected = None;
            self.settle_at = Some(now + DESIRED_SETTLE);
        }
    }

    /// `fingerprint` was put back with nobody there: it uploads nothing
    /// while it is desired (see [`quiet`](Self::quiet)).
    fn quiet(&mut self, fingerprint: String) {
        self.quiet = Some(fingerprint);
    }

    /// The desired profile's values changed with nobody there: it holds
    /// them for the stop targets and the next start, and uploads nothing
    /// while they stay (see [`quiet`](Self::quiet)).
    fn restore_desired(&mut self, desired: Desired) {
        self.quiet = Some(desired.fingerprint.clone());
        if self.desired.as_ref().map(|d| &d.fingerprint) == Some(&desired.fingerprint) {
            return;
        }
        self.desired = Some(desired);
        self.attempt = 0;
        self.retry_at = None;
        self.rejected = None;
        self.settle_at = None;
    }

    /// The user acted (a start or a pick): a restored desired profile may upload.
    pub(crate) fn attended(&mut self) {
        self.quiet = None;
    }

    /// The desired profile is one put back with nobody there, still.
    pub(crate) fn is_quiet(&self) -> bool {
        self.quiet.is_some()
    }

    /// Upload without waiting for the settle: a shot start.
    fn settle_now(&mut self) {
        self.settle_at = None;
    }

    /// When the core needs a tick to upload the desired profile: the end of
    /// its settle, or its retry. Only a deadline still ahead of `now`: once it
    /// has passed, the tick at it has tried, and an upload that couldn't go
    /// then (one running, the machine busy, a mirror) goes on the state
    /// change, the upload's end or the regular tick. A past wake would be
    /// answered at once, on every tick, for as long as it couldn't go.
    pub(crate) fn upload_deadline(&self, now: Duration) -> Option<Duration> {
        let desired = self.desired.as_ref()?;
        let pending = self.pushed() != Some(&desired.fingerprint)
            && self.rejected.as_ref() != Some(&desired.fingerprint);
        [self.settle_at, self.retry_at]
            .into_iter()
            .flatten()
            .filter(|at| pending && *at > now)
            .min()
    }

    /// The desired profile is still to go out on this settled link.
    fn waiting(&self, link: LinkSession) -> bool {
        link.settled
            && self.in_flight.is_none()
            && self.desired.as_ref().is_some_and(|desired| {
                [self.quiet.as_ref(), self.pushed(), self.rejected.as_ref()]
                    .iter()
                    .all(|f| *f != Some(&desired.fingerprint))
            })
    }

    /// The link is gone: a new generation. Returns whether a raised warning
    /// must be cleared.
    fn disconnected(&mut self) -> bool {
        self.last_pushed = None;
        self.in_flight = None;
        self.attempt = 0;
        self.retry_at = None;
        self.rejected = None;
        std::mem::take(&mut self.warned)
    }

    /// This generation's link just settled (its first on-ready sweep); a
    /// second sweep on the same connection does not re-upload.
    fn settled(&mut self) {
        self.last_pushed = None;
        self.attempt = 0;
        self.retry_at = None;
    }

    /// The desired profile to upload now, if one is due and the machine can
    /// take it (`ready`).
    fn due(&self, now: Duration, ready: bool, link: LinkSession) -> Option<Desired> {
        let desired = self.desired.as_ref()?;
        let due = link.settled
            && link.state_seen
            && ready
            && self.quiet.as_ref() != Some(&desired.fingerprint)
            && self.in_flight.is_none()
            && self.pushed() != Some(&desired.fingerprint)
            && self.rejected.as_ref() != Some(&desired.fingerprint)
            && self.settle_at.is_none_or(|at| now >= at)
            && self.retry_at.is_none_or(|at| now >= at);
        due.then(|| desired.clone())
    }

    /// A sync upload is running, or the desired profile differs from what
    /// this settled link last pushed and its upload is due once the settle
    /// ends (no failure streak, not rejected): a flow-calibration write goes
    /// after it (#674).
    fn upload_owed(&self, link: LinkSession) -> bool {
        let Some(desired) = self.desired.as_ref() else {
            return false;
        };
        self.in_flight.is_some()
            || (link.settled
                && self.quiet.as_ref() != Some(&desired.fingerprint)
                && self.attempt == 0
                && self.retry_at.is_none()
                && self.pushed() != Some(&desired.fingerprint)
                && self.rejected.as_ref() != Some(&desired.fingerprint))
    }

    /// A sync upload of `fingerprint` started: its tag.
    fn started(&mut self, fingerprint: String, generation: u32) -> SyncTag {
        let tag = SyncTag {
            generation,
            fingerprint,
        };
        self.retry_at = None;
        self.in_flight = Some(tag.clone());
        tag
    }

    /// Any upload started: what the DE1 holds is about to change.
    fn upload_started(&mut self) {
        self.last_pushed = None;
    }

    /// The upload of `fingerprint` would write what the DE1 already holds:
    /// it holds that profile now. False, changing nothing, when it wouldn't.
    fn already_holds(&mut self, fingerprint: &str, writes: &ProfileWrites) -> bool {
        let Some(pushed) = self.last_pushed.as_mut().filter(|p| p.writes == *writes) else {
            return false;
        };
        fingerprint.clone_into(&mut pushed.fingerprint);
        true
    }

    /// An upload of `writes` completed. `tag` is the sync's (or `None` for another
    /// upload: the cold-maintenance profile). Returns whether a raised
    /// warning must be cleared and, for a sync upload of this generation,
    /// the fingerprint the DE1 now holds: none when the machine turned out,
    /// while it ran, to need the profile the other way (see
    /// [`pushed`](Self::pushed)).
    fn completed(
        &mut self,
        tag: Option<SyncTag>,
        writes: ProfileWrites,
        generation: u32,
    ) -> (bool, Option<String>) {
        let Some(tag) = tag else {
            // Something else is on the machine now.
            self.last_pushed = None;
            return (false, None);
        };
        if tag.generation != generation {
            return (false, None);
        }
        self.in_flight = None;
        self.attempt = 0;
        self.retry_at = None;
        self.last_pushed = Some(Pushed {
            fingerprint: tag.fingerprint.clone(),
            writes,
        });
        (std::mem::take(&mut self.warned), self.pushed().cloned())
    }

    /// A sync upload of `tag` failed at `now`: schedule the retry. Returns
    /// whether a warning must be raised (the first failure of a streak).
    /// Another generation's failure is ignored.
    fn failed(&mut self, tag: &SyncTag, now: Duration, generation: u32) -> bool {
        if tag.generation != generation {
            return false;
        }
        self.in_flight = None;
        self.last_pushed = None;
        let delay = RETRY_DELAYS[self.attempt.min(RETRY_DELAYS.len() - 1)];
        self.attempt = self.attempt.saturating_add(1);
        self.retry_at = Some(now + delay);
        !std::mem::replace(&mut self.warned, true)
    }

    /// The core refused `fingerprint` outright (validation): no retries until
    /// the desired profile changes. Returns whether a warning must be raised.
    fn rejected(&mut self, fingerprint: String) -> bool {
        self.rejected = Some(fingerprint);
        !std::mem::replace(&mut self.warned, true)
    }

    /// A foreign upload replaced the running sync upload before it finished.
    fn superseded(&mut self) {
        self.in_flight = None;
        self.last_pushed = None;
    }
}

/// The machine states a profile may be written in: nothing is running.
fn idle_enough(state: MachineState) -> bool {
    matches!(
        state,
        MachineState::Idle | MachineState::Sleep | MachineState::SchedIdle
    )
}

/// Who changes the desired profile.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DesiredFrom<'a> {
    /// The shell picked (or re-sent) it, or a start runs it: another profile
    /// may end this cup. `saved` is the saved profile the
    /// shell sent with it, which comes back when a recipe's values come off;
    /// `None` when the core took the body from its own state, where a
    /// recipe step's values may be in it.
    Pick { saved: Option<&'a CremaProfile> },
    /// The cup's own refresh re-adopts what is desired: never a pick, so a
    /// cup an Undo restored on another profile isn't ended by the profile
    /// still desired (#740).
    Refresh,
}

impl CremaCore {
    /// Tell the core which profile the DE1 should hold: the library
    /// `profile` (`None` = no active profile) with the Quick Controls
    /// overrides `qc`, as [`upload_crema_profile`](Self::upload_crema_profile)
    /// applies them. Called on every activation, edit, override change and
    /// restore; uploads at once when the connection is settled, the machine
    /// is idle and the DE1 does not hold it yet (see the module docs).
    pub fn set_desired_profile(
        &mut self,
        profile: Option<&CremaProfile>,
        qc: &CupChanges,
        now: Duration,
    ) -> CoreOutput {
        let mut out = self.set_desired_profile_settling(profile, qc, now, true);
        // A profile activation writes its flow multiplier (#674), after the
        // upload when one runs.
        self.flow_cal_pump(&mut out);
        out
    }

    /// [`set_desired_profile`](Self::set_desired_profile), already settled:
    /// for tests about the sync rather than the dial's settle.
    #[cfg(test)]
    pub(crate) fn set_desired_profile_settled(
        &mut self,
        profile: Option<&CremaProfile>,
        qc: &CupChanges,
        now: Duration,
    ) -> CoreOutput {
        self.set_desired_profile_settling(profile, qc, now, false)
    }

    /// [`set_desired_profile`](Self::set_desired_profile), with or without
    /// the [`DESIRED_SETTLE`] wait. `profile` is the shell's saved one.
    pub(crate) fn set_desired_profile_settling(
        &mut self,
        profile: Option<&CremaProfile>,
        qc: &CupChanges,
        now: Duration,
        settle: bool,
    ) -> CoreOutput {
        self.set_desired_profile_as(
            profile,
            qc,
            now,
            settle,
            DesiredFrom::Pick { saved: profile },
        )
    }

    /// [`set_desired_profile_settling`](Self::set_desired_profile_settling),
    /// for whoever `from` says.
    pub(crate) fn set_desired_profile_as(
        &mut self,
        profile: Option<&CremaProfile>,
        qc: &CupChanges,
        now: Duration,
        settle: bool,
        from: DesiredFrom<'_>,
    ) -> CoreOutput {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        // A recipe Shot step due now is prepared first, so this change
        // comes after it; the drive below says what both changed.
        self.prepare_recipe_shot(&mut out);
        let profile = if let DesiredFrom::Pick { saved } = from {
            // A recipe keeps its prepared step's body, whatever is sent: a
            // pick leaves it first (`shot_prepare`).
            self.recipe_desired(profile, saved)
        } else {
            // The cup's own refresh re-adopts what is desired now (the
            // prepare may just have changed it), and is never a pick.
            self.profile_sync
                .desired_profile()
                .map(|(p, _)| p.clone())
                .or_else(|| profile.cloned())
        };
        let profile = profile.as_ref();
        // This cup (#659): another profile ends it, a maintenance one sets it
        // aside; its changes go over the shell's Quick Controls.
        self.user_session.shell_qc = *qc;
        if matches!(from, DesiredFrom::Pick { .. }) {
            self.cup_profile_picked(profile, &mut out);
        }
        let qc = self.cup_qc(profile);
        self.adopt_desired_profile(profile, &qc);
        self.drive_recipe_prepare(&mut out);
        if !settle {
            self.profile_sync.settle_now();
        }
        // A scale that computes the ratio itself takes the new dose at once.
        self.push_scale_dose(&mut out);
        // The packet's group target follows the profile (F5.3); it goes
        // before any upload, as in the connect sweep.
        self.drive_shot_settings(&mut out, false);
        self.drive_profile_sync(&mut out);
        // A settling profile needs a tick at its deadline.
        self.emit_wake(&mut out);
        self.gate_read_only(out)
    }

    /// Make `profile` with `qc` the desired profile, and its targets the
    /// live ones at once: the yield, the volume limit and the hot-water
    /// ratio's basis (`DESIGN.md` §3.10). Another profile turns the yield dot
    /// back on. Only the upload waits for the settle.
    pub(crate) fn adopt_desired_profile(
        &mut self,
        profile: Option<&CremaProfile>,
        qc: &CupChanges,
    ) {
        let desired = profile.map(|p| Desired::new(p, qc));
        let new_id = desired.as_ref().map(|d| d.profile.id.clone());
        let old_id = self
            .profile_sync
            .desired
            .as_ref()
            .map(|d| d.profile.id.clone());
        if self.shot_started.is_some() {
            // A shot runs the profile it was given: a pick of another id keeps
            // that profile's targets, and its dot, until the shot ends. Dial
            // steps on the running profile apply at once (REVIEW-401 S1).
            let running_id = match &self.target_hold {
                Some(hold) => hold.0.as_ref().map(|(p, _)| p.id.clone()),
                None => old_id,
            };
            if new_id == running_id {
                self.target_hold = None;
            } else if self.target_hold.is_none() {
                let held = self
                    .profile_sync
                    .desired_profile()
                    .map(|(p, qc)| (p.clone(), *qc));
                self.target_hold = Some(TargetHold(held));
            }
        } else if old_id != new_id {
            self.user_session.weight_target_disabled = false;
        }
        self.profile_sync.set_desired(desired, self.clock);
        self.refresh_auto_stop_targets();
    }

    /// `profile` with `qc` as the desired profile, uploading nothing until
    /// a changed desired profile or a start (a resume, M10): the stop
    /// targets follow.
    pub(crate) fn restore_desired_profile(&mut self, profile: &CremaProfile, qc: &CupChanges) {
        let desired = Desired::new(profile, qc);
        if self.profile_sync.desired.is_none() {
            // Nothing desired yet: the shell's send of this profile, at
            // startup or a reconnect, is not a change.
            self.profile_sync.quiet(desired.fingerprint);
            return;
        }
        self.profile_sync.restore_desired(desired);
        self.refresh_auto_stop_targets();
    }

    /// The profile the stop targets come from: the one a running shot holds
    /// to, else the desired profile.
    pub(crate) fn target_source(&self) -> Option<(&CremaProfile, &CupChanges)> {
        match &self.target_hold {
            Some(hold) => hold.0.as_ref().map(|(p, qc)| (p, qc)),
            None => self.profile_sync.desired_profile(),
        }
    }

    /// The shot ended: a profile picked during it takes over the targets, and
    /// another id turns the dot back on.
    pub(crate) fn release_target_hold(&mut self) {
        let Some(hold) = self.target_hold.take() else {
            return;
        };
        let held_id = hold.0.as_ref().map(|(p, _)| p.id.as_str());
        let desired_id = self
            .profile_sync
            .desired_profile()
            .map(|(p, _)| p.id.as_str());
        if held_id != desired_id {
            self.user_session.weight_target_disabled = false;
        }
        self.refresh_auto_stop_targets();
    }

    /// The JSON face of [`set_desired_profile`](Self::set_desired_profile)
    /// both bridges export: a library `CremaProfile` JSON (`None` = no active
    /// profile) and an optional `CupChanges` JSON. A malformed payload
    /// comes back as one [`Event::DecodeError`] and changes nothing.
    pub fn set_desired_profile_json(
        &mut self,
        profile_json: Option<&str>,
        qc_json: Option<&str>,
        now_ms: u64,
    ) -> ProfileSyncOutput {
        let parsed = profile_json
            .map(serde_json::from_str::<CremaProfile>)
            .transpose()
            .map_err(|e| format!("profile JSON parse failed: {e}"))
            .and_then(|p| {
                de1_domain::parse_cup_changes(qc_json)
                    .map(|qc| (p, qc))
                    .map_err(|e| format!("overrides JSON parse failed: {e}"))
            });
        let output = match parsed {
            Ok((profile, qc)) => {
                self.set_desired_profile(profile.as_ref(), &qc, ms_to_duration(now_ms))
            }
            Err(message) => {
                let mut out = CoreOutput::default();
                out.events.push(Event::DecodeError { message });
                out
            }
        };
        ProfileSyncOutput {
            output,
            status: self.profile_sync_status(),
        }
    }

    /// The desired profile's upload is owed (see `ProfileSync::upload_owed`).
    pub(crate) fn profile_sync_upload_owed(&self) -> bool {
        self.profile_sync.upload_owed(self.link)
    }

    /// When the core needs a tick for the desired profile's upload: its
    /// settle or retry, but no sooner than a wake on its way can end
    /// ([`waking_until`](Self::waking_until)).
    pub(crate) fn profile_upload_deadline(&self) -> Option<Duration> {
        let own = self.profile_sync.upload_deadline(self.clock);
        match self.waking_until() {
            Some(until) if self.profile_sync.waiting(self.link) => {
                Some(own.map_or(until, |at| at.max(until)))
            }
            _ => own,
        }
    }

    /// The profile sync's state — whether the DE1 holds the desired profile,
    /// an upload is running or a retry is waiting.
    pub fn profile_sync_status(&self) -> ProfileSyncStatus {
        self.profile_sync.status()
    }

    /// The link is gone (a drop or a teardown): a new link generation for
    /// both syncs (see the module docs and [`crate::packet_sync`]).
    pub(crate) fn link_lost_session(&mut self, out: &mut CoreOutput) {
        self.power_link_lost();
        self.water_follow.new_link();
        self.tell_water_follow(out);
        self.link.generation = self.link.generation.wrapping_add(1);
        self.link.settled = false;
        self.link.heard = false;
        self.link.state_seen = false;
        self.link.headless_written = false;
        self.packet_sync_new_generation();
        if self.profile_sync.disconnected() {
            out.events.push(Event::ProfileSyncWarning { active: false });
        }
    }

    /// A `StateInfo` notification arrived, before
    /// [`handle_state`](Self::handle_state) records it. Returns whether it is
    /// the first of this generation, which makes the machine's state known
    /// again after a drop; when it repeats the state from before the drop (no
    /// change for `handle_state` to act on) a deferred upload is driven here.
    pub(crate) fn link_state_seen(&mut self, info: StateInfo, out: &mut CoreOutput) -> bool {
        let first = !std::mem::replace(&mut self.link.state_seen, true);
        self.link.headless_written = false;
        if first && self.last_state == Some(info) {
            self.drive_profile_sync(out);
        }
        first
    }

    /// Settle this generation's link: the on-ready connect sweep calls it
    /// before its writes, so the packet sync lets the sweep's packet
    /// through. Returns whether the link just settled (its first sweep).
    pub(crate) fn settle_link(&mut self) -> bool {
        !std::mem::replace(&mut self.link.settled, true)
    }

    /// The on-ready sweep's last step: a link that just settled forgets what
    /// was pushed, then the desired profile goes out after every setting.
    pub(crate) fn profile_sync_settled(&mut self, newly_settled: bool, out: &mut CoreOutput) {
        if newly_settled {
            self.profile_sync.settled();
        }
        self.drive_profile_sync(out);
        // Held by a wake sent before the settings: a tick for when it ends.
        if self.waking_until().is_some() {
            self.emit_wake(out);
        }
    }

    /// Any upload is starting: what the DE1 holds is changing. A running sync
    /// upload it replaces (the cold-maintenance profile) is not a failure:
    /// the sync re-uploads once that run is over.
    pub(crate) fn profile_sync_upload_starting(&mut self) {
        if self.profile_sync.in_flight.is_some() {
            if let Some(upload) = self.profile_upload.as_mut() {
                upload.sync = None;
            }
            if let Some(parked) = self.parked_upload.as_mut() {
                parked.sync = None;
            }
            self.profile_sync.superseded();
        }
        self.profile_sync.upload_started();
    }

    /// An upload of `writes` completed; `tag` says whether it was a sync upload.
    pub(crate) fn profile_sync_upload_completed(
        &mut self,
        tag: Option<SyncTag>,
        writes: ProfileWrites,
        out: &mut CoreOutput,
    ) {
        self.refresh_first_step();
        let (clear_warning, holds) = self
            .profile_sync
            .completed(tag, writes, self.link.generation);
        if clear_warning {
            out.events.push(Event::ProfileSyncWarning { active: false });
        }
        if let Some(fingerprint) = holds {
            // A shot start waiting for this profile goes on.
            self.start_on_sync_holds(&fingerprint, out);
            out.events.push(Event::ProfileSyncHolds { fingerprint });
        }
        // A change that arrived meanwhile goes out now.
        self.drive_profile_sync_when(true, out);
    }

    /// The group target the steam / hot-water packet carries: the effective
    /// desired profile's brew temperature (its first step after the Quick
    /// Controls shift). de1app sends `espresso_temperature`; Decenza sends the
    /// profile's temperature, or the override. `None` with no desired profile.
    pub(crate) fn profile_group_temp_c(&self) -> Option<f32> {
        self.profile_sync.desired_profile().map(|(profile, qc)| {
            de1_domain::brew_temp_anchor(&de1_domain::effective_crema_profile(profile, qc))
        })
    }

    /// An upload failed; `tag` says whether it was a sync upload.
    pub(crate) fn profile_sync_upload_failed(
        &mut self,
        tag: Option<SyncTag>,
        out: &mut CoreOutput,
    ) {
        match tag {
            Some(tag) => {
                if self
                    .profile_sync
                    .failed(&tag, self.clock, self.link.generation)
                {
                    out.events.push(Event::ProfileSyncWarning { active: true });
                }
                // A shot start waiting for this upload is over (the core
                // retries); an older upload's failure is not its own.
                self.start_on_sync_failed(&tag.fingerprint, out);
            }
            // Another upload (the cold profile) failed: the DE1 holds an
            // unknown mix, so the desired profile goes back once it can.
            None => self.profile_sync.upload_started(),
        }
    }

    /// Upload the desired profile if one is due — see the module docs. Run
    /// after everything that can make one due: a desired change, the connect
    /// sweep, a state change, a finished upload, and every tick (retries).
    pub(crate) fn drive_profile_sync(&mut self, out: &mut CoreOutput) {
        self.drive_profile_sync_when(false, out);
    }

    /// The upload of `desired` would change nothing on the DE1: it holds that
    /// profile now, with nothing sent. The tank threshold can also be written
    /// by a settings sweep, so its last value counts too.
    fn profile_sync_already_holds(&mut self, desired: &Desired, out: &mut CoreOutput) -> bool {
        let Some(writes) = self.crema_profile_writes(&desired.profile, &desired.qc) else {
            return false;
        };
        if self.tank_temp_threshold_c != Some(writes.tank_temp_c)
            || !self
                .profile_sync
                .already_holds(&desired.fingerprint, &writes)
        {
            return false;
        }
        if std::mem::take(&mut self.profile_sync.warned) {
            out.events.push(Event::ProfileSyncWarning { active: false });
        }
        self.start_on_sync_holds(&desired.fingerprint, out);
        out.events.push(Event::ProfileSyncHolds {
            fingerprint: desired.fingerprint.clone(),
        });
        true
    }

    /// [`drive_profile_sync`](Self::drive_profile_sync); `landed`: an upload
    /// has just completed.
    fn drive_profile_sync_when(&mut self, landed: bool, out: &mut CoreOutput) {
        self.refresh_first_step();
        let ready = !self.read_only
            && !self.firmware_locks_writes()
            && self.profile_upload.is_none()
            && self.parked_upload.is_none()
            && self.maintenance.is_none()
            // A request waiting out the profile-download guard goes first: a
            // new upload would hold it again (F16).
            && !self.request_held()
            // A start past its sync stage is flushing or requesting Espresso.
            && !self.start_past_sync()
            // A wake Crema sent is still going (#768).
            && self.waking_until().is_none()
            // The DE1 may still start the water it was asked for (#864).
            && !self.follow_on_its_way()
            && self.last_state.is_some_and(|s| idle_enough(s.state));
        let Some(desired) = self.profile_sync.due(self.clock, ready, self.link) else {
            return;
        };
        if (landed || !self.start_awaits_sync()) && self.profile_sync_already_holds(&desired, out) {
            return;
        }
        match self.upload_crema_profile(&desired.profile, &desired.qc, self.clock) {
            Ok((upload, fingerprint)) => {
                out.events.extend(upload.events);
                out.commands.extend(upload.commands);
                if self.profile_upload_in_progress() {
                    let tag = self.profile_sync.started(fingerprint, self.link.generation);
                    if let Some(running) = self.profile_upload.as_mut() {
                        running.sync = Some(tag.clone());
                    }
                    if let Some(parked) = self.parked_upload.as_mut() {
                        parked.sync = Some(tag);
                    }
                }
            }
            Err(err) => {
                out.events.push(Event::ProfileUploadFailed {
                    reason: crate::ProfileUploadFailure::from(err),
                });
                self.start_on_sync_failed(&desired.fingerprint, out);
                if self.profile_sync.rejected(desired.fingerprint) {
                    out.events.push(Event::ProfileSyncWarning { active: true });
                }
            }
        }
    }
}

/// Test seams for the stop targets: each edits one field of the desired
/// profile (a blank one with no targets when none is desired) the way a shell
/// would, without driving the sync.
#[cfg(test)]
impl CremaCore {
    pub(crate) fn edit_test_desired(
        &mut self,
        edit: impl FnOnce(&mut CremaProfile, &mut CupChanges),
    ) {
        let (mut profile, mut qc) = self.profile_sync.desired.as_ref().map_or_else(
            || {
                let blank = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
                let profile = CremaProfile {
                    id: "test-profile".to_owned(),
                    yield_out: 0.0,
                    max_total_volume_ml: 0,
                    ..blank
                };
                (profile, CupChanges::default())
            },
            |d| (d.profile.clone(), d.qc),
        );
        edit(&mut profile, &mut qc);
        self.adopt_desired_profile(Some(&profile), &qc);
    }

    /// The DE1 holds the desired profile, as if this connection pushed it:
    /// a shot starting now runs it (its `as_run`).
    pub(crate) fn hold_test_desired(&mut self) {
        let sync = &mut self.profile_sync;
        sync.last_pushed = sync.desired.as_ref().map(|d| Pushed {
            fingerprint: d.fingerprint.clone(),
            writes: ProfileWrites {
                header: Vec::new(),
                frames: Vec::new(),
                tank_temp_c: 0,
                title: d.profile.name.clone(),
                beverage_type: BeverageType::default(),
                step_weight: StepWeightExit::default(),
                guard: None,
            },
        });
    }

    /// The desired profile's own yield, g (`None` = 0, no target).
    pub(crate) fn set_test_profile_yield(&mut self, grams: Option<f32>) {
        self.edit_test_desired(|p, _| p.yield_out = grams.unwrap_or(0.0));
    }

    /// The Quick Controls yield, g (`None` = the profile's).
    pub(crate) fn set_test_dial_yield(&mut self, grams: Option<f32>) {
        self.edit_test_desired(|_, qc| qc.yield_g = grams);
    }

    /// The desired profile's volume limit, ml (`None` = 0, no limit).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn set_test_volume_limit(&mut self, ml: Option<f32>) {
        self.edit_test_desired(|p, _| p.max_total_volume_ml = ml.map_or(0, |v| v as u16));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(generation: u32, fp: &str) -> SyncTag {
        SyncTag {
            generation,
            fingerprint: fp.to_owned(),
        }
    }

    fn writes() -> ProfileWrites {
        ProfileWrites {
            header: vec![1],
            frames: vec![vec![2]],
            tank_temp_c: 0,
            title: "Daily".to_owned(),
            beverage_type: BeverageType::default(),
            step_weight: StepWeightExit::default(),
            guard: None,
        }
    }

    fn desired(fp: &str) -> Desired {
        let profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
        Desired {
            profile,
            qc: CupChanges::default(),
            fingerprint: fp.to_owned(),
        }
    }

    /// AC-F7.3 (model half): a completion or failure from an older
    /// generation changes nothing.
    #[test]
    fn f7_3_stale_generation_results_are_ignored() {
        let mut sync = ProfileSync::default();
        sync.settled();
        sync.set_desired(Some(desired("a")), Duration::ZERO);
        let old = sync.started("a".into(), 0);
        assert!(!sync.disconnected());
        sync.settled();
        assert_eq!(
            sync.completed(Some(old.clone()), writes(), 1),
            (false, None)
        );
        assert_eq!(sync.last_pushed, None);
        assert!(!sync.failed(&old, Duration::ZERO, 1));
        assert_eq!(sync.retry_at, None);
        // The new generation's own upload counts.
        let new = sync.started("a".into(), 1);
        assert_eq!(
            sync.completed(Some(new), writes(), 1),
            (false, Some("a".into()))
        );
        assert_eq!(sync.pushed().map(String::as_str), Some("a"));
        let _ = tag(0, "x");
    }

    /// AC-HW10b (R2): an upload result tagged before a `reset()` is
    /// ignored — the generation it carries is never reused.
    #[test]
    fn stale_result_after_reset_ignored() {
        let mut core = crate::CremaCore::new_with_model(1);
        let _ = core.on_notification(crate::Source::De1State, &[2, 0], 0);
        let profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
        let _ = core.set_desired_profile_settled(
            Some(&profile),
            &CupChanges::default(),
            Duration::ZERO,
        );
        let _ = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 10);
        let tag = core
            .profile_upload
            .as_ref()
            .and_then(|u| u.sync.clone())
            .expect("a sync upload runs");
        let _ = core.reset();
        let mut out = CoreOutput::default();
        core.profile_sync_upload_completed(Some(tag), writes(), &mut out);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::ProfileSyncHolds { .. }))
        );
        assert_eq!(core.profile_sync_status().last_pushed, None);
    }

    /// AC-F7.4 (model half): 3 s, 10 s, 30 s, then 30 s; one warning per streak.    /// AC-F7.4 (model half): 3 s, 10 s, 30 s, then 30 s; one warning per streak.
    #[test]
    fn f7_4_retry_backoff_schedule() {
        let mut sync = ProfileSync::default();
        sync.settled();
        let link = LinkSession {
            settled: true,
            state_seen: true,
            ..LinkSession::default()
        };
        sync.set_desired(Some(desired("a")), Duration::ZERO);
        let mut now = Duration::ZERO;
        let mut warnings = 0;
        for expected in [3, 10, 30, 30, 30] {
            let t = sync.started("a".into(), 0);
            if sync.failed(&t, now, 0) {
                warnings += 1;
            }
            let at = sync.retry_at.expect("a retry is scheduled");
            assert_eq!(at - now, Duration::from_secs(expected));
            assert!(
                sync.due(at - Duration::from_millis(1), true, link)
                    .is_none()
            );
            assert!(sync.due(at, true, link).is_some());
            now = at;
        }
        assert_eq!(warnings, 1, "one warning for the streak");
        let t = sync.started("a".into(), 0);
        assert_eq!(
            sync.completed(Some(t), writes(), 0),
            (true, Some("a".into())),
            "success clears it"
        );
    }
}
