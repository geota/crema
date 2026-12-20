//! The milk-probe steam stop: when Crema stops steam on a milk temperature
//! reading (milk-probes spec §3.2, §3.4 and §3.6; build-order row MP3, #851).
//!
//! Sans-IO, like [`SteamMonitor`](crate::SteamMonitor). One [`MilkStop`] lives
//! for one steam session. The caller feeds it, each with a monotonic
//! millisecond clock:
//!
//! - whether steam flows ([`MilkStop::set_flowing`], from
//!   [`steam_is_flowing`](crate::steam_is_flowing));
//! - every probe reading ([`MilkStop::on_reading`]), from the Bengle wired
//!   probe or a BLE thermometer, as a validated [`MilkReading`] tagged with
//!   the [`ProbeBinding`] it came from, at its arrival time on the core clock;
//! - a lost probe ([`MilkStop::on_probe_lost`]), a newly selected probe
//!   ([`MilkStop::on_probe_attached`]) and a target change
//!   ([`MilkStop::set_target`]).
//!
//! It answers with at most one [`MilkStopFire`] per session. A
//! [`MilkStopFire::Probe`] or [`MilkStopFire::ProbeBackup`] means "request
//! Idle with `StopReason::MilkTemperature`"; [`MilkStopFire::Cue`] means
//! "show Stop now" and stops nothing. The caller owns the request gate and the
//! stop supervisor (MP4); this module never writes the steam timer, so the
//! DE1's own timer always remains the backstop (spec §3.4, P3).
//!
//! # States
//!
//! [`MilkStopState`] is the whole story:
//!
//! ```text
//!   Off ─────────────────────────── no probe, or no target: the timer stops
//!   Waiting(NotFlowing | NoReading | Stale | ProbeHot | Settling)
//!      │  all arming conditions hold
//!      ▼
//!   Armed ──── stop rule holds ────▶ Fired(Probe | ProbeBackup | Cue)   terminal
//!      │
//!      └──── probe lost, or the reading drops 3 °C ──▶ Disarmed(..)     terminal
//! ```
//!
//! `Waiting` and `Armed` move both ways as flow pauses, readings go stale and
//! come back. `Fired` and `Disarmed` end the probe stop for the session; the
//! DE1 timer then stops the steam (P4).
//!
//! # Every rule acts on a level two readings agree on
//!
//! Crema's own rule, not prior art's: decaid and despresso stop on one
//! reading (`steam_sequencer.dart:169`, `machine_service.dart:1256-1267`).
//! Each rule here looks at the last two fresh readings: the stop and the
//! hot-probe check need both to clear the bar (their lower one), the drop
//! check needs both to sit below the peak (their higher one), and the peak is
//! the highest level two readings held. So one spiky reading, high or low,
//! never stops steam, arms a hot probe or disarms the stop. The price is one
//! reading interval of lateness, which the learned lead (`crate::milk_lead`)
//! absorbs like any other lag.
//!
//! # The session guards its own facts
//!
//! - **Bounds.** A [`MilkReading`] is within −10..=110 °C and a
//!   [`MilkTarget`] is reachable inside that range, so nothing else enters
//!   the logic; [`probe_backstop_s`] always returns a finite timer within its
//!   floor and bound.
//! - **Latches.** "Read cold milk" (the hot-probe check) and "the probe was
//!   lost" are recorded once and never recomputed from a later target or
//!   path. A loss disarms for the rest of the session whatever the path.
//! - **One binding.** The session listens to one [`ProbeBinding`] (source
//!   and connection generation) and ignores readings from any other; times
//!   strictly increase within it. Once the stop fires, the binding, lead and
//!   target it fired with are frozen for the record.
//! - **Never longer.** Its target only goes down: a higher one is for the next
//!   steam ([`MilkStop::set_target`]), and −5 s lowers it by what the milk
//!   gains in that time ([`MilkStop::stop_sooner`]).
//! - **Evidence before learning.** [`MilkStop::lead_sample_s`] teaches the
//!   lead only from an app stop the machine honoured, with the lead actually
//!   applied after the cap, and from finish readings that agree.

use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::milk_lead::MAX_IMPLIED_LEAD_S;

/// Steam must have flowed this long before a probe stop can fire. pyDE1
/// `SKIP_INITIAL_SECONDS = 4` (`config.py:244`, at `eea3ff1`). Counted on the
/// flowing clock (decision 42), so heating and pauses hold it.
pub const SETTLE_FLOW: Duration = Duration::from_secs(4);

/// Readings in the least-squares rate fit. pyDE1 `MAX_SAMPLES_FOR_ESTIMATE = 5`
/// (`config.py:245`).
pub const FIT_SAMPLES: usize = 5;

/// A gap between readings longer than this resets the rate fit. pyDE1
/// `big_gap` of 2.1 s (`steam_to_temperature.py:196`, `:214-217`).
pub const FIT_GAP: Duration = Duration::from_millis(2_100);

/// The most the lead may move the stop ahead of the reading, °C, so one noisy
/// slope can't stop early by more (spec §3.2, Crema's own).
pub const MAX_PROJECTION_C: f32 = 3.0;

/// The session arms only once two readings agree below `target` minus this:
/// a probe still hot from the last jug can't stop the next one on its first
/// frame, as it can in decaid (spec §1.2, §3.2 arming 4; Crema's own).
pub const HOT_PROBE_MARGIN_C: f32 = 5.0;

