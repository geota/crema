//! The stop targets come from the desired profile (`DESIGN.md` §3.10, #314,
//! #318): the yield is the Quick Controls yield or the profile's, the volume
//! limit is the profile's, and the dot turns back on for each new profile.
#![allow(clippy::cast_precision_loss)]

use std::time::Duration;

use de1_domain::{BrewDefaults, CremaProfile, CupChanges, HotWaterDose, HotWaterMode};

use crate::scale_trust_tests::{bookoo, sample};
use crate::{CremaCore, Event, Source, SteamHotWaterTargets};

/// A library profile `id` with its own `yield_g` and `volume_ml` limit.
fn profile(id: &str, yield_g: f32, volume_ml: u16) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        yield_out: yield_g,
        max_total_volume_ml: volume_ml,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
}

/// Quick Controls with the yield dialled to `g`.
fn dial(g: f32) -> CupChanges {
    CupChanges {
        yield_g: Some(g),
        ..CupChanges::default()
    }
}

/// A core with a reporting scale.
fn with_scale() -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core
}

fn weight(core: &CremaCore) -> Option<f32> {
    core.stop_targets_projection().1.weight
}

/// #314: dial 40 g on a 36 g profile, then Reset the dial, then pick a 30 g
/// profile. The stop follows what the desired profile says each time, with no
/// separate push from the shell.
#[test]
fn the_weight_target_follows_the_desired_profile() {
    let mut core = with_scale();
    let p36 = profile("p36", 36.0, 0);
    core.set_desired_profile(Some(&p36), &dial(40.0), Duration::ZERO);
    assert_eq!(weight(&core), Some(40.0), "the dial wins");
    core.set_desired_profile(Some(&p36), &CupChanges::default(), Duration::ZERO);
    assert_eq!(weight(&core), Some(36.0), "Reset: the profile's yield");
    core.set_desired_profile(
        Some(&profile("p30", 30.0, 0)),
        &CupChanges::default(),
        Duration::ZERO,
    );
    assert_eq!(weight(&core), Some(30.0), "another profile");
    core.set_desired_profile(None, &CupChanges::default(), Duration::ZERO);
    assert_eq!(weight(&core), None, "no profile, no target");
}

/// The volume limit is the desired profile's; 0 is no limit.
#[test]
fn the_volume_limit_is_the_desired_profiles() {
    let mut core = CremaCore::new();
    core.set_desired_profile(
        Some(&profile("p", 36.0, 40)),
        &CupChanges::default(),
        Duration::ZERO,
    );
    assert_eq!(core.stop_targets_projection().1.volume, Some(40.0));
    core.set_desired_profile(
        Some(&profile("p", 36.0, 0)),
        &CupChanges::default(),
        Duration::ZERO,
    );
    assert_eq!(core.stop_targets_projection().1.volume, None);
}

/// A dial turned mid-shot moves the armed stop at once, not after the
/// upload's 500 ms settle (`DESIGN.md` §3.10).
#[test]
fn a_dial_turned_mid_shot_moves_the_armed_stop_at_once() {
    let mut core = with_scale();
    let p = profile("p", 36.0, 0);
    core.set_desired_profile(Some(&p), &CupChanges::default(), Duration::ZERO);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 150);
    core.on_notification(Source::De1ShotSample, &sample(20), 200);
    let armed = |core: &CremaCore| {
        core.auto_stop
            .as_ref()
            .and_then(|a| a.stop.targets().weight)
    };
    assert_eq!(armed(&core), Some(36.0));
    core.set_desired_profile(Some(&p), &dial(42.0), Duration::from_millis(300));
    assert_eq!(armed(&core), Some(42.0));
}

/// The dot is per profile: a dial change keeps it off, another profile turns
/// it back on. The target yield ignores it.
#[test]
fn another_profile_turns_the_dot_back_on() {
    let mut core = with_scale();
    let p = profile("p", 36.0, 0);
    core.set_desired_profile(Some(&p), &CupChanges::default(), Duration::ZERO);
    core.set_weight_target_disabled(true);
    core.set_desired_profile(Some(&p), &dial(38.0), Duration::ZERO);
    assert_eq!(weight(&core), None, "the same profile keeps the dot off");
    assert_eq!(
        core.effective_target_weight(),
        Some(38.0),
        "the yield ignores the dot"
    );
    core.set_desired_profile(
        Some(&profile("q", 30.0, 0)),
        &CupChanges::default(),
        Duration::ZERO,
    );
    assert_eq!(weight(&core), Some(30.0), "a new profile turns it on");
}

