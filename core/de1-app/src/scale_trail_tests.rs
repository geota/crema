//! The diagnostics' tare and frozen-reading lines, through real states,
//! samples and readings. Every weight here is made up.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::fmt::Write as _;

use crate::bookoo_tare_tests::{serial, settings};
use crate::recorded_commands_tests::assert_recorded;
use crate::scale_trust_tests::{bookoo, hot_water_core, sample};
use crate::{CoreOutput, CremaCore, Event, Source};

const IDLE: [u8; 2] = [2, 0];
const HEATING: [u8; 2] = [4, 1];
const PREINFUSION: [u8; 2] = [4, 4];
const POURING: [u8; 2] = [4, 5];
const HOT_WATER: [u8; 2] = [6, 5];

/// A core with a Bookoo, fed every 100 ms.
struct Bench {
    core: CremaCore,
    t: u64,
    /// The machine's water, ml/s; `None` sends no samples.
    flow: Option<f32>,
    lines: Vec<String>,
    /// Every command to a device, and every stop.
    log: String,
}

impl Bench {
    fn with(core: CremaCore) -> Self {
        let mut bench = Self {
            core,
            t: 0,
            flow: None,
            lines: Vec::new(),
            log: String::new(),
        };
        bench.state(IDLE);
        bench
    }

    /// A Bookoo on firmware `fw` in `mode`, and 36 g asked for.
    fn new(fw: u16, mode: u8) -> Self {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::ScaleCommand, &serial(fw), 0);
        core.on_notification(Source::ScaleCommand, &settings(mode), 0);
        Self::with(core)
    }

    /// A scale with no other tare to fall back to.
    fn plain() -> Self {
        Self::new(310, 1)
    }

    fn take(&mut self, out: &CoreOutput) {
        for c in &out.commands {
            let _ = writeln!(self.log, "{} {c:?}", self.t);
        }
        for e in &out.events {
            if let Event::ScaleTrail { line } = e {
                self.lines.push(line.clone());
            } else if matches!(e, Event::StopTriggered { .. }) {
                let _ = writeln!(self.log, "{} {e:?}", self.t);
            }
        }
    }

    fn state(&mut self, state: [u8; 2]) {
        let out = self.core.on_notification(Source::De1State, &state, self.t);
        self.take(&out);
    }

    /// The next 100 ms, with the scale at `raw`, or silent.
    fn step(&mut self, raw: Option<f32>) {
        self.t += 100;
        if let Some(flow) = self.flow {
            let mut at = sample((self.t / 10) as u16);
            at[4..6].copy_from_slice(&((flow * 4096.0) as u16).to_be_bytes());
            let out = self
                .core
                .on_notification(Source::De1ShotSample, &at, self.t);
            self.take(&out);
        }
        if let Some(g) = raw {
            let out = self
                .core
                .on_notification(Source::ScaleWeight, &bookoo(g), self.t);
            self.take(&out);
        }
        let out = self.core.on_tick(self.t);
        self.take(&out);
    }

    /// `g` for `ms`.
    fn hold(&mut self, g: f32, ms: u64) {
        for _ in 0..ms / 100 {
            self.step(Some(g));
        }
    }

    /// From `from` to `to` in `ms`, a little more on every reading.
    fn rise(&mut self, from: f32, to: f32, ms: u16) {
        let steps = ms / 100;
        for i in 1..=steps {
            self.step(Some(from + (to - from) * f32::from(i) / f32::from(steps)));
        }
    }

    fn tare(&mut self) {
        let out = self.core.tare_scale();
        self.take(&out);
    }

    /// The lines since the last call.
    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    /// Preheat with a cup on, tared at once.
    fn tared_shot(&mut self) {
        self.state(HEATING);
        self.hold(312.4, 400);
        self.hold(0.0, 1_000);
        self.said();
    }

    /// A tared shot with coffee up to `g` in the cup, and more to come.
    fn pouring(&mut self, g: f32) {
        self.tared_shot();
        self.state(POURING);
        self.flow = Some(2.5);
        self.rise(0.0, g, (g * 50.0) as u16);
        self.said();
    }

    /// The machine stops, and the last drops land.
    fn end(&mut self) {
        self.flow = None;
        self.state(IDLE);
    }
}

