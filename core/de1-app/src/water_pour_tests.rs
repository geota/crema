//! What a hot-water pour shows (`planning/specs/water-pour-display.md`),
//! through the real states, samples and readings.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use de1_domain::{HotWaterDose, HotWaterMode, WaterPourSource, WaterPourStatus, WaterPourView};
use de1_protocol::MachineState;

use crate::bookoo_tare_tests::{serial, settings};
use crate::scale_trust_tests::{bookoo, hot_water_core, sample};
use crate::{Command, CoreOutput, CremaCore, Source, SteamHotWaterTargets};

const HOT_WATER: u8 = MachineState::HotWater as u8;
const ESPRESSO: u8 = MachineState::Espresso as u8;
const IDLE: u8 = MachineState::Idle as u8;

/// Of each ml the DE1 counts, the grams that land in the cup. Well under one,
/// so an amount says which of the two measured it.
const WEIGHED: f32 = 0.7;

/// A DE1, a scale and a cup: 2.5 ml/s by the DE1's count once water runs, and
/// [`WEIGHED`] of it on the scale.
struct Bench {
    core: CremaCore,
    t: u64,
    /// The scale reports.
    reads: bool,
    /// The scale takes a tare.
    tares: bool,
    /// It takes only the fallback command.
    needs_fallback: bool,
    /// Water in the cup, g.
    cup_g: f32,
    /// What stands on the scale, with what its last tare took off.
    load_g: f32,
    zero_g: f32,
}

impl Bench {
    /// Idle, 120 g asked for.
    fn new() -> Self {
        let mut core = hot_water_core();
        core.set_auto_tare(true);
        let mut bench = Self {
            core,
            t: 0,
            reads: true,
            tares: true,
            needs_fallback: false,
            cup_g: 0.0,
            load_g: 0.0,
            zero_g: 0.0,
        };
        bench.state(IDLE, 0);
        bench.run(500);
        bench
    }

    fn dose(&mut self, dose: HotWaterDose) {
        let _ = self.core.set_steam_hotwater_targets(&SteamHotWaterTargets {
            steam_temp_c: 150.0,
            steam_timeout_s: 60.0,
            hot_water_temp_c: 85.0,
            hot_water: dose,
        });
    }

    fn take(&mut self, out: &CoreOutput) {
        // A tare, not a timer command: `07` is the fallback.
        let first = !self.needs_fallback;
        let tared = |c: &Command| match c {
            Command::WriteScale { data } => {
                data[..3] == [3, 10, 7] || first && data[..3] == [3, 10, 1]
            }
            _ => false,
        };
        if self.tares && out.commands.iter().any(tared) {
            self.zero_g = self.load_g;
        }
    }

    fn state(&mut self, state: u8, sub: u8) {
        let out = self
            .core
            .on_notification(Source::De1State, &[state, sub], self.t);
        self.take(&out);
    }

    /// `ms` with no water running.
    fn run(&mut self, ms: u64) {
        self.go(ms, false);
    }

    /// `ms` of water into the cup.
    fn pour(&mut self, ms: u64) {
        self.go(ms, true);
    }

    fn go(&mut self, ms: u64, flows: bool) {
        for _ in 0..ms / 100 {
            self.t += 100;
            if flows {
                let before = self.core.pour_ml();
                let at = sample((self.t / 10) as u16);
                let out = self
                    .core
                    .on_notification(Source::De1ShotSample, &at, self.t);
                let g = (self.core.pour_ml() - before) * WEIGHED;
                self.cup_g += g;
                self.load_g += g;
                self.take(&out);
            }
            if self.reads {
                let g = self.load_g - self.zero_g;
                let out = self
                    .core
                    .on_notification(Source::ScaleWeight, &bookoo(g), self.t + 1);
                self.take(&out);
            }
            let out = self.core.on_tick(self.t + 2);
            self.take(&out);
        }
    }

    fn view(&self) -> WaterPourView {
        self.core.water_pour_view().expect("hot water runs")
    }

    fn source(&self) -> Option<WaterPourSource> {
        self.view().source
    }

    fn status(&self) -> Option<WaterPourStatus> {
        self.view().status
    }

