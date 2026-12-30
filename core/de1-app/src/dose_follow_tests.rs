//! The dose scale (#664) through the core: steadiness, range and change, the
//! lock at shot start, held weighs, the claim, the window, drops, roles and
//! buttons.
//!
//! The mutation check named in #664 maps onto these:
//! - a capture after `Started` applies to the running shot →
//!   `capture_mid_shot_is_held_for_next_shot`;
//! - the start doesn't claim the capture → `second_shot_after_one_weigh_is_not_scale`;
//! - lock only on Crema's start call → `group_head_start_locks_dose`.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use std::time::Duration;

use de1_domain::{
    BrewDefaults, ButtonAction, ButtonContext, ButtonMapEntry, CremaProfile, CupChanges, CupField,
    DoseSource, ScaleRole, YieldMode,
};

use crate::dose_follow::DoseFollowStatus;
use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
use crate::*;
use de1_domain::SteadyDetector;

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn wall(ms: u64) -> u64 {
    1_796_000_000_000 + ms
}

fn grams(id: &str, yield_g: f32) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        yield_out: yield_g,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
}

fn ratio(id: &str, dose: f32, x: f32) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        dose,
        yield_mode: YieldMode::Ratio,
        target_ratio: x,
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
    .with_ratio_yield()
}

/// A core on `profile` with a dose scale connected, at core time 0.
fn with_dose_scale(profile: &CremaProfile) -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    core.set_desired_profile(Some(profile), &CupChanges::default(), ms(0));
    core.set_wall_clock(0, wall(0));
    assert_eq!(
        core.connect_dose_scale("BOOKOO_SC", &[]).as_deref(),
        Some("Bookoo")
    );
    core
}

/// Hold `g` on the dose scale at 10 Hz from `from` for 1.2 s; every output.
fn weigh(core: &mut CremaCore, g: f32, from: u64) -> CoreOutput {
    let mut out = CoreOutput::default();
    for i in 0..=12 {
        let o = core.on_notification(Source::DoseScaleWeight, &bookoo(g), from + i * 100);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
    out
}

fn follow_doses(out: &CoreOutput) -> Vec<f32> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::FollowDose { dose_g } => Some(*dose_g),
            _ => None,
        })
        .collect()
}

/// A scale-less shot: Espresso at `start`, Idle at `end` (11 s records,
/// 4 s is discarded as aborted).
fn shot(core: &mut CremaCore, start: u64, end: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[4, 5], start);
    core.on_notification(Source::De1State, &[2, 0], end)
}

/// The finished shot's provenance, as the core locked it.
fn provenance(core: &CremaCore) -> de1_domain::DoseProvenance {
    core.pending_shot
        .as_ref()
        .and_then(|s| s.dose.clone())
        .expect("a completed shot with a provenance")
}

// ---- Steadiness, range, change -------------------------------------------

#[test]
fn steady_needs_five_readings_in_one_second() {
    // Four readings over a second: not steady.
    let mut d = SteadyDetector::default();
    for t in [0, 333, 666, 1_000] {
        assert_eq!(d.push(t, 18.0), None);
    }
    // A fifth makes it.
    let mut d = SteadyDetector::default();
    let steady = [0, 250, 500, 750, 1_000].map(|t| d.push(t, 18.0));
    assert_eq!(steady[4], Some(18.0));
    assert!(steady[..4].iter().all(Option::is_none));
    // Five readings in a tenth of a second don't cover the second.
    let mut d = SteadyDetector::default();
    assert!((0..5).all(|i| d.push(i * 20, 18.0).is_none()));
}

/// A Bookoo's readings come 90 to 150 ms apart, unevenly: a weight that
/// doesn't change stays steady through them, and through a flicker of its
/// last digit.
#[test]
fn a_weight_that_does_not_change_stays_captured() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    let (mut t, mut captures) = (1_000, 0);
    for i in 0..400 {
        t += [90, 91, 121, 90, 122, 152, 60][i % 7];
        let g = if i % 9 == 0 { 18.1 } else { 18.0 };
        // The first part doesn't flicker.
        let g = if i < 200 { 18.0 } else { g };
        let out = core.on_notification(Source::DoseScaleWeight, &bookoo(g), t);
        captures += follow_doses(&out).len();
        if i >= 15 {
            assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured, "{i}");
        }
        if (15..200).contains(&i) {
            assert!(
                !out.events
                    .iter()
                    .any(|e| matches!(e, Event::DoseScaleReading { steady: false, .. })),
                "{i}"
            );
        }
    }
    assert_eq!(core.dose_follow().dose_g, Some(18.0));
    assert_eq!(captures, 1);
    // One bean is weighed at once, and a tenth is still captured.
    core.on_notification(Source::DoseScaleWeight, &bookoo(18.13), t + 100);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Weighing);
    weigh(&mut core, 18.13, t + 200);
    assert_eq!(core.dose_follow().dose_g, Some(18.1));
    weigh(&mut core, 18.23, t + 2_000);
    assert_eq!(core.dose_follow().dose_g, Some(18.2));
}

#[test]
fn steady_band_is_five_hundredths() {
    // Ten readings at 18.0 g and one `x` above: the outlier sits 10x/11 from
    // the mean, so it is in the band up to x = 0.055 g.
    let run = |x: f32| {
        let mut d = SteadyDetector::default();
        let mut last = None;
        for i in 0..=10 {
            last = d.push(i * 100, if i == 5 { 18.0 + x } else { 18.0 });
        }
        last
    };
    assert!(run(0.054).is_some(), "0.049 g from the mean is steady");
    assert!(run(0.057).is_none(), "0.052 g is not");
}

#[test]
fn out_of_range_is_ignored() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    // Under the range: an empty tared cup.
    assert!(follow_doses(&weigh(&mut core, 2.0, 100)).is_empty());
    // Over it: a cup not tared, which the view says.
    let out = weigh(&mut core, 120.0, 2_000);
    assert!(follow_doses(&out).is_empty());
    assert!(core.dose_follow().above_range);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Waiting);
    assert_eq!(core.cup().dose_reading, None);
}

#[test]
fn change_under_a_tenth_is_ignored() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    assert_eq!(follow_doses(&weigh(&mut core, 18.1, 100)), vec![18.1]);
    // Moved off and back to 18.14: under a tenth, no new capture.
    weigh(&mut core, 3.0, 2_000);
    assert!(follow_doses(&weigh(&mut core, 18.14, 4_000)).is_empty());
    // 18.2 replaces it.
    assert_eq!(follow_doses(&weigh(&mut core, 18.2, 6_000)), vec![18.2]);
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(18.2));
}

#[test]
fn lifting_the_cup_keeps_the_capture() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.1, 100);
    // The cup comes off: the scale reads under the range, then negative.
    weigh(&mut core, 0.0, 2_000);
    weigh(&mut core, -12.0, 4_000);
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(18.1));
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
    assert_eq!(core.dose_follow().dose_g, Some(18.1));
}

#[test]
fn one_capture_per_steady_episode() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    let out = weigh(&mut core, 18.1, 100);
    assert_eq!(follow_doses(&out), vec![18.1]);
    // Still on the scale: no second capture.
    assert!(follow_doses(&weigh(&mut core, 18.1, 1_400)).is_empty());
}

// ---- The lock at shot start --------------------------------------------

#[test]
fn group_head_start_locks_dose() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    // A group-head start: a De1State to Espresso, no Crema start call.
    shot(&mut core, 2_000, 14_000);
    let p = provenance(&core);
    assert_eq!(p.source, DoseSource::Scale);
    let w = p.weighed.expect("the capture");
    assert!((w.grams - 18.6).abs() < 1e-4);
    assert_eq!(w.scale.as_deref(), Some("Bookoo"));
    // Steady once the readings cover the second, at 1.0 s; completed at
    // 14 s.
    assert_eq!(w.before_completion_ms, 14_000 - 1_000);
}

#[test]
fn capture_mid_shot_is_held_for_next_shot() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    let out = weigh(&mut core, 18.6, 2_000);
    assert!(follow_doses(&out).is_empty(), "nothing during the shot");
    assert_eq!(core.cup().dose_reading, None, "not this cup's dose yet");
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Held);
    assert_eq!(core.dose_follow().dose_g, Some(18.6));
    let out = core.on_notification(Source::De1State, &[2, 0], 13_000);
    assert_eq!(
        provenance(&core).source,
        DoseSource::Profile,
        "this shot's own"
    );
    // It applies when the shot ends, for the next one.
    assert_eq!(follow_doses(&out), vec![18.6]);
    assert_eq!(
        core.cup().dose_reading.map(|r| (r.g, r.spent)),
        Some((18.6, false))
    );
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
    shot(&mut core, 14_000, 26_000);
    assert_eq!(provenance(&core).source, DoseSource::Scale);
}

