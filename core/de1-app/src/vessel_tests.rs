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
