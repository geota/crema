//! The simulated machine, cup, scale, link and write lane.

use std::collections::VecDeque;

use de1_protocol::{MachineState, ShotSettings, SubState};

/// How a flow ends on this simulated firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// No `Ending` substate: straight to Idle.
    None,
    /// `Ending` for a second, then Idle.
    Prompt,
    /// The pour runs on for 1.5 s before `Ending`.
    Late,
    /// `Ending`, back to `Pouring`, then `Ending` again.
    BackToPouring,
}

/// What varies between firmwares, or isn't known yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct De1Params {
    /// The DE1 reports Preinfusion. The capture on disk doesn't.
    pub preinfusion: bool,
    /// How a flow winds down.
    pub ending: Ending,
    /// Idle requests that are accepted but ignored, from the start.
    pub idle_ignored: u32,
    /// Two-tap steam: the first Idle goes to Puffing, a second ends it.
    pub two_tap_steam: bool,
    /// A newer firmware names espresso's flowing substates with a byte this
    /// app doesn't know, so the core hears Heating, then `Unknown`.
    pub unknown_pour: bool,
    /// Espresso's preheat before its last 500 ms, ms: a second of Heating,
    /// then FinalHeating for the rest and those 500 ms. A real preheat can run
    /// for seconds, long enough for a cup or a spoon to land after the tare
    /// and for the late-cup re-tare to fire (#389); the capture on disk has
    /// 5.5 s of FinalHeating.
    pub heating_ms: u64,
}

impl Default for De1Params {
    fn default() -> Self {
        Self {
            preinfusion: true,
            ending: Ending::Prompt,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        }
    }
}

/// A substate byte no firmware this app knows sends.
pub const UNNAMED_SUBSTATE: u8 = 21;

/// The espresso profile's frame length and count.
const FRAME_MS: u64 = 20_000;
const FRAMES: u8 = 3;
/// The firmware's flush timeout.
const FLUSH_MS: u64 = 10_000;
/// `group_flow` climbs at about this rate in `Ending`, ml/s per second, up to
/// [`ENDING_FLOW`]. Both captures on disk show it: the pump is off, but the
/// reported flow reaches 4 ml/s, so reported flow alone can't prove water.
const ENDING_RAMP: f32 = 1.15;
/// The flow FinalHeating reports, ml/s, at 0 bar with no water reaching the
/// cup: 1 to 3.4 ml/s in both captures.
const FINAL_HEATING_FLOW: f32 = 2.0;
/// A pour holds 0 bar this long, ms, then builds at [`PRESSURE_RAMP_BAR_S`]
/// to [`PRESSURE_BAR`]: both captures stay under 1 bar for their first 4 to
/// 6 s of flow and reach about 6 bar.
const PRESSURE_AFTER_MS: u64 = 3_000;
const PRESSURE_RAMP_BAR_S: f32 = 2.0;
const PRESSURE_BAR: f32 = 6.0;
const ENDING_FLOW: f32 = 4.0;
/// After `Ending`, samples keep coming while `group_flow` decays with this time
/// constant, ms. The 2026-05-17 capture crosses 0.3 ml/s about 2.3 s into Idle.
const TAIL_TAU_MS: f32 = 800.0;
/// Under this, the tail is over and samples stop.
const TAIL_END: f32 = 0.005;

/// The machine. Time moves only through [`step`](Self::step).
#[derive(Debug, Clone)]
pub struct SimDe1 {
    params: De1Params,
    /// Reported state.
    pub state: MachineState,
    /// Reported substate.
    pub sub: SubState,
    /// The frame the machine is on.
    pub frame: u8,
    /// Substates still to run in this mode, with their remaining time. The
    /// last one ending returns the machine to Idle.
    script: VecDeque<(SubState, u64)>,
    in_mode_ms: u64,
    /// Time in Preinfusion or Pouring this flow, ms.
    flowing_ms: u64,
    poured_ml: f32,
    settings: Option<ShotSettings>,
    ignored_left: u32,
    winding_down: bool,
    group_flow: f32,
}

impl SimDe1 {
    /// An idle machine.
    #[must_use]
    pub fn new(params: De1Params) -> Self {
        Self {
            params,
            state: MachineState::Idle,
            sub: SubState::Ready,
            frame: 0,
            script: VecDeque::new(),
            in_mode_ms: 0,
            flowing_ms: 0,
            poured_ml: 0.0,
            // A DE1 always holds a packet: the bounds it used with none
            // (60 s steam, 250 ml / 60 s hot water), so I31 has a baseline
            // from the first write (#1095).
            settings: Some(ShotSettings {
                steam_timeout_s: 60.0,
                hot_water_volume_ml: 250.0,
                hot_water_timeout_s: 60.0,
                ..ShotSettings::default()
            }),
            ignored_left: params.idle_ignored,
            winding_down: false,
            group_flow: 0.0,
        }
    }

    /// Whether the machine is in a flow state, in any substate.
    #[must_use]
    pub fn active(&self) -> bool {
        self.state.is_flow_state()
    }

    /// The water this flow has delivered so far, ml.
    #[must_use]
    pub fn poured_ml(&self) -> f32 {
        self.poured_ml
    }

    /// The water really leaving the group now, ml/s.
    #[must_use]
    pub fn flow_ml_s(&self) -> f32 {
        match self.sub {
            SubState::Preinfusion | SubState::Pouring => 2.0,
            SubState::Ending => 0.5,
            _ => 0.0,
        }
    }

    /// The group pressure it reports, bar. Both captures pour at 0 bar for
    /// their first few seconds, while the headspace fills, then build to
    /// about 6 bar; preheat, FinalHeating's flow included, is 0 bar.
    #[must_use]
    pub fn group_pressure(&self) -> f32 {
        match self.sub {
            SubState::Preinfusion | SubState::Pouring => {
                #[allow(clippy::cast_precision_loss)]
                let building_s = self.flowing_ms.saturating_sub(PRESSURE_AFTER_MS) as f32 / 1000.0;
                (PRESSURE_RAMP_BAR_S * building_s).min(PRESSURE_BAR)
            }
            _ => 0.0,
        }
    }

    /// The flow it reports in its samples, ml/s. Not the same thing: see
    /// [`ENDING_RAMP`].
    #[must_use]
    pub fn group_flow(&self) -> f32 {
        self.group_flow
    }

    /// Whether it's sending shot samples: whenever it's awake. The DE1
    /// streams them in Idle too, at 0 bar and 0 flow on the last shot's
    /// frame: the capture on disk (`tests/fixtures`) has 72 samples about
    /// 210 ms apart over the 15 s before its shot's first state (#769).
    #[must_use]
    pub fn sends_samples(&self) -> bool {
        self.state != MachineState::Sleep
    }

    /// Whether espresso's flowing substates go out unnamed (`unknown_pour`):
    /// the core hears no flow it can name.
    #[must_use]
    pub fn unknown_pour(&self) -> bool {
        self.params.unknown_pour
    }

    /// The wire form of the state report.
    #[must_use]
    pub fn state_bytes(&self) -> [u8; 2] {
        let sub = if self.params.unknown_pour
            && self.state == MachineState::Espresso
            && matches!(self.sub, SubState::Preinfusion | SubState::Pouring)
        {
            UNNAMED_SUBSTATE
        } else {
            self.sub as u8
        };
        [self.state as u8, sub]
    }