#[test]
fn a_shot_start_tare_lands() {
    let mut b = Bench::plain();
    b.state(HEATING);
    b.hold(312.4, 800);
    b.hold(0.0, 300);
    assert_eq!(
        b.said(),
        [
            "Tare sent: shot start (scale 312.4 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Ultra 3.1.0)",
            "Tare landed after 500 ms (scale 0.0 g)"
        ]
    );
}

/// A Mini that puts the tare off repeats the old weight. Crema's own waits
/// end first and it tares again; the landing is still told, late as it is.
#[test]
fn a_put_off_tare_with_the_weight_repeated() {
    let mut b = Bench::new(141, 1);
    b.state(HEATING);
    b.hold(187.6, 400 + 4_800);
    b.hold(0.0, 500);
    assert_eq!(
        b.said(),
        [
            "Tare sent: shot start (scale 187.6 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Mini 1.4.1)",
            "Tare sent: again in preheat (scale 187.6 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Mini 1.4.1), replaces the one sent 1600 ms before, not seen landing",
            "Scale reading frozen at 187.6 g while a tare waits",
            "Tare sent: again in preheat (scale 187.6 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Mini 1.4.1), replaces the one sent 1600 ms before, not seen landing",
            "Tare sent: again in preheat (scale 187.6 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Mini 1.4.1), replaces the one sent 1600 ms before, not seen landing",
            "Scale reading moved after 4.9 s at 187.6 g: now 0.0 g",
            "Tare landed after 100 ms (scale 0.0 g)",
        ]
    );
}

/// An Ultra that puts the tare off says exactly 0 instead, which looks like a
/// landing, then what it zeroed on. With water flowing the still zero shows.
#[test]
fn a_put_off_tare_with_zero_repeated() {
    let mut b = Bench::plain();
    b.state(HEATING);
    // Never still, so the tare waits for first flow.
    for i in 0..10_u8 {
        b.step(Some(300.0 + 3.0 * f32::from(i)));
    }
    b.state(PREINFUSION);
    b.flow = Some(2.5);
    b.hold(0.0, 2_100);
    b.step(Some(-121.5));
    b.step(Some(-121.3));
    assert_eq!(
        b.said(),
        [
            "Tare sent: shot start, at first flow (scale 327.0 g, moved 9.0 g over the last 4 readings, 0.3 s, Bookoo Ultra 3.1.0)",
            "Tare landed after 100 ms (scale 0.0 g)",
            "Scale reading not moving from 0.0 g yet: nothing may have reached the cup",
            "Scale reading moved after 2.1 s at 0.0 g: now -121.5 g",
        ]
    );
}

/// How steady the scale was: the last readings since a gap or a new link, and
/// nothing of it with under two, or once they are old.
#[test]
fn a_tare_says_how_steady_the_scale_was() {
    let quiet = [None; 12];
    for (readings, state) in [
        (
            vec![Some(150.2), Some(150.8), Some(150.35), Some(150.4)],
            "150.4 g, moved 0.6 g over the last 4 readings, 0.3 s",
        ),
        (
            [&quiet[..], &[Some(150.2), Some(150.45)]].concat(),
            "150.45 g, moved 0.25 g over the last 2 readings, 0.1 s",
        ),
        ([&quiet[..], &[Some(150.2)]].concat(), "150.2 g"),
        (quiet.to_vec(), "90.0 g"),
    ] {
        let mut b = Bench::plain();
        b.hold(90.0, 500);
        for reading in readings {
            b.step(reading);
        }
        b.tare();
        assert_eq!(
            b.said(),
            [format!(
                "Tare sent: by hand (scale {state}, Bookoo Ultra 3.1.0)"
            )]
        );
    }
    let mut b = Bench::plain();
    b.hold(90.0, 500);
    b.core.disconnect_scale();
    b.core.connect_scale("BOOKOO_SC", &[]);
    b.step(Some(150.0));
    b.tare();
    assert_eq!(b.said(), ["Tare sent: by hand (scale 150.0 g, Bookoo)"]);
}