    #[track_caller]
    fn shows(&self, g: f32, by: f32) {
        let added = self.view().added_g.expect("an amount");
        assert!((added - g).abs() <= by, "shows {added} g, not {g}");
    }

    /// The amount shown is what is in the cup, not what the DE1 counted.
    #[track_caller]
    fn shows_the_cup(&self) {
        let flow = self.core.pour_ml();
        assert!(flow - self.cup_g > 4.0, "{flow} ml can't be told apart");
        self.shows(self.cup_g, 2.0);
    }

    /// The amount shown is the DE1's count of the pour.
    #[track_caller]
    fn shows_the_flow(&self) {
        self.shows(self.core.pour_ml(), 0.1);
    }
}

const SCALE: Option<WaterPourSource> = Some(WaterPourSource::Scale);
const ESTIMATE: Option<WaterPourSource> = Some(WaterPourSource::Estimate);
const ESTIMATED_STOP: Option<WaterPourStatus> = Some(WaterPourStatus::EstimatedStop);
const CHECK_CUP: Option<WaterPourStatus> = Some(WaterPourStatus::CheckCup);

/// A trusted scale, zeroed for this water: its weight, and no line. Only
/// while the DE1 reports hot water, with its link up.
#[test]
fn a_tared_scale_shows_its_weight() {
    let mut b = Bench::new();
    assert_eq!(b.core.water_pour_view(), None, "idle");
    b.load_g = 210.0;
    b.run(500);
    b.state(HOT_WATER, 5);
    b.pour(10_000);
    assert_eq!((b.source(), b.status()), (SCALE, None));
    assert_eq!((b.view().target_g, b.view().target_s), (Some(120.0), None));
    b.shows_the_cup();
    b.state(IDLE, 0);
    assert_eq!(b.core.water_pour_view(), None, "over");
    b.state(HOT_WATER, 5);
    b.pour(1_000);
    let _ = b.core.reset();
    assert_eq!(b.core.water_pour_view(), None, "the link is down");
}

/// What was asked for stands for the pour, seconds and grams alike, whatever
/// is set meanwhile.
#[test]
fn the_target_is_fixed_when_the_pour_begins() {
    let volume = HotWaterDose {
        mode: HotWaterMode::Volume,
        volume_ml: 200.0,
        ..HotWaterDose::default()
    };
    let time = HotWaterDose {
        mode: HotWaterMode::Time,
        time_s: 30.0,
        ..HotWaterDose::default()
    };
    for (asked, then, g, s) in [
        (volume, time, Some(200.0), None),
        (time, volume, None, Some(30.0)),
    ] {
        let mut b = Bench::new();
        b.dose(asked);
        b.state(HOT_WATER, 5);
        b.pour(2_000);
        b.dose(then);
        b.pour(2_000);
        assert_eq!((b.view().target_g, b.view().target_s), (g, s));
    }
}

/// With auto-tare off the scale holds the shot too: the flow says how much
/// water there is. Whether the scale can stop it is another matter.
#[test]
fn auto_tare_off_counts_the_flow() {
    // The shot, on a scale the user zeroed: too much on it to stop by.
    let mut b = Bench::new();
    b.core.set_auto_tare(false);
    b.load_g = 36.0;
    b.run(500);
    b.state(HOT_WATER, 5);
    b.pour(10_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, ESTIMATED_STOP));
    b.shows_the_flow();
    // An empty, zeroed scale: the weight stop works, the amount is the flow's.
    let mut b = Bench::new();
    b.core.set_auto_tare(false);
    b.run(500);
    b.state(HOT_WATER, 5);
    b.pour(10_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, None));
}

/// Until the tare is seen landing the scale says nothing of this water. One
/// that never lands leaves the volume stop.
#[test]
fn a_tare_pending_or_failed_counts_the_flow() {
    let mut b = Bench::new();
    b.load_g = 210.0;
    b.run(500);
    b.tares = false;
    b.state(HOT_WATER, 4);
    assert_eq!(b.view().added_g, None, "nothing has run");
    b.state(HOT_WATER, 5);
    b.pour(1_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, None), "pending");
    b.pour(9_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, ESTIMATED_STOP));
    b.shows_the_flow();
}

