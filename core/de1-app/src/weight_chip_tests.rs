//! Brew's weight tile through the real core (#666): its shot phases follow
//! the core's own shot start and completion and the cup-scale readings; a
//! remote's relayed dose follow decides whether there is a dose scale. The
//! rule's edges are the conformance vectors (`weight_chip.json`).

use std::time::Duration;

use de1_domain::{BrewDefaults, CupChanges, WeightChipShows};

use crate::dose_follow::DoseFollowStatus;
use crate::scale_trust_tests::bookoo;
use crate::*;

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn core_with_dose_scale() -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    let profile = de1_domain::blank_profile(&BrewDefaults::default());
    core.set_desired_profile(Some(&profile), &CupChanges::default(), ms(0));
    assert!(core.connect_dose_scale("BOOKOO_SC", &[]).is_some());
    core
}

fn shows(core: &CremaCore, now: u64) -> WeightChipShows {
    core.weight_chip(now, false, false, None).shows
}

/// A scale-less shot: Espresso at `start`, Idle at `end`.
fn shot(core: &mut CremaCore, start: u64, end: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[4, 5], start);
    core.on_notification(Source::De1State, &[2, 0], end)
}

fn completed(out: &CoreOutput) -> bool {
    out.events
        .iter()
        .any(|e| matches!(e, Event::ShotCompleted { .. }))
}

#[test]
fn a_shot_moves_the_tile_to_the_cup_and_back_after_30_s() {
    let mut core = core_with_dose_scale();
    assert_eq!(shows(&core, 0), WeightChipShows::Dose);
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    assert_eq!(shows(&core, 2_000), WeightChipShows::Cup);
    let out = core.on_notification(Source::De1State, &[2, 0], 12_000);
    assert!(completed(&out), "a scale-less shot completes at Idle");
    assert_eq!(shows(&core, 12_001), WeightChipShows::CupAfterShot);
    assert_eq!(shows(&core, 41_999), WeightChipShows::CupAfterShot);
    assert_eq!(shows(&core, 42_000), WeightChipShows::Dose);
}

#[test]
fn the_cup_coming_off_ends_the_after_shot_phase() {
    let mut core = core_with_dose_scale();
    assert!(completed(&shot(&mut core, 1_000, 12_000)));
    assert!(core.connect_scale("BOOKOO_SC", &[]).is_some());
    core.on_notification(Source::ScaleWeight, &bookoo(36.0), 13_000);
    assert_eq!(shows(&core, 13_000), WeightChipShows::CupAfterShot);
    // A tared cup lifted reads below zero.
    core.on_notification(Source::ScaleWeight, &bookoo(-212.4), 14_000);
    assert_eq!(shows(&core, 14_000), WeightChipShows::Dose);
    // Put back: it stays on the dose until the next shot.
    core.on_notification(Source::ScaleWeight, &bookoo(36.0), 15_000);
    assert_eq!(shows(&core, 15_000), WeightChipShows::Dose);
}

#[test]
fn one_scale_or_a_recipe_run_is_todays_tile() {
    let mut core = CremaCore::new_app_start(1);
    assert_eq!(shows(&core, 0), WeightChipShows::Scale);
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    assert_eq!(shows(&core, 2_000), WeightChipShows::Scale);
    let dual = core_with_dose_scale();
    assert_eq!(
        dual.weight_chip(0, true, false, None).shows,
        WeightChipShows::Scale
    );
}

#[test]
fn a_dropped_dose_scale_is_gone_but_never_before_its_first_connect() {
    let mut core = core_with_dose_scale();
    let _ = core.disconnect_dose_scale();
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Stale);
    assert_eq!(shows(&core, 0), WeightChipShows::DoseGone);
    // A fresh launch with the dose scale remembered but not connected yet.
    assert_eq!(
        shows(&CremaCore::new_app_start(1), 0),
        WeightChipShows::Scale
    );
}

#[test]
fn on_a_remote_the_relayed_follow_decides() {
    // A remote's own core has no dose scale; the hub's follow says there is.
    let core = CremaCore::new_app_start(1);
    let relayed = |name: &str| {
        core.weight_chip(0, false, false, DoseFollowStatus::from_name(name))
            .shows
    };
    assert_eq!(relayed("Captured"), WeightChipShows::Dose);
    assert_eq!(relayed("Stale"), WeightChipShows::DoseGone);
    assert_eq!(relayed("Off"), WeightChipShows::Scale);
    assert_eq!(DoseFollowStatus::from_name("Nope"), None);
}

#[test]
fn a_de1_reset_keeps_the_after_shot_phase() {
    let mut core = core_with_dose_scale();
    assert!(completed(&shot(&mut core, 1_000, 12_000)));
    let _ = core.reset();
    assert_eq!(shows(&core, 13_000), WeightChipShows::CupAfterShot);
}