    /// Whether water reaches the cup in this mode.
    #[must_use]
    pub fn pours_into_cup(&self) -> bool {
        matches!(self.state, MachineState::Espresso | MachineState::HotWater)
    }

    /// Enter a flow state, as a group-head press or a request does. Only Idle
    /// (or a wake from Sleep) can enter one.
    pub fn enter(&mut self, state: MachineState) {
        if self.state != MachineState::Idle {
            return;
        }
        self.state = state;
        // The DE1 keeps the last shot's frame through Idle and an espresso's
        // heating, and starts its flow on frame 0 (the capture: frame 3 in
        // FinalHeating, 0 at Preinfusion). Other modes have no capture.
        if state != MachineState::Espresso {
            self.frame = 0;
        }
        self.in_mode_ms = 0;
        self.flowing_ms = 0;
        self.poured_ml = 0.0;
        self.winding_down = false;
        self.script = match state {
            MachineState::Espresso => {
                let heating = self.params.heating_ms.min(1_000);
                let mut s = VecDeque::from([
                    (SubState::Heating, heating),
                    (
                        SubState::FinalHeating,
                        self.params.heating_ms - heating + 500,
                    ),
                ]);
                let pour = FRAME_MS * u64::from(FRAMES);
                if self.params.preinfusion {
                    s.push_back((SubState::Preinfusion, 5_000));
                }
                s.push_back((SubState::Pouring, pour));
                s
            }
            MachineState::HotWater | MachineState::HotWaterRinse => {
                VecDeque::from([(SubState::Pouring, u64::MAX)])
            }
            MachineState::Steam => VecDeque::from([(SubState::Steaming, u64::MAX)]),
            // Asleep until an Idle request wakes it (#847's property).
            MachineState::Sleep => VecDeque::from([(SubState::Ready, u64::MAX)]),
            _ => VecDeque::new(),
        };
        self.sync_sub();
    }

    /// Whatever is running winds down, on this firmware's terms.
    fn end(&mut self) {
        self.winding_down = true;
        self.script = match self.params.ending {
            Ending::None => VecDeque::new(),
            Ending::Prompt => VecDeque::from([(SubState::Ending, 1_000)]),
            Ending::Late => VecDeque::from([(self.sub, 1_500), (SubState::Ending, 1_000)]),
            Ending::BackToPouring => VecDeque::from([
                (SubState::Ending, 300),
                (SubState::Pouring, 500),
                (SubState::Ending, 1_000),
            ]),
        };
        self.sync_sub();
    }

    fn sync_sub(&mut self) {
        match self.script.front() {
            Some((sub, _)) => {
                if self.state == MachineState::Espresso
                    && de1_domain::session::is_pre_flow(self.sub)
                    && matches!(sub, SubState::Preinfusion | SubState::Pouring)
                {
                    self.frame = 0;
                }
                self.sub = *sub;
            }
            None => {
                self.state = MachineState::Idle;
                self.sub = SubState::Ready;
            }
        }
    }

    /// A write to the requested-state characteristic landed.
    pub fn on_request(&mut self, byte: u8) {
        if byte == MachineState::Idle as u8 {
            if self.ignored_left > 0 {
                self.ignored_left -= 1;
                return;
            }
            match (self.state, self.sub) {
                // A machine already winding down doesn't start over: a
                // retried stop lands on a late ending, which runs its course.
                // Restarted, a late ending outlasting the 1 s retry never
                // ended, and the shot poured on under endless retries.
                (MachineState::Idle, _) | (_, SubState::Ending) => {}
                _ if self.winding_down && self.state != MachineState::Steam => {}
                (MachineState::Sleep, _) => {
                    self.script.clear();
                    self.sync_sub();
                }
                (MachineState::Steam, SubState::Puffing) => {
                    self.script.clear();
                    self.sync_sub();
                }
                (MachineState::Steam, _) if self.params.two_tap_steam => {
                    self.script = VecDeque::from([(SubState::Puffing, 5_000)]);
                    self.sync_sub();
                }
                _ => self.end(),
            }
        } else if byte == MachineState::SkipToNext as u8 {
            if self.state == MachineState::Espresso && self.flowing() {
                self.frame += 1;
                if self.frame >= FRAMES {
                    self.end();
                }
            }
        } else if let Some(state) = [
            MachineState::Espresso,
            MachineState::Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
        ]
        .into_iter()
        .find(|s| *s as u8 == byte)
        {
            self.enter(state);
        }
    }

    /// The steam timeout the DE1 holds, seconds, once a packet landed.
    #[must_use]
    pub fn steam_timeout_s(&self) -> Option<f32> {
        self.settings.as_ref().map(|s| s.steam_timeout_s)
    }

    /// The packet the DE1 holds, as a read returns it.
    #[must_use]
    pub fn settings_bytes(&self) -> Option<Vec<u8>> {
        self.settings.as_ref().map(|s| s.encode().to_vec())
    }

    /// A write to the shot-settings characteristic landed.
    pub fn on_settings(&mut self, data: &[u8]) {
        if let Ok(settings) = ShotSettings::decode(data) {
            self.settings = Some(settings);
        }
    }

    #[must_use]
    pub fn flowing(&self) -> bool {
        matches!(
            self.sub,
            SubState::Preinfusion | SubState::Pouring | SubState::Steaming
        )
    }

    /// Advance `dt_ms`. Returns the water delivered, ml.
    pub fn step(&mut self, dt_ms: u64) -> f32 {
        let delivered = self.step_mode(dt_ms);
        self.step_group_flow(dt_ms);
        delivered
    }

    fn step_group_flow(&mut self, dt_ms: u64) {
        #[allow(clippy::cast_precision_loss)]
        let dt_ms = dt_ms as f32;
        self.group_flow = match self.sub {
            SubState::Preinfusion | SubState::Pouring => self.flow_ml_s(),
            // Both captures: FinalHeating runs water through the group at
            // 0 bar, reported at 1 to 3.4 ml/s, and none reaches the cup.
            SubState::FinalHeating => FINAL_HEATING_FLOW,
            SubState::Ending => (self.group_flow + ENDING_RAMP * dt_ms / 1000.0).min(ENDING_FLOW),
            _ => {
                let decayed = self.group_flow * (-dt_ms / TAIL_TAU_MS).exp();
                if decayed < TAIL_END { 0.0 } else { decayed }
            }
        };
    }

    fn step_mode(&mut self, dt_ms: u64) -> f32 {
        if !self.active() {
            return 0.0;
        }
        self.in_mode_ms += dt_ms;
        if matches!(self.sub, SubState::Preinfusion | SubState::Pouring) {
            self.flowing_ms += dt_ms;
        }
        #[allow(clippy::cast_precision_loss)]
        let delivered = self.flow_ml_s() * dt_ms as f32 / 1000.0;
        self.poured_ml += delivered;
        if let Some((_, left)) = self.script.front_mut() {
            *left = left.saturating_sub(dt_ms);
            if *left == 0 {
                self.script.pop_front();
                if self.script.is_empty() && !self.winding_down {
                    self.end();
                } else {
                    self.sync_sub();
                }
            }
        }
        if self.state == MachineState::Espresso && self.sub == SubState::Pouring {
            let elapsed = u8::try_from(self.in_mode_ms / FRAME_MS).unwrap_or(FRAMES);
            self.frame = self.frame.max(elapsed.min(FRAMES - 1));
        }
        if self.flowing() && !self.winding_down && self.limit_reached() {
            self.end();
        }
        delivered
    }