#[test]
fn held_weigh_does_not_move_running_yield() {
    // Ratio mode: 18 g × 2 = 36 g.
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    assert_eq!(core.effective_target_weight(), Some(36.0));
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    // A 20 g weigh mid-shot, and another after the stop, before completion.
    weigh(&mut core, 20.0, 3_000);
    assert_eq!(core.effective_target_weight(), Some(36.0));
    weigh(&mut core, 3.0, 5_000);
    weigh(&mut core, 21.0, 7_000);
    assert_eq!(
        core.effective_target_weight(),
        Some(36.0),
        "the shot's own dose"
    );
    core.on_notification(Source::De1State, &[2, 0], 14_000);
    // The next shot takes the last held weigh: 21 g × 2.
    assert_eq!(core.effective_target_weight(), Some(42.0));
}

#[test]
fn a_weigh_after_the_stop_waits_for_completion() {
    // A cup scale shot: the stop opens a drip settle before ShotCompleted.
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[2, 0], 1_500);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 2_100);
    let mut g = 0.0;
    let mut stop_at = None;
    for t in (2_200..40_000u64).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        g += 0.2;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
        if !stop_reasons(&o).is_empty() {
            stop_at = Some(t);
            break;
        }
    }
    let t = stop_at.expect("the cup scale stopped the shot");
    core.on_notification(Source::De1State, &[2, 0], t + 50);
    // A weigh in the drip settle: nothing reaches the cup until the shot
    // completes, and the shot keeps its 18 g.
    let (mut completed, mut followed_before, mut held_in_settle) = (false, false, false);
    for i in 0..=30 {
        let at = t + 60 + i * 100;
        let d = core.on_notification(Source::DoseScaleWeight, &bookoo(25.0), at);
        let c = core.on_notification(Source::ScaleWeight, &bookoo(g + 0.4), at + 1);
        let k = core.on_tick(at + 2);
        for o in [&d, &c, &k] {
            completed |= o
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotCompleted { .. }));
            followed_before |= !completed && !follow_doses(o).is_empty();
        }
        if !completed {
            assert_eq!(
                core.cup().dose_reading.map(|r| r.g),
                Some(18.0),
                "held in the settle"
            );
            if core.dose_follow().status == DoseFollowStatus::Held {
                held_in_settle = true;
            }
        }
    }
    assert!(held_in_settle, "the weigh landed in the settle");
    assert!(completed, "the settle ended");
    assert!(!followed_before, "no capture before ShotCompleted");
    assert_eq!(provenance(&core).weighed.map(|w| w.grams), Some(18.0));
    assert_eq!(
        core.cup().dose_reading.map(|r| r.g),
        Some(25.0),
        "the next shot's"
    );
}

#[test]
fn second_shot_after_one_weigh_is_not_scale() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    // An aborted shot the shell never discarded: it claimed the weigh.
    shot(&mut core, 2_000, 6_000);
    assert_eq!(provenance(&core).source, DoseSource::Scale);
    assert!(
        !core.cup().dose_reading.unwrap().spent,
        "an aborted shot spends nothing"
    );
    shot(&mut core, 7_000, 19_000);
    let p = provenance(&core);
    assert_ne!(p.source, DoseSource::Scale, "one weigh, one shot");
    assert_eq!(p.weighed, None);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Used);
    // A kept first shot: the cup spends it too.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    shot(&mut core, 2_000, 14_000);
    shot(&mut core, 15_000, 27_000);
    assert_eq!(provenance(&core).source, DoseSource::Profile);
}

#[test]
fn discarded_shot_releases_the_capture() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    core.hold_test_desired();
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    for t in (2_100..14_000u64).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 14_000);
    let taken = core
        .take_stored_shot(ShotCaptureContext::default())
        .expect("a stored shot");
    assert_eq!(taken.metadata.dose_source, Some(DoseSource::Scale));
    assert!(
        core.cup().dose_reading.unwrap().spent,
        "the kept shot spent it"
    );
    // Another shot's id changes nothing.
    assert!(core.release_shot_dose("other", 14_500).events.is_empty());
    let out = core.release_shot_dose(&taken.id, 14_600);
    assert!(out.events.iter().any(|e| matches!(e, Event::CupChanged)));
    assert!(!core.cup().dose_reading.unwrap().spent);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
    shot(&mut core, 15_000, 27_000);
    assert_eq!(provenance(&core).source, DoseSource::Scale);
}

#[test]
fn a_stored_shot_records_where_its_dose_came_from() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.set_wall_clock(0, wall(0));
    weigh(&mut core, 18.6, 100);
    core.hold_test_desired();
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    for t in (2_100..14_000u64).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 14_000);
    let ctx = ShotCaptureContext {
        completed_at: wall(14_000),
        ..ShotCaptureContext::default()
    };
    let shot = core.take_stored_shot(ctx).expect("a stored shot");
    assert_eq!(shot.metadata.dose, Some(18.6));
    assert_eq!(shot.metadata.dose_source, Some(DoseSource::Scale));
    let w = shot.metadata.dose_weighed.expect("the capture");
    assert_eq!(w.at_ms, wall(1_000));
    assert_eq!(w.scale.as_deref(), Some("Bookoo"));
}

// ---- Typed, window, drop, roles ----------------------------------------

#[test]
fn typed_dose_then_new_capture() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    core.set_cup_value(CupField::Dose, Some(19.0), ms(2_000), wall(2_000));
    shot(&mut core, 3_000, 4_000);
    assert_eq!(
        provenance(&core).source,
        DoseSource::Typed,
        "typed beats old"
    );
    // A new weigh beats the typed dose, by the cup's order, not the wall
    // clock: a wall clock that stepped back changes nothing.
    core.set_wall_clock(5_000, wall(0) - 3_600_000);
    weigh(&mut core, 18.2, 5_000);
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(18.2));
    shot(&mut core, 8_000, 9_000);
    assert_eq!(
        provenance(&core).source,
        DoseSource::Scale,
        "new beats typed"
    );
}

/// #1019: a dose typed over the weigh, so the shot runs typed and leaves
/// the reading unclaimed; mid-shot the user weighs the next dose, the same
/// to the tenth. It is the next cup's, held: the kept shot spends this
/// cup's reading with the cup, and the next shot runs on the weigh, not the
/// profile's dose.
#[test]
fn a_mid_shot_weigh_matching_an_unclaimed_reading_is_held_1019() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 19.0, 100);
    core.set_cup_value(CupField::Dose, Some(19.0), ms(2_000), wall(2_000));
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    // The pan is emptied, then the next dose goes on it.
    weigh(&mut core, 0.0, 4_000);
    weigh(&mut core, 19.0, 6_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Held);
    assert_eq!(core.cup().held_reading.map(|h| h.g), Some(19.0));
    let out = core.on_notification(Source::De1State, &[2, 0], 15_000);
    assert_eq!(
        provenance(&core).source,
        DoseSource::Typed,
        "this shot's own"
    );
    assert_eq!(follow_doses(&out), vec![19.0]);
    assert_eq!(
        core.cup().dose_reading.map(|r| (r.g, r.spent)),
        Some((19.0, false)),
        "the held weigh, unspent"
    );
    assert_eq!(core.effective_target_weight(), Some(38.0));
    shot(&mut core, 16_000, 28_000);
    assert_eq!(provenance(&core).source, DoseSource::Scale);
}

#[test]
fn capture_window_expires_to_typed() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    // Just inside the window: still weighed (the scale went quiet since,
    // which changes nothing).
    core.on_tick(1_000 + DOSE_WINDOW_MS - 1);
    assert_eq!(core.cup().changes.dose, None);
    assert_eq!(core.dose_follow().dose_g, Some(18.6));
    // Past it, with no shot: the value stays, typed.
    let t = 1_000 + DOSE_WINDOW_MS + 1;
    core.on_notification(Source::DoseScaleWeight, &bookoo(0.0), t - 10);
    core.on_tick(t);
    assert_eq!(core.cup().changes.dose, Some(18.6));
    assert_ne!(core.dose_follow().status, DoseFollowStatus::Captured);
    shot(&mut core, t + 1_000, t + 2_000);
    let p = provenance(&core);
    assert_eq!(p.source, DoseSource::Typed);
    assert_eq!(p.weighed, None);
}