/// A reading counts as fresh for at least this long (spec §3.4, the floor of
/// `max(2.1 s, 3 × the median interval)`, taken from pyDE1's `big_gap`).
pub const STALE_FLOOR: Duration = FIT_GAP;

/// A reading counts as fresh for this many median intervals, if that is
/// longer than [`STALE_FLOOR`] (spec §3.4, Crema's own).
pub const STALE_INTERVALS: u64 = 3;

/// Intervals kept for the median (Crema's own: enough to ride out a burst).
const INTERVAL_WINDOW: usize = 8;

/// While steam flows, a level this far below the session's peak disarms the
/// probe stop: the probe has likely left the milk (spec §3.4; no prior art).
pub const DROP_DISARM_C: f32 = 3.0;

/// On the firmware path, the app's backup stop fires when readings stay this
/// far above the target … (spec §3.2, Crema's own addition).
pub const BACKUP_OVER_C: f32 = 2.0;

/// … for this long.
pub const BACKUP_HOLD: Duration = Duration::from_secs(1);

/// A session that ends by itself on the firmware path counts as a firmware
/// stop when the reading at the stop is within this of the target (spec §3.6).
pub const FIRMWARE_INFER_C: f32 = 1.0;

/// The carryover window: the peak reading in this long after steam stops is
/// recorded (spec §3.6, P6).
pub const PEAK_WINDOW: Duration = Duration::from_secs(10);

/// The default lead for the Bengle wired probe: none. decaid stops on the raw
/// reading (`steam_sequencer.dart:169`), and the Bengle's own firmware stop
/// has no app lead (spec §1.1, P5). BLE thermometers take theirs from
/// `de1_thermometer::ThermometerDriver::stop_lead` (pyDE1's 1.0 s `STOP_LAG`).
pub const BENGLE_WIRED_LEAD: Duration = Duration::ZERO;

/// Readings kept for the record, the same bound and reason as
/// [`MAX_STEAM_SAMPLES`](crate::MAX_STEAM_SAMPLES): a hostile peer can't grow
/// the heap without bound.
pub const MAX_MILK_READINGS: usize = 36_000;

/// The lowest reading the logic accepts, °C (spec §3.1: readings outside
/// −10..110 °C are dropped). The same range as the BLE drivers'
/// `de1_thermometer::MIN_VALID_C`; it also holds for the Bengle wired probe,
/// whose raw U16 can decode to 655.35 °C.
pub const MIN_VALID_C: f32 = -10.0;

/// The highest reading the logic accepts, °C (spec §3.1).
pub const MAX_VALID_C: f32 = 110.0;

/// The fastest rise −5 s reckons with, °C/s, so one bad reading in the fit
/// can't end the steam much too early: 60 g at pyDE1's 250 cal/s
/// (`steam_to_temperature.py:96-97`), less than anyone steams (Crema's own).
pub const MAX_RISE_C_PER_S: f32 = 4.0;

/// Neighbouring finish readings further apart than this don't agree, so the
/// session teaches the lead nothing: the same 3 °C the drop check uses
/// (Crema's own).
pub const FINISH_AGREE_C: f32 = DROP_DISARM_C;

/// The shortest timer the backstop ever writes, seconds: the DE1 steam
/// timeout is whole seconds and 0 means "no timeout" (255 s, de1app
/// `binary.tcl`), so the backstop never returns 0 (Crema's own).
pub const BACKSTOP_FLOOR_S: f32 = 1.0;

/// The timer backstop's stretch over the milk-weight estimate when a probe
/// stop is armed (P3).
pub const BACKSTOP_FACTOR: f32 = 1.3;

/// The backstop is at least this much past the estimate, seconds (P3).
pub const BACKSTOP_MIN_EXTRA_S: f32 = 10.0;

/// Where the reading comes from (spec §3.1).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeSource {
    /// The Bengle's wired probe, read from the `0xA013` sample.
    BengleWired,
    /// A Decent Temp BLE thermometer.
    DecentTemp,
    /// A MEATER BLE thermometer.
    Meater,
}

/// One probe connection: its source and the caller's connection generation,
/// bumped on every reconnect, so late readings from an old link can't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeBinding {
    /// The probe.
    pub source: ProbeSource,
    /// The caller's connection generation.
    pub generation: u32,
}

/// A probe reading the logic may use: finite and within
/// [`MIN_VALID_C`]..=[`MAX_VALID_C`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MilkReading(f32);

impl MilkReading {
    /// `None` for a value the logic must never see.
    #[must_use]
    pub fn new(celsius: f32) -> Option<Self> {
        (celsius.is_finite() && (MIN_VALID_C..=MAX_VALID_C).contains(&celsius))
            .then_some(Self(celsius))
    }

    /// The reading, °C.
    #[must_use]
    pub fn celsius(self) -> f32 {
        self.0
    }
}

/// A milk target the stop can reach: above 0 (decaid's `stopAtTemperature <= 0`
/// means off, `steam_sequencer.dart:64`) and at most [`MAX_VALID_C`], the
/// highest reading that can confirm it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MilkTarget(f32);

impl MilkTarget {
    /// `None` for a target no reading could reach.
    #[must_use]
    pub fn new(celsius: f32) -> Option<Self> {
        (celsius.is_finite() && celsius > 0.0 && celsius <= MAX_VALID_C).then_some(Self(celsius))
    }

    /// The target, °C.
    #[must_use]
    pub fn celsius(self) -> f32 {
        self.0
    }
}