/// The hot-water ratio's basis is the desired yield too.
#[test]
fn the_hot_water_ratio_counts_from_the_desired_yield() {
    let mut core = CremaCore::new();
    let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
        steam_temp_c: 148.0,
        steam_timeout_s: 12.0,
        hot_water_temp_c: 80.0,
        hot_water: HotWaterDose {
            mode: HotWaterMode::Ratio,
            ratio: 3.0,
            ..HotWaterDose::default()
        },
    });
    let ml = |core: &CremaCore| core.hot_water_target().and_then(|t| t.volume_ml);
    core.set_desired_profile(Some(&profile("p", 30.0, 0)), &dial(40.0), Duration::ZERO);
    assert_eq!(ml(&core), Some(120.0));
    core.set_desired_profile(
        Some(&profile("p", 30.0, 0)),
        &CupChanges::default(),
        Duration::ZERO,
    );
    assert_eq!(ml(&core), Some(90.0));
}

/// A mirror holds a desired profile it never uploads: once the settle has
/// passed, a tick asks for no wake in the past, which a shell's timer would
/// answer at once, forever.
#[test]
fn a_settle_that_cannot_upload_asks_for_no_past_wake() {
    let mut core = CremaCore::new();
    core.set_read_only(true);
    core.link.settled = true;
    core.on_notification(Source::De1State, &[2, 0], 0);
    core.set_desired_profile(
        Some(&profile("p", 36.0, 0)),
        &CupChanges::default(),
        Duration::from_millis(10),
    );
    for now in [600u64, 601, 602, 1_600] {
        let past = core
            .on_tick(now)
            .events
            .iter()
            .any(|e| matches!(e, Event::WakeAt { at_ms } if *at_ms <= now as f64));
        assert!(!past, "a wake at or before {now} ms");
    }
}

/// A shot of a 36 g profile, flowing, with its stop armed.
fn shot_running(core: &mut CremaCore, p: &CremaProfile) {
    core.set_desired_profile(Some(p), &CupChanges::default(), Duration::ZERO);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 150);
    core.on_notification(Source::De1ShotSample, &sample(20), 200);
}

fn armed(core: &CremaCore) -> Option<f32> {
    core.auto_stop
        .as_ref()
        .and_then(|a| a.stop.targets().weight)
}

/// REVIEW-401 S1: the machine keeps running the profile it was given, so a
/// pick of another profile mid-shot (here one with no yield) leaves the
/// running shot's stop, and its dot, as they were; the pick takes over when
/// the shot ends.
#[test]
fn a_profile_picked_mid_shot_waits_for_the_shots_end() {
    let mut core = with_scale();
    let p36 = profile("p36", 36.0, 0);
    shot_running(&mut core, &p36);
    assert_eq!(armed(&core), Some(36.0));
    let none = profile("none", 0.0, 0);
    core.set_desired_profile(
        Some(&none),
        &CupChanges::default(),
        Duration::from_millis(300),
    );
    assert_eq!(armed(&core), Some(36.0), "the running shot keeps its stop");
    assert_eq!(core.effective_target_weight(), Some(36.0));
    // The shot ends: the pick takes over.
    core.on_notification(Source::De1State, &[2, 0], 5_000);
    core.on_tick(9_000);
    assert_eq!(
        core.effective_target_weight(),
        None,
        "the picked profile has none"
    );
}

/// The dot a user turned off for the running shot stays off through a pick
/// of another profile, and turns on when the shot ends.
#[test]
fn a_pick_mid_shot_leaves_the_dot_until_the_shots_end() {
    let mut core = with_scale();
    shot_running(&mut core, &profile("p36", 36.0, 0));
    core.set_weight_target_disabled(true);
    assert_eq!(armed(&core), None);
    core.set_desired_profile(
        Some(&profile("q", 30.0, 0)),
        &CupChanges::default(),
        Duration::from_millis(300),
    );
    assert!(
        core.user_session.weight_target_disabled,
        "the dot stays off"
    );
    assert_eq!(armed(&core), None);
    core.on_notification(Source::De1State, &[2, 0], 5_000);
    core.on_tick(9_000);
    assert!(
        !core.user_session.weight_target_disabled,
        "another profile turns it on"
    );
    assert_eq!(core.effective_target_weight(), Some(30.0));
}

