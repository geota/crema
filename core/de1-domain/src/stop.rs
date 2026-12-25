//! Automatic shot-stop logic — stop-at-weight (SAW) and stop-at-volume (SAV).
//!
//! [`AutoStop`] is sans-IO: feed it scale-weight readings and [`ShotSample`]
//! telemetry (each with a monotonic timestamp) and it decides, exactly once,
//! when the shot should be told to stop.
//!
//! SAW is **predictive** — it stops when the *projected* weight (the robust
//! current weight plus mass-flow times a look-ahead) reaches the target, so
//! the cup lands on target despite the lag between sending a stop and flow
//! ceasing. Weight and flow come from a [`FlowEstimator`] whose algorithm
//! ([`FlowAlgorithm`]) is part of [`StopConfig`] — feeding raw readings to
//! [`AutoStop::on_weight`] is enough; the estimator does the smoothing. SAV
//! integrates the telemetry group flow into a dispensed volume.

use std::time::Duration;

use de1_protocol::{MachineState, ShotSample, SubState};
use typeshare::typeshare;

use crate::flow::{FlowAlgorithm, FlowEstimator};
use crate::saw_learning::{SawLearningModel, SawSnapshot};
use crate::scale_trust::WeightAuthority;
use crate::session::{Blocked, LastTrusted};
use crate::weight_gate::{DISTURB_RATE_G_S, DISTURB_STEP_G};

/// The targets that end a shot automatically. A `None` field disables that mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopTargets {
    /// Stop when the cup reaches this weight, grams (SAW).
    pub weight: Option<f32>,
    /// Stop when this volume has been dispensed, ml (SAV).
    pub volume: Option<f32>,
    /// Stop when the shot has run this long, seconds (the legacy
    /// `espresso_max_time`). This type has no `Default`; the legacy app's
    /// `espresso_max_time` setting itself defaults to 60 s, but a `StopTargets`
    /// has no time limit unless one is set here, and `None` disables the mode.
    pub max_time: Option<f32>,
}

/// Tuning for the [`AutoStop`] predictor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopConfig {
    /// How far ahead to project weight along the mass flow, to compensate for
    /// the lag between sending a stop and flow ceasing.
    pub weight_lead: Duration,
    /// Grams to stop short of the weight target (a constant fudge factor).
    pub weight_offset: f32,
    /// Suppress auto-stop for this long after the shot starts, letting flow
    /// settle before the predictor is trusted.
    pub arming_delay: Duration,
    /// Which algorithm estimates weight and mass-flow from the scale stream.
    pub flow_algorithm: FlowAlgorithm,
}

impl Default for StopConfig {
    /// Legacy-derived defaults: `weight_lead` is the legacy
    /// `stop_weight_before_seconds` setting default (0.15 s); `arming_delay`
    /// is the legacy "ignore the first 5 s of flow" rule; the flow algorithm
    /// defaults to [`FlowAlgorithm::TheilSen`].
    fn default() -> StopConfig {
        StopConfig {
            weight_lead: STOP_WEIGHT_BEFORE,
            weight_offset: 0.0,
            arming_delay: Duration::from_secs(5),
            flow_algorithm: FlowAlgorithm::TheilSen,
        }
    }
}

/// The legacy `stop_weight_before_seconds` setting default — the user-tunable
/// part of the SAW look-ahead (the canonical home for this constant; the
/// `de1-app` facade references it rather than re-declaring its own).
pub const STOP_WEIGHT_BEFORE: Duration = Duration::from_millis(150);

/// The DE1's own contribution to the SAW look-ahead — the legacy
/// `saw::_lag_time_de1` constant.
pub const DE1_LAG: Duration = Duration::from_millis(100);

/// The look-ahead the offset-median estimator adds: its windowed median lags
/// ~half a window (the legacy `saw::lag_time_estimation`). Theil–Sen
/// extrapolates to the present and adds none.
pub const OFFSET_MEDIAN_LAG: Duration = Duration::from_millis(500);

impl StopConfig {
    /// Build a config whose SAW look-ahead is the legacy app's four-term lead
    /// (`device_scale.tcl`): the user's `stop_weight_before` setting, the
    /// connected scale's sensor lag (`de1_scale::Scale::sensor_lag_seconds`),
    /// the fixed [`DE1_LAG`], and the chosen estimator's own lag —
    /// [`OFFSET_MEDIAN_LAG`] for [`FlowAlgorithm::OffsetMedian`], none for
    /// [`FlowAlgorithm::TheilSen`].
    pub fn with_legacy_lead(
        stop_weight_before: Duration,
        scale_sensor_lag: Duration,
        flow_algorithm: FlowAlgorithm,
    ) -> StopConfig {
        let estimator_lag = match flow_algorithm {
            FlowAlgorithm::OffsetMedian => OFFSET_MEDIAN_LAG,
            FlowAlgorithm::TheilSen => Duration::ZERO,
        };
        StopConfig {
            weight_lead: stop_weight_before + scale_sensor_lag + DE1_LAG + estimator_lag,
            flow_algorithm,
            ..StopConfig::default()
        }
    }

    /// The config for a hot-water pour (`DESIGN.md` §3.3): the weight leg
    /// projects one sensor lag ahead (reaprime `HotWaterSequencer`), with no
    /// arming delay, no offset and no drip model.
    pub fn hot_water(scale_sensor_lag: Duration) -> StopConfig {
        StopConfig {
            weight_lead: scale_sensor_lag,
            weight_offset: 0.0,
            arming_delay: Duration::ZERO,
            flow_algorithm: FlowAlgorithm::TheilSen,
        }
    }
}

/// What the user asked to end a session with, before trust is applied.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StopIntent {
    /// The weight target, grams: set, on, and not dotted off.
    pub weight: Option<f32>,
    /// The profile's volume limit, ml.
    pub volume_limit: Option<f32>,
    /// The max shot time, seconds.
    pub max_time: Option<f32>,
    /// The user wants the volume limit live alongside the weight target.
    pub volume_stop_with_scale: bool,
    /// The pour the volume limit counts from, ml: 0, or the pour when a shot
    /// whose flow began on an unknown substate re-anchored (REVIEW-385). The
    /// backstop always counts every ml.
    pub limit_from_ml: f32,
    /// The user opted in to stopping on the flow-estimated cup weight when
    /// no scale is connected (`crate::flow_weight`), and the estimate can be
    /// made: during a session, the session has one; before it, the profile
    /// is an espresso one with a dose.
    pub flow_estimate: bool,
    /// The flow-estimate leg already stood in this session: it stays while a
    /// scale that connected since isn't trusted, so the volume limit doesn't
    /// come back live past what the cup already holds.
    pub flow_estimate_latched: bool,
    /// What this machine keeps out of the cup on this shot
    /// ([`crate::retention_fit::BlindBound`]), when its ledger can say: a
    /// blind espresso then stops once the water that reached the puck reaches
    /// its leg for the target (#753).
    pub blind_bound: Option<crate::retention_fit::BlindBound>,
    /// What a no-scale shot's water leg takes when the ledger can't say
    /// ([`crate::retention_fit::no_scale_default_bound`], from the dose).
    pub no_scale_bound: Option<crate::retention_fit::BlindBound>,
    /// What the estimate in use keeps out of the cup, grams (`0.95 × dose +`
    /// the learned base, or Decenza's 6): the no-scale water leg never stops
    /// before the cup the estimate shows reaches the target, so it is never
    /// earlier than the flow-estimate stop it replaced (#778).
    pub estimate_kept_g: Option<f32>,
}

/// The estimated leg (`DESIGN.md` §3.5): with the scale lost after flow
/// reached the cup, stop when `pour_ml ≥ last.pour_ml + (target − lead_g −
/// last.weight_g)`. Only the remainder is estimated, 1 ml to 1 g.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EstimatedLeg {
    /// The weight target, grams.
    pub target_g: f32,
    /// The last trusted weight and its pour.
    pub last: LastTrusted,
}

impl EstimatedLeg {
    /// The pour at which the leg fires, given the weight leg's lead in grams.
    #[must_use]
    pub fn stop_at_ml(&self, lead_g: f32) -> f32 {
        self.last.pour_ml + (self.target_g - lead_g - self.last.weight_g)
    }
}

/// The water leg's stop: at `at_g` grams of water that reached the puck, as
/// `reason`: [`StopReason::Volume`] for a blind shot,
/// [`StopReason::FlowEstimate`] for a no-scale one (recorded as estimated).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterLeg {
    /// Water that reached the puck, grams.
    pub at_g: f32,
    /// What the stop reports.
    pub reason: StopReason,
}

/// What can end the session now, and why the weight leg can't, if it can't.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedLegs {
    /// The weight leg, grams.
    pub weight: Option<f32>,
    /// The estimated leg, standing in for weight under `Lost`.
    pub estimated: Option<EstimatedLeg>,
    /// The flow-estimate leg, grams: the weight target, judged against the
    /// cup weight estimated from the DE1's flow, with no scale connected and
    /// the user's opt-in (`crate::flow_weight`).
    pub flow_weight: Option<f32>,
    /// The volume leg, ml: the limit, or a backstop.
    pub volume: Option<f32>,
    /// The water leg (#753, #778): grams of water that reached the puck at
    /// which a blind espresso, or a no-scale one on the flow-estimate opt-in,
    /// stops, with the backstop still behind it. It can't stop before the
    /// cup holds the target.
    pub water: Option<WaterLeg>,
    /// The time leg, seconds.
    pub max_time: Option<f32>,
    /// Why a configured weight target isn't live.
    pub blocked: Option<Blocked>,
}

impl ResolvedLegs {
    /// The legs as [`StopTargets`], or `None` when nothing is live.
    #[must_use]
    pub fn targets(&self) -> Option<StopTargets> {
        (self.weight.is_some() || self.volume.is_some() || self.max_time.is_some()).then_some(
            StopTargets {
                weight: self.weight,
                volume: self.volume,
                max_time: self.max_time,
            },
        )
    }

    /// The weight row's note: what the estimate is doing in weight's place,
    /// or why weight is blocked.
    #[must_use]
    pub fn note(&self) -> Option<&'static str> {
        let blocked = self.blocked?;
        if self.flow_weight.is_some() {
            return Some(FLOW_ESTIMATE_NOTE);
        }
        Some(if self.estimated.is_some() {
            blocked.estimating_note()
        } else {
            blocked.note()
        })
    }
}

/// The weight row's note while the flow-estimate leg stands in for a scale.
pub const FLOW_ESTIMATE_NOTE: &str = "No scale. Stopping on the flow estimate";

/// The pour the espresso backstop stops at: `max(limit, 60 + 1.5 × target)`,
/// ml (114 ml at 36 g). Provisional, from one shot (`DESIGN.md` §3.5).
#[must_use]
pub fn espresso_backstop_ml(limit: Option<f32>, target_g: f32) -> f32 {
    let backstop = 60.0 + 1.5 * target_g;
    limit.map_or(backstop, |l| l.max(backstop))
}