/// Who stops steam on temperature this session (spec §3.2's table).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkStopPath {
    /// No probe stop: no probe, or no target. The DE1 timer stops.
    Off,
    /// The Bengle stops by itself on `TargetMilkTemp`; the app only backs it
    /// up at `target + 2 °C` held 1 s.
    Firmware,
    /// Crema requests Idle when the probe reaches the target.
    App,
    /// The app stop isn't verified on this machine (a GHC DE1, P7): Crema
    /// shows the reading and a Stop now cue, and the timer stops.
    ObserveOnly,
}

/// What the caller knows when steam starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MilkStopConfig {
    /// The milk target. `None`: no stop.
    pub target: Option<MilkTarget>,
    /// The selected probe connection (decaid's rule: the Bengle wired probe
    /// when present, else the connected BLE thermometer,
    /// `steam_sequencer.dart:139-152`).
    pub probe: Option<ProbeBinding>,
    /// The Bengle's `TargetMilkTemp`, read back before steam started, equals
    /// the target (spec §3.3; decaid `bengle.dart:83-89`).
    pub firmware_confirmed: bool,
    /// The lead for this device: learned (`crate::milk_lead`), else its
    /// default.
    pub lead: Duration,
    /// Whether an app Idle request is known to stop steam on this machine.
    /// `false` on a GHC DE1 until checked (decision 15, P7).
    pub app_stop_verified: bool,
}

/// The path for a session (spec §3.2's table). The firmware row follows
/// decaid's `useFwAutonomousStop` (`steam_sequencer.dart:58-70`: a Bengle, a
/// target above 0, the probe attached), plus Crema's read-back (spec §3.3).
#[must_use]
pub fn choose_path(cfg: &MilkStopConfig) -> MilkStopPath {
    let Some(probe) = cfg.probe else {
        return MilkStopPath::Off;
    };
    if cfg.target.is_none() {
        return MilkStopPath::Off;
    }
    if probe.source == ProbeSource::BengleWired && cfg.firmware_confirmed {
        MilkStopPath::Firmware
    } else if cfg.app_stop_verified {
        MilkStopPath::App
    } else {
        MilkStopPath::ObserveOnly
    }
}

/// Why an unfinished probe stop isn't armed. The card shows one line for each
/// (spec §3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkStopWait {
    /// Steam isn't flowing (heating, paused, puffing, or stopped).
    NotFlowing,
    /// No two fresh readings agree yet.
    NoReading,
    /// The probe has gone quiet: "Probe reading stale".
    Stale,
    /// The probe hasn't read below `target − 5 °C` yet: "Probe already at
    /// 58 °C · stopping on the timer".
    ProbeHot,
    /// Steam has flowed less than [`SETTLE_FLOW`].
    Settling,
}

/// Why the probe stop gave up for the rest of the session.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkDisarmReason {
    /// The probe's link was lost: "Probe lost · stopping on the timer" (P4).
    ProbeLost,
    /// The reading fell [`DROP_DISARM_C`] below its peak while steam flowed:
    /// "Probe reading dropped · check it's in the milk".
    ReadingDropped,
}

/// What the probe stop asks for, once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkStopFire {
    /// Request Idle: the probe reached the target on the app path.
    Probe,
    /// Request Idle: the firmware path's backup, `target + 2 °C` held 1 s.
    ProbeBackup,
    /// Show "Stop now"; the app may not stop steam here (P7).
    Cue,
}

/// Where the probe stop stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkStopState {
    /// No probe stop this session; the timer stops.
    Off,
    /// Not armed yet, and why.
    Waiting(MilkStopWait),
    /// Every arming condition holds; the next reading may fire.
    Armed,
    /// The stop fired. Terminal.
    Fired(MilkStopFire),
    /// The stop gave up; the timer stops. Terminal.
    Disarmed(MilkDisarmReason),
}

/// How the steam session ended, as the caller saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopOutcome {
    /// Who ended it.
    pub end: SteamEnd,
    /// The stop supervisor saw the machine honour Crema's Idle request (it
    /// left steam after the request, without a user Stop).
    pub stop_acknowledged: bool,
}

/// Who ended the steam session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamEnd {
    /// The user's Stop.
    User,
    /// The machine left steam (by itself, or honouring Crema's request). `before_backstop` is whether the
    /// flowing time was short of the timer the DE1 held.
    Machine {
        /// The flowing time ended before the steam timer ran out.
        before_backstop: bool,
    },
}

/// Why steam stopped, for the record (spec §3.6).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkStopCause {
    /// Crema's probe stop (app path).
    Probe,
    /// Crema's backup on the firmware path.
    ProbeBackup,
    /// Inferred: the session ended by itself on the firmware path with the
    /// reading within [`FIRMWARE_INFER_C`] of the target, before the timer.
    Firmware,
    /// The DE1 timer.
    Timer,
    /// The user's Stop.
    User,
    /// The machine, for another reason (its own button, an error).
    Machine,
}

/// When and why the probe stop disarmed.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MilkDisarm {
    /// Why.
    pub reason: MilkDisarmReason,
    /// On the flowing clock, seconds.
    pub at_s: f32,
}