/// Back on the running profile mid-shot, its dial applies at once again.
#[test]
fn picking_the_running_profile_back_mid_shot_takes_its_dial() {
    let mut core = with_scale();
    let p36 = profile("p36", 36.0, 0);
    shot_running(&mut core, &p36);
    core.set_desired_profile(
        Some(&profile("q", 30.0, 0)),
        &CupChanges::default(),
        Duration::from_millis(300),
    );
    core.set_desired_profile(Some(&p36), &dial(40.0), Duration::from_millis(400));
    assert_eq!(armed(&core), Some(40.0));
}

/// The hot-water ratio's basis is for the next pour: a pick mid-shot moves it
/// at once, while the running shot keeps its own stop.
#[test]
fn a_pick_mid_shot_moves_the_hot_water_basis_at_once() {
    let mut core = with_scale();
    let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
        steam_temp_c: 148.0,
        steam_timeout_s: 12.0,
        hot_water_temp_c: 80.0,
        hot_water: HotWaterDose {
            mode: HotWaterMode::Ratio,
            ratio: 3.0,
            ..HotWaterDose::default()
        },
    });
    shot_running(&mut core, &profile("p36", 36.0, 0));
    core.set_desired_profile(
        Some(&profile("q", 30.0, 0)),
        &CupChanges::default(),
        Duration::from_millis(300),
    );
    assert_eq!(armed(&core), Some(36.0));
    assert_eq!(core.hot_water_target().and_then(|t| t.basis_g), Some(30.0));
}

/// Run the shot `shot_running` opened to completion with the cup at `g`
/// grams, and return its disposition once the drip settle finalizes.
fn finish_at(core: &mut CremaCore, g: f32) -> de1_domain::ShotDisposition {
    core.on_notification(Source::ScaleWeight, &bookoo(g / 2.0), 400);
    // A steady cup, long enough for the smoothed weight to settle on it.
    for t in (600..=1_500).step_by(100) {
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 1_600);
    let out = core.on_tick(6_000);
    out.events
        .iter()
        .find_map(|e| match e {
            Event::ShotCompleted {
                disposition,
                final_weight,
                ..
            } => {
                assert!(
                    final_weight.is_some_and(|w| (w - g).abs() < 0.5),
                    "{final_weight:?}"
                );
                Some(*disposition)
            }
            _ => None,
        })
        .expect("a ShotCompleted event")
}

/// Decenza #2221: a 1.5 s group rinse that drips 6 g onto the scale is
/// under a third of a 32 g target, so it is discarded, not saved as a shot.
#[test]
fn a_rinse_light_against_its_target_is_discarded() {
    let mut core = with_scale();
    shot_running(&mut core, &profile("p", 32.0, 0));
    assert_eq!(
        finish_at(&mut core, 6.0),
        de1_domain::ShotDisposition::DiscardAborted
    );
}

/// The live target judges: 32 g lowered to 22 g mid-shot and stopped at 9 g
/// is over a third of 22 g, so it is kept.
#[test]
fn the_aborted_rule_judges_the_live_target() {
    let mut core = with_scale();
    let p = profile("p", 32.0, 0);
    shot_running(&mut core, &p);
    core.set_desired_profile(Some(&p), &dial(22.0), Duration::from_millis(300));
    assert_eq!(
        finish_at(&mut core, 9.0),
        de1_domain::ShotDisposition::Record
    );
}

/// No weight target keeps the 5 g floor: 6 g is kept, 4 g discarded.
#[test]
fn no_weight_target_keeps_the_five_gram_floor() {
    for (g, want) in [
        (6.0, de1_domain::ShotDisposition::Record),
        (4.0, de1_domain::ShotDisposition::DiscardAborted),
    ] {
        let mut core = with_scale();
        core.set_stop_on_weight(false);
        shot_running(&mut core, &profile("p", 32.0, 0));
        assert_eq!(finish_at(&mut core, g), want, "{g} g");
    }
}
