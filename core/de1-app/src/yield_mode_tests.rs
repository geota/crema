//! The yield in grams or as a ratio (#658), through the core: a ratio target
//! resolves at the dose, the running shot's dose is frozen at its start, and
//! the hot-water ratio chains on the resolved yield.

use std::time::Duration;

use de1_domain::{
    BrewDefaults, BrewOverrides, CremaProfile, HotWaterDose, HotWaterMode, YieldMode,
};

use crate::scale_trust_tests::{bookoo, sample};
use crate::{CremaCore, Source, SteamHotWaterTargets};

/// A ratio-mode profile: `dose` g at 1:`ratio` (its `yield_out` kept equal).
fn ratio_profile(dose: f32, ratio: f32) -> CremaProfile {
    CremaProfile {
        id: "ratio".to_owned(),
        dose,
        yield_mode: YieldMode::Ratio,
        target_ratio: ratio,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
    .with_ratio_yield()
}

fn with_scale() -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core
}

fn dose(g: f32) -> BrewOverrides {
    BrewOverrides {
        dose: Some(g),
        ..BrewOverrides::default()
    }
}

fn armed(core: &CremaCore) -> Option<f32> {
    core.auto_stop
        .as_ref()
        .and_then(|a| a.stop.targets().weight)
}

/// The stop target follows a typed dose between shots.
#[test]
fn ratio_yield_follows_the_typed_dose() {
    let mut core = with_scale();
    let p = ratio_profile(18.0, 2.0);
    assert_eq!(p.yield_out, 36.0);
    core.set_desired_profile(Some(&p), &BrewOverrides::default(), Duration::ZERO);
    assert_eq!(core.effective_target_weight(), Some(36.0));
    core.set_desired_profile(Some(&p), &dose(20.0), Duration::ZERO);
    assert_eq!(core.effective_target_weight(), Some(40.0));
    core.set_desired_profile(Some(&p), &dose(18.6), Duration::ZERO);
    assert_eq!(core.effective_target_weight(), Some(37.2));
}

/// The dose at `ShotEvent::Started` is this shot's: a dose change during the
/// shot never moves its stop target, a ratio change does (as a yield change
/// always has).
#[test]
fn ratio_target_locks_dose_at_shot_start() {
    let mut core = with_scale();
    let p = ratio_profile(18.0, 2.0);
    core.set_desired_profile(Some(&p), &BrewOverrides::default(), Duration::ZERO);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 150);
    core.on_notification(Source::De1ShotSample, &sample(20), 200);
    assert_eq!(armed(&core), Some(36.0));
    // A dose typed during the shot: the running target stays.
    core.set_desired_profile(Some(&p), &dose(20.0), Duration::from_millis(300));
    assert_eq!(armed(&core), Some(36.0), "the dose is the shot's own");
    assert_eq!(core.effective_target_weight(), Some(36.0));
    // A ratio change during the shot moves it, at the shot's dose.
    let qc = BrewOverrides {
        dose: Some(20.0),
        ratio: Some(2.5),
        ..BrewOverrides::default()
    };
    core.set_desired_profile(Some(&p), &qc, Duration::from_millis(400));
    assert_eq!(armed(&core), Some(45.0), "18 g (the shot's) × 2.5");
    // The next pour's basis (hot water) is not frozen: it follows the dose now.
    assert_eq!(core.desired_target_yield(), Some(50.0));
}

/// A grams target ignores the dose, in a shot or out of it.
#[test]
fn a_grams_target_ignores_the_dose() {
    let mut core = with_scale();
    let p = CremaProfile {
        id: "g".to_owned(),
        yield_out: 36.0,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    };
    core.set_desired_profile(Some(&p), &dose(22.0), Duration::ZERO);
    assert_eq!(core.effective_target_weight(), Some(36.0));
}

/// A ratio with no dose to multiply falls back to the profile's grams: never
/// no target, never 0.
#[test]
fn a_ratio_without_a_dose_stops_at_the_profiles_grams() {
    let mut core = with_scale();
    let mut p = ratio_profile(18.0, 2.0);
    p.dose = 0.0;
    p.yield_out = 36.0;
    core.set_desired_profile(Some(&p), &BrewOverrides::default(), Duration::ZERO);
    assert_eq!(core.effective_target_weight(), Some(36.0));
}

/// The hot-water ratio chains on the resolved yield: dose → yield → water.
#[test]
fn hot_water_ratio_chains_on_ratio_yield() {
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
    let p = ratio_profile(18.0, 2.0);
    core.set_desired_profile(Some(&p), &BrewOverrides::default(), Duration::ZERO);
    assert_eq!(ml(&core), Some(108.0), "18 g → 36 g → 108 ml");
    core.set_desired_profile(Some(&p), &dose(20.0), Duration::ZERO);
    assert_eq!(ml(&core), Some(120.0), "20 g → 40 g → 120 ml");
}

/// #735 review nit 1: a shot that starts with no usable dose stops at the
/// profile's grams for its whole pour; a dose typed later can't lower it.
#[test]
fn a_shot_started_without_a_dose_keeps_the_profiles_grams() {
    let mut core = with_scale();
    let mut p = ratio_profile(18.0, 2.0);
    p.dose = 0.0;
    p.yield_out = 36.0;
    core.set_desired_profile(Some(&p), &BrewOverrides::default(), Duration::ZERO);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 150);
    core.on_notification(Source::De1ShotSample, &sample(20), 200);
    assert_eq!(armed(&core), Some(36.0));
    // 14 g at 1:2 would be 28 g: the shot keeps its 36 g.
    core.set_desired_profile(Some(&p), &dose(14.0), Duration::from_millis(300));
    assert_eq!(armed(&core), Some(36.0));
}

/// The early direction (#735 re-review): a ratio target locked at a 22 g dose
/// keeps its 44 g when a lighter dose is typed mid-shot; 14 g at 1:2 would
/// stop the shot at 28 g.
#[test]
fn a_lighter_dose_typed_mid_shot_never_lowers_the_stop() {
    let mut core = with_scale();
    let p = ratio_profile(18.0, 2.0);
    core.set_desired_profile(Some(&p), &dose(22.0), Duration::ZERO);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 150);
    core.on_notification(Source::De1ShotSample, &sample(20), 200);
    assert_eq!(armed(&core), Some(44.0));
    core.set_desired_profile(Some(&p), &dose(14.0), Duration::from_millis(300));
    assert_eq!(armed(&core), Some(44.0), "never down to 14 g × 2 = 28 g");
    core.set_desired_profile(
        Some(&p),
        &BrewOverrides::default(),
        Duration::from_millis(400),
    );
    assert_eq!(armed(&core), Some(44.0), "nor back to the profile's 18 g");
}