    /// The firmware's own bound on this mode.
    fn limit_reached(&self) -> bool {
        #[allow(clippy::cast_precision_loss)]
        let elapsed_s = self.in_mode_ms as f32 / 1000.0;
        let packet = self.settings.as_ref();
        match self.state {
            MachineState::HotWater => {
                let volume = packet.map_or(250.0, |p| p.hot_water_volume_ml);
                let timeout = packet.map_or(60.0, |p| p.hot_water_timeout_s);
                self.poured_ml >= volume || elapsed_s >= timeout
            }
            MachineState::HotWaterRinse => self.in_mode_ms >= FLUSH_MS,
            MachineState::Steam => elapsed_s >= packet.map_or(60.0, |p| p.steam_timeout_s),
            _ => false,
        }
    }

    /// The machine's shot sample: time, flow, frame.
    #[must_use]
    pub fn sample(&self, sample_time: u16) -> [u8; 19] {
        let mut p = [0u8; 19];
        p[0..2].copy_from_slice(&sample_time.to_be_bytes());
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let flow = (self.group_flow * 4096.0) as u16;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pressure = (self.group_pressure() * 4096.0) as u16;
        p[2..4].copy_from_slice(&pressure.to_be_bytes());
        p[4..6].copy_from_slice(&flow.to_be_bytes());
        p[17] = self.frame;
        p
    }
}

/// What's physically in the cup. Water reaches it late: the capture shows
/// 55 ml poured with 0 g in the cup at 8 s.
#[derive(Debug, Clone, Default)]
pub struct SimCup {
    /// True weight, grams.
    pub grams: f32,
    /// Water still to pass before the cup sees any, ml.
    pub headspace_ml: f32,
}

impl SimCup {
    /// `ml` left the group.
    pub fn pour(&mut self, ml: f32) {
        let held = ml.min(self.headspace_ml);
        self.headspace_ml -= held;
        self.grams += ml - held;
    }
}

/// How the scale misbehaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScaleMode {
    /// Reports the cup.
    Healthy,
    /// Stops sending, for good.
    Stall,
    /// Connected, and has never sent anything.
    Silent,
    /// Off for the first half of each `period_ms`.
    Flap {
        /// Period, ms.
        period_ms: u64,
    },
    /// Reports the cup once every `every_ms`, as a slow scale does: every
    /// reading of one at 1 s or slower is a return, as the core sees it.
    Sparse {
        /// The time between readings, ms.
        every_ms: u64,
    },
    /// A flap with short on-windows: off for `off_ms`, then on for `on_ms`.
    /// Under about 1.1 s on, the trust gate's hold plus a reading, every
    /// window is a return with little before it (REVIEW-414 M1).
    Pulse {
        /// How long it reports, ms.
        on_ms: u64,
        /// How long it's silent, ms.
        off_ms: u64,
    },
    /// Zeroes itself once.
    Rezero,
    /// A hand on the cup: `grams` on top for `ms`, then back to healthy.
    Bump {
        /// Added weight.
        grams: f32,
        /// How long the hand stays, ms.
        ms: u64,
    },
    /// A step up that stays while this mode lasts.
    StepUp {
        /// Added weight.
        grams: f32,
    },
    /// Reads 0 while this mode lasts.
    TransientZero,
    /// Silent for `ms`, then back having zeroed itself: a re-zero during a
    /// gap, which the returning check's lower bound refuses.
    GapRezero {
        /// How long it's silent, ms.
        ms: u64,
    },
    /// Stops sending but keeps weighing: the readings it took arrive in a
    /// burst once another mode sends again, as a stalled transport queues
    /// rather than drops (Decenza's rate calibration notes). Only the latest
    /// `keep_pct` percent of them arrive (a partial catch-up, as Decenza's
    /// field log shows), `spacing_ms` apart.
    StallQueued {
        /// The share of the backlog that arrives, percent.
        keep_pct: u8,
        /// The time between its readings, ms.
        spacing_ms: u64,
    },
    /// A Bookoo's tare episode (Decenza #341), armed until the next tare
    /// lands: then it reads wild swings of up to ±400 g for `swing_ms`, then
    /// 0 g for `zero_ms`, at about 0.5 Hz throughout, and then the truth
    /// again.
    Bookoo {
        /// How long it swings, ms.
        swing_ms: u64,
        /// How long it then reads 0 g, ms.
        zero_ms: u64,
    },
    /// The next reading it sends is `grams` of garbage, once (Decenza #610:
    /// a Felicita sent 1,649 g instead of about 10 g); healthy after.
    Garbage {
        /// The garbage reading, grams.
        grams: f32,
    },
}

/// The longest typical time between a scale's readings that the core still
/// stops on, ms: slower, it is refused for stop-on-weight (DECISIONS X13,
/// about 2 Hz).
pub const TOO_SLOW_MS: u64 = 600;

/// A scale's own pace, apart from its mode: how often it weighs, whether its
/// readings arrive in bursts, and how late each lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScalePace {
    /// It weighs every this long, ms: 100 (10 Hz), 200 (5 Hz) or 500 (2 Hz).
    pub every_ms: u64,
    /// Its readings are held and delivered together every this long, ms, as a
    /// 10 Hz feed delivering 5-frame bursts every 500 ms (Decenza,
    /// `weightprocessor.cpp`); 0 for none.
    pub burst_ms: u64,
    /// Each reading lands up to this late, ms, past its 100 ms step: delivery
    /// jitter. 0 for none.
    pub jitter_ms: u64,
}

impl Default for ScalePace {
    fn default() -> Self {
        Self {
            every_ms: 100,
            burst_ms: 0,
            jitter_ms: 0,
        }
    }
}

/// One reading the scale delivers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// How far past the step it lands, ms.
    pub late_ms: u64,
    /// What it says, grams.
    pub grams: f32,
    /// What it should have said when it was weighed: the true net then,
    /// grams.
    pub truth_g: f32,
    /// When it was weighed, ms.
    pub weighed_ms: u64,
}

/// What the scale did that a run should count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScaleCounts {
    /// Bookoo tare episodes begun.
    pub episodes: u32,
    /// Garbage readings sent.
    pub garbage: u32,
    /// Tares it ignored.
    pub lost_tares: u32,
}

/// The swing a Bookoo's tare episode reads at each of its readings, grams.
const BOOKOO_SWINGS_G: [f32; 4] = [380.0, -350.0, 290.0, -400.0];
/// A Bookoo reads about every this long during a tare episode, ms.
const BOOKOO_EPISODE_EVERY_MS: u64 = 2_000;

