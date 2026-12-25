//! Flow calibration, measure only (#673): the core's side of
//! [`de1_domain::flow_calibration`].
//!
//! - `C_shot` is latched at the shot's start from the last verified
//!   `CalibrationFlowMultiplier` read-back on this link. A multiplier write
//!   clears the read-back, and one during a shot clears that shot's `C_shot`.
//! - While the shot flows, each sample adds the water that reached the puck
//!   and checks the scale's authority, so the shot knows whether a trusted
//!   scale weighed all of it.
//! - At completion (after the post-shot settle) the estimator runs and a
//!   draft row waits; [`take_stored_shot`](CremaCore::take_stored_shot)
//!   gives it the stored shot's id and profile id, turns a replay or a
//!   mirror into a rejection, and appends it to the ledger.
//!
//! Nothing here writes to the DE1.

use std::time::Duration;

use de1_domain::flow_calibration::{
    FlowCalRejection, FlowCalibrationState, LedgerRow, ScaleVerdict, ShotFlowCalInput,
    evaluate_shot,
};
use de1_domain::flow_weight::counts_toward_cup;
use de1_domain::saw_learning::SawModelLoad;
use de1_domain::scale_trust::{ScaleLink, WeightAuthority};
use de1_domain::session::Blocked;
use de1_domain::{
    BeverageType, ShotCaptureContext, ShotPhase, StopReason, StoredShot, TimedSample,
    effective_crema_profile, to_wire,
};

use de1_domain::flow_cal_control::from_milli;
use de1_protocol::MachineState;

use crate::flow_cal_writes::{Intent, NotApplied, Owed};
use crate::{CoreOutput, CremaCore};

/// The flow-calibration state the core keeps.
#[derive(Debug, Default)]
pub(crate) struct FlowCal {
    /// The ledger and each machine's write state: persistent user data,
    /// carried across a reset.
    pub(crate) state: FlowCalibrationState,
    /// The shell seeded the ledger and it parsed: until then (and after a
    /// blob that didn't), nothing writes or changes write state (#674).
    pub(crate) ledger_ok: bool,
    /// The profile the DE1 is meant to hold, as last seen: a change is a
    /// profile activation.
    pub(crate) active: Option<(String, BeverageType)>,
    /// The generation of the newest write.
    pub(crate) generation: u64,
    /// The last confirmed multiplier read-back on this link (raw
    /// thousandths); `None` before one and while a write waits.
    pub(crate) readback: Option<u32>,
    /// The link's latest register read, confirmed or not.
    pub(crate) last_read: Option<u32>,
    /// This link's connect check ran.
    pub(crate) checked: bool,
    /// The firmware build read on this link: the cap follows it, never a
    /// build from an earlier link.
    pub(crate) link_build: Option<u32>,
    /// The serial was read on this link.
    pub(crate) link_serial: bool,
    /// The connect check's own read of the register went out on this link.
    pub(crate) check_read_sent: bool,
    /// A state request that enters a flow (or a maintenance cycle) went out
    /// and no report has shown the machine take it yet: the state asked
    /// for, the state the machine was in, and when the hold lapses (set at
    /// the request from the policy then, `CremaCore::request_hold`).
    pub(crate) requested: Option<(MachineState, Option<MachineState>, std::time::Duration)>,
    /// The newest write's read-back went missing or didn't match: read the
    /// register again at the next quiet moment.
    pub(crate) recheck: bool,
    /// The next write is the one retry of a write that didn't land.
    pub(crate) retrying: bool,
    /// A write and its retry didn't land, waiting for Try again.
    pub(crate) not_applied: Option<NotApplied>,
    /// The newest write sent and not yet read back.
    pub(crate) issued: Option<Intent>,
    /// The read-backs owed for the writes sent, oldest first, as
    /// `(generation, raw)`: the DE1 answers in order, so only the front
    /// can be the next one, and only the newest's confirms.
    pub(crate) owed: std::collections::VecDeque<Owed>,
    /// A write trigger waits for the machine to go quiet.
    pub(crate) want: bool,
    /// A user's write on a hands-off machine, waiting for it to go quiet.
    pub(crate) manual: Option<u32>,
    /// The state changed with no output to say so: the next one does.
    pub(crate) dirty: bool,
    /// While a recipe is in progress: the first `seq` its own shots can
    /// have. A suggestion from there on waits for the run to end (#865).
    pub(crate) held_from: Option<u64>,
    /// The running shot's tracking.
    shot: Option<ShotTrack>,
    /// The last finished shot's draft row and its machine, waiting for
    /// [`CremaCore::take_stored_shot`].
    pending: Option<(u32, LedgerRow)>,
    /// On a remote, the hub's "Weight estimate model" view, from its relay
    /// snapshot (#747): what the remote's estimate and row show.
    pub(crate) hub_retention: Option<crate::RetentionView>,
}