#[test]
fn dose_scale_drop_mid_weigh_goes_stale() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.4, 100);
    // Weighing the next dose, then the link drops.
    for i in 0..4 {
        core.on_notification(Source::DoseScaleWeight, &bookoo(19.5), 2_000 + i * 100);
    }
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Weighing);
    let out = core.disconnect_dose_scale();
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::DoseFollowChanged { .. }))
    );
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Stale);
    assert_eq!(view.dose_g, Some(18.4), "the capture stays");
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(18.4));
    assert_eq!(core.effective_target_weight(), Some(36.8));
}

#[test]
fn a_quiet_dose_scale_is_stale_and_never_touches_the_cup_scale() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    weigh(&mut core, 18.0, 100);
    // The dose scale goes quiet while the cup scale keeps reporting.
    let mut dose_dead = false;
    for t in (1_500..12_000u64).step_by(500) {
        let o = core.on_notification(Source::ScaleWeight, &bookoo(0.0), t);
        assert!(
            !o.events
                .iter()
                .any(|e| matches!(e, Event::ScaleStale | Event::ScaleLinkDead { .. }))
        );
        let o = core.on_tick(t + 1);
        assert!(
            !o.events
                .iter()
                .any(|e| matches!(e, Event::ScaleStale | Event::ScaleLinkDead { .. })),
            "the cup scale is fine: {o:?}"
        );
        dose_dead |= o
            .events
            .iter()
            .any(|e| matches!(e, Event::DoseScaleLinkDead { .. }));
    }
    assert!(dose_dead, "the dose scale is reported dead");
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Stale);
    assert!(
        core.scale_link().is_fresh(),
        "the cup scale's link is its own"
    );
    // Failed dose writes are the dose scale's too.
    let mut dead = Vec::new();
    for _ in 0..3 {
        dead.extend(core.on_dose_scale_write_result(false).events);
    }
    assert!(
        dead.iter()
            .any(|e| matches!(e, Event::DoseScaleLinkDead { .. }))
    );
    assert!(
        !dead
            .iter()
            .any(|e| matches!(e, Event::ScaleLinkDead { .. }))
    );
}

#[test]
fn a_dead_dose_scale_mid_shot_leaves_the_weight_stop_alone() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[2, 0], 1_500);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 2_100);
    let mut g = 0.0;
    let mut stop = None;
    for t in (2_200..60_000u64).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        g += 0.25;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
        // The dose scale fails and goes silent throughout.
        core.on_dose_scale_write_result(false);
        core.on_tick(t + 2);
        if let Some(r) = stop_reasons(&o).first() {
            stop = Some((*r, g));
            break;
        }
    }
    let (reason, at) = stop.expect("a stop");
    assert_eq!(reason, StopReason::Weight);
    assert!(at < 36.0, "SAW stops ahead of the target: {at}");
}

#[test]
fn swap_refused_mid_shot() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    assert!(!core.swap_scale_roles());
    assert!(core.dose_scale_uuids().is_some() && core.scale_uuids().is_some());
    core.on_notification(Source::De1State, &[2, 0], 12_000);
    assert!(core.swap_scale_roles());
    assert!(core.dose_scale_uuids().is_none() && core.scale_uuids().is_none());
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Off);
}

#[test]
fn fill_off_never_emits_follow_dose() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.set_dose_fill_enabled(false);
    let out = weigh(&mut core, 18.6, 100);
    assert!(follow_doses(&out).is_empty());
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::DoseScaleReading { .. })),
        "the weight shows"
    );
    assert_eq!(core.cup().dose_reading, None);
    assert_eq!(core.dose_follow().live_g, Some(18.6));
    // Paused: the same.
    core.set_dose_fill_enabled(true);
    core.set_dose_follow_paused(true);
    assert!(follow_doses(&weigh(&mut core, 18.9, 3_000)).is_empty());
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Paused);
    core.set_dose_follow_paused(false);
    assert_eq!(follow_doses(&weigh(&mut core, 19.2, 5_000)), vec![19.2]);
}

#[test]
fn dose_scale_never_arms_saw() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    assert_eq!(
        core.stop_targets_projection().1.weight,
        None,
        "no cup scale, no SAW"
    );
    // The dose scale climbing through the target stops nothing, and isn't
    // telemetry.
    for t in (2_100..20_000u64).step_by(100) {
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        let g = (t - 2_000) as f32 / 100.0;
        let d = core.on_notification(Source::DoseScaleWeight, &bookoo(g), t + 1);
        assert!(stop_reasons(&o).is_empty() && stop_reasons(&d).is_empty());
        assert!(
            !d.events
                .iter()
                .any(|e| matches!(e, Event::Telemetry { .. } | Event::ScaleReading { .. }))
        );
        assert!(
            !o.events
                .iter()
                .any(|e| matches!(e, Event::ScaleReading { .. })),
            "not the cup's weight"
        );
    }
    // And it gets no ratio write.
    let o = core.on_notification(Source::DoseScaleCommand, &[0; 20], 21_000);
    assert!(o.commands.is_empty());
}

#[test]
fn dose_writes_are_held_on_a_mirror() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    assert!(!core.tare_dose_scale().commands.is_empty());
    core.set_read_only(true);
    assert!(core.tare_dose_scale().commands.is_empty());
    assert!(
        core.set_scale_volume_for(ScaleRole::Dose, 3)
            .commands
            .is_empty()
    );
}

#[test]
fn role_setters_write_the_role_scale() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    let dose = core.tare_dose_scale();
    assert!(!dose.commands.is_empty());
    assert!(
        dose.commands
            .iter()
            .all(|c| matches!(c, Command::WriteDoseScale { .. }))
    );
    // No cup scale: the cup role writes nothing.
    assert!(
        core.set_scale_volume_for(ScaleRole::Cup, 2)
            .commands
            .is_empty()
    );
    let out = core.set_scale_volume_for(ScaleRole::Dose, 2);
    assert!(!out.commands.is_empty());
    assert!(
        out.commands
            .iter()
            .all(|c| matches!(c, Command::WriteDoseScale { .. }))
    );
    // The cup role writes the cup scale, as the old names do.
    core.connect_scale("BOOKOO_SC", &[]);
    let cup = core.set_scale_volume_for(ScaleRole::Cup, 2);
    assert!(!cup.commands.is_empty());
    assert!(
        cup.commands
            .iter()
            .all(|c| matches!(c, Command::WriteScale { .. }))
    );
    assert_eq!(cup, core.set_scale_volume(2));
}

#[test]
fn sleep_powers_off_both_scales_with_the_pref() {
    let mut core = CremaCore::new();
    core.connect_dose_scale("Decent Scale", &[]);
    core.set_auto_off_scale_on_sleep(true);
    core.on_notification(Source::De1State, &[2, 0], 10);
    let out = core.on_notification(Source::De1State, &[0, 0], 1_000);
    assert!(
        out.commands
            .iter()
            .any(|c| matches!(c, Command::WriteDoseScale { .. })),
        "{out:?}"
    );
}

// ---- Buttons -----------------------------------------------------------

/// A Decent Scale button frame: `03 AA <button> ...` (de1app).
fn decent_button(button: u8) -> [u8; 7] {
    let mut f = [0x03, 0xAA, button, 0, 0, 0, 0];
    f[6] = f[..6].iter().fold(0, |a, &b| a ^ b);
    f
}

#[test]
fn dose_scale_circle_tares_dose_scale() {
    let mut core = CremaCore::new();
    core.connect_dose_scale("Decent Scale", &[]);
    core.on_notification(Source::De1State, &[2, 0], 10);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(1), 1_000);
    assert!(
        out.events
            .contains(&Event::DoseScaleButtonPressed { button: 1 }),
        "{out:?}"
    );
    assert!(out.events.iter().any(|e| matches!(
        e,
        Event::ScaleButtonAction {
            role: ScaleRole::Dose,
            action: ButtonAction::Tare,
            outcome: ButtonOutcome::Done,
            ..
        }
    )));
    assert!(
        out.commands
            .iter()
            .any(|c| matches!(c, Command::WriteDoseScale { .. }))
    );
    assert!(
        !out.commands
            .iter()
            .any(|c| matches!(c, Command::WriteScale { .. }))
    );
    assert!(
        !out.events
            .iter()
            .any(|e| matches!(e, Event::ScaleButtonPressed { .. }))
    );
}