/// The probe part of a steam record (spec §3.6).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MilkProbeRecord {
    /// The probe.
    pub source: ProbeSource,
    /// The battery, percent, when the thermometer reports one (MEATER). The
    /// caller fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_pct: Option<u8>,
    /// The Bengle firmware version, when known. The caller fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware_version: Option<String>,
    /// The path the session took.
    pub path: MilkStopPath,
    /// The target, °C.
    pub target_c: Option<f32>,
    /// The lead the app path used, seconds.
    pub lead_s: f32,
    /// Why steam stopped.
    pub stop: MilkStopCause,
    /// What the probe read when steam stopped flowing: the session's Finish
    /// (P6). Interpolated between the readings around the stop.
    pub reading_at_stop_c: Option<f32>,
    /// The highest reading in the [`PEAK_WINDOW`] after the stop: the
    /// carryover (P6).
    pub peak_after_stop_c: Option<f32>,
    /// Whether and when the probe stop disarmed.
    pub disarmed: Option<MilkDisarm>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    at_ms: u64,
    c: f32,
}

/// The two-reading levels at the latest reading (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Levels {
    /// The lower of the last two readings: what both cleared.
    held_hi: f32,
    /// The higher of the last two readings: what both sat under.
    held_lo: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Fired {
    kind: MilkStopFire,
    at_ms: u64,
    /// The fitted rate when it fired, °C/s.
    rate: Option<f32>,
    /// The probe, lead and target it fired with, frozen for the record.
    probe: ProbeBinding,
    lead: Duration,
    target: MilkTarget,
    /// The lead actually applied after the 3 °C cap, seconds.
    effective_lead_s: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Terminal {
    Fired(Fired),
    Disarmed(MilkDisarm),
}

/// One steam session's probe stop. See the module docs.
#[derive(Debug, Clone)]
pub struct MilkStop {
    cfg: MilkStopConfig,
    path: MilkStopPath,
    flowing_since_ms: Option<u64>,
    flowed_ms: u64,
    flow_end_ms: Option<u64>,
    last: Option<Reading>,
    levels: Option<Levels>,
    fit: VecDeque<Reading>,
    intervals: VecDeque<u64>,
    /// Latched once two readings agreed below `target − 5 °C` (the hot-probe
    /// check); never recomputed from a later target.
    read_cold: bool,
    /// The highest level two readings held while steam flowed, once armed
    /// against a hot probe (for the drop check).
    peak_held_hi: Option<f32>,
    /// When the current run of readings at `target + 2 °C` began.
    over_since_ms: Option<u64>,
    terminal: Option<Terminal>,
    /// The lowest target so far: the session never goes back above it.
    lowest: Option<MilkTarget>,
    /// The seconds −5 s still has to take off, until the milk is seen rising.
    sooner_owed_s: f32,
    sooner: Option<MilkSooner>,
    readings: Vec<Reading>,
    dropped: u32,
    foreign: u32,
}

/// What −5 s did to the session's target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MilkSooner {
    /// The seconds taken off in all.
    pub seconds: f32,
    /// The target before the first, °C.
    pub than_c: f32,
}

impl MilkStop {
    /// A probe stop for a steam session that is starting.
    #[must_use]
    pub fn new(cfg: MilkStopConfig) -> Self {
        Self {
            path: choose_path(&cfg),
            lowest: cfg.target,
            sooner_owed_s: 0.0,
            sooner: None,
            cfg,
            flowing_since_ms: None,
            flowed_ms: 0,
            flow_end_ms: None,
            last: None,
            levels: None,
            fit: VecDeque::with_capacity(FIT_SAMPLES + 1),
            intervals: VecDeque::with_capacity(INTERVAL_WINDOW + 1),
            read_cold: false,
            peak_held_hi: None,
            over_since_ms: None,
            terminal: None,
            readings: Vec::new(),
            dropped: 0,
            foreign: 0,
        }
    }

    /// The path this session takes now.
    #[must_use]
    pub fn path(&self) -> MilkStopPath {
        self.path
    }

    /// The target, °C, when it is valid.
    #[must_use]
    pub fn target_c(&self) -> Option<f32> {
        self.cfg.target.map(MilkTarget::celsius)
    }

    /// The newest reading, °C.
    #[must_use]
    pub fn latest_c(&self) -> Option<f32> {
        self.last.map(|r| r.c)
    }

    /// The fitted rate of rise, °C/s, from the last [`FIT_SAMPLES`] readings.
    #[must_use]
    pub fn rate_c_per_s(&self) -> Option<f32> {
        fit_rate(&self.fit)
    }

    /// Readings dropped because their time didn't move forward, for
    /// diagnostics.
    #[must_use]
    pub fn dropped_readings(&self) -> u32 {
        self.dropped
    }

    /// Readings ignored because they came from another probe binding, for
    /// diagnostics.
    #[must_use]
    pub fn foreign_readings(&self) -> u32 {
        self.foreign
    }

    /// Steam's flowing time so far, ms (decision 42's count).
    #[must_use]
    pub fn flowed_ms(&self, now_ms: u64) -> u64 {
        self.flowed_ms
            + self
                .flowing_since_ms
                .map_or(0, |s| now_ms.saturating_sub(s))
    }

    /// Whether steam flows now ([`steam_is_flowing`](crate::steam_is_flowing)).
    pub fn set_flowing(&mut self, flowing: bool, now_ms: u64) {
        match (self.flowing_since_ms, flowing) {
            (None, true) => {
                self.flowing_since_ms = Some(now_ms);
                self.flow_end_ms = None;
            }
            (Some(since), false) => {
                self.flowed_ms += now_ms.saturating_sub(since);
                self.flowing_since_ms = None;
                self.flow_end_ms = Some(now_ms);
            }
            _ => {}
        }
    }