/// The scale.
#[derive(Debug, Clone)]
pub struct SimScale {
    mode: ScaleMode,
    bump_ends_at: Option<u64>,
    zero_g: f32,
    /// The cup weight a healthy, undisturbed scale reads as zero: set by a
    /// tare, and by a session opening on whatever the scale reads then (the
    /// user's own zero, with auto-tare off). A re-zero or a load arriving later
    /// doesn't move it.
    tared_cup_g: f32,
    /// The load on the scale when its zero was last set, grams.
    zeroed_load_g: f32,
    /// It zeroed itself since the world last asked: how far the load had
    /// moved from the one the old zero was set with, grams.
    rezeroed: Option<f32>,
    tare_at: Option<u64>,
    /// A tare landed since the world last asked.
    tare_landed: bool,
    /// Write-to-effect tare latency, ms.
    pub tare_latency_ms: u64,
    /// A load on the cup besides the mode's, grams, until a time or for good:
    /// a touch or a spoon that leaves the scale's pace as it is.
    extra: Option<(f32, Option<u64>)>,
    /// Its own pace.
    pace: ScalePace,
    /// Readings taken but not yet delivered, with the truth and the time
    /// each was weighed: a burst being gathered, or a queued stall's backlog.
    queue: Vec<(f32, f32, u64)>,
    /// A queued stall's catch-up: its share and spacing.
    backlog: Option<(u8, u64)>,
    /// What it did since the world last asked.
    counts: ScaleCounts,
    /// The jitter's generator state.
    rng: u64,
    /// The next tare write is lost: it reaches the scale, which ignores it.
    lose_next_tare: bool,
    /// The tare in flight is a lost one: when it would have landed, the cup
    /// then is the zero the person meant, but the scale's zero stays.
    tare_lost: bool,
    /// When a [`ScaleMode::Bookoo`] episode began: the tare that set it off
    /// landed then.
    episode_at: Option<u64>,
    /// A real scale's imperfect zero (X31): a tare lands this far over the
    /// load, grams, drawn per tare from the range, and every reading carries
    /// up to this much noise either way. `None` for an exact scale.
    noise: Option<ScaleNoise>,
}

/// [`SimScale::set_noise`]'s settings.
#[derive(Debug, Clone, Copy)]
struct ScaleNoise {
    landing_g: (f32, f32),
    rest_g: f32,
    rng: u64,
    /// The offset the last tare landed with, grams.
    offset_g: f32,
}

impl ScaleNoise {
    /// A uniform draw in `0..1`.
    fn draw(&mut self) -> f32 {
        self.rng = self
            .rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        #[allow(clippy::cast_precision_loss)]
        let unit = (self.rng >> 40) as f32 / (1u64 << 24) as f32;
        unit
    }
}

impl SimScale {
    /// A healthy scale.
    #[must_use]
    pub fn new(tare_latency_ms: u64) -> Self {
        Self {
            mode: ScaleMode::Healthy,
            bump_ends_at: None,
            zero_g: 0.0,
            tared_cup_g: 0.0,
            zeroed_load_g: 0.0,
            rezeroed: None,
            tare_at: None,
            tare_landed: false,
            tare_latency_ms,
            extra: None,
            pace: ScalePace::default(),
            queue: Vec::new(),
            backlog: None,
            counts: ScaleCounts::default(),
            rng: 0,
            lose_next_tare: false,
            tare_lost: false,
            episode_at: None,
            noise: None,
        }
    }

    /// Weigh like a real scale (X31): each tare lands `landing_g.0` to
    /// `landing_g.1` g over the load, and each reading carries up to
    /// `rest_g` g of noise either way, drawn from `seed`.
    pub fn set_noise(&mut self, landing_g: (f32, f32), rest_g: f32, seed: u64) {
        self.noise = Some(ScaleNoise {
            landing_g,
            rest_g,
            rng: seed,
            offset_g: 0.0,
        });
    }

    /// Weigh at `pace` from now on, its jitter drawn from `seed`.
    /// A tare sent and not landed yet (lost or still in flight).
    #[must_use]
    pub fn tare_in_flight(&self) -> bool {
        self.tare_at.is_some()
    }

    /// The interval between weighings, ms.
    #[must_use]
    pub fn every_ms(&self) -> u64 {
        self.pace.every_ms
    }

    pub fn set_pace(&mut self, pace: ScalePace, seed: u64) {
        self.pace = pace;
        self.rng = seed;
    }

    /// The next tare write reaches the scale and is ignored; `false` takes
    /// that back if no tare came.
    pub fn lose_next_tare(&mut self, lose: bool) {
        self.lose_next_tare = lose;
    }

    /// The readings it took and hasn't delivered are gone: the link they
    /// would have crossed dropped.
    pub fn drop_queue(&mut self) {
        self.queue.clear();
    }

    /// The load set on the cup is gone, whatever it was.
    pub fn clear_load(&mut self) {
        self.extra = None;
    }

