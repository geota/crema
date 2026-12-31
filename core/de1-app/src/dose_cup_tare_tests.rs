//! "Tare a dosing cup" (#1526, `dose-cup-tare.md`) against simulated scales:
//! a recognised empty dosing cup is tared once, and the beans captured are
//! the same with the setting on and off.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use std::time::Duration;

use de1_domain::{Container, ContainerShape, Contents, ScaleRole};

use crate::dose_scale_settings_tests::is_connect_query;
use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
use crate::vessel::VesselSource;
use crate::*;

const CUP_G: f32 = 42.6;
const LATE_MS: u64 = 2_000;

fn container(id: &str, empty_g: f32, shape: ContainerShape, usual: Option<Contents>) -> Container {
    Container {
        id: format!("container:{id}"),
        name: id.to_owned(),
        empty_g,
        shape,
        usual_scale: de1_domain::UsualScale::Any,
        usual_contents: usual,
        ..Container::default()
    }
}

fn dose_cup() -> Container {
    container("cup", CUP_G, ContainerShape::DoseCup, None)
}

/// How a scale zeroes once told to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Zeroes {
    /// By its next reading.
    AtOnce,
    /// [`LATE_MS`] later, weighing on meanwhile.
    Late,
    /// Once the load is steady, repeating the old weight until then (a Mini).
    RepeatsOld,
    /// Once the load is steady, saying 0.0 until then (an Ultra).
    SaysZero,
}

const ALL: [Zeroes; 4] = [
    Zeroes::AtOnce,
    Zeroes::Late,
    Zeroes::RepeatsOld,
    Zeroes::SaysZero,
];

/// A dose scale and the core reading it at 10 Hz.
struct Bench {
    core: CremaCore,
    how: Zeroes,
    t: u64,
    load: f32,
    moved_at: u64,
    zero: f32,
    /// A tare under way: when it came, and what the scale read then.
    taring: Option<(u64, f32)>,
    shows: f32,
    tares: usize,
    /// Every command but the dose scale's settings queries.
    writes: usize,
    events: Vec<Event>,
}

impl Bench {
    fn new(how: Zeroes, on: bool, library: Vec<Container>) -> Self {
        let mut core = CremaCore::new_app_start(1);
        core.set_desired_profile(
            Some(&de1_domain::blank_profile(
                &de1_domain::BrewDefaults::default(),
            )),
            &de1_domain::CupChanges::default(),
            Duration::ZERO,
        );
        core.connect_dose_scale("BOOKOO_SC", &[]);
        core.set_containers(library);
        core.set_dose_cup_tare_enabled(on);
        let mut bench = Self {
            core,
            how,
            t: 0,
            load: 0.0,
            moved_at: 0,
            zero: 0.0,
            taring: None,
            shows: 0.0,
            tares: 0,
            writes: 0,
            events: Vec::new(),
        };
        bench.put(0.0, 1_500);
        bench
    }

    /// One reading of `load`, and the tare it brings.
    fn read(&mut self, load: f32) {
        self.t += 100;
        if (load - self.load).abs() > 0.05 {
            self.moved_at = self.t;
        }
        self.load = load;
        if let Some((at, old)) = self.taring {
            let steady = self.t - self.moved_at.max(at) >= 1_000;
            let lands = match self.how {
                Zeroes::AtOnce => true,
                Zeroes::Late => self.t - at >= LATE_MS,
                // A load steady already lands by the next reading.
                Zeroes::RepeatsOld | Zeroes::SaysZero => steady || self.moved_at + 1_000 <= at,
            };
            if lands {
                self.zero = load;
                self.taring = None;
            }
            self.shows = match self.how {
                Zeroes::RepeatsOld if !lands => old,
                Zeroes::SaysZero if !lands => 0.0,
                _ => load - self.zero,
            };
        } else {
            self.shows = load - self.zero;
        }
        let out = self
            .core
            .on_notification(Source::DoseScaleWeight, &bookoo(self.shows), self.t);
        self.took(out);
    }

    fn took(&mut self, out: CoreOutput) {
        self.writes += out.commands.iter().filter(|c| !is_connect_query(c)).count();
        for c in &out.commands {
            let Command::WriteDoseScale { data } = c else {
                continue;
            };
            if data[..] == de1_scale::bookoo::TARE {
                self.tares += 1;
                self.taring = Some((self.t, self.shows));
            }
        }
        self.events.extend(out.events);
    }

    /// `load` on the pan for `ms`.
    fn put(&mut self, load: f32, ms: u64) {
        for _ in 0..ms / 100 {
            self.read(load);
        }
    }