impl FlowCal {
    /// The DE1 link dropped (an unexpected drop, the core kept): this link's
    /// read-back, identity, connect check and waiting writes go. The running
    /// shot's tracking stays (the drop may be brief; the shot's record knows
    /// it wasn't fully recorded). A write sent and not read back stays in the
    /// machine's state: the next connect resolves it.
    pub(crate) fn link_dropped(&mut self) {
        self.readback = None;
        self.last_read = None;
        self.link_build = None;
        self.link_serial = false;
        self.check_read_sent = false;
        self.checked = false;
        self.issued = None;
        self.owed.clear();
        self.recheck = false;
        self.retrying = false;
        self.not_applied = None;
        self.want = false;
        self.manual = None;
        self.requested = None;
    }

    /// The core is torn down (a reset): as [`link_dropped`](Self::link_dropped),
    /// and the running shot's tracking goes too; the ledger, the write state
    /// and a finished shot's draft row stay.
    pub(crate) fn link_lost(&mut self) {
        self.link_dropped();
        self.shot = None;
    }
}

/// What one shot gathers while it runs.
#[derive(Debug, Clone, Copy)]
struct ShotTrack {
    /// The multiplier it runs with (raw thousandths), `None` when unknown or
    /// written to.
    c_shot: Option<u32>,
    /// Its beverage type at the start.
    beverage: BeverageType,
    /// Water that reached the puck, ml.
    cup_ml: f32,
    /// The first stop command, seconds since flow began.
    stop_at_s: Option<f32>,
    /// A sample during flow had a trusted scale.
    trusted_seen: bool,
    /// The first sample during flow whose scale wasn't trusted, and why.
    scale_fault: Option<FlowCalRejection>,
}

impl ShotTrack {
    fn verdict(&self, scale_connected: bool) -> ScaleVerdict {
        match (self.scale_fault, self.trusted_seen) {
            (Some(why), _) => ScaleVerdict::Rejected(why),
            (None, true) => ScaleVerdict::Trusted,
            (None, false) if !scale_connected => ScaleVerdict::Rejected(FlowCalRejection::NoScale),
            (None, false) => ScaleVerdict::Rejected(FlowCalRejection::ScaleDisturbed),
        }
    }
}

/// Why `authority` (on `link`) isn't a trusted scale, or `None` when it is
/// (or may yet be: a tare still landing).
fn scale_fault(authority: WeightAuthority, link: ScaleLink) -> Option<FlowCalRejection> {
    let stale = matches!(
        link,
        ScaleLink::Stale { .. } | ScaleLink::Dead { .. } | ScaleLink::TooSlow { .. }
    );
    match authority {
        WeightAuthority::Trusted | WeightAuthority::Pending => None,
        _ if link == ScaleLink::Absent => Some(FlowCalRejection::NoScale),
        WeightAuthority::Lost(_) | WeightAuthority::Blind if stale => {
            Some(FlowCalRejection::ScaleStale)
        }
        WeightAuthority::Lost(_) | WeightAuthority::Blind => Some(FlowCalRejection::ScaleDisturbed),
        WeightAuthority::Refused(Blocked::NoScale) => Some(FlowCalRejection::NoScale),
        WeightAuthority::Refused(Blocked::ScaleSilent | Blocked::ScaleTooSlow) => {
            Some(FlowCalRejection::ScaleStale)
        }
        WeightAuthority::Refused(Blocked::BeganUnseen) => Some(FlowCalRejection::NotFullyRecorded),
        WeightAuthority::Refused(_) => Some(FlowCalRejection::ScaleDisturbed),
    }
}

