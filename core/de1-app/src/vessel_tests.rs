//! Vessels on the scales through the core (#669): recognition, measures,
//! ledgers, tares, lift-off, dose follow on net, and the one number the shot
//! path takes from them: with auto-tare off, an espresso's zero at its open
//! (review-750's design check and its pins).
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use std::time::Duration;

use de1_domain::{Container, ContainerShape, Contents, ScaleRole, Target, TargetMode, UsualScale};

use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
use crate::vessel::{LedgerEntry, MeasureView, StepMeasure, VesselSource};
use crate::*;

fn container(
    id: &str,
    empty_g: f32,
    shape: ContainerShape,
    usual_contents: Option<Contents>,
) -> Container {
    Container {
        id: id.to_owned(),
        name: id.trim_start_matches("container:").to_owned(),
        empty_g,
        shape,
        usual_scale: shape.default_usual_scale(),
        usual_contents,
        ..Container::default()
    }
}

fn glass() -> Container {
    container("container:glass", 180.0, ContainerShape::Glass, None)
}

fn jug() -> Container {
    container(
        "container:jug",
        226.0,
        ContainerShape::Jug,
        Some(Contents::Milk),
    )
}

/// A core with a Bookoo on the cup scale, auto-tare as given, a 36 g target,
/// and `library`.
fn core_with(library: Vec<Container>, auto_tare: bool) -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(auto_tare);
    core.set_test_profile_yield(Some(36.0));
    core.set_containers(library);
    core
}

/// Hold `g` on the cup scale at 10 Hz over `[from, to]`; every output.
fn hold(core: &mut CremaCore, g: f32, from: u64, to: u64) -> CoreOutput {
    let mut out = CoreOutput::default();
    for t in (from..=to).step_by(100) {
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
    out
}

fn vessel_changes(out: &CoreOutput) -> Vec<(Option<String>, VesselSource)> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::VesselChanged {
                container_id,
                source,
                ..
            } => Some((container_id.clone(), *source)),
            _ => None,
        })
        .collect()
}

fn last_measure(out: &CoreOutput) -> Option<MeasureView> {
    out.events.iter().rev().find_map(|e| match e {
        Event::MeasureChanged { measure } => Some(measure.clone()),
        _ => None,
    })
}

fn nets(out: &CoreOutput) -> Vec<Option<f32>> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::ScaleReading { net, .. } => Some(*net),
            _ => None,
        })
        .collect()
}

/// An empty scale, then `c` set on it: recognised.
fn place(core: &mut CremaCore, gross: f32, at: u64) -> CoreOutput {
    hold(core, 0.0, at, at + 1_200);
    hold(core, gross, at + 1_300, at + 2_700)
}

fn add(target_g: f32, contents: Contents) -> StepMeasure {
    StepMeasure {
        contents,
        target: Some(Target {
            mode: TargetMode::Add,
            g: target_g,
            on: de1_domain::DeviceRole::CupScale,
        }),
        vessel: None,
    }
}

#[test]
fn placement_recognises_one_match() {
    let mut core = core_with(vec![jug(), glass()], true);
    let out = place(&mut core, 226.3, 0);
    assert_eq!(
        vessel_changes(&out),
        [(Some("container:jug".into()), VesselSource::Recognised)]
    );
    let last = nets(&out).last().copied().flatten().unwrap();
    assert!((last - 0.3).abs() < 0.05, "net {last}");
    // The jug's usual contents name the measure with no step.
    assert_eq!(last_measure(&out).unwrap().contents, Some(Contents::Milk));
}

#[test]
fn ambiguous_prefers_step_vessel_then_most_recent() {
    let a = container("container:a", 300.0, ContainerShape::Mug, None);
    let b = container("container:b", 300.6, ContainerShape::Mug, None);
    // The most recently used first: b was picked last.
    let mut core = core_with(vec![a.clone(), b.clone()], true);
    core.pick_container(ScaleRole::Cup, Some("container:a"));
    core.on_tick(10);
    core.pick_container(ScaleRole::Cup, Some("container:b"));
    core.pick_container(ScaleRole::Cup, None);
    let out = place(&mut core, 300.3, 100);
    let found = out.events.iter().find_map(|e| match e {
        Event::VesselChanged {
            container_id,
            others,
            source: VesselSource::Recognised,
            ..
        } => Some((container_id.clone(), others.clone())),
        _ => None,
    });
    assert_eq!(
        found,
        Some((Some("container:b".into()), vec!["container:a".into()]))
    );
    // A step that names a vessel wins over the most recent.
    let mut core = core_with(vec![a, b], true);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(StepMeasure {
            vessel: Some("container:a".into()),
            ..add(100.0, Contents::Ice)
        }),
    );
    let out = place(&mut core, 300.3, 0);
    assert_eq!(vessel_changes(&out)[0].0.as_deref(), Some("container:a"));
}

#[test]
fn no_recognition_during_shot() {
    let mut core = core_with(vec![glass()], true);
    hold(&mut core, 0.0, 0, 1_200);
    core.on_notification(Source::De1State, &[2, 0], 1_250);
    core.on_notification(Source::De1State, &[4, 5], 1_300);
    let out = hold(&mut core, 180.2, 1_400, 3_000);
    assert!(
        vessel_changes(&out).is_empty(),
        "{:?}",
        vessel_changes(&out)
    );
}

/// The shot's auto-tare, seen landing, carries what was in the glass: the
/// ledger and the total keep it, and the shot's yield goes in as beverage.
#[test]
fn auto_tare_is_carried_in_ledger() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(60.0, Contents::Other("ice cream".into()))),
    );
    hold(&mut core, 241.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, None);
    core.on_notification(Source::De1State, &[2, 0], 4_250);
    core.on_notification(Source::De1State, &[4, 2], 4_300);
    // The shot-start tare goes out on a settled reading and lands at 0.
    let mut out = hold(&mut core, 241.0, 4_400, 5_000);
    out.events.extend(hold(&mut core, 0.0, 5_100, 6_500).events);
    let net = nets(&out).last().copied().flatten().unwrap();
    assert!(
        (net - 61.0).abs() < 0.3,
        "the glass still holds 61 g: {net}"
    );
    let m = last_measure(&out).expect("a measure");
    assert_eq!(m.contents, Some(Contents::Beverage));
    let total = m.vessel_total_g.expect("known");
    assert!((total - 61.0).abs() < 0.3, "carried 61 g, total {total}");
    assert_eq!(
        m.ledger
            .iter()
            .map(|e| (e.contents.clone(), e.grams.round()))
            .collect::<Vec<_>>(),
        [(Contents::Other("ice cream".into()), 61.0)]
    );
}

#[test]
fn add_step_reads_increment() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.set_step_measure(ScaleRole::Cup, Some(add(100.0, Contents::Ice)));
    hold(&mut core, 280.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, Some(add(150.0, Contents::Milk)));
    let out = hold(&mut core, 430.0, 4_300, 5_700);
    let m = last_measure(&out).unwrap();
    assert_eq!(m.contents, Some(Contents::Milk));
    assert!((m.step_g - 150.0).abs() < 0.3, "{m:?}");
    assert!((m.vessel_total_g.unwrap() - 250.0).abs() < 0.3);
    assert_eq!(
        m.ledger.len(),
        1,
        "the ice committed when the milk step began"
    );
}

#[test]
fn total_steps_keep_running_total() {
    let server = container("container:server", 320.0, ContainerShape::Server, None);
    let mut core = core_with(vec![server], true);
    place(&mut core, 320.0, 0);
    let total = |g| StepMeasure {
        contents: Contents::Water,
        target: Some(Target {
            mode: TargetMode::Total,
            g,
            on: de1_domain::DeviceRole::CupScale,
        }),
        vessel: None,
    };
    core.set_step_measure(ScaleRole::Cup, Some(total(45.0)));
    hold(&mut core, 365.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, Some(total(250.0)));
    let out = hold(&mut core, 570.0, 4_300, 5_700);
    let m = last_measure(&out).unwrap();
    assert!(
        (m.step_g - 250.0).abs() < 0.3,
        "a running total from the bloom's start: {m:?}"
    );
    assert!(
        m.ledger.is_empty(),
        "running totals aren't increments to commit"
    );
}

/// A tare from the scale's button (through `tare_scale`), seen landing,
/// carries what was in the jug.
#[test]
fn button_tare_is_carried() {
    let mut core = core_with(vec![jug()], true);
    place(&mut core, 226.0, 0);
    hold(&mut core, 426.0, 2_800, 4_200);
    core.tare_scale();
    let out = hold(&mut core, 0.0, 4_300, 5_700);
    // The scale reads 0; the net (what's in the jug) stays 200.
    let net = nets(&out).last().copied().flatten().unwrap();
    assert!((net - 200.0).abs() < 0.3, "net {net}");
    let more = hold(&mut core, 20.0, 5_800, 7_200);
    assert!((last_measure(&more).unwrap().vessel_total_g.unwrap() - 220.0).abs() < 0.3);
}

/// The scale zeroed by itself (no tare seen) under a tared jug: the step
/// measure stays right, and the total is unknown.
#[test]
fn unexplained_drop_marks_total_unknown() {
    let mut core = core_with(vec![jug()], true);
    place(&mut core, 226.0, 0);
    hold(&mut core, 326.0, 2_800, 4_200);
    core.tare_scale();
    hold(&mut core, 0.0, 4_300, 5_700);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(50.0, Contents::Other("cocoa".into()))),
    );
    hold(&mut core, 30.0, 5_800, 7_200);
    // The scale re-zeroes with nothing sent.
    hold(&mut core, 0.0, 7_300, 8_700);
    let out = hold(&mut core, 10.0, 8_800, 10_200);
    let m = last_measure(&out).unwrap();
    assert_eq!(m.vessel_total_g, None);
    assert!(
        (m.step_g - 40.0).abs() < 0.3,
        "the step stays relative: {m:?}"
    );
}

#[test]
fn lift_and_return_within_two_minutes() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    hold(&mut core, 216.0, 2_800, 4_200);
    hold(&mut core, 0.0, 4_300, 30_000);
    let out = hold(&mut core, 216.2, 30_100, 31_500);
    assert_eq!(
        vessel_changes(&out),
        [(Some("container:glass".into()), VesselSource::Returned)]
    );
    // Two minutes off clears it.
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    hold(&mut core, 0.0, 2_800, 3_000);
    let out = hold(&mut core, 0.0, 3_100, 125_000);
    assert_eq!(vessel_changes(&out), [(None, VesselSource::Cleared)]);
}

#[test]
fn different_vessel_switches() {
    let mut core = core_with(vec![glass(), jug()], true);
    place(&mut core, 180.0, 0);
    hold(&mut core, 0.0, 2_800, 4_200);
    let out = hold(&mut core, 226.1, 4_300, 5_700);
    assert_eq!(
        vessel_changes(&out),
        [(Some("container:jug".into()), VesselSource::Recognised)]
    );
}

#[test]
fn full_unmatched_vessel_asks() {
    let mut core = core_with(vec![jug()], true);
    hold(&mut core, 0.0, 0, 1_200);
    let out = hold(&mut core, 426.0, 1_300, 2_700);
    assert_eq!(vessel_changes(&out), [(None, VesselSource::Unrecognised)]);
}

#[test]
fn deleted_active_container_clears() {
    let mut core = core_with(vec![jug()], true);
    place(&mut core, 226.0, 0);
    let mut gone = jug();
    gone.deleted_at = Some(1);
    let out = core.set_containers(vec![gone]);
    assert_eq!(vessel_changes(&out), [(None, VesselSource::Cleared)]);
}

/// 200 g milk then 20 g cocoa in one jug: the ledger keeps them apart, so
/// steam from milk weight reads 200, not 220.
#[test]
fn chocolate_milk_ledger_keeps_milk_apart() {
    let mut core = core_with(vec![jug()], true);
    place(&mut core, 226.0, 0);
    core.set_step_measure(ScaleRole::Cup, Some(add(200.0, Contents::Milk)));
    hold(&mut core, 426.0, 2_800, 4_200);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(20.0, Contents::Other("cocoa".into()))),
    );
    let out = hold(&mut core, 446.0, 4_300, 5_700);
    let m = last_measure(&out).unwrap();
    let milk: f32 = m
        .ledger
        .iter()
        .filter(|e| e.contents == Contents::Milk)
        .map(|e: &LedgerEntry| e.grams)
        .sum();
    assert!((milk - 200.0).abs() < 0.3, "{m:?}");
    assert!((m.step_g - 20.0).abs() < 0.3);
    assert!((m.vessel_total_g.unwrap() - 220.0).abs() < 0.3);
}

// ── Dose scale ──────────────────────────────────────────────────────────────

fn dose_core() -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    core.set_desired_profile(
        Some(&de1_domain::blank_profile(
            &de1_domain::BrewDefaults::default(),
        )),
        &de1_domain::CupChanges::default(),
        Duration::ZERO,
    );
    assert_eq!(
        core.connect_dose_scale("BOOKOO_SC", &[]).as_deref(),
        Some("Bookoo")
    );
    core.set_containers(vec![container(
        "container:cup",
        42.6,
        ContainerShape::DoseCup,
        None,
    )]);
    core
}

fn dose_hold(core: &mut CremaCore, g: f32, from: u64, to: u64) -> CoreOutput {
    let mut out = CoreOutput::default();
    for t in (from..=to).step_by(100) {
        out.events.extend(
            core.on_notification(Source::DoseScaleWeight, &bookoo(g), t)
                .events,
        );
    }
    out
}

fn follow_dose(out: &CoreOutput) -> Option<f32> {
    out.events.iter().rev().find_map(|e| match e {
        Event::FollowDose { dose_g } => Some(*dose_g),
        _ => None,
    })
}

/// A recognised 42.6 g dosing cup with 18.1 g of beans captures 18.1 g,
/// untared; with no vessel the gross 60.7 g is out of range.
#[test]
fn dose_capture_through_recognised_cup() {
    let mut core = dose_core();
    dose_hold(&mut core, 0.0, 0, 1_200);
    dose_hold(&mut core, 42.6, 1_300, 2_700);
    let out = dose_hold(&mut core, 60.7, 2_800, 4_400);
    assert_eq!(follow_dose(&out), Some(18.1));
    let mut bare = dose_core();
    bare.set_containers(Vec::new());
    dose_hold(&mut bare, 0.0, 0, 1_200);
    let out = dose_hold(&mut bare, 60.7, 1_300, 3_000);
    assert_eq!(follow_dose(&out), None);
}

#[test]
fn dose_follow_paused_for_named_contents() {
    let mut core = dose_core();
    dose_hold(&mut core, 0.0, 0, 1_200);
    dose_hold(&mut core, 42.6, 1_300, 2_700);
    core.set_step_measure(
        ScaleRole::Dose,
        Some(StepMeasure {
            contents: Contents::Other("tea".into()),
            target: None,
            vessel: None,
        }),
    );
    let out = dose_hold(&mut core, 45.7, 2_800, 4_400);
    assert_eq!(follow_dose(&out), None, "tea isn't a dose");
}

