//! One simulated session: the real core against the simulator.

use de1_app::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};
use de1_domain::session::ActiveMode;
use de1_domain::shot::ABORTED_MAX_DURATION_MS;
use de1_domain::{
    BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, CupField, CupInputs,
    FlowAlgorithm, FlowEstimator, StopReason,
};
use de1_protocol::{MachineState, ShotSample, ShotSettings, SubState, requested_state};
use std::time::Duration;

use crate::invariants::{Invariant, Violation};
use crate::sim::{
    De1Params, Reading, ScaleMode, ScalePace, SimCup, SimDe1, SimLane, SimLink, SimScale, Write,
};

/// The simulator's step.
const STEP_MS: u64 = 100;

/// How far past a band's edge a step still counts as accepted in the oracle's
/// unseen-load check, grams. The core judges a returning reading against a
/// band built from its own readings and the DE1's pour; the oracle rebuilds
/// that band from the true cup. The two differ by float error, so a step on
/// the edge can be accepted by the core and refused by the oracle. Inside
/// this margin the oracle takes the core's side (the load counts as unseen,
/// so I13 skips the session), rather than flag a float tie as an early stop.
/// 0.5 g is well under any load the generator draws (whole grams).
const BAND_AMBIGUITY_G: f32 = 0.5;
/// A DE1 sample every this long.
const SAMPLE_MS: u64 = 200;
/// The shells' tick.
const TICK_MS: u64 = 1_000;
/// How far from the target a weight stop may land: the no-early-stop and
/// no-late-stop tolerance (`INVARIANTS.md`).
const WEIGHT_TOLERANCE_G: f32 = 6.0;
/// I13-late judges a shot whose scale read the truth for this long before
/// the true cup reached the target, ms.
const TRUTH_BEFORE_TARGET_MS: u64 = 3_000;
/// A reading within this of the true cup is the truth, grams.
const TRUTH_G: f32 = 0.5;
/// A scale silent this long has stopped reading the truth, ms.
const TRUTH_GAP_MS: u64 = 1_000;

/// The model profile's own dose, grams (#658: a ratio's dose when none is
/// dialled).
const PROFILE_DOSE_G: f32 = 18.0;

/// The reply to the machine-model read, from the capture: a DE1 model 2.
const MODEL_READ: [u8; 20] = [
    0x04, 0x80, 0x00, 0x0C, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// An MMR read reply for `address` holding `value`.
fn mmr_reply(address: u32, value: u32) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x04;
    packet[1..4].copy_from_slice(&address.to_be_bytes()[1..]);
    packet[4..8].copy_from_slice(&value.to_le_bytes());
    packet
}

/// The flow multiplier register (#674).
const FLOW_MULT: [u8; 3] = [0x80, 0x38, 0x3C];

/// The DE1's `GhcInfo` (MMR `0x80381C`) read, answering `value`.
fn ghc_read(value: u32) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x04;
    packet[1..4].copy_from_slice(&[0x80, 0x38, 0x1C]);
    packet[4..8].copy_from_slice(&value.to_le_bytes());
    packet
}

/// Something that happens to the world.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Time passes.
    Advance {
        /// How long, ms.
        ms: u64,
    },
    /// A press at the group head.
    GroupHead(MachineState),
    /// On a machine that starts flows only from its group head, the user
    /// presses the button an app request lit, if one is still lit (#808).
    PressLit,
    /// How long the firmware keeps a button an app request lit: `None`,
    /// until pressed; `Some(ms)`, it goes out after that (review-739: we
    /// don't know which the firmware does, so the model draws both).
    FirmwareLitFor(Option<u64>),
    /// From now on the machine never answers the `GhcInfo` read (#811's
    /// machine): after the next reset or reconnect the core's policy stays
    /// `Unknown` whatever the machine is.
    GhcReadSilent,
    /// The user starts a shot in the app.
    AppStart {
        /// The profile's yield, grams.
        yield_g: f32,
    },
    /// The user taps Stop.
    UserStop,
    /// The user taps a mode in the app: Steam, Hot water or Flush.
    AppRequest(MachineState),
    /// The profile's yield changes.
    SetProfileTarget(Option<f32>),
    /// The user dials a yield, which clears a dialled ratio.
    Dial(Option<f32>),
    /// The user dials a ratio (the `x` of 1:x, #658), which clears a dialled
    /// yield: the yield is the dose × the ratio.
    DialRatio(Option<f32>),
    /// The profile's yield becomes a ratio (`Some`, ratio mode) or grams.
    SetProfileRatio(Option<f32>),
    /// The user types (or weighs) a dose, mid-shot too: a ratio target is
    /// frozen at the dose the shot started with.
    SetDose(Option<f32>),
    /// The volume limit changes.
    SetVolumeLimit(Option<f32>),
    /// The max shot time changes.
    SetMaxTime(Option<f32>),
    /// The steam heater target changes.
    SetSteamTarget(f32),
    /// The user turns auto-tare on or off.
    SetAutoTare(bool),
    /// A profile with a step weight goes active.
    SetStepWeight(Option<f32>),
    /// The scale starts misbehaving this way.
    Scale(ScaleMode),
    /// The scale stalls for good once a pouring espresso's true cup next
    /// reaches `grams`: a scale lost at a point in the pour rather than at an
    /// op's time, once.
    StallAt {
        /// The true cup, grams.
        grams: f32,
    },
    /// A load set on the cup for `ms`, or for good, that leaves the scale's
    /// mode and pace as they are: a touch or a spoon on a slow scale. A
    /// `Bump` or `StepUp` turns a slow scale healthy, so the model couldn't
    /// see a load on one that stays slow (#721's review).
    Load {
        /// The load, grams.
        grams: f32,
        /// How long it stays, ms; `None` for good.
        ms: Option<u64>,
    },
    /// The scale goes away.
    ScaleDisconnect,
    /// A scale connects.
    ScaleConnect,
    /// The scale's link drops while the scale keeps its own zero and keeps
    /// weighing: nothing it weighs or is sent crosses until
    /// [`Op::ScaleLinkUp`] (a reconnect with a real gap).
    ScaleLinkDown,
    /// The scale's link is back: the shells connect it to the core again, and
    /// its zero is the one it kept.
    ScaleLinkUp,
    /// Between shots, the user puts things right: anything set on the scale
    /// comes off, the scale reports as its pace does, a lost link is back,
    /// and a stall waiting at a point in the pour is dropped.
    ScaleHeal,
    /// The next tare write reaches the scale, which ignores it.
    LoseTare,
    /// The scale's tare latency becomes this, ms.
    SetTareLatency(u64),
    /// Requested-state writes get lost.
    LoseWrites(u32),
    /// Requested-state writes land twice.
    DuplicateWrites(u32),
    /// State reports get lost.
    LoseStates(u32),
    /// Samples stop while the scale stays up.
    MuteSamples {
        /// How long, ms.
        ms: u64,
    },
    /// The next write hangs in the lane.
    HangWrite,
    /// The two oldest queued writes swap.
    ReorderWrites,
    /// The next write lands late.
    DelayWrite {
        /// How late, ms.
        ms: u64,
    },
    /// The DE1 link drops.
    LinkDown {
        /// How long, ms.
        ms: u64,
    },
    /// The app restarts: a new core attaches to whatever is running.
    Attach,
    /// The user activates the other library profile (#674: a flow
    /// calibration write trigger; the two pour at different multipliers).
    SwitchProfile,
    /// The user turns "Stop on estimated weight without a scale" on or off
    /// (#588; with a learned retention, #675).
    FlowEstimateStop(bool),
    /// The DE1 link drops and the shell resets the core (Android's
    /// `bridge.reset()` on every DE1 disconnect), then reconnects: the core
    /// keeps its device links and this cup (#659).
    De1Reset,
    /// A dose scale connects (#664): it reports what is on its pan, 10 Hz.
    DoseScaleConnect,
    /// The dose scale's link drops.
    DoseScaleDrop,
    /// Grams on the dose scale's pan from now on: a weigh (or a re-weigh,
    /// mid-shot too), or 0 for lifting the cup off.
    DoseWeigh {
        /// The pan's load, grams.
        grams: f32,
    },
    /// The user keeps a milk jug ([`MILK_JUG_G`] empty, usually holding
    /// milk) in the container library and calibrates steam from milk weight
    /// on this DE1 (#847): a jug then placed on the cup scale and filled
    /// with milk sets the steam time. Only the steam-from-milk property and
    /// its pins draw it.
    MilkSetup,
    /// The user arms a milk drink (#855): a tap step, a Steam step for
    /// [`STEP_MILK_G`] at [`STEP_STEAM_C`], and a tap step that keeps the run
    /// going after it. Only the steam-from-milk property and its pins draw
    /// it, and [`Op::RecipeAct`].
    ArmMilkDrink,
    /// The user taps Start, Next, Skip, End, Pause or Resume on the run's
    /// current step; refused when it doesn't apply.
    RecipeAct(de1_domain::RunActionKind),
    /// The user taps −5 s on the running Steam card (#848).
    SteamStopSooner,
    /// The user taps Top up 5 s (#848); nothing unless it is offered.
    SteamTopUp,
    /// The steam calibration sheet opens or closes (#848).
    SteamCalibrating(bool),
}

/// The milk [`Op::ArmMilkDrink`]'s Steam step asks for, grams.
pub const STEP_MILK_G: f32 = 110.0;
/// The heater temperature its Steam step asks for, °C: above the user's.
pub const STEP_STEAM_C: f32 = 160.0;
/// Its Steam step.
const STEP_STEAM_ID: &str = "s_steam001";

/// The empty milk jug [`Op::MilkSetup`] keeps, grams.
pub const MILK_JUG_G: f32 = 320.0;

/// The oracle's dose reading (#664): a dose-scale capture in this cup.
#[derive(Debug, Clone, Copy, PartialEq)]
struct OracleWeigh {
    /// Grams.
    g: f32,
    /// Its place in the cup's dose order.
    seq: u64,
    /// A kept shot that started after it spent it.
    spent: bool,
    /// A shot start claimed it.
    claimed: bool,
}

/// The wall clock at the simulation's start, Unix ms: this cup's times are
/// wall-clock (#659), and a new core's clock starts over while the world's
/// doesn't.
const WALL_BASE_MS: u64 = 1_796_000_000_000;

/// How far from the aborted rule's 10 s the oracle trusts its own view of a
/// shot's duration, ms, to say whether it was kept.
const KEPT_MARGIN_MS: u64 = 1_000;

/// An espresso the oracle follows for this cup's end (#659), from world
/// facts: when it opened and stopped, and the cup at its stop.
#[derive(Debug, Clone)]
struct OracleShot {
    /// When the oracle saw it open, ms.
    opened_at: u64,
    /// When it first flowed (past the pre-flow substates), ms: the core
    /// times a shot from its flow.
    flowed_at: Option<u64>,
    /// The library profile it runs (the other one, or not).
    profile_b: bool,
    /// The core's view of it may differ from the oracle's: the link dropped
    /// or states were lost while it ran, it was replaced, its pour is
    /// unnamed, or a cleaning profile may be active. Its end is doubted.
    blurred: bool,
    /// At its stop: when, and the oracle's cup.
    stop: Option<OracleStop>,
    /// Where its dose comes from, by the oracle's own record at its open
    /// (#664); `None` when the oracle can't tell.
    dose_source: Option<de1_domain::DoseSource>,
    /// The core's own kept-or-not for it, from its `ShotCompleted`, where
    /// that came while the oracle still held it (#773): what decides the
    /// dose reading's spend when the oracle can't call it.
    core_kept: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
struct OracleStop {
    at: u64,
    cup: CupChanges,
    /// The core weighed the shot (a scale on it, the shot seen begin): its
    /// weight, which the oracle doesn't call, decides a short shot.
    weighed: bool,
}

/// What a run reached, to prove the generator isn't vacuous.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Espresso shots seen by the core.
    pub shots: u32,
    /// Hot-water or flush sessions.
    pub water: u32,
    /// Steam sessions.
    pub steam: u32,
    /// `StopTriggered`.
    pub stops: u32,
    /// `StopTriggered` on weight, estimated included.
    pub weight_stops: u32,
    /// `StopTriggered` on the estimate.
    pub estimated_stops: u32,
    /// `StopTriggered` on the no-scale flow estimate (#588, #675).
    pub flow_estimate_stops: u32,
    /// Espresso sessions with a load that changed while no readings arrived,
    /// which I13 skips (§3.5's known limit).
    pub unseen_loads: u32,
    /// `StopTriggered` on volume.
    pub volume_stops: u32,
    /// Honest espresso sessions whose scale went `Stall` or `Silent` after
    /// the gate, which I22 still judges.
    pub lost_judged: u32,
    /// `StopRetried`.
    pub retries: u32,
    /// `StopNotHonoured`.
    pub not_honoured: u32,
    /// `ReadState` commands.
    pub read_states: u32,
    /// `SkipToNext` writes.
    pub skips: u32,
    /// `Command::Stop`.
    pub stop_commands: u32,
    /// App starts tapped while another flow ran.
    pub starts_over_a_flow: u32,
    /// A user's held request released into a flow request.
    pub held_releases: u32,
    /// Sessions first seen flowing.
    pub unseen: u32,
    /// Espresso flows the core first heard on an unknown substate.
    pub unknown_flows: u32,
    /// New sessions in the same mode.
    pub replaced: u32,
    /// Weight stops on a ratio target (#658), which I13 judges at the dose
    /// locked at the shot's start.
    pub ratio_weight_stops: u32,
    /// Doses typed while an espresso was open (#658: its stop stays).
    pub mid_shot_doses: u32,
    /// Cups with dials ended by a kept shot (#659): the next shot's target
    /// is the profile's own.
    pub cups_ended: u32,
    /// Steam timeouts the core set that aren't the user's: from a milk weigh
    /// (#847) or a recipe's Steam step (#855).
    pub milk_times: u32,
    /// Top-ups asked for while offered (#848).
    pub top_ups: u32,
    /// Packets at a Steam step's heater temperature (#855).
    pub step_temps: u32,
    /// Steam steps a steam counted for (#855).
    pub steps_steamed: u32,
    /// Steam eco lifted (`SteamEcoModeChanged` to off).
    pub eco_lifts: u32,
    /// Idle-only packets the shell's guard held: the DE1 had left Idle while
    /// they waited (#847).
    pub idle_writes_held: u32,
    /// Dose-scale captures that became this cup's dose (#664).
    pub dose_captures: u32,
    /// Dose-scale captures made during a shot, held for the next.
    pub held_weighs: u32,
    /// Espresso sessions that opened on a weighed dose.
    pub weighed_shots: u32,
    /// Espresso shots I13-late judges: the scale read the truth for 3 s
    /// before the true cup reached the target (the realistic model).
    pub late_judged: u32,
    /// Espresso shots I30 judges at first flow: no scale anomaly the core
    /// could see by then.
    pub unblind_judged: u32,
    /// Blind volume stops (#753 step 2) I13-late judges: the water leg with
    /// a ledger, within its margin.
    pub blind_late_judged: u32,
    /// Bookoo tare episodes begun.
    pub bookoo_episodes: u32,
    /// Garbage readings the scale sent.
    pub garbage_readings: u32,
    /// Tares the scale ignored.
    pub lost_tares: u32,
    /// Tares.
    pub tares: u32,
    /// App flow requests a group-head-only machine armed instead of starting
    /// (#808).
    pub group_head_arms: u32,
    /// Presses of a button an app request lit (#808).
    pub lit_presses: u32,
    /// Of those, presses after the core's own wait gave up (60 s).
    pub late_lit_presses: u32,
    /// `ScaleStale`.
    pub stale: u32,
    /// `ScaleLinkDead`.
    pub dead: u32,
    /// Link drops.
    pub drops: u32,
    /// App starts accepted.
    pub starts: u32,
    /// App starts that reached Espresso.
    pub started: u32,
    /// Flow-multiplier writes the core sent (#674).
    pub flow_writes: u32,
    /// Flow-multiplier writes that landed while a shot ran.
    pub flow_writes_in_shot: u32,
    /// I13 judgements of a stop on a ratio target at the one dose the oracle
    /// knows (#773).
    pub ratio_i13_strict: u32,
    /// I13 judgements of a stop on a ratio target while the oracle can't
    /// tell whether the reading was spent (the core never gave its own
    /// verdict): judged at the lower of the two targets, the core's armed
    /// target checked to be one of them.
    pub ratio_i13_doubted: u32,
    /// Completed shots whose dose source I28 judged.
    pub i28_judged: u32,
    /// Completed shots I28 skipped: the oracle couldn't tell the source.
    /// The sum of the reasons below.
    pub i28_skipped: u32,
    /// ... the shot opened under a doubt (which cup applied, whether a
    /// reading was spent, an unseen start's claim), so it recorded none.
    pub i28_skipped_opened_in_doubt: u32,
    /// ... its end was blurred (states lost, the link down, replaced).
    pub i28_skipped_blurred: u32,
    /// ... a doubt arose while it ran, or the core is a mirror or unseen.
    pub i28_skipped_doubt_since: u32,
    /// Core verdicts that decided a reading's spend the oracle couldn't call.
    pub verdicts_adopted: u32,
}

/// Who a command came from, for I2 and I3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    User,
    /// The user's own Stop tap: with no session it is still a Stop (X60),
    /// so I2 allows it.
    StopTap,
    Core,
}

