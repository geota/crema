//! # de1-app
//!
//! The headless Crema application core — the FFI-agnostic facade the bridge
//! crates wrap (`de1-ffi` for Android via UniFFI, `de1-wasm` for the web via
//! wasm-bindgen).
//!
//! [`CremaCore`] decodes the DE1's and the scale's BLE notifications, drives
//! the [`ShotMonitor`](de1_domain::ShotMonitor) state machine and the
//! [`AutoStop`](de1_domain::AutoStop) controller, and reports [`Event`]s and
//! [`Command`]s in a [`CoreOutput`] envelope. It is sans-IO and holds no clock
//! — every notification carries a monotonic `now_ms` from the shell.

#[cfg(test)]
mod auto_stop_tests;
#[cfg(test)]
mod bookoo_settings_tests;
#[cfg(test)]
mod bookoo_tare_tests;
#[cfg(test)]
mod bookoo_timer_switch_tests;
pub mod calibration_guard;
mod capture;
mod cup;
#[cfg(test)]
mod cup_tests;
mod cup_trust;
pub mod de1_uuids;
#[cfg(test)]
mod desired_targets_tests;
mod dose_avoid_auto;
#[cfg(test)]
mod dose_cup_tare_tests;
pub mod dose_follow;
#[cfg(test)]
mod dose_follow_tests;
#[cfg(test)]
mod dose_scale_settings_tests;
mod dose_trail;
#[cfg(test)]
mod drip_learning_tests;
pub mod error;
pub mod event;
pub mod firmware_flash;
pub mod firmware_info;
mod first_step;
#[cfg(test)]
mod first_step_tests;
mod flow_cal_copy;
mod flow_cal_writes;
#[cfg(test)]
mod flow_cal_writes_tests;
mod flow_calibration;
#[cfg(test)]
mod flow_calibration_tests;
#[cfg(test)]
mod flow_weight_tests;
mod ghc_read;
pub mod grinder;
#[cfg(test)]
mod hds_sleep_tests;
mod headless;
mod idle_sleep;
mod lost_command;
#[cfg(test)]
mod machine_control_tests;
pub mod machine_requests;
mod maintenance_run;
mod one_use;
#[cfg(test)]
mod one_use_tests;
#[cfg(test)]
mod one_way_wake_tests;
mod packet_sync;
#[cfg(test)]
mod packet_sync_tests;
mod power;
mod profile_sync;
#[cfg(test)]
mod profile_wake_tests;
mod recipe_pick;
mod recipe_relay;
mod recipe_session;
#[cfg(test)]
mod recorded_commands_tests;
#[cfg(test)]
mod request_gate_tests;
mod retention;
mod scale_buttons;
#[cfg(test)]
mod scale_dose_tests;
#[cfg(test)]
mod scale_estimate_tests;
#[cfg(test)]
mod scale_off_tests;
#[cfg(test)]
mod scale_robustness_tests;
mod scale_slot;
mod scale_trail;
#[cfg(test)]
mod scale_trust_tests;
mod schedule;
pub use schedule::ScheduleTicket;
#[cfg(test)]
mod bengle_substate_tests;
pub mod milk_probe;
#[cfg(test)]
mod milk_probe_tests;
pub mod relayed_vessel;
mod shot_behind;
#[cfg(test)]
mod shot_behind_tests;
pub mod shot_start;
#[cfg(test)]
mod start_policy_tests;
mod steam_learn;
pub mod steam_milk;
#[cfg(test)]
mod steam_milk_tests;
#[cfg(test)]
mod steam_rinse_tests;
mod steam_settings;
mod steam_timers;
mod stop_control;
mod sweep;
#[cfg(test)]
mod unknown_substate_tests;
pub mod vessel;
pub mod vessel_readout;
#[cfg(test)]
mod vessel_tests;
mod warmup;
mod water_follow;
mod water_limit;
mod water_pour;
#[cfg(test)]
mod weight_chip_tests;
#[cfg(test)]
mod yield_mode_tests;

pub use calibration_guard::CalibrationRefusal;
pub use de1_device::{DeviceKind, DeviceMatch, ScanFilters};
pub use de1_domain::{FirmwareBuildReport, FirmwareBuildStatus};
pub use de1_domain::{SteamNotSet, SteamStepTime, SteamStepView};
pub use de1_uuids::{
    De1SeedRead, De1Subscription, De1Uuids, connect_identity_registers,
    connect_identity_registers_json, de1_model_subscriptions, de1_model_subscriptions_json,
    de1_notification_source, de1_notification_source_name, de1_seed_reads, de1_seed_reads_json,
    de1_subscriptions, de1_subscriptions_json, de1_uuids, de1_uuids_json, de1_write_target_uuid,
    de1_write_target_uuid_by_name,
};
pub use dose_follow::{
    DOSE_CHANGE_G, DOSE_READING_EVENT_MS, DOSE_STEADY_BAND_G, DOSE_STEADY_MIN_READINGS,
    DOSE_STEADY_MS, DOSE_WINDOW_MS, DoseFollowStatus, DoseFollowView,
};
pub use error::AppError;
pub use event::{
    Command, CoreOutput, Event, ProfileUploadFailure, ScaleLinkDeadReason, ScaleTimerStage, Source,
    WriteTarget,
};
pub use firmware_flash::{
    FLASHABLE_MODELS, FirmwareFlash, FlashAction, FlashBlocker, FlashFailure, FlashPhase,
    FlashShellConditions, FlashStartError, FlashStatus, FlashStep,
};
pub use flow_cal_copy::{
    FlowCalChip, FlowCalCopy, FlowCalProfileCopy, FlowCalShotLine, FlowCalTone,
};
pub use flow_cal_writes::{
    FlowCalMachine, FlowCalProfileView, FlowCalStatus, FlowCalView, NotApplied,
};
pub use ghc_read::{GHC_READ_FIRST_RETRY, GHC_READ_MAX_GAP};
pub use grinder::{RECENT_GRINDS, device_scan_filters, grinder_shown_name, identify_device};
pub use headless::{HeadlessAnswer, HeadlessOutcome};
pub use lost_command::{LostWrites, lost_command_text, lost_request_name};
pub use machine_requests::{
    MAX_HOLD, MachineRequestDrop, MachineRequestRefusal, PROFILE_DOWNLOAD_GUARD,
};
pub use milk_probe::{MilkProbeStatus, MilkProbeView};
pub use power::{PowerEnd, PowerStatus};
pub use profile_sync::{
    ProfileSyncOutput, ProfileSyncStatus, RETRY_DELAYS as PROFILE_SYNC_RETRY_DELAYS,
};
pub use recipe_session::{
    ActionOrigin, CAPTURE_ENTRY_VERSION, GROUP_EVIDENCE_REQUIRED, HeadlessArm, RecipeActionError,
    RecipeCaptureEntry, RecipeCapturedShot, RecipeHandChange, RecipeHandInput, RecipeSessionChange,
    RecipeShotHandoff, RelayToken, STILL_SAVING, recipe_entry_session_capture_json,
    recipe_entry_unowned_json, recipe_waiting_line,
};
pub use retention::{RetentionView, retention_shot_suffix};
pub use scale_buttons::{BUTTON_DEBOUNCE, ButtonOutcome, ButtonRefusal, LCD_REDISABLE_DELAY};
pub use shot_start::{
    FLOW_ENTRY_TIMEOUT, GROUP_HEAD_PRESS_WAIT, StartCheck, StartEnd, StartNoticeLine, StartPhase,
    StartRefusal, StartShotResult,
};
pub use steam_milk::{SteamMilkNote, SteamMilkStatus, SteamMilkView};
pub use steam_settings::{SteamCalibrationFlow, SteamCalibrationSummary};
pub use steam_timers::{SteamCalibrating, SteamRunView, SteamTopUp};
pub use stop_control::AutoStopView;
use stop_control::{FlowStop, NO_LEGS, StopLegs};

use capture::{CaptureRecorder, slice_to_jsonl};

use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

use de1_domain::app_settings::ScaleTimerMode;
use de1_domain::connect_sweep::MAX_TANK_TEMP_C;
use de1_domain::flow_weight::{FlowWeightEstimator, counts_toward_cup, estimates_cup_weight};
use de1_domain::saw_learning::{SawLearningModel, SawModelLoad};
use de1_domain::scale_trust::{
    ScaleLink, WeightAuthority, prospective_authority, weight_authority,
};
use de1_domain::session::SessionChange;
use de1_domain::session::{ActiveMode, Baseline, Blocked, Observed, Session, is_pre_flow};
use de1_domain::stop::{LegContext, ResolvedLegs, StopIntent, resolve_legs};
use de1_domain::{
    AUTO_TARE_HOLDOFF_MS, AsRunShot, AutoStop, BeverageType, CompletedShot, CremaProfile,
    CupChanges, Estimate, FlowAlgorithm, FlowEstimator, HotWaterDose, LineFreqDetector,
    LowWaterMonitor, MAX_COUNTED_GAP_S, Profile, STOP_WEIGHT_BEFORE, SampleOverlays, ScaleRole,
    ShotCaptureContext, ShotEvent, ShotMonitor, ShotPhase, ShotRecord, ShotSelections, SteamEvent,
    SteamMonitor, StepWeightExit, StopCapture, StopConfig, StopReason, StopTargets, StoredShot,
    TankLevelSmoother, TareSettleWindow, VolumeIntegrator, WaterEvent, WaterMonitor,
    WeightSpikeGate, WeightUnit, WeightVerdict, clamp_refill_point_mm, counts_toward_water,
    pre_shot_zero_offset, sav_counts_volume, shot_disposition, water_tank_depth_mm,
};
use de1_protocol::{
    CalTarget, Calibration, EXTENSION_FRAME_INDEX_OFFSET, MachineState, MmrReadReply, MmrRegister,
    SHOT_HEADER_LEN, ShotHeader, ShotSample, ShotSettings, StateInfo, SubState, Version,
    WaterLevels, mmr, profile,
};
use machine_requests::Initiator;
use packet_sync::LinkSession;
use scale_trail::TareReason;

/// Maximum gap between profile-upload acks before the orchestrator fails the
/// upload with [`ProfileUploadFailure::AckTimeout`]. Measured from the
/// upload start for the first ack, from each subsequent ack thereafter.
///
/// A 5-second margin is ~100× the typical real-DE1 round-trip and clears
/// Web Bluetooth's worst-case back-pressure window.
pub const PROFILE_UPLOAD_ACK_TIMEOUT: Duration = Duration::from_secs(5);

/// How long an upload waits for the MachineModel MMR reply before it fails
/// with [`ProfileUploadFailure::MachineModelUnknown`]. The model picks the
/// frame encoding (classic DE1 or Bengle BLE v2), so nothing is written on a
/// guess. Ten seconds covers the connect sweep's serial reads with margin.
pub const MACHINE_MODEL_WAIT: Duration = Duration::from_secs(10);

/// When a waiting upload repeats its MachineModel read (a reply lost on a
/// fresh link).
const MACHINE_MODEL_REREAD_AFTER: Duration = Duration::from_secs(3);

/// The steam timeout sent in place of 0 (de1app `binary.tcl`: 0 means "stop
/// steam immediately", so it sends the U8P0 maximum).
const STEAM_TIMEOUT_MAX_S: f32 = 255.0;
use de1_scale::decent_hds::HdsNegotiation;
#[cfg(test)]
use de1_scale::decent_scale;
use de1_scale::{Scale, ScaleCapabilities, ScaleConfigUpdate, ScaleUuids, TimerCommand, bookoo};

/// Re-export of `de1_scale::Scale` so the wasm + future Android bridges can
/// reach the stateless name / weight-packet identification helpers
/// ([`Scale::identify`], [`Scale::guess_from_first_weight_packet`])
/// without each bridge crate taking a direct dep on `de1-scale`.
pub use de1_scale::Scale as ScaleId;

/// Scale sensor lag assumed when no scale is connected — a representative
/// value across the supported scales (380 ms, the legacy default).
pub(crate) const DEFAULT_SCALE_LAG: Duration = Duration::from_millis(380);
/// How long an `ErrorNoAc` (217) episode must persist before it is surfaced
/// as a fault. The DE1 reports it spuriously for "about three seconds" while
/// waking or heating (Decenza #1893, firmware v1363); a snapshot cannot tell
/// that from an open front switch, so duration is the only discriminator.
/// 6 s is Decenza's figure (`b8d625ba`, `m_noAcSettleTimer`): that episode
/// plus margin — their own estimate, not a de1app constant.
const NO_AC_SETTLE: Duration = Duration::from_secs(6);
/// Below this firmware build `ErrorNoAc` is not trusted at all — de1app's own
/// gate, ported by Decenza `98215217` (`firmwareBuildNumber() >= 1337`).
const NO_AC_MIN_FIRMWARE: u32 = 1337;
/// Minimum spacing between unit-recovery nudge writes — one per
/// notification (~10 Hz) hammered a stubborn scale for no benefit.
const UNIT_RECOVERY_THROTTLE: Duration = Duration::from_millis(500);

/// Untared-cup sanity guard (Decenza `weightprocessor.cpp:242-253`): a
/// reading heavier than this inside [`UNTARED_CUP_WINDOW`] of first flow
/// means the cup was placed after the tare (or never tared) — every later
/// reading carries the cup's mass and the weight stop would fire
/// nonsensically, so SAW is suppressed for the rest of the shot.
const UNTARED_CUP_THRESHOLD_G: f32 = 50.0;
/// The group pressure, bar, that a shot sample needs, beside the flow proof,
/// to count as the pour (REVIEW-404 M3). Both captures show FinalHeating
/// flowing up to 3.4 ml/s at 0.00 bar, and pours crossing 1 bar after 4 to
/// 6 s of filling the headspace, well before the cup gains weight.
/// Provisional: tune on H-captures across profiles. A pour that stays under
/// it is only left to the state's word, as before.
const SAMPLE_FLOW_BAR: f32 = 1.0;
/// How long after first flow the untared-cup guard watches.
const UNTARED_CUP_WINDOW: Duration = Duration::from_secs(3);
/// Stability band for the guard's virtual-zero settle: consecutive readings
/// must stay within this span to count as "the cup is at rest".
const UNTARED_STABLE_BAND_G: f32 = 1.0;
/// Minimum readings AND minimum time the band must hold before the heavy
/// reading is trusted as a cup baseline and latched as the software zero.
const UNTARED_STABLE_MIN_READINGS: u32 = 3;
const UNTARED_STABLE_MIN: Duration = Duration::from_secs(1);
/// How long the settle may take before the guard gives up on a virtual zero
/// and falls back to suppressing SAW (the reading never stopped moving — a
/// hand, a bump, a cup still being lowered).
const UNTARED_SETTLE_WINDOW: Duration = Duration::from_secs(2);

/// Convert a shell-supplied `now_ms` (the FFI-friendly `u64` ms) to the
/// internal [`Duration`] every monitor and helper uses. Centralised here so
/// the conversion has one home, and so any rounding policy stays consistent.
fn ms_to_duration(now_ms: u64) -> Duration {
    Duration::from_millis(now_ms)
}

/// Saturating conversion of a [`Duration`] back to `u32` ms for an FFI event
/// field. A real session never approaches `u32::MAX` ms (~49 days); the
/// checked conversion saturates rather than wrapping if it somehow did.
fn duration_to_u32_ms(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

/// A [`Duration`] back to the shells' `u64` ms, saturating.
fn duration_to_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Minimum group flow (ml/s) below which puck-resistance is undefined.
/// Reproduces the legacy de1app / DSx threshold — at near-zero flow the
/// numeric value swings wildly (small denominator squared) and reads
/// noisy, so the metric is suppressed.
const RESISTANCE_FLOW_FLOOR_ML_PER_S: f32 = 0.1;

/// Minimum scale-derived flow (g/s) below which the weight-based puck
/// resistance is undefined. Same shape and motivation as
/// [`RESISTANCE_FLOW_FLOOR_ML_PER_S`]: at near-zero flow the `P / F²`
/// denominator gets tiny and noisy. Reuses the same numeric floor — the
/// scale's g/s and the DE1's ml/s are both ~1:1 with espresso flow at
/// the relevant magnitudes, and the legacy TCL (`gui.tcl:3414-3416`)
/// gates on the same threshold for both signals.
const RESISTANCE_WEIGHT_FLOW_FLOOR_G_PER_S: f32 = RESISTANCE_FLOW_FLOOR_ML_PER_S;

/// The de1app/DSx "puck resistance" metric — `group_pressure / group_flow²`.
/// Surfaced on every [`Event::Telemetry`] so each shell consumes the same
/// computation. Returns `None` when group flow is below
/// [`RESISTANCE_FLOW_FLOOR_ML_PER_S`] — near-zero-flow values aren't
/// meaningful and used to be masked at the readout layer in every shell.
/// Units: `bar / (ml/s)²`.
fn puck_resistance(group_pressure_bar: f32, group_flow_ml_per_s: f32) -> Option<f32> {
    if !group_pressure_bar.is_finite() || !group_flow_ml_per_s.is_finite() {
        return None;
    }
    if group_flow_ml_per_s < RESISTANCE_FLOW_FLOOR_ML_PER_S {
        return None;
    }
    let r = group_pressure_bar / (group_flow_ml_per_s * group_flow_ml_per_s);
    if r.is_finite() { Some(r) } else { None }
}

/// Puck resistance computed from the *scale's* mass-flow rate rather than
/// the DE1's group-flow flowmeter — `group_pressure / weight_flow²`.
///
/// Why a sibling metric: the DE1's flowmeter sees what the *pump* dispenses
/// upstream of the puck, which includes water retained by the basket /
/// dispersion screen on the way in. A connected scale measures what
/// actually exits the puck into the cup — the true espresso output. During
/// pre-infusion and the early ramp the two diverge sharply (the pump is
/// running, but no espresso is dripping yet); during the main pour they
/// converge. The weight-derived resistance is therefore the truer
/// extraction signal whenever a scale is paired. The legacy de1app TCL
/// computes both — see `de1plus/gui.tcl:3414-3416` for the `P /
/// scale_weight_rate²` formula behind the chart's overlay. Crema surfaces
/// both on every Telemetry event so the chart can prefer the
/// scale-derived value and fall back to the pump-derived one per sample.
///
/// Units: `bar / (g/s)²`. Returns `None` when the flow is below
/// [`RESISTANCE_WEIGHT_FLOW_FLOOR_G_PER_S`] or any input is non-finite —
/// same guard the DE1-flow sibling carries, for the same noisy-low-flow
/// reason.
fn puck_resistance_weight(group_pressure_bar: f32, weight_flow_g_per_s: f32) -> Option<f32> {
    if !group_pressure_bar.is_finite() || !weight_flow_g_per_s.is_finite() {
        return None;
    }
    if weight_flow_g_per_s < RESISTANCE_WEIGHT_FLOW_FLOOR_G_PER_S {
        return None;
    }
    let r = group_pressure_bar / (weight_flow_g_per_s * weight_flow_g_per_s);
    if r.is_finite() { Some(r) } else { None }
}

/// Running peak / final-weight accumulator for one shot.
///
/// Fed each Telemetry sample (DE1-side: pressure, temperature) and each
/// scale weight reading (scale-side: peak weight + final weight). Reset on
/// every [`Event::ShotStarted`]; drained on [`Event::ShotCompleted`] into
/// the metrics the event carries.
///
/// Surfacing the metrics on the event removes a three-way re-iteration of
/// the buffered series in the web shell (`history/store.svelte.ts` live +
/// imported paths and `state/ui-state.svelte.ts`'s `ShotCompleted` fold).
/// All four are `Option<f32>` because there's no sample to bound them:
/// `peak_pressure` / `peak_temp` are `None` when no Telemetry arrived;
/// `peak_weight` / `final_weight` are `None` when no scale was paired.
#[derive(Debug, Default, Clone)]
struct ShotMetricsAccumulator {
    peak_pressure: Option<f32>,
    peak_temp: Option<f32>,
    peak_weight: Option<f32>,
    final_weight: Option<f32>,
    /// Recent readings (time, grams) for the settle tracker — a port of
    /// Decenza's cup-lift-proof final weight (PR #1282,
    /// `shottimingcontroller.cpp:214-301`): grabbing the cup while the
    /// machine is still finishing used to leave lift spikes / down-steps
    /// as the shot's final weight, polluting the displayed yield AND the
    /// SAW drip-learning sample.
    settle: Vec<(Duration, f32)>,
    /// The last average of a stable settle window ([`SETTLE_BAND_G`] span
    /// held ≥ [`SETTLE_MIN_HOLD`]) — the trusted "cup at rest" weight.
    clean_weight: Option<f32>,
    /// Whether the most recent reading was a cup-lift artifact (a big
    /// down-step below `clean_weight`). Cleared when readings recover, so
    /// a lift-and-replace resumes tracking.
    cup_lifted: bool,
    /// When `clean_weight` was last refreshed — tells a settle-window
    /// average from one left over from earlier in the shot.
    clean_at: Option<Duration>,
}

/// Settle-window stability band: readings within this span read as a cup
/// at rest (Decenza's rolling-average stability gate).
const SETTLE_BAND_G: f32 = 0.3;
/// How long the band must hold before the average is trusted.
const SETTLE_MIN_HOLD: Duration = Duration::from_millis(250);
/// How much history the settle window keeps.
const SETTLE_WINDOW: Duration = Duration::from_millis(600);
/// A reading this far below the clean settled weight is the cup leaving
/// the scale, not coffee.
const CUP_LIFT_DROP_G: f32 = 5.0;
/// A restored final weight more than this above the stop-trigger weight is
/// a scale fault (drip adds ~1–3 g), and below the trigger is impossible
/// (weight only grows after the stop) — both snap to the trigger
/// (Decenza's branch-2/3 fallbacks).
const IMPLAUSIBLE_DRIP_G: f32 = 5.0;

impl ShotMetricsAccumulator {
    /// Update the pressure / temperature peaks from a DE1 Telemetry sample.
    fn feed_telemetry(&mut self, group_pressure: f32, head_temp: f32) {
        if group_pressure.is_finite() {
            self.peak_pressure = Some(match self.peak_pressure {
                Some(p) => p.max(group_pressure),
                None => group_pressure,
            });
        }
        if head_temp.is_finite() {
            self.peak_temp = Some(match self.peak_temp {
                Some(t) => t.max(head_temp),
                None => head_temp,
            });
        }
    }

    /// Update the weight peak and the running final-weight from a scale
    /// reading. `final_weight` is the last non-`None` weight observed —
    /// EXCEPT cup-lift artifacts: a reading far below the last stable
    /// settled average is the cup leaving the scale, so it neither updates
    /// the final weight nor the settle tracker (Decenza #1282). Readings
    /// that recover (a lift-and-replace, or a mid-shot wobble) resume
    /// normal tracking.
    fn feed_weight(&mut self, weight: f32, now: Duration) {
        if !weight.is_finite() {
            return;
        }
        self.peak_weight = Some(match self.peak_weight {
            Some(w) => w.max(weight),
            None => weight,
        });
        if let Some(clean) = self.clean_weight
            && weight < clean - CUP_LIFT_DROP_G
        {
            self.cup_lifted = true;
            return;
        }
        self.cup_lifted = false;
        self.final_weight = Some(weight);
        // Roll the settle window forward and refresh the clean average
        // whenever the recent readings hold still.
        self.settle.push((now, weight));
        let cutoff = now.saturating_sub(SETTLE_WINDOW);
        self.settle.retain(|&(t, _)| t >= cutoff);
        if self.settle.len() >= 3 && now.saturating_sub(self.settle[0].0) >= SETTLE_MIN_HOLD {
            let (mut min, mut max, mut sum) = (f32::MAX, f32::MIN, 0.0f32);
            for &(_, w) in &self.settle {
                min = min.min(w);
                max = max.max(w);
                sum += w;
            }
            if max - min <= SETTLE_BAND_G {
                #[allow(clippy::cast_precision_loss)]
                let avg = sum / self.settle.len() as f32;
                self.clean_weight = Some(avg);
                self.clean_at = Some(now);
            }
        }
    }

    /// Pop the four metrics for an [`Event::ShotCompleted`] payload, leaving
    /// the accumulator zeroed for the next shot.
    ///
    /// `stop_trigger_g` is the weight at the auto-stop trigger (from the
    /// [`StopCapture`]) when the shot was weight-stopped. When the last
    /// reading was a cup lift, the final weight restores from the clean
    /// settled average, clamped to plausibility against the trigger
    /// (Decenza #1282's branch-2/3 fallbacks — see [`IMPLAUSIBLE_DRIP_G`]).
    fn drain(
        &mut self,
        stop_trigger_g: Option<f32>,
    ) -> (Option<f32>, Option<f32>, Option<f32>, Option<f32>) {
        let final_weight = if self.cup_lifted {
            let restored = self.clean_weight.or(self.final_weight);
            match (restored, stop_trigger_g) {
                (Some(f), Some(trigger)) if f > trigger + IMPLAUSIBLE_DRIP_G || f < trigger => {
                    Some(trigger)
                }
                (f, _) => f,
            }
        } else {
            self.final_weight
        };
        let metrics = (
            self.peak_pressure,
            self.peak_temp,
            self.peak_weight,
            final_weight,
        );
        *self = ShotMetricsAccumulator::default();
        metrics
    }

    /// Wipe everything; used on [`Event::ShotStarted`] in case the previous
    /// shot ended in a path that didn't drain (defensive — `map_shot_event`
    /// always drains on `Completed`, but the reset keeps the invariant
    /// independent of call order).
    fn reset(&mut self) {
        *self = ShotMetricsAccumulator::default();
    }

    /// Clear only the scale-derived running peaks (peak weight + final
    /// weight). Used by [`CremaCore::reset_scale_peaks`] so the user can
    /// drain the Scale-page peak display without disturbing the
    /// pressure / temperature peaks that the DE1 telemetry feeds.
    fn reset_scale(&mut self) {
        self.peak_weight = None;
        self.final_weight = None;
        self.settle.clear();
        self.clean_weight = None;
        self.clean_at = None;
        self.cup_lifted = false;
    }
}

/// Post-stop drip settle (geota/crema#64). crema's drip-compensated
/// stop-at-weight halts the pump EARLY, so the cup keeps filling for a few
/// seconds after the DE1 reports Idle. Left to the machine-idle boundary, the
/// [`ShotMetricsAccumulator`]'s `final_weight` is only "settled-at-idle" — it
/// can fall short of the true settled weight when the DE1 idles before the
/// drips finish. So when a shot completes with a scale paired, the
/// [`Event::ShotCompleted`] emit is deferred by a short, stillness-gated window
/// while the accumulator keeps ingesting scale readings, then finalized with
/// the settled weight. Matches how de1app / despresso / reaprime capture the
/// drink weight (a ~1–4 s settle after the pump stops).
#[derive(Debug, Clone)]
struct PostShotSettle {
    /// `Event::ShotCompleted.sample_count`, captured at Idle.
    sample_count: u32,
    /// The recorded shot, held through the settle for
    /// [`CremaCore::take_stored_shot`].
    record: ShotRecord,
    /// `Event::ShotCompleted.duration`, captured at Idle (ms).
    duration_ms: u32,
    /// The weight-stop capture (SAW drip-learning input), captured at Idle.
    stop_capture: Option<StopCapture>,
    /// Whether the app's own stop never fired (`ended_without_triggering_stop`),
    /// computed at Idle before the arming reporter was reset.
    ended_without_triggering_stop: bool,
    /// Hard backstop — finalize no later than this instant regardless of the
    /// drip. Bounds the deferral so a shot is always saved promptly.
    deadline: Duration,
    /// Highest settled weight seen so far, and when it last climbed — lock the
    /// settle early once the drip stops rising.
    best_weight: f32,
    /// The last instant `best_weight` rose. `now − last_rise ≥ SETTLE_QUIET`
    /// means the cup has stopped filling.
    last_rise: Duration,
    /// The shot began before the app saw it: its readings include the cup, so
    /// it completes with no weight.
    began_unseen: bool,
    /// The stop was honoured on its first write, so the drip after it is the
    /// cup's and can train the drip model.
    learn_drip: bool,
    /// When the settle began (the shot's Idle).
    began: Duration,
    /// The live stop-at-weight target when the shot ended (a mid-shot Quick
    /// Controls change included), for the aborted rule's weight threshold
    /// (`de1_domain::aborted_max_weight_g`, Decenza `2036c350`). Captured at
    /// Idle, before a profile picked mid-shot takes over the targets.
    stop_target_g: Option<f32>,
    /// The beverage type the shot ran with, captured at Idle: a profile
    /// loaded or uploaded during the settle (a cleaning one, say) must not
    /// decide this shot's `SkipCleaning` disposition.
    beverage_type: BeverageType,
}

/// A profile's target yield with its Quick Controls, in grams: the dialled
/// yield or ratio, else its own, resolved at the dose (#658,
/// `de1_domain::resolved_yield_g`); 0 is none. `dose_lock` is a running
/// shot's dose, frozen at its start, so a dose change during the shot never
/// moves its stop target (a yield or ratio change does, as a yield change
/// always has).
pub(crate) fn target_yield(
    profile: &CremaProfile,
    qc: &CupChanges,
    dose_lock: Option<f32>,
) -> Option<f32> {
    Some(de1_domain::resolved_yield_g(profile, qc, dose_lock)).filter(|g| g.is_finite() && *g > 0.0)
}

/// Hard cap on the post-stop drip settle (reaprime uses ≤4 s, despresso ≤2 s).
const POST_SHOT_SETTLE_MAX: Duration = Duration::from_millis(3000);
/// The settled weight is locked once it has not climbed for this long — the
/// drips have stopped landing.
const POST_SHOT_SETTLE_QUIET: Duration = Duration::from_millis(700);
/// A weight rise smaller than this is noise, not a landing drip.
const POST_SHOT_SETTLE_RISE_G: f32 = 0.1;

/// The steam / hot-water targets the shells own in the DE1's combined
/// settings packet (cuuid_0B), the input to
/// [`set_steam_hotwater_targets`](CremaCore::set_steam_hotwater_targets).
/// The hot-water volume and timeout are resolved from the dose and the
/// group target is the effective profile's temperature, both by the core;
/// every other field (the flag byte, the espresso volume) is the machine's,
/// so the core keeps it.
#[typeshare::typeshare]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamHotWaterTargets {
    /// Target steam temperature, °C (0 turns the heater off).
    pub steam_temp_c: f32,
    /// Steam timeout, seconds.
    pub steam_timeout_s: f32,
    /// Target hot-water temperature, °C.
    pub hot_water_temp_c: f32,
    /// The hot-water dose: time, volume or ratio (see
    /// [`de1_domain::hot_water`]).
    pub hot_water: HotWaterDose,
}

// Keeping stop settings together with this session protects the reconnect
// guard (#15 / #56): the profile's stop targets and the user's switches
// must agree even when the next shot starts at the group head.
/// Who takes a recordable completion: the ordinary one-shot slot, or the
/// shell's local capture route, whose one consumer takes each from the
/// native FIFO with its own identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureOwner {
    Ordinary,
    Local,
}

/// User-owned state, independent of the DE1 link. Keep it together across
/// reset rather than remembering a new field in the reset carry list.
/// Link-bearing components that need a loss transition remain separate.
#[derive(Debug)]
struct UserSession {
    /// The recipe run on this device, armed, going or over. Deliberately NOT
    /// reset with DE1 session state: a pourover survives a DE1 reconnect.
    recipe_run: recipe_session::RunSlot,
    /// The last closed run of a recipe no longer armed
    /// ([`CremaCore::recipe_relay_fields`]); the armed one keeps its own.
    recipe_last_run: Option<std::sync::Arc<de1_domain::RecipeLastRun>>,
    /// The run as last relayed to the remotes, so its clocks keep their
    /// anchors.
    recipe_relayed_run: Option<de1_domain::RecipeRunView>,
    /// The run counts the machine's flows and is saved through the local
    /// route: set by an arm or a resume there, never by a portable import.
    recipe_attribution: bool,
    /// The dose reading owned by the recipe's current cup, not a newer
    /// weigh held for the next cup.
    recipe_reading_seq: Option<u64>,
    /// Hand-brew selection for this particular cup: refresh while armed,
    /// freeze once the run starts, then refresh only after its close.
    recipe_brew_selections: Option<ShotSelections>,
    /// The profile each Shot step runs, frozen at arm (§3.5): step id →
    /// body. A step with none is not prepared.
    recipe_shot_profiles: std::collections::BTreeMap<String, CremaProfile>,
    /// The prepared step's body is the next cup's (`shot_prepare`): the scale
    /// and the DE1 hear of it on the next drive.
    recipe_step_stale: bool,
    /// The Shot step the core prepared on the DE1 (§3.6): its profile is the
    /// desired one, with the step's values, until the run ends.
    recipe_prepared: Option<recipe_session::PreparedShot>,
    /// The last body the shell sent for the prepared step's profile. The
    /// step runs its frozen one; this is what comes back when the layer
    /// comes off, so an edit saved meanwhile isn't undone (`shot_prepare`).
    recipe_sent_profile: Option<CremaProfile>,
    /// The headless source that armed the run, if one did (§3.8).
    recipe_armed_by: Option<recipe_session::ArmedBy>,
    /// The shell is to store the recipe's profile, which it doesn't show:
    /// the next drive says so (`shot_prepare`).
    recipe_selection_due: bool,
    /// Since when the shell shows another profile than a run that still
    /// follows Brew holds (`shot_prepare`).
    recipe_other_shown: Option<Duration>,
    /// The recipe step layer came off, so the next cup changed: the next
    /// drive says so (`shot_prepare`).
    recipe_layer_left: bool,
    /// A run whose last step, a pour, completed but whose close needs what
    /// only the shell knows: its overlay is off and no pour counts for it,
    /// until Mark done closes it (`rowless_flow`).
    recipe_close_pending: Option<String>,
    /// The steam / hot-water targets and the hot-water dose the user set —
    /// the source of every packet write and of the hot-water weight stop.
    /// Kept apart from `steam_hotwater_settings`, which the machine echo
    /// overwrites (review #25). User intent: kept across
    /// [`reset`](CremaCore::reset), so a group-head pour right after one still
    /// arms its weight stop (as #56 did for the espresso stop targets).
    steam_hotwater_targets: Option<SteamHotWaterTargets>,
    /// Whether to tare the connected scale automatically on shot start.
    /// Latched flag, default `true`; the shell pushes the user pref via
    /// [`set_auto_tare`](CremaCore::set_auto_tare). Consulted on
    /// `ShotEvent::Started` regardless of whether the shot was initiated
    /// via Crema or the DE1's on-machine touch (GHC) — the gating event is
    /// the same.
    auto_tare: bool,
    /// Whether stop-at-weight (SAW) is enabled. Latched flag, default
    /// `true`; the shell pushes the user pref via
    /// [`set_stop_on_weight`](CremaCore::set_stop_on_weight). Even when `true`,
    /// SAW only fires if a scale is connected and an effective target
    /// weight resolves > 0 (see [`effective_target_weight`](CremaCore::effective_target_weight)).
    stop_on_weight: bool,
    /// Per-shot SAW kill switch: the Quick Controls yield dot, off. The shell
    /// pushes `true` when the user turns the dot OFF, back to `false` when it
    /// turns ON. Independent of [`stop_on_weight`](Self::stop_on_weight):
    /// either flag suppresses SAW arming. The core clears it when the desired
    /// profile's id changes (`DESIGN.md` §3.10), so each profile starts with
    /// its weight target on.
    weight_target_disabled: bool,
    /// Opt-in: arm the profile's volume limit (SAV) even while a scale is
    /// registered. Default `false` — the reference-app consensus treats
    /// volume as a NO-SCALE FALLBACK only (it would otherwise routinely
    /// pre-empt the weight target, because the integrated-flow estimate
    /// runs ahead of true yield). Mirrors Decenza's `ignoreVolumeWithScale`
    /// (inverted sense). Set via
    /// [`set_volume_stop_with_scale`](CremaCore::set_volume_stop_with_scale).
    volume_stop_with_scale: bool,
    /// Opt-in: with no scale connected, stop at the weight target on the cup
    /// weight estimated from the DE1's flow ([`de1_domain::flow_weight`]).
    /// Default `false` (Decenza's "Enable virtual scale" is off by default
    /// too). Set via [`set_flow_estimate_stop`](CremaCore::set_flow_estimate_stop).
    flow_estimate_stop: bool,
    /// The mode with a timer a shot switches each kind of scale to (#1513).
    /// Empty = none is switched. Set via
    /// [`set_scale_timer_modes`](CremaCore::set_scale_timer_modes).
    scale_timer_modes: Vec<ScaleTimerMode>,
    /// "Turn the scale off when the DE1 sleeps", for the brew scale and for
    /// the dose scale. Off by default. Set via
    /// [`set_scale_off_on_sleep`](CremaCore::set_scale_off_on_sleep).
    scale_off_on_sleep: bool,
    dose_scale_off_on_sleep: bool,
    /// The global maximum shot duration, seconds. `None` = no max. Set
    /// via [`set_max_shot_duration`](CremaCore::set_max_shot_duration); the
    /// shell binds this to a user-tunable Settings field (legacy default
    /// 60 s).
    max_shot_duration: Option<f32>,
    /// The learned SAW drip model (Decenza SAW learning): per-(profile,
    /// scale) post-stop drip history that sharpens the weight-stop
    /// threshold shot over shot. Persistent user data — the shell seeds it
    /// at startup ([`load_saw_model_json`](CremaCore::load_saw_model_json)) and
    /// saves it after each shot; it survives [`reset`](CremaCore::reset) like
    /// the scale registration.
    saw_model: SawLearningModel,
    /// This cup (#659): its one-off changes, their profile, the dose reading
    /// and the last ended set. See [`cup`].
    cup: de1_domain::CupState,
    /// The Quick Controls the shell last passed with the desired profile;
    /// this cup's changes go over them ([`CremaCore::cup_qc`]).
    shell_qc: CupChanges,
    /// When this cup's dose reading arrived, on the core's clock (not
    /// persisted): a kept shot spends only a reading from before its start.
    cup_reading_at: Option<Duration>,
    /// What Brew has selected for the next shot, as the shell last handed it
    /// in ([`set_shot_selections`](CremaCore::set_shot_selections)). User state,
    /// so it survives a [`reset`](CremaCore::reset).
    shot_selections: ShotSelections,
    /// Distinguishes a deliberate empty selection from an unseeded fresh
    /// core restoring a local recipe checkpoint.
    shot_selections_seeded: bool,
    /// The shots that can be behind the graph. Kept across a reset, as the
    /// selections they were looked up for are.
    behind: shot_behind::ShotsBehind,
    /// The start switches, independent of a pending start.
    start_settings: shot_start::StartSettings,
}

impl Default for UserSession {
    fn default() -> Self {
        Self {
            recipe_run: recipe_session::RunSlot::default(),
            recipe_last_run: None,
            recipe_relayed_run: None,
            recipe_attribution: false,
            recipe_reading_seq: None,
            recipe_brew_selections: None,
            recipe_shot_profiles: std::collections::BTreeMap::new(),
            recipe_step_stale: false,
            recipe_prepared: None,
            recipe_sent_profile: None,
            recipe_armed_by: None,
            recipe_selection_due: false,
            recipe_other_shown: None,
            recipe_layer_left: false,
            recipe_close_pending: None,
            steam_hotwater_targets: None,
            auto_tare: true,
            stop_on_weight: true,
            weight_target_disabled: false,
            volume_stop_with_scale: false,
            flow_estimate_stop: false,
            scale_timer_modes: Vec::new(),
            scale_off_on_sleep: false,
            dose_scale_off_on_sleep: false,
            max_shot_duration: None,
            saw_model: SawLearningModel::default(),
            cup: de1_domain::CupState::default(),
            shell_qc: CupChanges::default(),
            cup_reading_at: None,
            shot_selections: ShotSelections::default(),
            shot_selections_seeded: false,
            behind: shot_behind::ShotsBehind::default(),
            start_settings: shot_start::StartSettings::default(),
        }
    }
}

/// The headless Crema application core.
///
/// One `CremaCore` tracks one machine session. The FFI bridges wrap it behind
/// a mutex; the type itself uses ordinary `&mut self` methods so it stays
/// plain, testable Rust.
#[derive(Debug)]
pub struct CremaCore {
    user_session: UserSession,
    monitor: ShotMonitor,
    /// Tracks hot-water and flush sessions, the sibling of `monitor`.
    water: WaterMonitor,
    /// Tracks steam sessions, eco mode, and steam-clog detection.
    steam: SteamMonitor,
    /// The steam / hot-water packet the machine last reported or Crema last
    /// wrote: the baseline whose fields Crema doesn't own (the flag byte,
    /// the espresso volume, the group target with no desired profile) are
    /// kept. With a scale its hot-water volume can be the 250 ml backstop,
    /// so no target is ever read from it (review #25).
    steam_hotwater_settings: Option<ShotSettings>,
    /// The DE1 connection the profile sync and the packet sync share — see
    /// [`packet_sync`].
    link: LinkSession,
    /// The flow the machine is running, from its first state until it leaves
    /// that mode. A link drop keeps it; [`reset`](Self::reset) drops it.
    session: Option<Session>,
    /// The latest shot began unseen, latched at `ShotEvent::Started` because
    /// the session has closed by the time the shot completes. Its readings
    /// include whatever was already in the cup, so they never reach its
    /// record, and the app never started the scale's timer for it.
    shot_began_unseen: bool,
    /// The encoded packet written in this link generation; the packet sync
    /// never writes the same bytes twice.
    shot_settings_written: Option<[u8; 9]>,
    /// The steam-timeout byte the DE1 holds, as far as Crema knows: its
    /// read-back, an ordinary packet written, or an idle-only one it
    /// confirmed. `None` until either this link generation.
    steam_timeout_on_de1: Option<u8>,
    /// Idle-only packets ([`WriteTarget::De1ShotSettingsWhenIdle`]) whose
    /// outcome the shell hasn't reported yet, oldest first.
    idle_settings_pending: VecDeque<packet_sync::IdlePending>,
    /// The DE1's steam timeout may not be [`steam_timeout_on_de1`]: a
    /// write's outcome is unknown, or an ordinary packet raced an idle-only
    /// one (#1095). A busy DE1 gets no packet built on it; an idle one gets
    /// the wanted packet idle-only, which settles it.
    timeout_in_doubt: bool,
    /// Since when an idle DE1 hasn't been known to hold the steam time
    /// Crema wants (see `packet_sync`), as of the last tick.
    steam_time_waits: Option<Duration>,
    /// An ordinary packet waits while an idle-only one is unreported, since
    /// the DE1 may hold either timeout; `Some(flush)` drives it once the
    /// outcome is in (#1095: an eco flush behind the new time put the old
    /// one back mid-steam).
    settings_deferred: Option<bool>,
    /// The last packet the DE1 took, as far as Crema knows: an ordinary one
    /// written, or an idle-only one delivered. A held packet's fields are
    /// compared with it, not sent again blind (#1095).
    settings_landed: Option<[u8; 9]>,
    /// The lower water limit of a recipe step (#864, `water_limit`).
    water_limit: water_limit::WaterLimit,
    /// The water that starts by itself after a shot (#864, `water_follow`).
    water_follow: water_follow::WaterFollow,
    /// The diagnostics' view of the cup scale's tares and readings. Nothing
    /// else reads it.
    scale_trail: scale_trail::ScaleTrail,
    /// This generation's one restore after a foreign packet change is used.
    foreign_restore_used: bool,
    /// The hot-water target last sent in [`Event::HotWaterTarget`] this
    /// generation.
    last_hot_water_target: Option<de1_domain::HotWaterTarget>,
    /// The eco-mode steam target temperature, °C.
    steam_eco_temp: f32,
    last_state: Option<StateInfo>,
    /// Timestamp the in-progress shot began (Espresso-state entry). `None` when
    /// no shot is in progress. Gates shot-metrics + drives the auto-tare; the
    /// telemetry elapsed clock is `flow_started`, not this.
    shot_started: Option<Duration>,
    /// Timestamp the shot's FLOW began — the first preinfusion/pouring substate
    /// (pump on). `None` until flow starts. `Event::Telemetry.elapsed` runs from
    /// here, not `shot_started`, so the pre-pour heating/stabilising phase isn't
    /// counted in the displayed shot time — matching de1app and the recorded
    /// `ShotRecord.duration` (the `ShotMonitor` times the same window).
    flow_started: Option<Duration>,
    /// The first shot sample that showed water flowing this shot, before or
    /// after the state said so: a lost Preinfusion report leaves the pour on
    /// Heating's word, and it isn't preheat any more (#389, REVIEW-404 M2).
    sample_flow_at: Option<Duration>,
    /// Consecutive shot samples at or over the flow proof, toward
    /// [`sample_flow_at`](Self::sample_flow_at). `None` until this shot has
    /// had a still sample: the tail of a flow just before it (a flush, the
    /// last shot) is not its pour.
    sample_flow_run: Option<u32>,
    /// An espresso's water that lost state reports hid from the flow estimate
    /// (#897): proven flow while the last heard state is still rest or a
    /// pre-flow substate. Added to the estimate once a session is open.
    hidden_pour: de1_domain::flow_weight::HiddenPour,
    /// This shot's flow began on an unknown substate, and no named flowing
    /// one has come since: the first that does re-anchors the clock.
    flow_began_on_unknown: bool,
    /// The pour the volume limit counts from, ml — see
    /// [`StopIntent::limit_from_ml`].
    limit_from_ml: f32,
    /// The cup scale's link: its codec, watch, HDS negotiation, Decent tare
    /// counter, config latch, last reading and recovery throttle (#657). A
    /// device link, so it outlives a DE1 [`reset`](Self::reset).
    scale: scale_slot::ScaleSlot,
    /// The dose scale's link (#664): a second slot the shot path never
    /// reads ([`dose_follow`]).
    dose_scale: scale_slot::ScaleSlot,
    /// The dose follow: steadiness, the capture, its claim (#664).
    dose_follow: dose_follow::DoseFollow,
    /// The recipe picked on Brew, for what the dose scale takes (#1216).
    picked_brew: Option<recipe_session::PickedBrew>,
    /// The recipe picked on Brew, with a hand brew or not: a scale button
    /// starts no shot (#700), and its run follows its Shot profiles until it
    /// starts (`shot_prepare`).
    recipe_picked: Option<Box<recipe_session::PickedRecipe>>,
    /// Its one Shot step, with the profile it would run (#1494).
    picked_shot: Option<recipe_session::PickedShot>,
    /// What it was before Brew's Save stored this cup's values in it, for
    /// that Save's Undo.
    picked_shot_saved: Option<recipe_session::PickedShot>,
    /// The user's container library, from the shell ([`set_containers`](Self::set_containers), #669).
    containers: Vec<de1_domain::Container>,
    /// When each container was last made active: recognition prefers the
    /// most recent of several matches.
    container_last_used: std::collections::HashMap<String, Duration>,
    /// The vessel on the cup scale (#669): display, measures, the ledger, and
    /// with auto-tare off the espresso's zero at open.
    vessel_cup: vessel::VesselSlot,
    /// The vessel on the dose scale (#669): dose follow reads its net.
    vessel_dose: vessel::VesselSlot,
    /// The core saw a tare land on the cup scale's reading being handled:
    /// the vessel carries what was in it.
    cup_tare_landed_now: bool,
    /// An espresso's `Beverage` measure on the cup vessel is open until its
    /// `ShotCompleted` (the drip included), past the session's close.
    vessel_cup_shot: bool,
    /// When the last dose-scale tare went out: a reading at zero soon after
    /// is its landing, and the dose vessel carries what was in it.
    dose_tare_sent_at: Option<Duration>,
    /// The cup scale's steady weight offered as the dose with no dose scale (#665).
    cup_offer: de1_domain::CupDoseOffer,
    /// Brew's one weight tile with two scales (#666): its shot phases.
    /// Display only.
    weight_chip: de1_domain::WeightChip,
    /// The dose scale's button debounce (the map is [`Self::scale_buttons`]'s).
    dose_buttons: scale_buttons::ScaleButtons,
    /// The running shot's dose provenance, locked at its start (#664).
    shot_dose: Option<dose_follow::ShotDoseLock>,
    /// The shell's wall clock minus the core's, ms, once a call carried it
    /// ([`set_wall_clock`](Self::set_wall_clock)).
    wall_offset_ms: Option<i64>,
    /// The connected grinder: its driver, grind detection and recent grinds.
    /// A device link like the scale's, kept across a DE1 reset.
    grinder: grinder::GrinderSlot,
    /// Smooths the scale stream into weight + flow for display.
    flow: FlowEstimator,
    /// Rejects physically impossible single-sample weight jumps during a
    /// shot before they reach the estimator, the chart, or — critically —
    /// stop-at-weight (one corrupt BLE frame used to end the shot
    /// instantly). Reset wherever the baseline legitimately steps: shot
    /// start, tare landing, software re-zero. See
    /// [`de1_domain::weight_gate`].
    weight_gate: WeightSpikeGate,
    /// Tare-settling gate. `Some(t)` from an auto-tare (sent once the
    /// pre-flow reading settled, or at first flow as the fallback — see
    /// [`auto_tare_pending`](Self::auto_tare_pending); `t` is when the tare
    /// command was sent) until the hardware tare lands;
    /// `None` otherwise. While set, [`handle_scale_weight`](Self::handle_scale_weight)
    /// reports weight as zero so the pre-tare pan/cup weight never reaches the
    /// live chart or the recorded shot. Cleared on the first near-zero reading
    /// (tare confirmed) or after a fallback timeout. Mirrors de1app's
    /// `on_tare_seen`, which zeroes its weight shift-registers when a sub-0.04 g
    /// reading arrives within 1 s of the tare request (`device_scale.tcl`).
    tare_gate: Option<Duration>,
    /// Whether the open [`tare_gate`](Self::tare_gate) is the extra window
    /// after the scale's fallback tare (#654): a tare that did not land by
    /// the timeout gets [`Scale::tare_fallback_writes`] once and one more
    /// window, never a second fallback. Also set when the tare's link went:
    /// the next link gets no fallback for it (X82).
    tare_fallback_sent: bool,
    /// When this shot's last tare wait that ran a fallback window ended
    /// (#654). The untared-cup guard's flow window counts from it when it
    /// ended after first flow: the readings it held are readings the guard
    /// never saw, so a cup the tare never zeroed is still caught.
    tare_fallback_wait_ended: Option<Duration>,
    /// A manual tare's watch for its landing (#654), so a tare that did not
    /// zero the scale gets its fallback too. Unlike
    /// [`tare_gate`](Self::tare_gate) it never holds the reported weight.
    /// Any later tare supersedes it.
    tare_watch: Option<TareWatch>,
    /// The check that the scale's timer followed this shot's reset and start
    /// (#654). `None` outside a shot and wherever the check doesn't run.
    timer_check: Option<TimerCheck>,
    /// This shot's timer reset waits for the scale's mode: the last one read
    /// on this link was one that ignores timer commands, and it may be old.
    timer_reset_held: bool,
    /// This shot's try to switch the scale to a mode with a timer (#1513),
    /// from its mode question to its end. `None` with the setting off.
    timer_switch: Option<bookoo::TimerSwitch>,
    /// This shot sent the scale's timer a start, so it sends the stop too.
    timer_start_sent: bool,
    /// The scale timer the last reading showed, ms — the start check's
    /// baseline.
    last_device_timer_ms: Option<u32>,
    /// The shot-start tare's wait timed out without a reading showing it
    /// land: weight is refused as `ScaleNotTared` until one does.
    tare_unlanded: bool,
    /// The hot-water pour running, as [`CremaCore::water_pour_view`] shows
    /// it. Read by the display alone.
    water_pour: Option<water_pour::WaterPour>,
    /// Whether a too-slow refusal may lift when the pace recovers (#762,
    /// #793): the slow-then-recovered rule's view of this shot's slow
    /// readings ([`SlowRecovery`]).
    slow_recovery: SlowRecovery,
    /// The water dispensed when the tare went out or at the last reading
    /// since, ml: what the pour could have put in the cup between the tare
    /// landing and the reading that shows it.
    tare_ref_ml: f32,
    /// The last reading the tare's wait, or the refusal after it, saw, raw:
    /// a late landing falls from it.
    tare_last_g: Option<f32>,
    /// The water dispensed at the last reading the spike gate passed, ml:
    /// how far a pour could have moved the cup since.
    accepted_dispensed_ml: Option<f32>,
    /// A link's first espresso state found the session flowing: the frame
    /// evidence it waits for before any retry (see [`stop_control`]).
    outage_check: Option<stop_control::OutageCheck>,
    /// The frame the last espresso sample heard in flow was on, for the frame
    /// checks. Before a link's first state, a sample only raises it.
    last_frame: Option<u8>,
    /// The person pressed Stop since the link came back, before the core knew
    /// which flow runs: it's for that one, whichever it turns out to be. Any
    /// other stop is for the flow it was made on
    /// ([`user_stop`](Self::user_stop)).
    stop_for_current: bool,
    /// That Stop went to a new session ([`carry_current_stop`](Self::carry_current_stop)):
    /// the shot it opens is the one the user stopped.
    carried_user_stop: bool,
    /// Samples at or over the flow-proof threshold since the last stop write.
    flow_proof: u32,
    /// The flush timeout the core last wrote, the bound on a flush outage.
    flush_timeout: Option<Duration>,
    /// The last [`Event::StopTargetsArmed`] payload pushed, so the reporter
    /// only emits on change (arming, a late scale, a toggle) — compared on
    /// every scale reading / telemetry sample, both cheap `Copy` structs.
    reported_stop_targets: Option<(bool, StopTargets, Option<f32>, Option<&'static str>)>,
    /// Whether [`push_stop`](Self::push_stop) fired at least once THIS shot
    /// (reset at `ShotEvent::Started`, set in `push_stop` alongside
    /// [`Event::StopTriggered`]). Distinct from the session's stop, which
    /// has closed by the time `ShotEvent::Completed` is handled — this survives to that point so `Completed` can tell "the app
    /// stopped this shot" apart from "the DE1's own profile timing ended it
    /// on its own", the latter being invisible to the app's own stop-target
    /// arming (a profile whose frames physically can't reach an armed target
    /// within their own duration — e.g. Quick Controls dialling yield up past
    /// what the profile's frame timing produces — ends the pour with no
    /// stop ever fired).
    stop_triggered_this_shot: bool,
    /// This shot's flow-estimated cup weight, from its start; `None` between
    /// shots and for a shot with no dose. Shown and recorded only while no
    /// scale speaks for the cup, always marked as an estimate.
    flow_weight: Option<FlowWeightEstimator>,
    /// This shot's blind bound, grams (#753): the most water the machine
    /// keeps out of the cup, from its weighed shots, when they can say.
    blind_bound: Option<de1_domain::retention_fit::BlindBound>,
    /// This shot's no-scale default bound (#778), from its dose at the start:
    /// a dose edited mid-shot doesn't move the leg.
    no_scale_bound: Option<de1_domain::retention_fit::BlindBound>,
    /// What this shot's estimate keeps out of the cup, grams: the no-scale
    /// water leg never stops before the estimate reads the target.
    estimate_kept_g: Option<f32>,
    /// The weighed shots behind the learned retention the running shot's
    /// estimate took (#675), `None` with the default.
    flow_weight_model_shots: Option<u32>,
    /// The flow-estimate leg stood in this shot (see
    /// `StopIntent::flow_estimate_latched`). Cleared on `ShotStarted`.
    flow_leg_latched: bool,
    /// The session's auto-stop: it exists from an espresso's first flow, or a
    /// hot-water pour's start, until the mode ends (`DESIGN.md` §3.3).
    auto_stop: Option<FlowStop>,
    /// Flow calibration, measure only (#673): the ledger (persistent, like
    /// `saw_model`), the multiplier read-back and the running shot's
    /// tracking. See [`flow_calibration`].
    flow_cal: flow_calibration::FlowCal,
    /// Time to ready (#671): the warm-up session and the learned warm-ups
    /// (persistent, like `saw_model`; survives [`reset`](Self::reset)). See
    /// [`warmup`].
    warmup: warmup::WarmupTracker,
    /// Steam time from milk weight (SM1, #847): the tracker, this DE1's
    /// calibration and its stop records (user data; survives
    /// [`reset`](Self::reset)). See [`steam_milk`].
    steam_milk: steam_milk::SteamFromMilk,
    /// The milk probe, its steam stop and the learned leads (MP4, #852). A
    /// device link and user data: survives [`reset`](Self::reset). See
    /// [`milk_probe`].
    milk_probe: milk_probe::MilkProbe,
    /// The running shot's facts for this cup's end at `ShotCompleted`: its
    /// profile, when it started, and the cup at its stop. See [`cup`].
    shot_cup: Option<cup::ShotCup>,
    /// The set a re-send of the same profile normalised away (all of it),
    /// until the next cup change: a Save whose shell re-sent the saved
    /// profile first still reports what it saved.
    cup_normalized_away: Option<de1_domain::EndedCup>,
    /// When the cup last ended, on the core's clock: its Undo lasts
    /// [`de1_domain::CUP_UNDO_WINDOW`] at most (X20). Not persisted, as the
    /// Undo set isn't.
    cup_ended_at: Option<Duration>,
    /// The Shot step the last cup a recipe ended had its changes on.
    cup_ended_step: Option<String>,
    /// Latched when the untared-cup guard gives up on a virtual zero (see
    /// [`UNTARED_CUP_THRESHOLD_G`]): SAW stays suppressed for the rest of
    /// the shot. Cleared on the next `ShotEvent::Started`.
    untared_cup_tripped: bool,
    /// The reading being judged came back from a gap of
    /// [`PRE_GATE_GAP`](de1_domain::scale_trust::PRE_GATE_GAP) or more (#753
    /// step 2), unless the tare wait took it.
    pre_gate_gap: bool,
    /// The software zero latched by the untared-cup guard, grams — every
    /// later reading this shot is netted against it, exactly what the tare
    /// would have done (the same concept as the Smartchef's software tare).
    /// `0.0` = none. Cleared once the shot's final weight has settled, and
    /// on the next `ShotEvent::Started`.
    saw_zero_offset_g: f32,
    /// In-flight settle window after a heavy early reading: waiting to see
    /// whether it stabilises into a cup baseline (→ virtual zero) or keeps
    /// moving (→ suppress). `None` when not settling.
    untared_settle: Option<UntaredSettle>,
    /// Since when the cup-trust gate's condition has held, this session
    /// (`DESIGN.md` §3.4), and the net weight then.
    gate_since: Option<(Duration, f32)>,
    /// When the last DE1 sample arrived: `last` pairs only with one under
    /// 1 s old.
    last_sample_at: Option<Duration>,
    /// Since when a flowing espresso's samples have shown no flow, and when
    /// the core last asked the machine its state because of it: a shot whose
    /// end the core didn't hear is still open while the machine sits idle,
    /// and the next shot would carry its estimate (#769).
    quiet_flow: Option<(Duration, Option<Duration>)>,
    /// A reading arrived after a gap, and the spike gate hasn't passed one
    /// since: the next it passes goes to the returning check.
    scale_returning: bool,
    /// Auto-tare is off and the session opened with the scale connected but
    /// no reading heard yet: its first reading is the user's zero, and the
    /// check runs on that (see `take_users_zero`).
    users_zero_pending: bool,
    /// This shot's owed stop needed a retry.
    stop_retried_this_shot: bool,
    /// Set when a scale (re)connects while a shot is already running
    /// (review #29): the guard's 3 s trip window has long closed, but the
    /// reconnect did NOT re-tare, so the first reading may be the cup's
    /// absolute weight sitting at/over the target — which would stop the
    /// shot instantly. The first evaluated reading consumes this flag:
    /// implausibly heavy → the settle machine decides (virtual-zero or
    /// suppress); plausible → arm normally.
    untared_window_reopened: bool,
    /// The most recent smoothed scale weight (g) and mass-flow rate (g/s)
    /// from the [`FlowEstimator`]. Both `None` until a scale has reported
    /// at least once. Fed by [`handle_scale_weight`](Self::handle_scale_weight);
    /// read by [`handle_shot_sample`](Self::handle_shot_sample) so each
    /// `Event::Telemetry` can carry the scale-derived weight + flow + the
    /// weight-based puck resistance ([`puck_resistance_weight`]) alongside
    /// the DE1-flow sibling. Cleared by [`reset`](Self::reset) so a
    /// fresh session starts blank. Kept here (rather than peeked off
    /// the `FlowEstimator`) because the estimator's public API only
    /// returns an `Estimate` *as a sample is fed* — we need the last
    /// returned value for the cross-event lookup.
    last_scale_estimate: Option<Estimate>,
    /// In-flight profile-upload state. `Some` from
    /// [`upload_profile`](Self::upload_profile) until the tail is acked,
    /// the upload is cancelled, or a failure event is emitted. See
    /// [`ProfileUpload`].
    profile_upload: Option<ProfileUpload>,
    /// Title of the profile that most recently completed uploading — the
    /// "active profile on the DE1" identity the brew page surfaces. `None`
    /// at cold start; cleared by [`reset`](Self::reset) on disconnect.
    last_active_profile_title: Option<String>,
    /// Keeping the DE1's profile in step with the desired one (reaprime
    /// `WorkflowDeviceSync`) — see [`profile_sync`].
    profile_sync: profile_sync::ProfileSync,
    /// The profile-download guard on state requests and the wake hint — see
    /// [`machine_requests`].
    request_guard: machine_requests::RequestGuard,
    /// The app's shot start, the post-steam purge and their settings — see
    /// [`shot_start`].
    starter: shot_start::ShotStarter,
    /// The scale-button map, debounce and pending LCD-off (#672).
    scale_buttons: scale_buttons::ScaleButtons,
    /// The number the next started upload gets (its
    /// [`Event::ProfileUploadStarted`] `upload_id`). Kept across
    /// [`reset`](Self::reset), so a shell's late report about an upload from
    /// before a reconnect cannot match a new one.
    next_upload_id: u32,
    /// An upload waiting for the MachineModel reply — see
    /// [`upload_profile`](Self::upload_profile). Never `Some` together with
    /// [`profile_upload`](Self::profile_upload).
    parked_upload: Option<ParkedUpload>,
    /// A cup-warmer temperature set before the machine model was known —
    /// written when the model reply says Bengle (the plate is Bengle-only).
    pending_cup_warmer_c: Option<u8>,
    /// A Bengle's end-of-shot weight clear was refused because a firmware
    /// flash held the link when the model reply came in: sent on the first
    /// tick after the lock lets go (round-3 clean check C3 #1).
    end_of_shot_clear_pending: bool,
    /// Per-step weight exits of the active profile (issue 11): sends
    /// `SkipToNext` when the projected weight reaches the current frame's
    /// step `weight`. Follows the ACTIVE profile: set by
    /// [`set_active_profile`](Self::set_active_profile) (every shell
    /// activation, including the ones that skip the upload on a fingerprint
    /// match) and by every completed profile upload. Kept across
    /// [`reset`](Self::reset) like the beverage type (a reconnect doesn't
    /// change what the DE1 holds).
    step_weight: StepWeightExit,
    /// The beverage type and step weights
    /// [`set_active_profile`](Self::set_active_profile) got while a shot
    /// ran. The DE1 runs the program it started with (the profile sync
    /// waits for Idle), so that shot keeps its own weight exits and its own
    /// `SkipCleaning` disposition. These apply once the machine is seen out
    /// of Espresso: at [`ShotEvent::Completed`], or a state that isn't
    /// Espresso while no shot is tracked (a reconnect that finds it idle).
    /// Kept unapplied across [`reset`](Self::reset): a DE1 drop ends the
    /// core's tracking of the shot, not the shot. A completed upload drops
    /// them, since it latches its own.
    held_activation: Option<(BeverageType, StepWeightExit)>,
    /// The active profile's beverage type — drives the `SkipCleaning`
    /// disposition on [`Event::ShotCompleted`]. Latched from every
    /// completed profile upload; the shell also pushes it explicitly via
    /// [`set_active_beverage_type`](Self::set_active_beverage_type) for
    /// the restore-without-reupload path (app restart with the profile
    /// already on the DE1). Device-role-adjacent config: it survives
    /// [`reset`](Self::reset) — a reconnect doesn't change what profile
    /// the machine holds.
    active_beverage_type: BeverageType,
    /// The most recently observed `ShotHeader` from the `HeaderWrite`
    /// characteristic — the shape of whatever profile the DE1 has loaded.
    /// Populated by [`handle_profile_header_read`](Self::handle_profile_header_read).
    last_profile_header: Option<ShotHeader>,
    /// Running dispensed-volume integrator — integrates `flow × dt` from
    /// every `ShotSample`. The `dt` source is the DE1's `sample_time` when
    /// the line-frequency is known, else the host clock. Reset on every
    /// `ShotEvent::Started`.
    volume_integrator: VolumeIntegrator,
    /// Auto-detector for the DE1's AC mains frequency (50 vs 60 Hz). Locks
    /// once after a 1+ second warmup; never reconsidered for the rest of
    /// the session. Cleared by [`reset`](Self::reset).
    line_freq_detector: LineFreqDetector,
    /// User-supplied override for the AC mains frequency. `Some(50.0)` or
    /// `Some(60.0)` if the user pinned it in settings; `None` means
    /// auto-detect (the detector's locked value wins).
    line_freq_override: Option<f32>,
    /// Running peak / final-weight tracker for the in-progress shot. Reset
    /// on every `ShotEvent::Started`; drained into `Event::ShotCompleted`
    /// on every `ShotEvent::Completed`. See [`ShotMetricsAccumulator`].
    shot_metrics: ShotMetricsAccumulator,
    /// In-flight post-stop drip settle: when set, the `Event::ShotCompleted`
    /// emit is deferred while the accumulator keeps ingesting scale readings so
    /// the reported weight is the settled one (geota/crema#64). `None` outside
    /// the brief window after a scale-paired shot completes. See
    /// [`PostShotSettle`].
    post_shot_settle: Option<PostShotSettle>,
    /// While a shot runs, the targets of the profile it runs, when the
    /// desired profile has moved to another id: the machine keeps running the
    /// profile it was given (the sync never uploads while busy), so the pick
    /// waits for the shot's end (REVIEW-401 S1). `None` when the targets
    /// follow the desired profile.
    target_hold: Option<profile_sync::TargetHold>,
    /// The running shot's dose, frozen at `ShotEvent::Started` (Crema's start
    /// or the group head's): a ratio yield (#658) resolves this shot's stop
    /// target from it. `None` between shots.
    shot_dose_lock: Option<f32>,
    /// The profile and Quick Controls the DE1 held when the current shot
    /// started (F10) — snapshotted at `ShotStarted` from the profile sync,
    /// `None` when the DE1 holds a profile the core didn't push.
    shot_as_run: Option<AsRunShot>,
    /// The user session's shot selections frozen on the current shot's start
    /// (REVIEW-CORE H3), whoever started it: the shot records this copy.
    shot_selections_at_start: Option<ShotSelections>,
    /// What the connected grinder reported for the current shot, chosen at
    /// its start (SPEC grinder-ble §4.2).
    shot_grinder_observed: Option<de1_domain::shot_grinder::ShotGrinderObservation>,
    /// The end time of the grind [`Self::shot_grinder_observed`] names: the
    /// current shot's until it completes, then the pending shot's until it
    /// is taken (and claims it).
    shot_grind_ended_at: Option<u64>,
    pending_grind_ended_at: Option<u64>,
    /// The first stop the core commanded for the current shot, if any.
    shot_stop_reason: Option<StopReason>,
    /// The user's Stop reached the running shot before its flow ended.
    shot_stopped_by_user: bool,
    /// The weight target in force when a weight stop fired, grams.
    shot_stop_target_g: Option<f32>,
    /// The step skips sent during the running shot
    /// ([`de1_domain::step_endings`]).
    shot_step_skips: Vec<de1_domain::step_endings::StepSkip>,
    /// The last finished shot, waiting for the shell's
    /// [`take_stored_shot`](Self::take_stored_shot) — set when
    /// `Event::ShotCompleted` is emitted.
    pending_shot: Option<CompletedShot>,
    /// A physical shot start claimed by the unified runner (not a row ID).
    recipe_shot_claim: Option<de1_domain::FlowClaim>,
    /// A runner shot Start whose Espresso hasn't gone out (waiting on its
    /// upload or flush, or held behind the guard), bound to the run and step
    /// it was admitted for and checked again before it goes (`origins`).
    recipe_shot_binding: Option<recipe_session::StartBinding>,
    /// The same for a runner pour or steam Start held behind the guard.
    recipe_pour_binding: Option<recipe_session::StartBinding>,
    /// Set only while a recipe's machine Start writes its flow request, so
    /// that attempt's [`Event::FlowNotEntered`] offers no Try again.
    recipe_flow_request: bool,
    /// A physical hot-water or steam start claimed by the unified runner,
    /// the same claim a shot takes, finished at its `WaterSessionCompleted`
    /// or `SteamSessionCompleted`. One flow runs at a time.
    recipe_rowless_claim: Option<(de1_domain::MachineSession, de1_domain::FlowClaim)>,
    /// What the claimed steam runs to, as it began.
    recipe_steam_began: Option<de1_domain::SteamRan>,
    /// Finalized recipe captures own their telemetry, identity and
    /// transition together until taken, ordered with rowless owner releases.
    pending_recipe_handoffs: VecDeque<recipe_session::PendingRecipeHandoff>,
    /// The last native completion identity handed out on
    /// `Event::ShotCompleted.recipe_capture`. Carried across a reset with
    /// the handoffs it names, so a pending identity is never reissued.
    recipe_capture_seq: u32,
    /// Who takes recordable completions. Attribution is only ever set
    /// with the owner Local, and retiring the route clears both.
    /// Carried across a reset, as the route outlives a reconnect.
    capture_owner: CaptureOwner,
    /// The write-behind route (X66): the store's identity and the last
    /// number given to an entry. Carried across a reset with the FIFO.
    recipe_write_behind: Option<recipe_session::WriteBehind>,
    /// The last refused recipe change the person was told about, so it is
    /// said once. Carried across a reset.
    recipe_refused_said: Option<recipe_session::RefusedSaid>,
    #[cfg(test)]
    recipe_shot_mint: fn() -> String,
    /// Rolling BLE-capture buffer + identity-keeper. Fed at the top of
    /// [`on_notification`](Self::on_notification) (gated on
    /// [`CaptureRecorder::is_suppressed`] so replays don't re-record
    /// themselves); sliced into JSONL via
    /// [`capture_slice_jsonl`](Self::capture_slice_jsonl). The shell used
    /// to own this — pushed into the core so web + Android
    /// share one byte-for-byte implementation and the recorder side-effect
    /// piggybacks the existing wasm-boundary crossing.
    /// Rolling BLE-capture buffer + identity-keeper. The identity-keeper is
    /// the single source of truth for the META prelude (firmware build,
    /// machine model, serial, scale name) — no parallel scalars on
    /// `CremaCore`. See [`CaptureRecorder::meta_snapshot`].
    capture: CaptureRecorder,
    /// The user's chosen display unit for weight, mirrored from the shell's
    /// settings store via [`set_weight_unit_pref`](Self::set_weight_unit_pref).
    ///
    /// Read by the Decent-Scale LCD-enable path (both the public method
    /// and the reactive auto-policy in [`handle_state`](Self::handle_state))
    /// to choose between [`decent_scale::LCD_ENABLE_GRAMS`] and
    /// [`decent_scale::LCD_ENABLE_OUNCES`]. The pref lives in the shell —
    /// the core is sans-IO and never reads settings storage — so this
    /// field is a write-through cache the shell keeps current.
    /// Defaults to [`WeightUnit::Grams`] (matches the legacy app default
    /// and the canonical storage unit).
    weight_unit_pref: WeightUnit,
    /// Whether this core is a **read-only mirror** — a secondary device
    /// mirroring a primary's DE1 over the LAN (the multi-device M2 feature).
    /// When `true`, the autonomous machine/scale writes the core produces
    /// while decoding the mirrored notification stream (SAW auto-stop,
    /// frame-skip acks, steam-eco target rewrites, watchdog actions) are
    /// dropped before they leave [`on_notification`](Self::on_notification) /
    /// [`on_tick`](Self::on_tick) — the mirror still decodes telemetry and
    /// fires every `Event` for the UI, but never drives hardware. The primary
    /// owns control; the secondary relays user intent to it via Control
    /// frames. Off by default; the shell flips it via
    /// [`set_read_only`](Self::set_read_only) on entering secondary mode.
    read_only: bool,
    /// Test-only override that flips [`firmware_locks_writes`](Self::firmware_locks_writes)
    /// to `true` so unit tests can verify the per-setter lockout-attribution
    /// path. v1's lockout state is a stub (always `false`); v2 will replace
    /// this field with the real upload-phase state machine.
    #[cfg(test)]
    firmware_lock_override: bool,
    /// A shot that allows its water (#864), for tests of the one-use slot
    /// alone.
    #[cfg(test)]
    follow_water_override: bool,
    /// The firmware flash in progress (or finished, until dismissed) — see
    /// [`firmware_flash`]. Survives [`reset`](Self::reset): the BLE managers
    /// reset the core on every disconnect, and the power-cycle at the end of a
    /// flash *is* a disconnect.
    firmware_flash: Option<FirmwareFlash>,
    /// Low-pass over the tank level (Decenza `7d291524`): the pump sloshes
    /// the reading by ~a third of the tank, which fired false low-water
    /// warnings. Every `Event::WaterLevel` carries the smoothed value, so
    /// both shells' readouts and low-water toasts inherit it. Re-seeded on
    /// [`reset`](Self::reset) and [`de1_link_lost`](Self::de1_link_lost).
    tank_level: TankLevelSmoother,
    /// The low-water warning (`Event::WaterLow`): the user's threshold and
    /// whether the current dip already warned. The threshold survives
    /// [`reset`](Self::reset); every new link re-arms the warning.
    low_water: LowWaterMonitor,
    /// The DE1's firmware build (MMR `FirmwareVersion`), cached from the
    /// connect-time read for firmware-gated behaviour (the `ErrorNoAc`
    /// gate). Kept here as well as in the capture identity-keeper because
    /// a read-only mirror does not record captures.
    de1_firmware_build: Option<u32>,
    /// The first-step guard of the program the DE1 holds and of the running
    /// shot — see [`first_step`].
    first_step: first_step::FirstStep,
    /// When the current `ErrorNoAc` episode began; `None` outside one.
    no_ac_since: Option<Duration>,
    /// The fault last surfaced via [`Event::MachineErrorChanged`] (`None` =
    /// healthy), so the event is edge-triggered.
    reported_machine_error: Option<SubState>,
    /// Substate bytes already reported as [`Event::UnknownMachineByte`].
    unknown_substates_reported: BTreeSet<u8>,
    /// Latched once the scale's timer was stopped for a DE1 link drop
    /// (Decenza `29878266`), so an outage sends one stop, not one per
    /// teardown path. Re-armed at the next shot start.
    scale_timer_stopped_for_drop: bool,
    /// The shot-start auto-tare is armed but waiting for a settled reading
    /// (Decenza `da2e5495`): set at `ShotEvent::Started` when auto-tare is
    /// on, cleared when the tare fires — on the first settled pre-flow
    /// window, or at first flow as a fallback so a scale that never settles
    /// still gets the tare it always got. While set, readings report zero
    /// exactly as under [`tare_gate`](Self::tare_gate).
    auto_tare_pending: bool,
    /// The DE1 link dropped between shot start and first flow, and no
    /// pre-flow state has been heard since: the machine may have begun to
    /// pour unseen, so a reading can't be told to be pre-flow. No pre-flow
    /// tare fires, and a shot-start tare still waiting doesn't fire at the
    /// first flow heard either: the cup may hold coffee already (#769, as
    /// de1app tares only in a pre-pour state it heard).
    pre_flow_unwatched: bool,
    /// When a step past the preheat band last moved the scale, with
    /// auto-tare on, until a re-tare sent after it is seen landing (X30):
    /// what was set down or lifted is unweighed. Unresolved at first flow, or
    /// when the re-tare's wait ends unlanded in flow, the shot is blind.
    preheat_anomaly_at: Option<Duration>,
    /// The scale disconnected during this shot's preheat, after its zero was
    /// known, with auto-tare on (X30): the shot is blind at first flow, a
    /// re-tare on the new link or not.
    preheat_link_lost: bool,
    /// The last [`de1_domain::AUTO_TARE_SETTLE_SAMPLES`] raw pre-flow
    /// readings, for the settle test.
    auto_tare_window: TareSettleWindow,
    /// When this shot's last auto-tare was sent, for the
    /// [`AUTO_TARE_HOLDOFF_MS`] spacing.
    last_auto_tare: Option<Duration>,
    /// Whether the last tare was *observed* to land (a near-zero reading
    /// cleared [`tare_gate`](Self::tare_gate), not its timeout) — the
    /// precondition for adopting the pre-shot zero.
    tare_observed: bool,
    /// The most recent raw scale reading this shot, grams — what the
    /// pre-shot zero is captured from at first flow.
    last_raw_weight: Option<f32>,
    /// The scale's residual zero at first flow, grams, subtracted from every
    /// reading of the shot (Decenza `da2e5495` pre-shot zero correction;
    /// bounded to ±2 g and adopted only after an observed tare). `0.0` = none.
    pre_shot_zero_offset_g: f32,
    /// The steam heater is held off for a maintenance cycle (de1app
    /// `dd5ebda4`): set on entering Clean / Descale / AirPurge, cleared on
    /// leaving, when the normal steam settings are re-sent. While set, every
    /// outgoing `ShotSettings` write carries a 0 °C steam target without
    /// touching the user's stored setting.
    maintenance_steam_off: bool,
    /// The DE1's raw MMR `GhcInfo` word, cached from the connect-time read —
    /// the cold-maintenance gate needs to know whether a GHC is fitted, and
    /// the start policy whether it is required ([`Self::start_policy`]).
    de1_ghc_info: Option<u32>,
    /// The core's own `GhcInfo` re-reads while it is unread
    /// ([`ghc_read`](crate::ghc_read)).
    ghc_read: ghc_read::GhcRead,
    /// The latest timestamp the shell has handed the core (notification or
    /// tick) — the clock for work started from a call that carries none
    /// (the cold-maintenance profile upload inside `request_machine_state`).
    clock: Duration,
    /// The maintenance cycle the core is following — see
    /// [`maintenance_run`](crate::maintenance_run).
    maintenance: Option<maintenance_run::MaintenanceRun>,
    /// Descale step schedule tracker (Decenza `b1ceab8c`).
    descale: de1_domain::DescaleTracker,
    /// Whether the steam boiler is cool enough to descale.
    descale_boiler: de1_domain::DescaleBoilerTracker,
    /// What the shells were last told of it.
    descale_boiler_told: de1_domain::DescaleBoiler,
    /// The tank-temperature threshold the shell's connect sweep last
    /// asserted, °C — re-written after a cold-maintenance cycle, whose 1 °C
    /// profile zeroed it.
    tank_temp_threshold_c: Option<u8>,
    /// The USB smart-charging mode the last connect sweep asserted.
    usb_charging: de1_domain::UsbChargingMode,
    /// The held "discharging" latch for the smart-charging band (Decenza
    /// `BatteryManager::m_discharging`).
    usb_discharging: bool,
    /// The DE1's machine model (MMR `MachineModel`), cached from the
    /// connect-time read: it gates the Bengle-only firmware sleep timeout.
    de1_machine_model: Option<u32>,
    /// The last state report, while the model isn't known: only a Bengle's
    /// own substates mean what [`SubState::is_bengle_only`] says, so the model
    /// read reads it again, outside a session: in one, a second reading could
    /// not take back what the first counted as flow.
    state_before_model: Option<[u8; de1_protocol::STATE_INFO_LEN]>,
    /// The idle-sleep timer ("Sleep after") — see
    /// [`idle_sleep`](crate::idle_sleep). User configuration plus the
    /// current idle episode, so it survives [`reset`](Self::reset) (with the
    /// link marked down).
    idle_sleep: de1_domain::idle_sleep::IdleSleepPolicy,
    /// The user's wake / sleep schedule ([`schedule`](crate::schedule)).
    /// User configuration: survives [`reset`](Self::reset).
    schedule: de1_domain::wake_schedule::MachineSchedule,
    /// What of the schedule has fired; survives [`reset`](Self::reset).
    schedule_runner: de1_domain::wake_schedule::ScheduleRunner,
    /// The one wake / sleep Crema still asks of the machine, from any
    /// source, until the machine shows it (see [`crate::power`]). Survives
    /// [`reset`](Self::reset) (the link it bound to is let go first).
    power_intent: Option<crate::power::PowerIntent>,
    /// The last intent's id ([`crate::power`]).
    power_seq: u32,
    /// The last wake or sleep command on its way (see [`crate::power`]).
    power_flight: Option<crate::power::PowerFlight>,
    /// How the last few intents ended, oldest first ([`crate::power`]).
    power_ends: std::collections::VecDeque<(u32, crate::power::PowerEnd)>,
    /// What else an intent needs to go out ([`crate::power`], B1-4).
    /// Survives [`reset`](Self::reset).
    power_auth: crate::power::PowerAuthority,
    /// The DE1 this link is to, upper case
    /// ([`set_de1_link_id`](Self::set_de1_link_id)). The link's end and a
    /// reset forget it.
    de1_link_id: Option<String>,
    /// The last schedule tick found a Bengle inside its scheduled wake
    /// window: idle sleep holds off (X18, #678).
    schedule_hold: bool,
    /// This link's first report found the machine awake, last seen asleep
    /// or never, and nobody has slept it or used Crema's screen since: the
    /// next schedule tick checks whether a Bengle woke itself for one of
    /// its windows meanwhile (#1029 1026-8).
    bengle_found_awake: bool,
    /// What this link's Bengle holds of the schedule, and a push in flight.
    bengle_schedule: crate::schedule::BengleScheduleSync,
}

/// In-flight state of one profile upload. Owned by
/// [`CremaCore::profile_upload`].
///
/// The orchestrator does **not** queue or sequence the BLE writes — the
/// `upload_profile` call emits every write in one `CoreOutput`, and the
/// shell submits them serially. The orchestrator only walks
/// [`expected_acks`](Self::expected_acks) as `Source::De1FrameAck`
/// notifications arrive.
/// A tare counts as landed when a reading within this many grams of zero
/// arrives (de1app uses 0.04 g; loosened for scale noise so the wait ends
/// promptly once the tare lands). The same number decides that a settled
/// preheat reading isn't at zero and gets Decenza's re-tare (X31): one
/// meaning of "at zero" everywhere, so a landed tare never asks for another.
const TARE_SETTLE_G: f32 = de1_domain::AT_ZERO_G;
/// A reading this near 0 while the scale is too slow is still the zero
/// (#762): a scale's noise, never a load or coffee.
const SLOW_ZERO_BAND_G: f32 = 1.0;

/// The slow-then-recovered rule (#762, #793): a scale that went slow while
/// reading zero and came back at a live pace keeps its weight stop, if the
/// first reading back is within the pour allowance. (A Bookoo's tare episode
/// is the known example: 0 g at 0.5 Hz while coffee pours, then back with
/// it.) What this shot's slow readings showed, kept from its start, since
/// the pace is judged only after 5 intervals and a load can land before.
#[derive(Debug, Clone, Copy, Default)]
struct SlowRecovery {
    /// The water dispensed at the last reading that came at a live pace, ml:
    /// the first reading back may carry the pour since. `None` until one
    /// has: a scale slow from the start never comes back.
    live_pace_ml: Option<f32>,
    /// The first reading back off the zero was seen, within the allowance.
    first_back_seen: bool,
    /// A slow reading came off the zero otherwise (beyond the allowance, a
    /// second one, or with no live pace before): something may have been
    /// set down unjudged, so the refusal holds.
    off_zero_while_slow: bool,
}
/// How long a tare may take to land before the wait gives up (de1app's
/// confirmation window is 1 s; a touch more so a failed tare never zeroes
/// forever), and the length of the one extra window after a fallback tare.
const TARE_SETTLE_TIMEOUT: Duration = Duration::from_millis(1500);

/// A flowing espresso's samples at no flow this long make the core ask the
/// machine its state (#769): past the 2.3 s tail of a flow that ended.
const QUIET_FLOW_ASK_AFTER: Duration = Duration::from_secs(5);
/// And ask again this often while they stay at no flow.
const QUIET_FLOW_ASK_EVERY: Duration = Duration::from_secs(10);
/// How long after a timer reset or start the scale's timer is checked.
const TIMER_CHECK_AFTER: Duration = Duration::from_secs(1);

/// A manual tare waiting for its landing (#654) — see
/// [`CremaCore::tare_watch`].
#[derive(Debug, Clone, Copy)]
struct TareWatch {
    /// When the tare (or its fallback) was sent: the window's start.
    sent: Duration,
    /// Whether this is the window after the fallback.
    fallback_sent: bool,
}

/// The pending scale-timer check of a shot (#654) — see
/// [`CremaCore::timer_check`].
#[derive(Debug, Clone, Copy)]
enum TimerCheck {
    /// The shot-start reset went out at `at`; no start yet.
    AfterReset { at: Duration },
    /// The start went out at `at`, when the last reading's timer read
    /// `from_ms`.
    AfterStart { at: Duration, from_ms: Option<u32> },
}

/// The untared-cup guard's settle window (virtual-zero with a stability
/// gate, user-confirmed 2026-07-07): a heavy reading right after first flow
/// is watched until it either holds still — a cup at rest, safe to latch as
/// a software zero — or keeps moving, in which case SAW is suppressed for
/// the shot (the original Decenza-conservative behaviour).
#[derive(Debug, Clone, Copy)]
struct UntaredSettle {
    /// When the heavy reading first appeared — bounds the whole settle.
    started: Duration,
    /// When the CURRENT stability band began (restarts on a band break).
    band_started: Duration,
    band_min: f32,
    band_max: f32,
    band_count: u32,
    /// A disturbance in preheat, not an untared cup: the net weight before
    /// the step. Settled, the zero moves by the step alone; still moving at
    /// first flow, the shot is blind (#753 step 2).
    disturbed_from: Option<f32>,
}

/// Where an [`UntaredSettle`] starts: the one thing its entry points differ
/// by. The entry fixes the first band's count and what a settle that never
/// holds still means; [`UntaredSettle::window_closed`] gives every entry the
/// same window rule.
#[derive(Debug, Clone, Copy)]
enum SettleEntry {
    /// A heavy reading right after first flow ([`CremaCore::untared_guard`]'s
    /// trip): the reading is the band's first.
    UntaredTrip,
    /// A step off a tared baseline (`cup_trust`'s step detector), from the
    /// net weight `from` before it: the reading is the band's first.
    Disturbance {
        /// The net weight before the step.
        from: f32,
    },
}

impl UntaredSettle {
    /// A settle opened at `now` on reading `raw_g`, from `entry`.
    fn start(entry: SettleEntry, raw_g: f32, now: Duration) -> Self {
        let (band_count, disturbed_from) = match entry {
            SettleEntry::UntaredTrip => (1, None),
            SettleEntry::Disturbance { from } => (1, Some(from)),
        };
        Self {
            started: now,
            band_started: now,
            band_min: raw_g,
            band_max: raw_g,
            band_count,
            disturbed_from,
        }
    }

    /// An untared cup's [`UNTARED_SETTLE_WINDOW`] ran out at `now` without
    /// the reading holding still. A disturbance's settle has no window: it
    /// only happens in preheat, and one still moving at first flow makes the
    /// shot blind (#753 step 2, `CremaCore::check_at_first_flow`).
    fn window_closed(&self, now: Duration) -> bool {
        self.disturbed_from.is_none() && now.saturating_sub(self.started) >= UNTARED_SETTLE_WINDOW
    }
}

#[derive(Debug)]
struct ProfileUpload {
    /// This upload's number ([`Event::ProfileUploadStarted`] `upload_id`).
    id: u32,
    /// Title of the profile being uploaded; propagated to the completion /
    /// failure events and into
    /// [`last_active_profile_title`](CremaCore::last_active_profile_title)
    /// on success.
    title: String,
    /// The uploaded profile's beverage type; latched into
    /// [`active_beverage_type`](CremaCore::active_beverage_type) on
    /// success — it drives the `SkipCleaning` shot disposition.
    beverage_type: BeverageType,
    /// The uploaded profile's step-weight arbiter; latched into
    /// [`step_weight`](CremaCore::step_weight) on success.
    step_weight: StepWeightExit,
    /// The tank-temperature threshold to write once the tail is acked, °C.
    /// See [`CremaCore::upload_profile`].
    tank_temp_c: u8,
    /// Whether the completed upload's tank value becomes the one the
    /// cold-maintenance restore re-asserts — `false` for the cold profile
    /// itself, whose 0 is temporary.
    remember_tank: bool,
    /// The frame encoding the upload went out with; a Bengle (V2) upload also
    /// clears the end-of-shot weight register on completion.
    encoding: de1_protocol::FrameEncoding,
    /// The header packet as written; the shell's
    /// [`Source::De1HeaderAck`] must echo it before any frame ack counts.
    header: [u8; SHOT_HEADER_LEN],
    /// Whether the shell has confirmed the header write.
    header_acked: bool,
    /// The full sequence of `FrameToWrite` bytes the orchestrator expects
    /// after the header ack, in upload order: `[0, 1, …, frame_count-1,
    /// 32+ext0, 32+ext1, …, frame_count]`.
    expected_acks: Vec<u8>,
    /// Index into [`expected_acks`](Self::expected_acks) of the next ack
    /// the orchestrator is waiting for. Starts at `0`; on the final ack,
    /// `expected_acks.len() - 1`.
    next_idx: usize,
    /// Wall-clock of the most recent progress (upload start or an ack)
    /// — anchors the [`PROFILE_UPLOAD_ACK_TIMEOUT`] watchdog in
    /// [`CremaCore::on_tick`].
    last_progress: Duration,
    /// All it writes: what the DE1 holds once it completes.
    writes: profile_sync::ProfileWrites,
    /// The sync upload this is, or `None` for another upload (the
    /// cold-maintenance profile) — see [`profile_sync`].
    sync: Option<profile_sync::SyncTag>,
}

/// An upload waiting for the MachineModel reply. Owned by
/// [`CremaCore::parked_upload`].
#[derive(Debug)]
struct ParkedUpload {
    /// The validated profile to upload once the model is known.
    profile: Profile,
    /// When the upload was requested — anchors [`MACHINE_MODEL_WAIT`].
    since: Duration,
    /// Whether the repeat MachineModel read went out.
    reread_sent: bool,
    /// A tank value that replaces the profile's own (the cold-maintenance
    /// profile's 0).
    tank_override: Option<u8>,
    /// False only for the cold-maintenance profile (no default limiter).
    default_flow_limit: bool,
    /// The sync upload this is (see [`ProfileUpload::sync`]).
    sync: Option<profile_sync::SyncTag>,
}

impl Default for CremaCore {
    fn default() -> CremaCore {
        CremaCore::new()
    }
}

/// A `ReadFromMMR` reply carrying `value` for `register`, as the DE1 sends it.
#[cfg(test)]
pub(crate) fn mmr_reply(register: MmrRegister, value: u32) -> [u8; de1_protocol::MMR_PACKET_LEN] {
    let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
    let [_, a, b, c] = register.address().to_be_bytes();
    packet[1..4].copy_from_slice(&[a, b, c]);
    packet[4..8].copy_from_slice(&value.to_le_bytes());
    packet
}

impl CremaCore {
    /// A core that already read the machine `model` (MachineModel MMR) — the
    /// state every upload test starts from, since an upload waits for it.
    #[cfg(test)]
    pub(crate) fn new_with_model(model: u32) -> CremaCore {
        let mut core = CremaCore::new();
        core.de1_machine_model = Some(model);
        core
    }

    /// [`new_with_model`](Self::new_with_model) on a machine that takes app
    /// starts: `GhcInfo` read as 0 (no GHC), the start policy `AppStart`.
    #[cfg(test)]
    pub(crate) fn new_app_start(model: u32) -> CremaCore {
        let mut core = CremaCore::new_with_model(model);
        core.de1_ghc_info = Some(0);
        core
    }

    /// Set the cached `GhcInfo` word as if read (`None`: not read yet).
    #[cfg(test)]
    pub(crate) fn set_ghc_info_for_test(&mut self, ghc_info: Option<u32>) {
        self.de1_ghc_info = ghc_info;
    }

    /// Create a core in the idle state.
    pub fn new() -> CremaCore {
        CremaCore {
            user_session: UserSession::default(),
            monitor: ShotMonitor::new(),
            water: WaterMonitor::new(),
            steam: SteamMonitor::new(),
            steam_hotwater_settings: None,
            link: LinkSession::default(),
            session: None,
            shot_began_unseen: false,
            shot_settings_written: None,
            steam_timeout_on_de1: None,
            idle_settings_pending: VecDeque::new(),
            settings_deferred: None,
            settings_landed: None,
            water_limit: water_limit::WaterLimit::default(),
            water_follow: water_follow::WaterFollow::default(),
            scale_trail: scale_trail::ScaleTrail::default(),
            timeout_in_doubt: false,
            steam_time_waits: None,
            foreign_restore_used: false,
            last_hot_water_target: None,
            steam_eco_temp: de1_domain::STEAM_ECO_TEMPERATURE_C,
            last_state: None,
            shot_started: None,
            flow_started: None,
            sample_flow_at: None,
            sample_flow_run: None,
            hidden_pour: de1_domain::flow_weight::HiddenPour::default(),
            flow_began_on_unknown: false,
            limit_from_ml: 0.0,
            scale: scale_slot::ScaleSlot::default(),
            dose_scale: scale_slot::ScaleSlot::default(),
            dose_follow: dose_follow::DoseFollow::default(),
            picked_brew: None,
            recipe_picked: None,
            picked_shot: None,
            picked_shot_saved: None,
            containers: Vec::new(),
            container_last_used: std::collections::HashMap::new(),
            vessel_cup: vessel::VesselSlot::new(de1_domain::ScaleRole::Cup),
            vessel_dose: vessel::VesselSlot::new(de1_domain::ScaleRole::Dose),
            cup_tare_landed_now: false,
            vessel_cup_shot: false,
            dose_tare_sent_at: None,
            cup_offer: de1_domain::CupDoseOffer::default(),
            weight_chip: de1_domain::WeightChip::default(),
            dose_buttons: scale_buttons::ScaleButtons::default(),
            shot_dose: None,
            wall_offset_ms: None,
            grinder: grinder::GrinderSlot::default(),
            flow: FlowEstimator::new(FlowAlgorithm::default()),
            weight_gate: WeightSpikeGate::new(),
            tare_gate: None,
            tare_fallback_sent: false,
            tare_fallback_wait_ended: None,
            tare_watch: None,
            timer_check: None,
            timer_reset_held: false,
            timer_switch: None,
            timer_start_sent: false,
            last_device_timer_ms: None,
            tare_unlanded: false,
            water_pour: None,
            slow_recovery: SlowRecovery::default(),
            tare_ref_ml: 0.0,
            tare_last_g: None,
            accepted_dispensed_ml: None,
            outage_check: None,
            last_frame: None,
            stop_for_current: false,
            carried_user_stop: false,
            flow_proof: 0,
            flush_timeout: None,
            reported_stop_targets: None,
            stop_triggered_this_shot: false,
            flow_weight: None,
            blind_bound: None,
            no_scale_bound: None,
            estimate_kept_g: None,
            flow_weight_model_shots: None,
            flow_leg_latched: false,
            auto_stop: None,
            flow_cal: flow_calibration::FlowCal::default(),
            warmup: warmup::WarmupTracker::default(),
            steam_milk: steam_milk::SteamFromMilk::default(),
            milk_probe: milk_probe::MilkProbe::default(),
            shot_cup: None,
            cup_normalized_away: None,
            cup_ended_at: None,
            cup_ended_step: None,
            untared_cup_tripped: false,
            pre_gate_gap: false,
            saw_zero_offset_g: 0.0,
            untared_settle: None,
            gate_since: None,
            last_sample_at: None,
            quiet_flow: None,
            scale_returning: false,
            users_zero_pending: false,
            stop_retried_this_shot: false,
            untared_window_reopened: false,
            last_scale_estimate: None,
            profile_upload: None,
            last_active_profile_title: None,
            profile_sync: profile_sync::ProfileSync::default(),
            request_guard: machine_requests::RequestGuard::default(),
            starter: shot_start::ShotStarter::default(),
            scale_buttons: scale_buttons::ScaleButtons::default(),
            next_upload_id: 1,
            parked_upload: None,
            pending_cup_warmer_c: None,
            end_of_shot_clear_pending: false,
            step_weight: StepWeightExit::default(),
            first_step: first_step::FirstStep::default(),
            held_activation: None,
            active_beverage_type: BeverageType::default(),
            last_profile_header: None,
            volume_integrator: VolumeIntegrator::new(),
            line_freq_detector: LineFreqDetector::new(),
            line_freq_override: None,
            shot_metrics: ShotMetricsAccumulator::default(),
            post_shot_settle: None,
            target_hold: None,
            shot_dose_lock: None,
            shot_as_run: None,
            shot_selections_at_start: None,
            shot_grinder_observed: None,
            shot_grind_ended_at: None,
            pending_grind_ended_at: None,
            shot_stop_reason: None,
            shot_stopped_by_user: false,
            shot_stop_target_g: None,
            shot_step_skips: Vec::new(),
            pending_shot: None,
            recipe_shot_claim: None,
            recipe_shot_binding: None,
            recipe_pour_binding: None,
            recipe_flow_request: false,
            recipe_rowless_claim: None,
            recipe_steam_began: None,
            pending_recipe_handoffs: VecDeque::new(),
            recipe_capture_seq: 0,
            capture_owner: CaptureOwner::Ordinary,
            recipe_write_behind: None,
            recipe_refused_said: None,
            #[cfg(test)]
            recipe_shot_mint: de1_domain::new_shot_id,
            capture: CaptureRecorder::default(),
            weight_unit_pref: WeightUnit::default(),
            read_only: false,
            #[cfg(test)]
            firmware_lock_override: false,
            #[cfg(test)]
            follow_water_override: false,
            firmware_flash: None,
            tank_level: TankLevelSmoother::new(),
            low_water: LowWaterMonitor::default(),
            de1_firmware_build: None,
            no_ac_since: None,
            reported_machine_error: None,
            unknown_substates_reported: BTreeSet::new(),
            scale_timer_stopped_for_drop: false,
            auto_tare_pending: false,
            pre_flow_unwatched: false,
            preheat_anomaly_at: None,
            preheat_link_lost: false,
            auto_tare_window: TareSettleWindow::new(),
            last_auto_tare: None,
            tare_observed: false,
            last_raw_weight: None,
            pre_shot_zero_offset_g: 0.0,
            maintenance_steam_off: false,
            de1_ghc_info: None,
            ghc_read: ghc_read::GhcRead::default(),
            clock: Duration::ZERO,
            maintenance: None,
            descale: de1_domain::DescaleTracker::default(),
            descale_boiler: de1_domain::DescaleBoilerTracker::default(),
            descale_boiler_told: de1_domain::DescaleBoiler::Unknown,
            tank_temp_threshold_c: None,
            usb_charging: de1_domain::UsbChargingMode::AlwaysOn,
            usb_discharging: false,
            de1_machine_model: None,
            state_before_model: None,
            idle_sleep: de1_domain::idle_sleep::IdleSleepPolicy::new(),
            schedule: de1_domain::wake_schedule::MachineSchedule::default(),
            schedule_runner: de1_domain::wake_schedule::ScheduleRunner::default(),
            power_intent: None,
            power_seq: 0,
            power_flight: None,
            power_ends: std::collections::VecDeque::new(),
            power_auth: crate::power::PowerAuthority::default(),
            de1_link_id: None,
            schedule_hold: false,
            bengle_found_awake: false,
            bengle_schedule: crate::schedule::BengleScheduleSync::default(),
        }
    }

    /// The effective AC mains frequency the volume integrator will use.
    /// Returns the user override if set, else the auto-detector's locked
    /// value (if any), else `None` — in which case the integrator falls
    /// back to host-clock `dt` (BLE-jitter contaminated, ~5% volume drift).
    pub fn line_frequency_hz(&self) -> Option<f32> {
        self.line_freq_override
            .or(self.line_freq_detector.locked_hz())
    }

    /// Pin the AC mains frequency. `Some(50.0)` / `Some(60.0)` overrides
    /// the auto-detector; `None` returns to auto. Persisting the setting
    /// is the shell's job — pass `Some(hz)` on `loadCore()` once read from
    /// localStorage, or here when the user changes it in Settings.
    pub fn set_line_frequency_override(&mut self, hz: Option<f32>) {
        self.line_freq_override = hz;
    }

    /// Whether a firmware flash is currently locking out other writes: `true`
    /// from the flash's Sleep request until the DE1's verify verdict
    /// ([`FirmwareFlash::locks_writes`]), `false` everywhere else.
    ///
    /// Every setter refuses through
    /// [`refuse_if_firmware_locked`](Self::refuse_if_firmware_locked) with an
    /// [`Event::FirmwareLockoutHit`], and every other output path drops its
    /// commands ([`gate_read_only`](Self::gate_read_only)) — a stray 4-byte MMR
    /// write interleaved with the 16-byte firmware chunks on the same
    /// characteristic would corrupt the flash (decaid `firmware_mmr_gate.dart`,
    /// Decenza `de1device.cpp:2091-2124`). Read-only methods bypass the check
    /// because they cannot disturb an in-flight upload.
    pub fn firmware_locks_writes(&self) -> bool {
        // Test-only override lets unit tests exercise the per-setter lockout
        // attribution without driving a whole flash.
        #[cfg(test)]
        if self.firmware_lock_override {
            return true;
        }
        self.firmware_flash
            .as_ref()
            .is_some_and(FirmwareFlash::locks_writes)
    }

    /// If [`firmware_locks_writes`](Self::firmware_locks_writes) is `true`,
    /// build a [`CoreOutput`] carrying one [`Event::FirmwareLockoutHit`] named
    /// after `method` and return it; otherwise return `None`.
    ///
    /// The intended use is:
    ///
    /// ```ignore
    /// pub fn set_refill_threshold(&self, mm: f32) -> CoreOutput {
    ///     if let Some(out) = self.refuse_if_firmware_locked("set_refill_threshold") {
    ///         return out;
    ///     }
    ///     // …normal write…
    /// }
    /// ```
    fn refuse_if_firmware_locked(&self, method: &str) -> Option<CoreOutput> {
        if self.firmware_locks_writes() {
            let mut out = CoreOutput::default();
            out.events.push(Event::FirmwareLockoutHit {
                method: method.to_owned(),
            });
            Some(out)
        } else {
            None
        }
    }

    /// Identify and connect a scale from its BLE advertised name. Returns the
    /// connected scale's display label (`Scale::label`), or `None` if the name
    /// matched no supported scale.
    ///
    /// The shell-supplied `advertised_name` is **not cached** anywhere — the
    /// capture META prelude derives its scale-name field from the first
    /// SCALE_WEIGHT packet's wire signature
    /// ([`Scale::guess_from_first_weight_packet`]), which a replay can do
    /// just as well. Round-trip preserves the canonical scale type, not a
    /// user-customised BLE name.
    /// `discovered_services` are the GATT service UUIDs the shell found on the
    /// connected device (empty is fine — falls back to a name-only match). A
    /// distinctive service identifies the scale even when the advertised name
    /// doesn't (Acaia generation, a rebrand, or mixed-case). See
    /// [`Scale::identify`].
    pub fn connect_scale(
        &mut self,
        advertised_name: &str,
        discovered_services: &[String],
    ) -> Option<String> {
        // Another scale, or this one from another zero.
        self.cancel_water_follow(Some(de1_domain::water_follow::FollowWait::ScaleLost));
        self.scale
            .connect(advertised_name, discovered_services, self.clock);
        self.scale_buttons.scale_changed();
        // A scale arriving in a flowing shot before its gate reads from a
        // zero nothing checked: the shot is blind (#753 step 2).
        if self.scale.codec.is_some() {
            self.blind_before_gate(Blocked::ScaleDisturbed);
        }
        self.retire_scale_checks();
        // A scale arriving MID-SHOT was never tared for this shot — reopen
        // the untared-cup window so its first reading is sanity-checked
        // before the re-armed weight leg can fire (review #29). One returning
        // to a cup the session already trusted is the returning check's,
        // unless a software zero is in force: the new link may read from
        // another zero, which the returning check's band can let through
        // (#705), so the first reading decides that too.
        if self.scale.codec.is_some()
            && self.shot_started.is_some()
            && (self.session.and_then(|s| s.baseline.last()).is_none()
                || self.saw_zero_offset_g != 0.0)
        {
            self.untared_window_reopened = true;
        }
        // A scale arriving mid-shot unlocks the SAW leg of an already-armed
        // AutoStop (issue #15 — the arm-once guard otherwise baked
        // `weight: None` in for the whole shot).
        self.refresh_auto_stop_targets();
        self.scale
            .codec
            .as_ref()
            .map(|scale| scale.label().to_owned())
    }

    /// Disconnect the scale: drop the identified codec and reset every
    /// scale-derived runtime reading back to the fresh state [`CremaCore::new`]
    /// seeds (the stream smoother, the last weight / estimate, the
    /// stale-watchdog flag, the one-shot connect-time query latch, and the
    /// scale-derived peaks, unless a shot still owes them to its
    /// `ShotCompleted`). User prefs (auto-tare, stop-on-weight) and the
    /// shot / profile config are intentionally NOT touched — only the live
    /// scale connection + its readings.
    ///
    /// The shell calls this when the scale's BLE link drops, so a reconnect
    /// starts clean and a vanished scale can't leave a ghost weight on the next
    /// `Telemetry`. (The De1 sibling drops the whole machine link via
    /// [`reset`](Self::reset); this is the narrower scale-only equivalent —
    /// AND4 — and benefits every shell.)
    pub fn disconnect_scale(&mut self) {
        self.cancel_water_follow(Some(de1_domain::water_follow::FollowWait::ScaleLost));
        // A scale leaving a flowing shot before its gate, however soon it's
        // back, ends the weight stop for the session (#753 step 2): a quick
        // reconnect may read from another zero (#705).
        self.blind_before_gate(Blocked::ScaleLost);
        // In preheat, after the zero was known on this link: the new link
        // may read from another zero, and the shot is blind at first flow
        // (X30). With auto-tare off the settle path judges it, as before.
        if self.user_session.auto_tare
            && !self.read_only
            && self.watching_preheat()
            && self.scale.codec.is_some()
        {
            self.preheat_link_lost = true;
        }
        self.scale.disconnect();
        // The weight leg keeps its history across a relink, but tells the
        // scale's pace again from the new link's readings (#1166).
        if let Some(flow_stop) = self.auto_stop.as_mut() {
            flow_stop.stop.scale_relinked();
        }
        // No readings, no vessel (#669): the shell knows the scale went.
        let _ = self.vessel_cup_link_lost();
        self.cup_offer.relinked();
        self.scale_buttons.scale_changed();
        self.retire_scale_checks();
        self.flow = FlowEstimator::new(FlowAlgorithm::default());
        self.last_scale_estimate = None;
        // The shot's yield survives a scale drop until `ShotCompleted` (#320):
        // while a session is open or a drip settle is pending, the readings
        // so far are the shot's, and the settle finalizes on its deadline.
        // The next shot's start clears them.
        if !self.shot_metrics_open() {
            self.shot_metrics.reset_scale();
        }
        // The untared-cup guard's latches describe THIS scale's readings —
        // a different scale (or the same one re-taring on reconnect) must
        // start clean (review #26). Mid-session they stay until it closes,
        // so a scale returning to a virtual-zero shot nets the same and the
        // returning check compares like with like (§3.5), and through the
        // drip settle, whose readings are still the shot's.
        if self.session.is_none() && self.post_shot_settle.is_none() {
            self.untared_cup_tripped = false;
            self.saw_zero_offset_g = 0.0;
        }
        // A settle in flight held its readings back from the step detector,
        // so the detector's last reading is the one that opened the settle,
        // a level the cup may have left: the new link isn't judged against it
        // (#717). With no settle, the detector's last reading is the cup's,
        // and judging the new link's first reading against it is what catches
        // a stale zero in preheat (#715) and a load set down across the gap
        // (#711).
        if self.untared_settle.take().is_some() {
            self.weight_gate.reset();
        }
        // A scale vanishing mid-shot drops the SAW leg of an armed AutoStop
        // (its weight stream is gone; volume / max-time keep the shot bounded).
        self.refresh_auto_stop_targets();
    }

    /// The cup scale's link dropped and the shell is getting it back without
    /// identifying it again (web). Call it before the next link's readings:
    /// what was sent on the lost link, or goes out before
    /// [`scale_link_ready`](Self::scale_link_ready), gets no fallback tare and
    /// no timer restart (X82). A shell that clears the slot calls
    /// [`disconnect_scale`](Self::disconnect_scale) instead, which does the
    /// same.
    pub fn scale_link_lost(&mut self) {
        self.cancel_water_follow(Some(de1_domain::water_follow::FollowWait::ScaleLost));
        self.retire_scale_checks();
        self.scale.link_lost();
    }

    /// The cup scale's link dropped, for a shell that connects the scale anew
    /// ([`connect_scale`](Self::connect_scale)) once it is back (Android): it
    /// ends the water after a shot (#864) at once, however soon that is.
    /// Nothing else changes until then.
    pub fn scale_link_lost_for_water(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.cancel_water_follow(Some(de1_domain::water_follow::FollowWait::ScaleLost));
        self.tell_water_follow(&mut out);
        out
    }

    /// The shell can write to the cup scale again after
    /// [`scale_link_lost`](Self::scale_link_lost). Its readings can come
    /// earlier, and say nothing about writes.
    pub fn scale_link_ready(&mut self) {
        self.scale.link_down = false;
    }

    /// [`scale_link_lost`](Self::scale_link_lost) for the dose scale, which
    /// has no fallback tare or timer check. Its settings are asked for again
    /// on the next link, once [`dose_scale_link_ready`](Self::dose_scale_link_ready).
    pub fn dose_scale_link_lost(&mut self) {
        self.dose_scale.link_lost();
        self.dose_follow.trail.link_lost();
        self.dose_scale.config_queried = false;
        self.dose_follow.avoid_auto.new_link();
    }

    /// The shell can write to the dose scale (again) after
    /// [`dose_scale_link_lost`](Self::dose_scale_link_lost).
    pub fn dose_scale_link_ready(&mut self) {
        self.dose_scale.link_down = false;
    }

    /// A command belongs to the link it was sent on (X82): drop what waited
    /// for an answer on the one that went. An automatic tare's wait stays, so
    /// its zero stays unknown until a reading shows it, but with its fallback
    /// spent.
    fn retire_scale_checks(&mut self) {
        self.tare_fallback_sent |= self.tare_gate.is_some();
        self.tare_watch = None;
        self.timer_check = None;
        self.timer_reset_held = false;
        if let Some(switch) = &mut self.timer_switch {
            switch.link_lost();
        }
        self.last_device_timer_ms = None;
        self.trail_link_lost();
    }

    /// What the connected scale can do beyond reporting a bare weight — see
    /// [`ScaleCapabilities`]. `None` when no scale is connected.
    ///
    /// The shell reads this to drive capability-gated configuration UI: Crema
    /// is capability-driven, never device-driven, so the shell never branches
    /// on the concrete scale model.
    pub fn scale_capabilities(&self) -> Option<ScaleCapabilities> {
        self.scale.codec.as_ref().map(Scale::capabilities)
    }

    /// The connected scale's BLE service and characteristic UUIDs — see
    /// [`ScaleUuids`]. `None` when no scale is connected.
    ///
    /// The web shell reads this to know which Web Bluetooth characteristics
    /// to subscribe to for weight notifications and command writes.
    pub fn scale_uuids(&self) -> Option<ScaleUuids> {
        self.scale.codec.as_ref().map(Scale::uuids)
    }

    /// Enable or disable auto-tare on shot start (default `true`). The
    /// connected scale is tared on `ShotEvent::Started` only when this
    /// flag is `true` *and* a scale is connected. Consulted regardless of
    /// who initiated the shot (Crema-tap or GHC-tap on the machine).
    pub fn set_auto_tare(&mut self, enabled: bool) {
        self.user_session.auto_tare = enabled;
    }

    /// Enable or disable stop-at-weight (default `true`). When `false`,
    /// SAW never arms even if a target weight is configured. Volume and
    /// max-time stops remain independent.
    pub fn set_stop_on_weight(&mut self, enabled: bool) {
        self.user_session.stop_on_weight = enabled;
        self.refresh_auto_stop_targets();
    }

    /// Per-shot kill switch for the weight target — when `true`, the
    /// orchestrator skips weight-based auto-stop arming this shot even
    /// if a target is configured. Independent of
    /// [`set_stop_on_weight`](Self::set_stop_on_weight) (the user's
    /// persistent pref); either flag suppresses arming. The shell flips
    /// this when the user toggles the QC yield dot OFF, and resets to
    /// `false` on every active-profile change.
    pub fn set_weight_target_disabled(&mut self, disabled: bool) {
        self.user_session.weight_target_disabled = disabled;
        self.refresh_auto_stop_targets();
    }

    /// Opt-in: arm the profile's volume limit (SAV) even while a scale is
    /// registered — for users who want BOTH caps racing. Default `false`:
    /// volume is a no-scale fallback only (see
    /// [`effective_stop_targets`](Self::effective_stop_targets)). The
    /// firmware-side tail stop stays disarmed either way —
    /// [`upload_profile`](Self::upload_profile) always writes 0.
    pub fn set_volume_stop_with_scale(&mut self, enabled: bool) {
        self.user_session.volume_stop_with_scale = enabled;
        self.refresh_auto_stop_targets();
    }

    /// Opt-in: with no scale connected, stop at the weight target on the cup
    /// weight estimated from the DE1's flow. Default `false`. The volume
    /// limit then follows the with-a-scale rule
    /// ([`set_volume_stop_with_scale`](Self::set_volume_stop_with_scale)).
    pub fn set_flow_estimate_stop(&mut self, enabled: bool) {
        self.user_session.flow_estimate_stop = enabled;
        self.refresh_auto_stop_targets();
    }

    /// The mode with a timer a shot switches each kind of scale to when it
    /// starts in one without (`CommonSettings::scale_timer_modes`, #1513).
    /// Default none. The next shot's start reads it.
    pub fn set_scale_timer_modes(&mut self, modes: Vec<ScaleTimerMode>) {
        self.user_session.scale_timer_modes = modes;
    }

    /// [`set_scale_timer_modes`](Self::set_scale_timer_modes) from a JSON
    /// array of `ScaleTimerMode`, for the bridges.
    ///
    /// # Errors
    ///
    /// A message when the JSON doesn't parse; the modes are left as they were.
    pub fn set_scale_timer_modes_json(&mut self, json: &str) -> Result<(), String> {
        let modes =
            serde_json::from_str(json).map_err(|e| format!("scale timer modes JSON: {e}"))?;
        self.set_scale_timer_modes(modes);
        Ok(())
    }

    /// The running shot's flow-estimated cup weight, grams, as the stop leg
    /// reads it: the shot was seen from its start and has an estimator.
    fn flow_estimate_for_stop_g(&self) -> Option<f32> {
        if self.shot_started.is_none() || self.shot_began_unseen {
            return None;
        }
        self.flow_weight.map(|e| e.cup_g())
    }

    /// The running shot's flow-estimated cup weight, grams, as shown and
    /// recorded: also only while no scale speaks for the cup.
    fn flow_estimate_g(&self) -> Option<f32> {
        self.flow_estimate_for_stop_g()
            .filter(|_| self.last_scale_estimate.is_none())
    }

    /// Whether this shot (or, between shots, the next one) can be estimated:
    /// during a shot, it has an estimator; before one, the desired profile is
    /// an espresso one with a dose. The flow-estimate leg is live only then,
    /// so it never takes the volume limit away from a shot it can't stop.
    fn flow_estimate_producible(&self) -> bool {
        if self.shot_started.is_some() {
            return self.flow_estimate_for_stop_g().is_some();
        }
        estimates_cup_weight(self.active_beverage_type)
            && self.shot_dose_g().is_some_and(|d| d.is_finite() && d > 0.0)
    }

    /// Clear the running scale-derived peaks (peak weight + final
    /// weight) without disturbing pressure / temperature peaks. The
    /// Scale page's "Reset peak" button calls this when the user wants
    /// a fresh measurement window — e.g. between dose-in and brew.
    pub fn reset_scale_peaks(&mut self) {
        self.shot_metrics.reset_scale();
    }

    /// Set the global maximum shot duration, in seconds. `None` = no max.
    /// Defensive `<= 0 → None`. The legacy app default is 60 s.
    pub fn set_max_shot_duration(&mut self, seconds: Option<f32>) {
        self.user_session.max_shot_duration = seconds.filter(|s| s.is_finite() && *s > 0.0);
        self.refresh_auto_stop_targets();
    }

    /// The learned SAW drip model as a JSON blob — the shell persists it
    /// beside its other stores and re-seeds it at startup via
    /// [`load_saw_model_json`](Self::load_saw_model_json).
    pub fn saw_model_json(&self) -> String {
        serde_json::to_string(&self.user_session.saw_model).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Seed the learned SAW drip model from its persisted blob (`None` when
    /// the shell has nothing stored) and report what was found. A blob that
    /// fails to parse starts the model fresh and comes back as
    /// [`SawModelLoad::Corrupt`] carrying the raw text, so the shell can
    /// quarantine it before the next save overwrites the store (Decenza
    /// 95146a0c) — see [`SawLearningModel::load_json`]. Never fails: a
    /// corrupt store must never take the shot path down.
    pub fn load_saw_model_json(&mut self, json: Option<&str>) -> SawModelLoad {
        let (model, outcome) = SawLearningModel::load_json(json);
        self.user_session.saw_model = model;
        outcome
    }

    /// The learned warm-ups (#671) as a JSON blob, per machine: the shell
    /// persists it device-locally (never in a backup) after each
    /// [`Event::WarmupModelChanged`] and re-seeds it at startup via
    /// [`load_warmup_model_json`](Self::load_warmup_model_json).
    pub fn warmup_model_json(&self) -> String {
        self.warmup.model_json()
    }

    /// Seed the learned warm-ups from their persisted blob (`None` when the
    /// shell has nothing stored). An unparsable or unknown-version blob loads
    /// empty: the next warm-up starts it again.
    pub fn load_warmup_model_json(&mut self, json: Option<&str>) {
        self.warmup.load_model_json(json);
    }

    /// The time to ready last emitted ([`Event::TimeToReady`]): what a hub
    /// puts in its config snapshot for its remotes.
    pub fn time_to_ready(&self) -> de1_domain::TimeToReadyView {
        self.warmup.view().clone()
    }

    /// The espresso weight target (`DESIGN.md` §3.10): the Quick Controls
    /// yield when it is set, else the profile's `yield_out`, of the profile the
    /// targets come from ([`target_source`](Self::target_source): a running
    /// shot's own while another is picked). A yield of 0 is no target.
    ///
    /// Does not consider `stop_on_weight`, the dot or the scale — that's
    /// [`weight_intent`](Self::weight_intent) and
    /// [`effective_stop_targets`](Self::effective_stop_targets).
    fn effective_target_weight(&self) -> Option<f32> {
        let (profile, qc) = self.target_source()?;
        target_yield(profile, qc, self.shot_dose_lock)
    }

    /// The desired profile's target yield: the hot-water ratio's basis, for
    /// the next pour, so a pick mid-shot moves it at once.
    pub(crate) fn desired_target_yield(&self) -> Option<f32> {
        let (profile, qc) = self.profile_sync.desired_profile()?;
        target_yield(profile, qc, None)
    }

    /// The desired profile's volume limit (SAV), ml. 0 is no limit.
    fn profile_volume_limit(&self) -> Option<f32> {
        let (profile, _) = self.target_source()?;
        Some(f32::from(profile.max_total_volume_ml)).filter(|ml| *ml > 0.0)
    }

    /// Compose the [`StopTargets`] that should arm the [`AutoStop`] on the
    /// next shot's first flowing phase. Returns `None` when none of the
    /// three stop modes resolve to an active target.
    ///
    /// SAW is additionally gated on `stop_on_weight && scale.is_some()`;
    /// SAV and max-time are independent of the scale.
    /// A weight or volume stop is set for the shot (#864).
    pub(crate) fn follow_stop_is_set(&self) -> bool {
        self.weight_intent().is_some() || self.profile_volume_limit().is_some()
    }

    fn effective_stop_targets(&self) -> Option<StopTargets> {
        self.resolved_legs().targets()
    }

    /// The weight target the user asked for: set, on, and not dotted off.
    fn weight_intent(&self) -> Option<f32> {
        if self.user_session.stop_on_weight && !self.user_session.weight_target_disabled {
            self.effective_target_weight()
        } else {
            None
        }
    }

    /// The espresso legs and why weight is off, from the intent and the
    /// weight's authority (`de1_domain::stop::resolve_legs`).
    fn resolved_legs(&self) -> ResolvedLegs {
        let intent = StopIntent {
            weight: self.weight_intent(),
            volume_limit: self.profile_volume_limit(),
            max_time: self.user_session.max_shot_duration,
            volume_stop_with_scale: self.user_session.volume_stop_with_scale,
            limit_from_ml: self.limit_from_ml,
            flow_estimate: self.user_session.flow_estimate_stop && self.flow_estimate_producible(),
            flow_estimate_latched: self.flow_leg_latched,
            blind_bound: self.blind_bound,
            // Locked at the shot's start, as the blind bound is; between
            // shots, what the next one would take.
            no_scale_bound: if self.shot_started.is_some() {
                self.no_scale_bound
            } else {
                self.shot_dose_g()
                    .and_then(de1_domain::retention_fit::no_scale_default_bound)
            },
            estimate_kept_g: self.estimate_kept_g,
        };
        let refused = self
            .session
            .filter(|s| s.mode == ActiveMode::Espresso)
            .and_then(|s| s.weight_refused());
        resolve_legs(
            intent,
            LegContext {
                authority: self.espresso_authority(),
                scale_gone: self.scale_link().is_gone(),
                refused,
            },
        )
    }

    /// The scale link at the core's clock.
    pub(crate) fn scale_link(&self) -> ScaleLink {
        self.scale.link(self.clock, self.scale_dormant())
    }

    /// A Half Decent Scale in SoftSleep, or a scale turned off with the DE1:
    /// silent by design. Not while water
    /// flows: a wake is due at state entry, and a lost one must reach the
    /// dead timeout and the backstop like any silent scale.
    fn scale_dormant(&self) -> bool {
        self.scale.dormant() && !self.flow_running()
    }

    /// The shot's metrics are still owed to a `ShotCompleted`: a session or
    /// shot is open, or its drip settle is pending.
    fn shot_metrics_open(&self) -> bool {
        self.session.is_some() || self.shot_started.is_some() || self.post_shot_settle.is_some()
    }

    /// Whether a user Disconnect should ask first (#320): the machine is
    /// pouring a session this core drives, and Crema's stops for it need the
    /// link. A mirror's stops are the hub's, so a mirror never asks. Both
    /// shells read this before a user Disconnect, so the rule lives here.
    pub fn disconnect_needs_confirm(&self) -> bool {
        !self.read_only && self.flow_running()
    }

    /// A session is open past its pre-flow substates.
    fn flow_running(&self) -> bool {
        self.session.is_some()
            && self
                .last_state
                .is_some_and(|info| !is_pre_flow(info.substate))
    }

    /// What the weight may do for a session in `mode`: its own if one is
    /// open, else what a new one would start with. A mirror that joined
    /// mid-pour follows the hub, which saw the start.
    fn authority_for(&self, mode: ActiveMode, flowing: bool) -> WeightAuthority {
        let link = self.scale_link();
        match self.session.filter(|s| s.mode == mode) {
            Some(session) => {
                let baseline = if self.read_only && session.observed == Observed::Unseen {
                    Baseline::Tared
                } else {
                    session.baseline
                };
                weight_authority(baseline, link, flowing)
            }
            None => prospective_authority(link),
        }
    }

    /// The espresso session's weight authority.
    fn espresso_authority(&self) -> WeightAuthority {
        self.authority_for(ActiveMode::Espresso, self.flow_started.is_some())
    }

    /// The hot-water session's weight authority.
    fn hot_water_authority(&self) -> WeightAuthority {
        let flowing = self
            .last_state
            .is_some_and(|info| !is_pre_flow(info.substate));
        self.authority_for(ActiveMode::HotWater, flowing)
    }

    /// Run the scale watchdog at `now`: [`Event::ScaleStale`] once per stale
    /// episode, [`Event::ScaleLinkDead`] once until a reading arrives. On
    /// every DE1 sample as well as the tick, so a hidden tab still notices.
    fn poll_scale_watch(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.scale.codec.is_none() {
            return;
        }
        let events = self.scale.watch.poll(now, self.scale_dormant());
        // A scale gone quiet in a flowing shot before its gate ends the
        // weight stop for the session, now rather than at its return
        // (#753 step 2): the backstop and the water leg are live at once.
        let link = self.scale.watch.link(now, self.scale_dormant());
        if de1_domain::scale_trust::shows_pre_gate_gap(link, now) {
            self.blind_before_gate(Blocked::ScaleLost);
        }
        if events.stale {
            out.events.push(Event::ScaleStale);
        }
        if events.dead {
            out.events.push(Event::ScaleLinkDead {
                reason: ScaleLinkDeadReason::Silent,
            });
        }
    }

    /// When a session's scale link turns dead if no reading comes first: a
    /// tick then changes the legs (#706). Ticks come once a second, and with
    /// no DE1 samples arriving nothing else judges the link, so a scale
    /// connected silent mid-flow would leave the shot with no leg and no
    /// reason for up to a second past [`DEAD_AFTER`](de1_domain::scale_trust::DEAD_AFTER).
    /// Only while the link is silent or stale: a live one's deadline moves
    /// on every reading.
    pub(crate) fn scale_dead_deadline(&self) -> Option<Duration> {
        self.session?;
        let dormant = self.scale_dormant();
        match self.scale.watch.link(self.clock, dormant) {
            ScaleLink::Silent { .. } | ScaleLink::Stale { .. } | ScaleLink::TooSlow { .. } => self
                .scale
                .watch
                .dead_at(dormant)
                .filter(|&at| at > self.clock),
            _ => None,
        }
    }

    /// The standard DE1 profiles Crema ships built in, as a JSON array string.
    ///
    /// Every profile is a [`Profile`](de1_domain::Profile) (already serde),
    /// imported once from the verbatim-vendored legacy `*.tcl` files; see
    /// [`de1_domain::builtin_profiles`]. The shell parses the JSON into its own
    /// profile type, consistent with the rest of the JSON-string FFI surface.
    ///
    /// This is a pure read of compile-time data: it touches no machine session
    /// state, so it does not return a [`CoreOutput`]. Serialization of a
    /// `Vec<Profile>` is plain data and infallible in practice.
    pub fn builtin_profiles_json(&self) -> String {
        serde_json::to_string(de1_domain::builtin_profiles())
            .expect("built-in profiles are plain data and always serialize")
    }

    /// Whether the app may start a flow on this DE1 — de1app's
    /// `ghc_required` over the cached `GhcInfo` word
    /// ([`de1_domain::start_policy`]): [`StartPolicy::Unknown`](de1_domain::StartPolicy::Unknown)
    /// until the read lands (and again after a [`reset`](Self::reset)),
    /// which fails closed. [`Event::StartPolicyChanged`] reports it.
    #[must_use]
    pub fn start_policy(&self) -> de1_domain::StartPolicy {
        de1_domain::start_policy(self.de1_ghc_info)
    }

    /// The DE1's `GhcInfo` has been read on this core.
    pub(crate) fn ghc_info_read(&self) -> bool {
        self.de1_ghc_info.is_some()
    }

    /// Build a [`Command`] that asks the DE1 to enter `state` — e.g.
    /// [`MachineState::Espresso`] to start a shot, [`MachineState::Idle`] to
    /// stop whatever runs. A Wake is [`request_wake`](Self::request_wake),
    /// never this Idle, which would stop a DE1 that has woken since (#1301).
    ///
    /// Flow-mode starts (Espresso / Steam / HotWater / HotWaterRinse) get an
    /// `Idle` bounce first when the machine isn't known to be Idle — the
    /// firmware accepts flow-state requests reliably only from Idle (de1app
    /// `go_idle_before_all_operations`, Decenza `startEspresso`). Plain Idle /
    /// Sleep requests stay a single write.
    ///
    /// No `GhcMode` (MMR `0x803820`) write precedes a start. de1app's
    /// `start_espresso` / `start_steam` / `start_water` / `start_flush` send
    /// only the state request and nothing calls its `set_ghc_mode`; reaprime
    /// never models the register; pyDE1 keeps it out of its writable set as
    /// "not fully implemented" and notes that touching it froze firmware ≤ 1260.
    /// Decenza's per-start write was an experiment while debugging a machine
    /// that refused app starts (`docs/headless-mode-investigation.md`), and its
    /// log shows the machine still refused afterwards. A GHC-required machine
    /// refuses app starts by design (UL compliance; de1app shows READY, not
    /// START), so the write could only ever defeat that control or do nothing.
    ///
    /// An Espresso request while the machine already reports Espresso is
    /// ignored (no command): the bounce would write Idle, which stops the
    /// running shot, then Espresso, which restarts it on a spent puck. Only a
    /// duplicate start can send it (a second start sequence, a relay retry;
    /// cohort review 2026-10-29, 05 F2), and dropping it is the safe failure:
    /// a start that really was wanted is one more tap. reaprime sends a plain
    /// state write and never bounces; de1app bounces only with the off-by-default
    /// `go_idle_before_all_operations`; Decenza bounces whatever the state.
    ///
    /// Maintenance requests (Descale / Clean / AirPurge) on firmware that
    /// drops them while cold (< 1356, or unknown) go through the
    /// cold-maintenance workaround instead of a plain write — see
    /// [`maintenance_run`](crate::maintenance_run). Any request also
    /// supersedes a maintenance request still held for preheat.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits one
    /// [`Event::FirmwareLockoutHit`] and no command. A maintenance cycle
    /// (descale, clean, air purge, steam rinse) is refused unless the machine
    /// is in Idle or Sleep ([`Event::MachineRequestRefused`]).
    ///
    /// A flow start (Espresso / Steam / HotWater / HotWaterRinse) goes out
    /// under every [`start_policy`](Self::start_policy), as de1app's do
    /// (#808): on a machine that starts flows only from its group head it
    /// lights the matching button, and the machine waits for the press. On a
    /// sleeping machine it wakes it (#811). A steam, hot water or flush that
    /// goes out but that a known `AppStart` machine doesn't report within
    /// [`FLOW_ENTRY_TIMEOUT`] ends in one [`Event::FlowNotEntered`]; on any
    /// other machine it gets one quiet [`Event::StartHint`] then, and the wait is
    /// [`GROUP_HEAD_PRESS_WAIT`] and ends quietly in
    /// [`Event::GroupHeadNotPressed`].
    ///
    /// Waits out the firmware's profile-download guard: during a profile
    /// upload and for 500 ms after it, the request is held and goes out on a
    /// later tick ([`Event::MachineRequestHeld`], [`Event::WakeAt`]). Idle is
    /// never held. Idle during a flow is [`Command::Stop`]. A read-only mirror
    /// sends nothing. See [`machine_requests`].
    pub fn request_machine_state(&mut self, state: MachineState) -> CoreOutput {
        // The water after a shot (#864): any request ends it. Once it is let
        // out, another start waits for it; a Stop never does.
        if state == MachineState::Idle {
            self.stop_water_follow();
        } else if !state.is_flow_state() {
            self.withdraw_water_follow(Some(de1_domain::water_follow::FollowWait::Missed));
        } else if !self.follow_gives_way() {
            let mut out = CoreOutput::default();
            out.events.push(Event::MachineRequestRefused {
                state,
                reason: MachineRequestRefusal::AlreadyStarting,
            });
            return out;
        }
        self.invalidate_prepared_state();
        if let Some(out) = self.refuse_if_firmware_locked("request_machine_state") {
            return out;
        }
        // A maintenance cycle only from Idle or Sleep (the Run-now gate).
        if let Some(out) = self.refuse_run_now(state) {
            return out;
        }
        // A Sleep (power button, sleep-on-quit) or a wake of a sleeping
        // machine is the user's power intent, which the idle-sleep timer
        // waits on, so it never doubles it, and which this request carries
        // (held behind the upload guard, it dies with the intent); any other
        // request is the user doing something, which no pending sleep
        // outlives.
        let asleep = self
            .last_state
            .is_some_and(|i| matches!(i.state, MachineState::Sleep | MachineState::GoingToSleep));
        let power = if state == MachineState::Sleep {
            self.ask_user_power(crate::power::PowerAction::Sleep)
        } else {
            self.idle_sleep.note_activity();
            if asleep {
                self.ask_user_power(crate::power::PowerAction::Wake)
            } else {
                self.power_attended();
                self.drop_attended_wake();
                None
            }
        };
        let mut out = CoreOutput::default();
        let issued = self.issue_user_request(state, power, &mut out);
        if let Some(id) = power {
            self.power_request_issued(id, issued);
        }
        out
    }

    /// [`request_machine_state`](Self::request_machine_state) past its
    /// gates, carrying power intent `power`: whether it went out
    /// (`Some(true)`), is held (`Some(false)`) or was refused (`None`).
    fn issue_user_request(
        &mut self,
        state: MachineState,
        power: Option<u32>,
        out: &mut CoreOutput,
    ) -> Option<bool> {
        // A start needs a state from this link (`start_refusal`), a raw
        // request too.
        if state == MachineState::Espresso && !self.link.state_seen && !self.read_only {
            out.events.push(Event::MachineRequestRefused {
                state,
                reason: MachineRequestRefusal::MachineStateUnknown,
            });
            return None;
        }
        let current = self.last_state.map(|info| info.state);
        if state == MachineState::Espresso && current == Some(MachineState::Espresso) {
            return None;
        }
        // A user's request — Stop above all — cancels a pending shot start,
        // so a Stop during the sync or the pre-flush never ends in Espresso.
        self.cancel_start(out);
        if state == MachineState::Espresso {
            // Nobody said who asks.
            self.starter.ask(shot_start::StartOrigin::Elsewhere);
        }
        self.supersede_held_maintenance(out);
        if self.begin_cold_maintenance(state, out) {
            // The cold workaround supersedes a request still waiting out the
            // guard.
            self.drop_held_request();
            return Some(true);
        }
        // A Stop with a flow running is the session's: owed until the machine
        // winds down.
        if state == MachineState::Idle && self.session.is_some() && !self.read_only {
            self.drop_held_request();
            self.user_stop(self.clock, out);
            return Some(true);
        }
        self.issue_state_request(state, Initiator::User, power, out)
    }

    /// Build a [`CoreOutput`] whose command reads one DE1 memory-mapped
    /// register.
    ///
    /// MMR is request/reply: the command writes a one-word `ReadFromMMR`
    /// request to [`WriteTarget::De1MmrRequest`]; the DE1 answers with a
    /// notification on the [`Source::De1MmrRead`] characteristic, which
    /// [`handle_mmr_read`](Self::handle_mmr_read) turns into an
    /// [`Event::MmrValue`]. Shaped like
    /// [`query_scale_settings`](Self::query_scale_settings).
    pub fn read_mmr(&self, register: MmrRegister) -> CoreOutput {
        // Reads are requests *written* to the machine/scale: none may cut in
        // while a firmware flash holds the link (decaid's gate blocks MMR
        // reads too, `firmware_mmr_gate.dart`).
        if let Some(out) = self.refuse_if_firmware_locked("read_mmr") {
            return out;
        }
        let mut out = CoreOutput::default();
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1MmrRequest,
            data: mmr::read_request(register.address(), 1).to_vec(),
            token: None,
        });
        out
    }

    /// Build a [`CoreOutput`] whose command reads `target`'s current (in-use)
    /// sensor calibration.
    ///
    /// Request/reply, like [`read_mmr`](Self::read_mmr): the command writes a
    /// [`Calibration`] read request to [`WriteTarget::De1Calibration`]; the
    /// DE1 answers on the [`Source::De1Calibration`] characteristic, decoded
    /// by [`handle_calibration`](Self::handle_calibration) into an
    /// [`Event::Calibration`].
    pub fn read_calibration(&self, target: CalTarget) -> CoreOutput {
        // Reads are requests *written* to the machine/scale: none may cut in
        // while a firmware flash holds the link (decaid's gate blocks MMR
        // reads too, `firmware_mmr_gate.dart`).
        if let Some(out) = self.refuse_if_firmware_locked("read_calibration") {
            return out;
        }
        let mut out = CoreOutput::default();
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1Calibration,
            data: Calibration::read_request(target).encode().to_vec(),
            token: None,
        });
        out
    }

    /// Build a [`CoreOutput`] whose command reads `target`'s factory sensor
    /// calibration — the calibration the machine shipped with, distinct from
    /// the current (in-use) one [`read_calibration`](Self::read_calibration)
    /// returns. The reply is an [`Event::Calibration`] with
    /// [`CalCommand::ReadFactory`](de1_protocol::CalCommand::ReadFactory).
    pub fn read_factory_calibration(&self, target: CalTarget) -> CoreOutput {
        // Reads are requests *written* to the machine/scale: none may cut in
        // while a firmware flash holds the link (decaid's gate blocks MMR
        // reads too, `firmware_mmr_gate.dart`).
        if let Some(out) = self.refuse_if_firmware_locked("read_factory_calibration") {
            return out;
        }
        let mut out = CoreOutput::default();
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1Calibration,
            data: Calibration::read_factory_request(target).encode().to_vec(),
            token: None,
        });
        out
    }

    /// Write a new sensor calibration: the DE1 reported `reported` while
    /// the externally-measured true value was `measured`. The firmware
    /// stores the pair as a `WriteKey 0xCAFEF00D` packet on `cuuid_12`. For
    /// flow and pressure it applies `measured / reported` as a ratio; for
    /// temperature the correction is an offset, `measured − reported` in °C
    /// (pyDE1 `CalTargets`: flow and pressure "ratiometric", temperature
    /// "differential, degrees C"). The caller is expected to follow up with
    /// [`read_calibration`](Self::read_calibration) to surface the value
    /// the DE1 now reports as current.
    ///
    /// Refused — one [`Event::CalibrationRefused`] and no command — unless
    /// the machine is in Sleep or Idle and both values pass
    /// [`calibration_guard::check_values`] (finite, a non-zero reported
    /// value for flow / pressure, inside the sensor's band). See
    /// [`calibration_guard`].
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    pub fn write_calibration(&self, target: CalTarget, reported: f32, measured: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("write_calibration") {
            return out;
        }
        let mut out = CoreOutput::default();
        let verdict = self
            .calibration_state_check()
            .and_then(|()| calibration_guard::check_values(target, reported, measured));
        if let Err(reason) = verdict {
            out.events.push(Event::CalibrationRefused {
                target: Some(target),
                reason,
            });
            return out;
        }
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1Calibration,
            data: Calibration::write(target, reported, measured)
                .encode()
                .to_vec(),
            token: None,
        });
        out
    }

    /// Reset `target` to its factory sensor calibration. Encodes a
    /// `WriteKey 0xCAFEF00D` `ResetToFactory` packet onto `cuuid_12`; the
    /// DE1 immediately starts applying the factory calibration for that
    /// sensor. The caller is expected to follow up with
    /// [`read_calibration`](Self::read_calibration) (and optionally
    /// [`read_factory_calibration`](Self::read_factory_calibration)) to
    /// confirm the in-use value.
    ///
    /// Refused outside Sleep / Idle like a write — one
    /// [`Event::CalibrationRefused`] and no command.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    pub fn reset_calibration_to_factory(&self, target: CalTarget) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("reset_calibration_to_factory") {
            return out;
        }
        let mut out = CoreOutput::default();
        if let Err(reason) = self.calibration_state_check() {
            out.events.push(Event::CalibrationRefused {
                target: Some(target),
                reason,
            });
            return out;
        }
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1Calibration,
            data: Calibration::reset_to_factory(target).encode().to_vec(),
            token: None,
        });
        out
    }

    /// The machine-quiet check a calibration write or reset needs (#631,
    /// review of S11): Sleep or Idle as heard on this link (after a drop the
    /// last state is the old link's, and a write could land on a new link
    /// that is pouring), and no state request, shot start or maintenance
    /// cycle outstanding (a write behind it would land as that flow starts).
    fn calibration_state_check(&self) -> Result<(), CalibrationRefusal> {
        calibration_guard::check_state(
            self.last_state
                .filter(|_| self.link.state_seen)
                .map(|s| s.state),
        )?;
        if self.state_request_outstanding() || self.follow_on_its_way() {
            return Err(CalibrationRefusal::MachineBusy);
        }
        Ok(())
    }

    /// Apply the documented range clamps to a [`ShotSettings`] before it
    /// is written (defense-in-depth: restored, adopted and relayed values
    /// reach here too).
    ///
    /// - `steam_temp_c`: 0 (disabled) or 135–170 °C — values in
    ///   `(0, 135)` are snapped to 0 to match legacy
    ///   `binary.tcl:184-186` (which forces `<135` to 0 so the heater
    ///   isn't held at a useless sub-steam target).
    /// - `hot_water_temp_c`: clamped 0..=100 °C.
    /// - `group_temp_c`: clamped 0..=105 °C — matches legacy
    ///   `vars.tcl:range_check_shot_variables`.
    fn clamp_shot_settings(mut settings: ShotSettings) -> ShotSettings {
        // Steam target: 0 (off) or 135..=170 °C. Match legacy
        // `binary.tcl:184-186`: any value below 135 (the lowest
        // useful steam temperature) is snapped to 0 = "heater off".
        if settings.steam_temp_c > 0.0 && settings.steam_temp_c < 135.0 {
            settings.steam_temp_c = 0.0;
        } else if settings.steam_temp_c > 170.0 {
            settings.steam_temp_c = 170.0;
        }
        // Hot-water temperature: 0..=100 °C (above 100 boils → pressure).
        settings.hot_water_temp_c = settings.hot_water_temp_c.clamp(0.0, 100.0);
        // Espresso group target: 0..=105 °C (TCL range_check_shot_variables).
        settings.group_temp_c = settings.group_temp_c.clamp(0.0, 105.0);
        settings
    }

    /// How long steam has flowed in the open steam session at `now_ms`, ms:
    /// only the `Steaming` and `Pouring` substates count
    /// ([`de1_domain::steam_is_flowing`]), so warm-up, pauses and the puff
    /// hold the clock. `None` with no steam session. Every shell's live steam
    /// clock reads this on its tick.
    #[must_use]
    pub fn steam_steaming_elapsed_ms(&self, now_ms: u64) -> Option<u32> {
        self.steam
            .steaming_elapsed(ms_to_duration(now_ms))
            .map(duration_to_u32_ms)
    }

    /// Enable or disable steam eco mode (the legacy `eco_steam` setting). When
    /// enabled, the steam target drops to the eco temperature after the
    /// machine has been idle for the eco delay; see
    /// [`SteamMonitor`](de1_domain::SteamMonitor). Disabling it while engaged
    /// restores the normal steam target immediately.
    pub fn enable_steam_eco_mode(&mut self, enabled: bool, now_ms: u64) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("enable_steam_eco_mode") {
            return out;
        }
        let now = ms_to_duration(now_ms);
        let mut out = CoreOutput::default();
        for event in self.steam.on_eco_enabled(enabled, now) {
            self.map_steam_event(event, &mut out);
        }
        out
    }

    /// Build a [`Command`] that writes a single DE1 memory-mapped register.
    ///
    /// `register` selects the address; `value` is the raw little-endian word
    /// the register expects, **already scaled** per the register's
    /// documentation (the typed helpers below apply each register's scale
    /// before calling this). `byte_len` should be **4**: every DE1 MMR register
    /// is a 32-bit word, and a sub-word write is silently dropped by firmware
    /// (the GHC-toggle snap-back + the historical FanThreshold/SteamFlow
    /// short-packet bugs — `.scratch/register-audit/AUDIT.md` F1). It sets the
    /// wire `Len` byte of the `WriteToMMR` packet.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    pub fn write_mmr(&mut self, register: MmrRegister, value: u32, byte_len: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("write_mmr") {
            return out;
        }
        // The flow multiplier goes through flow calibration (#674): clamped,
        // idle only, read back.
        if register == MmrRegister::CalibrationFlowMultiplier {
            let (lo, hi) = de1_domain::flow_cal_control::default_range_milli(self.flow_cal_build());
            return self.flow_cal_user_write(value.clamp(lo, hi), None);
        }
        mmr_write_command(register, value, byte_len)
    }

    /// Set the fan-on temperature threshold, in °C (legacy
    /// `set_fan_temperature_threshold`). MMR `0x803808`, 4-byte LE
    /// (one MMR word). reaprime `de1.models.dart:247 fanThreshold`
    /// declares `MmrValueKind.int32` (4 bytes); matched here. The
    /// pre-fix `byte_len=1` was the same class of short-packet bug
    /// fixed for the 8 heater-tweak setters in `9ef8ee5` — fan_threshold
    /// was outside that struct and got missed. Raw °C, no scaling;
    /// high 3 bytes are zero-pad.
    ///
    /// Clamped to 0..=50 °C — matches reaprime `MMRItem.fanThreshold`
    /// (`min: 0, max: 50`); legacy TCL has no clamp.
    pub fn set_fan_threshold(&self, temp_c: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_fan_threshold") {
            return out;
        }
        // Range 0..=60 °C — de1app + Decenza both allow (and default to) 60,
        // so the firmware accepts it; reaprime clamps at 50. Crema's own
        // default is 55, splitting the ecosystem's 50/60 difference.
        let clamped = temp_c.min(60);
        mmr_write_command(MmrRegister::FanThreshold, u32::from(clamped), 4)
    }

    /// Set the tank desired water-temperature threshold, in °C (legacy
    /// `set_tank_temperature_threshold` — the immediate value only; the
    /// legacy "preheat with 60 °C for 4 s" dance is a shell-side concern).
    /// MMR `0x80380C`, 4-byte LE word.
    pub fn set_tank_threshold(&self, temp_c: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_tank_threshold") {
            return out;
        }
        // 4-byte word: every DE1 MMR write must carry a full 32-bit LE word; de1app
        // (Len="04") + reaprime (setUint32 LE) always do, and a sub-word write is dropped
        // by firmware (.scratch/register-audit/AUDIT.md F1). Value zero-extends, so 4 is safe.
        mmr_write_command(MmrRegister::TankTempThreshold, u32::from(temp_c), 4)
    }

    /// Set the steam flow rate. `ml_per_s` is scaled by ×100 per the
    /// legacy `de1_comms.tcl:1210` + reaprime `de1.models.dart`
    /// (`steamFlow` `writeScale: 100.0`); the stored wire value is
    /// `ml/s × 100` (e.g. 7.0 ml/s → raw 700). MMR `0x803828`, 4-byte.
    /// Pre-2026-05-22 builds wrote `×10` into a 1-byte slot, both
    /// wrong; the 1-byte clamp prevented valid steam targets from
    /// reaching the firmware.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_steam_flow(&mut self, ml_per_s: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_steam_flow") {
            return out;
        }
        let raw = (ml_per_s * 100.0).round().clamp(0.0, f32::from(u16::MAX)) as u32;
        let mut out = mmr_write_command(MmrRegister::SteamFlow, raw, 4);
        // The steam time from milk follows the flow set (#847).
        #[allow(clippy::cast_precision_loss)]
        self.steam_milk_flow(raw as f32 / 100.0);
        self.steam_milk_update(&mut out);
        out
    }

    /// Set the seconds of high-flow steam at the start of a steam cycle
    /// (legacy `set_steam_highflow_start`). The wire value is
    /// `seconds × 100` (the firmware default `0.7s` stores as `70` —
    /// see legacy `machine.tcl:309 steam_highflow_start 70`). MMR
    /// `0x80382C`, 4-byte. Takes `f32` seconds so sub-second precision
    /// survives — pre-2026-05-22 builds took `Duration` and called
    /// `as_secs()`, truncating `0.7s` to `0`.
    ///
    /// Clamped to 0.3..=4.0 s before scaling — reaprime
    /// `MMRItem.steamStartSecs` description: "Valid range 0.0 - 4.0.
    /// **0 may result in an overheated heater. Be careful.**" Legacy
    /// TCL has no clamp. Nobody legitimately wants 0 — it skips the
    /// initial high-flow blast that dissipates accumulated heater heat
    /// into the steam line. 0.3 s is the smallest blast that
    /// meaningfully clears the line; anything shorter is effectively
    /// the firmware's "overheated heater" failure mode.
    /// Crema-stricter than both references on the lower bound.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_steam_highflow_start(&self, seconds: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_steam_highflow_start") {
            return out;
        }
        // Range 0.3..=4.0 s — upper bound matches reaprime steamStartSecs
        // description; lower bound is the post-audit safe floor (the
        // firmware comment warns that 0 risks heater overheat).
        let clamped = seconds.clamp(0.3, 4.0);
        let raw = (clamped * 100.0).round().clamp(0.0, f32::from(u16::MAX)) as u32;
        mmr_write_command(MmrRegister::SteamHighFlowStart, raw, 4)
    }

    /// Set the group-head-control mode (legacy `set_ghc_mode`). `mode` is the
    /// raw mode id (`0`–`3`). MMR `0x803820`, 4-byte LE word.
    ///
    /// An explicit user action only — nothing in the core writes this
    /// register on its own (no reference app does; pyDE1 keeps it out of its
    /// writable set). See [`request_machine_state`](Self::request_machine_state).
    pub fn set_ghc_mode(&self, mode: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_ghc_mode") {
            return out;
        }
        // 4-byte write like every other MMR register — the previous 1-byte
        // write was the lone inconsistency (Decenza + de1app write a word).
        mmr_write_command(MmrRegister::GhcMode, u32::from(mode), 4)
    }

    /// Set the hot-water flow rate. `ml_per_s` is scaled `int(10 × rate)`.
    /// MMR `0x80384C`, 4-byte LE (one MMR word). TCL `de1_comms.tcl:1173`
    /// and reaprime `de1.models.dart:hotWaterFlowRate writeScale: 10.0`
    /// both write a 4-byte payload with Len=4; matched here.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_hot_water_flow_rate(&self, ml_per_s: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_hot_water_flow_rate") {
            return out;
        }
        let raw = (ml_per_s * 10.0).round().clamp(0.0, 65_535.0) as u32;
        mmr_write_command(MmrRegister::HotWaterFlowRate, raw, 4)
    }

    /// Set the flush flow rate. `ml_per_s` is scaled `int(10 × rate)`.
    /// MMR `0x803840`, 4-byte LE (one MMR word). TCL `de1_comms.tcl:1192`
    /// and reaprime `de1.models.dart:flushFlowRate writeScale: 10.0`
    /// both write a 4-byte payload with Len=4; matched here.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_flush_flow_rate(&self, ml_per_s: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_flush_flow_rate") {
            return out;
        }
        let raw = (ml_per_s * 10.0).round().clamp(0.0, 65_535.0) as u32;
        mmr_write_command(MmrRegister::FlushFlowRate, raw, 4)
    }

    /// Set the flush water target temperature, °C — the temperature the
    /// DE1 holds while a group-flush cycle runs. Wire value is `°C × 10`
    /// (so 95.0 °C → raw 950). MMR `0x803844`, 4-byte. Per reaprime
    /// (`de1.models.dart:flushTemp` `readScale: 0.1`); the legacy de1app
    /// has no equivalent.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_flush_temp(&self, temp_c: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_flush_temp") {
            return out;
        }
        let raw = (temp_c * 10.0).round().clamp(0.0, f32::from(u16::MAX)) as u32;
        mmr_write_command(MmrRegister::FlushTemp, raw, 4)
    }

    /// Set the flush timeout. `dur` is scaled `int(10 × seconds)`.
    /// MMR `0x803848`, 4-byte LE (one MMR word). TCL `de1_comms.tcl:1199`
    /// and reaprime `de1.models.dart:flushTimeout writeScale: 10.0`
    /// both write a 4-byte payload with Len=4; matched here.
    pub fn set_flush_timeout(&mut self, dur: Duration) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_flush_timeout") {
            return out;
        }
        // The bound on a flush outage (see `stop_control`).
        self.flush_timeout = Some(dur);
        // Scale ms-resolution into deciseconds (the legacy `int(10 * s)` form).
        // RS6: `try_from` over `as` — the `.min(65_535)` already bounds it, so the
        // `unwrap_or(MAX)` is unreachable, but it drops the cast + the `#[allow]`.
        let raw = u32::try_from((dur.as_millis() / 100).min(65_535)).unwrap_or(u32::MAX);
        mmr_write_command(MmrRegister::FlushTimeout, raw, 4)
    }

    /// Enable or disable the tablet's USB charging output. MMR `0x803854`,
    /// 1-byte (`0`/`1`).
    pub fn set_usb_charger_on(&self, enabled: bool) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_usb_charger_on") {
            return out;
        }
        mmr_write_command(MmrRegister::UsbChargerOn, u32::from(enabled), 4)
    }

    /// Tell the firmware whether the user is currently present at the machine
    /// (the legacy `set_user_present`; written `1` on screen activity, `0`
    /// when the app goes to sleep). MMR `0x803860`, 4-byte LE.
    ///
    /// **Distinct register** from [`set_feature_flags`](Self::set_feature_flags)
    /// (`0x803858`). The legacy `de1_comms.tcl` writes to both addresses
    /// independently; they have related semantics but separate wire targets.
    ///
    /// Wire `Len=4` — matches TCL `de1_comms.tcl:1166` and reaprime
    /// `_writeMMRInt` (always 4 wire bytes). Normalising the wire-byte
    /// count to 4 aligns Crema with both references.
    pub fn set_user_present(&self, present: bool) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_user_present") {
            return out;
        }
        mmr_write_command(MmrRegister::UserPresent, u32::from(present), 4)
    }

    /// Set the firmware feature-flag bitmask (legacy `set_feature_flags`).
    /// MMR `0x803858`, 2-byte. Bit semantics are firmware-defined; the caller
    /// supplies the raw 16-bit word.
    ///
    /// **Distinct register** from [`set_user_present`](Self::set_user_present)
    /// (`0x803860`) — see that method for the rationale.
    pub fn set_feature_flags(&self, flags: u16) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_feature_flags") {
            return out;
        }
        mmr_write_command(MmrRegister::FeatureFlags, u32::from(flags), 4)
    }

    /// Override the refill-kit presence flag (legacy `set_refill_kit_present`,
    /// `0`/`1`/`2` for off / on / auto). MMR `0x80385C`, 4-byte.
    pub fn set_refill_kit_present(&self, state: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_refill_kit_present") {
            return out;
        }
        mmr_write_command(MmrRegister::RefillKit, u32::from(state), 4)
    }

    /// Set the mains heater voltage (legacy `set_heater_voltage`).
    ///
    /// `volts` **must** be `120` or `230` — any other value is rejected with
    /// [`AppError::InvalidArg`]. MMR `0x803834`, 4-byte little-endian.
    ///
    /// The wire payload is the plain voltage, `120` or `230`, exactly as
    /// de1app (`set_heater_voltage "120"` / `"230"`,
    /// `skins/default/de1_skin_settings.tcl:2424-2425`, written verbatim by
    /// `de1_comms.tcl:1666-1668`), reaprime (`setHeaterVoltage` writes
    /// `De1HeaterVoltage.voltage`, `unified_de1.dart:827-830`) and Decenza
    /// (`de1device.cpp` `setHeaterVoltage`) write it. The **firmware** adds
    /// the `+1000` "user-committed" marker, so a value set this way reads
    /// back as `1120` / `1230`; a raw `0` means the firmware has not been
    /// told and is detecting from the heater dB. The read side
    /// ([`heater_voltage_from_raw`]) therefore subtracts 1000 once. We never
    /// write the `+1000` ourselves: a firmware that adds it again would store
    /// `2120` / `2230`, which no reference decoder classifies.
    ///
    /// **Damaging if mis-set** — wrong voltage on the wrong mains can
    /// permanently damage the heater. The shell is responsible for the
    /// type-to-confirm modal (`MainsConfirmModal.svelte`) that the legacy
    /// app uses; this clamp is the last-line guard.
    ///
    /// # Errors
    ///
    /// [`AppError::InvalidArg`] if `volts` is not in `{120, 230}`.
    pub fn set_heater_voltage(&self, volts: u8) -> Result<CoreOutput, AppError> {
        if let Some(out) = self.refuse_if_firmware_locked("set_heater_voltage") {
            return Ok(out);
        }
        if volts != 120 && volts != 230 {
            return Err(AppError::InvalidArg {
                field: "voltage".to_owned(),
                value: volts.to_string(),
                reason: "must be 120 or 230 V".to_owned(),
            });
        }
        // Plain volts, 4-byte LE on the wire; the firmware adds the +1000
        // user-committed marker itself (see the doc comment).
        Ok(mmr_write_command(
            MmrRegister::HeaterVoltage,
            u32::from(volts),
            4,
        ))
    }

    /// Reset 7 machine settings to factory baseline (legacy reaprime
    /// `DELETE /api/v1/machine/settings/reset`).
    ///
    /// Re-applies the documented baseline for: fan threshold, hot-water
    /// idle temp, heater phase 1/2 flows, espresso warmup timeout,
    /// refill kit auto mode, and steam purge mode. Every value is the
    /// post-clamp, on-the-wire baseline that reaprime ends up writing —
    /// see the `RESET_*` consts below.
    ///
    /// The flow-calibration multiplier (`CalibrationFlowMultiplier`,
    /// `0x80383C`) is deliberately left alone: it holds the user's flow
    /// calibration, which the firmware cannot restore once overwritten.
    /// Calibration → Flow is the place to reset it on purpose. Ported
    /// from decaid `98dc94bf` and `26a225a6` (GPL-3.0), whose reset
    /// "leaves flow calibration and the refill level alone".
    ///
    /// Emits 7 [`Command::WriteCharacteristic`] entries in one
    /// [`CoreOutput`]; the shell submits them serially. Order matches
    /// reaprime's `Defaults.applySettingsDefaults`
    /// (`de1_controller.defaults.dart:39-51`) but is not functionally
    /// significant — the writes are independent.
    ///
    /// No rollback on partial failure (matches reaprime). Profiles,
    /// shot history, and app preferences are untouched: this only
    /// re-writes 7 MMR registers on the DE1 itself.
    ///
    /// **Fan threshold gotcha:** reaprime's source reads `55 °C` but
    /// MMR `fanThreshold` clamps `max: 50`, so `_writeMMRInt` silently
    /// emits `50` on the wire. Crema writes `50` directly so the
    /// firmware ends up with the same value any user sees via
    /// read-back.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) —
    /// emits one [`Event::FirmwareLockoutHit`] and no commands.
    ///
    /// # Errors
    ///
    /// Infallible today; the [`Result`] mirrors
    /// [`set_heater_voltage`](Self::set_heater_voltage) for forward
    /// symmetry with future per-field validation.
    pub fn reset_machine_defaults(&self) -> Result<CoreOutput, AppError> {
        // Baselines — match reaprime/lib/src/controllers/
        // de1_controller.defaults.dart:39-51 *post-clamp*. Each
        // RESET_* const documents its wire encoding inline.
        //
        // Fan: reaprime writes 55, gets clamped to 50 by `_writeMMRInt`
        // (MMRItem.fanThreshold max=50). Crema emits 50 directly.
        const RESET_FAN_THRESHOLD_C: u32 = 50;
        // Hot-water idle temp: 95 °C, wire `°C × 10` = 950, 4-byte LE.
        const RESET_HOT_WATER_IDLE_TEMP_RAW: u32 = 950;
        // Phase-1/2 flows: 2.0 / 4.0 ml/s, wire `ml/s × 10` = 20 / 40, 4-byte LE.
        const RESET_PHASE_1_FLOW_RAW: u32 = 20;
        const RESET_PHASE_2_FLOW_RAW: u32 = 40;
        // Espresso warmup timeout: 4.0 s, wire `s × 10` = 40, 4-byte LE.
        const RESET_ESPRESSO_WARMUP_TIMEOUT_RAW: u32 = 40;
        // Refill kit: 2 = auto, 4-byte LE.
        const RESET_REFILL_KIT_RAW: u32 = 2;
        // No flow-calibration write: the reset keeps the user's
        // calibration (decaid 26a225a6, 98dc94bf).
        // Steam purge mode (SteamTwoTapStop register, 0x803850): 0, 4-byte LE bool.
        const RESET_STEAM_PURGE_MODE_RAW: u32 = 0;

        if let Some(out) = self.refuse_if_firmware_locked("reset_machine_defaults") {
            return Ok(out);
        }

        // Seven independent MMR writes, in reaprime's source order. Each
        // tuple is (register, value, byte_len).
        let writes: [(MmrRegister, u32, u8); 7] = [
            (MmrRegister::FanThreshold, RESET_FAN_THRESHOLD_C, 4),
            (
                MmrRegister::HotWaterIdleTemp,
                RESET_HOT_WATER_IDLE_TEMP_RAW,
                4,
            ),
            (MmrRegister::Phase1FlowRate, RESET_PHASE_1_FLOW_RAW, 4),
            (MmrRegister::Phase2FlowRate, RESET_PHASE_2_FLOW_RAW, 4),
            (
                MmrRegister::HeaterUp2Timeout,
                RESET_ESPRESSO_WARMUP_TIMEOUT_RAW,
                4,
            ),
            (MmrRegister::RefillKit, RESET_REFILL_KIT_RAW, 4),
            (MmrRegister::SteamTwoTapStop, RESET_STEAM_PURGE_MODE_RAW, 4),
        ];

        let mut out = CoreOutput::default();
        for (register, value, byte_len) in writes {
            let bytes = value.to_le_bytes();
            let len = usize::from(byte_len.clamp(1, 4));
            out.commands.push(Command::WriteCharacteristic {
                target: WriteTarget::De1MmrWrite,
                data: mmr::write_request(register.address(), &bytes[..len]).to_vec(),
                token: None,
            });
        }
        Ok(out)
    }

    /// Set the cup-warmer plate temperature, in °C (Bengle models only).
    /// MMR `0x803874`, 4-byte LE word.
    ///
    /// Writes nothing unless the machine is known to be a Bengle
    /// ([`is_bengle_model`](de1_protocol::is_bengle_model)): de1app's
    /// `set_cupwarmer_temperature` returns early on any other model
    /// (`de1_comms.tcl`), and the plate exists only on Bengles. The shells
    /// hide the card on other machines too; this is the core's own guard.
    ///
    /// Clamped to 0..=80 °C — matches the web shell's
    /// `MachineSection.svelte` stepper (`min=0, max=80`); neither legacy
    /// TCL nor reaprime clamps.
    ///
    /// **OPEN — wire encoding divergence vs reaprime.** Crema follows
    /// the legacy TCL convention: raw °C as a u8 (e.g., 60°C → wire
    /// byte 60). reaprime's `BengleMmr.matSetPoint` declares
    /// `MmrValueKind.scaledFloat readScale:0.1 writeScale:10.0
    /// min:0 max:800` — wire value = °C × 10 as a 4-byte LE int (e.g.,
    /// 60°C → wire bytes `[88, 02, 00, 00]` for 600). If reaprime is
    /// correct, Crema writes 10× too low: a 60°C target lands on the
    /// firmware as 6.0°C, never warm enough to do anything. Kept as-is
    /// because the wrong direction (10× too HIGH = 600°C target) would
    /// be worse if the legacy convention is the real spec. Resolution
    /// pending hardware test + upstream reaprime confirmation.
    ///
    /// Before the machine model is known the change is kept (the latest one
    /// wins) and written when the MachineModel reply says Bengle; on another
    /// model it is dropped, as there is no plate to set.
    pub fn set_cup_warmer_temperature(&mut self, temp_c: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_cup_warmer_temperature") {
            return out;
        }
        let Some(model) = self.de1_machine_model else {
            self.pending_cup_warmer_c = Some(temp_c);
            return CoreOutput::default();
        };
        if !de1_protocol::is_bengle_model(model) {
            return CoreOutput::default();
        }
        // Range 0..=80 °C — matches shell stepper bounds.
        let clamped = temp_c.min(80);
        mmr_write_command(MmrRegister::CupWarmerTemp, u32::from(clamped), 4)
    }

    /// Set the flow-calibration multiplier (legacy
    /// `set_calibration_flow_multiplier`). `multiplier` is scaled
    /// `int(1000 × multiplier)`. MMR `0x80383C`, 4-byte LE.
    ///
    /// Clamped to 0.35 up to the firmware's cap: 2.0 below build 1337 or on
    /// an unknown build, 3.0 from 1337 (#674; spec
    /// `auto-flow-calibration-v2.md` §2.2: Decenza's machine-default floor,
    /// `settings_calibration.cpp:147`, and the firmware cap its comment at
    /// `maincontroller.cpp:3663-3666` names). The value is turned into
    /// thousandths rounded to the nearest, so `1.12` is sent as 1120;
    /// de1app (`de1_comms.tcl:1707`), Decenza (`de1device.cpp:2331`) and
    /// decaid (`unified_de1.mmr.dart:144`) truncate.
    ///
    /// Wire `Len=4`, one little-endian MMR word at `0x80383C` — matches
    /// de1app `de1_comms.tcl:1705-1707`, Decenza `de1characteristics.h:269`
    /// and decaid `de1.models.dart:307-316`.
    ///
    /// Written only while the machine is Idle or Sleep with no session,
    /// settle, upload, start or firmware flash, and read back; a call while
    /// it is busy waits for it to go quiet (see `flow_cal_writes`). On a
    /// machine Crema manages (Auto flow calibration on, or a profile with a
    /// Fixed value) it sets the machine default, which reaches the DE1 when
    /// the active profile uses it. Refused while a firmware upload is in
    /// progress.
    pub fn set_calibration_flow_multiplier(&mut self, multiplier: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_calibration_flow_multiplier") {
            return out;
        }
        let Some(raw) = de1_domain::flow_cal_control::to_milli(multiplier) else {
            return CoreOutput::default();
        };
        let (lo, hi) = de1_domain::flow_cal_control::default_range_milli(self.flow_cal_build());
        self.flow_cal_user_write(raw.clamp(lo, hi), None)
    }

    /// Set the hot-water phase-1 flow rate (legacy `heater_tweaks`
    /// `phase_1_flow_rate`). `ml_per_s` is scaled `int(10 × rate)`.
    /// MMR `0x803810`, 4-byte LE (one MMR word). TCL `de1_comms.tcl:1127`
    /// and reaprime `de1.models.dart:heaterUp1Flow writeScale: 10.0`
    /// both write a 4-byte payload with Len=4; matched here.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_phase_1_flow_rate(&self, rate_ml_per_s: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_phase_1_flow_rate") {
            return out;
        }
        let raw = (rate_ml_per_s * 10.0).round().clamp(0.0, 65_535.0) as u32;
        mmr_write_command(MmrRegister::Phase1FlowRate, raw, 4)
    }

    /// Set the hot-water phase-2 flow rate (legacy `heater_tweaks`
    /// `phase_2_flow_rate`). `ml_per_s` is scaled `int(10 × rate)`.
    /// MMR `0x803814`, 4-byte LE (one MMR word). TCL `de1_comms.tcl:1128`
    /// and reaprime `de1.models.dart:heaterUp2Flow writeScale: 10.0`
    /// both write a 4-byte payload with Len=4; matched here.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_phase_2_flow_rate(&self, rate_ml_per_s: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_phase_2_flow_rate") {
            return out;
        }
        let raw = (rate_ml_per_s * 10.0).round().clamp(0.0, 65_535.0) as u32;
        mmr_write_command(MmrRegister::Phase2FlowRate, raw, 4)
    }

    /// Set the hot-water boiler idle target temperature, °C (legacy
    /// `heater_tweaks` `hot_water_idle_temp`). MMR `0x803818`, 4-byte LE.
    ///
    /// Wire value is `°C × 10` (so 95.0 °C → raw 950). Matches TCL
    /// `de1_comms.tcl:1129` (settings stores the pre-scaled raw, e.g.
    /// `hot_water_idle_temp 950` in `machine.tcl`; the UI displays
    /// `0.1 * raw`) and reaprime `de1.models.dart:waterHeaterIdleTemp
    /// writeScale: 10.0`. Both write a 4-byte payload with Len=4.
    ///
    /// The pre-fix encoding (`u8` raw °C, byte_len=1) wrote the wrong
    /// value (under-scaled by 10×) into the wrong number of wire bytes
    /// — same class of bug as the pre-2026-05-22 `set_steam_flow`
    /// regression (see `set_steam_flow` doc-comment).
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    ///
    /// Clamped to 0..=99 °C — matches TCL's documented safe maximum
    /// (`machine.tcl:285 hot_water_idle_temp "990"` = 99.0 °C). 100 °C
    /// boils the water-boiler content, which causes a pressure event
    /// and forces a firmware safety stop; 99 °C stays one degree under
    /// the trigger. The legacy default is 95.0 °C (`machine.tcl
    /// :hot_water_idle_temp 950`); reaprime doesn't clamp this register.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_hot_water_idle_temp(&self, temp_c: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_hot_water_idle_temp") {
            return out;
        }
        // Range 0..=99 °C — matches TCL's documented safe maximum
        // (`machine.tcl:285 hot_water_idle_temp "990"`). At 100 °C the
        // water-boiler boils → pressure event → firmware safety stop;
        // 99 °C stays one degree under. reaprime doesn't clamp this
        // register; the legacy default sits at 95 °C.
        let clamped = temp_c.clamp(0.0, 99.0);
        let raw = (clamped * 10.0).round().clamp(0.0, 65_535.0) as u32;
        mmr_write_command(MmrRegister::HotWaterIdleTemp, raw, 4)
    }

    /// Set the espresso group warmup timeout (legacy `heater_tweaks`
    /// `espresso_warmup_timeout`). MMR `0x803838`, 4-byte LE.
    ///
    /// Wire value is `seconds × 10` (so 3.0 s → raw 30). Matches TCL
    /// `de1_comms.tcl:1130` (settings stores the pre-scaled raw, e.g.
    /// `espresso_warmup_timeout 10` = 1.0 s in `machine.tcl`) and
    /// reaprime `de1.models.dart:heaterUp2Timeout writeScale: 10.0`.
    /// Both write a 4-byte payload with Len=4.
    ///
    /// `timeout` is rounded to the nearest 100 ms and clamped to a u16
    /// raw value (max ~6553.5 s) before writing.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    pub fn set_espresso_warmup_timeout(&self, timeout: Duration) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_espresso_warmup_timeout") {
            return out;
        }
        // dur.as_millis() / 100 gives deciseconds — the legacy `int(10 × s)` form.
        // RS6: `try_from` over `as` (the `.min(65_535)` bounds it); drops the cast
        // + the `#[allow]`.
        let raw = u32::try_from((timeout.as_millis() / 100).min(65_535)).unwrap_or(u32::MAX);
        mmr_write_command(MmrRegister::HeaterUp2Timeout, raw, 4)
    }

    /// Set the steam two-tap-stop (legacy `heater_tweaks`
    /// `steam_two_tap_stop`; reaprime `steamPurgeMode`). MMR `0x803850`,
    /// 4-byte LE int (one MMR word). Use `0` to disable and `1` to enable
    /// the double-tap-to-stop steam UX.
    ///
    /// TCL `de1_comms.tcl:1133` + reaprime
    /// `de1.models.dart:steamPurgeMode (MmrValueKind.int32)` both write a
    /// 4-byte payload with Len=4; matched here.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    pub fn set_steam_two_tap_stop(&self, value: u8) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_steam_two_tap_stop") {
            return out;
        }
        mmr_write_command(MmrRegister::SteamTwoTapStop, u32::from(value), 4)
    }

    /// Build a [`Command`] that writes the DE1's water-tank refill threshold
    /// (`WaterLevels` / `cuuid_11`).
    ///
    /// `threshold_mm` is the level at or below which the DE1 should ask for a
    /// refill. The current level on the wire is hard-zeroed to match the
    /// legacy `set_tank_temperature_threshold` write — `WaterLevels` packets
    /// are read-only as far as the current level goes, so a write of `0` is
    /// the documented way to set only the threshold.
    ///
    /// Refused while a firmware upload is in progress
    /// (see [`firmware_locks_writes`](Self::firmware_locks_writes)) — emits
    /// one [`Event::FirmwareLockoutHit`] and no command.
    pub fn set_refill_threshold(&self, threshold_mm: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_refill_threshold") {
            return out;
        }
        let mut out = CoreOutput::default();
        // Clamped to de1app's range on every write — the connect sweep, a
        // restored backup and a hub-adopted value all land here, so none can
        // reach the DE1 raw.
        let packet = WaterLevels {
            current_mm: 0.0,
            refill_threshold_mm: clamp_refill_point_mm(threshold_mm),
        }
        .encode();
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1WaterLevels,
            data: packet.to_vec(),
            token: None,
        });
        out
    }

    /// Set the low-water warning threshold, ml (`None` = the 110 ml default,
    /// `0` = off). Re-arms the warning, so a raised threshold warns on the
    /// next level report. Kept across [`reset`](Self::reset). Pure state — no
    /// output.
    pub fn set_water_warn_ml(&mut self, warn_ml: Option<f32>) {
        self.low_water.set_warn_ml(warn_ml);
    }

    /// Latch every core input that comes from the user's settings in one call
    /// — auto-tare, stop-on-weight, volume stop with a scale (unset = off),
    /// the max shot duration (`0` = none), the weight-unit preference
    /// (`"oz"` = ounces, anything else grams) and the low-water threshold.
    /// Shells call it whenever the whole settings bundle changes (start-up,
    /// restore, reset, erase, leaving a hub); a single edit may still use the
    /// matching setter. Pure state — no output.
    pub fn apply_common_settings(&mut self, settings: &de1_domain::app_settings::CommonSettings) {
        self.set_auto_tare(settings.auto_tare);
        self.set_stop_on_weight(settings.stop_on_weight);
        self.set_volume_stop_with_scale(settings.volume_stop_with_scale.unwrap_or(false));
        self.set_flow_estimate_stop(settings.flow_estimate_stop.unwrap_or(false));
        self.set_scale_timer_modes(settings.scale_timer_modes.clone().unwrap_or_default());
        self.set_scale_off_on_sleep(ScaleRole::Cup, settings.scale_off_on_sleep.unwrap_or(false));
        self.set_scale_off_on_sleep(
            ScaleRole::Dose,
            settings.dose_scale_off_on_sleep.unwrap_or(false),
        );
        self.set_water_follow(settings.water_after_shot.unwrap_or(false));
        self.set_max_shot_duration(Some(settings.max_shot_duration_s));
        self.set_weight_unit_pref(if settings.weight_unit == "oz" {
            WeightUnit::Ounces
        } else {
            WeightUnit::Grams
        });
        self.set_water_warn_ml(settings.water_warn_ml);
        self.set_start_settings(
            settings.pre_flush,
            settings.require_scale.unwrap_or(false),
            settings.steam_purge,
        );
    }

    /// Build a [`Command`] that tares the connected scale. Empty if no scale is
    /// connected or the scale does not support tare.
    ///
    /// **Refused while a shot is pouring** ([`Event::TareRefusedMidShot`]).
    /// Zeroing the scale mid-extraction destroys the weight curve and leaves
    /// stop-at-weight chasing a target it can no longer reach — the shot runs
    /// away rather than stopping. reaprime issue #499 is a user losing a brew
    /// to exactly this, from a tare nobody at the machine had asked for; Crema
    /// has one extra path to the same accident, since the LAN-proxy mirror
    /// relays tare from a secondary device (geota/crema#50).
    ///
    /// **Refused while hot water pours** too, in every mode
    /// ([`Event::TareRefusedHotWater`], #1120): the pour is measured by the
    /// weight the tare would reset, so the DE1 could pour more than asked.
    ///
    /// The guard sits here, on the manual/relayed entry point, and NOT in
    /// [`push_tare_command`](Self::push_tare_command) — the automatic tares at
    /// a shot's and a pour's start share that helper and must keep working.
    pub fn tare_scale(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.shot_started.is_some() {
            out.events.push(Event::TareRefusedMidShot);
            return out;
        }
        if self.hot_water_pouring() {
            out.events.push(Event::TareRefusedHotWater);
            return out;
        }
        self.push_tare_command(TareReason::ByHand, &mut out);
        // Watch for the landing, so a tare that didn't zero the scale gets
        // its fallback (#654). The watch never holds the weight.
        if self.scale.codec.is_some() && !self.scale.link_down {
            self.tare_watch = Some(TareWatch {
                sent: self.clock,
                fallback_sent: false,
            });
        }
        out
    }

    /// Whether the DE1 is in a hot-water pour, from entering the state until
    /// it leaves it. Not while its link is down: the water session outlives
    /// the link, so the pour may be long over, and Crema couldn't stop it by
    /// weight anyway.
    fn hot_water_pouring(&self) -> bool {
        self.link.state_seen
            && self.water.session_kind() == Some(de1_domain::WaterSessionKind::HotWater)
    }

    /// Append a tare-scale [`Command`] to `out`, if a scale is connected and
    /// supports tare. Shared by [`tare_scale`](Self::tare_scale) and the
    /// automatic tare at shot start.
    fn push_tare_command(&mut self, why: TareReason, out: &mut CoreOutput) -> bool {
        // Any tare moves the zero — a captured pre-shot offset no longer applies.
        self.pre_shot_zero_offset_g = 0.0;
        // And supersedes a manual tare's watch.
        self.tare_watch = None;
        self.follow_tared();
        // The one-scale dose offer: the zero this tare lands on isn't a
        // removal (#665). State only; the tare's bytes are unchanged.
        self.cup_offer.tared();
        let Some(scale) = &mut self.scale.codec else {
            return false;
        };
        // A Decent Scale that may drop commands gets the frame twice (scales
        // appendix F-03); its counter is carried across reconnects.
        for data in scale.tare_writes() {
            out.commands.push(Command::WriteScale { data });
        }
        if let Some(counter) = scale.decent_tare_counter() {
            self.scale.decent_tare_counter = counter;
        }
        self.trail_tare_sent(why, &mut out.events);
        true
    }

    /// Append the connected scale's fallback tare to `out`, for a tare that
    /// did not land (#654; [`Scale::tare_fallback_writes`]). Returns whether
    /// there was one.
    fn push_tare_fallback(&mut self, out: &mut CoreOutput) -> bool {
        let writes = self
            .scale
            .codec
            .as_ref()
            .map(Scale::tare_fallback_writes)
            .unwrap_or_default();
        let sent = !writes.is_empty();
        if sent {
            self.follow_tared();
        }
        for data in writes {
            out.commands.push(Command::WriteScale { data });
        }
        if sent {
            self.trail_tare_sent(TareReason::Fallback, &mut out.events);
        }
        sent
    }

    /// Follow a manual tare's watch on a reading (#654): a reading near zero
    /// ends it; a timeout without one sends the scale's fallback tare once and
    /// watches one more window, or ends it. No fallback while hot water pours
    /// (#1120): it would zero the pour.
    fn watch_manual_tare(&mut self, weight_g: f32, now: Duration, out: &mut CoreOutput) {
        let Some(watch) = self.tare_watch else {
            return;
        };
        if weight_g.abs() <= TARE_SETTLE_G {
            self.tare_watch = None;
            // Seen landing: a vessel on the scale carries what was in it (#669).
            self.cup_tare_landed_now = true;
        } else if now.saturating_sub(watch.sent) >= TARE_SETTLE_TIMEOUT {
            let fallback_sent =
                !watch.fallback_sent && !self.hot_water_pouring() && self.push_tare_fallback(out);
            self.tare_watch = fallback_sent.then_some(TareWatch {
                sent: now,
                fallback_sent: true,
            });
        }
    }

    /// Whether this shot's scale timer is checked (#654): on the primary,
    /// with a scale on a live link whose timer is known to follow the
    /// commands ([`Scale::checks_timer`]).
    fn timer_check_applies(&self) -> bool {
        !self.read_only
            && !self.scale.link_down
            && self.scale.codec.as_ref().is_some_and(Scale::checks_timer)
    }

    /// Whether the scale is known to ignore timer commands now
    /// ([`Scale::ignores_timer`]).
    fn scale_ignores_timer(&self) -> bool {
        self.scale.codec.as_ref().is_some_and(Scale::ignores_timer)
    }

    /// A shot starts: reset the scale's timer, and ask a Bookoo its mode,
    /// since in some modes it takes no timer commands ([`Scale::ignores_timer`]).
    ///
    /// The reset can't wait for the answer without coming later than it must
    /// on a scale that never answers, so it goes by the last mode read on
    /// this link. When that is such a mode the reset is held until the answer
    /// ([`shot_timer_mode_reported`](Self::shot_timer_mode_reported)), or
    /// first flow without one. With the user's setting to switch the scale to
    /// a mode with a timer, the answer decides that too, so the reset always
    /// waits for it.
    fn begin_shot_timer(&mut self, now: Duration, out: &mut CoreOutput) {
        self.timer_switch = self.new_timer_switch();
        self.timer_reset_held = self.timer_switch.is_some() || self.scale_ignores_timer();
        if !self.timer_reset_held {
            self.reset_shot_timer(now, out);
        }
        if !self.scale.link_down
            && let Some(query) = self.scale.codec.as_mut().and_then(Scale::ask_timer_mode)
        {
            Self::push_scale_write(out, query);
        }
    }

    /// The shot's try to switch the scale to the mode the user picked for its
    /// kind (#1513); `None` with nothing picked, or no scale to ask.
    fn new_timer_switch(&self) -> Option<bookoo::TimerSwitch> {
        let scale = self
            .scale
            .codec
            .as_ref()
            .filter(|_| !self.scale.link_down)?;
        let kind = scale.shot_timer_kind()?;
        let modes = &self.user_session.scale_timer_modes;
        let picked = modes.iter().find(|entry| entry.scale == kind)?;
        scale.timer_switch(picked.mode)
    }

    /// Whether this shot leaves the scale's timer alone because its switch to
    /// a mode with a timer isn't done.
    fn timer_switch_blocks(&self) -> bool {
        self.timer_switch
            .is_some_and(|switch| switch.blocks_timer())
    }

    /// The shot, or the DE1's link, is over: send what its switch still owes
    /// the scale, whose replies count as ever from here on.
    fn end_timer_switch(&mut self, out: &mut CoreOutput) {
        for write in self.timer_switch.take().into_iter().flat_map(|s| s.end()) {
            Self::push_scale_write(out, write.to_vec());
        }
        if let Some(scale) = &mut self.scale.codec {
            scale.stop_waiting_for_timer_mode();
        }
    }

    /// Reset the scale's timer for the shot, and check that it took (#654).
    fn reset_shot_timer(&mut self, now: Duration, out: &mut CoreOutput) {
        self.push_timer_command(TimerCommand::Reset, out);
        if self.timer_check_applies() {
            self.timer_check = Some(TimerCheck::AfterReset { at: now });
        }
    }

    /// The scale reported its active mode and the set that is on. The shot's
    /// switch to a mode with a timer takes its next step on it. Then a mode
    /// that ignores timer commands, or a switch not done, ends the shot's
    /// timer check; any other mode lets a held reset go.
    fn shot_timer_mode_reported(&mut self, mode: u8, set: u8, now: Duration, out: &mut CoreOutput) {
        if let Some(switch) = &mut self.timer_switch {
            let writes = switch.reported(mode, set);
            if let Some(scale) = self.scale.codec.as_mut().filter(|_| !writes.is_empty()) {
                scale.timer_switch_sent();
            }
            for write in writes {
                Self::push_scale_write(out, write.to_vec());
            }
        }
        if self.scale_ignores_timer() || self.timer_switch_blocks() {
            self.timer_check = None;
        } else if std::mem::take(&mut self.timer_reset_held) {
            self.reset_shot_timer(now, out);
        }
    }

    /// First flow: start the scale's timer, unless it is known to ignore it,
    /// and check that it runs (#654), which replaces the reset's check. A
    /// reset still held got no answer to go by: it goes out first.
    fn start_shot_timer(&mut self, now: Duration, out: &mut CoreOutput) {
        if let Some(switch) = &mut self.timer_switch {
            switch.first_flow();
        }
        let held = std::mem::take(&mut self.timer_reset_held);
        if self.scale_ignores_timer() || self.timer_switch_blocks() {
            return;
        }
        if held {
            self.push_timer_command(TimerCommand::Reset, out);
        }
        self.push_timer_command(TimerCommand::Start, out);
        self.timer_start_sent = true;
        self.timer_check = self
            .timer_check_applies()
            .then_some(TimerCheck::AfterStart {
                at: now,
                from_ms: self.last_device_timer_ms,
            });
    }

    /// The shot is over, or its machine gone: stop the scale's timer. One
    /// known to ignore commands gets none, unless the shot sent a start,
    /// before the answer came or the mode changed.
    fn stop_shot_timer(&mut self, out: &mut CoreOutput) {
        let held = std::mem::take(&mut self.timer_reset_held);
        if (self.scale_ignores_timer() && !self.timer_start_sent) || self.timer_switch_blocks() {
            return;
        }
        if held {
            self.push_timer_command(TimerCommand::Reset, out);
        }
        self.push_timer_command(TimerCommand::Stop, out);
    }

    /// Run the pending scale-timer check on a reading's timer (#654), on
    /// the first reading at least [`TIMER_CHECK_AFTER`] after the command:
    ///
    /// - after the reset, a timer not at 0 is reported;
    /// - after the start, a timer at 0 or not past its value at the start is
    ///   restarted once (stop, reset, start) and reported.
    fn check_scale_timer(&mut self, timer_ms: Option<u32>, now: Duration, out: &mut CoreOutput) {
        self.last_device_timer_ms = timer_ms;
        let (Some(check), Some(timer)) = (self.timer_check, timer_ms) else {
            return;
        };
        let (TimerCheck::AfterReset { at } | TimerCheck::AfterStart { at, .. }) = check;
        if now.saturating_sub(at) < TIMER_CHECK_AFTER {
            return;
        }
        self.timer_check = None;
        match check {
            TimerCheck::AfterReset { .. } => {
                if timer != 0 {
                    out.events.push(Event::ScaleTimerUnresponsive {
                        stage: ScaleTimerStage::AfterReset,
                    });
                }
            }
            TimerCheck::AfterStart { from_ms, .. } => {
                if timer == 0 || from_ms.is_some_and(|from| timer <= from) {
                    self.push_timer_command(TimerCommand::Reset, out);
                    self.push_timer_command(TimerCommand::Start, out);
                    out.events.push(Event::ScaleTimerUnresponsive {
                        stage: ScaleTimerStage::AfterStart,
                    });
                }
            }
        }
    }

    /// Build a [`Command`] that starts the connected scale's built-in timer.
    ///
    /// Capability-gated: emitted only when the connected scale supports
    /// software timer commands (the Bookoo today; weight-only scales and
    /// timer-less scales like the Acaia get an empty [`CoreOutput`]).
    /// Refused while a firmware upload is in progress.
    pub fn start_timer(&mut self) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("start_timer") {
            return out;
        }
        let mut out = CoreOutput::default();
        self.push_timer_command(TimerCommand::Start, &mut out);
        out
    }

    /// Build a [`Command`] that stops the connected scale's built-in timer.
    ///
    /// Capability-gated like [`start_timer`](Self::start_timer); refused
    /// while a firmware upload is in progress.
    pub fn stop_timer(&mut self) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("stop_timer") {
            return out;
        }
        let mut out = CoreOutput::default();
        self.push_timer_command(TimerCommand::Stop, &mut out);
        out
    }

    /// Build a [`Command`] that resets the connected scale's built-in timer
    /// to zero.
    ///
    /// Capability-gated like [`start_timer`](Self::start_timer); refused
    /// while a firmware upload is in progress.
    pub fn reset_timer(&mut self) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("reset_timer") {
            return out;
        }
        let mut out = CoreOutput::default();
        self.push_timer_command(TimerCommand::Reset, &mut out);
        out
    }

    /// Internal: append a scale-timer [`Command`] to `out` if a scale is
    /// connected and supports the given timer command, and note whether the
    /// timer runs from then on.
    ///
    /// Every timer command to the cup scale goes through here: the shot's,
    /// the three public timer methods' and the scale button's. So the button
    /// knows what a shot did to the timer (#700), as de1app's
    /// `decentscale_timer_on` does.
    fn push_timer_command(&mut self, command: TimerCommand, out: &mut CoreOutput) {
        let Some(scale) = &self.scale.codec else {
            return;
        };
        let writes = scale.timer_writes(command);
        if writes.is_empty() {
            return;
        }
        for data in writes {
            Self::push_scale_write(out, data);
        }
        self.scale_buttons.timer_running = command == TimerCommand::Start;
    }

    /// Build a [`Command`] sequence that enables the connected scale's
    /// on-scale LCD in the unit the user has chosen — capability-driven,
    /// not device-typed.
    ///
    /// Returns [`AppError::UnsupportedOnHardware`] when no scale is
    /// connected or the connected scale has no LCD-enable command
    /// ([`Scale::lcd_enable_command`] returns `None`). The shell can
    /// pre-gate the UI off
    /// [`ScaleCapabilities::can_lcd`](de1_scale::ScaleCapabilities::can_lcd)
    /// to avoid the error path.
    ///
    /// The unit picks variants where the scale's codec exposes them
    /// (Decent has two LCD-enable packets; Skale only emits its trailing
    /// `ENABLE_GRAMS` byte for grams). The reactive auto-policy in
    /// [`handle_state`](Self::handle_state) wires this to the DE1's
    /// [`MachineState::Idle`] transition with the cached
    /// [`weight_unit_pref`](Self) so an Idle entry picks the right
    /// variant.
    ///
    /// For scales that need a periodic heartbeat to keep the LCD awake
    /// (the Decent Scale's [`Scale::heartbeat_command`] returns `Some`),
    /// callers must follow up with periodic
    /// [`scale_heartbeat`](Self::scale_heartbeat) writes — the shell
    /// schedules the clock; the core is sans-IO.
    pub fn enable_scale_lcd(&self, unit: WeightUnit) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_lcd_enable", self.scale.codec.as_ref())?;
        let writes = scale
            .lcd_enable_command(matches!(unit, WeightUnit::Grams))
            .ok_or_else(|| Self::unsupported(scale, "scale_lcd_enable", "no LCD-enable command"))?;
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// Build a [`Command`] sequence that disables the connected scale's
    /// on-scale LCD — capability-driven sibling of
    /// [`enable_scale_lcd`](Self::enable_scale_lcd). Returns
    /// [`AppError::UnsupportedOnHardware`] when no scale or no
    /// LCD-disable command. The reactive auto-policy fires this on
    /// [`MachineState::Sleep`] entry.
    pub fn disable_scale_lcd(&self) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_lcd_disable", self.scale.codec.as_ref())?;
        let writes = scale.lcd_disable_command().ok_or_else(|| {
            Self::unsupported(scale, "scale_lcd_disable", "no LCD-disable command")
        })?;
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// Build a [`Command`] sequence that emits one heartbeat write to
    /// the connected scale — the Decent Scale's LCD sleeps after a few
    /// seconds of host silence and needs a keep-alive every
    /// [`decent_scale::HEARTBEAT_INTERVAL_MS`] ms. The shell schedules
    /// the clock; the core is sans-IO and builds the one-shot command
    /// on demand. Returns [`AppError::UnsupportedOnHardware`] when no
    /// scale or the scale doesn't need a heartbeat
    /// ([`ScaleCapabilities::heartbeat_interval_ms`](de1_scale::ScaleCapabilities::heartbeat_interval_ms)
    /// is `None`).
    ///
    /// While a Half Decent Scale is in SoftSleep the heartbeat is withheld
    /// (an empty output): the scale sleeps with its link kept and must not be
    /// poked awake (decaid sends no keep-alive in SoftSleep). So is one for a
    /// scale turned off with the DE1.
    ///
    /// An Acaia's heartbeat also carries the ident + config handshake until
    /// its first weight frame (scales appendix F-04), hence `&mut self`.
    ///
    /// A heartbeat that only keeps the scale from auto-sleeping (the Bookoo's
    /// keep-awake, [`Scale::heartbeat_only_keeps_awake`]) goes out only while
    /// the DE1 is connected and awake. With the machine asleep, or no DE1 at
    /// all (switched off at the rear switch, so the link dropped and the core
    /// reset), the scale's own auto-off still runs rather than the link
    /// holding it awake all night.
    pub fn scale_heartbeat(&mut self) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_heartbeat", self.scale.codec.as_ref())?;
        if self.scale.dormant() {
            return Ok(CoreOutput::default());
        }
        if scale.heartbeat_command().is_none() {
            return Err(Self::unsupported(
                scale,
                "scale_heartbeat",
                "no heartbeat command",
            ));
        }
        if scale.heartbeat_only_keeps_awake() && !self.machine_awake() {
            return Ok(CoreOutput::default());
        }
        let writes = self
            .scale
            .codec
            .as_mut()
            .and_then(Scale::heartbeat_writes)
            .unwrap_or_default();
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// Build a [`Command`] sequence that powers off the connected scale.
    /// Returns [`AppError::UnsupportedOnHardware`] when no scale or the
    /// scale lacks a host-driven power-off (Decent / Eureka / Solo
    /// support it; everything else returns `None`).
    pub fn power_off_scale(&self) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_power_off", self.scale.codec.as_ref())?;
        let writes = scale
            .power_off_command()
            .ok_or_else(|| Self::unsupported(scale, "scale_power_off", "no power-off command"))?;
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// Cache the user's chosen weight unit for the LCD-enable auto-policy.
    ///
    /// The shell calls this on every settings change to `weightUnit`. The
    /// core is sans-IO and never reaches into the settings store; this
    /// setter is the one-way write-through that keeps the LCD-enable
    /// auto-policy (in [`handle_state`](Self::handle_state)) in sync with
    /// what the shell is showing.
    ///
    /// Note: this only updates the cache; it does *not* re-emit an
    /// LCD-enable write. The shell decides whether to re-emit after a
    /// pref change — call [`enable_decent_scale_lcd`] with the new unit
    /// if the on-scale display should switch immediately.
    pub fn set_weight_unit_pref(&mut self, unit: WeightUnit) {
        self.weight_unit_pref = unit;
    }

    /// The cached weight-unit pref — what the LCD-enable auto-policy uses.
    pub fn weight_unit_pref(&self) -> WeightUnit {
        self.weight_unit_pref
    }

    /// Build a [`Command`] sequence that fires a beep on the connected
    /// scale. Returns [`AppError::UnsupportedOnHardware`] when no scale
    /// or the scale lacks a beep command (Eureka / Solo support it).
    pub fn scale_beep(&self) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_beep", self.scale.codec.as_ref())?;
        let writes = scale
            .beep_command()
            .ok_or_else(|| Self::unsupported(scale, "scale_beep", "no beep command"))?;
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// Build a [`Command`] sequence that explicitly sets the connected
    /// scale's display unit to grams. Eureka / Solo / Difluid expose
    /// this; scales whose unit lives in the LCD-enable bytes (Decent /
    /// Skale) return `None` and the caller gets
    /// [`AppError::UnsupportedOnHardware`]. For scales that only expose
    /// a toggle (Hiroia), call [`toggle_scale_unit`](Self::toggle_scale_unit)
    /// instead.
    pub fn set_scale_unit_grams(&self) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_set_unit_grams", self.scale.codec.as_ref())?;
        let writes = scale.set_unit_grams_command().ok_or_else(|| {
            Self::unsupported(scale, "scale_set_unit_grams", "no set-unit-grams command")
        })?;
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// Build a [`Command`] sequence that toggles the connected scale's
    /// display unit. Hiroia Jimmy is the only scale that exposes a
    /// toggle today; every other scale returns
    /// [`AppError::UnsupportedOnHardware`].
    pub fn toggle_scale_unit(&self) -> Result<CoreOutput, AppError> {
        let scale = Self::scale_for("scale_toggle_unit", self.scale.codec.as_ref())?;
        let writes = scale.toggle_unit_command().ok_or_else(|| {
            Self::unsupported(scale, "scale_toggle_unit", "no toggle-unit command")
        })?;
        let mut out = CoreOutput::default();
        Self::push_scale_writes(&mut out, writes);
        Ok(out)
    }

    /// "Turn the scale off when the DE1 sleeps" for `role`'s scale. Off by
    /// default. See [`scales_off_with_de1`](Self::scales_off_with_de1).
    pub fn set_scale_off_on_sleep(&mut self, role: ScaleRole, enabled: bool) {
        let (setting, slot) = match role {
            ScaleRole::Dose => (
                &mut self.user_session.dose_scale_off_on_sleep,
                &mut self.dose_scale,
            ),
            _ => (&mut self.user_session.scale_off_on_sleep, &mut self.scale),
        };
        *setting = enabled;
        slot.off_due &= enabled;
    }

    /// The DE1 was seen going to sleep, from the app, the machine or a
    /// schedule: with the setting on, `role`'s scale is to be turned off, if
    /// it can be. Never on a link's first report (a DE1 already asleep), and
    /// never on a mirror or while a firmware flash holds the link, whose
    /// writes go nowhere.
    fn scales_off_with_de1(&mut self) {
        if self.read_only || self.firmware_locks_writes() {
            return;
        }
        let can = |slot: &scale_slot::ScaleSlot| {
            !slot.link_down
                && slot
                    .codec
                    .as_ref()
                    .is_some_and(|scale| scale.power_off_command().is_some())
        };
        self.scale.off_due = self.user_session.scale_off_on_sleep && can(&self.scale);
        self.dose_scale.off_due =
            self.user_session.dose_scale_off_on_sleep && can(&self.dose_scale);
    }

    /// Send a power-off that is due, once no shot is open (its drip settle
    /// still reads the scale) and no recipe is being brewed.
    fn send_scales_off(&mut self, now: Duration, out: &mut CoreOutput) {
        if !(self.scale.off_due || self.dose_scale.off_due)
            || self.shot_metrics_open()
            || self.recipe_brewing()
        {
            return;
        }
        for data in self.scale.take_power_off(now) {
            Self::push_scale_write(out, data);
        }
        for data in self.dose_scale.take_power_off(now) {
            out.commands.push(Command::WriteDoseScale { data });
        }
    }

    /// A guided brew is running or paused: its pours may be on either scale.
    fn recipe_brewing(&self) -> bool {
        self.user_session.recipe_run.as_ref().is_some_and(|run| {
            matches!(
                run.phase(),
                de1_domain::RunPhase::Running | de1_domain::RunPhase::Paused
            )
        })
    }

    /// Resolve `&self.scale.codec` for a capability-named feature, returning a
    /// shared `AppError` on a missing scale. Shared by every public
    /// scale-write method below so the "no scale connected" branch has
    /// one home.
    fn scale_for<'a>(feature: &str, scale: Option<&'a Scale>) -> Result<&'a Scale, AppError> {
        scale.ok_or_else(|| AppError::UnsupportedOnHardware {
            feature: feature.to_owned(),
            reason: "no scale is connected".to_owned(),
        })
    }

    /// Build an `AppError::UnsupportedOnHardware` naming the connected
    /// scale and the missing capability — used by the public methods
    /// when [`Scale`]'s capability accessor returns `None`.
    fn unsupported(scale: &Scale, feature: &str, what: &str) -> AppError {
        AppError::UnsupportedOnHardware {
            feature: feature.to_owned(),
            reason: format!("connected scale ({}) has {what}", scale.label()),
        }
    }

    /// Wrap each `&[u8]` in `writes` as a `Command::WriteScale` and push
    /// onto `out`. The capability-driven sibling of the five
    /// `push_X_write` helpers it replaces: callers ask the scale for the
    /// bytes (via `lcd_enable_command`, `power_off_command`, …) and
    /// hand the resulting `Vec` here.
    fn push_scale_writes(out: &mut CoreOutput, writes: Vec<&'static [u8]>) {
        for bytes in writes {
            out.commands.push(Command::WriteScale {
                data: bytes.to_vec(),
            });
        }
    }

    /// Append a [`Command::WriteScale`] for `bytes` to `out`.
    fn push_scale_write(out: &mut CoreOutput, bytes: Vec<u8>) {
        out.commands.push(Command::WriteScale { data: bytes });
    }

    /// Append the connected scale's settings-query bytes (capability-gated;
    /// no-op when the scale doesn't expose a query). Used after every
    /// config write to re-sync the shell view to post-change state.
    fn push_query_settings_command(scale: &Scale, out: &mut CoreOutput) {
        if let Some(bytes) = scale.query_settings_command() {
            Self::push_scale_write(out, bytes);
        }
    }

    /// The shot's dose, grams: the Quick Controls dose, else the profile's,
    /// of the profile the stop targets follow (a running shot's, else the
    /// desired one). `None` with no profile; a dose of 0 (none set) is left
    /// to the scale's range check.
    fn shot_dose_g(&self) -> Option<f32> {
        let (profile, qc) = self.target_source()?;
        Some(qc.dose.unwrap_or(profile.dose))
    }

    /// Give the connected scale the shot's dose when it computes a ratio
    /// itself (a Bookoo Ultra, [`Scale::dose_write`]): on the firmware
    /// becoming known, and on every change of the dose. The scale remembers
    /// what this link was sent, so an unchanged dose is not resent and a
    /// reconnect sends it again. Nothing while writes are gated (a read-only
    /// mirror, a firmware flash), so the dose is not marked sent unsent.
    fn push_scale_dose(&mut self, out: &mut CoreOutput) {
        if self.read_only || self.firmware_locks_writes() {
            return;
        }
        let Some(dose_g) = self.shot_dose_g() else {
            return;
        };
        if let Some(bytes) = self.scale.codec.as_mut().and_then(|s| s.dose_write(dose_g)) {
            Self::push_scale_write(out, bytes);
        }
    }

    /// Emit the one-shot connect-time scale-config queries the first time a
    /// capability-bearing scale reports weight.
    ///
    /// There is no dedicated scale-connected notification, so the queries ride
    /// on the first weight notification — the scale's [`Scale::query_serial_command`]
    /// (anti-mistouch + serial) and [`Scale::query_settings_command`]
    /// (active / enabled modes) are issued once, so the shell's anti-mistouch
    /// toggle and mode selector show live state immediately. Capability-gated
    /// by the methods themselves; guarded by `scale_config_queried` so the
    /// branch fires exactly once per connection.
    ///
    /// The settings only newer firmware has are asked for once more, on the
    /// first weight after the serial reply has told the firmware. Those wait
    /// while a shot or a water pour is on: nothing there needs them.
    fn push_connect_queries_once(&mut self, out: &mut CoreOutput) {
        let busy = self.scale_busy_brewing();
        for bytes in self.scale.connect_queries(busy) {
            Self::push_scale_write(out, bytes);
        }
    }

    /// A shot or a hot-water pour or flush is on, or a shot is about to start.
    pub(crate) fn scale_busy_brewing(&self) -> bool {
        self.session.is_some()
            || self.shot_started.is_some()
            || self.shot_starting()
            || self.water.is_session_in_progress()
    }

    /// The post-subscribe connect handshake the shells run once, right after
    /// subscribing: the scale's connect-init writes (e.g. the Difluid's
    /// [`Scale::connect_writes`] `ENABLE_NOTIFICATIONS` — it streams no weight
    /// until enabled) followed by its settings query. Empty for a weight-only
    /// scale that needs neither. (Kept named `query_scale_settings` for FFI /
    /// shell compatibility — it has always been the post-connect hook; the
    /// connect-init writes ride the same call.)
    pub fn query_scale_settings(&self) -> CoreOutput {
        // Reads are requests *written* to the machine/scale: none may cut in
        // while a firmware flash holds the link (decaid's gate blocks MMR
        // reads too, `firmware_mmr_gate.dart`).
        if let Some(out) = self.refuse_if_firmware_locked("query_scale_settings") {
            return out;
        }
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale.codec {
            Self::push_scale_writes(&mut out, scale.connect_writes());
            // Wake the scale's display at (re)connect. The LCD-enable
            // sequence otherwise rides only a DE1 *Idle transition*
            // (`handle_state`), so a scale that connected while the DE1
            // was already sitting in Idle — or with no DE1 at all — never
            // got its display turned on: a Skale II that dropped and
            // auto-reconnected stayed black until the next sleep/wake
            // cycle (issue #29). Skipped while the DE1 is asleep so the
            // display keeps following the machine's sleep state.
            if !self.machine_asleep() {
                let grams = matches!(self.weight_unit_pref, WeightUnit::Grams);
                if let Some(writes) = scale.lcd_enable_command(grams) {
                    Self::push_scale_writes(&mut out, writes);
                }
                if grams && let Some(writes) = scale.set_unit_grams_command() {
                    Self::push_scale_writes(&mut out, writes);
                }
            }
            if let Some(bytes) = scale.query_settings_command() {
                Self::push_scale_write(&mut out, bytes);
            }
            // Asked again (after a rejected write): the settings read once on
            // this link too. Before that, `push_connect_queries_once` asks.
            if self.scale.extras_queried
                && !self.scale_busy_brewing()
                && let Some(bytes) = scale.query_extra_settings_command()
            {
                Self::push_scale_write(&mut out, bytes);
            }
        }
        out
    }

    /// Whether a DE1 is connected (it has reported a state on the current
    /// link — cleared by an unplanned drop, `de1_link_lost`, as well as by a
    /// reset) and not asleep.
    fn machine_awake(&self) -> bool {
        self.link.state_seen && !self.machine_asleep()
    }

    /// Whether the DE1 last reported Sleep or GoingToSleep. `false` with no
    /// DE1 state yet.
    fn machine_asleep(&self) -> bool {
        matches!(
            self.last_state.map(|s| s.state),
            Some(MachineState::Sleep | MachineState::GoingToSleep)
        )
    }

    /// Build a [`Command`] that sets the connected scale's beeper volume,
    /// clamped to the scale's [`ScaleCapabilities::volume`] range. Empty
    /// [`CoreOutput`] when no scale is connected or the volume isn't
    /// settable. Routed through the per-scale [`Scale::set_volume_command`].
    pub fn set_scale_volume_for(&self, role: ScaleRole, level: u8) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale_slot_for(role).codec
            && let Some(bytes) = scale.set_volume_command(level)
        {
            Self::push_scale_write(&mut out, bytes);
            Self::push_query_settings_command(scale, &mut out);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_volume_for`](Self::set_scale_volume_for) on the cup scale.
    pub fn set_scale_volume(&self, level: u8) -> CoreOutput {
        self.set_scale_volume_for(ScaleRole::Cup, level)
    }

    /// Build a [`Command`] that sets the connected scale's auto-standby
    /// timeout. `minutes` is clamped to the connected scale's
    /// [`ScaleCapabilities::standby`] range. Empty [`CoreOutput`] when the
    /// scale exposes no configurable standby. Routed through
    /// [`Scale::set_standby_command`].
    pub fn set_scale_standby_for(&self, role: ScaleRole, minutes: u8) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale_slot_for(role).codec
            && let Some(bytes) = scale.set_standby_command(minutes)
        {
            Self::push_scale_write(&mut out, bytes);
            Self::push_query_settings_command(scale, &mut out);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_standby_for`](Self::set_scale_standby_for) on the cup scale.
    pub fn set_scale_standby(&self, minutes: u8) -> CoreOutput {
        self.set_scale_standby_for(ScaleRole::Cup, minutes)
    }

    /// Build a [`Command`] that toggles the connected scale's flow
    /// smoothing — empty when the capability is absent. Routed through
    /// [`Scale::set_flow_smoothing_command`].
    pub fn set_scale_flow_smoothing_for(&self, role: ScaleRole, enabled: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale_slot_for(role).codec
            && let Some(bytes) = scale.set_flow_smoothing_command(enabled)
        {
            Self::push_scale_write(&mut out, bytes);
            Self::push_query_settings_command(scale, &mut out);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_flow_smoothing_for`](Self::set_scale_flow_smoothing_for) on the cup scale.
    pub fn set_scale_flow_smoothing(&self, enabled: bool) -> CoreOutput {
        self.set_scale_flow_smoothing_for(ScaleRole::Cup, enabled)
    }

    /// Build a [`Command`] that toggles the connected scale's
    /// anti-mistouch — empty when the capability is absent. Routed
    /// through [`Scale::set_anti_mistouch_command`].
    pub fn set_scale_anti_mistouch_for(&self, role: ScaleRole, enabled: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale_slot_for(role).codec
            && let Some(bytes) = scale.set_anti_mistouch_command(enabled)
        {
            Self::push_scale_write(&mut out, bytes);
            Self::push_query_settings_command(scale, &mut out);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_anti_mistouch_for`](Self::set_scale_anti_mistouch_for) on the cup scale.
    pub fn set_scale_anti_mistouch(&self, enabled: bool) -> CoreOutput {
        self.set_scale_anti_mistouch_for(ScaleRole::Cup, enabled)
    }

    /// Build the [`Command`]s that switch the connected scale to display
    /// mode `mode_id`. Routed through [`Scale::select_mode_command`],
    /// which returns the write sequence the Bookoo Mini requires (the
    /// target mode is enabled first, then the others are disabled —
    /// at least one mode is always enabled mid-sequence). The shell must
    /// perform the returned writes in order.
    pub fn set_scale_mode_for(&self, role: ScaleRole, mode_id: u8) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale_slot_for(role).codec
            && let Some(writes) = scale.select_mode_command(mode_id)
        {
            for bytes in writes {
                Self::push_scale_write(&mut out, bytes);
            }
            Self::push_query_settings_command(scale, &mut out);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_mode_for`](Self::set_scale_mode_for) on the cup scale.
    pub fn set_scale_mode(&self, mode_id: u8) -> CoreOutput {
        self.set_scale_mode_for(ScaleRole::Cup, mode_id)
    }

    /// Build the [`Command`]s that select the connected scale's auto-stop
    /// mode (`0` = flow-stop, `1` = cup-removal, `2` = filter-removal, one of
    /// [`ScaleCapabilities::auto_stop_modes`]). Routed through
    /// [`Scale::set_auto_stop_command`], which picks the frame format the
    /// scale's firmware takes (one write per automatic submode on a Bookoo
    /// Ultra V4); empty [`CoreOutput`] when the capability is absent — on a
    /// Bookoo, until its firmware is known — or `mode_id` is out of range.
    pub fn set_scale_auto_stop(&self, mode_id: u8) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale.codec
            && let Some(writes) = scale.set_auto_stop_command(mode_id)
        {
            for bytes in writes {
                Self::push_scale_write(&mut out, bytes);
            }
            Self::push_query_settings_command(scale, &mut out);
        }
        out
    }

    /// Build the [`Command`] that sets the auto-stop mode (`0` = flow-stop,
    /// `1` = cup-removal, `2` = filter-removal) for one of the connected scale's
    /// [`ScaleCapabilities::auto_stop_targets`] — a Bookoo Ultra on firmware
    /// 4+ sets it separately for timing (`1`) and ratio (`2`) mode — then the
    /// settings query. Empty when the scale has no such target or either id
    /// is unknown. Routed through [`Scale::set_auto_stop_for_command`].
    pub fn set_scale_auto_stop_for(&self, target_id: u8, mode_id: u8) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale.codec
            && let Some(bytes) = scale.set_auto_stop_for_command(target_id, mode_id)
        {
            Self::push_scale_write(&mut out, bytes);
            Self::push_query_settings_command(scale, &mut out);
        }
        out
    }

    /// Build the [`Command`] that sets how the connected scale powers on (an
    /// id of [`ScaleCapabilities::power_on`]). The scale answers with its
    /// setting. Empty when it has none or the id is unknown.
    pub fn set_scale_power_on_for(&self, role: ScaleRole, id: u8) -> CoreOutput {
        let mut out = CoreOutput::default();
        if let Some(scale) = &self.scale_slot_for(role).codec
            && let Some(bytes) = scale.set_power_on_command(id)
        {
            Self::push_scale_write(&mut out, bytes);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_power_on_for`](Self::set_scale_power_on_for) on the cup scale.
    pub fn set_scale_power_on(&self, id: u8) -> CoreOutput {
        self.set_scale_power_on_for(ScaleRole::Cup, id)
    }

    /// Build the [`Command`] that has the connected scale offer one of its
    /// [`ScaleCapabilities::offered_modes`] or not, then the settings query.
    /// It selects no mode. Empty when the scale has no such setting, hasn't
    /// said which modes it offers, or would be left with none.
    pub fn set_scale_mode_offered_for(
        &mut self,
        role: ScaleRole,
        id: u8,
        offered: bool,
    ) -> CoreOutput {
        let mut out = CoreOutput::default();
        let slot = match role {
            ScaleRole::Dose => &mut self.dose_scale,
            _ => &mut self.scale,
        };
        if let Some(scale) = &mut slot.codec
            && let Some(bytes) = scale.set_mode_offered_command(id, offered)
        {
            Self::push_scale_write(&mut out, bytes);
            Self::push_query_settings_command(scale, &mut out);
        }
        self.for_role(role, out)
    }

    /// [`set_scale_mode_offered_for`](Self::set_scale_mode_offered_for) on the
    /// cup scale.
    pub fn set_scale_mode_offered(&mut self, id: u8, offered: bool) -> CoreOutput {
        self.set_scale_mode_offered_for(ScaleRole::Cup, id, offered)
    }

    /// Feed a raw GATT notification: `data` is the characteristic's bytes and
    /// `now_ms` a monotonic millisecond timestamp from the shell.
    ///
    /// `now_ms` stays `u64` at the FFI surface — that is the type the JS /
    /// Kotlin shells naturally pass — and is converted to a [`Duration`] once
    /// here, then handed to the internal handlers and monitors that all speak
    /// `Duration`.
    /// Mark this core as a read-only mirror (secondary) or restore it to a
    /// normal authoritative core. See [`read_only`](Self::read_only).
    pub fn set_read_only(&mut self, value: bool) {
        if self.read_only != value {
            self.cancel_water_follow(None);
            self.invalidate_prepared_state();
            // A mirror runs no vessel step, so tares go unseen (#925).
            self.vessel_cup.zero_unwatched();
            self.vessel_dose.zero_unwatched();
        }
        if !value {
            // A hub's word, or a replay's, went with the role before this one.
            self.set_first_step_guard(None);
        }
        self.read_only = value;
    }

    /// Whether this core is a read-only mirror — see [`set_read_only`](Self::set_read_only).
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Drop every machine/scale write from `out` when this core is a read-only
    /// mirror, leaving its decoded events intact. The [`Command`] enum is
    /// writes-only, so clearing it suppresses exactly the hardware-driving
    /// effects — a secondary decodes the mirrored stream for its UI but never
    /// drives the DE1/scale. A no-op on a normal (authoritative) core.
    fn gate_read_only(&self, mut out: CoreOutput) -> CoreOutput {
        // A running firmware flash owns the link the same way: nothing but
        // its own writes may reach the DE1 (or the radio) until it is done.
        if self.read_only || self.firmware_locks_writes() {
            out.commands.clear();
        }
        out
    }

    /// Feed one notification (or recorded line) from `source`.
    ///
    /// A profile ack ([`Source::De1HeaderAck`] / [`Source::De1FrameAck`])
    /// fed here counts toward whatever upload is running. That is the replay
    /// path: a capture's recorded acks drive its replayed upload, and replay
    /// knows no upload ids. The DE1 sends no profile acks of its own, so live
    /// shells never feed them here: they synthesise each one and pass it to
    /// [`on_profile_write_ack`](Self::on_profile_write_ack) with its upload
    /// id, which drops a superseded upload's ack (round-3 clean check C3 #5).
    pub fn on_notification(&mut self, source: Source, data: &[u8], now_ms: u64) -> CoreOutput {
        self.record_notification(source, data, now_ms);
        self.decode_notification(source, data, now_ms)
    }

    /// [`on_notification`](Self::on_notification) for one grinder
    /// notification ([`Source::GrinderNotify`]), also returning the frames it
    /// recorded in the capture: the driver's redacted, re-serialized ones,
    /// which never hold the grinder's serial or Wi-Fi name. For a shell that
    /// writes its own capture file (Android's `BleSessionRecorder`), so the
    /// file holds what this core's capture holds and never the raw bytes.
    /// Empty on a read-only mirror, with no grinder, or while a message is
    /// still arriving in fragments.
    pub fn on_grinder_notification(
        &mut self,
        data: &[u8],
        now_ms: u64,
    ) -> (CoreOutput, Vec<Vec<u8>>) {
        let frames = self.record_notification(Source::GrinderNotify, data, now_ms);
        (
            self.decode_notification(Source::GrinderNotify, data, now_ms),
            frames,
        )
    }

    /// The capture side of [`on_notification`](Self::on_notification): the
    /// grinder frames recorded (empty for any other source).
    fn record_notification(&mut self, source: Source, data: &[u8], now_ms: u64) -> Vec<Vec<u8>> {
        // Capture side-effect first — the recorder needs the raw notification
        // bytes regardless of whether the decode that follows succeeds, and
        // running it here (rather than at each shell's BLE-manager layer)
        // means the recorder lives in one place and rides the same wasm
        // boundary crossing as the decode. Replay-driven bytes record too:
        // a replayed shot lands in history with its own faithful capture.
        // A read-only mirror (a secondary) does NOT record, though — the shot
        // belongs to the primary, which records the authoritative session; a
        // mirror recording every shot it watches just litters its captures dir
        // and feeds the replay-primary's "newest capture" loop (issue 14).
        if self.read_only {
            return Vec::new();
        }
        // The grinder's bytes go through its driver's redaction first: its
        // serial and Wi-Fi name never reach a capture.
        if source == Source::GrinderNotify {
            return self.capture_grinder(data, now_ms);
        }
        self.capture.record(source, data, now_ms);
        Vec::new()
    }

    /// The decode side of [`on_notification`](Self::on_notification).
    fn decode_notification(&mut self, source: Source, data: &[u8], now_ms: u64) -> CoreOutput {
        self.link.heard |= source.is_from_de1();
        let now = ms_to_duration(now_ms);
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        match source {
            Source::De1State => self.handle_state(data, now, &mut out),
            Source::De1ShotSample => self.handle_sample(data, now, &mut out),
            Source::ScaleWeight => self.handle_scale_weight(data, now, &mut out),
            Source::ScaleCommand => self.handle_scale_command(data, now, &mut out),
            Source::De1WaterLevels => self.handle_water_levels(data, now_ms, &mut out),
            Source::De1Version => self.handle_version(data, &mut out),
            Source::De1MmrRead => self.handle_mmr_read(data, &mut out),
            Source::De1Calibration => Self::handle_calibration(data, &mut out),
            Source::De1ShotSettings => self.handle_shot_settings_read(data, &mut out),
            Source::De1ProfileHeader => self.handle_profile_header_read(data, &mut out),
            Source::De1FrameAck => self.handle_profile_frame_ack(data, now, &mut out),
            Source::De1HeaderAck => self.handle_profile_header_ack(data, now),
            Source::ScaleButton => {
                if let Some(press) = self.scale.codec.as_mut().and_then(|s| s.parse_button(data)) {
                    self.on_scale_button(press, now, &mut out);
                }
            }
            Source::GrinderNotify => self.handle_grinder_notify(data, now_ms, &mut out),
            Source::De1BengleSample => self.handle_bengle_sample(data, now, &mut out),
            Source::ThermometerNotify => self.handle_thermometer_notify(data, now, &mut out),
            Source::ThermometerBattery => self.handle_thermometer_battery(data),
            Source::DoseScaleWeight => self.handle_dose_scale_weight(data, now, &mut out),
            Source::DoseScaleCommand => self.handle_dose_scale_command(data, &mut out),
            Source::ScaleBattery => {
                if let Some(scale) = &mut self.scale.codec {
                    scale.absorb_battery_read(data);
                }
            }
            Source::DoseScaleBattery => {
                if let Some(scale) = &mut self.dose_scale.codec {
                    scale.absorb_battery_read(data);
                }
            }
            Source::DoseScaleButton => {
                if let Some(press) = self
                    .dose_scale
                    .codec
                    .as_mut()
                    .and_then(|s| s.parse_button(data))
                {
                    self.on_dose_scale_button(press, now, &mut out);
                }
            }
        }
        // Any notification advances the clock the `ErrorNoAc` settle runs on
        // (the tank level streams ~2-4 Hz even at idle), and a late firmware
        // read can be what makes an already-settled episode trustworthy.
        self.update_machine_error(now, &mut out);
        // Descale progress advances between substate boundaries that can be
        // seven minutes apart; the tank level's steady stream drives it.
        self.update_maintenance(now, &mut out);
        self.descale_boiler.expire(now);
        self.tell_descale_boiler(&mut out);
        // Any input may have moved the packet (a scale's recovery, a state
        // leaving a flow, a foreign change); notifications keep arriving when
        // a browser tab is hidden and its timers throttle.
        self.milk_update(&mut out);
        self.lift_eco_for_recipe(&mut out);
        self.drive_shot_settings(&mut out, false);
        self.drive_water_follow(&mut out);
        self.tell_wake_pending(&mut out);
        self.save_steam_steps();
        // A flow-calibration write waiting for the machine to go quiet.
        self.flow_cal_pump(&mut out);
        self.gate_read_only(out)
    }

    /// What Brew has selected for the next shot (REVIEW-CORE H3): the bag
    /// snapshot, the profile, the grinder and Brew's grind. Call it whenever
    /// a part changes, the way [`set_desired_profile`](Self::set_desired_profile)
    /// is called; the core freezes a copy when a shot starts — the app's
    /// start or the group head's — and the shot records that copy, so a
    /// change mid-shot or before [`take_stored_shot`](Self::take_stored_shot)
    /// never reaches it. Kept across a [`reset`](Self::reset).
    pub fn set_shot_selections(&mut self, selections: ShotSelections) {
        let before = std::mem::replace(&mut self.user_session.shot_selections, selections);
        self.grinder_apply_selection_changed(&before);
        self.user_session.shot_selections_seeded = true;
        self.refresh_armed_recipe_brew_selections();
    }

    /// [`set_shot_selections`](Self::set_shot_selections) over JSON.
    ///
    /// # Errors
    ///
    /// The JSON error string on malformed selections.
    pub fn set_shot_selections_json(&mut self, selections_json: &str) -> Result<(), String> {
        self.set_shot_selections(de1_domain::parse_shot_selections(selections_json)?);
        Ok(())
    }

    /// The last finished shot as a [`StoredShot`], assembled by the core
    /// ([`de1_domain::assemble_stored_shot`]) from its own record, the
    /// selections it froze at the shot's start, and the shell's `ctx`. Call it on `Event::ShotCompleted` — whatever the
    /// disposition, so an aborted shot's undo can still record it. One-shot:
    /// a second call returns `None`, as does a shot with no telemetry.
    pub fn take_stored_shot(&mut self, ctx: ShotCaptureContext) -> Option<StoredShot> {
        // An attributed capture belongs to the coordinated history commit,
        // never to the old row-only path.
        if !self.pending_recipe_handoffs.is_empty() {
            return None;
        }
        let ended_at = self.pending_grind_ended_at.take();
        let flow_cal_ctx = ctx.clone();
        let shot = de1_domain::assemble_stored_shot(self.pending_shot.take()?, ctx)?;
        self.flow_cal_shot_stored(&shot, &flow_cal_ctx);
        // The shot claims the grind before it; a discard gives it back
        // ([`release_shot_grind`](Self::release_shot_grind)).
        if let Some(at) = ended_at {
            self.claim_taken_grind(&shot.id, at);
        }
        // And the dose capture its start claimed (#664); a discard gives it
        // back ([`release_shot_dose`](Self::release_shot_dose)).
        self.dose_shot_taken(&shot.id);
        Some(shot)
    }

    /// [`take_stored_shot`](Self::take_stored_shot) over JSON: the
    /// `ShotCaptureContext` in, the `StoredShot` (or `null`) out.
    ///
    /// # Errors
    ///
    /// The JSON error string on a malformed context.
    pub fn take_stored_shot_json(&mut self, ctx_json: &str) -> Result<String, String> {
        let ctx = de1_domain::parse_shot_capture_context(ctx_json)?;
        serde_json::to_string(&self.take_stored_shot(ctx)).map_err(|e| e.to_string())
    }

    /// Report how one scale write the shell sent went. After
    /// [`MAX_WRITE_FAILURES`](de1_domain::scale_trust::MAX_WRITE_FAILURES) failures in a row with no reading in
    /// between, emit [`Event::ScaleLinkDead`] (`WritesFailing`) and start the
    /// count over. A reading restarts the count too, so a scale that streams
    /// weight but rejects one command is not torn down over and over. Report
    /// only writes actually sent (a shell that holds writes while the scale is
    /// not ready reports nothing for them). A no-op with no scale.
    pub fn on_scale_write_result(&mut self, ok: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        // One turned off with the DE1 takes no more writes.
        if self.scale.codec.is_none() || self.scale.turned_off.is_some() {
            return out;
        }
        if self.scale.watch.write_result(ok) {
            out.events.push(Event::ScaleLinkDead {
                reason: ScaleLinkDeadReason::WritesFailing,
            });
        }
        out
    }

    /// A flowing espresso whose samples show no flow for
    /// [`QUIET_FLOW_ASK_AFTER`] asks the machine its state, again every
    /// [`QUIET_FLOW_ASK_EVERY`] while that lasts. The DE1 streams samples
    /// in Idle too, at no flow, so a shot whose end the core missed (its
    /// state reports lost) shows as one gone quiet: an Idle answer closes
    /// it as any heard Idle does. A bloom answers Espresso, and nothing
    /// changes (#769).
    fn ask_after_quiet_flow(&mut self, group_flow: f32, now: Duration, out: &mut CoreOutput) {
        // A mirror sends nothing of its own: the hub asks.
        let flowing = !self.read_only
            && self
                .session
                .is_some_and(|s| s.mode == ActiveMode::Espresso && s.flowed);
        if !flowing || group_flow >= de1_domain::stop::FLOW_PROOF_ML_S {
            self.quiet_flow = None;
            return;
        }
        let (since, asked) = self.quiet_flow.get_or_insert((now, None));
        let due = match asked {
            None => now.saturating_sub(*since) >= QUIET_FLOW_ASK_AFTER,
            Some(at) => now.saturating_sub(*at) >= QUIET_FLOW_ASK_EVERY,
        };
        if due {
            *asked = Some(now);
            out.commands.push(Command::ReadState);
        }
    }

    /// Feed a periodic clock tick. Drives the lost-scale watchdog (if a scale
    /// is connected but has not reported weight for [`STALE_AFTER`](de1_domain::scale_trust::STALE_AFTER),
    /// emit [`Event::ScaleStale`] once per stale episode), the steam
    /// eco-mode transition, the profile-upload ack watchdog, the wait for the
    /// machine model, and the repeat of an outstanding re-upload request.
    ///
    /// Both shells tick about once a second while the DE1 link is up or
    /// recovering (and every 250 ms during a guided brew). Everything here
    /// computes from timestamps, so extra or late ticks are harmless.
    pub fn on_tick(&mut self, now_ms: u64) -> CoreOutput {
        let now = ms_to_duration(now_ms);
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        self.report_left_start(&mut out);
        self.poll_scale_watch(now, &mut out);
        self.trail_tick(&mut out.events);
        self.dose_trail_tick(&mut out);
        // The dose scale's watch, and its capture window, connected or not
        // (#664).
        self.poll_dose_scale_watch(now, &mut out);
        self.release_unused_weigh(now, &mut out);
        self.expire_dose_capture(now, &mut out);
        // The grinder's first-reading and silence deadlines, and follow mode
        // (Brew's selections may have changed since the last reading).
        self.tick_grinder(now_ms, &mut out);
        // The milk thermometer's deadlines, the Bengle's target and a finished
        // steam's record (#852).
        self.tick_thermometer(now, &mut out);
        self.milk_update(&mut out);
        self.drive_follow(&mut out);
        // A scale going stale or dead changes the legs with no reading.
        self.refresh_auto_stop_targets();
        // An owed stop is retried on the clock, with no telemetry at all.
        self.enforce_owed_stop(now, &mut out);
        // Before eco's own clock: a recipe's Steam step holds it off.
        self.lift_eco_for_recipe(&mut out);
        for event in self.steam.on_tick(now) {
            self.map_steam_event(event, &mut out);
        }
        // Profile-upload ack timeout — see PROFILE_UPLOAD_ACK_TIMEOUT.
        if let Some(upload) = &self.profile_upload
            && now.saturating_sub(upload.last_progress) >= PROFILE_UPLOAD_ACK_TIMEOUT
        {
            let reason = if upload.header_acked {
                ProfileUploadFailure::AckTimeout {
                    awaiting: upload.expected_acks[upload.next_idx],
                }
            } else {
                ProfileUploadFailure::HeaderNotAcked
            };
            self.fail_profile_upload(reason, &mut out);
        }
        self.tick_parked_upload(now, &mut out);
        self.send_pending_end_of_shot_clear(&mut out);
        // A recipe's Shot step due now becomes the desired profile.
        self.drive_recipe_prepare(&mut out);
        // A due profile-sync retry goes out.
        self.drive_profile_sync(&mut out);
        // An idle-only packet's overdue outcome stops holding the others.
        self.expire_idle_settings(&mut out);
        // A forgotten top-up or calibration sheet gives the timer back.
        self.expire_steam_timers(&mut out);
        // The packet's backstop: a stale scale, or an input change no
        // notification has carried yet.
        self.drive_shot_settings(&mut out, false);
        self.watch_steam_time();
        self.update_machine_error(now, &mut out);
        self.update_maintenance(now, &mut out);
        self.descale_boiler.expire(now);
        self.tell_descale_boiler(&mut out);
        // A request waiting out the profile-download guard goes out.
        self.drive_held_request(&mut out);
        self.expire_prepared_water();
        // A power intent the fence now admits (a guard or an older command
        // waited out).
        self.admit_power(None, None, &mut out);
        // The shot start's deadlines and the post-steam purge.
        self.drive_shot_start(now, &mut out);
        // A scale button's pending LCD-off.
        self.drive_scale_buttons(now, &mut out);
        // The start policy's GhcInfo, re-read while unread (#653).
        self.drive_ghc_read(now, &mut out);
        self.rearm_wake(&mut out);
        // Backstop for the post-stop drip settle (#64): guarantees a deferred
        // completion finalizes on the [`POST_SHOT_SETTLE_MAX`] deadline even if
        // the scale stream stalls (the tick is the shells' periodic watchdog).
        self.maybe_finalize_post_shot_settle(now, &mut out);
        self.send_scales_off(now, &mut out);
        self.drive_water_follow(&mut out);
        self.emit_wake(&mut out);
        self.tell_wake_pending(&mut out);
        self.save_steam_steps();
        // A flow-calibration write waiting for the machine to go quiet.
        self.flow_cal_pump(&mut out);
        self.gate_read_only(out)
    }

    /// Slice the rolling BLE-capture buffer to JSONL covering `[from_ms,
    /// to_ms]`, with the connect-phase identity entries (latest DE1_VERSION /
    /// DE1_STATE / DE1_SHOT_SETTINGS / per-register DE1_MMR_READ + first
    /// SCALE_WEIGHT) prepended ahead of the window so a replay can decode
    /// the bytes that follow, and one META prelude line carrying the scale's
    /// advertised name + DE1 firmware / model / serial when each is known.
    ///
    /// The wire format matches the Android `BleSessionRecorder`, the Rust
    /// `examples/replay.rs` tool, and the web `lib/replay/capture` parser
    /// byte-for-byte: one
    /// `{"t":<ms>,"dir":"in","src":"<NAME>","hex":"<lower-hex>"}` object per
    /// line, with an optional `{"src":"META","meta":{…}}` first line. Empty
    /// when the recorder is empty.
    pub fn capture_slice_jsonl(&self, from_ms: u64, to_ms: u64) -> String {
        let meta = capture::MetaSnapshot {
            first_step_guard: self.first_step.shot,
            ..self.capture.meta_snapshot()
        };
        slice_to_jsonl(&self.capture, &meta, from_ms, to_ms)
    }

    /// Drop every captured entry — used by the shell on BLE disconnect, where
    /// the live session is gone but the rest of the core (settings, history,
    /// the active profile, …) must stay intact. Distinct from
    /// [`reset`](Self::reset), which wipes everything.
    pub fn capture_clear(&mut self) {
        self.capture.clear();
    }

    /// Send a Bengle end-of-shot weight clear that a firmware flash refused
    /// at the model reply, once the flash no longer holds the link.
    fn send_pending_end_of_shot_clear(&mut self, out: &mut CoreOutput) {
        if self.end_of_shot_clear_pending && !self.firmware_locks_writes() {
            self.end_of_shot_clear_pending = false;
            out.commands.push(end_of_shot_weight_clear());
        }
    }

    /// The DE1's BLE link dropped unexpectedly (the shells' auto-reconnect is
    /// about to start) — the session state is kept so a reconnect can resume
    /// a running shot, but the scale's on-device timer is stopped if it was
    /// running (Decenza `29878266`: the scale is a separate link and kept
    /// counting with no machine behind it). Gated, like every other stop
    /// site, on the timer actually running — a drop from Idle or Sleep sends
    /// nothing, so a timer the user started by hand on the scale is left
    /// alone — and latched to one stop per outage. The tank-level filter is
    /// re-seeded on reconnect (Decenza resets it on disconnect). A profile
    /// upload the drop cut short fails at once
    /// ([`ProfileUploadFailure::Aborted`]), so the reconnect's sync upload need
    /// not wait for its ack timeout.
    pub fn de1_link_lost(&mut self) -> CoreOutput {
        self.firmware_flash_link_lost();
        let mut out = CoreOutput::default();
        // An outage runs from the first drop: a reconnect that fails before
        // any state arrives is the same outage.
        if self.link.state_seen || self.link.lost_at.is_none() {
            self.link.lost_at = Some(self.clock);
        }
        // A shell holds a queued write for 5 s (Android) or 10 s (web): one
        // left queued could land on the next link.
        out.commands.push(Command::CancelStop);
        // A new connection generation: what was pushed is forgotten.
        self.link_lost_session(&mut out);
        self.milk_link_lost(&mut out);
        self.stop_scale_timer_for_link_loss(&mut out);
        if self.shot_started.is_some()
            && self.flow_started.is_none()
            && self.sample_flow_at.is_none()
        {
            self.pre_flow_unwatched = true;
        }
        self.hidden_pour.forget();
        self.steam.link_lost(self.clock);
        self.tank_level.reset();
        // The tank may be refilled while the link is down: warn afresh.
        self.low_water.rearm();
        self.abandon_maintenance(&mut out);
        self.descale_boiler = de1_domain::DescaleBoilerTracker::default();
        self.tell_descale_boiler(&mut out);
        self.shot_start_lost_link(&mut out);
        self.held_request_lost_link(&mut out);
        self.forget_steam_rinse();
        self.settle_ghc_read();
        // An upload in flight cannot finish over a dead link: fail it now so
        // the reconnect's sync upload need not wait for its ack timeout. The
        // sync ignores the failure — it belongs to the generation just ended.
        if self.profile_upload_in_progress() {
            self.fail_profile_upload(ProfileUploadFailure::Aborted, &mut out);
        }
        self.idle_sleep.link(false);
        // Flow calibration's link state: nothing may be written for, or
        // confirmed by, the link that went (#674).
        self.flow_cal.link_dropped();
        // What the Steam card showed of that link goes (#848).
        self.steam_milk_update(&mut out);
        self.gate_read_only(out)
    }

    /// Push one scale-timer stop when the DE1 link goes away mid-flow — see
    /// [`de1_link_lost`](Self::de1_link_lost). `flow_started` is exactly the
    /// window in which the core has started the scale's timer.
    fn stop_scale_timer_for_link_loss(&mut self, out: &mut CoreOutput) {
        if self.flow_started.is_some()
            && !self.shot_began_unseen
            && !self.scale_timer_stopped_for_drop
        {
            self.scale_timer_stopped_for_drop = true;
            self.stop_shot_timer(out);
        }
    }

    /// Discard all session state — e.g. on disconnect. The connected scale and
    /// armed auto-stop targets are cleared too, and the capture rolling
    /// buffer is wiped (a fresh [`CaptureRecorder`] is part of
    /// [`CremaCore::new`]).
    ///
    /// Returns what a teardown can carry: a stop for the scale's timer when
    /// the DE1 went away mid-shot (Decenza `29878266`) — the scale link
    /// usually survives a DE1 drop, and without it the on-scale clock keeps
    /// counting — and the `ShotCompleted` of a shot still in its drip settle
    /// (#320), whose stored shot stays for
    /// [`take_stored_shot`](Self::take_stored_shot).
    pub fn reset(&mut self) -> CoreOutput {
        // A reset is the shells' disconnect path: tell a running flash, and
        // carry it across the rebuild (see the `firmware_flash` field).
        self.firmware_flash_link_lost();
        let firmware_flash = self.firmware_flash.take();
        let mut out = CoreOutput::default();
        // A shot in its drip settle is complete: finalize it with the weight
        // seen so far, so a Disconnect in the 3 s after a shot keeps it
        // (#320). Its stored shot survives the rebuild for the shell's
        // `take_stored_shot`. The drip was cut short, so it trains nothing.
        if let Some(mut settle) = self.post_shot_settle.take() {
            settle.learn_drip = false;
            let now = self.clock;
            self.finalize_shot_completed(settle, now, &mut out);
        }
        self.recipe_shot_lost(self.clock);
        self.recipe_rowless_lost();
        let pending_shot = self.pending_shot.take();
        let pending_recipe_handoffs = std::mem::take(&mut self.pending_recipe_handoffs);
        let recipe_capture_seq = self.recipe_capture_seq;
        let capture_owner = self.capture_owner;
        let recipe_write_behind = self.recipe_write_behind.take();
        let recipe_refused_said = self.recipe_refused_said.take();
        // No session survives a reset, so no stop is owed.
        out.commands.push(Command::CancelStop);
        self.stop_scale_timer_for_link_loss(&mut out);
        if self.timer_switch.is_some() {
            self.end_timer_switch(&mut out);
        }
        self.abandon_maintenance(&mut out);
        self.descale_boiler = de1_domain::DescaleBoilerTracker::default();
        self.tell_descale_boiler(&mut out);
        // A pending shot start is over; its settings are user config.
        self.abandon_shot_start(&mut out);
        // The scale-button map is the user's; the rest is the scale link's,
        // which outlives a DE1 reset like the codec below.
        let scale_buttons = std::mem::take(&mut self.scale_buttons);
        // The profile sync keeps the desired profile (user intent) and starts a
        // new connection generation; it is never persisted, so a restart
        // starts empty and the next connect uploads.
        self.link_lost_session(&mut out);
        let profile_sync = std::mem::take(&mut self.profile_sync);
        // The link session too: a generation set back to 0 could match a late
        // upload result from before the reset (F7.3's stale-result rule).
        let link = LinkSession {
            lost_at: None,
            ..self.link
        };
        // `read_only` is a device-role config (this core is a secondary mirror),
        // not session/shot state — it must survive a reset, else a reconnect
        // (the BLE manager resets the core on every disconnect) would turn the
        // mirror back into an authoritative core mid-session and resume driving
        // hardware. Carry it across the rebuild.
        let read_only = self.read_only;
        // The scale registration is a *device* link the shell owns, not DE1
        // session state: the BLE managers reset the core on a DE1 drop while
        // the scale link stays up, and nothing re-identifies the scale until
        // its own reconnect — leaving weight decoding dead and SAW unable to
        // arm on every shot after a DE1 reconnect (issue #15). Carry the codec
        // (and its one-shot config-query latch) across; the scale's own drop
        // path ([`disconnect_scale`](Self::disconnect_scale)) still clears it.
        let scale = self.scale.across_de1_reset(self.clock);
        // The dose scale is a device link too (#664), and its follow is the
        // user's weigh, not DE1 state.
        let dose_scale = self.dose_scale.across_de1_reset(self.clock);
        let dose_follow = std::mem::take(&mut self.dose_follow);
        // The vessels are on the scales, which outlive the DE1 link (#669).
        let containers = std::mem::take(&mut self.containers);
        let container_last_used = std::mem::take(&mut self.container_last_used);
        let vessel_cup = std::mem::replace(
            &mut self.vessel_cup,
            vessel::VesselSlot::new(de1_domain::ScaleRole::Cup),
        );
        let vessel_dose = std::mem::replace(
            &mut self.vessel_dose,
            vessel::VesselSlot::new(de1_domain::ScaleRole::Dose),
        );
        // Brew's weight tile keeps its phase: the scales outlive the DE1 link,
        // and a shot cut off by the drop leaves it on the next idle state.
        let weight_chip = std::mem::take(&mut self.weight_chip);
        let dose_buttons = std::mem::take(&mut self.dose_buttons);
        let wall_offset_ms = self.wall_offset_ms;
        // The grinder is a device link too, with its own drop path
        // ([`disconnect_grinder`](Self::disconnect_grinder)).
        let grinder = std::mem::take(&mut self.grinder);
        // The learned warm-ups are user data too; the warm-up in progress
        // went with the link (#671).
        let mut warmup = std::mem::take(&mut self.warmup);
        warmup.link_lost(duration_to_ms(self.clock), &mut out.events);
        // The steam calibration, its stops and the time set from milk are
        // user data too; the serial and an open steam session went with the
        // link (#847).
        let mut steam_milk = std::mem::take(&mut self.steam_milk);
        steam_milk.link_lost();
        // The thermometer is its own link, and a finished steam still waits
        // for its record; the running one and the wired probe went (#852).
        let mut milk_probe = std::mem::take(&mut self.milk_probe);
        milk_probe.reset();
        // The flow-calibration ledger is user data too, and a finished
        // shot's draft row waits for `take_stored_shot` like `pending_shot`;
        // the multiplier read-back belonged to the link.
        let mut flow_cal = std::mem::take(&mut self.flow_cal);
        flow_cal.link_lost();
        // The active profile's beverage type describes what the DE1 still
        // holds — a reconnect doesn't change the loaded profile, and losing
        // it would mis-record the next cleaning run as a shot.
        let active_beverage_type = self.active_beverage_type;
        let step_weight = std::mem::take(&mut self.step_weight);
        let first_step = self.first_step.across_reset();
        // Only its mark is left: a pour the DE1 goes on with is still behind it.
        let water_limit = std::mem::take(&mut self.water_limit);
        let water_follow = self.water_follow.across_reset();
        // The scale outlives the DE1 link, and a tare on it still ends.
        let scale_trail = std::mem::take(&mut self.scale_trail);
        // Held for the end of a shot the DE1 may still be pulling: kept
        // unapplied until the machine is seen out of Espresso.
        let held_activation = self.held_activation.take();
        // The low-water threshold is a user preference; the warning itself
        // re-arms for the next link.
        let water_warn_ml = self.low_water.warn_ml();
        // The idle-sleep timer holds user config and the idle episode (a
        // machine asleep before the drop must not be re-slept after it).
        let mut idle_sleep = std::mem::take(&mut self.idle_sleep);
        idle_sleep.link(false);
        // The schedule is user configuration; what fired stays fired, and a
        // wake or sleep waiting for the link waits on across the drop. A
        // Bengle gets its windows again on the next link.
        let schedule = std::mem::take(&mut self.schedule);
        let schedule_runner = std::mem::take(&mut self.schedule_runner);
        let power_intent = self.power_intent;
        let power_seq = self.power_seq;
        let power_ends = std::mem::take(&mut self.power_ends);
        let power_auth = std::mem::take(&mut self.power_auth);
        // Upload numbers stay unique across a reconnect (see the field).
        let next_upload_id = self.next_upload_id;
        // A diagnostic: a reconnect doesn't make a byte new again.
        let unknown_substates_reported = std::mem::take(&mut self.unknown_substates_reported);
        // Cup, guided run, selections, preferences and learned SAW data are
        // carried as one user session, with no link state in it.
        let user_session = std::mem::take(&mut self.user_session);
        // Brew's pick is the user's, and the shells send it only when it
        // changes (#1216).
        let picked_brew = self.picked_brew.take();
        let recipe_picked = self.recipe_picked.take();
        let picked_shot = self.picked_shot.take();
        // The clock is the shells' monotonic time: a rebuilt core that went
        // back to zero stamped a request made before its next input from 0,
        // so the request's hold of machine writes had lapsed by then (#1090).
        let clock = self.clock;
        *self = CremaCore::new();
        self.clock = clock;
        self.user_session = user_session;
        self.picked_brew = picked_brew;
        self.recipe_picked = recipe_picked;
        self.picked_shot = picked_shot;
        self.pending_shot = pending_shot;
        self.pending_recipe_handoffs = pending_recipe_handoffs;
        self.recipe_capture_seq = recipe_capture_seq;
        self.capture_owner = capture_owner;
        self.recipe_write_behind = recipe_write_behind;
        self.recipe_refused_said = recipe_refused_said;
        self.next_upload_id = next_upload_id;
        self.unknown_substates_reported = unknown_substates_reported;
        self.scale_buttons = scale_buttons;
        self.idle_sleep = idle_sleep;
        self.schedule = schedule;
        self.schedule_runner = schedule_runner;
        self.power_intent = power_intent;
        self.power_seq = power_seq;
        self.power_ends = power_ends;
        self.power_auth = power_auth;
        self.firmware_flash = firmware_flash;
        self.read_only = read_only;
        self.scale = scale;
        self.dose_scale = dose_scale;
        self.dose_follow = dose_follow;
        self.containers = containers;
        self.container_last_used = container_last_used;
        self.vessel_cup = vessel_cup;
        self.vessel_dose = vessel_dose;
        self.weight_chip = weight_chip;
        self.dose_buttons = dose_buttons;
        self.wall_offset_ms = wall_offset_ms;
        self.grinder = grinder;
        self.warmup = warmup;
        self.steam_milk = steam_milk;
        self.milk_probe = milk_probe;
        self.flow_cal = flow_cal;
        self.active_beverage_type = active_beverage_type;
        self.step_weight = step_weight;
        self.first_step = first_step;
        self.water_limit = water_limit;
        self.water_follow = water_follow;
        self.scale_trail = scale_trail;
        self.held_activation = held_activation;
        self.low_water.set_warn_ml(water_warn_ml);
        self.profile_sync = profile_sync;
        self.link = link;
        // The DE1's GhcInfo went with the link: no app start until the next
        // one is read (#653).
        if !self.read_only {
            out.events.push(Event::StartPolicyChanged {
                policy: self.start_policy(),
            });
        }
        // The wired probe went with the link, and nothing may tick this core
        // again until the next one (#853).
        self.milk_show(&mut out);
        // So did the calibration sheet's timer (#848).
        self.steam_milk_update(&mut out);
        self.gate_read_only(out)
    }

    /// Turn the steam heater off for the length of a maintenance cycle (de1app
    /// `dd5ebda4`, `update_de1_state`): on entering Clean / Descale /
    /// AirPurge from any other state, re-send the steam / hot-water settings
    /// with a 0 °C steam target (the persistent setting is untouched — the
    /// override lives in [`desired_shot_settings`](Self::desired_shot_settings));
    /// on leaving, re-send the normal settings so the wand returns to the
    /// user's real target. Skipped when the core has no settings baseline yet
    /// (nothing read, nothing set) — a write from defaults would clobber the
    /// machine's other fields.
    fn steam_off_for_maintenance(
        &mut self,
        prev: Option<MachineState>,
        next: MachineState,
        out: &mut CoreOutput,
    ) {
        let is_maintenance = |s: MachineState| {
            matches!(
                s,
                MachineState::Clean | MachineState::Descale | MachineState::AirPurge
            )
        };
        let entering = is_maintenance(next) && !prev.is_some_and(is_maintenance);
        let leaving = !is_maintenance(next) && self.maintenance_steam_off;
        if !(entering || leaving) {
            return;
        }
        self.maintenance_steam_off = entering;
        // Maintenance states aren't flow states, so this goes out now.
        self.drive_shot_settings(out, false);
    }

    /// Whether the machine heats the steam boiler: not asleep, not during a
    /// maintenance cycle, and not with a 0 °C steam target. Unread settings
    /// don't say, and count as off: the boiler's own fall then shows it.
    fn steam_heater_on(&self) -> bool {
        let asleep = self
            .last_state
            .is_some_and(|s| matches!(s.state, MachineState::Sleep | MachineState::GoingToSleep));
        !asleep
            && !self.maintenance_steam_off
            && self
                .steam_hotwater_settings
                .as_ref()
                .is_some_and(|s| s.steam_temp_c > 0.0)
    }

    /// Emit [`Event::DescaleBoilerChanged`] when it did.
    fn tell_descale_boiler(&mut self, out: &mut CoreOutput) {
        let boiler = self.descale_boiler.now();
        if std::mem::replace(&mut self.descale_boiler_told, boiler) != boiler {
            out.events.push(Event::DescaleBoilerChanged { boiler });
        }
    }

    /// Emit [`Event::MachineErrorChanged`] when the fault the shells should
    /// surface changes. Every `Error*` substate is surfaced at once except
    /// `ErrorNoAc`, which needs firmware ≥ [`NO_AC_MIN_FIRMWARE`] *and* an
    /// episode that has lasted [`NO_AC_SETTLE`] (Decenza `98215217`,
    /// `b8d625ba`): the DE1 reports it for a few seconds on every wake /
    /// warm-up with the switch plainly on. Once surfaced it stays latched
    /// for the rest of the episode. Runs after every notification and tick,
    /// so the settle resolves without a dedicated timer.
    fn update_machine_error(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(info) = self.last_state else {
            return;
        };
        let surfaced = if info.substate == SubState::ErrorNoAc {
            let settled = self
                .no_ac_since
                .is_some_and(|since| now.saturating_sub(since) >= NO_AC_SETTLE);
            let trusted = self
                .de1_firmware_build
                .is_some_and(|build| build >= NO_AC_MIN_FIRMWARE);
            (settled && trusted).then_some(SubState::ErrorNoAc)
        } else if info.substate.is_error() {
            Some(info.substate)
        } else {
            None
        };
        if surfaced != self.reported_machine_error {
            self.reported_machine_error = surfaced;
            out.events.push(Event::MachineErrorChanged {
                state: info.state,
                substate: info.substate,
                message: surfaced
                    .and_then(SubState::error_message)
                    .map(str::to_owned),
            });
        }
    }

    /// Decode and process a `StateInfo` notification.
    fn handle_state(&mut self, data: &[u8], now: Duration, out: &mut CoreOutput) {
        let info = match StateInfo::parse(data, self.de1_machine_model) {
            Ok(info) => info,
            Err(e) => {
                // A state this core can't read is not a known Idle.
                self.cancel_water_follow(Some(de1_domain::water_follow::FollowWait::Missed));
                out.events.push(Event::DecodeError {
                    message: e.to_string(),
                });
                return;
            }
        };
        // A steam rinse this core asked for stays one when the firmware
        // reports it as Steam (build 1359; Decenza `063464fb`).
        let info = self.read_requested_rinse(info);
        if self.last_state != Some(info) {
            self.invalidate_prepared_state();
        }
        if info.substate == SubState::Unknown
            && let Some(&byte) = data.get(1)
            && self.unknown_substates_reported.insert(byte)
        {
            out.events.push(Event::UnknownMachineByte { byte });
        }
        self.state_before_model = self
            .de1_machine_model
            .is_none()
            .then(|| data.first_chunk().copied())
            .flatten();
        let first_on_link = self.link_state_seen(info, out);
        self.flow_cal_state_report(info.state);
        // The start policy needs GhcInfo: ask again if the shells' read
        // doesn't land (#653).
        if first_on_link {
            self.arm_ghc_read();
        }
        // A steam session's stop, before this report can close it (#847).
        self.steam_milk_note_stop();
        let (session, change) = Session::on_state(self.session, info, first_on_link);
        self.session = session;
        if change != SessionChange::Kept {
            self.steam_milk_session_changed();
            self.quiet_flow = None;
        }
        if info.state == MachineState::Espresso && is_pre_flow(info.substate) {
            self.pre_flow_unwatched = false;
        }
        // The user's zero waits on the session it was taken for.
        if change != SessionChange::Kept {
            self.users_zero_pending = false;
        }
        // A closed or replaced session owes nothing: a stop still queued would
        // land on whatever the machine does next (§3.3).
        // Except the person's Stop for whatever runs now.
        if matches!(change, SessionChange::Closed | SessionChange::Replaced) {
            self.carried_user_stop = false;
            if !self.carry_current_stop(now) {
                out.commands.push(Command::CancelStop);
            }
            self.outage_check = None;
        }
        if change == SessionChange::Kept {
            self.stop_on_state(info, now, out);
            if first_on_link {
                self.stop_on_return(info, now, out);
            }
        }
        // The flow is known, unless a sample's frame must still tell.
        if self.outage_check.is_none() {
            self.keep_current_stop();
        }
        let changed = self.last_state != Some(info);
        self.note_report_for_found_wake(first_on_link, info.state);
        // The shells forget the state when the link drops (their idle-only
        // write guards read it): the first report on each link reaches
        // them, even one repeating the state from before the drop (#1095).
        if first_on_link && !changed {
            out.events.push(Event::MachineStateChanged {
                state: info.state,
                substate: info.substate,
            });
        }
        let power_prev = (!first_on_link)
            .then_some(self.last_state)
            .flatten()
            .map(|s| s.state);
        // The idle-sleep timer forgets the state on a link drop: the first
        // report on each link reaches it, even one repeating the state from
        // before the drop, or an expired timer would wait on StateUnknown
        // (and an unattended wake on its report) for good.
        if changed || first_on_link {
            self.idle_sleep.machine_state(info.state, info.substate);
        }
        // A cycle still in the step it was in before the link dropped.
        if first_on_link && !changed && de1_domain::is_maintenance_state(info.state) {
            self.descale.on_state(None, info, now);
            self.advance_maintenance(info, now, out);
        }
        if changed {
            let prev_info = self.last_state;
            let prev_state = prev_info.map(|s| s.state);
            self.last_state = Some(info);
            // The DE1 going to sleep parks an armed recipe (§3.12).
            let asleep =
                |s: MachineState| matches!(s, MachineState::Sleep | MachineState::GoingToSleep);
            if asleep(info.state) && !prev_state.is_some_and(asleep) {
                self.recipe_de1_slept(now);
            }
            // A link's first state says nothing about when it began.
            self.descale
                .on_state(prev_info.filter(|_| !first_on_link), info, now);
            self.advance_maintenance(info, now, out);
            out.events.push(Event::MachineStateChanged {
                state: info.state,
                substate: info.substate,
            });
            // A read-only mirror shows the hub's time to ready, never its own.
            if !self.read_only {
                let flashing = self.firmware_locks_writes();
                self.warmup.on_state(
                    prev_info,
                    info,
                    flashing,
                    duration_to_ms(now),
                    &mut out.events,
                );
            }
            // A profile upload deferred while the machine was busy (or its
            // state unknown) goes out once it is idle — after the flow that
            // cut an upload short, never during it (Decenza `aa8232e6`).
            self.drive_profile_sync(out);
            // "Turn the scale off when the DE1 sleeps" (X109): only a move to
            // sleep seen on this link, as decaid acts only on a known
            // idle-to-sleeping (`de1_state_manager.dart`). The writes go out
            // below, once a shot this ends is recorded.
            if info.state == MachineState::Sleep {
                if !first_on_link && prev_state.is_some_and(|s| s != MachineState::Sleep) {
                    self.scales_off_with_de1();
                }
            } else if info.state != MachineState::GoingToSleep {
                self.scale.de1_awake(now);
                self.dose_scale.de1_awake(now);
            }
            // Reactive scale auto-policy on state-entry. Capability-driven:
            // for each transition we ask the connected scale for the bytes
            // (via `lcd_enable_command` / `lcd_disable_command` /
            // `set_unit_grams_command` / `power_off_command`); scales that
            // don't expose the capability stay silent. Fires on state
            // *entry* — not on every tick — via the prev-state guard.
            if prev_state != Some(info.state)
                && let Some(scale) = self.scale.codec.as_ref()
            {
                let grams = matches!(self.weight_unit_pref, WeightUnit::Grams);
                // Wake an HDS from SoftSleep on any entry that isn't a sleep:
                // `0A 04 00`, then the display (decaid `_runWakeDisplay`).
                // Idle's arm below sends the LCD-enable; other states get it
                // here. The stale watchdog restarts from the wake.
                if !matches!(info.state, MachineState::Sleep | MachineState::GoingToSleep)
                    && let Some(wake) = self.scale.hds.as_mut().and_then(HdsNegotiation::wake)
                {
                    Self::push_scale_write(out, wake.to_vec());
                    self.scale.watch.woken(now);
                    if info.state != MachineState::Idle
                        && let Some(writes) = scale.lcd_enable_command(grams)
                    {
                        Self::push_scale_writes(out, writes);
                    }
                }
                match info.state {
                    // The LCD-enable bytes follow the user's chosen weight
                    // unit, cached on the core by the shell via
                    // `set_weight_unit_pref` — so an Idle entry picks the
                    // right variant to match what the shell is showing.
                    MachineState::Idle => {
                        if let Some(writes) = scale.lcd_enable_command(grams) {
                            Self::push_scale_writes(out, writes);
                        }
                        // Independent of LCD: when the pref is grams,
                        // explicit "set to grams" scales (Eureka / Solo /
                        // Difluid) get nudged so the on-scale display
                        // unit follows the shell's unit.
                        if grams && let Some(writes) = scale.set_unit_grams_command() {
                            Self::push_scale_writes(out, writes);
                        }
                    }
                    // An HDS on firmware >= 3 goes to SoftSleep instead of
                    // LCD-off / power-off: the link and subscription stay up,
                    // so the DE1's wake needs no reconnect (decaid
                    // `sleepDisplay`, `46e8c224`). Not one about to be turned
                    // off.
                    MachineState::Sleep
                        if !self.scale.off_due
                            && let Some(writes) = self
                                .scale
                                .hds
                                .as_mut()
                                .and_then(HdsNegotiation::enter_sleep) =>
                    {
                        for write in writes {
                            Self::push_scale_write(out, write.to_vec());
                        }
                    }
                    MachineState::Sleep => {
                        if let Some(writes) = scale.lcd_disable_command() {
                            Self::push_scale_writes(out, writes);
                        }
                    }
                    _ => {}
                }
            }
            self.steam_off_for_maintenance(prev_state, info.state, out);
            // Espresso ends a requested start, or tells of a group-head one.
            self.start_on_state_entry(prev_state, info.state, out);
        }
        // `ErrorNoAc` episode clock — see [`update_machine_error`].
        if info.substate == SubState::ErrorNoAc {
            self.no_ac_since.get_or_insert(now);
        } else {
            self.no_ac_since = None;
        }
        // A new pour in the same mode: the monitor completes the old one and
        // starts this, so every per-shot reset runs on the one path.
        let split = change == SessionChange::Replaced;
        let events = if split {
            self.monitor.split(info, now)
        } else {
            self.monitor.on_state_info(info, now)
        };
        for event in events {
            self.map_shot_event(event, now, out);
        }
        // Out of Espresso with no shot tracked (a reconnect that finds the
        // machine idle, or a shot whose end was missed): nothing still runs
        // on the old program, so what was held applies.
        if info.state != MachineState::Espresso
            && !self.monitor.is_shot_in_progress()
            && self.post_shot_settle.is_none()
        {
            self.release_held_activation();
            // And a dose weigh held for that shot (#664): after a reset or a
            // relaunch mid-pour it waits here, not for the pour still
            // running.
            if self.shot_cup.is_none() && !self.recipe_shot_starting() {
                self.dose_shot_completed(now, out);
            }
            // A shot whose end was missed leaves the weight tile once.
            if self.weight_chip.running() {
                self.weight_chip.shot_ended(duration_to_ms(now));
            }
        }
        self.begin_flow_on_unknown(now, out);
        let events = if split {
            self.water.split(info, now)
        } else {
            self.water.on_state_info(info, now)
        };
        for event in events {
            self.map_water_event(event, now, out);
        }
        let events = if split {
            self.steam.split(info, now)
        } else {
            self.steam.on_state_info(info, now)
        };
        for event in events {
            let ended = matches!(event, SteamEvent::Completed(_));
            self.map_steam_event(event, out);
            // The post-steam auto-purge (the `steam_purge` setting), for an
            // end seen as it came: after an outage the steam may be long
            // over, and a hand or a jug under the group. That only closes
            // the record (X82).
            if ended && !first_on_link {
                self.arm_auto_purge(out);
            }
        }
        self.milk_steam_state(info, now);
        // A weigh made mid-steam is set once the DE1 is idle again (#847).
        self.steam_milk_update(out);
        self.enforce_owed_stop(now, out);
        // The power intent: settled by this report, then admitted if it can
        // go now (after everything above has had its say on the state).
        if changed || first_on_link {
            self.power_on_report(power_prev, info.state, out);
        }
        self.follow_shot_ending(info, now, out);
        self.follow_on_state(info.state, now, out);
        self.send_scales_off(now, out);
    }

    /// Decode and process a `ShotSample` telemetry notification.
    fn handle_sample(&mut self, data: &[u8], now: Duration, out: &mut CoreOutput) {
        let mut sample = match ShotSample::parse(data) {
            Ok(sample) => sample,
            Err(e) => {
                out.events.push(Event::DecodeError {
                    message: e.to_string(),
                });
                return;
            }
        };
        let continuous = self
            .last_sample_at
            .is_none_or(|then| now.saturating_sub(then).as_secs_f32() <= MAX_COUNTED_GAP_S);
        self.last_sample_at = Some(now);
        self.descale_boiler
            .on_sample(sample.steam_temp, self.steam_heater_on(), now);
        self.ask_after_quiet_flow(sample.group_flow, now, out);
        // Proof of flow counts before anything this sample sends.
        self.note_flow_proof(sample.group_flow);
        // Two in a row, as for the retry's proof of flow, and only once the
        // tail of an earlier flow has died. With pressure too: FinalHeating
        // runs 1 to 3.4 ml/s through the group at 0 bar with nothing reaching
        // the cup (REVIEW-404 M3).
        let flowing = sample.group_flow >= de1_domain::stop::FLOW_PROOF_ML_S
            && sample.group_pressure >= SAMPLE_FLOW_BAR;
        self.sample_flow_run = match self.sample_flow_run {
            _ if !flowing => Some(0),
            Some(run) => Some(run.saturating_add(1)),
            None => None,
        };
        if self.shot_started.is_some()
            && self.sample_flow_at.is_none()
            && self
                .sample_flow_run
                .is_some_and(|run| run >= de1_domain::stop::FLOW_PROOF_SAMPLES)
        {
            self.sample_flow_at = Some(now);
            // The pre-flow tares end here too: a late-cup re-tare would zero
            // the coffee. A shot-start tare still waiting fires now, as at
            // first flow.
            if self.flow_started.is_none() && self.auto_tare_pending {
                self.fire_shot_start_tare_late(now, out);
            }
            self.check_at_first_flow(now);
        }
        // A link's first espresso state waits for this sample's frame: a lower
        // one is a new shot, begun unseen during the outage. On a link that's
        // up, a lower frame is a boundary the lost states missed.
        if self.monitor.is_shot_in_progress()
            && self.settle_frame(sample.frame_number, now, out)
            && let Some(info) = self.last_state
        {
            for event in self.monitor.split(info, now) {
                self.map_shot_event(event, now, out);
            }
            self.begin_flow_on_unknown(now, out);
        }
        // On a link that's up, the frame follows the shot. Before the link's
        // first state, samples are still the outage's and may be another
        // flow's: they only raise it, since the same shot's frame never goes
        // back (#427: hot water's frame 0, heard with its states lost, matched
        // the next shot's). Only a sample in flow counts, by its own pressure
        // and flow as well as the substate: the DE1 reports the last shot's
        // frame until flow begins on frame 0 (the captures: frame 3 or 4 in
        // FinalHeating, at 0 bar), and an unnamed substate or a late sample
        // mustn't carry it in (REVIEW-438).
        let in_flow = flowing
            && self
                .last_state
                .is_some_and(|s| de1_domain::session::may_flow(s.substate));
        if self.monitor.is_shot_in_progress()
            && in_flow
            && (self.link.state_seen || self.last_frame.is_none_or(|f| sample.frame_number > f))
        {
            self.last_frame = Some(sample.frame_number);
        }
        // A skip needs telemetry newer than its last write.
        self.step_weight.on_evidence(now);
        // The mixed-frame skip deferral reads the live pressure / flow.
        self.step_weight
            .on_sensors(sample.group_pressure, sample.group_flow);
        // From here on the frame is the profile's step, not the machine's:
        // everything above compares the machine's own numbers.
        let machine_frame = sample.frame_number;
        sample.frame_number = self.first_step.profile_step(machine_frame);
        for event in self.monitor.on_sample(&sample, now) {
            self.map_shot_event(event, now, out);
        }
        self.guarded_step_weight(machine_frame);
        // Record steam telemetry while a steam session is in progress.
        self.steam.set_milk_c(self.milk_now_c());
        self.steam.on_sample(&sample, now);
        // Volume integration: observe the line-frequency detector first
        // (its lock is the input to the integrator's dt source), then
        // integrate the sample's flow into the running dispensed_ml.
        // Auto-detect runs even while a user override is set — cheap, and
        // surfaces the detector's view alongside the override for
        // diagnostics.
        self.line_freq_detector.observe(sample.sample_time, now);
        //
        // SAV compares POUR volume only (de1app parity): the sample counts
        // toward it unless the DE1 reports the Espresso preinfusion substate
        // (the profile's first `preinfuse_step_count` frames). The displayed
        // `dispensed_volume` stays the total.
        let counts_as_pour = self
            .last_state
            .is_none_or(|s| sav_counts_volume(s.state, s.substate));
        let increment_ml = self.volume_integrator.integrate_counting(
            &sample,
            now,
            self.line_frequency_hz(),
            counts_as_pour,
        );
        // The filter / descale counters count espresso and hot water only,
        // with a stream gap capped so a dropped link can't count phantom
        // water — see `Event::Telemetry::counted_ml`.
        let counted_ml = self
            .last_state
            .filter(|s| counts_toward_water(s.state))
            .map(|_| increment_ml.min(sample.group_flow.max(0.0) * MAX_COUNTED_GAP_S))
            .filter(|ml| *ml > 0.0);
        let pour_ml = self.volume_integrator.pour_ml();
        if let (Some(estimator), Some(info), true) = (
            self.flow_weight.as_mut(),
            self.last_state,
            self.shot_started.is_some(),
        ) {
            // Gap-capped like the water counters: a dropped link can't count
            // phantom water into the cup.
            let ml = increment_ml.min(sample.group_flow.max(0.0) * MAX_COUNTED_GAP_S);
            estimator.add(ml, counts_toward_cup(info.state, info.substate));
        }
        // Water lost reports hid (#897): counted toward the session that
        // opens on a later report, or once proven within one still on a
        // pre-flow substate.
        let heard = match self.last_state {
            Some(s) if counts_toward_cup(s.state, s.substate) => {
                de1_domain::flow_weight::Heard::Counted
            }
            Some(s)
                if matches!(s.state, MachineState::Idle | MachineState::Sleep)
                    || (s.state == MachineState::Espresso
                        && de1_domain::session::is_pre_flow(s.substate)) =>
            {
                de1_domain::flow_weight::Heard::PreFlow
            }
            _ => de1_domain::flow_weight::Heard::Other,
        };
        self.hidden_pour.on_sample(
            increment_ml.min(sample.group_flow.max(0.0) * MAX_COUNTED_GAP_S),
            flowing,
            continuous,
            heard,
        );
        if self.shot_started.is_some()
            && let Some(estimator) = self.flow_weight.as_mut()
        {
            // The ledger's cup water takes the same credit (#921): a shot
            // whose start reports were lost doesn't read low there either.
            let hidden = self.hidden_pour.take();
            estimator.add(hidden, true);
            self.flow_cal_hidden(hidden);
        }
        if self.shot_started.is_some() {
            self.flow_cal_sample(increment_ml.min(sample.group_flow.max(0.0) * MAX_COUNTED_GAP_S));
        }
        let estimated_weight = self.flow_estimate_g();
        self.poll_scale_watch(now, out);
        self.refresh_auto_stop_targets();
        // The water leg (#753, #778): the water that reached the puck, as the
        // estimate counts it, against the leg a blind or no-scale shot takes.
        let water = self.resolved_legs().water.zip(
            self.flow_weight
                .map(|e| e.poured_ml() * de1_domain::flow_calibration::CUP_DENSITY),
        );
        let reason = self.auto_stop.as_mut().and_then(|f| {
            f.stop.on_sample(&sample, now, pour_ml).or_else(|| {
                water
                    .filter(|_| f.legs == StopLegs::Espresso)
                    .and_then(|(leg, water)| f.stop.on_water(water, leg, now))
            })
        });
        // Once the leg has stood in, it stays for the shot while a scale that
        // connects since isn't trusted (`StopIntent::flow_estimate_latched`).
        if self
            .auto_stop
            .as_ref()
            .is_some_and(|f| f.legs == StopLegs::Espresso)
            && self.resolved_legs().flow_weight.is_some()
        {
            self.flow_leg_latched = true;
        }
        self.push_stop(reason, now, out);
        self.enforce_owed_stop(now, out);
        self.report_stop_targets(out);
        // `Event::Telemetry.elapsed` is `u32` milliseconds — what the FFI
        // surface carries — so convert the `Duration` once at this boundary.
        // Elapsed runs from FLOW start (pump on), not shot start (which begins
        // in the heating phase) — so the displayed shot time excludes the
        // pre-pour preheat, matching de1app + the recorded shot duration.
        let elapsed = duration_to_u32_ms(
            self.flow_started
                .map_or(Duration::ZERO, |start| now.saturating_sub(start)),
        );
        // Update the in-progress shot's running peaks. Only contributes
        // while a shot is in progress — the accumulator is reset on
        // `ShotStarted` and drained on `ShotCompleted`, so any telemetry
        // observed outside a shot is harmless (the next reset wipes it).
        if self.shot_started.is_some() {
            self.shot_metrics
                .feed_telemetry(sample.group_pressure, sample.head_temp);
        }
        // When a scale is reporting, compute the weight-derived puck
        // resistance from its last estimate too — this is the "truer"
        // signal during the pour because it measures what *exits* the
        // puck, not what the pump pushes in. `None` falls through when
        // no scale is paired (or the scale hasn't sampled yet) and the
        // chart silently uses the DE1-flow sibling.
        // An unseen shot records as a shot with no scale: its readings include
        // the cup, and every yield fallback reads these overlays.
        let scale_estimate = self
            .last_scale_estimate
            .filter(|_| !(self.shot_started.is_some() && self.shot_began_unseen));
        let resistance_weight =
            scale_estimate.and_then(|e| puck_resistance_weight(sample.group_pressure, e.flow));
        let resistance = puck_resistance(sample.group_pressure, sample.group_flow);
        // The recorded sample carries the same overlays the Telemetry event
        // does, so the stored shot needs no shell buffer (F10).
        self.monitor.annotate_last_sample(SampleOverlays {
            scale_weight: scale_estimate.map(|e| e.weight),
            // A flow from an estimate over a second old is no flow now
            // (#673): the scale stopped reporting.
            scale_flow_weight: scale_estimate
                .filter(|e| now.saturating_sub(e.at) <= de1_domain::scale_trust::STALE_AFTER)
                .map(|e| e.flow),
            dispensed_volume: Some(self.volume_integrator.dispensed_ml()),
            resistance,
            resistance_weight,
        });
        out.events.push(Event::Telemetry {
            elapsed,
            group_pressure: sample.group_pressure,
            group_flow: sample.group_flow,
            head_temp: sample.head_temp,
            mix_temp: sample.mix_temp,
            steam_temp: sample.steam_temp,
            dispensed_volume: self.volume_integrator.dispensed_ml(),
            set_head_temp: sample.set_head_temp,
            set_group_pressure: sample.set_group_pressure,
            set_group_flow: sample.set_group_flow,
            resistance,
            resistance_weight,
            estimated_weight,
            counted_ml,
        });
        if !self.read_only {
            self.warmup
                .on_sample(sample.head_temp, duration_to_ms(now), &mut out.events);
        }
    }

    /// Decode and process a scale weight notification.
    fn handle_scale_weight(&mut self, data: &[u8], now: Duration, out: &mut CoreOutput) {
        let Some(scale) = &mut self.scale.codec else {
            return;
        };
        // A Decent Scale's button frame shares this characteristic; it never
        // reaches the weight parse (`scale_buttons`).
        if scale.is_button_frame(data) {
            if let Some(press) = scale.parse_button(data) {
                self.on_scale_button(press, now, out);
            }
            return;
        }
        // Capability-driven auto-recovery from the weight-notification
        // path. The scale itself decides whether `data` reveals a
        // non-grams mode and which wire bytes nudge it back — see
        // `Scale::unit_recovery`. Drop / Continue tells us whether the
        // numeric weight is bogus (drop the frame) or only the display
        // unit is off (queue the nudge + keep parsing).
        if let Some(recovery) = scale.unit_recovery(data) {
            // Even a dropped frame IS a frame (review #29): refresh the
            // lost-scale watchdog so a scale stuck in a non-grams mode
            // doesn't also false-report ScaleStale, run the one-shot
            // connect queries, and throttle the nudge so a stubborn scale
            // isn't hammered with one recovery write per notification.
            self.scale.watch.alive(now);
            let throttled = self
                .scale
                .last_unit_recovery_write
                .is_some_and(|at| now.saturating_sub(at) < UNIT_RECOVERY_THROTTLE);
            match recovery {
                de1_scale::UnitRecovery::Drop { bytes } => {
                    if !throttled {
                        self.scale.last_unit_recovery_write = Some(now);
                        out.commands.push(Command::WriteScale {
                            data: bytes.to_vec(),
                        });
                    }
                    self.push_connect_queries_once(out);
                    return;
                }
                de1_scale::UnitRecovery::Continue { bytes } => {
                    if !throttled {
                        self.scale.last_unit_recovery_write = Some(now);
                        out.commands.push(Command::WriteScale {
                            data: bytes.to_vec(),
                        });
                    }
                }
            }
        }
        let parsed = scale.parse_reading(data);
        self.scale.last_reading_g = parsed
            .as_ref()
            .map(|r| r.weight_g)
            .or(self.scale.last_reading_g);
        let Some(reading) = parsed else {
            // Not a weight packet — delegate to the per-device absorber.
            // The Decent variant uses this to snap the firmware version
            // from its `0x0A` LCD-ack frame (mirroring legacy
            // `de1plus/bluetooth.tcl:2738-2749`); other scales no-op.
            // The generic handler stops naming Decent — adding a future
            // "Bookoo emits firmware on connect" lands in the same shape.
            scale.absorb_unmatched_frame(data);
            // Decent Scale: status / voltage replies drive the HDS SoftSleep
            // negotiation (the voltage probe, then a wake once granted).
            if let Some(hds) = self.scale.hds.as_mut() {
                for write in hds.on_frame(data) {
                    Self::push_scale_write(out, write.to_vec());
                }
            }
            return;
        };
        let raw = reading.weight_g;
        self.follow_cup_reading(raw, now);
        self.trail_reading(raw, &mut out.events);
        let first_event = out.events.len();
        self.cup_tare_landed_now = false;
        self.handle_cup_reading(&reading, now, out);
        if self.cup_tare_landed_now {
            self.trail_tare_landed(raw, &mut out.events);
        }
        self.vessel_after_cup_reading(raw, first_event, now, out);
        self.steam_milk_update(out);
    }

    /// A cup-scale reading through the shot path. The vessel step runs after
    /// it ([`vessel_after_cup_reading`](Self::vessel_after_cup_reading)), so
    /// the shot path reads the vessel as it stood before this reading.
    fn handle_cup_reading(
        &mut self,
        reading: &de1_scale::ScaleReading,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        // A session that opened before the scale's first reading takes the
        // user's zero on it, with auto-tare off. Before flow nothing pours,
        // so the reading is the zero. After it the cup has coffee in it, and
        // the zero stands as at an open with nothing on the scale (§3.5's
        // limit for a load that moved with no readings).
        if std::mem::take(&mut self.users_zero_pending) {
            if self.weighing_mode().is_none() && self.sample_flow_at.is_none() {
                self.take_users_zero(false);
            } else if let Some(session) = self.session.as_mut() {
                session.tared();
            }
        }
        // The first reading after a gap is checked against the cup's last
        // trusted weight before anything else reads it (§3.5): the first one
        // the spike gate passes, so a corrupt frame can't stand in for it.
        let link = self.scale.watch.link(now, self.scale_dormant());
        self.scale_returning |= !link.is_fresh();
        self.pre_gate_gap |= de1_domain::scale_trust::shows_pre_gate_gap(link, now);
        // A fresh reading re-arms the lost-scale watchdog.
        self.scale.watch.reading(now);
        self.scale.heard(now);
        // With no dose scale, a steady realistic dose on the cup scale is
        // offered as the dose (#665); a reading after a gap is no evidence.
        self.cup_offer_reading(reading.weight_g, link.is_fresh(), now, out);
        // Brew's weight tile: the cup coming off after a shot (display only).
        self.weight_chip.cup_reading(reading.weight_g);
        // A manual tare's landing, and the shot's scale-timer check (#654).
        self.watch_manual_tare(reading.weight_g, now, out);
        self.check_scale_timer(reading.timer_ms, now, out);
        // The first weight notification stands in for a scale-connected hook:
        // fire the one-shot serial / settings queries so the anti-mistouch
        // state and active mode are fetched as soon as the scale is reporting.
        self.push_connect_queries_once(out);
        // Pre-flow auto-tare, settle-gated (Decenza `da2e5495`) — see
        // [`evaluate_auto_tare`](Self::evaluate_auto_tare). While the
        // shot-start tare waits for a still reading, and on the reading that
        // fires a tare, report zero exactly as the tare gate below does.
        if self.shot_started.is_some()
            && self.flow_started.is_none()
            && self.sample_flow_at.is_none()
        {
            let fired = self.evaluate_auto_tare(reading.weight_g, now, out);
            if fired || self.auto_tare_pending {
                self.push_suppressed_reading(reading, now, out);
                return;
            }
        }
        if self.shot_started.is_some() {
            self.last_raw_weight = Some(reading.weight_g);
        }
        // Tare-settling gate. After the auto-tare fired at shot start, the
        // scale keeps reporting the pre-tare pan/cup weight for the ~50–500 ms
        // until the hardware tare physically lands; recording that would
        // persist a weight spike at the very start of the shot. Hold the
        // reported weight at zero until a near-zero reading confirms the tare
        // settled. Mirrors de1app's `on_tare_seen`, which zeroes its weight
        // shift-registers when a sub-0.04 g reading arrives within 1 s of the
        // tare request (`device_scale.tcl`).
        if let Some(tare_sent) = self.tare_gate {
            let landed = self.shows_tare_landed(reading.weight_g, false);
            let mut timed_out = now.saturating_sub(tare_sent) >= TARE_SETTLE_TIMEOUT;
            // A tare that didn't land gets the scale's fallback once, and the
            // wait one more window (#654): a Bookoo Mini in Auto *done*
            // ignores `01` but tares on `07`.
            if timed_out && !landed && !self.tare_fallback_sent && self.push_tare_fallback(out) {
                self.tare_fallback_sent = true;
                self.tare_gate = Some(now);
                timed_out = false;
            }
            if landed {
                self.tare_gate = None;
                // A gap inside the wait that ends on the landing is the scale
                // taring, not an anomaly (#753 step 2): some pause their
                // notifications while they do. A load set down in it is
                // bounded by the landing's allowance (#756's limit).
                self.scale_returning = false;
                self.pre_gate_gap = false;
                self.tare_landed(now);
                self.blind_on_preheat_anomaly();
            } else if timed_out {
                self.tare_gate = None;
                self.tare_observed = false;
                if self.tare_fallback_sent {
                    self.tare_fallback_wait_ended = Some(now);
                }
                // A session's first tare not seen landing leaves its zero
                // unknown: what the scale reads may be a cup or a load it
                // never zeroed, which the weight stop would count as coffee
                // (a lost tare stopped a shot at a true 10 g of 36). Weight
                // is refused until a reading shows the tare land, however
                // late; one that never lands leaves the shot to its volume or
                // backstop, late, never early. Decenza holds stop-on-weight
                // until a confirmed zero (#1900) the same way. A re-tare
                // after the zero was known (a late cup's, X30) that doesn't
                // land leaves it unknown too: the scale may zero later, on
                // whatever is on it then, and a slow tare that did once
                // counted a load as coffee (the preheat grid, 3 s latency).
                if let Some(session) = self.session.as_mut()
                    && matches!(session.baseline, Baseline::Unknown | Baseline::Tared)
                {
                    session.refuse(Blocked::ScaleNotTared);
                    self.tare_unlanded = true;
                    self.refresh_auto_stop_targets();
                }
                // A preheat re-tare not seen landing leaves what it was for
                // unweighed: in flow the shot is blind; in preheat it waits
                // for first flow (X30).
                self.blind_on_preheat_anomaly();
            } else {
                // Still pre-tare — report zero so neither the live chart nor
                // the recorded shot shows the pan/cup weight. A scale back
                // from a gap is back now, not when the wait ends.
                self.scale_returning = false;
                self.pre_gate_gap = false;
                self.push_suppressed_reading(reading, now, out);
                return;
            }
        } else if self.tare_unlanded && self.shows_tare_landed(reading.weight_g, true) {
            // The tare landed late: the zero is known again.
            self.tare_landed(now);
        }
        // A reading back from a gap, in a flowing shot before its gate, ends
        // the weight stop for the session (#753 step 2): what the scale read
        // meanwhile can't be told from coffee. Usually the stale poll got
        // there first; this catches a gap no poll saw.
        if std::mem::take(&mut self.pre_gate_gap) {
            self.blind_before_gate(Blocked::ScaleLost);
        }
        // The pre-shot zero correction (Decenza `da2e5495`): `0.0` except
        // during a shot whose post-tare zero had crept by ≤ 2 g at first flow.
        let raw_g = reading.weight_g - self.pre_shot_zero_offset_g;
        // Untared-cup guard: net the reading against the latched software
        // zero (usually 0), or hold the pipeline while a heavy early reading
        // settles — see [`untared_guard`](Self::untared_guard).
        let Some(net_weight) = self.untared_guard(raw_g, now, out) else {
            // Mid-settle: show the raw reading (the user should see the cup
            // land) but keep the estimator / metrics / auto-stop out of it.
            Self::push_settling_reading(&mut self.last_scale_estimate, reading, raw_g, now, out);
            return;
        };
        // Spike gate (Decenza weightprocessor parity, their issue #610): a
        // physically impossible single-sample jump during a shot is a
        // corrupt BLE frame — drop the whole reading so it reaches neither
        // the estimator, the chart, nor stop-at-weight. A genuine step
        // change (cup swapped mid-shot) recovers after three agreeing
        // samples; at rest the gate only tracks the baseline. While a
        // session flows, a step over the band is a disturbance (§3.5).
        // The returning check owns the first reading after a gap, not the
        // step detector. An espresso's preheat is watched from its tare
        // (#389): nothing pours yet, so the band is 3 g at any gap, and a
        // returning reading is judged too.
        let from_net = self.weight_gate.last_accepted();
        // A return of `PRE_GATE_GAP` or more before the gate already made the
        // session blind (#753 step 2); after the gate, the returning check
        // judges it.
        let weighing = self.weighing_mode().is_some();
        let rate_g_s = if weighing {
            (!self.scale_returning).then_some(de1_domain::weight_gate::DISTURB_RATE_G_S)
        } else {
            self.watching_preheat().then_some(0.0)
        };
        let verdict =
            self.weight_gate
                .check_at_rate(net_weight, now, self.shot_started.is_some(), rate_g_s);
        if verdict == WeightVerdict::Reject {
            return;
        }
        let dispensed = self.volume_integrator.dispensed_ml();
        let since_ml = self
            .accepted_dispensed_ml
            .replace(dispensed)
            .map_or(0.0, |at| (dispensed - at).max(0.0));
        if std::mem::take(&mut self.scale_returning) {
            self.check_returning_scale(net_weight);
            // A step across the gap no pour could make isn't a flow: the
            // weight leg's estimate starts again from this reading, or a
            // scale that read 0 meanwhile makes the drip lead stop the shot
            // early (#412). The core's own estimate carries on: it feeds the
            // trust gate, which a restart on every return of a scale flapping
            // 1 s on and 1 s off would keep shut (a scale too slow to stop on
            // weight never reaches the gate, DECISIONS X13).
            if let Some(flow_stop) = self.auto_stop.as_mut() {
                flow_stop.stop.on_return(net_weight, now);
            }
        }
        match verdict {
            WeightVerdict::Reject => return,
            WeightVerdict::Disturbed if self.on_disturbed(from_net, raw_g, since_ml, now) => {
                Self::push_settling_reading(
                    &mut self.last_scale_estimate,
                    reading,
                    raw_g,
                    now,
                    out,
                );
                return;
            }
            WeightVerdict::Disturbed | WeightVerdict::Accept => {}
        }
        let estimate = self.flow.update(net_weight, now);
        // A scale too slow to stop on weight never opens the gate (DECISIONS
        // X13): its link refuses the weight leg, and no band stretched for
        // its pace trusts the cup meanwhile.
        if verdict == WeightVerdict::Accept && !self.scale.watch.too_slow() {
            self.update_trust(net_weight, estimate.flow, now);
        }
        // Judged too slow, the refusal holds for the session (REVIEW-762
        // MF1): a load set down while the gate was shut was judged by the
        // step band alone, so a scale that speeds up again must not trust
        // the cup with it. A trusted session keeps `last` for the estimate;
        // a tared one gets the backstop.
        // The slow-then-recovered rule ([`SlowRecovery`]): a scale that went
        // slow while reading zero and came back at a live pace keeps its
        // weight stop, if the first reading back is within the pour allowance
        // (`TARE_SETTLE_G + RETURN_POUR_FACTOR × ml` since the last live
        // reading, as a late tare landing's). A slow reading is one that came
        // more than `SLOW_INTERVAL` after the one before, which only the step
        // band judged. So a tared session is tared again once the pace is
        // back. A load set down on a slow scale, even in the last slow
        // interval or before the pace is judged, is heavier than the
        // allowance or shows in a second slow reading, so the refusal holds
        // (REVIEW-762 MF1, REVIEW-793).
        let refused_bare = |s: &Session| {
            s.baseline
                == Baseline::Refused {
                    why: Blocked::ScaleTooSlow,
                    last: None,
                }
        };
        let dispensed = self.volume_integrator.dispensed_ml();
        let interval = self.scale.watch.last_interval();
        let came_slowly = interval.is_some_and(|i| i > de1_domain::scale_trust::SLOW_INTERVAL);
        if interval.is_some() && !came_slowly {
            // A live pace, in a shot or before one.
            self.slow_recovery.live_pace_ml = Some(dispensed);
        } else if self.session.is_some() && came_slowly && net_weight.abs() > SLOW_ZERO_BAND_G {
            // Coming back needs a live pace before: a scale slow from the
            // start has none, so every slow reading off the zero counts.
            let first_back = !self.slow_recovery.first_back_seen
                && self.slow_recovery.live_pace_ml.is_some_and(|ml| {
                    net_weight.abs()
                        <= TARE_SETTLE_G + cup_trust::RETURN_POUR_FACTOR * (dispensed - ml).max(0.0)
                });
            if first_back {
                self.slow_recovery.first_back_seen = true;
            } else {
                self.slow_recovery.off_zero_while_slow = true;
            }
        }
        if self.scale.watch.too_slow() {
            if let Some(session) = self.session.as_mut() {
                session.refuse(Blocked::ScaleTooSlow);
            }
        } else if let Some(session) = self.session.as_mut()
            && refused_bare(session)
            && !self.slow_recovery.off_zero_while_slow
        {
            session.recover(Blocked::ScaleTooSlow);
            if let Some(flow_stop) = self.auto_stop.as_mut() {
                flow_stop.stop.restart_weight();
            }
            self.refresh_auto_stop_targets();
        }
        // Cache the latest smoothed weight + flow so the DE1 telemetry
        // handler can fold them onto the next `Event::Telemetry` —
        // powers the weight-based puck-resistance metric (see
        // [`puck_resistance_weight`]) and rides through as raw
        // `scale_weight` / `scale_flow_weight` channels for the v2
        // export + Visualizer upload.
        self.last_scale_estimate = Some(estimate);
        // Update the in-progress shot's running peak / final weight from
        // the smoothed scale weight — while a shot is in progress, AND through
        // the brief post-stop drip settle (geota/crema#64), so the reported
        // final weight reaches the settled value the drip-compensated stop was
        // aiming for. Outside those windows, post-shot trickle readings
        // (cup-removal etc.) must NOT pollute the next shot's metrics. The
        // smoothed `estimate.weight` is the value the shell sees on its
        // TelemetrySample.weight channel, so peak / final stay aligned with
        // what the chart actually drew.
        if self.shot_started.is_some() || self.post_shot_settle.is_some() {
            self.shot_metrics.feed_weight(estimate.weight, now);
        }
        out.events.push(Event::ScaleReading {
            weight: estimate.weight,
            flow: estimate.flow,
            device_flow: reading.flow_g_per_s,
            device_timer: reading.timer_ms,
            device_volume: reading.volume,
            device_standby: reading.standby_minutes,
            device_battery: reading.battery_percent,
            device_flow_smoothing: reading.flow_smoothing,
            device_auto_stop: reading.auto_stop,
            net: None,
        });
        self.refresh_auto_stop_targets();
        let reason = self
            .auto_stop
            .as_mut()
            .and_then(|f| f.stop.on_weight(net_weight, now));
        self.push_stop(reason, now, out);
        self.enforce_owed_stop(now, out);
        self.report_stop_targets(out);
        self.check_step_weight_exit(estimate, now, out);
        // A deferred completion locks on this fresh reading once the drip has
        // settled (geota/crema#64) — the scale's stream is the primary driver.
        self.maybe_finalize_post_shot_settle(now, out);
    }

    /// Report a reading held in a settle: the raw weight, so the user sees the
    /// cup land, with no flow, and nothing downstream reads it.
    fn push_settling_reading(
        last_scale_estimate: &mut Option<Estimate>,
        reading: &de1_scale::ScaleReading,
        raw_g: f32,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        *last_scale_estimate = Some(Estimate {
            weight: raw_g,
            flow: 0.0,
            at: now,
        });
        out.events.push(Event::ScaleReading {
            weight: raw_g,
            flow: 0.0,
            device_flow: reading.flow_g_per_s,
            device_timer: reading.timer_ms,
            device_volume: reading.volume,
            device_standby: reading.standby_minutes,
            device_battery: reading.battery_percent,
            device_flow_smoothing: reading.flow_smoothing,
            device_auto_stop: reading.auto_stop,
            net: None,
        });
    }

    /// Report a scale reading as zero weight — the pre-tare suppression shared
    /// by the tare gate and the pending settle-gated auto-tare. The device's
    /// own passthrough channels ride through unchanged; the flow estimator,
    /// shot metrics and auto-stop are skipped so nothing is polluted.
    fn push_suppressed_reading(
        &mut self,
        reading: &de1_scale::ScaleReading,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        self.last_scale_estimate = Some(Estimate {
            weight: 0.0,
            flow: 0.0,
            at: now,
        });
        out.events.push(Event::ScaleReading {
            weight: 0.0,
            flow: 0.0,
            device_flow: reading.flow_g_per_s,
            device_timer: reading.timer_ms,
            device_volume: reading.volume,
            device_standby: reading.standby_minutes,
            device_battery: reading.battery_percent,
            device_flow_smoothing: reading.flow_smoothing,
            device_auto_stop: reading.auto_stop,
            net: None,
        });
    }

    /// The pre-flow auto-tare (Decenza `da2e5495`, `onScaleWeightSample`),
    /// fed every raw reading between shot start and first flow. Two tares can
    /// fire, both only on a *settled* window (the last four readings within
    /// 1.0 g — [`TareSettleWindow`]) and at least [`AUTO_TARE_HOLDOFF_MS`]
    /// apart:
    ///
    ///  - the shot-start tare, while [`auto_tare_pending`](Self::auto_tare_pending);
    ///  - a re-tare when a cup is put down during preheat — a reading above
    ///    [`TARE_SETTLE_G`] after the shot-start tare landed: Decenza's rule
    ///    (`machinestate.cpp` `onScaleWeightSample`, a settled window and the
    ///    latest reading over its threshold, 1 s apart), at the one number
    ///    that also says a tare landed (X31), so "not at zero" means the same
    ///    everywhere. Decenza's 2 g "avoids noise"; crema's 0.3 g is the
    ///    landing band's. Known limits (X31, accepted with no backoff): a
    ///    scale whose zero rests at 0.25–0.3 g with jitter across the line
    ///    re-tares every second through preheat (16 to 18 tares in 20 s); on
    ///    the model's noisy scale (tares landing 0.05–0.3 g high, ±0.1 g at
    ///    rest) about a third of shots with nothing set down send 2 to 6; and
    ///    a slow scale reading over 0.3 g, whose tares don't land within the
    ///    wait, re-tares every 1.6 s. Each tare zeroes what's on the scale.
    ///
    /// Returns whether a tare fired on this reading.
    fn evaluate_auto_tare(&mut self, raw_g: f32, now: Duration, out: &mut CoreOutput) -> bool {
        if !self.user_session.auto_tare || self.pre_flow_unwatched {
            return false;
        }
        self.auto_tare_window.push(raw_g);
        // A preheat anomaly the scale settled back from, at zero by the same
        // measure (X31): nothing is left to re-tare, as Decenza does nothing
        // at or under its threshold; the zero stands, and so does weight.
        if self.preheat_anomaly_at.is_some()
            && self.tare_gate.is_none()
            && raw_g.abs() <= TARE_SETTLE_G
            && self.auto_tare_window.is_settled()
        {
            self.preheat_anomaly_at = None;
        }
        let cup_placed_late = !self.auto_tare_pending
            && self.tare_gate.is_none()
            && self.last_auto_tare.is_some()
            && raw_g > TARE_SETTLE_G;
        if !(self.auto_tare_pending || cup_placed_late) || !self.auto_tare_window.is_settled() {
            return false;
        }
        let holdoff = Duration::from_millis(AUTO_TARE_HOLDOFF_MS);
        if self
            .last_auto_tare
            .is_some_and(|at| now.saturating_sub(at) < holdoff)
        {
            return false;
        }
        let why = if self.auto_tare_pending {
            TareReason::ShotStart
        } else {
            TareReason::Preheat
        };
        self.fire_auto_tare(why, now, out);
        true
    }

    /// The shot-start tare still waiting at first flow: it fires now, so a
    /// scale that never settled still gets it, unless an outage hid the
    /// flow's start. Then the cup may hold coffee already, and the tare
    /// would zero it: the cup was never tared, and the session refuses
    /// weight, which a flow first seen mid-pour does too (#317, #769).
    fn fire_shot_start_tare_late(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.pre_flow_unwatched {
            self.auto_tare_pending = false;
            if let Some(session) = self.session.as_mut() {
                session.refuse(Blocked::ScaleNotTared);
            }
            return;
        }
        self.fire_auto_tare(TareReason::FirstFlow, now, out);
    }

    /// Send an auto-tare and open the tare-settling gate so the pre-tare
    /// weight is suppressed until the hardware tare lands (see `tare_gate`).
    /// The tare write is a no-op without a capable scale.
    fn fire_auto_tare(&mut self, why: TareReason, now: Duration, out: &mut CoreOutput) {
        self.auto_tare_pending = false;
        // The tare itself moves the reading.
        self.auto_tare_window.reset();
        self.last_auto_tare = Some(now);
        self.tare_observed = false;
        // No scale to send it to: nothing to wait for.
        if self.push_tare_command(why, out) {
            self.open_tare_gate(now);
        }
    }

    /// Whether a reading of `weight_g` shows a tare landed since the last
    /// reading (or since it went out): about 0, give or take what the pour
    /// could have put in the cup meanwhile. A scale reporting at 2 Hz on a
    /// pour already under way reads a gram or so by its first reading after
    /// the landing. Each reading moves the reference on, so a reading that
    /// only creeps up with the pour never counts.
    ///
    /// Inside the wait, the first reading after a stall over the tare passes
    /// with up to 1.5 × the water dispensed since the tare on it: a load set
    /// down in the stall, or a lost tare's reading under that, is coffee.
    /// That's #756's limit for a load inside the bound (7 g at worst), and
    /// about 1 g at 5 Hz, 2 g at 2 Hz without a stall.
    ///
    /// After the wait gave up (`late`), a landing is a fall too: nearer 0
    /// than the last reading by more than 0.3 g, from either side (a Bookoo
    /// swinging under 0 lands from below). The allowance grows with the water
    /// across a stall, and a return carrying the old zero's offset could
    /// pass it with the pour on top, which only ever rises.
    fn shows_tare_landed(&mut self, weight_g: f32, late: bool) -> bool {
        let dispensed = self.volume_integrator.dispensed_ml();
        let since_ml = (dispensed - std::mem::replace(&mut self.tare_ref_ml, dispensed)).max(0.0);
        let before = self.tare_last_g.replace(weight_g);
        weight_g.abs() <= TARE_SETTLE_G + cup_trust::RETURN_POUR_FACTOR * since_ml
            && (!late || before.is_some_and(|g| weight_g.abs() < g.abs() - TARE_SETTLE_G))
    }

    /// The shot-start tare was seen landing at `now`: start the post-tare
    /// series clean from this reading.
    fn tare_landed(&mut self, now: Duration) {
        // A vessel on the scale carries what this tare zeroed (#669).
        self.cup_tare_landed_now = true;
        let poured_ml = self.volume_integrator.pour_ml();
        if let Some(pour) = self.water_pour.as_mut() {
            pour.tare_landed(poured_ml);
        }
        // Weight refused while the tare went unseen comes back, its stop's
        // estimate started again: the readings it took through the refusal
        // (a bump on a return that wasn't the landing) aren't the cup, and
        // the leg would fire on them at once.
        if std::mem::take(&mut self.tare_unlanded) {
            if let Some(session) = self.session.as_mut() {
                session.recover(Blocked::ScaleNotTared);
            }
            if let Some(flow_stop) = self.auto_stop.as_mut() {
                flow_stop.stop.restart_weight();
            }
            self.refresh_auto_stop_targets();
        }
        // The tare zeroes whatever was set down before it: the shot's slow
        // readings count from here (#793).
        self.slow_recovery.first_back_seen = false;
        self.slow_recovery.off_zero_while_slow = false;
        // Only an observed landing qualifies the pre-shot zero capture.
        self.tare_observed = true;
        if self.tare_fallback_sent {
            self.tare_fallback_wait_ended = Some(now);
        }
        // A re-tare sent after a preheat anomaly, seen landing, zeroed what
        // the anomaly set down (X30). One sent before it zeroed nothing of it.
        if self
            .preheat_anomaly_at
            .is_some_and(|at| self.last_auto_tare.is_some_and(|sent| sent >= at))
        {
            self.preheat_anomaly_at = None;
        }
        // The session's zero is known.
        if let Some(session) = self.session.as_mut() {
            session.tared();
        }
        self.flow.reset();
        // The baseline legitimately stepped to ~0 — don't let the spike gate
        // read the drop as a corrupt jump.
        self.weight_gate.reset();
    }

    /// Open the tare-settling gate for a tare just sent at `now` (see
    /// [`tare_gate`](Self::tare_gate)), with its fallback unsent, or spent
    /// when the scale's link is down.
    fn open_tare_gate(&mut self, now: Duration) {
        self.tare_gate = Some(now);
        self.tare_fallback_sent = self.scale.link_down;
        self.tare_ref_ml = self.volume_integrator.dispensed_ml();
        self.tare_last_g = None;
    }

    /// The untared-cup guard (Decenza `weightprocessor.cpp:242-253`, evolved
    /// into virtual-zero-with-a-stability-gate): an implausibly heavy reading
    /// right after first flow means the cup was placed after the tare (or
    /// never tared). Instead of writing the shot off, watch the reading —
    ///
    ///  - if it holds still ([`UNTARED_STABLE_BAND_G`] for
    ///    [`UNTARED_STABLE_MIN`] / [`UNTARED_STABLE_MIN_READINGS`]), latch it
    ///    as a software zero and keep stop-at-weight working on the net
    ///    weight ([`Event::SawAutoZeroed`]) — what the tare would have done;
    ///  - if it never settles inside [`UNTARED_SETTLE_WINDOW`] (a hand, a
    ///    bump, a cup mid-lowering), fall back to suppressing SAW for the
    ///    shot ([`Event::SawSuppressedUntaredCup`]).
    ///
    /// Returns `Some(net weight)` when the reading should flow onward, or
    /// `None` while mid-settle (the caller reports the raw reading for
    /// display and skips the estimator / metrics / auto-stop, like the tare
    /// gate). The auto-tare settle gate runs earlier and forces readings to
    /// 0, so a successfully-tared cup can't trip this.
    fn untared_guard(&mut self, raw_g: f32, now: Duration, out: &mut CoreOutput) -> Option<f32> {
        // Resolve an in-flight settle first.
        if let Some(mut settle) = self.untared_settle {
            let band_min = settle.band_min.min(raw_g);
            let band_max = settle.band_max.max(raw_g);
            if band_max - band_min <= UNTARED_STABLE_BAND_G {
                settle.band_min = band_min;
                settle.band_max = band_max;
                settle.band_count += 1;
            } else {
                // The reading moved — restart the band from here.
                settle.band_started = now;
                settle.band_min = raw_g;
                settle.band_max = raw_g;
                settle.band_count = 1;
            }
            if settle.band_count >= UNTARED_STABLE_MIN_READINGS
                && now.saturating_sub(settle.band_started) >= UNTARED_STABLE_MIN
            {
                // A cup at rest: latch the software zero and carry on. After a
                // disturbance the zero moves by the step alone.
                let at_rest = (settle.band_min + settle.band_max) / 2.0;
                let offset = settle.disturbed_from.map_or(at_rest, |from| at_rest - from);
                let moved = offset - self.saw_zero_offset_g;
                self.saw_zero_offset_g = offset;
                self.untared_settle = None;
                // Fresh flow trend from net values — the -offset step would
                // otherwise read as a huge negative flow. Same for the
                // spike gate: the net baseline just stepped by -offset.
                self.flow.reset();
                self.weight_gate.reset();
                if let Some(session) = self.session.as_mut() {
                    session.tared();
                }
                // A zero that stayed has nothing to tell: a hand lifting in
                // preheat would toast "0 g was on it".
                if moved != 0.0 {
                    out.events.push(Event::SawAutoZeroed { offset_g: moved });
                }
                return Some(raw_g - offset);
            }
            if settle.window_closed(now) {
                // Never settled: the conservative fallback — SAW off for the
                // shot, everything else (volume / max-time) still bounds it.
                self.untared_settle = None;
                self.untared_cup_tripped = true;
                if let Some(session) = self.session.as_mut() {
                    session.untared_cup();
                }
                self.refresh_auto_stop_targets();
                out.events
                    .push(Event::SawSuppressedUntaredCup { weight_g: raw_g });
                return Some(raw_g);
            }
            self.untared_settle = Some(settle);
            return None;
        }
        // Trip detection — once per shot, only while SAW is actually armed.
        // The window is open for the first seconds of flow, OR one reading
        // after a mid-shot scale connect (review #29). In the reopened case
        // the threshold tightens to the weight target: a first reading
        // already at/over the target cannot be trusted — a genuine pour
        // crosses it gradually.
        let reconnected = std::mem::take(&mut self.untared_window_reopened);
        // A scale that arrived mid-shot with no tare sent to it reads from its
        // own zero, which this first reading's check decides on: the session's
        // zero until then.
        if reconnected && let Some(session) = self.session.as_mut() {
            session.tared();
        }
        let weight_target = self.effective_stop_targets().and_then(|t| t.weight);
        // From first flow, or from the end of a fallback tare's wait that
        // held readings past it (#654).
        let in_flow_window = self.flow_started.is_some_and(|fs| {
            let from = self.tare_fallback_wait_ended.map_or(fs, |end| end.max(fs));
            now.saturating_sub(from) < UNTARED_CUP_WINDOW
        });
        let threshold = if in_flow_window {
            UNTARED_CUP_THRESHOLD_G
        } else {
            weight_target.map_or(UNTARED_CUP_THRESHOLD_G, |t| t.min(UNTARED_CUP_THRESHOLD_G))
        };
        let window_open = in_flow_window || reconnected;
        // A scale connected mid-flow, after the gate, while a software zero
        // is in force (#705): that zero was judged on the old link's
        // readings, and the new link may read from another zero (a scale
        // that re-zeroed or powered on meanwhile). The returning check's band
        // widens with the gap enough to let the old zero's load through, so
        // weight is off for the session and the estimate finishes from
        // `last`. Before the gate the connect itself made the shot blind
        // (#753 step 2); before flow the step detector judges this reading.
        let flowing = self.flow_started.is_some() || self.sample_flow_at.is_some();
        if reconnected
            && flowing
            && self.saw_zero_offset_g != 0.0
            && let Some(session) = self.session.as_mut()
            && session.baseline.last().is_some()
        {
            session.refuse(Blocked::ScaleRezeroed);
            self.refresh_auto_stop_targets();
            return Some(raw_g - self.saw_zero_offset_g);
        }
        // Weight refused for a tare not seen landing waits for the landing,
        // not for this guard: a cup set down late meanwhile never settles,
        // and a shot whose tare never lands ends on its backstop.
        if self.saw_zero_offset_g == 0.0
            && !self.untared_cup_tripped
            && !self.tare_unlanded
            && window_open
            && raw_g > threshold
            && weight_target.is_some()
        {
            self.untared_settle = Some(UntaredSettle::start(SettleEntry::UntaredTrip, raw_g, now));
            return None;
        }
        Some(raw_g - self.saw_zero_offset_g)
    }

    /// Decode and process a notification from the scale's *command*
    /// characteristic (the Bookoo's `ff12` channel).
    ///
    /// The scale pushes its serial / settings responses back on the channel
    /// commands are written to; this decodes one such frame into an
    /// [`Event::ScaleConfig`]. A frame that is not a recognised command
    /// response — including every frame from a scale that models no command
    /// channel — is silently dropped (it is not a decode failure, just traffic
    /// the core does not model).
    fn handle_scale_command(&mut self, data: &[u8], now: Duration, out: &mut CoreOutput) {
        let Some(scale) = &mut self.scale.codec else {
            return;
        };
        // State-only frames (the Eclair's battery) ride the next weight
        // reading; they produce no event of their own. The Bookoo's serial
        // reply records the firmware its version-gated commands key off; the
        // shell then re-reads the capabilities and starts the keep-awake
        // clock (`scale_heartbeat`), well inside the 5-minute auto-off.
        scale.absorb_command_notification(data);
        let response = scale.parse_command_response(data);
        // The firmware may now be known to take the shot's dose (an Ultra's
        // ratio mode); unchanged doses are not resent.
        self.push_scale_dose(out);
        let Some(response) = response else {
            return;
        };
        if let ScaleConfigUpdate::Settings {
            active_mode,
            enabled_modes,
            ..
        } = response
        {
            self.shot_timer_mode_reported(active_mode, enabled_modes, now, out);
        }
        out.events
            .push(scale_config_event(ScaleRole::Cup, response));
    }

    /// Decode and process a `WaterLevels` notification: the raw level is
    /// converted to a tank depth by [`water_tank_depth_mm`] — the ONE place
    /// the +5 mm sensor offset is applied (de1app
    /// `water_level_mm_correction`, Decenza `SENSOR_OFFSET`) — then run
    /// through the ~3 s slosh filter ([`TankLevelSmoother`], Decenza
    /// `7d291524`). The refill threshold is passed through raw; see the
    /// `de1_domain::tank` module docs for the units rule.
    fn handle_water_levels(&mut self, data: &[u8], now_ms: u64, out: &mut CoreOutput) {
        match WaterLevels::decode(data) {
            Ok(levels) => {
                let level = self
                    .tank_level
                    .update(water_tank_depth_mm(levels.current_mm), now_ms);
                out.events.push(Event::WaterLevel {
                    level,
                    refill_threshold: levels.refill_threshold_mm,
                });
                if let Some(ml) = self.low_water.on_level(level) {
                    out.events.push(Event::WaterLow {
                        level,
                        ml: f32::from(ml),
                    });
                }
            }
            Err(e) => out.events.push(Event::DecodeError {
                message: e.to_string(),
            }),
        }
    }

    /// Decode and process a `Version` notification — the DE1's BLE-interface
    /// and CPU-board firmware versions.
    fn handle_version(&mut self, data: &[u8], out: &mut CoreOutput) {
        match Version::decode(data) {
            Ok(version) => {
                out.events.push(Event::Firmware {
                    release: version.ble.release,
                    commits: version.ble.commits,
                    api_version: version.ble.api_version,
                    firmware_string: version.firmware_string(),
                });
            }
            Err(e) => out.events.push(Event::DecodeError {
                message: e.to_string(),
            }),
        }
    }

    /// Classify the most recently observed DE1 firmware build against the
    /// known-builds table ([`de1_domain::KNOWN_FIRMWARE_BUILDS`]) — see
    /// [`firmware_info`].
    ///
    /// The build number comes from MMR register `0x800010`
    /// ([`MmrRegister::FirmwareVersion`]) — the canonical "v1352" build number
    /// the legacy de1app's check uses (`vars.tcl:3787-3797`). The shell must
    /// have issued [`read_mmr(FirmwareVersion)`](Self::read_mmr) and routed
    /// the reply back through `on_notification` for this to classify a build;
    /// otherwise the status is [`FirmwareBuildStatus::Unknown`].
    ///
    /// A pure read against cached state — no BLE traffic, no network.
    pub fn firmware_build_report(&self) -> FirmwareBuildReport {
        firmware_info::report(self.capture.firmware_build())
    }

    // ── Firmware flash ────────────────────────────────────────────────────
    //
    // The state machine lives in [`firmware_flash`]; these wrappers own it,
    // check the preconditions, keep it across disconnects and route the
    // build read-back into it. Each returns a [`FlashStep`]: actions for the
    // shell to perform one at a time, plus the status snapshot.

    /// Every precondition that stops a flash from starting now — the
    /// strictest of the reference apps combined:
    ///
    /// - a **connected, ready** DE1 (decaid: REST 503 without a machine;
    ///   de1app `start_firmware_update` returns when not connected,
    ///   `de1_comms.tcl:980-985`);
    /// - this device is the **primary**, not a read-only mirror;
    /// - **no flash** already running (decaid `FirmwareUpdateInProgress`, 409);
    /// - the **installed build and model are known**, and the model is a
    ///   classic DE1, as de1app flashes ([`FLASHABLE_MODELS`], no Bengle);
    /// - the machine is **Idle or asleep** — not pouring, steaming, descaling,
    ///   refilling or in an error substate (Decenza refuses outside
    ///   Sleep/Idle/Heating/Ready, `maincontroller.cpp:1154-1165`; crema is
    ///   stricter and refuses those flows, refill and errors too);
    /// - **no shot, running recipe, profile upload or maintenance cycle** (a
    ///   recipe that is only picked, or over, is none);
    /// - the shell reports **power ok** (charging, or battery ≥ 50 %) — none
    ///   of the reference apps checks this; crema adds it for a ~20-minute
    ///   radio-heavy job.
    pub fn firmware_flash_blockers(&self, shell: FlashShellConditions) -> Vec<FlashBlocker> {
        let mut blockers = Vec::new();
        if !shell.connected {
            blockers.push(FlashBlocker::NotConnected);
        } else if !shell.ready {
            blockers.push(FlashBlocker::NotReady);
        }
        if self.read_only {
            blockers.push(FlashBlocker::ReadOnlyMirror);
        }
        if self.firmware_locks_writes() {
            blockers.push(FlashBlocker::FlashInProgress);
        }
        if self.capture.firmware_build().filter(|&b| b != 0).is_none() {
            blockers.push(FlashBlocker::BuildUnknown);
        }
        match self.capture.meta_snapshot().de1_machine_model {
            None | Some(0) => blockers.push(FlashBlocker::ModelUnknown),
            Some(model) if !FLASHABLE_MODELS.contains(&model) => {
                blockers.push(FlashBlocker::UnsupportedModel { model });
            }
            Some(_) => {}
        }
        match self.last_state {
            None => blockers.push(FlashBlocker::StateUnknown),
            Some(info) => match info.state {
                MachineState::Sleep | MachineState::Idle => {
                    if info.substate == SubState::RefillStopped {
                        blockers.push(FlashBlocker::RefillStopped);
                    } else if info.substate.is_error() || info.substate == SubState::Unknown {
                        blockers.push(FlashBlocker::MachineError);
                    }
                }
                MachineState::Refill => blockers.push(FlashBlocker::Refilling),
                MachineState::FatalError => blockers.push(FlashBlocker::MachineError),
                state if state.is_flow_state() => blockers.push(FlashBlocker::ShotInProgress),
                state => blockers.push(FlashBlocker::MachineBusy { state }),
            },
        }
        if self.flow_started.is_some() && !blockers.contains(&FlashBlocker::ShotInProgress) {
            blockers.push(FlashBlocker::ShotInProgress);
        }
        if self.recipe_blocks_flash() || shell.guided_brew_active {
            blockers.push(FlashBlocker::GuidedBrewActive);
        }
        if self.profile_upload_in_progress() {
            blockers.push(FlashBlocker::ProfileUploading);
        }
        if self.maintenance.is_some() {
            blockers.push(FlashBlocker::MaintenanceRunning);
        }
        if !shell.power_ok {
            blockers.push(FlashBlocker::LowPower);
        }
        blockers
    }

    /// Whether the recipe run holds off a flash: it runs or is paused, or its
    /// Start is on its way to the machine. An armed run (a recipe that is only
    /// picked) and one that is over, which stays until the next, hold nothing.
    fn recipe_blocks_flash(&self) -> bool {
        self.recipe_run_view()
            .is_some_and(|view| view.holds.flash_blocked || view.starting.is_some())
    }

    /// The step after a flash input, carrying the diagnostic lines it
    /// produced.
    fn flash_step(&mut self, actions: Vec<FlashAction>, now_ms: u64) -> FlashStep {
        FlashStep {
            actions,
            status: self.firmware_flash.as_ref().map(|f| f.status(now_ms)),
            error: None,
            log: self
                .firmware_flash
                .as_mut()
                .map(FirmwareFlash::take_log)
                .unwrap_or_default(),
        }
    }

    fn advance_clock(&mut self, now_ms: u64) {
        self.clock = self.clock.max(ms_to_duration(now_ms));
    }

    /// Start flashing `image`: refuse unless every
    /// [`firmware_flash_blockers`](Self::firmware_flash_blockers) check passes
    /// and the image is a pinned official image
    /// ([`de1_domain::validate_firmware_image`]), the one with the id
    /// `confirmed` that the user confirmed; otherwise replace any
    /// finished flash and return the first action (the Sleep request).
    pub fn firmware_flash_start(
        &mut self,
        image: Vec<u8>,
        confirmed: &str,
        shell: FlashShellConditions,
        now_ms: u64,
    ) -> FlashStep {
        self.advance_clock(now_ms);
        let blockers = self.firmware_flash_blockers(shell);
        if !blockers.is_empty() {
            return FlashStep {
                actions: Vec::new(),
                status: self.firmware_flash.as_ref().map(|f| f.status(now_ms)),
                log: vec![format!("start refused: {blockers:?}")],
                error: Some(FlashStartError::Blocked { blockers }),
            };
        }
        let begun = FirmwareFlash::begin(image, now_ms)
            .map_err(|error| FlashStartError::InvalidImage { error })
            .and_then(|(flash, actions)| Ok((flash.confirmed_as(confirmed)?, actions)));
        match begun {
            Ok((mut flash, actions)) => {
                let meta = self.capture.meta_snapshot();
                let hex =
                    |v: Option<u32>| v.map_or_else(|| "unknown".to_owned(), |v| format!("{v}"));
                flash.note(
                    now_ms,
                    format!(
                        "DE1: model {}, serial {}, installed build {}",
                        hex(meta.de1_machine_model),
                        hex(meta.de1_serial_number),
                        hex(self.capture.firmware_build())
                    ),
                );
                flash.bind_machine(meta.de1_serial_number.unwrap_or(0), "");
                self.invalidate_prepared_state();
                self.firmware_flash = Some(flash);
                self.flash_step(actions, now_ms)
            }
            Err(error) => FlashStep {
                actions: Vec::new(),
                status: self.firmware_flash.as_ref().map(|f| f.status(now_ms)),
                log: vec![format!("start refused: {error:?}")],
                error: Some(error),
            },
        }
    }

    /// The flash's pending write was acknowledged.
    pub fn firmware_flash_on_write_ack(&mut self, now_ms: u64) -> FlashStep {
        self.advance_clock(now_ms);
        let actions = self
            .firmware_flash
            .as_mut()
            .map_or_else(Vec::new, |f| f.on_write_ack(now_ms));
        self.flash_step(actions, now_ms)
    }

    /// The flash's pending write failed with `message`.
    pub fn firmware_flash_on_write_failed(&mut self, message: &str, now_ms: u64) -> FlashStep {
        self.advance_clock(now_ms);
        if let Some(f) = self.firmware_flash.as_mut() {
            f.on_write_failed(message, now_ms);
        }
        self.flash_step(Vec::new(), now_ms)
    }

    /// An `FWMapRequest` (A009) frame arrived — a notification or the answer
    /// to a [`FlashAction::ReadFwMap`].
    pub fn firmware_flash_on_fw_map(&mut self, data: &[u8], now_ms: u64) -> FlashStep {
        self.advance_clock(now_ms);
        let actions = self
            .firmware_flash
            .as_mut()
            .map_or_else(Vec::new, |f| f.on_fw_map(data, now_ms));
        self.flash_step(actions, now_ms)
    }

    /// A [`FlashAction::ReadFwMap`] read failed; the next tick re-polls.
    pub fn firmware_flash_on_read_failed(&mut self, now_ms: u64) -> FlashStep {
        self.advance_clock(now_ms);
        if let Some(f) = self.firmware_flash.as_mut() {
            f.on_read_failed(now_ms);
        }
        self.flash_step(Vec::new(), now_ms)
    }

    /// The flash clock: timeouts, the erase poll, the settle and the
    /// post-restart build reads. The shells tick every ~250 ms while a flash
    /// exists.
    pub fn firmware_flash_tick(&mut self, now_ms: u64) -> FlashStep {
        self.advance_clock(now_ms);
        let actions = self
            .firmware_flash
            .as_mut()
            .map_or_else(Vec::new, |f| f.on_tick(now_ms));
        self.flash_step(actions, now_ms)
    }

    /// Tell a running flash the DE1 link dropped (also called from
    /// [`de1_link_lost`](Self::de1_link_lost) and [`reset`](Self::reset)).
    pub fn firmware_flash_link_lost(&mut self) {
        // The flash's own (shell) clock, not the core's — see
        // `FirmwareFlash::clock_ms`.
        if let Some(f) = self.firmware_flash.as_mut() {
            f.on_link_lost(f.clock_ms());
        }
    }

    /// The DE1 link is back (after the power-cycle, typically), to the DE1
    /// with id `machine` (the shell's device id / address; empty = unknown).
    /// A different DE1 than the flash's own is not read and keeps the lock.
    pub fn firmware_flash_link_restored(&mut self, now_ms: u64, machine: &str) -> FlashStep {
        self.advance_clock(now_ms);
        let actions = self
            .firmware_flash
            .as_mut()
            .map_or_else(Vec::new, |f| f.on_link_restored_from(now_ms, machine));
        self.flash_step(actions, now_ms)
    }

    /// Tie the current flash to the DE1 it is for: its serial number (`0` =
    /// unknown; a flash started here binds the serial the identity reads
    /// found) and the shell's Bluetooth id (`""` = unknown). Called by the
    /// shells at start and after a restore. The first known value wins.
    pub fn firmware_flash_bind_machine(&mut self, serial: u32, link_id: &str) {
        if let Some(f) = self.firmware_flash.as_mut() {
            f.bind_machine(serial, link_id);
        }
    }

    /// Cancel, while that is still harmless (up to the verify request). The
    /// machine is left asleep on its old firmware.
    pub fn firmware_flash_cancel(&mut self, now_ms: u64) -> FlashStep {
        self.advance_clock(now_ms);
        let actions = self
            .firmware_flash
            .as_mut()
            .and_then(|f| f.cancel(now_ms))
            .unwrap_or_default();
        self.flash_step(actions, now_ms)
    }

    /// The user's explicit exit from the power-cycle step (or from a finished
    /// flash): forget it and release the lock. Refused while a transfer runs or
    /// an interrupted erase may still be running. Returns whether it acted.
    pub fn firmware_flash_exit(&mut self) -> bool {
        if self
            .firmware_flash
            .as_ref()
            .is_some_and(FirmwareFlash::can_exit)
        {
            self.firmware_flash = None;
            return true;
        }
        false
    }

    /// Bring back a flash that was waiting for the DE1's power-cycle when the
    /// shell went away (page reload, process restart), from what the shell
    /// persisted: the lock and the power-cycle step return until the DE1
    /// reports a build. A no-op when a flash already exists or `build` is not
    /// pinned.
    pub fn firmware_flash_restore_awaiting(
        &mut self,
        build: u32,
        unconfirmed: bool,
        now_ms: u64,
    ) -> FlashStep {
        self.advance_clock(now_ms);
        if self.firmware_flash.is_none() {
            self.firmware_flash = FirmwareFlash::restore_awaiting(build, unconfirmed, now_ms);
        }
        self.flash_step(Vec::new(), now_ms)
    }

    /// Bring back a flash whose verify window was still open when the shell
    /// went away (reload / restart inside [`firmware_flash::VERIFY_TIMEOUT_MS`]
    /// of the verify request), from the deadline the shell persisted: it
    /// stays in Verifying until the window closes, then asks for the
    /// power-cycle. A no-op when a flash already exists, `build` is not
    /// pinned or the window is over. See [`FirmwareFlash::restore_verifying`].
    pub fn firmware_flash_restore_verifying(
        &mut self,
        build: u32,
        hold_ms_left: u64,
        now_ms: u64,
    ) -> FlashStep {
        self.advance_clock(now_ms);
        if self.firmware_flash.is_none() {
            self.firmware_flash = FirmwareFlash::restore_verifying(build, hold_ms_left, now_ms);
        }
        self.flash_step(Vec::new(), now_ms)
    }

    /// Bring back the lock of an erase that may still be running when the
    /// shell went away (tab closed or process killed during the erase or its
    /// hold), from the deadline the shell persisted. A no-op when a flash
    /// already exists, `build` is not pinned or the hold is over.
    pub fn firmware_flash_restore_erase_hold(
        &mut self,
        build: u32,
        hold_ms_left: u64,
        now_ms: u64,
    ) -> FlashStep {
        self.advance_clock(now_ms);
        if self.firmware_flash.is_none() {
            self.firmware_flash = FirmwareFlash::restore_erase_hold(build, hold_ms_left, now_ms);
        }
        self.flash_step(Vec::new(), now_ms)
    }

    /// Forget a flash that no longer holds the link (finished, failed,
    /// cancelled, or waiting on a power-cycle the user gave up on). Returns
    /// whether it was cleared; a flash still holding the lock is kept.
    pub fn firmware_flash_dismiss(&mut self) -> bool {
        if self.firmware_locks_writes() {
            return false;
        }
        self.firmware_flash.take().is_some()
    }

    /// The current snapshot, no side effects (pending diagnostic lines stay
    /// for the next step).
    pub fn firmware_flash_status(&self, now_ms: u64) -> FlashStep {
        FlashStep {
            actions: Vec::new(),
            status: self.firmware_flash.as_ref().map(|f| f.status(now_ms)),
            error: None,
            log: Vec::new(),
        }
    }

    // ── Profile upload (write side) ───────────────────────────────────────
    //
    // The shape is: `upload_profile` validates the profile, returns one
    // `CoreOutput` carrying every BLE write in upload order (header + N
    // frames + M extensions + tail), and arms the ack matcher. Each
    // `Source::De1FrameAck` notification advances the matcher one step;
    // the tail ack emits `ProfileUploadCompleted` and records the title
    // as the active profile.

    /// Start uploading `profile` to the DE1.
    ///
    /// On success returns a `CoreOutput` whose `commands` are the full upload
    /// sequence — `WriteCharacteristic { De1ProfileHeader, … }` followed by
    /// one `WriteCharacteristic { De1ProfileFrame, … }` per normal frame, per
    /// extension frame, and finally the tail. The accompanying `events`
    /// carries one [`Event::ProfileUploadStarted`].
    ///
    /// If an upload is already in flight when this method is called, the
    /// prior upload is aborted (emitting
    /// [`ProfileUploadFailure::Aborted`]) and the new one starts cleanly.
    ///
    /// `now` stamps the upload start so the ack-timeout watchdog can fire
    /// from [`on_tick`](Self::on_tick) after [`PROFILE_UPLOAD_ACK_TIMEOUT`].
    ///
    /// When the tail is acked the output that carries
    /// [`Event::ProfileUploadCompleted`] also writes the tank-temperature
    /// threshold (MMR `0x80380C`), as de1app (`de1_send_shot_frames`) and
    /// reaprime (`setProfile` → `tankTemperature`) do after every upload:
    /// the profile's own `tank_temperature` (capped at
    /// [`MAX_TANK_TEMP_C`](de1_domain::connect_sweep::MAX_TANK_TEMP_C)), or 0
    /// when it sets none — de1app writes 0 for every profile without a tank
    /// target. A Bengle (BLE v2) upload also writes the end-of-shot weight
    /// register (MMR `0x803864`) to 0, see [`END_OF_SHOT_WEIGHT_CLEARED`].
    ///
    /// **Waits for the machine model.** Until the MachineModel MMR reply has
    /// landed the frame encoding is unknown, so the upload is parked instead
    /// of guessed: the output carries [`Event::ProfileUploadWaitingForModel`]
    /// and a MachineModel read, and the reply starts the upload (its writes
    /// ride the reply's output). The read is repeated once, and the upload
    /// fails with [`ProfileUploadFailure::MachineModelUnknown`] after
    /// [`MACHINE_MODEL_WAIT`]. A parked upload counts as in progress.
    ///
    /// # Errors
    ///
    /// [`AppError::ProfileUpload`] wrapping a
    /// [`DomainError`](de1_domain::DomainError) — `NoSteps` or
    /// `TooManySteps` — if the profile fails validation. The wire stays
    /// quiet on a rejected profile, and an upload already in flight is left
    /// alone.
    ///
    /// Crate-internal: a shell never uploads directly. It sets the desired
    /// profile ([`set_desired_profile`](Self::set_desired_profile)) and the
    /// profile sync uploads it through
    /// [`upload_crema_profile`](Self::upload_crema_profile), which builds the
    /// bytes from the library profile and the Quick Controls overrides, so no
    /// shell can send a profile the core did not assemble (AC-F6.6).
    pub(crate) fn upload_profile(
        &mut self,
        profile: &Profile,
        now: Duration,
    ) -> Result<CoreOutput, AppError> {
        self.upload_profile_with(profile, now, true)
    }

    /// Upload the **effective** profile — the library `profile` with the
    /// user's Quick Controls overrides `qc` applied
    /// ([`de1_domain::effective_crema_profile`]: brew temperature shifts every
    /// step, pre-infusion rescales the leading segments, dose / yield
    /// replace, all clamped by the core) — and return its fingerprint
    /// ([`de1_domain::effective_profile_fingerprint`]), the hash of exactly
    /// the bytes this upload writes. The profile sync's upload; see
    /// [`upload_profile`](Self::upload_profile) for the upload itself.
    ///
    /// # Errors
    ///
    /// As [`upload_profile`](Self::upload_profile).
    pub(crate) fn upload_crema_profile(
        &mut self,
        profile: &CremaProfile,
        qc: &CupChanges,
        now: Duration,
    ) -> Result<(CoreOutput, String), AppError> {
        let effective = de1_domain::effective_crema_profile(profile, qc);
        let fingerprint = effective_fingerprint(&effective);
        let out = self.upload_profile(&de1_domain::to_wire(&effective), now)?;
        Ok((out, fingerprint))
    }

    /// What [`upload_crema_profile`](Self::upload_crema_profile) would write
    /// now; `None` until the machine model is known, or for a profile it
    /// would refuse.
    pub(crate) fn crema_profile_writes(
        &self,
        profile: &CremaProfile,
        qc: &CupChanges,
    ) -> Option<profile_sync::ProfileWrites> {
        let model = self.de1_machine_model?;
        let wire = de1_domain::to_wire(&de1_domain::effective_crema_profile(profile, qc));
        let mut program = self.assemble_program(&wire, model, true).ok()?;
        disarm_volume_stop(&mut program.assembled);
        Some(profile_writes(&wire, &program, tank_temp_c(&wire)))
    }

    /// [`upload_profile`](Self::upload_profile), with `default_flow_limit`
    /// false only for the code-built cold-maintenance profile (see
    /// [`Profile::assemble_without_default_flow_limit`]).
    pub(crate) fn upload_profile_with(
        &mut self,
        profile: &Profile,
        now: Duration,
        default_flow_limit: bool,
    ) -> Result<CoreOutput, AppError> {
        // A firmware flash holds the link (the reconnect path auto-uploads).
        if let Some(out) = self.refuse_if_firmware_locked("upload_profile") {
            return Ok(out);
        }
        // Validate first: a rejected profile leaves a running upload alone.
        // With the model known this is the upload's one assembly; parked, only
        // the step count (the same for both encodings) is checked now.
        let program = match self.de1_machine_model {
            Some(model) => Some(self.assemble_program(profile, model, default_flow_limit)?),
            None => {
                profile.check_step_count()?;
                None
            }
        };
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        // What the DE1 holds is about to change; a sync upload this replaces
        // is not the sync's failure.
        self.profile_sync_upload_starting();
        // Any other upload replaces the cold-maintenance profile a held
        // request is waiting on. Before the abort below, which would
        // otherwise end the run as a cold upload that failed.
        self.cold_maintenance_profile_replaced(&mut out);
        // Abort any prior upload (running or parked) before arming the new one.
        if self.profile_upload.is_some() || self.parked_upload.is_some() {
            self.fail_profile_upload(ProfileUploadFailure::Aborted, &mut out);
        }
        match program {
            Some(program) => {
                let started = self.start_upload(profile, program, now, None);
                out.events.extend(started.events);
                out.commands.extend(started.commands);
            }
            None => {
                out.events.push(Event::ProfileUploadWaitingForModel {
                    title: profile.title.clone(),
                });
                out.commands
                    .extend(self.read_mmr(MmrRegister::MachineModel).commands);
                // Waiting is still the user doing something (and pins the
                // idle-sleep countdown like a running upload).
                self.idle_sleep.note_activity();
                self.parked_upload = Some(ParkedUpload {
                    profile: profile.clone(),
                    since: now,
                    reread_sent: false,
                    tank_override: None,
                    default_flow_limit,
                    sync: None,
                });
            }
        }
        Ok(out)
    }

    /// Arm `profile`'s upload from its assembled `program` and emit its
    /// writes: header, then every `frame_packets()`
    /// entry (frames → extensions → tail). `tank_override` replaces the
    /// profile's own tank value.
    fn start_upload(
        &mut self,
        profile: &Profile,
        mut program: first_step::MachineProgram,
        now: Duration,
        tank_override: Option<u8>,
    ) -> CoreOutput {
        disarm_volume_stop(&mut program.assembled);
        let tank_temp_c = tank_override.unwrap_or_else(|| tank_temp_c(profile));
        let writes = profile_writes(profile, &program, tank_temp_c);
        let first_step::MachineProgram {
            assembled,
            encoding,
            ..
        } = program;
        let mut out = CoreOutput::default();

        // Build the expected-ack sequence: the header ack first (tracked by
        // `header_acked`), then normal frames in order, then extension
        // frames (each carrying its step index + 32 on the wire), then the
        // tail (whose FrameToWrite == frame_count).
        let frame_count = assembled.header.frame_count;
        let extension_count = u8::try_from(assembled.extension_frames.len()).unwrap_or(u8::MAX);
        let mut expected_acks =
            Vec::with_capacity(usize::from(frame_count) + usize::from(extension_count) + 1);
        for i in 0..frame_count {
            expected_acks.push(i);
        }
        for ext in &assembled.extension_frames {
            expected_acks.push(ext.index.wrapping_add(EXTENSION_FRAME_INDEX_OFFSET));
        }
        expected_acks.push(assembled.tail.frame_count);

        let header = assembled.header_packet();
        out.commands.push(Command::WriteCharacteristic {
            target: WriteTarget::De1ProfileHeader,
            data: writes.header.clone(),
            token: None,
        });
        for packet in &writes.frames {
            out.commands.push(Command::WriteCharacteristic {
                target: WriteTarget::De1ProfileFrame,
                data: packet.clone(),
                token: None,
            });
        }

        let id = self.next_upload_id;
        self.next_upload_id = self.next_upload_id.wrapping_add(1);
        out.events.push(Event::ProfileUploadStarted {
            title: profile.title.clone(),
            frame_count,
            extension_frame_count: extension_count,
            upload_id: id,
        });

        // A profile upload is the user doing something (and, while in
        // flight, pins the idle-sleep countdown — see `idle_sleep_busy`).
        self.idle_sleep.note_activity();
        self.profile_upload = Some(ProfileUpload {
            id,
            title: profile.title.clone(),
            beverage_type: profile.beverage_type,
            step_weight: StepWeightExit::for_profile(profile),
            tank_temp_c,
            remember_tank: tank_override.is_none(),
            encoding,
            header,
            header_acked: false,
            expected_acks,
            next_idx: 0,
            last_progress: now,
            writes,
            sync: None,
        });
        out
    }

    /// Replace the tank value the in-flight or parked upload writes on
    /// completion, and keep it out of the cold-maintenance restore (the cold
    /// profile's 0).
    pub(crate) fn override_upload_tank(&mut self, tank_c: u8) {
        if let Some(upload) = self.profile_upload.as_mut() {
            upload.tank_temp_c = tank_c;
            upload.remember_tank = false;
        }
        if let Some(parked) = self.parked_upload.as_mut() {
            parked.tank_override = Some(tank_c);
        }
    }

    /// Start the parked upload now that the machine model is known. Runs
    /// from the MachineModel reply.
    fn release_parked_upload(&mut self, out: &mut CoreOutput) {
        let Some(parked) = self.parked_upload.take() else {
            return;
        };
        let model = self.de1_machine_model.unwrap_or_default();
        match self.assemble_program(&parked.profile, model, parked.default_flow_limit) {
            Ok(program) => {
                let started =
                    self.start_upload(&parked.profile, program, self.clock, parked.tank_override);
                if let Some(upload) = self.profile_upload.as_mut() {
                    upload.sync = parked.sync;
                }
                out.events.extend(started.events);
                out.commands.extend(started.commands);
            }
            // Validated when it was parked; kept total anyway. Nothing was
            // written, so the DE1 still holds what it held.
            Err(err) => {
                out.events.push(Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::from(AppError::from(err)),
                });
                self.cold_maintenance_upload_failed(out);
                self.profile_sync_upload_failed(parked.sync, out);
            }
        }
    }

    /// The parked upload's clock: repeat the MachineModel read once, then
    /// give up with [`ProfileUploadFailure::MachineModelUnknown`].
    fn tick_parked_upload(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(parked) = self.parked_upload.as_mut() else {
            return;
        };
        let waited = now.saturating_sub(parked.since);
        if waited >= MACHINE_MODEL_WAIT {
            self.fail_profile_upload(ProfileUploadFailure::MachineModelUnknown, out);
        } else if !parked.reread_sent && waited >= MACHINE_MODEL_REREAD_AFTER {
            parked.reread_sent = true;
            out.commands
                .extend(self.read_mmr(MmrRegister::MachineModel).commands);
        }
    }

    /// Cancel an in-progress (or parked) profile upload. Emits
    /// [`Event::ProfileUploadFailed`] with
    /// [`ProfileUploadFailure::Aborted`]. If no upload is in flight returns
    /// an empty [`CoreOutput`].
    ///
    /// The shells call this from their upload backstops, so a stalled upload
    /// also clears the "DE1 holds" fingerprint and arms the re-upload.
    pub fn cancel_profile_upload(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.profile_upload.is_some() || self.parked_upload.is_some() {
            self.fail_profile_upload(ProfileUploadFailure::Aborted, &mut out);
        }
        out
    }

    /// The shell reports that a profile write of upload `upload_id` (the
    /// [`Event::ProfileUploadStarted`] number it recorded with the write) did
    /// not reach the DE1: fail that upload at once with
    /// [`ProfileUploadFailure::WriteFailed`] instead of waiting for the ack
    /// watchdog, so the re-upload is requested without delay. The shell stops
    /// writing the rest of that upload. A no-op unless `upload_id` is the
    /// running upload: a late report about an upload that already ended, or
    /// was superseded by a newer one, must not fail the newer one.
    pub fn profile_write_failed(&mut self, now_ms: u64, upload_id: u32) -> CoreOutput {
        self.clock = self.clock.max(ms_to_duration(now_ms));
        let mut out = CoreOutput::default();
        if self
            .profile_upload
            .as_ref()
            .is_some_and(|upload| upload.id == upload_id)
        {
            self.fail_profile_upload(ProfileUploadFailure::WriteFailed, &mut out);
        }
        self.gate_read_only(out)
    }

    /// The shell's synthesised ack for a profile write of upload `upload_id`
    /// that reached the DE1 (`source` is [`Source::De1HeaderAck`] or
    /// [`Source::De1FrameAck`]). Fed like [`on_notification`](Self::on_notification)
    /// only while `upload_id` is the running upload; otherwise ignored, so a
    /// superseded upload's late ack can never count toward, or fail, a newer
    /// one — whichever thread it arrives on (round-2 verification V1 P3-1).
    pub fn on_profile_write_ack(
        &mut self,
        source: Source,
        data: &[u8],
        now_ms: u64,
        upload_id: u32,
    ) -> CoreOutput {
        let current = self
            .profile_upload
            .as_ref()
            .is_some_and(|upload| upload.id == upload_id);
        if !current || !matches!(source, Source::De1HeaderAck | Source::De1FrameAck) {
            self.clock = self.clock.max(ms_to_duration(now_ms));
            return CoreOutput::default();
        }
        self.on_notification(source, data, now_ms)
    }

    /// End the in-flight (or parked) upload with `reason` and emit
    /// [`Event::ProfileUploadFailed`]. What the DE1 holds is unknown after a
    /// running upload fails (frames are slot writes with no commit step,
    /// Decenza `aa8232e6`); the profile sync retries a failed sync upload on
    /// its backoff and puts the desired profile back after any other failed
    /// one, once the machine is idle — see [`profile_sync`].
    fn fail_profile_upload(&mut self, reason: ProfileUploadFailure, out: &mut CoreOutput) {
        let tag = match self.profile_upload.take() {
            Some(upload) => upload.sync,
            None => self.parked_upload.take().and_then(|parked| parked.sync),
        };
        self.parked_upload = None;
        out.events.push(Event::ProfileUploadFailed { reason });
        self.cold_maintenance_upload_failed(out);
        self.profile_sync_upload_failed(tag, out);
        // No upload in flight any more: a request it held goes out on the next
        // tick, asked for now (not sent from here — a new upload may be
        // replacing this one in the same call).
        self.emit_wake(out);
    }

    /// Process the shell's [`Source::De1HeaderAck`]: the header write of the
    /// in-flight upload succeeded. A confirmation that does not match the
    /// header this upload wrote (a superseded upload's late write) or that
    /// repeats one already counted is ignored.
    fn handle_profile_header_ack(&mut self, data: &[u8], now: Duration) {
        let Some(upload) = self.profile_upload.as_mut() else {
            return;
        };
        if upload.header_acked || data != upload.header.as_slice() {
            return;
        }
        upload.header_acked = true;
        upload.last_progress = now;
    }

    /// `true` from the moment [`upload_profile`](Self::upload_profile)
    /// returns `Ok` until the tail ack arrives, the upload is cancelled, or
    /// a failure event is emitted — including while it waits for the
    /// machine model.
    pub fn profile_upload_in_progress(&self) -> bool {
        self.profile_upload.is_some() || self.parked_upload.is_some()
    }

    /// Title of the profile most recently uploaded successfully — the
    /// "active profile on the DE1" identity the brew page surfaces.
    /// `None` until the first successful upload; cleared by
    /// [`reset`](Self::reset).
    pub fn active_profile_title(&self) -> Option<&str> {
        self.last_active_profile_title.as_deref()
    }

    /// Tell the core what kind of beverage the active profile produces —
    /// it drives the `SkipCleaning` disposition on [`Event::ShotCompleted`].
    /// Latched automatically from every completed [`upload_profile`]
    /// (Self::upload_profile); the shell calls this for activations that
    /// skip the upload (restart with the profile already on the DE1, a
    /// fingerprint-cache hit).
    pub fn set_active_beverage_type(&mut self, beverage_type: BeverageType) {
        self.active_beverage_type = beverage_type;
    }

    /// Tell the core which profile is active — the shell's one activation
    /// input, called on every profile select, on the startup restore, and
    /// whenever the active profile is edited. Latches what the core needs
    /// from the profile even when the upload is skipped (the DE1 already
    /// holds it — a fingerprint-cache hit after a page reload / app
    /// restart):
    /// - the beverage type (the `SkipCleaning` disposition), and
    /// - the per-step weight exits ([`StepWeightExit`]).
    ///
    /// `None` (no active profile) clears both back to their defaults
    /// (espresso, no weight exits). A completed upload latches the same
    /// values, so activation and upload never disagree. The shot state of
    /// the weight exits is kept, so a re-activation mid-shot can't re-send
    /// a skip.
    ///
    /// While a recipe holds a Shot step's profile, that one is latched
    /// whatever the shell sends, as the desired profile is (`shot_prepare`).
    ///
    /// While a shot runs both are held: the DE1 runs the program the shot
    /// started with (the profile sync waits for Idle), so the app-sent
    /// `SkipToNext` keeps following that program's step weights and its
    /// record keeps that program's beverage type. The new ones apply once
    /// the machine is seen out of Espresso ([`held_activation`](Self::held_activation)).
    pub fn set_active_profile(&mut self, profile: Option<&Profile>) {
        match self.recipe_held_profile() {
            Some(held) => self.latch_active_profile(Some(&de1_domain::to_wire(&held))),
            None => self.latch_active_profile(profile),
        }
    }

    /// [`set_active_profile`](Self::set_active_profile), whatever a recipe holds.
    pub(crate) fn latch_active_profile(&mut self, profile: Option<&Profile>) {
        let beverage_type = profile.map(|p| p.beverage_type).unwrap_or_default();
        let weights = profile.map(StepWeightExit::for_profile).unwrap_or_default();
        // A shot in its drip settle is not recorded yet: hold for it too.
        if self.monitor.is_shot_in_progress() || self.post_shot_settle.is_some() {
            self.held_activation = Some((beverage_type, weights));
        } else {
            self.held_activation = None;
            self.active_beverage_type = beverage_type;
            self.step_weight.adopt_weights(weights);
        }
    }

    /// Apply the beverage type and step weights held while a shot ran (see
    /// [`set_active_profile`](Self::set_active_profile)).
    fn release_held_activation(&mut self) {
        if let Some((beverage_type, weights)) = self.held_activation.take() {
            self.active_beverage_type = beverage_type;
            self.step_weight.adopt_weights(weights);
        }
    }

    /// The active profile's per-step weight targets, grams, by frame
    /// (`None` = no weight exit) — what [`set_active_profile`]
    /// (Self::set_active_profile) or the last upload latched.
    pub fn active_step_weights(&self) -> &[Option<f32>] {
        self.step_weight.weights()
    }

    /// Decode and process a `HeaderWrite` notification — the DE1's reply
    /// to a one-shot Read of `cuuid_0F`, carrying the currently-loaded
    /// profile's 5-byte `ShotHeader`. Caches the value on
    /// [`last_profile_header`](Self::last_profile_header) and emits one
    /// [`Event::ProfileHeaderRead`].
    ///
    /// **DORMANT** — the BLE shell does not currently Read `cuuid_0F`
    /// (the legacy app never Reads it, and firmware returns zeros).
    /// This handler is reachable only via test fixtures and remains as
    /// forward-compat for a future firmware that exposes the buffer.
    fn handle_profile_header_read(&mut self, data: &[u8], out: &mut CoreOutput) {
        match ShotHeader::decode(data) {
            Ok(header) => {
                self.last_profile_header = Some(header);
                out.events.push(Event::ProfileHeaderRead {
                    frame_count: header.frame_count,
                    preinfuse_frame_count: header.preinfuse_frame_count,
                    minimum_pressure: header.minimum_pressure,
                    maximum_flow: header.maximum_flow,
                });
            }
            Err(e) => out.events.push(Event::DecodeError {
                message: e.to_string(),
            }),
        }
    }

    /// Decode and process a `FrameWrite` echo notification — the DE1's
    /// per-frame ack during a profile upload. Walks the expected-ack
    /// sequence; mismatches end the upload with
    /// [`ProfileUploadFailure::UnexpectedAck`], the final ack emits
    /// [`Event::ProfileUploadCompleted`] and records the title.
    ///
    /// If no upload is in flight (e.g. a stale notify from a prior session
    /// that arrives after a reconnect), the notification is silently
    /// dropped — the legacy app likewise ignored stray acks.
    fn handle_profile_frame_ack(&mut self, data: &[u8], now: Duration, out: &mut CoreOutput) {
        let Some(byte) = profile::ack_frame_byte(data) else {
            return;
        };
        let Some(upload) = self.profile_upload.as_mut() else {
            return;
        };

        if !upload.header_acked {
            // A frame landed but the header write never confirmed: the DE1
            // may run these frames under the previous profile's count.
            self.fail_profile_upload(ProfileUploadFailure::HeaderNotAcked, out);
            return;
        }
        let expected = upload.expected_acks[upload.next_idx];
        if byte != expected {
            self.fail_profile_upload(
                ProfileUploadFailure::UnexpectedAck {
                    expected,
                    got: byte,
                },
                out,
            );
            return;
        }

        upload.next_idx += 1;
        upload.last_progress = now;
        let acks_received = u16::try_from(upload.next_idx).unwrap_or(u16::MAX);
        let total_acks = u16::try_from(upload.expected_acks.len()).unwrap_or(u16::MAX);
        let extension = byte >= EXTENSION_FRAME_INDEX_OFFSET;
        let frame = if extension {
            byte.wrapping_sub(EXTENSION_FRAME_INDEX_OFFSET)
        } else {
            byte
        };

        out.events.push(Event::ProfileUploadProgress {
            frame,
            extension,
            total_acks,
            acks_received,
        });

        if upload.next_idx == upload.expected_acks.len() {
            // Tail ack matched — the upload is complete.
            let title = std::mem::take(&mut upload.title);
            let beverage_type = upload.beverage_type;
            let step_weight = std::mem::take(&mut upload.step_weight);
            let tank_temp_c = upload.tank_temp_c;
            let remember_tank = upload.remember_tank;
            let encoding = upload.encoding;
            let sync = upload.sync.take();
            let mut writes = upload.writes.clone();
            writes.tank_temp_c = tank_temp_c;
            self.profile_upload = None;
            out.commands.extend(
                mmr_write_command(MmrRegister::TankTempThreshold, u32::from(tank_temp_c), 4)
                    .commands,
            );
            if remember_tank {
                self.tank_temp_threshold_c = Some(tank_temp_c);
            }
            // The model reply has usually cleared it already. Kept for parity
            // with de1app, which writes the register after every v2 upload,
            // and as a backstop: the firmware keeps whatever was last written,
            // and a model-reply clear whose MMR write failed is not retried.
            // One idempotent write per Bengle upload (C3 #15).
            if encoding == de1_protocol::FrameEncoding::V2 {
                out.commands.push(end_of_shot_weight_clear());
                self.end_of_shot_clear_pending = false;
            }
            self.last_active_profile_title = Some(title.clone());
            self.active_beverage_type = beverage_type;
            self.held_activation = None;
            self.step_weight.adopt_weights(step_weight);
            self.first_step.installed = writes.guard == Some(true);
            out.events.push(Event::ProfileUploadCompleted { title });
            // The firmware's profile-download guard window opens.
            self.note_upload_completed(now, out);
            // A held cold-maintenance request goes out once its profile is in
            // (and the guard is clear).
            self.cold_maintenance_profile_loaded(now, out);
            self.profile_sync_upload_completed(sync, writes, out);
        }
    }

    /// Decode and process a `ReadFromMMR` reply — the DE1's answer to an MMR
    /// read request issued by [`read_mmr`](Self::read_mmr).
    ///
    /// A reply carries up to four consecutive 32-bit words from the register
    /// window. Crema's read requests ask for one word at a known register, so
    /// only the first word is interpreted: it is mapped back to its
    /// [`MmrRegister`] by the echoed address and emitted as an
    /// [`Event::MmrValue`]. A reply for an address Crema does not model is
    /// dropped silently — not a decode failure, just an unmodelled register.
    fn handle_mmr_read(&mut self, data: &[u8], out: &mut CoreOutput) {
        let reply = match MmrReadReply::decode(data) {
            Ok(reply) => reply,
            Err(e) => {
                out.events.push(Event::DecodeError {
                    message: e.to_string(),
                });
                return;
            }
        };
        if let Some(register) = MmrRegister::from_address(reply.address)
            && let Some(value) = reply.word(0)
        {
            // The FirmwareVersion / MachineModel / SerialNumber registers
            // used to be cached on `CremaCore` so `firmware_build_report`
            // and the capture META prelude could read them. They are now
            // recovered on demand from the recorder's identity-keeper —
            // see `CaptureRecorder::meta_snapshot` / `firmware_build` —
            // so this arm just emits the typed value for shell consumers.
            // The firmware build is also cached for the firmware-gated
            // `ErrorNoAc` filter (see `de1_firmware_build`).
            if register == MmrRegister::FirmwareVersion {
                self.de1_firmware_build = Some(value);
                self.flow_cal.link_build = Some(value);
                if let Some(flash) = self.firmware_flash.as_mut() {
                    flash.on_build(value, flash.clock_ms());
                }
            }
            // The steam flow read back: the steam time from milk follows it
            // (#847).
            if register == MmrRegister::SteamFlow {
                #[allow(clippy::cast_precision_loss)]
                self.steam_milk_flow(value as f32 / 100.0);
                self.steam_milk_update(out);
            }
            if register == MmrRegister::SerialNumber {
                self.flow_cal.link_serial = true;
                // The learned warm-ups are this machine's (#671).
                self.warmup.on_serial(value);
                // So is the steam calibration (#847).
                self.steam_milk_serial(value, out);
                self.steam_milk_update(out);
                if let Some(flash) = self.firmware_flash.as_mut() {
                    flash.on_serial(value, flash.clock_ms());
                }
            }
            self.water_follow.note_fact(register, value);
            let policy_read = register == MmrRegister::GhcInfo;
            if policy_read {
                self.de1_ghc_info = Some(value);
                // Whether −5 s and Stop may show (#848).
                self.steam_milk_update(out);
                self.settle_ghc_read();
            }
            if register == MmrRegister::CalibrationFlowMultiplier {
                self.flow_cal_on_read(value, out);
            }
            if register == MmrRegister::TargetMilkTemp {
                self.milk_firmware_read(value);
            }
            if matches!(
                register,
                MmrRegister::SerialNumber | MmrRegister::MachineModel
            ) {
                self.flow_cal_identity_read(out);
            }
            if register == MmrRegister::MachineModel {
                self.de1_machine_model = Some(value);
                if let Some(report) = self.state_before_model.take()
                    && self.link.state_seen
                    && self.session.is_none()
                    && de1_protocol::is_bengle_model(value)
                    && self
                        .last_state
                        .is_some_and(|s| s.substate == SubState::Unknown)
                {
                    self.handle_state(&report, self.clock, out);
                }
                // A Bengle heats to its full target (#1485).
                let now_ms = duration_to_ms(self.clock);
                self.warmup.on_model(value, now_ms, &mut out.events);
            }
            if matches!(
                register,
                MmrRegister::FirmwareVersion | MmrRegister::MachineModel
            ) {
                self.idle_sleep
                    .set_machine_info(self.de1_firmware_build, self.de1_machine_model);
            }
            out.events.push(Event::MmrValue { register, value });
            // Every GhcInfo read restates the policy, so a shell that missed
            // one (a reconnect, a recovered core) catches up (#653).
            if policy_read && !self.read_only {
                out.events.push(Event::StartPolicyChanged {
                    policy: self.start_policy(),
                });
            }
            // A Bengle learns the app's idle timeout as its own firmware
            // timeout once its model is known (de1app pushes it on connect).
            if register == MmrRegister::MachineModel {
                let write = self.bengle_sleep_timeout_write();
                out.events.extend(write.events);
                out.commands.extend(write.commands);
                // A Bengle's end-of-shot weight is cleared as soon as the
                // model is known, not only after an upload: a session whose
                // upload a fingerprint match skips would otherwise keep a
                // target another app left persisted in the firmware (round-2
                // verification V1 P3-4; see END_OF_SHOT_WEIGHT_CLEARED).
                // Refused while a firmware flash holds the link, it waits for
                // the lock to let go (`send_pending_end_of_shot_clear`).
                if de1_protocol::is_bengle_model(value) {
                    match self.refuse_if_firmware_locked("end_of_shot_weight") {
                        Some(locked) => {
                            out.events.extend(locked.events);
                            self.end_of_shot_clear_pending = true;
                        }
                        None => {
                            out.commands.push(end_of_shot_weight_clear());
                            self.end_of_shot_clear_pending = false;
                        }
                    }
                }
                // A cup-warmer change made before the model was known.
                if let Some(temp_c) = self.pending_cup_warmer_c.take() {
                    let write = self.set_cup_warmer_temperature(temp_c);
                    out.events.extend(write.events);
                    out.commands.extend(write.commands);
                }
                // The model picks the frame encoding: an upload waiting for
                // it goes out now.
                self.release_parked_upload(out);
            }
            if matches!(
                register,
                MmrRegister::FirmwareVersion | MmrRegister::MachineModel
            ) {
                self.first_step_machine_read(out);
            }
        }
    }

    /// Decode and process a `Calibration` notification (`cuuid_12`).
    ///
    /// The characteristic carries three kinds of traffic: echoes of our read
    /// requests, echoes of our writes, and the machine's real stored value.
    /// Only the last has `WriteKey == 0` ([`de1_protocol::REPLY_VALUE_KEY`];
    /// de1app `calibration_ble_received`, decaid `isReturnedData`, Decenza
    /// `7fed369d`), and only it is surfaced as an [`Event::Calibration`] —
    /// an echo of our own write treated as a value would make a write the
    /// firmware refused look like it succeeded. The value is in `measured`;
    /// a `ReadFactory` reply is the factory slot, anything else the current
    /// one (de1app's mapping).
    fn handle_calibration(data: &[u8], out: &mut CoreOutput) {
        // The firmware's "bad request" reply (target 255): a refusal of our
        // write, not an undecodable packet.
        if Calibration::is_error_reply(data) {
            out.events.push(Event::CalibrationRefused {
                target: None,
                reason: CalibrationRefusal::FirmwareRejected,
            });
            return;
        }
        let (cal, write_key) = match Calibration::decode_reply(data) {
            Ok(cal) => cal,
            Err(e) => {
                out.events.push(Event::DecodeError {
                    message: e.to_string(),
                });
                return;
            }
        };
        if write_key == de1_protocol::REPLY_VALUE_KEY {
            out.events.push(Event::Calibration {
                target: cal.target,
                command: cal.command,
                de1_reported: cal.de1_reported,
                measured: cal.measured,
            });
        }
    }

    /// Translate a domain [`ShotEvent`] into FFI [`Event`]s, maintaining the
    /// shot-start timestamp and the auto-stop lifecycle.
    ///
    /// At shot start the connected scale is also auto-tared and its built-in
    /// timer is reset-then-started; at shot completion the timer is stopped.
    /// All three timer writes are capability-gated by [`Scale::timer`], so
    /// scales without software timer commands stay silent — matching the
    /// reactive auto-policy of the legacy app.
    /// Emit the (possibly deferred) `Event::ShotCompleted` and feed the SAW
    /// drip-learning model — the tail of the `ShotEvent::Completed` handler,
    /// split out so it can run either immediately (no scale paired) or after the
    /// post-stop drip settle locks (geota/crema#64).
    fn finalize_shot_completed(
        &mut self,
        settle: PostShotSettle,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let PostShotSettle {
            sample_count,
            duration_ms,
            stop_capture,
            ended_without_triggering_stop,
            record,
            began_unseen,
            learn_drip,
            stop_target_g,
            beverage_type,
            ..
        } = settle;
        // Drain the running peak / final-weight tracker into the event — one
        // computation at the core boundary that every shell can consume directly.
        let (peak_pressure, peak_temp, peak_weight, final_weight) = self
            .shot_metrics
            .drain(stop_capture.as_ref().map(|c| c.weight_g));
        let (peak_weight, final_weight) = if began_unseen {
            (None, None)
        } else {
            (peak_weight, final_weight)
        };
        self.follow_shot_settled(final_weight);
        // The pre-shot zero correction belongs to the shot just finalized.
        self.pre_shot_zero_offset_g = 0.0;
        self.drop_software_zero();
        // The flow estimate, only for a shot no scale weighed and seen from
        // its start.
        // The blind bound is this shot's too: a session no `Started` opens
        // has neither, so the water leg can't count another shot's water.
        self.blind_bound = None;
        self.no_scale_bound = None;
        self.estimate_kept_g = None;
        let estimated_weight = self
            .flow_weight
            .take()
            .map(|e| e.cup_g())
            .filter(|_| peak_weight.is_none() && final_weight.is_none() && !began_unseen);
        // Classified here so both shells act on the same rule (previously
        // each re-implemented the aborted thresholds + cleaning-profile lookup).
        let disposition = shot_disposition(duration_ms, final_weight, stop_target_g, beverage_type);
        self.vessel_shot_completed(out);
        let completed_event = out.events.len();
        out.events.push(Event::ShotCompleted {
            duration: duration_ms,
            sample_count,
            peak_pressure,
            peak_temp,
            peak_weight,
            final_weight,
            estimated_weight,
            disposition,
            ended_without_triggering_stop,
            recipe_capture: None,
        });
        // Flow calibration (#673): the multiplier the shot ran with, and its
        // ledger row, measured now the cup has settled. An aborted pull the
        // shells discard gets none (#697): a row for a shot not in history.
        let flow_multiplier = self.flow_cal_shot_finished(
            &record.samples,
            self.shot_stop_reason,
            began_unseen,
            final_weight,
        );
        if disposition == de1_domain::ShotDisposition::DiscardAborted {
            self.flow_cal_drop_draft();
        }
        // The shell assembles the StoredShot from this on the event (F10).
        self.pending_shot = Some(CompletedShot {
            record,
            as_run: self.shot_as_run.take(),
            profile_title: self.last_active_profile_title.clone(),
            stop_reason: self.shot_stop_reason.take(),
            stopped_by_user: std::mem::take(&mut self.shot_stopped_by_user),
            stop_target_g: self.shot_stop_target_g.take(),
            // A remote sends no skips and doesn't see the hub's.
            step_skips: (!self.read_only).then_some(std::mem::take(&mut self.shot_step_skips)),
            first_step_guard: self.first_step.shot,
            final_weight,
            estimated_weight,
            stop_on_weight: self.user_session.stop_on_weight,
            auto_tare: self.user_session.auto_tare,
            // A completion always follows a start; the current selections
            // are only the backstop.
            selections: self
                .shot_selections_at_start
                .take()
                .unwrap_or_else(|| self.user_session.shot_selections.clone()),
            grinder_observed: self.shot_grinder_observed.take(),
            flow_multiplier,
            dose: self.shot_dose.take().map(|lock| lock.provenance(now)),
            estimate_model_shots: self
                .flow_weight_model_shots
                .take()
                .filter(|_| estimated_weight.is_some()),
        });
        self.pending_grind_ended_at = self.shot_grind_ended_at.take();
        // Drip learning (Decenza SAW learning): the measured sample is (final
        // settled weight − weight at the stop trigger) at the trigger's flow.
        // The settle window above (#64) lets `final_weight` reach the true
        // settled weight rather than the machine-idle snapshot, sharpening the
        // learned drip; the model's own validity gates (flow ≥ 0.5, dispersion,
        // outlier-vs-expected) reject bad samples.
        if let (true, Some(capture), Some(final_g)) = (learn_drip, stop_capture, final_weight) {
            let profile = self.last_active_profile_title.clone().unwrap_or_default();
            let scale_label = self
                .scale
                .codec
                .as_ref()
                .map_or("", |s| s.label())
                .to_owned();
            let drip = f64::from((final_g - capture.weight_g).max(0.0));
            let overshoot = f64::from(final_g - capture.target_g);
            self.user_session.saw_model.add_learning_point(
                &profile,
                &scale_label,
                drip,
                f64::from(capture.flow_g_per_s),
                overshoot,
                now.as_secs(),
            );
        }
        // The shot is recorded, its disposition decided on its own beverage
        // type: what was set while it ran applies now.
        self.release_held_activation();
        // End the old cup only at its owning recipe's close, or on the
        // original per-kept-shot path. This precedes the next physical start.
        let capture_before = self.recipe_capture_seq;
        if !self.recipe_shot_finalized(disposition, now, out) {
            self.cup_shot_completed(disposition, now, out);
        }
        // A weigh held during the shot applies now (#664).
        self.dose_shot_completed(now, out);
        self.seal_recipe_handoff(now);
        // Under local capture every recordable completion queues in order
        // with its own identity, claimless ones too: none waits in the
        // one-shot ordinary slot, where a later completion would replace it.
        let recipe_capture = self.recipe_completion_capture(capture_before, disposition, now);
        if let Some(Event::ShotCompleted {
            recipe_capture: slot,
            ..
        }) = out.events.get_mut(completed_event)
        {
            *slot = recipe_capture;
        }
        // Brew's weight tile: the cup's result, until it comes off.
        self.weight_chip.shot_ended(duration_to_ms(now));
    }

    /// The software zero ends with its shot's final weight (review #26): left
    /// latched it netted every later reading (hot-water pours overpoured by
    /// the cup's weight; the scale page read negative until the next
    /// espresso). The next reading is the scale's own again, so the step is
    /// neither a flow nor a load set down.
    fn drop_software_zero(&mut self) {
        let zero = std::mem::take(&mut self.saw_zero_offset_g);
        if zero != 0.0 {
            self.flow.reset();
            if let Some(net) = self.weight_gate.last_accepted() {
                self.weight_gate.rebase(net + zero);
            }
        }
    }

    /// Lock a deferred completion once the post-stop drip has settled — the
    /// weight stopped climbing for [`POST_SHOT_SETTLE_QUIET`], the cup was
    /// lifted, or the [`POST_SHOT_SETTLE_MAX`] backstop elapsed (geota/crema#64).
    /// Driven by the scale stream and `on_tick`; a no-op when no settle is in
    /// flight.
    fn maybe_finalize_post_shot_settle(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.post_shot_settle.is_none() {
            return;
        }
        // Read the accumulator's fields out first so the `&mut` borrow of
        // `post_shot_settle` below doesn't overlap them.
        let current = self.shot_metrics.final_weight;
        let cup_lifted = self.shot_metrics.cup_lifted;
        let settle = self
            .post_shot_settle
            .as_mut()
            .expect("checked is_some above");
        if let Some(w) = current
            && w > settle.best_weight + POST_SHOT_SETTLE_RISE_G
        {
            settle.best_weight = w;
            settle.last_rise = now;
        }
        let done = cup_lifted
            || now >= settle.deadline
            || now.saturating_sub(settle.last_rise) >= POST_SHOT_SETTLE_QUIET;
        if done {
            let settle = self.post_shot_settle.take().expect("checked is_some above");
            self.finalize_shot_completed(settle, now, out);
        }
    }

    /// Water started while the last shot's drip settle was still open: end
    /// the settle now, before the water (or its tare) reaches the scale, so
    /// it never counts toward the shot's weight. Ported from Decenza
    /// `6f81941b` (GPL-3.0, `endSettlingForHotWater`): a steady average seen
    /// during the settle is the cup at rest — save it, and it still trains
    /// the drip model; without one, save the last reading before the water
    /// and learn nothing from a drip cut short.
    fn end_settle_for_water(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(mut settle) = self.post_shot_settle.take() else {
            return;
        };
        let metrics = &mut self.shot_metrics;
        let clean_in_settle = metrics.clean_at.is_some_and(|at| at >= settle.began);
        match metrics.clean_weight {
            Some(clean) if clean_in_settle => {
                metrics.final_weight = Some(clean);
                metrics.cup_lifted = false;
            }
            _ => settle.learn_drip = false,
        }
        self.finalize_shot_completed(settle, now, out);
    }

    fn map_shot_event(&mut self, event: ShotEvent, now: Duration, out: &mut CoreOutput) {
        match event {
            ShotEvent::Started => {
                // A new shot before the previous shot's drip settle finalized —
                // flush it now so its (settled-so-far) completion is never lost
                // and the accumulator reset below starts from a clean slate (#64).
                // Its drip was cut short, so it trains nothing (REVIEW-399 S1).
                if let Some(mut settle) = self.post_shot_settle.take() {
                    settle.learn_drip = false;
                    self.finalize_shot_completed(settle, now, out);
                }
                self.shot_started = Some(now);
                self.keep_shots_behind();
                // A flow first seen mid-pour has something in the cup already:
                // no tare, here or at first flow (#317).
                self.shot_began_unseen = self.began_unseen();
                // The run claims its Shot step first: a hand brew it passes
                // over keeps its beans, so this shot's dose isn't theirs.
                self.recipe_shot_started(now, out);
                self.follow_shot_started();
                // This cup (#659): the profile this shot runs decides whether
                // its completion ends the cup; the Undo window closes.
                self.cup_shot_started(now);
                // The dose (#664): where it came from is locked now, from
                // Crema's start or the group head's, and the capture it uses
                // is claimed. A weigh from here on is the next shot's.
                self.dose_shot_started();
                // Brew's weight tile follows the cup now (display only).
                self.weight_chip.shot_started();
                // This shot's dose (#658): a ratio yield's stop target follows
                // it, and a dose change during the shot doesn't move it.
                // No usable dose locks "none" (0): the ratio stops at the
                // profile's grams for the whole shot, and a dose typed later
                // can't lower it.
                self.shot_dose_lock = Some(
                    self.shot_dose_g()
                        .filter(|d| d.is_finite() && *d > 0.0)
                        .unwrap_or(0.0),
                );
                self.recipe_note_shot_target();
                // What this shot runs (F10): the profile the DE1 holds, if the
                // core pushed it on this connection.
                self.shot_as_run =
                    self.profile_sync
                        .held_profile()
                        .map(|(profile, qc)| AsRunShot {
                            profile: profile.clone(),
                            qc: *qc,
                        });
                self.check_shots_behind();
                // What Brew had selected (REVIEW-CORE H3): frozen here, on
                // the machine's own start, so a group-head start records the
                // same bag, profile, grinder and grind an app start does.
                self.shot_selections_at_start = Some(self.user_session.shot_selections.clone());
                // The grind before this shot, or the grinder's reading now.
                let start_ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
                let shot_grinder = self.user_session.shot_selections.grinder_id.clone();
                (self.shot_grinder_observed, self.shot_grind_ended_at) =
                    self.grinder_observation_for_shot(start_ms, shot_grinder.as_deref());
                self.shot_stop_reason = None;
                self.shot_stopped_by_user = std::mem::take(&mut self.carried_user_stop);
                self.shot_stop_target_g = None;
                self.shot_step_skips.clear();
                // Flow hasn't begun yet (the shot opens in the heating phase) —
                // the elapsed clock is zeroed at the first preinfusion/pouring
                // phase below, so the preheat isn't counted. See `flow_started`.
                self.flow_started = None;
                self.flow_began_on_unknown = false;
                self.limit_from_ml = 0.0;
                self.flow.reset();
                // Fresh shot → fresh spike-gate baseline (the gate only
                // rejects while a shot is in progress). With auto-tare off
                // the user's zero stands (below): it is the last reading
                // before the open, and the step detector watches preheat
                // from it (§3.5, #389). So the gate keeps that reading, and
                // a load set down before the next one, in a dropout of the
                // scale's, is a step and not the shot's first baseline,
                // which would count it as coffee.
                match self
                    .scale
                    .last_reading_g
                    .filter(|_| !self.user_session.auto_tare && self.scale.codec.is_some())
                {
                    Some(zero) => self.weight_gate.rebase(zero),
                    None => self.weight_gate.reset(),
                }
                // Fresh shot → fresh running volume. The integrator keeps
                // its `last_sample_time` / `last_host_time` so the first
                // sample of the new shot still has a valid `dt` reference.
                self.volume_integrator.reset();
                // Fresh shot → fresh flow estimate, from the shot's dose. Only
                // an espresso profile: the DE1's flow is the pump's estimate,
                // poor at the low resistance of a pour-over, cleaning or
                // calibration profile.
                self.flow_leg_latched = false;
                // The machine's learned retention when adopted (#675), else
                // Decenza's; never less retention than Decenza's.
                let (retention, model_shots) = self.retention_in_use();
                self.flow_weight = estimates_cup_weight(self.active_beverage_type)
                    .then(|| FlowWeightEstimator::new(self.shot_dose_g(), retention))
                    .flatten();
                // Hidden water goes only to the estimate of the espresso
                // session its run opens into (#897): none here, none kept.
                if self.flow_weight.is_none() {
                    self.hidden_pour.forget();
                }
                // The blind water leg counts the same water as the estimate:
                // with no estimate (no dose, not espresso), the backstop alone.
                self.blind_bound = self
                    .flow_weight
                    .and_then(|_| self.blind_bound_in_use(self.shot_dose_g()));
                self.no_scale_bound = self
                    .flow_weight
                    .and(self.shot_dose_g())
                    .and_then(de1_domain::retention_fit::no_scale_default_bound);
                self.estimate_kept_g = self
                    .flow_weight
                    .and(self.shot_dose_g())
                    .map(|d| retention.per_dose * d + retention.base_g);
                self.flow_weight_model_shots = model_shots.filter(|_| self.flow_weight.is_some());
                // Wipe the previous shot's running peaks so this one starts
                // from a clean slate. (`Completed` already drains, but the
                // explicit reset keeps the invariant independent of call
                // order.)
                self.shot_metrics.reset();
                // The multiplier this shot runs with (#673).
                self.flow_cal_shot_started();
                // Re-arm the untared-cup guard for the fresh shot.
                self.untared_cup_tripped = false;
                self.saw_zero_offset_g = 0.0;
                self.untared_settle = None;
                self.untared_window_reopened = false;
                self.tare_fallback_wait_ended = None;
                self.preheat_anomaly_at = None;
                self.preheat_link_lost = false;
                self.gate_since = None;
                // Re-arm the "did the app stop this shot" latch — see the
                // field doc.
                self.stop_triggered_this_shot = false;
                self.stop_retried_this_shot = false;
                // Fresh shot → every step's weight exit re-arms. Nothing held
                // is released here: a reconnect mid-shot starts tracking the
                // shot the DE1 is still pulling on the program it began with.
                self.step_weight.reset_shot();
                self.first_step.shot_started();
                self.scale_timer_stopped_for_drop = false;
                // Auto-tare the connected scale so the cup starts from zero,
                // mirroring the legacy app's tare-at-shot-start behaviour —
                // gated on the latched user preference (default true). The
                // tare itself waits for a settled reading (Decenza
                // `da2e5495`): taring a load cell that is still ringing from
                // the cup going down / the GHC being pressed bakes the
                // transient in as the zero. See `auto_tare_pending` and
                // `handle_scale_weight`; first flow is the fallback.
                self.tare_gate = None;
                self.auto_tare_pending = self.user_session.auto_tare && !self.shot_began_unseen;
                self.pre_flow_unwatched = false;
                // With auto-tare off the user's own zero stands, unless the
                // scale reads a load when the shot opens (§3.5).
                if !self.user_session.auto_tare {
                    self.take_users_zero(true);
                }
                self.auto_tare_window.reset();
                self.last_auto_tare = None;
                self.tare_observed = false;
                self.tare_unlanded = false;
                // A scale at a live pace going into the shot can go slow at
                // its start and come back (a Bookoo's tare episode, #793).
                self.slow_recovery = SlowRecovery {
                    live_pace_ml: self
                        .slow_recovery
                        .live_pace_ml
                        .map(|_| self.volume_integrator.dispensed_ml()),
                    ..SlowRecovery::default()
                };
                self.last_raw_weight = None;
                self.pre_shot_zero_offset_g = 0.0;
                self.sample_flow_at = None;
                self.sample_flow_run = None;
                // Reset the scale's built-in timer so any residual from a
                // prior shot clears — but do NOT start it yet: the start
                // waits for first flow below, so the on-scale timer matches
                // the inbuilt shot clock instead of counting the pre-pour
                // heating (user report: the Bookoo's timer ran from shot
                // init and over-read every shot).
                // A Bookoo's reset is stop then reset: it ignores a reset
                // while its timer runs (#654). The check that it took
                // follows on the readings.
                self.timer_check = None;
                self.timer_reset_held = false;
                self.timer_switch = None;
                self.timer_start_sent = false;
                if !self.shot_began_unseen {
                    self.begin_shot_timer(now, out);
                }
                out.events.push(Event::ShotStarted);
            }
            ShotEvent::PhaseChanged(phase) => {
                // First flow (pump on) zeroes the elapsed clock; the pre-pour
                // heating/stabilising phases don't. Matches the recorded
                // `ShotRecord.duration` (the ShotMonitor times the same window).
                let named_flow = matches!(phase, ShotPhase::Preinfusion | ShotPhase::Pouring);
                if self.flow_started.is_none() && named_flow {
                    self.begin_flow(now, out);
                } else if named_flow && std::mem::take(&mut self.flow_began_on_unknown) {
                    // Flow began on an unknown substate, and this is the first
                    // named one: that was more heating, so the shot clock and
                    // the auto-stop's start move here (REVIEW-379). A firmware
                    // that never names its pour keeps the unknown start.
                    self.flow_started = Some(now);
                    if let Some(flow_stop) = self.auto_stop.as_mut() {
                        flow_stop.stop.restart_clock(now);
                    }
                    // The user's volume limit counts from here too; the
                    // backstop keeps counting every ml (REVIEW-385).
                    self.limit_from_ml = self.volume_integrator.pour_ml();
                    self.refresh_auto_stop_targets();
                }
                out.events.push(Event::ShotPhaseChanged { phase });
            }
            ShotEvent::FrameChanged(frame) => {
                // A guarded shot's come from `guarded_step_weight`.
                if !self.first_step.shot {
                    self.step_weight.on_frame(frame);
                }
                out.events.push(Event::ShotFrameChanged { frame });
            }
            ShotEvent::Completed(record) => {
                self.trail_session_ended("shot", &mut out.events);
                self.shot_started = None;
                self.shot_dose_lock = None;
                self.flow_started = None;
                // This cup (#659): what the shot ran is the cup at its stop;
                // a change after it (in the drip settle) is the next cup's.
                self.cup_shot_stopped();
                // Read BEFORE the reset two lines down: did this shot have a
                // weight/volume/max-time target armed, yet the app never
                // triggered its own stop? That means the DE1's own profile
                // frame timing ended the pour on its own — e.g. Quick
                // Controls dialled the yield up past what the profile's
                // frames can physically produce in their configured
                // duration. Silent otherwise: nothing here distinguishes it
                // from an ordinary, on-target app-triggered stop.
                let ended_without_triggering_stop =
                    self.reported_stop_targets
                        .is_some_and(|(armed, targets, _, _)| {
                            armed
                                && (targets.weight.is_some()
                                    || targets.volume.is_some()
                                    || targets.max_time.is_some())
                        })
                        && !self.stop_triggered_this_shot;
                // Reset the arming reporter so the NEXT shot re-announces its
                // targets.
                self.last_frame = None;
                self.reported_stop_targets = None;
                // End-of-shot latch reset (review #26). The software zero
                // stays until the drip settles: the readings in the settle
                // are this shot's (`finalize_shot_completed` drops it).
                self.untared_cup_tripped = false;
                self.untared_settle = None;
                // Harvest the weight-stop capture before dropping the
                // controller — it feeds the drip-learning sample below.
                let stop_capture = self
                    .take_auto_stop(true)
                    .as_ref()
                    .and_then(AutoStop::stop_capture);
                // Close any tare gate that never saw its confirmation reading.
                self.tare_gate = None;
                self.auto_tare_pending = false;
                // The shot's timer check ends with it.
                self.timer_check = None;
                // Stop the scale's built-in timer alongside the auto-stop.
                if !self.shot_began_unseen {
                    self.stop_shot_timer(out);
                }
                self.end_timer_switch(out);
                // `record.duration` is the domain `Duration`; narrow to the
                // u32 ms the FFI `ShotCompleted` event carries.
                let duration = u32::try_from(record.duration.as_millis()).unwrap_or(u32::MAX);
                let sample_count = u32::try_from(record.samples.len()).unwrap_or(u32::MAX);
                let settle = PostShotSettle {
                    sample_count,
                    record,
                    duration_ms: duration,
                    stop_capture,
                    ended_without_triggering_stop,
                    deadline: now + POST_SHOT_SETTLE_MAX,
                    best_weight: self.shot_metrics.final_weight.unwrap_or(f32::MIN),
                    last_rise: now,
                    began_unseen: self.shot_began_unseen,
                    learn_drip: !self.stop_retried_this_shot,
                    began: now,
                    stop_target_g: self.weight_intent(),
                    beverage_type: self.active_beverage_type,
                };
                // Post-stop drip settle (geota/crema#64): crema's drip-compensated
                // stop-at-weight halts the pump EARLY, so with a scale paired the
                // cup keeps filling for a few seconds after the DE1 reports Idle.
                // Defer the completion while the accumulator keeps ingesting scale
                // readings, then finalize with the settled weight — the scale's
                // ~10 Hz stream and `on_tick` drive the lock/backstop
                // ([`maybe_finalize_post_shot_settle`]). With no scale — or a shot
                // that recorded no weight — there is nothing to settle, so
                // finalize immediately (the unchanged, prompt path).
                if self.scale.codec.is_some()
                    && self.shot_metrics.final_weight.is_some()
                    && !settle.began_unseen
                {
                    self.post_shot_settle = Some(settle);
                } else {
                    self.finalize_shot_completed(settle, now, out);
                }
                // A profile picked during the shot takes over now, after the
                // shot's own stop has been harvested, its dose too.
                self.release_target_hold();
                self.push_scale_dose(out);
            }
        }
    }

    /// The espresso session's first flow: the clock starts, the fallback
    /// tare and the scale's timer go out, and the auto-stop is built, with
    /// whatever legs it has (`DESIGN.md` §3.3).
    fn begin_flow(&mut self, now: Duration, out: &mut CoreOutput) {
        self.flow_started = Some(now);
        // Zero held? Capture the residual post-tare zero the scale
        // had when flow started and correct every reading of the
        // shot by it (Decenza `da2e5495`; ±2 g, observed tare only).
        self.pre_shot_zero_offset_g = pre_shot_zero_offset(
            self.tare_observed && self.tare_gate.is_none(),
            self.last_raw_weight,
        );
        // Fallback: a scale that never settled during preheat (or
        // never reported) still gets its shot-start tare now.
        if self.auto_tare_pending {
            self.fire_shot_start_tare_late(now, out);
        }
        self.check_at_first_flow(now);
        self.auto_tare_window.reset();
        // Pump on: start the scale's built-in timer from the same
        // anchor the inbuilt clock uses (fires once per shot —
        // `flow_started` latches). A shot first seen mid-pour
        // leaves the scale's timer alone: it can only be wrong, and
        // the command can beep.
        if !self.shot_began_unseen {
            self.start_shot_timer(now, out);
        }
        self.arm_espresso_stop(now);
    }

    /// First flow includes an unknown substate after a pre-flow one
    /// (`DESIGN.md` §3.3). The monitor keeps the previous phase on one, so
    /// without this a shot that goes from Heating to an unnamed substate
    /// never starts its clock or its stop. If it was more heating, the cost
    /// is an early clock and a harmless tare.
    fn begin_flow_on_unknown(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.flow_started.is_none()
            && self.monitor.is_shot_in_progress()
            && self.last_state.is_some_and(|info| {
                info.state == MachineState::Espresso && info.substate == SubState::Unknown
            })
        {
            self.begin_flow(now, out);
            self.flow_began_on_unknown = true;
        }
    }

    /// Translate a domain [`WaterEvent`] into FFI [`Event`]s, and arm /
    /// disarm the hot-water-by-weight stop around the session.
    fn map_water_event(&mut self, event: WaterEvent, now: Duration, out: &mut CoreOutput) {
        match event {
            WaterEvent::Started(kind) => {
                // The water after a shot, started after the user ended it.
                let withdrawn =
                    kind == de1_domain::WaterSessionKind::HotWater && self.follow_is_withdrawn();
                // Hot water or a flush right after a shot: the shot's settle
                // ends first, before any tare below (Decenza `6f81941b`).
                self.end_settle_for_water(now, out);
                // Each session's volume counts from its own start, and its cup
                // from its own gate.
                self.volume_integrator.reset();
                self.gate_since = None;
                // Hot water with a scale: the user's volume IS the target,
                // auto-translated to grams — no separate setting. Tare on
                // entry (with the settle gate, same as an espresso start)
                // so the vessel's weight never counts as water; the tare
                // itself still respects the user's auto-tare preference.
                // Whoever started the pour — Crema, a remote or the
                // group-head button — gets the same stop: the resolved
                // target's weight (volume and ratio modes with an
                // operational scale; never time mode). Never the machine
                // echo, which can carry the 250 ml backstop (review #25).
                if kind == de1_domain::WaterSessionKind::HotWater {
                    // The run claims the Water step this pour counts for
                    // (§3.9), as a shot start claims its Shot step.
                    // Withdrawn water counts for none.
                    if withdrawn {
                        self.recipe_rowless_lost();
                    } else {
                        self.recipe_rowless_started(de1_domain::MachineSession::Water, now, out);
                    }
                    if !self.user_session.auto_tare {
                        self.take_users_zero(false);
                    }
                    // The pour's stop exists from its start (`DESIGN.md`
                    // §3.3), with its weight target and its V.
                    self.water_pour = Some(water_pour::WaterPour::begin(self.asked_water_target()));
                    self.arm_hot_water_stop(now);
                    self.tare_unlanded = false;
                    if self.user_session.auto_tare
                        && self.hot_water_stop_target_g().is_some()
                        && self.push_tare_command(TareReason::HotWater, out)
                    {
                        self.open_tare_gate(now);
                        if let Some(pour) = self.water_pour.as_mut() {
                            pour.tare_sent();
                        }
                    }
                }
                out.events.push(Event::WaterSessionStarted { kind });
                if withdrawn {
                    self.user_stop(now, out);
                    out.events.push(Event::CancelledWaterStopped {
                        message: "The DE1 started the hot water you had cancelled, so Crema \
                                  stopped it. Start it again if you want it."
                            .to_owned(),
                    });
                }
                if kind == de1_domain::WaterSessionKind::Flush {
                    self.start_on_flush_started();
                }
            }
            WaterEvent::Completed(record) => {
                self.take_auto_stop(false);
                self.water_pour = None;
                if record.kind == de1_domain::WaterSessionKind::HotWater {
                    self.trail_session_ended("pour", &mut out.events);
                }
                out.events.push(Event::WaterSessionCompleted {
                    kind: record.kind,
                    duration: duration_to_u32_ms(record.duration),
                });
                if record.kind == de1_domain::WaterSessionKind::HotWater {
                    self.recipe_rowless_completed(
                        de1_domain::MachineSession::Water,
                        record.duration,
                        None,
                        now,
                        out,
                    );
                }
                if record.kind == de1_domain::WaterSessionKind::Flush {
                    self.start_on_flush_completed(out);
                }
            }
        }
    }

    /// Translate a domain [`SteamEvent`] into FFI [`Event`]s. An eco-mode
    /// change also rewrites the packet's steam target temperature.
    fn map_steam_event(&mut self, event: SteamEvent, out: &mut CoreOutput) {
        match event {
            SteamEvent::Started => {
                self.steam_milk_started();
                self.milk_steam_started(out);
                // The run claims the Steam step this counts for (§3.9).
                // A top-up or a calibration steam counts for none (#848).
                if self.steam_milk.stand_in_s().is_some() {
                    self.recipe_rowless_lost();
                } else {
                    self.recipe_rowless_started(de1_domain::MachineSession::Steam, self.clock, out);
                }
                out.events.push(Event::SteamSessionStarted);
            }
            SteamEvent::Completed(record) => {
                let finish_c = self
                    .milk_steam_completed(record.steaming_duration, self.steam_milk.stop_cause());
                // Every stop is recorded (A11, #847).
                self.steam_milk_completed(record.steaming_duration, out);
                out.events.push(Event::SteamSessionCompleted {
                    duration: duration_to_u32_ms(record.duration),
                    steaming_duration: duration_to_u32_ms(record.steaming_duration),
                    sample_count: u32::try_from(record.samples.len()).unwrap_or(u32::MAX),
                });
                self.recipe_rowless_completed(
                    de1_domain::MachineSession::Steam,
                    record.steaming_duration,
                    finish_c,
                    self.clock,
                    out,
                );
            }
            SteamEvent::ClogSuspected(reason) => {
                out.events.push(Event::SteamClogSuspected { reason });
            }
            SteamEvent::EcoModeChanged(eco) => {
                out.events.push(Event::SteamEcoModeChanged { eco });
                // Not held in Steam: leaving eco as a steam session starts
                // must restore the steam target for that session. Any other
                // flow state (a pour, a shot) waits as usual.
                let steaming = self
                    .last_state
                    .is_some_and(|s| s.state == MachineState::Steam);
                self.drive_shot_settings(out, steaming);
            }
        }
    }

    /// The [`StopConfig`] for a new [`AutoStop`] — the legacy four-term SAW
    /// lead, using the connected scale's sensor lag.
    fn stop_config(&self) -> StopConfig {
        let scale_lag = self
            .scale
            .codec
            .as_ref()
            .map_or(DEFAULT_SCALE_LAG, Scale::sensor_lag);
        StopConfig::with_legacy_lead(STOP_WEIGHT_BEFORE, scale_lag, FlowAlgorithm::TheilSen)
    }

    /// Per-step weight exits (issue 11, decaid c89cd451): while the pour is
    /// flowing and no stop is owed, project the weight one SAW look-ahead
    /// ahead (the same legacy lead as stop-at-weight) and let
    /// [`StepWeightExit`] decide whether to command `SkipToNext` — once per
    /// frame, re-sent while the DE1 stays on the frame, never with no scale,
    /// and never on the last frame while a SAW target is armed.
    fn check_step_weight_exit(&mut self, estimate: Estimate, now: Duration, out: &mut CoreOutput) {
        if self.shot_started.is_none() || self.flow_started.is_none() || self.stop_in_hand() {
            return;
        }
        let projected =
            estimate.weight + estimate.flow.max(0.0) * self.stop_config().weight_lead.as_secs_f32();
        let saw_armed = self
            .effective_stop_targets()
            .is_some_and(|t| t.weight.is_some());
        // Only a trusted weight: an untared cup or a lost scale would read as
        // a step's weight, or never reach it.
        let scale_usable = self.espresso_authority() == WeightAuthority::Trusted;
        if self
            .step_weight
            .on_weight(projected, now, scale_usable, saw_armed)
        {
            self.request_state(MachineState::SkipToNext, Initiator::Core, out);
        }
    }

    /// The running shot's steps so far, for the Phase card: what ended each
    /// finished one, and the one it is in. Empty without a shot, or when the
    /// core doesn't know the profile it runs. Read it on each
    /// `ShotFrameChanged`.
    #[must_use]
    pub fn running_shot_steps(
        &self,
        units: &de1_domain::step_endings::StepUnits,
    ) -> Vec<de1_domain::step_endings::ShotStep> {
        use de1_domain::step_endings::{ShotStop, StepShot, step_endings};
        let samples = self.monitor.running_samples();
        let Some(ran) = self.shot_as_run.as_ref().filter(|_| !samples.is_empty()) else {
            return Vec::new();
        };
        let profile =
            de1_domain::to_wire(&de1_domain::effective_crema_profile(&ran.profile, &ran.qc));
        step_endings(&StepShot {
            profile: &profile,
            samples,
            duration: None,
            stop: ShotStop::Unknown,
            skips: (!self.read_only).then_some(&self.shot_step_skips),
            first_step_guard: self.first_step.shot,
        })
        .iter()
        .map(|step| step.view(units))
        .collect()
    }

    /// [`running_shot_steps`](Self::running_shot_steps) over JSON:
    /// `StepUnits` in, the `ShotStep` array out.
    ///
    /// # Errors
    ///
    /// The JSON error string on malformed units.
    pub fn running_shot_steps_json(&self, units_json: &str) -> Result<String, String> {
        let units = serde_json::from_str(units_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.running_shot_steps(&units)).map_err(|e| e.to_string())
    }

    /// What will end the shot: the live legs while a shot is running,
    /// otherwise what *would* arm if one started now. The `bool` is `true`
    /// while an espresso flows with at least one leg live.
    ///
    /// The single source of truth for every "what will stop this shot" surface.
    /// Pure — safe to call at any time, connected or not.
    #[must_use]
    pub fn stop_targets_projection(&self) -> (bool, StopTargets) {
        // Live, not as of the auto-stop's last refresh: a scale going stale
        // between inputs shows at once. The auto-stop refreshes to the same
        // legs before it judges any input.
        let targets = self.effective_stop_targets().unwrap_or(NO_LEGS);
        // Armed: an espresso flowing with at least one leg (`DESIGN.md` §3.3).
        let flowing = self
            .auto_stop
            .as_ref()
            .is_some_and(|f| f.legs == StopLegs::Espresso);
        let any_leg =
            targets.weight.is_some() || targets.volume.is_some() || targets.max_time.is_some() || {
                let resolved = self.resolved_legs();
                resolved.estimated.is_some() || resolved.flow_weight.is_some()
            };
        (flowing && any_leg, targets)
    }

    /// Why the weight leg is not armed even though a target IS configured, or
    /// `None` when it is armed or genuinely unset.
    ///
    /// The distinction matters to the UI: "no yield target" and "a 36 g target
    /// that cannot fire because the scale dropped" look identical in
    /// [`stop_targets_projection`](Self::stop_targets_projection)'s `weight`
    /// (both `None`) but mean opposite things to the person holding the cup.
    /// Deliberately silent when the user turned the stop OFF — that is a
    /// choice, not an impediment.
    #[must_use]
    pub fn weight_stop_blocked_by(&self) -> Option<&'static str> {
        // Nothing configured is not "blocked".
        self.effective_target_weight()?;
        if !self.user_session.stop_on_weight || self.user_session.weight_target_disabled {
            return None; // deliberately off
        }
        self.weight_blocked().map(Blocked::as_str)
    }

    /// Why the configured weight target isn't live, if it isn't.
    fn weight_blocked(&self) -> Option<Blocked> {
        if !self.user_session.stop_on_weight || self.user_session.weight_target_disabled {
            return None;
        }
        self.resolved_legs().blocked
    }

    /// The weight row's note: what the estimate is doing in the weight leg's
    /// place, or why weight is blocked.
    pub(crate) fn weight_blocked_note(&self) -> Option<&'static str> {
        if !self.user_session.stop_on_weight || self.user_session.weight_target_disabled {
            return None;
        }
        self.resolved_legs().note()
    }

    /// Whether the open session began before the app saw it, so nothing on
    /// the scale can be told from its tare. Never on a mirror: joining late
    /// says nothing about the shot, which the hub saw and stops on weight.
    fn began_unseen(&self) -> bool {
        !self.read_only && self.session.is_some_and(|s| s.observed == Observed::Unseen)
    }

    /// [`stop_targets_projection`](Self::stop_targets_projection) as JSON, for
    /// the FFI/wasm boundary.
    ///
    /// `weightConfigured` is the target that WOULD apply, and `weightBlocked`
    /// says what is stopping it — so a shell can keep showing the row the user
    /// set up, greyed with a reason, instead of silently dropping it when a
    /// scale disconnects mid-session.
    #[must_use]
    pub fn stop_targets_projection_json(&self) -> String {
        let (armed, t) = self.stop_targets_projection();
        serde_json::json!({
            "armed": armed,
            "weight": t.weight,
            "volume": t.volume,
            "maxTime": t.max_time,
            "weightConfigured": self.effective_target_weight(),
            "weightBlocked": self.weight_stop_blocked_by(),
            "weightBlockedNote": self.weight_blocked_note(),
            "weightTargetDisabled": self.user_session.weight_target_disabled,
        })
        .to_string()
    }
}

/// The value a Bengle (BLE v2) upload writes to the end-of-shot weight
/// register (MMR `0x803864`, grams × 100, 0 = off). de1app
/// (`de1_send_shot_frames` → `set_end_of_shot_weight`, `20e96d6`) writes the
/// profile's stop-at-weight target there on every v2 upload, and 0 when the
/// profile has none, so a value another app left persisted in the firmware
/// never carries over. Crema stops by weight app-side (lag-compensated, with
/// the stop-on-weight switch and the Quick-Controls yield) and does not drive
/// the Bengle's integrated scale, so it always clears the register: a machine
/// stop it cannot attribute must not end a Crema shot.
const END_OF_SHOT_WEIGHT_CLEARED: u32 = 0;

/// The MMR write that clears a Bengle's end-of-shot weight register (see
/// [`END_OF_SHOT_WEIGHT_CLEARED`]).
fn end_of_shot_weight_clear() -> Command {
    Command::WriteCharacteristic {
        target: WriteTarget::De1MmrWrite,
        data: mmr::write_request(
            mmr::END_OF_SHOT_WEIGHT_ADDRESS,
            &END_OF_SHOT_WEIGHT_CLEARED.to_le_bytes(),
        )
        .to_vec(),
        token: None,
    }
}

/// Assemble `profile` for `encoding`, with or without the default flow limit.
fn assemble(
    profile: &Profile,
    encoding: de1_protocol::FrameEncoding,
    default_flow_limit: bool,
) -> Result<de1_domain::AssembledProfile, de1_domain::DomainError> {
    if default_flow_limit {
        profile.assemble_for(encoding)
    } else {
        profile.assemble_without_default_flow_limit(encoding)
    }
}

/// NEVER arm the firmware-side dispensed-volume stop: the tail's
/// max_total_volume_ml drives the DE1's own (flow-integrated) volume
/// estimate, which mis-fires — reaprime: "not compatible with active
/// scale and breaks with high PI flows". All three reference apps
/// upload 0 = no limit (de1app binary.tcl:1001, reaprime
/// unified_de1.profile.dart:90, Decenza profile.cpp:1189) and stop by
/// volume app-side instead — our SAV, which is accurate, attributable
/// (`Event::StopTriggered`), and interceptable. The profile keeps its
/// authored value for SAV + export; only the wire tail is zeroed.
fn disarm_volume_stop(assembled: &mut de1_domain::AssembledProfile) {
    assembled.tail.max_total_volume_ml = 0;
}

/// The tank threshold `profile`'s upload writes, °C: its own, or 0.
fn tank_temp_c(profile: &Profile) -> u8 {
    profile
        .tank_temperature_opt()
        .map_or(0, |t| sweep::whole_degrees(t, MAX_TANK_TEMP_C))
}

/// All that the upload of `profile`, assembled as `program`, writes.
fn profile_writes(
    profile: &Profile,
    program: &first_step::MachineProgram,
    tank_temp_c: u8,
) -> profile_sync::ProfileWrites {
    let assembled = &program.assembled;
    profile_sync::ProfileWrites {
        header: assembled.header_packet().to_vec(),
        frames: assembled
            .frame_packets()
            .into_iter()
            .map(|p| p.to_vec())
            .collect(),
        tank_temp_c,
        title: profile.title.clone(),
        beverage_type: profile.beverage_type,
        step_weight: StepWeightExit::for_profile(profile),
        guard: program.guard,
    }
}

/// The fingerprint of an already-effective profile (no overrides left to
/// apply). Infallible in practice: a `CremaProfile` always serialises; the
/// empty fallback never matches a real fingerprint, so it can only cost a
/// redundant upload.
fn effective_fingerprint(effective: &CremaProfile) -> String {
    de1_domain::effective_profile_fingerprint(effective, &CupChanges::default()).unwrap_or_default()
}

/// The frame encoding a machine model takes: BLE v2 on a Bengle (de1app
/// `detect_ble_protocol_version`), classic otherwise.
fn frame_encoding_for(model: u32) -> de1_protocol::FrameEncoding {
    if de1_protocol::is_bengle_model(model) {
        de1_protocol::FrameEncoding::V2
    } else {
        de1_protocol::FrameEncoding::V1
    }
}

/// Internal: build a `WriteToMMR` [`CoreOutput`] for one register.
///
/// Used by the public [`CremaCore::write_mmr`] and every typed setter;
/// lockout-checking stays in the callers so a [`Event::FirmwareLockoutHit`]
/// names the actual setter, not this internal helper.
///
/// `byte_len` is clamped to `1..=4`; the value is encoded little-endian.
#[allow(clippy::cast_possible_truncation)]
fn mmr_write_command(register: MmrRegister, value: u32, byte_len: u8) -> CoreOutput {
    let mut out = CoreOutput::default();
    let bytes = value.to_le_bytes();
    let len = byte_len.clamp(1, 4) as usize;
    out.commands.push(Command::WriteCharacteristic {
        target: WriteTarget::De1MmrWrite,
        data: mmr::write_request(register.address(), &bytes[..len]).to_vec(),
        token: None,
    });
    out
}

/// The shells' event for a scale's config reply: only what the reply says is
/// `Some`.
fn scale_config_event(role: ScaleRole, response: ScaleConfigUpdate) -> Event {
    let (mut serial, mut firmware, mut anti_mistouch) = (None, None, None);
    let (mut active_mode, mut enabled_modes, mut offered_modes) = (None, None, None);
    let (mut power_on, mut auto_stop_for) = (None, None);
    match response {
        ScaleConfigUpdate::SerialInfo {
            firmware: f,
            serial: s,
            anti_mistouch: a,
        } => (firmware, serial, anti_mistouch) = (Some(f), Some(s), Some(a)),
        ScaleConfigUpdate::Settings {
            active_mode: active,
            enabled_modes: enabled,
            offered_modes: offered,
        } => {
            (active_mode, enabled_modes, offered_modes) = (Some(active), Some(enabled), offered);
        }
        ScaleConfigUpdate::PowerOn { mode } => power_on = Some(mode),
        ScaleConfigUpdate::AutoStop { settings } => auto_stop_for = Some(settings),
    }
    Event::ScaleConfig {
        role,
        anti_mistouch,
        active_mode,
        enabled_modes,
        serial,
        firmware,
        power_on,
        offered_modes,
        auto_stop_for,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use de1_domain::HOT_WATER_STOP_ON_SCALE_ML;
    use de1_domain::{HotWaterMode, ShotPhase};

    #[test]
    fn apply_common_settings_latches_every_settings_input() {
        let mut core = CremaCore::new();
        let settings = de1_domain::app_settings::CommonSettings {
            auto_tare: false,
            stop_on_weight: false,
            volume_stop_with_scale: Some(true),
            max_shot_duration_s: 50.0,
            weight_unit: "oz".into(),
            water_warn_ml: Some(200.0),
            scale_off_on_sleep: Some(true),
            dose_scale_off_on_sleep: Some(true),
            ..de1_domain::app_settings::default_common_settings()
        };
        core.apply_common_settings(&settings);
        assert!(core.user_session.scale_off_on_sleep && core.user_session.dose_scale_off_on_sleep);
        assert!(!core.user_session.auto_tare);
        assert!(!core.user_session.stop_on_weight);
        assert!(core.user_session.volume_stop_with_scale);
        assert_eq!(core.user_session.max_shot_duration, Some(50.0));
        assert_eq!(core.weight_unit_pref(), WeightUnit::Ounces);
        assert_eq!(core.low_water.warn_ml(), Some(200.0));
        // The defaults put each back: max shot 0 = none, volume stop unset = off.
        core.apply_common_settings(&de1_domain::app_settings::CommonSettings::default());
        assert!(
            core.user_session.auto_tare
                && core.user_session.stop_on_weight
                && !core.user_session.volume_stop_with_scale
        );
        assert_eq!(core.user_session.max_shot_duration, None);
        assert_eq!(core.weight_unit_pref(), WeightUnit::Grams);
        assert_eq!(core.low_water.warn_ml(), None);
    }
    use de1_protocol::{MachineState, SubState, heater_voltage_from_raw, requested_state};
    // Per-scale protocol modules used by the tests; the production lib
    // no longer reaches into these directly (the capability-driven
    // refactor consolidated everything through `Scale::*_command`).
    use de1_scale::{difluid, eureka_precisa, hiroia_jimmy, skale};

    /// A valid 19-byte `ShotSample` packet (the `de1-protocol` doctest fixture).
    const SAMPLE: [u8; 19] = [
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, 0x03, 0x96,
    ];

    /// A Bookoo weight packet reporting `centigrams` hundredths of a gram.
    // The three `as u8` casts are a standard big-endian byte split — each
    // shifted byte is masked to 8 bits by the cast, which is the intent.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn bookoo_packet(centigrams: u32) -> [u8; 20] {
        // A full 20-byte weight frame: 03 0b header (review #32), '+' sign,
        // the 24-bit weight, zeroed settings, and the trailing XOR the
        // parser verifies.
        let mut packet = [0u8; 20];
        packet[..10].copy_from_slice(&[
            0x03,
            0x0B,
            0,
            0,
            0,
            0,
            b'+',
            (centigrams >> 16) as u8,
            (centigrams >> 8) as u8,
            centigrams as u8,
        ]);
        packet[19] = packet[..19].iter().fold(0, |a, &b| a ^ b);
        packet
    }

    /// A live scale's readings over a pour, every 200 ms from `from_ms` to
    /// `to_ms`, rising evenly from `from_cg` to `to_cg` centigrams, until a
    /// stop triggers, and every reading's output, merged. Before the gate a jump across a gap is
    /// an anomaly that makes the shot blind (#753 step 2), so a test that
    /// wants the weight stop pours as a scale reports.
    pub(crate) fn bookoo_pour(
        core: &mut CremaCore,
        from_ms: u64,
        to_ms: u64,
        from_cg: u32,
        to_cg: u32,
    ) -> CoreOutput {
        let mut merged = CoreOutput::default();
        let steps = (to_ms - from_ms) / 200;
        for i in 0..=steps {
            let t = from_ms + i * 200;
            #[allow(clippy::cast_possible_truncation)]
            let cg = from_cg + ((u64::from(to_cg - from_cg) * i) / steps.max(1)) as u32;
            let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), t);
            let stopped = out
                .events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }));
            merged.events.extend(out.events);
            merged.commands.extend(out.commands);
            if stopped {
                break;
            }
        }
        merged
    }

    const HAND_BREW: &str = r#"{"id": "recipe:test", "name": "Test V60",
        "method": "pourover", "doseG": 15, "waterG": 250, "createdAt": 0, "updatedAt": 0,
        "steps": [{"kind": "pour", "targetWaterG": 50, "advance": "auto"},
                  {"kind": "wait", "durationS": 30, "advance": "manual"}]}"#;

    /// Issue #10: no DE1 write is ever issued by a hand brew, with the DE1
    /// there and idle.
    #[test]
    fn a_hand_brew_never_writes_to_the_de1() {
        use de1_domain::RunActionKind::{End, Next, Pause, Resume, Start};
        let mut core = CremaCore::new_app_start(1);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.arm_hand_brew(HAND_BREW);
        for (kind, at) in [Start, Pause, Resume, Next, End].into_iter().zip(1..) {
            let out = core.tap_hand_brew(kind, at * 1_000);
            assert!(out.commands.is_empty(), "{kind:?}: {:?}", out.commands);
        }
    }

    #[test]
    fn a_hand_brew_survives_a_de1_reset() {
        let mut core = CremaCore::new();
        core.arm_hand_brew(HAND_BREW);
        core.tap_hand_brew(de1_domain::RunActionKind::Start, 1_000);
        // The BLE manager resets the core on a DE1 drop, mid-pourover.
        core.reset();
        let run = core.recipe_run_view().expect("the run");
        assert_eq!(run.phase, de1_domain::RunPhase::Running);
        core.tap_hand_brew(de1_domain::RunActionKind::End, 2_000);
    }

    #[test]
    fn puck_resistance_weight_matches_p_over_f_squared() {
        // 9 bar at 2 g/s → 9 / 4 = 2.25.
        let r = puck_resistance_weight(9.0, 2.0).expect("a finite resistance");
        assert!((r - 2.25).abs() < 1e-5);
    }

    #[test]
    fn puck_resistance_weight_rejects_sub_floor_flow() {
        // Below RESISTANCE_WEIGHT_FLOW_FLOOR_G_PER_S: noisy near-zero
        // region — suppressed, matches the DE1-flow sibling.
        assert!(puck_resistance_weight(9.0, 0.0).is_none());
        assert!(puck_resistance_weight(9.0, 0.05).is_none());
    }

    #[test]
    fn puck_resistance_weight_rejects_nonfinite_inputs() {
        assert!(puck_resistance_weight(f32::NAN, 2.0).is_none());
        assert!(puck_resistance_weight(9.0, f32::NAN).is_none());
        assert!(puck_resistance_weight(f32::INFINITY, 2.0).is_none());
        assert!(puck_resistance_weight(9.0, f32::INFINITY).is_none());
    }

    #[test]
    fn telemetry_carries_no_resistance_weight_without_a_scale_estimate() {
        // No scale weight has been fed — the telemetry handler can't
        // compute a weight-derived resistance, so the field is `None`
        // and the chart falls back to the DE1-flow sibling.
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 3_500);
        let Some(Event::Telemetry {
            resistance_weight, ..
        }) = out
            .events
            .iter()
            .find(|e| matches!(e, Event::Telemetry { .. }))
            .cloned()
        else {
            panic!("expected a Telemetry event");
        };
        assert!(resistance_weight.is_none());
    }

    #[test]
    fn entering_espresso_emits_state_change_and_shot_start() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        assert!(out.events.contains(&Event::MachineStateChanged {
            state: MachineState::Espresso,
            substate: SubState::Pouring,
        }));
        assert!(out.events.contains(&Event::ShotStarted));
        assert!(out.events.contains(&Event::ShotPhaseChanged {
            phase: ShotPhase::Pouring,
        }));
    }

    #[test]
    fn an_unchanged_state_is_not_re_emitted() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[2, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 2_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::MachineStateChanged { .. }))
        );
    }

    #[test]
    fn a_shot_sample_emits_telemetry_with_elapsed_time() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[4, 5], 1_000); // starts a shot
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 3_500);
        let telemetry = out
            .events
            .iter()
            .find(|e| matches!(e, Event::Telemetry { .. }))
            .expect("a Telemetry event");
        let Event::Telemetry { elapsed, .. } = telemetry else {
            unreachable!("filtered for Telemetry");
        };
        assert_eq!(*elapsed, 2_500);
    }

    #[test]
    fn telemetry_elapsed_excludes_the_preheat_phase() {
        let mut core = CremaCore::new();
        // Enter Espresso in the HEATING substate (pump off): a shot starts, but
        // the elapsed clock has not — telemetry here reads elapsed 0.
        core.on_notification(Source::De1State, &[4, 1], 1_000); // 4=Espresso, 1=Heating
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 5_000); // 4s into heating
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::Telemetry { elapsed: 0, .. })),
            "heating-phase telemetry reads elapsed 0"
        );
        // Flow begins (pouring) 10s after the shot started — the clock zeroes here.
        core.on_notification(Source::De1State, &[4, 5], 11_000); // 5=Pouring
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 13_000); // 2s into flow
        let Some(Event::Telemetry { elapsed, .. }) = out
            .events
            .iter()
            .find(|e| matches!(e, Event::Telemetry { .. }))
        else {
            panic!("a Telemetry event");
        };
        assert_eq!(
            *elapsed, 2_000,
            "elapsed runs from flow start, not shot start"
        );
    }

    #[test]
    fn telemetry_before_a_shot_has_zero_elapsed_time() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 9_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::Telemetry { elapsed: 0, .. }))
        );
    }

    #[test]
    fn a_malformed_packet_yields_a_decode_error() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1State, &[], 1_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::DecodeError { .. }))
        );
    }

    #[test]
    fn on_tick_does_nothing_without_a_connected_scale() {
        let mut core = CremaCore::new();
        let out = core.on_tick(1_000_000);
        assert!(out.events.is_empty() && out.commands.is_empty());
    }

    #[test]
    fn a_scale_that_never_reports_is_dead_six_seconds_after_connect_once() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Silent from connect (#316): no stale episode, the link is presumed
        // dead at 5 s + 1 s, and only once, however often the shell reconnects.
        assert!(core.on_tick(5_999).events.is_empty());
        let out = core.on_tick(6_000);
        assert_eq!(
            out.events,
            [Event::ScaleLinkDead {
                reason: ScaleLinkDeadReason::Silent
            }]
        );
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(core.on_tick(20_000).events.is_empty());
    }

    #[test]
    fn on_tick_emits_scale_stale_once_per_stale_episode() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        // Within the timeout: no warning yet.
        assert!(core.on_tick(1_500).events.is_empty());
        // Past the 1 s timeout: ScaleStale fires.
        assert!(core.on_tick(2_100).events.contains(&Event::ScaleStale));
        // Still stale on the next tick, but the warning is not repeated.
        assert!(!core.on_tick(3_000).events.contains(&Event::ScaleStale));
    }

    #[test]
    fn a_fresh_scale_reading_re_arms_the_watchdog() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        assert!(core.on_tick(2_500).events.contains(&Event::ScaleStale));
        // A new reading re-arms the watchdog; staleness can be reported again.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_100), 3_000);
        assert!(core.on_tick(3_500).events.is_empty());
        assert!(core.on_tick(4_100).events.contains(&Event::ScaleStale));
    }

    fn dead_events(out: &CoreOutput) -> Vec<ScaleLinkDeadReason> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::ScaleLinkDead { reason } => Some(*reason),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_silent_scale_link_is_presumed_dead_once_after_the_grace() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        assert!(core.on_tick(2_100).events.contains(&Event::ScaleStale));
        // Stale, but within the 5 s grace: the stream may still resume.
        assert!(dead_events(&core.on_tick(6_900)).is_empty());
        assert_eq!(
            dead_events(&core.on_tick(7_000)),
            vec![ScaleLinkDeadReason::Silent]
        );
        // The shell tears down and reconnects; a scale that comes back silent
        // is not torn down again and again (no reconnect storm).
        for t in (8_000..120_000).step_by(1_000) {
            assert!(dead_events(&core.on_tick(t)).is_empty(), "at {t} ms");
        }
        // A reading re-arms it: the next silent episode is reported again.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_100), 120_000);
        assert!(dead_events(&core.on_tick(125_900)).is_empty());
        assert_eq!(
            dead_events(&core.on_tick(126_000)),
            vec![ScaleLinkDeadReason::Silent]
        );
    }

    #[test]
    fn three_failed_scale_writes_in_a_row_presume_the_link_dead() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
        assert_eq!(
            dead_events(&core.on_scale_write_result(false)),
            vec![ScaleLinkDeadReason::WritesFailing]
        );
        // The count starts over after it fires.
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
    }

    #[test]
    fn a_landed_write_or_a_reading_restarts_the_write_failure_count() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        core.on_scale_write_result(false);
        core.on_scale_write_result(false);
        core.on_scale_write_result(true);
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
        core.on_scale_write_result(false);
        // A scale streaming weight while it rejects a command is alive.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_100), 1_100);
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
        assert!(dead_events(&core.on_scale_write_result(false)).is_empty());
        assert_eq!(
            dead_events(&core.on_scale_write_result(false)),
            vec![ScaleLinkDeadReason::WritesFailing]
        );
    }

    #[test]
    fn scale_write_results_without_a_scale_do_nothing() {
        let mut core = CremaCore::new();
        for _ in 0..5 {
            assert!(core.on_scale_write_result(false).events.is_empty());
        }
    }

    #[test]
    fn disconnect_scale_clears_the_scale_slice_but_not_user_prefs() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        // The scale slice is populated.
        assert!(core.scale_capabilities().is_some());
        assert!(core.scale_uuids().is_some());
        assert!(core.scale_link().is_fresh());
        // A user pref to confirm it survives the disconnect.
        core.set_auto_tare(false);

        core.disconnect_scale();

        // Scale identity + every scale-derived reading is cleared...
        assert!(core.scale_capabilities().is_none());
        assert!(core.scale_uuids().is_none());
        assert_eq!(core.scale_link(), ScaleLink::Absent);
        assert!(core.last_scale_estimate.is_none());
        assert!(!core.scale.config_queried);
        // ...the stale watchdog is disarmed (no scale → no stale episode)...
        assert!(core.on_tick(9_999).events.is_empty());
        // ...but the user pref is untouched.
        assert!(!core.user_session.auto_tare);
    }

    #[test]
    fn reset_clears_session_state() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.reset();
        // After a reset the same state is "new" again, so the shot re-starts.
        let out = core.on_notification(Source::De1State, &[4, 5], 5_000);
        assert!(out.events.contains(&Event::ShotStarted));
    }

    #[test]
    fn connect_scale_identifies_a_known_scale() {
        let mut core = CremaCore::new();
        // A matched scale returns its display label.
        assert_eq!(
            core.connect_scale("BOOKOO_SC 1234", &[]),
            Some("Bookoo".to_owned())
        );
        // An unrecognised name returns None.
        assert_eq!(core.connect_scale("Some Random Device", &[]), None);
    }

    #[test]
    fn a_scale_weight_notification_emits_a_reading() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::ScaleReading { .. }))
        );
    }

    /// The weight carried by the first `Event::ScaleReading` in `out`, if any.
    fn scale_reading_weight(out: &CoreOutput) -> Option<f32> {
        out.events.iter().find_map(|e| match e {
            Event::ScaleReading { weight, .. } => Some(*weight),
            _ => None,
        })
    }

    #[test]
    fn auto_tare_suppresses_the_pre_tare_weight_spike() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Auto-tare is on by default; entering Espresso starts a shot, which
        // sends the tare and opens the settling gate.
        core.on_notification(Source::De1State, &[2, 0], 0);
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        assert!(out.events.contains(&Event::ShotStarted));
        // The pan/cup is still on the scale (35 g) while the hardware tare is in
        // flight — it must NOT be recorded as a spike.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 1_100);
        assert_eq!(
            scale_reading_weight(&out),
            Some(0.0),
            "pre-tare weight is reported as zero, not the pan weight"
        );
        // The scale reports ~zero: the tare landed, so the gate clears.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_200);
        assert_eq!(scale_reading_weight(&out), Some(0.0));
        // Real pour weight now flows through. Feed a short steady series so the
        // estimate settles regardless of the smoothing algorithm.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(500), 1_300);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(500), 1_400);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(500), 1_500);
        let w = scale_reading_weight(&out).expect("a reading");
        assert!((w - 5.0).abs() < 0.5, "post-tare weight recorded (got {w})");
    }

    /// A Bookoo weight packet for a signed weight in grams.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn bookoo_grams(g: f32) -> [u8; 20] {
        let mut p = bookoo_packet((g.abs() * 100.0).round() as u32);
        if g < 0.0 {
            p[6] = b'-';
            p[19] = p[..19].iter().fold(0, |a, &b| a ^ b);
        }
        p
    }

    /// The tares in `out`: a Bookoo tare is `01`, or `07` with it in
    /// automatic mode; one tare's frames count once.
    fn tare_writes(out: &CoreOutput) -> usize {
        let writes = scale_writes(out);
        let plain = writes
            .iter()
            .filter(|w| **w == bookoo::TARE.as_slice())
            .count();
        let and_start = writes
            .iter()
            .filter(|w| **w == bookoo::TARE_AND_START.as_slice())
            .count();
        plain.max(and_start)
    }

    /// Enter Espresso / Heating (preheat, no flow yet) with a Bookoo paired.
    fn preheating_core() -> CremaCore {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.on_notification(Source::De1State, &[4, 1], 1_000);
        assert!(out.events.contains(&Event::ShotStarted));
        assert_eq!(
            tare_writes(&out),
            0,
            "the shot-start tare waits for a settled reading"
        );
        core
    }

    #[test]
    fn the_shot_start_tare_waits_for_a_ringing_cell_to_settle() {
        let mut core = preheating_core();
        // Decenza's field trace: the cell swings -6.8 → +8.3 g around a 250 g cup.
        let mut t = 1_100;
        for g in [243.2, 258.3, 247.9, 254.1, 244.0, 256.5] {
            let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t);
            assert_eq!(tare_writes(&out), 0, "no tare on a moving reading ({g} g)");
            assert_eq!(
                scale_reading_weight(&out),
                Some(0.0),
                "cup weight stays hidden"
            );
            t += 100;
        }
        // The ringing dies: four readings within 1 g — the tare fires on the fourth.
        let mut fired = 0;
        for g in [250.4, 250.2, 250.6, 250.3] {
            let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t);
            fired += tare_writes(&out);
            assert_eq!(scale_reading_weight(&out), Some(0.0));
            t += 100;
        }
        assert_eq!(fired, 1);
        // The tare lands; nothing else fires.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), t);
        assert_eq!(tare_writes(&out), 0);
        assert_eq!(scale_reading_weight(&out), Some(0.0));
    }

    #[test]
    fn a_drifting_reading_never_settles_and_the_tare_falls_back_to_first_flow() {
        let mut core = preheating_core();
        let mut t = 1_100;
        for i in 0..12u16 {
            // 0.47 g/sample — inside the band per step, outside it per window.
            let out = core.on_notification(
                Source::ScaleWeight,
                &bookoo_grams(200.0 - 0.47 * f32::from(i)),
                t,
            );
            assert_eq!(tare_writes(&out), 0);
            t += 100;
        }
        // First flow: the tare the shot always got, now as the fallback.
        let out = core.on_notification(Source::De1State, &[4, 4], t);
        assert_eq!(tare_writes(&out), 1);
    }

    #[test]
    fn a_cup_put_down_during_preheat_is_re_tared_once_settled() {
        let mut core = preheating_core();
        let mut t = 1_100;
        // Empty platform: settles at ~0, the shot-start tare fires and lands.
        let mut fired = 0;
        for _ in 0..4 {
            fired += tare_writes(&core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), t));
            t += 100;
        }
        assert_eq!(fired, 1);
        core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), t);
        t += 1_000;
        // A 180 g cup goes down and rings, then settles: one re-tare.
        let mut fired = 0;
        for g in [172.0, 186.0, 179.0, 180.2, 180.1, 180.3, 180.2, 180.2] {
            fired += tare_writes(&core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t));
            t += 100;
        }
        assert_eq!(fired, 1, "the late cup gets exactly one settled tare");
    }

    #[test]
    fn the_pre_shot_zero_drift_is_corrected_for_the_whole_shot() {
        let mut core = preheating_core();
        let mut t = 1_100;
        for _ in 0..4 {
            core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), t);
            t += 100;
        }
        // Tare observed to land, then the zero creeps to -0.4 g during preheat.
        for g in [0.0, -0.1, -0.2, -0.3, -0.4] {
            core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t);
            t += 100;
        }
        core.on_notification(Source::De1State, &[4, 4], t); // first flow
        assert!((core.pre_shot_zero_offset_g + 0.4).abs() < 1e-4);
        // A pour to a steady raw 10.0 g reads as 10.4 g — the true yield. (A
        // jump straight to it would be a disturbance, `DESIGN.md` §3.5.)
        for i in 1..=25u8 {
            t += 100;
            core.on_notification(Source::ScaleWeight, &bookoo_grams(f32::from(i) * 0.4), t);
        }
        let mut w = None;
        for _ in 0..40 {
            t += 100;
            w = scale_reading_weight(&core.on_notification(
                Source::ScaleWeight,
                &bookoo_grams(10.0),
                t,
            ));
        }
        let w = w.unwrap();
        assert!((w - 10.4).abs() < 0.2, "corrected weight (got {w})");
        // The next shot starts from a clean zero.
        core.on_notification(Source::De1State, &[2, 0], t + 100);
        core.on_notification(Source::De1State, &[4, 1], t + 10_000);
        assert_eq!(core.pre_shot_zero_offset_g, 0.0);
    }

    #[test]
    fn no_zero_correction_without_an_observed_tare_or_beyond_two_grams() {
        // Beyond the bound: an untared cup, never an "offset".
        let mut core = preheating_core();
        let mut t = 1_100;
        for _ in 0..4 {
            core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), t);
            t += 100;
        }
        core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), t);
        t += 100;
        core.on_notification(Source::ScaleWeight, &bookoo_grams(-2.5), t);
        core.on_notification(Source::De1State, &[4, 4], t + 100);
        assert_eq!(core.pre_shot_zero_offset_g, 0.0);

        // The tare gate timed out instead of seeing the zero: not observed.
        let mut core = preheating_core();
        let mut t = 1_100;
        for _ in 0..4 {
            core.on_notification(Source::ScaleWeight, &bookoo_grams(1.5), t);
            t += 100;
        }
        // Stuck at 1.5 g past the 1.5 s gate timeout.
        core.on_notification(Source::ScaleWeight, &bookoo_grams(1.5), t + 1_600);
        core.on_notification(Source::De1State, &[4, 4], t + 1_700);
        assert_eq!(core.pre_shot_zero_offset_g, 0.0);
    }

    #[test]
    fn no_settle_gated_tare_when_auto_tare_is_off() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_auto_tare(false);
        core.on_notification(Source::De1State, &[4, 1], 1_000);
        let mut t = 1_100;
        for _ in 0..6 {
            let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(250.0), t);
            assert_eq!(tare_writes(&out), 0);
            // Not suppressed either: auto-tare off means the raw weight shows.
            assert!(scale_reading_weight(&out).unwrap() > 100.0);
            t += 100;
        }
        assert_eq!(
            tare_writes(&core.on_notification(Source::De1State, &[4, 4], t)),
            0
        );
    }

    /// A tare's wait that gives up without a reading near 0 leaves the zero
    /// unknown: coffee already on the scale, then a hand, as before
    /// REVIEW-451 S1. Weight is refused (`scale-not-tared`) and the readings
    /// show again; the tare landing late, a reading near 0, brings weight
    /// back (Decenza #1900).
    #[test]
    fn a_tare_wait_that_gives_up_unseen_refuses_weight_until_it_lands() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000); // gate opens at t=1000
        for (g, t) in [(1.6, 1_100), (1.8, 1_200), (8.0, 1_300), (8.2, 1_400)] {
            let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t);
            assert_eq!(scale_reading_weight(&out), Some(0.0), "{g} g held");
        }
        assert!(core.tare_gate.is_some(), "a rise doesn't end the wait");
        let mut g = 8.2;
        for t in (1_500..2_500).step_by(100) {
            g += 0.2;
            core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t);
        }
        let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(g + 0.2), 2_500);
        assert!(core.tare_gate.is_none(), "it gave up");
        assert_ne!(scale_reading_weight(&out), Some(0.0));
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
        assert!(core.untared_settle.is_none());
        // The tare lands late: the zero is known again.
        core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), 2_600);
        assert_eq!(core.weight_stop_blocked_by(), None);
        assert_eq!(core.session.map(|s| s.baseline), Some(Baseline::Tared));
    }

    /// REVIEW-454 B1: the first-flow tare is still in flight on an untared
    /// 200 g cup when a hand touches it. The held readings are the cup before
    /// the tare, so the touch proves nothing about the tare: the wait still
    /// sees the landing, which zeroes the cup and the hand.
    #[test]
    fn a_touch_before_the_tare_lands_keeps_the_wait() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000); // tare at first flow
        for (g, t) in [(200.0, 1_100), (206.0, 1_200), (200.2, 1_300)] {
            core.on_notification(Source::ScaleWeight, &bookoo_grams(g), t);
        }
        assert!(core.tare_gate.is_some(), "still waiting");
        // The tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_grams(0.1), 1_400);
        assert!(core.tare_gate.is_none());
        assert!(core.tare_observed, "the landing is seen as the tare's");
        assert!(core.untared_settle.is_none(), "no untared-cup settle");
    }

    /// A tare landing on a reading under 0 raises it to about 0. That ends
    /// the wait as a landing, not a rise: nothing is disturbed.
    #[test]
    fn a_tare_landing_from_under_zero_is_no_rise() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000); // gate opens at t=1000
        let out = core.on_notification(Source::ScaleWeight, &bookoo_grams(-5.4), 1_100);
        assert_eq!(scale_reading_weight(&out), Some(0.0));
        core.on_notification(Source::ScaleWeight, &bookoo_grams(0.0), 1_200);
        assert!(core.tare_gate.is_none(), "landed");
        assert!(core.tare_observed);
        assert!(core.untared_settle.is_none(), "no disturbance");
    }

    #[test]
    fn tare_gate_times_out_so_weight_is_never_lost() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000); // gate opens at t=1000
        // The scale never reaches zero (e.g. the tare failed). Before the
        // fallback timeout the weight is still suppressed...
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 1_400);
        assert_eq!(scale_reading_weight(&out), Some(0.0));
        // ...but after it (1000 + 1500 ms) weight resumes rather than sticking
        // at zero forever.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 2_600);
        let w = scale_reading_weight(&out).expect("a reading");
        assert!(
            (w - 35.0).abs() < 0.5,
            "weight resumes after the timeout (got {w})"
        );
    }

    #[test]
    fn no_tare_gate_when_auto_tare_is_disabled() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_auto_tare(false);
        // No auto-tare → no gate: weight is recorded as-is from the first
        // reading (the user is expected to tare manually).
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 1_100);
        let w = scale_reading_weight(&out).expect("a reading");
        assert!(
            (w - 35.0).abs() < 0.5,
            "no gate when auto-tare is off (got {w})"
        );
    }

    #[test]
    fn a_scale_weight_with_no_scale_connected_is_ignored() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        assert!(out.events.is_empty());
    }

    /// Decode a lowercase-hex string with no separators into bytes.
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn a_scale_command_serial_response_emits_a_scale_config_event() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // A real 03 0c serial response: fw 1.4.1, anti-mistouch on.
        let frame = hex("030c008d534e32343030643636613839653701ce");
        let out = core.on_notification(Source::ScaleCommand, &frame, 1_000);
        assert!(out.events.contains(&Event::ScaleConfig {
            role: ScaleRole::Cup,
            anti_mistouch: Some(true),
            active_mode: None,
            enabled_modes: None,
            serial: Some("SN2400d66a89e7".to_owned()),
            firmware: Some("1.4.1".to_owned()),
            power_on: None,
            offered_modes: None,
            auto_stop_for: None,
        }));
    }

    #[test]
    fn a_scale_command_settings_response_emits_a_scale_config_event() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // A real 03 0e settings response: Auto active, only Auto enabled.
        let frame = hex("030e02040000000000000000000000000000000b");
        let out = core.on_notification(Source::ScaleCommand, &frame, 1_000);
        assert!(out.events.contains(&Event::ScaleConfig {
            role: ScaleRole::Cup,
            anti_mistouch: None,
            active_mode: Some(2),
            enabled_modes: Some(0b100),
            serial: None,
            firmware: None,
            power_on: None,
            offered_modes: None,
            auto_stop_for: None,
        }));
    }

    #[test]
    fn a_bookoo_serial_reply_writes_nothing_itself() {
        // The keep-awake rides the shell's heartbeat clock alone (one write
        // per tick, none extra at connect).
        for fw in [141, 142, 143, 312, 400, 401] {
            let mut core = CremaCore::new();
            core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 500);
            core.connect_scale("BOOKOO_SC", &[]);
            let out = core.on_notification(Source::ScaleCommand, &bookoo_serial(fw), 1_000);
            assert!(scale_writes(&out).is_empty(), "fw {fw}");
        }
    }

    #[test]
    fn the_bookoo_keep_awake_goes_out_only_while_the_de1_is_connected_and_awake() {
        let mut core = bookoo_core_on(401);
        // No DE1 state at all (never connected, or switched off and reset).
        let out = core
            .scale_heartbeat()
            .expect("an Ultra V4.0.1 has a keep-awake");
        assert!(scale_writes(&out).is_empty(), "no DE1: no keep-awake");
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core
            .scale_heartbeat()
            .expect("an Ultra V4.0.1 has a keep-awake");
        assert_eq!(scale_writes(&out), vec![bookoo::KEEP_AWAKE.as_slice()]);
        for asleep in [MachineState::GoingToSleep, MachineState::Sleep] {
            core.on_notification(Source::De1State, &[asleep as u8, 0], 2_000);
            let out = core
                .scale_heartbeat()
                .expect("an Ultra V4.0.1 has a keep-awake");
            assert!(scale_writes(&out).is_empty(), "{asleep:?}");
        }
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 3_000);
        let out = core
            .scale_heartbeat()
            .expect("an Ultra V4.0.1 has a keep-awake");
        assert_eq!(scale_writes(&out), vec![bookoo::KEEP_AWAKE.as_slice()]);
        // An unplanned DE1 drop (the rear switch with the machine in Idle):
        // the shells call `de1_link_lost` and keep the core while they
        // reconnect; the scale link stays up.
        let _ = core.de1_link_lost();
        let out = core.scale_heartbeat().expect("the scale is still a V4.0.1");
        assert!(
            scale_writes(&out).is_empty(),
            "DE1 link lost: no keep-awake"
        );
        // The DE1 is back: its first state on the new link resumes it.
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 4_000);
        let out = core
            .scale_heartbeat()
            .expect("an Ultra V4.0.1 has a keep-awake");
        assert_eq!(scale_writes(&out), vec![bookoo::KEEP_AWAKE.as_slice()]);
        // A user disconnect resets the core; the scale link stays up.
        let _ = core.reset();
        let out = core.scale_heartbeat().expect("the scale is still a V4.0.1");
        assert!(
            scale_writes(&out).is_empty(),
            "DE1 disconnected: no keep-awake"
        );
        // Mini V1.4.2 alone gets the 0x12 form.
        let mut core = bookoo_core_on(142);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core
            .scale_heartbeat()
            .expect("a Mini V1.4.2 has a keep-awake");
        assert_eq!(
            scale_writes(&out),
            vec![bookoo::KEEP_AWAKE_V1_4_2.as_slice()]
        );
    }

    #[test]
    fn the_bookoo_heartbeat_is_unsupported_until_the_firmware_takes_one() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(core.scale_heartbeat().is_err());
        assert!(core.power_off_scale().is_err());
        for fw in [141, 312, 400] {
            assert!(bookoo_core_on(fw).scale_heartbeat().is_err(), "fw {fw}");
        }
        let core = bookoo_core_on(143);
        let out = core
            .power_off_scale()
            .expect("a Mini V1.4.3 has a shutdown");
        assert_eq!(scale_writes(&out), vec![bookoo::SHUTDOWN.as_slice()]);
    }

    #[test]
    fn entering_sleep_powers_off_a_bookoo_that_takes_the_shutdown_command() {
        let mut core = bookoo_core_on(400);
        core.set_scale_off_on_sleep(ScaleRole::Cup, true);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        assert!(scale_writes(&out).contains(&bookoo::SHUTDOWN.as_slice()));
        // Firmware without one (Ultra V3) gets nothing.
        let mut core = bookoo_core_on(312);
        core.set_scale_off_on_sleep(ScaleRole::Cup, true);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        let writes = scale_writes(&out);
        assert!(!writes.contains(&bookoo::SHUTDOWN.as_slice()));
        assert!(!writes.contains(&bookoo::SHUTDOWN_V1_4_2.as_slice()));
    }

    #[test]
    fn a_bookoo_ultra_sends_no_mode_select_and_sets_auto_stop_per_mode_on_v4() {
        let core = bookoo_core_on(403);
        assert!(core.set_scale_mode(1).commands.is_empty());
        assert_eq!(
            scale_writes(&core.set_scale_auto_stop_for(2, 1)),
            vec![
                hex("030a0b020202").as_slice(), // ratio mode: server removed
                bookoo::QUERY_SETTINGS.as_slice(),
            ]
        );
        assert!(core.set_scale_auto_stop_for(3, 1).commands.is_empty());
        // A Mini has one setting: nothing per mode.
        assert!(
            bookoo_core_on(143)
                .set_scale_auto_stop_for(1, 0)
                .commands
                .is_empty()
        );
    }

    /// An Ultra `03 0D` automatic-mode event frame.
    fn ultra_event(e: u8) -> Vec<u8> {
        let mut f = vec![0u8; 20];
        f[..3].copy_from_slice(&[0x03, 0x0D, e]);
        f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
        f
    }

    #[test]
    fn a_bookoo_ultra_is_tared_by_the_phase_its_events_report() {
        let tare = bookoo::TARE.as_slice();
        let tare_and_start = bookoo::TARE_AND_START.as_slice();
        let mut core = bookoo_core_on(403);
        assert_eq!(
            scale_writes(&core.tare_scale()),
            vec![tare],
            "phase unknown"
        );
        // Ready (02): 01, the documented tare there.
        core.on_notification(Source::ScaleWeight, &ultra_event(2), 1_000);
        assert_eq!(scale_writes(&core.tare_scale()), vec![tare], "ready");
        // Running (01): 01 (nothing tares there).
        core.on_notification(Source::ScaleCommand, &ultra_event(1), 1_100);
        assert_eq!(scale_writes(&core.tare_scale()), vec![tare], "running");
        // Done (00): 07 then 01.
        core.on_notification(Source::ScaleCommand, &ultra_event(0), 1_200);
        assert_eq!(
            scale_writes(&core.tare_scale()),
            vec![tare_and_start, tare],
            "done"
        );
        // Exit done (04): idle, 01.
        core.on_notification(Source::ScaleWeight, &ultra_event(4), 1_300);
        assert_eq!(scale_writes(&core.tare_scale()), vec![tare], "idle");
        // A stale done (the mode changed on the scale): the next settings
        // reply with a new index clears it.
        core.on_notification(Source::ScaleCommand, &bookoo_settings(1), 1_400);
        core.on_notification(Source::ScaleCommand, &ultra_event(0), 1_500);
        core.on_notification(Source::ScaleCommand, &bookoo_settings(0), 1_600);
        assert_eq!(scale_writes(&core.tare_scale()), vec![tare], "mode changed");
        // A reconnect starts with no phase.
        core.on_notification(Source::ScaleCommand, &ultra_event(0), 1_700);
        core.disconnect_scale();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleCommand, &bookoo_serial(403), 1_800);
        assert_eq!(scale_writes(&core.tare_scale()), vec![tare], "reconnected");
    }

    /// The events of a shot whose tare never zeroes the scale: `cup_cg`
    /// stays on it through the tare window, then the weight climbs 1 g per
    /// 100 ms. `mode` is the Mini's reported mode index (2 = Auto, so the
    /// tare is `01` and, when that does not land, `07` with one more wait —
    /// #654; 1 = Timer, so it is `01`).
    fn untared_shot_events(mode: u8, cup_cg: u32) -> Vec<Vec<Event>> {
        let mut core = bookoo_core_on(143);
        core.on_notification(Source::ScaleCommand, &bookoo_settings(mode), 100);
        core.set_test_profile_yield(Some(36.0));
        let mut steps = Vec::new();
        steps.push(core.on_notification(Source::De1State, &[2, 0], 0).events);
        steps.push(core.on_notification(Source::De1State, &[4, 5], 0).events);
        let mut at = 200;
        for _ in 0..8 {
            steps.push(
                core.on_notification(Source::ScaleWeight, &bookoo_packet(cup_cg), at)
                    .events,
            );
            at += 400;
        }
        steps.push(core.on_notification(Source::De1State, &[4, 4], at).events);
        for g in 1..=60 {
            at += 100;
            steps.push(
                core.on_notification(Source::ScaleWeight, &bookoo_packet(cup_cg + g * 100), at)
                    .events,
            );
        }
        steps
    }

    #[test]
    fn a_tare_and_start_that_does_not_zero_never_stops_on_the_scales_weight() {
        // A 40 g glass and a 300 g cup the tare never zeroes. What is
        // compared is what the guard and the weight stop did.
        let acted = |steps: Vec<Vec<Event>>| -> Vec<Event> {
            steps
                .into_iter()
                .flatten()
                .filter(|e| {
                    matches!(
                        e,
                        Event::StopTriggered { .. }
                            | Event::SawAutoZeroed { .. }
                            | Event::SawSuppressedUntaredCup { .. }
                    )
                })
                .collect()
        };
        // With 01 alone, or in Auto with the 07 and its extra wait (#654):
        // the tare is never seen landing, so the zero is unknown and weight
        // is refused for the shot. Before, the glass, under the guard's
        // 50 g threshold, read as coffee and the weight stop fired on it.
        for mode in [1, 2] {
            for cup_cg in [4_000, 30_000] {
                assert_eq!(
                    acted(untared_shot_events(mode, cup_cg)),
                    vec![],
                    "mode {mode}, cup {cup_cg} cg"
                );
            }
        }
    }

    #[test]
    fn a_scale_command_notification_with_no_scale_connected_is_ignored() {
        let mut core = CremaCore::new();
        let frame = hex("030c008d534e32343030643636613839653701ce");
        let out = core.on_notification(Source::ScaleCommand, &frame, 1_000);
        assert!(out.events.is_empty());
    }

    #[test]
    fn an_eclair_battery_frame_on_the_command_channel_rides_the_next_weight() {
        let mut core = CremaCore::new();
        core.connect_scale("ECLAIR-1", &[]);
        // `'B' 75 75` (decaid d6994ea0) — no event of its own.
        let out = core.on_notification(Source::ScaleCommand, &[0x42, 75, 75], 1_000);
        assert!(out.events.is_empty());
        let mut frame = [b'W', 0xDC, 0x05, 0, 0, 0, 0, 0, 0, 0]; // 1500 mg
        frame[9] = frame[1..9].iter().fold(0u8, |a, &b| a ^ b);
        let out = core.on_notification(Source::ScaleWeight, &frame, 1_100);
        let battery = out.events.iter().find_map(|e| match e {
            Event::ScaleReading { device_battery, .. } => Some(*device_battery),
            _ => None,
        });
        assert_eq!(battery, Some(Some(75)));
    }

    #[test]
    fn an_unrecognised_scale_command_frame_is_dropped_silently() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // A 03 0b weight-notification frame is not a command response — it is
        // dropped without a DecodeError, as it is not modelled here.
        let frame = hex("030b000000012b0000002b0000640096010000fa");
        let out = core.on_notification(Source::ScaleCommand, &frame, 1_000);
        assert!(out.events.is_empty());
    }

    #[test]
    fn the_first_weight_notification_issues_the_connect_time_queries() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // The first weight notification stands in for a connect hook: it must
        // emit the 0x0a serial query and the 0x0f settings query, once.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        let writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        assert!(writes.contains(&bookoo::QUERY_SERIAL.as_slice()));
        assert!(writes.contains(&bookoo::QUERY_SETTINGS.as_slice()));
    }

    #[test]
    fn the_connect_time_queries_are_issued_only_once() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        // A second weight notification must not re-issue the connect queries.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(2_100), 2_000);
        assert!(
            !out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
        );
    }

    #[test]
    fn the_connect_time_queries_are_re_armed_by_a_fresh_connect() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_000), 1_000);
        // Reconnecting a scale re-arms the one-shot queries.
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(2_100), 2_000);
        assert!(
            out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
        );
    }

    #[test]
    fn a_weight_only_scale_issues_no_connect_time_queries() {
        let mut core = CremaCore::new();
        // A weight-only scale has no configurable settings — the connect-time
        // queries are capability-gated, so nothing is emitted.
        core.connect_scale("Decent Scale ABC", &[]);
        let frame = [0x03, 0xCE, 0x07, 0xD0, 0x00, 0x00, 0x00];
        let out = core.on_notification(Source::ScaleWeight, &frame, 1_000);
        assert!(
            !out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
        );
    }

    // ----- Read-only mirror (multi-device secondary) ----------------------

    #[test]
    fn a_read_only_mirror_suppresses_commands_but_not_events() {
        // The connect-time scale queries are a convenient autonomous command —
        // a normal core emits them on the first capability-scale weight.
        let packet = bookoo_packet(2_000);

        let mut normal = CremaCore::new();
        normal.connect_scale("BOOKOO_SC", &[]);
        let normal_out = normal.on_notification(Source::ScaleWeight, &packet, 1_000);
        assert!(
            !normal_out.commands.is_empty(),
            "baseline: a normal core drives hardware (emits the connect-time queries)",
        );

        // A read-only mirror (a secondary) fed the identical notification must
        // emit zero commands — it decodes for its UI but never drives hardware —
        // while producing exactly the same decoded events.
        let mut mirror = CremaCore::new();
        mirror.connect_scale("BOOKOO_SC", &[]);
        mirror.set_read_only(true);
        let mirror_out = mirror.on_notification(Source::ScaleWeight, &packet, 1_000);
        assert!(
            mirror_out.commands.is_empty(),
            "a read-only mirror must emit no commands",
        );
        assert_eq!(
            mirror_out.events, normal_out.events,
            "read-only suppresses commands only — events are unaffected",
        );
    }

    /// The projection is what every "what will stop this shot" surface must
    /// render. Between shots it reports the PROSPECTIVE picture, so a shell no
    /// longer has to re-derive it from its own copy of the inputs — the
    /// divergence that let the Brew card show a confident 36 g target while
    /// the core had armed nothing (geota/crema#56).
    #[test]
    fn projection_reports_prospective_targets_between_shots() {
        let mut core = CremaCore::new();
        // Nothing configured: the projection says so out loud.
        assert_eq!(
            core.stop_targets_projection(),
            (
                false,
                StopTargets {
                    weight: None,
                    volume: None,
                    max_time: None
                }
            )
        );

        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        core.set_test_profile_yield(Some(36.0));
        core.set_max_shot_duration(Some(80.0));
        core.set_test_volume_limit(Some(36.0));

        // Still idle — but the shell can now show exactly what would fire,
        // including the volume leg's demotion behind the resolved weight leg.
        let (armed, t) = core.stop_targets_projection();
        assert!(!armed, "no shot is running yet");
        assert_eq!(t.weight, Some(36.0));
        assert_eq!(t.max_time, Some(80.0));
        assert_eq!(t.volume, None, "volume stands down behind a weight target");

        // Once the shot runs, the same call reports the live armed picture.
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        // The fallback tare at first flow lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_100);
        let (armed, t) = core.stop_targets_projection();
        assert!(armed, "the shot is running");
        assert_eq!(t.weight, Some(36.0));
    }

    /// A scale dropping mid-shot must not make the user's yield target simply
    /// vanish: the projection keeps reporting what they configured, plus why it
    /// can no longer fire, so the row stays on screen with a reason attached.
    #[test]
    fn a_scale_drop_mid_shot_reports_the_target_and_the_reason() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_100);
        assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
        assert_eq!(core.weight_stop_blocked_by(), None);

        core.disconnect_scale();

        // The armed leg is gone — that part is honest, SAW genuinely cannot fire.
        assert_eq!(core.stop_targets_projection().1.weight, None);
        // …but the target the user set, and the reason, are still reportable.
        // The cup had no weight yet: the user is asked to stop by hand.
        assert_eq!(core.effective_target_weight(), Some(36.0));
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
    }

    /// Turning the stop OFF is a choice, not an impediment — no warning.
    #[test]
    fn a_deliberately_disabled_weight_stop_is_not_reported_as_blocked() {
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(36.0));
        core.set_stop_on_weight(false);
        assert_eq!(core.weight_stop_blocked_by(), None);
    }

    /// A target that cannot arm must read as absent BEFORE the shot, not after
    /// it has already over-poured.
    #[test]
    fn projection_shows_an_unarmable_weight_leg_while_idle() {
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(36.0));
        // No scale: SAW cannot arm, so the projection must not promise it.
        let (_, t) = core.stop_targets_projection();
        assert_eq!(t.weight, None, "no scale, so no weight stop");
        core.connect_scale("BOOKOO_SC", &[]);
        assert_eq!(
            core.stop_targets_projection().1.weight,
            None,
            "connected, but not reporting"
        );
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        assert_eq!(core.stop_targets_projection().1.weight, Some(36.0));
    }

    /// geota/crema#56: a DE1 reconnect wiped the stop targets, so the next
    /// shot armed nothing at all. Reproduces the reporter's exact setup —
    /// a 36 g recipe target, an 80 s cap, and a shot started at the GHC (a
    /// bare DE1 state notification, with no app shot-start push to rescue it).
    #[test]
    fn stop_targets_survive_a_reset_so_a_ghc_shot_still_arms() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.set_max_shot_duration(Some(80.0));
        core.set_test_volume_limit(Some(36.0));

        // The DE1 drops and reconnects — the BLE manager resets the core.
        core.reset();

        assert_eq!(core.effective_target_weight(), Some(36.0));
        assert_eq!(core.user_session.max_shot_duration, Some(80.0));
        assert_eq!(core.profile_volume_limit(), Some(36.0));
        assert!(core.user_session.stop_on_weight);
        assert!(core.user_session.auto_tare);

        // A GHC start: nothing but the machine's own state notification.
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 500);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        // The fallback tare at first flow lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_100);
        let armed = &core
            .auto_stop
            .as_ref()
            .expect("a GHC shot after a reconnect must still arm an auto-stop")
            .stop;
        assert_eq!(
            armed.targets().weight,
            Some(36.0),
            "the recipe's weight target must survive the reconnect"
        );
        assert_eq!(armed.targets().max_time, Some(80.0));
    }

    /// The behaviour toggles are user settings, not session state — a
    /// reconnect must not silently re-enable a stop the user turned off.
    #[test]
    fn stop_toggles_survive_a_reset() {
        let mut core = CremaCore::new();
        core.set_stop_on_weight(false);
        core.set_auto_tare(false);
        core.set_volume_stop_with_scale(true);
        core.set_weight_target_disabled(true);
        core.reset();
        assert!(!core.user_session.stop_on_weight);
        assert!(!core.user_session.auto_tare);
        assert!(core.user_session.volume_stop_with_scale);
        assert!(core.user_session.weight_target_disabled);
    }

    #[test]
    fn read_only_survives_a_reset() {
        // The BLE manager resets the core on every disconnect; the read-only
        // role is device config, not session state, so it must persist — else a
        // reconnect would turn the mirror back into an authoritative core.
        let mut core = CremaCore::new();
        core.set_read_only(true);
        core.reset();
        assert!(
            core.is_read_only(),
            "reset() must preserve the read-only role"
        );
    }

    // ----- Decent Scale LCD + heartbeat -----------------------------------

    /// Extract the bytes of the single `WriteScale` command in `out`, or
    /// panic if none was emitted. Helper for the LCD / heartbeat tests.
    fn the_only_scale_write(out: &CoreOutput) -> &[u8] {
        let writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        assert_eq!(writes.len(), 1, "expected exactly one WriteScale command");
        writes[0]
    }

    #[test]
    fn enable_scale_lcd_on_decent_emits_the_known_wire_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        let out = core
            .enable_scale_lcd(WeightUnit::Grams)
            .expect("decent scale supports lcd");
        assert_eq!(the_only_scale_write(&out), decent_scale::LCD_ENABLE_GRAMS);
    }

    #[test]
    fn enable_scale_lcd_on_decent_in_ounces_emits_the_ounces_packet() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        let out = core
            .enable_scale_lcd(WeightUnit::Ounces)
            .expect("decent scale supports lcd");
        assert_eq!(the_only_scale_write(&out), decent_scale::LCD_ENABLE_OUNCES);
    }

    #[test]
    fn disable_scale_lcd_on_decent_emits_the_known_wire_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        let out = core.disable_scale_lcd().expect("decent scale supports lcd");
        assert_eq!(the_only_scale_write(&out), decent_scale::LCD_DISABLE);
    }

    #[test]
    fn scale_heartbeat_on_decent_emits_the_known_wire_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        let out = core
            .scale_heartbeat()
            .expect("decent scale needs heartbeat");
        assert_eq!(the_only_scale_write(&out), decent_scale::HEARTBEAT);
    }

    #[test]
    fn scale_methods_error_when_no_scale_is_connected() {
        let mut core = CremaCore::new();
        assert!(matches!(
            core.enable_scale_lcd(WeightUnit::Grams).unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
        assert!(matches!(
            core.disable_scale_lcd().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
        assert!(matches!(
            core.scale_heartbeat().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
        assert!(matches!(
            core.power_off_scale().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
    }

    #[test]
    fn lcd_methods_error_for_a_scale_without_lcd() {
        // Bookoo has no settable on-scale LCD — every LCD method must
        // surface `UnsupportedOnHardware` rather than silently no-op.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(matches!(
            core.enable_scale_lcd(WeightUnit::Grams).unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
        assert!(matches!(
            core.disable_scale_lcd().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
        assert!(matches!(
            core.scale_heartbeat().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
    }

    #[test]
    fn power_off_scale_errors_for_a_scale_without_power_off() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let err = core.power_off_scale().unwrap_err();
        assert!(matches!(err, AppError::UnsupportedOnHardware { .. }));
    }

    #[test]
    fn power_off_scale_on_decent_emits_the_known_wire_bytes() {
        // The byte sequence is sent unconditionally on any connected
        // Decent Scale — older firmware versions silently no-op on it.
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        let out = core
            .power_off_scale()
            .expect("decent scale supports power-off");
        assert_eq!(the_only_scale_write(&out), decent_scale::POWER_OFF);
    }

    #[test]
    fn set_weight_unit_pref_round_trips() {
        let mut core = CremaCore::new();
        assert_eq!(core.weight_unit_pref(), WeightUnit::Grams);
        core.set_weight_unit_pref(WeightUnit::Ounces);
        assert_eq!(core.weight_unit_pref(), WeightUnit::Ounces);
    }

    #[test]
    fn entering_idle_picks_the_ounces_lcd_packet_when_the_pref_is_ounces() {
        // The auto-policy in handle_state reads the cached pref so an Idle
        // entry matches the unit the shell is showing.
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        core.set_weight_unit_pref(WeightUnit::Ounces);
        core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 2_000);
        let writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        assert!(
            writes.contains(&decent_scale::LCD_ENABLE_OUNCES.as_slice()),
            "expected LCD_ENABLE_OUNCES on Idle entry with ounces pref, got {writes:?}"
        );
    }

    #[test]
    fn entering_idle_auto_enables_the_decent_scale_lcd() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        // Transition Sleep -> Idle. The first state notification doesn't
        // emit (no prior state) but the second one — entering Idle from
        // Sleep — must fire the LCD-enable write.
        core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 2_000);
        let writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        assert!(
            writes.contains(&decent_scale::LCD_ENABLE_GRAMS.as_slice()),
            "expected LCD_ENABLE_GRAMS on Idle entry, got {writes:?}"
        );
    }

    #[test]
    fn entering_sleep_auto_disables_the_decent_scale_lcd() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        // Transition Idle -> Sleep. The second notification — entering
        // Sleep from Idle — must fire the LCD-disable write.
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        let writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        assert!(
            writes.contains(&decent_scale::LCD_DISABLE.as_slice()),
            "expected LCD_DISABLE on Sleep entry, got {writes:?}"
        );
    }

    #[test]
    fn scale_connect_lights_the_lcd_when_the_de1_is_not_asleep() {
        // Issue #29: the LCD-enable sequence used to ride only a DE1 Idle
        // *transition*, so a Skale II that dropped and auto-reconnected while
        // the DE1 sat in Idle stayed black until the next sleep/wake cycle.
        // The post-connect hook must light it.
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 1_000);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 2_000);
        core.connect_scale("Skale2", &[]);
        let out = core.query_scale_settings();
        let writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        for expected in [
            [skale::CMD_SCREEN_ON],
            [skale::CMD_DISPLAY_WEIGHT],
            [skale::CMD_ENABLE_GRAMS],
        ] {
            assert!(
                writes.contains(&expected.as_slice()),
                "expected {expected:02X?} in the connect writes, got {writes:?}"
            );
        }
    }

    #[test]
    fn scale_connect_lights_the_lcd_with_no_de1_connected() {
        // Scale-only usage: with no DE1 there is never an Idle transition,
        // so the connect hook is the only chance to turn the display on.
        let mut core = CremaCore::new();
        core.connect_scale("Skale2", &[]);
        let out = core.query_scale_settings();
        let lit = out.commands.iter().any(|c| {
            matches!(c, Command::WriteScale { data } if data.as_slice() == [skale::CMD_SCREEN_ON])
        });
        assert!(lit, "expected SCREEN_ON with no DE1 state known");
    }

    #[test]
    fn scale_connect_leaves_the_lcd_dark_while_the_de1_sleeps() {
        // The display follows the machine's sleep state — a scale that
        // reconnects next to a sleeping DE1 must stay dark.
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        core.connect_scale("Skale2", &[]);
        let out = core.query_scale_settings();
        let lit = out.commands.iter().any(|c| {
            matches!(c, Command::WriteScale { data } if data.as_slice() == [skale::CMD_SCREEN_ON])
        });
        assert!(!lit, "expected no SCREEN_ON while the DE1 sleeps");
    }

    #[test]
    fn the_decent_scale_lcd_auto_policy_is_silent_for_a_non_decent_scale() {
        // The auto-policy is Decent-Scale-only; a Bookoo (or no scale)
        // sees no LCD writes on the same state transitions.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 2_000);
        let lcd_writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .filter(|w| {
                *w == decent_scale::LCD_ENABLE_GRAMS.as_slice()
                    || *w == decent_scale::LCD_DISABLE.as_slice()
            })
            .collect();
        assert!(
            lcd_writes.is_empty(),
            "unexpected LCD writes: {lcd_writes:?}"
        );
    }

    // ----- PR G: per-scale parity sweep -----------------------------------

    /// Helper: collect the bytes of every `WriteScale` command in `out`.
    fn scale_writes(out: &CoreOutput) -> Vec<&[u8]> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect()
    }

    // ----- Skale II LCD auto-policy ---------------------------------------

    #[test]
    fn enable_scale_lcd_on_skale_emits_screen_on_and_display_weight() {
        let mut core = CremaCore::new();
        core.connect_scale("Skale-9", &[]);
        let out = core
            .enable_scale_lcd(WeightUnit::Grams)
            .expect("skale supports lcd");
        let writes = scale_writes(&out);
        // Legacy sends `ED` (screen-on) then `EC` (display-weight), in order.
        // Grams pref also sends `03` (enable-grams).
        assert_eq!(
            writes,
            vec![
                [skale::CMD_SCREEN_ON].as_slice(),
                [skale::CMD_DISPLAY_WEIGHT].as_slice(),
                [skale::CMD_ENABLE_GRAMS].as_slice(),
            ]
        );
    }

    #[test]
    fn enable_scale_lcd_on_skale_skips_the_unit_write_when_pref_is_ounces() {
        let mut core = CremaCore::new();
        core.connect_scale("Skale-9", &[]);
        let out = core
            .enable_scale_lcd(WeightUnit::Ounces)
            .expect("skale supports lcd");
        let writes = scale_writes(&out);
        // No `0x03` enable-grams write when the user prefers ounces.
        assert!(!writes.contains(&[skale::CMD_ENABLE_GRAMS].as_slice()));
        assert!(writes.contains(&[skale::CMD_SCREEN_ON].as_slice()));
        assert!(writes.contains(&[skale::CMD_DISPLAY_WEIGHT].as_slice()));
    }

    #[test]
    fn disable_scale_lcd_on_skale_emits_screen_off() {
        let mut core = CremaCore::new();
        core.connect_scale("Skale-9", &[]);
        let out = core.disable_scale_lcd().expect("skale supports lcd");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![[skale::CMD_SCREEN_OFF].as_slice()]);
    }

    #[test]
    fn entering_idle_auto_enables_the_skale_lcd() {
        let mut core = CremaCore::new();
        core.connect_scale("Skale-9", &[]);
        core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 2_000);
        let writes = scale_writes(&out);
        assert!(writes.contains(&[skale::CMD_SCREEN_ON].as_slice()));
        assert!(writes.contains(&[skale::CMD_DISPLAY_WEIGHT].as_slice()));
    }

    #[test]
    fn entering_sleep_auto_disables_the_skale_lcd() {
        let mut core = CremaCore::new();
        core.connect_scale("Skale-9", &[]);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        let writes = scale_writes(&out);
        assert!(writes.contains(&[skale::CMD_SCREEN_OFF].as_slice()));
    }

    // ----- Eureka Precisa methods + auto-off-on-sleep ---------------------

    #[test]
    fn power_off_scale_on_eureka_emits_the_known_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("CFS-9002", &[]);
        let out = core.power_off_scale().expect("eureka supports power-off");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![eureka_precisa::TURN_OFF.as_slice()]);
    }

    #[test]
    fn solo_barista_accepts_the_eureka_precisa_commands() {
        // Solo Barista is codec-identical to Eureka Precisa — the same
        // bytes go out via the capability dispatch.
        let mut core = CremaCore::new();
        core.connect_scale("LSJ-001", &[]);
        let out = core
            .power_off_scale()
            .expect("solo barista supports power-off");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![eureka_precisa::TURN_OFF.as_slice()]);
    }

    #[test]
    fn scale_beep_on_eureka_emits_the_known_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("CFS-9002", &[]);
        let out = core.scale_beep().expect("eureka supports beep");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![eureka_precisa::BEEP.as_slice()]);
    }

    #[test]
    fn set_scale_unit_grams_on_eureka_emits_the_set_unit_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("CFS-9002", &[]);
        let out = core
            .set_scale_unit_grams()
            .expect("eureka supports set-unit-grams");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![eureka_precisa::SET_UNIT_GRAMS.as_slice()]);
    }

    #[test]
    fn beep_and_set_unit_error_for_a_scale_without_them() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(matches!(
            core.scale_beep().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
        assert!(matches!(
            core.set_scale_unit_grams().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
    }

    #[test]
    fn entering_sleep_fires_scale_power_off_when_the_opt_in_is_on() {
        let mut core = CremaCore::new();
        core.connect_scale("CFS-9002", &[]);
        core.set_scale_off_on_sleep(ScaleRole::Cup, true);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        let writes = scale_writes(&out);
        assert!(writes.contains(&eureka_precisa::TURN_OFF.as_slice()));
    }

    #[test]
    fn entering_sleep_does_not_fire_scale_power_off_when_the_opt_in_is_off() {
        let mut core = CremaCore::new();
        core.connect_scale("CFS-9002", &[]);
        core.on_notification(Source::De1State, &[MachineState::Idle as u8, 0], 1_000);
        let out = core.on_notification(Source::De1State, &[MachineState::Sleep as u8, 0], 2_000);
        let writes = scale_writes(&out);
        assert!(!writes.contains(&eureka_precisa::TURN_OFF.as_slice()));
    }

    // ----- Hiroia Jimmy toggle-unit + auto-recovery -----------------------

    #[test]
    fn toggle_scale_unit_on_hiroia_emits_the_known_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("HIROIA JIMMY-X", &[]);
        let out = core
            .toggle_scale_unit()
            .expect("hiroia supports toggle-unit");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![hiroia_jimmy::TOGGLE_UNIT.as_slice()]);
    }

    #[test]
    fn toggle_scale_unit_errors_for_a_scale_without_toggle() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(matches!(
            core.toggle_scale_unit().unwrap_err(),
            AppError::UnsupportedOnHardware { .. }
        ));
    }

    #[test]
    fn a_hiroia_non_grams_frame_triggers_an_auto_recovery_toggle() {
        let mut core = CremaCore::new();
        core.connect_scale("HIROIA JIMMY-X", &[]);
        // Mode byte > 0x08 = non-grams unit; reaprime fires TOGGLE_UNIT.
        let frame = [0x09u8, 0, 0, 0, 0xB4, 0x00, 0x00];
        let out = core.on_notification(Source::ScaleWeight, &frame, 1_000);
        let writes = scale_writes(&out);
        assert!(writes.contains(&hiroia_jimmy::TOGGLE_UNIT.as_slice()));
    }

    #[test]
    fn a_hiroia_grams_frame_does_not_trigger_an_auto_recovery() {
        let mut core = CremaCore::new();
        core.connect_scale("HIROIA JIMMY-X", &[]);
        // Mode byte 0x00 = grams; no recovery write.
        let frame = [0x00u8, 0, 0, 0, 0xB4, 0x00, 0x00];
        let out = core.on_notification(Source::ScaleWeight, &frame, 1_000);
        let writes = scale_writes(&out);
        assert!(!writes.contains(&hiroia_jimmy::TOGGLE_UNIT.as_slice()));
    }

    // ----- Difluid SET_UNIT_GRAMS auto-recovery ---------------------------

    #[test]
    fn set_scale_unit_grams_on_difluid_emits_the_known_bytes() {
        let mut core = CremaCore::new();
        core.connect_scale("Microbalance-X", &[]);
        let out = core
            .set_scale_unit_grams()
            .expect("difluid supports set-unit-grams");
        let writes = scale_writes(&out);
        assert_eq!(writes, vec![difluid::SET_UNIT_GRAMS.as_slice()]);
    }

    #[test]
    fn a_difluid_non_grams_frame_triggers_an_auto_recovery_set_unit() {
        let mut core = CremaCore::new();
        core.connect_scale("Microbalance-X", &[]);
        // 19-byte DF DF 03 00 sensor frame, byte [17] = 0x01 (non-grams unit).
        let mut frame = [0u8; 19];
        frame[..4].copy_from_slice(&[0xDF, 0xDF, 0x03, 0x00]);
        frame[17] = 0x01;
        let out = core.on_notification(Source::ScaleWeight, &frame, 1_000);
        let writes = scale_writes(&out);
        assert!(writes.contains(&difluid::SET_UNIT_GRAMS.as_slice()));
    }

    #[test]
    fn a_difluid_grams_frame_does_not_trigger_an_auto_recovery() {
        let mut core = CremaCore::new();
        core.connect_scale("Microbalance-X", &[]);
        // 19-byte DF DF 03 00 sensor frame, byte [17] = 0x00 (grams unit).
        let mut frame = [0u8; 19];
        frame[..4].copy_from_slice(&[0xDF, 0xDF, 0x03, 0x00]);
        let out = core.on_notification(Source::ScaleWeight, &frame, 1_000);
        let writes = scale_writes(&out);
        assert!(!writes.contains(&difluid::SET_UNIT_GRAMS.as_slice()));
    }

    /// `counted_ml` on the second of two telemetry samples 250 ms apart in
    /// `state` (substate Pouring).
    fn counted_ml_in(state: MachineState) -> Option<f32> {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[state as u8, 5], 1_000);
        core.on_notification(Source::De1ShotSample, &SAMPLE, 1_000);
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 1_250);
        out.events.iter().find_map(|e| match e {
            Event::Telemetry { counted_ml, .. } => Some(*counted_ml),
            _ => None,
        })?
    }

    #[test]
    fn counted_water_follows_the_per_state_table() {
        use MachineState as S;
        for (state, counts) in [
            (S::Espresso, true),
            (S::HotWater, true),
            (S::HotWaterRinse, true),
            (S::Steam, false),
            (S::Descale, false),
            (S::Clean, false),
            (S::SteamRinse, false),
            (S::AirPurge, false),
            (S::Idle, false),
        ] {
            let counted = counted_ml_in(state);
            assert_eq!(counted.is_some(), counts, "{state:?}: {counted:?}");
            if let Some(ml) = counted {
                assert!(ml > 0.0, "{state:?}");
            }
        }
    }

    #[test]
    fn a_telemetry_gap_counts_at_most_two_seconds_of_flow() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[MachineState::HotWater as u8, 5], 1_000);
        core.on_notification(Source::De1ShotSample, &SAMPLE, 1_000);
        // 30 s of silence (a dropped link), then the stream resumes.
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 31_000);
        let (flow, counted) = out
            .events
            .iter()
            .find_map(|e| match e {
                Event::Telemetry {
                    group_flow,
                    counted_ml,
                    ..
                } => Some((*group_flow, *counted_ml)),
                _ => None,
            })
            .expect("telemetry");
        let counted = counted.expect("hot water counts");
        assert!(
            counted <= flow * 2.0 + f32::EPSILON,
            "{counted} ml for {flow} ml/s"
        );
    }

    /// The refill threshold byte pair of the `WaterLevels` write in `out`.
    fn written_refill_mm(out: &CoreOutput) -> f32 {
        let data = out
            .commands
            .iter()
            .find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1WaterLevels,
                    data,
                    ..
                } => Some(data.clone()),
                _ => None,
            })
            .expect("a WaterLevels write");
        WaterLevels::decode(&data)
            .expect("decodes")
            .refill_threshold_mm
    }

    #[test]
    fn the_refill_point_is_clamped_on_every_write() {
        let core = CremaCore::new();
        // A direct set (a restored backup or a hub-adopted value).
        assert!((written_refill_mm(&core.set_refill_threshold(250.0)) - 70.0).abs() < 0.01);
        assert!((written_refill_mm(&core.set_refill_threshold(0.0)) - 3.0).abs() < 0.01);
        assert!((written_refill_mm(&core.set_refill_threshold(12.0)) - 12.0).abs() < 0.01);
    }

    /// `(level ml)` of each `WaterLow` in `out`.
    fn water_low(out: &CoreOutput) -> Vec<f32> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::WaterLow { ml, .. } => Some(*ml),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_low_water_warning_rearms_on_a_refill_a_new_link_and_a_threshold_change() {
        let mut core = CremaCore::new();
        // Raw 0 mm → 5 mm depth → 124 ml: above the 110 ml default.
        assert!(
            water_low(&core.on_notification(Source::De1WaterLevels, &[0, 0, 5, 0], 0)).is_empty()
        );
        core.de1_link_lost(); // re-seed the level smoother for a step
        // Raw 0 mm is the floor; use a lower threshold change instead:
        core.set_water_warn_ml(Some(130.0));
        assert_eq!(
            water_low(&core.on_notification(Source::De1WaterLevels, &[0, 0, 5, 0], 0)),
            vec![124.0]
        );
        // The same dip doesn't warn twice.
        assert!(
            water_low(&core.on_notification(Source::De1WaterLevels, &[0, 0, 5, 0], 100)).is_empty()
        );
        // A new link re-arms it.
        core.de1_link_lost();
        assert_eq!(
            water_low(&core.on_notification(Source::De1WaterLevels, &[0, 0, 5, 0], 200)),
            vec![124.0]
        );
        // A reset (disconnect) keeps the user's threshold and re-arms.
        core.reset();
        assert_eq!(
            water_low(&core.on_notification(Source::De1WaterLevels, &[0, 0, 5, 0], 300)),
            vec![124.0]
        );
        // 0 turns it off.
        core.set_water_warn_ml(Some(0.0));
        core.de1_link_lost();
        assert!(
            water_low(&core.on_notification(Source::De1WaterLevels, &[0, 0, 5, 0], 400)).is_empty()
        );
    }

    #[test]
    fn a_water_level_notification_applies_the_5mm_correction() {
        let mut core = CremaCore::new();
        // WaterLevels packet: current 100 mm, refill threshold 70 mm.
        let out = core.on_notification(Source::De1WaterLevels, &[0x64, 0x00, 0x46, 0x00], 0);
        assert!(out.events.contains(&Event::WaterLevel {
            level: 105.0,
            refill_threshold: 70.0,
        }));
    }

    #[test]
    fn the_tank_offset_reaches_the_readout_exactly_once() {
        // Raw 17 mm on the wire (geota/crema#47) → 22 mm of depth on the
        // event → 592 ml / 54 % through the shells' conversions — the numbers
        // de1app and Decenza show. The double-offset bug read 27 mm / 704 ml.
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1WaterLevels, &[17, 0, 5, 0], 0);
        let (level, threshold) = out
            .events
            .iter()
            .find_map(|e| match e {
                Event::WaterLevel {
                    level,
                    refill_threshold,
                } => Some((*level, *refill_threshold)),
                _ => None,
            })
            .unwrap();
        assert_eq!(level, 22.0);
        assert_eq!(de1_domain::water_tank_ml(level), 592);
        assert_eq!(de1_domain::water_tank_percent(level), 54);
        // The threshold stays raw on the event…
        assert_eq!(threshold, 5.0);
        // …and the shells' refill comparison converts it to depth first: a
        // raw level AT the raw threshold compares equal, not 5 mm apart.
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1WaterLevels, &[5, 0, 5, 0], 0);
        assert_eq!(water_level(&out), Some(water_tank_depth_mm(threshold)));
    }

    #[test]
    fn a_version_notification_emits_a_firmware_event() {
        let mut core = CremaCore::new();
        // 18-byte Version packet: BLE then FW block, each
        // `APIVersion u8 | Release u8 | Commits u16 | Changes u8 | Sha u32`.
        let packet = [
            0x04, 0x0A, 0x00, 0x0A, 0x02, 0xDE, 0xAD, 0xBE, 0xEF, // BLE block
            0x04, 0x0A, 0x00, 0x8E, 0x05, 0x12, 0x34, 0x56, 0x78, // FW block
        ];
        let out = core.on_notification(Source::De1Version, &packet, 0);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::Firmware { commits: 10, .. }))
        );
    }

    #[test]
    fn a_truncated_version_notification_emits_a_decode_error() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1Version, &[0x04, 0x0A], 0);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::DecodeError { .. }))
        );
    }

    #[test]
    fn read_mmr_emits_a_read_request_write() {
        let core = CremaCore::new();
        let out = core.read_mmr(MmrRegister::SerialNumber);
        // The command writes a one-word ReadFromMMR request — Len byte 0, then
        // the big-endian register address — to the MMR-request characteristic.
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteCharacteristic {
                target: WriteTarget::De1MmrRequest,
                data,
                ..
            }) if data[0] == 0 && data[1..4] == [0x80, 0x38, 0x30]
        ));
    }

    #[test]
    fn an_mmr_reply_emits_an_mmr_value_event() {
        let mut core = CremaCore::new();
        // A ReadFromMMR reply for the firmware-version register (0x800010),
        // first word = 1352, little-endian.
        let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
        packet[1..4].copy_from_slice(&[0x80, 0x00, 0x10]);
        packet[4..8].copy_from_slice(&1352u32.to_le_bytes());
        let out = core.on_notification(Source::De1MmrRead, &packet, 0);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::MmrValue {
                register: MmrRegister::FirmwareVersion,
                value: 1352,
            }
        )));
    }

    /// Steam / hot-water targets from a packet: its steam and hot-water
    /// fields, the hot water as a volume-mode dose.
    fn targets_of(s: &ShotSettings) -> SteamHotWaterTargets {
        SteamHotWaterTargets {
            steam_temp_c: s.steam_temp_c,
            steam_timeout_s: s.steam_timeout_s,
            hot_water_temp_c: s.hot_water_temp_c,
            hot_water: HotWaterDose {
                mode: de1_domain::HotWaterMode::Volume,
                volume_ml: s.hot_water_volume_ml,
                ..HotWaterDose::default()
            },
        }
    }

    /// Mark the link settled, as the on-ready connect sweep does: the packet
    /// sync writes only then.
    fn settle(core: &mut CremaCore) {
        core.link.settled = true;
    }

    /// Set the steam / hot-water targets of `s` on a settled link, with the
    /// machine's state known (Idle unless one was reported): the packet
    /// sync waits out an unknown state.
    pub(crate) fn set_packet(core: &mut CremaCore, s: ShotSettings) -> CoreOutput {
        settle(core);
        if core.last_state.is_none() {
            let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        }
        // The shells' seed read: the DE1 holds this steam time already.
        core.steam_timeout_on_de1.get_or_insert(s.encode()[2]);
        core.set_steam_hotwater_targets(&targets_of(&s))
    }

    /// The `ShotSettings` writes in an output, decoded.
    fn shot_settings_writes(out: &CoreOutput) -> Vec<ShotSettings> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                    data,
                    ..
                } => ShotSettings::decode(data).ok(),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_steam_heater_is_off_for_each_maintenance_cycle() {
        for maintenance in [18u8, 10, 20] {
            // Clean, Descale, AirPurge
            let mut core = CremaCore::new();
            let _ = set_packet(
                &mut core,
                ShotSettings {
                    steam_temp_c: 155.0,
                    ..ShotSettings::default()
                },
            );
            let _ = core.on_notification(Source::De1State, &[2, 0], 0);
            // Entering: one write with the steam target forced to 0.
            let out = core.on_notification(Source::De1State, &[maintenance, 0], 1_000);
            let writes = shot_settings_writes(&out);
            assert_eq!(writes.len(), 1, "state {maintenance}");
            assert_eq!(writes[0].steam_temp_c, 0.0);
            // The other fields are the user's.
            assert_eq!(writes[0].hot_water_temp_c, 85.0);
            // A substate change inside the cycle writes nothing more.
            let out = core.on_notification(Source::De1State, &[maintenance, 13], 2_000);
            assert!(shot_settings_writes(&out).is_empty());
            // Leaving: the user's steam target is restored.
            let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
            let writes = shot_settings_writes(&out);
            assert_eq!(writes.len(), 1);
            assert_eq!(writes[0].steam_temp_c, 155.0);
        }
    }

    #[test]
    fn maintenance_steam_off_survives_echoes_and_user_edits() {
        let mut core = CremaCore::new();
        let _ = set_packet(
            &mut core,
            ShotSettings {
                steam_temp_c: 150.0,
                ..ShotSettings::default()
            },
        );
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let _ = core.on_notification(Source::De1State, &[18, 0], 1_000);
        // A read-back of our own 0 °C override is not adopted as the setting.
        let echo = ShotSettings {
            steam_temp_c: 0.0,
            ..ShotSettings::default()
        }
        .encode();
        let out = core.on_notification(Source::De1ShotSettings, &echo, 1_500);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ShotSettingsRead { steam_temp, .. } if *steam_temp == 150.0
        )));
        // A user edit mid-cycle is stored, but the packet keeps the steam
        // off: the same bytes, so nothing new is written.
        let out = set_packet(
            &mut core,
            ShotSettings {
                steam_temp_c: 160.0,
                ..ShotSettings::default()
            },
        );
        assert!(shot_settings_writes(&out).is_empty());
        // Leaving restores the latest user target.
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert_eq!(shot_settings_writes(&out)[0].steam_temp_c, 160.0);
    }

    #[test]
    fn maintenance_without_a_settings_baseline_writes_nothing() {
        let mut core = CremaCore::new();
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let out = core.on_notification(Source::De1State, &[18, 0], 1_000);
        assert!(shot_settings_writes(&out).is_empty());
        let out = core.on_notification(Source::De1State, &[2, 0], 2_000);
        assert!(shot_settings_writes(&out).is_empty());
        // And an ordinary flow (espresso) never touches the steam target.
        let mut core = CremaCore::new();
        let _ = set_packet(&mut core, ShotSettings::default());
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let out = core.on_notification(Source::De1State, &[4, 1], 1_000);
        assert!(shot_settings_writes(&out).is_empty());
    }

    /// A `ReadFromMMR` reply for the FirmwareVersion register (0x800010).
    fn firmware_build_packet(build: u32) -> [u8; de1_protocol::MMR_PACKET_LEN] {
        let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
        packet[1..4].copy_from_slice(&[0x80, 0x00, 0x10]);
        packet[4..8].copy_from_slice(&build.to_le_bytes());
        packet
    }

    fn water_level(out: &CoreOutput) -> Option<f32> {
        out.events.iter().find_map(|e| match e {
            Event::WaterLevel { level, .. } => Some(*level),
            _ => None,
        })
    }

    fn machine_error_events(out: &CoreOutput) -> Vec<Option<String>> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::MachineErrorChanged { message, .. } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_water_level_is_smoothed_against_pump_slosh() {
        let mut core = CremaCore::new();
        // First reading seeds the filter: 20 mm raw → 25 mm with the offset.
        let out = core.on_notification(Source::De1WaterLevels, &[20, 0, 5, 0], 0);
        assert_eq!(water_level(&out), Some(25.0));
        // A 28 mm slosh spike 250 ms later moves the reported level ~8 %.
        let out = core.on_notification(Source::De1WaterLevels, &[48, 0, 5, 0], 250);
        let level = water_level(&out).unwrap();
        assert!((level - 27.24).abs() < 0.1, "got {level}");
        // A link drop re-seeds: the next reading is taken as-is.
        let _ = core.de1_link_lost();
        let out = core.on_notification(Source::De1WaterLevels, &[10, 0, 5, 0], 500);
        assert_eq!(water_level(&out), Some(15.0));
    }

    #[test]
    fn a_brief_no_ac_blip_is_never_surfaced() {
        let mut core = CremaCore::new();
        let _ = core.on_notification(Source::De1MmrRead, &firmware_build_packet(1363), 0);
        let _ = core.on_notification(Source::De1State, &[2, 1], 0); // Idle / Heating
        // Error_NoAc for ~3 s while heating, then back to Heating.
        let out = core.on_notification(Source::De1State, &[2, 217], 1_000);
        assert!(machine_error_events(&out).is_empty());
        let out = core.on_tick(3_500);
        assert!(machine_error_events(&out).is_empty());
        let out = core.on_notification(Source::De1State, &[2, 1], 4_000);
        assert!(machine_error_events(&out).is_empty());
        // Nothing late either.
        assert!(machine_error_events(&core.on_tick(20_000)).is_empty());
    }

    #[test]
    fn a_persistent_no_ac_is_surfaced_once_and_cleared() {
        let mut core = CremaCore::new();
        let _ = core.on_notification(Source::De1MmrRead, &firmware_build_packet(1352), 0);
        let _ = core.on_notification(Source::De1State, &[2, 217], 1_000);
        assert!(machine_error_events(&core.on_tick(6_999)).is_empty());
        // Past the 6 s settle — surfaced exactly once (the webhook edge).
        let out = core.on_notification(Source::De1WaterLevels, &[20, 0, 5, 0], 7_000);
        let errors = machine_error_events(&out);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].as_deref().unwrap().contains("power switch"));
        assert!(machine_error_events(&core.on_tick(8_000)).is_empty());
        // The switch goes back on: one clearing edge.
        let out = core.on_notification(Source::De1State, &[2, 0], 9_000);
        assert_eq!(machine_error_events(&out), vec![None]);
    }

    #[test]
    fn no_ac_is_ignored_on_old_or_unknown_firmware() {
        for fw in [None, Some(1336)] {
            let mut core = CremaCore::new();
            if let Some(build) = fw {
                let _ = core.on_notification(Source::De1MmrRead, &firmware_build_packet(build), 0);
            }
            let _ = core.on_notification(Source::De1State, &[2, 217], 0);
            assert!(machine_error_events(&core.on_tick(60_000)).is_empty());
        }
    }

    #[test]
    fn no_ac_waits_for_a_late_firmware_read() {
        // The firmware build can land after the settle has already elapsed.
        let mut core = CremaCore::new();
        let _ = core.on_notification(Source::De1State, &[2, 217], 0);
        assert!(machine_error_events(&core.on_tick(10_000)).is_empty());
        let out = core.on_notification(Source::De1MmrRead, &firmware_build_packet(1340), 10_500);
        assert_eq!(machine_error_events(&out).len(), 1);
    }

    #[test]
    fn other_faults_are_surfaced_immediately() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1State, &[11, 204], 0); // ErrorTSensor
        let errors = machine_error_events(&out);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].is_some());
        // A healthy state change on its own emits nothing.
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1State, &[2, 0], 0);
        assert!(machine_error_events(&out).is_empty());
    }

    #[test]
    fn a_mid_shot_disconnect_stops_the_scale_timer_once() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let _ = core.on_notification(Source::De1State, &[4, 1], 0); // Espresso / Heating
        let out = core.on_notification(Source::De1State, &[4, 4], 2_000); // Preinfusion
        assert!(scale_writes(&out).contains(&bookoo::TIMER_START.as_slice()));
        // The link drops: one stop, and only one across both teardown paths.
        let out = core.de1_link_lost();
        assert_eq!(scale_writes(&out), vec![bookoo::TIMER_STOP.as_slice()]);
        assert!(scale_writes(&core.de1_link_lost()).is_empty());
        assert!(scale_writes(&core.reset()).is_empty());
    }

    #[test]
    fn reset_mid_shot_stops_the_scale_timer() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let _ = core.on_notification(Source::De1State, &[4, 1], 0);
        let _ = core.on_notification(Source::De1State, &[4, 5], 2_000); // Pouring
        let out = core.reset();
        assert_eq!(scale_writes(&out), vec![bookoo::TIMER_STOP.as_slice()]);
        // The scale link survived the reset.
        assert!(core.scale.codec.is_some());
    }

    #[test]
    fn a_disconnect_while_idle_sends_no_scale_stop() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        assert!(scale_writes(&core.de1_link_lost()).is_empty());
        assert!(scale_writes(&core.reset()).is_empty());
        // Preheat only (the core has not started the timer yet): nothing.
        let _ = core.on_notification(Source::De1State, &[4, 1], 1_000);
        assert!(scale_writes(&core.de1_link_lost()).is_empty());
    }

    #[test]
    fn firmware_version_mmr_reply_caches_last_firmware_build() {
        let mut core = CremaCore::new();
        // Before any MMR read, the build is Unknown.
        assert_eq!(
            core.firmware_build_report().status,
            FirmwareBuildStatus::Unknown
        );
        // Feed a ReadFromMMR reply for 0x800010 with value 1358.
        let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
        packet[1..4].copy_from_slice(&[0x80, 0x00, 0x10]);
        packet[4..8].copy_from_slice(&1358u32.to_le_bytes());
        let _ = core.on_notification(Source::De1MmrRead, &packet, 0);
        // The cache is now populated: 1358 is the newest known release.
        let report = core.firmware_build_report();
        assert_eq!(report.status, FirmwareBuildStatus::Newest);
        assert_eq!(report.installed, Some(1358));
    }

    #[test]
    fn an_mmr_reply_for_an_unmodelled_register_is_dropped() {
        let mut core = CremaCore::new();
        // Address 0x000000 is not a register Crema models — no event, and it
        // is not a decode error either.
        let packet = [0u8; de1_protocol::MMR_PACKET_LEN];
        let out = core.on_notification(Source::De1MmrRead, &packet, 0);
        assert!(out.events.is_empty());
    }

    #[test]
    fn a_truncated_mmr_reply_emits_a_decode_error() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1MmrRead, &[0x00, 0x80], 0);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::DecodeError { .. }))
        );
    }

    #[test]
    fn read_calibration_emits_a_read_request_write() {
        let core = CremaCore::new();
        let out = core.read_calibration(CalTarget::Pressure);
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteCharacteristic {
                target: WriteTarget::De1Calibration,
                ..
            })
        ));
        let out = core.read_factory_calibration(CalTarget::Flow);
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteCharacteristic {
                target: WriteTarget::De1Calibration,
                ..
            })
        ));
    }

    #[test]
    fn write_calibration_emits_the_exact_wire_bytes() {
        // The codec is exercised in de1-protocol; this asserts the
        // command-level shape (target = De1Calibration) and that the
        // encoded packet matches a known-good fixture so a regression
        // in the wiring is caught here too. Fixture mirrors the
        // `write_encodes_to_the_exact_wire_bytes` test in
        // `core/de1-protocol/src/calibration.rs`: a temperature write,
        // de1_reported = 92.5, measured = 93.0.
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[0, 0], 0); // Sleep
        let out = core.write_calibration(CalTarget::Temperature, 92.5, 93.0);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1Calibration);
        assert_eq!(
            data.as_slice(),
            &[
                // WriteKey magic 0xCAFEF00D, big-endian.
                0xCA, 0xFE, 0xF0, 0x0D, //
                0x01, // command = Write
                0x02, // target = Temperature
                // de1_reported 92.5 as S32P16: 92.5 * 65536 = 0x005C8000.
                0x00, 0x5C, 0x80, 0x00, //
                // measured 93.0 as S32P16: 93.0 * 65536 = 0x005D0000.
                0x00, 0x5D, 0x00, 0x00,
            ],
        );
    }

    #[test]
    fn reset_calibration_to_factory_emits_a_write_with_the_reset_packet() {
        // Same shape: command targets De1Calibration; the encoded packet
        // carries the WriteKey + ResetToFactory + target tuple with zero
        // value fields. Fixture: pressure sensor.
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[2, 0], 0); // Idle
        let out = core.reset_calibration_to_factory(CalTarget::Pressure);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1Calibration);
        assert_eq!(
            data.as_slice(),
            &[
                0xCA, 0xFE, 0xF0, 0x0D, // WriteKey = 0xCAFEF00D
                0x02, // command = ResetToFactory
                0x01, // target = Pressure
                0x00, 0x00, 0x00, 0x00, // de1_reported = 0.0
                0x00, 0x00, 0x00, 0x00, // measured = 0.0
            ],
        );
    }

    #[test]
    fn calibration_writes_are_refused_outside_sleep_and_idle() {
        // Cohort review 02 P1-2 / docs/18 §3.
        let mut core = CremaCore::new();
        let unknown = core.write_calibration(CalTarget::Pressure, 9.0, 9.1);
        assert!(unknown.commands.is_empty(), "fail closed before any state");
        assert_eq!(
            unknown.events,
            vec![Event::CalibrationRefused {
                target: Some(CalTarget::Pressure),
                reason: CalibrationRefusal::MachineStateUnknown,
            }]
        );
        core.on_notification(Source::De1State, &[4, 5], 0); // Espresso pouring
        for out in [
            core.write_calibration(CalTarget::Pressure, 9.0, 9.1),
            core.reset_calibration_to_factory(CalTarget::Pressure),
        ] {
            assert!(out.commands.is_empty());
            assert_eq!(
                out.events,
                vec![Event::CalibrationRefused {
                    target: Some(CalTarget::Pressure),
                    reason: CalibrationRefusal::MachineNotIdle {
                        state: MachineState::Espresso
                    },
                }]
            );
        }
    }

    #[test]
    fn a_calibration_write_after_a_drop_waits_for_this_links_state() {
        // S11 review (#739 MF1): the old link's Idle doesn't pass.
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[2, 0], 0); // Idle
        assert!(
            !core
                .write_calibration(CalTarget::Pressure, 9.0, 9.1)
                .commands
                .is_empty()
        );
        let _ = core.de1_link_lost();
        for out in [
            core.write_calibration(CalTarget::Pressure, 9.0, 9.1),
            core.reset_calibration_to_factory(CalTarget::Pressure),
        ] {
            assert!(out.commands.is_empty());
            assert_eq!(
                out.events,
                vec![Event::CalibrationRefused {
                    target: Some(CalTarget::Pressure),
                    reason: CalibrationRefusal::MachineStateUnknown,
                }]
            );
        }
        core.on_notification(Source::De1State, &[2, 0], 1_000); // Idle, this link
        assert!(
            !core
                .write_calibration(CalTarget::Pressure, 9.0, 9.1)
                .commands
                .is_empty()
        );
    }

    #[test]
    fn a_calibration_write_waits_out_an_outstanding_state_request() {
        // S11 review (#739 MF2): a write behind a Steam request would land
        // as the flow starts.
        let mut core = CremaCore::new();
        core.set_ghc_info_for_test(Some(0)); // the app may start flows
        core.on_notification(Source::De1State, &[2, 0], 0); // Idle
        assert!(
            !core
                .request_machine_state(MachineState::Steam)
                .commands
                .is_empty()
        );
        let busy = core.write_calibration(CalTarget::Temperature, 92.0, 93.0);
        assert!(busy.commands.is_empty());
        assert_eq!(
            busy.events,
            vec![Event::CalibrationRefused {
                target: Some(CalTarget::Temperature),
                reason: CalibrationRefusal::MachineBusy,
            }]
        );
        // The machine takes the request, then goes back to Idle: writes again.
        core.on_notification(Source::De1State, &[5, 0], 500); // Steam
        core.on_notification(Source::De1State, &[2, 0], 1_000); // Idle
        assert!(
            !core
                .write_calibration(CalTarget::Temperature, 92.0, 93.0)
                .commands
                .is_empty()
        );
    }

    #[test]
    fn an_ignored_state_request_stops_holding_calibration_after_its_lapse() {
        let mut core = CremaCore::new();
        core.set_ghc_info_for_test(Some(0)); // the app may start flows
        core.on_notification(Source::De1State, &[2, 0], 0); // Idle
        assert!(
            !core
                .request_machine_state(MachineState::Steam)
                .commands
                .is_empty()
        );
        core.on_notification(Source::De1State, &[2, 0], 5_000); // still Idle
        assert!(
            core.write_calibration(CalTarget::Pressure, 9.0, 9.1)
                .commands
                .is_empty()
        );
        // REQUEST_HOLD (10 s) after the request, it no longer holds.
        core.on_notification(Source::De1State, &[2, 0], 10_500);
        assert!(
            !core
                .write_calibration(CalTarget::Pressure, 9.0, 9.1)
                .commands
                .is_empty()
        );
    }

    /// review-739: on a machine that may be waiting for its group-head press
    /// (group-head only, or the word unread) the hold lasts the whole 60 s
    /// wait, for calibration as for flow calibration.
    #[test]
    fn a_request_that_may_wait_for_the_press_holds_calibration_for_its_wait() {
        for ghc in [Some(3), None] {
            let mut core = CremaCore::new();
            core.set_ghc_info_for_test(ghc);
            core.on_notification(Source::De1State, &[2, 0], 0); // Idle
            assert!(
                !core
                    .request_machine_state(MachineState::Steam)
                    .commands
                    .is_empty()
            );
            core.on_notification(Source::De1State, &[2, 0], 30_000); // still Idle
            let busy = core.write_calibration(CalTarget::Pressure, 9.0, 9.1);
            assert!(busy.commands.is_empty(), "{ghc:?}: held at 30 s");
            assert_eq!(
                busy.events,
                vec![Event::CalibrationRefused {
                    target: Some(CalTarget::Pressure),
                    reason: CalibrationRefusal::MachineBusy,
                }],
                "{ghc:?}"
            );
            core.on_notification(Source::De1State, &[2, 0], 61_000);
            assert!(
                !core
                    .write_calibration(CalTarget::Pressure, 9.0, 9.1)
                    .commands
                    .is_empty(),
                "{ghc:?}: released after the wait"
            );
        }
    }

    #[test]
    fn calibration_writes_with_bad_values_are_refused() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[2, 0], 0); // Idle
        for (target, reported, measured, reason) in [
            (
                CalTarget::Flow,
                f32::NAN,
                2.0,
                CalibrationRefusal::NonFinite,
            ),
            (CalTarget::Flow, 0.0, 2.0, CalibrationRefusal::ZeroReported),
            (
                CalTarget::Pressure,
                9.0,
                130.0,
                CalibrationRefusal::OutOfRange {
                    value: 130.0,
                    min: 2.0,
                    max: 10.0,
                },
            ),
        ] {
            let out = core.write_calibration(target, reported, measured);
            assert!(out.commands.is_empty(), "{reason:?}");
            assert_eq!(
                out.events,
                vec![Event::CalibrationRefused {
                    target: Some(target),
                    reason,
                }]
            );
        }
    }

    #[test]
    fn the_firmware_calibration_error_reply_is_a_refusal() {
        // pyDE1 CalTargets.CalError = 255: "return value indicating bad
        // request" — not a decode error (cohort review 02 P3-6).
        let mut core = CremaCore::new();
        let mut reply = [0u8; 14];
        reply[4] = 1; // Write
        reply[5] = 255;
        let out = core.on_notification(Source::De1Calibration, &reply, 0);
        assert_eq!(
            out.events,
            vec![Event::CalibrationRefused {
                target: None,
                reason: CalibrationRefusal::FirmwareRejected,
            }]
        );
    }

    #[test]
    fn a_calibration_reply_emits_a_calibration_event() {
        let mut core = CremaCore::new();
        // A ReadCurrent value reply (WriteKey 0) for the temperature sensor:
        // stored value -0.75.
        let mut packet = Calibration {
            command: de1_protocol::CalCommand::ReadCurrent,
            target: CalTarget::Temperature,
            de1_reported: 0.0,
            measured: -0.75,
        }
        .encode();
        packet[0..4].copy_from_slice(&de1_protocol::REPLY_VALUE_KEY.to_be_bytes());
        let out = core.on_notification(Source::De1Calibration, &packet, 0);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::Calibration {
                target: CalTarget::Temperature,
                command: de1_protocol::CalCommand::ReadCurrent,
                measured,
                ..
            } if (*measured + 0.75).abs() < 1e-3
        )));
    }

    #[test]
    fn calibration_request_echoes_never_surface_as_values() {
        let mut core = CremaCore::new();
        // Echoes of our own read requests (key 1) and writes (key 0xCAFEF00D)
        // carry no value — including a write echo whose fields LOOK like one.
        for packet in [
            Calibration::read_request(CalTarget::Pressure).encode(),
            Calibration::read_factory_request(CalTarget::Pressure).encode(),
            Calibration::write(CalTarget::Pressure, 9.0, 9.4).encode(),
            Calibration::reset_to_factory(CalTarget::Pressure).encode(),
        ] {
            let out = core.on_notification(Source::De1Calibration, &packet, 0);
            assert!(out.events.is_empty(), "{packet:02x?}");
        }
        // A factory value reply is surfaced with its command intact.
        let mut packet = Calibration::read_factory_request(CalTarget::Flow).encode();
        packet[0..4].copy_from_slice(&[0, 0, 0, 0]);
        let out = core.on_notification(Source::De1Calibration, &packet, 0);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::Calibration {
                command: de1_protocol::CalCommand::ReadFactory,
                ..
            }
        )));
    }

    #[test]
    fn a_calibration_write_echo_emits_no_event() {
        let mut core = CremaCore::new();
        // A Write echo carries no new readable information — it is dropped.
        let packet = Calibration::write(CalTarget::Flow, 1.0, 1.05).encode();
        let out = core.on_notification(Source::De1Calibration, &packet, 0);
        assert!(out.events.is_empty());
    }

    #[test]
    fn a_truncated_calibration_notification_emits_a_decode_error() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1Calibration, &[0x00; 5], 0);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::DecodeError { .. }))
        );
    }

    #[test]
    fn request_machine_state_emits_a_write_command() {
        let mut core = CremaCore::new();
        let out = core.request_machine_state(MachineState::Steam);
        assert!(matches!(
            out.commands.last(),
            Some(Command::WriteCharacteristic {
                target: WriteTarget::De1RequestedState,
                ..
            })
        ));
    }

    #[test]
    fn tare_scale_emits_a_write_only_when_a_scale_is_connected() {
        let mut core = CremaCore::new();
        assert!(core.tare_scale().commands.is_empty());
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.tare_scale();
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteScale { .. })
        ));
    }

    /// A manual tare mid-pour is refused, not obeyed: zeroing the scale during
    /// extraction wrecks the weight curve and strands stop-at-weight
    /// (geota/crema#50).
    #[test]
    fn tare_scale_is_refused_while_a_shot_is_pouring() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Espresso / Pouring — the shot is live.
        core.on_notification(Source::De1State, &[4, 5], 1_000);

        let out = core.tare_scale();
        assert!(
            out.commands.is_empty(),
            "a mid-shot tare must not reach the scale"
        );
        assert!(out.events.contains(&Event::TareRefusedMidShot));

        // Back to Idle — the tare works again.
        core.on_notification(Source::De1State, &[2, 0], 2_000);
        let out = core.tare_scale();
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteScale { .. })
        ));
        assert!(!out.events.contains(&Event::TareRefusedMidShot));
    }

    /// The guard must not touch the automatic tare at shot start — that path
    /// shares `push_tare_command` and fires precisely when a shot begins.
    #[test]
    fn the_mid_shot_guard_leaves_the_auto_tare_at_shot_start_alone() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_auto_tare(true);
        core.on_notification(Source::De1State, &[2, 0], 0);
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        assert!(out.events.contains(&Event::ShotStarted));
        assert!(
            out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. })),
            "the shot-start auto-tare must still reach the scale"
        );
    }

    #[test]
    fn scale_capabilities_is_none_without_a_connected_scale() {
        let core = CremaCore::new();
        assert!(core.scale_capabilities().is_none());
    }

    #[test]
    fn scale_capabilities_reports_a_bookoo_as_first_class() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let caps = core.scale_capabilities().expect("a connected scale");
        assert!(caps.volume.is_some());
        assert!(caps.reports_flow);
        assert!(caps.reports_timer);
    }

    #[test]
    fn scale_capabilities_reports_a_weight_only_scale_as_having_none() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        let caps = core.scale_capabilities().expect("a connected scale");
        assert!(caps.volume.is_none());
        assert!(!caps.reports_flow);
        assert!(!caps.reports_timer);
    }

    #[test]
    fn set_scale_volume_emits_a_write_for_a_capable_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.set_scale_volume(3);
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteScale { .. })
        ));
    }

    #[test]
    fn set_scale_volume_clamps_the_level_to_the_capability_range() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // An out-of-range request clamps to the Bookoo's volume max of 5
        // before the command bytes are built.
        let Some(Command::WriteScale { data: clamped }) =
            core.set_scale_volume(99).commands.into_iter().next()
        else {
            panic!("expected a WriteScale command");
        };
        let Some(Command::WriteScale { data: at_max }) =
            core.set_scale_volume(5).commands.into_iter().next()
        else {
            panic!("expected a WriteScale command");
        };
        assert_eq!(clamped, at_max);
    }

    #[test]
    fn set_scale_volume_emits_nothing_without_a_scale() {
        let core = CremaCore::new();
        assert!(core.set_scale_volume(3).commands.is_empty());
    }

    #[test]
    fn set_scale_volume_emits_nothing_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        // A weight-only scale has no `volume` capability — the command is
        // capability-gated, so nothing is emitted.
        core.connect_scale("Decent Scale ABC", &[]);
        assert!(core.set_scale_volume(3).commands.is_empty());
    }

    #[test]
    fn set_scale_standby_emits_a_write_for_a_capable_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.set_scale_standby(15);
        assert!(matches!(
            out.commands.first(),
            Some(Command::WriteScale { .. })
        ));
    }

    #[test]
    fn set_scale_standby_clamps_to_the_capability_range() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // An out-of-range request clamps to the Bookoo's 5..=30 minute range.
        let Some(Command::WriteScale { data: clamped }) =
            core.set_scale_standby(99).commands.into_iter().next()
        else {
            panic!("expected a WriteScale command");
        };
        let Some(Command::WriteScale { data: at_max }) =
            core.set_scale_standby(30).commands.into_iter().next()
        else {
            panic!("expected a WriteScale command");
        };
        assert_eq!(clamped, at_max);
    }

    #[test]
    fn set_scale_standby_emits_nothing_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        assert!(core.set_scale_standby(15).commands.is_empty());
    }

    #[test]
    fn set_scale_flow_smoothing_emits_a_write_for_a_capable_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(matches!(
            core.set_scale_flow_smoothing(true).commands.first(),
            Some(Command::WriteScale { .. })
        ));
    }

    #[test]
    fn set_scale_flow_smoothing_emits_nothing_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        assert!(core.set_scale_flow_smoothing(true).commands.is_empty());
        assert!(core.set_scale_flow_smoothing(true).commands.is_empty());
    }

    #[test]
    fn set_scale_anti_mistouch_emits_a_write_for_a_capable_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(matches!(
            core.set_scale_anti_mistouch(false).commands.first(),
            Some(Command::WriteScale { .. })
        ));
    }

    #[test]
    fn set_scale_anti_mistouch_emits_nothing_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        assert!(core.set_scale_anti_mistouch(true).commands.is_empty());
    }

    #[test]
    fn set_scale_mode_emits_three_writes_in_order_for_a_capable_scale() {
        // The Flow / Timer / Auto selector is a Mini's (firmware 1.x).
        let core = bookoo_core_on(141);
        // Selecting a mode is three writes (target on, then the other two off),
        // followed by the appended 0x0f settings query.
        let out = core.set_scale_mode(1);
        assert_eq!(out.commands.len(), 4);
        let bytes: Vec<Vec<u8>> = out
            .commands
            .into_iter()
            .map(|c| {
                let Command::WriteScale { data } = c else {
                    panic!("expected a WriteScale command");
                };
                data
            })
            .collect();
        // Timer on, Flow Rate off, Auto off — then the settings query.
        let expected = vec![
            hex("030a0e010107"),
            hex("030a0e000007"),
            hex("030a0e020005"),
            bookoo::QUERY_SETTINGS.to_vec(),
        ];
        assert_eq!(bytes, expected);
    }

    #[test]
    fn a_mini_in_single_weight_mode_leaves_it_for_the_mode_picked() {
        let mut core = bookoo_core_on(151);
        // Single weight active (id 5) and the only mode on (bit 3).
        let mut frame = bookoo_settings(0);
        (frame[2], frame[3]) = (5, 0b1000);
        frame[19] = frame[..19].iter().fold(0, |a, &b| a ^ b);
        let out = core.on_notification(Source::ScaleCommand, &frame, 600);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ScaleConfig {
                active_mode: Some(5),
                enabled_modes: Some(0b1000),
                ..
            }
        )));
        assert_eq!(
            scale_writes(&core.set_scale_mode(0)),
            vec![
                hex("030a0e000106").as_slice(), // Flow Rate on
                hex("030a0e010006").as_slice(), // Timer off
                hex("030a0e020005").as_slice(), // Auto off
                hex("030a0e050002").as_slice(), // single weight off
                bookoo::QUERY_SETTINGS.as_slice(),
            ]
        );
    }

    #[test]
    fn set_scale_mode_emits_nothing_for_an_unknown_mode_id() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // 7 is not a listed Bookoo mode — capability-gated, so nothing emitted.
        assert!(core.set_scale_mode(7).commands.is_empty());
    }

    #[test]
    fn set_scale_mode_emits_nothing_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        assert!(core.set_scale_mode(0).commands.is_empty());
    }

    #[test]
    fn set_scale_mode_emits_nothing_without_a_scale() {
        let core = CremaCore::new();
        assert!(core.set_scale_mode(0).commands.is_empty());
    }

    /// A Bookoo `03 0c` serial reply reporting firmware `fw`.
    fn bookoo_serial(fw: u16) -> Vec<u8> {
        let mut frame = hex("030c008d534e32343030643636613839653701ce");
        frame[2..4].copy_from_slice(&fw.to_be_bytes());
        frame[19] = frame[..19].iter().fold(0, |a, &b| a ^ b);
        frame
    }

    /// A Bookoo `03 0e` settings reply reporting `active_mode` as active.
    fn bookoo_settings(active_mode: u8) -> Vec<u8> {
        let mut frame = vec![0u8; 20];
        frame[..2].copy_from_slice(&[0x03, 0x0E]);
        frame[2] = active_mode;
        frame[3] = 1 << active_mode;
        frame[19] = frame[..19].iter().fold(0, |a, &b| a ^ b);
        frame
    }

    /// A core with a Bookoo that has reported firmware `fw`.
    fn bookoo_core_on(fw: u16) -> CremaCore {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleCommand, &bookoo_serial(fw), 500);
        core
    }

    #[test]
    fn set_scale_auto_stop_sends_nothing_until_the_bookoo_firmware_is_known() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        assert!(core.set_scale_auto_stop(0).commands.is_empty());
        assert!(core.set_scale_auto_stop(1).commands.is_empty());
    }

    #[test]
    fn set_scale_auto_stop_uses_the_v4_format_on_an_ultra_v4() {
        let core = bookoo_core_on(403);
        let out = core.set_scale_auto_stop(1);
        assert_eq!(
            scale_writes(&out),
            vec![
                hex("030a0b010201").as_slice(), // timing mode: server removed
                hex("030a0b020202").as_slice(), // ratio mode: server removed
                bookoo::QUERY_SETTINGS.as_slice(),
            ]
        );
        // Never the V3 frame on V4.
        let out = core.set_scale_auto_stop(0);
        assert!(!scale_writes(&out).contains(&hex("030a0b000002").as_slice()));
    }

    #[test]
    fn set_scale_auto_stop_emits_a_write_for_a_capable_scale() {
        let core = bookoo_core_on(141);
        assert!(matches!(
            core.set_scale_auto_stop(1).commands.first(),
            Some(Command::WriteScale { .. })
        ));
    }

    #[test]
    fn set_scale_auto_stop_maps_each_mode_id_to_its_command() {
        let core = bookoo_core_on(141);
        let Some(Command::WriteScale { data: flow_stop }) =
            core.set_scale_auto_stop(0).commands.into_iter().next()
        else {
            panic!("expected a WriteScale command");
        };
        assert_eq!(
            flow_stop,
            bookoo::set_auto_stop_mode(bookoo::AutoStopMode::FlowStop).unwrap()
        );
        let Some(Command::WriteScale { data: cup_removal }) =
            core.set_scale_auto_stop(1).commands.into_iter().next()
        else {
            panic!("expected a WriteScale command");
        };
        assert_eq!(
            cup_removal,
            bookoo::set_auto_stop_mode(bookoo::AutoStopMode::CupRemoval).unwrap()
        );
    }

    #[test]
    fn set_scale_auto_stop_emits_nothing_for_an_out_of_range_mode_id() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // 3 is not an auto-stop mode — rejected gracefully, empty output.
        assert!(core.set_scale_auto_stop(3).commands.is_empty());
        // Filter removed (2) before the firmware is known, and on a Mini or
        // an Ultra <= 3.1.2, which have no frame for it: nothing either.
        assert!(core.set_scale_auto_stop(2).commands.is_empty());
        for fw in [141, 312] {
            let core = bookoo_core_on(fw);
            assert!(core.set_scale_auto_stop(2).commands.is_empty(), "fw {fw}");
            assert!(
                core.set_scale_auto_stop_for(1, 2).commands.is_empty(),
                "fw {fw}"
            );
        }
    }

    #[test]
    fn an_ultra_v4_sets_filter_removed_per_mode() {
        let core = bookoo_core_on(403);
        let writes = |out: CoreOutput| -> Vec<Vec<u8>> {
            out.commands
                .into_iter()
                .filter_map(|c| match c {
                    Command::WriteScale { data } if data[2] == 0x0B => Some(data),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            writes(core.set_scale_auto_stop_for(1, 2)),
            vec![vec![0x03, 0x0A, 0x0B, 0x01, 0x01, 0x02]]
        );
        assert_eq!(
            writes(core.set_scale_auto_stop_for(2, 2)),
            vec![vec![0x03, 0x0A, 0x0B, 0x02, 0x01, 0x01]]
        );
    }

    #[test]
    fn set_scale_auto_stop_emits_nothing_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        assert!(core.set_scale_auto_stop(0).commands.is_empty());
    }

    #[test]
    fn set_scale_auto_stop_emits_nothing_without_a_scale() {
        let core = CremaCore::new();
        assert!(core.set_scale_auto_stop(0).commands.is_empty());
    }

    /// The `WriteScale` data of the last command in `out`, or panics.
    fn last_write_scale(out: &CoreOutput) -> &[u8] {
        let Some(Command::WriteScale { data }) = out.commands.last() else {
            panic!("expected a trailing WriteScale command");
        };
        data
    }

    #[test]
    fn set_scale_volume_appends_a_settings_query_after_the_config_write() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.set_scale_volume(3);
        // Config write, then the 0x0f settings query.
        assert_eq!(out.commands.len(), 2);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn set_scale_standby_appends_a_settings_query() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.set_scale_standby(15);
        assert_eq!(out.commands.len(), 2);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn set_scale_flow_smoothing_appends_a_settings_query() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.set_scale_flow_smoothing(true);
        assert_eq!(out.commands.len(), 2);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn set_scale_anti_mistouch_appends_a_settings_query() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.set_scale_anti_mistouch(false);
        assert_eq!(out.commands.len(), 2);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn set_scale_auto_stop_appends_a_settings_query() {
        let core = bookoo_core_on(141);
        let out = core.set_scale_auto_stop(1);
        // Config write, then the 0x0f settings query.
        assert_eq!(out.commands.len(), 2);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn set_scale_mode_appends_a_settings_query_after_the_three_writes() {
        // The Flow / Timer / Auto selector is a Mini's (firmware 1.x).
        let core = bookoo_core_on(141);
        let out = core.set_scale_mode(1);
        // Three mode writes, then the 0x0f settings query.
        assert_eq!(out.commands.len(), 4);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn set_scale_methods_append_no_query_for_a_weight_only_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("Decent Scale ABC", &[]);
        // An unsupported scale emits nothing at all — not even the query.
        assert!(core.set_scale_volume(3).commands.is_empty());
        assert!(core.set_scale_standby(15).commands.is_empty());
        assert!(core.set_scale_flow_smoothing(true).commands.is_empty());
        assert!(core.set_scale_anti_mistouch(true).commands.is_empty());
        assert!(core.set_scale_mode(0).commands.is_empty());
        assert!(core.set_scale_auto_stop(0).commands.is_empty());
    }

    #[test]
    fn query_scale_settings_emits_the_query_for_a_bookoo() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.query_scale_settings();
        assert_eq!(out.commands.len(), 1);
        assert_eq!(last_write_scale(&out), bookoo::QUERY_SETTINGS);
    }

    #[test]
    fn query_scale_settings_emits_nothing_for_a_weight_only_scale() {
        // Felicita: no connect-init writes, no settable LCD, no settings
        // query. (A Decent Scale / Skale is no longer silent here — the
        // connect hook lights their LCD — and a Bookoo answers a settings
        // query; see the scale_connect_* tests.)
        let mut core = CremaCore::new();
        core.connect_scale("FELICITA", &[]);
        assert!(core.query_scale_settings().commands.is_empty());
    }

    #[test]
    fn query_scale_settings_emits_nothing_without_a_scale() {
        let core = CremaCore::new();
        assert!(core.query_scale_settings().commands.is_empty());
    }

    #[test]
    fn a_corrupt_saw_blob_resets_the_model_and_returns_the_raw_text() {
        let mut core = CremaCore::new();
        // A valid blob loads…
        let valid = core.saw_model_json();
        assert_eq!(core.load_saw_model_json(Some(&valid)), SawModelLoad::Loaded);
        // …nothing stored is Absent, not Corrupt…
        assert_eq!(core.load_saw_model_json(None), SawModelLoad::Absent);
        // …and a truncated one comes back verbatim with a fresh model.
        let outcome = core.load_saw_model_json(Some(r#"{"pairHistory":{"#));
        assert!(matches!(
            outcome,
            SawModelLoad::Corrupt { ref raw, .. } if raw == r#"{"pairHistory":{"#
        ));
        assert_eq!(core.saw_model_json(), valid);
    }

    #[test]
    fn a_profile_target_weight_triggers_saw_and_a_stop_command() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Reporting before the shot, as a live scale does: a first reading
        // mid-shot is the untared guard's (#711).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        // Default settings (auto_tare=true, stop_on_weight=true) — push only
        // the profile recipe target.
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // A 35 g reading well past the 5 s arming delay crosses the 30 g target.
        let out = bookoo_pour(&mut core, 300, 6_000, 0, 3_500);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
        assert!(out.commands.iter().any(|c| matches!(c, Command::Stop)));
    }

    /// A 19-byte `ShotSample` packet with the given `sample_time`, group
    /// flow (ml/s) and frame number; every other field zeroed.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn sample_packet(sample_time: u16, flow: f32, frame: u8) -> [u8; 19] {
        let mut p = [0u8; 19];
        p[0..2].copy_from_slice(&sample_time.to_be_bytes());
        p[4..6].copy_from_slice(&((flow * 4096.0) as u16).to_be_bytes());
        p[17] = frame;
        p
    }

    #[test]
    fn stop_at_volume_counts_pour_volume_only() {
        // de1app parity (issue 10): water dispensed while the DE1 reports
        // the preinfusion substate never counts toward SAV.
        let mut core = CremaCore::new();
        core.set_test_volume_limit(Some(10.0));
        // Espresso / Preinfusion: the shot starts and SAV arms.
        core.on_notification(Source::De1State, &[4, 4], 0);
        let mut volume_stops = 0;
        // 12 s of preinfusion at 4 ml/s: ~44 ml in total — well past the
        // 10 ml target, yet no stop.
        for i in 0..12u16 {
            let t = u64::from(i) * 1_000 + 1_000;
            let out =
                core.on_notification(Source::De1ShotSample, &sample_packet(i * 120, 4.0, 0), t);
            volume_stops += out
                .events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        Event::StopTriggered {
                            reason: StopReason::Volume
                        }
                    )
                })
                .count();
        }
        assert_eq!(volume_stops, 0, "preinfusion water must not trip SAV");
        // Espresso / Pouring: now the pour counts.
        core.on_notification(Source::De1State, &[4, 5], 12_500);
        let mut stopped_at = None;
        for i in 12..20u16 {
            let t = u64::from(i) * 1_000 + 1_000;
            let out =
                core.on_notification(Source::De1ShotSample, &sample_packet(i * 120, 4.0, 2), t);
            if out.events.iter().any(|e| {
                matches!(
                    e,
                    Event::StopTriggered {
                        reason: StopReason::Volume
                    }
                )
            }) {
                stopped_at = Some(t);
                break;
            }
        }
        // 4 ml per 1 s sample: 10 ml of pour is reached on the 3rd pouring
        // sample (the first carries the 1 s since the last preinfusion one).
        assert_eq!(stopped_at, Some(15_000));
    }

    /// Extract `ended_without_triggering_stop` from a `Completed` shot's
    /// `Event::ShotCompleted`, driven directly via `map_shot_event` — the
    /// domain-level seam, so these tests don't need to reverse-engineer the
    /// DE1's Idle-transition wire bytes just to reach `Completed`.
    fn ended_without_triggering_stop(core: &mut CremaCore, now_ms: u64) -> bool {
        let mut out = CoreOutput::default();
        core.map_shot_event(
            ShotEvent::Completed(de1_domain::ShotRecord {
                duration: Duration::from_secs(10),
                samples: vec![],
            }),
            Duration::from_millis(now_ms),
            &mut out,
        );
        // With a scale paired, the completion is deferred for the post-stop
        // drip settle (geota/crema#64); drive the backstop tick so it finalizes.
        let backstop_ms = u64::try_from(POST_SHOT_SETTLE_MAX.as_millis()).unwrap();
        let tick = core.on_tick(now_ms + backstop_ms + 100);
        out.events
            .into_iter()
            .chain(tick.events)
            .find_map(|e| match e {
                Event::ShotCompleted {
                    ended_without_triggering_stop,
                    ..
                } => Some(ended_without_triggering_stop),
                _ => None,
            })
            .expect("map_shot_event(Completed) must push Event::ShotCompleted")
    }

    #[test]
    fn ended_without_triggering_stop_is_false_when_the_app_stopped_the_shot() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Reporting before the shot, as a live scale does: a first reading
        // mid-shot is the untared guard's (#711).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // Crosses the target — the app's own SAW fires the stop.
        let out = bookoo_pour(&mut core, 300, 6_000, 0, 3_500);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
        assert!(
            !ended_without_triggering_stop(&mut core, 10_000),
            "the app triggered this stop — it must not read as an unstopped, \
             profile-timed-out shot"
        );
    }

    #[test]
    fn ended_without_triggering_stop_is_true_when_an_armed_target_never_fires() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // A real shot has telemetry/scale readings flowing throughout — this
        // one stays well under the 30 g target (`report_stop_targets` only
        // populates `reported_stop_targets` on a scale/telemetry tick, not
        // at arm-time itself, so a reading here matters for the test to be
        // representative). No weight reading ever crosses the target, so the
        // app's own stop never fires — the reported bug: the profile's own
        // frame timing ends the pour on its own instead (e.g. Quick
        // Controls dialled the yield up past what the profile's frames can
        // physically produce).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(1_000), 6_000);
        assert!(
            ended_without_triggering_stop(&mut core, 10_000),
            "a target was armed and never fired — the log should call this out"
        );
    }

    #[test]
    fn ended_without_triggering_stop_is_false_with_no_armed_target() {
        let mut core = CremaCore::new();
        // No scale, no profile target weight — nothing armed, so an
        // ordinary un-timed profile finishing on its own is completely
        // normal and must not be flagged.
        core.on_notification(Source::De1State, &[4, 5], 0);
        assert!(!ended_without_triggering_stop(&mut core, 10_000));
    }

    #[test]
    fn an_unhonoured_stop_is_recommanded_until_the_shot_ends() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Reporting before the shot, as a live scale does: a first reading
        // mid-shot is the untared guard's (#711).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // Cross the target — the first stop command goes out and the
        // enforcer arms.
        let out = bookoo_pour(&mut core, 300, 6_000, 0, 3_500);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
        // The machine "ignores" it (a lost BLE write): the shot keeps
        // flowing. Inside the re-enforce window, no retry yet — a healthy
        // link stops within a beat and must not be double-commanded.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_600), 5_500);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopRetried { .. }))
        );
        assert!(!out.commands.iter().any(|c| matches!(c, Command::Stop)));
        // Past the window the stop is re-commanded, with the retry visible.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_700), 6_100);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::StopRetried {
                reason: Some(StopReason::Weight),
                attempt: 1
            }
        )));
        assert!(out.commands.iter().any(|c| matches!(c, Command::Stop)));
        // The machine finally honours it (Idle → the shot completes) — the
        // enforcer stands down; later readings re-command nothing.
        core.on_notification(Source::De1State, &[2, 0], 8_000);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_800), 9_500);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopRetried { .. }))
        );
        assert!(!out.commands.iter().any(|c| matches!(c, Command::Stop)));
    }

    #[test]
    fn arming_emits_the_stop_targets_event() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The first reading that clears the tare/settle gates, the one that
        // shows the shot-start tare land, reports what SAW is armed with —
        // the visibility issue #15's silent failures lacked. (Earlier readings
        // are consumed by the auto-tare gate and never reach the reporter.)
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::StopTargetsArmed {
                weight: Some(w),
                ..
            } if (*w - 30.0).abs() < f32::EPSILON
        )));
        // Unchanged targets don't re-announce on the next beat.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(10), 200);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTargetsArmed { .. }))
        );
    }

    #[test]
    fn a_shot_dial_override_wins_over_the_profile_target() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Profile says 30 g; dial overrides to 50 g.
        core.set_test_profile_yield(Some(30.0));
        core.set_test_dial_yield(Some(50.0));
        core.on_notification(Source::De1State, &[4, 5], 0);
        // 35 g would have stopped the 30 g shot — verify it doesn't here.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 6_000);
        assert!(!out.events.iter().any(|e| matches!(
            e,
            Event::StopTriggered {
                reason: StopReason::Weight
            }
        )));
    }

    #[test]
    fn stop_on_weight_disabled_suppresses_saw_even_with_a_target() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.set_stop_on_weight(false);
        core.on_notification(Source::De1State, &[4, 5], 0);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 6_000);
        assert!(!out.events.iter().any(|e| matches!(
            e,
            Event::StopTriggered {
                reason: StopReason::Weight
            }
        )));
    }

    #[test]
    fn saw_does_not_arm_without_a_connected_scale() {
        let mut core = CremaCore::new();
        // No connect_scale call.
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[4, 5], 0);
        // Without a scale there's nothing to feed the AutoStop; assert no
        // controller was ever constructed by checking SAV / max-time
        // independence works in a sibling test.
        // Sanity: a sample past a 30 s max-time still doesn't trip SAW.
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 31_000);
        assert!(!out.events.iter().any(|e| matches!(
            e,
            Event::StopTriggered {
                reason: StopReason::Weight
            }
        )));
    }

    #[test]
    fn max_shot_duration_stops_the_shot() {
        let mut core = CremaCore::new();
        core.set_max_shot_duration(Some(30.0));
        core.on_notification(Source::De1State, &[4, 5], 0);
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 31_000);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::MaxTime,
        }));
    }

    #[test]
    fn a_flow_start_bounces_to_idle_without_a_ghc_mode_write() {
        // Cohort review 02 P2-1: de1app and reaprime send only the state
        // requests; no MMR write (GhcMode 0x803820) precedes a start.
        let mut core = CremaCore::new();
        core.set_ghc_info_for_test(Some(0));
        core.on_notification(Source::De1State, &[5, 7], 0); // Steam
        let out = core.request_machine_state(MachineState::Espresso);
        assert_eq!(
            out.commands,
            vec![
                Command::WriteCharacteristic {
                    target: WriteTarget::De1RequestedState,
                    data: vec![requested_state(MachineState::Idle)],
                    token: None,
                },
                Command::WriteCharacteristic {
                    target: WriteTarget::De1RequestedState,
                    data: vec![requested_state(MachineState::Espresso)],
                    token: None,
                },
            ]
        );
    }

    #[test]
    fn a_flow_start_from_idle_skips_the_idle_bounce() {
        let mut core = CremaCore::new();
        core.set_ghc_info_for_test(Some(0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        for state in [
            MachineState::Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
            MachineState::Espresso,
        ] {
            let out = core.request_machine_state(state);
            assert_eq!(
                out.commands,
                vec![Command::WriteCharacteristic {
                    target: WriteTarget::De1RequestedState,
                    data: vec![requested_state(state)],
                    token: None,
                }],
                "{state:?} is one state write, no GhcMode MMR"
            );
        }
    }

    #[test]
    fn an_espresso_request_while_in_espresso_writes_nothing() {
        // 05 F2: a duplicate start must not bounce through Idle, which would
        // stop the running shot and restart it.
        let mut core = CremaCore::new();
        core.set_ghc_info_for_test(Some(0));
        for substate in [1, 4, 5] {
            core.on_notification(Source::De1State, &[4, substate], 0);
            let out = core.request_machine_state(MachineState::Espresso);
            assert!(out.commands.is_empty(), "substate {substate}: {out:?}");
            assert!(out.events.is_empty(), "substate {substate}: {out:?}");
        }
        // Stop still goes out mid-shot, and so do the other flow starts.
        assert_eq!(
            core.request_machine_state(MachineState::Idle)
                .commands
                .len(),
            1
        );
        assert_eq!(
            core.request_machine_state(MachineState::Steam)
                .commands
                .len(),
            2
        );
        // Once the machine is back in Idle, Espresso is one write again.
        core.on_notification(Source::De1State, &[2, 0], 1_000);
        assert_eq!(
            core.request_machine_state(MachineState::Espresso).commands,
            vec![Command::WriteCharacteristic {
                target: WriteTarget::De1RequestedState,
                data: vec![requested_state(MachineState::Espresso)],
                token: None,
            }]
        );
    }

    #[test]
    fn idle_and_sleep_requests_stay_a_single_write() {
        let mut core = CremaCore::new();
        assert_eq!(
            core.request_machine_state(MachineState::Idle)
                .commands
                .len(),
            1
        );
        assert_eq!(
            core.request_machine_state(MachineState::Sleep)
                .commands
                .len(),
            1
        );
    }

    #[test]
    fn an_untared_cup_that_settles_latches_a_virtual_zero() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // The scale reports on, as a live one does: a gap before the gate is
        // an anomaly (#753 step 2).
        bookoo_pour(&mut core, 300, 1_500, 0, 0);
        // A ~300 g cup lands after the tare and HOLDS STILL: the guard
        // watches it settle, then latches the software zero instead of
        // writing SAW off (user-confirmed virtual-zero design).
        for (cg, at) in [(30_000, 1_600u64), (30_030, 2_000), (29_990, 2_400)] {
            let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
            assert!(
                !out.events
                    .iter()
                    .any(|e| matches!(e, Event::SawAutoZeroed { .. })),
                "must not latch before the stability window at {at}ms"
            );
        }
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_010), 2_700);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::SawAutoZeroed { .. }))
        );
        // 335.0 g raw = ~34.9 g NET — crosses the 30 g target past the
        // arming delay: SAW still works on the netted weight.
        let out = bookoo_pour(&mut core, 2_900, 6_000, 30_010, 33_500);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
    }

    /// The untared trip's reading is the settle band's first: readings about
    /// a second apart latch on the third (pins `SettleEntry::UntaredTrip`).
    #[test]
    fn an_untared_trip_counts_its_first_reading() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // The scale reports on, as a live one does: a gap before the gate is
        // an anomaly (#753 step 2).
        bookoo_pour(&mut core, 300, 1_500, 0, 0);
        let zeroed = |out: &CoreOutput| {
            out.events
                .iter()
                .any(|e| matches!(e, Event::SawAutoZeroed { .. }))
        };
        let trip = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_000), 1_600);
        assert!(!zeroed(&trip));
        let second = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_010), 2_500);
        assert!(!zeroed(&second), "two readings: not yet");
        let third = core.on_notification(Source::ScaleWeight, &bookoo_packet(29_995), 3_000);
        assert!(zeroed(&third), "the third reading, the trip's counted");
    }

    #[test]
    fn an_unsettled_heavy_reading_falls_back_to_suppression() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // The scale reports on, as a live one does: a gap before the gate is
        // an anomaly (#753 step 2).
        bookoo_pour(&mut core, 300, 1_500, 0, 0);
        // The heavy reading keeps moving (a hand, a bump, a cup still being
        // lowered) — no stable band ever forms, so after the settle window
        // the guard gives up and suppresses SAW for the shot.
        for (cg, at) in [
            (30_000, 1_600u64),
            (32_000, 2_000),
            (28_000, 2_500),
            (31_000, 3_000),
        ] {
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
        }
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_500), 3_700);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::SawSuppressedUntaredCup { .. }))
        );
        // With no limit and no max time the backstop bounds it, 60 + 1.5 ×
        // 30 ml, where before nothing but the profile's end did (#753 step
        // 2; an outage over first flow found it, #787).
        assert_eq!(core.stop_targets_projection().1.volume, Some(105.0));
        assert_eq!(core.weight_stop_blocked_by(), Some("untared-cup"));
        // A target-crossing reading past the arming delay must NOT stop the
        // shot — the weight leg is suppressed until the next shot.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(33_500), 6_000);
        assert!(!out.events.iter().any(|e| matches!(
            e,
            Event::StopTriggered {
                reason: StopReason::Weight
            }
        )));
    }

    #[test]
    fn a_heavy_reading_after_the_window_does_not_trip_the_guard() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Reporting before the shot, as a live scale does: a first reading
        // mid-shot is the untared guard's (#711).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands, and a heavy pour climbs at 15 g/s to
        // 60 g at 4 s — outside the 3 s window: not an untared cup.
        for t in (100..=4_000u32).step_by(100) {
            let out = core.on_notification(
                Source::ScaleWeight,
                &bookoo_packet((t - 100) * 6_000 / 3_900),
                u64::from(t),
            );
            assert!(
                !out.events
                    .iter()
                    .any(|e| matches!(e, Event::SawSuppressedUntaredCup { .. }))
            );
        }
        // SAW still works: past the arming delay the target crossing stops.
        let out = bookoo_pour(&mut core, 4_200, 6_000, 6_000, 6_000);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
    }

    #[test]
    fn the_virtual_zero_dies_with_the_shot() {
        // Review #26: a latched software zero is a per-shot correction.
        // After the shot completes, raw readings must flow un-netted —
        // a hot-water pour right after must not inherit the offset.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // The scale reports on, as a live one does: a gap before the gate is
        // an anomaly (#753 step 2).
        bookoo_pour(&mut core, 300, 1_500, 0, 0);
        // Settle a ~300 g cup → the guard latches the virtual zero.
        for (cg, at) in [(30_000, 1_600u64), (30_030, 2_000), (29_990, 2_400)] {
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
        }
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_010), 2_700);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::SawAutoZeroed { .. }))
        );
        // Shot ends.
        core.on_notification(Source::De1State, &[2, 0], 8_000);
        // The drip settle is the shot's: a 100 g raw reading shows the cup
        // gone, which ends it.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(10_000), 9_000);
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }))
        );
        // After it 100 g must report ~100 g, not 100 − 300 = −200 g.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(10_000), 9_100);
        let weight = out
            .events
            .iter()
            .find_map(|e| match e {
                Event::ScaleReading { weight, .. } => Some(*weight),
                _ => None,
            })
            .expect("a scale reading");
        assert!(
            (weight - 100.0).abs() < 0.1,
            "offset must not survive the shot: {weight}"
        );
    }

    #[test]
    fn the_virtual_zero_survives_a_reconnect_mid_shot_and_dies_with_the_shot() {
        // `DESIGN.md` §3.5: the zero offsets stay until the session closes,
        // and its drip has settled, so a scale returning to a virtual-zero
        // shot nets the same. Review #26's second leg still holds after it: a
        // replacement scale starts clean.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // The scale reports on, as a live one does: a gap before the gate is
        // an anomaly (#753 step 2).
        bookoo_pour(&mut core, 300, 1_500, 0, 0);
        for (cg, at) in [(30_000, 1_600u64), (30_030, 2_000), (29_990, 2_400)] {
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
        }
        core.on_notification(Source::ScaleWeight, &bookoo_packet(30_010), 2_700);
        let reading = |out: &CoreOutput| {
            out.events
                .iter()
                .find_map(|e| match e {
                    Event::ScaleReading { weight, .. } => Some(*weight),
                    _ => None,
                })
                .expect("a scale reading")
        };
        core.disconnect_scale();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_100), 5_000);
        let weight = reading(&out);
        assert!(weight.abs() < 1.0, "the shot's zero nets the cup: {weight}");
        core.on_notification(Source::De1State, &[2, 0], 6_000);
        // The settle ends on its deadline, with no scale.
        core.disconnect_scale();
        core.on_tick(6_500);
        core.on_tick(9_600);
        assert!(core.post_shot_settle.is_none());
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(10_000), 9_700);
        let weight = reading(&out);
        assert!(
            (weight - 100.0).abs() < 0.1,
            "offset must not survive the scale: {weight}"
        );
    }

    #[test]
    fn the_untared_guard_rearms_on_the_next_shot() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(6_000), 2_000);
        // Shot ends…
        core.on_notification(Source::De1State, &[2, 0], 8_000);
        // …and the next shot's SAW works again.
        core.on_notification(Source::De1State, &[4, 5], 10_000);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 10100);
        let out = bookoo_pour(&mut core, 10_300, 16_000, 0, 3_500);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
    }

    #[test]
    fn a_weight_spike_never_fires_stop_at_weight() {
        // Decenza issue #610: one corrupt BLE frame (a real Felicita read
        // 1649 g mid-shot) reaching the stop logic ends the shot instantly.
        // The spike gate must swallow the frame entirely — no stop, no
        // ScaleReading — while the very next sane samples flow through and
        // SAW still fires at the real target.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        // A sane pour ramp, past the untared-cup window, under target, at a
        // 5 Hz scale's pace (one reading a second would be refused as too
        // slow to stop on weight, DECISIONS X13), up to the spike: a gap
        // before the gate would make the shot blind (#753 step 2).
        for i in 0..=16u32 {
            let (cg, at) = (200 + i * 80, 1_000 + u64::from(i) * 200);
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
        }
        // One corrupt frame far past the 36 g target.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(164_900), 4_500);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. })),
            "a lone spike must not stop the shot"
        );
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::ScaleReading { .. })),
            "the corrupt frame must never reach the shells"
        );
        // …while the following sane ramp passes the gate and SAW (which
        // crosses on its ROBUST smoothed weight, so it needs the ramp, not
        // one sample) still stops at the genuine target.
        // At a pour's 4 g/s: a jump of 7 g in 0.3 s is a disturbance now
        // (`DESIGN.md` §3.5).
        let mut stopped = false;
        for i in 1..=30u32 {
            let (cg, at) = (1_100 + i * 100, 4_700 + u64::from(i) * 250);
            let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
            stopped |= out.events.contains(&Event::StopTriggered {
                reason: StopReason::Weight,
            });
        }
        assert!(
            stopped,
            "SAW must still fire on the genuine target crossing"
        );
    }

    /// The issue #15 shape, a scale registering a beat after first flow, is a
    /// scale arriving before the gate (#753 step 2): it reads from a zero
    /// nothing checked, so the shot is blind, and late, never early. Before
    /// flow it still arms the weight stop.
    #[test]
    fn a_scale_connecting_mid_flow_leaves_the_shot_blind() {
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(30.0));
        core.set_max_shot_duration(Some(45.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        core.connect_scale("BOOKOO_SC", &[]);
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-disturbed"));
        // A pour climbing at 4 g/s past the target stops nothing on weight.
        let out = bookoo_pour(&mut core, 5_500, 11_500, 1_000, 3_400);
        assert!(!out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
        // Connected in preheat, with its readings in, the weight stop arms.
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(30.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 2], 0);
        core.connect_scale("BOOKOO_SC", &[]);
        bookoo_pour(&mut core, 100, 900, 0, 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        let out = bookoo_pour(&mut core, 1_100, 9_000, 0, 3_400);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
    }

    #[test]
    fn a_mid_shot_reconnect_with_the_cup_at_target_does_not_instant_stop() {
        // Review #29: a scale reconnecting 10 s into the shot with the
        // (untared) cup+coffee already reading over the target must not
        // stop the shot on its first frame. Before the gate it's blind for
        // the shot (#753 step 2): no weight stop at all.
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(30.0));
        core.set_max_shot_duration(Some(45.0));
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        core.connect_scale("BOOKOO_SC", &[]);
        // First reading: 35 g absolute (cup + coffee), over the 30 g target.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(3_500), 10_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. })),
            "first untrusted reading must not stop the shot"
        );
        // It holds still, then +30 g of coffee: still no weight stop.
        let out = bookoo_pour(&mut core, 10_300, 14_000, 3_500, 6_600);
        assert!(!out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-disturbed"));
    }

    #[test]
    fn a_de1_reset_keeps_the_scale_registration() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // The BLE managers reset the whole core on a DE1 drop while the scale
        // link stays up; the codec must survive so weight decoding + SAW work
        // in the next session without a scale reconnect (issue #15).
        core.reset();
        assert!(core.scale_capabilities().is_some());
        core.set_test_profile_yield(Some(30.0));
        // Reporting before the shot: a first reading mid-shot is the untared
        // guard's (#711).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 0);
        // The shot-start tare lands.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 100);
        let out = bookoo_pour(&mut core, 300, 6_000, 0, 3_500);
        assert!(out.events.contains(&Event::StopTriggered {
            reason: StopReason::Weight,
        }));
    }

    #[test]
    fn a_scale_disconnect_mid_shot_drops_the_saw_leg() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(30.0));
        core.set_max_shot_duration(Some(45.0));
        core.on_notification(Source::De1State, &[4, 5], 0);
        core.disconnect_scale();
        // The scale is gone; re-registering a different one mid-shot must not
        // fire on the stale weight leg unless the reading really crosses.
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(1_000), 6_000);
        assert!(!out.events.iter().any(|e| matches!(
            e,
            Event::StopTriggered {
                reason: StopReason::Weight
            }
        )));
    }

    #[test]
    fn a_registered_scale_demotes_the_volume_leg_to_a_fallback() {
        let mut core = CremaCore::new();
        core.set_test_volume_limit(Some(36.0));
        // No scale: SAV is the fallback stop.
        assert_eq!(
            core.effective_stop_targets().and_then(|t| t.volume),
            Some(36.0)
        );
        // Scale registered but NO weight target: the volume limit must STAY
        // — demoting it would leave the shot with no stop at all (review #29).
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        assert_eq!(
            core.effective_stop_targets().and_then(|t| t.volume),
            Some(36.0)
        );
        // With a weight target armed, volume steps aside so the caps don't race.
        core.set_test_profile_yield(Some(30.0));
        assert_eq!(core.effective_stop_targets().and_then(|t| t.volume), None);
        // …unless the user opts into both caps.
        core.set_volume_stop_with_scale(true);
        assert_eq!(
            core.effective_stop_targets().and_then(|t| t.volume),
            Some(36.0)
        );
        // Scale gone again: the fallback re-arms regardless of the opt-in.
        core.set_volume_stop_with_scale(false);
        core.disconnect_scale();
        assert_eq!(
            core.effective_stop_targets().and_then(|t| t.volume),
            Some(36.0)
        );
    }

    #[test]
    fn defensive_normalisation_treats_zero_and_negative_as_none() {
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(0.0));
        core.set_test_dial_yield(Some(-5.0));
        core.set_test_volume_limit(Some(f32::NAN));
        core.set_max_shot_duration(Some(0.0));
        // None of these arms anything.
        core.on_notification(Source::De1State, &[4, 5], 0);
        let out = core.on_notification(Source::De1ShotSample, &SAMPLE, 31_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }))
        );
    }

    #[test]
    fn a_shot_start_auto_tares_a_connected_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        assert!(out.events.contains(&Event::ShotStarted));
        // The shot start emits a tare-scale command for the connected scale.
        assert!(
            out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
        );
    }

    #[test]
    fn a_shot_start_without_a_scale_emits_no_tare() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        assert!(out.events.contains(&Event::ShotStarted));
        assert!(
            !out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
        );
    }

    #[test]
    fn auto_tare_disabled_suppresses_the_tare_at_shot_start() {
        // Shot start emits a tare + timer-reset + timer-start, all as
        // WriteScale commands. With auto_tare disabled we expect two writes
        // (reset + start) rather than three.
        let mut on_core = CremaCore::new();
        on_core.connect_scale("BOOKOO_SC", &[]);
        on_core.on_notification(Source::De1State, &[2, 0], 0);
        let on_out = on_core.on_notification(Source::De1State, &[4, 5], 1_000);
        let on_writes = on_out
            .commands
            .iter()
            .filter(|c| matches!(c, Command::WriteScale { .. }))
            .count();

        let mut off_core = CremaCore::new();
        off_core.connect_scale("BOOKOO_SC", &[]);
        off_core.set_auto_tare(false);
        off_core.on_notification(Source::De1State, &[2, 0], 0);
        let off_out = off_core.on_notification(Source::De1State, &[4, 5], 1_000);
        let off_writes = off_out
            .commands
            .iter()
            .filter(|c| matches!(c, Command::WriteScale { .. }))
            .count();

        assert_eq!(on_writes, off_writes + 1, "auto_tare=false drops the tare");
    }

    /// A `ShotSettings` with a placeholder hot-water volume; other fields are
    /// representative defaults.
    pub(crate) fn hotwater_settings(hot_water_volume_ml: f32) -> de1_protocol::ShotSettings {
        de1_protocol::ShotSettings {
            steam_flags: 0,
            steam_temp_c: 150.0,
            steam_timeout_s: 120.0,
            hot_water_temp_c: 85.0,
            hot_water_volume_ml,
            hot_water_timeout_s: 30.0,
            espresso_volume_ml: 36.0,
            group_temp_c: 92.0,
        }
    }

    #[test]
    fn entering_hot_water_emits_a_water_session_started() {
        let mut core = CremaCore::new();
        let out = core.on_notification(Source::De1State, &[6, 5], 1_000);
        assert!(out.events.contains(&Event::WaterSessionStarted {
            kind: de1_domain::WaterSessionKind::HotWater,
        }));
    }

    #[test]
    fn a_full_flush_session_emits_started_then_completed() {
        let mut core = CremaCore::new();
        // HotWaterRinse (15) — a flush.
        core.on_notification(Source::De1State, &[15, 5], 1_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 5_000);
        assert!(out.events.contains(&Event::WaterSessionCompleted {
            kind: de1_domain::WaterSessionKind::Flush,
            duration: 4_000,
        }));
    }

    #[test]
    fn hot_water_by_weight_stops_at_the_users_volume() {
        // The user's volume dial IS the target — 150 ml auto-translates to
        // 150 g on the scale. The wire packet asked the DE1 for 250 ml so
        // THIS is the stop that cuts the pour.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        set_packet(&mut core, hotwater_settings(150.0));
        let out = core.on_notification(Source::De1State, &[6, 5], 0);
        // Entering hot water tares the scale (settle-gated, like espresso).
        assert!(
            out.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. })),
            "hot-water entry must tare the scale"
        );
        // The tare lands, then 10 Hz at a brisk 24.5 g/s, up to 149 g: the lag
        // projection crosses 150 → stop, about 0.5 s × 24.5 g/s early.
        let mut stop = None;
        for t in (100..=7_000).step_by(100) {
            let centigrams = (t - 100) * 49 / 20;
            let out = core.on_notification(
                Source::ScaleWeight,
                &bookoo_packet(centigrams),
                u64::from(t),
            );
            if out.events.contains(&Event::StopTriggered {
                reason: StopReason::Weight,
            }) {
                assert!(out.commands.iter().any(|c| matches!(c, Command::Stop)));
                stop = Some(centigrams);
                break;
            }
        }
        assert!(
            stop.is_some_and(|cg| (10_000..14_100).contains(&cg)),
            "stopped at {stop:?} cg"
        );
        // Fired once — later readings must not re-stop.
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(15_200), 7_500);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }))
        );
    }

    /// DECISIONS X13: a scale that reports every second is too slow to stop
    /// hot water by weight. Once its pace is known the machine holds the
    /// user's 150 ml again (not the 250 ml backstop a weighing scale gets),
    /// and no reading stops it by weight. It used to keep its lead through
    /// bands stretched for it (REVIEW-414 S2).
    #[test]
    fn hot_water_by_weight_refuses_a_1_hz_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        set_packet(&mut core, hotwater_settings(150.0));
        for k in 0..6u64 {
            core.on_notification(Source::ScaleWeight, &bookoo_packet(0), k * 1_000);
        }
        let target = core.hot_water_target().expect("a target");
        assert_eq!(target.wire_volume_ml, 150.0, "the machine stops it");
        assert_eq!(target.stop_weight_g, None);
        let _ = core.on_notification(Source::De1State, &[6, 5], 6_000);
        // The tare lands (#780), then the 1 Hz scale on a 6 g/s pour.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 6_100);
        for k in 0..30u32 {
            let out = core.on_notification(
                Source::ScaleWeight,
                &bookoo_packet(400 + k * 600),
                7_100 + u64::from(k) * 1_000,
            );
            assert!(!out.events.contains(&Event::StopTriggered {
                reason: StopReason::Weight,
            }));
        }
    }

    #[test]
    fn the_machine_echo_never_redefines_the_hot_water_target() {
        // Review #25: with a scale connected the wire write carries the
        // 250 ml override; the DE1 echoes it back on the ShotSettings
        // characteristic. That echo must not become the by-weight target.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        set_packet(&mut core, hotwater_settings(150.0));
        // The machine echoes the settings we actually wrote — 250 ml.
        let echo = hotwater_settings(HOT_WATER_STOP_ON_SCALE_ML).encode();
        core.on_notification(Source::De1ShotSettings, &echo, 500);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 900);
        core.on_notification(Source::De1State, &[6, 5], 1_000);
        // The tare lands, then the pour climbs at 24.5 g/s: it must stop by
        // the user's 150 g, far under 250.
        let mut stop = None;
        for t in (1_100..=9_000).step_by(100) {
            let centigrams = (t - 1_100) * 49 / 20;
            let out = core.on_notification(
                Source::ScaleWeight,
                &bookoo_packet(centigrams),
                u64::from(t),
            );
            if out.events.contains(&Event::StopTriggered {
                reason: StopReason::Weight,
            }) {
                stop = Some(centigrams);
                break;
            }
        }
        assert!(
            stop.is_some_and(|cg| cg <= 15_500),
            "the pour must stop at the USER's 150 g, not the echoed 250: {stop:?}"
        );
    }

    #[test]
    fn a_scale_less_rewrite_restores_the_users_volume_not_the_override() {
        // Review #25, second leg: after the 250 ml echo pollutes the
        // machine snapshot, a settings rewrite with the scale gone must
        // ask the DE1 for the USER's volume again — not a quarter litre
        // with nothing watching.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        set_packet(&mut core, hotwater_settings(150.0));
        let echo = hotwater_settings(HOT_WATER_STOP_ON_SCALE_ML).encode();
        core.on_notification(Source::De1ShotSettings, &echo, 500);
        // The scale disconnects (unrecognised name clears `scale`).
        assert_eq!(core.connect_scale("Some Random Device", &[]), None);
        // The eco transition (armed, then fired by the idle tick) rewrites
        // the settings on the wire.
        core.enable_steam_eco_mode(true, 0);
        let out = core.on_tick(600_000);
        let volume_bytes: Vec<u8> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings,
                    data,
                    ..
                } => Some(data[4]),
                _ => None,
            })
            .collect();
        assert_eq!(volume_bytes, vec![150], "wire volume must be the user's");
    }

    #[test]
    fn hot_water_by_weight_needs_a_volume_and_does_not_arm_on_a_flush() {
        // Time mode never arms the weight stop, even with a scale.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        settle(&mut core);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
            hot_water: HotWaterDose {
                mode: HotWaterMode::Time,
                ..HotWaterDose::default()
            },
            ..targets_of(&hotwater_settings(150.0))
        });
        core.on_notification(Source::De1State, &[6, 5], 0);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_000), 2_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }))
        );

        // A flush (HotWaterRinse) never arms regardless of the volume.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        set_packet(&mut core, hotwater_settings(150.0));
        core.on_notification(Source::De1State, &[15, 5], 0);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_000), 2_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }))
        );
    }

    #[test]
    fn the_water_weight_stop_disarms_when_the_session_ends() {
        // The user stops the pour by hand before the target: the session
        // completes, and a later heavy reading must not fire a stale stop.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        set_packet(&mut core, hotwater_settings(150.0));
        core.on_notification(Source::De1State, &[6, 5], 0);
        core.on_notification(Source::De1State, &[2, 0], 3_000);
        let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(30_000), 5_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::StopTriggered { .. }))
        );
    }

    #[test]
    fn the_scale_override_leaves_a_disabled_hot_water_volume_alone() {
        // Time mode sends the firmware's time-mode volume (0 = no volume
        // stop) with or without a scale — bumping it to the 250 ml backstop
        // with no weight stop armed would cut the timed pour short.
        for scale in [false, true] {
            let mut core = CremaCore::new();
            if scale {
                core.connect_scale("BOOKOO_SC", &[]);
            }
            settle(&mut core);
            let _ = core.on_notification(Source::De1State, &[2, 0], 0);
            let out = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
                hot_water: HotWaterDose {
                    mode: HotWaterMode::Time,
                    time_s: 45.0,
                    ..HotWaterDose::default()
                },
                ..steam_targets()
            });
            let w = &shot_settings_writes(&out)[0];
            assert_eq!(
                w.hot_water_volume_ml,
                f32::from(de1_domain::HOT_WATER_FIRMWARE.time_mode_wire_volume_ml),
                "scale {scale}"
            );
            assert_eq!(w.hot_water_timeout_s, 45.0);
        }
    }

    /// The targets a shell owns, the hot water as 150 ml.
    fn steam_targets() -> SteamHotWaterTargets {
        SteamHotWaterTargets {
            steam_temp_c: 148.0,
            steam_timeout_s: 12.0,
            hot_water_temp_c: 80.0,
            hot_water: volume_dose(150.0),
        }
    }

    /// A volume-mode dose of `ml`.
    fn volume_dose(ml: f32) -> HotWaterDose {
        HotWaterDose {
            mode: HotWaterMode::Volume,
            volume_ml: ml,
            ..HotWaterDose::default()
        }
    }

    /// The machine's packet: a set flag bit and non-default values in every
    /// field Crema doesn't own.
    fn machine_shot_settings() -> ShotSettings {
        ShotSettings {
            steam_flags: 0x40,
            steam_temp_c: 160.0,
            steam_timeout_s: 30.0,
            hot_water_temp_c: 90.0,
            hot_water_volume_ml: 200.0,
            hot_water_timeout_s: 45.0,
            espresso_volume_ml: 220.0,
            group_temp_c: 88.0,
        }
    }

    #[test]
    fn steam_hotwater_targets_keep_every_field_they_dont_own() {
        // AC-F5.1: read-modify-write over the machine's last report. The
        // hot-water volume and timeout are Crema's (the dose); the flags,
        // the espresso volume and the group target stay the machine's.
        let mut core = CremaCore::new();
        settle(&mut core);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let _ = core.on_notification(
            Source::De1ShotSettings,
            &machine_shot_settings().encode(),
            0,
        );
        let writes = shot_settings_writes(&core.set_steam_hotwater_targets(&steam_targets()));
        assert_eq!(
            writes,
            vec![ShotSettings {
                steam_flags: 0x40,
                steam_temp_c: 148.0,
                steam_timeout_s: 12.0,
                hot_water_temp_c: 80.0,
                hot_water_volume_ml: 150.0,
                hot_water_timeout_s: 60.0,
                espresso_volume_ml: 220.0,
                group_temp_c: 88.0,
            }]
        );
    }

    #[test]
    fn steam_hotwater_targets_use_the_legacy_defaults_before_a_read() {
        let mut core = CremaCore::new();
        settle(&mut core);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let w = &shot_settings_writes(&core.set_steam_hotwater_targets(&steam_targets()))[0];
        assert_eq!(w.steam_flags, 0);
        assert_eq!(w.hot_water_timeout_s, 60.0);
        assert_eq!(w.espresso_volume_ml, 200.0);
        assert_eq!(w.group_temp_c, 92.0);
        assert_eq!(w.steam_temp_c, 148.0);
    }

    #[test]
    fn set_steam_hotwater_settings_writes_the_user_volume_without_a_scale() {
        let mut core = CremaCore::new();
        let out = set_packet(&mut core, hotwater_settings(50.0));
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic command");
        };
        assert_eq!(*target, WriteTarget::De1ShotSettings);
        // Byte 4 is the hot-water volume (u8p0): the user's 50 ml is unchanged.
        assert_eq!(data[4], 50);
    }

    #[test]
    fn set_steam_hotwater_settings_projects_a_shot_settings_read() {
        // Issue #43: the DE1 never echoes a host cuuid_0B write, so the write
        // path itself must project the retained settings as a
        // ShotSettingsRead — otherwise the shells' machine snapshot (which
        // outranks the QC dial in `resolve_mode_targets`) stays frozen at
        // the connect-time seed and the Brew steam chip never updates.
        let mut core = CremaCore::new();
        let mut settings = hotwater_settings(50.0);
        settings.steam_temp_c = 180.0; // out of range — projection must be clamped
        let out = set_packet(&mut core, settings);
        let Some(Event::ShotSettingsRead {
            steam_temp,
            steam_timeout,
            hot_water_temp,
            hot_water_volume,
            ..
        }) = out
            .events
            .iter()
            .find(|e| matches!(e, Event::ShotSettingsRead { .. }))
        else {
            panic!(
                "expected a ShotSettingsRead projection, got {:?}",
                out.events
            );
        };
        assert_eq!(*steam_temp, 170.0, "projection carries the CLAMPED value");
        assert_eq!(*steam_timeout, 120.0);
        assert_eq!(*hot_water_temp, 85.0);
        assert_eq!(*hot_water_volume, 50.0);
    }

    #[test]
    fn steam_projection_keeps_the_user_volume_under_the_scale_override() {
        // With a scale connected the WIRE packet asks for 250 ml (the weight
        // stop ends the pour), but the projection must reflect the user's
        // dial — the override is transient and lifts on scale disconnect.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let out = set_packet(&mut core, hotwater_settings(50.0));
        let Some(Event::ShotSettingsRead {
            hot_water_volume, ..
        }) = out
            .events
            .iter()
            .find(|e| matches!(e, Event::ShotSettingsRead { .. }))
        else {
            panic!("expected a ShotSettingsRead projection");
        };
        assert_eq!(*hot_water_volume, 50.0);
    }

    #[test]
    fn set_steam_hotwater_settings_requests_250ml_when_a_scale_is_connected() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 0);
        let out = set_packet(&mut core, hotwater_settings(50.0));
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic command");
        };
        // With a scale connected the volume is bumped to 250 ml so the scale's
        // weight stop is what ends the pour.
        assert_eq!(data[4], 250);
    }

    #[test]
    fn steam_hotwater_volume_override_lifts_when_the_scale_disconnects() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // The user configures 50 ml while a scale is connected.
        set_packet(&mut core, hotwater_settings(50.0));
        // The scale disconnects (an unrecognised name clears `scale`).
        assert_eq!(core.connect_scale("Some Random Device", &[]), None);
        // An eco transition rewrites the settings; the hot-water volume must
        // now be the user's original 50 ml, not the 250 ml scale override.
        core.enable_steam_eco_mode(true, 0);
        let out = core.on_tick(600_000);
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic command");
        };
        assert_eq!(data[4], 50);
    }

    #[test]
    fn entering_steam_emits_a_steam_session_started() {
        let mut core = CremaCore::new();
        // Steam (5) / Steaming (7).
        let out = core.on_notification(Source::De1State, &[5, 7], 1_000);
        assert!(out.events.contains(&Event::SteamSessionStarted));
    }

    #[test]
    fn a_full_steam_session_emits_started_then_completed() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[5, 7], 1_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 6_000);
        assert!(out.events.contains(&Event::SteamSessionCompleted {
            duration: 5_000,
            steaming_duration: 5_000,
            sample_count: 0,
        }));
    }

    #[test]
    fn steam_session_completed_carries_the_steaming_duration() {
        let mut core = CremaCore::new();
        // Steam (5): Heating (1) 3 s, Steaming (7) 20 s, Puffing (20) 4 s.
        core.on_notification(Source::De1State, &[5, 1], 0);
        assert_eq!(core.steam_steaming_elapsed_ms(2_000), Some(0));
        core.on_notification(Source::De1State, &[5, 7], 3_000);
        assert_eq!(core.steam_steaming_elapsed_ms(13_000), Some(10_000));
        core.on_notification(Source::De1State, &[5, 20], 23_000);
        assert_eq!(core.steam_steaming_elapsed_ms(25_000), Some(20_000));
        let out = core.on_notification(Source::De1State, &[2, 0], 27_000);
        assert!(out.events.contains(&Event::SteamSessionCompleted {
            duration: 27_000,
            steaming_duration: 20_000,
            sample_count: 0,
        }));
        assert_eq!(core.steam_steaming_elapsed_ms(28_000), None);
    }

    #[test]
    fn a_steam_session_records_telemetry_samples() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[5, 7], 0);
        // SAMPLE carries group_pressure 9.0 — the steam monitor records it.
        core.on_notification(Source::De1ShotSample, &SAMPLE, 100);
        core.on_notification(Source::De1ShotSample, &SAMPLE, 200);
        let out = core.on_notification(Source::De1State, &[2, 0], 3_000);
        assert!(out.events.contains(&Event::SteamSessionCompleted {
            duration: 3_000,
            steaming_duration: 3_000,
            sample_count: 2,
        }));
    }

    #[test]
    fn a_clogged_steam_session_emits_a_clog_suspected_event() {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[5, 7], 0);
        // SAMPLE has group_pressure 9.0 (over the 8 bar threshold). Feed enough
        // samples that, after the 20-sample trim, the over-pressure count
        // exceeds the trigger of 10.
        for _ in 0..40 {
            core.on_notification(Source::De1ShotSample, &SAMPLE, 100);
        }
        let out = core.on_notification(Source::De1State, &[2, 0], 5_000);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::SteamClogSuspected {
                reason: de1_domain::SteamClogReason::OverPressure,
            }
        )));
    }

    #[test]
    fn steam_eco_mode_engages_on_tick_and_writes_the_eco_temperature() {
        let mut core = CremaCore::new();
        // GhcInfo read: no re-read deadline in the ticks below.
        core.set_ghc_info_for_test(Some(0));
        set_packet(&mut core, hotwater_settings(50.0));
        core.enable_steam_eco_mode(true, 0);
        // Before the 600 s idle delay: nothing.
        assert!(core.on_tick(599_000).events.is_empty());
        // At the delay: eco mode engages and rewrites the steam target.
        let out = core.on_tick(600_000);
        assert!(
            out.events
                .contains(&Event::SteamEcoModeChanged { eco: true })
        );
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic command");
        };
        assert_eq!(*target, WriteTarget::De1ShotSettings);
        // Byte 1 is the steam temperature (u8p0): the 136 °C eco target.
        assert_eq!(data[1], 136);
    }

    #[test]
    fn disabling_steam_eco_mode_restores_the_normal_target() {
        let mut core = CremaCore::new();
        // GhcInfo read: no re-read deadline in the ticks below.
        core.set_ghc_info_for_test(Some(0));
        set_packet(&mut core, hotwater_settings(50.0));
        core.enable_steam_eco_mode(true, 0);
        core.on_tick(600_000); // engages eco mode
        let out = core.enable_steam_eco_mode(false, 700_000);
        assert!(
            out.events
                .contains(&Event::SteamEcoModeChanged { eco: false })
        );
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic command");
        };
        // Back to the user's normal 150 °C steam target.
        assert_eq!(data[1], 150);
    }

    #[test]
    fn a_steam_session_disengages_eco_mode() {
        let mut core = CremaCore::new();
        // GhcInfo read: no re-read deadline in the ticks below.
        core.set_ghc_info_for_test(Some(0));
        set_packet(&mut core, hotwater_settings(50.0));
        core.enable_steam_eco_mode(true, 0);
        core.on_tick(600_000); // engages eco mode
        // Steaming is activity: it disengages eco mode.
        let out = core.on_notification(Source::De1State, &[5, 7], 601_000);
        assert!(
            out.events
                .contains(&Event::SteamEcoModeChanged { eco: false })
        );
    }

    #[test]
    fn user_activity_rearms_steam_eco_and_lifts_it() {
        // Round-2 verification V1 P3-5b / de1app `delay_screen_saver`: the
        // 600 s eco delay counts from the last UI interaction, and an
        // interaction while eco is engaged returns steam to normal.
        use de1_domain::idle_sleep::{IdleActivity, IdleSleepInput};
        let touch = IdleSleepInput::Activity {
            kind: IdleActivity::Touch,
        };
        let mut core = CremaCore::new();
        // GhcInfo read: no re-read deadline in the ticks below.
        core.set_ghc_info_for_test(Some(0));
        set_packet(&mut core, hotwater_settings(50.0));
        core.enable_steam_eco_mode(true, 0);
        // The user is busy at 500 s (core clock): no eco at 600 s.
        let _ = core.on_tick(500_000);
        let _ = core.idle_sleep(touch, 1);
        assert!(
            core.on_tick(600_000).events.is_empty(),
            "the touch re-armed it"
        );
        let out = core.on_tick(1_100_000);
        assert!(
            out.events
                .contains(&Event::SteamEcoModeChanged { eco: true })
        );
        // A touch while eco is on restores the normal 150 °C target.
        let out = core.idle_sleep(touch, 2);
        assert!(
            out.events
                .contains(&Event::SteamEcoModeChanged { eco: false })
        );
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.iter().find(|c| {
            matches!(
                c,
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings,
                    ..
                }
            )
        }) else {
            panic!("expected the ShotSettings write");
        };
        assert_eq!(data[1], 150);
    }

    #[test]
    fn user_activity_on_a_read_only_mirror_leaves_steam_eco_alone() {
        // Round-3 clean check C3 #4: the mirror cannot write ShotSettings, so
        // a touch on it must not report eco lifted while the machine is still
        // in eco.
        use de1_domain::idle_sleep::{IdleActivity, IdleSleepInput};
        let touch = IdleSleepInput::Activity {
            kind: IdleActivity::Touch,
        };
        let mut core = CremaCore::new();
        // GhcInfo read: no re-read deadline in the ticks below.
        core.set_ghc_info_for_test(Some(0));
        set_packet(&mut core, hotwater_settings(50.0));
        core.enable_steam_eco_mode(true, 0);
        core.set_read_only(true);
        let out = core.on_tick(600_000);
        assert!(
            out.events
                .contains(&Event::SteamEcoModeChanged { eco: true })
        );
        let out = core.idle_sleep(touch, 1);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::SteamEcoModeChanged { .. })),
            "no local eco change on a mirror"
        );
        assert!(out.commands.is_empty());
    }

    #[test]
    fn user_activity_does_nothing_to_steam_while_eco_is_off() {
        use de1_domain::idle_sleep::{IdleActivity, IdleSleepInput};
        let mut core = CremaCore::new();
        let out = core.idle_sleep(
            IdleSleepInput::Activity {
                kind: IdleActivity::Touch,
            },
            1,
        );
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::SteamEcoModeChanged { .. }))
        );
    }

    #[test]
    fn builtin_profiles_json_is_a_non_empty_profile_array() {
        let core = CremaCore::new();
        let json = core.builtin_profiles_json();
        // It parses back into the same Vec<Profile> the domain crate ships.
        let parsed: Vec<de1_domain::Profile> = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.len(), de1_domain::BUILTIN_PROFILE_COUNT);
        assert!(!parsed.is_empty());
        // Every shipped profile is uploadable to a DE1.
        for profile in &parsed {
            assert!(profile.assemble().is_ok());
        }
    }

    #[test]
    fn a_shot_start_auto_resets_then_starts_a_capable_scale_timer() {
        // Audit §7.2 reactive auto-policy: on transition into Espresso the
        // scale's built-in timer is reset (clearing any residual from the
        // previous shot) then started.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        let scale_writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        // The first WriteScale is the auto-tare (TARE), then the two timer
        // writes — RESET before START so the new shot counts from zero.
        let reset_pos = scale_writes
            .iter()
            .position(|w| *w == bookoo::TIMER_RESET.as_slice())
            .expect("a TIMER_RESET write");
        let start_pos = scale_writes
            .iter()
            .position(|w| *w == bookoo::TIMER_START.as_slice())
            .expect("a TIMER_START write");
        assert!(reset_pos < start_pos, "RESET must precede START");
    }

    #[test]
    fn the_scale_timer_starts_at_first_flow_not_shot_init() {
        // User report (Bookoo): the on-scale timer ran from shot init
        // (heating) and over-read every shot vs the inbuilt clock, which
        // anchors at first flow. Init → RESET only; START rides the first
        // flow phase, once.
        fn scale_writes(out: &CoreOutput) -> Vec<&[u8]> {
            out.commands
                .iter()
                .filter_map(|c| match c {
                    Command::WriteScale { data } => Some(data.as_slice()),
                    _ => None,
                })
                .collect()
        }
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Espresso enters in a heating substate — no flow yet.
        let out = core.on_notification(Source::De1State, &[4, 2], 1_000);
        let writes = scale_writes(&out);
        assert!(writes.contains(&bookoo::TIMER_RESET.as_slice()));
        assert!(!writes.contains(&bookoo::TIMER_START.as_slice()));
        // Preinfusion begins — pump on: NOW the timer starts.
        let out = core.on_notification(Source::De1State, &[4, 4], 4_000);
        assert!(scale_writes(&out).contains(&bookoo::TIMER_START.as_slice()));
        // It doesn't restart on the next flow phase (flow_started latched).
        let out = core.on_notification(Source::De1State, &[4, 5], 8_000);
        assert!(!scale_writes(&out).contains(&bookoo::TIMER_START.as_slice()));
    }

    #[test]
    fn a_shot_completion_auto_stops_a_capable_scale_timer() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Start an espresso shot.
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        // Transition to Idle to complete the shot.
        let out = core.on_notification(Source::De1State, &[2, 0], 5_000);
        assert!(
            out.commands.iter().any(|c| matches!(
                c,
                Command::WriteScale { data } if data.as_slice() == bookoo::TIMER_STOP.as_slice()
            )),
            "expected a TIMER_STOP write on ShotCompleted"
        );
    }

    #[test]
    fn a_shot_with_no_scale_completes_with_pressure_and_temp_peaks_only() {
        let mut core = CremaCore::new();
        // Start an espresso shot.
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        // Feed two telemetry samples — SAMPLE carries `group_pressure ≈ 9.0`
        // and a non-zero `head_temp` from its fixture bytes.
        core.on_notification(Source::De1ShotSample, &SAMPLE, 1_100);
        core.on_notification(Source::De1ShotSample, &SAMPLE, 1_200);
        // Transition to Idle to complete the shot.
        let out = core.on_notification(Source::De1State, &[2, 0], 5_000);
        let completed = out
            .events
            .iter()
            .find(|e| matches!(e, Event::ShotCompleted { .. }))
            .expect("a ShotCompleted event");
        let Event::ShotCompleted {
            peak_pressure,
            peak_temp,
            peak_weight,
            final_weight,
            ..
        } = completed
        else {
            unreachable!("filtered for ShotCompleted");
        };
        assert!(
            peak_pressure.is_some(),
            "telemetry arrived → peak_pressure is Some",
        );
        assert!(peak_temp.is_some(), "telemetry arrived → peak_temp is Some",);
        assert!(
            peak_weight.is_none(),
            "no scale paired → peak_weight stays None",
        );
        assert!(
            final_weight.is_none(),
            "no scale paired → final_weight stays None",
        );
    }

    #[test]
    fn a_cup_lift_during_settling_restores_the_clean_weight() {
        // Decenza #1282: settled at ~36 g, then lift spikes (44, 51) and
        // the removal down-step (2 g). The final weight must be the clean
        // settled average, not the artifacts.
        let mut acc = ShotMetricsAccumulator::default();
        let ms = Duration::from_millis;
        for (t, w) in [(0u64, 36.0f32), (150, 36.1), (300, 36.0), (450, 36.1)] {
            acc.feed_weight(w, ms(t));
        }
        acc.feed_weight(44.0, ms(600));
        acc.feed_weight(51.0, ms(700));
        acc.feed_weight(2.0, ms(800));
        let (_, _, _, final_weight) = acc.drain(None);
        let f = final_weight.expect("restored");
        assert!((f - 36.05).abs() < 0.2, "restored {f}, wanted ~36");
    }

    #[test]
    fn an_implausible_restored_weight_snaps_to_the_stop_trigger() {
        // The clean average itself can be a scale fault: settled 7 g OVER
        // the stop-trigger weight (drip adds ~1-3 g) → snap to the trigger
        // (Decenza's branch-2 fallback). Below the trigger snaps too.
        let mut acc = ShotMetricsAccumulator::default();
        let ms = Duration::from_millis;
        for (t, w) in [(0u64, 41.0f32), (150, 41.1), (300, 41.0), (450, 41.1)] {
            acc.feed_weight(w, ms(t));
        }
        acc.feed_weight(2.0, ms(600));
        let (_, _, _, final_weight) = acc.drain(Some(34.0));
        assert_eq!(final_weight, Some(34.0));
    }

    #[test]
    fn a_lift_and_replace_resumes_tracking() {
        // A dip below the clean weight that RECOVERS (cup put back, or a
        // mid-shot wobble) must not freeze the final weight.
        let mut acc = ShotMetricsAccumulator::default();
        let ms = Duration::from_millis;
        for (t, w) in [(0u64, 30.0f32), (150, 30.1), (300, 30.0), (450, 30.0)] {
            acc.feed_weight(w, ms(t));
        }
        acc.feed_weight(2.0, ms(600)); // lift artifact — skipped
        acc.feed_weight(30.2, ms(750)); // cup back
        acc.feed_weight(30.3, ms(900));
        let (_, _, _, final_weight) = acc.drain(None);
        assert_eq!(final_weight, Some(30.3));
    }

    #[test]
    fn a_shot_with_a_scale_completes_with_peak_and_final_weight() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        // Start an espresso shot.
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        // The auto-tare lands: the scale reports ~zero, clearing the settling
        // gate (otherwise the pre-tare readings below would be suppressed).
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_050);
        // Weight rises to 32 g then settles at 30 g — peak ≥ 32, final = 30 —
        // at a pour's pace (a jump would be a disturbance, `DESIGN.md` §3.5).
        let mut at = 1_050;
        for cg in (40..=3_200u32)
            .step_by(40)
            .chain((3_000..3_200).step_by(40).rev())
        {
            at += 100;
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
        }
        // Transition to Idle to complete the shot. With a scale paired the
        // completion is deferred for the post-stop drip settle (#64) — no more
        // readings arrive, so the backstop tick finalizes it with the last
        // settled weight.
        core.on_notification(Source::De1State, &[2, 0], 5_000);
        let out = core.on_tick(9_000);
        let completed = out
            .events
            .iter()
            .find(|e| matches!(e, Event::ShotCompleted { .. }))
            .expect("a ShotCompleted event");
        let Event::ShotCompleted {
            peak_weight,
            final_weight,
            ..
        } = completed
        else {
            unreachable!("filtered for ShotCompleted");
        };
        let peak = peak_weight.expect("scale readings arrived → peak_weight is Some");
        let last = final_weight.expect("scale readings arrived → final_weight is Some");
        assert!(
            peak >= last,
            "peak {peak} g should be >= the final {last} g — the running max never decreases",
        );
        // The smoothed weight tracks the inputs (20 g, 32 g, 30 g) but the
        // flow estimator filters them, so we only check ordering and a
        // plausible range rather than exact values.
        assert!(
            (15.0..=40.0).contains(&peak),
            "peak {peak} g should be in a plausible espresso range",
        );
        assert!(
            (15.0..=40.0).contains(&last),
            "final {last} g should be in a plausible espresso range",
        );
    }

    #[test]
    fn a_scale_shot_defers_completion_and_reports_the_settled_drip_weight() {
        // geota/crema#64: crema's drip-compensated stop halts the pump early,
        // so the cup keeps filling after the DE1 reports Idle. The completion
        // is deferred while the accumulator ingests the drips, then reports the
        // settled weight — not the ~30 g stop-moment value.
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        // Auto-tare lands, then the pour climbs to the early-stop weight.
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_050);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(2_800), 1_200);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(3_000), 1_400);
        // DE1 goes Idle — the pump stopped early (drip compensation).
        let idle = core.on_notification(Source::De1State, &[2, 0], 1_600);
        assert!(
            !idle
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. })),
            "with a scale paired the completion is deferred for the drip settle (#64)",
        );
        // Drips keep landing over the next second: the cup fills toward 36 g.
        for (t, cg) in [
            (1_900u64, 3_300u32),
            (2_200, 3_500),
            (2_500, 3_600),
            (2_800, 3_600),
        ] {
            let o = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), t);
            assert!(
                !o.events
                    .iter()
                    .any(|e| matches!(e, Event::ShotCompleted { .. })),
                "still filling — the settle must not lock while the weight climbs",
            );
        }
        // The backstop tick finalizes the deferred completion.
        let out = core.on_tick(5_000);
        let completed = out
            .events
            .iter()
            .find(|e| matches!(e, Event::ShotCompleted { .. }))
            .expect("the deferred completion finalizes on the settle backstop");
        let Event::ShotCompleted { final_weight, .. } = completed else {
            unreachable!("filtered for ShotCompleted");
        };
        let f = final_weight.expect("scale readings arrived → final_weight is Some");
        assert!(
            f > 33.0,
            "settled weight {f} g must reflect the post-stop drip climb toward 36 g, \
             not the ~30 g early-stop reading",
        );
    }

    /// #1111: the scale goes quiet just before the pump stops and sends its
    /// queued readings while the cup still drips. Each one counts, so the
    /// settle follows the cup to 36 g. Passes on the version before #1111 too:
    /// it pins that no reading is dropped, which left 34 g saved.
    #[test]
    fn a_backlog_during_the_drip_settle_still_counts() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_050);
        let mut t = 1_050;
        // Up to 34 g, held there for 2 s.
        for cg in (40..=3_400).step_by(40).chain([3_400; 20]) {
            t += 100;
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), t);
        }
        core.on_notification(Source::De1State, &[2, 0], t + 900);
        // Ten readings, weighed through the second of silence, 30 ms apart,
        // then live ones.
        let drips = (1..=10_u32).map(|n| (t + 970 + u64::from(n) * 30, 3_400 + 20 * n));
        let live = (0..30).map(|n| (t + 1_370 + n * 100, 3_600));
        let mut saved = None;
        for (at, cg) in drips.chain(live) {
            let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
            saved = saved.or(out.events.iter().find_map(|e| match e {
                Event::ShotCompleted { final_weight, .. } => *final_weight,
                _ => None,
            }));
        }
        let saved = saved.expect("the settle ended");
        assert!((saved - 36.0).abs() < 0.2, "{saved} g");
    }

    /// #1111: a 900 ms pause during the drip, and the cup lifted while the
    /// queue drains. Passes on the version before #1111 too: it pins that the
    /// core's own estimate, which keeps its history, spaces no backlog. Spaced,
    /// the 10 g read after the lift was saved for the cup's 36 g.
    #[test]
    fn a_cup_lifted_as_the_backlog_drains_keeps_its_yield() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_050);
        let mut t = 1_050;
        for cg in (40..=3_400).step_by(40).chain([3_400; 6]) {
            t += 100;
            core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), t);
        }
        core.on_notification(Source::De1State, &[2, 0], t + 500);
        // Nine queued readings, 40 ms apart, then live ones: 36 g, and from
        // the eighth on the cup is off.
        let queued = (0..9_u64).map(|n| t + 900 + n * 40);
        let live = (1..=41_u64).map(|n| t + 1_220 + n * 100);
        let mut saved = None;
        for (n, at) in queued.chain(live).enumerate() {
            let cg = if n < 7 { 3_600 } else { 1_000 };
            let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), at);
            saved = saved.or(out.events.iter().find_map(|e| match e {
                Event::ShotCompleted { final_weight, .. } => *final_weight,
                _ => None,
            }));
        }
        let saved = saved.expect("the settle ended");
        assert!((saved - 36.0).abs() < 0.3, "{saved} g");
    }

    #[test]
    fn a_new_shot_flushes_a_pending_drip_settle() {
        // A new shot before the previous shot's drip settle locks must flush the
        // deferred completion so shot 1 is never lost (#64).
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::De1State, &[2, 0], 0);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 1_050);
        core.on_notification(Source::ScaleWeight, &bookoo_packet(3_000), 1_300);
        core.on_notification(Source::De1State, &[2, 0], 1_600); // Idle → deferred
        let out = core.on_notification(Source::De1State, &[4, 5], 2_000); // new shot
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. })),
            "starting a new shot flushes the deferred completion of the previous one",
        );
    }

    #[test]
    fn a_second_shot_starts_with_a_clean_peak_metric_slate() {
        let mut core = CremaCore::new();
        // Shot 1: build up a peak.
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.on_notification(Source::De1ShotSample, &SAMPLE, 1_100);
        core.on_notification(Source::De1State, &[2, 0], 5_000);
        // Shot 2: ShotStarted should wipe the accumulator. End immediately,
        // without any telemetry, and the metrics should all be None.
        core.on_notification(Source::De1State, &[4, 5], 10_000);
        let out = core.on_notification(Source::De1State, &[2, 0], 11_000);
        let completed = out
            .events
            .iter()
            .find(|e| matches!(e, Event::ShotCompleted { .. }))
            .expect("a ShotCompleted event");
        let Event::ShotCompleted {
            peak_pressure,
            peak_temp,
            peak_weight,
            final_weight,
            ..
        } = completed
        else {
            unreachable!("filtered for ShotCompleted");
        };
        assert!(
            peak_pressure.is_none(),
            "shot 2 had no telemetry → peak_pressure must be None, not leftover from shot 1",
        );
        assert!(
            peak_temp.is_none(),
            "shot 2 had no telemetry → peak_temp must be None",
        );
        assert!(peak_weight.is_none());
        assert!(final_weight.is_none());
    }

    #[test]
    fn a_shot_start_without_a_timer_capable_scale_emits_no_timer_writes() {
        let mut core = CremaCore::new();
        // Acaia has tare but no software timer.
        core.connect_scale("ACAIA-X", &[]);
        let out = core.on_notification(Source::De1State, &[4, 5], 1_000);
        let scale_writes: Vec<&[u8]> = out
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.as_slice()),
                _ => None,
            })
            .collect();
        // A tare may have been emitted (Acaia supports tare), but no timer
        // bytes — bookoo::TIMER_* would not match the Acaia's tare bytes.
        for write in &scale_writes {
            assert_ne!(*write, bookoo::TIMER_RESET.as_slice());
            assert_ne!(*write, bookoo::TIMER_START.as_slice());
            assert_ne!(*write, bookoo::TIMER_STOP.as_slice());
        }
    }

    #[test]
    fn start_timer_emits_a_write_only_when_a_capable_scale_is_connected() {
        let mut core = CremaCore::new();
        // No scale: empty.
        assert!(core.start_timer().commands.is_empty());
        // Bookoo: a WriteScale command.
        core.connect_scale("BOOKOO_SC", &[]);
        let out = core.start_timer();
        let Some(Command::WriteScale { data }) = out.commands.first() else {
            panic!("expected a WriteScale command");
        };
        assert_eq!(data.as_slice(), bookoo::TIMER_START.as_slice());
    }

    #[test]
    fn stop_and_reset_timer_emit_their_writes_for_a_capable_scale() {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        let stop = core.stop_timer();
        let reset = core.reset_timer();
        assert_eq!(scale_writes(&stop), vec![bookoo::TIMER_STOP.as_slice()]);
        // A Bookoo ignores a reset while its timer runs: stop first (#654).
        assert_eq!(
            scale_writes(&reset),
            vec![
                bookoo::TIMER_STOP.as_slice(),
                bookoo::TIMER_RESET.as_slice()
            ]
        );
    }

    #[test]
    fn timer_methods_emit_nothing_for_a_timer_less_scale() {
        let mut core = CremaCore::new();
        // The Acaia has no software timer — `Scale::timer` returns `None`,
        // so every timer method is capability-gated to nothing.
        core.connect_scale("ACAIA-X", &[]);
        assert!(core.start_timer().commands.is_empty());
        assert!(core.stop_timer().commands.is_empty());
        assert!(core.reset_timer().commands.is_empty());
    }

    #[test]
    fn write_mmr_emits_a_write_to_mmr_command() {
        let mut core = CremaCore::new();
        let out = core.write_mmr(MmrRegister::FanThreshold, 45, 1);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        // 20-byte WriteToMMR packet: Len = 1, address big-endian, value LE.
        assert_eq!(data.len(), 20);
        assert_eq!(data[0], 1);
        assert_eq!(&data[1..4], &[0x80, 0x38, 0x08]);
        assert_eq!(data[4], 45);
    }

    #[test]
    fn set_steam_flow_scales_by_one_hundred_into_a_four_byte_slot() {
        // TCL + reaprime agree on ×100 + 4-byte; the
        // pre-2026-05-22 `×10` + 1-byte encoding was a bug (the 1-byte
        // clamp prevented valid steam targets from reaching the
        // firmware). 7.0 ml/s × 100 = 700; little-endian 4-byte =
        // [0xBC, 0x02, 0x00, 0x00].
        let mut core = CremaCore::new();
        let out = core.set_steam_flow(7.0);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        assert_eq!(data[0], 4, "4-byte register");
        // bytes 4..8 = the little-endian payload after the [len, addr]
        // header that mmr_write_command emits.
        assert_eq!(&data[4..8], &[0xBC, 0x02, 0x00, 0x00]);
    }

    #[test]
    fn set_steam_highflow_start_preserves_sub_second_precision() {
        // The wire value is seconds × 100. The default
        // 0.7s stores as 70 (matches legacy `machine.tcl:309
        // steam_highflow_start 70`). Pre-2026-05-22 builds took a
        // `Duration` and called `as_secs()`, truncating 0.7s → 0.
        let core = CremaCore::new();
        let out = core.set_steam_highflow_start(0.7);
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic");
        };
        assert_eq!(data[0], 4, "4-byte register");
        // 0.7 × 100 = 70; little-endian = [0x46, 0x00, 0x00, 0x00].
        assert_eq!(&data[4..8], &[0x46, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn set_user_present_and_set_feature_flags_target_distinct_registers() {
        // Confirmed by user: 0x803860 (UserPresent) and 0x803858 (FeatureFlags)
        // are distinct registers, not aliases. UserPresent AND FeatureFlags
        // byte_len are both 4 — every DE1 MMR write is a full 32-bit word
        // (de1app Len="04" + reaprime setUint32 LE; a sub-word write is dropped
        // by firmware — AUDIT.md F1). The wire value bytes are unchanged (small
        // values zero-extend); only the Len byte changes.
        let core = CremaCore::new();
        let up = core.set_user_present(true);
        let ff = core.set_feature_flags(0x1234);
        let Some(Command::WriteCharacteristic { data: up_data, .. }) = up.commands.first() else {
            panic!("expected WriteCharacteristic");
        };
        let Some(Command::WriteCharacteristic { data: ff_data, .. }) = ff.commands.first() else {
            panic!("expected WriteCharacteristic");
        };
        assert_eq!(&up_data[1..4], &[0x80, 0x38, 0x60], "UserPresent address");
        assert_eq!(&ff_data[1..4], &[0x80, 0x38, 0x58], "FeatureFlags address");
        assert_eq!(up_data[0], 4, "UserPresent Len=4 (matches TCL + reaprime)");
        assert_eq!(
            ff_data[0], 4,
            "FeatureFlags Len=4 — full 32-bit word (AUDIT.md F1)"
        );
        // Boolean payload: low byte = 1, high bytes zero.
        assert_eq!(&up_data[4..8], &[0x01, 0x00, 0x00, 0x00]);
        // 16-bit FeatureFlags value 0x1234 rides the low two bytes, LE, zero-extended.
        assert_eq!(
            &ff_data[4..8],
            &[0x34, 0x12, 0x00, 0x00],
            "FeatureFlags value preserved"
        );
    }

    #[test]
    fn a_zero_steam_timeout_goes_out_as_255() {
        // de1app binary.tcl maps steam_timeout 0 to 255; 0 on the wire
        // stops steam at once (cohort review 02 P3-1). Byte 2 of the
        // 9-byte ShotSettings packet is TargetSteamLength.
        let mut core = CremaCore::new();
        let out = set_packet(
            &mut core,
            ShotSettings {
                steam_temp_c: 150.0,
                steam_timeout_s: 0.0,
                ..ShotSettings::default()
            },
        );
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
            panic!("expected the ShotSettings write");
        };
        assert_eq!(data[2], 255);
        // The user's value is what the shells see.
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::ShotSettingsRead { steam_timeout, .. } if *steam_timeout == 0.0
        )));
        let out = set_packet(
            &mut core,
            ShotSettings {
                steam_temp_c: 150.0,
                steam_timeout_s: 90.0,
                ..ShotSettings::default()
            },
        );
        let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
            panic!("expected the ShotSettings write");
        };
        assert_eq!(data[2], 90);
    }

    #[test]
    fn set_heater_voltage_rejects_values_outside_120_or_230() {
        // The firmware accepts only 120 or 230 as user-committed
        // values. Anything else is a clamp failure at the
        // bridge layer; the shell pre-validates via MainsConfirmModal but
        // the core is the last-line guard.
        let core = CremaCore::new();
        for bad in [0u8, 1, 100, 110, 119, 121, 200, 229, 231, 240, 255] {
            match core.set_heater_voltage(bad) {
                Err(AppError::InvalidArg { field, value, .. }) => {
                    assert_eq!(field, "voltage");
                    assert_eq!(value, bad.to_string());
                }
                other => panic!("expected InvalidArg for {bad}, got {other:?}"),
            }
        }
    }

    #[test]
    fn set_heater_voltage_writes_plain_volts_as_four_byte_le() {
        // de1app `set_heater_voltage "120"` writes the plain voltage
        // (`de1_comms.tcl:1666-1668`, `mmr_write "803834" "04" ...`);
        // reaprime writes `De1HeaterVoltage.voltage` = 120 / 230
        // (`unified_de1.dart:827-830`); Decenza writes 120 / 230 unchanged.
        // The firmware adds +1000 itself. Full 20-byte WriteToMMR frame:
        //   [Len=4][addr 80 38 34 BE][data 78 00 00 00 LE][zero pad to 20]
        let core = CremaCore::new();

        let out120 = core
            .set_heater_voltage(120)
            .expect("120 V should be accepted");
        assert_eq!(out120.commands.len(), 1);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out120.commands.first()
        else {
            panic!("expected a WriteCharacteristic for 120 V");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        let mut want120 = vec![0x04, 0x80, 0x38, 0x34, 0x78, 0x00, 0x00, 0x00];
        want120.resize(20, 0);
        assert_eq!(data, &want120, "120 V = 0x78, plain, LE");

        let out230 = core
            .set_heater_voltage(230)
            .expect("230 V should be accepted");
        let Some(Command::WriteCharacteristic { data, .. }) = out230.commands.first() else {
            panic!("expected a WriteCharacteristic for 230 V");
        };
        let mut want230 = vec![0x04, 0x80, 0x38, 0x34, 0xE6, 0x00, 0x00, 0x00];
        want230.resize(20, 0);
        assert_eq!(data, &want230, "230 V = 0xE6, plain, LE");
    }

    #[test]
    fn heater_voltage_read_side_strips_the_firmware_marker_once() {
        // reaprime `De1HeaterVoltage.fromInt` subtracts 1000 once, then
        // buckets 90..=150 as 120 V and 180..=260 as 230 V.
        assert_eq!(heater_voltage_from_raw(1120), Some(120));
        assert_eq!(heater_voltage_from_raw(1230), Some(230));
        assert_eq!(heater_voltage_from_raw(120), Some(120));
        assert_eq!(heater_voltage_from_raw(230), Some(230));
        assert_eq!(heater_voltage_from_raw(0), None, "0 = not set, auto-detect");
        assert_eq!(
            heater_voltage_from_raw(2120),
            None,
            "double marker is unset"
        );
        assert_eq!(heater_voltage_from_raw(170), None);
    }

    // ---- Range-clamp safety audit -------------------------------------
    //
    // These tests pin the defense-in-depth clamps the core applies on
    // settings writes that could send dangerous / out-of-range values to
    // the firmware. The shell already steppers most of these into a safe
    // range; the core clamp is the last line for replays, external JS
    // callers, and future bridges.

    /// Pull the raw 4-byte LE payload from a single MMR write.
    fn mmr_write_payload(out: &CoreOutput) -> [u8; 4] {
        assert_eq!(out.commands.len(), 1, "expected one MMR write");
        let Command::WriteCharacteristic { data, .. } = &out.commands[0] else {
            panic!("expected WriteCharacteristic");
        };
        [data[4], data[5], data[6], data[7]]
    }

    #[test]
    fn set_fan_threshold_clamps_above_60c() {
        // de1app + Decenza both range the fan threshold 0..=60 (and default
        // to 60), so 60 is the firmware-sanctioned cap; reaprime's tighter
        // MMR max of 50 is the ecosystem outlier.
        let core = CremaCore::new();
        let in_range = core.set_fan_threshold(45);
        assert_eq!(mmr_write_payload(&in_range)[0], 45);

        let over = core.set_fan_threshold(200);
        assert_eq!(
            mmr_write_payload(&over)[0],
            60,
            "200 °C must clamp to the 60 °C de1app/Decenza cap"
        );

        // The boundary stays untouched.
        let boundary = core.set_fan_threshold(60);
        assert_eq!(mmr_write_payload(&boundary)[0], 60);
    }

    #[test]
    fn set_fan_threshold_emits_len_byte_4_and_4_byte_payload() {
        // Pins the wire Len byte and full payload — reaprime
        // `de1.models.dart:247 fanThreshold` is `MmrValueKind.int32`
        // (4 bytes). The pre-fix `byte_len=1` was the same class of
        // short-packet bug fixed for the 8 heater-tweak setters in
        // `9ef8ee5`; this test pins the Len byte so the regression
        // can't sneak back through the clamp test (which only reads
        // payload[0]).
        let core = CremaCore::new();
        let out = core.set_fan_threshold(45);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected one WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        assert_eq!(data.len(), 20, "MMR packet is 20 bytes wide");
        assert_eq!(data[0], 4, "Len byte must be 4 (full MMR word)");
        // 45 °C as little-endian u32 = [0x2D, 0x00, 0x00, 0x00].
        assert_eq!(&data[4..8], &[0x2D, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn set_steam_highflow_start_clamps_above_4_seconds() {
        // reaprime steamStartSecs says "Valid range 0.0 - 4.0".
        let core = CremaCore::new();
        // 0.7 s × 100 = 70 (unchanged — within range).
        let in_range = core.set_steam_highflow_start(0.7);
        assert_eq!(u32::from_le_bytes(mmr_write_payload(&in_range)), 70);

        // 10.0 s clamps to 4.0 s → raw 400.
        let over = core.set_steam_highflow_start(10.0);
        assert_eq!(
            u32::from_le_bytes(mmr_write_payload(&over)),
            400,
            "10.0 s must clamp to the 4.0 s reaprime cap"
        );
    }

    #[test]
    fn set_steam_highflow_start_clamps_below_safe_minimum() {
        // The lower bound is 0.3 s (not 0.0). The firmware spec text
        // warns "0 may result in an overheated heater. Be careful." —
        // 0 skips the high-flow blast that dissipates accumulated
        // heater heat. 0.3 s is the smallest blast that meaningfully
        // clears the steam line.
        let core = CremaCore::new();

        // 0 clamps up to 0.3 → raw 30.
        let zero = core.set_steam_highflow_start(0.0);
        assert_eq!(
            u32::from_le_bytes(mmr_write_payload(&zero)),
            30,
            "0 s must clamp up to the 0.3 s safe minimum",
        );

        // Negative clamps up to 0.3 → raw 30.
        let negative = core.set_steam_highflow_start(-1.0);
        assert_eq!(
            u32::from_le_bytes(mmr_write_payload(&negative)),
            30,
            "negative values must clamp up to the 0.3 s safe minimum",
        );

        // 0.3 s is the boundary; passes through unchanged → raw 30.
        let boundary = core.set_steam_highflow_start(0.3);
        assert_eq!(u32::from_le_bytes(mmr_write_payload(&boundary)), 30);
    }

    #[test]
    fn set_hot_water_idle_temp_clamps_above_99c() {
        // Ceiling = 99 °C (matches TCL `machine.tcl:285
        // hot_water_idle_temp "990"` = 99.0 °C). At 100 °C the boiler
        // boils → pressure event → firmware safety stop; 99 °C is one
        // degree under that trigger. reaprime doesn't clamp.
        let core = CremaCore::new();
        // 95.0 °C × 10 = 950 (legacy default, unchanged).
        let in_range = core.set_hot_water_idle_temp(95.0);
        assert_eq!(u32::from_le_bytes(mmr_write_payload(&in_range)), 950);

        // 99.0 °C is the boundary; passes through unchanged → raw 990.
        let boundary = core.set_hot_water_idle_temp(99.0);
        assert_eq!(u32::from_le_bytes(mmr_write_payload(&boundary)), 990);

        // 100.0 °C clamps down to 99.0 → raw 990.
        let at_boil = core.set_hot_water_idle_temp(100.0);
        assert_eq!(
            u32::from_le_bytes(mmr_write_payload(&at_boil)),
            990,
            "100 °C (boiling) must clamp to the 99 °C TCL safe max",
        );

        // 150.0 °C clamps to 99.0 °C → raw 990.
        let over = core.set_hot_water_idle_temp(150.0);
        assert_eq!(
            u32::from_le_bytes(mmr_write_payload(&over)),
            990,
            "150 °C must clamp to the 99 °C TCL safe max"
        );

        // Negative input clamps to 0.
        let under = core.set_hot_water_idle_temp(-10.0);
        assert_eq!(u32::from_le_bytes(mmr_write_payload(&under)), 0);
    }

    #[test]
    fn set_cup_warmer_temperature_is_bengle_only() {
        // de1app set_cupwarmer_temperature returns early unless
        // is_bengle_model (cohort review 02 P3-4).
        let mut core = CremaCore::new_app_start(3); // DE1PRO
        assert!(
            core.set_cup_warmer_temperature(60).commands.is_empty(),
            "classic DE1"
        );
        core.de1_machine_model = Some(128); // Bengle
        assert_eq!(core.set_cup_warmer_temperature(60).commands.len(), 1);
    }

    /// The MachineModel `ReadFromMMR` reply carrying `model`.
    fn machine_model_packet(model: u32) -> [u8; de1_protocol::MMR_PACKET_LEN] {
        let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
        packet[1..4].copy_from_slice(&[0x80, 0x00, 0x0C]);
        packet[4..8].copy_from_slice(&model.to_le_bytes());
        packet
    }

    /// The CupWarmerTemp (0x803874) word written by `out`, if any.
    fn cup_warmer_write(out: &CoreOutput) -> Option<u8> {
        out.commands.iter().find_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1MmrWrite,
                data,
                ..
            } if data[1..4] == [0x80, 0x38, 0x74] => Some(data[4]),
            _ => None,
        })
    }

    #[test]
    fn a_cup_warmer_change_before_the_model_is_written_when_a_bengle_answers() {
        // Cohort review 2026-10-28 #6 #9: right after connect the change
        // was dropped silently while the UI showed the new value.
        let mut core = CremaCore::new();
        assert!(core.set_cup_warmer_temperature(50).commands.is_empty());
        assert!(core.set_cup_warmer_temperature(60).commands.is_empty());
        let out = core.on_notification(Source::De1MmrRead, &machine_model_packet(128), 0);
        assert_eq!(cup_warmer_write(&out), Some(60), "the latest change wins");
        // Written once.
        let again = core.on_notification(Source::De1MmrRead, &machine_model_packet(128), 10);
        assert_eq!(cup_warmer_write(&again), None);
    }

    #[test]
    fn a_cup_warmer_change_before_the_model_is_dropped_on_a_classic_de1() {
        let mut core = CremaCore::new();
        let _ = core.set_cup_warmer_temperature(60);
        let out = core.on_notification(Source::De1MmrRead, &machine_model_packet(3), 0);
        assert_eq!(cup_warmer_write(&out), None, "no plate to set");
    }

    #[test]
    fn set_cup_warmer_temperature_clamps_above_80c() {
        // Shell stepper bounds 0..80; core mirrors.
        let mut core = CremaCore::new();
        core.de1_machine_model = Some(128); // Bengle
        let in_range = core.set_cup_warmer_temperature(60);
        // CupWarmer is 2-byte but mmr_write_payload reads the first 4;
        // the low byte carries the value, the rest are zero.
        assert_eq!(mmr_write_payload(&in_range)[0], 60);

        let over = core.set_cup_warmer_temperature(255);
        assert_eq!(
            mmr_write_payload(&over)[0],
            80,
            "255 °C must clamp to the 80 °C shell cap"
        );
    }

    /// The raw value of the flow-multiplier write in `out`, and that its
    /// read-back follows it.
    fn flow_multiplier_write(out: &CoreOutput) -> u32 {
        let mmr: Vec<&Command> = out
            .commands
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1MmrWrite | WriteTarget::De1MmrRequest,
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(mmr.len(), 2, "a write and its read-back: {out:?}");
        let Command::WriteCharacteristic { target, data, .. } = mmr[0] else {
            panic!("expected WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        assert_eq!(&data[1..4], &[0x80, 0x38, 0x3C], "0x80383C");
        let Command::WriteCharacteristic {
            target, data: read, ..
        } = mmr[1]
        else {
            panic!("expected the read-back");
        };
        assert_eq!(*target, WriteTarget::De1MmrRequest);
        assert_eq!(&read[1..4], &[0x80, 0x38, 0x3C]);
        u32::from_le_bytes([data[4], data[5], data[6], data[7]])
    }

    /// A core whose DE1 is Idle on firmware `build`.
    fn idle_core(build: Option<u32>) -> CremaCore {
        let mut core = CremaCore::new();
        if let Some(build) = build {
            let mut data = vec![4, 0x80, 0x00, 0x10];
            data.extend_from_slice(&build.to_le_bytes());
            data.resize(20, 0);
            core.on_notification(Source::De1MmrRead, &data, 1);
        }
        core.on_notification(Source::De1State, &[2, 0], 2);
        core
    }

    #[test]
    fn set_calibration_flow_multiplier_clamps_to_0_35_and_the_firmware_cap() {
        // #674: 0.35 (Decenza's machine-default floor) up to the firmware
        // cap, 2.0 below build 1337 or unknown, 3.0 from it.
        let mut core = idle_core(None);
        assert_eq!(
            flow_multiplier_write(&core.set_calibration_flow_multiplier(1.0)),
            1000
        );
        assert_eq!(
            flow_multiplier_write(&core.set_calibration_flow_multiplier(0.1)),
            350
        );
        assert_eq!(
            flow_multiplier_write(&core.set_calibration_flow_multiplier(5.0)),
            2000
        );
        // Nothing to send for a value that isn't one.
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(
                core.set_calibration_flow_multiplier(bad)
                    .commands
                    .is_empty()
            );
        }
        let mut old = idle_core(Some(1336));
        assert_eq!(
            flow_multiplier_write(&old.set_calibration_flow_multiplier(2.5)),
            2000
        );
        let mut new = idle_core(Some(1337));
        assert_eq!(
            flow_multiplier_write(&new.set_calibration_flow_multiplier(2.5)),
            2500
        );
        assert_eq!(
            flow_multiplier_write(&new.set_calibration_flow_multiplier(3.5)),
            3000
        );
        // Rounded to the nearest thousandth, never truncated.
        assert_eq!(
            flow_multiplier_write(&new.set_calibration_flow_multiplier(1.12)),
            1120
        );
        assert_eq!(
            flow_multiplier_write(&new.set_calibration_flow_multiplier(0.999_9)),
            1000
        );
        // A raw MMR write of the register takes the same clamp.
        assert_eq!(
            flow_multiplier_write(&new.write_mmr(MmrRegister::CalibrationFlowMultiplier, 9_000, 4)),
            3000
        );
        assert_eq!(
            flow_multiplier_write(&new.write_mmr(MmrRegister::CalibrationFlowMultiplier, 0, 4)),
            350
        );
    }

    #[test]
    fn set_calibration_flow_multiplier_emits_len_byte_4_and_4_byte_payload() {
        // Len 4, one LE word: de1app `de1_comms.tcl:1707`, Decenza
        // `de1device.cpp:2332`, decaid `de1.models.dart:307-316`.
        let mut core = idle_core(None);
        let out = core.set_calibration_flow_multiplier(1.0);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected one WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        assert_eq!(data[0], 4, "Len byte must be 4");
        // 1000 = 0x03E8 → little-endian [0xE8, 0x03, 0x00, 0x00].
        assert_eq!(&data[4..8], &[0xE8, 0x03, 0x00, 0x00]);
    }

    #[test]
    fn set_calibration_flow_multiplier_waits_for_a_quiet_machine() {
        // State unknown: nothing yet; the first Idle sends it.
        let mut core = CremaCore::new();
        assert!(
            core.set_calibration_flow_multiplier(1.2)
                .commands
                .is_empty()
        );
        let out = core.on_notification(Source::De1State, &[2, 0], 1);
        assert_eq!(flow_multiplier_write(&out), 1200);
        // Pouring: waits for Idle.
        core.on_notification(Source::De1State, &[4, 5], 2);
        assert!(
            core.set_calibration_flow_multiplier(1.3)
                .commands
                .is_empty()
        );
        assert!(core.on_tick(3).commands.is_empty());
        let out = core.on_notification(Source::De1State, &[2, 0], 4);
        assert_eq!(flow_multiplier_write(&out), 1300);
    }

    #[test]
    fn set_steam_hotwater_settings_clamps_group_temp_above_105c() {
        // TCL vars.tcl range_check_shot_variables clamps
        // espresso_temperature to 0..=105. Above 100 °C the group
        // cannot usefully run; +5 °C head-room matches the TCL guard.
        // The group target isn't a shell input: a baseline (or a profile)
        // above the range is clamped on the way out.
        let mut core = CremaCore::new();
        let settings = ShotSettings {
            group_temp_c: 200.0,
            ..ShotSettings::default()
        };
        let _ = core.on_notification(Source::De1ShotSettings, &settings.encode(), 0);
        let out = set_packet(&mut core, settings);
        assert_eq!(out.commands.len(), 1);
        // Round-trip the wire packet to read the clamped group temp.
        let Command::WriteCharacteristic { data, .. } = &out.commands[0] else {
            panic!("expected WriteCharacteristic");
        };
        let decoded = ShotSettings::decode(data).expect("packet round-trips");
        assert_eq!(
            decoded.group_temp_c, 105.0,
            "group temp must clamp to 105 °C"
        );
        // The retained settings carry the clamped value, not the input.
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(stored.group_temp_c, 105.0);
    }

    #[test]
    fn set_steam_hotwater_settings_clamps_hot_water_temp_above_100c() {
        // Above 100 °C boils → pressure event.
        let mut core = CremaCore::new();
        let settings = ShotSettings {
            hot_water_temp_c: 150.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, settings);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(stored.hot_water_temp_c, 100.0);
    }

    #[test]
    fn set_steam_hotwater_settings_clamps_steam_temp_above_170c() {
        // Legacy default skin slider runs 134..170; above
        // 170 risks over-heating the steam boiler.
        let mut core = CremaCore::new();
        let settings = ShotSettings {
            steam_temp_c: 250.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, settings);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(stored.steam_temp_c, 170.0);
    }

    #[test]
    fn set_steam_hotwater_settings_snaps_sub_steam_temp_to_zero() {
        // Per legacy binary.tcl:184-186, values below 135 °C are
        // useless for steam (the heater would never actually steam),
        // so the legacy app forces them to 0 (disable steam). Crema
        // matches the legacy 135 °C floor exactly, leaving 0 itself
        // untouched (the explicit "disabled" intent).
        let mut core = CremaCore::new();
        let settings = ShotSettings {
            steam_temp_c: 80.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, settings);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(
            stored.steam_temp_c, 0.0,
            "80 °C falls below the 135 °C steam floor"
        );

        // 134 °C — one degree under the legacy TCL floor; must also snap to 0.
        let just_under = ShotSettings {
            steam_temp_c: 134.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, just_under);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(
            stored.steam_temp_c, 0.0,
            "134 °C is below the 135 °C TCL floor and must snap to 0",
        );

        // Explicit 0 stays 0 (do-not-heat intent).
        let off = ShotSettings {
            steam_temp_c: 0.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, off);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(stored.steam_temp_c, 0.0);

        // In-range 150 °C passes through.
        let normal = ShotSettings {
            steam_temp_c: 150.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, normal);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(stored.steam_temp_c, 150.0);

        // 135 °C — the boundary value; must pass through unchanged.
        let boundary = ShotSettings {
            steam_temp_c: 135.0,
            ..ShotSettings::default()
        };
        set_packet(&mut core, boundary);
        let stored = core
            .steam_hotwater_settings
            .as_ref()
            .expect("settings retained");
        assert_eq!(
            stored.steam_temp_c, 135.0,
            "135 °C is the TCL floor and must pass through"
        );
    }

    #[test]
    fn reset_machine_defaults_emits_7_writes_with_known_baselines() {
        // Pins the 7 MMR writes byte-for-byte against the documented
        // baseline (post-clamp wire values, in reaprime's source order).
        let core = CremaCore::new();
        let out = core
            .reset_machine_defaults()
            .expect("reset_machine_defaults is infallible without a firmware lockout");

        // Each tuple: (register address, byte-len byte, payload bytes).
        // Payload bytes are little-endian; addresses are big-endian on
        // the wire (mmr::write_request packs them at offsets 1..4).
        let expected: [(u32, u8, &[u8]); 7] = [
            // Fan: 50 °C (post-clamp; reaprime's source says 55). 4-byte
            // LE: reaprime declares `MmrValueKind.int32` — raw °C in the
            // low byte, zero-pad the rest.
            (0x0080_3808, 4, &[0x32, 0x00, 0x00, 0x00]),
            // HotWaterIdleTemp: 95 °C × 10 = 950 = 0x03B6.
            (0x0080_3818, 4, &[0xB6, 0x03, 0x00, 0x00]),
            // Phase1FlowRate: 2.0 × 10 = 20 = 0x14.
            (0x0080_3810, 4, &[0x14, 0x00, 0x00, 0x00]),
            // Phase2FlowRate: 4.0 × 10 = 40 = 0x28.
            (0x0080_3814, 4, &[0x28, 0x00, 0x00, 0x00]),
            // HeaterUp2Timeout: 4.0 s × 10 = 40 = 0x28.
            (0x0080_3838, 4, &[0x28, 0x00, 0x00, 0x00]),
            // RefillKit: 2 (auto).
            (0x0080_385C, 4, &[0x02, 0x00, 0x00, 0x00]),
            // SteamPurgeMode (SteamTwoTapStop): 0.
            (0x0080_3850, 4, &[0x00, 0x00, 0x00, 0x00]),
        ];

        assert_eq!(out.commands.len(), expected.len());
        for (i, (cmd, (addr, byte_len, payload))) in
            out.commands.iter().zip(expected.iter()).enumerate()
        {
            let Command::WriteCharacteristic { target, data, .. } = cmd else {
                panic!("write #{i}: expected WriteCharacteristic, got {cmd:?}");
            };
            assert_eq!(*target, WriteTarget::De1MmrWrite, "write #{i} target");
            // mmr::write_request packs: [byte_len, addr_be (3 bytes), payload, …].
            assert_eq!(data[0], *byte_len, "write #{i} byte-len byte");
            let addr_bytes = [
                ((addr >> 16) & 0xFF) as u8,
                ((addr >> 8) & 0xFF) as u8,
                (addr & 0xFF) as u8,
            ];
            assert_eq!(&data[1..4], &addr_bytes, "write #{i} address");
            assert_eq!(&data[4..4 + payload.len()], *payload, "write #{i} payload");
        }
    }

    #[test]
    fn reset_machine_defaults_keeps_the_flow_calibration() {
        // The reset must not touch CalibrationFlowMultiplier (0x80383C):
        // that is the user's flow calibration, which the firmware cannot
        // restore (decaid 26a225a6, 98dc94bf).
        let core = CremaCore::new();
        let out = core.reset_machine_defaults().expect("no lockout");
        let addr = MmrRegister::CalibrationFlowMultiplier.address();
        let cal = [
            ((addr >> 16) & 0xFF) as u8,
            ((addr >> 8) & 0xFF) as u8,
            (addr & 0xFF) as u8,
        ];
        assert!(!out.commands.is_empty());
        for cmd in &out.commands {
            let Command::WriteCharacteristic { data, .. } = cmd else {
                panic!("expected WriteCharacteristic, got {cmd:?}");
            };
            assert_ne!(&data[1..4], &cal, "reset wrote the flow calibration");
        }
    }

    /// Pull the single MMR write a heater-tweak setter is expected to emit
    /// and assert the wire address + payload bytes. Shared between every
    /// per-register heater-tweak setter test so the assertion is one place,
    /// not eight.
    fn assert_single_mmr_write(out: &CoreOutput, register: MmrRegister, payload: &[u8]) {
        assert_eq!(out.commands.len(), 1, "expected one MMR write");
        let Command::WriteCharacteristic { target, data, .. } = &out.commands[0] else {
            panic!("expected WriteCharacteristic");
        };
        assert_eq!(*target, WriteTarget::De1MmrWrite);
        let addr = register.address();
        let addr_bytes = [
            ((addr >> 16) & 0xFF) as u8,
            ((addr >> 8) & 0xFF) as u8,
            (addr & 0xFF) as u8,
        ];
        assert_eq!(&data[1..4], &addr_bytes, "wire address bytes");
        assert_eq!(&data[4..4 + payload.len()], payload, "wire payload bytes");
    }

    #[test]
    fn set_phase_1_flow_rate_emits_one_phase1_write() {
        let core = CremaCore::new();
        let out = core.set_phase_1_flow_rate(1.5);
        // 1.5 ml/s × 10 = 15 → 4-byte LE (Len=4, one MMR word).
        // TCL `de1_comms.tcl:1127` + reaprime `heaterUp1Flow writeScale 10.0`
        // both write a full 4-byte payload; matched here.
        assert_single_mmr_write(&out, MmrRegister::Phase1FlowRate, &[15, 0, 0, 0]);
    }

    #[test]
    fn set_phase_2_flow_rate_emits_one_phase2_write() {
        let core = CremaCore::new();
        let out = core.set_phase_2_flow_rate(4.0);
        // 4.0 ml/s × 10 = 40 → 4-byte LE.
        assert_single_mmr_write(&out, MmrRegister::Phase2FlowRate, &[40, 0, 0, 0]);
    }

    #[test]
    fn set_hot_water_idle_temp_emits_one_idle_temp_write() {
        let core = CremaCore::new();
        let out = core.set_hot_water_idle_temp(85.0);
        // 85.0 °C × 10 = 850 = 0x352 → 4-byte LE [0x52, 0x03, 0x00, 0x00].
        // TCL `machine.tcl` stores the pre-scaled raw (e.g. 990 = 99.0°C);
        // reaprime `waterHeaterIdleTemp writeScale 10.0`.
        assert_single_mmr_write(
            &out,
            MmrRegister::HotWaterIdleTemp,
            &[0x52, 0x03, 0x00, 0x00],
        );
    }

    #[test]
    fn set_espresso_warmup_timeout_emits_one_warmup_write() {
        let core = CremaCore::new();
        let out = core.set_espresso_warmup_timeout(Duration::from_secs(3));
        // 3.0 s × 10 = 30 → 4-byte LE [0x1E, 0x00, 0x00, 0x00].
        // TCL `machine.tcl espresso_warmup_timeout 10` = 1.0s pre-scaled;
        // reaprime `heaterUp2Timeout writeScale 10.0`.
        assert_single_mmr_write(
            &out,
            MmrRegister::HeaterUp2Timeout,
            &[0x1E, 0x00, 0x00, 0x00],
        );
    }

    #[test]
    fn set_steam_two_tap_stop_emits_one_steam_two_tap_write() {
        let core = CremaCore::new();
        let out = core.set_steam_two_tap_stop(1);
        // 4-byte LE int (reaprime `steamPurgeMode` is `MmrValueKind.int32`).
        assert_single_mmr_write(&out, MmrRegister::SteamTwoTapStop, &[1, 0, 0, 0]);
    }

    #[test]
    fn set_flush_timeout_emits_one_flush_timeout_write() {
        let mut core = CremaCore::new();
        let out = core.set_flush_timeout(Duration::from_secs(5));
        // 5 s = 5000 ms / 100 = 50 → 4-byte LE.
        assert_single_mmr_write(&out, MmrRegister::FlushTimeout, &[50, 0, 0, 0]);
    }

    #[test]
    fn set_flush_flow_rate_emits_one_flush_flow_write() {
        let core = CremaCore::new();
        let out = core.set_flush_flow_rate(3.0);
        // 3.0 ml/s × 10 = 30 → 4-byte LE.
        assert_single_mmr_write(&out, MmrRegister::FlushFlowRate, &[30, 0, 0, 0]);
    }

    #[test]
    fn set_hot_water_flow_rate_emits_one_hot_water_flow_write() {
        let core = CremaCore::new();
        let out = core.set_hot_water_flow_rate(4.0);
        // 4.0 ml/s × 10 = 40 → 4-byte LE.
        assert_single_mmr_write(&out, MmrRegister::HotWaterFlowRate, &[40, 0, 0, 0]);
    }

    /// Every heater-tweak setter must emit a packet with `Len=4` (one MMR
    /// word) and a 4-byte LE payload. Pins the wire byte that TCL
    /// `mmr_write` always sets to `"04"` and reaprime's
    /// `_mmrWriteRaw` derives from `_packMMRInt` (always 4 bytes). The
    /// pre-2026-05-24 split wrote short packets (Len=1 / Len=2); same
    /// class of bug fixed earlier for `set_steam_flow` (see
    /// `set_steam_flow_scales_by_one_hundred_into_a_four_byte_slot`).
    #[test]
    fn heater_tweak_setters_emit_len_byte_4_and_4_byte_payload() {
        let mut core = CremaCore::new();
        let cases: [CoreOutput; 8] = [
            core.set_phase_1_flow_rate(2.0),
            core.set_phase_2_flow_rate(4.0),
            core.set_hot_water_idle_temp(95.0),
            core.set_espresso_warmup_timeout(Duration::from_secs(3)),
            core.set_steam_two_tap_stop(1),
            core.set_flush_timeout(Duration::from_secs(5)),
            core.set_flush_flow_rate(6.0),
            core.set_hot_water_flow_rate(1.0),
        ];
        for out in cases {
            let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
                panic!("expected one WriteCharacteristic");
            };
            assert_eq!(data.len(), 20, "MMR packet is 20 bytes wide");
            assert_eq!(data[0], 4, "Len byte must be 4 (full MMR word)");
            // Bytes 8..20 must be zero — they're payload tail past the word
            // and the wire pad. The first 4 payload bytes (data[4..8]) carry
            // the value; the rest is zero per `mmr::write_request`.
            for (i, &b) in data[8..20].iter().enumerate() {
                assert_eq!(b, 0, "byte {} of pad is non-zero ({:#x})", 8 + i, b);
            }
        }
    }

    /// Round-trip: a setter encodes a value as a 4-byte LE word, and the
    /// scale catalog decodes the same word back to the engineering-units
    /// value. Pins write-scale × read-scale = 1.0 for every heater-tweak
    /// register. Catches a class of bug where the write path scales by ×10
    /// but the read path decodes as ÷100, etc.
    #[test]
    fn heater_tweak_round_trip_through_scale_catalog() {
        let core = CremaCore::new();
        // Each tuple: (the call that emits the write, the register the
        // write targets, the engineering-units value we wrote).
        let cases: [(CoreOutput, MmrRegister, f32); 5] = [
            (
                core.set_phase_1_flow_rate(2.5),
                MmrRegister::Phase1FlowRate,
                2.5,
            ),
            (
                core.set_phase_2_flow_rate(4.0),
                MmrRegister::Phase2FlowRate,
                4.0,
            ),
            (
                core.set_hot_water_idle_temp(95.0),
                MmrRegister::HotWaterIdleTemp,
                95.0,
            ),
            (
                core.set_flush_flow_rate(6.0),
                MmrRegister::FlushFlowRate,
                6.0,
            ),
            (
                core.set_hot_water_flow_rate(1.0),
                MmrRegister::HotWaterFlowRate,
                1.0,
            ),
        ];
        for (out, reg, expected) in cases {
            let Some(Command::WriteCharacteristic { data, .. }) = out.commands.first() else {
                panic!("expected one WriteCharacteristic for {reg:?}");
            };
            // Pull the 4-byte LE payload that the firmware will store.
            let raw = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
            // Decode through the same scale catalog the read path uses
            // (`reg.scale()` × raw = engineering-units value). Heater-tweak
            // raw values are small (<= 65_535) so an f32 round-trip preserves
            // the integer exactly.
            #[allow(clippy::cast_precision_loss)]
            let decoded = raw as f32 * reg.scale();
            assert!(
                (decoded - expected).abs() < 0.05,
                "{reg:?}: wrote {expected} -> raw {raw} -> decoded {decoded}",
            );
        }
    }

    /// Boundary: every heater-tweak setter clamps gracefully when callers
    /// push extreme inputs through. Pinning the contracts:
    ///
    /// - flow-rate setters clamp at `0.0` (negative → 0) and at the u16
    ///   raw ceiling (65_535 → 6553.5 ml/s);
    /// - `set_hot_water_idle_temp` clamps similarly;
    /// - `set_espresso_warmup_timeout` saturates at u16 raw deciseconds.
    ///
    /// All emit a 4-byte LE payload regardless of value (no silent truncation).
    #[test]
    fn heater_tweak_setters_clamp_at_register_bounds() {
        let core = CremaCore::new();
        // Negative ml/s → clamp to 0, payload [0,0,0,0].
        let neg = core.set_phase_1_flow_rate(-1.0);
        let Some(Command::WriteCharacteristic { data, .. }) = neg.commands.first() else {
            panic!("expected write");
        };
        assert_eq!(&data[4..8], &[0u8; 4], "negative ml/s clamps to 0");
        assert_eq!(data[0], 4, "Len byte stays 4");

        // Huge ml/s → clamp to u16 max (65_535 raw = 6553.5 ml/s).
        let huge = core.set_flush_flow_rate(1e9_f32);
        let Some(Command::WriteCharacteristic { data, .. }) = huge.commands.first() else {
            panic!("expected write");
        };
        assert_eq!(
            &data[4..8],
            &[0xFF, 0xFF, 0x00, 0x00],
            "ml/s clamps at u16 raw"
        );

        // Warmup timeout saturates at u16 raw (~6553.5 s).
        let long = core.set_espresso_warmup_timeout(Duration::from_secs(1_000_000));
        let Some(Command::WriteCharacteristic { data, .. }) = long.commands.first() else {
            panic!("expected write");
        };
        assert_eq!(
            &data[4..8],
            &[0xFF, 0xFF, 0x00, 0x00],
            "warmup timeout saturates at u16 raw"
        );
    }

    /// Positive path of the lockout-attribution test (the existing
    /// `heater_tweak_setters_attribute_lockout_to_their_own_name` only
    /// exercises the blocked case). Without the lockout, every heater-tweak
    /// setter must emit exactly one MMR write and no events — confirming
    /// the lockout assertion isn't a false positive of a setter that
    /// always no-ops.
    #[test]
    fn heater_tweak_setters_emit_a_write_when_not_locked_out() {
        let mut core = CremaCore::new();
        // firmware_lock_override defaults to false, so this is the open path.
        let cases: [(CoreOutput, MmrRegister); 8] = [
            (core.set_phase_1_flow_rate(2.0), MmrRegister::Phase1FlowRate),
            (core.set_phase_2_flow_rate(4.0), MmrRegister::Phase2FlowRate),
            (
                core.set_hot_water_idle_temp(95.0),
                MmrRegister::HotWaterIdleTemp,
            ),
            (
                core.set_espresso_warmup_timeout(Duration::from_secs(3)),
                MmrRegister::HeaterUp2Timeout,
            ),
            (core.set_steam_two_tap_stop(1), MmrRegister::SteamTwoTapStop),
            (
                core.set_flush_timeout(Duration::from_secs(5)),
                MmrRegister::FlushTimeout,
            ),
            (core.set_flush_flow_rate(6.0), MmrRegister::FlushFlowRate),
            (
                core.set_hot_water_flow_rate(1.0),
                MmrRegister::HotWaterFlowRate,
            ),
        ];
        for (out, reg) in cases {
            assert_eq!(out.commands.len(), 1, "{reg:?}: expected one write");
            assert!(out.events.is_empty(), "{reg:?}: no events on success");
            let Command::WriteCharacteristic { target, data, .. } = &out.commands[0] else {
                panic!("{reg:?}: expected WriteCharacteristic");
            };
            assert_eq!(*target, WriteTarget::De1MmrWrite);
            assert_eq!(data[0], 4, "{reg:?}: Len byte = 4");
        }
    }

    #[test]
    fn heater_tweak_setters_attribute_lockout_to_their_own_name() {
        // Pins per-setter attribution. With the firmware-upload lockout
        // engaged, each split heater-tweak setter must emit a
        // [`Event::FirmwareLockoutHit`] whose `method` names that setter —
        // not the legacy bundled `set_heater_tweaks`. This is the contract
        // the task split establishes (so the shell can correlate the
        // refusal back to the input that triggered it).
        let mut core = CremaCore::new();
        core.firmware_lock_override = true;

        let cases: [(CoreOutput, &str); 8] = [
            (core.set_phase_1_flow_rate(1.5), "set_phase_1_flow_rate"),
            (core.set_phase_2_flow_rate(4.0), "set_phase_2_flow_rate"),
            (
                core.set_hot_water_idle_temp(85.0),
                "set_hot_water_idle_temp",
            ),
            (
                core.set_espresso_warmup_timeout(Duration::from_secs(30)),
                "set_espresso_warmup_timeout",
            ),
            (core.set_steam_two_tap_stop(1), "set_steam_two_tap_stop"),
            (
                core.set_flush_timeout(Duration::from_secs(5)),
                "set_flush_timeout",
            ),
            (core.set_flush_flow_rate(3.0), "set_flush_flow_rate"),
            (core.set_hot_water_flow_rate(4.0), "set_hot_water_flow_rate"),
        ];
        for (out, expected_method) in cases {
            assert!(
                out.commands.is_empty(),
                "lockout must suppress the MMR write for {expected_method}",
            );
            assert_eq!(out.events.len(), 1, "one event for {expected_method}");
            let Event::FirmwareLockoutHit { method } = &out.events[0] else {
                panic!("expected FirmwareLockoutHit for {expected_method}");
            };
            assert_eq!(method, expected_method);
        }
    }

    #[test]
    fn set_refill_threshold_emits_a_water_levels_write() {
        let core = CremaCore::new();
        let out = core.set_refill_threshold(70.0);
        let Some(Command::WriteCharacteristic { target, data, .. }) = out.commands.first() else {
            panic!("expected a WriteCharacteristic command");
        };
        assert_eq!(*target, WriteTarget::De1WaterLevels);
        // 4-byte WaterLevels: current = 0 mm, threshold = 70 mm.
        // u16p8 encode: integer part in the high byte (be).
        assert_eq!(data.len(), 4);
        assert_eq!(data[0], 0);
        assert_eq!(data[1], 0);
        // 70 mm → high byte 70.
        assert_eq!(data[2], 70);
        assert_eq!(data[3], 0);
    }

    #[test]
    fn firmware_locks_writes_is_false_without_a_flash() {
        // Only a running flash (Sleep request .. verify verdict) locks writes;
        // `firmware_flash::tests` covers the locked window itself.
        let core = CremaCore::new();
        assert!(!core.firmware_locks_writes());
    }

    #[test]
    fn firmware_lockout_event_round_trips_through_json() {
        // The new event variant has to serialise like the rest of the Event
        // family — adjacently tagged with the `method` field intact.
        let output = CoreOutput {
            events: vec![Event::FirmwareLockoutHit {
                method: "set_refill_threshold".to_owned(),
            }],
            commands: vec![],
        };
        let json = output.to_json().unwrap();
        let parsed: CoreOutput = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, output);
    }

    #[test]
    fn core_output_round_trips_through_json() {
        let output = CoreOutput {
            events: vec![Event::ShotStarted, Event::ShotFrameChanged { frame: 3 }],
            commands: vec![Command::WriteScale {
                data: vec![1, 2, 3],
            }],
        };
        let json = output.to_json().unwrap();
        let parsed: CoreOutput = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, output);
    }

    // ── Profile upload ────────────────────────────────────────────────────

    mod profile_upload {
        use super::*;
        use de1_domain::{
            BeverageType, Limiter, Profile, ProfileStep, Pump, TempSensor, Transition,
        };

        fn step(name: &str, pump: Pump, limiter: Option<Limiter>) -> ProfileStep {
            ProfileStep {
                name: name.to_string(),
                pump,
                target: 9.0,
                temperature_c: 92.0,
                temp_sensor: TempSensor::Coffee,
                transition: Transition::Fast,
                duration_seconds: 20.0,
                exit: None,
                volume_limit_ml: 0,
                limiter,
                weight: None,
            }
        }

        fn profile(title: &str, steps: Vec<ProfileStep>) -> Profile {
            Profile {
                yield_mode: de1_domain::YieldMode::Grams,
                target_ratio: 0.0,
                id: String::new(),
                title: title.to_string(),
                notes: String::new(),
                steps,
                preinfuse_step_count: 1,
                minimum_pressure: 0.0,
                maximum_flow: 6.0,
                max_total_volume_ml: 0,
                target_weight: 0.0,
                dose: 0.0,
                author: String::new(),
                beverage_type: BeverageType::Espresso,
                tank_temperature: 0.0,
                version: "2".to_string(),
            }
        }

        /// Helper: confirm the header write (`De1HeaderAck`, as both shells
        /// synthesise it), then walk the writes-to-FrameWrite commands and
        /// feed each back as a `De1FrameAck` notification. Returns the events
        /// emitted for the last ack.
        fn ack_every_frame(
            core: &mut CremaCore,
            commands: &[Command],
            now_ms_step: u64,
        ) -> Vec<Event> {
            ack_header(core, commands, 0);
            let mut last_events = Vec::new();
            let frames: Vec<&[u8]> = commands
                .iter()
                .filter_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } => Some(data.as_slice()),
                    _ => None,
                })
                .collect();
            for (i, packet) in frames.iter().enumerate() {
                let now = (i as u64 + 1) * now_ms_step;
                let out = core.on_notification(Source::De1FrameAck, packet, now);
                last_events = out.events;
            }
            last_events
        }

        /// Helper: feed the upload's header write back as the shell's
        /// `De1HeaderAck`. Returns the events it produced.
        fn ack_header(core: &mut CremaCore, commands: &[Command], now_ms: u64) -> Vec<Event> {
            let header = commands
                .iter()
                .find_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileHeader,
                        data,
                        ..
                    } => Some(data.clone()),
                    _ => None,
                })
                .expect("upload emits a header write");
            core.on_notification(Source::De1HeaderAck, &header, now_ms)
                .events
        }

        /// Upload a one-step profile carrying `volume` and return the tail
        /// write (the last FrameWrite command).
        fn tail_write(core: &mut CremaCore, volume: u16) -> Vec<u8> {
            let mut p = profile("Vol", vec![step("a", Pump::Pressure, None)]);
            p.max_total_volume_ml = volume;
            let out = core.upload_profile(&p, Duration::ZERO).unwrap();
            match out.commands.last().expect("upload emits writes") {
                Command::WriteCharacteristic { data, .. } => data.clone(),
                other => panic!("tail must be a characteristic write, got {other:?}"),
            }
        }

        /// The normal frames (`ShotFrame`) an upload's commands write, decoded
        /// (extension frames and the tail, the last write, left out).
        fn uploaded_frames(out: &CoreOutput) -> Vec<de1_protocol::ShotFrame> {
            let mut frames: Vec<&[u8]> = out
                .commands
                .iter()
                .filter_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } => Some(data.as_slice()),
                    _ => None,
                })
                .collect();
            frames.pop();
            frames
                .into_iter()
                .filter(|data| !profile::is_extension_frame(data))
                .filter_map(|data| de1_protocol::ShotFrame::decode(data).ok())
                .collect()
        }

        /// A 94 / 90 / 88 °C library profile (anchored on its first step, 94),
        /// with two pre-infusion segments of 2 s and 6 s.
        fn declining_library_profile() -> de1_domain::CremaProfile {
            let mut steps = Vec::new();
            for (t, secs) in [(94.0, 2.0), (90.0, 6.0), (88.0, 20.0)] {
                let mut s = step("s", Pump::Pressure, None);
                s.temperature_c = t;
                s.duration_seconds = secs;
                steps.push(s);
            }
            let mut wire = profile("Declining", steps);
            wire.preinfuse_step_count = 2;
            de1_domain::from_wire(&wire)
        }

        /// AC-F6.3 / F6.6: the one shell entry point uploads the effective
        /// profile — the brew-temp and pre-infusion overrides are in the
        /// frames — and returns the fingerprint of those exact bytes.
        #[test]
        fn f6_upload_crema_profile_sends_the_effective_bytes_and_their_fingerprint() {
            let p = declining_library_profile();
            let qc = CupChanges {
                brew_temp: Some(96.0),
                preinf: Some(12.0),
                ..CupChanges::default()
            };
            let mut core = CremaCore::new_app_start(1);
            let (out, fp) = core.upload_crema_profile(&p, &qc, Duration::ZERO).unwrap();
            let frames = uploaded_frames(&out);
            let temps: Vec<f32> = frames.iter().map(|f| f.temperature).collect();
            assert_eq!(temps, vec![96.0, 92.0, 90.0]);
            let secs: Vec<f32> = frames.iter().map(|f| f.duration_seconds).collect();
            assert_eq!(secs, vec![3.0, 9.0, 20.0]);

            // The fingerprint is the effective profile's, and the bytes are
            // exactly the effective profile's assembly.
            let effective = de1_domain::effective_crema_profile(&p, &qc);
            assert_eq!(
                fp,
                de1_domain::effective_profile_fingerprint(&p, &qc).unwrap()
            );
            let mut reference = CremaCore::new_app_start(1);
            let expected = reference
                .upload_profile(&de1_domain::to_wire(&effective), Duration::ZERO)
                .unwrap();
            assert_eq!(out.commands, expected.commands);

            // No overrides: the saved profile's own bytes and fingerprint.
            let mut bare = CremaCore::new_app_start(1);
            let (bare_out, bare_fp) = bare
                .upload_crema_profile(&p, &CupChanges::default(), Duration::ZERO)
                .unwrap();
            let bare_temps: Vec<f32> = uploaded_frames(&bare_out)
                .iter()
                .map(|f| f.temperature)
                .collect();
            assert_eq!(bare_temps, vec![94.0, 90.0, 88.0]);
            assert_ne!(bare_fp, fp);
        }

        #[test]
        fn upload_crema_profile_clamps_or_refuses_an_out_of_range_brew_temp() {
            let temps_for = |brew_temp: f32| {
                let p = declining_library_profile();
                let qc = CupChanges {
                    brew_temp: Some(brew_temp),
                    ..CupChanges::default()
                };
                let mut core = CremaCore::new_app_start(1);
                let (out, _) = core.upload_crema_profile(&p, &qc, Duration::ZERO).unwrap();
                uploaded_frames(&out)
                    .iter()
                    .map(|f| f.temperature)
                    .collect::<Vec<f32>>()
            };
            // Inside the core's bounds but below the range: clamped to its
            // 80 °C end (the dial's minimum brew temperature).
            assert_eq!(temps_for(3.0), vec![80.0, 76.0, 74.0]);
            // Outside the bounds, or 0: refused — the profile as saved.
            assert_eq!(temps_for(120.0), vec![94.0, 90.0, 88.0]);
            assert_eq!(temps_for(0.0), vec![94.0, 90.0, 88.0]);
        }

        #[test]
        fn the_uploaded_tail_never_carries_a_volume_limit() {
            // The firmware-side dispensed-volume stop stays disarmed no
            // matter what the profile says (reference-app consensus): a
            // 100 ml profile uploads the same 0 = "no limit" tail.
            let zero_tail = tail_write(&mut CremaCore::new_app_start(1), 0);
            assert_eq!(tail_write(&mut CremaCore::new_app_start(1), 100), zero_tail);
        }

        #[test]
        fn minimum_profile_emits_header_one_frame_and_tail() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile("Minimum", vec![step("a", Pump::Flow, None)]);
            let out = core.upload_profile(&p, Duration::ZERO).unwrap();
            // 1 header + 1 frame + 0 extensions + 1 tail = 3 writes.
            assert_eq!(out.commands.len(), 3);
            match &out.commands[0] {
                Command::WriteCharacteristic { target, data, .. } => {
                    assert_eq!(*target, WriteTarget::De1ProfileHeader);
                    assert_eq!(data.len(), 5);
                }
                _ => panic!("first command must be the header write"),
            }
            for cmd in &out.commands[1..] {
                match cmd {
                    Command::WriteCharacteristic { target, data, .. } => {
                        assert_eq!(*target, WriteTarget::De1ProfileFrame);
                        assert_eq!(data.len(), 8);
                    }
                    _ => panic!("remaining commands must be frame writes"),
                }
            }
            assert!(matches!(
                out.events[0],
                Event::ProfileUploadStarted {
                    frame_count: 1,
                    extension_frame_count: 0,
                    ..
                }
            ));
            assert!(core.profile_upload_in_progress());
        }

        #[test]
        fn three_step_no_limiter_progresses_then_completes() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Triple",
                vec![
                    step("a", Pump::Flow, None),
                    step("b", Pump::Flow, None),
                    step("c", Pump::Flow, None),
                ],
            );
            let started = core.upload_profile(&p, Duration::ZERO).unwrap();
            // 1 header + 3 frames + 0 extensions + 1 tail = 5 writes.
            assert_eq!(started.commands.len(), 5);

            let last_events = ack_every_frame(&mut core, &started.commands, 10);
            assert!(last_events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadCompleted { title } if title == "Triple"
            )));
            assert!(!core.profile_upload_in_progress());
            assert_eq!(core.active_profile_title(), Some("Triple"));
        }

        /// Pop the disposition off the `ShotCompleted` a short, dry,
        /// scale-less shot produces (Espresso `[4, 5]` at `start_ms`,
        /// Idle `[2, 0]` at `end_ms`).
        fn run_shot_disposition(
            core: &mut CremaCore,
            start_ms: u64,
            end_ms: u64,
        ) -> de1_domain::ShotDisposition {
            core.on_notification(Source::De1State, &[4, 5], start_ms);
            let out = core.on_notification(Source::De1State, &[2, 0], end_ms);
            out.events
                .iter()
                .find_map(|e| match e {
                    Event::ShotCompleted { disposition, .. } => Some(*disposition),
                    _ => None,
                })
                .expect("a ShotCompleted event")
        }

        #[test]
        fn completing_an_uploaded_cleaning_profile_skips_the_shot() {
            use de1_domain::ShotDisposition;
            let mut core = CremaCore::new_app_start(1);
            let mut p = profile("Backflush", vec![step("a", Pump::Pressure, None)]);
            p.beverage_type = BeverageType::Cleaning;
            let started = core.upload_profile(&p, Duration::ZERO).unwrap();
            ack_every_frame(&mut core, &started.commands, 10);
            // A 4 s dry run would read as an aborted pull — the latched
            // cleaning type outranks the thresholds.
            assert_eq!(
                run_shot_disposition(&mut core, 1_000, 5_000),
                ShotDisposition::SkipCleaning
            );
            // The latch survives the reconnect reset (the DE1 still holds
            // the cleaning profile) …
            core.reset();
            assert_eq!(
                run_shot_disposition(&mut core, 1_000, 5_000),
                ShotDisposition::SkipCleaning
            );
            // … until the shell activates something else explicitly.
            core.set_active_beverage_type(BeverageType::Espresso);
            assert_eq!(
                run_shot_disposition(&mut core, 1_000, 5_000),
                ShotDisposition::DiscardAborted
            );
        }

        #[test]
        fn a_long_espresso_shot_records_and_a_short_dry_one_discards() {
            use de1_domain::ShotDisposition;
            let mut core = CremaCore::new_app_start(1);
            assert_eq!(
                run_shot_disposition(&mut core, 1_000, 12_000),
                ShotDisposition::Record
            );
            assert_eq!(
                run_shot_disposition(&mut core, 20_000, 24_000),
                ShotDisposition::DiscardAborted
            );
        }

        #[test]
        fn a_cleaning_profile_the_user_runs_gets_the_default_limit_too() {
            // Round-2 verification V1, decision 2: de1app caps every profile
            // it selects, its forward-flush file included, and so does
            // Decenza; only the code-built cold-maintenance profile goes out
            // unlimited (see maintenance_run tests).
            for beverage_type in [BeverageType::Cleaning, BeverageType::Calibrate] {
                let mut core = CremaCore::new_app_start(1);
                let mut p = profile("Flush", vec![step("rinse", Pump::Pressure, None)]);
                p.beverage_type = beverage_type;
                let out = core.upload_profile(&p, Duration::ZERO).unwrap();
                assert!(
                    out.commands.iter().any(|c| matches!(
                        c,
                        Command::WriteCharacteristic {
                            target: WriteTarget::De1ProfileFrame,
                            data,
                            ..
                        } if data[..3] == [32, 0x80, 0x10]
                    )),
                    "{beverage_type:?}"
                );
            }
        }

        #[test]
        fn an_unlimited_pressure_step_uploads_with_the_8_ml_s_default_limit() {
            // de1app apply_default_flow_limit_to_pressure_steps / Decenza
            // 0dbcc442 (report 08 S1): extension frame [32+i][U8P4 8.0 =
            // 0x80][U8P4 1.0 = 0x10][0 …]. A flow step stays unlimited.
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Default",
                vec![
                    step("pour", Pump::Pressure, None),
                    step("f", Pump::Flow, None),
                ],
            );
            let out = core.upload_profile(&p, Duration::ZERO).unwrap();
            let frames: Vec<&Vec<u8>> = out
                .commands
                .iter()
                .filter_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } => Some(data),
                    _ => None,
                })
                .collect();
            // 2 frames, 1 extension (step 0 only), tail.
            assert_eq!(frames.len(), 4);
            assert_eq!(frames[2].as_slice(), &[32, 0x80, 0x10, 0, 0, 0, 0, 0]);
            assert_eq!(frames[3][0], 2, "tail");
            // The stored profile is untouched.
            assert_eq!(p.steps[0].limiter, None);
        }

        #[test]
        fn middle_step_limiter_places_extension_after_frames() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "MidLimiter",
                vec![
                    step("a", Pump::Flow, None),
                    step(
                        "b",
                        Pump::Pressure,
                        Some(Limiter {
                            value: 3.0,
                            range: 0.5,
                        }),
                    ),
                    step("c", Pump::Flow, None),
                ],
            );
            let started = core.upload_profile(&p, Duration::ZERO).unwrap();
            // 1 header + 3 frames + 1 extension + 1 tail = 6 writes.
            assert_eq!(started.commands.len(), 6);
            // Extension frame's FrameToWrite is step index 1 + 32 = 33.
            let frame_writes: Vec<&Vec<u8>> = started
                .commands
                .iter()
                .filter_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } => Some(data),
                    _ => None,
                })
                .collect();
            assert_eq!(frame_writes[0][0], 0, "first frame is step 0");
            assert_eq!(frame_writes[1][0], 1, "second frame is step 1");
            assert_eq!(frame_writes[2][0], 2, "third frame is step 2");
            assert_eq!(frame_writes[3][0], 33, "extension is step 1 + 32");
            assert_eq!(frame_writes[4][0], 3, "tail's FrameToWrite == frame_count");

            // Acking each in order completes cleanly.
            let last = ack_every_frame(&mut core, &started.commands, 10);
            assert!(
                last.iter()
                    .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
            );
        }

        #[test]
        fn every_step_has_a_limiter() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "AllLimited",
                (0..4)
                    .map(|i| {
                        step(
                            &format!("s{i}"),
                            Pump::Pressure,
                            Some(Limiter {
                                value: 3.0,
                                range: 0.5,
                            }),
                        )
                    })
                    .collect(),
            );
            let started = core.upload_profile(&p, Duration::ZERO).unwrap();
            // 1 header + 4 frames + 4 extensions + 1 tail = 10 writes.
            assert_eq!(started.commands.len(), 10);
            let last = ack_every_frame(&mut core, &started.commands, 10);
            assert!(
                last.iter()
                    .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
            );
        }

        #[test]
        fn twenty_step_profile_is_at_the_boundary() {
            // de1app and pyDE1 cap a profile at 20 frames (cohort review 02
            // P1-1).
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Max",
                (0..20)
                    .map(|i| step(&format!("s{i}"), Pump::Flow, None))
                    .collect(),
            );
            let started = core.upload_profile(&p, Duration::ZERO).unwrap();
            // 1 header + 20 frames + 0 extensions + 1 tail = 22 writes.
            assert_eq!(started.commands.len(), 22);
        }

        #[test]
        fn a_21_step_profile_is_rejected_and_writes_nothing() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "TwentyOne",
                (0..21)
                    .map(|i| step(&format!("s{i}"), Pump::Pressure, None))
                    .collect(),
            );
            assert!(matches!(
                core.upload_profile(&p, Duration::ZERO),
                Err(AppError::ProfileUpload(
                    de1_domain::DomainError::TooManySteps { count: 21 }
                ))
            ));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn a_bengle_gets_the_v2_frame_encoding() {
            // Report 02 P1-3: de1app / reaprime send HeaderV 2 with U8D1
            // pressure / flow to a Bengle (model >= 128).
            let mut core = CremaCore::new_app_start(1);
            core.de1_machine_model = Some(128);
            let p = profile("Bengle", vec![step("a", Pump::Flow, None)]);
            let out = core.upload_profile(&p, Duration::ZERO).unwrap();
            let Command::WriteCharacteristic { data, .. } = &out.commands[0] else {
                panic!("header first");
            };
            assert_eq!(data.as_slice(), &[2, 1, 1, 0, 120]);
            // The upload still completes on the header + frame acks.
            let done = ack_every_frame(&mut core, &out.commands, 10);
            assert!(
                done.iter()
                    .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
            );
            // A classic DE1 keeps HeaderV 1.
            core.de1_machine_model = Some(3);
            let out = core.upload_profile(&p, Duration::ZERO).unwrap();
            let Command::WriteCharacteristic { data, .. } = &out.commands[0] else {
                panic!("header first");
            };
            assert_eq!(data[0], 1);
        }

        #[test]
        fn the_header_carries_de1app_constant_limits() {
            // de1app binary.tcl sends MinimumPressure 0 / MaximumFlow 6.0 on a
            // classic DE1 whatever the profile says (cohort review 02 P3-2).
            let mut core = CremaCore::new_app_start(1);
            let mut p = profile("Limits", vec![step("a", Pump::Pressure, None)]);
            p.minimum_pressure = 4.0;
            p.maximum_flow = 9.0;
            let out = core.upload_profile(&p, Duration::ZERO).unwrap();
            let Command::WriteCharacteristic { data, .. } = &out.commands[0] else {
                panic!("header first");
            };
            // [HeaderV 1][frames 1][preinfuse 1][MinPressure U8P4 0][MaxFlow U8P4 6.0 = 96]
            assert_eq!(data.as_slice(), &[1, 1, 1, 0, 96]);
        }

        #[test]
        fn empty_profile_returns_no_steps_err() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile("Empty", vec![]);
            let err = core.upload_profile(&p, Duration::ZERO).unwrap_err();
            assert!(matches!(err, AppError::ProfileUpload(_)));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn thirty_three_step_profile_returns_too_many_err() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "TooMany",
                (0..33)
                    .map(|i| step(&format!("s{i}"), Pump::Pressure, None))
                    .collect(),
            );
            assert!(matches!(
                core.upload_profile(&p, Duration::ZERO),
                Err(AppError::ProfileUpload(_))
            ));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn wrong_frame_to_write_byte_fails_with_unexpected_ack() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Two",
                vec![
                    step("a", Pump::Pressure, None),
                    step("b", Pump::Pressure, None),
                ],
            );
            let up = core.upload_profile(&p, Duration::ZERO).unwrap();
            ack_header(&mut core, &up.commands, 5);
            // First expected ack carries FrameToWrite = 0; feed back a 5 instead.
            let mut bogus = [0u8; 8];
            bogus[0] = 5;
            let out = core.on_notification(Source::De1FrameAck, &bogus, 10);
            assert!(out.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::UnexpectedAck {
                        expected: 0,
                        got: 5,
                    }
                }
            )));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn frame_ack_with_no_upload_in_flight_is_dropped() {
            let mut core = CremaCore::new_app_start(1);
            let mut bogus = [0u8; 8];
            bogus[0] = 0;
            let out = core.on_notification(Source::De1FrameAck, &bogus, 10);
            assert!(out.events.is_empty(), "late acks must be ignored");
        }

        #[test]
        fn cancel_mid_upload_emits_aborted() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Two",
                vec![
                    step("a", Pump::Pressure, None),
                    step("b", Pump::Pressure, None),
                ],
            );
            let _ = core.upload_profile(&p, Duration::ZERO).unwrap();
            let out = core.cancel_profile_upload();
            assert!(out.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::Aborted
                }
            )));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn cancel_without_upload_is_a_noop() {
            let mut core = CremaCore::new_app_start(1);
            let out = core.cancel_profile_upload();
            assert!(out.events.is_empty());
            assert!(out.commands.is_empty());
        }

        #[test]
        fn re_entry_aborts_prior_upload_then_starts_anew() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile("First", vec![step("a", Pump::Pressure, None)]);
            let _ = core.upload_profile(&p, Duration::ZERO).unwrap();
            let q = profile("Second", vec![step("a", Pump::Pressure, None)]);
            let out = core.upload_profile(&q, Duration::from_millis(50)).unwrap();
            // First event should be Aborted (for the prior upload), then Started.
            assert!(matches!(
                out.events[0],
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::Aborted
                }
            ));
            assert!(matches!(out.events[1], Event::ProfileUploadStarted { .. }));
            assert!(core.profile_upload_in_progress());
        }

        #[test]
        fn on_tick_after_timeout_fires_ack_timeout() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Two",
                vec![
                    step("a", Pump::Pressure, None),
                    step("b", Pump::Pressure, None),
                ],
            );
            let up = core.upload_profile(&p, Duration::ZERO).unwrap();
            ack_header(&mut core, &up.commands, 0);
            // Tick at 5 seconds (the timeout); no frame acks have arrived.
            let tick = core
                .on_tick(u64::try_from(PROFILE_UPLOAD_ACK_TIMEOUT.as_millis()).unwrap_or(u64::MAX));
            assert!(tick.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::AckTimeout { awaiting: 0 }
                }
            )));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn timeout_resets_on_each_ack() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Two",
                vec![
                    step("a", Pump::Pressure, None),
                    step("b", Pump::Pressure, None),
                ],
            );
            let up = core.upload_profile(&p, Duration::ZERO).unwrap();
            ack_header(&mut core, &up.commands, 0);
            // Ack frame 0 at t=4s (just under the timeout).
            let mut ack0 = [0u8; 8];
            ack0[0] = 0;
            let _ = core.on_notification(Source::De1FrameAck, &ack0, 4_000);
            // Tick at t=8s: still under 5s past the last ack, so NO timeout.
            let tick = core.on_tick(8_000);
            assert!(
                !tick.events.iter().any(|e| matches!(
                    e,
                    Event::ProfileUploadFailed {
                        reason: ProfileUploadFailure::AckTimeout { .. }
                    }
                )),
                "the watchdog resets on each ack"
            );
            assert!(core.profile_upload_in_progress());
        }

        #[test]
        fn reset_mid_upload_clears_state() {
            let mut core = CremaCore::new_app_start(1);
            let p = profile(
                "Two",
                vec![
                    step("a", Pump::Pressure, None),
                    step("b", Pump::Pressure, None),
                ],
            );
            let _ = core.upload_profile(&p, Duration::ZERO).unwrap();
            assert!(core.profile_upload_in_progress());
            core.reset();
            assert!(!core.profile_upload_in_progress());
            // reset() also drops the last-active title.
            assert_eq!(core.active_profile_title(), None);
        }

        /// The TankTempThreshold MMR word written by `commands`, if any.
        fn tank_write(commands: &[Command]) -> Option<u8> {
            commands.iter().find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrWrite,
                    data,
                    ..
                } if data[1..4] == [0x80, 0x38, 0x0C] => Some(data[4]),
                _ => None,
            })
        }

        /// Upload `p`, ack everything, and return the completion's commands.
        fn completion_commands(core: &mut CremaCore, p: &Profile) -> Vec<Command> {
            let up = core.upload_profile(p, Duration::ZERO).unwrap();
            assert_eq!(tank_write(&up.commands), None, "not before the tail ack");
            ack_header(core, &up.commands, 0);
            let mut last = Vec::new();
            for c in &up.commands {
                if let Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileFrame,
                    data,
                    ..
                } = c
                {
                    last = core.on_notification(Source::De1FrameAck, data, 1).commands;
                }
            }
            last
        }

        #[test]
        fn the_tail_ack_writes_the_profiles_tank_temperature() {
            // de1app de1_send_shot_frames / reaprime setProfile write the tank
            // threshold after every upload (cohort review 02 P2-3).
            let mut core = CremaCore::new_app_start(1);
            let mut p = profile("Tank", vec![step("a", Pump::Pressure, None)]);
            p.tank_temperature = 38.0;
            assert_eq!(tank_write(&completion_commands(&mut core, &p)), Some(38));
            // Capped like the user setting (de1app range 0..45).
            p.tank_temperature = 70.0;
            assert_eq!(tank_write(&completion_commands(&mut core, &p)), Some(45));
        }

        #[test]
        fn a_profile_without_a_tank_target_writes_zero_not_a_stale_value() {
            // Cohort review 2026-10-28 #6 #2: the fallback used to be the tank
            // value the connect sweep asserted — the profile active at
            // CONNECT time — so switching from a 45 °C profile to one with no
            // tank target kept heating the tank to 45. de1app writes 0 for
            // every profile without one (`de1_send_shot_frames`).
            let mut core = CremaCore::new_app_start(1);
            core.tank_temp_threshold_c = Some(45); // the sweep, profile A
            let b = profile("NoTank", vec![step("a", Pump::Pressure, None)]);
            assert_eq!(tank_write(&completion_commands(&mut core, &b)), Some(0));
            // What the cold-maintenance restore re-asserts follows the upload.
            assert_eq!(core.tank_temp_threshold_c, Some(0));
            let mut a = profile("Tank", vec![step("a", Pump::Pressure, None)]);
            a.tank_temperature = 38.0;
            assert_eq!(tank_write(&completion_commands(&mut core, &a)), Some(38));
            assert_eq!(core.tank_temp_threshold_c, Some(38));
        }

        /// Whether `out` asks the DE1 for its MachineModel register.
        fn reads_the_model(out: &CoreOutput) -> bool {
            out.commands.iter().any(|c| {
                matches!(c, Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrRequest,
                    data,
                    ..
                } if data[1..4] == [0x80, 0x00, 0x0C])
            })
        }

        fn profile_writes(out: &CoreOutput) -> usize {
            out.commands
                .iter()
                .filter(|c| {
                    matches!(
                        c,
                        Command::WriteCharacteristic {
                            target: WriteTarget::De1ProfileHeader | WriteTarget::De1ProfileFrame,
                            ..
                        }
                    )
                })
                .count()
        }

        /// The MMR write to the Bengle end-of-shot weight register, if any.
        fn end_of_shot_weight_write(commands: &[Command]) -> Option<Vec<u8>> {
            commands.iter().find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrWrite,
                    data,
                    ..
                } if data[1..4] == [0x80, 0x38, 0x64] => Some(data.clone()),
                _ => None,
            })
        }

        #[test]
        fn an_upload_waits_for_the_machine_model_and_goes_out_as_v2_on_a_bengle() {
            // Cohort review 2026-10-28 #2 N3 / #3 P1: the web connect upload
            // ran before the MachineModel reply (and a hollow first connect
            // never read it), so a Bengle got v1 bytes cached as loaded.
            let mut core = CremaCore::new();
            let p = profile("Bengle", vec![step("a", Pump::Pressure, None)]);
            let parked = core
                .upload_profile(&p, Duration::from_millis(1_000))
                .unwrap();
            assert_eq!(profile_writes(&parked), 0, "nothing goes out on a guess");
            assert!(
                reads_the_model(&parked),
                "the core asks for the model itself"
            );
            assert!(parked.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadWaitingForModel { title } if title == "Bengle"
            )));
            assert!(core.profile_upload_in_progress());

            let released =
                core.on_notification(Source::De1MmrRead, &machine_model_packet(128), 1_200);
            let header = released
                .commands
                .iter()
                .find_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileHeader,
                        data,
                        ..
                    } => Some(data.clone()),
                    _ => None,
                })
                .expect("the reply starts the upload");
            // de1app `binary.tcl:1185-1191` / reaprime: HeaderV 2, MaximumFlow
            // U8D1(12.0) = 120.
            assert_eq!(header, vec![2, 1, 1, 0, 120]);
            assert!(
                released
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::ProfileUploadStarted { .. }))
            );

            // On completion a v2 upload clears MMR 0x803864 (de1app
            // `set_end_of_shot_weight 0`: `04 80 38 64` + 0 as a LE long).
            ack_header(&mut core, &released.commands, 1_300);
            let mut last = Vec::new();
            for c in &released.commands {
                if let Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileFrame,
                    data,
                    ..
                } = c
                {
                    last = core
                        .on_notification(Source::De1FrameAck, data, 1_400)
                        .commands;
                }
            }
            let mut expected = vec![0x04, 0x80, 0x38, 0x64, 0, 0, 0, 0];
            expected.resize(de1_protocol::MMR_PACKET_LEN, 0);
            assert_eq!(end_of_shot_weight_write(&last), Some(expected));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn a_bengle_model_reply_clears_the_end_of_shot_weight_without_an_upload() {
            // Round-2 verification V1 P3-4: with the upload skipped on a
            // fingerprint match, the register was never written, so a target
            // another app persisted could still end a Crema shot.
            let mut core = CremaCore::new();
            let out = core.on_notification(Source::De1MmrRead, &machine_model_packet(128), 10);
            let mut expected = vec![0x04, 0x80, 0x38, 0x64, 0, 0, 0, 0];
            expected.resize(de1_protocol::MMR_PACKET_LEN, 0);
            assert_eq!(end_of_shot_weight_write(&out.commands), Some(expected));
            // A classic DE1 has no such register.
            let mut classic = CremaCore::new();
            let out = classic.on_notification(Source::De1MmrRead, &machine_model_packet(1), 10);
            assert_eq!(end_of_shot_weight_write(&out.commands), None);
            // Not while a firmware flash holds the link.
            let mut flashing = CremaCore::new();
            flashing.firmware_lock_override = true;
            let out = flashing.on_notification(Source::De1MmrRead, &machine_model_packet(128), 10);
            assert_eq!(end_of_shot_weight_write(&out.commands), None);
        }

        #[test]
        fn a_clear_refused_during_a_flash_goes_out_once_the_lock_lets_go() {
            // Round-3 clean check C3 #1: the model reply lands while a flash
            // still holds the link (reconnect during its power-cycle wait), and
            // a fingerprint match then skips the upload whose tail ack is the
            // only other clear. The refused clear must not be lost.
            let mut expected = vec![0x04, 0x80, 0x38, 0x64, 0, 0, 0, 0];
            expected.resize(de1_protocol::MMR_PACKET_LEN, 0);
            let mut core = CremaCore::new();
            core.firmware_lock_override = true;
            let out = core.on_notification(Source::De1MmrRead, &machine_model_packet(128), 10);
            assert_eq!(end_of_shot_weight_write(&out.commands), None);
            let out = core.on_tick(1_000);
            assert_eq!(
                end_of_shot_weight_write(&out.commands),
                None,
                "still locked"
            );
            core.firmware_lock_override = false;
            let out = core.on_tick(2_000);
            assert_eq!(end_of_shot_weight_write(&out.commands), Some(expected));
            let out = core.on_tick(3_000);
            assert_eq!(end_of_shot_weight_write(&out.commands), None, "once");
            // A classic DE1 never queues one.
            let mut classic = CremaCore::new();
            classic.firmware_lock_override = true;
            let _ = classic.on_notification(Source::De1MmrRead, &machine_model_packet(1), 10);
            classic.firmware_lock_override = false;
            assert_eq!(
                end_of_shot_weight_write(&classic.on_tick(1_000).commands),
                None
            );
        }

        #[test]
        fn a_classic_upload_never_writes_the_end_of_shot_weight() {
            let mut core = CremaCore::new_app_start(3);
            let p = profile("Classic", vec![step("a", Pump::Pressure, None)]);
            let done = completion_commands(&mut core, &p);
            assert_eq!(end_of_shot_weight_write(&done), None);
            assert_eq!(tank_write(&done), Some(0));
        }

        #[test]
        fn a_waiting_upload_rereads_the_model_once_then_fails() {
            let mut core = CremaCore::new();
            let p = profile("Wait", vec![step("a", Pump::Pressure, None)]);
            let _ = core
                .upload_profile(&p, Duration::from_millis(1_000))
                .unwrap();
            assert!(!reads_the_model(&core.on_tick(2_000)));
            assert!(reads_the_model(&core.on_tick(4_000)), "repeat after 3 s");
            assert!(!reads_the_model(&core.on_tick(5_000)), "only once");
            let out = core.on_tick(11_000);
            assert!(out.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::MachineModelUnknown
                }
            )));
            assert!(!core.profile_upload_in_progress());
            assert_eq!(profile_writes(&out), 0);
        }

        #[test]
        fn a_new_upload_supersedes_a_waiting_one() {
            let mut core = CremaCore::new();
            let a = profile("A", vec![step("a", Pump::Pressure, None)]);
            let b = profile("B", vec![step("b", Pump::Pressure, None)]);
            let _ = core.upload_profile(&a, Duration::ZERO).unwrap();
            let out = core.upload_profile(&b, Duration::ZERO).unwrap();
            assert!(out.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::Aborted
                }
            )));
            let released = core.on_notification(Source::De1MmrRead, &machine_model_packet(1), 10);
            assert!(
                released.events.iter().any(
                    |e| matches!(e, Event::ProfileUploadStarted { title, .. } if title == "B")
                )
            );
        }

        #[test]
        fn a_failed_profile_write_fails_the_upload_at_once() {
            // Cohort review 2026-10-28 #2 N2 / #6 #3: the shell reports a
            // write that never reached the DE1 and stops the rest of the
            // batch, so the core fails now instead of on the next stale ack.
            let mut core = CremaCore::new_app_start(1);
            let _ = core.on_notification(Source::De1State, &[2, 0], 0); // Idle
            let up = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            let id = up.started_upload_id();
            let out = core.profile_write_failed(100, id);
            assert!(out.events.iter().any(|e| matches!(
                e,
                Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::WriteFailed
                }
            )));
            assert!(
                core.profile_write_failed(200, id).events.is_empty(),
                "nothing left to fail"
            );
        }

        #[test]
        fn a_late_write_failure_for_a_superseded_upload_leaves_the_newer_one_running() {
            // Round-2 verification V3 #1: Android reported a failed write from
            // the batch coroutine with no upload identity, so a report about
            // upload N that landed after a shot start began upload N+1 failed
            // N+1 and refused the shot.
            let mut core = CremaCore::new_app_start(1);
            let _ = core.on_notification(Source::De1State, &[2, 0], 0); // Idle
            let n = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            let n_plus_1 = core
                .upload_profile(&two_step(), Duration::from_millis(50))
                .unwrap();
            let (old, new) = (n.started_upload_id(), n_plus_1.started_upload_id());
            assert_ne!(old, new);
            let late = core.profile_write_failed(100, old);
            assert!(late.events.is_empty(), "the report is about another upload");
            assert!(core.profile_upload_in_progress());
            // N+1 still completes.
            let done = ack_every_frame(&mut core, &n_plus_1.commands, 10);
            assert!(
                done.iter()
                    .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
            );
        }

        #[test]
        fn a_superseded_uploads_late_acks_never_reach_the_newer_one() {
            // Round-2 verification V1 P3-1, ack variant: on Android an old
            // upload's write can finish after a shot start armed the next
            // upload but before the shell's generation moved on. Its header
            // ack (same step count) used to count as the new header, its frame
            // acks as the new frames.
            let mut core = CremaCore::new_app_start(1);
            let a = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            let b = core
                .upload_profile(&two_step(), Duration::from_millis(10))
                .unwrap();
            let (a_id, b_id) = (a.started_upload_id(), b.started_upload_id());
            let header = |out: &CoreOutput| {
                out.commands
                    .iter()
                    .find_map(|c| match c {
                        Command::WriteCharacteristic {
                            target: WriteTarget::De1ProfileHeader,
                            data,
                            ..
                        } => Some(data.clone()),
                        _ => None,
                    })
                    .unwrap()
            };
            let frames = |out: &CoreOutput| -> Vec<Vec<u8>> {
                out.commands
                    .iter()
                    .filter_map(|c| match c {
                        Command::WriteCharacteristic {
                            target: WriteTarget::De1ProfileFrame,
                            data,
                            ..
                        } => Some(data.clone()),
                        _ => None,
                    })
                    .collect()
            };
            assert_eq!(header(&a), header(&b), "same step count: identical headers");
            // A's late header and first frame acks: ignored, B untouched.
            assert!(
                core.on_profile_write_ack(Source::De1HeaderAck, &header(&a), 20, a_id)
                    .events
                    .is_empty()
            );
            assert!(
                core.on_profile_write_ack(Source::De1FrameAck, &frames(&a)[0], 21, a_id)
                    .events
                    .is_empty()
            );
            assert!(core.profile_upload_in_progress());
            // B's own acks complete B.
            let _ = core.on_profile_write_ack(Source::De1HeaderAck, &header(&b), 30, b_id);
            let mut last = Vec::new();
            for f in frames(&b) {
                last = core
                    .on_profile_write_ack(Source::De1FrameAck, &f, 31, b_id)
                    .events;
            }
            assert!(
                last.iter()
                    .any(|e| matches!(e, Event::ProfileUploadCompleted { .. }))
            );
            // Only ack sources are accepted.
            assert!(
                core.on_profile_write_ack(Source::De1State, &[2, 0], 40, b_id)
                    .events
                    .is_empty()
            );
        }

        #[test]
        fn upload_ids_stay_unique_across_a_reset() {
            // A report about an upload from before a reconnect must not match
            // the first upload after it.
            let mut core = CremaCore::new_app_start(1);
            let before = core
                .upload_profile(&two_step(), Duration::ZERO)
                .unwrap()
                .started_upload_id();
            core.reset();
            core.de1_machine_model = Some(1);
            let after = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            assert_ne!(before, after.started_upload_id());
            assert!(core.profile_write_failed(10, before).events.is_empty());
            assert!(core.profile_upload_in_progress());
        }

        fn two_step() -> Profile {
            profile(
                "Two",
                vec![
                    step("a", Pump::Pressure, None),
                    step("b", Pump::Pressure, None),
                ],
            )
        }

        #[test]
        fn a_frame_ack_before_the_header_ack_fails_the_upload() {
            // Cohort review 02 P0-2: a failed header write must fail the
            // upload; the DE1 would otherwise run the new frames under the
            // previous profile's frame count.
            let mut core = CremaCore::new_app_start(1);
            let up = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            let first_frame = up
                .commands
                .iter()
                .find_map(|c| match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } => Some(data.clone()),
                    _ => None,
                })
                .unwrap();
            let out = core.on_notification(Source::De1FrameAck, &first_frame, 10);
            assert!(out.events.contains(&Event::ProfileUploadFailed {
                reason: ProfileUploadFailure::HeaderNotAcked
            }));
            assert!(!core.profile_upload_in_progress());
        }

        #[test]
        fn a_missing_header_ack_times_out_as_header_not_acked() {
            let mut core = CremaCore::new_app_start(1);
            let _ = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            let tick = core
                .on_tick(u64::try_from(PROFILE_UPLOAD_ACK_TIMEOUT.as_millis()).unwrap_or(u64::MAX));
            assert!(tick.events.contains(&Event::ProfileUploadFailed {
                reason: ProfileUploadFailure::HeaderNotAcked
            }));
        }

        #[test]
        fn a_header_ack_for_other_bytes_is_ignored() {
            // A superseded upload's late header write must not stand in for
            // this upload's header.
            let mut core = CremaCore::new_app_start(1);
            let up = core.upload_profile(&two_step(), Duration::ZERO).unwrap();
            let out = core.on_notification(Source::De1HeaderAck, &[1, 7, 0, 0, 0x60], 1);
            assert!(out.events.is_empty());
            // Still waiting on the real header: a frame ack fails the upload.
            let events = ack_every_frame_without_header(&mut core, &up.commands);
            assert!(events.contains(&Event::ProfileUploadFailed {
                reason: ProfileUploadFailure::HeaderNotAcked
            }));
        }

        fn ack_every_frame_without_header(
            core: &mut CremaCore,
            commands: &[Command],
        ) -> Vec<Event> {
            let mut events = Vec::new();
            for c in commands {
                if let Command::WriteCharacteristic {
                    target: WriteTarget::De1ProfileFrame,
                    data,
                    ..
                } = c
                {
                    events.extend(core.on_notification(Source::De1FrameAck, data, 2).events);
                }
            }
            events
        }

        /// The profile sync (AC-F7.*): the shell sets the desired profile;
        /// the core uploads it on every connect, on a change, with retries,
        /// never while busy and never on a mirror.
        mod sync {
            use super::*;
            use de1_domain::{ConnectSweepSettings, CremaProfile, CupChanges};

            fn library(title: &str) -> CremaProfile {
                let mut wire = two_step();
                wire.title = title.to_owned();
                de1_domain::from_wire(&wire)
            }

            fn qc(brew_temp: f32) -> CupChanges {
                CupChanges {
                    brew_temp: Some(brew_temp),
                    ..CupChanges::default()
                }
            }

            fn idle(core: &mut CremaCore, now_ms: u64) -> CoreOutput {
                core.on_notification(Source::De1State, &[2, 0], now_ms)
            }

            fn sweep(core: &mut CremaCore, now_ms: u64) -> CoreOutput {
                core.connect_sweep(&ConnectSweepSettings::default(), now_ms)
            }

            fn desire(
                core: &mut CremaCore,
                p: &CremaProfile,
                qc: &CupChanges,
                now_ms: u64,
            ) -> CoreOutput {
                // Settled at once: these tests are about the sync, not the
                // dial's settle (`profile_sync::tests` cover that).
                core.set_desired_profile_settling(Some(p), qc, Duration::from_millis(now_ms), false)
            }

            fn uploads(out: &CoreOutput) -> usize {
                out.events
                    .iter()
                    .filter(|e| matches!(e, Event::ProfileUploadStarted { .. }))
                    .count()
            }

            fn holds(events: &[Event]) -> Option<String> {
                events.iter().find_map(|e| match e {
                    Event::ProfileSyncHolds { fingerprint } => Some(fingerprint.clone()),
                    _ => None,
                })
            }

            fn warnings(events: &[Event]) -> Vec<bool> {
                events
                    .iter()
                    .filter_map(|e| match e {
                        Event::ProfileSyncWarning { active } => Some(*active),
                        _ => None,
                    })
                    .collect()
            }

            fn fingerprint(p: &CremaProfile, qc: &CupChanges) -> String {
                de1_domain::effective_profile_fingerprint(p, qc).unwrap()
            }

            /// An idle, model-known core whose connection has not settled.
            fn connected() -> CremaCore {
                let mut core = CremaCore::new_app_start(1);
                let _ = idle(&mut core, 0);
                core
            }

            /// The dial's settle, moved into the core (`DESIGN.md` §3.10):
            /// three steps 100 ms apart upload once, the last one, 500 ms
            /// after the last change. A `WakeAt` asks for that tick, so the
            /// shells need no timer.
            #[test]
            fn a_run_of_dial_steps_uploads_once_after_the_settle() {
                let p = library("Daily");
                let mut core = connected();
                let first = sweep(&mut core, 10);
                assert_eq!(uploads(&first), 0, "nothing desired yet");
                let mut early = 0;
                let mut wake = None;
                for (i, temp) in [92.0, 93.0, 94.0].into_iter().enumerate() {
                    let out = core.set_desired_profile(
                        Some(&p),
                        &qc(temp),
                        Duration::from_millis(1_000 + 100 * i as u64),
                    );
                    early += uploads(&out);
                    wake = out
                        .events
                        .iter()
                        .find_map(|e| match e {
                            Event::WakeAt { at_ms } => Some(*at_ms),
                            _ => None,
                        })
                        .or(wake);
                }
                assert_eq!(early, 0, "nothing while the dial moves");
                assert_eq!(wake, Some(1_700.0), "a tick at the last change + 500 ms");
                assert_eq!(uploads(&core.on_tick(1_650)), 0, "not before the settle");
                let settled = core.on_tick(1_700);
                assert_eq!(uploads(&settled), 1, "one upload when it rests");
                let done = ack_every_frame(&mut core, &settled.commands, 1_800);
                assert_eq!(
                    holds(&done),
                    Some(fingerprint(&p, &qc(94.0))),
                    "the last step"
                );
            }

            /// The dose and the yield are the app's: a change of either, alone
            /// or while the upload runs, writes nothing the DE1 doesn't hold.
            #[test]
            fn a_dose_or_yield_change_uploads_nothing() {
                let p = library("Daily");
                let cup = |dose, yield_g| CupChanges {
                    dose: Some(dose),
                    yield_g: Some(yield_g),
                    ..CupChanges::default()
                };
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 10);
                let first = sweep(&mut core, 20);
                assert_eq!(uploads(&first), 1);
                // The saved dose arrives while the connect's upload runs.
                let during = desire(&mut core, &p, &cup(19.5, 55.0), 30);
                assert_eq!(uploads(&during), 0);
                let done = ack_every_frame(&mut core, &first.commands, 1);
                assert!(
                    !done
                        .iter()
                        .any(|e| matches!(e, Event::ProfileUploadStarted { .. })),
                    "no second upload"
                );
                assert!(done.contains(&Event::ProfileSyncHolds {
                    fingerprint: fingerprint(&p, &cup(19.5, 55.0))
                }));
                assert!(core.profile_sync_status().holds_desired());

                let later = desire(&mut core, &p, &cup(20.0, 50.0), 5_000);
                assert_eq!(uploads(&later), 0);
                assert!(core.profile_sync_status().holds_desired());

                // A temperature is the DE1's.
                let warmer = desire(&mut core, &p, &qc(94.0), 6_000);
                assert_eq!(uploads(&warmer), 1);
            }

            /// A start tapped while the connect's upload runs, with another
            /// dose, goes on when that lands. One waiting for anything else
            /// (here a wake on its way) uploads as ever: a late tick must
            /// not start a shot whose wait is over.
            #[test]
            fn a_waiting_start_goes_on_only_when_an_upload_lands() {
                let p = library("Daily");
                let dose = |g| CupChanges {
                    dose: Some(g),
                    ..CupChanges::default()
                };
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 10);
                let first = sweep(&mut core, 20);
                let start = core.start_shot(&p, &dose(19.5), Duration::from_millis(30));
                assert!(start.accepted);
                let done = ack_every_frame(&mut core, &first.commands, 40);
                assert!(done.contains(&Event::ProfileSyncHolds {
                    fingerprint: fingerprint(&p, &dose(19.5))
                }));
                assert!(!core.start_awaits_sync(), "past its wait");

                // Landed after the start's own time was up: the tick ends it.
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 10);
                let first = sweep(&mut core, 20);
                assert!(
                    core.start_shot(&p, &dose(19.5), Duration::from_millis(30))
                        .accepted
                );
                ack_header(&mut core, &first.commands, 15_100);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                assert!(core.profile_sync_status().holds_desired());
                let late = core.on_tick(16_000);
                assert!(!core.shot_starting(), "its wait is over");
                assert!(late.state_requests().is_empty(), "{late:?}");

                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 10);
                let first = sweep(&mut core, 20);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                let _ = core.on_notification(Source::De1State, &[0, 0], 3_000);
                let _ = core.idle_sleep(
                    de1_domain::idle_sleep::IdleSleepInput::Link { ready: true },
                    3_000,
                );
                let woken = core.request_wake().out;
                assert_eq!(woken.state_requests(), [2]);
                let start = core.start_shot(&p, &dose(19.5), Duration::from_millis(3_100));
                assert!(start.accepted && core.start_awaits_sync());
                let late = core.on_tick(60_000);
                assert!(!core.shot_starting(), "its wait is over");
                assert!(late.state_requests().is_empty(), "{late:?}");
            }

            /// A settings sweep that writes another tank threshold: the
            /// profile's goes back with the next change.
            #[test]
            fn another_tank_threshold_uploads_again() {
                let p = library("Daily");
                let dose = CupChanges {
                    dose: Some(19.5),
                    ..CupChanges::default()
                };
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 10);
                let first = sweep(&mut core, 20);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                let again = core.connect_sweep(
                    &ConnectSweepSettings {
                        tank_temp_c: 33.0,
                        ..ConnectSweepSettings::default()
                    },
                    1_000,
                );
                assert_eq!(uploads(&again), 0);
                assert_eq!(uploads(&desire(&mut core, &p, &dose, 2_000)), 1);
            }

            /// Only what is known to be on the DE1 counts: after a failed
            /// upload or on a new connection a changed dose uploads.
            #[test]
            fn a_dose_change_uploads_when_the_de1_may_hold_something_else() {
                let p = library("Daily");
                let dose = |g| CupChanges {
                    dose: Some(g),
                    ..CupChanges::default()
                };
                let mut core = connected();
                let _ = desire(&mut core, &p, &dose(18.0), 10);
                let first = sweep(&mut core, 20);
                let _ = ack_every_frame(&mut core, &first.commands, 1);

                let other = desire(&mut core, &p, &qc(94.0), 1_000);
                assert_eq!(uploads(&other), 1);
                let _ = core.cancel_profile_upload();
                let back = desire(&mut core, &p, &dose(19.0), 1_100);
                assert_eq!(uploads(&back), 1, "the failed one may have left frames");
                let _ = ack_every_frame(&mut core, &back.commands, 1);

                let _ = core.de1_link_lost();
                let _ = idle(&mut core, 2_000);
                let _ = desire(&mut core, &p, &dose(20.0), 2_010);
                assert_eq!(uploads(&sweep(&mut core, 2_020)), 1, "a new connection");
            }

            /// Pushing the same profile again doesn't restart the settle.
            #[test]
            fn an_unchanged_desired_profile_keeps_its_deadline() {
                let p = library("Daily");
                let mut core = connected();
                let _ = sweep(&mut core, 10);
                let _ = core.set_desired_profile(Some(&p), &qc(93.0), Duration::from_millis(1_000));
                let _ = core.set_desired_profile(Some(&p), &qc(93.0), Duration::from_millis(1_400));
                assert_eq!(uploads(&core.on_tick(1_500)), 1);
            }

            /// A shot start doesn't wait for the settle: its profile uploads
            /// at once.
            #[test]
            fn a_start_uploads_without_the_settle() {
                let p = library("Daily");
                let mut core = connected();
                let _ = sweep(&mut core, 10);
                let start = core.start_shot(&p, &qc(93.0), Duration::from_millis(1_000));
                assert!(start.accepted);
                assert_eq!(uploads(&start.output), 1);
            }

            /// AC-F7.1: the desired profile goes out after the connect sweep
            /// of every connection — a reconnect after a drop or a teardown
            /// uploads again, whatever the last connection pushed.
            #[test]
            fn f7_1_uploads_on_every_connect_and_reconnect() {
                let p = library("Daily");
                let mut core = connected();
                let early = desire(&mut core, &p, &CupChanges::default(), 10);
                assert_eq!(uploads(&early), 0, "not before the connection settles");
                let first = sweep(&mut core, 20);
                assert_eq!(uploads(&first), 1, "after the connect sweep");
                let done = ack_every_frame(&mut core, &first.commands, 1);
                assert_eq!(holds(&done), Some(fingerprint(&p, &CupChanges::default())));
                assert!(core.profile_sync_status().holds_desired());

                // A link drop, then the reconnect's sweep: uploads again.
                let _ = core.de1_link_lost();
                assert!(!core.profile_sync_status().holds_desired());
                let _ = idle(&mut core, 30);
                let again = sweep(&mut core, 40);
                assert_eq!(uploads(&again), 1, "a reconnect re-sends");
                let _ = ack_every_frame(&mut core, &again.commands, 1);

                // A teardown (the shells' disconnect) keeps the desired profile;
                // the next connection uploads it.
                let _ = core.reset();
                core.de1_machine_model = Some(1);
                let _ = idle(&mut core, 50);
                let after_reset = sweep(&mut core, 60);
                assert_eq!(uploads(&after_reset), 1, "a new connection re-sends");
            }

            /// Ack an upload's header and frames; the last ack's output
            /// (the one carrying the completion).
            fn land(core: &mut CremaCore, commands: &[Command], now_ms: u64) -> CoreOutput {
                ack_header(core, commands, now_ms);
                let mut last = CoreOutput::default();
                for c in commands {
                    if let Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } = c
                    {
                        last = core.on_notification(Source::De1FrameAck, data, now_ms);
                    }
                }
                last
            }

            /// The machine's steam / hot-water packet: a set flag bit, its own
            /// timeout and espresso volume, group 88 °C.
            fn machine_packet(core: &mut CremaCore) {
                let machine = ShotSettings {
                    steam_flags: 0x40,
                    hot_water_timeout_s: 45.0,
                    espresso_volume_ml: 220.0,
                    group_temp_c: 88.0,
                    ..ShotSettings::default()
                };
                let _ = core.on_notification(Source::De1ShotSettings, &machine.encode(), 0);
            }

            fn steam_packets(out: &CoreOutput) -> Vec<ShotSettings> {
                out.commands
                    .iter()
                    .filter_map(|c| match c {
                        Command::WriteCharacteristic {
                            target:
                                WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                            data,
                            ..
                        } => ShotSettings::decode(data).ok(),
                        _ => None,
                    })
                    .collect()
            }

            /// AC-F5.3: the steam / hot-water packet's group target is the
            /// effective profile's temperature (de1app / Decenza send the
            /// profile's temperature), the Quick Controls shift included; the
            /// other fields stay the machine's.
            #[test]
            fn f5_3_the_steam_packet_carries_the_effective_profile_temperature() {
                let p = library("Daily");
                let mut core = connected();
                settle(&mut core);
                machine_packet(&mut core);
                let _ = desire(&mut core, &p, &qc(95.0), 10);
                let targets = SteamHotWaterTargets {
                    steam_temp_c: 150.0,
                    steam_timeout_s: 60.0,
                    hot_water_temp_c: 80.0,
                    hot_water: volume_dose(150.0),
                };
                let w = &steam_packets(&core.set_steam_hotwater_targets(&targets))[0];
                assert_eq!(w.group_temp_c, 95.0);
                assert_eq!(w.steam_flags, 0x40);
                assert_eq!(w.espresso_volume_ml, 220.0);
                // The connect sweep sends the same group target.
                let w = &steam_packets(&sweep(&mut core, 20))[0];
                assert_eq!(w.group_temp_c, 95.0);
                // No desired profile: the machine's group target stays.
                let mut core = connected();
                settle(&mut core);
                machine_packet(&mut core);
                let w = &steam_packets(&core.set_steam_hotwater_targets(&targets))[0];
                assert_eq!(w.group_temp_c, 88.0);
            }

            /// AC-F5.3 with the packet sync: a profile change rewrites the
            /// group target once, and never while water flows — a change made
            /// during a shot goes out at the next non-flow state.
            #[test]
            fn f5_3_a_profile_change_rewrites_the_group_target_when_not_busy() {
                let p = library("Daily");
                let mut core = connected();
                machine_packet(&mut core);
                let _ = desire(&mut core, &p, &CupChanges::default(), 10);
                let first = sweep(&mut core, 20);
                assert_eq!(steam_packets(&first)[0].group_temp_c, 92.0);
                let _ = land(&mut core, &first.commands, 30);

                // Idle: the change goes out at once, before the upload.
                let change = desire(&mut core, &p, &qc(94.0), 40);
                let w = steam_packets(&change);
                assert_eq!(w.len(), 1);
                assert_eq!(w[0].group_temp_c, 94.0);
                assert_eq!(w[0].steam_flags, 0x40);
                let _ = land(&mut core, &change.commands, 50);
                // The same profile again: nothing to write.
                assert!(steam_packets(&desire(&mut core, &p, &qc(94.0), 60)).is_empty());

                // During a shot: held until the machine is Idle again.
                let _ = core.on_notification(Source::De1State, &[4, 1], 70);
                let busy = desire(&mut core, &p, &qc(95.0), 80);
                assert!(steam_packets(&busy).is_empty(), "never mid-shot");
                assert!(steam_packets(&core.on_tick(1_000)).is_empty());
                let idle_again = idle(&mut core, 2_000);
                let w = steam_packets(&idle_again);
                assert_eq!(w.len(), 1);
                assert_eq!(w[0].group_temp_c, 95.0);
            }

            /// AC-F7.2: within one connection an unchanged profile is never
            /// sent twice — not for a repeat of the same desired profile, a
            /// second sweep, ticks, or state changes.
            #[test]
            fn f7_2_no_duplicate_upload_within_a_connection() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &qc(93.0), 0);
                let first = sweep(&mut core, 10);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                let mut later = 0;
                later += uploads(&desire(&mut core, &p, &qc(93.0), 100));
                later += uploads(&sweep(&mut core, 200));
                later += uploads(&core.on_tick(40_000));
                later += uploads(&core.on_notification(Source::De1State, &[0, 0], 41_000));
                later += uploads(&idle(&mut core, 42_000));
                assert_eq!(later, 0, "nothing new to send");
                // A real change goes out.
                assert_eq!(uploads(&desire(&mut core, &p, &qc(94.0), 43_000)), 1);
            }

            /// A change while an upload runs waits for it; the latest desired
            /// profile goes out when it finishes (reaprime coalescing).
            #[test]
            fn a_change_while_uploading_waits_and_sends_the_latest() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &qc(92.0), 0);
                let first = sweep(&mut core, 10);
                assert_eq!(uploads(&first), 1);
                assert_eq!(uploads(&desire(&mut core, &p, &qc(93.0), 20)), 0);
                assert_eq!(uploads(&desire(&mut core, &p, &qc(94.0), 30)), 0);
                let done = ack_every_frame(&mut core, &first.commands, 1);
                assert_eq!(holds(&done), Some(fingerprint(&p, &qc(92.0))));
                let next = done
                    .iter()
                    .filter(|e| matches!(e, Event::ProfileUploadStarted { .. }))
                    .count();
                assert_eq!(next, 1, "the latest one follows at once");
                assert_eq!(
                    core.profile_sync_status().desired,
                    Some(fingerprint(&p, &qc(94.0)))
                );
            }

            /// AC-F7.3: an upload from an older connection generation does
            /// not count for the new one. A drop fails the upload it cut short
            /// at once (its late acks are ignored) without a sync warning, and
            /// the reconnect uploads as soon as the machine reports a state —
            /// not after the old upload's ack timeout.
            #[test]
            fn f7_3_a_drop_fails_the_running_upload_and_the_reconnect_sends_at_once() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let first = sweep(&mut core, 10);
                assert_eq!(uploads(&first), 1);
                // The link drops mid-upload (no teardown).
                let lost = core.de1_link_lost();
                assert!(
                    lost.events.iter().any(|e| matches!(
                        e,
                        Event::ProfileUploadFailed {
                            reason: ProfileUploadFailure::Aborted
                        }
                    )),
                    "the cut-short upload fails at once: {:?}",
                    lost.events
                );
                assert!(!core.profile_upload_in_progress());
                assert_eq!(
                    warnings(&lost.events),
                    Vec::<bool>::new(),
                    "no sync warning"
                );
                assert!(!core.profile_sync_status().retrying);
                // Its late acks count for nothing.
                let late = ack_every_frame(&mut core, &first.commands, 1);
                assert!(
                    !late
                        .iter()
                        .any(|e| matches!(e, Event::ProfileUploadCompleted { .. })),
                    "the dropped upload never completes"
                );
                assert_eq!(holds(&late), None);
                assert_eq!(core.profile_sync_status().last_pushed, None);
                // The reconnect: the sweep runs before the first state, which
                // repeats the Idle from before the drop — the upload goes out on
                // that state, well inside the old upload's ack timeout.
                assert_eq!(uploads(&sweep(&mut core, 20)), 0, "state not known yet");
                assert_eq!(uploads(&idle(&mut core, 30)), 1, "uploads at once");
            }

            /// A state from before a drop is not trusted: after the reconnect
            /// the sync waits for this connection's first state, and a machine
            /// that came back busy defers the upload until it is idle.
            #[test]
            fn a_reconnect_waits_for_a_fresh_state_before_uploading() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let first = sweep(&mut core, 10);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                let _ = core.de1_link_lost();
                // Reconnected; the last state on record is Idle, but it is the
                // old connection's.
                assert_eq!(uploads(&sweep(&mut core, 20)), 0);
                assert_eq!(uploads(&core.on_tick(25)), 0);
                // The machine came back pulling a shot (started at the group).
                let busy = core.on_notification(Source::De1State, &[4, 0], 30);
                assert_eq!(uploads(&busy), 0, "not during a shot");
                assert_eq!(uploads(&idle(&mut core, 40)), 1, "once idle");
            }

            /// AC-F7.4: a failed upload is retried after 3 s, 10 s, 30 s, then
            /// every 30 s, with one warning for the streak, cleared by success.
            #[test]
            fn f7_4_failed_uploads_retry_after_3_10_30_then_30_s() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let mut out = sweep(&mut core, 0);
                let mut started_at = 0u64;
                let mut warned = Vec::new();
                for expected in [3_000u64, 10_000, 30_000, 30_000] {
                    assert_eq!(uploads(&out), 1);
                    // No ack: the ack watchdog fails it.
                    let failed_at = started_at + 5_000;
                    let fail = core.on_tick(failed_at);
                    assert!(
                        fail.events
                            .iter()
                            .any(|e| matches!(e, Event::ProfileUploadFailed { .. }))
                    );
                    warned.extend(warnings(&fail.events));
                    assert_eq!(uploads(&fail), 0, "not at once");
                    assert!(core.profile_sync_status().retrying);
                    assert_eq!(
                        uploads(&core.on_tick(failed_at + expected - 1)),
                        0,
                        "not before {expected} ms"
                    );
                    started_at = failed_at + expected;
                    out = core.on_tick(started_at);
                }
                assert_eq!(warned, vec![true], "one warning for the streak");
                // The next attempt lands: the warning clears.
                let done = ack_every_frame(&mut core, &out.commands, started_at + 1);
                assert_eq!(warnings(&done), vec![false]);
                assert!(core.profile_sync_status().holds_desired());
            }

            /// AC-F7.5: nothing is uploaded while the machine is busy; the
            /// upload goes out once it is idle.
            #[test]
            fn f7_5_deferred_while_busy() {
                let p = library("Daily");
                let mut core = CremaCore::new_app_start(1);
                let _ = core.on_notification(Source::De1State, &[4, 5], 0); // Espresso
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                assert_eq!(uploads(&sweep(&mut core, 10)), 0, "mid-shot");
                assert_eq!(uploads(&desire(&mut core, &p, &qc(94.0), 20)), 0);
                assert_eq!(uploads(&core.on_tick(30_000)), 0);
                let _ = core.on_notification(Source::De1State, &[5, 0], 31_000); // Steam
                assert_eq!(uploads(&core.on_tick(32_000)), 0, "steaming");
                assert_eq!(uploads(&idle(&mut core, 40_000)), 1, "once idle");
                // Unknown state (a fresh connection before the seed read): wait.
                let mut fresh = CremaCore::new_app_start(1);
                let _ = desire(&mut fresh, &p, &CupChanges::default(), 0);
                assert_eq!(uploads(&sweep(&mut fresh, 10)), 0, "state not known yet");
                assert_eq!(uploads(&idle(&mut fresh, 20)), 1);
            }

            /// AC-F7.7: a read-only mirror core (a remote) never uploads.
            #[test]
            fn f7_7_a_read_only_mirror_never_uploads() {
                let p = library("Daily");
                let mut core = connected();
                core.set_read_only(true);
                let mut outs = vec![desire(&mut core, &p, &CupChanges::default(), 0)];
                outs.push(sweep(&mut core, 10));
                outs.push(idle(&mut core, 20));
                outs.push(desire(&mut core, &p, &qc(95.0), 30));
                outs.push(core.on_tick(60_000));
                for out in &outs {
                    assert_eq!(uploads(out), 0);
                    assert!(out.commands.is_empty());
                }
                assert!(!core.profile_sync_status().uploading);
            }

            /// A settings re-sweep while the DE1 is down (a restored backup)
            /// must not settle the link: the real reconnect's sweep still
            /// uploads (hot-water review finding on #228).
            #[test]
            fn a_restore_while_the_de1_is_down_does_not_skip_the_reconnect_upload() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let first = sweep(&mut core, 10);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                assert!(core.profile_sync_status().holds_desired());

                // The link drops; a backup restore re-sends the settings.
                let _ = core.de1_link_lost();
                let restore = core.reapply_machine_settings(&ConnectSweepSettings::default(), 20);
                assert_eq!(uploads(&restore), 0, "nothing goes to a DE1 that is down");
                assert!(
                    !restore.commands.is_empty(),
                    "the settings writes themselves"
                );
                assert_eq!(uploads(&core.on_tick(30_000)), 0);

                // The real reconnect: the on-ready sweep uploads.
                let _ = idle(&mut core, 40_000);
                let again = sweep(&mut core, 40_010);
                assert_eq!(uploads(&again), 1, "the reconnect uploads");
            }

            /// The link generation lives across a teardown (`reset` rebuilds the
            /// core with `CremaCore::new`): each one starts a new generation.
            #[test]
            fn the_link_generation_survives_a_reset() {
                let mut core = connected();
                let g0 = core.link.generation;
                let _ = core.de1_link_lost();
                assert_eq!(core.link.generation, g0.wrapping_add(1));
                let _ = core.reset();
                assert_eq!(core.link.generation, g0.wrapping_add(2));
                let _ = core.reset();
                assert_eq!(core.link.generation, g0.wrapping_add(3));
            }

            #[test]
            fn no_upload_while_a_firmware_flash_holds_the_link() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let _ = sweep(&mut core, 0);
                let out = core.cancel_profile_upload(); // a sync upload aborted
                assert!(!out.events.is_empty());
                core.firmware_lock_override = true;
                assert_eq!(uploads(&core.on_tick(10_000)), 0);
                core.firmware_lock_override = false;
                assert_eq!(uploads(&core.on_tick(11_000)), 1, "the retry goes out");
            }

            #[test]
            fn a_parked_sync_upload_that_fails_is_retried() {
                let p = library("Daily");
                let mut core = CremaCore::new();
                let _ = idle(&mut core, 0);
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let parked = sweep(&mut core, 0);
                assert!(
                    parked
                        .events
                        .iter()
                        .any(|e| matches!(e, Event::ProfileUploadWaitingForModel { .. }))
                );
                let failed = core.on_tick(10_000);
                assert!(failed.events.contains(&Event::ProfileUploadFailed {
                    reason: ProfileUploadFailure::MachineModelUnknown
                }));
                assert_eq!(warnings(&failed.events), vec![true]);
                assert!(core.profile_sync_status().retrying);
            }

            /// A profile the core rejects (too many steps) is not retried until
            /// the desired profile changes.
            #[test]
            fn a_rejected_profile_is_not_retried() {
                let mut long = library("Long");
                let seg = long.segments[0].clone();
                long.segments = vec![seg; 21];
                let mut core = connected();
                let _ = desire(&mut core, &long, &CupChanges::default(), 0);
                let out = sweep(&mut core, 0);
                assert!(
                    out.events
                        .iter()
                        .any(|e| matches!(e, Event::ProfileUploadFailed { .. }))
                );
                assert_eq!(warnings(&out.events), vec![true]);
                for now in (1_000..=120_000).step_by(1_000) {
                    assert!(
                        !core
                            .on_tick(now)
                            .events
                            .iter()
                            .any(|e| matches!(e, Event::ProfileUploadFailed { .. })),
                        "no retry at {now}"
                    );
                }
                assert_eq!(
                    uploads(&desire(
                        &mut core,
                        &library("Short"),
                        &CupChanges::default(),
                        121_000
                    )),
                    1
                );
            }

            /// The cold-maintenance profile replaces what the DE1 holds: the
            /// desired profile goes back once the cycle is over.
            #[test]
            fn the_desired_profile_returns_after_a_foreign_upload() {
                let p = library("Daily");
                let mut core = connected();
                let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                let first = sweep(&mut core, 0);
                let _ = ack_every_frame(&mut core, &first.commands, 1);
                // Something else is uploaded and completes.
                let foreign = core
                    .upload_profile(&two_step(), Duration::from_millis(100))
                    .unwrap();
                let done = ack_every_frame(&mut core, &foreign.commands, 200);
                assert_eq!(holds(&done), None);
                let back = done
                    .iter()
                    .filter(|e| matches!(e, Event::ProfileUploadStarted { .. }))
                    .count();
                assert_eq!(back, 1, "the desired profile goes back at once");
            }

            /// F10: the core assembles the StoredShot from its own record and
            /// what the shell hands in (`take_stored_shot`).
            mod stored_shot {
                use super::*;
                use de1_domain::{ShotBean, ShotCaptureContext, ShotSelections, StopReason};

                /// A ShotSample in `frame` (byte 17 is the frame number).
                fn sample_in(frame: u8) -> [u8; 19] {
                    let mut s = SAMPLE;
                    s[17] = frame;
                    s
                }

                /// Pour from `start` (Espresso / Pouring) through frames
                /// 0 → 2 → 3, then go Idle at `start + 2000`.
                fn pour(core: &mut CremaCore, start: u64) -> Vec<Event> {
                    let mut events = Vec::new();
                    events.extend(
                        core.on_notification(Source::De1State, &[4, 5], start)
                            .events,
                    );
                    for (i, frame) in (1u64..).zip([0u8, 2, 2, 3]) {
                        let t = start + 250 * i;
                        events.extend(
                            core.on_notification(Source::De1ShotSample, &sample_in(frame), t)
                                .events,
                        );
                    }
                    events.extend(idle(core, start + 2_000).events);
                    events
                }

                fn ctx() -> ShotCaptureContext {
                    ShotCaptureContext {
                        completed_at: 1_700_000_000_000,
                        ..ShotCaptureContext::default()
                    }
                }

                #[test]
                fn the_stored_record_carries_frames_and_scale_overlays() {
                    let mut core = connected();
                    // No auto-tare, so the readings below reach the metrics
                    // without waiting for a tare to land.
                    core.set_auto_tare(false);
                    core.connect_scale("BOOKOO_SC", &[]);
                    core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 900);
                    core.on_notification(Source::De1State, &[4, 5], 1_000);
                    for (i, frame) in (1u32..).zip([0u8, 2, 2, 3]) {
                        let t = 1_000 + 250 * u64::from(i);
                        core.on_notification(Source::ScaleWeight, &bookoo_packet(60 * i), t - 10);
                        core.on_notification(Source::De1ShotSample, &sample_in(frame), t);
                    }
                    // With a scale the completion waits for the drip settle,
                    // which ends at its backstop (`POST_SHOT_SETTLE_MAX`, 3 s)
                    // at the latest.
                    let mut events = idle(&mut core, 3_000).events;
                    events.extend(core.on_tick(3_000 + 3_010).events);
                    let final_weight = events
                        .iter()
                        .find_map(|e| match e {
                            Event::ShotCompleted { final_weight, .. } => Some(*final_weight),
                            _ => None,
                        })
                        .expect("ShotCompleted");
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    let samples = &shot.record.samples;
                    assert_eq!(
                        samples
                            .iter()
                            .map(|t| t.sample.frame_number)
                            .collect::<Vec<_>>(),
                        [0, 2, 2, 3]
                    );
                    assert!(
                        samples.iter().all(|t| t.scale_weight.is_some()),
                        "scale weight"
                    );
                    assert!(
                        samples.iter().all(|t| t.scale_flow_weight.is_some()),
                        "scale flow"
                    );
                    assert!(
                        samples.iter().all(|t| t.dispensed_volume.is_some()),
                        "volume"
                    );
                    assert!(samples.iter().all(|t| t.resistance.is_some()), "resistance");
                    assert!(final_weight.is_some(), "the scale fed a settled yield");
                    assert_eq!(
                        shot.metadata.yield_out, final_weight,
                        "the event's settled yield"
                    );
                    assert_eq!(shot.completed_at, 1_700_000_000_000);
                }

                #[test]
                fn a_shot_records_the_profile_and_overrides_the_de1_ran() {
                    let mut p = library("Daily");
                    p.id = "profile:daily".to_owned();
                    let mut core = connected();
                    let overrides = CupChanges {
                        brew_temp: Some(p.brew_temp + 2.0),
                        ..CupChanges::default()
                    };
                    let _ = desire(&mut core, &p, &overrides, 0);
                    let first = sweep(&mut core, 0);
                    let _ = ack_every_frame(&mut core, &first.commands, 1);
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.profile_name.as_deref(), Some("Daily"));
                    assert_eq!(shot.profile_id.as_deref(), Some(p.id.as_str()));
                    assert_eq!(shot.brew_temp_target, Some(p.brew_temp + 2.0));
                    let ran = shot.profile.expect("the as-run profile");
                    let shifted = de1_domain::effective_crema_profile(&p, &overrides);
                    assert_eq!(ran, de1_domain::to_wire(&shifted), "every step shifted");
                    assert!(shot.preinfuse_target.is_some());
                }

                #[test]
                fn the_qc_dose_dial_is_the_recorded_dose() {
                    let mut p = library("Daily");
                    p.dose = 18.0;
                    let mut core = connected();
                    let overrides = CupChanges {
                        dose: Some(20.5),
                        yield_g: Some(41.0),
                        ..CupChanges::default()
                    };
                    let _ = desire(&mut core, &p, &overrides, 0);
                    let first = sweep(&mut core, 0);
                    let _ = ack_every_frame(&mut core, &first.commands, 1);
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.metadata.dose, Some(20.5));
                    assert_eq!(shot.yield_target, Some(41.0));
                }

                /// #658: a ratio target is recorded as the grams it resolved
                /// to, with its mode and ratio beside them.
                #[test]
                fn stored_shot_records_yield_mode_and_ratio() {
                    let mut p = library("Daily");
                    p.dose = 18.0;
                    let mut core = connected();
                    let overrides = CupChanges {
                        dose: Some(18.6),
                        ratio: Some(2.0),
                        ..CupChanges::default()
                    };
                    let _ = desire(&mut core, &p, &overrides, 0);
                    let first = sweep(&mut core, 0);
                    let _ = ack_every_frame(&mut core, &first.commands, 1);
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.yield_target, Some(37.2), "the resolved grams");
                    assert_eq!(shot.metadata.yield_mode, Some(de1_domain::YieldMode::Ratio));
                    assert_eq!(shot.metadata.target_ratio, Some(2.0));
                }

                /// #658: a grams shot's record carries neither field.
                #[test]
                fn a_grams_shot_records_no_yield_mode() {
                    let p = library("Daily");
                    let mut core = connected();
                    let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                    let first = sweep(&mut core, 0);
                    let _ = ack_every_frame(&mut core, &first.commands, 1);
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.metadata.yield_mode, None);
                    assert_eq!(shot.metadata.target_ratio, None);
                    let json = serde_json::to_string(&shot).unwrap();
                    assert!(
                        !json.contains("yieldMode") && !json.contains("targetRatio"),
                        "{json}"
                    );
                }

                /// The connected grinder's grind before a shot is stamped on
                /// it, with its speed (SPEC grinder-ble §4.2), end to end.
                #[test]
                fn a_shot_records_the_grind_before_it() {
                    let mut core = connected();
                    assert_eq!(
                        core.connect_grinder("BOOKOO MT80 1a2b3c4d", &[]).as_deref(),
                        Some("bookoo-motto-80")
                    );
                    core.grinder_subscribed(20, 0);
                    core.set_grinder_link(Some("grinder:motto".into()));
                    core.set_shot_selections(de1_domain::ShotSelections {
                        grinder_id: Some("grinder:motto".into()),
                        grinder_name: Some("Motto 80".into()),
                        grind: Some("480".into()),
                        ..de1_domain::ShotSelections::default()
                    });
                    let send = |core: &mut CremaCore, state: &str, total: u32, t: u64| {
                        let msg = format!(
                            r#"{{"broadcast":{{"periodInfo":{{"bladeGap":480,"grindRpm":900,"feedingRpm":40,"devState":"{state}","totalGrinds":{total},"selectPreset":-1}}}}}}"#
                        );
                        for f in de1_grinder::bookoo_motto80::encode(msg.as_bytes(), 1, 20) {
                            core.on_notification(Source::GrinderNotify, &f, t);
                        }
                    };
                    let mut t = 100;
                    while t < 600 {
                        send(&mut core, "GRINDING", 10, t);
                        t += 100;
                    }
                    send(&mut core, "IDLE", 11, 700);
                    pour(&mut core, 900);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    let o = shot.grinder_observed.as_ref().expect("the grind before it");
                    assert_eq!(
                        o.source,
                        de1_domain::shot_grinder::ObservationSource::LastGrind
                    );
                    assert_eq!(o.setting.as_deref(), Some("480"));
                    assert_eq!(shot.grind_rpm, Some(900));
                    assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("480"));
                    assert_eq!(shot.grinder_id.as_deref(), Some("grinder:motto"));
                    assert_eq!(
                        de1_domain::shot_grinder::grind_provenance(&shot),
                        de1_domain::shot_grinder::GrindProvenance::Observed
                    ); // A discarded pull gives the grind back: the retry gets it
                    // (review #554 S2); a kept one doesn't.
                    core.release_shot_grind(&shot.id);
                    pour(&mut core, 4_000);
                    let retry = core.take_stored_shot(ctx()).expect("the retry");
                    assert_eq!(
                        retry.grinder_observed.map(|o| o.source),
                        Some(de1_domain::shot_grinder::ObservationSource::LastGrind)
                    );
                    pour(&mut core, 7_000);
                    let next = core.take_stored_shot(ctx()).expect("the next");
                    assert_ne!(
                        next.grinder_observed.map(|o| o.source),
                        Some(de1_domain::shot_grinder::ObservationSource::LastGrind)
                    );
                }

                #[test]
                fn a_shot_on_a_foreign_profile_records_no_overrides() {
                    // The DE1 holds a profile the sync didn't push (another
                    // app's, or one loaded before a desired profile was set).
                    let mut core = connected();
                    let mut foreign = two_step();
                    foreign.title = "Theirs".into();
                    let up = core
                        .upload_profile(&foreign, Duration::from_millis(100))
                        .unwrap();
                    let _ = ack_every_frame(&mut core, &up.commands, 200);
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.profile_name.as_deref(), Some("Theirs"), "name only");
                    assert_eq!(shot.profile_id, None, "no library id");
                    assert!(shot.profile.is_none());
                    assert_eq!(shot.metadata.dose, None);
                    assert_eq!(shot.brew_temp_target, None);
                    assert_eq!(shot.yield_target, None);
                    assert_eq!(shot.preinfuse_target, None);
                }

                #[test]
                fn a_shot_before_the_desired_profile_lands_records_no_overrides() {
                    // The upload of the desired profile is still in flight:
                    // the DE1 doesn't hold it yet, so a shot now isn't it.
                    let p = library("Daily");
                    let mut core = connected();
                    let _ = desire(&mut core, &p, &qc(p.brew_temp + 2.0), 0);
                    let _ = sweep(&mut core, 0); // started, never acked
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert!(shot.profile.is_none());
                    assert_eq!(shot.brew_temp_target, None);
                }

                fn selections(bag: &str, grind: &str) -> ShotSelections {
                    ShotSelections {
                        bean: Some(ShotBean {
                            bean_id: Some(format!("bean:{bag}")),
                            name: bag.to_owned(),
                            grinder_setting: Some("9".into()),
                            grinder: Some("Old grinder".into()),
                            ..ShotBean::default()
                        }),
                        profile_id: Some(format!("profile:{bag}")),
                        profile_name: Some(format!("Profile {bag}")),
                        grinder_id: Some(format!("grinder:{bag}")),
                        grinder_name: Some(format!("Grinder {bag}")),
                        grind: Some(grind.to_owned()),
                    }
                }

                /// What the shot records of the selections: bag, profile id,
                /// grinder id and name, grind.
                fn recorded(shot: &de1_domain::StoredShot) -> [Option<String>; 5] {
                    [
                        shot.bean.as_ref().and_then(|b| b.bean_id.clone()),
                        shot.profile_id.clone(),
                        shot.grinder_id.clone(),
                        shot.grinder_model.clone(),
                        shot.metadata.grinder_setting.clone(),
                    ]
                }

                fn frozen_a() -> [Option<String>; 5] {
                    [
                        Some("bean:A".into()),
                        Some("profile:A".into()),
                        Some("grinder:A".into()),
                        Some("Grinder A".into()),
                        Some("14".into()),
                    ]
                }

                /// REVIEW-CORE H3: the selections are frozen on the
                /// machine's own start, for an app start and a group-head
                /// start alike; a change mid-shot, or between the completion
                /// and `take_stored_shot`, never reaches the shot.
                #[test]
                fn the_selections_are_frozen_at_shot_start_for_either_start() {
                    for app_start in [false, true] {
                        // The held profile is the selected one (its name),
                        // so the frozen selection's id is stamped (PLAN
                        // follow-up 8).
                        let p = library("Profile A");
                        let mut core = connected();
                        let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                        let first = sweep(&mut core, 0);
                        let _ = ack_every_frame(&mut core, &first.commands, 1);
                        core.set_shot_selections(selections("A", "14"));
                        let mut events = Vec::new();
                        if app_start {
                            let r = core.start_shot(
                                &p,
                                &CupChanges::default(),
                                Duration::from_millis(600),
                            );
                            assert!(r.accepted, "{:?}", r.refusal);
                            events.extend(core.on_tick(900).events);
                        }
                        events.extend(
                            core.on_notification(Source::De1State, &[4, 5], 1_000)
                                .events,
                        );
                        let ended = events.iter().find_map(|e| match e {
                            Event::ShotStartEnded { end, .. } => Some(end.clone()),
                            _ => None,
                        });
                        if app_start {
                            assert_eq!(ended, Some(crate::StartEnd::Started), "an app start");
                        } else {
                            assert_eq!(ended, None, "a group-head start");
                        }
                        assert!(events.contains(&Event::ShotStarted));
                        for (i, frame) in (1u64..).zip([0u8, 2, 2, 3]) {
                            core.on_notification(
                                Source::De1ShotSample,
                                &sample_in(frame),
                                1_000 + 250 * i,
                            );
                            // Mid-shot: another bag, grinder and grind.
                            core.set_shot_selections(selections("B", "15"));
                        }
                        idle(&mut core, 3_000);
                        core.set_shot_selections(selections("C", "16"));
                        let shot = core.take_stored_shot(ctx()).expect("a shot");
                        assert_eq!(recorded(&shot), frozen_a(), "app start: {app_start}");
                        let bean = shot.bean.expect("the bag");
                        assert_eq!(
                            (bean.grinder_setting, bean.grinder),
                            (None, None),
                            "no legacy bag grind or grinder on a new row"
                        );
                    }
                }

                #[test]
                fn the_next_shot_freezes_the_selections_at_its_own_start() {
                    let mut core = connected();
                    core.set_shot_selections(selections("A", "14"));
                    pour(&mut core, 1_000);
                    assert_eq!(recorded(&core.take_stored_shot(ctx()).unwrap()), frozen_a());
                    core.set_shot_selections(selections("B", "15"));
                    pour(&mut core, 10_000);
                    let shot = core.take_stored_shot(ctx()).unwrap();
                    assert_eq!(shot.bean.and_then(|b| b.bean_id).as_deref(), Some("bean:B"));
                    assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("15"));
                }

                #[test]
                fn a_read_only_mirror_freezes_the_hubs_selections_too() {
                    // A remote's mirror core records the shot it watched,
                    // with the hub's selections its shell handed in.
                    let mut core = connected();
                    core.set_read_only(true);
                    core.set_shot_selections(selections("A", "14"));
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.grinder_id.as_deref(), Some("grinder:A"));
                    assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("14"));
                }

                #[test]
                fn the_selections_survive_a_reset() {
                    let mut core = connected();
                    core.set_shot_selections(selections("A", "14"));
                    let _ = core.reset();
                    let _ = idle(&mut core, 500);
                    pour(&mut core, 1_000);
                    assert_eq!(recorded(&core.take_stored_shot(ctx()).unwrap()), frozen_a());
                }

                #[test]
                fn with_no_selections_a_shot_records_no_bag_grinder_or_grind() {
                    // #488: no settings grinder, no bag fallback.
                    let mut core = connected();
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(recorded(&shot), [None, None, None, None, None]);
                }

                #[test]
                fn the_selections_json_bridge_reads_the_wire_names() {
                    let mut core = connected();
                    core.set_shot_selections_json(
                        r#"{"bean":{"beanId":"bean:A","name":"A"},"grinderId":"grinder:A","grinderName":"Grinder A","grind":"2.1.3","profileId":null}"#,
                    )
                    .unwrap();
                    assert!(core.set_shot_selections_json("{").is_err());
                    pour(&mut core, 1_000);
                    let shot = core.take_stored_shot(ctx()).unwrap();
                    assert_eq!(shot.grinder_model.as_deref(), Some("Grinder A"));
                    assert_eq!(shot.metadata.grinder_setting.as_deref(), Some("2.1.3"));
                }

                /// A shot of a known profile, up to its second step, 1 s in.
                fn on_the_second_step() -> CremaCore {
                    let p = library("Daily");
                    let mut core = connected();
                    let _ = desire(&mut core, &p, &CupChanges::default(), 0);
                    let sent = sweep(&mut core, 0);
                    let _ = ack_every_frame(&mut core, &sent.commands, 1);
                    core.on_notification(Source::De1State, &[4, 5], 1_000);
                    for (t, frame) in [(1_250, 0), (1_500, 0), (1_750, 1), (2_000, 1)] {
                        core.on_notification(Source::De1ShotSample, &sample_in(frame), t);
                    }
                    core
                }

                #[test]
                fn the_running_steps_are_the_saved_ones() {
                    let units = de1_domain::step_endings::StepUnits::default();
                    let mut core = on_the_second_step();
                    let live = core.running_shot_steps(&units);
                    assert_eq!(live.len(), 2);
                    assert!(!live[0].running && live[1].running);
                    idle(&mut core, 2_250);
                    assert!(core.running_shot_steps(&units).is_empty());
                    let shot = core.take_stored_shot(ctx()).unwrap();
                    let saved = de1_domain::step_endings::stored_shot_steps(&shot, &units);
                    assert_eq!(saved[0], live[0]);
                    assert_eq!(saved.len(), 2);
                    assert!(!saved[1].running);
                    assert!(!shot.stop_by_user);
                    assert_eq!(shot.step_skips, Some(vec![]));
                }

                #[test]
                fn the_users_stop_is_recorded_while_it_pours() {
                    let mut core = on_the_second_step();
                    core.request_machine_state(MachineState::Idle);
                    idle(&mut core, 2_250);
                    assert!(core.take_stored_shot(ctx()).unwrap().stop_by_user);
                    // The next shot starts afresh.
                    pour(&mut core, 10_000);
                    assert!(!core.take_stored_shot(ctx()).unwrap().stop_by_user);
                    // A Stop once the DE1 is ending the shot stopped nothing.
                    let mut core = on_the_second_step();
                    core.on_notification(Source::De1State, &[4, 6], 2_100);
                    core.request_machine_state(MachineState::Idle);
                    idle(&mut core, 2_250);
                    assert!(!core.take_stored_shot(ctx()).unwrap().stop_by_user);
                }

                #[test]
                fn a_skip_someone_asked_for_is_recorded_without_a_weight() {
                    let mut core = on_the_second_step();
                    core.request_machine_state(MachineState::SkipToNext);
                    idle(&mut core, 2_250);
                    let shot = core.take_stored_shot(ctx()).unwrap();
                    let skip = de1_domain::step_endings::StepSkip {
                        step: 1,
                        grams: None,
                    };
                    assert_eq!(shot.step_skips, Some(vec![skip]));
                }

                #[test]
                fn a_mirror_doesnt_say_no_skip_was_sent() {
                    let mut core = connected();
                    core.set_read_only(true);
                    pour(&mut core, 1_000);
                    assert_eq!(core.take_stored_shot(ctx()).unwrap().step_skips, None);
                }

                #[test]
                fn the_stop_reason_and_settled_yield_are_recorded() {
                    let mut core = connected();
                    core.set_max_shot_duration(Some(0.4));
                    let events = pour(&mut core, 1_000);
                    assert!(
                        events
                            .iter()
                            .any(|e| matches!(e, Event::StopTriggered { .. }))
                    );
                    let shot = core.take_stored_shot(ctx()).expect("a shot");
                    assert_eq!(shot.stop_reason, Some(StopReason::MaxTime));
                    assert!(shot.stop_on_weight.is_some());
                    assert!(shot.auto_tare.is_some());
                }

                #[test]
                fn no_samples_no_shot() {
                    let mut core = connected();
                    // Espresso / Heating, then Idle: the shot never flowed.
                    core.on_notification(Source::De1State, &[4, 1], 1_000);
                    idle(&mut core, 2_000);
                    assert_eq!(core.take_stored_shot(ctx()), None);
                }

                #[test]
                fn a_completed_shot_is_taken_once() {
                    let mut core = connected();
                    pour(&mut core, 1_000);
                    assert!(core.take_stored_shot(ctx()).is_some());
                    assert_eq!(core.take_stored_shot(ctx()), None);
                    // The JSON entry point answers `null` when nothing waits.
                    assert_eq!(
                        core.take_stored_shot_json(r#"{"completedAt":1}"#).unwrap(),
                        "null"
                    );
                }
            }
        }

        #[test]
        fn completed_upload_records_active_title() {
            let mut core = CremaCore::new_app_start(1);
            assert_eq!(core.active_profile_title(), None);
            let p = profile("Active!", vec![step("a", Pump::Pressure, None)]);
            let started = core.upload_profile(&p, Duration::ZERO).unwrap();
            let _ = ack_every_frame(&mut core, &started.commands, 10);
            assert_eq!(core.active_profile_title(), Some("Active!"));
        }

        #[test]
        fn header_read_emits_profile_header_read_event() {
            let mut core = CremaCore::new_app_start(1);
            // A 5-byte ShotHeader: version 1, frame_count 4, preinfuse 2,
            // min_pressure raw=0x10 (1.0 bar), max_flow raw=0x60 (6.0 ml/s).
            let packet = [0x01, 4, 2, 0x10, 0x60];
            let out = core.on_notification(Source::De1ProfileHeader, &packet, 0);
            assert!(out.events.iter().any(|e| matches!(
                e,
                Event::ProfileHeaderRead {
                    frame_count: 4,
                    preinfuse_frame_count: 2,
                    ..
                }
            )));
        }

        #[test]
        fn truncated_header_emits_decode_error() {
            let mut core = CremaCore::new_app_start(1);
            let out = core.on_notification(Source::De1ProfileHeader, &[0x01, 4], 0);
            assert!(
                out.events
                    .iter()
                    .any(|e| matches!(e, Event::DecodeError { .. }))
            );
        }
    }

    /// Per-step weight exits (issue 11): the arbiter wired into the core.
    mod step_weight_exit {
        use super::*;
        use de1_domain::{BeverageType, Profile, ProfileStep, Pump, TempSensor, Transition};

        /// Upload (and ack) a profile whose steps carry `weights`.
        fn core_with_profile(weights: &[Option<f32>]) -> CremaCore {
            let profile = weights_profile(weights);
            let mut core = CremaCore::new_app_start(1);
            upload(&mut core, &profile);
            core.on_notification(Source::De1State, &[2, 0], 1);
            core
        }

        /// Upload `profile` and ack the header and every frame.
        fn upload(core: &mut CremaCore, profile: &Profile) {
            let out = core.upload_profile(profile, Duration::ZERO).unwrap();
            for c in &out.commands {
                match c {
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileHeader,
                        data,
                        ..
                    } => {
                        core.on_notification(Source::De1HeaderAck, data, 1);
                    }
                    Command::WriteCharacteristic {
                        target: WriteTarget::De1ProfileFrame,
                        data,
                        ..
                    } => {
                        core.on_notification(Source::De1FrameAck, data, 1);
                    }
                    _ => {}
                }
            }
            assert_eq!(core.active_profile_title(), Some(profile.title.as_str()));
        }

        /// A profile whose steps carry `weights`.
        fn weights_profile(weights: &[Option<f32>]) -> Profile {
            let steps = weights
                .iter()
                .enumerate()
                .map(|(i, w)| ProfileStep {
                    name: format!("s{i}"),
                    pump: Pump::Pressure,
                    target: 9.0,
                    temperature_c: 92.0,
                    temp_sensor: TempSensor::Coffee,
                    transition: Transition::Fast,
                    duration_seconds: 60.0,
                    exit: None,
                    volume_limit_ml: 0,
                    limiter: None,
                    weight: *w,
                })
                .collect();
            Profile {
                yield_mode: de1_domain::YieldMode::Grams,
                target_ratio: 0.0,
                id: String::new(),
                title: "Weights".to_string(),
                notes: String::new(),
                steps,
                preinfuse_step_count: 0,
                minimum_pressure: 0.0,
                maximum_flow: 0.0,
                max_total_volume_ml: 0,
                target_weight: 0.0,
                dose: 0.0,
                author: String::new(),
                beverage_type: BeverageType::Espresso,
                tank_temperature: 0.0,
                version: "2".to_string(),
            }
        }

        /// How many `SkipToNext` writes `out` carries.
        fn skips(out: &CoreOutput) -> usize {
            out.commands
                .iter()
                .filter(|c| {
                    matches!(c, Command::WriteCharacteristic {
                        target: WriteTarget::De1RequestedState,
                        data,
                        ..
                    } if data.as_slice() == [requested_state(MachineState::SkipToNext)])
                })
                .count()
        }

        /// Start a pouring shot and put the DE1 on `frame`. A connected
        /// scale reports just before, as a live one does: one silent at first
        /// flow makes the shot blind (#753 step 2).
        fn pour_on_frame(core: &mut CremaCore, frame: u8) {
            core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 990);
            core.on_notification(Source::De1State, &[4, 5], 1_000);
            core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, frame), 1_050);
        }

        /// Feed `n` scale readings 100 ms apart from `t0` ms, rising `step_g`
        /// per reading from `from_g`; returns the times (ms) a SkipToNext
        /// write was sent.
        fn feed_weights(
            core: &mut CremaCore,
            from_g: f32,
            step_g: f32,
            t0: u64,
            n: u32,
        ) -> Vec<u64> {
            let mut sent = Vec::new();
            for i in 0..n {
                #[allow(clippy::cast_precision_loss)]
                let g = from_g + step_g * i as f32;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let cg = (g * 100.0) as u32;
                let t = t0 + u64::from(i) * 100;
                let out = core.on_notification(Source::ScaleWeight, &bookoo_packet(cg), t);
                for _ in 0..skips(&out) {
                    sent.push(t);
                }
            }
            sent
        }

        fn scale_core(weights: &[Option<f32>]) -> CremaCore {
            let mut core = core_with_profile(weights);
            core.connect_scale("BOOKOO_SC", &[]);
            core.set_auto_tare(false);
            core
        }

        #[test]
        fn no_skip_without_a_scale() {
            let mut core = core_with_profile(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            let mut sent = 0;
            for i in 1..30u16 {
                let out = core.on_notification(
                    Source::De1ShotSample,
                    &sample_packet(i * 30, 4.0, 1),
                    1_050 + u64::from(i) * 250,
                );
                sent += skips(&out);
            }
            assert_eq!(sent, 0);
        }

        #[test]
        fn a_single_skip_per_frame() {
            let mut core = scale_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            // 0 -> 1.9 g at 1 g/s: the projection stays under 3.6 g.
            assert!(feed_weights(&mut core, 0.0, 0.1, 1_100, 20).is_empty());
            // Rising from 2.0 g: the first skip once the projection crosses
            // 3.6 g …
            let mut t = 3_100;
            let mut g = 2.0;
            loop {
                core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, 1), t - 50);
                if !feed_weights(&mut core, g, 0.0, t, 1).is_empty() {
                    break;
                }
                assert!(g < 5.0, "never skipped");
                t += 100;
                g += 0.1;
            }
            // … then readings over target that arrive before the DE1 reports
            // the next frame (inside the 600 ms retry window) send nothing.
            assert!(feed_weights(&mut core, g, 0.1, t + 100, 5).is_empty());
        }

        #[test]
        fn no_skip_after_the_de1_leaves_the_frame() {
            let mut core = scale_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            assert_eq!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).len(), 1);
            assert_eq!(
                core.shot_step_skips,
                [de1_domain::step_endings::StepSkip {
                    step: 1,
                    grams: Some(3.6),
                }]
            );
            // The DE1 moves to frame 2 (no weight): nothing more, however
            // long the readings keep coming.
            core.on_notification(Source::De1ShotSample, &sample_packet(60, 2.0, 2), 1_250);
            assert!(feed_weights(&mut core, 4.0, 0.2, 1_300, 30).is_empty());
        }

        #[test]
        fn retries_while_the_de1_stays_on_the_frame() {
            let mut core = scale_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            // Over target for 2 s and the DE1 never leaves frame 1: the
            // first skip, then a retry every ~600 ms.
            let mut sent = Vec::new();
            for t in (1_100..3_100).step_by(100) {
                core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, 1), t - 50);
                sent.extend(feed_weights(&mut core, 4.0, 0.0, t, 1));
            }
            assert!(sent.len() >= 3, "first skip + retries, got {sent:?}");
            assert!(sent.windows(2).all(|w| w[1] - w[0] >= 600), "{sent:?}");
            // Once it moves on, the retries stop.
            core.on_notification(Source::De1ShotSample, &sample_packet(90, 2.0, 2), 3_150);
            assert!(feed_weights(&mut core, 4.0, 0.0, 3_200, 20).is_empty());
        }

        /// #318: telemetry goes quiet after the skip. The skip may have landed,
        /// so it isn't repeated, and the next frame keeps its time.
        #[test]
        fn a_skip_is_not_repeated_while_telemetry_is_silent() {
            let mut core = scale_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            let sent = feed_weights(&mut core, 4.0, 0.0, 1_100, 25);
            assert_eq!(sent.len(), 1, "{sent:?}");
        }

        #[test]
        fn no_first_skip_on_a_stale_sample() {
            let mut core = scale_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            // The scale reports on, under the weight, as the sample ages.
            assert!(feed_weights(&mut core, 0.0, 0.0, 1_100, 10).is_empty());
            assert!(feed_weights(&mut core, 4.0, 0.0, 2_100, 5).is_empty());
            core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, 1), 2_600);
            assert_eq!(feed_weights(&mut core, 4.0, 0.0, 2_700, 1).len(), 1);
        }

        #[test]
        fn last_frame_weight_yields_to_an_armed_saw() {
            // SAW armed at 30 g: a 5 g weight on the LAST step must not end
            // the shot early; SAW owns the stop.
            let mut core = scale_core(&[None, Some(5.0)]);
            core.set_test_profile_yield(Some(30.0));
            pour_on_frame(&mut core, 1);
            assert!(feed_weights(&mut core, 0.0, 0.2, 1_100, 50).is_empty());
        }

        #[test]
        fn last_frame_weight_ends_the_shot_without_saw() {
            // No SAW target: the last-step weight skips (ends the shot), as
            // decaid does.
            let mut core = scale_core(&[None, Some(5.0)]);
            pour_on_frame(&mut core, 1);
            // A pour reaching it, as a scale reports one: a 6 g jump before
            // the gate is a disturbance (#753 step 2).
            assert!(feed_weights(&mut core, 3.0, 0.0, 1_100, 1).is_empty());
            assert_eq!(feed_weights(&mut core, 6.0, 0.0, 1_200, 1).len(), 1);
        }

        #[test]
        fn an_earlier_step_weight_skips_alongside_saw() {
            let mut core = scale_core(&[None, Some(3.6), None]);
            core.set_test_profile_yield(Some(36.0));
            pour_on_frame(&mut core, 1);
            assert_eq!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).len(), 1);
        }

        /// A fresh core (page reload / app restart) with a scale, whose
        /// shell ACTIVATES `weights` without uploading — the fingerprint-skip
        /// path: the DE1 already holds the profile.
        fn activated_core(weights: &[Option<f32>]) -> CremaCore {
            let mut core = CremaCore::new_app_start(1);
            core.set_active_profile(Some(&weights_profile(weights)));
            core.connect_scale("BOOKOO_SC", &[]);
            core.set_auto_tare(false);
            core.on_notification(Source::De1State, &[2, 0], 1);
            core
        }

        #[test]
        fn activation_without_upload_drives_the_skip() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            assert_eq!(core.active_profile_title(), None, "nothing uploaded");
            pour_on_frame(&mut core, 1);
            assert_eq!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).len(), 1);
        }

        #[test]
        fn an_upload_after_activation_stays_consistent() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            // The same profile uploads later (say the fingerprint changed):
            // the weights are unchanged and still drive exactly one skip.
            upload(&mut core, &weights_profile(&[None, Some(3.6), None]));
            assert_eq!(core.active_step_weights(), &[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            assert_eq!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).len(), 1);
            // Re-activating mid-shot (a Quick-Controls re-push) can't re-arm
            // the frame already skipped.
            core.set_active_profile(Some(&weights_profile(&[None, Some(3.6), None])));
            assert!(feed_weights(&mut core, 4.2, 0.0, 1_200, 1).is_empty());
        }

        #[test]
        fn a_new_activation_replaces_the_weights() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            // Edited (or another profile selected): frame 1 has no weight
            // now, frame 2 exits at 8 g.
            core.set_active_profile(Some(&weights_profile(&[None, None, Some(8.0), None])));
            pour_on_frame(&mut core, 1);
            assert!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).is_empty());
            core.on_notification(Source::De1ShotSample, &sample_packet(60, 2.0, 2), 1_250);
            assert_eq!(feed_weights(&mut core, 9.0, 0.0, 1_300, 1).len(), 1);
        }

        #[test]
        fn clearing_the_active_profile_removes_the_weights() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            core.set_active_profile(Some(&Profile {
                beverage_type: BeverageType::Cleaning,
                ..weights_profile(&[None, Some(3.6), None])
            }));
            assert_eq!(core.active_beverage_type, BeverageType::Cleaning);
            core.set_active_profile(None);
            assert!(core.active_step_weights().iter().all(Option::is_none));
            assert_eq!(core.active_beverage_type, BeverageType::Espresso);
            pour_on_frame(&mut core, 1);
            assert!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).is_empty());
        }

        /// PR #691 review: the shell re-pushes the active profile mid-shot (an
        /// in-place edit, a Quick Controls Save). The DE1 runs the program
        /// the shot started with, so the app-sent skips keep that program's
        /// step weights; the new ones are the next shot's.
        #[test]
        fn a_mid_shot_activation_keeps_the_running_shots_weights_until_it_ends() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            core.set_active_profile(Some(&weights_profile(&[None, None, Some(8.0), None])));
            assert_eq!(
                core.active_step_weights(),
                &[None, Some(3.6), None],
                "the running shot keeps its own"
            );
            assert_eq!(
                feed_weights(&mut core, 4.0, 0.0, 1_100, 1).len(),
                1,
                "the running program's step-1 exit still fires"
            );
            // The shot ends (its drip settle runs), and the next shot runs on
            // the new weights: no exit on step 1, one at 8 g on step 2.
            core.on_notification(Source::De1State, &[2, 0], 5_000);
            // The scale reporting as the next shot starts.
            core.on_notification(Source::ScaleWeight, &bookoo_packet(0), 9_990);
            core.on_notification(Source::De1State, &[4, 5], 10_000);
            assert_eq!(core.active_step_weights(), &[None, None, Some(8.0), None]);
            core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, 1), 10_050);
            assert!(feed_weights(&mut core, 4.0, 0.0, 10_100, 1).is_empty());
            core.on_notification(Source::De1ShotSample, &sample_packet(60, 2.0, 2), 10_250);
            assert_eq!(feed_weights(&mut core, 9.0, 0.0, 10_300, 1).len(), 1);
        }

        /// A DE1 drop resets the core mid-shot, but the DE1 keeps pulling on
        /// the program it started with. A reconnect that finds it still in
        /// Espresso tracks that shot on its own weights, through to its end
        /// (the review's repro: before, B's weights armed at the late join).
        #[test]
        fn a_reconnect_mid_shot_keeps_the_running_programs_weights() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            core.set_active_profile(Some(&weights_profile(&[None, None, Some(8.0), None])));
            core.reset();
            core.set_auto_tare(false);
            core.on_notification(Source::De1State, &[4, 5], 20_000);
            core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, 1), 20_050);
            // The late-joined shot is tracked on the running program's weights.
            // (Its weight exits don't fire while the scale's authority is
            // refused for a shot that began unseen; what they follow is A's.)
            assert_eq!(core.active_step_weights(), &[None, Some(3.6), None]);
            core.on_notification(Source::De1ShotSample, &sample_packet(60, 2.0, 2), 20_250);
            feed_weights(&mut core, 9.0, 0.0, 20_300, 5);
            assert_eq!(core.active_step_weights(), &[None, Some(3.6), None]);
            // The shot ends: the held weights apply for the next one.
            core.on_notification(Source::De1State, &[2, 0], 30_000);
            core.on_notification(Source::De1State, &[4, 5], 40_000);
            assert_eq!(core.active_step_weights(), &[None, None, Some(8.0), None]);
        }

        #[test]
        fn a_reconnect_that_finds_the_machine_idle_applies_the_held_weights() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            core.set_active_profile(Some(&weights_profile(&[None, None, Some(8.0), None])));
            core.reset();
            assert_eq!(
                core.active_step_weights(),
                &[None, Some(3.6), None],
                "nothing applies at the reset itself"
            );
            core.on_notification(Source::De1State, &[2, 0], 20_000);
            assert_eq!(core.active_step_weights(), &[None, None, Some(8.0), None]);
        }

        #[test]
        fn a_completed_upload_replaces_what_was_held() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            core.set_active_profile(Some(&weights_profile(&[None, None, Some(8.0), None])));
            core.on_notification(Source::De1State, &[2, 0], 5_000);
            // Idle again, a later upload latches its own weights; nothing held overrides them.
            upload(&mut core, &weights_profile(&[Some(2.0), None]));
            core.on_notification(Source::De1State, &[4, 5], 10_000);
            assert_eq!(core.active_step_weights(), &[Some(2.0), None]);
        }

        /// An in-place edit mid-shot that changes the beverage type must not
        /// decide the running shot's disposition: it is held like the
        /// weights, and applies once the shot is recorded.
        #[test]
        fn a_mid_shot_activation_holds_the_beverage_type_for_the_running_shot() {
            let mut core = CremaCore::new_app_start(1);
            core.set_active_profile(Some(&weights_profile(&[None, Some(3.6), None])));
            core.on_notification(Source::De1State, &[2, 0], 1);
            pour_on_frame(&mut core, 1);
            core.set_active_profile(Some(&Profile {
                beverage_type: BeverageType::Cleaning,
                ..weights_profile(&[None, Some(3.6), None])
            }));
            assert_eq!(core.active_beverage_type, BeverageType::Espresso);
            let mut out = CoreOutput::default();
            for t in (1_100..31_000).step_by(250) {
                out = core.on_notification(Source::De1ShotSample, &sample_packet(0, 2.0, 1), t);
                assert!(
                    !out.events
                        .iter()
                        .any(|e| matches!(e, Event::ShotCompleted { .. }))
                );
            }
            out.events.clear();
            out.events.extend(
                core.on_notification(Source::De1State, &[2, 0], 31_000)
                    .events,
            );
            let disposition = out
                .events
                .iter()
                .find_map(|e| match e {
                    Event::ShotCompleted { disposition, .. } => Some(*disposition),
                    _ => None,
                })
                .expect("the shot completes");
            assert_ne!(
                disposition,
                de1_domain::ShotDisposition::SkipCleaning,
                "recorded as the espresso it ran"
            );
            assert_eq!(
                core.active_beverage_type,
                BeverageType::Cleaning,
                "applies once recorded"
            );
        }

        /// A weighed shot sits in its drip settle for a few seconds after the
        /// DE1 goes Idle, then finalizes. Run `during` with the settle open
        /// and return the shot's disposition.
        fn disposition_with_the_settle_open(
            during: impl FnOnce(&mut CremaCore),
        ) -> de1_domain::ShotDisposition {
            let mut core = activated_core(&[None, None]);
            pour_on_frame(&mut core, 1);
            feed_weights(&mut core, 4.0, 0.5, 1_100, 60);
            let out = core.on_notification(Source::De1State, &[2, 0], 31_000);
            assert!(
                !out.events
                    .iter()
                    .any(|e| matches!(e, Event::ShotCompleted { .. }))
            );
            assert!(core.post_shot_settle.is_some(), "the drip settle is open");
            during(&mut core);
            (31_100..=43_000)
                .step_by(100)
                .flat_map(|t| core.on_tick(t).events)
                .find_map(|e| match e {
                    Event::ShotCompleted { disposition, .. } => Some(disposition),
                    _ => None,
                })
                .expect("the shot finalizes")
        }

        fn cleaning() -> Profile {
            Profile {
                beverage_type: BeverageType::Cleaning,
                ..weights_profile(&[None, None])
            }
        }

        /// #691 follow-up: loading a cleaning profile during the drip settle
        /// must not make the espresso just pulled a cleaning run (which the
        /// shells don't record).
        #[test]
        fn a_cleaning_profile_loaded_during_the_settle_keeps_the_shot() {
            assert_eq!(
                disposition_with_the_settle_open(|_| {}),
                de1_domain::ShotDisposition::Record
            );
            assert_eq!(
                disposition_with_the_settle_open(|core| core.set_active_profile(Some(&cleaning()))),
                de1_domain::ShotDisposition::Record
            );
        }

        #[test]
        fn an_upload_completing_during_the_settle_keeps_the_shot() {
            assert_eq!(
                disposition_with_the_settle_open(|core| upload(core, &cleaning())),
                de1_domain::ShotDisposition::Record
            );
        }

        #[test]
        fn a_profile_loaded_during_the_settle_applies_once_the_shot_is_recorded() {
            let mut core = activated_core(&[None, Some(3.6), None]);
            pour_on_frame(&mut core, 1);
            feed_weights(&mut core, 4.0, 0.5, 1_100, 60);
            core.on_notification(Source::De1State, &[2, 0], 31_000);
            assert!(core.post_shot_settle.is_some());
            core.set_active_profile(Some(&cleaning()));
            assert_eq!(
                core.active_beverage_type,
                BeverageType::Espresso,
                "held while the settle is open"
            );
            assert_eq!(core.active_step_weights(), &[None, Some(3.6), None]);
            for t in (31_100..=43_000).step_by(100) {
                core.on_tick(t);
            }
            assert!(core.post_shot_settle.is_none());
            assert_eq!(core.active_beverage_type, BeverageType::Cleaning);
            assert_eq!(core.active_step_weights(), &[None, None]);
        }

        #[test]
        fn step_weights_survive_a_reset() {
            // A DE1 reconnect resets the core, but the DE1 still holds the
            // profile (and the shell may skip the re-upload).
            let mut core = scale_core(&[None, Some(3.6), None]);
            core.reset();
            core.set_auto_tare(false);
            core.on_notification(Source::De1State, &[2, 0], 1);
            pour_on_frame(&mut core, 1);
            assert_eq!(feed_weights(&mut core, 4.0, 0.0, 1_100, 1).len(), 1);
        }
    }
}