/// A scale that takes only the fallback is zeroed with water already in the
/// cup: it never weighs the whole pour, so the flow goes on saying how much
/// there is. Its weight stop works as before.
#[test]
fn a_tare_landing_late_keeps_the_flow() {
    let mut b = Bench::new();
    b.load_g = 210.0;
    b.run(500);
    // A Mini in Auto, which can ignore the first command.
    for reply in [serial(143), settings(2)] {
        let _ = b.core.on_notification(Source::ScaleCommand, &reply, b.t);
    }
    b.needs_fallback = true;
    b.state(HOT_WATER, 5);
    let mut shown = 0.0;
    for _ in 0..100 {
        b.pour(100);
        let added = b.view().added_g.unwrap_or(0.0);
        assert!(added >= shown, "{added} g after {shown}");
        shown = added;
    }
    assert!(b.zero_g > 212.0, "zeroed late: {}", b.zero_g);
    assert!(b.core.tare_observed);
    assert!(b.core.auto_stop_view().unwrap().targets.weight.is_some());
    assert_eq!((b.source(), b.status()), (ESTIMATE, None));
    b.shows_the_flow();
}

/// A shot's tare says nothing of the water after it, even one whose landing
/// the core still remembers.
#[test]
fn an_earlier_shots_tare_does_not_count() {
    for auto_tare in [true, false] {
        let mut b = Bench::new();
        b.core.set_test_profile_yield(Some(36.0));
        b.load_g = 210.0;
        b.run(500);
        b.state(ESPRESSO, 5);
        b.pour(8_000);
        assert!(b.core.tare_observed, "the shot's tare landed");
        b.state(ESPRESSO, 6);
        b.run(500);
        b.state(IDLE, 0);
        b.run(6_000);
        b.core.set_auto_tare(auto_tare);
        b.tares = false;
        if !auto_tare {
            // The cup is off and the user zeroed the scale.
            (b.load_g, b.zero_g) = (0.0, 0.0);
            b.run(1_000);
        }
        b.state(HOT_WATER, 5);
        b.pour(8_000);
        assert_eq!(b.source(), ESTIMATE, "auto-tare {auto_tare}");
        b.shows_the_flow();
    }
}

/// A scale lost after it weighed the water: its last trusted reading and the
/// flow since, on which Crema stops too.
#[test]
fn a_lost_scale_runs_on_from_its_last_reading() {
    let mut b = Bench::new();
    b.state(HOT_WATER, 5);
    b.pour(15_000);
    assert_eq!(b.source(), SCALE);
    let (weighed, counted) = (b.cup_g, b.core.pour_ml());
    b.reads = false;
    b.pour(5_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, ESTIMATED_STOP));
    b.shows(weighed + b.core.pour_ml() - counted, 2.0);
    b.core.disconnect_scale();
    b.pour(1_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, ESTIMATED_STOP), "gone");
}

/// Lost before the scale showed any water: the measured volume stops it
/// while the DE1 holds the 250 ml backstop. With the amount itself in the
/// packet Crema has no stop there.
#[test]
fn a_scale_lost_before_the_water_leaves_the_volume_or_nothing() {
    for (backstop, line) in [(true, ESTIMATED_STOP), (false, CHECK_CUP)] {
        let mut b = Bench::new();
        b.state(HOT_WATER, 4);
        b.run(500);
        b.reads = false;
        b.run(2_000);
        b.state(HOT_WATER, 5);
        if !backstop {
            let packet = b.core.steam_hotwater_settings.as_mut().unwrap();
            packet.hot_water_volume_ml = 120.0;
        }
        b.pour(3_000);
        assert_eq!((b.source(), b.status()), (ESTIMATE, line), "{backstop}");
        b.shows_the_flow();
    }
}

/// The cup lifted off, then back: the readings are there again, but not
/// trusted, so the line stays.
#[test]
fn a_lifted_cup_is_not_trusted_when_it_is_back() {
    let mut b = Bench::new();
    b.load_g = 210.0;
    b.run(500);
    b.state(HOT_WATER, 5);
    b.pour(12_000);
    assert_eq!(b.source(), SCALE);
    let on = b.load_g;
    let (weighed, counted) = (b.cup_g, b.core.pour_ml());
    b.load_g = 0.0;
    b.pour(1_500);
    assert_eq!((b.source(), b.status()), (ESTIMATE, ESTIMATED_STOP));
    // Back, with a spoon in it.
    b.load_g = on + 40.0;
    b.pour(1_500);
    assert_eq!((b.source(), b.status()), (ESTIMATE, ESTIMATED_STOP));
    b.shows(weighed + b.core.pour_ml() - counted, 2.0);
}