/// A shot-start tare that landed on exactly 0, `ms` of exact zeros ago.
fn landed_on_zero(ms: u64) -> Bench {
    let mut b = Bench::plain();
    b.state(HEATING);
    b.hold(187.6, 400);
    b.hold(0.0, 100 + ms);
    assert_eq!(
        b.said(),
        [
            "Tare sent: shot start (scale 187.6 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Ultra 3.1.0)",
            "Tare landed after 100 ms (scale 0.0 g)"
        ]
    );
    b
}

/// The same in preheat, where a still zero is no news: the jump off it is. A
/// cup lifted off reads the same.
#[test]
fn a_jump_off_the_zero_of_a_landing() {
    for g in [-121.5, 121.5, -5.0] {
        let mut b = landed_on_zero(2_000);
        b.step(Some(g));
        assert_eq!(
            b.said(),
            [format!(
                "Scale left exactly 0.0 g 2.1 s after the tare landed: now {g:.1} g"
            )]
        );
        // Once a tare.
        b.step(Some(0.0));
        b.step(Some(-121.5));
        assert!(b.said().is_empty());
    }
}

#[test]
fn a_zero_left_otherwise_is_not_told_of() {
    // Coffee, or a scale's drift, comes in small steps.
    let mut b = landed_on_zero(1_000);
    b.state(POURING);
    b.flow = Some(2.5);
    b.rise(0.0, 30.0, 15_000);
    assert!(b.said().is_empty(), "a pour");
    // Long after the landing.
    let mut b = landed_on_zero(10_000);
    b.step(Some(-121.5));
    assert!(b.said().is_empty(), "late");
    // Across a gap, whichever reading ends it.
    for back in [0.0, -121.5] {
        let mut b = landed_on_zero(500);
        for _ in 0..12 {
            b.step(None);
        }
        b.step(Some(back));
        b.step(Some(-121.5));
        assert!(b.said().is_empty(), "a gap, then {back}");
    }
    // On another link.
    let mut b = landed_on_zero(500);
    b.core.disconnect_scale();
    b.core.connect_scale("BOOKOO_SC", &[]);
    b.step(Some(-121.5));
    assert!(b.said().is_empty(), "a new link");
}

#[test]
fn a_tare_by_hand_that_never_lands_is_told_of_once() {
    let mut b = Bench::plain();
    b.hold(200.0, 5_000);
    b.tare();
    b.hold(200.0, 30_000);
    assert_eq!(
        b.said(),
        [
            "Tare sent: by hand (scale 200.0 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Ultra 3.1.0)",
            "Scale reading frozen at 200.0 g while a tare waits",
            "Tare not seen landing within 10 s (scale 200.0 g)",
        ]
    );
    // The scale at rest since: lifting the cup is no news.
    b.hold(-3.0, 500);
    assert!(b.said().is_empty());
}

#[test]
fn a_fallback_tare_is_named() {
    let mut b = Bench::new(143, 2);
    b.hold(150.0, 300);
    b.tare();
    b.hold(150.0, 1_500);
    b.hold(0.0, 200);
    assert_eq!(
        b.said(),
        [
            "Tare sent: by hand (scale 150.0 g, moved 0.0 g over the last 3 readings, 0.2 s, Bookoo Mini 1.4.3)",
            "Tare sent: fallback command (scale 150.0 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo Mini 1.4.3), replaces the one sent 1500 ms before, not seen landing",
            "Tare landed after 100 ms (scale 0.0 g)",
        ]
    );
}

#[test]
fn a_tare_ends_with_its_link() {
    let mut b = Bench::plain();
    b.hold(150.0, 300);
    b.tare();
    b.hold(150.0, 300);
    b.core.disconnect_scale();
    b.step(None);
    b.core.connect_scale("BOOKOO_SC", &[]);
    b.hold(0.0, 15_000);
    assert_eq!(
        b.said(),
        [
            "Tare sent: by hand (scale 150.0 g, moved 0.0 g over the last 3 readings, 0.2 s, Bookoo Ultra 3.1.0)",
            "Tare not seen landing before the scale's connection was lost (scale 150.0 g)",
        ]
    );
}