#[test]
fn a_dose_button_never_starts_a_shot() {
    let mut core = CremaCore::new();
    core.connect_dose_scale("Decent Scale", &[]);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.set_scale_buttons(vec![ButtonMapEntry {
        model: "Decent Scale".into(),
        role: ScaleRole::Dose,
        button: 2,
        long: false,
        context: ButtonContext::Any,
        action: ButtonAction::StartStopShot,
    }]);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(2), 1_000);
    assert!(out.events.iter().any(|e| matches!(
        e,
        Event::ScaleButtonAction {
            role: ScaleRole::Dose,
            outcome: ButtonOutcome::Unmapped,
            ..
        }
    )));
    assert!(
        out.commands
            .iter()
            .all(|c| matches!(c, Command::WriteDoseScale { .. })),
        "no request to the DE1: {out:?}"
    );
    // Asleep too: never started, never woken by it.
    core.on_notification(Source::De1State, &[0, 0], 2_000);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(2), 3_000);
    assert!(out.events.iter().any(|e| matches!(
        e,
        Event::ScaleButtonAction {
            role: ScaleRole::Dose,
            outcome: ButtonOutcome::Unmapped,
            ..
        }
    )));
    assert!(out.commands.is_empty());
}

/// A DE1 reset mid-pour (#755 round 2): the pour goes on, so a weigh held
/// during it stays held until the shot completes, not taken by the pour.
#[test]
fn a_de1_reset_mid_pour_keeps_the_held_weigh_for_after_the_pour() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    weigh(&mut core, 14.0, 3_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Held);
    let out = core.reset();
    assert!(
        follow_doses(&out).is_empty(),
        "nothing released at the reset"
    );
    // The link comes back mid-pour: the shot runs on.
    core.on_notification(Source::De1State, &[4, 5], 6_000);
    assert_eq!(
        core.effective_target_weight(),
        Some(36.0),
        "the 18 g pour's target"
    );
    assert_eq!(core.cup().held_reading.map(|h| h.g), Some(14.0));
    // The shot ends: the held 14 g is the next shot's, unspent.
    let out = core.on_notification(Source::De1State, &[2, 0], 20_000);
    assert_eq!(follow_doses(&out), vec![14.0]);
    assert_eq!(
        core.cup().dose_reading.map(|r| (r.g, r.spent)),
        Some((14.0, false))
    );
    assert_eq!(core.effective_target_weight(), Some(28.0));
}

// ---- The view, the window's edges, the device writes ---------------------

#[test]
fn the_constants_are_the_specs() {
    assert_eq!(DOSE_WINDOW_MS, 30 * 60 * 1_000);
    assert_eq!(DOSE_STEADY_MS, 1_000);
    assert_eq!(DOSE_STEADY_MIN_READINGS, 5);
    assert!((DOSE_STEADY_BAND_G - 0.05).abs() < 1e-6);
    assert!((DOSE_CHANGE_G - 0.1).abs() < 1e-6);
}

#[test]
fn a_clock_that_steps_back_starts_the_second_over() {
    let mut d = SteadyDetector::default();
    for t in [1_000, 1_250, 1_500, 1_750] {
        d.push(t, 18.0);
    }
    // Back in time: the earlier readings no longer count.
    assert_eq!(d.push(900, 18.0), None);
    assert_eq!(d.push(1_150, 18.0), None);
}

#[test]
fn a_tare_starts_a_new_weigh() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    for i in 0..8 {
        core.on_notification(Source::DoseScaleWeight, &bookoo(18.0), 100 + i * 100);
    }
    core.tare_dose_scale();
    // Three more readings: not a fresh steady second yet.
    let mut out = CoreOutput::default();
    for i in 0..3 {
        out.events.extend(
            core.on_notification(Source::DoseScaleWeight, &bookoo(18.0), 900 + i * 100)
                .events,
        );
    }
    assert!(follow_doses(&out).is_empty());
}

#[test]
fn the_same_grams_weighed_again_after_a_shot_used_them_is_a_new_capture() {
    // A kept shot spent the capture.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    shot(&mut core, 2_000, 14_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Used);
    weigh(&mut core, 0.0, 15_000);
    assert_eq!(follow_doses(&weigh(&mut core, 18.0, 17_000)), vec![18.0]);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
    // An aborted shot claimed it.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    shot(&mut core, 2_000, 6_000);
    weigh(&mut core, 0.0, 7_000);
    assert_eq!(follow_doses(&weigh(&mut core, 18.0, 9_000)), vec![18.0]);
    shot(&mut core, 11_000, 23_000);
    assert_eq!(provenance(&core).source, DoseSource::Scale);
}

#[test]
fn the_window_ends_at_thirty_minutes_and_spares_a_used_capture() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    core.on_tick(1_000 + DOSE_WINDOW_MS);
    assert_eq!(core.cup().changes.dose, Some(18.6), "at 30 min exactly");
    // A capture an aborted shot claimed isn't turned typed.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    shot(&mut core, 2_000, 6_000);
    core.on_tick(1_000 + DOSE_WINDOW_MS + 10_000);
    assert_eq!(core.cup().changes.dose, None);
}

#[test]
fn the_view_says_where_the_weigh_is() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Waiting);
    assert_eq!(core.dose_follow().scale_name.as_deref(), Some("Bookoo"));
    // The shell's wall clock, told at a core time other than 0.
    core.set_wall_clock(500, wall(500));
    weigh(&mut core, 18.0, 100);
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Captured);
    assert_eq!(
        view.captured_at_ms,
        Some(wall(1_000)),
        "the shell's wall clock"
    );
    // A different weight, not steady yet: weighing.
    for i in 0..3 {
        core.on_notification(Source::DoseScaleWeight, &bookoo(20.0), 2_000 + i * 100);
    }
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Weighing);
    // The top of the range isn't above it.
    weigh(&mut core, 30.0, 3_000);
    assert!(!core.dose_follow().above_range);
    weigh(&mut core, 30.5, 5_000);
    assert!(core.dose_follow().above_range);
    // Spent by a kept shot: used.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    shot(&mut core, 2_000, 14_000);
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Used);
    assert_eq!(view.dose_g, Some(18.0), "last weighed");
}

#[test]
fn the_view_is_announced_on_change_not_on_every_reading() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    let mut changes = 0;
    let mut readings = 0;
    for i in 0..30 {
        // A waiting weight that wobbles under the range.
        let g = 2.0 + (i % 3) as f32 * 0.3;
        let o = core.on_notification(Source::DoseScaleWeight, &bookoo(g), 100 + i * 100);
        changes += o
            .events
            .iter()
            .filter(|e| matches!(e, Event::DoseFollowChanged { .. }))
            .count();
        readings += o
            .events
            .iter()
            .filter(|e| matches!(e, Event::DoseScaleReading { .. }))
            .count();
    }
    assert!(
        changes <= 1,
        "{changes} view changes for one waiting weight"
    );
    // 10 Hz in, 5 Hz out, give or take the steadiness change.
    assert!((14..=17).contains(&readings), "{readings} readings");
}

#[test]
fn fill_off_drops_a_held_weigh() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.on_notification(Source::De1State, &[4, 5], 1_000);
    weigh(&mut core, 18.6, 2_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Held);
    core.set_dose_fill_enabled(false);
    let out = core.on_notification(Source::De1State, &[2, 0], 13_000);
    assert!(follow_doses(&out).is_empty());
    assert_eq!(core.cup().dose_reading, None);
}

#[test]
fn the_dose_scale_device_writes() {
    let mut core = CremaCore::new();
    assert!(core.dose_scale_beep().is_err(), "no dose scale");
    assert!(core.dose_scale_capabilities().is_none());
    core.connect_dose_scale("Eureka Precisa", &[]);
    let beep = core.dose_scale_beep().expect("a beep");
    assert!(!beep.commands.is_empty());
    assert!(
        beep.commands
            .iter()
            .all(|c| matches!(c, Command::WriteDoseScale { .. }))
    );
    let off = core.power_off_dose_scale().expect("a power-off");
    assert!(
        !off.commands.is_empty()
            && off
                .commands
                .iter()
                .all(|c| matches!(c, Command::WriteDoseScale { .. }))
    );
    assert!(core.dose_scale_capabilities().is_some());
    assert!(
        core.dose_scale_heartbeat().is_err(),
        "the Precisa has no heartbeat"
    );
    // A Decent Scale keeps awake with a heartbeat; a Bookoo only while the
    // DE1 is awake.
    let mut core = CremaCore::new();
    core.connect_dose_scale("Decent Scale", &[]);
    let hb = core.dose_scale_heartbeat().expect("a heartbeat");
    assert!(
        !hb.commands.is_empty()
            && hb
                .commands
                .iter()
                .all(|c| matches!(c, Command::WriteDoseScale { .. }))
    );
    let mut core = CremaCore::new();
    core.connect_dose_scale("BOOKOO_SC", &[]);
    if core
        .dose_scale_capabilities()
        .is_some_and(|c| c.heartbeat_interval_ms.is_some())
    {
        assert!(
            core.dose_scale_heartbeat()
                .map(|o| o.commands.is_empty())
                .unwrap_or(true),
            "DE1 not awake"
        );
        core.on_notification(Source::De1State, &[2, 0], 10);
        assert!(
            core.dose_scale_heartbeat()
                .is_ok_and(|o| !o.commands.is_empty())
        );
    }
    // A write result with no dose scale reports nothing.
    let mut none = CremaCore::new();
    for _ in 0..3 {
        assert!(none.on_dose_scale_write_result(false).events.is_empty());
    }
}