/// The cup weight when the pump stopped: the last recorded sample's.
fn weight_at_stop(samples: &[TimedSample]) -> Option<f32> {
    samples.iter().rev().find_map(|s| s.scale_weight)
}

impl CremaCore {
    /// The flow-calibration ledger as a JSON blob, for the shell to persist
    /// after each `ShotCompleted` and to carry in backups; re-seed it with
    /// [`load_flow_calibration_json`](Self::load_flow_calibration_json).
    pub fn flow_calibration_json(&self) -> String {
        self.flow_cal.state.to_json()
    }

    /// Seed the flow-calibration ledger from its persisted blob (`None` when
    /// nothing is stored). A blob that doesn't parse starts the ledger fresh
    /// and comes back as `Corrupt` for the shell to keep aside, as
    /// [`load_saw_model_json`](Self::load_saw_model_json) does.
    ///
    /// Writes (#674) need a seeded ledger: none happen before this call, nor
    /// after a `Corrupt` one, until a seed that parses. Every
    /// [`Event::FlowCalibrationChanged`](crate::Event::FlowCalibrationChanged)
    /// asks the shell to persist the blob again.
    pub fn load_flow_calibration_json(&mut self, json: Option<&str>) -> SawModelLoad {
        let (state, outcome) = FlowCalibrationState::load_json(json);
        self.flow_cal.state = state;
        self.flow_cal.ledger_ok = !matches!(outcome, SawModelLoad::Corrupt { .. });
        self.flow_cal_state_replaced();
        outcome
    }

    /// Merge a restored backup's ledger into this one (a restore's merge,
    /// #697, [`FlowCalibrationState::merge`]); persist
    /// [`flow_calibration_json`](Self::flow_calibration_json) after. `false`
    /// changes nothing: the backup's ledger doesn't parse, or this one isn't
    /// seeded (a merge into it would be saved over the stored rows).
    pub fn merge_flow_calibration_json(&mut self, json: &str) -> bool {
        if !self.flow_cal.ledger_ok {
            return false;
        }
        let (backup, outcome) = FlowCalibrationState::load_json(Some(json));
        if outcome != SawModelLoad::Loaded {
            return false;
        }
        self.flow_cal.state.merge(backup);
        self.flow_cal_state_replaced();
        true
    }

    /// The ledger was replaced or merged into: check the register again, on
    /// a fresh read, before any write; writes waiting for read-backs
    /// belonged to the old state.
    fn flow_cal_state_replaced(&mut self) {
        self.flow_cal.want = false;
        self.flow_cal.manual = None;
        self.flow_cal.checked = false;
        self.flow_cal.issued = None;
        self.flow_cal.owed.clear();
        self.flow_cal.recheck = false;
        self.flow_cal.retrying = false;
        self.flow_cal.not_applied = None;
        self.flow_cal.last_read = None;
        self.flow_cal.check_read_sent = false;
        self.flow_cal.readback = None;
    }

    /// The ledger, for tests and diagnostics.
    #[must_use]
    pub fn flow_calibration(&self) -> &FlowCalibrationState {
        &self.flow_cal.state
    }

    /// A multiplier write went out: the read-back no longer says what the DE1
    /// holds, and a running shot's multiplier is unknown.
    pub(crate) fn flow_cal_written(&mut self) {
        self.flow_cal.readback = None;
        if let Some(shot) = self.flow_cal.shot.as_mut() {
            shot.c_shot = None;
        }
    }

    /// A shot started: latch `C_shot` from the last confirmed read-back,
    /// unless a write is sent or wanted and not yet confirmed (§5.2), and
    /// start its tracking.
    pub(crate) fn flow_cal_shot_started(&mut self) {
        let c_shot = self
            .flow_cal
            .readback
            .filter(|_| !self.flow_cal_unconfirmed());
        self.flow_cal.shot = Some(ShotTrack {
            c_shot,
            beverage: self.active_beverage_type,
            cup_ml: 0.0,
            stop_at_s: None,
            trusted_seen: false,
            scale_fault: None,
        });
    }