/// Where a session stands, for [`resolve_legs`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegContext {
    /// What the weight may do.
    pub authority: WeightAuthority,
    /// The scale link is gone for good (dead or absent), not on a blip.
    pub scale_gone: bool,
    /// Why the session refused its scale, if it did.
    pub refused: Option<Blocked>,
}

/// The espresso legs, re-derived on every input (`DESIGN.md` §3.3, §3.4,
/// §3.5).
///
/// - The weight leg is live only under [`WeightAuthority::Trusted`].
/// - Under [`WeightAuthority::Lost`] the estimated leg stands in for it.
/// - The volume limit is live when there is no weight target, when the user
///   races both, or while weight is pending or refused. It stays off under
///   `Lost` and [`WeightAuthority::Blind`]: a 36 ml limit would stop a
///   preinfusion-free shot at an empty cup.
/// - Blind with the link gone, or after a disturbance before the cup had
///   weight, a weight target gets the backstop instead. So does a session
///   first seen flowing with no limit and no max time, counted from attach.
#[must_use]
pub fn resolve_legs(intent: StopIntent, ctx: LegContext) -> ResolvedLegs {
    let trusted = ctx.authority == WeightAuthority::Trusted;
    let weight = intent.weight.filter(|_| trusted);
    let estimated = match (intent.weight, ctx.authority) {
        (Some(target_g), WeightAuthority::Lost(last)) => Some(EstimatedLeg { target_g, last }),
        _ => None,
    };
    // With no scale at all, the opt-in flow estimate stands in for one, and
    // the volume limit follows the with-a-scale rule: off unless raced, as
    // Decenza counts its virtual scale as a scale for SAV
    // (`machinestate.cpp:1150-1154`).
    let flow_weight = intent.weight.filter(|_| {
        intent.flow_estimate
            && (ctx.authority == WeightAuthority::Refused(Blocked::NoScale)
                || (intent.flow_estimate_latched && ctx.authority != WeightAuthority::Trusted))
    });
    let limit_live = intent.weight.is_none()
        || intent.volume_stop_with_scale
        || (flow_weight.is_none()
            && matches!(
                ctx.authority,
                WeightAuthority::Pending | WeightAuthority::Refused(_)
            ));
    let limit = intent
        .volume_limit
        .filter(|_| limit_live)
        .map(|l| l + intent.limit_from_ml);
    // Blind for the session: disturbed, or quiet or gone, before the cup had
    // weight (#753 step 2).
    let blind_refused = matches!(
        ctx.refused,
        Some(Blocked::ScaleDisturbed | Blocked::ScaleLost)
    );
    let backstop = intent.weight.and_then(|target| match ctx.authority {
        WeightAuthority::Blind if ctx.scale_gone || blind_refused => {
            Some(espresso_backstop_ml(intent.volume_limit, target))
        }
        // A cup the app can't weigh, first seen mid-pour, never tared, heavy
        // at first flow and never settled (#753 step 2), or on a scale too
        // slow to stop on weight, with nothing else to end it.
        WeightAuthority::Refused(
            Blocked::BeganUnseen
            | Blocked::ScaleNotTared
            | Blocked::UntaredCup
            | Blocked::ScaleTooSlow,
        ) if intent.volume_limit.is_none() && intent.max_time.is_none() => {
            Some(espresso_backstop_ml(None, target))
        }
        _ => None,
    });
    let blocked = match (intent.weight, ctx.authority) {
        (Some(_), WeightAuthority::Refused(why)) => Some(why),
        (Some(_), WeightAuthority::Blind) if blind_refused => ctx.refused,
        // A blip shows nothing (`DESIGN.md` §6); a lost link asks for a hand.
        (Some(_), WeightAuthority::Blind) if ctx.scale_gone => Some(Blocked::ScaleLost),
        (Some(_), WeightAuthority::Lost(_)) => Some(ctx.refused.unwrap_or(Blocked::ScaleLost)),
        _ => None,
    };
    // The flow estimate never takes every volume bound away: a stalled or
    // missing estimate still meets the backstop (114 ml at 36 g).
    let flow_backstop = flow_weight.map(|target| espresso_backstop_ml(intent.volume_limit, target));
    // A weight target the scale can't speak for, blind or refused for any
    // reason but having no scale, stops on the machine's bound: far nearer
    // the target than the backstop, still never before the cup (#753). Late
    // only, so it stands beside a volume limit or a max time, which may end
    // the shot first. A no-scale shot on the opt-in stops on the same water,
    // its ledger's bound or the conservative default.
    let scale_cant_say = match ctx.authority {
        WeightAuthority::Blind => true,
        WeightAuthority::Refused(why) => why != Blocked::NoScale,
        _ => false,
    };
    let blind = intent
        .weight
        .filter(|_| scale_cant_say)
        .zip(intent.blind_bound)
        .map(|(target, bound)| WaterLeg {
            at_g: bound.leg_g(target),
            reason: StopReason::Volume,
        });
    let no_scale = flow_weight
        .zip(intent.blind_bound.or(intent.no_scale_bound))
        .map(|(target, bound)| WaterLeg {
            at_g: bound.leg_g(target).max(
                intent
                    .estimate_kept_g
                    .map_or(f32::NEG_INFINITY, |k| target + k),
            ),
            reason: StopReason::FlowEstimate,
        });
    ResolvedLegs {
        weight,
        estimated,
        flow_weight,
        water: no_scale.or(blind),
        volume: limit.or(backstop).or(flow_backstop),
        max_time: intent.max_time,
        blocked,
    }
}

/// Whether water dispensed in this machine state counts toward stop-at-volume.
///
/// SAV counts **pour** volume only, as de1app does (`de1_de1.tcl`
/// `update_de1_shotvalue`: an Espresso sample adds to `preinfusion_volume` in
/// the preinfusion substate and to `pour_volume` in the pouring substate, and
/// `sav::check_for_sav` compares `pour_volume` alone). The DE1 reports the
/// profile's first `preinfuse_step_count` frames as the preinfusion substate —
/// for a basic pressure profile that includes the forced-rise frames — so the
/// water that fills the headspace never trips SAV early. Espresso's other
/// substates (heating, stabilising, ending) count toward neither, and an
/// unknown substate counts as flowing. Outside Espresso (de1app also tracks
/// HotWater) every sample counts.
#[must_use]
pub fn sav_counts_volume(state: MachineState, substate: SubState) -> bool {
    match state {
        MachineState::Espresso => matches!(substate, SubState::Pouring | SubState::Unknown),
        _ => true,
    }
}

/// Why [`AutoStop`] decided to end the shot.
///
/// `#[non_exhaustive]` so further stop reasons (e.g. a future puck-collapse
/// trigger) can be added without breaking the FFI surface — this enum is the
/// payload of `Event::StopTriggered`.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum StopReason {
    /// The weight target (SAW) was reached.
    Weight,
    /// The volume target (SAV) was reached.
    Volume,
    /// The maximum shot time was reached (legacy `espresso_max_time`).
    MaxTime,
    /// The scale was lost after flow reached the cup, and the pour reached
    /// the weight target by estimate (`DESIGN.md` §3.5). Never trains the drip
    /// model; a stored shot records it as `Weight` with `stop_estimated`.
    EstimatedWeight,
    /// No scale was connected, and the cup weight estimated from the DE1's
    /// flow reached the weight target (the opt-in flow-estimate leg,
    /// `crate::flow_weight`). Like [`EstimatedWeight`](Self::EstimatedWeight),
    /// never trains the drip model, and a stored shot records it as `Weight`
    /// with `stop_estimated`.
    FlowEstimate,
    /// A press of a button on the scale, mapped to Start / stop shot or Stop
    /// what's running (`scale-buttons.md`). Not an auto-stop: no leg fired,
    /// so it never trains the drip model. A stored shot records it as a
    /// manual stop (no `stop_reason`, which older builds parse) with
    /// `stop_by_scale_button`; the shells show it on the live Last shot card and in
    /// History.
    ScaleButton,
    /// The milk probe reached the steam target (`crate::milk_stop`,
    /// milk-probes spec §3.2). A steam stop, never an espresso one: it ends
    /// the open `Steam` session with an Idle request, as every app stop does
    /// (decision 41).
    MilkTemperature,
}

/// Why a session owes a stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopCause {
    /// A leg fired.
    Auto(StopReason),
    /// The user tapped Stop.
    User,
}

impl StopCause {
    /// The leg's reason, or `None` for the user's Stop.
    #[must_use]
    pub const fn reason(self) -> Option<StopReason> {
        match self {
            StopCause::Auto(reason) => Some(reason),
            StopCause::User => None,
        }
    }
}

/// Where a session's stop stands (`DESIGN.md` §3.3). An enum with data: the
/// attempts exist only while a stop is owed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopState {
    /// Nothing owed: the legs are live.
    Armed,
    /// A stop was sent and the machine hasn't wound down yet.
    Owed {
        /// Why.
        cause: StopCause,
        /// When the last `Stop` went out.
        last_write: Duration,
        /// Retries after the first write.
        attempts: u32,
    },
    /// The machine is winding down.
    Honoured {
        /// The stop it honoured, or `None` if it wound down on its own.
        cause: Option<StopCause>,
    },
}

/// Retries on the clock before a retry needs proof of flow.
pub const STOP_RETRY_CAP: u32 = 30;

/// Retries before [`StopState::Owed`] alerts the user and starts reading the
/// state back.
pub const STOP_ALERT_AFTER: u32 = 5;

/// Samples at or over [`FLOW_PROOF_ML_S`], newer than the last write, that
/// prove water still flows past [`STOP_RETRY_CAP`]. Idle has a brief tail
/// after `Ending`, so one isn't enough.
pub const FLOW_PROOF_SAMPLES: u32 = 2;

/// The group flow that proves water flows, ml/s. Both captures average
/// 0.03 ml/s at Idle and 1.6 ml/s pouring.
pub const FLOW_PROOF_ML_S: f32 = 0.3;

/// The retry interval: 1 s, 2 s in steam, where an extra Idle can end a
/// two-tap steam early.
#[must_use]
pub const fn stop_retry_interval(steam: bool) -> Duration {
    if steam {
        Duration::from_secs(2)
    } else {
        Duration::from_secs(1)
    }
}