// ── The espresso's zero with auto-tare off ──────────────────────────────────

/// Pour from `from` until a stop, the glass holding `base` grams before the
/// coffee, 2 g/s of coffee after 1 s; the coffee in the cup at the stop.
fn pour_until_stop(core: &mut CremaCore, base: f32, from: u64) -> Option<(StopReason, f32)> {
    for t in (from..from + 60_000).step_by(100) {
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        if let Some(r) = stop_reasons(&o).first() {
            return Some((*r, ((t - from) as f32 / 1000.0 - 1.0).max(0.0) * 2.0));
        }
        let coffee = ((t - from) as f32 / 1000.0 - 1.0).max(0.0) * 2.0;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(base + coffee), t + 1);
        if let Some(r) = stop_reasons(&o).first() {
            return Some((*r, coffee));
        }
    }
    None
}

/// The affogato: a 180 g glass and 61 g of ice cream, auto-tare off. The
/// zero is what's on the scale at the open, 241 g, so the weight stop counts
/// coffee only and stops near 36 g. With `empty_g` (180) as the zero, the ice
/// cream would read as coffee and stop it early (the mutation check).
#[test]
fn virtual_zero_with_auto_tare_off_is_gross_at_start() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(60.0, Contents::Other("ice cream".into()))),
    );
    hold(&mut core, 241.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 5], 4_500);
    assert_eq!(
        core.weight_stop_blocked_by(),
        None,
        "the vessel zero, not the refusal"
    );
    assert!(
        (core.saw_zero_offset_g - 241.0).abs() < 0.05,
        "zero {}",
        core.saw_zero_offset_g
    );
    let (reason, coffee) = pour_until_stop(&mut core, 241.0, 4_600).expect("a stop");
    assert_eq!(reason, StopReason::Weight);
    assert!(
        (30.0..=36.5).contains(&coffee),
        "stopped at {coffee} g of coffee"
    );
}

/// Review-943 must-fix 1: the vessel zero needs a current reading. After a
/// gap in the readings (a Bookoo quiet 0.9 s before the open, or a Half
/// Decent Scale asleep overnight with the glass on), the window from before
/// it says nothing about what went on in the gap: ice cream set down then
/// can't read as coffee. The zero refuses, as with no vessel, and the stop
/// can only be late.
#[test]
fn a_gap_before_the_open_takes_no_vessel_zero() {
    for gap in [900, 8 * 3_600 * 1_000] {
        let mut core = core_with(vec![glass()], false);
        place(&mut core, 180.0, 0);
        hold(&mut core, 180.0, 2_800, 3_600);
        let open = 3_600 + gap;
        core.on_notification(Source::De1State, &[2, 0], open - 50);
        core.on_notification(Source::De1State, &[4, 2], open);
        assert_eq!(
            core.weight_stop_blocked_by(),
            Some("scale-not-tared"),
            "gap {gap} ms: zero {}",
            core.saw_zero_offset_g
        );
        assert_eq!(core.saw_zero_offset_g, 0.0, "gap {gap} ms");
        hold(&mut core, 241.0, open + 100, open + 300);
        core.on_notification(Source::De1State, &[4, 5], open + 350);
        let stop = pour_until_stop(&mut core, 241.0, open + 400);
        assert!(
            !matches!(stop, Some((StopReason::Weight, c)) if c < 30.0),
            "gap {gap} ms: {stop:?}"
        );
    }
}

/// Review-943 P1: a load on the first reading after the vessel zero is a
/// step in preheat, judged from the zero, not the shot's first baseline:
/// the preheat settle moves the zero onto it and the stop counts coffee.
#[test]
fn a_load_on_the_first_reading_after_the_vessel_zero_is_a_step() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 180.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 2], 4_500);
    assert_eq!(core.weight_stop_blocked_by(), None, "the vessel zero");
    assert!((core.saw_zero_offset_g - 180.0).abs() < 0.05);
    hold(&mut core, 241.0, 4_600, 6_000);
    core.on_notification(Source::De1State, &[4, 5], 6_050);
    let (reason, coffee) = pour_until_stop(&mut core, 241.0, 6_100).expect("a stop");
    assert_eq!(reason, StopReason::Weight);
    assert!(
        (30.0..=36.5).contains(&coffee),
        "stopped at {coffee} g of coffee"
    );
}

/// Without a vessel (or with one whose contents aren't all measured), a load
/// at the open keeps today's refusal.
#[test]
fn the_vessel_zero_needs_a_known_matching_steady_vessel() {
    // No vessel: refused as today.
    let mut core = core_with(Vec::new(), false);
    hold(&mut core, 0.0, 0, 1_200);
    hold(&mut core, 241.0, 1_300, 3_000);
    core.on_notification(Source::De1State, &[2, 0], 3_050);
    core.on_notification(Source::De1State, &[4, 5], 3_100);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
    // A spoon (10 g nothing measured) on top of the glass: refused.
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 190.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 5], 4_500);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
    // Not steady at the open (the last second moves): refused.
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    for (i, t) in (2_800..=3_600).step_by(100).enumerate() {
        core.on_notification(
            Source::ScaleWeight,
            &bookoo(180.0 + if i % 2 == 0 { 0.0 } else { 0.5 }),
            t,
        );
    }
    core.on_notification(Source::De1State, &[2, 0], 3_650);
    core.on_notification(Source::De1State, &[4, 5], 3_700);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
}

/// Review-750 pin 1: a session that opens before the scale's first reading
/// never takes the vessel zero on that first reading, even matching.
#[test]
fn the_pending_first_reading_never_takes_the_vessel_zero() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    // The link drops and comes back; the session opens with no reading yet.
    core.disconnect_scale();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_containers(vec![glass()]);
    core.pick_container(ScaleRole::Cup, Some("container:glass"));
    core.on_notification(Source::De1State, &[2, 0], 3_000);
    core.on_notification(Source::De1State, &[4, 5], 3_050);
    core.on_notification(Source::ScaleWeight, &bookoo(180.0), 3_100);
    assert_eq!(core.saw_zero_offset_g, 0.0);
    assert!(core.weight_stop_blocked_by().is_some());
}

/// Review-750 pin 2: the steady window counts only readings since the
/// vessel went active: a just-recognised vessel has none yet.
#[test]
fn the_steady_window_never_reaches_back_across_a_recognition() {
    let mut core = core_with(vec![glass()], false);
    hold(&mut core, 0.0, 0, 1_200);
    // Steady at 180 long enough to recognise, then the shot opens at once.
    hold(&mut core, 180.0, 1_300, 2_500);
    assert!(core.vessel_cup.active_id().is_some());
    core.on_notification(Source::De1State, &[2, 0], 2_510);
    core.on_notification(Source::De1State, &[4, 5], 2_520);
    assert_eq!(
        core.weight_stop_blocked_by(),
        Some("scale-not-tared"),
        "no readings since it went active"
    );
}

/// Review-750 pin 3: after the vessel zero, a tare from the scale's button in
/// preheat drops the raw reading by the zero; the settle brings the offset to
/// 0 (net = raw), never counting the glass twice.
#[test]
fn a_button_tare_after_the_vessel_zero_moves_the_zero_to_the_scales() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 180.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    // Preheat (final heating): no flow yet.
    core.on_notification(Source::De1State, &[4, 2], 4_500);
    assert!((core.saw_zero_offset_g - 180.0).abs() < 0.05);
    // Preheat goes on with the glass at rest (the gate's baseline: net 0).
    hold(&mut core, 180.0, 4_600, 5_500);
    // The scale tares itself: raw 0 from here, held still.
    hold(&mut core, 0.0, 5_600, 8_000);
    core.on_notification(Source::De1State, &[4, 5], 8_050);
    assert!(
        core.saw_zero_offset_g.abs() < 0.05,
        "offset {}",
        core.saw_zero_offset_g
    );
    let (reason, coffee) = pour_until_stop(&mut core, 0.0, 8_100).expect("a stop");
    assert_eq!(reason, StopReason::Weight);
    assert!((30.0..=36.5).contains(&coffee), "stopped at {coffee} g");
}

/// Review-750 pin 4: a scale reconnecting mid-flow with the vessel zero in
/// force still refuses weight (#705).
#[test]
fn a_reconnect_mid_flow_with_the_vessel_zero_still_refuses() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 180.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 5], 4_500);
    for t in (4_600..12_000).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        let coffee = ((t - 4_600) as f32 / 1000.0 - 1.0).max(0.0) * 2.0;
        core.on_notification(Source::ScaleWeight, &bookoo(180.0 + coffee), t + 1);
    }
    core.disconnect_scale();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::De1ShotSample, &sample(1_500), 12_100);
    core.on_notification(Source::ScaleWeight, &bookoo(194.0), 12_101);
    assert!(
        core.weight_stop_blocked_by().is_some(),
        "#705 refuses weight"
    );
}

/// Review-750 pin 5: hot water with auto-tare off takes no vessel zero.
#[test]
fn hot_water_takes_no_vessel_zero() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 180.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[5, 0], 4_500);
    assert_eq!(core.saw_zero_offset_g, 0.0);
}

/// Review-750 pin 6: on a noisy window the zero is its maximum, so noise
/// errs late; the mean (or the last reading) would stop early.
#[test]
fn the_vessel_zero_is_the_steady_windows_maximum() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    for (i, t) in (2_800..=4_400).step_by(100).enumerate() {
        let g = 180.0 + [0.0, 0.2, 0.1, 0.0, 0.2][i % 5];
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 5], 4_500);
    assert!(
        (core.saw_zero_offset_g - 180.2).abs() < 0.01,
        "zero {}",
        core.saw_zero_offset_g
    );
}

#[test]
fn the_net_rides_on_each_cup_reading_while_a_vessel_is_on() {
    let mut core = core_with(vec![glass()], true);
    let out = hold(&mut core, 0.0, 0, 500);
    assert!(nets(&out).iter().all(Option::is_none));
    place(&mut core, 180.0, 600);
    let out = hold(&mut core, 216.0, 3_400, 3_800);
    assert!(
        nets(&out)
            .iter()
            .all(|n| n.is_some_and(|g| (g - 36.0).abs() < 0.05))
    );
    let _ = UsualScale::Any;
}

/// The ledger's entries, rounded to the gram.
fn ledger_g(m: &MeasureView) -> Vec<(Contents, f32)> {
    m.ledger
        .iter()
        .map(|e| (e.contents.clone(), e.grams.round()))
        .collect()
}

/// After the pour: the DE1 goes idle at `idle_at`, the drips take the cup
/// scale to `settled` raw, and the settle completes the shot (quiet, or its
/// backstop).
/// Every output from the idle on.
fn finish_shot(core: &mut CremaCore, settled: f32, idle_at: u64) -> CoreOutput {
    let mut out = core.on_notification(Source::De1State, &[2, 0], idle_at);
    out.events
        .extend(hold(core, settled, idle_at + 100, idle_at + 1_500).events);
    out.events.extend(core.on_tick(idle_at + 5_000).events);
    assert_eq!(
        out.events
            .iter()
            .filter(|e| matches!(e, Event::ShotCompleted { .. }))
            .count(),
        1,
        "the settle completes the shot"
    );
    out
}

/// Review-cw2 must-fix probe 1: auto-tare on, 61 g of ice cream carried by
/// the shot's tare, the pump stopping at 35 g and the drip settling at 36 g.
/// The shot goes into the ledger once, as the settled 36 g: the session's
/// close doesn't commit it, `ShotCompleted` does.
#[test]
fn the_shot_commits_once_with_its_drip() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(60.0, Contents::Other("ice cream".into()))),
    );
    hold(&mut core, 241.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, None);
    core.on_notification(Source::De1State, &[2, 0], 4_250);
    core.on_notification(Source::De1State, &[4, 2], 4_300);
    hold(&mut core, 241.0, 4_400, 5_000);
    hold(&mut core, 0.0, 5_100, 6_500);
    core.on_notification(Source::De1State, &[4, 5], 6_550);
    for (i, t) in (6_600..=17_000).step_by(100).enumerate() {
        let g = (i as f32 * 0.35).min(35.0);
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    let idle = core.on_notification(Source::De1State, &[2, 0], 17_100);
    assert!(
        last_measure(&idle).is_none_or(|m| m.ledger.len() == 1),
        "the session's close commits nothing: {:?}",
        last_measure(&idle)
    );
    let out = finish_shot(&mut core, 36.0, 17_200);
    let m = last_measure(&out).expect("a measure");
    assert_eq!(
        ledger_g(&m),
        [
            (Contents::Other("ice cream".into()), 61.0),
            (Contents::Beverage, 36.0)
        ]
    );
    // And it stays that way: the next readings commit nothing more.
    let later = hold(&mut core, 36.0, 22_300, 24_000);
    if let Some(m) = last_measure(&later) {
        assert_eq!(m.ledger.len(), 2, "{:?}", m.ledger);
    }
}

/// Review-cw2 must-fix probe 2: auto-tare off with a 10 g spoon nothing
/// measured, so the shot's weight is refused and `final_weight` is the gross
/// reading. The ledger takes the coffee the vessel's measure read (35 g),
/// once, never the gross 225 g.
#[test]
fn a_refused_shot_commits_the_vessel_measure_not_the_gross() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 190.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 5], 4_500);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
    for (i, t) in (4_600..=15_000).step_by(100).enumerate() {
        let g = 190.0 + (i as f32 * 0.35).min(34.7);
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    let out = finish_shot(&mut core, 225.0, 15_100);
    let m = last_measure(&out).expect("a measure");
    assert_eq!(ledger_g(&m), [(Contents::Beverage, 35.0)]);
}

/// Probe 1's shot up to the idle: the glass with 61 g of ice cream carried
/// by the shot's tare, the pump stopping at 35 g raw; the DE1 idle at 17.1 s.
fn shot_to_idle_at_35g() -> CremaCore {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(60.0, Contents::Other("ice cream".into()))),
    );
    hold(&mut core, 241.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, None);
    core.on_notification(Source::De1State, &[2, 0], 4_250);
    core.on_notification(Source::De1State, &[4, 2], 4_300);
    hold(&mut core, 241.0, 4_400, 5_000);
    hold(&mut core, 0.0, 5_100, 6_500);
    core.on_notification(Source::De1State, &[4, 5], 6_550);
    for (i, t) in (6_600..=17_000).step_by(100).enumerate() {
        let g = (i as f32 * 0.35).min(35.0);
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 17_100);
    core
}

/// The Beverage entries of the cup vessel's ledger, as the next measure
/// view after `out` reports them.
fn beverages(m: &MeasureView) -> Vec<f32> {
    m.ledger
        .iter()
        .filter(|e| e.contents == Contents::Beverage)
        .map(|e| e.grams)
        .collect()
}

