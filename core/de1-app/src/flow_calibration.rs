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

use crate::CremaCore;

/// The flow-calibration state the core keeps.
#[derive(Debug, Default)]
pub(crate) struct FlowCal {
    /// The ledger: persistent user data, carried across a reset.
    pub(crate) state: FlowCalibrationState,
    /// The last verified multiplier read-back on this link; `None` before
    /// one and after any multiplier write.
    readback: Option<f32>,
    /// The running shot's tracking.
    shot: Option<ShotTrack>,
    /// The last finished shot's draft row and its machine, waiting for
    /// [`CremaCore::take_stored_shot`].
    pending: Option<(u32, LedgerRow)>,
}

impl FlowCal {
    /// The DE1 link went away: its read-back and the running shot's
    /// tracking go; the ledger and a finished shot's draft row stay.
    pub(crate) fn link_lost(&mut self) {
        self.readback = None;
        self.shot = None;
    }
}

/// What one shot gathers while it runs.
#[derive(Debug, Clone, Copy)]
struct ShotTrack {
    /// The multiplier it runs with, `None` when unknown or written to.
    c_shot: Option<f32>,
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
    let stale = matches!(link, ScaleLink::Stale { .. } | ScaleLink::Dead { .. });
    match authority {
        WeightAuthority::Trusted | WeightAuthority::Pending => None,
        _ if link == ScaleLink::Absent => Some(FlowCalRejection::NoScale),
        WeightAuthority::Lost(_) | WeightAuthority::Blind if stale => {
            Some(FlowCalRejection::ScaleStale)
        }
        WeightAuthority::Lost(_) | WeightAuthority::Blind => Some(FlowCalRejection::ScaleDisturbed),
        WeightAuthority::Refused(Blocked::NoScale) => Some(FlowCalRejection::NoScale),
        WeightAuthority::Refused(Blocked::ScaleSilent) => Some(FlowCalRejection::ScaleStale),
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
    pub fn load_flow_calibration_json(&mut self, json: Option<&str>) -> SawModelLoad {
        let (state, outcome) = FlowCalibrationState::load_json(json);
        self.flow_cal.state = state;
        outcome
    }

    /// The ledger, for tests and diagnostics.
    #[must_use]
    pub fn flow_calibration(&self) -> &FlowCalibrationState {
        &self.flow_cal.state
    }

    /// A verified `CalibrationFlowMultiplier` read-back (raw thousandths).
    pub(crate) fn flow_cal_readback(&mut self, raw: u32) {
        #[allow(clippy::cast_precision_loss)]
        let c = raw as f32 / 1000.0;
        self.flow_cal.readback = Some(c).filter(|c| *c > 0.0);
    }

    /// A multiplier write went out: the read-back no longer says what the DE1
    /// holds, and a running shot's multiplier is unknown.
    pub(crate) fn flow_cal_written(&mut self) {
        self.flow_cal.readback = None;
        if let Some(shot) = self.flow_cal.shot.as_mut() {
            shot.c_shot = None;
        }
    }

    /// A shot started: latch `C_shot` and start its tracking.
    pub(crate) fn flow_cal_shot_started(&mut self) {
        self.flow_cal.shot = Some(ShotTrack {
            c_shot: self.flow_cal.readback,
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
        let shot = self.flow_cal.shot.take()?;
        self.flow_cal.pending =
            self.flow_cal_draft(&shot, samples, stop_reason, began_unseen, settled_g);
        shot.c_shot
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
            c_shot: shot.c_shot,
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
    pub(crate) fn flow_cal_shot_stored(&mut self, shot: &StoredShot, ctx: &ShotCaptureContext) {
        let Some((serial, mut row)) = self.flow_cal.pending.take() else {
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
        self.flow_cal.state.append(serial, row);
    }
}