    /// A delivery delay of up to the pace's jitter, ms.
    fn jitter(&mut self) -> u64 {
        if self.pace.jitter_ms == 0 {
            return 0;
        }
        // A 64-bit LCG (Knuth's MMIX constants): enough for jitter.
        self.rng = self
            .rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.rng >> 33) % (self.pace.jitter_ms + 1)
    }

    /// Whether it reports the truth whenever it reports, at a pace the core
    /// stops on: healthy, flapping, or pulsing with more than one reading per
    /// on-window. A scale [`too_slow`](Self::too_slow) reports the truth too,
    /// but the core refuses it for stop-on-weight (DECISIONS X13), so I22
    /// doesn't judge it.
    #[must_use]
    pub fn honest(&self) -> bool {
        self.extra.is_none()
            && !self.lose_next_tare
            && !self.tare_lost
            && !self.too_slow()
            && matches!(
                self.mode,
                ScaleMode::Healthy
                    | ScaleMode::Flap { .. }
                    | ScaleMode::Sparse { .. }
                    | ScaleMode::Pulse { .. }
            )
    }

    /// Whether most of the time between its readings is over
    /// [`TOO_SLOW_MS`]: one reading every so often (`Sparse`), or an on-window
    /// holding at most one reading, so every interval spans a whole period.
    /// With two or more readings per window, at least half the intervals are
    /// the pace's own, and the median of a run of them is one of those
    /// (DECISIONS X13: the core takes the lower median of its last 8).
    #[must_use]
    pub fn too_slow(&self) -> bool {
        let one_per_window = |on_ms: u64, period_ms: u64| {
            on_ms <= self.pace.every_ms.max(1) && period_ms > TOO_SLOW_MS
        };
        match self.mode {
            ScaleMode::Sparse { every_ms } => every_ms > TOO_SLOW_MS,
            ScaleMode::Pulse { on_ms, off_ms } => one_per_window(on_ms, on_ms + off_ms),
            ScaleMode::Flap { period_ms } => one_per_window(period_ms / 2, period_ms),
            _ => self.pace.every_ms > TOO_SLOW_MS,
        }
    }

    /// Whether it has stopped sending: stalled or silent.
    #[must_use]
    pub fn lost(&self) -> bool {
        matches!(self.mode, ScaleMode::Stall | ScaleMode::Silent)
    }

    /// Start misbehaving this way.
    pub fn set_mode(&mut self, mode: ScaleMode) {
        self.mode = mode;
        self.bump_ends_at = None;
        self.episode_at = None;
    }

    /// An untared cup of `grams` on the platter from the start: the scale
    /// reads it until a tare or a re-zero zeroes it.
    pub fn set_untared_cup(&mut self, grams: f32) {
        self.zero_g = -grams;
    }

    /// A tare command landed at `now`.
    pub fn tare(&mut self, now: u64) {
        self.tare_lost = std::mem::take(&mut self.lose_next_tare);
        self.tare_at = Some(now + self.tare_latency_ms);
    }

    /// A load of `grams` set on the cup until `until`, or for good, that
    /// leaves the mode and its pace as they are. It replaces one already on.
    pub fn add_load(&mut self, grams: f32, until: Option<u64>) {
        self.extra = Some((grams, until));
    }

    /// The extra load at `now`, grams.
    fn extra_at(&self, now: u64) -> f32 {
        match self.extra {
            Some((grams, until)) if until.is_none_or(|end| now < end) => grams,
            _ => 0.0,
        }
    }

    /// What's on the scale besides the cup at `now`, grams.
    fn load(&mut self, now: u64) -> f32 {
        if self
            .extra
            .is_some_and(|(_, until)| until.is_some_and(|end| now >= end))
        {
            self.extra = None;
        }
        let extra = self.extra_at(now);
        extra
            + match self.mode {
                ScaleMode::Bump { grams, ms } => {
                    if now >= *self.bump_ends_at.get_or_insert(now + ms) {
                        self.set_mode(ScaleMode::Healthy);
                        0.0
                    } else {
                        grams
                    }
                }
                ScaleMode::StepUp { grams } => grams,
                _ => 0.0,
            }
    }

    /// The readings delivered at `now`: none, one, or a burst (a gathered
    /// batch, or a queued stall's backlog ahead of the live reading). At the
    /// default pace it's at most one, landing at `now`.
    pub fn readings(&mut self, now: u64, cup_g: f32) -> Vec<Reading> {
        let due = now.is_multiple_of(self.pace.every_ms.max(1));
        let Some(grams) = self.measure(now, cup_g, due) else {
            return Vec::new();
        };
        let truth_g = self.true_net(cup_g);
        if self.pace.burst_ms > 0 {
            self.queue.push((grams, truth_g, now));
            if !now.is_multiple_of(self.pace.burst_ms) {
                return Vec::new();
            }
            return Self::spaced(self.queue.drain(..), 1, 0);
        }
        // A backlog arrives in part, the latest readings, spaced so the
        // burst lands inside its 100 ms step.
        let (keep_pct, spacing_ms) = self.backlog.take().unwrap_or((100, 1));
        let n = self.queue.len();
        let keep = (n * usize::from(keep_pct)).div_ceil(100);
        let spacing_ms = spacing_ms.min(80 / (keep as u64 + 1)).max(1);
        let backlog: Vec<_> = self.queue.drain(..).skip(n - keep).collect();
        let late = backlog.len() as u64 * spacing_ms + self.jitter();
        let mut out = Self::spaced(backlog.into_iter(), spacing_ms, 0);
        out.push(Reading {
            late_ms: late,
            grams,
            truth_g,
            weighed_ms: now,
        });
        out
    }

    /// `readings` delivered `spacing_ms` apart from the step.
    fn spaced(
        readings: impl Iterator<Item = (f32, f32, u64)>,
        spacing_ms: u64,
        from_ms: u64,
    ) -> Vec<Reading> {
        readings
            .zip(0u64..)
            .map(|((grams, truth_g, weighed_ms), i)| Reading {
                late_ms: from_ms + i * spacing_ms,
                grams,
                truth_g,
                weighed_ms,
            })
            .collect()
    }

    /// What it did since the last call, for the run's coverage.
    pub fn take_counts(&mut self) -> ScaleCounts {
        std::mem::take(&mut self.counts)
    }

    /// The last reading delivered at `now`, for the unit tests.
    #[cfg(test)]
    fn reading(&mut self, now: u64, cup_g: f32) -> Option<f32> {
        self.readings(now, cup_g).last().map(|r| r.grams)
    }

    /// What it weighs at `now`, if it sends that: `due`, its pace says this
    /// step is a weighing.
    fn measure(&mut self, now: u64, cup_g: f32, due: bool) -> Option<f32> {
        // A tare zeroes everything on the platter, a hand included.
        let gross = cup_g + self.load(now);
        if self.tare_at.is_some_and(|at| now >= at) && std::mem::take(&mut self.tare_lost) {
            // Ignored: the person meant the cup now as the zero.
            self.tare_at = None;
            self.tared_cup_g = cup_g;
            self.counts.lost_tares += 1;
        }
        if self.tare_at.is_some_and(|at| now >= at) {
            self.tare_at = None;
            self.tare_landed = true;
            self.zero_g = gross;
            if let Some(noise) = self.noise.as_mut() {
                let (lo, hi) = noise.landing_g;
                noise.offset_g = lo + (hi - lo) * noise.draw();
                self.zero_g -= noise.offset_g;
            }
            self.tared_cup_g = cup_g;
            self.zeroed_load_g = gross - cup_g;
            if matches!(self.mode, ScaleMode::Bookoo { .. }) && self.episode_at.is_none() {
                self.episode_at = Some(now);
                self.counts.episodes += 1;
            }
        }
        let mut net = gross - self.zero_g;
        if let Some(noise) = self.noise.as_mut() {
            net += noise.rest_g * (2.0 * noise.draw() - 1.0);
        }
        match self.mode {
            ScaleMode::Healthy | ScaleMode::Bump { .. } | ScaleMode::StepUp { .. } => {
                due.then_some(net)
            }
            ScaleMode::Stall | ScaleMode::Silent => None,
            ScaleMode::StallQueued {
                keep_pct,
                spacing_ms,
            } => {
                if due {
                    self.queue.push((net, self.true_net(cup_g), now));
                    self.backlog = Some((keep_pct, spacing_ms));
                }
                None
            }
            ScaleMode::Flap { period_ms } => (now % period_ms >= period_ms / 2).then_some(net),
            ScaleMode::Sparse { every_ms } => now.is_multiple_of(every_ms).then_some(net),
            ScaleMode::Pulse { on_ms, off_ms } => (now % (on_ms + off_ms) >= off_ms).then_some(net),
            ScaleMode::Rezero if due => {
                self.zero_g = gross;
                self.rezeroed(gross - cup_g);
                self.mode = ScaleMode::Healthy;
                Some(0.0)
            }
            ScaleMode::Rezero => None,
            ScaleMode::TransientZero => due.then_some(0.0),
            ScaleMode::GapRezero { ms } => {
                if now < *self.bump_ends_at.get_or_insert(now + ms) || !due {
                    None
                } else {
                    self.zero_g = gross;
                    self.rezeroed(gross - cup_g);
                    self.mode = ScaleMode::Healthy;
                    Some(0.0)
                }
            }
            ScaleMode::Garbage { grams } if due => {
                self.mode = ScaleMode::Healthy;
                self.counts.garbage += 1;
                Some(grams)
            }
            ScaleMode::Garbage { .. } => None,
            ScaleMode::Bookoo { swing_ms, zero_ms } => {
                let Some(at) = self.episode_at else {
                    return due.then_some(net);
                };
                let into = now - at;
                if into >= swing_ms + zero_ms {
                    self.set_mode(ScaleMode::Healthy);
                    return due.then_some(net);
                }
                if !into.is_multiple_of(BOOKOO_EPISODE_EVERY_MS) {
                    return None;
                }
                if into < swing_ms {
                    #[allow(clippy::cast_possible_truncation)]
                    let i = (into / BOOKOO_EPISODE_EVERY_MS) as usize % BOOKOO_SWINGS_G.len();
                    Some(BOOKOO_SWINGS_G[i])
                } else {
                    // Exactly 0 g whatever lands meanwhile: a real scale
                    // would show a load set down in its zero phase. Left so,
                    // as the load would still be inside the step band its 2 s
                    // spacing makes (about 27 g), the known list's §3.5 note.
                    Some(0.0)
                }
            }
        }
    }

    /// What's really in the cup against the zero a person means, grams: what
    /// a healthy, undisturbed scale would read.
    #[must_use]
    pub fn true_net(&self, cup_g: f32) -> f32 {
        cup_g - self.tared_cup_g
    }

    /// It zeroed itself with `load_g` on it besides the cup.
    fn rezeroed(&mut self, load_g: f32) {
        self.rezeroed = Some((load_g - self.zeroed_load_g).abs());
        self.zeroed_load_g = load_g;
    }

    /// Whether it zeroed itself since the last call: how far the load had
    /// moved from the one the old zero was set with, grams. A zero that
    /// carried a load since lifted, or missed one since set down, leaves a
    /// virtual zero the core latched for it wrong once the scale re-zeroes.
    pub fn take_rezero(&mut self) -> Option<f32> {
        self.rezeroed.take()
    }

    /// Whether a tare landed since the last call.
    pub fn take_tare_landed(&mut self) -> bool {
        std::mem::take(&mut self.tare_landed)
    }

    /// A re-zero with no flow running is the user's zero, as a tare is.
    pub fn zero_is_users(&mut self, cup_g: f32) {
        self.tared_cup_g = cup_g;
    }

    /// What's on the scale besides the cup at `now`, grams, without moving
    /// the bump's clock.
    #[must_use]
    pub fn load_now(&self, now: u64) -> f32 {
        self.extra_at(now)
            + match self.mode {
                ScaleMode::Bump { grams, .. } if self.bump_ends_at.is_none_or(|end| now < end) => {
                    grams
                }
                ScaleMode::StepUp { grams } => grams,
                _ => 0.0,
            }
    }

    /// A session opened at `now`: what the scale reads then, load included, is
    /// the zero until a tare lands. Returns that reading, grams.
    pub fn session_opened(&mut self, now: u64, cup_g: f32) -> f32 {
        let reads = cup_g + self.load_now(now) - self.zero_g;
        self.tared_cup_g = cup_g - reads;
        self.zeroed_load_g = self.load_now(now);
        reads
    }

    /// A Bookoo weight frame, the scale the probes use.
    #[must_use]
    pub fn frame(grams: f32) -> [u8; 20] {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let centigrams = (grams.abs() * 100.0).round() as u32;
        let [_, high, mid, low] = centigrams.to_be_bytes();
        let sign = if grams < 0.0 { b'-' } else { b'+' };
        let mut p = [0u8; 20];
        p[..10].copy_from_slice(&[3, 0x0B, 0, 0, 0, 0, sign, high, mid, low]);
        p[19] = p[..19].iter().fold(0, |acc, b| acc ^ b);
        p
    }
}