/// The last drip is real, but a single knock immediately before lift-off
/// is not coffee. Both the ledger and the return reference must survive it.
fn shot_with_optional_knock(knock: bool) {
    let mut core = shot_to_idle_at_35g();
    hold(&mut core, 35.5, 17_200, 17_500);
    if knock {
        hold(&mut core, 95.5, 17_600, 17_600);
    } else {
        hold(&mut core, 35.5, 17_600, 17_600);
    }
    let mut out = hold(&mut core, -241.0, 17_700, 19_000);
    out.events.extend(core.on_tick(22_000).events);
    assert_eq!(
        out.events
            .iter()
            .filter(|e| matches!(e, Event::ShotCompleted { .. }))
            .count(),
        1
    );
    let back = hold(&mut core, 35.5, 23_000, 25_000);
    assert_eq!(
        vessel_changes(&back),
        [(Some("container:glass".into()), VesselSource::Returned)]
    );
    let measure = last_measure(&back).expect("the returned cup's measure");
    assert_eq!(beverages(&measure), [35.5]);
    assert_eq!(measure.ledger.len(), 2, "the carried contents and coffee");
}

#[test]
fn a_knock_before_shot_completion_does_not_lose_the_returned_cup() {
    shot_with_optional_knock(true);
}

#[test]
fn a_normal_shot_keeps_its_beverage_and_returned_cup() {
    shot_with_optional_knock(false);
}

/// Review-cw2 re-check probe: the cup lifted during the drip settle. The
/// readings with it off say nothing about the shot: the ledger keeps what
/// the measure read on the scale, once, and shows it when the cup is back.
#[test]
fn a_cup_lifted_in_the_drip_settle_keeps_the_shot() {
    // Lifted 200 ms after the idle, one drip reading at 35.5 g first.
    let mut core = shot_to_idle_at_35g();
    let mut out = hold(&mut core, 35.5, 17_200, 17_200);
    out.events
        .extend(hold(&mut core, -241.0, 17_300, 19_000).events);
    out.events.extend(core.on_tick(22_000).events);
    assert_eq!(
        out.events
            .iter()
            .filter(|e| matches!(e, Event::ShotCompleted { .. }))
            .count(),
        1
    );
    let back = hold(&mut core, 35.5, 23_000, 25_000);
    assert_eq!(
        vessel_changes(&back),
        [(Some("container:glass".into()), VesselSource::Returned)]
    );
    let m = last_measure(&back).expect("a measure when it's back");
    let b = beverages(&m);
    assert_eq!(b.len(), 1, "{:?}", m.ledger);
    assert!((b[0] - 35.5).abs() < 0.2, "the shot: {b:?}");
    // Lifted at once on the idle: the 35 g it read before.
    let mut core = shot_to_idle_at_35g();
    hold(&mut core, -241.0, 17_200, 19_000);
    core.on_tick(22_000);
    let back = hold(&mut core, 35.0, 23_000, 25_000);
    let m = last_measure(&back).expect("a measure when it's back");
    let b = beverages(&m);
    assert_eq!(b.len(), 1, "{:?}", m.ledger);
    assert!((b[0] - 35.0).abs() < 0.2, "the shot: {b:?}");
}

/// The glass recognised, lifted (two seconds off), and put back at
/// `back_at`: still marked off the scale, as a return needs a steady second.
fn glass_lifted_and_back(auto_tare: bool, back_at: u64) -> CremaCore {
    let mut core = core_with(vec![glass()], auto_tare);
    place(&mut core, 180.0, 0);
    hold(&mut core, 0.0, 2_800, back_at - 100);
    hold(&mut core, 180.0, back_at, back_at + 300);
    core
}

/// Pour `coffee` grams onto `base` raw from `from`, 0.35 g a reading at 10 Hz.
fn pour_onto(core: &mut CremaCore, base: f32, coffee: f32, from: u64) -> u64 {
    let n = (coffee / 0.35).ceil() as u64;
    for i in 0..=n {
        let g = base + (i as f32 * 0.35).min(coffee);
        core.on_notification(Source::ScaleWeight, &bookoo(g), from + i * 100);
    }
    from + n * 100
}

/// #925 item 0 (review-cw2 round 3): a vessel still marked off the scale
/// when a shot opens (put back under half a second before) is read through
/// the shot: the ledger gets the coffee, and the cup comes back as itself.
/// Steady at its gross in preheat, it's back before the tare (review-943).
#[test]
fn a_vessel_put_back_just_before_the_open_reads_the_shot() {
    // Auto-tare on: the glass is seen back in preheat, before the tare.
    let mut core = glass_lifted_and_back(true, 5_000);
    core.on_notification(Source::De1State, &[2, 0], 5_350);
    core.on_notification(Source::De1State, &[4, 2], 5_400);
    let mut back = hold(&mut core, 180.0, 5_500, 6_000);
    back.events
        .extend(hold(&mut core, 0.0, 6_100, 6_500).events);
    core.on_notification(Source::De1State, &[4, 5], 6_550);
    let end = pour_onto(&mut core, 0.0, 35.0, 6_600);
    back.events
        .extend(finish_shot(&mut core, 35.0, end + 100).events);
    back.events
        .extend(hold(&mut core, 35.0, end + 6_000, end + 8_000).events);
    assert!(
        vessel_changes(&back).contains(&(Some("container:glass".into()), VesselSource::Returned)),
        "{:?}",
        vessel_changes(&back)
    );
    let m = last_measure(&back).expect("a measure");
    assert_eq!(ledger_g(&m), [(Contents::Beverage, 35.0)]);

    // Auto-tare off: the vessel zero refuses (it's marked off), today's
    // refusal stands, and the ledger still reads the coffee.
    let mut core = glass_lifted_and_back(false, 5_000);
    core.on_notification(Source::De1State, &[2, 0], 5_350);
    core.on_notification(Source::De1State, &[4, 5], 5_400);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
    let end = pour_onto(&mut core, 180.0, 35.0, 5_500);
    let mut back = finish_shot(&mut core, 215.0, end + 100);
    back.events
        .extend(hold(&mut core, 215.0, end + 6_000, end + 8_000).events);
    let m = last_measure(&back).expect("a measure");
    assert_eq!(ledger_g(&m), [(Contents::Beverage, 35.0)]);
}

/// Review-943 must-fix 2: the glass lifted before the open and put back in
/// preheat. The shot's measure counts from the return, not from the empty
/// scale: it reads the coffee, the ledger gets the coffee once, and the
/// glass is back before the flow.
#[test]
fn a_vessel_put_back_in_preheat_reads_the_coffee() {
    for auto_tare in [true, false] {
        let mut core = core_with(vec![glass()], auto_tare);
        place(&mut core, 180.0, 0);
        hold(&mut core, 0.0, 2_800, 4_400);
        core.on_notification(Source::De1State, &[2, 0], 4_450);
        core.on_notification(Source::De1State, &[4, 2], 4_500);
        let mut preheat = hold(&mut core, 0.0, 4_550, 4_700);
        preheat
            .events
            .extend(hold(&mut core, 180.0, 4_800, 6_400).events);
        assert!(
            vessel_changes(&preheat)
                .contains(&(Some("container:glass".into()), VesselSource::Returned)),
            "auto-tare {auto_tare}: back in preheat, {:?}",
            vessel_changes(&preheat)
        );
        core.on_notification(Source::De1State, &[4, 5], 6_450);
        let mut shot = CoreOutput::default();
        let end = 6_500 + (35.0_f32 / 0.35).ceil() as u64 * 100;
        for i in 0..=(end - 6_500) / 100 {
            let g = 180.0 + (i as f32 * 0.35).min(35.0);
            shot.events.extend(
                core.on_notification(Source::ScaleWeight, &bookoo(g), 6_500 + i * 100)
                    .events,
            );
        }
        shot.events
            .extend(finish_shot(&mut core, 215.0, end + 100).events);
        let most = shot
            .events
            .iter()
            .filter_map(|e| match e {
                Event::MeasureChanged { measure } => Some(measure.step_g),
                _ => None,
            })
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            most <= 36.0,
            "auto-tare {auto_tare}: the measure read {most} g"
        );
        shot.events
            .extend(hold(&mut core, 215.0, end + 6_000, end + 8_000).events);
        let m = last_measure(&shot).expect("a measure");
        assert_eq!(
            ledger_g(&m),
            [(Contents::Beverage, 35.0)],
            "auto-tare {auto_tare}"
        );
        assert!(
            !vessel_changes(&shot)
                .iter()
                .any(|(_, s)| *s == VesselSource::Unrecognised),
            "auto-tare {auto_tare}: {:?}",
            vessel_changes(&shot)
        );
    }
}

/// The cup lifted mid-shot, well before the idle, and put back after the
/// shot: the ledger takes the most the shot read, and the cup returns.
#[test]
fn a_cup_lifted_mid_shot_keeps_what_it_read() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.on_notification(Source::De1State, &[2, 0], 2_800);
    core.on_notification(Source::De1State, &[4, 2], 2_850);
    hold(&mut core, 180.0, 2_900, 3_500);
    hold(&mut core, 0.0, 3_600, 4_500);
    core.on_notification(Source::De1State, &[4, 5], 4_550);
    let end = pour_onto(&mut core, 0.0, 30.0, 4_600);
    // Off the scale (a tared glass reads its own weight below zero) for
    // two seconds before the idle and through the settle.
    hold(&mut core, -180.0, end + 100, end + 2_000);
    let mut out = finish_shot(&mut core, -180.0, end + 2_100);
    out.events
        .extend(hold(&mut core, 30.0, end + 9_000, end + 11_000).events);
    assert!(
        vessel_changes(&out).contains(&(Some("container:glass".into()), VesselSource::Returned)),
        "{:?}",
        vessel_changes(&out)
    );
    let m = last_measure(&out).expect("a measure");
    assert_eq!(ledger_g(&m), [(Contents::Beverage, 30.0)]);
}

/// #925 item a: a tare from the dose scale's own button that the core
/// doesn't see (a Bookoo reports none) reads like the cup lifting. Dose
/// follow reads the raw weight while it's marked off, so the beans still
/// capture.
#[test]
fn dose_follow_reads_raw_after_an_unseen_button_tare() {
    let mut core = dose_core();
    dose_hold(&mut core, 0.0, 0, 1_200);
    dose_hold(&mut core, 42.6, 1_300, 2_700);
    // The scale's own button zeroes it with the cup on.
    dose_hold(&mut core, 0.0, 2_800, 4_000);
    let out = dose_hold(&mut core, 18.1, 4_100, 5_700);
    assert_eq!(follow_dose(&out), Some(18.1));
    let net = out.events.iter().rev().find_map(|e| match e {
        Event::DoseScaleReading { net, .. } => Some(*net),
        _ => None,
    });
    assert_eq!(net, Some(None), "no net while the cup reads as off");
}

/// #925 item b: a dose-scale disconnect clears its vessel and says so; a
/// role swap clears both, which the shell reads with `active_vessel`.
#[test]
fn disconnect_and_swap_clear_the_vessels() {
    let mut core = dose_core();
    dose_hold(&mut core, 0.0, 0, 1_200);
    dose_hold(&mut core, 42.6, 1_300, 2_700);
    assert_eq!(
        core.active_vessel(ScaleRole::Dose).as_deref(),
        Some("container:cup")
    );
    let out = core.disconnect_dose_scale();
    assert_eq!(vessel_changes(&out), [(None, VesselSource::Cleared)]);
    assert_eq!(core.active_vessel(ScaleRole::Dose), None);

    let mut core = core_with(vec![glass()], true);
    core.connect_dose_scale("BOOKOO_SC", &[]);
    core.set_containers(vec![
        glass(),
        container("container:cup", 42.6, ContainerShape::DoseCup, None),
    ]);
    place(&mut core, 180.0, 0);
    dose_hold(&mut core, 0.0, 3_000, 4_200);
    dose_hold(&mut core, 42.6, 4_300, 5_700);
    assert!(core.active_vessel(ScaleRole::Cup).is_some());
    assert!(core.active_vessel(ScaleRole::Dose).is_some());
    assert!(core.swap_scale_roles());
    assert_eq!(core.active_vessel(ScaleRole::Cup), None);
    assert_eq!(core.active_vessel(ScaleRole::Dose), None);
}

/// #925 item b: a cleared vessel forgets its last view, so the next one's
/// first measure is reported even when it reads the same.
#[test]
fn a_cleared_vessel_reports_the_next_measure() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.pick_container(ScaleRole::Cup, None);
    core.pick_container(ScaleRole::Cup, Some("container:glass"));
    let out = hold(&mut core, 180.0, 2_800, 2_800);
    assert!(last_measure(&out).is_some(), "the new vessel's measure");
}

/// #925 item c: a 2 Hz scale gets a steady window (five readings over two
/// seconds), so its vessels are recognised; three readings spanning a
/// second aren't steady yet (review-943).
#[test]
fn a_two_hertz_scale_recognises() {
    let mut core = core_with(vec![glass()], true);
    for t in (0..=3_000).step_by(500) {
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), t);
    }
    let mut out = CoreOutput::default();
    for t in (3_500..=7_000).step_by(500) {
        out.events.extend(
            core.on_notification(Source::ScaleWeight, &bookoo(180.0), t)
                .events,
        );
        if t == 5_000 {
            assert_eq!(vessel_changes(&out), [], "four readings aren't steady");
        }
    }
    assert_eq!(
        vessel_changes(&out),
        [(Some("container:glass".into()), VesselSource::Recognised)]
    );
}

/// #925: a tared vessel lifted, and another set on the scale: it's matched
/// on its gross (the scale still zeroed with the old vessel on), and its
/// net starts at 0.
#[test]
fn a_switch_after_a_tare_matches_the_gross() {
    let mut core = core_with(vec![glass(), jug()], true);
    place(&mut core, 180.0, 0);
    core.tare_scale();
    hold(&mut core, 0.0, 2_800, 4_000);
    // The glass off: the tared scale reads its weight below zero.
    hold(&mut core, -180.0, 4_100, 5_500);
    // The jug on: 226 g on a scale zeroed at 180.
    let out = hold(&mut core, 46.0, 5_600, 7_000);
    assert_eq!(
        vessel_changes(&out),
        [(Some("container:jug".into()), VesselSource::Recognised)]
    );
    let net = nets(&out).last().copied().flatten().expect("a net");
    assert!(net.abs() < 0.3, "the empty jug nets 0: {net}");
}

/// #925: two Add steps in a row with the same contents and target each
/// count from when they became current.
#[test]
fn identical_add_steps_each_count_from_their_start() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    core.set_step_measure(ScaleRole::Cup, Some(add(50.0, Contents::Water)));
    hold(&mut core, 230.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, Some(add(50.0, Contents::Water)));
    let out = hold(&mut core, 260.0, 4_300, 5_700);
    let m = last_measure(&out).unwrap();
    assert!((m.step_g - 30.0).abs() < 0.3, "the second pour: {m:?}");
    assert_eq!(ledger_g(&m), [(Contents::Water, 50.0)]);
}