    /// A probe reading from `probe`, at its arrival time on the core clock.
    /// Returns the stop, the one time it fires. A reading from any other
    /// binding is ignored, and so is one whose time doesn't move forward: two
    /// deliveries at the same instant are not two readings.
    pub fn on_reading(
        &mut self,
        probe: ProbeBinding,
        reading: MilkReading,
        at_ms: u64,
    ) -> Option<MilkStopFire> {
        if self.cfg.probe != Some(probe) {
            self.foreign = self.foreign.saturating_add(1);
            return None;
        }
        let prev = self.last;
        if prev.is_some_and(|p| at_ms <= p.at_ms) {
            self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        let stale_ms = self.stale_ms();
        let celsius = reading.celsius();
        if let Some(p) = prev {
            push_bounded(&mut self.intervals, at_ms - p.at_ms, INTERVAL_WINDOW);
        }
        let r = Reading { at_ms, c: celsius };
        // pyDE1 resets its fit after a big gap (`steam_to_temperature.py:214-217`).
        if prev.is_some_and(|p| at_ms - p.at_ms > ms(FIT_GAP)) {
            self.fit.clear();
        }
        push_bounded(&mut self.fit, r, FIT_SAMPLES);
        if self.readings.len() < MAX_MILK_READINGS {
            self.readings.push(r);
        }
        self.last = Some(r);
        // Two readings agree only while the first is still fresh (spec
        // §3.4): after a silence the stop waits for two new readings.
        self.levels = prev
            .filter(|p| at_ms - p.at_ms <= stale_ms)
            .map(|p| Levels {
                held_hi: p.c.min(celsius),
                held_lo: p.c.max(celsius),
            });
        self.track(r);
        self.evaluate(at_ms)
    }

    /// The probe's link was lost, or its driver said it is dead. The probe
    /// stop disarms for the rest of the session and the timer stops (P4;
    /// decaid and despresso don't stop on a loss either). Latched whatever
    /// the path or target, so no later target or probe re-arms it.
    pub fn on_probe_lost(&mut self, now_ms: u64) {
        self.disarm(MilkDisarmReason::ProbeLost, now_ms);
    }

    /// The selected probe connection changed mid-session (one appeared, the
    /// Bengle wired probe now wins the selection, or a link reconnected with a
    /// new generation). The session binds to it: its readings start afresh,
    /// including the cold-milk evidence, and it can't take the firmware path,
    /// whose target was confirmed for the probe present before steam (spec
    /// §3.2's second row). A disarmed stop stays disarmed (P4). After the
    /// stop fired nothing changes: the record keeps the probe that fired.
    pub fn on_probe_attached(&mut self, probe: ProbeBinding, lead: Duration) {
        if matches!(self.terminal, Some(Terminal::Fired(_))) {
            return;
        }
        self.cfg.probe = Some(probe);
        self.cfg.lead = lead;
        self.cfg.firmware_confirmed = false;
        self.last = None;
        self.levels = None;
        self.fit.clear();
        self.intervals.clear();
        self.readings.clear();
        self.read_cold = false;
        self.peak_held_hi = None;
        self.over_since_ms = None;
        self.path = choose_path(&self.cfg);
    }

    /// The target changed mid-session. The app path enforces it from now;
    /// the firmware still holds the old one until the next Idle, so the
    /// session leaves the firmware path (spec §3.3). Nothing makes a running
    /// steam longer (X57): one above the session's lowest so far waits for the
    /// next steam.
    pub fn set_target(&mut self, target: Option<MilkTarget>) {
        let target = match (target, self.lowest) {
            (Some(t), Some(low)) if t.celsius() > low.celsius() => Some(low),
            _ => target,
        };
        if matches!(self.terminal, Some(Terminal::Fired(_))) || target == self.cfg.target {
            return;
        }
        self.lowest = target.or(self.lowest);
        self.cfg.target = target;
        self.cfg.firmware_confirmed = false;
        self.over_since_ms = None;
        self.path = choose_path(&self.cfg);
    }

    /// The person took back their yes: no probe stop from now on. A cue goes
    /// too, and a stop that fired if the caller has `withdrawn` it; one the
    /// machine took stays for the record.
    pub fn turn_off(&mut self, withdrawn: bool) {
        if self
            .fired()
            .is_some_and(|f| withdrawn || f.kind == MilkStopFire::Cue)
        {
            self.terminal = None;
        }
        self.set_target(None);
    }

    /// −5 s with the probe in charge: stop `by` sooner than the probe would.
    /// The target drops by what the milk gains in that time, once the rate is
    /// known and the last two readings rise. Returns the stop when the milk is already there.
    pub fn stop_sooner(&mut self, by: Duration, now_ms: u64) -> Option<MilkStopFire> {
        if self.path == MilkStopPath::Off || self.terminal.is_some() {
            return None;
        }
        self.sooner_owed_s += by.as_secs_f32();
        self.evaluate(now_ms)
    }

    /// What −5 s took off so far.
    #[must_use]
    pub fn sooner(&self) -> Option<MilkSooner> {
        self.sooner
    }

    fn take_sooner(&mut self) {
        let Some(target) = self.cfg.target.filter(|_| self.sooner_owed_s > 0.0) else {
            return;
        };
        // A probe that froze keeps a rise in its fit for a while: wait for two
        // readings that rise.
        let mut newest = self.fit.iter().rev();
        let rising = newest
            .next()
            .zip(newest.next())
            .is_some_and(|(last, before)| last.c > before.c);
        let Some(rate) = self.rate_c_per_s().filter(|r| rising && *r > 0.0) else {
            return;
        };
        let by_s = std::mem::take(&mut self.sooner_owed_s);
        let lower = target.celsius() - rate.min(MAX_RISE_C_PER_S) * by_s;
        self.sooner = Some(MilkSooner {
            seconds: self.sooner.map_or(0.0, |s| s.seconds) + by_s,
            than_c: self.sooner.map_or(target.celsius(), |s| s.than_c),
        });
        // Milk colder than that stops on the first reading all the same.
        self.set_target(Some(MilkTarget(lower.max(f32::MIN_POSITIVE))));
    }

    /// Crema may no longer stop this machine (its Group Head Controller was
    /// read, or changed, after the steam began): from now on the session only
    /// cues, and a stop that fired but wasn't carried out becomes the cue.
    pub fn observe_only(&mut self) {
        self.cfg.app_stop_verified = false;
        self.path = choose_path(&self.cfg);
        if let Some(Terminal::Fired(f)) = &mut self.terminal {
            f.kind = MilkStopFire::Cue;
        }
    }

    /// Where the probe stop stands at `now_ms`.
    #[must_use]
    pub fn state(&self, now_ms: u64) -> MilkStopState {
        match self.terminal {
            Some(Terminal::Fired(f)) => return MilkStopState::Fired(f.kind),
            Some(Terminal::Disarmed(d)) => return MilkStopState::Disarmed(d.reason),
            None => {}
        }
        if self.path == MilkStopPath::Off {
            return MilkStopState::Off;
        }
        let wait = if self.flowing_since_ms.is_none() {
            MilkStopWait::NotFlowing
        } else if self
            .last
            .is_some_and(|l| now_ms.saturating_sub(l.at_ms) > self.stale_ms())
        {
            MilkStopWait::Stale
        } else if self.levels.is_none() {
            MilkStopWait::NoReading
        } else if !self.read_cold {
            MilkStopWait::ProbeHot
        } else if self.flowed_ms(now_ms) < ms(SETTLE_FLOW) {
            MilkStopWait::Settling
        } else {
            return MilkStopState::Armed;
        };
        MilkStopState::Waiting(wait)
    }

    /// The probe part of the steam record, once the session has ended. Call
    /// it [`PEAK_WINDOW`] after steam stopped so the carryover peak is in.
    /// `None` when no probe was selected. After a fire it names the probe,
    /// lead and target that fired.
    #[must_use]
    pub fn record(&self, outcome: StopOutcome) -> Option<MilkProbeRecord> {
        let fired = self.fired();
        let source = fired.map(|f| f.probe).or(self.cfg.probe)?.source;
        let target_c = fired.map(|f| f.target.celsius()).or(self.target_c());
        let lead = fired.map_or(self.cfg.lead, |f| f.lead);
        let reading_at_stop_c = self.reading_at_stop().map(|(c, _)| c);
        let ours = fired.filter(|_| outcome.stop_acknowledged && outcome.end != SteamEnd::User);
        let stop = match (ours, outcome.end) {
            (Some(f), _) if f.kind == MilkStopFire::Probe => MilkStopCause::Probe,
            (Some(f), _) if f.kind == MilkStopFire::ProbeBackup => MilkStopCause::ProbeBackup,
            (_, SteamEnd::User) => MilkStopCause::User,
            (
                _,
                SteamEnd::Machine {
                    before_backstop: false,
                },
            ) => MilkStopCause::Timer,
            (
                _,
                SteamEnd::Machine {
                    before_backstop: true,
                },
            ) => {
                let near = reading_at_stop_c
                    .zip(target_c)
                    .is_some_and(|(c, t)| (c - t).abs() <= FIRMWARE_INFER_C);
                if self.path == MilkStopPath::Firmware && near {
                    MilkStopCause::Firmware
                } else {
                    MilkStopCause::Machine
                }
            }
        };
        Some(MilkProbeRecord {
            source,
            battery_pct: None,
            firmware_version: None,
            path: self.path,
            target_c,
            lead_s: lead.as_secs_f32(),
            stop,
            reading_at_stop_c,
            peak_after_stop_c: self.peak_after_stop(),
            disarmed: match self.terminal {
                Some(Terminal::Disarmed(d)) => Some(d),
                _ => None,
            },
        })
    }

    /// What this session says the device's lead should have been, seconds,
    /// for `crate::milk_lead` (P5): the lead actually applied (after the 3 °C
    /// cap) plus the overshoot at the stop over the rate.
    ///
    /// One evidence gate, `None` unless all of it holds:
    /// - Crema's app-path stop fired and the machine honoured it: the stop
    ///   was acknowledged and the machine, not the user, ended the steam;
    /// - flow ended within [`MAX_STOP_RESPONSE`] of the request, at a rate of
    ///   at least [`MIN_LEARN_RATE_C_PER_S`];
    /// - −5 s didn't move the target: the milk may have been past it already;
    /// - the finish readings agree: two readings either side of the stop,
    ///   consecutive and fresh, each within [`FINISH_AGREE_C`] of the next;
    /// - the sample is plausible, `0..=`[`MAX_IMPLIED_LEAD_S`]
    ///   (`crate::milk_lead`); outside it the session teaches nothing.
    #[must_use]
    pub fn lead_sample_s(&self, outcome: StopOutcome) -> Option<f32> {
        let f = self.fired()?;
        if f.kind != MilkStopFire::Probe
            || self.path != MilkStopPath::App
            || self.sooner.is_some()
            || !outcome.stop_acknowledged
            || outcome.end == SteamEnd::User
        {
            return None;
        }
        let end = self
            .flow_end_ms
            .filter(|_| self.flowing_since_ms.is_none())?;
        if end < f.at_ms || end - f.at_ms > ms(MAX_STOP_RESPONSE) {
            return None;
        }
        let rate = f.rate.filter(|r| *r >= MIN_LEARN_RATE_C_PER_S)?;
        let finish = self.agreed_finish(end)?;
        let sample = f.effective_lead_s + (finish - f.target.celsius()) / rate;
        (sample.is_finite() && (0.0..=MAX_IMPLIED_LEAD_S).contains(&sample)).then_some(sample)
    }

    fn fired(&self) -> Option<Fired> {
        match self.terminal {
            Some(Terminal::Fired(f)) => Some(f),
            _ => None,
        }
    }

    /// The finish for learning: the reading interpolated at `end`, only when
    /// the two readings before it and the two after are consecutive, each
    /// within [`FIT_GAP`] and [`FINISH_AGREE_C`] of the next. One bad reading
    /// (the jug moved, the probe lifted) can't teach the lead.
    fn agreed_finish(&self, end: u64) -> Option<f32> {
        let split = self.readings.partition_point(|r| r.at_ms <= end);
        let first = split.checked_sub(2)?;
        let four = self.readings.get(first..first + 4)?;
        let agree = four.windows(2).all(|w| {
            w[1].at_ms - w[0].at_ms <= ms(FIT_GAP) && (w[1].c - w[0].c).abs() <= FINISH_AGREE_C
        });
        agree.then(|| interpolate(four[1], four[2], end))
    }

    fn stale_ms(&self) -> u64 {
        let median = median_u64(&self.intervals).unwrap_or(0);
        ms(STALE_FLOOR).max(median.saturating_mul(STALE_INTERVALS))
    }

    /// Keeps the hot-probe low, the drop peak and the backup run up to date.
    fn track(&mut self, r: Reading) {
        if let Some(l) = self.levels {
            // Latched: once two readings agreed on cold milk, a later target
            // can't take the evidence back.
            if self
                .target_c()
                .is_some_and(|t| l.held_lo < t - HOT_PROBE_MARGIN_C)
            {
                self.read_cold = true;
            }
            if self.flowing_since_ms.is_some() && self.read_cold {
                self.peak_held_hi = Some(self.peak_held_hi.map_or(l.held_hi, |p| p.max(l.held_hi)));
            }
        }
        let over = self.target_c().is_some_and(|t| r.c >= t + BACKUP_OVER_C);
        self.over_since_ms = match (over, self.levels) {
            (false, _) => None,
            // A run is unbroken only while consecutive readings stay fresh.
            (true, None) => Some(r.at_ms),
            (true, Some(_)) => Some(self.over_since_ms.unwrap_or(r.at_ms)),
        };
    }

    fn evaluate(&mut self, now_ms: u64) -> Option<MilkStopFire> {
        if self.path == MilkStopPath::Off || self.terminal.is_some() {
            return None;
        }
        let levels = self.levels?;
        // The drop check (spec §3.4): while steam flows, both readings sit
        // 3 °C or more under the peak level.
        if self.flowing_since_ms.is_some()
            && self
                .peak_held_hi
                .is_some_and(|peak| peak - levels.held_lo >= DROP_DISARM_C)
        {
            self.disarm(MilkDisarmReason::ReadingDropped, now_ms);
            return None;
        }
        if self.state(now_ms) != MilkStopState::Armed {
            return None;
        }
        self.take_sooner();
        let target_t = self.cfg.target?;
        let probe = self.cfg.probe?;
        let target = target_t.celsius();
        let projection = self.projection_c();
        let kind = match self.path {
            MilkStopPath::App | MilkStopPath::ObserveOnly => {
                // pyDE1 stops at `now ≥ t_target − STOP_LAG`
                // (`steam_to_temperature.py:80-98`); solved for temperature
                // that is `latest + rate × lead ≥ target` (spec §3.2). With
                // under two readings in the fit, or no rise, it is decaid's
                // plain `latest ≥ target` (`steam_sequencer.dart:169`).
                if levels.held_hi + projection < target {
                    return None;
                }
                if self.path == MilkStopPath::App {
                    MilkStopFire::Probe
                } else {
                    MilkStopFire::Cue
                }
            }
            MilkStopPath::Firmware => {
                let held = self
                    .over_since_ms
                    .is_some_and(|since| now_ms.saturating_sub(since) >= ms(BACKUP_HOLD));
                if !held {
                    return None;
                }
                if self.cfg.app_stop_verified {
                    MilkStopFire::ProbeBackup
                } else {
                    MilkStopFire::Cue
                }
            }
            MilkStopPath::Off => return None,
        };
        let rate = self.rate_c_per_s();
        self.terminal = Some(Terminal::Fired(Fired {
            kind,
            at_ms: now_ms,
            rate,
            probe,
            lead: self.cfg.lead,
            target: target_t,
            effective_lead_s: rate.filter(|r| *r > 0.0).map_or(0.0, |r| projection / r),
        }));
        Some(kind)
    }

    /// `rate × lead`, at most [`MAX_PROJECTION_C`], and 0 without a rise.
    fn projection_c(&self) -> f32 {
        self.rate_c_per_s().map_or(0.0, |rate| {
            (rate * self.cfg.lead.as_secs_f32()).clamp(0.0, MAX_PROJECTION_C)
        })
    }

    fn disarm(&mut self, reason: MilkDisarmReason, now_ms: u64) {
        if self.terminal.is_some() {
            return;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a steam session's ms fit an f32's seconds closely enough for a record"
        )]
        let at_s = self.flowed_ms(now_ms) as f32 / 1000.0;
        self.terminal = Some(Terminal::Disarmed(MilkDisarm { reason, at_s }));
    }