/// Decides when to stop a shot, from the scale and telemetry streams.
///
/// Construct one when flow begins; feed it [`on_weight`](Self::on_weight) and
/// [`on_sample`](Self::on_sample). The first call that crosses a target returns
/// `Some(`[`StopReason`]`)`; every call after that returns `None`.
#[derive(Debug)]
pub struct AutoStop {
    targets: StopTargets,
    config: StopConfig,
    /// Monotonic timestamp the shot started flowing — see [`AutoStop::new`].
    started: Duration,
    flow: FlowEstimator,
    triggered: bool,
    /// The learned-drip snapshot captured at arm time (Decenza's SAW
    /// learning, `weightprocessor.cpp:587-615`). When present, the weight
    /// leg stops at `target − expected_drip(flow)` instead of the fixed
    /// four-term lead projection. `None` = legacy behaviour.
    drip_snapshot: Option<SawSnapshot>,
    /// The connected scale's sensor lag, seconds — the no-model default's
    /// `min(flow · (lag + 0.1), 8)` term.
    sensor_lag_s: f64,
    /// Captured at the weight trigger, for post-shot drip learning — see
    /// [`StopCapture`]. `None` until SAW fires.
    stop_capture: Option<StopCapture>,
    /// The estimated leg, while the scale is lost after flow reached the cup.
    estimate: Option<EstimatedLeg>,
    /// The weight leg's lead at its last live reading, grams: what the
    /// estimate stops short of the target by.
    lead_g: f32,
    /// The flow estimate at the last reading, g/s: the trend a return's
    /// step is checked against.
    last_flow: f32,
    /// The window the lead's flow comes from: the readings less every step
    /// off the trend, so a load inside the band never reads as a burst of
    /// flow (REVIEW-454 Q2).
    lead_window: FlowEstimator,
    /// The steps off the trend so far, grams: what `lead_window` takes off.
    lead_offset_g: f32,
    /// The lead window's flow at the last reading, g/s: the trend.
    lead_trend: f32,
}

/// A return restarts the weight leg's flow window only past this gap
/// ([`AutoStop::on_return`]): the stale window.
const RESTART_GAP_MIN: Duration = Duration::from_secs(1);
/// ... and past this many of the scale's own median report intervals. Kept
/// with slow scales refused (X13): before its pace is judged (5 intervals) a
/// 1.5 s scale still feeds the weight leg, and resetting its window on each
/// reading let a single touched reading fire the stop (REVIEW-762 MF2).
const RESTART_GAP_INTERVALS: u32 = 3;
/// How far a long gap's step may stray from the flow before it, grams,
/// before the slope across it stops counting as flow.
const RESTART_OFF_TREND_G: f32 = 3.0;
/// Two readings this close are a live scale's, 5 to 10 Hz, where a step off
/// the trend between them is no pour: 3 g off it in 300 ms is a change of
/// flow of 10 g/s. Slower scales keep every step in the lead (`DESIGN.md`
/// §3.5, REVIEW-462 B1).
const LEAD_STEP_GAP_MAX: Duration = Duration::from_millis(300);
/// The most the lead window takes off in all, grams: one load inside the
/// 10 Hz band (4.2 g), with noise. A touch that lands and lifts nets to 0,
/// and a load that stays is taken off once. A run of real steps, a pour
/// that surges, then reaches the window after the first, so its trend
/// catches up, where taking each off kept the trend at 0 and the lead with
/// it (REVIEW-462 B1).
const LEAD_OFFSET_MAX_G: f32 = 4.5;

/// The instant the weight leg fired, captured for post-shot drip learning
/// (the training sample's inputs — `drip = final − weight_g`,
/// `overshoot = final − target_g`, kernel flow = `flow_g_per_s`). A named
/// struct rather than a bare `(f32, f32, f32)`: three same-typed floats
/// are one silent field-swap away from corrupting the learned model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StopCapture {
    /// The robust (estimator) weight when the stop fired, grams.
    pub weight_g: f32,
    /// The estimator mass-flow when the stop fired, g/s.
    pub flow_g_per_s: f32,
    /// The weight target in effect when the stop fired, grams.
    pub target_g: f32,
}

impl AutoStop {
    /// Arm an auto-stop for a shot that started flowing at `started`.
    pub fn new(targets: StopTargets, config: StopConfig, started: Duration) -> AutoStop {
        AutoStop {
            targets,
            config,
            started,
            flow: FlowEstimator::new(config.flow_algorithm).with_kept_backlogs(),
            triggered: false,
            drip_snapshot: None,
            sensor_lag_s: 0.38,
            stop_capture: None,
            estimate: None,
            lead_g: 0.0,
            last_flow: 0.0,
            lead_window: FlowEstimator::new(config.flow_algorithm).with_kept_backlogs(),
            lead_offset_g: 0.0,
            lead_trend: 0.0,
        }
    }

    /// Set or clear the estimated leg. Like [`set_targets`](Self::set_targets),
    /// re-derived on every input.
    pub fn set_estimate(&mut self, estimate: Option<EstimatedLeg>) {
        self.estimate = estimate;
    }

    /// The estimated leg, if live.
    #[must_use]
    pub fn estimate(&self) -> Option<EstimatedLeg> {
        self.estimate
    }

    /// Judge the water that reached the puck, grams, against the water leg
    /// (`ResolvedLegs::water`): fires its reason once the water reaches it.
    /// Armed as the volume legs are. No look-ahead: the water still on its
    /// way when the stop lands only adds to the cup.
    pub fn on_water(&mut self, water_g: f32, leg: WaterLeg, now: Duration) -> Option<StopReason> {
        if self.triggered || !self.is_armed(now) || !water_g.is_finite() || water_g < leg.at_g {
            return None;
        }
        self.triggered = true;
        Some(leg.reason)
    }

    /// The weight leg's lead at its last live reading, grams.
    #[must_use]
    pub fn lead_g(&self) -> f32 {
        self.lead_g
    }

    /// Attach a learned-drip snapshot (Decenza SAW learning) — the weight
    /// leg then predicts post-stop drip from past shots instead of the
    /// fixed lead. Also usable mid-shot (a scale registering after arming).
    pub fn set_drip_model(&mut self, snapshot: SawSnapshot, sensor_lag_s: f64) {
        self.drip_snapshot = Some(snapshot);
        self.sensor_lag_s = sensor_lag_s;
    }

    /// The [`StopCapture`] recorded the instant the weight leg fired — the
    /// post-shot drip-learning sample's inputs. `None` until SAW triggers
    /// (volume / max-time stops capture nothing).
    pub fn stop_capture(&self) -> Option<StopCapture> {
        self.stop_capture
    }

    /// Move the clock's start to `now`: a shot whose flow began on an
    /// unknown substate gets its real start once a named flowing one arrives.
    pub fn restart_clock(&mut self, now: Duration) {
        self.started = now;
    }

    /// The first reading after a scale gap, before [`on_weight`](Self::on_weight)
    /// reads it. The flow history is forgotten, so the slope across the gap
    /// never feeds the lead, when the step across the gap says the scale
    /// lied, re-zeroed or was disturbed meanwhile (#412):
    /// - a step the step band would call a disturbance between live
    ///   readings (`3 g + 12 g/s × dt`), which no pour makes at any pace;
    /// - or, on a gap long for this scale (over 1 s and over 3 × its median
    ///   report interval), a step more than 3 g off the flow before the gap:
    ///   a scale that read 0 g while the cup filled comes back on a step
    ///   the flow before it never predicted.
    ///
    /// A scale that reports every second or slower has no long gaps at its
    /// own pace, and an honest gap's step follows the flow before it, so
    /// both keep their history and their lead.
    pub fn on_return(&mut self, grams: f32, now: Duration) {
        let Some((at, before)) = self.flow.newest() else {
            return;
        };
        let gap = now.saturating_sub(at);
        let step = grams - before;
        let jump = step.abs() > DISTURB_STEP_G + DISTURB_RATE_G_S * gap.as_secs_f32();
        let long = self
            .flow
            .median_interval()
            .is_some_and(|interval| gap > RESTART_GAP_MIN.max(interval * RESTART_GAP_INTERVALS));
        let off_trend = (step - self.last_flow * gap.as_secs_f32()).abs() > RESTART_OFF_TREND_G;
        if jump || (long && off_trend) {
            self.flow.reset_after_stall(now);
            self.lead_window.reset_after_stall(now);
            self.forget_trend();
        }
    }

    /// The weight's estimate and the lead's flow start again from the next
    /// reading: what came before no longer describes the cup (a jump on a
    /// return, or weight coming back after a refusal it kept reading
    /// through).
    pub fn restart_weight(&mut self) {
        self.flow.reset();
        self.lead_window.reset();
        self.forget_trend();
    }

    /// The scale's link dropped and came back. Its history stays, as on a
    /// return, but how often it weighs is told again from the new link's
    /// readings: a quick relink can be another scale, or the same one at
    /// another pace (#1166).
    pub fn scale_relinked(&mut self) {
        self.flow.relinked();
        self.lead_window.relinked();
    }

    /// The trend the next step is checked against, gone with its history.
    fn forget_trend(&mut self) {
        self.lead_offset_g = 0.0;
        self.lead_trend = 0.0;
        self.last_flow = 0.0;
    }

    /// When the session's clock started: first flow for espresso, the
    /// session's open for hot water.
    #[must_use]
    pub fn started(&self) -> Duration {
        self.started
    }

    /// Whether a stop has already been decided.
    pub fn has_triggered(&self) -> bool {
        self.triggered
    }

    /// Replace the stop targets mid-shot. The flow estimator and the arming
    /// clock keep their state — only the thresholds move. Lets the
    /// orchestrator pick up a target that resolved only after arming (e.g.
    /// SAW when the scale registers a beat after first flow) instead of
    /// keeping the arm-time snapshot for the whole shot.
    pub fn set_targets(&mut self, targets: StopTargets) {
        self.targets = targets;
    }

    /// The currently-armed targets — what will end the shot. Read by the
    /// orchestrator's arming-visibility event (issue #15: silent arming
    /// failures need to be loud in the shells' event logs).
    #[must_use]
    pub fn targets(&self) -> StopTargets {
        self.targets
    }

    /// Whether enough time has passed since the start for auto-stop to act.
    fn is_armed(&self, now: Duration) -> bool {
        now.saturating_sub(self.started) >= self.config.arming_delay
    }

    /// Check the max-shot-time target against the elapsed time. Returns
    /// [`StopReason::MaxTime`] the first time the shot has run too long.
    ///
    /// Unlike SAW/SAV this is not gated by the arming delay — a `max_time`
    /// shorter than `config.arming_delay` would otherwise never fire.
    fn check_max_time(&mut self, now: Duration) -> Option<StopReason> {
        let max_time_s = self.targets.max_time?;
        let elapsed_s = now.saturating_sub(self.started).as_secs_f32();
        if elapsed_s >= max_time_s {
            self.triggered = true;
            return Some(StopReason::MaxTime);
        }
        None
    }