/// #925: a chain of Total steps commits its running total once, when the
/// chain ends (the pour-over's water reaches the ledger).
#[test]
fn a_total_chain_commits_once_when_it_ends() {
    let server = container("container:server", 320.0, ContainerShape::Server, None);
    let mut core = core_with(vec![server], true);
    place(&mut core, 320.0, 0);
    let total = |g| StepMeasure {
        contents: Contents::Water,
        target: Some(Target {
            mode: TargetMode::Total,
            g,
            on: de1_domain::DeviceRole::CupScale,
        }),
        vessel: None,
    };
    core.set_step_measure(ScaleRole::Cup, Some(total(45.0)));
    hold(&mut core, 365.0, 2_800, 4_200);
    core.set_step_measure(ScaleRole::Cup, Some(total(250.0)));
    hold(&mut core, 570.0, 4_300, 5_700);
    core.set_step_measure(ScaleRole::Cup, None);
    let out = hold(&mut core, 570.0, 5_800, 6_000);
    let m = last_measure(&out).unwrap();
    assert_eq!(ledger_g(&m), [(Contents::Water, 250.0)]);
}

/// #670: a lifted cup's reading carries no net, tared or not, and the
/// measure says what a tare zeroed, so the shells draw both without guessing.
#[test]
fn a_lifted_cup_reads_no_net_and_a_tare_is_said() {
    let mut core = core_with(vec![glass()], true);
    let placed = place(&mut core, 180.0, 0);
    assert_eq!(last_measure(&placed).unwrap().scale_zero_g, 0.0);
    let filled = hold(&mut core, 280.0, 2_800, 4_200);
    assert_eq!(last_measure(&filled).unwrap().scale_zero_g, 0.0);
    let _ = core.tare_scale();
    let tared = hold(&mut core, 0.0, 4_300, 5_700);
    let m = last_measure(&tared).expect("the tare is reported");
    assert!((m.scale_zero_g - 280.0).abs() < 0.2, "{m:?}");
    assert!((m.vessel_total_g.unwrap() - 100.0).abs() < 0.2, "{m:?}");
    let lifted = hold(&mut core, -280.0, 5_800, 7_200);
    assert!(nets(&lifted).iter().all(Option::is_none), "{lifted:?}");
    let back = hold(&mut core, 0.0, 7_300, 8_700);
    assert!((nets(&back).last().unwrap().unwrap() - 100.0).abs() < 0.2);
}

// ── Two vessels, and the last #925 leftovers (#670) ─────────────────────────

fn steamed_milk() -> Contents {
    Contents::Other("steamed milk".into())
}

/// The shot's glass (61 g of ice cream, 36 g of coffee, its tare still the
/// scale's zero) lifted off a core that also knows the jug: the scale reads
/// the empty pan, -241 g, at 26 s.
fn glass_off_after_its_shot() -> CremaCore {
    let mut core = shot_to_idle_at_35g();
    core.set_containers(vec![glass(), jug()]);
    finish_shot(&mut core, 36.0, 17_200);
    hold(&mut core, 36.0, 22_300, 23_900);
    hold(&mut core, -241.0, 24_000, 26_000);
    core
}

/// The spec's cortado: the glass comes off with the shot in it, the jug gets
/// its milk, and the glass is the same glass when it's back. Each keeps its
/// own ledger, each step counts in its own vessel, and the shot's tare,
/// which zeroed the glass, never shows as the jug's.
#[test]
fn two_vessels_keep_their_own_ledgers() {
    let mut core = glass_off_after_its_shot();
    // The milk step begins with nothing on the scale.
    core.set_step_measure(ScaleRole::Cup, Some(add(100.0, Contents::Milk)));
    let on = hold(&mut core, 226.0 - 241.0, 26_100, 27_500);
    assert_eq!(
        vessel_changes(&on),
        [(Some("container:jug".into()), VesselSource::Recognised)]
    );
    let m = last_measure(&on).expect("the jug's measure");
    assert!(m.step_g.abs() < 0.2 && m.ledger.is_empty(), "{m:?}");
    assert_eq!(m.scale_zero_g, 0.0, "the tare was the glass's");
    let milk = hold(&mut core, 326.0 - 241.0, 27_600, 29_000);
    let m = last_measure(&milk).unwrap();
    assert!((m.step_g - 100.0).abs() < 0.2, "{m:?}");

    // Off to steam; the glass goes back on for the pour.
    hold(&mut core, -241.0, 29_100, 60_000);
    core.set_step_measure(ScaleRole::Cup, Some(add(60.0, steamed_milk())));
    let back = hold(&mut core, 36.0, 60_100, 61_500);
    assert_eq!(
        vessel_changes(&back),
        [(Some("container:glass".into()), VesselSource::Returned)]
    );
    let m = last_measure(&back).expect("the glass's measure");
    let glass_holds = [
        (Contents::Other("ice cream".into()), 61.0),
        (Contents::Beverage, 36.0),
    ];
    assert_eq!(ledger_g(&m), glass_holds);
    assert!(m.step_g.abs() < 0.2, "the pour starts at 0: {m:?}");
    assert!(
        (m.scale_zero_g - 241.0).abs() < 0.2,
        "its own tare still stands: {m:?}"
    );
    let poured = hold(&mut core, 96.0, 61_600, 63_000);
    let m = last_measure(&poured).unwrap();
    assert!((m.step_g - 60.0).abs() < 0.2, "{m:?}");
    assert!((m.vessel_total_g.unwrap() - 157.0).abs() < 0.3, "{m:?}");

    // And the jug is still the jug.
    core.set_step_measure(ScaleRole::Cup, None);
    hold(&mut core, -241.0, 63_100, 65_000);
    let jug_back = hold(&mut core, 326.0 - 241.0, 65_100, 66_500);
    assert_eq!(
        vessel_changes(&jug_back),
        [(Some("container:jug".into()), VesselSource::Returned)]
    );
    assert_eq!(
        ledger_g(&last_measure(&jug_back).unwrap()),
        [(Contents::Milk, 100.0)]
    );
}

/// A tare with the jug on isn't the glass's: back on, the glass reads its
/// own net, and its measure says nothing of it was zeroed.
#[test]
fn a_tare_with_the_other_vessel_on_is_not_this_ones() {
    let mut core = glass_off_after_its_shot();
    hold(&mut core, -15.0, 26_100, 27_500);
    core.tare_scale();
    hold(&mut core, 0.0, 27_600, 29_000);
    hold(&mut core, -226.0, 29_100, 31_000);
    let back = hold(&mut core, 277.0 - 226.0, 31_100, 32_500);
    assert_eq!(
        vessel_changes(&back),
        [(Some("container:glass".into()), VesselSource::Returned)]
    );
    assert!((nets(&back).last().unwrap().unwrap() - 97.0).abs() < 0.2);
    assert_eq!(last_measure(&back).unwrap().scale_zero_g, 0.0);
}

/// The lifted vessel waits its two minutes from its own lift, and goes with
/// its container.
#[test]
fn a_replaced_vessel_is_forgotten_after_two_minutes_or_when_deleted() {
    for deleted in [false, true] {
        let mut core = glass_off_after_its_shot();
        hold(&mut core, -15.0, 26_100, 27_500);
        let off = if deleted {
            core.set_containers(vec![jug()]);
            30_000
        } else {
            hold(&mut core, -15.0, 27_600, 143_000);
            145_000
        };
        hold(&mut core, -241.0, off - 1_900, off);
        let back = hold(&mut core, 36.0, off + 100, off + 1_500);
        assert!(
            !vessel_changes(&back)
                .iter()
                .any(|(id, _)| id.as_deref() == Some("container:glass")),
            "deleted {deleted}: {:?}",
            vessel_changes(&back)
        );
    }
}

/// With auto-tare off, a second shot into a glass that came back takes the
/// gross it stands at: the first shot is in it, and isn't counted again.
#[test]
fn the_zero_at_an_open_holds_for_a_vessel_that_came_back() {
    let mut core = core_with(vec![glass(), jug()], false);
    place(&mut core, 180.0, 0);
    core.set_step_measure(ScaleRole::Cup, Some(add(60.0, Contents::Ice)));
    hold(&mut core, 241.0, 2_800, 4_400);
    core.set_step_measure(ScaleRole::Cup, None);
    hold(&mut core, 0.0, 4_500, 6_500);
    hold(&mut core, 226.0, 6_600, 8_000);
    hold(&mut core, 0.0, 8_100, 10_000);
    hold(&mut core, 241.0, 10_100, 13_000);
    core.on_notification(Source::De1State, &[2, 0], 13_050);
    core.on_notification(Source::De1State, &[4, 5], 13_100);
    assert_eq!(core.weight_stop_blocked_by(), None);
    assert!(
        (core.saw_zero_offset_g - 241.0).abs() < 0.05,
        "zero {}",
        core.saw_zero_offset_g
    );
}

/// A full jug can't be recognised. Picked by hand after a shot's tare, it
/// reads what's in it: the glass's tare still stands on the scale.
#[test]
fn a_full_jug_picked_after_a_tare_reads_its_milk() {
    let mut core = glass_off_after_its_shot();
    let on = hold(&mut core, 426.0 - 241.0, 26_100, 27_500);
    assert_eq!(vessel_changes(&on), [(None, VesselSource::Unrecognised)]);
    core.pick_container(ScaleRole::Cup, Some("container:jug"));
    let out = hold(&mut core, 426.0 - 241.0, 27_600, 29_000);
    assert!((nets(&out).last().unwrap().unwrap() - 200.0).abs() < 0.2);
    assert_eq!(last_measure(&out).unwrap().scale_zero_g, 0.0);
}

/// "Tall glass, or Mug?" answered after a tare: only the name changes, so
/// the net moves by the two empty weights' difference and no more.
#[test]
fn a_wrong_name_corrected_after_a_tare_keeps_the_zero() {
    let a = container("container:a", 300.0, ContainerShape::Mug, None);
    let b = container("container:b", 300.6, ContainerShape::Mug, None);
    let mut core = core_with(vec![a, b], true);
    place(&mut core, 300.0, 0);
    hold(&mut core, 400.0, 2_800, 4_200);
    core.tare_scale();
    hold(&mut core, 0.0, 4_300, 5_700);
    core.pick_container(ScaleRole::Cup, Some("container:b"));
    let out = hold(&mut core, 0.0, 5_800, 7_200);
    assert!((nets(&out).last().unwrap().unwrap() - 99.4).abs() < 0.2);
    assert!((last_measure(&out).unwrap().scale_zero_g - 400.0).abs() < 0.2);
}

/// Picked before it's on: off the scale until it goes on, not "put back"
/// every second by the empty pan.
#[test]
fn a_container_picked_before_it_goes_on_waits_for_it() {
    let mut core = core_with(vec![jug()], true);
    hold(&mut core, 0.0, 0, 1_200);
    core.pick_container(ScaleRole::Cup, Some("container:jug"));
    let empty = hold(&mut core, 0.0, 1_300, 6_000);
    assert!(
        vessel_changes(&empty).is_empty(),
        "{:?}",
        vessel_changes(&empty)
    );
    assert!(nets(&empty).iter().all(Option::is_none));
    let on = hold(&mut core, 226.0, 6_100, 7_500);
    assert_eq!(
        vessel_changes(&on),
        [(Some("container:jug".into()), VesselSource::Returned)]
    );
    assert!(nets(&on).last().unwrap().unwrap().abs() < 0.2);
}

/// #925: one stray reading at zero under a tared vessel isn't a re-zero: the
/// net and the known total stand. (Two in a row are one:
/// `unexplained_drop_marks_total_unknown`.)
#[test]
fn one_reading_at_zero_is_not_a_re_zero() {
    let mut core = core_with(vec![jug()], true);
    place(&mut core, 226.0, 0);
    hold(&mut core, 326.0, 2_800, 4_200);
    core.tare_scale();
    hold(&mut core, 0.0, 4_300, 5_700);
    hold(&mut core, 30.0, 5_800, 7_200);
    hold(&mut core, 0.0, 7_300, 7_300);
    let out = hold(&mut core, 30.0, 7_400, 8_800);
    assert!((nets(&out).last().unwrap().unwrap() - 130.0).abs() < 0.2);
    let m = last_measure(&out).expect("the reading after it");
    assert!((m.vessel_total_g.expect("known") - 130.0).abs() < 0.2);
}

/// #925: the lift-reference guard. A session's tare lands and the cup comes
/// off at once; the session ends before a second has passed. All the scale
/// has read since the tare is the empty pan, which must not become what the
/// cup left with, or the empty pan would read as the cup put back.
#[test]
fn an_empty_pan_is_never_what_a_vessel_left_with() {
    let mut slot = crate::vessel::VesselSlot::new(ScaleRole::Cup);
    let lib = [glass()];
    let mut feed = |g: f32, from: u64, to: u64, tare: bool, session: bool| {
        let mut out = CoreOutput::default();
        for t in (from..=to).step_by(100) {
            slot.push(
                g,
                Duration::from_millis(t),
                tare && t == from,
                session,
                &lib,
                &std::collections::HashMap::new(),
                crate::vessel::MeasureCtx {
                    session,
                    ..Default::default()
                },
                &mut out.events,
            );
        }
        out
    };
    feed(0.0, 0, 1_200, false, false);
    feed(180.0, 1_300, 2_700, false, false);
    feed(0.0, 2_800, 2_800, true, true);
    feed(-180.0, 2_900, 3_100, false, true);
    let empty = feed(-180.0, 3_200, 6_000, false, false);
    assert!(
        vessel_changes(&empty).is_empty(),
        "{:?}",
        vessel_changes(&empty)
    );
    let back = feed(0.0, 6_100, 7_500, false, false);
    assert_eq!(
        vessel_changes(&back),
        [(Some("container:glass".into()), VesselSource::Returned)]
    );
}

/// A step that begins while its vessel is off the scale counts from what the
/// vessel is back with, not from the empty pan.
#[test]
fn a_step_set_while_the_vessel_is_off_counts_from_its_return() {
    let mut core = core_with(vec![glass()], true);
    place(&mut core, 180.0, 0);
    hold(&mut core, 280.0, 2_800, 4_200);
    hold(&mut core, 0.0, 4_300, 6_000);
    core.set_step_measure(ScaleRole::Cup, Some(add(150.0, Contents::Milk)));
    hold(&mut core, 280.0, 6_100, 7_500);
    let out = hold(&mut core, 430.0, 7_600, 9_000);
    let m = last_measure(&out).unwrap();
    assert!((m.step_g - 150.0).abs() < 0.3, "{m:?}");
}

/// A scale that drops its link forgets the vessel waiting off it too: its
/// zero may have changed, so nothing is the same vessel back.
#[test]
fn a_disconnect_forgets_the_vessel_waiting_off_the_scale() {
    let mut core = glass_off_after_its_shot();
    hold(&mut core, -15.0, 26_100, 27_500);
    core.disconnect_scale();
    core.connect_scale("BOOKOO_SC", &[]);
    hold(&mut core, 0.0, 28_000, 29_500);
    hold(&mut core, 226.0, 29_600, 31_000);
    hold(&mut core, 0.0, 31_100, 33_000);
    let back = hold(&mut core, 277.0, 33_100, 34_500);
    assert_eq!(vessel_changes(&back), [(None, VesselSource::Unrecognised)]);
}