#[test]
fn where_the_dose_came_from_without_a_weigh() {
    // The profile's own: profile.
    let mut core = with_dose_scale(&grams("a", 36.0));
    shot(&mut core, 1_000, 13_000);
    assert_eq!(provenance(&core).source, DoseSource::Profile);
    // A shell's Quick Controls dose that differs from the profile's: typed;
    // one equal to it: profile.
    let mut core = CremaCore::new_app_start(1);
    let p = grams("a", 36.0);
    let qc = CupChanges {
        dose: Some(p.dose + 2.0),
        ..CupChanges::default()
    };
    core.set_desired_profile(Some(&p), &qc, ms(0));
    shot(&mut core, 1_000, 13_000);
    assert_eq!(provenance(&core).source, DoseSource::Typed);
    let qc = CupChanges {
        dose: Some(p.dose),
        ..CupChanges::default()
    };
    core.set_desired_profile(Some(&p), &qc, ms(14_000));
    shot(&mut core, 15_000, 27_000);
    assert_eq!(provenance(&core).source, DoseSource::Profile);
    // A cleaning profile takes no weigh.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    let clean = CremaProfile {
        beverage_type: de1_domain::BeverageType::Cleaning,
        ..grams("clean", 0.0)
    };
    core.set_desired_profile(Some(&clean), &CupChanges::default(), ms(1_500));
    shot(&mut core, 2_000, 14_000);
    assert_eq!(provenance(&core).source, DoseSource::Profile);
}

#[test]
fn a_claimed_or_typed_over_capture_is_used_and_can_be_weighed_again() {
    // Claimed by an aborted shot: used.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    shot(&mut core, 2_000, 6_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Used);
    // Typed over, then spent by a kept shot it didn't dose: the same grams
    // weighed again are a new capture.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    core.set_cup_value(CupField::Dose, Some(19.0), ms(1_500), wall(1_500));
    shot(&mut core, 2_000, 14_000);
    assert_eq!(provenance(&core).source, DoseSource::Typed);
    weigh(&mut core, 0.0, 15_000);
    assert_eq!(follow_doses(&weigh(&mut core, 18.0, 17_000)), vec![18.0]);
    // Turned typed by the window: weighed again, a new capture.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    core.on_tick(1_000 + DOSE_WINDOW_MS);
    let t = 1_000 + DOSE_WINDOW_MS + 100;
    weigh(&mut core, 0.0, t);
    assert_eq!(follow_doses(&weigh(&mut core, 18.0, t + 2_000)), vec![18.0]);
}

#[test]
fn a_zero_quick_controls_dose_is_the_profiles() {
    let mut core = CremaCore::new_app_start(1);
    let p = grams("a", 36.0);
    let qc = CupChanges {
        dose: Some(0.0),
        ..CupChanges::default()
    };
    core.set_desired_profile(Some(&p), &qc, ms(0));
    shot(&mut core, 1_000, 13_000);
    assert_eq!(provenance(&core).source, DoseSource::Profile);
}

fn dose_button_core(entries: Vec<ButtonMapEntry>) -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_dose_scale("Decent Scale", &[]);
    core.set_scale_buttons(entries);
    core
}

fn dose_entry(button: u8, action: ButtonAction) -> ButtonMapEntry {
    ButtonMapEntry {
        model: "Decent Scale".into(),
        role: ScaleRole::Dose,
        button,
        long: false,
        context: ButtonContext::Any,
        action,
    }
}

fn dose_action(out: &CoreOutput) -> Option<(ButtonAction, ButtonOutcome)> {
    out.events.iter().find_map(|e| match e {
        Event::ScaleButtonAction {
            role: ScaleRole::Dose,
            action,
            outcome,
            ..
        } => Some((*action, outcome.clone())),
        _ => None,
    })
}

#[test]
fn dose_buttons_follow_the_map() {
    // A stored Nothing is done, quietly.
    let mut core = dose_button_core(vec![dose_entry(1, ButtonAction::Nothing)]);
    core.on_notification(Source::De1State, &[2, 0], 10);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(1), 1_000);
    assert_eq!(
        dose_action(&out),
        Some((ButtonAction::Nothing, ButtonOutcome::Done))
    );
    assert!(out.commands.is_empty());
    // The default square does nothing, unmapped.
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(2), 2_000);
    assert_eq!(
        dose_action(&out),
        Some((ButtonAction::Nothing, ButtonOutcome::Unmapped))
    );
    // Asleep, a tare is refused; Wake / sleep wakes the DE1.
    let mut core = dose_button_core(vec![dose_entry(2, ButtonAction::WakeSleep)]);
    core.idle_sleep(
        de1_domain::idle_sleep::IdleSleepInput::Link { ready: true },
        10,
    );
    core.on_notification(Source::De1State, &[0, 0], 10);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(1), 1_000);
    assert!(matches!(
        dose_action(&out),
        Some((ButtonAction::Tare, ButtonOutcome::Refused { .. }))
    ));
    assert!(out.commands.is_empty());
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(2), 2_000);
    assert_eq!(
        dose_action(&out),
        Some((ButtonAction::WakeSleep, ButtonOutcome::Done))
    );
    assert!(
        out.commands
            .iter()
            .any(|c| matches!(c, Command::WriteCharacteristic { .. })),
        "{out:?}"
    );
    // Stop running is the shot's stop: never the dose scale's, even stored.
    let mut core = dose_button_core(vec![dose_entry(2, ButtonAction::StopRunning)]);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 500);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(2), 1_000);
    assert_eq!(
        dose_action(&out),
        Some((ButtonAction::StopRunning, ButtonOutcome::Unmapped))
    );
    assert!(out.commands.is_empty(), "the espresso runs on: {out:?}");
    // A mirror ignores presses.
    let mut core = dose_button_core(vec![]);
    core.set_read_only(true);
    let out = core.on_notification(Source::DoseScaleWeight, &decent_button(1), 1_000);
    assert!(out.events.is_empty());
}

// ---- #755 review round 1 -------------------------------------------------

/// MF1: the window never overwrites a dose typed after the weigh.
#[test]
fn the_window_keeps_a_dose_typed_after_the_weigh() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    core.set_cup_value(CupField::Dose, Some(20.0), ms(2_000), wall(2_000));
    assert_eq!(core.effective_target_weight(), Some(40.0));
    core.on_tick(1_000 + DOSE_WINDOW_MS + 1);
    assert_eq!(core.cup().changes.dose, Some(20.0));
    assert_eq!(
        core.effective_target_weight(),
        Some(40.0),
        "the typed 20 g's 40 g"
    );
    // And the weigh no longer counts as weighed.
    core.set_cup_value(
        CupField::Dose,
        None,
        ms(1_000 + DOSE_WINDOW_MS + 2),
        wall(5_000),
    );
    shot(
        &mut core,
        1_000 + DOSE_WINDOW_MS + 10,
        1_000 + DOSE_WINDOW_MS + 12_010,
    );
    assert_eq!(provenance(&core).source, DoseSource::Typed);
}