    /// The reading when steam last stopped flowing, interpolated between the
    /// readings either side within [`FIT_GAP`]; else the last one before it
    /// within [`FIT_GAP`]. The flag says whether both sides were there.
    fn reading_at_stop(&self) -> Option<(f32, bool)> {
        let end = self
            .flow_end_ms
            .filter(|_| self.flowing_since_ms.is_none())?;
        let gap = ms(FIT_GAP);
        let split = self.readings.partition_point(|r| r.at_ms <= end);
        let before = split.checked_sub(1).and_then(|i| self.readings.get(i));
        let after = self.readings.get(split);
        match (before, after) {
            (Some(a), Some(b)) if b.at_ms - a.at_ms <= gap => {
                Some((interpolate(*a, *b, end), true))
            }
            (Some(a), _) if end - a.at_ms <= gap => Some((a.c, false)),
            _ => None,
        }
    }

    fn peak_after_stop(&self) -> Option<f32> {
        let end = self
            .flow_end_ms
            .filter(|_| self.flowing_since_ms.is_none())?;
        let until = end.saturating_add(ms(PEAK_WINDOW));
        self.readings
            .iter()
            .filter(|r| r.at_ms >= end && r.at_ms <= until)
            .map(|r| r.c)
            .reduce(f32::max)
    }
}