// ── The review of #1117 ─────────────────────────────────────────────────────

/// A 62.8 g mug tared and lifted, and a 60 g cup picked by hand in its
/// place: the cup reads -2.8 g, steady, with auto-tare off.
fn a_lighter_cup_after_a_tare() -> CremaCore {
    let mug = container("container:mug", 62.8, ContainerShape::Mug, None);
    let cup = container("container:small", 60.0, ContainerShape::Mug, None);
    let mut core = core_with(vec![mug, cup], false);
    hold(&mut core, 0.0, 0, 1_200);
    core.pick_container(ScaleRole::Cup, Some("container:mug"));
    hold(&mut core, 62.8, 1_300, 2_900);
    core.tare_scale();
    hold(&mut core, 0.0, 3_000, 4_400);
    hold(&mut core, -62.8, 4_500, 6_000);
    core.pick_container(ScaleRole::Cup, Some("container:small"));
    hold(&mut core, -2.8, 6_100, 8_000);
    core
}

/// A tare still on its way at the open: it lands after it, too small a step
/// to read as a disturbance, so the zero isn't taken from the cup. The user's
/// own stands, and the stop is right once the tare is in.
#[test]
fn a_tare_on_its_way_at_the_open_takes_no_vessel_zero() {
    // With none on its way, the cup's reading is the zero.
    let mut core = a_lighter_cup_after_a_tare();
    core.on_notification(Source::De1State, &[2, 0], 8_020);
    core.on_notification(Source::De1State, &[4, 2], 8_050);
    assert!((core.saw_zero_offset_g + 2.8).abs() < 0.05);

    let mut core = a_lighter_cup_after_a_tare();
    core.tare_scale();
    core.on_notification(Source::De1State, &[2, 0], 8_020);
    core.on_notification(Source::De1State, &[4, 2], 8_050);
    assert_eq!(core.saw_zero_offset_g, 0.0);
    // The tare lands in preheat.
    hold(&mut core, -2.8, 8_100, 8_200);
    hold(&mut core, 0.0, 8_300, 10_000);
    core.on_notification(Source::De1State, &[4, 5], 10_050);
    assert_eq!(core.saw_zero_offset_g, 0.0);
    assert_eq!(core.weight_stop_blocked_by(), None);
    let (reason, coffee) = pour_until_stop(&mut core, 0.0, 10_100).expect("a stop");
    assert_eq!(reason, StopReason::Weight);
    assert!((30.0..=36.5).contains(&coffee), "stopped at {coffee} g");
}

/// Either side of the step the shot path sees (3 g), and either side of zero:
/// under it the tare's landing goes unseen, so the zero isn't taken; over it
/// the zero is taken and the landing moves it. A full glass keeps its weight
/// stop, and every cup stops at its target.
#[test]
fn a_tare_on_its_way_stops_at_the_target_whatever_the_cup_reads() {
    for (reads, taken) in [
        (180.0, true),
        (3.1, true),
        (2.9, false),
        (-2.9, false),
        (-3.1, true),
        (-60.0, true),
    ] {
        // Over zero: a tared cup with something added. Under it: a lighter
        // cup in place of the one tared.
        let tared = if reads > 0.0 { 100.0 } else { 100.0 - reads };
        let lib = vec![
            container("container:tared", tared, ContainerShape::Mug, None),
            container("container:light", 100.0, ContainerShape::Mug, None),
        ];
        let mut core = core_with(lib, false);
        hold(&mut core, 0.0, 0, 1_200);
        core.pick_container(ScaleRole::Cup, Some("container:tared"));
        hold(&mut core, tared, 1_300, 2_900);
        core.tare_scale();
        hold(&mut core, 0.0, 3_000, 4_400);
        if reads > 0.0 {
            core.set_step_measure(ScaleRole::Cup, Some(add(60.0, Contents::Ice)));
        } else {
            hold(&mut core, -tared, 4_500, 6_000);
            core.pick_container(ScaleRole::Cup, Some("container:light"));
        }
        hold(&mut core, reads, 6_100, 8_000);
        core.tare_scale();
        core.on_notification(Source::De1State, &[2, 0], 8_020);
        core.on_notification(Source::De1State, &[4, 2], 8_050);
        let zero = if taken { reads } else { 0.0 };
        assert!(
            (core.saw_zero_offset_g - zero).abs() < 0.05,
            "{reads} g: zero {}",
            core.saw_zero_offset_g
        );
        // The tare lands in preheat.
        hold(&mut core, reads, 8_100, 8_200);
        hold(&mut core, 0.0, 8_300, 10_500);
        core.on_notification(Source::De1State, &[4, 5], 10_550);
        let (reason, coffee) = pour_until_stop(&mut core, 0.0, 10_600).expect("a stop");
        assert_eq!(reason, StopReason::Weight, "{reads} g");
        assert!(
            (34.0..=36.0).contains(&coffee),
            "{reads} g: stopped at {coffee} g"
        );
    }
}

/// A lighter dosing cup after another vessel's tare reads below zero. The
/// scale's own button then zeroes it: the beans capture as they weigh.
#[test]
fn a_button_tare_from_below_zero_is_a_re_zero() {
    let mut core = dose_core();
    let tin = container("container:tin", 60.0, ContainerShape::DoseCup, None);
    let cup = container("container:cup", 48.0, ContainerShape::DoseCup, None);
    core.set_containers(vec![tin, cup]);
    dose_hold(&mut core, 0.0, 0, 1_200);
    dose_hold(&mut core, 60.0, 1_300, 2_700);
    core.tare_dose_scale();
    dose_hold(&mut core, 0.0, 2_800, 4_000);
    dose_hold(&mut core, -60.0, 4_100, 5_500);
    core.pick_container(ScaleRole::Dose, Some("container:cup"));
    dose_hold(&mut core, -12.0, 5_600, 7_000);
    // The button, with nothing sent.
    dose_hold(&mut core, 0.0, 7_100, 8_500);
    let out = dose_hold(&mut core, 15.0, 8_600, 10_200);
    assert_eq!(follow_dose(&out), Some(15.0));
}

/// The glass picked as it goes back on, before a second of steady readings
/// says it's back: the same glass, with its ledger and its tare. Emptied
/// meanwhile, it starts again.
#[test]
fn a_vessel_picked_as_it_comes_back_keeps_its_ledger() {
    let picked = |gross: f32| {
        let mut core = glass_off_after_its_shot();
        hold(&mut core, -15.0, 26_100, 27_500);
        hold(&mut core, -241.0, 27_600, 29_500);
        hold(&mut core, gross - 241.0, 29_600, 29_800);
        let out = core.pick_container(ScaleRole::Cup, Some("container:glass"));
        assert_eq!(
            vessel_changes(&out),
            [(Some("container:glass".into()), VesselSource::Picked)]
        );
        let on = hold(&mut core, gross - 241.0, 29_900, 31_300);
        assert!(vessel_changes(&on).is_empty(), "{:?}", vessel_changes(&on));
        last_measure(&on).expect("its measure")
    };
    let m = picked(277.0);
    assert_eq!(
        ledger_g(&m),
        [
            (Contents::Other("ice cream".into()), 61.0),
            (Contents::Beverage, 36.0),
        ]
    );
    assert!((m.vessel_total_g.expect("known") - 97.0).abs() < 0.2);
    assert!((m.scale_zero_g - 241.0).abs() < 0.2);

    let m = picked(180.0);
    assert!(m.ledger.is_empty(), "{m:?}");
    assert!(m.vessel_total_g.expect("known").abs() < 0.2);
}

/// A scale that went has no steady weight, with a vessel on it or not.
#[test]
fn a_scale_that_went_has_no_steady_weight() {
    for swap in [false, true] {
        let mut core = core_with(Vec::new(), true);
        core.connect_dose_scale("BOOKOO_SC", &[]);
        hold(&mut core, 120.0, 0, 1_500);
        dose_hold(&mut core, 80.0, 0, 1_500);
        assert!(core.steady_weight_g(ScaleRole::Cup).is_some());
        assert!(core.steady_weight_g(ScaleRole::Dose).is_some());
        if swap {
            assert!(core.swap_scale_roles());
        } else {
            core.disconnect_scale();
            core.disconnect_dose_scale();
        }
        assert_eq!(core.steady_weight_g(ScaleRole::Cup), None, "swap {swap}");
        assert_eq!(core.steady_weight_g(ScaleRole::Dose), None, "swap {swap}");
    }
}

/// Nor does its last reading say what a container picked on the next scale
/// weighs: put on after the pick, the jug is the jug.
#[test]
fn a_pick_after_a_reconnect_ignores_the_old_scales_reading() {
    let mut core = core_with(vec![jug()], true);
    hold(&mut core, 326.0, 0, 1_500);
    core.disconnect_scale();
    core.connect_scale("BOOKOO_SC", &[]);
    core.pick_container(ScaleRole::Cup, Some("container:jug"));
    hold(&mut core, 0.0, 1_600, 3_000);
    let on = hold(&mut core, 226.0, 3_100, 4_500);
    assert_eq!(
        vessel_changes(&on),
        [(Some("container:jug".into()), VesselSource::Returned)]
    );
}

// ── The scale's zero with no vessel on it (#925) ────────────────────────────

/// Either scale, so the zero's rules are pinned on both.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Cup,
    Dose,
}

impl On {
    const BOTH: [On; 2] = [On::Cup, On::Dose];

    fn role(self) -> ScaleRole {
        match self {
            On::Cup => ScaleRole::Cup,
            On::Dose => ScaleRole::Dose,
        }
    }

    /// Both scales connected, a 180 g glass and a 226 g jug that fit either.
    fn core(self) -> CremaCore {
        let any = |c: Container| Container {
            usual_scale: UsualScale::Any,
            ..c
        };
        let mut core = core_with(vec![any(glass()), any(jug())], true);
        core.connect_dose_scale("BOOKOO_SC", &[]);
        core
    }

    fn hold(self, core: &mut CremaCore, g: f32, from: u64, to: u64) -> CoreOutput {
        match self {
            On::Cup => hold(core, g, from, to),
            On::Dose => dose_hold(core, g, from, to),
        }
    }

    fn tare(self, core: &mut CremaCore) {
        match self {
            On::Cup => core.tare_scale(),
            On::Dose => core.tare_dose_scale(),
        };
    }

    fn net(self, out: &CoreOutput) -> Option<f32> {
        out.events
            .iter()
            .rev()
            .find_map(|e| match (self, e) {
                (On::Cup, Event::ScaleReading { net, .. }) => Some(*net),
                (On::Dose, Event::DoseScaleReading { net, .. }) => Some(*net),
                _ => None,
            })
            .flatten()
    }

    /// The glass recognised, tared, and taken away for good: the vessel is
    /// cleared and the empty pan reads -180 g, at 130 s.
    fn glass_gone(self) -> CremaCore {
        let mut core = self.core();
        self.hold(&mut core, 0.0, 0, 1_200);
        self.hold(&mut core, 180.0, 1_300, 2_800);
        self.tare(&mut core);
        self.hold(&mut core, 0.0, 2_900, 4_300);
        let off = self.hold(&mut core, -180.0, 4_400, 130_000);
        assert_eq!(vessel_changes(&off), [(None, VesselSource::Cleared)]);
        core
    }
}

fn near(got: Option<f32>, want: f32, what: &str) {
    assert!(
        got.is_some_and(|g| (g - want).abs() < 0.3),
        "{what}: {got:?}, not {want}"
    );
}

/// R1: a jug full of milk matches nothing. Tared, then picked by hand, it
/// reads its milk.
#[test]
fn a_container_picked_after_a_tare_with_none_on_reads_its_net() {
    for on in On::BOTH {
        let mut core = on.core();
        on.hold(&mut core, 0.0, 0, 1_200);
        on.hold(&mut core, 426.0, 1_300, 2_800);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 2_900, 4_300);
        core.pick_container(on.role(), Some("container:jug"));
        let out = on.hold(&mut core, 0.0, 4_400, 5_800);
        near(on.net(&out), 200.0, &format!("{on:?}"));
        let m = last_measure(&out).expect("a measure");
        near(m.vessel_total_g, 200.0, "total");
        near(Some(m.scale_zero_g), 426.0, "tared with it on");
    }
}

/// R1 as a shot leaves it: a glass with 60 g in it is asked about, the shot
/// tares it, and it's picked after. 60 g and the coffee are in it.
#[test]
fn a_glass_picked_after_its_shot_reads_what_is_in_it() {
    let mut core = On::Cup.core();
    place(&mut core, 240.0, 0);
    core.on_notification(Source::De1State, &[2, 0], 2_800);
    core.on_notification(Source::De1State, &[4, 2], 2_850);
    hold(&mut core, 240.0, 2_900, 3_500);
    hold(&mut core, 0.0, 3_600, 5_000);
    core.on_notification(Source::De1State, &[4, 5], 5_050);
    let end = pour_onto(&mut core, 0.0, 36.0, 5_100);
    finish_shot(&mut core, 36.0, end);
    core.pick_container(ScaleRole::Cup, Some("container:glass"));
    let out = hold(&mut core, 36.0, end + 6_000, end + 7_500);
    near(On::Cup.net(&out), 96.0, "the glass");
}

/// R2: once its vessel is cleared, the scale still knows its zero, so a
/// different container is recognised without a tare. The same one back empty
/// rests at 0, as the scale's button leaves the empty pan: neither is guessed.
#[test]
fn a_container_is_recognised_after_a_cleared_vessels_tare() {
    for on in On::BOTH {
        for via in [false, true] {
            let mut core = on.glass_gone();
            reach(on, &mut core, -180.0, 46.0, via, 130_100);
            assert_eq!(
                core.active_vessel(on.role()).as_deref(),
                Some("container:jug"),
                "{on:?} via {via}"
            );
            let out = on.hold(&mut core, 46.0, 132_100, 133_000);
            near(on.net(&out), 0.0, "the jug");

            let mut core = on.glass_gone();
            reach(on, &mut core, -180.0, 0.2, via, 130_100);
            assert_eq!(core.active_vessel(on.role()), None, "{on:?} via {via}");
        }
    }
}