#[test]
fn a_tare_ends_with_its_shot_before_the_record_closes() {
    let mut b = Bench::plain();
    b.state(HEATING);
    b.hold(312.4, 600);
    let out = b.core.on_notification(Source::De1State, &IDLE, b.t);
    let at = |wanted: fn(&Event) -> bool| out.events.iter().position(wanted);
    let told = at(|e| {
        matches!(e, Event::ScaleTrail { line }
        if line == "Tare not seen landing before the shot ended (scale 312.4 g)")
    });
    assert!(told.is_some());
    assert!(at(|e| matches!(e, Event::ShotCompleted { .. })).is_none_or(|end| told < Some(end)));
}

/// Between shots a scale gone silent still has its tare told of.
#[test]
fn a_tare_on_a_silent_scale_ends_on_the_clock() {
    let mut b = Bench::plain();
    b.tare();
    for _ in 0..120 {
        b.step(None);
    }
    assert_eq!(
        b.said(),
        [
            "Tare sent: by hand (no scale reading, Bookoo Ultra 3.1.0)",
            "Tare not seen landing within 10 s (no scale reading)",
        ]
    );
}

#[test]
fn a_hot_water_pour_that_freezes() {
    let mut core = hot_water_core();
    core.set_auto_tare(true);
    let mut b = Bench::with(core);
    b.hold(250.0, 400);
    b.state(HOT_WATER);
    b.flow = Some(2.5);
    b.hold(250.0, 200);
    b.hold(0.0, 200);
    b.rise(0.0, 40.0, 16_000);
    b.hold(40.0, 6_000);
    b.rise(55.0, 60.0, 2_000);
    b.end();
    assert_eq!(
        b.said(),
        [
            "Tare sent: hot water (scale 250.0 g, moved 0.0 g over the last 4 readings, 0.3 s, Bookoo)",
            "Tare landed after 300 ms (scale 0.0 g)",
            "Scale reading frozen at 40.0 g with water flowing",
            "Scale reading moved after 6.1 s at 40.0 g: now 55.25 g",
        ]
    );
}

/// Frozen to the end of the shot: one line, however long it lasts, and a
/// scale at rest afterwards is none.
#[test]
fn a_reading_frozen_mid_shot_is_told_of_once() {
    let mut b = Bench::plain();
    b.pouring(18.4);
    b.hold(18.4, 8_000);
    b.end();
    b.hold(18.4, 60_000);
    b.hold(0.0, 500);
    assert_eq!(
        b.said(),
        ["Scale reading frozen at 18.4 g with water flowing"]
    );
}

/// The puck drinks the first water: said as it is, no fault.
#[test]
fn a_dry_preinfusion_reads_as_no_coffee_yet() {
    let mut b = Bench::plain();
    b.tared_shot();
    b.state(PREINFUSION);
    b.flow = Some(2.5);
    b.hold(0.0, 7_000);
    b.rise(0.0, 20.0, 10_000);
    assert_eq!(
        b.said(),
        [
            "Scale reading not moving from 0.0 g yet: nothing may have reached the cup",
            "Scale reading moved after 7.0 s at 0.0 g: now 0.2 g",
        ]
    );
}

#[test]
fn a_cup_taken_off_mid_shot_is_no_frozen_scale() {
    let mut b = Bench::plain();
    b.pouring(10.0);
    b.hold(-312.4, 3_000);
    assert_eq!(
        b.said(),
        ["Scale reading not moving from -312.4 g with water flowing: the cup may be off the scale"]
    );
}

/// Where a live scale can be still, nothing is said.
#[test]
fn a_scale_that_may_be_still_is_not_told_of() {
    // At rest, with and without a cup.
    let mut b = Bench::plain();
    b.hold(0.0, 60_000);
    b.hold(312.4, 60_000);
    // A tared cup through a long preheat, the pump filling the group.
    b.tared_shot();
    b.hold(0.0, 20_000);
    assert!(b.said().is_empty(), "preheat");
    // A bloom: no water, and no drops.
    b.pouring(8.0);
    b.flow = Some(0.0);
    b.hold(8.0, 15_000);
    assert!(b.said().is_empty(), "bloom");

    // Whole grams at a slow pour: 2.5 s a gram.
    let mut b = Bench::plain();
    b.pouring(8.0);
    b.flow = Some(0.4);
    for g in 9..14_u8 {
        b.hold(f32::from(g), 2_500);
    }
    assert!(b.said().is_empty(), "coarse steps");
}