/// One session.
#[derive(Debug)]
pub struct World {
    core: CremaCore,
    /// The `GhcInfo` word the machine answers on each link's identity read,
    /// `None` for a read that never lands (#653's start policy).
    ghc_info: Option<u32>,
    /// The machine stopped answering the `GhcInfo` read ([`Op::GhcReadSilent`]).
    ghc_silent: bool,
    /// The flow whose group-head button an app request lit, and when, on a
    /// machine that starts flows only from its group head (#808).
    ghc_lit: Option<(MachineState, u64)>,
    /// How long a lit button stays lit ([`Op::FirmwareLitFor`]).
    ghc_lit_for_ms: Option<u64>,
    /// The flow the user last asked the app for (a tap, or a start's
    /// Espresso): I23 lets only that one out on a machine not known to take
    /// the app's start.
    user_flow: Option<MachineState>,
    /// The machine.
    pub de1: SimDe1,
    /// The cup.
    pub cup: SimCup,
    headspace_ml: f32,
    scale: Option<SimScale>,
    tare_latency_ms: u64,
    link: SimLink,
    lane: SimLane,
    now: u64,
    read_only: bool,
    pre_flush: bool,
    was_down: bool,
    /// A core made while the DE1's link was down (a relaunch or a reset out
    /// of reach) had no connect setup: the shell runs its full one, the
    /// identity table with it, when the link is back (#1053).
    attach_owed: bool,
    /// A state has reached the core on this link.
    state_heard_on_link: bool,
    /// An app start is pending.
    starting: bool,
    /// A user's request the core is holding for the profile-download guard:
    /// its release is still the user's.
    user_held: Option<u8>,
    /// The flow heard when Start was tapped, until the machine leaves it.
    start_from: Option<MachineState>,
    /// When the core last got a weight reading, ms.
    last_weight_ms: Option<u64>,
    /// Since when a flowing shot with a weight target has shown no live leg
    /// and no reason, ms.
    unguarded_since: Option<u64>,
    /// The open session has been heard past its pre-flow substates.
    flowed: bool,
    /// The user's auto-tare setting.
    auto_tare: bool,
    /// The hot-water dose, ml.
    hot_water_ml: f32,
    /// The frame of the last sample the core heard.
    last_sample_frame: Option<u8>,
    /// Back from an outage on a flowing shot: the frame before, when the state
    /// came back, and how long the link was down (`DESIGN.md` §3.3).
    return_check: Option<(Option<u8>, u64, u64)>,
    /// When the link last went down.
    down_at: Option<u64>,
    /// The tick the core asked for with `WakeAt`, ms, as a shell's one-shot
    /// timer.
    wake_at: Option<u64>,
    /// A state read the core asked for, due on the next step.
    read_requested: bool,
    /// The substate the core last heard.
    heard_sub: Option<SubState>,
    /// A sample split the session since the last state heard: the substate
    /// heard is the old flow's, so its wind-down isn't this one's.
    split_since_state: bool,
    /// The stop the core owes, by its writes: when the last `Stop` went out.
    owed_last: Option<u64>,
    /// The person's tap began the owed episode.
    owed_by_tap: bool,
    /// The person tapped Stop on a link that's back before the flow running
    /// was known: it's for that one.
    tap_for_current: bool,
    /// `Stop`s in this owed episode.
    stops_in_episode: u32,
    /// Samples the core heard at flow since the last `Stop`.
    flow_samples_since_stop: u32,
    /// `StopNotHonoured` since the episode or the link began.
    alerts: u32,
    /// I6's own reading of the session the core should have open.
    open_mode: Option<ActiveMode>,
    /// Whether that session began before the core saw it.
    unseen: bool,
    reported: Option<[u8; 2]>,
    heard: Option<MachineState>,
    /// The user's own steam timeout, as the world last gave it to the core:
    /// another one in a packet is a milk time (coverage only).
    user_steam_timeout: f32,
    /// A raced packet changed the DE1's steam timeout behind the core's
    /// back: I31's landing check waits for an idle-only packet or a read.
    settings_desync: bool,
    /// The output being taken answers an idle-only packet refused while the
    /// core heard Hot Water: a packet in it is the running pour's (#1508).
    refused_in_pour: bool,
    /// Shot samples the core has received.
    samples_heard: u32,
    /// Scale readings the core has received.
    weights_heard: u32,
    steam_target_c: f32,
    profile_target_g: Option<f32>,
    dial_g: Option<f32>,
    /// A dialled ratio (#658).
    dial_ratio: Option<f32>,
    /// The profile's own ratio, in ratio mode.
    profile_ratio: Option<f32>,
    /// A dialled dose.
    dose_g: Option<f32>,
    /// Whether the profile has been made the desired one yet: the core's cup
    /// set before it is on "no profile", and the first profile ends it.
    profile_sent: bool,
    /// Whether the oracle's cup was set on the profile (after it was sent).
    cup_on_profile: bool,
    /// The dose the open espresso started with: the oracle's own copy of the
    /// core's lock. 0 for no usable dose.
    dose_lock: Option<f32>,
    volume_limit_ml: Option<f32>,
    max_time_s: Option<f32>,
    step_weight_g: Option<f32>,
    sample_clock: u16,
    skips_since_sample: u32,
    stale_open: bool,
    dead_open: bool,
    stopped_this_flow: bool,
    /// The oracle saw a new session open in the same mode on the input in
    /// hand: I20 is checked once the core has it.
    replacing: bool,
    /// The core heard this espresso session flow on an unknown substate.
    unknown_flow: bool,
    /// A load moved on this espresso's scale where the core can't see it
    /// (§3.5's known limits): while no readings were arriving in a flowing
    /// session, before the gate, where `Tared` has no returning check; after
    /// it, only a load the returning check or the step band accepts. A load
    /// that moves in preheat is judged, a gap included: the step detector
    /// watches from the tare (#389). It reads as coffee, so I13 is skipped
    /// for the rest of the session: not only while the load stays,
    /// because once the core's gate opens with the load in its reading, `last`
    /// carries it, and when the load lifts the estimate counts from there (the
    /// model shrank that to a true 29.8 g of 36). A load seen arriving on a
    /// live reading, or one the core refuses, is judged.
    unseen_load: bool,
    /// A scale connected since the last reading: its first reading is a
    /// return with nothing before it, as the core sees it.
    scale_fresh: bool,
    /// The scale's link is down while the scale itself carries on
    /// ([`Op::ScaleLinkDown`]).
    scale_link_down: bool,
    /// The puck's retention beyond 0.95 × the dose, per machine, g, the dose
    /// really in the basket, g, and the generator of each shot's noise on
    /// it: `None` for no puck at all.
    retention: Option<(f32, f32, u64)>,
    /// The realistic model's oracle: I13 judges every single-fault shot,
    /// unseen loads included, and I13-late is checked.
    strict: bool,
    /// I13-late's session: as [`Self::honest`], but a scale disturbance
    /// doesn't end it. The DE1's link stayed up with its states and samples
    /// heard, and the target stayed put, since the session opened.
    de1_honest: bool,
    /// A report of water already moving was lost since the core last heard
    /// the machine rest (Idle or Sleep): a session it opens now began before
    /// it heard it, so it isn't heard from its start (#891).
    lost_since_rest: bool,
    /// Since when every reading has been the truth when weighed, with no gap
    /// over [`TRUTH_GAP_MS`] between weighings: a backlog arriving late still
    /// counts as the truth it weighed.
    truth_since: Option<u64>,
    /// When the last reading was weighed, ms.
    last_weighed_ms: Option<u64>,
    /// I13-late judges this session: the true cup reached the target after
    /// the scale had read the truth for [`TRUTH_BEFORE_TARGET_MS`].
    late_due: Option<bool>,
    /// I13-late already fired on this session.
    late_failed: bool,
    /// Since when the pour has stood past a refused session's volume leg
    /// with no stop asked for, ms (I13-late's outer bound).
    overrun_since: Option<(u64, u32)>,
    /// The water the current pour kept out of the cup, ml: the headspace, or
    /// an espresso's puck where that holds more.
    pour_kept_ml: f32,
    /// When a scale op last took effect, or will end (a load with a
    /// duration), ms: I30 counts any from 3 s before first flow as an anomaly.
    scale_changed_ms: Option<u64>,
    /// When this espresso first flowed, by the oracle, ms.
    flow_at_ms: Option<u64>,
    /// I30: an anomaly the core could have seen, by the oracle's over-count.
    anomaly_seen: bool,
    /// I30 already fired on this session.
    blind_failed: bool,
    /// The core reported a flow estimate this session: it counts the water
    /// the blind leg (#753) stops on. With none (no dose, or a profile that
    /// isn't an espresso's), no water leg can stand.
    estimate_seen: bool,
    /// I30: when the last scale delivery gap the core could see ended, ms.
    delivery_gap_ms: Option<u64>,
    /// I30: a scale connected or its link came up since the session opened.
    connected_in_session: bool,
    /// I30: a tare was still in flight (or lost) at first flow.
    tare_at_flow: bool,
    /// The oracle's gate: since when the true cup has held 5 g with the
    /// scale reporting, and whether that held 1 s.
    gate_since: Option<u64>,
    gate_seen: bool,
    /// When the oracle's gate opened, ms.
    gate_at_ms: Option<u64>,
    /// An anomaly the core could see came before the gate, or within 2 s of
    /// the oracle's (the core's gate needs a fresh sample and scale flow, so
    /// it can open later): the core may be blind (#753 step 2), and its water
    /// leg stops past the target by its margin. I13-late's no-stop check then
    /// waits for that margin too.
    blind_due: bool,
    /// I22's gate, by the design's rule (§3.4): net 5 g and the scale's flow
    /// 0.5 g/s on every reading, held 1 s, with the flow estimated from every
    /// reading since the session's tare and never restarted on a return. It
    /// says when an honest scale's session must have left `Tared`, so a scale
    /// lost after it is the estimate's to finish (REVIEW-414 M1). `gate_seen`
    /// is I13's coarser view, which ignores the flow.
    trust_flow: FlowEstimator,
    /// Since when, and the reading then: the cup must gain 0.5 g over the
    /// hold, as the core's gate asks (#1080).
    trust_since: Option<(u64, f32)>,
    trusted: bool,
    /// The true cup at the last reading, grams.
    last_cup_g: f32,
    /// This espresso opened from a zeroed cup: a tare, or `|net| ≤ 2 g`.
    /// Auto-tare off on a loaded scale has no weight-stop guarantee (§3.5).
    opened_near_zero: bool,
    /// I22's honest session: since this espresso opened, the scale stayed
    /// connected and honest (healthy, flapping or slow), the DE1's link stayed
    /// up with its states and samples heard, and the weight target stayed
    /// put. A late stop then has no excuse past a flap's gap, which I22's 6 g
    /// covers. A scale that goes `Stall` or `Silent` for good after the
    /// oracle's gate keeps the session honest ([`Self::scale_lost`]).
    honest: bool,
    /// The honest scale stopped sending after the gate, for good: the
    /// estimate must finish the shot, and any later scale mode ends the
    /// session's honesty (REVIEW-414 S5).
    scale_lost: bool,
    /// No volume limit was set while this espresso was open, so a `Volume`
    /// stop is the backstop's.
    limit_free: bool,
    /// I22 already fired for a cup past target with no stop asked for.
    overshot: bool,
    /// The core has the scale: the shells connected it to this core. A core
    /// attached during an outage has none until the next connect.
    core_has_scale: bool,
    /// The last reading the core got, grams.
    last_reading_g: Option<f32>,
    /// [`Op::StallAt`]'s cup, until it fires.
    stall_at_g: Option<f32>,
    /// The cup when this espresso opened, grams: what it has gained since is
    /// the pour, whether or not the session's tare has landed yet.
    open_cup_g: f32,
    /// No water had left the group when this espresso opened: the core counts
    /// the whole pour, from a dry puck.
    opened_dry: bool,
    /// The load on the scale at the last reading, grams.
    last_load: f32,
    /// What the run reached.
    pub coverage: Coverage,
    /// What broke.
    pub violations: Vec<Violation>,
    /// Every `StopTriggered`, in order: its reason and the true cup weight
    /// then, grams (what a pinned case asserts about a stop no invariant
    /// judges, such as a backstop).
    pub stops: Vec<(StopReason, f32)>,
    /// Every blind espresso volume stop (a weight target, no volume limit,
    /// judged by I13): the pour into the cup since the session opened, less
    /// the target, grams, and whether the core heard the whole pour (opened
    /// before any water left the group, the DE1's link up with its states
    /// heard since). What the reports measure the water leg (#753) by: on a
    /// pour it heard only part of, the core counts from a puck already full,
    /// and the leg lands late by what the puck holds.
    /// When each I13-late violation fired in a session with no flow
    /// estimate, ms: no water leg could end that shot (#753), only the
    /// backstop.
    pub late_without_water: Vec<u64>,
    /// When each I13-late violation fired after an anomaly the core could see
    /// before the gate (or within 2 s of the oracle's): the core may be blind
    /// (#753 step 2), ms.
    pub late_blind_due: Vec<u64>,
    pub blind_overs: Vec<(f32, bool)>,
    /// As [`Self::blind_overs`], for every judged no-scale (`FlowEstimate`)
    /// stop (#778): the pour into the cup since the session opened (a cup
    /// no scale tares may hold earlier shots), less the target, grams.
    pub no_scale_overs: Vec<(f32, bool)>,
    /// Every requested-state write the core sent, in order, with a
    /// `Command::Stop` as its Idle byte and `true` for a stop.
    pub requests: Vec<(u8, bool)>,
    /// The machine's flow multiplier register (`0x80383C`), raw.
    flow_register: u32,
    /// The other library profile is the active one.
    profile_b: bool,
    /// A flow (or maintenance) request the core wrote, not yet answered by a
    /// report of the machine leaving Idle or Sleep: when its hold lapses, set
    /// at the write from the policy then (the core's `request_hold`).
    flow_request_at: Option<u64>,
    /// The weight target the open session keeps after the user activated
    /// another profile mid-session: the core holds the running shot's
    /// targets when the desired profile moves to another id (`DESIGN.md`
    /// §3.10). With it, whether the session's profile is the other one; back
    /// on that profile, the targets follow it again.
    held_target: Option<(Option<f32>, bool)>,
    /// "Stop on estimated weight without a scale" (#588), kept across an
    /// attach as the shell's setting is.
    flow_estimate_stop: bool,
    /// The dose scale (#664): its pan's load while connected.
    dose_pan: Option<f32>,
    /// The oracle's steadiness window over the dose readings: `(ms, g)`.
    dose_window: std::collections::VecDeque<(u64, f32)>,
    /// A capture was made in this steady episode.
    dose_episode: bool,
    /// The last capture the core knows, for the change threshold: the oracle
    /// forgets it where a new core would.
    dose_last: Option<(f32, u64)>,
    /// The oracle's dose reading.
    weighed: Option<OracleWeigh>,
    /// A capture made while the shot was open (the oracle's own record):
    /// the next shot's, its place in the dose order taken when weighed.
    weigh_held: Option<(f32, u64)>,
    /// The typed dose's place in the cup's order.
    typed_seq: Option<u64>,
    /// The cup's dose order (#740): the newer of a typed dose and a reading
    /// wins.
    dose_seq: u64,
    /// The core reported a shot open (`ShotStarted` .. `ShotCompleted`): a
    /// capture then is held.
    core_shot_open: bool,
    /// The reading the open espresso started on, by its order.
    weighed_at_open: Option<u64>,
    /// The espresso this cup's end follows (#659).
    oracle_shot: Option<OracleShot>,
    /// A kept-or-not the oracle couldn't call left two possible cups: I13,
    /// I22 and I26 wait until they meet again.
    cup_uncertain: bool,
    /// Whether a kept-or-not the oracle couldn't call spent the dose reading
    /// (#664): I13 waits until a new weigh or typed dose decides the dose.
    dose_uncertain: bool,
    /// The reading (by its order) a decided shot started on, whose spend the
    /// oracle couldn't call (a blurred end): it waits for the core's own
    /// kept-or-not for that shot (#773). While it waits, a ratio target has
    /// two candidates.
    spend_doubt: Option<(u64, bool)>,
    /// The open espresso's dose was locked and the core's `ShotStarted` for
    /// it hasn't come: a verdict on the shot before, landing now, comes
    /// before the core's own lock, so the oracle locks again (#773).
    lock_before_core_start: bool,
    /// The other candidate dose for the open espresso's ratio target, while
    /// [`spend_doubt`](Self::spend_doubt) waits.
    dose_lock_alt: Option<f32>,
    /// The weight target the core armed last (`StopTargetsArmed`).
    armed_weight: Option<f32>,
    /// The reading (by its order) the last decided shot started on, and its
    /// profile: the shot a core completion lands for once the oracle has
    /// opened the next one (I29).
    decided_started_on: Option<(u64, bool)>,
    /// The core's active profile may be a cleaning one (`SetStepWeight`
    /// activates the cold-maintenance profile), so a shot may be skipped as
    /// cleaning rather than kept: until a desired profile's upload lands.
    beverage_unsure: bool,
    /// The held target was taken while the cup was uncertain: the running
    /// session's target is one of two, whatever the switch resolved.
    held_uncertain: bool,
    /// The library profile the oracle's cup was set on: a kept shot on the
    /// other one leaves it.
    cup_profile_b: bool,
    /// A doubted shot was decided before the core completed it: a change
    /// made until the core's completion may end with it.
    blur_pending: bool,
}

fn weight_is_tare(data: &[u8]) -> bool {
    matches!(data, [0x03, 0x0A, 0x01, ..])
}

impl World {
    /// A connected, idle session on a machine without a GHC (`GhcInfo` 0:
    /// the app may start flows).
    #[must_use]
    pub fn new(
        params: De1Params,
        headspace_ml: f32,
        lane_timeout_ms: u64,
        read_only: bool,
        pre_flush: bool,
    ) -> Self {
        Self::new_with_ghc(
            params,
            headspace_ml,
            lane_timeout_ms,
            read_only,
            pre_flush,
            Some(0),
        )
    }

    /// [`new`](Self::new) on a machine whose identity read answers `GhcInfo`
    /// `ghc_info`, or never answers it (`None`).
    #[must_use]
    pub fn new_with_ghc(
        params: De1Params,
        headspace_ml: f32,
        lane_timeout_ms: u64,
        read_only: bool,
        pre_flush: bool,
        ghc_info: Option<u32>,
    ) -> Self {
        Self::new_seeded(
            params,
            headspace_ml,
            lane_timeout_ms,
            read_only,
            pre_flush,
            ghc_info,
            None,
        )
    }

    /// [`new_with_ghc`](Self::new_with_ghc) on a core the shell seeded with
    /// a persisted flow-calibration ledger (`None`: a first launch). #675:
    /// the weight estimate's refit reads its weighed rows.
    #[must_use]
    pub fn new_seeded(
        params: De1Params,
        headspace_ml: f32,
        lane_timeout_ms: u64,
        read_only: bool,
        pre_flush: bool,
        ghc_info: Option<u32>,
        ledger: Option<&str>,
    ) -> Self {
        let mut world = Self {
            core: CremaCore::new(),
            ghc_info,
            ghc_silent: false,
            ghc_lit: None,
            ghc_lit_for_ms: None,
            user_flow: None,
            de1: SimDe1::new(params),
            cup: SimCup::default(),
            headspace_ml,
            scale: Some(SimScale::new(200)),
            tare_latency_ms: 200,
            link: SimLink::default(),
            lane: SimLane::new(lane_timeout_ms),
            now: 1_000,
            read_only,
            pre_flush,
            was_down: false,
            attach_owed: false,
            state_heard_on_link: false,
            flowed: false,
            auto_tare: true,
            hot_water_ml: 120.0,
            last_sample_frame: None,
            return_check: None,
            down_at: None,
            wake_at: None,
            read_requested: false,
            heard_sub: None,
            split_since_state: false,
            owed_last: None,
            owed_by_tap: false,
            tap_for_current: false,
            stops_in_episode: 0,
            flow_samples_since_stop: 0,
            alerts: 0,
            last_weight_ms: None,
            unguarded_since: None,
            starting: false,
            start_from: None,
            user_held: None,
            open_mode: None,
            unseen: false,
            reported: None,
            heard: None,
            user_steam_timeout: 60.0,
            settings_desync: false,
            refused_in_pour: false,
            samples_heard: 0,
            weights_heard: 0,
            steam_target_c: 148.0,
            profile_target_g: Some(36.0),
            dial_g: None,
            dial_ratio: None,
            profile_ratio: None,
            dose_g: None,
            profile_sent: false,
            cup_on_profile: false,
            dose_lock: None,
            volume_limit_ml: None,
            max_time_s: None,
            step_weight_g: None,
            sample_clock: 0,
            skips_since_sample: 0,
            stale_open: false,
            dead_open: false,
            stopped_this_flow: false,
            replacing: false,
            unknown_flow: false,
            unseen_load: false,
            scale_fresh: false,
            scale_link_down: false,
            strict: false,
            retention: None,
            de1_honest: false,
            lost_since_rest: false,
            truth_since: None,
            last_weighed_ms: None,
            late_due: None,
            late_failed: false,
            overrun_since: None,
            pour_kept_ml: 0.0,
            scale_changed_ms: None,
            flow_at_ms: None,
            anomaly_seen: false,
            blind_failed: false,
            estimate_seen: false,
            delivery_gap_ms: None,
            connected_in_session: false,
            tare_at_flow: false,
            late_without_water: Vec::new(),
            late_blind_due: Vec::new(),
            gate_since: None,
            gate_seen: false,
            gate_at_ms: None,
            blind_due: false,
            trust_flow: FlowEstimator::new(FlowAlgorithm::default()),
            trust_since: None,
            trusted: false,
            last_cup_g: 0.0,
            opened_near_zero: true,
            honest: false,
            scale_lost: false,
            limit_free: true,
            overshot: false,
            core_has_scale: false,
            last_reading_g: None,
            stall_at_g: None,
            open_cup_g: 0.0,
            opened_dry: false,
            last_load: 0.0,
            coverage: Coverage::default(),
            violations: Vec::new(),
            stops: Vec::new(),
            blind_overs: Vec::new(),
            no_scale_overs: Vec::new(),
            requests: Vec::new(),
            flow_register: 1000,
            profile_b: false,
            flow_request_at: None,
            held_target: None,
            flow_estimate_stop: false,
            dose_pan: None,
            dose_window: std::collections::VecDeque::new(),
            dose_episode: false,
            dose_last: None,
            weighed: None,
            weigh_held: None,
            typed_seq: None,
            dose_seq: 0,
            core_shot_open: false,
            weighed_at_open: None,
            oracle_shot: None,
            cup_uncertain: false,
            dose_uncertain: false,
            spend_doubt: None,
            lock_before_core_start: false,
            dose_lock_alt: None,
            armed_weight: None,
            decided_started_on: None,
            beverage_unsure: false,
            held_uncertain: false,
            cup_profile_b: false,
            blur_pending: false,
        };
        world.core.set_start_settings(pre_flush, false, false);
        world.core.load_flow_calibration_json(ledger);
        world.attach();
        // A managed machine (#674): Auto flow calibration on, and the other
        // profile at a Fixed ×1.40, so a switch writes the register.
        let now = world.now;
        let out = world.core.flow_cal_set_switch(true, now);
        world.ingest(out, Who::User);
        let out = world
            .core
            .flow_cal_set_fixed("model-profile-b", Some(1.4), now);
        world.ingest(out, Who::User);
        world
    }

    /// The identity a shell reads again on every connect that flow
    /// calibration needs (#674): build, serial and the multiplier register.
    /// The shells' connect-time seed read of the packet (`de1_seed_reads`),
    /// which lands before the link is ready: what the DE1 holds.
    fn seed_shot_settings(&mut self) {
        self.settings_desync = false;
        if let Some(data) = self.de1.settings_bytes() {
            let out = self
                .core
                .on_notification(Source::De1ShotSettings, &data, self.now);
            self.ingest(out, Who::Core);
        }
    }

    fn reconnect_identity(&mut self) {
        self.seed_shot_settings();
        for (address, value) in [
            (0x80_0010, 1352),
            (0x80_3830, 1790),
            (0x80_383C, self.flow_register),
        ] {
            let out =
                self.core
                    .on_notification(Source::De1MmrRead, &mmr_reply(address, value), self.now);
            self.ingest(out, Who::Core);
        }
    }

    /// A fresh link's setup, as the shells run it.
    fn attach(&mut self) {
        self.attach_with(true);
    }