    /// Up to `load` over `ms`, then still for 2 s.
    fn pour(&mut self, load: f32, ms: u64) {
        let from = self.load;
        let steps = ms / 100;
        for i in 1..=steps {
            self.read(from + (load - from) * i as f32 / steps as f32);
        }
        self.put(load, 2_000);
    }

    /// Until the scale shows 0, 4 s at most.
    fn wait_for_zero(&mut self) {
        for _ in 0..40 {
            if self.shows.abs() < 0.05 {
                return;
            }
            self.put(self.load, 100);
        }
        panic!("never at 0: {}", self.shows);
    }

    fn doses(&self) -> Vec<f32> {
        self.events
            .iter()
            .filter_map(|e| match e {
                Event::FollowDose { dose_g } => Some(*dose_g),
                _ => None,
            })
            .collect()
    }

    fn sources(&self) -> Vec<VesselSource> {
        self.events
            .iter()
            .filter_map(|e| match e {
                Event::VesselChanged { source, .. } => Some(*source),
                _ => None,
            })
            .collect()
    }

    fn net(&self) -> Option<f32> {
        self.core.dose_vessel_net(self.shows)
    }
}

/// Cup on, beans in, lift, back on, beans out, cup back empty, and a second
/// dose. With the setting the user waits for 0, as its text says.
fn flow(how: Zeroes, on: bool, beans: f32) -> Bench {
    let mut b = Bench::new(how, on, vec![dose_cup()]);
    b.put(CUP_G, 1_500);
    if on {
        b.wait_for_zero();
    }
    b.put(CUP_G, 500);
    b.pour(CUP_G + beans, 2_000);
    b.put(0.0, 2_000);
    b.put(CUP_G + beans, 2_000);
    b.put(0.0, 3_000);
    b.put(CUP_G, 4_000);
    b.pour(CUP_G + beans + 1.2, 2_000);
    b
}

fn near(got: Option<f32>, want: f32, what: &str) {
    assert!(
        got.is_some_and(|g| (g - want).abs() < 0.05),
        "{what}: {got:?}, not {want}"
    );
}

#[test]
fn the_captured_dose_is_the_same_with_the_setting_on_and_off() {
    // 24 g is a load that could be a container of its own.
    for beans in [8.0, 18.1, 24.0] {
        for how in ALL {
            let off = flow(how, false, beans);
            let on = flow(how, true, beans);
            let twice: Vec<f32> = [beans, beans + 1.2]
                .iter()
                .map(|g| (g * 10.0).round() / 10.0)
                .collect();
            assert_eq!(off.doses(), twice, "{how:?}");
            assert_eq!(on.doses(), off.doses(), "{how:?}");
            assert_eq!(off.writes, 0, "off writes nothing");
            assert_eq!(on.tares, 1, "{how:?}: back empty, it reads 0 already");
            near(Some(on.shows), beans + 1.2, "the scale's own screen");
        }
    }
}

#[test]
fn the_net_reads_zero_then_the_beans_and_a_return_sends_no_second_tare() {
    for how in [Zeroes::AtOnce, Zeroes::RepeatsOld, Zeroes::SaysZero] {
        let mut b = Bench::new(how, true, vec![dose_cup()]);
        b.put(CUP_G, 3_000);
        assert_eq!(b.tares, 1, "{how:?}");
        near(Some(b.shows), 0.0, "the screen");
        near(b.net(), 0.0, "the empty cup");
        b.pour(CUP_G + 18.1, 2_000);
        near(b.net(), 18.1, "the beans");
        b.put(0.0, 2_000);
        near(Some(b.shows), -CUP_G, "off");
        assert_eq!(b.net(), None, "off");
        b.put(CUP_G + 18.1, 3_000);
        near(b.net(), 18.1, "back");
        assert_eq!(
            b.sources(),
            [VesselSource::Recognised, VesselSource::Returned]
        );
        assert_eq!(b.tares, 1, "{how:?}");
    }
}

/// The cup tared, its beans out, and back on empty: the scale shows 0 at
/// once, so the next beans may follow at any moment. No tare may take them.
#[test]
fn the_next_beans_right_after_the_empty_cup_is_back_are_all_captured() {
    for how in ALL {
        for wait in (100..=2_000).step_by(100) {
            let mut b = Bench::new(how, true, vec![dose_cup()]);
            b.put(CUP_G, 1_500);
            b.wait_for_zero();
            b.put(CUP_G, 500);
            b.pour(CUP_G + 18.1, 2_000);
            b.put(0.0, 3_000);
            b.put(CUP_G, wait);
            b.pour(CUP_G + 19.3, 2_000);
            assert_eq!(b.doses(), [18.1, 19.3], "{how:?} after {wait} ms");
            assert_eq!(b.tares, 1, "{how:?} after {wait} ms");
        }
    }
}