    /// One telemetry sample during a shot: `ml` (gap-capped) more water, and
    /// the scale's authority while the shot is recorded (preinfusion and
    /// pour).
    pub(crate) fn flow_cal_sample(&mut self, ml: f32) {
        let Some(info) = self.last_state else {
            return;
        };
        let recording = matches!(
            self.monitor.phase(),
            ShotPhase::Preinfusion | ShotPhase::Pouring
        ) && self.flow_started.is_some();
        let fault = recording
            .then(|| scale_fault(self.espresso_authority(), self.scale_link()))
            .flatten();
        let trusted = recording && self.espresso_authority() == WeightAuthority::Trusted;
        let Some(shot) = self.flow_cal.shot.as_mut() else {
            return;
        };
        if counts_toward_cup(info.state, info.substate) && ml.is_finite() && ml > 0.0 {
            shot.cup_ml += ml;
        }
        shot.trusted_seen |= trusted;
        if shot.scale_fault.is_none() {
            shot.scale_fault = fault;
        }
    }

    /// Water lost state reports hid from the shot (#897's
    /// [`HiddenPour`](de1_domain::flow_weight::HiddenPour)), ml: it reached
    /// the puck, so the cup water counts it, as the estimate does (#921).
    pub(crate) fn flow_cal_hidden(&mut self, ml: f32) {
        if let Some(shot) = self.flow_cal.shot.as_mut()
            && ml.is_finite()
            && ml > 0.0
        {
            shot.cup_ml += ml;
        }
    }

    /// A stop command went out (the core's or the user's): the steady window
    /// ends before it.
    pub(crate) fn flow_cal_stop(&mut self, now: Duration) {
        let elapsed = self.flow_started.map(|f| now.saturating_sub(f));
        if let (Some(shot), Some(elapsed)) = (self.flow_cal.shot.as_mut(), elapsed) {
            shot.stop_at_s.get_or_insert(elapsed.as_secs_f32());
        }
    }

    /// The finished shot's multiplier. Its draft row waits for the stored
    /// shot when the machine is eligible. Called once, at completion after
    /// the settle, before the record moves on.
    pub(crate) fn flow_cal_shot_finished(
        &mut self,
        samples: &[TimedSample],
        stop_reason: Option<StopReason>,
        began_unseen: bool,
        settled_g: Option<f32>,
    ) -> Option<f32> {
        // An older draft never waits for this shot's stored shot, tracked or
        // not (#697).
        self.flow_cal.pending = None;
        let shot = self.flow_cal.shot.take()?;
        self.flow_cal.pending =
            self.flow_cal_draft(&shot, samples, stop_reason, began_unseen, settled_g);
        shot.c_shot.map(from_milli)
    }

    /// The finished shot's draft row goes: the shot isn't recorded (an
    /// aborted pull the shells discard, #697). Its Undo records it without
    /// a row; a short, light pull has no steady window to measure anyway.
    pub(crate) fn flow_cal_drop_draft(&mut self) {
        self.flow_cal.pending = None;
    }

    /// The running shot's cup water so far, ml.
    #[cfg(test)]
    pub(crate) fn flow_cal_cup_ml(&self) -> Option<f32> {
        self.flow_cal.shot.as_ref().map(|s| s.cup_ml)
    }

    /// A finished shot's draft row waits for its stored shot.
    #[cfg(test)]
    pub(crate) fn flow_cal_pending(&self) -> bool {
        self.flow_cal.pending.is_some()
    }

    /// A shot's tracking runs.
    #[cfg(test)]
    pub(crate) fn flow_cal_shot_running(&self) -> bool {
        self.flow_cal.shot.is_some()
    }

    /// The running shot's multiplier (raw thousandths), when known.
    pub(crate) fn flow_cal_shot_multiplier(&self) -> Option<u32> {
        self.flow_cal.shot.as_ref().and_then(|s| s.c_shot)
    }