/// MF2: a weigh held during a shot keeps its place in the dose order, so a
/// dose typed after it (in the drip settle) still wins.
#[test]
fn a_dose_typed_after_a_held_weigh_wins() {
    let run = |typed: Option<f32>| {
        let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
        core.connect_scale("BOOKOO_SC", &[]);
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
        core.on_notification(Source::De1State, &[2, 0], 500);
        core.on_notification(Source::De1State, &[4, 5], 1_000);
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), 1_100);
        let mut g = 0.0;
        let mut stop_at = None;
        for t in (1_200..60_000u64).step_by(100) {
            core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
            // The next dose, weighed mid-pour: 14 g.
            if (3_000..4_400).contains(&t) {
                core.on_notification(Source::DoseScaleWeight, &bookoo(14.0), t + 2);
            }
            g += 0.2;
            let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
            if !stop_reasons(&o).is_empty() {
                stop_at = Some(t);
                break;
            }
        }
        let t = stop_at.expect("a weight stop");
        assert_eq!(core.dose_follow().status, DoseFollowStatus::Held);
        core.on_notification(Source::De1State, &[2, 0], t + 50);
        // In the settle, before ShotCompleted: a typed dose.
        if let Some(d) = typed {
            core.set_cup_value(CupField::Dose, Some(d), ms(t + 100), wall(t + 100));
        }
        let mut done = false;
        for i in 0..80 {
            let at = t + 200 + i * 100;
            let o = core.on_notification(Source::ScaleWeight, &bookoo(g), at);
            let k = core.on_tick(at + 1);
            done |= [o, k].iter().any(|o| {
                o.events
                    .iter()
                    .any(|e| matches!(e, Event::ShotCompleted { .. }))
            });
        }
        assert!(done, "the shot completed");
        core.effective_target_weight()
    };
    assert_eq!(
        run(Some(19.0)),
        Some(38.0),
        "the 19 g typed after the 14 g weigh"
    );
    assert_eq!(run(None), Some(28.0), "the held 14 g");
}

/// Item 3: no swap while a start is on its way.
#[test]
fn swap_refused_while_a_start_is_pending() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.hold_test_desired();
    let p = grams("a", 36.0);
    let _ = core.start_shot(&p, &CupChanges::default(), ms(100));
    if core.shot_starting() {
        assert!(!core.swap_scale_roles());
        assert!(core.scale_uuids().is_some() && core.dose_scale_uuids().is_some());
    }
}

/// Item 5: a weigh held when the app restarts mid-shot is persisted with the
/// cup. A relaunch that finds the machine idle makes it the next shot's.
#[test]
fn a_held_weigh_survives_a_restart_mid_shot() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    weigh(&mut core, 21.0, 3_000);
    let saved = core.cup_json();
    // A new core, the shell seeding it with the persisted cup; it finds the
    // machine idle.
    let mut next = CremaCore::new_app_start(1);
    next.set_desired_profile(
        Some(&ratio("house", 18.0, 2.0)),
        &CupChanges::default(),
        ms(0),
    );
    next.load_cup_json(Some(&saved), ms(10));
    assert_eq!(
        next.cup().held_reading.map(|h| h.g),
        Some(21.0),
        "held through the load"
    );
    next.on_notification(Source::De1State, &[2, 0], 500);
    assert_eq!(next.cup().dose_reading.map(|r| r.g), Some(21.0));
    assert_eq!(next.cup().held_reading, None);
    assert_eq!(next.effective_target_weight(), Some(42.0));
    shot(&mut next, 1_000, 13_000);
    assert_eq!(provenance(&next).source, DoseSource::Scale);
}

/// A relaunch mid-pour (#755 round 2): the new core finds the machine still
/// pouring, so the held weigh waits for that shot to end.
#[test]
fn a_relaunch_mid_pour_keeps_the_held_weigh_for_after_the_pour() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    weigh(&mut core, 14.0, 3_000);
    let saved = core.cup_json();
    let mut next = CremaCore::new_app_start(1);
    next.set_desired_profile(
        Some(&ratio("house", 18.0, 2.0)),
        &CupChanges::default(),
        ms(0),
    );
    next.load_cup_json(Some(&saved), ms(10));
    next.on_notification(Source::De1State, &[4, 5], 4_000);
    assert_eq!(
        next.effective_target_weight(),
        Some(36.0),
        "the running pour keeps 18 g"
    );
    assert_eq!(next.cup().held_reading.map(|h| h.g), Some(14.0));
    next.on_notification(Source::De1State, &[2, 0], 16_000);
    assert_eq!(
        next.cup().dose_reading.map(|r| (r.g, r.spent)),
        Some((14.0, false))
    );
    assert_eq!(next.effective_target_weight(), Some(28.0));
}

/// Nit: the window runs with the dose scale gone, and after a relaunch by
/// the reading's wall time.
#[test]
fn the_window_runs_after_a_drop_and_a_relaunch() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    core.disconnect_dose_scale();
    core.on_tick(1_000 + DOSE_WINDOW_MS + 1);
    assert_eq!(
        core.cup().changes.dose,
        Some(18.6),
        "dropped, still expired"
    );
    // A relaunch: a new core with the persisted cup, and the wall clock.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    let saved = core.cup_json();
    let mut next = CremaCore::new_app_start(1);
    next.set_desired_profile(Some(&grams("a", 36.0)), &CupChanges::default(), ms(0));
    next.load_cup_json(Some(&saved), ms(0));
    next.set_wall_clock(10, wall(1_000) + DOSE_WINDOW_MS - 100);
    next.on_tick(20);
    assert_eq!(next.cup().changes.dose, None, "not yet");
    next.set_wall_clock(30, wall(1_000) + DOSE_WINDOW_MS + 100);
    next.on_tick(40);
    assert_eq!(next.cup().changes.dose, Some(18.6));
}

/// #755 final check: a weigh after a reset (before the core sees the machine
/// out of Espresso) is newer than the held one, so the release keeps it.
#[test]
fn a_weigh_after_a_reset_beats_the_held_one() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    weigh(&mut core, 14.0, 3_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Held);
    let _ = core.reset();
    weigh(&mut core, 20.0, 6_000);
    assert_eq!(core.effective_target_weight(), Some(40.0));
    let out = core.on_notification(Source::De1State, &[2, 0], 8_000);
    assert!(
        follow_doses(&out).is_empty(),
        "the older held 14 g is dropped"
    );
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(20.0));
    assert_eq!(core.cup().held_reading, None);
    assert_eq!(core.effective_target_weight(), Some(40.0));
}

/// The same for a relaunch: a weigh before the DE1 connects beats the held
/// one the cup kept.
#[test]
fn a_weigh_after_a_relaunch_beats_the_held_one() {
    let mut core = with_dose_scale(&ratio("house", 18.0, 2.0));
    weigh(&mut core, 18.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    weigh(&mut core, 14.0, 3_000);
    let saved = core.cup_json();
    let mut next = with_dose_scale(&ratio("house", 18.0, 2.0));
    next.load_cup_json(Some(&saved), ms(10));
    weigh(&mut next, 20.0, 100);
    next.on_notification(Source::De1State, &[2, 0], 2_000);
    assert_eq!(next.cup().dose_reading.map(|r| r.g), Some(20.0));
    assert_eq!(next.effective_target_weight(), Some(40.0));
}

/// #788 (the model's check that a shot's dose source is the one its start
/// locked, at seed 61, review-750): two weighs before the shell told the
/// wall clock, then a relaunch. The first capture's unknown time (0) used to
/// set the wall offset to minus the core time, so the second got a made-up
/// wall time, and the relaunched core, once told the real clock, read it as
/// decades old: the window turned the reading typed, and the shot's dose
/// source said `typed` for a dose the scale weighed.
#[test]
fn weighs_before_the_wall_clock_keep_no_time_and_stay_weighed_after_a_relaunch() {
    let profile = grams("a", 36.0);
    let mut core = CremaCore::new_app_start(1);
    core.set_desired_profile(Some(&profile), &CupChanges::default(), ms(0));
    core.connect_dose_scale("BOOKOO_SC", &[]);
    weigh(&mut core, 10.0, 100);
    weigh(&mut core, 18.0, 2_000);
    let reading = core.cup().dose_reading.expect("the second weigh");
    assert_eq!(reading.g, 18.0);
    assert_eq!(reading.at_ms, 0, "no wall clock yet: no time");
    // The relaunch: a new core seeded with the cup, then the shell's clock.
    let cup = core.cup_json();
    let mut core = CremaCore::new_app_start(2);
    core.set_desired_profile(Some(&profile), &CupChanges::default(), ms(3_500));
    core.load_cup_json(Some(&cup), ms(3_500));
    core.set_wall_clock(3_500, wall(3_500));
    core.connect_dose_scale("BOOKOO_SC", &[]);
    weigh(&mut core, 18.0, 3_600);
    assert_eq!(
        core.cup().changes.dose,
        None,
        "still the scale's, not typed"
    );
    assert!(
        core.cup()
            .dose_reading
            .is_some_and(|r| r.g == 18.0 && !r.spent)
    );
}

// ---- #665 (b): Typed over a weigh, and which shot used it ------------------

/// A dose typed after the capture is the cup's dose: the card says Typed
/// ("the next steady weigh replaces it"), the capture stays unspent, and the
/// next steady weigh is Captured again.
#[test]
fn a_dose_typed_after_the_weigh_is_typed_until_the_next_weigh() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
    core.set_cup_value(CupField::Dose, Some(19.0), ms(1_500), wall(1_500));
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Typed);
    assert_eq!(view.dose_g, Some(18.0), "the capture stays");
    assert!(!core.cup().dose_reading.unwrap().spent);
    // The next steady weigh replaces it.
    weigh(&mut core, 0.0, 3_000);
    weigh(&mut core, 18.4, 5_000);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
    assert_eq!(core.dose_follow().dose_g, Some(18.4));
    // A dose typed before the weigh never shows Typed: the weigh is newer.
    let mut core = with_dose_scale(&grams("a", 36.0));
    core.set_cup_value(CupField::Dose, Some(19.0), ms(50), wall(50));
    weigh(&mut core, 18.0, 100);
    assert_eq!(core.dose_follow().status, DoseFollowStatus::Captured);
}