/// What the BLE link does to traffic.
#[derive(Debug, Clone, Default)]
pub struct SimLink {
    /// Requested-state writes to lose.
    pub lose_writes: u32,
    /// Requested-state writes to land twice.
    pub duplicate_writes: u32,
    /// State reports to lose.
    pub lose_states: u32,
    /// The DE1 link is down until this time.
    pub down_until: Option<u64>,
    /// No shot samples until this time, while everything else stays up.
    pub samples_muted_until: u64,
}

impl SimLink {
    /// The DE1 link is down at `now`.
    #[must_use]
    pub fn down(&self, now: u64) -> bool {
        self.down_until.is_some_and(|until| now < until)
    }
}

/// One write queued in a shell's lane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Write {
    /// Goes to the requested-state characteristic: the first byte.
    pub requested: Option<u8>,
    /// Goes to the shot-settings characteristic.
    pub settings: Option<Vec<u8>>,
    /// Goes to the profile characteristics, and is acked.
    pub profile: Option<(bool, Vec<u8>)>,
    /// A `Command::Stop`: the urgent lane, at most one outstanding.
    pub stop: bool,
    /// The flow multiplier register (`0x80383C`): `Some(Some(raw))` writes
    /// it, `Some(None)` reads it (#674).
    pub flow_mult: Option<Option<u32>>,
    /// A `De1ShotSettingsWhenIdle` packet: the shell's guard drops it unless
    /// the DE1 is idle when it leaves the queue, and reports the outcome.
    pub idle_only: bool,
    /// Its write's token, reported with the outcome.
    pub token: Option<String>,
    /// Reordered, or a hot-water pour's packet built behind an unreported
    /// idle-only one: it may land on a DE1 holding what its builder didn't
    /// know (#847, #1192).
    pub raced: bool,
}

/// A shell's GATT lane: one write at a time. A stop goes to the front of the
/// queue, and a second one is dropped while one is outstanding. The rule is the
/// design's; the real Kotlin and TypeScript lanes keep their own tests.
#[derive(Debug, Clone)]
pub struct SimLane {
    queue: VecDeque<Write>,
    in_flight: Option<(Write, u64, bool)>,
    /// The next write hangs until the timeout, and fails.
    pub hang_next: bool,
    /// The lane's write timeout: 5 s on Android, 10 s on web.
    pub timeout_ms: u64,
    /// Swap the two oldest queued writes, once.
    pub reorder_next: bool,
    /// Extra time on the air for the next write, ms.
    pub delay_next_ms: u64,
}

/// A write's time on the air.
const WRITE_MS: u64 = 40;

fn is_stop(write: &Write) -> bool {
    write.stop
}