    /// The draft row for `shot` on this machine, or `None` when the machine
    /// isn't eligible (no known, non-zero serial, or a Bengle) or the run is
    /// no shot (cleaning, calibration).
    fn flow_cal_draft(
        &self,
        shot: &ShotTrack,
        samples: &[TimedSample],
        stop_reason: Option<StopReason>,
        began_unseen: bool,
        settled_g: Option<f32>,
    ) -> Option<(u32, LedgerRow)> {
        let meta = self.capture.meta_snapshot();
        let serial = meta.de1_serial_number.filter(|s| *s != 0)?;
        let bengle = self
            .de1_machine_model
            .or(meta.de1_machine_model)
            .is_some_and(de1_protocol::is_bengle_model);
        if bengle {
            return None;
        }
        let effective = self
            .shot_as_run
            .as_ref()
            .map(|r| effective_crema_profile(&r.profile, &r.qc));
        let profile = effective.as_ref().map(to_wire);
        let estimated_stop = matches!(
            stop_reason,
            Some(StopReason::EstimatedWeight | StopReason::FlowEstimate)
        );
        let input = ShotFlowCalInput {
            profile: profile.as_ref(),
            profile_id: None,
            beverage_type: shot.beverage,
            fw_build: self.de1_firmware_build.or(self.capture.firmware_build()),
            scale_model: self.scale.codec.as_ref().map(|s| s.label().to_owned()),
            c_shot: shot.c_shot.map(from_milli),
            samples,
            stop_at_s: shot.stop_at_s,
            scale: shot.verdict(self.scale.codec.is_some()),
            fully_recorded: !began_unseen && !estimated_stop && !self.read_only,
            v_cup_ml: shot.cup_ml,
            settled_g,
            weight_at_stop_g: weight_at_stop(samples),
            dose_g: effective.as_ref().map(|p| p.dose).filter(|d| *d > 0.0),
        };
        evaluate_shot(&input).map(|row| (serial, row))
    }

    /// The stored shot of the finished shot: its draft row takes the shot's
    /// id and profile id, a mirror copy is not fully recorded, and the row
    /// joins the ledger. A replay adds no row: it measured nothing new and
    /// would only fill the ledger's cap.
    ///
    /// A row that completes a batch is the profile's check (#674): Auto
    /// takes its value (written once the machine is quiet, when the profile
    /// is active), or, with the switch off, it may show a suggestion card.
    /// [`take_stored_shot`](CremaCore::take_stored_shot) returns no output:
    /// the change event and any write go out with the next one.
    pub(crate) fn flow_cal_shot_stored(&mut self, shot: &StoredShot, ctx: &ShotCaptureContext) {
        let draft = self.take_flow_cal_shot_draft();
        self.flow_cal_shot_stored_with_draft(shot, ctx, draft);
    }

    /// Move the completed draft beside its attributed capture. A later
    /// physical completion must not attach its calibration to an older row.
    pub(crate) fn take_flow_cal_shot_draft(&mut self) -> Option<(u32, LedgerRow)> {
        self.flow_cal.pending.take()
    }

    pub(crate) fn flow_cal_shot_stored_with_draft(
        &mut self,
        shot: &StoredShot,
        ctx: &ShotCaptureContext,
        draft: Option<(u32, LedgerRow)>,
    ) {
        let Some((serial, mut row)) = draft else {
            return;
        };
        if ctx.replay {
            return;
        }
        row.shot_id.clone_from(&shot.id);
        row.profile_id.clone_from(&shot.profile_id);
        if ctx.mirror_copy {
            row.reject(FlowCalRejection::NotFullyRecorded);
        }
        let profile_id = row.profile_id.clone();
        let beverage = row.beverage_type;
        let update = self.flow_cal.state.append(serial, row);
        if let (Some(update), Some(profile_id)) = (update, profile_id) {
            let mut out = CoreOutput::default();
            self.flow_cal_batch(
                serial,
                &profile_id,
                beverage,
                &update,
                (&shot.id, shot.completed_at),
                &mut out,
            );
            self.flow_cal.dirty |= !out.events.is_empty();
        }
    }
}