/// Used names the shot that used the capture by its start, on the shell's
/// wall clock; a discard puts the capture back with no time.
#[test]
fn used_says_which_shot_used_the_capture() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.0, 100);
    assert_eq!(core.dose_follow().used_at_ms, None);
    shot(&mut core, 2_000, 14_000);
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Used);
    assert_eq!(view.used_at_ms, Some(wall(2_000)));
    // A kept shot the shell then discarded: the capture is back, no time.
    let mut core = with_dose_scale(&grams("a", 36.0));
    weigh(&mut core, 18.6, 100);
    core.hold_test_desired();
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    for t in (2_100..14_000u64).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 14_000);
    let taken = core
        .take_stored_shot(ShotCaptureContext::default())
        .expect("a stored shot");
    assert_eq!(core.dose_follow().used_at_ms, Some(wall(2_000)));
    core.release_shot_dose(&taken.id, 14_600);
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Captured);
    assert_eq!(view.used_at_ms, None);
}

// ---- #665 (b): the one-scale dose offer ------------------------------------

/// A core on `profile` with only a cup scale, at core time 0.
fn cup_scale_only(profile: &CremaProfile) -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    core.set_desired_profile(Some(profile), &CupChanges::default(), ms(0));
    core.set_wall_clock(0, wall(0));
    core.connect_scale("BOOKOO_SC", &[]);
    core
}

/// Hold `g` on the cup scale at 10 Hz from `from` for 1.2 s.
fn cup_weigh(core: &mut CremaCore, g: f32, from: u64) {
    for i in 0..=12 {
        core.on_notification(Source::ScaleWeight, &bookoo(g), from + i * 100);
    }
}

/// Lifted to zero, then 18.2 g placed: offered, and taking it makes it this
/// cup's dose as a weigh, for the next shot only.
#[test]
fn lifted_to_zero_then_a_dose_placed_is_offered() {
    let mut core = cup_scale_only(&ratio("r", 18.0, 2.0));
    cup_weigh(&mut core, 0.0, 100);
    assert_eq!(core.dose_follow().cup_offer_g, None, "nothing on it yet");
    cup_weigh(&mut core, 18.2, 2_000);
    assert_eq!(core.dose_follow().cup_offer_g, Some(18.2));
    assert_eq!(
        core.dose_follow().status,
        DoseFollowStatus::Off,
        "no dose scale"
    );
    core.use_cup_weight_as_dose(ms(3_300), wall(3_300));
    assert_eq!(core.cup().dose_reading.map(|r| r.g), Some(18.2));
    assert_eq!(
        core.effective_target_weight(),
        Some(36.4),
        "1:2 at the weighed 18.2 g"
    );
    assert_eq!(
        core.dose_follow().cup_offer_g,
        None,
        "taken: not offered again"
    );
    // A second take does nothing.
    let out = core.use_cup_weight_as_dose(ms(3_400), wall(3_400));
    assert!(out.events.is_empty());
    shot(&mut core, 5_000, 17_000);
    assert_eq!(provenance(&core).source, DoseSource::Scale);
}

/// The realistic false offer (review-735): the drink left on the tared cup
/// scale after a ristretto, steady at 22 g in the dose range. No zero since
/// the session, so no offer, until the cup is lifted.
#[test]
fn a_drink_left_on_the_scale_after_a_shot_is_never_offered() {
    let mut core = cup_scale_only(&grams("a", 36.0));
    cup_weigh(&mut core, 0.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    for t in (2_100..14_000u64).step_by(100) {
        core.on_notification(Source::ScaleWeight, &bookoo((t - 2_000) as f32 / 545.0), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 14_000);
    core.take_stored_shot(ShotCaptureContext::default());
    cup_weigh(&mut core, 22.0, 20_000);
    assert_eq!(core.dose_follow().cup_offer_g, None, "the drink is no dose");
    // Lifted, and a dose placed: offered.
    cup_weigh(&mut core, 0.0, 22_000);
    cup_weigh(&mut core, 18.0, 24_000);
    assert_eq!(core.dose_follow().cup_offer_g, Some(18.0));
}

/// Only a realistic dose: the Quick Controls dose range, 5–30 g.
#[test]
fn the_offer_is_bounded_by_the_dose_range() {
    for (g, offered) in [(4.9, false), (5.0, true), (30.0, true), (30.1, false)] {
        let mut core = cup_scale_only(&grams("a", 36.0));
        cup_weigh(&mut core, 0.0, 100);
        cup_weigh(&mut core, g, 2_000);
        assert_eq!(core.dose_follow().cup_offer_g.is_some(), offered, "{g} g");
    }
}

/// A dose scale, a session, a tare or a gap: no offer.
#[test]
fn no_offer_with_a_dose_scale_a_session_a_tare_or_a_gap() {
    // A dose scale paired: its own follow fills the dose.
    let mut core = cup_scale_only(&grams("a", 36.0));
    core.connect_dose_scale("BOOKOO_SC", &[]);
    cup_weigh(&mut core, 0.0, 100);
    cup_weigh(&mut core, 18.0, 2_000);
    assert_eq!(core.dose_follow().cup_offer_g, None);
    // A session open (Espresso), then over without a zero.
    let mut core = cup_scale_only(&grams("a", 36.0));
    cup_weigh(&mut core, 0.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    cup_weigh(&mut core, 18.0, 2_100);
    assert_eq!(core.dose_follow().cup_offer_g, None, "mid-session");
    // A tare clears the steady episode.
    let mut core = cup_scale_only(&grams("a", 36.0));
    cup_weigh(&mut core, 0.0, 100);
    cup_weigh(&mut core, 18.0, 2_000);
    core.tare_scale();
    assert_eq!(core.dose_follow().cup_offer_g, None, "tared");
    // A gap on the link: what's on the scale moved unseen.
    let mut core = cup_scale_only(&grams("a", 36.0));
    cup_weigh(&mut core, 0.0, 100);
    cup_weigh(&mut core, 18.0, 30_000);
    assert_eq!(core.dose_follow().cup_offer_g, None, "after a gap");
}

/// `used_at_ms` is `None`, never `Some(0)`, with no wall clock (#788 seed 61).
#[test]
fn used_at_is_none_without_a_wall_clock() {
    let mut core = CremaCore::new_app_start(1);
    core.set_desired_profile(Some(&grams("a", 36.0)), &CupChanges::default(), ms(0));
    core.connect_dose_scale("BOOKOO_SC", &[]);
    weigh(&mut core, 18.0, 100);
    shot(&mut core, 2_000, 14_000);
    let view = core.dose_follow();
    assert_eq!(view.status, DoseFollowStatus::Used);
    assert_eq!(view.used_at_ms, None);
}

/// review-735 / the lead (#878): after a shot, lifting the tared cup (it
/// reads −80 g) and putting the drink back is no return to zero, and a
/// re-tare with the drink still on proves nothing either.
#[test]
fn lifting_the_tared_cup_and_putting_the_drink_back_is_never_offered() {
    let mut core = cup_scale_only(&grams("a", 36.0));
    cup_weigh(&mut core, 0.0, 100);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    for t in (2_100..14_000u64).step_by(100) {
        core.on_notification(Source::ScaleWeight, &bookoo((t - 2_000) as f32 / 545.0), t);
    }
    core.on_notification(Source::De1State, &[2, 0], 14_000);
    core.take_stored_shot(ShotCaptureContext::default());
    cup_weigh(&mut core, 22.0, 20_000);
    cup_weigh(&mut core, -80.0, 22_000);
    cup_weigh(&mut core, 22.0, 24_000);
    assert_eq!(core.dose_follow().cup_offer_g, None, "the drink, put back");
    // Re-tared with the drink on: zero, but nothing came off.
    core.tare_scale();
    cup_weigh(&mut core, 0.0, 26_000);
    cup_weigh(&mut core, 20.0, 28_000);
    assert_eq!(
        core.dose_follow().cup_offer_g,
        None,
        "20 g of milk on the drink"
    );
    // Lifted, tared empty, a dose placed: offered.
    cup_weigh(&mut core, -102.0, 30_000);
    core.tare_scale();
    cup_weigh(&mut core, 0.0, 32_000);
    cup_weigh(&mut core, 18.2, 34_000);
    assert_eq!(core.dose_follow().cup_offer_g, Some(18.2));
}

/// #665 a4: the dose scale's battery rides its reading event for the
/// Devices card, kept between the frames that carry it, and forgotten when
/// the link drops.
#[test]
fn the_dose_scales_battery_rides_its_reading_and_goes_with_the_link() {
    let battery = |out: &CoreOutput| {
        out.events.iter().rev().find_map(|e| match e {
            Event::DoseScaleReading { battery, .. } => Some(*battery),
            _ => None,
        })
    };
    let mut core = with_dose_scale(&grams("a", 36.0));
    let mut frame = bookoo(12.0);
    frame[13] = 64;
    frame[19] = frame[..19].iter().fold(0, |a, &b| a ^ b);
    let out = core.on_notification(Source::DoseScaleWeight, &frame, 100);
    assert_eq!(battery(&out), Some(Some(64)));
    core.disconnect_dose_scale();
    assert_eq!(
        core.connect_dose_scale("BOOKOO_SC", &[]).as_deref(),
        Some("Bookoo")
    );
    assert_eq!(
        core.dose_scale.battery_percent, None,
        "a new link reports its own"
    );
}

// ---- A recipe run on the dose scale (#877, DECISIONS X48) ----------------

/// The flow of each dose-scale reading in `out`.
fn dose_flows(out: &CoreOutput) -> Vec<Option<f32>> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::DoseScaleReading { flow, .. } => Some(*flow),
            _ => None,
        })
        .collect()
}