    /// [`attach`](Self::attach); `scale`: connect the scale too (a new core
    /// has none; a reset core keeps its own).
    fn attach_with(&mut self, scale: bool) {
        self.core.set_read_only(self.read_only);
        self.apply_targets();
        let out = self
            .core
            .on_notification(Source::De1MmrRead, &MODEL_READ, self.now);
        self.ingest(out, Who::Core);
        // The rest of the identity flow calibration needs
        // (`connect_identity_registers`).
        self.reconnect_identity();
        // The GHC word, as the shells read it with the identity.
        if let Some(value) = self.ghc_info.filter(|_| !self.ghc_silent) {
            let out = self
                .core
                .on_notification(Source::De1MmrRead, &ghc_read(value), self.now);
            self.ingest(out, Who::Core);
        }
        self.report_state();
        self.seed_shot_settings();
        let sweep = ConnectSweepSettings {
            steam_temp_c: self.steam_target_c,
            steam_eco: true,
            ..ConnectSweepSettings::default()
        };
        self.user_steam_timeout = sweep.steam_timeout_s;
        let out = self.core.connect_sweep(&sweep, self.now);
        self.ingest(out, Who::Core);
        if scale && self.scale.is_some() {
            self.core.connect_scale("BOOKOO_SC", &[]);
            self.core_has_scale = true;
        }
    }

    fn apply_targets(&mut self) {
        self.core.set_auto_tare(self.auto_tare);
        self.core.set_max_shot_duration(self.max_time_s);
        // The yield, the dial and the volume limit are the desired profile's
        // (`DESIGN.md` §3.10), as a shell sets it on every change.
        let (profile, qc) = self.desired();
        // A cup set before any profile was on none: the first profile is a
        // profile change, which ends it (#659).
        if !self.cup_on_profile {
            self.set_oracle_cup(CupChanges::default());
            self.cup_uncertain = false;
        }
        self.profile_sent = true;
        self.cup_on_profile = true;
        let out =
            self.core
                .set_desired_profile(Some(&profile), &qc, Duration::from_millis(self.now));
        self.ingest(out, Who::User);
        self.normalize_oracle_cup();
    }