/// The scale's own button on the empty pan at -180 g, and the glass set down
/// in one step, end at the same reading: neither is taken for the glass. The
/// button's zero is the empty pan's, so the next container is right.
#[test]
fn a_step_straight_to_zero_is_never_taken_for_the_glass() {
    for on in On::BOTH {
        let mut core = on.glass_gone();
        let out = on.hold(&mut core, 0.0, 130_100, 133_000);
        assert!(vessel_changes(&out).is_empty(), "{on:?}: {out:?}");
        let out = on.hold(&mut core, 180.0, 133_100, 135_000);
        assert_eq!(
            vessel_changes(&out),
            [(Some("container:glass".into()), VesselSource::Recognised)]
        );
        near(on.net(&out), 0.0, "after the button");

        // It was the glass: lifted, the pan reads -180 g again, and a tare
        // from the app puts it right.
        let mut core = on.glass_gone();
        on.hold(&mut core, 0.0, 130_100, 133_000);
        let off = on.hold(&mut core, -180.0, 133_100, 135_000);
        assert!(vessel_changes(&off).is_empty(), "{on:?}: {off:?}");
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 135_100, 137_000);
        let out = on.hold(&mut core, 226.0, 137_100, 139_000);
        assert_eq!(
            vessel_changes(&out),
            [(Some("container:jug".into()), VesselSource::Recognised)]
        );
        near(on.net(&out), 0.0, "after the tare");
    }
}

/// "No container" drops the zero with the vessel, so what goes on after it
/// reads as it stands.
#[test]
fn no_container_drops_the_zero() {
    for on in On::BOTH {
        let mut core = on.glass_gone();
        core.pick_container(on.role(), None);
        on.hold(&mut core, 46.0, 130_100, 132_000);
        assert_eq!(core.active_vessel(on.role()), None, "{on:?}");
    }
}

/// The zero goes with its link, however that ends: a drop, a swap of the
/// roles, or another scale connected with no drop reported. It goes too when
/// this core was a mirror, which sees no tares.
#[test]
fn the_zero_never_outlives_its_link() {
    #[derive(Debug, Clone, Copy)]
    enum End {
        Drop,
        Swap,
        Replaced,
        Mirror,
    }
    for on in On::BOTH {
        for end in [End::Drop, End::Swap, End::Replaced, End::Mirror] {
            let mut core = on.glass_gone();
            match end {
                End::Drop => {
                    core.disconnect_scale();
                    core.disconnect_dose_scale();
                }
                End::Swap => assert!(core.swap_scale_roles()),
                End::Replaced => {}
                End::Mirror => {
                    core.set_read_only(true);
                    core.set_read_only(false);
                }
            }
            if !matches!(end, End::Mirror) {
                core.connect_scale("BOOKOO_SC", &[]);
                core.connect_dose_scale("BOOKOO_SC", &[]);
            }
            // 46 g on this scale is 46 g, not the jug on the last one's zero.
            // It never rests at 0, which would drop the zero on its own.
            for on in On::BOTH {
                on.hold(&mut core, 46.0, 130_100, 132_000);
                assert_eq!(core.active_vessel(on.role()), None, "{on:?} after {end:?}");
            }
        }
    }
}

/// The DE1's link dropping says nothing about the scales: the zero stays, with
/// the vessel on or gone.
#[test]
fn a_de1_reset_keeps_the_zero() {
    for on in On::BOTH {
        let mut core = on.glass_gone();
        core.reset();
        on.hold(&mut core, -44.0, 130_100, 130_200);
        let out = on.hold(&mut core, 46.0, 130_300, 132_000);
        assert_eq!(
            vessel_changes(&out),
            [(Some("container:jug".into()), VesselSource::Recognised)],
            "{on:?}"
        );
        core.reset();
        let out = on.hold(&mut core, 146.0, 132_100, 134_000);
        near(on.net(&out), 100.0, "after a reset with the jug on");
    }
}

/// A core that was a mirror while its vessel was off the scale may have missed
/// a tare: the zero goes when the vessel does.
#[test]
fn an_unsure_zero_goes_with_its_vessel() {
    for on in On::BOTH {
        let mut core = on.core();
        on.hold(&mut core, 0.0, 0, 1_200);
        on.hold(&mut core, 180.0, 1_300, 2_800);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 2_900, 4_300);
        on.hold(&mut core, -180.0, 4_400, 6_000);
        core.set_read_only(true);
        core.set_read_only(false);
        // Zeroed meanwhile, and something else stands there.
        let gone = on.hold(&mut core, 146.0, 6_100, 130_000);
        assert!(vessel_changes(&gone).contains(&(None, VesselSource::Cleared)));
        // On the glass's zero, it would be the jug with 100 g in it.
        core.pick_container(on.role(), Some("container:jug"));
        let out = on.hold(&mut core, 146.0, 130_100, 132_000);
        near(on.net(&out), -80.0, &format!("{on:?}"));
    }
}

/// A tare that lands before the load settled zeroed nobody knows what: the
/// scale starts over, as before, and is right again from the next zero.
#[test]
fn a_tare_of_an_unsettled_load_keeps_no_zero() {
    for on in On::BOTH {
        let mut core = on.core();
        on.hold(&mut core, 0.0, 0, 1_200);
        on.hold(&mut core, 300.0, 1_300, 1_300);
        on.hold(&mut core, 450.0, 1_400, 1_400);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 1_500, 3_000);
        on.hold(&mut core, -300.0, 3_100, 5_000);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 5_100, 6_600);
        let out = on.hold(&mut core, 180.0, 6_700, 8_200);
        assert_eq!(
            vessel_changes(&out),
            [(Some("container:glass".into()), VesselSource::Recognised)],
            "{on:?}"
        );
        near(on.net(&out), 0.0, "the glass");
    }
}

/// A pan that reads lighter than empty says the zero is wrong: it starts over,
/// as before.
#[test]
fn a_pan_lighter_than_empty_drops_the_zero() {
    for on in On::BOTH {
        let mut core = on.glass_gone();
        // The glass, unseen, then 100 g in it, tared: the pan is 280 g down.
        on.hold(&mut core, 0.0, 130_100, 132_000);
        on.hold(&mut core, 100.0, 132_100, 134_000);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 134_100, 136_000);
        on.hold(&mut core, -280.0, 136_100, 138_000);
        // 406 g, which 100 g of zero would make the 226 g jug.
        on.hold(&mut core, 126.0, 138_100, 140_000);
        core.pick_container(on.role(), Some("container:jug"));
        let out = on.hold(&mut core, 126.0, 140_100, 142_000);
        near(on.net(&out), -100.0, &format!("{on:?}"));
    }
}

/// Lifted and tared at once: the tare zeroed the empty pan, not the glass that
/// stood there under a second ago.
#[test]
fn a_tare_right_after_a_lift_zeroes_the_empty_pan() {
    for on in On::BOTH {
        let mut core = on.core();
        on.hold(&mut core, 0.0, 0, 1_200);
        on.hold(&mut core, 180.0, 1_300, 2_800);
        on.hold(&mut core, 0.0, 2_900, 3_000);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 3_100, 5_000);
        let out = on.hold(&mut core, 226.0, 5_100, 6_600);
        near(on.net(&out), 0.0, "the jug");
        assert_eq!(
            vessel_changes(&out),
            [(Some("container:jug".into()), VesselSource::Recognised)],
            "{on:?}"
        );
    }
}

/// With no container saved, or none that matches, a tare changes nothing: no
/// net and no vessel, whatever the scale's zero stands at.
#[test]
fn without_a_container_there_is_never_a_net() {
    for on in On::BOTH {
        for library in [Vec::new(), vec![glass()]] {
            let mut core = on.core();
            core.set_containers(library);
            let mut out = CoreOutput::default();
            let mut at = 0;
            for g in [0.0, 300.0, 0.0, 18.0, -300.0, 0.0, 95.0, -205.0] {
                if g == 0.0 && at > 0 {
                    on.tare(&mut core);
                }
                out.events
                    .extend(on.hold(&mut core, g, at, at + 1_900).events);
                at += 2_000;
            }
            for e in &out.events {
                assert!(
                    !matches!(
                        e,
                        Event::ScaleReading { net: Some(_), .. }
                            | Event::DoseScaleReading { net: Some(_), .. }
                            | Event::MeasureChanged { .. }
                            | Event::VesselChanged {
                                container_id: Some(_),
                                ..
                            }
                    ),
                    "{on:?}: {e:?}"
                );
            }
        }
    }
}

/// The espresso's zero with auto-tare off, where the scale's zero now lets a
/// vessel give one: put back after its tare outlived it, or picked after a
/// tare. It is what the scale reads, so the stop is at the target.
#[test]
fn the_zero_at_an_open_after_a_cleared_or_unnamed_tare_stops_at_the_target() {
    // R2: the jug recognised at 46 g raw.
    let recognised = || {
        let mut core = On::Cup.glass_gone();
        core.set_auto_tare(false);
        hold(&mut core, 46.0, 130_100, 134_000);
        (core, 46.0, 134_000)
    };
    // R1: a glass the scale was tared under, then picked.
    let picked = || {
        let mut core = On::Cup.core();
        core.set_auto_tare(false);
        core.set_containers(Vec::new());
        place(&mut core, 180.0, 0);
        core.tare_scale();
        hold(&mut core, 0.0, 2_800, 4_200);
        core.set_containers(vec![glass()]);
        core.pick_container(ScaleRole::Cup, Some("container:glass"));
        hold(&mut core, 0.0, 4_300, 6_000);
        (core, 0.0, 6_000)
    };
    for (what, (mut core, raw, at)) in [("recognised", recognised()), ("picked", picked())] {
        core.on_notification(Source::De1State, &[2, 0], at + 20);
        core.on_notification(Source::De1State, &[4, 5], at + 50);
        assert_eq!(core.weight_stop_blocked_by(), None, "{what}");
        assert!((core.saw_zero_offset_g - raw).abs() < 0.05, "{what}");
        let (reason, coffee) = pour_until_stop(&mut core, raw, at + 100).expect("a stop");
        assert_eq!(reason, StopReason::Weight, "{what}");
        assert!((34.0..=36.5).contains(&coffee), "{what}: {coffee} g");
    }
}

/// And where the zero isn't certain, none: a jug that holds something nobody
/// measured, and the glass that landed in one step.
#[test]
fn an_uncertain_zero_gives_an_open_none() {
    let full_jug = || {
        let mut core = On::Cup.glass_gone();
        core.set_auto_tare(false);
        hold(&mut core, 146.0, 130_100, 132_000);
        core.pick_container(ScaleRole::Cup, Some("container:jug"));
        hold(&mut core, 146.0, 132_100, 134_000);
        (core, 146.0, 134_000)
    };
    let one_step = || {
        let mut core = On::Cup.glass_gone();
        core.set_auto_tare(false);
        hold(&mut core, 0.0, 130_100, 132_000);
        core.pick_container(ScaleRole::Cup, Some("container:jug"));
        hold(&mut core, 46.0, 132_100, 134_000);
        (core, 46.0, 134_000)
    };
    for (what, (mut core, raw, at)) in [("full jug", full_jug()), ("one step", one_step())] {
        core.on_notification(Source::De1State, &[2, 0], at + 20);
        core.on_notification(Source::De1State, &[4, 5], at + 50);
        assert_eq!(
            core.weight_stop_blocked_by(),
            Some("scale-not-tared"),
            "{what}"
        );
        assert_eq!(core.saw_zero_offset_g, 0.0, "{what}");
        let stop = pour_until_stop(&mut core, raw, at + 100);
        assert!(
            !matches!(stop, Some((StopReason::Weight, _))),
            "{what}: {stop:?}"
        );
    }
}

// ── The review of #1360 ─────────────────────────────────────────────────────

/// `raw` reached straight from `from`, or through a value in between.
fn reach(on: On, core: &mut CremaCore, from: f32, raw: f32, via: bool, at: u64) {
    let first = if via { f32::midpoint(from, raw) } else { raw };
    on.hold(core, first, at, at);
    on.hold(core, raw, at + 100, at + 1_900);
}

/// Finding 1: a tared 50 g tin comes off, a 42 g cup goes on, and the scale's
/// own button is pressed half a second later. The cup is picked, 18 g go in:
/// they weigh 18 g, not 26 g, whether the pick waits for the scale to rest or
/// not.
#[test]
fn a_button_press_just_after_a_cup_goes_on_drops_the_zero() {
    for on in On::BOTH {
        for via in [false, true] {
            for quick in [false, true] {
                let mut core = on.core();
                let cup = Container {
                    usual_scale: UsualScale::Any,
                    ..container("container:small", 42.0, ContainerShape::DoseCup, None)
                };
                core.set_containers(vec![cup]);
                on.hold(&mut core, 0.0, 0, 1_200);
                on.hold(&mut core, 50.0, 1_300, 3_000);
                on.tare(&mut core);
                on.hold(&mut core, 0.0, 3_100, 4_500);
                on.hold(&mut core, -50.0, 4_600, 6_000);
                on.hold(&mut core, -8.0, 6_100, 6_500);
                if quick {
                    let first = if via { -4.0 } else { 0.0 };
                    on.hold(&mut core, first, 6_600, 6_600);
                    on.hold(&mut core, 0.0, 6_700, 6_700);
                } else {
                    reach(on, &mut core, -8.0, 0.0, via, 6_600);
                }
                core.pick_container(on.role(), Some("container:small"));
                on.hold(&mut core, 0.0, 8_600, 10_000);
                let out = on.hold(&mut core, 18.0, 10_100, 12_000);
                let shown = on.net(&out).unwrap_or(18.0);
                assert!(
                    (shown - 18.0).abs() < 0.3 || shown < 0.0,
                    "{on:?} via {via} quick {quick}: {shown} g"
                );
                if on == On::Dose {
                    assert_ne!(follow_dose(&out), Some(26.0), "via {via} quick {quick}");
                }
            }
        }
    }
}

/// Finding 2: the button on the empty pan at -180 g, then the 226 g jug with
/// 100 g of milk, picked by hand. It holds 100 g, not 280 g.
#[test]
fn a_button_press_on_the_empty_pan_leaves_no_phantom_in_the_next_pick() {
    for on in On::BOTH {
        for via in [false, true] {
            let mut core = on.glass_gone();
            reach(on, &mut core, -180.0, 0.0, via, 130_100);
            on.hold(&mut core, 326.0, 132_100, 134_000);
            core.pick_container(on.role(), Some("container:jug"));
            let out = on.hold(&mut core, 326.0, 134_100, 136_000);
            near(on.net(&out), 100.0, &format!("{on:?} via {via}"));
        }
    }
}

/// Finding 3: a tare of an 8 g tray that the scale ignored, the tray lifted
/// meanwhile: no offset is kept, so 18 g in a 42 g cup are 18 g.
#[test]
fn a_load_too_light_for_a_container_keeps_no_zero() {
    for on in On::BOTH {
        for via in [false, true] {
            let mut core = on.core();
            let cup = Container {
                usual_scale: UsualScale::Any,
                ..container("container:small", 42.0, ContainerShape::DoseCup, None)
            };
            core.set_containers(vec![cup]);
            on.hold(&mut core, 0.0, 0, 1_200);
            on.hold(&mut core, 8.0, 1_300, 3_000);
            on.tare(&mut core);
            reach(on, &mut core, 8.0, 0.0, via, 3_100);
            on.hold(&mut core, 42.0, 5_100, 5_500);
            core.pick_container(on.role(), Some("container:small"));
            on.hold(&mut core, 42.0, 5_600, 7_000);
            let out = on.hold(&mut core, 60.0, 7_100, 9_000);
            near(on.net(&out), 18.0, &format!("{on:?} via {via}"));
        }
    }
}