impl SimLane {
    /// An empty lane.
    #[must_use]
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            queue: VecDeque::new(),
            in_flight: None,
            hang_next: false,
            timeout_ms,
            reorder_next: false,
            delay_next_ms: 0,
        }
    }

    /// Queue a write.
    pub fn push(&mut self, write: Write) {
        if is_stop(&write) {
            let outstanding = self.queue.iter().any(is_stop)
                || self.in_flight.as_ref().is_some_and(|(w, ..)| is_stop(w));
            if !outstanding {
                self.queue.push_front(write);
            }
        } else {
            self.queue.push_back(write);
        }
    }

    /// An idle-only packet is queued or on the air: its outcome isn't
    /// reported yet.
    #[must_use]
    pub fn holds_idle_only(&self) -> bool {
        self.queue.iter().any(|w| w.idle_only)
            || self.in_flight.as_ref().is_some_and(|(w, ..)| w.idle_only)
    }

    /// `Command::CancelStop`: a stop not yet on the air is dropped.
    pub fn cancel_stop(&mut self) {
        self.queue.retain(|w| !is_stop(w));
    }

    /// The link went: what's queued dies with it.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.in_flight = None;
    }

    /// The writes that landed by `now`.
    pub fn step(&mut self, now: u64) -> Vec<Write> {
        self.step_guarded(now, true).0
    }

    /// The writes that landed by `now`, and the idle-only ones that didn't:
    /// held by the shell's guard as they left the queue (the DE1 wasn't
    /// `idle`), or hung.
    pub fn step_guarded(&mut self, now: u64, idle: bool) -> (Vec<Write>, Vec<Write>) {
        let mut landed = Vec::new();
        let mut refused = Vec::new();
        loop {
            if self.in_flight.is_none() {
                if self.reorder_next && self.queue.len() >= 2 {
                    self.queue.swap(0, 1);
                    self.reorder_next = false;
                    // Out of order, each lands on a DE1 its builder didn't
                    // know.
                    self.queue[0].raced = true;
                    self.queue[1].raced = true;
                }
                let Some(write) = self.queue.pop_front() else {
                    return (landed, refused);
                };
                if write.idle_only && !idle {
                    refused.push(write);
                    continue;
                }
                let hung = std::mem::take(&mut self.hang_next);
                let delay = std::mem::take(&mut self.delay_next_ms);
                let took = if hung {
                    self.timeout_ms
                } else {
                    WRITE_MS + delay
                };
                self.in_flight = Some((write, now + took, hung));
            }
            match self.in_flight.take() {
                Some((write, done, hung)) if done <= now => {
                    if !hung {
                        landed.push(write);
                    } else if write.idle_only {
                        refused.push(write);
                    }
                }
                other => {
                    self.in_flight = other;
                    return (landed, refused);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(de1: &mut SimDe1, ms: u64) -> f32 {
        (0..ms / 100).map(|_| de1.step(100)).sum()
    }

    #[test]
    fn espresso_reports_preinfusion_only_when_the_firmware_does() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::Espresso);
        run(&mut de1, 2_000);
        assert_eq!(de1.sub, SubState::Preinfusion);
        let mut de1 = SimDe1::new(De1Params {
            preinfusion: false,
            ..De1Params::default()
        });
        de1.enter(MachineState::Espresso);
        run(&mut de1, 2_000);
        assert_eq!(de1.sub, SubState::Pouring);
    }

    #[test]
    fn a_shot_runs_to_the_end_of_its_frames_then_winds_down() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::Espresso);
        run(&mut de1, 66_500);
        assert_eq!(de1.frame, FRAMES - 1);
        assert_eq!(de1.sub, SubState::Ending);
        run(&mut de1, 2_000);
        assert_eq!(de1.state, MachineState::Idle);
    }

    /// The capture: the DE1 reports the last shot's frame through Idle and
    /// the next shot's heating, and starts the flow on frame 0.
    #[test]
    fn the_last_shots_frame_holds_until_the_next_flow() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::Espresso);
        run(&mut de1, 70_000);
        assert_eq!(de1.state, MachineState::Idle);
        assert_eq!(de1.frame, FRAMES - 1);
        de1.enter(MachineState::Espresso);
        run(&mut de1, 500);
        assert_eq!(de1.sub, SubState::Heating);
        assert_eq!(de1.frame, FRAMES - 1);
        while !de1.flowing() {
            run(&mut de1, 100);
        }
        assert_eq!(de1.frame, 0);
    }

    #[test]
    fn hot_water_ends_at_the_packet_volume() {
        let mut de1 = SimDe1::new(De1Params {
            ending: Ending::None,
            ..De1Params::default()
        });
        de1.enter(MachineState::HotWater);
        let poured = run(&mut de1, 200_000);
        assert_eq!(de1.state, MachineState::Idle);
        assert!(
            (119.0..=121.0).contains(&poured),
            "60 s at 2 ml/s: {poured}"
        );
    }

    #[test]
    fn two_tap_steam_needs_a_second_idle() {
        let mut de1 = SimDe1::new(De1Params {
            two_tap_steam: true,
            ..De1Params::default()
        });
        de1.enter(MachineState::Steam);
        let idle = MachineState::Idle as u8;
        de1.on_request(idle);
        assert_eq!(de1.sub, SubState::Puffing);
        de1.on_request(idle);
        assert_eq!(de1.state, MachineState::Idle);
    }

    #[test]
    fn an_ignoring_machine_honours_the_stop_after_the_ignored_ones() {
        let mut de1 = SimDe1::new(De1Params {
            idle_ignored: 1,
            ..De1Params::default()
        });
        de1.enter(MachineState::HotWater);
        let idle = MachineState::Idle as u8;
        de1.on_request(idle);
        assert_eq!(de1.sub, SubState::Pouring);
        de1.on_request(idle);
        assert_eq!(de1.sub, SubState::Ending);
    }

    #[test]
    fn a_late_ending_keeps_pouring_first() {
        let mut de1 = SimDe1::new(De1Params {
            ending: Ending::Late,
            ..De1Params::default()
        });
        de1.enter(MachineState::HotWater);
        de1.on_request(MachineState::Idle as u8);
        assert_eq!(de1.sub, SubState::Pouring);
        run(&mut de1, 1_500);
        assert_eq!(de1.sub, SubState::Ending);
    }

    #[test]
    fn flow_states_are_entered_only_from_idle() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::Steam);
        de1.on_request(MachineState::Espresso as u8);
        assert_eq!(de1.state, MachineState::Steam);
    }

    #[test]
    fn skip_moves_one_frame_and_past_the_last_ends_the_shot() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::Espresso);
        run(&mut de1, 2_000);
        let skip = MachineState::SkipToNext as u8;
        de1.on_request(skip);
        assert_eq!(de1.frame, 1);
        de1.on_request(skip);
        de1.on_request(skip);
        assert_eq!(de1.sub, SubState::Ending);
    }

    #[test]
    fn water_reaches_the_cup_after_the_headspace() {
        let mut cup = SimCup {
            grams: 0.0,
            headspace_ml: 50.0,
        };
        cup.pour(40.0);
        assert!(cup.grams.abs() < f32::EPSILON);
        cup.pour(20.0);
        assert!((cup.grams - 10.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_tare_takes_effect_after_its_latency() {
        let mut scale = SimScale::new(200);
        scale.tare(1_000);
        assert_eq!(scale.reading(1_100, 20.0), Some(20.0));
        assert_eq!(scale.reading(1_200, 20.0), Some(0.0));
        assert_eq!(scale.reading(1_300, 25.0), Some(5.0));
    }

    #[test]
    fn group_flow_climbs_in_ending_though_the_pump_is_off() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::HotWater);
        run(&mut de1, 1_000);
        assert!((de1.group_flow() - 2.0).abs() < 0.01);
        de1.on_request(MachineState::Idle as u8);
        run(&mut de1, 900);
        assert_eq!(de1.sub, SubState::Ending);
        assert!(de1.group_flow() > 2.9, "{}", de1.group_flow());
        assert!(de1.flow_ml_s() < 1.0);
    }

    #[test]
    fn a_retried_stop_lets_a_late_ending_run_its_course() {
        let mut de1 = SimDe1::new(De1Params {
            ending: Ending::Late,
            preinfusion: false,
            ..De1Params::default()
        });
        de1.enter(MachineState::Espresso);
        while !de1.flowing() {
            run(&mut de1, 100);
        }
        run(&mut de1, 2_000);
        // The core's retries, once a second.
        for _ in 0..5 {
            de1.on_request(MachineState::Idle as u8);
            run(&mut de1, 1_000);
        }
        assert_eq!(de1.state, MachineState::Idle, "{:?}", de1.sub);
    }

    #[test]
    fn samples_carry_the_tail_and_go_on_in_idle_at_no_flow() {
        let mut de1 = SimDe1::new(De1Params::default());
        de1.enter(MachineState::HotWater);
        run(&mut de1, 1_000);
        de1.on_request(MachineState::Idle as u8);
        run(&mut de1, 1_200);
        assert_eq!(de1.state, MachineState::Idle);
        assert!(de1.sends_samples());
        assert!(de1.group_flow() > 0.3);
        assert!(
            run(&mut de1, 1_000).abs() < f32::EPSILON,
            "no water in the tail"
        );
        run(&mut de1, 6_000);
        assert!(de1.sends_samples(), "idle still streams");
        assert!(de1.group_flow() < f32::EPSILON, "at no flow");
    }

    #[test]
    fn a_bump_lifts_after_its_duration() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::Bump {
            grams: 6.0,
            ms: 500,
        });
        assert_eq!(scale.reading(0, 10.0), Some(16.0));
        assert_eq!(scale.reading(400, 10.0), Some(16.0));
        assert_eq!(scale.reading(500, 10.0), Some(10.0));
    }

    #[test]
    fn a_second_bump_gets_its_own_duration() {
        let mut scale = SimScale::new(0);
        let bump = ScaleMode::Bump {
            grams: 6.0,
            ms: 500,
        };
        scale.set_mode(bump);
        assert_eq!(scale.reading(0, 10.0), Some(16.0));
        scale.set_mode(ScaleMode::Healthy);
        scale.set_mode(bump);
        assert_eq!(scale.reading(1_000, 10.0), Some(16.0));
    }

    #[test]
    fn a_tare_zeroes_a_hand_on_the_platter() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::Bump {
            grams: 6.0,
            ms: 500,
        });
        scale.tare(100);
        assert_eq!(scale.reading(100, 10.0), Some(0.0));
        assert_eq!(scale.reading(600, 10.0), Some(-6.0), "the hand lifted");
    }

    #[test]
    fn a_tare_zeroes_a_step_up() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::StepUp { grams: 250.0 });
        assert_eq!(scale.reading(0, 10.0), Some(260.0));
        scale.tare(100);
        assert_eq!(scale.reading(100, 10.0), Some(0.0));
        assert_eq!(scale.reading(200, 15.0), Some(5.0));
    }

    #[test]
    fn a_transient_zero_keeps_the_real_zero() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::TransientZero);
        assert_eq!(scale.reading(0, 10.0), Some(0.0));
        scale.set_mode(ScaleMode::Healthy);
        assert_eq!(scale.reading(100, 10.0), Some(10.0));
    }

    #[test]
    fn a_rezero_stays_zeroed() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::Rezero);
        assert_eq!(scale.reading(0, 10.0), Some(0.0));
        assert_eq!(scale.reading(100, 12.0), Some(2.0));
    }

    #[test]
    fn a_delayed_write_lands_late() {
        let mut lane = SimLane::new(5_000);
        lane.delay_next_ms = 1_000;
        lane.push(request(14));
        assert!(lane.step(0).is_empty());
        assert!(lane.step(1_000).is_empty());
        assert_eq!(lane.step(1_040), vec![request(14)]);
    }

    #[test]
    fn a_stale_scale_flaps_on_its_period() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::Flap { period_ms: 2_000 });
        assert_eq!(scale.reading(500, 5.0), None);
        assert_eq!(scale.reading(1_500, 5.0), Some(5.0));
    }

    #[test]
    fn a_sparse_scale_reports_on_its_interval() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::Sparse { every_ms: 1_100 });
        let sent: Vec<u64> = (1..=40)
            .map(|i| i * 100)
            .filter(|&t| scale.reading(t, 5.0).is_some())
            .collect();
        assert_eq!(sent, [1_100, 2_200, 3_300]);
        // Truthful, but too slow for the core to stop on (X13).
        assert!(scale.too_slow());
        assert!(!scale.honest());
    }

    #[test]
    fn a_pulsing_scale_reports_only_in_its_on_window() {
        let mut scale = SimScale::new(0);
        scale.set_mode(ScaleMode::Pulse {
            on_ms: 300,
            off_ms: 1_100,
        });
        let sent: Vec<u64> = (1..=30)
            .map(|i| i * 100)
            .filter(|&t| scale.reading(t, 5.0).is_some())
            .collect();
        assert_eq!(sent, [1_100, 1_200, 1_300, 2_500, 2_600, 2_700]);
        assert!(scale.honest());
        // One reading per window: every interval is a whole period.
        scale.set_mode(ScaleMode::Pulse {
            on_ms: 100,
            off_ms: 1_100,
        });
        assert!(scale.too_slow());
        assert!(!scale.honest());
    }

    fn request(byte: u8) -> Write {
        Write {
            requested: Some(byte),
            settings: None,
            profile: None,
            stop: false,
            flow_mult: None,
            ..Write::default()
        }
    }

    fn stop() -> Write {
        Write {
            stop: true,
            ..request(MachineState::Idle as u8)
        }
    }

    #[test]
    fn a_stop_jumps_the_queue_and_a_second_is_dropped() {
        let mut lane = SimLane::new(5_000);
        lane.push(request(14));
        lane.push(request(4));
        lane.push(stop());
        lane.push(stop());
        let landed: Vec<Write> = (0..10).flat_map(|i| lane.step(i * 100)).collect();
        assert_eq!(landed, vec![stop(), request(14), request(4)]);
    }

    #[test]
    fn a_plain_idle_keeps_its_place() {
        let mut lane = SimLane::new(5_000);
        lane.push(request(2));
        lane.push(request(4));
        lane.push(request(2));
        let landed: Vec<Write> = (0..10).flat_map(|i| lane.step(i * 100)).collect();
        assert_eq!(landed, vec![request(2), request(4), request(2)]);
    }

    #[test]
    fn cancel_stop_drops_a_queued_stop_but_not_one_on_the_air() {
        let mut lane = SimLane::new(5_000);
        lane.push(stop());
        assert!(lane.step(0).is_empty(), "on the air");
        lane.cancel_stop();
        assert_eq!(lane.step(100), vec![stop()]);
        lane.push(request(14));
        lane.push(stop());
        lane.cancel_stop();
        let landed: Vec<Write> = (2..10).flat_map(|i| lane.step(i * 100)).collect();
        assert_eq!(landed, vec![request(14)]);
    }

    #[test]
    fn a_hung_write_holds_the_lane_until_the_timeout_and_is_lost() {
        let mut lane = SimLane::new(5_000);
        lane.hang_next = true;
        lane.push(stop());
        assert!(lane.step(0).is_empty());
        lane.push(stop());
        lane.push(request(14));
        assert!(lane.step(4_900).is_empty());
        assert!(
            lane.step(5_000).is_empty(),
            "the next write goes on the air"
        );
        assert_eq!(
            lane.step(5_100),
            vec![request(14)],
            "the second stop was dropped"
        );
    }
}