    /// Feed a raw scale-weight reading (grams). The reading passes through the
    /// flow estimator; SAW projects the robust weight forward along the flow
    /// and returns [`StopReason::Weight`] the first time it reaches the target.
    pub fn on_weight(&mut self, grams: f32, now: Duration) -> Option<StopReason> {
        if self.triggered {
            return None;
        }
        // A step more than 3 g off the trend, between two readings, is no
        // pour: a hand, a spoon, a step inside the band. The weight keeps it,
        // but the lead's flow doesn't, or a step near the band reads as a
        // burst of flow on a short window, and the lead stops the shot early.
        // Only at a live scale's pace, and once the window has a trend.
        if let Some((at, before)) = self.flow.newest()
            && now.saturating_sub(at) <= LEAD_STEP_GAP_MAX
            && self.lead_window.median_interval().is_some()
        {
            let dt = now.saturating_sub(at).as_secs_f32();
            let off = grams - before - self.lead_trend * dt;
            if off.abs() > RESTART_OFF_TREND_G
                && (self.lead_offset_g + off).abs() <= LEAD_OFFSET_MAX_G
            {
                self.lead_offset_g += off;
            }
        }
        let estimate = self.flow.update(grams, now);
        self.last_flow = estimate.flow;
        let lead_flow = self
            .lead_window
            .update(grams - self.lead_offset_g, now)
            .flow;
        self.lead_trend = lead_flow;
        let lead_flow = lead_flow.max(0.0);

        if let Some(reason) = self.check_max_time(now) {
            return Some(reason);
        }

        let target = self.targets.weight?;
        // How far short of the target the leg stops, kept for the estimate:
        // the drip it expects, or the legacy look-ahead along the flow.
        let crossed = if let Some(snapshot) = &self.drip_snapshot {
            // Learned-drip threshold (Decenza weightprocessor.cpp:283-308):
            // stop when the robust weight reaches `target − expected_drip`,
            // with the kernel's flow input capped at 12 ml/s (:293). The
            // no-model default inside expected_drip reproduces the legacy
            // lead's intent (`min(flow · (sensor_lag + 0.1), 8)`).
            let flow = f64::from(lead_flow).min(12.0);
            let expected = SawLearningModel::expected_drip(snapshot, flow, self.sensor_lag_s);
            #[allow(clippy::cast_possible_truncation)]
            {
                self.lead_g = expected as f32;
            }
            self.is_armed(now) && f64::from(estimate.weight) >= f64::from(target) - expected
        } else {
            // Legacy: project the robust weight one look-ahead along the flow.
            let ahead = lead_flow * self.config.weight_lead.as_secs_f32();
            self.lead_g = ahead + self.config.weight_offset;
            let projected = estimate.weight + ahead;
            self.is_armed(now) && projected >= target - self.config.weight_offset
        };
        if crossed {
            self.triggered = true;
            self.stop_capture = Some(StopCapture {
                weight_g: estimate.weight,
                flow_g_per_s: estimate.flow,
                target_g: target,
            });
            return Some(StopReason::Weight);
        }
        None
    }