/// Another cup on the zero the first one left: the scale isn't at 0.
#[test]
fn a_cup_of_another_weight_is_tared_after_the_first() {
    let other = container("other", 90.0, ContainerShape::DoseCup, None);
    let mut b = Bench::new(Zeroes::AtOnce, true, vec![dose_cup(), other]);
    b.put(CUP_G, 3_000);
    b.put(0.0, 2_000);
    b.put(90.0, 3_000);
    assert_eq!(b.tares, 2);
    b.pour(90.0 + 18.1, 2_000);
    assert_eq!(b.doses(), [18.1]);
    near(Some(b.shows), 18.1, "the screen");
}

/// The tares sent for `gross` grams put on an empty scale.
fn tares_for(library: Vec<Container>, gross: f32) -> usize {
    let mut b = Bench::new(Zeroes::AtOnce, true, library);
    b.put(gross, 3_000);
    b.tares
}

#[test]
fn only_an_empty_container_for_dosing_that_alone_fits_is_tared() {
    let twin = container("twin", CUP_G + 0.4, ContainerShape::DoseCup, None);
    let jug = |usual| container("jug", 226.0, ContainerShape::Jug, usual);
    assert_eq!(tares_for(vec![dose_cup()], CUP_G), 1);
    assert_eq!(tares_for(vec![jug(Some(Contents::Dose))], 226.0), 1);
    assert_eq!(tares_for(vec![jug(Some(Contents::Milk))], 226.0), 0);
    assert_eq!(tares_for(vec![jug(None)], 226.0), 0);
    assert_eq!(tares_for(vec![dose_cup()], CUP_G + 18.1), 0, "filled");
    assert_eq!(tares_for(vec![dose_cup(), twin], CUP_G + 0.2), 0, "two fit");
    assert_eq!(tares_for(Vec::new(), CUP_G), 0);
}

#[test]
fn a_picked_cup_and_a_remote_are_not_tared() {
    let mut b = Bench::new(Zeroes::AtOnce, true, vec![dose_cup()]);
    b.put(CUP_G + 18.1, 2_000);
    let out = b
        .core
        .pick_container(ScaleRole::Dose, Some("container:cup"));
    b.took(out);
    b.put(CUP_G + 18.1, 2_000);
    assert_eq!(b.writes, 0, "picked");
    assert_eq!(b.doses(), [18.1]);

    let mut b = Bench::new(Zeroes::AtOnce, true, vec![dose_cup()]);
    b.core.set_read_only(true);
    b.put(CUP_G, 3_000);
    assert_eq!(b.writes, 0, "a remote");
}

#[test]
fn a_run_weighing_on_the_dose_scale_keeps_its_zero() {
    for (weigh_on, tares) in [("doseScale", 0), ("cupScale", 1)] {
        let mut b = Bench::new(Zeroes::AtOnce, true, vec![dose_cup()]);
        let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": "recipe:hand", "name": "Example pour", "createdAt": 1, "updatedAt": 1,
            "weighOn": weigh_on,
            "brew": {"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 16}},
            "steps": [{"id": "s_pour0001", "kind": "pour",
                "target": {"mode": "total", "g": 240, "on": "cupScale"}, "advance": "manual"}]
        }))
        .unwrap();
        let now = b.core.recipe_now(Duration::from_millis(b.t));
        b.core.set_recipe_run(Some(de1_domain::RecipeRun::arm(
            doc,
            de1_domain::RunArm::default(),
            "run:hand".into(),
            now,
        )));
        let start = de1_domain::RunAction {
            run_id: "run:hand".into(),
            step_id: None,
            action: de1_domain::RunActionKind::Start,
        };
        b.core
            .change_recipe_run(|run| run.action(&start, now))
            .unwrap();
        b.put(CUP_G, 3_000);
        assert_eq!(b.sources(), [VesselSource::Recognised]);
        assert_eq!(b.tares, tares, "{weigh_on}");
    }
}