/// The 226 g jug on the scale, reading 46 g after the 180 g glass's tare:
/// recognised on the zero that outlived the glass, or within its two minutes.
fn jug_at_46(on: On, kept: bool) -> (CremaCore, u64) {
    if kept {
        let mut core = on.glass_gone();
        on.hold(&mut core, 46.0, 130_100, 132_000);
        return (core, 132_100);
    }
    let mut core = on.core();
    on.hold(&mut core, 0.0, 0, 1_200);
    on.hold(&mut core, 180.0, 1_300, 2_800);
    on.tare(&mut core);
    on.hold(&mut core, 0.0, 2_900, 4_300);
    on.hold(&mut core, -180.0, 4_400, 6_000);
    on.hold(&mut core, 46.0, 6_100, 8_000);
    (core, 8_100)
}

/// The scale's own button with the settled jug on: 100 g of milk after it is
/// 100 g, straight to zero or through 23 g.
#[test]
fn a_button_press_under_a_settled_vessel_zeroes_what_it_settled_at() {
    for on in On::BOTH {
        for kept in [false, true] {
            for via in [false, true] {
                let (mut core, at) = jug_at_46(on, kept);
                reach(on, &mut core, 46.0, 0.0, via, at);
                let out = on.hold(&mut core, 100.0, at + 2_000, at + 4_000);
                near(on.net(&out), 100.0, &format!("{on:?} {kept} {via}"));
            }
        }
    }
}

/// Pressed before the load settled, nobody knows what was zeroed: the net
/// goes, and nothing is on the scale until it's picked again.
#[test]
fn a_button_press_under_an_unsettled_vessel_ends_its_net() {
    for on in On::BOTH {
        for kept in [false, true] {
            for via in [false, true] {
                let (mut core, at) = jug_at_46(on, kept);
                // Milk going in, still moving.
                for (i, g) in [80.0, 120.0, 146.0].into_iter().enumerate() {
                    let t = at + i as u64 * 100;
                    on.hold(&mut core, g, t, t);
                }
                reach(on, &mut core, 146.0, 0.0, via, at + 300);
                let what = format!("{on:?} {kept} {via}");
                assert_eq!(core.active_vessel(on.role()), None, "{what}");
                let out = on.hold(&mut core, 20.0, at + 2_300, at + 4_000);
                assert_eq!(on.net(&out), None, "{what}");
            }
        }
    }
}

/// A knock on a tared vessel isn't a re-zero: it keeps its net and its total.
#[test]
fn a_knock_on_a_tared_vessel_changes_nothing() {
    for on in On::BOTH {
        let mut core = on.core();
        on.hold(&mut core, 0.0, 0, 1_200);
        on.hold(&mut core, 180.0, 1_300, 2_800);
        on.hold(&mut core, 280.0, 2_900, 4_400);
        on.tare(&mut core);
        on.hold(&mut core, 0.0, 4_500, 6_000);
        on.hold(&mut core, 7.0, 6_100, 6_200);
        on.hold(&mut core, 0.0, 6_300, 8_000);
        let out = on.hold(&mut core, 20.0, 8_100, 10_000);
        near(on.net(&out), 120.0, &format!("{on:?}"));
        near(last_measure(&out).unwrap().vessel_total_g, 120.0, "total");
    }
}

/// The re-zero rule never runs in a shot or hot water: the same readings that
/// end the net at rest leave the vessel and its net as they were.
#[test]
fn an_unseen_zero_in_a_session_moves_no_net() {
    for state in [4, 6] {
        for settled in [true, false] {
            let (mut core, at) = jug_at_46(On::Cup, true);
            core.set_auto_tare(false);
            core.on_notification(Source::De1State, &[2, 0], at);
            core.on_notification(Source::De1State, &[state, 5], at + 50);
            assert!(core.session.is_some(), "state {state}");
            if !settled {
                hold(&mut core, 146.0, at + 100, at + 400);
            }
            let out = hold(&mut core, 0.0, at + 500, at + 2_500);
            assert!(vessel_changes(&out).is_empty(), "{state} {settled}");
            near(On::Cup.net(&out), -46.0, "the jug's net, unmoved");
        }
    }
}

/// A tare Crema sent and saw land carries what the vessel holds, through 23 g
/// or not, and its total stays known.
#[test]
fn a_tare_seen_landing_is_never_an_unseen_zero() {
    for on in On::BOTH {
        for via in [false, true] {
            let (mut core, at) = jug_at_46(on, true);
            on.hold(&mut core, 146.0, at, at + 1_900);
            on.tare(&mut core);
            reach(on, &mut core, 146.0, 0.0, via, at + 2_000);
            let out = on.hold(&mut core, 20.0, at + 4_000, at + 6_000);
            near(on.net(&out), 120.0, &format!("{on:?} via {via}"));
            near(last_measure(&out).unwrap().vessel_total_g, 120.0, "total");
        }
    }
}

// ── A remote's pick (#677) ──────────────────────────────────────────────────

/// Both scales on a hub, with the glass, the dosing cup, one for
/// either scale and a deleted mug.
fn hub_with_scales(auto_tare: bool) -> CremaCore {
    let mut mug = container("container:mug", 300.0, ContainerShape::Mug, None);
    mug.deleted_at = Some(1);
    let cup = container("container:cup", 42.6, ContainerShape::DoseCup, None);
    let mut any = container("container:any", 410.0, ContainerShape::Mug, None);
    any.usual_scale = de1_domain::UsualScale::Any;
    let mut core = core_with(vec![glass(), jug(), cup, mug, any], auto_tare);
    assert!(core.connect_dose_scale("BOOKOO_SC", &[]).is_some());
    core
}

/// The glass on the cup scale and the DE1 in `state`, from 4.45 s.
fn hub_in(state: [u8; 2], auto_tare: bool) -> CremaCore {
    let mut core = hub_with_scales(auto_tare);
    place(&mut core, 180.0, 0);
    hold(&mut core, 180.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &state, 4_500);
    core
}

#[test]
fn a_remotes_pick_is_refused_with_the_reason() {
    use crate::relayed_vessel::{
        PICK_REFUSED_HOT_WATER, PICK_REFUSED_NO_SCALE, PICK_REFUSED_OTHER_SCALE, PICK_REFUSED_SHOT,
        PICK_REFUSED_UNKNOWN,
    };
    let (cup, dose) = (ScaleRole::Cup, ScaleRole::Dose);
    let (jug, any) = (Some("container:jug"), Some("container:any"));
    // A shot, from heating to pouring, and hot water: whatever the pick is.
    for (state, why) in [
        ([4, 1], PICK_REFUSED_SHOT),
        ([4, 5], PICK_REFUSED_SHOT),
        ([6, 5], PICK_REFUSED_HOT_WATER),
    ] {
        let mut core = hub_in(state, false);
        for id in [jug, None, Some("container:glass"), Some("container:gone")] {
            assert_eq!(core.hub_pick_container(cup, id, true), Err(why), "{id:?}");
        }
        assert_eq!(core.active_vessel(cup).as_deref(), Some("container:glass"));
        // The dose scale is nobody's then.
        assert!(core.hub_pick_container(dose, any, true).is_ok());
    }
    let mut core = hub_in([2, 0], false);
    for role in [cup, dose] {
        for id in [jug, None] {
            assert_eq!(
                core.hub_pick_container(role, id, false),
                Err(PICK_REFUSED_NO_SCALE)
            );
        }
        for id in ["container:gone", "container:mug", ""] {
            assert_eq!(
                core.hub_pick_container(role, Some(id), true),
                Err(PICK_REFUSED_UNKNOWN)
            );
        }
    }
    // Only what the hub's own picker lists for that scale.
    for (role, id) in [(cup, "container:cup"), (dose, "container:jug")] {
        assert_eq!(
            core.hub_pick_container(role, Some(id), true),
            Err(PICK_REFUSED_OTHER_SCALE)
        );
    }
    assert!(
        core.hub_pick_container(dose, Some("container:cup"), true)
            .is_ok()
    );
    assert_eq!(core.active_vessel(cup).as_deref(), Some("container:glass"));
    // Else it is the hub's own pick.
    let out = core.hub_pick_container(cup, jug, true).expect("picked");
    assert_eq!(
        vessel_changes(&out),
        [(Some("container:jug".into()), VesselSource::Picked)]
    );
    assert!(core.hub_pick_container(cup, None, true).is_ok());
    assert_eq!(core.active_vessel(cup), None);
}

/// No pick writes to a scale, at once or on the readings after it: whatever
/// is on it, whatever the DE1 does, with auto-tare on or off.
#[test]
fn no_pick_ever_writes_to_a_scale() {
    let ids = [
        None,
        Some("container:glass"),
        Some("container:jug"),
        Some("container:cup"),
        Some("container:any"),
        Some("container:mug"),
    ];
    for auto_tare in [true, false] {
        for state in [[2, 0], [4, 1], [4, 5], [5, 7], [6, 5]] {
            for role in [ScaleRole::Cup, ScaleRole::Dose] {
                for id in ids {
                    // What the core writes on its own here, with no pick.
                    let mut plain = hub_in(state, auto_tare);
                    let mut core = hub_in(state, auto_tare);
                    let what = format!("{role:?} {id:?} {state:?} auto-tare {auto_tare}");
                    if let Ok(out) = core.hub_pick_container(role, id, true) {
                        assert!(out.commands.is_empty(), "{what}: {:?}", out.commands);
                    }
                    let after = |core: &mut CremaCore| {
                        let mut wrote = hold(core, 180.0, 4_600, 6_600).commands;
                        wrote.extend(hold(core, 230.0, 6_700, 8_700).commands);
                        wrote
                    };
                    assert_eq!(after(&mut core), after(&mut plain), "{what}");
                }
            }
        }
    }
}

/// A pick refused during the shot leaves its weight stop where it was.
#[test]
fn a_pick_refused_in_a_shot_leaves_its_stop() {
    let stop = |picks: bool| {
        let mut core = hub_in([4, 5], false);
        if picks {
            for id in [None, Some("container:jug"), Some("container:glass")] {
                assert!(core.hub_pick_container(ScaleRole::Cup, id, true).is_err());
            }
        }
        assert!((core.saw_zero_offset_g - 180.0).abs() < 0.05);
        pour_until_stop(&mut core, 180.0, 4_600).expect("a stop")
    };
    assert_eq!(stop(true), stop(false));
    assert_eq!(stop(true).0, StopReason::Weight);
}

/// The glass tared on the cup scale with `grams` measured into it since, by
/// 6 s, with auto-tare as given, and 18 g on the dose scale.
fn hub_measured(grams: f32, auto_tare: bool) -> CremaCore {
    let mut core = hub_with_scales(auto_tare);
    place(&mut core, 180.0, 0);
    core.set_step_measure(
        ScaleRole::Cup,
        Some(add(60.0, Contents::Other("syrup".into()))),
    );
    core.tare_scale();
    hold(&mut core, 0.0, 2_800, 4_200);
    dose_hold(&mut core, 60.6, 4_210, 5_810);
    hold(&mut core, grams, 5_900, 7_500);
    core
}

/// A shot from 9.2 s with `grams` already on the scale: every output, with 2 g/s
/// of coffee until well past the 36 g target, whatever stops it.
fn shot_over(core: &mut CremaCore, grams: f32) -> Vec<CoreOutput> {
    let mut out = vec![hold(core, grams, 7_600, 9_100)];
    out.push(core.on_notification(Source::De1State, &[2, 0], 9_150));
    out.push(core.on_notification(Source::De1State, &[4, 5], 9_200));
    let mut g = grams;
    for t in (9_300..31_000).step_by(100) {
        g += 0.2;
        #[expect(clippy::cast_possible_truncation, reason = "a small sample clock")]
        let clock = (t / 8) as u16;
        out.push(core.on_notification(Source::De1ShotSample, &sample(clock), t));
        out.push(core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1));
    }
    out
}

/// The container already on the scale, picked again just before a shot: it is
/// the same one, with what was measured into it and its zero, so the weight
/// stop stays on. The pick still answers "Tall glass, or Mug?".
#[test]
fn the_same_container_picked_again_keeps_the_weight_stop() {
    let glass_id = Some("container:glass");
    for relayed in [false, true] {
        let mut core = core_with(vec![glass()], false);
        place(&mut core, 180.0, 0);
        hold(&mut core, 180.0, 2_800, 4_400);
        for _ in 0..2 {
            let out = if relayed {
                core.hub_pick_container(ScaleRole::Cup, glass_id, true)
                    .expect("picked")
            } else {
                core.pick_container(ScaleRole::Cup, glass_id)
            };
            assert_eq!(
                vessel_changes(&out),
                [(Some("container:glass".into()), VesselSource::Picked)]
            );
        }
        // Within the second a new steady window would take.
        let on = hold(&mut core, 180.0, 4_500, 4_600);
        assert!(last_measure(&on).is_some(), "its measure is told again");
        core.on_notification(Source::De1State, &[2, 0], 4_650);
        core.on_notification(Source::De1State, &[4, 5], 4_700);
        assert_eq!(core.weight_stop_blocked_by(), None, "relayed {relayed}");
        let (reason, coffee) = pour_until_stop(&mut core, 180.0, 4_800).expect("a stop");
        assert_eq!(reason, StopReason::Weight);
        assert!((34.0..=36.5).contains(&coffee), "{coffee} g");
    }
    // What was measured into it stays, and with it the stop.
    for grams in [4.0, 60.0] {
        let mut core = hub_measured(grams, false);
        core.pick_container(ScaleRole::Cup, glass_id);
        let on = hold(&mut core, grams, 7_600, 7_700);
        let total = last_measure(&on).expect("its measure").vessel_total_g;
        assert!((total.expect("known") - grams).abs() < 0.2, "{total:?}");
        core.on_notification(Source::De1State, &[2, 0], 7_750);
        core.on_notification(Source::De1State, &[4, 5], 7_800);
        assert_eq!(core.weight_stop_blocked_by(), None, "{grams} g");
        let (_, coffee) = pour_until_stop(&mut core, grams, 7_900).expect("a stop");
        assert!((34.0..=36.5).contains(&coffee), "{grams} g: {coffee} g");
    }
    // Edited since, it is taken again, with its new empty weight.
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    let mut edited = glass();
    edited.empty_g = 170.0;
    core.set_containers(vec![edited]);
    core.pick_container(ScaleRole::Cup, glass_id);
    let on = hold(&mut core, 180.0, 2_800, 4_400);
    assert!((nets(&on).last().unwrap().unwrap() - 10.0).abs() < 0.2);
}