    /// Feed a telemetry sample. The volume integration lives outside
    /// AutoStop now ([`VolumeIntegrator`](crate::VolumeIntegrator) on the
    /// orchestrator) — `pour_ml` carries the running **pour** volume
    /// ([`VolumeIntegrator::pour_ml`](crate::VolumeIntegrator::pour_ml),
    /// preinfusion excluded per [`sav_counts_volume`]), so AutoStop only does
    /// the SAV comparison without re-integrating. Returns
    /// [`StopReason::Volume`] the first time `pour_ml` reaches the SAV target.
    pub fn on_sample(
        &mut self,
        _sample: &ShotSample,
        now: Duration,
        pour_ml: f32,
    ) -> Option<StopReason> {
        if self.triggered {
            return None;
        }

        if let Some(reason) = self.check_max_time(now) {
            return Some(reason);
        }

        if !self.is_armed(now) {
            return None;
        }
        if self.targets.volume.is_some_and(|target| pour_ml >= target) {
            self.triggered = true;
            return Some(StopReason::Volume);
        }
        if self
            .estimate
            .is_some_and(|e| pour_ml >= e.stop_at_ml(self.lead_g))
        {
            self.triggered = true;
            return Some(StopReason::EstimatedWeight);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: a `Duration` of `ms` milliseconds.
    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Config with no arming delay and no look-ahead — for testing the bare
    /// threshold behaviour. Uses the default (Theil–Sen) flow algorithm.
    fn immediate_config() -> StopConfig {
        StopConfig {
            weight_lead: Duration::ZERO,
            weight_offset: 0.0,
            arming_delay: Duration::ZERO,
            flow_algorithm: FlowAlgorithm::TheilSen,
        }
    }

    /// A telemetry sample carrying the given group flow; other fields zeroed.
    fn sample_with_flow(group_flow: f32) -> ShotSample {
        ShotSample {
            sample_time: 0,
            group_pressure: 0.0,
            group_flow,
            head_temp: 0.0,
            mix_temp: 0.0,
            set_mix_temp: 0.0,
            set_head_temp: 0.0,
            set_group_pressure: 0.0,
            set_group_flow: 0.0,
            frame_number: 0,
            steam_temp: 0.0,
        }
    }

    /// #412: a return 2 s on, 49 g over the reading before it, is over the
    /// step band, so the weight's estimate and the lead's flow start again
    /// from it; kept, the gap's jump would read as a burst of flow. A return
    /// on the pour's trend keeps them.
    #[test]
    fn a_return_over_the_band_starts_the_weights_estimate_again() {
        let targets = StopTargets {
            weight: Some(150.0),
            volume: None,
            max_time: None,
        };
        let ramp = |stop: &mut AutoStop| {
            for i in 0..10u32 {
                stop.on_weight(
                    f32::from(u16::try_from(i).unwrap()) * 2.45,
                    ms(100 * u64::from(i)),
                );
            }
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        ramp(&mut stop);
        stop.on_return(22.0 + 49.0, ms(2_900));
        assert!(stop.flow.newest().is_none(), "over the band: started again");
        assert_eq!(stop.lead_trend, 0.0);
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        ramp(&mut stop);
        stop.on_return(22.05 + 2.45, ms(1_000));
        assert!(stop.flow.newest().is_some(), "on the trend: kept");
    }

    const LEAD_S: f32 = 0.75;

    /// What the cup held when a stop on `target`, with a 0.75 s look-ahead,
    /// fired on `readings`, and whether a return cleared the history first.
    /// Each reading is when it was weighed and when it arrived, ms.
    fn cup_at_stop(
        target: f32,
        readings: impl Iterator<Item = (u64, u64)>,
        cup: impl Fn(u64) -> f32,
    ) -> (f32, bool) {
        let targets = StopTargets {
            weight: Some(target),
            volume: None,
            max_time: None,
        };
        let config = StopConfig {
            weight_lead: Duration::from_millis(750),
            ..immediate_config()
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        let (mut last, mut cleared) = (None, false);
        for (weighed, arrives) in readings {
            if last.is_some_and(|last| arrives - last > 1_000) {
                stop.on_return(cup(weighed), ms(arrives));
                cleared |= stop.flow.newest().is_none();
            }
            last = Some(arrives);
            if stop.on_weight(cup(weighed), ms(arrives)).is_some() {
                return (cup(arrives), cleared);
            }
        }
        panic!("no stop on {target} g");
    }

    /// A scale's readings every `own` ms, quiet from 10 s for `gap` ms, then
    /// the readings it queued `spacing` ms apart until they come live.
    fn with_backlog(own: u64, gap: u64, spacing: u64) -> impl Iterator<Item = (u64, u64)> {
        (0..160).map(move |n| {
            let weighed = 10_000 + own * n - own * 20;
            match weighed.checked_sub(10_000 + own) {
                Some(after) => (weighed, weighed.max(10_000 + gap + after / own * spacing)),
                None => (weighed, weighed),
            }
        })
    }

    /// #1111: a return that clears the history can open on the gap's backlog.
    /// Its readings, weighed over the whole gap and sent 1 to 60 ms apart,
    /// read as a burst of flow on the empty window (1.6 g in 70 ms), and the
    /// lead stopped the shot up to 8 g early. Whatever the pour's flow, the
    /// gap and the spacing, the stop now comes at most 1.5 g early, and at
    /// most 0.5 g after the first reading that shows the target less the
    /// pour's own lead.
    #[test]
    fn a_backlog_on_a_cleared_history_stops_the_shot_in_time() {
        let mut checked = 0;
        for flow in [2.0_f32, 2.5, 3.0, 4.0] {
            let cup = |t: u64| 28.0 + flow * (ms(t).as_secs_f32() - 10.0);
            for spacing in [1, 5, 15, 20, 30, 45, 60] {
                for gap in (1_200..=3_000).step_by(300) {
                    for over in (1..40_u8).step_by(3) {
                        let due = 28.2 + f32::from(over) * 0.3;
                        let (at, cleared) =
                            cup_at_stop(due + flow * LEAD_S, with_backlog(100, gap, spacing), cup);
                        if !cleared {
                            continue;
                        }
                        checked += 1;
                        let shown = with_backlog(100, gap, spacing)
                            .find(|&(weighed, _)| cup(weighed) >= due)
                            .map(|(_, arrives)| cup(arrives))
                            .unwrap();
                        let case = format!("{flow} g/s, a {gap} ms gap, {spacing} ms apart");
                        assert!(due - at < 1.5, "{} g early: {case}", due - at);
                        assert!(at - shown < 0.5, "{} g late: {case}", at - shown);
                    }
                }
            }
        }
        assert!(checked > 1_000, "{checked} returns cleared the history");
    }

    /// [`cup_at_stop`], with or without the kept-history backlog (#1166),
    /// and `None` for no stop.
    fn cup_at_stop_as(
        kept: bool,
        target: f32,
        readings: impl Iterator<Item = (u64, u64)>,
        cup: impl Fn(u64) -> f32,
    ) -> Option<(f32, bool)> {
        let config = StopConfig {
            weight_lead: Duration::from_millis(750),
            ..immediate_config()
        };
        cup_at_stop_on(kept, config, target, readings, cup)
    }

    /// [`cup_at_stop_as`] on `config`.
    fn cup_at_stop_on(
        kept: bool,
        config: StopConfig,
        target: f32,
        readings: impl Iterator<Item = (u64, u64)>,
        cup: impl Fn(u64) -> f32,
    ) -> Option<(f32, bool)> {
        let targets = StopTargets {
            weight: Some(target),
            volume: None,
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        if !kept {
            stop.flow = FlowEstimator::new(config.flow_algorithm);
            stop.lead_window = FlowEstimator::new(config.flow_algorithm);
        }
        let (mut last, mut cleared) = (None, false);
        for (weighed, arrives) in readings {
            if last.is_some_and(|last| arrives - last > 1_000) {
                stop.on_return(cup(weighed), ms(arrives));
                cleared |= stop.flow.newest().is_none();
            }
            last = Some(arrives);
            if stop.on_weight(cup(weighed), ms(arrives)).is_some() {
                return Some((cup(arrives), cleared));
            }
        }
        None
    }

    /// The earliest stop, grams before the cup reached the target less its
    /// own flow's lead, over backlogs that keep the history: a pour at
    /// `before` g/s to 10 s and `after` g/s from then, scales at 10, 5 and
    /// 4 Hz, gaps of 0.4 to 3 s and readings 1 to 45 ms apart: under half
    /// the scale's interval, or they read as live, and stop as main does.
    /// Also how many runs, and the latest stop after the first reading that
    /// showed that.
    fn kept_backlogs(kept: bool, before: f32, after: f32) -> (f32, f32, usize) {
        let cup = |t: u64| {
            let s = ms(t).as_secs_f32() - 10.0;
            28.0 + if s < 0.0 { before * s } else { after * s }
        };
        let (mut early, mut late, mut runs) = (f32::MIN, f32::MIN, 0);
        for own in [100, 200, 250] {
            for gap in [400, 500, 600, 700, 800, 900, 1_000, 1_500, 2_000, 3_000] {
                for spacing in [1, 5, 15, 20, 30, 45] {
                    for over in (1..40_u8).step_by(3) {
                        let due = 30.0 + f32::from(over) * 0.3;
                        let readings = || with_backlog(own, gap, spacing);
                        let Some((at, false)) =
                            cup_at_stop_as(kept, due + after * LEAD_S, readings(), cup)
                        else {
                            continue;
                        };
                        runs += 1;
                        let shown = readings()
                            .find(|&(weighed, _)| cup(weighed) >= due)
                            .map(|(_, arrives)| cup(arrives))
                            .unwrap();
                        early = early.max(due - at);
                        late = late.max(at - shown);
                    }
                }
            }
        }
        (early, late, runs)
    }

    /// #1166: a stall that keeps the history, its backlog sent 1 to 45 ms
    /// apart. Their arrival times read as a burst of flow on top of the
    /// pour's, and the lead stopped the shot up to 3.8 g early (2.5 g at
    /// 4 g/s). They are now spaced at the scale's own interval, as on a
    /// cleared window, and the stop comes when the cup shows the target
    /// less the pour's lead: within one reading of the scale's at 1 g/s
    /// (main 0.17 g, as it stopped early), as main at 2 to 4 g/s.
    #[test]
    fn a_backlog_that_keeps_its_history_stops_the_shot_in_time() {
        for flow in [1.0, 2.0, 3.0, 4.0] {
            let (early, late, runs) = kept_backlogs(true, flow, flow);
            assert!(runs > 1_000, "{flow} g/s: {runs} runs kept the history");
            assert!(early < 0.3, "{flow} g/s: {early} g early");
            // Main's rule: 0.2, 0.4, 0.6 and 0.8 g at 1 to 4 g/s.
            assert!(late < 0.1 + 0.2 * flow, "{flow} g/s: {late} g late");
        }
    }

    /// #1166: a pour that sped up or started during the stall. Its backlog
    /// shows the new pace once it is spaced; at its arrival times, the
    /// slope across the stall read up to 8.5 g ahead of the cup.
    #[test]
    fn a_backlog_shows_a_pour_that_changed_in_the_stall() {
        for (before, after) in [(1.0, 3.0), (0.0, 4.0), (2.0, 4.0)] {
            let (early, _, runs) = kept_backlogs(true, before, after);
            assert!(runs > 500, "{before} then {after} g/s: {runs} runs");
            assert!(early < 0.3, "{before} then {after} g/s: {early} g early");
        }
    }

    /// #1166: live readings faster than the scale's own pace after a stall,
    /// at up to twice it, aren't its backlog: they stop the shot as main
    /// does (a scale weighs at its own rate, so this is a bound, not a
    /// case).
    #[test]
    fn live_readings_faster_than_the_scale_after_a_stall_stop_near_the_target() {
        let cup = |t: u64| 28.0 + 4.0 * (ms(t).as_secs_f32() - 10.0);
        for own in [100, 200, 250] {
            for gap in [400, 600, 900, 1_500] {
                for pace in [own / 2, own * 7 / 10] {
                    let before = (0..=20).map(move |n| 10_000 - own * (20 - n));
                    let after = (0..200).map(move |n| 10_000 + gap + pace * n);
                    for over in 0..10_u8 {
                        let due = 32.0 + f32::from(over);
                        let readings_ = || before.clone().chain(after.clone()).map(|t| (t, t));
                        let (at, _) =
                            cup_at_stop_as(true, due + 4.0 * LEAD_S, readings_(), cup).unwrap();
                        let main = cup_at_stop_as(false, due + 4.0 * LEAD_S, readings_(), cup);
                        assert_eq!(
                            Some((at, false)),
                            main,
                            "{own} ms scale, {gap} ms gap, {pace} ms"
                        );
                    }
                }
            }
        }
    }

    /// A live scale weighing every `own` ms to 10 s, each other reading
    /// `delay` ms late (ordinary BLE jitter: gaps of `own + delay` and
    /// `own - delay`), quiet for `pause` ms, then live again at its own pace,
    /// late the same way when `jitter_after`.
    fn jittered(
        own: u64,
        delay: u64,
        pause: u64,
        jitter_after: bool,
    ) -> impl Iterator<Item = (u64, u64)> {
        let late = move |n: u64, on: bool| if on && n % 2 == 1 { delay } else { 0 };
        let before = (0..=20_u64).map(move |n| {
            let weighed = 10_000 - own * (20 - n);
            (weighed, weighed + late(n + 1, true))
        });
        let after = (0..200_u64).map(move |n| {
            let weighed = 10_000 + pause + own * n;
            (weighed, weighed + late(n, jitter_after))
        });
        before.chain(after)
    }

    /// Whether `config` with the kept-history backlog stops no later than
    /// without it, on a 4 g/s pour from `from` g at 10 s, over the jittered
    /// scales of [`jittered`] and targets 2 to 14 g ahead; and how many runs.
    fn jitter_stops_no_later(config: StopConfig, from: f32) -> usize {
        let cup = |t: u64| from + 4.0 * (ms(t).as_secs_f32() - 10.0);
        let mut runs = 0;
        for own in [100, 200, 250] {
            for delay in [0, own / 5, own * 2 / 5, own * 9 / 20] {
                for pause in (400..=1_000).step_by(100) {
                    for jitter_after in [false, true] {
                        for over in 0..40_u8 {
                            let target = from + 2.0 + f32::from(over) * 0.3;
                            let readings = || jittered(own, delay, pause, jitter_after);
                            let main = cup_at_stop_on(false, config, target, readings(), cup);
                            let kept = cup_at_stop_on(true, config, target, readings(), cup);
                            let (Some((main, _)), Some((kept, _))) = (main, kept) else {
                                panic!("no stop on {target} g");
                            };
                            runs += 1;
                            assert!(
                                kept <= main + 1e-4,
                                "{kept} g against {main} g: {own} ms scale, {delay} ms late, \
                                 {pause} ms pause, jitter after {jitter_after}, {target} g"
                            );
                        }
                    }
                }
            }
        }
        runs
    }

    /// #1166 review: live readings after a pause, on a scale whose readings
    /// come up to 40 % late, aren't a backlog. A reading is one only when it
    /// comes in under half the scale's interval, and the interval is the
    /// scale's mean gap, not the larger of two jittered ones: at a 140/60 ms
    /// upper median, readings 100 ms apart after a 600 ms pause read as a
    /// backlog and the shot stopped 1.2 g later than main.
    #[test]
    fn a_jittery_scale_after_a_pause_stops_no_later_than_main() {
        let config = StopConfig {
            weight_lead: Duration::from_millis(750),
            ..immediate_config()
        };
        assert!(jitter_stops_no_later(config, 28.0) > 5_000);
    }

    /// #1166 review: a jittery scale's backlog (readings 40 % late each
    /// other time before the stall) is spaced at its mean pace, and stops
    /// the shot within 0.4 g after the reading that shows the target less
    /// the lead. Spaced at the larger of its two gaps, it read slower than
    /// the pour and stopped 0.8 g after it at 4 g/s.
    #[test]
    fn a_jittery_scales_backlog_is_spaced_at_its_pace() {
        let (mut early, mut late, mut runs) = (f32::MIN, f32::MIN, 0);
        for flow in [1.0_f32, 2.0, 4.0] {
            let cup = |t: u64| 28.0 + flow * (ms(t).as_secs_f32() - 10.0);
            for own in [100_u64, 200, 250] {
                for gap in [500, 700, 900] {
                    for spacing in [1, 15, 30] {
                        let readings = move || {
                            with_backlog(own, gap, spacing).enumerate().map(
                                move |(n, (weighed, arrives))| {
                                    let delay = if weighed < 10_000 && n % 2 == 1 {
                                        own * 2 / 5
                                    } else {
                                        0
                                    };
                                    (weighed, arrives + delay)
                                },
                            )
                        };
                        for over in (1..40_u8).step_by(3) {
                            let due = 30.0 + f32::from(over) * 0.3;
                            let Some((at, false)) =
                                cup_at_stop_as(true, due + flow * LEAD_S, readings(), cup)
                            else {
                                continue;
                            };
                            let shown = readings()
                                .find(|&(weighed, _)| cup(weighed) >= due)
                                .map(|(_, arrives)| cup(arrives))
                                .unwrap();
                            runs += 1;
                            early = early.max(due - at);
                            late = late.max(at - shown);
                        }
                    }
                }
            }
        }
        assert!(runs > 1_000, "{runs} runs kept the history");
        assert!(early < 0.3, "{early} g early");
        assert!(late < 0.5, "{late} g late");
    }

    /// #1166 review: hot water's stop at weight builds the same windows.
    #[test]
    fn a_jittery_scale_stops_hot_water_no_later_than_main() {
        let config = StopConfig::hot_water(Duration::from_millis(380));
        assert!(jitter_stops_no_later(config, 128.0) > 5_000);
    }

    /// Whether `config` with the kept-history backlog stops no later than
    /// without it on `readings` (weighed, arrives) of a 4 g/s pour from
    /// `from` g at 10 s, over targets `from + 2` to `from + 14` g; and how
    /// many runs.
    fn stops_no_later(
        config: StopConfig,
        from: f32,
        readings: impl Fn() -> Vec<(u64, u64)>,
        case: &str,
    ) -> usize {
        let cup = |t: u64| from + 4.0 * (ms(t).as_secs_f32() - 10.0);
        let mut runs = 0;
        for over in 0..120_u8 {
            let target = from + 2.0 + f32::from(over) * 0.1;
            let main = cup_at_stop_on(false, config, target, readings().into_iter(), cup);
            let kept = cup_at_stop_on(true, config, target, readings().into_iter(), cup);
            let (Some((main, _)), Some((kept, _))) = (main, kept) else {
                panic!("no stop on {target} g: {case}");
            };
            runs += 1;
            assert!(
                kept <= main + 1e-4,
                "{kept} g against {main} g: {case}, {target} g"
            );
        }
        runs
    }

    /// #1166 review round 2: a 10 Hz scale that, after a gap, sends two
    /// readings per notification every 200 ms. The first pair after the gap
    /// read as a backlog and the later pairs merged, and hot water stopped
    /// 0.74 g later than main.
    #[test]
    fn paired_notifications_after_a_gap_stop_no_later_than_main() {
        let hot = StopConfig::hot_water(Duration::from_millis(380));
        let espresso = StopConfig {
            weight_lead: Duration::from_millis(750),
            ..immediate_config()
        };
        for config in [hot, espresso] {
            for first in [10_200, 10_300, 10_400, 10_500] {
                for late in [5, 15, 40, 85] {
                    let readings = || {
                        let before = (0..=20_u64).map(|n| 8_000 + 100 * n).map(|t| (t, t));
                        let after = (0..150_u64).map(|k| {
                            let weighed = first + 100 * k;
                            // Each pair arrives with its second reading.
                            (
                                weighed,
                                if k % 2 == 0 {
                                    weighed + 100 - late.min(99)
                                } else {
                                    weighed
                                },
                            )
                        });
                        before.chain(after).collect::<Vec<_>>()
                    };
                    let case = format!("first {first}, {late} ms apart");
                    stops_no_later(config, 128.0, readings, &case);
                }
            }
        }
    }

    /// #1166 review round 2: a 4 Hz scale pauses 900 ms, then weighs every
    /// 100 ms. The live readings read as a backlog of the old pace and were
    /// back-dated for 600 ms, and hot water stopped 1.2 g later than main.
    #[test]
    fn a_faster_pace_after_a_pause_stops_no_later_than_main() {
        let hot = StopConfig::hot_water(Duration::from_millis(380));
        let espresso = StopConfig {
            weight_lead: Duration::from_millis(750),
            ..immediate_config()
        };
        for config in [hot, espresso] {
            for own in [200, 250] {
                for pause in [700, 900, 1_000] {
                    for pace in [50, 80, 100] {
                        let readings = || {
                            let before = (0..=12_u64).map(|n| 10_000 - own * (12 - n));
                            let after = (0..200_u64).map(|k| 10_000 + pause + pace * k);
                            before.chain(after).map(|t| (t, t)).collect::<Vec<_>>()
                        };
                        let case = format!("{own} ms, {pause} ms pause, then every {pace} ms");
                        stops_no_later(config, 128.0, readings, &case);
                    }
                }
            }
        }
    }

    /// #1166 review: OffsetMedian keeps main's rule. Its weight is the
    /// median of the window, which a spaced backlog doesn't move: a 5 Hz
    /// backlog stopped 1.6 g later than main.
    #[test]
    fn offset_median_stops_a_kept_backlog_as_main_does() {
        let config = StopConfig {
            weight_lead: Duration::from_millis(1_250),
            flow_algorithm: FlowAlgorithm::OffsetMedian,
            ..immediate_config()
        };
        let cup = |t: u64| 28.0 + 4.0 * (ms(t).as_secs_f32() - 10.0);
        let mut runs = 0;
        for own in [100, 200, 250] {
            for gap in [400, 600, 820, 1_000] {
                for spacing in [1, 15, 30, 60] {
                    for over in 0..40_u8 {
                        let target = 30.0 + f32::from(over) * 0.3;
                        let readings = || with_backlog(own, gap, spacing);
                        let main = cup_at_stop_on(false, config, target, readings(), cup);
                        let kept = cup_at_stop_on(true, config, target, readings(), cup);
                        assert_eq!(
                            kept, main,
                            "{own} ms, {gap} ms gap, {spacing} ms, {target} g"
                        );
                        runs += 1;
                    }
                }
            }
        }
        assert!(runs > 1_000);
    }

    /// #1166 review: a scale that relinks quickly, at another pace. The old
    /// link's interval (250 ms) read the new one's live readings (100 ms)
    /// after a pause as a backlog; the interval now counts only readings
    /// from the new link, and needs five of them.
    #[test]
    fn a_relinked_scale_starts_its_interval_again() {
        let cup = |t: u64| 20.0 + 4.0 * (ms(t).as_secs_f32() - 8.0);
        let targets = |target| StopTargets {
            weight: Some(target),
            volume: None,
            max_time: None,
        };
        let config = StopConfig {
            weight_lead: Duration::from_millis(750),
            ..immediate_config()
        };
        let old = (0..=12_u64).map(|n| 5_000 + 250 * n);
        let new = [8_500, 8_600, 8_700, 8_800]
            .into_iter()
            .chain((0..100).map(|n| 9_600 + 100 * n));
        for over in 0..30_u8 {
            let target = 34.0 + f32::from(over) * 0.3;
            let at = |kept: bool| {
                let mut stop = AutoStop::new(targets(target), config, Duration::ZERO);
                if !kept {
                    stop.flow = FlowEstimator::new(config.flow_algorithm);
                    stop.lead_window = FlowEstimator::new(config.flow_algorithm);
                }
                for t in old.clone() {
                    assert!(stop.on_weight(cup(t), ms(t)).is_none());
                }
                stop.scale_relinked();
                new.clone()
                    .find(|&t| stop.on_weight(cup(t), ms(t)).is_some())
                    .map(cup)
            };
            assert_eq!(at(true), at(false), "{target} g");
        }
    }

    /// #1111: a pour that starts during the stall. The cup was flat at 30 g,
    /// so the backlog alone says the target is near, and each of its readings
    /// counts. Passes on the version before #1111 too: it pins that no
    /// reading is dropped, which stopped a 36 g shot at 46 g.
    #[test]
    fn a_backlog_already_over_the_target_stops_the_shot() {
        let cup = |t: u64| 30.0 + 4.0 * (ms(t).as_secs_f32() - 10.0).max(0.0);
        let (at, _) = cup_at_stop(36.0, with_backlog(100, 1_500, 60), cup);
        assert!(at < 38.5, "{at} g");
    }

    /// #1111: a 5 Hz scale that comes back at a faster pace, its readings
    /// live. Passes on the version before #1111 too: it pins that they count
    /// from the first. Ignored as a backlog, they let a 36 g shot run to 41 g
    /// after a 610 ms gap, and to over 50 g after 2 s.
    #[test]
    fn live_readings_at_a_new_pace_stop_the_shot_in_time() {
        for (gap, starts) in [(610, 10_000), (2_000, 12_000)] {
            let cup = |t: u64| 30.0 + 4.0 * ms(t.saturating_sub(starts)).as_secs_f32();
            let before = (8_000..=10_000).step_by(200);
            let after = (10_000 + gap..40_000).step_by(145);
            let readings = before.chain(after).map(|t| (t, t));
            let (at, _) = cup_at_stop(36.0, readings, cup);
            assert!((34.0..37.0).contains(&at), "{at} g after a {gap} ms gap");
        }
    }

    /// #1111: a 250 ms scale quiet for 800 ms keeps its history, so its
    /// backlog isn't spaced. Passes on the version before #1111 too: it pins
    /// the rule's scope, as spacing there stopped the shot 2.2 g early.
    #[test]
    fn a_short_stall_keeps_its_history_and_its_stop() {
        let cup = |t: u64| 26.0 + 5.0 * (ms(t).as_secs_f32() - 10.0);
        let (at, cleared) = cup_at_stop(36.0, with_backlog(250, 800, 1), cup);
        assert!(!cleared);
        // The target less the pour's 3.75 g of look-ahead.
        assert!((at - 32.25).abs() < 0.05, "{at} g");
    }

    #[test]
    fn saw_stops_when_weight_reaches_the_target() {
        let targets = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        assert_eq!(stop.on_weight(35.0, ms(1000)), None);
        assert_eq!(stop.on_weight(36.0, ms(2000)), Some(StopReason::Weight));
    }

    #[test]
    fn saw_predicts_ahead_using_mass_flow() {
        let targets = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let config = StopConfig {
            weight_lead: Duration::from_secs(1),
            ..immediate_config()
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        // First reading: no flow estimate yet, well under target.
        assert_eq!(stop.on_weight(30.0, ms(1000)), None);
        // +4 g in 1 s -> 4 g/s; projected 34 + 4*1.0 = 38 >= 36 -> stop early.
        assert_eq!(stop.on_weight(34.0, ms(2000)), Some(StopReason::Weight));
    }

    /// REVIEW-454 Q2: a step near the band between two live readings is no
    /// pour. The weight keeps it, but the lead's flow doesn't, so a window
    /// only a few readings long, as after a return, doesn't read it as a burst
    /// of flow and stop the shot early.
    #[test]
    fn a_step_off_the_trend_stays_out_of_the_lead() {
        let targets = StopTargets {
            weight: Some(18.0),
            volume: None,
            max_time: None,
        };
        let config = StopConfig {
            weight_lead: Duration::from_secs(1),
            ..immediate_config()
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        // The scale back at 10 Hz on a cup filling at 2 g/s.
        let mut g = 9.2;
        for t in (100..=700).step_by(100) {
            assert_eq!(stop.on_weight(g, ms(t)), None);
            g += 0.2;
        }
        // A 4 g hand on the cup: inside the 4.2 g band, so the gate passes it.
        for t in (800..=1_200).step_by(100) {
            assert_eq!(stop.on_weight(g + 4.0, ms(t)), None, "at {t} ms");
            g += 0.2;
        }
        assert!(stop.lead_g() < 2.5, "lead {} g", stop.lead_g());
    }

    #[test]
    fn saw_does_not_fire_before_the_arming_delay() {
        let targets = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let config = StopConfig {
            arming_delay: ms(5_000),
            ..immediate_config()
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        assert_eq!(stop.on_weight(40.0, ms(1_000)), None); // over target, but not armed
        assert_eq!(stop.on_weight(40.0, ms(6_000)), Some(StopReason::Weight));
    }

    #[test]
    fn saw_ignores_a_weight_spike_via_the_estimator() {
        let targets = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        // A slow ramp whose trend sits near 32 g — comfortably under target.
        for (weight, now) in [
            (30.0, ms(0)),
            (30.5, ms(100)),
            (31.0, ms(200)),
            (31.5, ms(300)),
            (32.0, ms(400)),
        ] {
            assert_eq!(stop.on_weight(weight, now), None);
        }
        // A 1000 g vibration spike must not trip SAW — the estimator rejects it.
        assert_eq!(stop.on_weight(1000.0, ms(500)), None);
    }

    #[test]
    fn saw_works_with_the_offset_median_algorithm() {
        let targets = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let config = StopConfig {
            flow_algorithm: FlowAlgorithm::OffsetMedian,
            ..immediate_config()
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        // A ramp climbing past the target eventually trips SAW.
        let triggered = (0..20u8).any(|k| {
            stop.on_weight(30.0 + f32::from(k), ms(u64::from(k) * 100)) == Some(StopReason::Weight)
        });
        assert!(triggered);
    }

    #[test]
    fn sav_stops_when_dispensed_volume_reaches_the_target() {
        let targets = StopTargets {
            weight: None,
            volume: Some(36.0),
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        // Below the target → no stop.
        assert_eq!(stop.on_sample(&sample_with_flow(4.0), ms(1_000), 4.0), None);
        // At/past the target → SAV fires.
        assert_eq!(
            stop.on_sample(&sample_with_flow(4.0), ms(10_000), 36.0),
            Some(StopReason::Volume)
        );
    }

    #[test]
    fn auto_stop_fires_only_once() {
        let targets = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        assert_eq!(stop.on_weight(40.0, ms(1000)), Some(StopReason::Weight));
        assert_eq!(stop.on_weight(50.0, ms(2000)), None);
        assert!(stop.has_triggered());
    }

    #[test]
    fn set_targets_swaps_in_a_weight_target_mid_shot() {
        // Armed with max-time only (the always-set leg) — the issue #15
        // shape, where the scale registers after arming.
        let mut stop = AutoStop::new(
            StopTargets {
                weight: None,
                volume: None,
                max_time: Some(45.0),
            },
            immediate_config(),
            Duration::ZERO,
        );
        assert_eq!(stop.on_weight(40.0, ms(1_000)), None);
        stop.set_targets(StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: Some(45.0),
        });
        assert_eq!(stop.on_weight(40.0, ms(2_000)), Some(StopReason::Weight));
    }

    #[test]
    fn disabled_targets_never_trigger() {
        let targets = StopTargets {
            weight: None,
            volume: None,
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        assert_eq!(stop.on_weight(999.0, ms(1000)), None);
        assert_eq!(stop.on_sample(&sample_with_flow(99.0), ms(2000), 0.0), None);
        assert!(!stop.has_triggered());
    }

    #[test]
    fn with_legacy_lead_sums_the_four_terms() {
        // 0.15 setting + 0.50 sensor lag + 0.1 DE1 lag; Theil–Sen adds none.
        let config = StopConfig::with_legacy_lead(
            Duration::from_millis(150),
            Duration::from_millis(500),
            FlowAlgorithm::TheilSen,
        );
        assert_eq!(config.weight_lead, Duration::from_millis(750));
        assert_eq!(config.flow_algorithm, FlowAlgorithm::TheilSen);
    }

    #[test]
    fn max_time_stops_the_shot_via_on_weight() {
        let targets = StopTargets {
            weight: None,
            volume: None,
            max_time: Some(30.0),
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        assert_eq!(stop.on_weight(10.0, ms(29_000)), None);
        assert_eq!(stop.on_weight(10.0, ms(30_000)), Some(StopReason::MaxTime));
    }

    #[test]
    fn max_time_stops_the_shot_via_on_sample() {
        let targets = StopTargets {
            weight: None,
            volume: None,
            max_time: Some(60.0),
        };
        let mut stop = AutoStop::new(targets, immediate_config(), ms(1_000));
        assert_eq!(
            stop.on_sample(&sample_with_flow(2.0), ms(30_000), 0.0),
            None
        );
        assert_eq!(
            stop.on_sample(&sample_with_flow(2.0), ms(61_000), 0.0),
            Some(StopReason::MaxTime)
        );
    }

    #[test]
    fn max_time_ignores_the_arming_delay() {
        // A max_time shorter than the arming delay must still fire.
        let targets = StopTargets {
            weight: None,
            volume: None,
            max_time: Some(2.0),
        };
        let config = StopConfig {
            arming_delay: ms(5_000),
            ..immediate_config()
        };
        let mut stop = AutoStop::new(targets, config, Duration::ZERO);
        assert_eq!(stop.on_weight(10.0, ms(2_000)), Some(StopReason::MaxTime));
    }

    #[test]
    fn max_time_fires_only_once() {
        let targets = StopTargets {
            weight: None,
            volume: None,
            max_time: Some(10.0),
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        assert_eq!(stop.on_weight(10.0, ms(10_000)), Some(StopReason::MaxTime));
        assert_eq!(stop.on_weight(10.0, ms(20_000)), None);
        assert!(stop.has_triggered());
    }

    #[test]
    fn offset_median_adds_its_lag_to_the_lead() {
        let stop_weight_before = Duration::from_millis(150);
        let scale_lag = Duration::from_millis(500);
        let theil_sen =
            StopConfig::with_legacy_lead(stop_weight_before, scale_lag, FlowAlgorithm::TheilSen);
        let offset_median = StopConfig::with_legacy_lead(
            stop_weight_before,
            scale_lag,
            FlowAlgorithm::OffsetMedian,
        );
        assert_eq!(
            offset_median.weight_lead - theil_sen.weight_lead,
            OFFSET_MEDIAN_LAG,
        );
    }

    #[test]
    fn sav_counts_espresso_pour_only() {
        // de1app: preinfusion substate -> preinfusion_volume, pouring ->
        // pour_volume; SAV compares pour_volume.
        assert!(!sav_counts_volume(
            MachineState::Espresso,
            SubState::Preinfusion
        ));
        assert!(sav_counts_volume(MachineState::Espresso, SubState::Pouring));
        assert!(
            sav_counts_volume(MachineState::Espresso, SubState::Unknown),
            "an unknown substate counts as flowing"
        );
        // Pre-flow and ending substates count toward neither.
        for sub in [
            SubState::Heating,
            SubState::FinalHeating,
            SubState::Stabilising,
            SubState::Ending,
        ] {
            assert!(!sav_counts_volume(MachineState::Espresso, sub), "{sub:?}");
        }
        // Outside Espresso (hot water) every sample counts.
        assert!(sav_counts_volume(MachineState::HotWater, SubState::Pouring));
    }

    #[test]
    fn sav_compares_the_pour_volume_it_is_given() {
        let targets = StopTargets {
            weight: None,
            volume: Some(36.0),
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        let s = sample_with_flow(4.0);
        // 50 ml dispensed in total, but only 20 ml of it pour: no stop.
        assert_eq!(stop.on_sample(&s, ms(1_000), 20.0), None);
        assert_eq!(
            stop.on_sample(&s, ms(2_000), 36.0),
            Some(StopReason::Volume)
        );
    }

    fn intent(weight: Option<f32>, limit: Option<f32>, max_time: Option<f32>) -> StopIntent {
        StopIntent {
            weight,
            volume_limit: limit,
            max_time,
            volume_stop_with_scale: false,
            limit_from_ml: 0.0,
            flow_estimate: false,
            flow_estimate_latched: false,
            blind_bound: None,
            no_scale_bound: None,
            estimate_kept_g: None,
        }
    }

    fn legs(intent: StopIntent, authority: WeightAuthority, scale_gone: bool) -> ResolvedLegs {
        let refused = match authority {
            WeightAuthority::Refused(why) => Some(why),
            _ => None,
        };
        resolve_legs(
            intent,
            LegContext {
                authority,
                scale_gone,
                refused,
            },
        )
    }

    fn last(weight_g: f32, pour_ml: f32) -> LastTrusted {
        LastTrusted {
            weight_g,
            pour_ml,
            at: Duration::ZERO,
        }
    }

    /// §3.5: under `Lost` the estimate stands in for weight, and a limit
    /// stays down unless the user races both.
    #[test]
    fn lost_weight_is_estimated_and_keeps_the_limit_down() {
        let lost = WeightAuthority::Lost(last(20.0, 40.0));
        let i = intent(Some(36.0), Some(36.0), None);
        let l = legs(i, lost, false);
        assert_eq!(l.weight, None);
        assert_eq!(
            l.estimated,
            Some(EstimatedLeg {
                target_g: 36.0,
                last: last(20.0, 40.0)
            })
        );
        assert_eq!(l.volume, None, "no limit under Lost");
        assert_eq!(l.blocked, Some(Blocked::ScaleLost));
        assert_eq!(l.note(), Some("Estimating, scale stopped reporting"));
        let racing = StopIntent {
            volume_stop_with_scale: true,
            ..i
        };
        assert_eq!(legs(racing, lost, false).volume, Some(36.0));
        // A re-zeroed return keeps estimating, under its own reason.
        let rezeroed = resolve_legs(
            i,
            LegContext {
                authority: lost,
                scale_gone: false,
                refused: Some(Blocked::ScaleRezeroed),
            },
        );
        assert_eq!(rezeroed.note(), Some("Estimating, scale re-zeroed"));
        // No target, nothing to estimate.
        assert_eq!(legs(intent(None, None, None), lost, false).estimated, None);
    }

    /// With no scale and the opt-in, the flow estimate stands in for weight
    /// and the limit stays down unless raced; without the opt-in, or with any
    /// scale connected, nothing changes.
    #[test]
    fn no_scale_with_the_opt_in_stops_on_the_flow_estimate() {
        let no_scale = WeightAuthority::Refused(Blocked::NoScale);
        let i = StopIntent {
            flow_estimate: true,
            ..intent(Some(36.0), Some(36.0), None)
        };
        let l = legs(i, no_scale, false);
        assert_eq!(l.flow_weight, Some(36.0));
        assert_eq!(l.weight, None);
        assert_eq!(
            l.volume,
            Some(espresso_backstop_ml(Some(36.0), 36.0)),
            "the limit is off, as with a scale, and the backstop stays"
        );
        assert_eq!(l.blocked, Some(Blocked::NoScale));
        assert_eq!(l.note(), Some(FLOW_ESTIMATE_NOTE));
        let racing = StopIntent {
            volume_stop_with_scale: true,
            ..i
        };
        assert_eq!(legs(racing, no_scale, false).volume, Some(36.0));
        // Off by default: the limit, as before.
        let off = legs(intent(Some(36.0), Some(36.0), None), no_scale, false);
        assert_eq!(off.flow_weight, None);
        assert_eq!(off.volume, Some(36.0));
        assert_eq!(off.note(), Some("no scale"));
        // A scale that is connected but quiet is not "no scale".
        let silent = legs(i, WeightAuthority::Refused(Blocked::ScaleSilent), false);
        assert_eq!(silent.flow_weight, None);
        // ... unless the leg already stood in this session: a scale that
        // connected since keeps it until the scale is trusted.
        let latched = StopIntent {
            flow_estimate_latched: true,
            ..i
        };
        assert_eq!(
            legs(latched, WeightAuthority::Pending, false).flow_weight,
            Some(36.0)
        );
        assert_eq!(
            legs(latched, WeightAuthority::Pending, false).volume,
            l.volume
        );
        assert_eq!(
            legs(latched, WeightAuthority::Trusted, false).flow_weight,
            None
        );
        assert_eq!(legs(i, WeightAuthority::Trusted, false).flow_weight, None);
        // No target, nothing to stop at.
        let none = StopIntent {
            flow_estimate: true,
            ..intent(None, Some(36.0), None)
        };
        assert_eq!(legs(none, no_scale, false).flow_weight, None);
    }

    /// #778: a no-scale shot on the opt-in stops on the water leg, its
    /// ledger's bound before the default, reported as the flow estimate.
    #[test]
    fn a_no_scale_shot_stops_on_the_water_as_the_flow_estimate() {
        let no_scale = WeightAuthority::Refused(Blocked::NoScale);
        let ledger = crate::retention_fit::BlindBound {
            high_g: 27.0,
            most_g: 27.0,
            floor_g: 23.1,
            margin: true,
        };
        let i = StopIntent {
            flow_estimate: true,
            no_scale_bound: crate::retention_fit::no_scale_default_bound(18.0),
            ..intent(Some(36.0), None, None)
        };
        let l = legs(i, no_scale, false);
        assert_eq!(l.water.map(|w| w.reason), Some(StopReason::FlowEstimate));
        assert!((l.water.expect("a leg").at_g - (36.0 + 17.1 + 15.0)).abs() < 1e-3);
        let with_ledger = StopIntent {
            blind_bound: Some(ledger),
            ..i
        };
        assert_eq!(
            legs(with_ledger, no_scale, false).water.map(|w| w.at_g),
            Some(68.0)
        );
        // Never before the cup the estimate shows reaches the target: a
        // learned base above the bound's keeps the stop there.
        let learned = StopIntent {
            blind_bound: Some(ledger),
            estimate_kept_g: Some(17.1 + 15.0),
            ..i
        };
        assert!(
            (legs(learned, no_scale, false).water.expect("a leg").at_g - (36.0 + 32.1)).abs()
                < 1e-3
        );
        // Without the opt-in, no water leg: the volume limit as before.
        let off = StopIntent {
            flow_estimate: false,
            ..i
        };
        assert_eq!(legs(off, no_scale, false).water, None);
    }

    /// §3.5: disturbed before the gate is `Blind`, and gets the backstop at
    /// once, not on a blip.
    #[test]
    fn a_disturbance_before_the_gate_gets_the_backstop() {
        let l = resolve_legs(
            intent(Some(36.0), None, None),
            LegContext {
                authority: WeightAuthority::Blind,
                scale_gone: false,
                refused: Some(Blocked::ScaleDisturbed),
            },
        );
        assert_eq!(l.volume, Some(114.0));
        assert_eq!(l.blocked, Some(Blocked::ScaleDisturbed));
        assert_eq!(
            l.note(),
            Some("Scale disturbed. Crema will stop by water volume.")
        );
    }

    /// The estimate fires at `last.pour + (target − lead − last.weight)`,
    /// with the lead the weight leg had at its last live reading, as
    /// `EstimatedWeight`, and records no drip-learning capture.
    #[test]
    fn the_estimate_finishes_the_remainder_short_by_the_lead() {
        let config = StopConfig {
            weight_lead: Duration::from_secs(1),
            arming_delay: Duration::ZERO,
            ..StopConfig::default()
        };
        let weight = StopTargets {
            weight: Some(36.0),
            volume: None,
            max_time: None,
        };
        let mut stop = AutoStop::new(weight, config, Duration::ZERO);
        // 2 g/s into the cup, up to 20 g.
        for i in 0..=100u64 {
            #[allow(clippy::cast_precision_loss)]
            let g = i as f32 * 0.2;
            assert_eq!(stop.on_weight(g, ms(i * 100)), None);
        }
        let lead = stop.lead_g();
        assert!((1.5..2.5).contains(&lead), "lead {lead} g");
        // The scale is lost: weight off, the estimate on.
        stop.set_targets(StopTargets {
            weight: None,
            ..weight
        });
        stop.set_estimate(Some(EstimatedLeg {
            target_g: 36.0,
            last: last(20.0, 40.0),
        }));
        let at = 40.0 + (36.0 - lead - 20.0);
        let sample = sample_with_flow(2.0);
        assert_eq!(stop.on_sample(&sample, ms(11_000), at - 0.1), None);
        assert_eq!(
            stop.on_sample(&sample, ms(11_100), at),
            Some(StopReason::EstimatedWeight)
        );
        assert_eq!(stop.stop_capture(), None, "never trains the drip model");
    }

    #[test]
    fn weight_is_live_only_when_trusted() {
        use WeightAuthority::{Blind, Pending, Refused, Trusted};
        let i = intent(Some(36.0), None, None);
        assert_eq!(legs(i, Trusted, false).weight, Some(36.0));
        for authority in [Pending, Blind, Refused(Blocked::NoScale)] {
            assert_eq!(legs(i, authority, false).weight, None, "{authority:?}");
        }
    }

    #[test]
    fn the_volume_limit_stands_down_behind_trusted_or_blind_weight() {
        use WeightAuthority::{Blind, Pending, Refused, Trusted};
        let i = intent(Some(36.0), Some(36.0), None);
        assert_eq!(legs(i, Trusted, false).volume, None);
        assert_eq!(legs(i, Blind, false).volume, None, "a blip never rearms it");
        assert_eq!(legs(i, Pending, false).volume, Some(36.0));
        assert_eq!(
            legs(i, Refused(Blocked::ScaleSilent), false).volume,
            Some(36.0)
        );
        // No weight target, or the user races both: the limit is live.
        assert_eq!(
            legs(intent(None, Some(36.0), None), Trusted, false).volume,
            Some(36.0)
        );
        let racing = StopIntent {
            volume_stop_with_scale: true,
            ..i
        };
        assert_eq!(legs(racing, Trusted, false).volume, Some(36.0));
    }

    /// #753: wherever the backstop stands for a blind weight target, the
    /// machine's bound adds a water leg at `target + bound`; the backstop
    /// stays behind it. Nowhere else.
    #[test]
    fn a_blind_target_gets_the_water_leg_with_a_bound() {
        // 27 g kept out at the 90th percentile and at most: 63 g of water
        // plus the 5 g margin.
        let i = StopIntent {
            blind_bound: Some(crate::retention_fit::BlindBound {
                high_g: 27.0,
                most_g: 27.0,
                floor_g: 23.1,
                margin: true,
            }),
            ..intent(Some(36.0), None, None)
        };
        let gone = legs(i, WeightAuthority::Blind, true);
        assert_eq!(gone.water.map(|w| w.at_g), Some(68.0));
        assert_eq!(gone.water.map(|w| w.reason), Some(StopReason::Volume));
        assert_eq!(gone.volume, Some(114.0), "the backstop stays");
        let disturbed = resolve_legs(
            i,
            LegContext {
                authority: WeightAuthority::Blind,
                scale_gone: false,
                refused: Some(Blocked::ScaleDisturbed),
            },
        );
        assert_eq!(disturbed.water.map(|w| w.at_g), Some(68.0));
        let unseen = legs(i, WeightAuthority::Refused(Blocked::BeganUnseen), false);
        assert_eq!(unseen.water.map(|w| w.at_g), Some(68.0));
        // #753 step 2: every refusal but no scale, and a blip, gets it, with a
        // max time or a limit set too: the leg is late-only.
        for why in [
            Blocked::UntaredCup,
            Blocked::ScaleNotTared,
            Blocked::ScaleRezeroed,
            Blocked::ScaleSilent,
        ] {
            let timed = StopIntent {
                max_time: Some(60.0),
                volume_limit: Some(40.0),
                ..i
            };
            let l = legs(timed, WeightAuthority::Refused(why), false);
            assert_eq!(l.water.map(|w| w.at_g), Some(68.0), "{why:?}");
        }
        assert_eq!(
            legs(i, WeightAuthority::Blind, false).water.map(|w| w.at_g),
            Some(68.0)
        );
        // No scale is the flow estimate's; trusted weight, the estimate, or no
        // bound: no water leg.
        assert_eq!(
            legs(i, WeightAuthority::Refused(Blocked::NoScale), false).water,
            None
        );
        assert_eq!(legs(i, WeightAuthority::Trusted, false).water, None);
        let lost = WeightAuthority::Lost(LastTrusted {
            weight_g: 20.0,
            pour_ml: 30.0,
            at: Duration::ZERO,
        });
        assert_eq!(legs(i, lost, false).water, None);
        assert_eq!(
            legs(intent(Some(36.0), None, None), WeightAuthority::Blind, true).water,
            None
        );
    }

    #[test]
    fn the_water_leg_fires_on_the_water_alone() {
        let targets = StopTargets {
            weight: None,
            volume: Some(114.0),
            max_time: None,
        };
        let mut stop = AutoStop::new(targets, immediate_config(), Duration::ZERO);
        let leg = WaterLeg {
            at_g: 63.0,
            reason: StopReason::Volume,
        };
        assert_eq!(stop.on_water(62.9, leg, ms(10_000)), None);
        assert_eq!(
            stop.on_water(63.0, leg, ms(10_100)),
            Some(StopReason::Volume)
        );
        assert_eq!(stop.on_water(80.0, leg, ms(10_200)), None, "once");
    }

    #[test]
    fn blind_with_the_link_gone_stops_at_the_backstop() {
        let i = intent(Some(36.0), Some(36.0), None);
        assert_eq!(legs(i, WeightAuthority::Blind, true).volume, Some(114.0));
        assert_eq!(
            legs(i, WeightAuthority::Blind, true).blocked,
            Some(Blocked::ScaleLost)
        );
        // A blip: no backstop and no note.
        assert_eq!(legs(i, WeightAuthority::Blind, false).volume, None);
        assert_eq!(legs(i, WeightAuthority::Blind, false).blocked, None);
        // A limit over the backstop stands.
        let high = intent(Some(36.0), Some(150.0), None);
        assert_eq!(legs(high, WeightAuthority::Blind, true).volume, Some(150.0));
        // Quiet before the gate, the session refused for good (#753 step 2):
        // the backstop at once, with the reason, though the link is back.
        let lost = resolve_legs(
            i,
            LegContext {
                authority: WeightAuthority::Blind,
                scale_gone: false,
                refused: Some(Blocked::ScaleLost),
            },
        );
        assert_eq!(lost.volume, Some(114.0));
        assert_eq!(lost.blocked, Some(Blocked::ScaleLost));
    }

    /// #753 step 2: an untared cup that never settled gets the backstop when
    /// nothing else bounds the shot (an outage over first flow left one to run
    /// to the profile's end, #787), and the limit or the max time when set.
    #[test]
    fn an_untared_cup_with_no_limits_gets_the_backstop() {
        let untared = WeightAuthority::Refused(Blocked::UntaredCup);
        assert_eq!(
            legs(intent(Some(36.0), None, None), untared, false).volume,
            Some(114.0)
        );
        assert_eq!(
            legs(intent(Some(36.0), Some(40.0), None), untared, false).volume,
            Some(40.0)
        );
        let timed = intent(Some(36.0), None, Some(60.0));
        assert_eq!(legs(timed, untared, false).volume, None);
        assert_eq!(legs(timed, untared, false).max_time, Some(60.0));
    }

    #[test]
    fn an_unseen_session_with_no_limits_gets_the_backstop() {
        let unseen = WeightAuthority::Refused(Blocked::BeganUnseen);
        assert_eq!(
            legs(intent(Some(36.0), None, None), unseen, false).volume,
            Some(114.0)
        );
        assert_eq!(
            legs(intent(Some(36.0), Some(40.0), None), unseen, false).volume,
            Some(40.0)
        );
        assert_eq!(
            legs(intent(Some(36.0), None, Some(30.0)), unseen, false).volume,
            None
        );
        assert_eq!(legs(intent(None, None, None), unseen, false).volume, None);
    }

    #[test]
    fn a_refusal_is_the_blocked_reason() {
        let l = legs(
            intent(Some(36.0), None, None),
            WeightAuthority::Refused(Blocked::UntaredCup),
            false,
        );
        assert_eq!(l.blocked, Some(Blocked::UntaredCup));
        // The backstop bounds it (#753 step 2).
        assert_eq!(l.targets().map(|t| t.volume), Some(Some(114.0)));
    }
}