/// The link drops with the tare on its way. Back, the scale weighs as it
/// stands: zeroed, the beans alone; not zeroed, the cup with them, which is
/// over the range as with the setting off. Never beans less the cup.
#[test]
fn a_reconnect_before_the_tare_lands_never_captures_a_wrong_dose() {
    for (away_ms, zeroed) in [(300, true), (300, false), (4_000, true), (4_000, false)] {
        let mut b = Bench::new(Zeroes::Late, true, vec![dose_cup()]);
        while b.tares == 0 {
            b.put(CUP_G, 100);
        }
        let out = b.core.disconnect_dose_scale();
        b.took(out);
        b.t += away_ms;
        b.taring = None;
        if zeroed {
            b.zero = CUP_G;
        }
        b.core.connect_dose_scale("BOOKOO_SC", &[]);
        b.put(CUP_G, 2_000);
        b.pour(CUP_G + 18.1, 2_000);
        let want: &[f32] = if zeroed { &[18.1] } else { &[] };
        assert_eq!(b.doses(), want, "away {away_ms} ms, zeroed {zeroed}");
        assert_eq!(b.tares, 1);
        // Cleared and weighed again, it is as on a fresh link.
        b.put(0.0, 2_000);
        let out = b.core.tare_dose_scale();
        b.took(out);
        b.how = Zeroes::AtOnce;
        b.put(0.0, 2_000);
        b.put(CUP_G, 3_000);
        b.pour(CUP_G + 19.3, 2_000);
        assert_eq!(b.doses().last(), Some(&19.3));
    }
}

/// A shot on the brew scale with a dosing cup going on the dose scale before
/// and during it: every write to the brew scale and the DE1, and the stop by
/// weight, are the same with the setting on and off. A dosing cup on the brew
/// scale is only recognised.
#[test]
fn the_brew_scale_and_the_stop_by_weight_are_untouched() {
    let run = |on: bool, auto_tare: bool, cup: f32| {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.connect_dose_scale("BOOKOO_SC", &[]);
        core.set_auto_tare(auto_tare);
        core.set_test_profile_yield(Some(36.0));
        let other = container("other", 90.0, ContainerShape::DoseCup, None);
        core.set_containers(vec![dose_cup(), other]);
        core.set_dose_cup_tare_enabled(on);
        let mut writes = Vec::new();
        let mut dose_writes = 0;
        let mut stop = None;
        let mut took = |out: CoreOutput, t: u64| {
            if let Some(r) = stop_reasons(&out).first() {
                stop.get_or_insert((t, *r));
            }
            for c in out.commands {
                match c {
                    c if is_connect_query(&c) => {}
                    Command::WriteDoseScale { .. } => dose_writes += 1,
                    c => writes.push((t, format!("{c:?}"))),
                }
            }
        };
        let (mut brew_zero, mut dose_zero, mut coffee) = (0.0, 0.0, 0.0);
        for t in (0..60_000_u64).step_by(100) {
            match t {
                6_000 => took(core.on_notification(Source::De1State, &[2, 0], t), t),
                6_100 => took(core.on_notification(Source::De1State, &[4, 2], t), t),
                9_000 => took(core.on_notification(Source::De1State, &[4, 5], t), t),
                _ => {}
            }
            if t >= 9_000 {
                coffee = ((t - 9_000) as f32 / 1_000.0 - 1.0).max(0.0) * 2.0;
                let frame = sample((t / 8) as u16);
                took(core.on_notification(Source::De1ShotSample, &frame, t), t);
            }
            let load = if t < 1_500 { 0.0 } else { cup } + coffee;
            let out = core.on_notification(Source::ScaleWeight, &bookoo(load - brew_zero), t + 1);
            if out
                .commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { data } if data[..] == de1_scale::bookoo::TARE))
            {
                brew_zero = load;
            }
            took(out, t);
            // On the dose scale: a cup, beans in, both off, then the other cup.
            let on_it = if (t / 8_000) % 2 == 0 { CUP_G } else { 90.0 };
            let dose = [0.0, on_it, on_it + 18.1, 0.0][(t / 2_000 % 4) as usize];
            let out =
                core.on_notification(Source::DoseScaleWeight, &bookoo(dose - dose_zero), t + 2);
            if !out.commands.iter().all(is_connect_query) {
                dose_zero = dose;
            }
            took(out, t);
        }
        (writes, stop, dose_writes)
    };
    for auto_tare in [true, false] {
        for cup in [CUP_G, 180.0] {
            let (writes, stop, dose_writes) = run(false, auto_tare, cup);
            let (on_writes, on_stop, on_dose_writes) = run(true, auto_tare, cup);
            assert_eq!(dose_writes, 0);
            assert!(on_dose_writes > 2, "tared before and during the shot");
            assert!(!writes.is_empty());
            assert_eq!(on_writes, writes, "auto-tare {auto_tare}, cup {cup}");
            assert_eq!(on_stop, stop, "auto-tare {auto_tare}, cup {cup}");
            if auto_tare {
                assert_eq!(stop.map(|s| s.1), Some(StopReason::Weight));
            }
        }
    }
}