/// `core` with a one-pour recipe under way that weighs on `on`.
fn run_on(core: &mut CremaCore, on: &str) {
    let doc = de1_domain::RecipeDoc::from_value(serde_json::json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1, "weighOn": on,
        "steps": [{"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 250}}]
    }))
    .unwrap();
    let at = de1_domain::RunNow {
        mono_ms: 0,
        wall_ms: wall(0),
    };
    let mut run =
        de1_domain::RecipeRun::arm(doc, de1_domain::RunArm::default(), "run:1".into(), at);
    run.action(
        &de1_domain::RunAction {
            run_id: "run:1".into(),
            step_id: None,
            action: de1_domain::RunActionKind::Start,
        },
        at,
    );
    *core.user_session.recipe_run.for_test() = Some(run);
}

#[test]
fn a_run_on_the_dose_scale_pours_water_not_beans() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    run_on(&mut core, "doseScale");
    // A 20 g bloom held still is in the dose range: no capture.
    let out = weigh(&mut core, 20.0, 1_000);
    assert!(follow_doses(&out).is_empty());
    // A steady pour at 5 g/s has its flow, writes nothing, and asks for no tare.
    let mut out = CoreOutput::default();
    for i in 0..=30_u64 {
        let g = 20.0 + i as f32 * 0.5;
        let o = core.on_notification(Source::DoseScaleWeight, &bookoo(g), 3_000 + i * 100);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
    let last = dose_flows(&out).pop().flatten().expect("a flow");
    assert!((last - 5.0).abs() < 0.3, "{last}");
    assert!(out.commands.is_empty(), "{:?}", out.commands);
    weigh(&mut core, 180.0, 8_000);
    assert!(!core.dose_follow().above_range);
    // The run over, the next cup's beans fill the dose as before.
    *core.user_session.recipe_run.for_test() = None;
    weigh(&mut core, 0.0, 12_000);
    let out = weigh(&mut core, 18.0, 14_000);
    assert_eq!(follow_doses(&out), [18.0]);
    assert!(dose_flows(&out).iter().all(Option::is_none));
}

#[test]
fn a_run_on_the_cup_scale_leaves_the_dose_scale_to_the_beans() {
    let mut core = with_dose_scale(&grams("a", 36.0));
    run_on(&mut core, "cupScale");
    let out = weigh(&mut core, 18.0, 1_000);
    assert_eq!(follow_doses(&out), [18.0]);
    assert!(dose_flows(&out).iter().all(Option::is_none));
}

/// The dose scale connects again.
fn connect_dose(core: &mut CremaCore) {
    assert!(core.connect_dose_scale("BOOKOO_SC", &[]).is_some());
}

/// The run view's note on its scale (#877): its kind, title and body.
fn scale_note(core: &CremaCore) -> Option<(de1_domain::RunScaleNoteKind, String, String)> {
    let note = core.recipe_run_view()?.scale_note?;
    Some((note.kind, note.title, note.body.unwrap_or_default()))
}

#[test]
fn a_run_says_when_its_dose_scale_drops_and_when_it_is_back() {
    use de1_domain::RunScaleNoteKind::{Back, Lost};
    let mut core = with_dose_scale(&grams("a", 36.0));
    run_on(&mut core, "doseScale");
    weigh(&mut core, 96.4, 1_000);
    assert_eq!(scale_note(&core), None);
    let _ = core.disconnect_dose_scale();
    let lost = (
        Lost,
        "Dose scale lost at 96 g.".to_owned(),
        "The brew goes on, and Crema keeps trying to reconnect. \
         If it isn\u{2019}t back by 250 g, tap Next."
            .to_owned(),
    );
    assert_eq!(scale_note(&core), Some(lost.clone()));
    // Connected isn't back: it has to read.
    connect_dose(&mut core);
    assert_eq!(scale_note(&core), Some(lost));
    let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(131.8), 20_000);
    let back = (Back, "The dose scale is back.".to_owned(), String::new());
    assert_eq!(scale_note(&core), Some(back));
    let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(140.0), 24_900);
    assert!(scale_note(&core).is_some());
    let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(141.0), 25_000);
    assert_eq!(scale_note(&core), None);
}

#[test]
fn a_dose_scale_that_comes_back_at_zero_stays_noted_for_the_run() {
    use de1_domain::RunScaleNoteKind::{Lost, Rezeroed};
    let mut core = with_dose_scale(&grams("a", 36.0));
    run_on(&mut core, "doseScale");
    weigh(&mut core, 96.0, 1_000);
    let drop_and_read = |core: &mut CremaCore, g: f32, t: u64| {
        let _ = core.disconnect_dose_scale();
        assert_eq!(scale_note(core).unwrap().0, Lost);
        connect_dose(core);
        let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(g), t);
    };
    drop_and_read(&mut core, -0.2, 20_000);
    let off = (
        Rezeroed,
        "The dose scale came back at 0 g.".to_owned(),
        "It read 96 g before, so its weights are off for this brew. \
         Tap Next yourself at each step."
            .to_owned(),
    );
    assert_eq!(scale_note(&core), Some(off.clone()));
    // Another drop that keeps that zero doesn't make its weights right.
    let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(40.0), 40_000);
    assert_eq!(scale_note(&core), Some(off.clone()));
    drop_and_read(&mut core, 42.0, 50_000);
    assert_eq!(scale_note(&core), Some(off));
    // The run over, nothing is said.
    *core.user_session.recipe_run.for_test() = None;
    assert!(core.run_scale_state().is_none());
}

#[test]
fn only_a_run_on_the_dose_scale_speaks_of_it() {
    // The cup scale's run doesn't care.
    let mut core = with_dose_scale(&grams("a", 36.0));
    run_on(&mut core, "cupScale");
    weigh(&mut core, 96.0, 1_000);
    let _ = core.disconnect_dose_scale();
    assert_eq!(scale_note(&core), None);
    // Started without it: there is nothing to lose.
    run_on(&mut core, "doseScale");
    let _ = core.disconnect_dose_scale();
    assert_eq!(scale_note(&core), None);
    // Nearly empty when it dropped: no weight is off.
    connect_dose(&mut core);
    weigh(&mut core, 4.0, 10_000);
    let _ = core.disconnect_dose_scale();
    connect_dose(&mut core);
    let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(0.0), 20_000);
    assert_eq!(
        scale_note(&core).unwrap().0,
        de1_domain::RunScaleNoteKind::Back
    );
}