/// A remote's pick is the hub's own, to the byte: the same output, and the
/// same shot after it, on both scales, whatever is picked, over and under the
/// 5 g a shot takes for an empty cup.
#[test]
fn a_remotes_pick_does_what_the_hubs_own_does() {
    let ids = |role| match role {
        ScaleRole::Dose => [None, Some("container:cup"), Some("container:any")],
        _ => [None, Some("container:glass"), Some("container:any")],
    };
    for auto_tare in [true, false] {
        for grams in [0.0, 4.0, 60.0] {
            for role in [ScaleRole::Cup, ScaleRole::Dose] {
                for id in ids(role) {
                    let what = format!("{role:?} {id:?} {grams} g auto-tare {auto_tare}");
                    let mut own = hub_measured(grams, auto_tare);
                    let mut relayed = hub_measured(grams, auto_tare);
                    let picked = own.pick_container(role, id);
                    assert_eq!(
                        relayed.hub_pick_container(role, id, true),
                        Ok(picked),
                        "{what}"
                    );
                    for role in [ScaleRole::Cup, ScaleRole::Dose] {
                        assert_eq!(
                            relayed.active_vessel(role),
                            own.active_vessel(role),
                            "{what}"
                        );
                    }
                    let shot = shot_over(&mut own, grams);
                    assert_eq!(shot_over(&mut relayed, grams), shot, "{what}");
                    // The pour does reach the weight stop, where there is one.
                    if !auto_tare && grams < 5.0 {
                        let stops: Vec<_> = shot.iter().flat_map(stop_reasons).collect();
                        assert_eq!(stops.first(), Some(&StopReason::Weight), "{what}");
                    }
                }
            }
        }
    }
}

/// A pick with more than 5 g measured in turns the weight stop off for the
/// shot (auto-tare off), and the remote's own core says so in the hub's words.
#[test]
fn a_remote_hears_that_a_pick_turned_the_weight_stop_off() {
    let notice = |out: &[CoreOutput]| {
        out.iter()
            .flat_map(|o| &o.events)
            .filter_map(|e| match e {
                Event::StopTargetsArmed {
                    armed: true,
                    weight,
                    weight_blocked,
                    weight_blocked_note,
                    ..
                } => Some((*weight, weight_blocked.clone(), weight_blocked_note.clone())),
                _ => None,
            })
            .next_back()
            .expect("the shot's stops")
    };
    for id in [None, Some("container:jug")] {
        let mut hub = hub_measured(60.0, false);
        assert!(hub.hub_pick_container(ScaleRole::Cup, id, true).is_ok());
        let mut remote = core_with(Vec::new(), false);
        remote.set_read_only(true);
        place(&mut remote, 180.0, 0);
        hold(&mut remote, 0.0, 2_800, 4_200);
        hold(&mut remote, 60.0, 5_900, 7_500);
        let on_hub = notice(&shot_over(&mut hub, 60.0));
        assert_eq!(on_hub.1.as_deref(), Some("scale-not-tared"), "{id:?}");
        assert!(on_hub.2.is_some());
        assert_eq!(notice(&shot_over(&mut remote, 60.0)), on_hub, "{id:?}");
    }
}

// ── The software zero is the shot's until its weight settles ────────────────

/// What a shot with 200 g of cup zeroed in software was completed with.
#[derive(Debug)]
struct LateCup {
    core: CremaCore,
    /// The app's own stop, and the coffee in the cup then.
    stopped: (StopReason, f32),
    /// The end of the last reading fed.
    at: u64,
}

/// A 200 g cup set down just after first flow, auto-tare on: the untared-cup
/// guard zeroes it in software and the shot stops on net weight.
fn late_cup() -> LateCup {
    let mut core = core_with(Vec::new(), true);
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.on_notification(Source::De1State, &[4, 5], 50);
    hold(&mut core, 0.0, 100, 1_500);
    let out = hold(&mut core, 200.0, 1_600, 3_000);
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::SawAutoZeroed { .. })),
        "zeroed in software"
    );
    let from = 3_100;
    let stopped = pour_until_stop(&mut core, 200.0, from).expect("a stop");
    let at = from + 1_000 + (stopped.1 * 500.0) as u64;
    LateCup { core, stopped, at }
}

/// The weights the live number and the curve read.
fn weights(out: &CoreOutput) -> Vec<f32> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::ScaleReading { weight, .. } => Some(*weight),
            _ => None,
        })
        .collect()
}

fn completed(out: &CoreOutput) -> Option<(Option<f32>, Option<f32>)> {
    out.events.iter().find_map(|e| match e {
        Event::ShotCompleted {
            peak_weight,
            final_weight,
            ..
        } => Some((*peak_weight, *final_weight)),
        _ => None,
    })
}

/// The shot is saved with the coffee, never the cup: its yield, its peak and
/// the live number while the drip settles. Then the zero goes, so the next
/// reading is the scale's own, with no flow made of the step.
#[test]
fn a_cup_zeroed_in_software_is_not_saved_as_coffee() {
    let LateCup {
        mut core,
        stopped: (reason, coffee),
        at,
    } = late_cup();
    assert_eq!(reason, StopReason::Weight);
    let settled = 200.0 + coffee + 1.5;
    core.on_notification(Source::De1State, &[2, 0], at + 100);
    let mut t = at + 200;
    let (peak, last) = loop {
        let out = hold(&mut core, settled, t, t);
        for w in weights(&out) {
            assert!(w < 40.0, "the live number in the settle: {w}");
        }
        if let Some(done) = completed(&out) {
            break done;
        }
        t += 100;
        assert!(t < at + 5_000, "the shot completes");
    };
    let last = last.expect("a final weight");
    assert!((last - (coffee + 1.5)).abs() < 0.3, "saved {last}");
    assert!(peak.expect("a peak") < 40.0, "peak {peak:?}");
    let stored = core
        .take_stored_shot(ShotCaptureContext::default())
        .expect("the stored shot");
    assert_eq!(stored.metadata.yield_out, Some(last));
    let after = hold(&mut core, settled, t + 100, t + 300);
    for e in &after.events {
        if let Event::ScaleReading { weight, flow, .. } = e {
            assert!((weight - settled).abs() < 0.05, "the scale's own: {weight}");
            assert!(flow.abs() < 0.1, "no flow from the step: {flow}");
        }
    }
}

/// The same for the vessel zero of an espresso with auto-tare off.
#[test]
fn a_vessel_zeroed_at_the_open_is_not_saved_as_coffee() {
    let mut core = core_with(vec![glass()], false);
    place(&mut core, 180.0, 0);
    hold(&mut core, 180.0, 2_800, 4_400);
    core.on_notification(Source::De1State, &[2, 0], 4_450);
    core.on_notification(Source::De1State, &[4, 5], 4_500);
    let (_, coffee) = pour_until_stop(&mut core, 180.0, 4_600).expect("a stop");
    let at = 5_600 + (coffee * 500.0) as u64;
    core.on_notification(Source::De1State, &[2, 0], at + 100);
    let out = hold(&mut core, 181.0 + coffee, at + 200, at + 4_000);
    let last = completed(&out).and_then(|(_, w)| w).expect("a weight");
    assert!((last - (coffee + 1.0)).abs() < 0.3, "saved {last}");
}

/// A cup lifted in the settle keeps the coffee's weight.
#[test]
fn a_zeroed_cup_lifted_in_the_settle_keeps_its_weight() {
    let LateCup {
        mut core,
        stopped: (_, coffee),
        at,
    } = late_cup();
    core.on_notification(Source::De1State, &[2, 0], at + 100);
    hold(&mut core, 201.0 + coffee, at + 200, at + 1_100);
    assert!(core.post_shot_settle.is_some(), "still settling");
    let out = hold(&mut core, 0.0, at + 1_200, at + 3_000);
    assert_eq!(weights(&out).last().copied(), Some(0.0), "an empty scale");
    let last = completed(&out).and_then(|(_, w)| w).expect("a weight");
    assert!((last - (coffee + 1.0)).abs() < 0.5, "saved {last}");
    assert_eq!(core.saw_zero_offset_g, 0.0);
}

/// A scale that drops and comes back in the settle still weighs this cup.
#[test]
fn a_scale_back_in_the_settle_reads_the_zeroed_cup_net() {
    let LateCup {
        mut core,
        stopped: (_, coffee),
        at,
    } = late_cup();
    core.on_notification(Source::De1State, &[2, 0], at + 100);
    core.disconnect_scale();
    core.connect_scale("BOOKOO_SC", &[]);
    let out = hold(&mut core, 201.0 + coffee, at + 400, at + 4_000);
    let last = completed(&out).and_then(|(_, w)| w).expect("a weight");
    assert!(last < 40.0, "saved {last}");
}

/// Hot water or another shot begun in the settle: the shot is saved with its
/// coffee first, and the zero doesn't follow into what comes next.
#[test]
fn the_zero_ends_with_its_shot_when_the_next_flow_cuts_the_settle() {
    for (what, state) in [("water", [6, 5]), ("espresso", [4, 5])] {
        let LateCup {
            mut core,
            stopped: (_, coffee),
            at,
        } = late_cup();
        core.on_notification(Source::De1State, &[2, 0], at + 100);
        // The drip goes on, so the settle stays open.
        let mut t = at + 200;
        let mut g = 200.0 + coffee;
        while core.post_shot_settle.is_none() || t < at + 700 {
            hold(&mut core, g, t, t);
            t += 100;
            g += 0.2;
            assert!(t < at + 3_000, "the settle opens");
        }
        hold(&mut core, g, t, t);
        assert!(core.post_shot_settle.is_some(), "{what}: still settling");
        let out = core.on_notification(Source::De1State, &state, t + 50);
        let last = completed(&out).and_then(|(_, w)| w).expect("a weight");
        assert!(last < 40.0, "{what}: saved {last}");
        assert_eq!(core.saw_zero_offset_g, 0.0, "{what}");
        if what == "water" {
            // The step detector reads on from the scale's own zero, or the
            // cup would look like a load set down in the pour.
            let last = core.weight_gate.last_accepted().expect("a reading");
            assert!((last - g).abs() < 0.05, "{what}: {last} of {g}");
        }
    }
}

// ── A cup that usually holds coffee ─────────────────────────────────────────

/// A glass on the cup scale, and everything the core put out over a script of
/// loads and shots. The scale zeroes when the core tares it.
struct Bench {
    core: CremaCore,
    /// What the scale zeroed, grams of gross.
    zero: f32,
    at: u64,
    /// Every output, in order: its events and its commands.
    outs: Vec<CoreOutput>,
    /// What refused the weight stop at each open.
    blocked: Vec<Option<&'static str>>,
}

impl Bench {
    fn new(usual: Option<Contents>, auto_tare: bool) -> Self {
        let mut c = glass();
        c.usual_contents = usual;
        let mut b = Self {
            core: core_with(vec![c], auto_tare),
            zero: 0.0,
            at: 0,
            outs: Vec::new(),
            blocked: Vec::new(),
        };
        b.hold(0.0, 1_200);
        b.hold(180.0, 3_000);
        b
    }

    fn state(&mut self, s: [u8; 2]) {
        let o = self.core.on_notification(Source::De1State, &s, self.at);
        self.outs.push(o);
        self.at += 50;
    }

    fn read(&mut self, gross: f32) {
        let g = bookoo(gross - self.zero);
        let o = self.core.on_notification(Source::ScaleWeight, &g, self.at);
        if o.commands
            .iter()
            .any(|c| matches!(c, Command::WriteScale { .. }))
        {
            self.zero = gross;
        }
        self.outs.push(o);
        self.at += 100;
    }

    fn hold(&mut self, gross: f32, ms: u64) {
        for _ in 0..ms / 100 {
            self.read(gross);
        }
    }

    /// Preheat, `coffee` grams onto `gross` at 2 g/s, and the settle.
    fn shot(&mut self, gross: f32, coffee: f32) {
        self.state([2, 0]);
        self.state([4, 2]);
        self.hold(gross, 1_500);
        self.state([4, 5]);
        self.blocked.push(self.core.weight_stop_blocked_by());
        for i in 0..=(coffee / 0.2).ceil() as u16 {
            let s = sample((self.at / 8) as u16);
            let o = self
                .core
                .on_notification(Source::De1ShotSample, &s, self.at);
            self.outs.push(o);
            self.read(gross + (f32::from(i) * 0.2).min(coffee));
        }
        self.state([2, 0]);
        self.hold(gross + coffee, 1_500);
        self.at += 3_500;
        let o = self.core.on_tick(self.at);
        self.outs.push(o);
        self.hold(gross + coffee, 2_000);
    }

    fn ledger(&self) -> Vec<(Contents, f32)> {
        ledger_g(&self.outs.iter().rev().find_map(last_measure).unwrap())
    }

    fn stops(&self) -> Vec<StopReason> {
        self.outs.iter().flat_map(stop_reasons).collect()
    }
}

type Script = fn(&mut Bench);

/// Usually coffee is a label. In every case the cup does exactly what one
/// with nothing set does: the same measures and ledger, the same commands in
/// the same order, and the same stops.
#[test]
fn a_coffee_cup_does_what_an_unset_one_does() {
    let cases: [(&str, Script, &[f32]); 6] = [
        ("one shot past its target", |b| b.shot(180.0, 40.0), &[40.0]),
        (
            "two shots",
            |b| {
                b.shot(180.0, 34.0);
                b.shot(214.0, 30.0);
            },
            &[34.0, 30.0],
        ),
        (
            "ice first",
            |b| {
                b.hold(280.0, 1_500);
                b.shot(280.0, 34.0);
                b.shot(314.0, 30.0);
            },
            &[34.0, 30.0],
        ),
        (
            "pressed before the shot",
            |b| {
                b.hold(240.0, 1_500);
                b.hold(180.0, 1_500);
                b.shot(180.0, 34.0);
                b.shot(214.0, 40.0);
            },
            &[34.0, 40.0],
        ),
        (
            "coffee taken out between shots",
            |b| {
                b.shot(180.0, 34.0);
                b.hold(204.0, 1_500);
                b.shot(204.0, 20.0);
                b.shot(224.0, 40.0);
            },
            &[34.0, 20.0, 40.0],
        ),
        (
            "put back just before the open",
            |b| {
                b.hold(0.0, 2_000);
                b.hold(180.0, 300);
                b.shot(180.0, 34.0);
                b.shot(214.0, 40.0);
            },
            &[34.0, 40.0],
        ),
    ];
    for auto_tare in [true, false] {
        for (name, script, shots) in &cases {
            let run = |usual| {
                let mut b = Bench::new(usual, auto_tare);
                script(&mut b);
                b
            };
            let (unset, coffee) = (run(None), run(Some(Contents::Beverage)));
            let what = format!("{name}, auto-tare {auto_tare}");
            assert_eq!(coffee.ledger(), unset.ledger(), "{what}");
            assert_eq!(coffee.blocked, unset.blocked, "{what}");
            assert_eq!(coffee.stops(), unset.stops(), "{what}");
            // And everything else, in order.
            assert_eq!(coffee.outs, unset.outs, "{what}");
            let want: Vec<_> = shots.iter().map(|g| (Contents::Beverage, *g)).collect();
            assert_eq!(coffee.ledger(), want, "{what}");
        }
    }
}