/// Readings that stop coming are a gap, whatever the next one says.
#[test]
fn a_gap_in_readings_is_no_freeze() {
    let mut b = Bench::plain();
    b.pouring(12.0);
    for _ in 0..5 {
        for _ in 0..14 {
            b.step(None);
        }
        b.step(Some(12.0));
    }
    assert!(b.said().is_empty());
}

/// Nor is a lost connection, even back with the same reading.
#[test]
fn a_new_link_counts_anew() {
    let mut b = Bench::plain();
    b.pouring(12.0);
    b.hold(12.0, 1_500);
    b.core.disconnect_scale();
    b.step(None);
    b.core.connect_scale("BOOKOO_SC", &[]);
    b.hold(12.0, 1_500);
    assert!(b.said().is_empty());
    b.hold(12.0, 1_000);
    assert_eq!(
        b.said(),
        ["Scale reading frozen at 12.0 g with water flowing"]
    );
}

#[test]
fn a_mirror_says_nothing_of_tares_it_never_sends() {
    let mut b = Bench::plain();
    b.core.set_read_only(true);
    b.state(HEATING);
    b.hold(200.0, 6_000);
    assert!(b.said().is_empty());
}

/// The trail only watches: these shots and pours send every command, and stop,
/// at the times recorded with the core as it was before the trail existed
/// (main at `7ff098c57`).
#[test]
fn the_trail_changes_no_command_and_no_stop() {
    let mut log = String::new();
    let mut lines = Vec::new();
    for (fw, mode) in [(141, 1), (143, 2), (310, 1), (405, 0)] {
        for (case, before_g, put_off_g, put_off_ms, after_g) in [
            ("lands", 312.4, 312.4, 300, 0.0),
            ("weight repeated", 187.6, 187.6, 4_800, 0.0),
            ("zero repeated", 187.6, 0.0, 2_100, -121.5),
            ("never lands", 187.6, 187.6, 12_000, 187.6),
        ] {
            let mut b = Bench::new(fw, mode);
            b.hold(before_g, 1_000);
            b.tare();
            b.hold(before_g, 3_000);
            b.state(HEATING);
            b.hold(before_g, 400);
            b.hold(put_off_g, put_off_ms);
            b.hold(after_g, 1_000);
            b.state(PREINFUSION);
            b.flow = Some(2.5);
            b.hold(after_g, 5_000);
            b.state(POURING);
            b.rise(after_g, after_g + 40.0, 20_000);
            b.hold(after_g + 40.0, 3_000);
            b.end();
            b.hold(after_g + 41.0, 8_000);
            b.state(HOT_WATER);
            b.flow = Some(2.5);
            b.hold(before_g, 2_000);
            b.rise(0.0, 30.0, 10_000);
            b.end();
            b.hold(30.0, 12_000);
            let _ = writeln!(log, "# {fw} mode {mode}: {case}");
            // The one command added since: an Ultra on V4.0.5 is asked its
            // auto-stop settings, on the reading after the connect queries.
            let asked = format!(
                "200 WriteScale {{ data: {:?} }}\n",
                de1_scale::bookoo::QUERY_AUTO_STOP
            );
            assert_eq!(b.log.matches(&asked).count(), usize::from(fw == 405));
            log += &b.log.replacen(&asked, "", 1);
            // Each tare sent has one end.
            let count = |part: &str| b.lines.iter().filter(|l| l.contains(part)).count();
            assert_eq!(
                count("Tare sent"),
                count("Tare landed") + count("Tare not seen landing") + count("replaces the one"),
                "{fw} {case}: {:#?}",
                b.lines
            );
            lines.append(&mut b.lines);
        }
    }
    assert!(!lines.is_empty());
    assert_recorded("scale-trail-commands.txt", &log);
}