/// A stop that took longer than this to end the flow doesn't teach the lead
/// (Crema's own: the stop supervisor's retries, not lag, explain it).
pub const MAX_STOP_RESPONSE: Duration = Duration::from_secs(5);

/// Below this rate of rise, °C/s, overshoot over rate is too noisy to teach
/// the lead. Crema's own, after Decenza's flow floor for drip over flow
/// (`settings_calibration.cpp:452`, 0.5 g/s).
pub const MIN_LEARN_RATE_C_PER_S: f32 = 0.5;

/// The timer backstop written while idle when a probe stop is armed (P3):
/// the milk-weight estimate × 1.3, at least the estimate + 10 s. Without an
/// estimate it is the user's own steam time, as de1app and despresso keep it
/// (spec §3.4). Crema never removes the timer.
///
/// Always finite and within [`BACKSTOP_FLOOR_S`]..=`bound_s`, on both
/// branches: a user time of 0 (the DE1's "no timeout", sent as 255 s), a
/// negative or a non-finite one becomes the bound, and a bound that isn't a
/// finite number of seconds at or over the floor becomes the floor.
#[must_use]
pub fn probe_backstop_s(estimate_s: Option<f32>, user_s: f32, bound_s: f32) -> f32 {
    let bound = if bound_s.is_finite() && bound_s >= BACKSTOP_FLOOR_S {
        bound_s
    } else {
        BACKSTOP_FLOOR_S
    };
    let wanted = match estimate_s.filter(|e| e.is_finite() && *e > 0.0) {
        Some(e) => (e * BACKSTOP_FACTOR).max(e + BACKSTOP_MIN_EXTRA_S),
        None if user_s.is_finite() && user_s > 0.0 => user_s,
        None => bound,
    };
    wanted.clamp(BACKSTOP_FLOOR_S, bound)
}