    /// The profile on screen and its Quick Controls: one library profile,
    /// whose yield and volume limit the ops change, and the dialled yield.
    fn desired(&self) -> (CremaProfile, CupChanges) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let profile = CremaProfile {
            id: if self.profile_b {
                "model-profile-b"
            } else {
                "model-profile"
            }
            .to_owned(),
            dose: PROFILE_DOSE_G,
            yield_out: self.profile_target_g.unwrap_or(0.0),
            yield_mode: if self.profile_ratio.is_some() {
                de1_domain::YieldMode::Ratio
            } else {
                de1_domain::YieldMode::Grams
            },
            target_ratio: self.profile_ratio.unwrap_or(0.0),
            max_total_volume_ml: self.volume_limit_ml.map_or(0, |ml| ml as u16),
            ..de1_domain::blank_profile(&BrewDefaults::default())
        };
        // The dials are this cup's (#659), in the core: the shell passes no
        // Quick Controls of its own.
        (profile, CupChanges::default())
    }

    /// The oracle's own copy of this cup: the dials.
    fn oracle_cup(&self) -> CupChanges {
        CupChanges {
            yield_g: self.dial_g,
            ratio: self.dial_ratio,
            dose: self.dose_g,
            ..CupChanges::default()
        }
    }

    fn set_oracle_cup(&mut self, cup: CupChanges) {
        self.dial_g = cup.yield_g;
        self.dial_ratio = cup.ratio;
        self.dose_g = cup.dose;
    }

    /// The oracle's cup normalised against the profile now, as the core keeps
    /// its own (#659: a change equal to the profile's own is no change, and an
    /// edit of the profile re-normalises it).
    fn normalize_oracle_cup(&mut self) {
        let cup = self.oracle_cup();
        if !cup.is_empty() {
            let (profile, _) = self.desired();
            let mut n = de1_domain::normalize_cup_changes(&profile, &cup);
            // A typed dose stays while a dose reading is older than it, or
            // newer (#740's rule, #664's reading): equal to the profile's or
            // not, it is what decides against the reading. A typed 0 too:
            // no dose for the value, but the cup's change all the same, as
            // the core keeps it, so the cup is on the profile it was typed
            // on (#774).
            let reading = self.weighed.filter(|w| !w.spent);
            let typed = cup.dose;
            if let (Some(t), Some(r)) = (typed, reading) {
                let typed_newer = self.typed_seq.is_some_and(|seq| seq > r.seq);
                n.dose = if typed_newer {
                    n.dose.or(Some(t))
                } else {
                    cup.dose
                };
            }
            if n.dose.is_none() {
                self.typed_seq = None;
            }
            self.set_oracle_cup(n);
        }
    }

    /// Set one of this cup's values in the core, as a shell's Quick Controls
    /// do (#659).
    fn set_cup(&mut self, field: CupField, value: Option<f32>) {
        let out = self.core.set_cup_value(
            field,
            value,
            Duration::from_millis(self.now),
            WALL_BASE_MS + self.now,
        );
        self.ingest(out, Who::User);
        self.cup_on_profile = self.profile_sent;
        self.normalize_oracle_cup();
        if !self.oracle_cup().is_empty() {
            self.cup_profile_b = self.profile_b;
            if self.blur_pending {
                self.cup_uncertain = true;
            }
        }
    }

    /// The dose a shot starting now would take: the newer of the dial's (a
    /// dialled 0 is no dose) and an unspent dose-scale reading (#664, the
    /// cup's order, never a clock), else the profile's.
    fn dose_now(&self) -> f32 {
        let typed = self.dose_g.filter(|g| *g > 0.0);
        let reading = self.weighed.filter(|w| !w.spent);
        match (typed, reading) {
            (Some(t), Some(r)) if self.typed_seq.is_some_and(|seq| seq > r.seq) => t,
            (_, Some(r)) => r.g,
            (Some(t), None) => t,
            (None, None) => PROFILE_DOSE_G,
        }
    }

    /// [`dose_now`](Self::dose_now) with the reading spent or not: the two
    /// candidates while its spend is in doubt (#773).
    fn dose_with_reading_spent(&self, spent: bool) -> f32 {
        let typed = self.dose_g.filter(|g| *g > 0.0);
        let reading = self.weighed.filter(|_| !spent);
        match (typed, reading) {
            (Some(t), Some(r)) if self.typed_seq.is_some_and(|seq| seq > r.seq) => t,
            (_, Some(r)) => r.g,
            (Some(t), None) => t,
            (None, None) => PROFILE_DOSE_G,
        }
    }

    /// The dose reading wins over the dial now.
    fn reading_wins(&self) -> bool {
        self.weighed.is_some_and(|r| {
            !r.spent
                && (self.dose_g.filter(|g| *g > 0.0).is_none()
                    || self.typed_seq.is_none_or(|seq| seq < r.seq))
        })
    }

    /// One dose-scale reading of `g` at now, through the oracle's own
    /// steadiness rule (`dual-scale.md`: every reading of the last second
    /// within 0.05 g of their mean, at least five, covering the second).
    fn oracle_dose_reading(&mut self, g: f32) {
        let now = self.now;
        if self.dose_window.back().is_some_and(|(t, _)| *t > now) {
            self.dose_window.clear();
        }
        self.dose_window.push_back((now, g));
        let from = now.saturating_sub(1_000);
        while self.dose_window.front().is_some_and(|(t, _)| *t < from) {
            self.dose_window.pop_front();
        }
        let n = self.dose_window.len();
        let span = self
            .dose_window
            .back()
            .zip(self.dose_window.front())
            .map_or(0, |(b, f)| b.0 - f.0);
        #[allow(clippy::cast_precision_loss)]
        let mean = self.dose_window.iter().map(|(_, g)| *g).sum::<f32>() / n.max(1) as f32;
        let steady = n >= 5
            && span >= 900
            && self
                .dose_window
                .iter()
                .all(|(_, g)| (g - mean).abs() <= 0.05);
        if steady {
            self.oracle_dose_steady((mean * 10.0).round() / 10.0);
        } else {
            self.dose_episode = false;
        }
    }

    /// The dose scale held still at `g`: a capture, once per episode, in the
    /// dose range, and not within a tenth of the last unused one (while a
    /// shot is open, of the held one: this cup's reading is spent with it,
    /// #1019); held while the core's shot is open.
    fn oracle_dose_steady(&mut self, g: f32) {
        if !(5.0..=30.0).contains(&g) {
            self.dose_episode = false;
            return;
        }
        if self.dose_episode {
            return;
        }
        self.dose_episode = true;
        // Held while the shot is open by the oracle's own record (from its
        // open to the completion); where the core's view of the shot differs
        // at this moment, which dose a later shot takes can't be told.
        let open = self.oracle_shot.is_some();
        let unused = self.dose_last.filter(|(_, seq)| {
            !open
                && self
                    .weighed
                    .is_some_and(|w| w.seq == *seq && !w.spent && !w.claimed)
        });
        let last = self.weigh_held.map(|(g, _)| g).or(unused.map(|(g, _)| g));
        if last.is_some_and(|l| (l - g).abs() < 0.1) {
            return;
        }
        if open != self.core_shot_open {
            self.dose_uncertain = true;
        }
        self.dose_seq += 1;
        if open {
            self.weigh_held = Some((g, self.dose_seq));
            self.coverage.held_weighs += 1;
            return;
        }
        self.oracle_capture(g, self.dose_seq);
    }

    /// A capture becomes this cup's dose reading, at its place `seq` in the
    /// dose order (taken when it was weighed).
    fn oracle_capture(&mut self, g: f32, seq: u64) {
        self.weighed = Some(OracleWeigh {
            g,
            seq,
            spent: false,
            claimed: false,
        });
        self.dose_last = Some((g, seq));
        self.dose_uncertain = false;
        self.spend_doubt = None;
        self.coverage.dose_captures += 1;
    }

    /// I28: the completed shot's dose source is the oracle's, recorded at its
    /// open, when the oracle can tell.
    fn check_dose_source(&mut self) {
        let Some(shot) = self.oracle_shot.as_ref() else {
            return;
        };
        let Some(expected) = shot.dose_source else {
            self.coverage.i28_skipped += 1;
            self.coverage.i28_skipped_opened_in_doubt += 1;
            return;
        };
        if shot.blurred {
            self.coverage.i28_skipped += 1;
            self.coverage.i28_skipped_blurred += 1;
            return;
        }
        if self.read_only || self.unseen || self.dose_uncertain || self.cup_uncertain {
            self.coverage.i28_skipped += 1;
            self.coverage.i28_skipped_doubt_since += 1;
            return;
        }
        self.coverage.i28_judged += 1;
        let got = self.core.completed_dose_source();
        if got != Some(expected) {
            self.violate(
                Invariant::DoseSourceIsTheLockedOne,
                format!("dose source {got:?}, the oracle's {expected:?}"),
            );
        }
    }

    /// The core's shot completed: a weigh held during it applies now.
    fn release_held_weigh(&mut self) {
        self.core_shot_open = false;
        self.release_held();
    }

    /// The shot a weigh was held for is over: it is the reading now, at the
    /// place in the dose order it took when weighed.
    fn release_held(&mut self) {
        // A weigh since (after a reset or an attach) is newer: it stays.
        if let Some((g, seq)) = self.weigh_held.take()
            && self.weighed.is_none_or(|w| seq > w.seq)
        {
            self.oracle_capture(g, seq);
        }
    }

    /// Set the hot-water dose the next [`Op::SetSteamTarget`] sends, ml.
    pub fn set_hot_water_ml(&mut self, ml: f32) {
        self.hot_water_ml = ml;
    }

    /// What's really in the cup since the last tare, grams.
    #[must_use]
    pub fn true_cup_g(&self) -> f32 {
        self.scale
            .as_ref()
            .map_or(self.cup.grams, |s| s.true_net(self.cup.grams))
    }

    /// The scale starts with an untared cup of `grams` on it, which it reads
    /// until a tare zeroes it.
    pub fn set_untared_cup(&mut self, grams: f32) {
        if let Some(scale) = self.scale.as_mut() {
            scale.set_untared_cup(grams);
        }
    }

    /// An espresso's puck of `dose_g` (what is really in the basket, apart
    /// from any dose the user typed) holds `0.95 × dose_g + base_g` of its
    /// water, give or take up to 0.5 g a shot from `seed` (Decenza's
    /// retention model, `flowscale.cpp`). The water held back before the cup
    /// sees any is the larger of that and the headspace: the capture on disk
    /// holds 55 to 59 ml, puck included, which the 50 ml headspace was set
    /// from. Without it the sim's cup is the water past the headspace.
    pub fn set_puck_retention(&mut self, base_g: f32, dose_g: f32, seed: u64) {
        self.retention = Some((base_g, dose_g, seed));
    }

    /// The water a pour starting now holds back before the cup sees any, ml:
    /// the headspace, or an espresso's puck where that holds more.
    fn pour_headspace(&mut self) -> f32 {
        let espresso = self.de1.state == MachineState::Espresso;
        match self.retention.as_mut() {
            Some((base_g, dose_g, rng)) if espresso => {
                *rng = rng
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                #[allow(clippy::cast_precision_loss)]
                let noise = ((*rng >> 33) % 101) as f32 / 100.0 - 0.5;
                let kept = self.headspace_ml.max(0.95 * *dose_g + *base_g + noise);
                self.pour_kept_ml = kept;
                kept
            }
            _ => {
                self.pour_kept_ml = self.headspace_ml;
                self.headspace_ml
            }
        }
    }

    /// How far past I13-late's 6 g a water-leg stop (#753) may land, from
    /// the leg's own rule: its margin, or, where its floor (Decenza's
    /// `0.95 × dose + 6 g`) holds more water back than this pour really kept,
    /// the floor's excess (a basket lighter than the dose the core knows, a
    /// machine keeping less than 6 g). Computed from the sim, not read from
    /// the core, so a mis-built leg can't excuse itself.
    fn water_leg_margin(&self) -> f32 {
        let floor_g = de1_domain::flow_weight::DECENZA_RETENTION.per_dose * self.target_dose()
            + de1_domain::retention_fit::BLIND_FLOOR_G;
        de1_domain::retention_fit::BLIND_MARGIN_G.max(floor_g - self.pour_kept_ml)
    }

    /// Judge with the realistic model's oracle: I13 on every single-fault
    /// shot, unseen loads included, and I13-late.
    pub fn set_strict(&mut self) {
        self.strict = true;
    }

    /// The scale weighs at `pace`, its jitter drawn from `seed`.
    pub fn set_scale_pace(&mut self, pace: ScalePace, seed: u64) {
        if let Some(scale) = self.scale.as_mut() {
            scale.set_pace(pace, seed);
        }
    }

    /// Weigh like a real scale (X31): see [`SimScale::set_noise`]. For the
    /// scale connected now.
    pub fn set_scale_noise(&mut self, landing_g: (f32, f32), rest_g: f32, seed: u64) {
        if let Some(scale) = self.scale.as_mut() {
            scale.set_noise(landing_g, rest_g, seed);
        }
    }

    /// The scale's write-to-effect tare latency, ms, for this scale and any
    /// connected later.
    pub fn set_tare_latency(&mut self, ms: u64) {
        self.tare_latency_ms = ms;
        if let Some(scale) = self.scale.as_mut() {
            scale.tare_latency_ms = ms;
        }
    }

    /// Turn "Stop on estimated weight without a scale" on or off (#588).
    pub fn set_flow_estimate_stop(&mut self, on: bool) {
        self.flow_estimate_stop = on;
        self.core.set_flow_estimate_stop(on);
    }

    /// Seed the core with a persisted flow-calibration ledger, as a shell
    /// does at launch (#675: the weight estimate's refit reads it).
    pub fn load_ledger(&mut self, json: &str) {
        self.core.load_flow_calibration_json(Some(json));
    }

    /// The core's ledger as the shell would persist it.
    #[must_use]
    pub fn ledger_json(&self) -> String {
        self.core.flow_calibration_json()
    }

    /// The core's weight-estimate model row (#675), for tests.
    #[must_use]
    pub fn retention_view(&self) -> de1_app::RetentionView {
        self.core.retention_view()
    }

    /// The core's flow-calibration view, for tests.
    #[must_use]
    pub fn flow_cal_view(&self) -> de1_app::FlowCalView {
        self.core.flow_cal_view()
    }

    /// The steam timeout the DE1 holds, seconds (#847).
    #[must_use]
    pub fn de1_steam_timeout(&self) -> Option<f32> {
        self.de1.steam_timeout_s()
    }

    /// The core's Steam card state for steam from milk weight (#847).
    #[must_use]
    pub fn steam_from_milk(&self) -> de1_app::SteamMilkView {
        self.core.steam_from_milk_view()
    }

    /// The world's clock, ms.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        self.now
    }

    /// The state the core last heard, which a lost report leaves behind the
    /// machine's.
    #[must_use]
    pub fn heard(&self) -> Option<MachineState> {
        self.heard
    }

    /// How many samples and weight readings the core has received.
    #[must_use]
    pub fn heard_counts(&self) -> (u32, u32) {
        (self.samples_heard, self.weights_heard)
    }

    /// The stop target in grams, worked out apart from the core: a dialled
    /// yield; else a dialled ratio, else the profile's own (a ratio in ratio
    /// mode, else its grams). A ratio is the dose × ratio, rounded up to the
    /// tenth with no cap (X15, #764), at the
    /// dose the open espresso started with (else the dose now); with no
    /// usable dose, the profile's grams (#658). The dials are the oracle's
    /// own copy of this cup, which it ends itself (#659). A session whose
    /// profile was switched away keeps its target.
    fn weight_target(&self) -> Option<f32> {
        self.weight_target_at(self.target_dose())
    }

    /// I13's and I13-late's targets for the open espresso: `(low, high)`,
    /// and whether they differ because a reading's spend is in doubt with
    /// no verdict from the core (#773). Only a ratio target depends on the
    /// dose, so a grams target is always one.
    fn weight_targets(&self) -> Option<(f32, f32, bool)> {
        let target = self.weight_target()?;
        let alt = self
            .doubted_alt_dose()
            .and_then(|dose| self.weight_target_at(dose));
        Some(match alt {
            Some(other) if (other - target).abs() > 0.05 => {
                (target.min(other), target.max(other), true)
            }
            _ => (target, target, false),
        })
    }

    /// The open espresso's other candidate dose while the spend of the
    /// reading it may have started on waits for the core's verdict.
    fn doubted_alt_dose(&self) -> Option<f32> {
        let (seq, _) = self.spend_doubt?;
        if self.open_mode != Some(ActiveMode::Espresso) {
            return None;
        }
        self.dose_lock_alt.or_else(|| {
            let w = self.weighed.filter(|w| w.seq == seq)?;
            Some(self.dose_with_reading_spent(!w.spent))
        })
    }

    /// A ratio target while a reading's spend waits for the core's verdict.
    fn ratio_spend_doubted(&self) -> bool {
        self.spend_doubt.is_some() && self.ratio_target()
    }

    /// Whether the target is a ratio of the dose (#658).
    fn ratio_target(&self) -> bool {
        self.held_target.is_none()
            && self.dial_g.is_none()
            && (self.dial_ratio.is_some() || self.profile_ratio.is_some())
    }

    /// [`weight_target`](Self::weight_target) at `dose`.
    fn weight_target_at(&self, dose: f32) -> Option<f32> {
        if let Some((held, _)) = self.held_target {
            return held;
        }
        let ratio = match (self.dial_g, self.dial_ratio, self.profile_ratio) {
            (Some(g), _, _) => return Some(g).filter(|g| *g > 0.0),
            (None, Some(r), _) | (None, None, Some(r)) => r,
            (None, None, None) => return self.profile_target_g.filter(|g| *g > 0.0),
        };
        if dose > 0.0 && ratio > 0.0 {
            let up = ((dose * ratio * 10.0 - 1e-3).ceil()) / 10.0;
            // No cap on a ratio target (owner decision X15, #764).
            Some(up)
        } else {
            self.profile_target_g.filter(|g| *g > 0.0)
        }
    }

    /// The dose a ratio target resolves at: the open espresso's locked one,
    /// else the dose now.
    fn target_dose(&self) -> f32 {
        match self.open_mode {
            Some(ActiveMode::Espresso) => self.dose_lock.unwrap_or_else(|| self.dose_now()),
            _ => self.dose_now(),
        }
    }

    /// I26: [`weight_target`](Self::weight_target)'s formula against
    /// `de1_domain::resolve_cup` over the same cup and profile.
    fn check_cup_target(&mut self) {
        if self.held_target.is_some() {
            return;
        }
        let (profile, _) = self.desired();
        let cup = de1_domain::resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(self.target_dose()).filter(|d| *d > 0.0),
                ..self.oracle_cup()
            },
            profile: Some(profile),
            ..CupInputs::default()
        });
        let resolved = Some(cup.yield_g.value).filter(|g| g.is_finite() && *g > 0.0);
        let own = self.weight_target();
        let same = match (own, resolved) {
            (Some(a), Some(b)) => (a - b).abs() < 0.05,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.violate(
                Invariant::StopTargetMatchesResolvedCup,
                format!("oracle target {own:?}, resolve_cup {resolved:?}"),
            );
        }
    }

    /// An espresso opened at `now`: the last one's end is decided first, as
    /// the core completes it at a new start.
    fn oracle_shot_opened(&mut self) {
        // The shot before ends here (or is replaced): a weigh held for it is
        // the reading before this one records its dose (#664).
        let ended = self.oracle_shot.is_some();
        self.decide_oracle_shot(false);
        if ended {
            self.release_held();
        }
        self.oracle_shot = Some(OracleShot {
            opened_at: self.now,
            flowed_at: None,
            profile_b: self.profile_b,
            // An unnamed pour: the core times it from flow it may never
            // name, so its duration is the core's own.
            blurred: self.beverage_unsure || self.de1.unknown_pour(),
            stop: None,
            dose_source: None,
            core_kept: None,
        });
    }

    /// The open espresso flowed: its duration counts from here.
    fn oracle_shot_flowed(&mut self) {
        if let Some(shot) = &mut self.oracle_shot
            && shot.flowed_at.is_none()
            && shot.stop.is_none()
        {
            shot.flowed_at = Some(self.now);
        }
    }

    /// The open espresso stopped: what it ran is the oracle's cup now.
    fn oracle_shot_stopped(&mut self) {
        let stop = OracleStop {
            at: self.now,
            cup: self.oracle_cup(),
            weighed: self.core_has_scale && !self.unseen,
        };
        if let Some(shot) = &mut self.oracle_shot
            && shot.stop.is_none()
        {
            shot.stop = Some(stop);
        }
    }

    /// The shot that started on reading `seq` ended where the oracle can't
    /// call kept: `verdict` is the core's own (its `ShotCompleted`), or none
    /// yet. A kept shot on the cup's profile spends the reading; a discarded
    /// one leaves it (#664). With no verdict, the spend waits for one.
    fn spend_on_verdict(&mut self, seq: u64, verdict: Option<bool>, profile_b: bool) {
        match verdict {
            Some(kept) => {
                self.coverage.verdicts_adopted += 1;
                let on_profile = self.oracle_cup().is_empty() || self.cup_profile_b == profile_b;
                if kept
                    && on_profile
                    && let Some(w) = self.weighed.as_mut().filter(|w| w.seq == seq)
                {
                    w.spent = true;
                }
            }
            None => self.spend_doubt = Some((seq, profile_b)),
        }
    }

    /// The core completed a shot, kept or not (`disposition`). Where the
    /// oracle holds that shot, its verdict is kept for the decision; where
    /// the oracle already decided the shot before without a call, the
    /// verdict settles the reading's spend now, and the open espresso's
    /// lock follows if the core hasn't started it yet (#773).
    fn core_verdict(&mut self, kept: bool) {
        if self.lock_before_core_start || self.oracle_shot.is_none() {
            // A shot before the open one, or none open: the doubted one.
            if let Some((seq, profile_b)) = self.spend_doubt.take() {
                self.coverage.verdicts_adopted += 1;
                let on_profile = self.oracle_cup().is_empty() || self.cup_profile_b == profile_b;
                if kept
                    && on_profile
                    && let Some(w) = self.weighed.as_mut().filter(|w| w.seq == seq)
                {
                    w.spent = true;
                }
                if self.lock_before_core_start {
                    self.lock_dose();
                }
            }
        } else if let Some(shot) = self.oracle_shot.as_mut() {
            shot.core_kept = Some(kept);
        }
    }

    /// I29: the core's own spend agrees with its verdict. A completed shot
    /// that started on the cup's dose reading (`scale`) spends it when kept
    /// and leaves it when discarded, as long as the cup is still on that
    /// shot's profile (settings-layering §2.4, #664).
    fn check_spend(&mut self, kept: bool) {
        if self.core.completed_dose_source() != Some(de1_domain::DoseSource::Scale) {
            return;
        }
        // The reading the shot started on, by the oracle's record, and the
        // profile it ran.
        let started_on = match &self.oracle_shot {
            // The oracle opened the next shot already, or holds none: the
            // completion is the shot it decided last.
            Some(_) if self.lock_before_core_start => self.decided_started_on,
            None => self.decided_started_on,
            Some(shot) => self.weighed_at_open.map(|seq| (seq, shot.profile_b)),
        };
        let Some((seq, profile_b)) = started_on else {
            return;
        };
        // A cup the core holds for another profile isn't the one the shot
        // ran: the core leaves the reading, kept or not (`CupState::applies_to`).
        let ran = if profile_b {
            "model-profile-b"
        } else {
            "model-profile"
        };
        if self
            .core
            .cup()
            .profile_id
            .as_deref()
            .is_some_and(|id| id != ran)
        {
            return;
        }
        let Some(r) = self.core.cup().dose_reading.filter(|r| r.seq == seq) else {
            return;
        };
        if r.spent != kept {
            self.violate(
                Invariant::DoseReadingSpentOnlyByKeptShot,
                format!(
                    "reading {seq} spent {}, the core's verdict kept {kept}",
                    r.spent
                ),
            );
        }
    }

    /// Whether the stopped shot was kept, from world facts: its duration
    /// against the aborted rule's 10 s, outside a margin. A shorter shot is
    /// aborted for sure only when the core weighed nothing; with a scale its
    /// weight decides, which the oracle doesn't call (a tare still landing,
    /// an unzeroed cup, a fault). `None` when it can't say.
    fn oracle_kept(shot: &OracleShot, stop: &OracleStop) -> Option<bool> {
        if shot.blurred {
            return None;
        }
        let duration = stop
            .at
            .saturating_sub(shot.flowed_at.unwrap_or(shot.opened_at));
        let limit = u64::from(ABORTED_MAX_DURATION_MS);
        if duration >= limit + KEPT_MARGIN_MS {
            Some(true)
        } else if duration + KEPT_MARGIN_MS <= limit && !stop.weighed {
            Some(false)
        } else {
            None
        }
    }

    /// This cup's end for the stopped shot (#659), on the oracle's own call:
    /// a kept shot ends what it ran at its stop, and a value changed since
    /// (in the drip settle) is the next cup's. Called when the core completes
    /// a shot (for the moment only, never its disposition), at the next
    /// espresso, and on a reset.
    fn decide_oracle_shot(&mut self, completed: bool) {
        let Some(shot) = self.oracle_shot.take() else {
            return;
        };
        // The dose reading this shot started on, if still unspent.
        let started_on = self
            .weighed_at_open
            .take()
            .filter(|seq| self.weighed.is_some_and(|w| w.seq == *seq && !w.spent));
        self.decided_started_on = started_on.map(|seq| (seq, shot.profile_b));
        let Some(stop) = shot.stop else {
            // Never stopped, by the oracle's view. Unblurred, the core drops
            // it unfinished. Blurred (states lost, the link down), the core
            // may have seen it end and kept it (#773): its own verdict
            // decides the reading, or the oracle waits for one.
            if shot.blurred
                && let Some(seq) = started_on
            {
                self.spend_on_verdict(seq, shot.core_kept, shot.profile_b);
            }
            return;
        };
        // A cup set on the other profile (picked during the shot) isn't the
        // one this shot ran.
        if !self.oracle_cup().is_empty() && self.cup_profile_b != shot.profile_b {
            return;
        }
        let now = self.oracle_cup();
        let since = |a: Option<f32>, b: Option<f32>| if a == b { None } else { b };
        let mut next = CupChanges {
            dose: since(stop.cup.dose, now.dose),
            ..CupChanges::default()
        };
        if (stop.cup.yield_g, stop.cup.ratio) != (now.yield_g, now.ratio) {
            next.yield_g = now.yield_g;
            next.ratio = now.ratio;
        }
        if shot.blurred && !completed {
            // The core may complete it later than this, with a stop of its
            // own: a change until then may end with it.
            self.blur_pending = true;
        }
        // The dose reading this shot started on: a kept shot spends it
        // (#664). Where the oracle can't call kept, the core's own verdict
        // decides, or the oracle waits for it (#773).
        match (Self::oracle_kept(&shot, &stop), started_on) {
            (Some(true), Some(_)) => {
                if let Some(w) = self.weighed.as_mut() {
                    w.spent = true;
                }
            }
            (None, Some(seq)) => self.spend_on_verdict(seq, shot.core_kept, shot.profile_b),
            _ => {}
        }
        match Self::oracle_kept(&shot, &stop) {
            Some(true) => {
                if !stop.cup.is_empty() {
                    self.coverage.cups_ended += 1;
                }
                self.set_oracle_cup(next);
                // Both possible cups end everything that ran: they meet when
                // nothing changed since the stop.
                if next.is_empty() {
                    self.cup_uncertain = false;
                }
            }
            Some(false) => {}
            None => {
                if !stop.cup.is_empty() {
                    self.cup_uncertain = true;
                    self.set_oracle_cup(next);
                }
            }
        }
    }

    /// Run one op.
    pub fn apply(&mut self, op: &Op) {
        // I30's over-count of what the core could see (modes are counted in
        // `set_scale_mode`).
        if matches!(*op, Op::ScaleConnect | Op::ScaleLinkUp) && self.open_mode.is_some() {
            // The core judges a new link's first reading in preheat too.
            self.connected_in_session = true;
        }
        match *op {
            Op::Load { ms, .. } => self.scale_changed(self.now + ms.unwrap_or(0)),
            Op::ScaleDisconnect
            | Op::ScaleConnect
            | Op::ScaleLinkDown
            | Op::ScaleLinkUp
            | Op::ScaleHeal
            | Op::LoseTare => self.scale_changed(self.now),
            _ => {}
        }
        match *op {
            Op::Advance { ms } => {
                for _ in 0..ms / STEP_MS {
                    self.step();
                }
            }
            Op::PressLit => {
                let lit = self
                    .ghc_lit
                    .take()
                    .filter(|&(_, at)| self.ghc_lit_for_ms.is_none_or(|ms| self.now < at + ms));
                if let Some((state, at)) = lit
                    && self.de1.state == MachineState::Idle
                {
                    self.coverage.lit_presses += 1;
                    if self.now >= at + 60_000 {
                        self.coverage.late_lit_presses += 1;
                    }
                    self.apply(&Op::GroupHead(state));
                }
            }
            Op::FirmwareLitFor(ms) => self.ghc_lit_for_ms = ms,
            Op::GhcReadSilent => self.ghc_silent = true,
            Op::GroupHead(state) => {
                self.ghc_lit = None;
                // A press that starts nothing leaves the pour's cup alone.
                let idle = self.de1.state == MachineState::Idle;
                self.de1.enter(state);
                if idle && self.de1.active() {
                    self.cup.headspace_ml = self.pour_headspace();
                }
            }
            Op::AppStart { yield_g } => self.app_start(yield_g),
            Op::UserStop => {
                self.tap_for_current |= !self.link.down(self.now)
                    && (self.return_check.is_some() || !self.state_heard_on_link);
                let out = self.core.request_machine_state(MachineState::Idle);
                self.ingest(out, Who::StopTap);
            }
            Op::AppRequest(state) => {
                self.user_flow = Some(state);
                let out = self.core.request_machine_state(state);
                self.ingest(out, Who::User);
            }
            Op::SetProfileTarget(g) => {
                let same = g == self.profile_target_g;
                self.honest &= same;
                self.de1_honest &= same;
                self.profile_target_g = g;
                self.apply_targets();
            }
            Op::Dial(g) => {
                // A changed target ends the session's honesty (I22), as before.
                let same = g == self.dial_g && self.dial_ratio.is_none();
                self.honest &= same;
                self.de1_honest &= same;
                // One yield target at a time (`set_yield_override`): setting
                // or clearing the yield clears a ratio, as this cup's ↺ on
                // the yield does (#659).
                self.dial_g = g;
                self.dial_ratio = None;
                self.set_cup(CupField::Yield, g);
            }
            Op::DialRatio(r) => {
                let same = r == self.dial_ratio && self.dial_g.is_none();
                self.honest &= same;
                self.de1_honest &= same;
                self.dial_ratio = r;
                self.dial_g = None;
                self.set_cup(CupField::Ratio, r);
            }
            Op::SetProfileRatio(r) => {
                let same = r == self.profile_ratio;
                self.honest &= same;
                self.de1_honest &= same;
                self.profile_ratio = r;
                self.apply_targets();
            }
            Op::SetDose(g) => {
                if self.open_mode == Some(ActiveMode::Espresso) && g != self.dose_g {
                    self.coverage.mid_shot_doses += 1;
                }
                // Mid-shot the target stays (the core froze the shot's dose at
                // its start, and so did the oracle), so the session stays
                // honest: I22 and I13 both judge it against the locked target.
                self.dose_g = g;
                // Its place in the cup's order (#740): a weigh after it wins.
                self.typed_seq = g.map(|_| {
                    self.dose_seq += 1;
                    self.dose_seq
                });
                self.set_cup(CupField::Dose, g);
            }
            Op::SetVolumeLimit(ml) => {
                self.limit_free &= ml.is_none();
                self.volume_limit_ml = ml;
                self.apply_targets();
            }
            Op::SetMaxTime(s) => {
                self.max_time_s = s;
                self.apply_targets();
            }
            Op::SetSteamTarget(c) => self.set_steam_target(c),
            Op::SetAutoTare(on) => {
                self.auto_tare = on;
                self.core.set_auto_tare(on);
            }
            Op::SetStepWeight(g) => self.set_step_weight(g),
            Op::Scale(mode) => self.set_scale_mode(mode),
            Op::StallAt { grams } => self.stall_at_g = Some(grams),
            Op::Load { grams, ms } => {
                self.honest = false;
                let now = self.now;
                if let Some(scale) = &mut self.scale {
                    scale.add_load(grams, ms.map(|ms| now + ms));
                }
            }
            Op::ScaleDisconnect => {
                self.honest = false;
                self.scale = None;
                self.core.disconnect_scale();
                self.core_has_scale = false;
            }
            Op::ScaleConnect => {
                if self.scale.is_none() {
                    self.honest = false;
                    self.scale = Some(SimScale::new(self.tare_latency_ms));
                    self.core.connect_scale("BOOKOO_SC", &[]);
                    self.core_has_scale = true;
                    self.scale_fresh = true;
                    self.last_load = 0.0;
                }
            }
            Op::ScaleLinkDown => {
                if self.scale.is_some() && !self.scale_link_down {
                    self.honest = false;
                    self.scale_link_down = true;
                    if let Some(scale) = &mut self.scale {
                        scale.drop_queue();
                    }
                    self.core.disconnect_scale();
                    self.core_has_scale = false;
                }
            }
            Op::ScaleLinkUp => self.scale_link_up(),
            Op::ScaleHeal => {
                self.scale_link_up();
                self.stall_at_g = None;
                if let Some(scale) = &mut self.scale {
                    scale.clear_load();
                    scale.lose_next_tare(false);
                }
                self.set_scale_mode(ScaleMode::Healthy);
            }
            Op::LoseTare => {
                if let Some(scale) = &mut self.scale {
                    scale.lose_next_tare(true);
                }
            }
            Op::SetTareLatency(ms) => self.set_tare_latency(ms),
            Op::LoseWrites(n) => self.link.lose_writes += n,
            Op::DuplicateWrites(n) => self.link.duplicate_writes += n,
            Op::LoseStates(n) => {
                self.honest = false;
                self.de1_honest = false;
                // The core may miss the shot's stop: its view of it blurs.
                if let Some(shot) = &mut self.oracle_shot {
                    shot.blurred = true;
                }
                self.link.lose_states += n;
            }
            Op::MuteSamples { ms } => {
                self.honest = false;
                self.de1_honest = false;
                self.link.samples_muted_until = self.now + ms;
            }
            Op::HangWrite => self.lane.hang_next = true,
            Op::ReorderWrites => self.lane.reorder_next = true,
            Op::DelayWrite { ms } => self.lane.delay_next_ms = ms,
            Op::LinkDown { ms } => {
                self.honest = false;
                self.de1_honest = false;
                if !self.link.down(self.now) {
                    self.coverage.drops += 1;
                    self.link.down_until = Some(self.now + ms);
                    self.lane.clear();
                    // An outage runs from the first drop, as the core's does:
                    // a link that drops again before any state arrived is the
                    // same outage, since nothing was heard in between.
                    if self.state_heard_on_link || self.down_at.is_none() {
                        self.down_at = Some(self.now);
                    }
                    self.state_heard_on_link = false;
                    // The outage may raise the alert again.
                    self.alerts = 0;
                    self.flow_request_at = None;
                    if let Some(shot) = &mut self.oracle_shot {
                        shot.blurred = true;
                    }
                    let out = self.core.de1_link_lost();
                    self.ingest(out, Who::Core);
                    self.was_down = true;
                }
            }
            Op::FlowEstimateStop(on) => self.set_flow_estimate_stop(on),
            Op::MilkSetup => self.milk_setup(),
            Op::ArmMilkDrink => self.arm_milk_drink(),
            Op::SteamStopSooner => {
                let out = self.core.steam_stop_sooner();
                self.ingest(out, Who::User);
            }
            Op::SteamTopUp => {
                let out = self.core.steam_top_up();
                self.coverage.top_ups += u32::from(
                    self.core
                        .steam_from_milk_view()
                        .top_up
                        .is_some_and(|t| t != de1_app::SteamTopUp::Offered),
                );
                self.ingest(out, Who::User);
            }
            Op::SteamCalibrating(open) => {
                let out = self.core.set_steam_calibrating(open);
                self.ingest(out, Who::User);
            }
            Op::RecipeAct(action) => self.recipe_act(action),
            Op::DoseScaleConnect => {
                if self.dose_pan.is_none() {
                    self.core.connect_dose_scale("BOOKOO_SC", &[]);
                    self.dose_pan = Some(0.0);
                    self.dose_window.clear();
                    self.dose_episode = false;
                }
            }
            Op::DoseScaleDrop => {
                if self.dose_pan.take().is_some() {
                    let out = self.core.disconnect_dose_scale();
                    self.ingest(out, Who::Core);
                    self.dose_window.clear();
                    self.dose_episode = false;
                }
            }
            Op::DoseWeigh { grams } => {
                if let Some(pan) = self.dose_pan.as_mut() {
                    *pan = grams;
                }
            }
            Op::SwitchProfile => {
                if self.open_mode.is_some() && self.held_target.is_none() {
                    self.held_target = Some((self.weight_target(), self.profile_b));
                    self.held_uncertain = self.cup_uncertain;
                }
                self.profile_b = !self.profile_b;
                // Another profile ends this cup (#659), whatever the last
                // shot did; a running shot keeps its held target until it is
                // back on its profile, whose target no longer has the cup's
                // changes: the session's target moved, as by a dial. With the cup
                // in doubt it may have had some, and the target moved (#1404).
                let had_changes = self.cup_uncertain || !self.oracle_cup().is_empty();
                if self.open_mode.is_some() && had_changes {
                    self.honest = false;
                    self.de1_honest = false;
                }
                self.set_oracle_cup(CupChanges::default());
                self.cup_uncertain = false;
                if self
                    .held_target
                    .is_some_and(|(_, held_b)| held_b == self.profile_b)
                {
                    self.held_target = None;
                }
                self.apply_targets();
            }
            Op::Attach => {
                self.honest = false;
                self.de1_honest = false;
                // This cup is persisted until it ends (#659), and so is the
                // flow ledger: a shell seeds the new core with both, as after a
                // reload.
                let cup = self.core.cup_json();
                let ledger = self.core.flow_calibration_json();
                self.flow_request_at = None;
                // The old core's shot never completes, nor ends this cup.
                self.oracle_shot = None;
                self.blur_pending = false;
                self.core = CremaCore::new();
                self.core.load_flow_calibration_json(Some(&ledger));
                self.core_has_scale = false;
                self.core.set_read_only(self.read_only);
                self.core.set_start_settings(self.pre_flush, false, false);
                self.core.set_flow_estimate_stop(self.flow_estimate_stop);
                let out = self
                    .core
                    .load_cup_json(Some(&cup), Duration::from_millis(self.now));
                self.ingest(out, Who::User);
                // The dose scale reconnects to the new core (#664), which
                // knows the cup's reading but no capture, claim or held
                // weigh: those were the old core's.
                if self.dose_pan.is_some() {
                    self.core.connect_dose_scale("BOOKOO_SC", &[]);
                }
                self.dose_window.clear();
                self.dose_episode = false;
                // The cup keeps a held weigh: the machine may still be pouring
                // its shot. The new core has no shot open yet.
                self.core_shot_open = false;
                self.dose_last = None;
                if let Some(w) = self.weighed.as_mut() {
                    w.claimed = false;
                }
                self.apply_targets();
                self.reported = None;
                self.heard = None;
                self.state_heard_on_link = false;
                self.last_sample_frame = None;
                self.starting = false;
                self.start_from = None;
                self.open_mode = None;
                self.unseen = false;
                self.lane.clear();
                self.stale_open = false;
                self.dead_open = false;
                self.stopped_this_flow = false;
                if self.link.down(self.now) {
                    self.attach_owed = true;
                } else {
                    self.attach();
                }
                // The relaunched app connects the scale again, which kept
                // its own zero; the multi-fault model leaves that to a
                // drawn `ScaleConnect`.
                if self.strict && self.scale.is_some() && !self.scale_link_down {
                    self.core.connect_scale("BOOKOO_SC", &[]);
                    self.core_has_scale = true;
                    self.scale_fresh = true;
                }
            }
            Op::De1Reset => {
                self.honest = false;
                self.de1_honest = false;
                self.flow_request_at = None;
                // A shot in its drip settle completes in the reset (and its
                // cup end is decided then); one still pouring never does.
                let out = self.core.reset();
                self.ingest(out, Who::Core);
                // A held weigh stays held: the pour may go on (#664). The
                // reset core has no shot open.
                self.core_shot_open = false;
                self.oracle_shot = None;
                self.blur_pending = false;
                self.reported = None;
                self.heard = None;
                self.state_heard_on_link = false;
                self.last_sample_frame = None;
                self.starting = false;
                self.start_from = None;
                self.open_mode = None;
                self.held_target = None;
                self.unseen = false;
                self.lane.clear();
                self.stale_open = false;
                self.dead_open = false;
                self.stopped_this_flow = false;
                if self.link.down(self.now) {
                    self.attach_owed = true;
                } else {
                    self.attach_with(false);
                }
            }
        }
    }

    /// The scale's link is back after [`Op::ScaleLinkDown`].
    fn scale_link_up(&mut self) {
        if !std::mem::take(&mut self.scale_link_down) {
            return;
        }
        self.honest = false;
        self.core.connect_scale("BOOKOO_SC", &[]);
        self.core_has_scale = true;
        self.scale_fresh = true;
    }

    /// The scale starts misbehaving. For I22, an honest scale that stops
    /// sending after the gate leaves the session honest, since the estimate
    /// owns the stop from there; one that stops before it leaves the session
    /// `Blind`, and the backstop is the design's. Once lost, any other mode
    /// (a return included) ends the session's honesty.
    fn set_scale_mode(&mut self, mode: ScaleMode) {
        // I30: a Bookoo episode plays out at the next tare, whenever that is:
        // the whole session counts. Any other mode from now, a bump to its end.
        let until = match mode {
            ScaleMode::Bookoo { .. } => u64::MAX,
            ScaleMode::Bump { ms, .. } => self.now + ms,
            _ => self.now,
        };
        self.scale_changed(until);
        let pouring = self.open_mode == Some(ActiveMode::Espresso) && self.flowed;
        let Some(scale) = &mut self.scale else {
            return;
        };
        scale.set_mode(mode);
        if self.scale_lost {
            self.honest &= scale.lost();
        } else if scale.lost() && pouring && self.trusted && self.honest {
            self.scale_lost = true;
            self.coverage.lost_judged += 1;
        } else {
            self.honest &= scale.honest();
        }
    }

    fn app_start(&mut self, yield_g: f32) {
        // The user sets the profile's yield, which a shell makes the desired
        // profile at once, and taps Start on it with the dial as it is: a
        // second start of the same one needs no upload.
        let same = self.profile_target_g == Some(yield_g);
        self.honest &= same;
        self.de1_honest &= same;
        self.profile_target_g = Some(yield_g);
        self.apply_targets();
        let (profile, qc) = self.desired();
        self.user_flow = Some(MachineState::Espresso);
        let result = self
            .core
            .start_shot(&profile, &qc, Duration::from_millis(self.now));
        if result.accepted {
            self.coverage.starts += 1;
            self.starting = true;
            self.start_from = self.heard.filter(|s| s.is_flow_state());
            if self.start_from.is_some() {
                self.coverage.starts_over_a_flow += 1;
            }
            // The headspace refills when the machine enters the flow (`land`).
        }
        self.ingest(result.output, Who::User);
    }

    /// [`Op::MilkSetup`]: the jug in the library, and 150 g of milk in 30 s
    /// at the sweep's steam flow (0.2 s/g) on the attached DE1.
    fn milk_setup(&mut self) {
        let jug = de1_domain::Container {
            id: "container:model-jug".to_owned(),
            name: "Model jug".to_owned(),
            empty_g: MILK_JUG_G,
            capacity_g: Some(700.0),
            shape: de1_domain::ContainerShape::Jug,
            usual_scale: de1_domain::ContainerShape::Jug.default_usual_scale(),
            usual_contents: Some(de1_domain::Contents::Milk),
            ..de1_domain::Container::default()
        };
        let out = self.core.set_containers(vec![jug]);
        self.ingest(out, Who::User);
        let point = de1_domain::CalibrationPoint {
            flow_ml_s: ConnectSweepSettings::default().steam_flow_ml_s,
            milk_g: 150.0,
            seconds: 30.0,
            finish_c: de1_domain::DEFAULT_FINISH_C,
            at_ms: 1,
            source: de1_domain::CalibrationSource::Guided,
        };
        if let Ok(out) = self.core.add_steam_calibration_point(point) {
            self.ingest(out, Who::User);
        }
    }

    fn run_now(&self) -> de1_domain::RunNow {
        de1_domain::RunNow {
            mono_ms: self.now,
            wall_ms: WALL_BASE_MS + self.now,
        }
    }

    /// The shell takes the run's checkpoints, as it does live.
    fn drain_recipe(&mut self) {
        while let Some(change) = self.core.take_recipe_session_change() {
            let steamed = change.events.iter().any(|e| {
                matches!(e, de1_domain::RunEvent::FlowCounted { run_ref, .. }
                    if run_ref.step_id == STEP_STEAM_ID)
            });
            self.coverage.steps_steamed += u32::from(steamed);
        }
    }

    /// [`Op::ArmMilkDrink`].
    fn arm_milk_drink(&mut self) {
        self.drain_recipe();
        let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": "recipe:model", "name": "Model drink",
            "createdAt": 1, "updatedAt": 1,
            "steps": [
                {"id": "s_tap00001", "kind": "instruction", "label": "Warm the cup"},
                {"id": STEP_STEAM_ID, "kind": "steam", "milkG": STEP_MILK_G,
                 "steamS": 25, "steamTempC": STEP_STEAM_C},
                {"id": "s_tap00002", "kind": "instruction", "label": "Pour"},
            ]
        }))
        .expect("a recipe");
        let authority = de1_domain::CaptureAuthority {
            generation: 1,
            epoch: "epoch:model".into(),
        };
        let at = self.run_now();
        // Refused while a run is in progress or the machine flows.
        let _ = self.core.recipe_attributed_arm(
            doc,
            de1_domain::RunArm::default(),
            &de1_domain::RecipeFacts::default(),
            &authority,
            at,
        );
        self.drain_recipe();
    }

    /// [`Op::RecipeAct`].
    fn recipe_act(&mut self, action: de1_domain::RunActionKind) {
        self.drain_recipe();
        let Some(view) = self.core.recipe_run_view() else {
            return;
        };
        let Some(run_id) = view.run_id else { return };
        let action = de1_domain::RunAction {
            run_id,
            step_id: view.current,
            action,
        };
        let at = self.run_now();
        let origin = de1_app::ActionOrigin::LocalTap;
        if let Ok(change) = self.core.recipe_action(action, &origin, at, None, None) {
            match change {
                de1_app::RecipeHandChange::Checkpoint { output, .. }
                | de1_app::RecipeHandChange::Machine(output) => self.ingest(output, Who::User),
                de1_app::RecipeHandChange::Observed(_) => {}
            }
        }
        self.drain_recipe();
    }

    /// The run's phase while its Steam step is still to do, from what the
    /// runner shows.
    #[must_use]
    pub fn steam_step_pending(&self) -> Option<de1_domain::RunPhase> {
        let view = self.core.recipe_run_view()?;
        let step = view.steps.iter().find(|s| s.id == STEP_STEAM_ID)?;
        matches!(
            step.status,
            de1_domain::StepStatus::Pending | de1_domain::StepStatus::Current
        )
        .then_some(view.phase)
    }

    /// The hottest steam a packet may ask for (I9): the user's target, or a
    /// pending Steam step's while its run is in progress and the user has
    /// steam on.
    fn steam_ceiling_c(&self) -> f32 {
        let started = matches!(
            self.steam_step_pending(),
            Some(de1_domain::RunPhase::Running | de1_domain::RunPhase::Paused)
        );
        if started && self.steam_target_c >= de1_domain::STEAM_TEMP_MIN_C {
            self.steam_target_c.max(STEP_STEAM_C)
        } else {
            self.steam_target_c
        }
    }

    fn set_steam_target(&mut self, celsius: f32) {
        self.steam_target_c = celsius;
        self.user_steam_timeout = 60.0;
        let targets = de1_app::SteamHotWaterTargets {
            steam_temp_c: celsius,
            steam_timeout_s: 60.0,
            hot_water_temp_c: 85.0,
            hot_water: de1_domain::HotWaterDose {
                mode: de1_domain::HotWaterMode::Volume,
                volume_ml: self.hot_water_ml,
                ..de1_domain::HotWaterDose::default()
            },
        };
        let out = self.core.set_steam_hotwater_targets(&targets);
        self.ingest(out, Who::User);
    }

    fn set_step_weight(&mut self, grams: Option<f32>) {
        self.step_weight_g = grams;
        let mut profile = de1_domain::cold_maintenance_profile();
        let step = profile.steps[0].clone();
        profile.steps = vec![step.clone(), step.clone(), step];
        for step in &mut profile.steps {
            step.weight = None;
            step.exit = None;
        }
        profile.steps[0].weight = grams;
        self.core.set_active_profile(Some(&profile));
        // A cleaning profile is active now: a shot may be skipped, not kept.
        self.beverage_unsure = true;
        if let Some(shot) = &mut self.oracle_shot {
            shot.blurred = true;
        }
    }

    fn report_state(&mut self) {
        let bytes = self.de1.state_bytes();
        if self.reported == Some(bytes) {
            return;
        }
        self.reported = Some(bytes);
        if !self.de1.active() {
            self.stopped_this_flow = false;
        }
        if self.link.lose_states > 0 {
            self.link.lose_states -= 1;
            // A lost report of water already moving (a flow state past its
            // pre-flow substates): the session the core opens on a later
            // report misses that water, so it isn't heard from its start.
            let pre_flow = [
                SubState::Ready,
                SubState::Heating,
                SubState::FinalHeating,
                SubState::Stabilising,
            ]
            .iter()
            .any(|s| *s as u8 == bytes[1]);
            self.lost_since_rest |= ActiveMode::of(self.de1.state).is_some() && !pre_flow;
            return;
        }
        // A lost report can leave the core in another flow than the machine's,
        // so a new state heard is a new episode too.
        if self.heard != Some(self.de1.state) {
            self.stopped_this_flow = false;
        }
        self.heard = Some(self.de1.state);
        if !matches!(self.de1.state, MachineState::Idle | MachineState::Sleep) {
            self.flow_request_at = None;
        }
        self.lost_since_rest &= !matches!(self.de1.state, MachineState::Idle | MachineState::Sleep);
        self.track_stop(bytes[1]);
        if self.start_from != self.heard {
            self.start_from = None;
        }
        self.track_session(bytes[1]);
        self.tap_for_current &= self.return_check.is_some();
        let out = self
            .core
            .on_notification(Source::De1State, &bytes, self.now);
        self.ingest(out, Who::Core);
        self.check_replaced();
        // A weigh held for a shot that no core will complete (a reset or an
        // attach mid-shot) applies once the core hears the machine out of
        // Espresso with no shot of its own (#664), on the state it hears that
        // on, as the core's own check does: an attach's first report too.
        if self.weigh_held.is_some()
            && self.oracle_shot.is_none()
            && !self.core_shot_open
            && self.heard.is_some_and(|s| s != MachineState::Espresso)
        {
            self.release_held();
        }
    }

    /// I6's oracle, apart from the core's own session: a mode opens unseen
    /// only on the first state of a link, past the pre-flow substates.
    fn track_session(&mut self, substate: u8) {
        let first = !std::mem::replace(&mut self.state_heard_on_link, true);
        let mode = ActiveMode::of(self.de1.state);
        let pre_flow = [
            SubState::Ready,
            SubState::Heating,
            SubState::FinalHeating,
            SubState::Stabilising,
        ]
        .iter()
        .any(|s| *s as u8 == substate);
        if mode == self.open_mode {
            // A pre-flow state on return is a new pour, seen from its start,
            // and so is one after an espresso flowed, on any report.
            // Except one that owes a stop which may be for what heats now
            // (X82): it never flowed, or it's steam the person stopped.
            let owes = self.owed_last.is_some()
                && (!self.flowed || (mode == Some(ActiveMode::Steam) && self.owed_by_tap));
            let replaced = (first && mode.is_some() && pre_flow && !owes)
                || (mode == Some(ActiveMode::Espresso) && self.flowed && pre_flow);
            self.flowed = (self.flowed || !pre_flow) && !replaced;
            if self.flowed && mode == Some(ActiveMode::Espresso) {
                self.oracle_shot_flowed();
            }
            if replaced {
                // The replaced espresso stops here; the core's view of it may
                // differ, so its end is the oracle's to doubt.
                if mode == Some(ActiveMode::Espresso) {
                    self.oracle_shot_stopped();
                    if let Some(shot) = &mut self.oracle_shot {
                        shot.blurred = true;
                    }
                    self.oracle_shot_opened();
                }
                self.scale_zero_at_open();
                self.held_target = None;
                self.replacing = true;
                self.unknown_flow = false;
                self.unseen = false;
                self.forget_old_stop();
                self.stops_in_episode = 0;
                self.stopped_this_flow = false;
                self.alerts = 0;
                // The core's frame memory ends with its shot, a replaced one
                // too: an outage later in the new shot has no frame to compare.
                self.last_sample_frame = None;
            }
            return;
        }
        if self.open_mode == Some(ActiveMode::Espresso) {
            self.oracle_shot_stopped();
        }
        self.open_mode = mode;
        self.held_target = None;
        if mode == Some(ActiveMode::Espresso) {
            self.oracle_shot_opened();
            self.scale_zero_at_open();
        }
        self.flowed = !pre_flow;
        if self.flowed && mode == Some(ActiveMode::Espresso) {
            self.oracle_shot_flowed();
        }
        // The core's frame memory ends with its shot.
        self.last_sample_frame = None;
        self.unseen = !self.read_only && mode.is_some() && first && !pre_flow;
        let weighs = matches!(mode, Some(ActiveMode::Espresso | ActiveMode::HotWater))
            && self.scale.is_some()
            && self.weight_target().is_some();
        if self.unseen && weighs {
            self.coverage.unseen += 1;
        }
    }

    /// A load the core can't see: one that changed while no readings were
    /// arriving. Called on each reading, before it counts as heard.
    fn watch_unseen_load(&mut self) {
        // A scale connected mid-session is a return too, however soon its
        // first reading comes: the core has nothing from it to compare with.
        let fresh = std::mem::take(&mut self.scale_fresh);
        let gap_ms = self
            .last_weight_ms
            .filter(|_| !fresh)
            .map_or(u64::MAX, |at| self.now.saturating_sub(at));
        let load = self.scale.as_ref().map_or(0.0, |s| s.load_now(self.now));
        let load_step = load - std::mem::replace(&mut self.last_load, load);
        let cup = self.true_cup_g();
        let gain = cup - std::mem::replace(&mut self.last_cup_g, cup);
        // Before flow the step detector judges every reading, the first after
        // a gap included (#389), so preheat only moves the comparison on.
        let pouring = self.open_mode == Some(ActiveMode::Espresso) && self.flowed;
        if !pouring {
            return;
        }
        // A reading missed (the sim's scale reports every step), and the load
        // changed meanwhile.
        if gap_ms > STEP_MS && load_step != 0.0 && load != 0.0 {
            #[allow(clippy::cast_precision_loss)]
            let gap_s = gap_ms.min(60_000) as f32 / 1000.0;
            let step = gain + load_step;
            // A step within [`BAND_AMBIGUITY_G`] of a band's edge counts as
            // accepted: the core and the oracle measure it from different
            // floats (the core from its readings and the DE1's pour, the
            // oracle from the true cup gain), so at the edge either side may
            // round the other way, and a case the core decides by a float
            // can't fail I13 (REVIEW-553 F2: a 1.6 s stall, then a 7 g bump,
            // read 17.4 g on a band of 17.4 g).
            let accepted = if gap_ms >= 1_000 {
                // A return: `Tared` has no check; after the gate, the core's
                // band, `last − 3 g` to `last + 1.5 × poured + 5 g`.
                !self.gate_seen
                    || (-3.0 - BAND_AMBIGUITY_G..=1.5 * gain.max(0.0) + 5.0 + BAND_AMBIGUITY_G)
                        .contains(&step)
            } else {
                // Not a return: the step band, `3 g + 12 g/s × dt`.
                step.abs() <= 3.0 + 12.0 * gap_s + BAND_AMBIGUITY_G
            };
            // A new scale's first reading over the target (or 50 g) is the
            // untared-cup guard's, which the model must still see.
            let guarded = fresh
                && self
                    .weight_target()
                    .is_some_and(|t| self.cup.grams + load > t.min(50.0));
            if accepted && !guarded && !std::mem::replace(&mut self.unseen_load, true) {
                self.coverage.unseen_loads += 1;
            }
        }
        // The unseen load came off on a live reading, where the core sees the
        // fall. Since #748 a fall like that after the gate takes the load out
        // of `last`, so the estimate no longer counts it, and I13 judges the
        // session again: the 2026-12-04 case stopped at a true 28.2 g of 36
        // on the estimate with I13 skipped.
        if self.unseen_load && gap_ms <= STEP_MS && load == 0.0 && load_step < 0.0 {
            self.unseen_load = false;
        }
        if cup >= 5.0 {
            let since = *self.gate_since.get_or_insert(self.now);
            if !self.gate_seen && self.now.saturating_sub(since) >= 1_000 {
                self.gate_seen = true;
                self.gate_at_ms = Some(self.now);
            }
        } else {
            self.gate_since = None;
        }
    }

    /// I13's zero for a new espresso session: what the scale reads now.
    fn scale_zero_at_open(&mut self) {
        // The dose this espresso started with: a ratio target's, for its whole
        // pour (the core's `ShotEvent::Started` lock), a weighed one included
        // (#664); the start claims the weigh, and a kept shot spends the
        // reading it started on.
        self.lock_dose();
        self.lock_before_core_start = true;
        self.unseen_load = false;
        self.gate_since = None;
        self.gate_seen = false;
        self.gate_at_ms = None;
        self.blind_due = false;
        self.restart_trust();
        self.last_cup_g = self.true_cup_g();
        self.last_load = self.scale.as_ref().map_or(0.0, |s| s.load_now(self.now));
        let (now, cup) = (self.now, self.cup.grams);
        let reads = self
            .scale
            .as_mut()
            .map(|scale| scale.session_opened(now, cup));
        // The gate and rule (b) assume a session starts from a zeroed cup: a
        // tare at the start, or a scale already near zero (the pre-shot zero
        // correction's 2 g). With auto-tare off on a loaded scale, the zero is
        // the user's and the design makes no weight-stop promise.
        self.opened_near_zero = self.auto_tare || reads.is_none_or(|g| g.abs() <= 2.0);
        // With auto-tare off the core opens on the last reading it heard,
        // which a load lifted since (the scale silent meanwhile) leaves
        // loaded: `Refused { ScaleNotTared }`, and the backstop is the
        // design's.
        let heard_zero = self.auto_tare || self.last_reading_g.is_none_or(|g| g.abs() <= 2.0);
        self.honest = self.scale.as_ref().is_some_and(SimScale::honest)
            && heard_zero
            && self.core_has_scale
            && !self.link.down(self.now)
            && self.link.lose_states == 0
            && !self.lost_since_rest
            && self.now >= self.link.samples_muted_until;
        self.de1_honest = heard_zero
            && !self.link.down(self.now)
            && self.link.lose_states == 0
            && !self.lost_since_rest
            && self.now >= self.link.samples_muted_until;
        self.late_due = None;
        self.late_failed = false;
        self.overrun_since = None;
        self.flow_at_ms = None;
        self.anomaly_seen = false;
        self.blind_failed = false;
        self.estimate_seen = false;
        self.connected_in_session = false;
        self.tare_at_flow = false;
        self.scale_lost = false;
        self.limit_free = self.volume_limit_ml.is_none();
        self.overshot = false;
        self.open_cup_g = self.cup.grams;
        self.opened_dry = self.de1.poured_ml() == 0.0;
    }

    /// The dose the open espresso started with, and where it comes from:
    /// taken at its open, and again when a verdict on the shot before lands
    /// before the core's own start (#773). With the spend of a reading still
    /// in doubt, the ratio target's other candidate is the dose with that
    /// reading the other way.
    fn lock_dose(&mut self) {
        self.dose_lock = Some(self.dose_now());
        self.dose_lock_alt = self.spend_doubt.and_then(|(seq, _)| {
            let w = self.weighed.filter(|w| w.seq == seq)?;
            Some(self.dose_with_reading_spent(!w.spent))
        });
        let source = if self.reading_wins() {
            match self.weighed.as_mut() {
                Some(w) if !w.claimed => {
                    w.claimed = true;
                    self.coverage.weighed_shots += 1;
                    de1_domain::DoseSource::Scale
                }
                // One weigh, one shot.
                _ => de1_domain::DoseSource::Typed,
            }
        } else if self.dose_g.is_some_and(|g| g > 0.0) {
            de1_domain::DoseSource::Typed
        } else {
            de1_domain::DoseSource::Profile
        };
        // A maintenance profile may be active: the core takes no cup dose
        // there, so which shot claims the weigh can't be told.
        if self.beverage_unsure {
            self.dose_uncertain = true;
        }
        // Opened under a doubt (which cup applies, whether a reading was
        // spent): the source is one of two, and a later clear of the doubt
        // (a profile switch, a verdict) doesn't reach back to it (#774).
        let doubted = self.cup_uncertain || self.dose_uncertain || self.spend_doubt.is_some();
        if let Some(shot) = self.oracle_shot.as_mut() {
            shot.dose_source = (!doubted).then_some(source);
        }
        self.weighed_at_open = self.weighed.filter(|w| !w.spent).map(|w| w.seq);
    }

    /// I22's gate starts over, as the core's flow estimate does when a
    /// session opens or its tare lands.
    fn restart_trust(&mut self) {
        self.trust_flow.reset();
        self.trust_since = None;
        self.trusted = false;
    }

    /// I22's gate on a reading of an open espresso.
    fn watch_trust(&mut self, grams: f32) {
        if self.open_mode != Some(ActiveMode::Espresso) || self.trusted {
            return;
        }
        let flow = self
            .trust_flow
            .update(grams, Duration::from_millis(self.now))
            .flow;
        if grams >= 5.0 && flow >= 0.5 {
            let (since, from_g) = *self.trust_since.get_or_insert((self.now, grams));
            self.trusted = self.now.saturating_sub(since) >= 1_000 && grams - from_g >= 0.5;
        } else {
            self.trust_since = None;
        }
    }

    /// I6 both ways: the core's reading of the session matches the oracle's.
    /// "No scale" outranks the reason, and a core attached during an outage
    /// has no scale until the shells' next connect.
    fn check_session(&mut self) {
        let blocked = self.core.weight_stop_blocked_by();
        // The weight row is espresso's; a hot-water pour's own effects are
        // checked at the tare, the skip and the stop.
        if self.open_mode != Some(ActiveMode::Espresso)
            || self.cup_uncertain
            || self.scale.is_none()
            || self.weight_target().is_none()
            || blocked == Some("no-scale")
        {
            return;
        }
        let core_unseen = blocked == Some("began-unseen");
        if core_unseen != self.unseen {
            let unseen = self.unseen;
            self.violate(
                Invariant::UnseenShotNeverWeighed,
                format!("core says unseen {core_unseen}, oracle {unseen}"),
            );
        }
    }

    fn step(&mut self) {
        self.now += STEP_MS;
        let poured = self.de1.step(STEP_MS);
        if self.de1.pours_into_cup() {
            self.cup.pour(poured);
        }
        // The shell's guard on an idle-only packet: the DE1 it last heard
        // is idle (#847). The link's own queue dies with the link.
        let idle = self.heard == Some(MachineState::Idle);
        let (landed, refused) = self.lane.step_guarded(self.now, idle);
        for write in landed {
            self.land(write);
        }
        for write in refused {
            self.coverage.idle_writes_held += 1;
            if let Some(token) = write.token {
                let out = self.core.shot_settings_write_result(&token, false);
                self.refused_in_pour = self.heard == Some(MachineState::HotWater);
                self.ingest(out, Who::Core);
                self.refused_in_pour = false;
            }
        }
        let down = self.link.down(self.now);
        if !down {
            if self.was_down {
                self.was_down = false;
                self.reported = None;
                // A core that never had a connect setup reads the whole
                // identity, the machine model with it (#1053): without it the
                // core knows no machine, and no ledger bounds a blind shot.
                // The scale keeps its own link.
                if std::mem::take(&mut self.attach_owed) {
                    self.attach_with(false);
                } else {
                    self.reconnect_identity();
                }
            }
            if std::mem::take(&mut self.read_requested) {
                // A read's reply comes whatever was reported before.
                self.reported = None;
            }
            self.report_state();
            if self.now.is_multiple_of(SAMPLE_MS)
                && self.de1.sends_samples()
                && self.now >= self.link.samples_muted_until
            {
                // The DE1's own counter: mains half-cycles, 120 a second at
                // 60 Hz, running whether or not samples are sent.
                #[allow(clippy::cast_possible_truncation)]
                {
                    self.sample_clock = (self.now * 120 / 1_000) as u16;
                }
                self.skips_since_sample = 0;
                self.samples_heard += 1;
                let sample = self.de1.sample(self.sample_clock);
                if self.de1.group_flow() >= 0.3 {
                    self.flow_samples_since_stop += 1;
                }
                if let Some((before, at, outage)) = self.return_check.take() {
                    let tap = std::mem::take(&mut self.tap_for_current);
                    if self.now.saturating_sub(at) >= 1_000 {
                        // Too late to settle it: the core's rule too.
                        self.outage_unsure();
                    } else if before.is_some_and(|b| self.de1.frame < b) {
                        // A new shot, begun during the outage: it owes only
                        // a tap that was for it.
                        // A mirror follows the hub, which saw it begin. The old
                        // shot's frame memory ends with it, and so does a target
                        // it held from a profile switch: the new shot runs the
                        // profile desired now (#743).
                        self.replacing = true;
                        self.last_sample_frame = None;
                        self.held_target = None;
                        self.split_since_state = true;
                        self.unseen = !self.read_only;
                        self.tap_for_current = tap;
                        self.forget_old_stop();
                        self.stops_in_episode = 0;
                        self.stopped_this_flow = false;
                        self.alerts = 0;
                    } else if outage > 60_000 {
                        self.outage_unsure();
                    }
                } else if self.state_heard_on_link
                    && self.open_mode == Some(ActiveMode::Espresso)
                    && self.last_sample_frame.is_some_and(|b| self.de1.frame < b)
                {
                    // A lower frame on a link that's up: the shot heard is
                    // over, its end and the next flow's start lost. A new
                    // session, Unseen; a stop owed carries over (§3.3), and
                    // with none, a leg may fire again. The old shot's frame
                    // memory ends with it, and so does a held target (#743).
                    self.replacing = true;
                    self.last_sample_frame = None;
                    self.held_target = None;
                    self.split_since_state = true;
                    self.unseen = !self.read_only;
                    if self.owed_last.is_none() {
                        self.stops_in_episode = 0;
                        self.stopped_this_flow = false;
                        self.alerts = 0;
                    }
                }
                // The frame of the shot the core hears, as the core keeps it:
                // any sample in flow by its own pressure and flow while an
                // espresso is open and heard flowing, since a flow whose
                // states were lost reads as its samples, and the DE1 reports
                // the last shot's frame until flow begins. A 0-bar tail on
                // the old frame after the flow ended doesn't count. Before a
                // link's first state, a sample only raises it.
                if self.open_mode == Some(ActiveMode::Espresso)
                    && sample_in_flow(&sample)
                    && self
                        .heard_sub
                        .is_some_and(|s| !de1_domain::session::is_pre_flow(s))
                    && (self.state_heard_on_link
                        || self.last_sample_frame.is_none_or(|f| self.de1.frame > f))
                {
                    self.last_sample_frame = Some(self.de1.frame);
                }
                let out = self
                    .core
                    .on_notification(Source::De1ShotSample, &sample, self.now);
                self.ingest(out, Who::Core);
                self.check_replaced();
            }
        }
        // The dose scale reports its pan, 10 Hz (#664): the core and the
        // oracle each judge it.
        if let Some(g) = self.dose_pan {
            let before = self.core.cup().dose_reading;
            let out =
                self.core
                    .on_notification(Source::DoseScaleWeight, &SimScale::frame(g), self.now);
            self.ingest(out, Who::Core);
            self.oracle_dose_reading(g);
            // I27: by the oracle's record, a shot is open (and the core says
            // so too): no weigh becomes this cup's dose until it completes.
            let after = self.core.cup().dose_reading;
            if after != before && self.oracle_shot.is_some() && self.core_shot_open {
                self.violate(
                    Invariant::MidShotWeighIsNextShots,
                    format!("a weigh during the shot became the dose: {before:?} -> {after:?}"),
                );
            }
        }
        // A re-zero mid-pour is a disturbance; between pours it's the zero.
        let pouring = self.open_mode == Some(ActiveMode::Espresso) && self.flowed;
        // The realistic model counts the pour since the session opened, which
        // a tare still landing doesn't move.
        let cup_so_far = if self.strict {
            self.cup.grams - self.open_cup_g
        } else {
            self.true_cup_g()
        };
        if pouring && self.scale.is_some() && self.stall_at_g.is_some_and(|g| cup_so_far >= g) {
            self.stall_at_g = None;
            self.set_scale_mode(ScaleMode::Stall);
        }
        let (now, cup_now) = (self.now, self.cup.grams);
        let mut readings = self
            .scale
            .as_mut()
            .map(|s| s.readings(now, cup_now))
            .unwrap_or_default();
        // A link that's down carries nothing the scale weighs.
        if self.scale_link_down {
            readings.clear();
        }
        if self.scale.as_mut().is_some_and(SimScale::take_tare_landed) {
            self.restart_trust();
            // I30: a tare landing after first flow can read as a step.
            if self.flowed {
                self.tare_at_flow = true;
            }
        }
        let cup = self.cup.grams;
        let rezero = self.scale.as_mut().and_then(SimScale::take_rezero);
        if let Some(scale) = self.scale.as_mut()
            && rezero.is_some()
            && !pouring
        {
            scale.zero_is_users(cup);
        }
        // §3.5's known limit: a re-zero during a gap before the gate. `Tared`
        // has no returning check, so the core can't see it, and a virtual zero
        // it latched for a load that moved since the old zero (a hand tared in
        // and lifted, a spoon) is then off by that load (#389).
        let gap_ms = self
            .last_weight_ms
            .map_or(u64::MAX, |at| self.now.saturating_sub(at));
        if pouring
            && !self.gate_seen
            && gap_ms >= 1_000
            && rezero.is_some_and(|moved| moved > 0.0)
            && !std::mem::replace(&mut self.unseen_load, true)
        {
            self.coverage.unseen_loads += 1;
        }
        // Readings landing on the step go before the tick, as ever; a late
        // one (jitter, or the rest of a burst) after it, at its own time.
        if let Some(scale) = self.scale.as_mut() {
            let counts = scale.take_counts();
            self.coverage.bookoo_episodes += counts.episodes;
            self.coverage.garbage_readings += counts.garbage;
            self.coverage.lost_tares += counts.lost_tares;
        }
        let (on_step, late): (Vec<_>, Vec<_>) = readings.into_iter().partition(|r| r.late_ms == 0);
        for reading in on_step {
            self.deliver_reading(reading);
        }
        let woken = self.wake_at.is_some_and(|at| at <= self.now);
        if self.now.is_multiple_of(TICK_MS) || woken {
            if woken {
                self.wake_at = None;
            }
            let out = self.core.on_tick(self.now);
            self.ingest(out, Who::Core);
        }
        for reading in late {
            self.deliver_reading(reading);
        }
        self.watch_late_due();
        if self
            .return_check
            .is_some_and(|(_, at, _)| self.now.saturating_sub(at) >= 1_000)
        {
            self.return_check = None;
            self.tap_for_current = false;
            self.outage_unsure();
        }
        self.check_session();
        self.check_overshoot();
        self.check_never_blind();
        self.check_late();
        self.check_legs();
        self.check_auto_stop();
        self.check_retries(down);
    }

    /// I13-late's outer bound, on the core's own legs, for a weight target
    /// the core refuses its scale for:
    ///
    /// - **What happened:** a volume leg the core projects stops the shot. A
    ///   pour past it with no stop asked for is an arming slip, a miscounted
    ///   pour or a lost trigger. Blind refusals (`scale-lost`,
    ///   `scale-disturbed`) are judged too: their backstop is structural, and
    ///   that's what a regression would break.
    /// - **What exists:** a refusal that kept no trusted weight (an untared
    ///   cup, a tare never seen landing, a scale too slow, a shot first seen
    ///   mid-pour) has a volume or a time leg. An untared cup that never
    ///   settled had neither and ran to the profile's end (#787). Not judged
    ///   for the blind reasons, which name a session estimating from a trusted
    ///   weight too: the estimate owns that stop.
    ///
    /// The core's projected volume carries its own target, never the
    /// oracle's.
    fn check_bounded(&mut self) {
        let pouring = matches!(self.de1.sub, SubState::Preinfusion | SubState::Pouring);
        if !self.strict
            || self.late_failed
            || self.read_only
            || !pouring
            || self.open_mode != Some(ActiveMode::Espresso)
            || !self.flowed
            || self.stopped_this_flow
            || self.owed_last.is_some()
        {
            return;
        }
        let Some(why) = self.core.weight_stop_blocked_by() else {
            return;
        };
        let kept_nothing = matches!(
            why,
            "untared-cup" | "scale-not-tared" | "scale-too-slow" | "began-unseen"
        );
        // Lost or disturbed before the cup had weight: the core's own Blind
        // (the reason alone also names a scale lost after it, which the
        // estimate finishes).
        let blind = self.core.espresso_weight_blind();
        if !kept_nothing && !blind && !matches!(why, "scale-lost" | "scale-disturbed") {
            return;
        }
        let armed = self.core.auto_stop_view();
        if armed.as_ref().is_some_and(|v| v.triggered) {
            return;
        }
        // Before the auto-stop arms (its first 5 s, counted from attach on a
        // shot first seen mid-pour) no leg fires by design.
        let arming = de1_domain::stop::StopConfig::default().arming_delay;
        let armed = armed.filter(|v| {
            Duration::from_millis(self.now).saturating_sub(v.started)
                > arming + Duration::from_millis(SAMPLE_MS)
        });
        let (_, legs) = self.core.stop_targets_projection();
        let pour_ml = self.core.pour_ml();
        // What happened, judged on the legs the auto-stop holds (a limit set
        // mid-shot is the next shot's); what exists, on the projection.
        // Past the leg for a second and three DE1 samples, so a leg that just
        // came down under the pour (a limit or a target changed mid-shot) has
        // samples to fire on: the volume legs judge only on a sample.
        let overrun = armed
            .and_then(|v| v.targets.volume)
            .filter(|volume_ml| pour_ml > volume_ml + 1.0);
        if overrun.is_none() {
            self.overrun_since = None;
        }
        let (now, samples) = (self.now, self.samples_heard);
        let since = overrun.map(|_| *self.overrun_since.get_or_insert((now, samples)));
        if let Some(volume_ml) = overrun
            && since
                .is_some_and(|(at, heard)| now.saturating_sub(at) >= 1_000 && samples >= heard + 3)
        {
            self.late_failed = true;
            self.violate(
                Invariant::StopsNearTargetWhenScaleRecovers,
                format!("weight refused ({why}), no stop with {pour_ml} ml poured past its {volume_ml} ml leg"),
            );
        } else if kept_nothing && legs.volume.is_none() && legs.max_time.is_none() {
            self.late_failed = true;
            self.violate(
                Invariant::StopsNearTargetWhenScaleRecovers,
                format!("weight refused ({why}) with no volume or time leg to end the shot"),
            );
        } else if blind && legs.volume.is_none() {
            // A blind shot always keeps the backstop (the limit, if lower),
            // whatever else could end it.
            self.late_failed = true;
            self.violate(
                Invariant::StopsNearTargetWhenScaleRecovers,
                format!("weight blind ({why}) with no volume leg to end the shot"),
            );
        }
    }

    /// The delivery gap I30 counts as one the core could see, ms: one step
    /// under the core's [`PRE_GATE_GAP`](de1_domain::scale_trust::PRE_GATE_GAP),
    /// so a gap the core judges is never missed.
    fn gap_seen_ms() -> u64 {
        u64::try_from(de1_domain::scale_trust::PRE_GATE_GAP.as_millis()).unwrap_or(u64::MAX)
            - STEP_MS
    }

    /// A scale op took effect now, lasting until `until`, ms (I30).
    fn scale_changed(&mut self, until: u64) {
        self.scale_changed_ms = Some(self.scale_changed_ms.map_or(until, |at| at.max(until)));
    }

    /// I30: an espresso the realistic model judges, with no scale anomaly the
    /// core could see, is never refused as blind. The anomalies are
    /// over-counted (see [`Invariant::NeverBlindWithoutAnomaly`]), from first flow on.
    fn check_never_blind(&mut self) {
        if self.open_mode != Some(ActiveMode::Espresso) || !self.flowed {
            return;
        }
        let first = self.flow_at_ms.is_none();
        let flow_at = *self.flow_at_ms.get_or_insert(self.now);
        let gap = self
            .last_weight_ms
            .is_none_or(|at| self.now.saturating_sub(at) >= Self::gap_seen_ms())
            || self
                .delivery_gap_ms
                .is_some_and(|at| at.saturating_add(1_000) >= flow_at);
        // A preheat settle needs its readings at rest: 3 s, or longer on a
        // slow scale.
        let window = self
            .scale
            .as_ref()
            .map_or(3_000, |s| (3 * s.every_ms() + 1_000).max(3_000));
        let changed = self
            .scale_changed_ms
            .is_some_and(|at| at.saturating_add(window) >= flow_at);
        let tare = first && self.scale.as_ref().is_some_and(SimScale::tare_in_flight);
        self.tare_at_flow |= tare;
        let anomaly = gap
            || changed
            || self.tare_at_flow
            || self.connected_in_session
            || self.scale.is_none();
        self.anomaly_seen |= anomaly;
        self.blind_due |= anomaly
            && self
                .gate_at_ms
                .is_none_or(|at| self.now <= at.saturating_add(2_000));
        let judged = self.strict
            && !self.anomaly_seen
            && !self.blind_failed
            && self.de1_honest
            && !self.unseen
            && self.judged_strict();
        if first && judged {
            self.coverage.unblind_judged += 1;
        }
        if judged
            && let Some(why @ ("scale-lost" | "scale-disturbed")) =
                self.core.weight_stop_blocked_by()
        {
            self.blind_failed = true;
            self.violate(
                Invariant::NeverBlindWithoutAnomaly,
                format!("blind ({why}) with no scale anomaly the core could see"),
            );
        }
    }

    /// One scale reading reaches the core, landing at `at`.
    fn deliver_reading(&mut self, reading: Reading) {
        let grams = reading.grams;
        let at = self.now + reading.late_ms;
        self.watch_unseen_load();
        self.watch_trust(grams);
        // The truth when weighed, with no gap since the last weighing.
        let gap = self
            .last_weighed_ms
            .is_none_or(|last| reading.weighed_ms.saturating_sub(last) > TRUTH_GAP_MS);
        self.last_weighed_ms = Some(reading.weighed_ms);
        if self.core_has_scale && (grams - reading.truth_g).abs() <= TRUTH_G {
            if gap {
                self.truth_since = None;
            }
            self.truth_since.get_or_insert(reading.weighed_ms);
        } else {
            self.truth_since = None;
        }
        // I30: a reading that isn't the truth (a re-zero, a swing, garbage, a
        // load) is something the core may see. Not one the tare gate holds
        // while a tare is on its way: the tare's landing is judged instead.
        let taring = self.scale.as_ref().is_some_and(SimScale::tare_in_flight);
        if !taring && (grams - reading.truth_g).abs() > 0.5 {
            self.scale_changed(self.now);
        }
        // I30: a delivery gap the core's pre-gate rule can see.
        if self
            .last_weight_ms
            .is_some_and(|last| at.saturating_sub(last) >= Self::gap_seen_ms())
        {
            self.delivery_gap_ms = Some(at);
        }
        self.stale_open = false;
        self.dead_open = false;
        self.weights_heard += 1;
        self.last_weight_ms = Some(at);
        self.last_reading_g = Some(grams);
        let frame = SimScale::frame(grams);
        let out = self.core.on_notification(Source::ScaleWeight, &frame, at);
        self.ingest(out, Who::Core);
    }

    /// Once the open espresso's true cup reaches its target: whether the
    /// scale had read the truth for [`TRUTH_BEFORE_TARGET_MS`] by then, which
    /// is what I13-late judges.
    fn watch_late_due(&mut self) {
        if self.late_due.is_some() || self.open_mode != Some(ActiveMode::Espresso) {
            return;
        }
        // The pour since the session opened: a tare still landing leaves the
        // true net on the last shot's zero.
        if let Some((_, target, _)) = self.weight_targets()
            && self.cup.grams - self.open_cup_g >= target
        {
            // The truth for long enough, and still: a scale silent past
            // the gap now isn't reading it.
            let current = self
                .last_weighed_ms
                .is_some_and(|at| self.now.saturating_sub(at) <= TRUTH_GAP_MS);
            self.late_due = Some(
                current
                    && self
                        .truth_since
                        .is_some_and(|at| self.now.saturating_sub(at) >= TRUTH_BEFORE_TARGET_MS),
            );
            if self.judged_late() {
                self.coverage.late_judged += 1;
            }
        }
    }

    /// Whether I13-late judges the open espresso now.
    fn judged_late(&self) -> bool {
        self.strict
            && !self.late_failed
            && self.late_due == Some(true)
            && self.de1_honest
            && self.limit_free
            && !self.unseen
            && self.judged_strict()
    }

    /// I13-late with no stop at all: the pour passes target plus 6 g with
    /// nothing asked to stop it, as I22's check.
    fn check_late(&mut self) {
        self.check_bounded();
        let pouring = matches!(self.de1.sub, SubState::Preinfusion | SubState::Pouring);
        if !self.judged_late() || !pouring || self.stopped_this_flow || self.owed_last.is_some() {
            return;
        }
        let Some((_, target, _)) = self.weight_targets() else {
            return;
        };
        let grams = self.cup.grams - self.open_cup_g;
        // A shot that may be blind (#753 step 2) waits for its water leg.
        let margin = if self.blind_due {
            self.water_leg_margin()
        } else {
            0.0
        };
        if grams > target + WEIGHT_TOLERANCE_G + margin {
            self.late_failed = true;
            self.violate(
                Invariant::StopsNearTargetWhenScaleRecovers,
                format!("no stop with {grams} g poured of {target} g, the scale back on the truth"),
            );
        }
    }

    /// I13 on the realistic model: as [`Self::judged`], a load the core
    /// couldn't see included, since a shot with one disturbance must still
    /// not stop early.
    fn judged_strict(&self) -> bool {
        !self.read_only
            && !self.cup_uncertain
            && (!self.held_uncertain || self.held_target.is_none())
            && self.opened_near_zero
            && self.open_mode == Some(ActiveMode::Espresso)
            && self.de1.state == MachineState::Espresso
    }

    /// I13 on a weight stop at a true `grams`: not under the target less the
    /// tolerance. While a reading's spend waits for the core's verdict, a
    /// ratio target is the lower of its two candidates, and the core's armed
    /// target must be exactly one of them (#773).
    fn check_early(&mut self, reason: StopReason, grams: f32) {
        let Some((low, high, doubted)) = self.weight_targets() else {
            return;
        };
        if self.ratio_target() {
            if doubted {
                self.coverage.ratio_i13_doubted += 1;
                if let Some(armed) = self.armed_weight
                    && (armed - low).abs() > 0.05
                    && (armed - high).abs() > 0.05
                {
                    self.violate(
                        Invariant::NoEarlyStop,
                        format!("armed target {armed} g is neither {low} g nor {high} g"),
                    );
                }
            } else {
                self.coverage.ratio_i13_strict += 1;
            }
        }
        if grams < low - WEIGHT_TOLERANCE_G {
            self.violate(
                Invariant::NoEarlyStop,
                format!("{reason:?} stop at a true {grams} g of {low} g"),
            );
        }
    }

    /// Whether I13 and I22 judge a stop on the open espresso now: the core
    /// isn't a mirror, the cup opened zeroed, no load moved unseen, and the
    /// machine is in the espresso the oracle tracks.
    fn judged(&self) -> bool {
        !self.read_only
            && !self.cup_uncertain
            && !self.dose_uncertain
            // A ratio target with the reading's spend in doubt (#773): I22
            // and I26 wait. On the realistic model I13 judges it anyway, at
            // the lower candidate (`judged_strict`, `check_early`); on the
            // multi-fault model, which takes I13 from here, it waits too.
            && !self.ratio_spend_doubted()
            && (!self.held_uncertain || self.held_target.is_none())
            && !self.unseen_load
            && self.opened_near_zero
            && self.open_mode == Some(ActiveMode::Espresso)
            // Not a stop that lands on another mode the core didn't hear the
            // machine enter.
            && self.de1.state == MachineState::Espresso
    }

    /// Whether I22 judges the open espresso now: an honest session, seen from
    /// its start (an unseen one has no weight stop, and the backstop is the
    /// design's), and judged as I13 is.
    fn judged_honest(&self) -> bool {
        self.honest && !self.unseen && self.judged()
    }

    /// I22 with no stop at all: on an honest session the pour passes target
    /// plus 6 g while the machine still pours, and nothing has asked it to
    /// stop. A shot whose leg never fires ends on its frames, with no
    /// `StopTriggered` for the stop's own check to judge. It counts what the
    /// cup gained since the session opened, not the true net, which a tare
    /// that hasn't landed yet leaves at the cup before.
    fn check_overshoot(&mut self) {
        let pouring = matches!(self.de1.sub, SubState::Preinfusion | SubState::Pouring);
        // A session that may be blind before its gate (#753 step 2) is
        // I13-late's to judge, with its exemption: the estimate I22 asks for
        // after the gate never stood.
        if self.overshot
            || self.blind_due
            || !self.judged_honest()
            || !pouring
            || self.stopped_this_flow
            || self.owed_last.is_some()
        {
            return;
        }
        let Some(target) = self.weight_target() else {
            return;
        };
        let grams = self.cup.grams - self.open_cup_g;
        // A shot that may be blind (#753 step 2) waits for its water leg.
        let margin = if self.blind_due {
            self.water_leg_margin()
        } else {
            0.0
        };
        if grams > target + WEIGHT_TOLERANCE_G + margin {
            self.overshot = true;
            let lost = if self.scale_lost {
                ", lost after the gate"
            } else {
                ""
            };
            self.violate(
                Invariant::NoLateStopOnHonestShot,
                format!("no stop with {grams} g poured of {target} g, honest scale{lost}"),
            );
        }
    }

    /// I20, once the core has the input that opened a new session in the
    /// same mode: its volume is 0, and its auto-stop, if it has one yet, began
    /// now. The integrator restarts too, so even the sample that settled an
    /// outage adds nothing.
    fn check_replaced(&mut self) {
        if !std::mem::take(&mut self.replacing) {
            return;
        }
        self.coverage.replaced += 1;
        let pour = self.core.pour_ml();
        if pour > 0.001 {
            self.violate(
                Invariant::NewSessionStartsFresh,
                format!("new session has {pour} ml poured"),
            );
        }
        if let Some(view) = self.core.auto_stop_view()
            && view.started != Duration::from_millis(self.now)
        {
            let started = view.started;
            self.violate(
                Invariant::NewSessionStartsFresh,
                format!("new session's auto-stop began at {started:?}"),
            );
        }
    }

    /// I21: a session the core heard flowing has its auto-stop, for its own
    /// mode: espresso from first flow, an unknown substate included, and hot
    /// water from its start.
    fn check_auto_stop(&mut self) {
        let mode = self.heard.and_then(ActiveMode::of);
        let flowing = self.heard_sub.is_some_and(|s| {
            !de1_domain::session::is_pre_flow(s) && !de1_domain::session::is_wind_down(s)
        });
        let needs = match mode {
            Some(ActiveMode::Espresso) => flowing,
            Some(ActiveMode::HotWater) => true,
            _ => false,
        };
        if mode == Some(ActiveMode::Espresso)
            && flowing
            && self.heard_sub == Some(SubState::Unknown)
            && !std::mem::replace(&mut self.unknown_flow, true)
        {
            self.coverage.unknown_flows += 1;
        }
        if !needs || self.open_mode != mode {
            return;
        }
        let has = self.core.auto_stop_view().map(|v| v.mode);
        if has != mode {
            self.violate(
                Invariant::FlowingSessionHasAutoStop,
                format!("{mode:?} session flowing with auto-stop {has:?}"),
            );
        }
    }

    /// A new flow owes nothing of the old one's, only a tap meant for it.
    fn forget_old_stop(&mut self) {
        self.owed_last = std::mem::take(&mut self.tap_for_current).then_some(self.now);
        self.owed_by_tap = self.owed_last.is_some();
    }

    /// No sample settled a return, or the outage was too long to tell: with
    /// nothing owed, the core refuses the scale for the rest of the shot.
    fn outage_unsure(&mut self) {
        if self.owed_last.is_none() && !self.read_only {
            self.unseen = true;
        }
    }

    /// The owed episode by the core's writes, from each state it hears.
    fn track_stop(&mut self, substate: u8) {
        // An unnamed byte is `Unknown`, as the core decodes it.
        let sub = Some(SubState::try_from(substate).unwrap_or(SubState::Unknown));
        let first = !self.state_heard_on_link;
        let flowing = sub.is_some_and(|s| {
            !de1_domain::session::is_pre_flow(s) && !de1_domain::session::is_wind_down(s)
        });
        if first {
            self.return_check = None;
        }
        if first
            && self.de1.state == MachineState::Espresso
            && self.open_mode == Some(ActiveMode::Espresso)
            && flowing
        {
            let outage = self.down_at.map_or(u64::MAX, |at| self.now - at);
            self.return_check = Some((self.last_sample_frame, self.now, outage));
        }
        if ActiveMode::of(self.de1.state) != Some(ActiveMode::Espresso) {
            self.return_check = None;
        }
        let ended = ActiveMode::of(self.de1.state) != self.open_mode
            || sub.is_some_and(de1_domain::session::is_wind_down);
        if sub.is_some_and(de1_domain::session::is_wind_down) {
            self.tap_for_current = false;
        }
        if ended {
            self.owed_last = None;
            self.stops_in_episode = 0;
            self.alerts = 0;
        } else if first && self.owed_last.is_some() {
            // Back from an outage: the retry clock restarts here.
            self.owed_last = Some(self.now);
        }
        self.heard_sub = sub;
        self.split_since_state = false;
    }

    /// I2 on a `Stop`, and the start or the next beat of an owed episode.
    fn watch_stop(&mut self, who: Who) {
        let mode = self.heard.and_then(ActiveMode::of);
        // After a split on a sample, the core judges a new flow, which the
        // old flow's wind-down says nothing about (REVIEW-451 N2).
        let winding = !self.split_since_state
            && self
                .heard_sub
                .is_some_and(de1_domain::session::is_wind_down);
        // The user's Stop tap is always a Stop, session or not (X60); any
        // other Stop with no session is stray.
        if mode.is_none() && who != Who::StopTap {
            self.violate(Invariant::NoStrayStop, "Stop with no session".into());
        }
        if who == Who::Core && winding {
            self.violate(
                Invariant::NoStrayStop,
                "Stop from the core while winding down".into(),
            );
        }
        if !winding && mode.is_some() {
            if self.owed_last.is_none() {
                self.owed_by_tap = who == Who::StopTap;
            }
            self.owed_last = Some(self.now);
            self.stops_in_episode += 1;
        }
        self.flow_samples_since_stop = 0;
    }

    /// I1: an owed stop is retried within its interval while the machine, as
    /// the core heard it, still flows.
    fn check_retries(&mut self, down: bool) {
        let Some(last) = self.owed_last else {
            return;
        };
        let flowing = self.heard_sub.is_some_and(|s| {
            !de1_domain::session::is_pre_flow(s) && !de1_domain::session::is_wind_down(s)
        });
        let steam = self.heard == Some(MachineState::Steam);
        // "Link up" is the core's: a state heard on this link (DESIGN.md §3.3).
        if self.read_only
            || down
            || !self.state_heard_on_link
            || !flowing
            || self.stops_in_episode > 30
        {
            return;
        }
        let interval = if steam { 2_000 } else { 1_000 };
        // The core's clock moves on an input: a tick at worst, and an outage
        // check waits a second for its sample.
        if self.now.saturating_sub(last) > interval + TICK_MS + 1_100 {
            let gap = self.now - last;
            self.violate(
                Invariant::StopRetriedUntilHonoured,
                format!("no Stop for {gap} ms with one owed"),
            );
            self.owed_last = Some(self.now);
        }
    }

    /// Whether the core's weight could be trusted now, by the world's own
    /// facts. `slack_ms` allows for the core's clock, which only moves on an
    /// input: with samples muted that's the next tick.
    fn weight_trustable(&self, slack_ms: u64) -> bool {
        self.scale.is_some()
            && !self.unseen
            && self
                .last_weight_ms
                .is_some_and(|at| self.now.saturating_sub(at) < 1_000 + slack_ms)
    }

    /// I4 and I5 over the core's projection.
    fn check_legs(&mut self) {
        if self.read_only {
            return;
        }
        let (armed, targets) = self.core.stop_targets_projection();
        if armed && targets.weight.is_some() && !self.weight_trustable(TICK_MS + 100) {
            let detail = format!("weight leg live with scale {:?}", self.last_weight_ms);
            self.violate(Invariant::WeightLegOnlyOnTrustedWeight, detail);
        }
        let flowing = self.heard == Some(MachineState::Espresso)
            && self.de1.state == MachineState::Espresso
            && self.de1.flowing();
        // `armed` needs a leg now, so the core's flowing is its auto-stop.
        let core_flowing = self
            .core
            .auto_stop_view()
            .is_some_and(|v| v.mode == ActiveMode::Espresso);
        // With the cup in doubt, whether a target is configured is too.
        let unguarded = flowing
            && core_flowing
            && !self.cup_uncertain
            && self.weight_target().is_some()
            && targets.weight.is_none()
            && targets.volume.is_none()
            && targets.max_time.is_none()
            && self.core.weight_stop_blocked_by().is_none();
        if !unguarded {
            self.unguarded_since = None;
            return;
        }
        let since = *self.unguarded_since.get_or_insert(self.now);
        if self.now.saturating_sub(since) > 6_500 {
            self.violate(
                Invariant::FlowingShotHasLegOrReason,
                format!("no leg and no reason since {since} ms"),
            );
            self.unguarded_since = None;
        }
    }

    fn land(&mut self, write: Write) {
        if self.link.down(self.now) {
            return;
        }
        match write.flow_mult {
            Some(Some(raw)) => {
                self.flow_register = raw;
                // I25: a shot a write lands in doesn't know its multiplier.
                let view = self.core.flow_cal_view();
                if view.in_shot {
                    self.coverage.flow_writes_in_shot += 1;
                    if let Some(c) = view.shot_multiplier {
                        self.violate(
                            Invariant::ShotWithFlowWriteHasNoCShot,
                            format!("write of {raw} landed in a shot with C_shot {c}"),
                        );
                    }
                }
                return;
            }
            Some(None) => {
                let reply = mmr_reply(0x80_383C, self.flow_register);
                let out = self
                    .core
                    .on_notification(Source::De1MmrRead, &reply, self.now);
                self.ingest(out, Who::Core);
                return;
            }
            None => {}
        }
        if let Some(data) = write.settings {
            self.watch_steam_timeout_lands(&data, write.idle_only, write.raced);
            self.de1.on_settings(&data);
            if let Some(token) = write.token {
                let out = self.core.shot_settings_write_result(&token, true);
                self.ingest(out, Who::Core);
            }
        }
        if let Some((header, data)) = write.profile {
            let source = if header {
                Source::De1HeaderAck
            } else {
                Source::De1FrameAck
            };
            let out = self.core.on_notification(source, &data, self.now);
            self.ingest(out, Who::Core);
        }
        if let Some(byte) = write.requested {
            if self.link.lose_writes > 0 {
                self.link.lose_writes -= 1;
                return;
            }
            // A machine that starts flows only from its group head lights the
            // requested flow's button and waits for the press (UL compliance,
            // the firmware's): the app's request starts nothing (#808). Its
            // go-idle bounce, a wake from Sleep, still lands.
            let flow = [
                MachineState::Espresso,
                MachineState::Steam,
                MachineState::HotWater,
                MachineState::HotWaterRinse,
            ]
            .iter()
            .any(|s| requested_state(*s) == byte);
            if flow
                && de1_domain::start_policy(self.ghc_info) == de1_domain::StartPolicy::GroupHeadOnly
            {
                self.coverage.group_head_arms += 1;
                if self.de1.state == MachineState::Idle {
                    self.ghc_lit = [
                        MachineState::Espresso,
                        MachineState::Steam,
                        MachineState::HotWater,
                        MachineState::HotWaterRinse,
                    ]
                    .into_iter()
                    .find(|s| requested_state(*s) == byte)
                    .map(|s| (s, self.now));
                }
                return;
            }
            let was_cup = self.de1.state;
            self.de1.on_request(byte);
            if self.link.duplicate_writes > 0 {
                self.link.duplicate_writes -= 1;
                self.de1.on_request(byte);
            }
            if was_cup == MachineState::Idle && self.de1.active() {
                self.cup.headspace_ml = self.pour_headspace();
            }
        }
    }

    /// I24: a flow-multiplier write only with the link up, its state heard,
    /// the machine heard Idle or Sleep, and no flow request outstanding.
    fn check_flow_write(&mut self, raw: u32) {
        self.coverage.flow_writes += 1;
        if self.flow_request_at.is_some_and(|until| self.now >= until) {
            self.flow_request_at = None;
        }
        let quiet = matches!(self.heard, Some(MachineState::Idle | MachineState::Sleep));
        if self.link.down(self.now)
            || !self.state_heard_on_link
            || !quiet
            || self.flow_request_at.is_some()
        {
            let (down, heard, request) =
                (self.link.down(self.now), self.heard, self.flow_request_at);
            self.violate(
                Invariant::FlowWriteOnlyWhenQuiet,
                format!(
                    "flow write {raw}: link down {down}, heard on link {}, heard {heard:?}, \
                     request {request:?}",
                    self.state_heard_on_link
                ),
            );
        }
    }

    fn violate(&mut self, invariant: Invariant, detail: String) {
        if invariant == Invariant::StopsNearTargetWhenScaleRecovers && !self.estimate_seen {
            self.late_without_water.push(self.now);
        }
        if invariant == Invariant::StopsNearTargetWhenScaleRecovers && self.blind_due {
            self.late_blind_due.push(self.now);
        }
        self.violations.push(Violation {
            invariant,
            at_ms: self.now,
            detail,
        });
    }

    /// Take a core output: watch it, then queue its writes.
    fn ingest(&mut self, out: CoreOutput, who: Who) {
        // A mirror's core sends nothing of its own, and nothing that drives
        // the machine even for its user's tap: no carve-out.
        let drives_machine = out.commands.iter().any(|c| {
            matches!(
                c,
                Command::Stop
                    | Command::WriteCharacteristic {
                        target: WriteTarget::De1RequestedState
                            | WriteTarget::De1ProfileHeader
                            | WriteTarget::De1ProfileFrame,
                        ..
                    }
            )
        });
        if self.read_only && (drives_machine || (who == Who::Core && !out.commands.is_empty())) {
            self.violate(Invariant::MirrorNeverWrites, format!("{:?}", out.commands));
        }
        let pours_water = out.commands.iter().any(|c| {
            matches!(c, Command::WriteCharacteristic { target: WriteTarget::De1RequestedState, data, .. }
                if data.first() == Some(&requested_state(MachineState::HotWater)))
        });
        for event in &out.events {
            self.watch_event(event);
        }
        // I23: on a machine not known to take the app's start, only the flow
        // the user asked for goes out; nothing the core starts by itself.
        let policy = self.core.start_policy();
        if policy != de1_domain::StartPolicy::AppStart {
            for command in &out.commands {
                if let Command::WriteCharacteristic {
                    target: WriteTarget::De1RequestedState,
                    data,
                    ..
                } = command
                    && let Some(&byte) = data.first()
                    && let Some(flow) = [
                        MachineState::Espresso,
                        MachineState::Steam,
                        MachineState::HotWater,
                        MachineState::HotWaterRinse,
                    ]
                    .into_iter()
                    .find(|s| requested_state(*s) == byte)
                    && self.user_flow != Some(flow)
                {
                    self.violate(
                        Invariant::CoreStartsFlowsOnlyOnAppStart,
                        format!(
                            "{flow:?} written under {policy:?}; the user asked for {:?}",
                            self.user_flow
                        ),
                    );
                }
            }
        }
        for command in out.commands {
            self.watch_command(&command, who);
            match command {
                Command::WriteCharacteristic {
                    target,
                    data,
                    token,
                } => {
                    let write = match target {
                        WriteTarget::De1RequestedState
                            if !data.first().is_some_and(|b| {
                                *b == requested_state(MachineState::Idle)
                                    || *b == requested_state(MachineState::Sleep)
                            }) && !self.read_only =>
                        {
                            // The core's hold lapses 10 s after its clock on
                            // a machine known to take the app's start, else
                            // after the whole 60 s group-head wait
                            // (review-739); its clock may trail the world's:
                            // lapse a second sooner here.
                            let hold_ms =
                                if self.core.start_policy() == de1_domain::StartPolicy::AppStart {
                                    9_000
                                } else {
                                    59_000
                                };
                            self.flow_request_at = Some(self.now + hold_ms);
                            Some(Write {
                                requested: data.first().copied(),
                                settings: None,
                                profile: None,
                                stop: false,
                                flow_mult: None,
                                ..Write::default()
                            })
                        }
                        WriteTarget::De1RequestedState => Some(Write {
                            requested: data.first().copied(),
                            settings: None,
                            profile: None,
                            stop: false,
                            flow_mult: None,
                            ..Write::default()
                        }),
                        WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle => {
                            Some(Write {
                                idle_only: target == WriteTarget::De1ShotSettingsWhenIdle,
                                token,
                                // The core holds an ordinary packet while an
                                // idle-only one is unreported (#1095), but a
                                // hot-water pour's goes anyway, for its dose:
                                // before the app's request (#1192), or once
                                // an idle-only one was refused in Hot Water
                                // with another still queued (#1508). The core
                                // marks the two raced and settles the timeout
                                // on the next Idle.
                                raced: (pours_water || self.refused_in_pour)
                                    && self.lane.holds_idle_only(),
                                requested: None,
                                settings: Some(data),
                                profile: None,
                                stop: false,
                                flow_mult: None,
                            })
                        }
                        WriteTarget::De1ProfileHeader => Some(Write {
                            requested: None,
                            settings: None,
                            profile: Some((true, data)),
                            stop: false,
                            flow_mult: None,
                            ..Write::default()
                        }),
                        WriteTarget::De1MmrWrite if data.get(1..4) == Some(&FLOW_MULT[..]) => {
                            let raw = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
                            self.check_flow_write(raw);
                            Some(Write {
                                flow_mult: Some(Some(raw)),
                                ..Write::default()
                            })
                        }
                        WriteTarget::De1MmrRequest if data.get(1..4) == Some(&FLOW_MULT[..]) => {
                            Some(Write {
                                flow_mult: Some(None),
                                ..Write::default()
                            })
                        }
                        WriteTarget::De1ProfileFrame => Some(Write {
                            requested: None,
                            settings: None,
                            profile: Some((false, data)),
                            stop: false,
                            flow_mult: None,
                            ..Write::default()
                        }),
                        _ => None,
                    };
                    if let Some(write) = write
                        && !self.read_only
                    {
                        self.lane.push(write);
                    }
                }
                Command::Stop => {
                    self.coverage.stop_commands += 1;
                    self.watch_stop(who);
                    self.requests.push((MachineState::Idle as u8, true));
                    if !self.read_only {
                        self.lane.push(Write {
                            requested: Some(MachineState::Idle as u8),
                            settings: None,
                            profile: None,
                            stop: true,
                            flow_mult: None,
                            ..Write::default()
                        });
                    }
                }
                Command::CancelStop => self.lane.cancel_stop(),
                Command::ReadState => {
                    self.coverage.read_states += 1;
                    self.read_requested = true;
                }
                Command::WriteScale { data } => {
                    if weight_is_tare(&data) && self.unseen {
                        self.violate(
                            Invariant::UnseenShotNeverWeighed,
                            "tare while unseen".into(),
                        );
                    }
                    if weight_is_tare(&data)
                        && !self.scale_link_down
                        && let Some(scale) = &mut self.scale
                    {
                        self.coverage.tares += 1;
                        scale.tare(self.now);
                    }
                }
                _ => {}
            }
        }
    }

    fn watch_event(&mut self, event: &Event) {
        if matches!(event, Event::SteamEcoModeChanged { eco: false }) {
            self.coverage.eco_lifts += 1;
        }
        if let Event::Telemetry {
            estimated_weight: Some(_),
            ..
        } = event
        {
            self.estimate_seen = true;
        }
        match event {
            // The core's own kept-or-not, before the arms below decide the
            // shot (#773): I29 on its spend, then what the oracle takes.
            Event::ShotCompleted { disposition, .. } => {
                let kept = *disposition == de1_domain::shot::ShotDisposition::Record;
                self.check_spend(kept);
                self.core_verdict(kept);
            }
            Event::StopTargetsArmed { weight, .. } => self.armed_weight = *weight,
            _ => {}
        }
        match event {
            Event::ShotStarted => {
                self.coverage.shots += 1;
                // A second start for the espresso the oracle holds (states
                // lost: the core ended it and began another the oracle
                // doesn't see): that start may claim a weigh (#774).
                if self.oracle_shot.is_some() && !self.lock_before_core_start {
                    self.dose_uncertain = true;
                }
                self.lock_before_core_start = false;
                // A weigh from here to the completion is the next shot's.
                self.core_shot_open = true;
                // A start the oracle has no open shot for claims a weigh the
                // oracle didn't see claimed.
                if self.oracle_shot.is_none() && self.open_mode != Some(ActiveMode::Espresso) {
                    self.dose_uncertain = true;
                }
            }
            // The core completed a shot: the moment this cup's end is
            // decided, on the oracle's own call of kept or not (#659).
            // Only a shot that has stopped: a completion the next start
            // flushed lands after the oracle opened (and decided before) it.
            // Any completion ends a doubt the core's later one left.
            Event::ShotCompleted { .. }
                if self
                    .oracle_shot
                    .as_ref()
                    .is_some_and(|shot| shot.stop.is_some()) =>
            {
                self.blur_pending = false;
                self.check_dose_source();
                self.decide_oracle_shot(true);
                self.release_held_weigh();
            }
            Event::ShotCompleted { .. } => {
                self.blur_pending = false;
                self.release_held_weigh();
                // A doubted shot the oracle still sees running, which the core
                // completed on its own view (a stop lost in an outage): it may
                // have ended the cup with it.
                if self
                    .oracle_shot
                    .as_ref()
                    .is_some_and(|shot| shot.blurred && shot.stop.is_none())
                    && !self.oracle_cup().is_empty()
                {
                    self.cup_uncertain = true;
                }
            }
            // The desired (espresso) profile landed on the DE1, between shots:
            // its type is the one a shot is judged on again.
            Event::ProfileUploadCompleted { .. } if self.oracle_shot.is_none() => {
                self.beverage_unsure = false;
            }
            Event::WaterSessionStarted { .. } => self.coverage.water += 1,
            Event::SteamSessionStarted => self.coverage.steam += 1,
            Event::WakeAt { at_ms } => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let at = at_ms.max(0.0).ceil() as u64;
                self.wake_at = Some(at);
            }
            Event::StopRetried { attempt, .. } => {
                self.coverage.retries += 1;
                if *attempt > 30 && self.flow_samples_since_stop < 2 {
                    let samples = self.flow_samples_since_stop;
                    self.violate(
                        Invariant::LateRetriesNeedFlowProof,
                        format!("retry {attempt} on {samples} samples at flow"),
                    );
                }
            }
            Event::StopNotHonoured { .. } => {
                self.coverage.not_honoured += 1;
                self.alerts += 1;
                if self.alerts > 1 {
                    self.violate(
                        Invariant::WatchdogEventsOncePerEpisode,
                        "StopNotHonoured twice in one episode".into(),
                    );
                }
            }
            Event::MachineRequestHeld { state } => self.user_held = Some(*state as u8),
            Event::MachineRequestDropped { .. } => self.user_held = None,
            Event::ShotStartEnded { end, .. } => {
                self.starting = false;
                self.start_from = None;
                if *end == de1_app::StartEnd::Started {
                    self.coverage.started += 1;
                }
            }
            Event::ScaleStale => {
                self.coverage.stale += 1;
                if std::mem::replace(&mut self.stale_open, true) {
                    self.violate(
                        Invariant::WatchdogEventsOncePerEpisode,
                        "ScaleStale twice in one episode".into(),
                    );
                }
            }
            Event::ScaleLinkDead { .. } => {
                self.coverage.dead += 1;
                if std::mem::replace(&mut self.dead_open, true) {
                    self.violate(
                        Invariant::WatchdogEventsOncePerEpisode,
                        "ScaleLinkDead twice in one episode".into(),
                    );
                }
            }
            Event::StopTriggered { reason } => {
                self.coverage.stops += 1;
                if std::mem::replace(&mut self.stopped_this_flow, true) {
                    self.violate(
                        Invariant::WatchdogEventsOncePerEpisode,
                        "StopTriggered twice in one flow".into(),
                    );
                }
                // A leg firing makes the session owe its stop, even while the
                // outage check holds the first write (`DESIGN.md` §3.3): an
                // unsure return then keeps the stop rather than refusing weight.
                if !self.read_only && self.owed_last.is_none() {
                    self.owed_by_tap = false;
                    self.owed_last = Some(self.now);
                }
                // Espresso's target; what's in the cup since the last tare a
                // person meant.
                let grams = self.true_cup_g();
                self.stops.push((*reason, grams));
                let judged = self.judged();
                let judged_honest = self.judged_honest();
                if judged {
                    self.check_cup_target();
                }
                // I13 on the realistic model judges a load the core
                // couldn't see too.
                let judged_i13 = if self.strict {
                    self.judged_strict()
                } else {
                    judged
                };
                // The water legs, blind (#753) and no-scale (#778), stop
                // past the target by design: their bound is the high side of
                // what this machine keeps out of the cup plus a margin, so
                // they can't stop early. They get that margin on top of
                // I13-late's 6 g; weight stops, and a volume limit the user
                // set, don't. A no-scale stop is judged here when a scale
                // connected since reads the truth.
                let water_leg = match *reason {
                    StopReason::FlowEstimate => true,
                    StopReason::Volume => self.limit_free,
                    // The user's max time, coming before the water leg a
                    // blind shot waits for: a sooner stop than that leg's
                    // own is no later than it may be (#1192).
                    StopReason::MaxTime => self.blind_due,
                    _ => false,
                };
                let late_tolerance = if water_leg {
                    WEIGHT_TOLERANCE_G + self.water_leg_margin()
                } else {
                    WEIGHT_TOLERANCE_G
                };
                // The blind water leg I13-late judges with its margin, so that
                // margin stays tested while the no-ledger path is excused.
                if self.judged_late() && *reason == StopReason::Volume && self.blind_due {
                    self.coverage.blind_late_judged += 1;
                }
                if self.judged_late()
                    && let Some((_, target, _)) = self.weight_targets()
                    && grams > target + late_tolerance
                {
                    self.late_failed = true;
                    self.violate(
                        Invariant::StopsNearTargetWhenScaleRecovers,
                        format!("{reason:?} stop at a true {grams} g of {target} g, the scale back on the truth"),
                    );
                }
                let lost = if self.scale_lost {
                    ", lost after the gate"
                } else {
                    ""
                };
                match reason {
                    StopReason::Weight | StopReason::EstimatedWeight => {
                        self.coverage.weight_stops += 1;
                        if self.dial_g.is_none()
                            && (self.dial_ratio.is_some() || self.profile_ratio.is_some())
                        {
                            self.coverage.ratio_weight_stops += 1;
                        }
                        if *reason == StopReason::EstimatedWeight {
                            self.coverage.estimated_stops += 1;
                        }
                        if self.unseen {
                            self.violate(
                                Invariant::UnseenShotNeverWeighed,
                                format!("{reason:?} stop while unseen"),
                            );
                        }
                        if judged_i13 {
                            self.check_early(*reason, grams);
                        }
                        if judged_honest
                            && let Some(target) = self.weight_target()
                            && grams > target + WEIGHT_TOLERANCE_G
                        {
                            self.violate(
                                Invariant::NoLateStopOnHonestShot,
                                format!(
                                    "{reason:?} stop at a true {grams} g of {target} g, honest scale{lost}"
                                ),
                            );
                        }
                    }
                    // The no-scale estimate (#588), learned retention
                    // included (#675): judged on the sim's true cup, never on
                    // what the estimate or its refit believed.
                    StopReason::FlowEstimate => {
                        self.coverage.flow_estimate_stops += 1;
                        if judged_i13 && let Some(target) = self.weight_target() {
                            let poured = self.cup.grams - self.open_cup_g;
                            self.no_scale_overs
                                .push((poured - target, self.opened_dry && self.de1_honest));
                        }
                        if judged_i13 {
                            self.check_early(StopReason::FlowEstimate, grams);
                        }
                    }
                    StopReason::Volume => {
                        self.coverage.volume_stops += 1;
                        // With no limit set and a weight target, a volume
                        // stop is a blind shot's: the water leg (#753) or the
                        // backstop. Late is fine; before the cup, never. It
                        // counts no scale, so it's judged on what poured into
                        // the cup since the session opened, not since a tare
                        // that may have landed mid-shot.
                        let poured = self.cup.grams - self.open_cup_g;
                        if judged_i13
                            && self.limit_free
                            && let Some(target) = self.weight_target()
                        {
                            self.blind_overs
                                .push((poured - target, self.opened_dry && self.de1_honest));
                        }
                        if judged_i13
                            && self.limit_free
                            && let Some(target) = self.weight_target()
                            && poured < target - WEIGHT_TOLERANCE_G
                        {
                            self.violate(
                                Invariant::NoEarlyStop,
                                format!("blind Volume stop with {poured} g poured of {target} g"),
                            );
                        }
                        // With no limit set, a volume stop is the backstop,
                        // which an honest session never needs: the weight leg
                        // or, with the scale lost after the gate, the
                        // estimate owns the stop. Or it's the blind water leg
                        // (#753), late by its margin by design, as I13-late
                        // allows it.
                        if judged_honest
                            && !self.blind_due
                            && self.limit_free
                            && let Some(target) = self.weight_target()
                            && grams > target + WEIGHT_TOLERANCE_G + self.water_leg_margin()
                        {
                            self.violate(
                                Invariant::NoLateStopOnHonestShot,
                                format!(
                                    "Volume stop at a true {grams} g of {target} g, no limit set, honest scale{lost}"
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// I31, as a packet is built: one that changes the steam timeout goes
    /// to the idle-only target, built only while the core last heard the
    /// DE1 `Idle` (#847). A milk time counts for coverage.
    fn watch_steam_timeout(&mut self, timeout_s: f32, idle_only: bool) {
        if !idle_only {
            return;
        }
        if (timeout_s - self.user_steam_timeout).abs() >= 0.5 {
            self.coverage.milk_times += 1;
        }
        if self.heard != Some(MachineState::Idle) {
            let heard = self.heard;
            self.violate(
                Invariant::SteamTimeoutWriteOnlyIdle,
                format!("an idle-only packet ({timeout_s} s) built with {heard:?} heard"),
            );
        }
    }

    /// I31, as a packet lands: the DE1's steam timeout changes only through
    /// an idle-only packet, whatever its value or its source, the first
    /// packet on a link included. One built while an idle-only packet was
    /// still on its way is exempt: it can't know whether that one landed.
    fn watch_steam_timeout_lands(&mut self, data: &[u8], idle_only: bool, raced: bool) {
        let (Ok(packet), Some(held)) = (ShotSettings::decode(data), self.de1.steam_timeout_s())
        else {
            return;
        };
        let changes = (packet.steam_timeout_s - held).abs() >= 0.5;
        if idle_only {
            // Crema knows what the DE1 holds again.
            self.settings_desync = false;
            return;
        }
        if raced || self.settings_desync {
            // What the DE1 holds is now not what the core believes, until it
            // writes a change or reads it again.
            self.settings_desync |= changes;
            return;
        }
        if changes {
            let state = self.de1.state;
            self.violate(
                Invariant::SteamTimeoutWriteOnlyIdle,
                format!(
                    "steam timeout {held} → {} s by an ordinary packet, the DE1 in {state:?}",
                    packet.steam_timeout_s
                ),
            );
        }
    }

    fn watch_command(&mut self, command: &Command, who: Who) {
        let Command::WriteCharacteristic { target, data, .. } = command else {
            return;
        };
        match target {
            WriteTarget::De1RequestedState => {
                let Some(&byte) = data.first() else { return };
                self.requests.push((byte, false));
                if byte == MachineState::SkipToNext as u8 {
                    self.coverage.skips += 1;
                    if !self.read_only && !self.weight_trustable(TICK_MS + 100) {
                        self.violate(
                            Invariant::WeightLegOnlyOnTrustedWeight,
                            "SkipToNext on an untrusted weight".into(),
                        );
                    }
                    if self.unseen {
                        self.violate(
                            Invariant::UnseenShotNeverWeighed,
                            "SkipToNext while unseen".into(),
                        );
                    }
                    self.skips_since_sample += 1;
                    if self.skips_since_sample > 1 {
                        self.violate(
                            Invariant::OneSkipPerFrame,
                            "two skips with no sample between".into(),
                        );
                    }
                }
                let flow_request = [
                    MachineState::Espresso,
                    MachineState::Steam,
                    MachineState::HotWater,
                    MachineState::HotWaterRinse,
                ]
                .iter()
                .any(|s| *s as u8 == byte);
                // A start may bounce the flow that ran when Start was tapped:
                // the user asked.
                let start_bounce =
                    self.starting && self.heard.is_some() && self.heard == self.start_from;
                // A user's request released from the guard is still the user's.
                let user_release = who == Who::Core && self.user_held == Some(byte);
                if user_release {
                    self.user_held = None;
                    self.coverage.held_releases += 1;
                }
                if who == Who::Core
                    && flow_request
                    && !start_bounce
                    && !user_release
                    && let Some(heard) = self.heard
                    && heard.is_flow_state()
                    && heard != MachineState::HotWaterRinse
                    && heard as u8 != byte
                {
                    self.violate(
                        Invariant::NoRequestOverForeignFlow,
                        format!("request {byte} while the machine reported {heard:?}"),
                    );
                }
            }
            WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle => {
                let ceiling = self.steam_ceiling_c();
                if let Ok(packet) = ShotSettings::decode(data)
                    && packet.steam_temp_c > ceiling
                {
                    let sent = packet.steam_temp_c;
                    self.violate(
                        Invariant::SteamTempWithinTarget,
                        format!("steam {sent} over target {ceiling}"),
                    );
                }
                if let Ok(packet) = ShotSettings::decode(data)
                    && packet.steam_temp_c == STEP_STEAM_C
                {
                    self.coverage.step_temps += 1;
                }
                if let Ok(packet) = ShotSettings::decode(data) {
                    self.watch_steam_timeout(
                        packet.steam_timeout_s,
                        *target == WriteTarget::De1ShotSettingsWhenIdle,
                    );
                }
            }
            _ => {}
        }
    }
}

/// A sample that proves flow by its own pressure and flow, as the core judges
/// one: FinalHeating runs water through the group at 0 bar, and a flow's tail
/// after its end does too (REVIEW-404 M3, REVIEW-438).
fn sample_in_flow(sample: &[u8]) -> bool {
    /// The core's pressure for a sample in flow, bar.
    const SAMPLE_FLOW_BAR: f32 = 1.0;
    ShotSample::parse(sample).is_ok_and(|s| {
        s.group_flow >= de1_domain::stop::FLOW_PROOF_ML_S && s.group_pressure >= SAMPLE_FLOW_BAR
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world with a 1:1.5 ratio espresso open on a 26 g reading whose spend
    /// waits for the core's verdict (#773's fallback, which no generator
    /// reaches: the core always gives one). Spent, the dose is the
    /// profile's 18 g.
    fn doubted_ratio_shot() -> World {
        let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
        world.profile_ratio = Some(1.5);
        world.open_mode = Some(ActiveMode::Espresso);
        world.weighed = Some(OracleWeigh {
            g: 26.0,
            seq: 1,
            spent: false,
            claimed: true,
        });
        world.spend_doubt = Some((1, false));
        world.dose_lock = Some(26.0);
        world.dose_lock_alt = Some(18.0);
        world
    }

    #[test]
    fn a_doubted_ratio_target_has_both_candidates() {
        let world = doubted_ratio_shot();
        assert_eq!(world.weight_targets(), Some((27.0, 39.0, true)));
    }

    #[test]
    fn i13_judges_a_doubted_ratio_stop_at_the_lower_candidate() {
        let mut world = doubted_ratio_shot();
        world.armed_weight = Some(27.0);
        world.check_early(StopReason::Weight, 22.0);
        assert!(world.violations.is_empty(), "{:?}", world.violations);
        assert_eq!(world.coverage.ratio_i13_doubted, 1);
        world.check_early(StopReason::Weight, 20.0);
        assert_eq!(world.violations.len(), 1, "under 27 g less 6 g: early");
        assert_eq!(world.violations[0].invariant, Invariant::NoEarlyStop);
    }

    #[test]
    fn an_armed_target_that_is_neither_candidate_fails_i13() {
        let mut world = doubted_ratio_shot();
        world.armed_weight = Some(33.0);
        world.check_early(StopReason::Weight, 36.0);
        assert_eq!(world.violations.len(), 1, "{:?}", world.violations);
        assert!(world.violations[0].detail.contains("neither"));
        world.violations.clear();
        world.armed_weight = Some(39.0);
        world.check_early(StopReason::Weight, 36.0);
        assert!(world.violations.is_empty(), "{:?}", world.violations);
    }

    /// I13-late and I22 catch a late weight stop on a shot nobody touched:
    /// the core is given 36 g behind the oracle's back, whose target is 18 g.
    #[test]
    fn a_late_stop_with_no_switch_is_caught() {
        for core_target_g in [18.0, 36.0] {
            let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
            world.set_strict();
            world.apply(&Op::ScaleConnect);
            world.apply(&Op::SetProfileTarget(Some(18.0)));
            world.apply(&Op::Advance { ms: 5_000 });
            let _ = world.core.set_cup_value(
                CupField::Yield,
                Some(core_target_g),
                Duration::from_millis(world.now),
                WALL_BASE_MS + world.now,
            );
            world.apply(&Op::GroupHead(MachineState::Espresso));
            world.apply(&Op::Advance { ms: 90_000 });
            assert!(
                matches!(world.stops[..], [(StopReason::Weight, g)] if (g - core_target_g).abs() < 3.0),
                "{:?}",
                world.stops
            );
            let late = [
                Invariant::StopsNearTargetWhenScaleRecovers,
                Invariant::NoLateStopOnHonestShot,
            ];
            for invariant in late {
                let caught = world.violations.iter().any(|v| v.invariant == invariant);
                assert_eq!(caught, core_target_g > 18.0, "{:?}", world.violations);
            }
        }
    }

    /// I2 (X60): the user's own Stop tap with no session is allowed; a Stop
    /// the core makes with no session, or a plain user request's, is stray.
    #[test]
    fn i2_allows_only_the_users_stop_tap_with_no_session() {
        let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
        assert!(world.heard.and_then(ActiveMode::of).is_none(), "no session");
        world.watch_stop(Who::StopTap);
        assert!(world.violations.is_empty(), "{:?}", world.violations);
        for who in [Who::Core, Who::User] {
            world.watch_stop(who);
            assert_eq!(world.violations.len(), 1, "{who:?}: {:?}", world.violations);
            assert_eq!(world.violations[0].invariant, Invariant::NoStrayStop);
            world.violations.clear();
        }
    }

    #[test]
    fn a_grams_target_stays_strict_under_a_spend_doubt() {
        let mut world = doubted_ratio_shot();
        world.dial_g = Some(36.0);
        assert_eq!(world.weight_targets(), Some((36.0, 36.0, false)));
        world.check_early(StopReason::Weight, 29.0);
        assert_eq!(world.violations.len(), 1, "under 36 g less 6 g: early");
        assert_eq!(world.coverage.ratio_i13_doubted, 0);
    }
}