/// The line goes when the weight stop works again, not before.
#[test]
fn the_line_goes_when_the_weight_stop_is_back() {
    let mut b = Bench::new();
    b.state(HOT_WATER, 5);
    b.pour(12_000);
    b.reads = false;
    b.pour(3_000);
    assert_eq!(b.status(), ESTIMATED_STOP);
    b.reads = true;
    for _ in 0..40 {
        b.pour(100);
        let on_weight = b.core.auto_stop_view().unwrap().targets.weight.is_some();
        assert_eq!(b.status().is_none(), on_weight);
        assert_eq!(b.source() == SCALE, on_weight);
    }
    assert_eq!((b.source(), b.status()), (SCALE, None));
}

/// Time mode: the seconds, with the water by flow beside them, and no line.
#[test]
fn time_mode_counts_the_flow_with_no_line() {
    let mut b = Bench::new();
    b.dose(HotWaterDose {
        mode: HotWaterMode::Time,
        time_s: 30.0,
        ..HotWaterDose::default()
    });
    b.state(HOT_WATER, 5);
    b.pour(5_000);
    b.reads = false;
    b.pour(5_000);
    let view = b.view();
    assert_eq!((view.target_g, view.target_s), (None, Some(30.0)));
    assert_eq!((view.source, view.status), (ESTIMATE, None));
    b.shows_the_flow();
}

/// A pour first seen midway has no amount: what ran before isn't known, and
/// Crema's count can't stop it on target.
#[test]
fn a_pour_first_seen_midway_has_no_amount() {
    let mut core = hot_water_core();
    core.set_auto_tare(true);
    let mut b = Bench {
        core,
        t: 100,
        reads: true,
        tares: true,
        needs_fallback: false,
        cup_g: 0.0,
        load_g: 80.0,
        zero_g: 0.0,
    };
    b.state(HOT_WATER, 5);
    b.pour(5_000);
    let view = b.view();
    assert_eq!((view.added_g, view.source), (None, None));
    assert_eq!((view.target_g, view.status), (Some(120.0), CHECK_CUP));
}

/// Without a scale there is none to miss: the flow, and no line.
#[test]
fn without_a_scale_there_is_no_line() {
    let mut b = Bench::new();
    b.core.disconnect_scale();
    b.reads = false;
    b.run(500);
    b.state(HOT_WATER, 5);
    b.pour(5_000);
    assert_eq!((b.source(), b.status()), (ESTIMATE, None));
    assert_eq!(b.view().target_g, Some(120.0));
}

/// A mirror has no pour of its own: the hub's is the one.
#[test]
fn a_mirror_shows_none_of_its_own() {
    let mut b = Bench::new();
    b.state(HOT_WATER, 5);
    b.pour(2_000);
    b.core.read_only = true;
    assert_eq!(b.core.water_pour_view(), None);
}

/// A remote's amount moves once a second; anything else goes at once.
#[test]
fn a_remotes_copy_is_throttled() {
    let mut b = Bench::new();
    b.state(HOT_WATER, 5);
    b.pour(3_000);
    let mut last = b.core.relayed_water_pour();
    let mut moved = 0;
    for _ in 0..50 {
        b.pour(100);
        let next = b.core.relayed_water_pour();
        moved += u32::from(next != last);
        last = next;
    }
    assert!((4..=5).contains(&moved), "{moved} in 5 s");
    b.reads = false;
    while b.status().is_none() {
        assert_eq!(b.core.relayed_water_pour().unwrap().status, None);
        b.pour(100);
    }
    assert_eq!(b.core.relayed_water_pour().unwrap().status, ESTIMATED_STOP);
    b.state(IDLE, 0);
    assert_eq!(b.core.relayed_water_pour(), None);
}