/// The reading at `at` on the straight line from `a` to `b`.
fn interpolate(a: Reading, b: Reading, at: u64) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "ms between two readings of one session are exact in f32"
    )]
    let frac = at.saturating_sub(a.at_ms) as f32 / b.at_ms.saturating_sub(a.at_ms).max(1) as f32;
    a.c + (b.c - a.c) * frac
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn push_bounded<T>(q: &mut VecDeque<T>, v: T, cap: usize) {
    q.push_back(v);
    while q.len() > cap {
        q.pop_front();
    }
}

fn median_u64(q: &VecDeque<u64>) -> Option<u64> {
    if q.is_empty() {
        return None;
    }
    let mut v: Vec<u64> = q.iter().copied().collect();
    v.sort_unstable();
    v.get(v.len() / 2).copied()
}

/// The least-squares slope through the readings, °C/s (pyDE1's estimator,
/// `steam_to_temperature.py:184-282`). `None` under two readings or with no
/// spread in time.
fn fit_rate(fit: &VecDeque<Reading>) -> Option<f32> {
    if fit.len() < 2 {
        return None;
    }
    let t0 = fit.front()?.at_ms;
    #[expect(
        clippy::cast_precision_loss,
        reason = "offsets within a 5-reading window are small"
    )]
    let pts: Vec<(f64, f64)> = fit
        .iter()
        .map(|r| ((r.at_ms - t0) as f64 / 1000.0, f64::from(r.c)))
        .collect();
    #[expect(clippy::cast_precision_loss, reason = "at most FIT_SAMPLES points")]
    let n = pts.len() as f64;
    let t_mean = pts.iter().map(|p| p.0).sum::<f64>() / n;
    let c_mean = pts.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = pts.iter().map(|p| (p.0 - t_mean).powi(2)).sum();
    if sxx <= f64::EPSILON {
        return None;
    }
    let sxy: f64 = pts.iter().map(|p| (p.0 - t_mean) * (p.1 - c_mean)).sum();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a °C/s slope from f32 readings fits in f32"
    )]
    let rate = (sxy / sxx) as f32;
    rate.is_finite().then_some(rate)
}

#[cfg(test)]
mod tests;
