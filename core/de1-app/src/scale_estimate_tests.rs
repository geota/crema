//! The gate, `last`, the estimated leg, a returning scale and a disturbed one
//! (`.scratch/machine-control/DESIGN.md` §3.4, §3.5; PR 8).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use de1_domain::session::{Baseline, Blocked};

use crate::scale_trust_tests::{bookoo, hot_water_core, sample, stop_reasons};
use crate::*;

/// A shot with a `target` g weight target, auto-tare off, flowing from Idle
/// at 100 ms with no Preinfusion substate.
pub(super) fn espresso(target: f32) -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(target));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core
}

/// A pour in progress: the clock, and the water that has really left the
/// group.
pub(super) struct Pour {
    pub t: u64,
    pub poured_ml: f32,
    /// The water the cup doesn't get: the headspace, then nothing.
    pub headspace_ml: f32,
}

impl Pour {
    pub(super) fn from(t: u64, headspace_ml: f32) -> Pour {
        Pour {
            t,
            poured_ml: 0.0,
            headspace_ml,
        }
    }

    /// The true weight in the cup, 1 g a ml past the headspace.
    pub(super) fn cup_g(&self) -> f32 {
        (self.poured_ml - self.headspace_ml).max(0.0)
    }
}

/// What reaches the core in one 100 ms step.
pub(super) struct Step {
    /// A DE1 sample arrives.
    pub sample: bool,
    /// The scale's reading, if one arrives.
    pub reading: Option<f32>,
}

/// Run the pour in 100 ms steps up to `until`: `step(t, cup)` says what
/// arrives. Each sample is 2.5 ml/s; while samples are missing the water
/// still flows, and the integrator catches up on the next. Returns the first
/// stop and the true cup weight then.
pub(super) fn run(
    core: &mut CremaCore,
    pour: &mut Pour,
    until: u64,
    mut step: impl FnMut(u64, f32) -> Step,
) -> Option<(StopReason, f32)> {
    while pour.t < until {
        pour.t += 100;
        let what = step(pour.t, pour.cup_g());
        let mut reasons = vec![];
        if what.sample {
            let o =
                core.on_notification(Source::De1ShotSample, &sample((pour.t / 8) as u16), pour.t);
            reasons.extend(stop_reasons(&o));
            pour.poured_ml = pour.poured_ml.max(core.pour_ml());
        } else {
            pour.poured_ml += 0.26;
        }
        if let Some(g) = what.reading {
            let o = core.on_notification(Source::ScaleWeight, &bookoo(g), pour.t + 1);
            reasons.extend(stop_reasons(&o));
        }
        let o = core.on_tick(pour.t + 2);
        reasons.extend(stop_reasons(&o));
        if let Some(reason) = reasons.first() {
            return Some((*reason, pour.cup_g()));
        }
    }
    None
}

/// Samples, and readings of the true cup only while `cup < lose_at` g.
fn lost_at(lose_at: f32) -> impl FnMut(u64, f32) -> Step {
    let mut lost = false;
    move |_, cup| {
        lost |= cup >= lose_at;
        Step {
            sample: true,
            reading: (!lost).then_some(cup),
        }
    }
}

/// A blind shot's end (#753 step 2): on volume, past the target. With no
/// ledger, the backstop.
fn ends_late(stop: Option<(StopReason, f32)>) {
    let (got, cup) = stop.expect("a stop");
    assert_eq!(got, StopReason::Volume, "stopped at a true {cup} g");
    assert!(cup >= 36.0, "stopped at a true {cup} g");
}

fn near_target(stop: Option<(StopReason, f32)>, reason: StopReason) {
    let (got, cup) = stop.expect("a stop");
    assert_eq!(got, reason, "stopped at a true {cup} g");
    assert!((33.0..39.0).contains(&cup), "stopped at a true {cup} g");
}

/// The capture's "lost for good after the gate" rows: the estimate stops the
/// shot near 36 g.
#[test]
fn a_scale_lost_after_the_gate_stops_on_estimate_near_target() {
    for lose_at in [12.0, 20.0, 30.0] {
        let mut core = espresso(36.0);
        let mut pour = Pour::from(100, 10.0);
        let stop = run(&mut core, &mut pour, 90_000, lost_at(lose_at));
        near_target(stop, StopReason::EstimatedWeight);
    }
}

/// §6: while it estimates, the weight row says so and the shot stays armed.
#[test]
fn the_weight_row_reads_estimating_while_the_scale_is_lost() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    assert_eq!(run(&mut core, &mut pour, 12_000, lost_at(15.0)), None);
    let json: serde_json::Value =
        serde_json::from_str(&core.stop_targets_projection_json()).expect("json");
    assert_eq!(
        json["weightBlockedNote"],
        "Estimating, scale stopped reporting"
    );
    assert_eq!(json["armed"], true);
}

/// Mutation check 7: with the scale lost before water reached the cup there
/// is no estimate. The shot is `Blind` and the backstop bounds it.
#[test]
fn a_scale_lost_before_the_cup_had_weight_never_estimates() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 40.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: (t < 3_000).then_some(cup),
    });
    let (reason, _) = stop.expect("the backstop");
    assert_eq!(reason, StopReason::Volume);
    assert!(
        core.pour_ml() >= 114.0,
        "at the backstop: {} ml",
        core.pour_ml()
    );
}

/// Mutation check 10: a +3.5 g touch for 0.6 s, under the step band, can't
/// open the gate, so a scale lost afterwards leaves the shot `Blind`, not
/// estimating from a cup the water hasn't reached.
#[test]
fn a_bump_never_opens_the_gate() {
    let mut core = espresso(36.0);
    // 4 g of early drips, then the headspace keeps the rest out of the cup.
    let mut pour = Pour::from(100, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: (t < 3_000).then(|| {
            cup + 4.0
                + if (1_500..2_100).contains(&t) {
                    3.5
                } else {
                    0.0
                }
        }),
    });
    let (reason, _) = stop.expect("the backstop");
    assert_eq!(reason, StopReason::Volume, "no estimate from an empty cup");
}

/// Mutation check 8: a passed limit doesn't rearm when the scale is lost
/// after the gate; the estimate stops the shot near its target.
#[test]
fn a_passed_limit_never_rearms_under_lost() {
    let mut core = espresso(36.0);
    core.set_test_volume_limit(Some(36.0));
    let mut pour = Pour::from(100, 20.0);
    let stop = run(&mut core, &mut pour, 90_000, lost_at(20.0));
    near_target(stop, StopReason::EstimatedWeight);
}

/// A scale back within reach of `last` is adopted: weight stops the shot.
#[test]
fn a_returning_scale_within_reach_is_adopted() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let mut gap = 0..0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if gap.is_empty() && cup >= 20.0 {
            gap = t..t + 1_500;
        }
        Step {
            sample: true,
            reading: (!gap.contains(&t)).then_some(cup),
        }
    });
    near_target(stop, StopReason::Weight);
}

/// #412: a scale that read 0 g while the cup filled, before the gate, then
/// went quiet for 1.6 s, comes back on the truth near a 60 g target. A step no
/// pour makes in that gap can't be told from a load set down during it (#748:
/// a 7 g touch, read as coffee, stopped a 36 g shot at a true 28.2 g), so it
/// is a disturbance before the gate: `Blind`, and the backstop ends the shot.
/// Late, never early. Adopting it, as #711 did while the water dispensed
/// could explain it, stopped this one by weight near target.
#[test]
fn a_return_no_pour_explains_goes_the_late_way() {
    let mut core = espresso(60.0);
    let mut pour = Pour::from(100, 0.0);
    let mut gap = 0..0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if gap.is_empty() && cup >= 48.0 {
            gap = t..t + 1_600;
        }
        let reading = if gap.contains(&t) {
            None
        } else if gap.is_empty() {
            Some(0.0)
        } else {
            Some(cup)
        };
        Step {
            sample: true,
            reading,
        }
    });
    let (reason, cup) = stop.expect("a stop");
    assert_eq!(reason, StopReason::Volume, "stopped at a true {cup} g");
    // The cost: the backstop, 60 + 1.5 × 60 = 150 ml, ends it about 90 g over.
    assert!(
        (57.0..=151.0).contains(&cup),
        "stopped at a true {cup} g of 60"
    );
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
}

/// Readings of the true cup on `on(t)` while `cup < lose_at` g, then none.
fn scheduled(on: impl Fn(u64) -> bool, lose_at: f32) -> impl FnMut(u64, f32) -> Step {
    let mut lost = false;
    move |t, cup| {
        lost |= cup >= lose_at;
        Step {
            sample: true,
            reading: (!lost && on(t)).then_some(cup),
        }
    }
}

/// DECISIONS X13: a scale that reports every second is too slow to stop on
/// weight, so it never opens the gate. Lost later, there is no trusted
/// weight to estimate from, and the shot ends on the backstop: late on
/// purpose, never early. It used to open the gate on bands stretched for it
/// (REVIEW-414 M1).
#[test]
fn a_1_hz_scale_never_opens_the_gate_and_ends_late() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let stop = run(
        &mut core,
        &mut pour,
        90_000,
        scheduled(|t| t % 1_000 == 0, 25.0),
    );
    let (reason, cup) = stop.expect("a stop");
    assert_ne!(reason, StopReason::Weight, "a true {cup} g");
    assert_ne!(reason, StopReason::EstimatedWeight, "a true {cup} g");
    assert!(cup > 36.0, "not early: a true {cup} g");
}

/// REVIEW-414 M1, #753 step 2: a scale flapping on 1 s and off 1 s, the
/// model's `Flap { period_ms: 2000 }`, has a gap before the gate, so the shot
/// is blind and ends late, never early. (Before step 2 the gate opened through
/// the flaps, and the estimate stopped it near target.)
#[test]
fn a_flapping_scale_before_the_gate_ends_late() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let stop = run(
        &mut core,
        &mut pour,
        90_000,
        scheduled(|t| t % 2_000 >= 1_000, 25.0),
    );
    ends_late(stop);
}

/// DECISIONS X13: a scale that reports every second is too slow to stop on
/// weight. It's refused, the weight row says so, and the shot ends late on
/// purpose (the backstop), never early. It used to keep its lead through
/// bands stretched for it (REVIEW-414 S1).
#[test]
fn a_1_hz_scale_is_refused_and_never_stops_early() {
    // Reporting every second since well before the shot, as a connected
    // scale does: its pace is known when the shot starts.
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    for k in 0..8u64 {
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), k * 1_000);
    }
    core.on_notification(Source::De1State, &[2, 0], 7_100);
    core.on_notification(Source::De1State, &[4, 5], 7_200);
    let mut pour = Pour::from(7_200, 10.0);
    let stop = run(
        &mut core,
        &mut pour,
        97_000,
        scheduled(|t| t % 1_000 == 0, f32::INFINITY),
    );
    assert_eq!(
        core.weight_blocked_note(),
        Some(de1_domain::session::Blocked::ScaleTooSlow.note())
    );
    let (reason, cup) = stop.expect("a stop");
    assert_ne!(
        reason,
        StopReason::Weight,
        "never by weight: a true {cup} g"
    );
    assert!(cup > 36.0, "not early: a true {cup} g");
}

/// #412, under the band: a scale that read 0 g while the cup filled, then went
/// quiet for 2 s, comes back on about a true 27.8 g, just under the step
/// band's 28.2 g for that gap. Before the gate, the gap makes the shot blind
/// (#753 step 2): late, never early. (On the band alone it stopped at a true
/// 30.1 g; `on_return` then restarted the estimate, which still matters after
/// the gate.)
#[test]
fn a_lie_under_the_band_before_the_gate_ends_late() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 0.0);
    let mut gap = 0..0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if gap.is_empty() && cup >= 22.7 {
            gap = t..t + 2_000;
        }
        let reading = if gap.contains(&t) {
            None
        } else if gap.is_empty() {
            Some(0.0)
        } else {
            Some(cup)
        };
        Step {
            sample: true,
            reading,
        }
    });
    ends_late(stop);
}

/// Like [`run`], at `flow` ml/s, with a reading of the true cup whenever
/// `on(t)`.
fn run_at_flow(
    core: &mut CremaCore,
    flow: f32,
    headspace_ml: f32,
    on: impl Fn(u64) -> bool,
) -> Option<(StopReason, f32)> {
    let mut poured_ml = 0.0;
    let mut t = 100;
    while t < 90_000 {
        t += 100;
        poured_ml += flow * 0.1;
        let cup = (poured_ml - headspace_ml).max(0.0);
        let mut s = sample((t / 8) as u16);
        s[4..6].copy_from_slice(&((flow * 4096.0) as u16).to_be_bytes());
        let mut reasons = stop_reasons(&core.on_notification(Source::De1ShotSample, &s, t));
        if on(t) {
            let o = core.on_notification(Source::ScaleWeight, &bookoo(cup), t + 1);
            reasons.extend(stop_reasons(&o));
        }
        reasons.extend(stop_reasons(&core.on_tick(t + 2)));
        if let Some(reason) = reasons.first() {
            return Some((*reason, cup));
        }
    }
    None
}

/// REVIEW-414 S1: a scale flapping 200 ms on and 1.1 s off makes two
/// readings an on-window, and each first one ends a long gap. Its steps
/// follow the flow before them, so the weight leg keeps its history and its
/// lead: a 6 ml/s hot-water pour to 120 g stops by 121 g, where restarting
/// on every long gap stopped it at 123.6 g.
#[test]
fn a_scale_flapping_two_readings_at_a_time_keeps_its_lead() {
    let mut core = hot_water_core();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
    core.on_notification(Source::De1State, &[6, 5], 100);
    let (reason, cup) = run_at_flow(&mut core, 6.0, 0.0, |t| t % 1_300 < 200).expect("a stop");
    assert!(
        (115.0..121.0).contains(&cup),
        "{reason:?} at a true {cup} g"
    );
}

/// REVIEW-414 N3: one honest gap on a 10 Hz scale, starting 8 g short of the
/// target, stops the shot near it: by weight, or on the estimate when the
/// gap outlasts the stale window near target.
#[test]
fn an_honest_gap_near_target_stops_by_weight() {
    for gap_ms in [1_100, 1_600, 3_000] {
        let mut core = espresso(36.0);
        let mut pour = Pour::from(100, 10.0);
        let mut gap = 0..0;
        let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
            if gap.is_empty() && cup >= 28.0 {
                gap = t..t + gap_ms;
            }
            Step {
                sample: true,
                reading: (!gap.contains(&t)).then_some(cup),
            }
        });
        let (reason, cup) = stop.expect("a stop");
        assert!(
            (33.0..39.0).contains(&cup),
            "a {gap_ms} ms gap: {reason:?} at a true {cup} g"
        );
    }
}

/// P11, and mutation check 11: a returning scale reading far over what the
/// cup could hold (+250 g on return) is refused, and the estimate finishes.
#[test]
fn a_returning_scale_far_over_its_last_is_refused() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let mut gap = 0..0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if gap.is_empty() && cup >= 20.0 {
            gap = t..t + 1_500;
        }
        let reading = if gap.contains(&t) {
            None
        } else if t >= gap.end && !gap.is_empty() {
            Some(cup + 250.0)
        } else {
            Some(cup)
        };
        Step {
            sample: true,
            reading,
        }
    });
    near_target(stop, StopReason::EstimatedWeight);
    let refused = core.session.map(|s| s.baseline);
    assert!(
        matches!(
            refused,
            Some(Baseline::Refused {
                why: Blocked::ScaleRezeroed,
                last: Some(_)
            })
        ),
        "{refused:?}"
    );
}

/// A scale that re-zeroed while away reads under `last − 3 g`: refused too.
#[test]
fn a_returning_scale_that_rezeroed_is_refused() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let mut gap = 0..0;
    let mut zero = 0.0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if gap.is_empty() && cup >= 20.0 {
            gap = t..t + 1_500;
        }
        if t == gap.end {
            zero = cup;
        }
        Step {
            sample: true,
            reading: (!gap.contains(&t)).then_some(cup - zero),
        }
    });
    near_target(stop, StopReason::EstimatedWeight);
}

/// Mutation check 13, and the model's `Bump 18`: a hand on the cup after the
/// gate is a disturbance. The estimate finishes from `last`, near a true
/// 36 g, where the weight leg alone would have stopped at 18.
#[test]
fn a_hand_on_the_cup_after_the_gate_hands_over_to_the_estimate() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(if cup >= 20.0 { cup + 18.0 } else { cup }),
    });
    near_target(stop, StopReason::EstimatedWeight);
}

/// Q6: a physical tare at 20 g of 36 is a downward step: the estimate stops
/// the shot near target instead of 20 g over.
#[test]
fn q6_a_physical_tare_mid_shot_stops_near_target_on_estimate() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(if cup >= 20.0 { cup - 20.0 } else { cup }),
    });
    near_target(stop, StopReason::EstimatedWeight);
}

/// Q6 on a 5 Hz scale, and with a tare that lands reading 0.5 g: the first
/// reading after it is over the 0.3 g a tare lands within, by what the pour
/// added since the reading before (#750's review). It is still a tare, which
/// `last` outlives, not a load coming off: the estimate stops near target,
/// not 10 to 25 g over.
#[test]
fn q6_a_physical_tare_on_a_5_hz_scale_or_landing_at_half_a_gram_stops_near_target() {
    // (report interval ms, what the tare leaves on the scale, g)
    for (every, left) in [(200, 0.0), (100, 0.5), (200, 0.5)] {
        for tare_at in [12.0, 20.0, 28.0] {
            let mut core = espresso(36.0);
            let mut pour = Pour::from(100, 10.0);
            let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
                sample: true,
                reading: t.is_multiple_of(every).then_some(if cup >= tare_at {
                    cup - tare_at + left
                } else {
                    cup
                }),
            });
            let (reason, cup) = stop.expect("a stop");
            assert_eq!(
                reason,
                StopReason::EstimatedWeight,
                "{every} ms, {left} g, tare at {tare_at} g: a true {cup} g"
            );
            assert!(
                (33.0..39.0).contains(&cup),
                "{every} ms, {left} g, tare at {tare_at} g: a true {cup} g"
            );
        }
    }
}

/// #753 step 2, before the gate: a spoon set on the scale while the cup is
/// still empty, in the pour, is a step past the band. The shot is blind: the
/// backstop ends it, late, never early. (Before step 2 a settle moved the zero
/// by it, and weight stayed live.)
#[test]
fn a_load_set_down_before_the_gate_leaves_the_shot_blind() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: Some(if t >= 2_000 { cup + 18.0 } else { cup }),
    });
    ends_late(stop);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-disturbed"));
}

/// §3.5, before the gate: a hand still moving after 2 s refuses the scale
/// as disturbed, which is `Blind`: the backstop bounds the shot at once.
#[test]
fn a_hand_still_moving_before_the_gate_leaves_the_shot_blind() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 60.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: Some(if t >= 2_000 {
            cup + 18.0 + ((t / 100) % 2) as f32 * 3.0
        } else {
            cup
        }),
    });
    let (reason, _) = stop.expect("the backstop");
    assert_eq!(reason, StopReason::Volume);
    assert!(core.pour_ml() >= 114.0);
    assert_eq!(
        core.weight_stop_blocked_by(),
        Some("scale-disturbed"),
        "the row asks for a hand"
    );
}

/// I18: `last` never pairs a reading with a sample over 1 s old. With samples
/// missing for 4.5 s while the scale stays live, then the scale lost, the
/// estimate counts from the last pairing, not from a fresh weight beside a
/// volume that jumps when samples return.
#[test]
fn last_pairs_a_reading_only_with_a_fresh_sample() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 10.0);
    let mut muted = 0..0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if muted.is_empty() && cup >= 8.0 {
            muted = t..t + 4_500;
        }
        Step {
            sample: !muted.contains(&t),
            reading: (muted.is_empty() || t < muted.end).then_some(cup),
        }
    });
    // Pairing allows a sample up to 1 s old, so `last` can sit up to a
    // second's pour (2.6 ml here) behind its weight: within I13's 6 g. Paired
    // with the stale volume instead, the estimate fires near 23 g.
    let (reason, cup) = stop.expect("a stop");
    assert_eq!(reason, StopReason::EstimatedWeight);
    assert!((30.0..39.0).contains(&cup), "stopped at a true {cup} g");
}

/// P2: hot water whose scale stalls mid-pour stops near its target on the
/// estimate, not at `V` by volume.
#[test]
fn p2_hot_water_whose_scale_stalls_stops_near_target_on_estimate() {
    let mut core = hot_water_core();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
    core.on_notification(Source::De1State, &[6, 5], 100);
    assert_eq!(core.hot_water_stop_target_g(), Some(120.0));
    let mut pour = Pour::from(100, 0.0);
    let (reason, cup) = run(&mut core, &mut pour, 90_000, lost_at(60.0)).expect("a stop");
    assert_eq!(reason, StopReason::EstimatedWeight);
    assert!((115.0..122.0).contains(&cup), "stopped at a true {cup} g");
}

/// §3.5: hot water disturbed before the gate is `Blind`, so `V` stands in.
#[test]
fn hot_water_disturbed_before_the_gate_stops_at_its_volume() {
    let mut core = hot_water_core();
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
    core.on_notification(Source::De1State, &[6, 5], 100);
    let mut pour = Pour::from(100, 20.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: Some(if t >= 1_000 { cup + 30.0 } else { cup }),
    });
    let (reason, _) = stop.expect("a stop");
    assert_eq!(reason, StopReason::Volume);
    assert!(
        (119.0..125.0).contains(&core.pour_ml()),
        "{} ml",
        core.pour_ml()
    );
}

/// An estimated stop is stored as `Weight` with `stop_estimated`, and never
/// trains the drip model.
#[test]
fn an_estimated_stop_is_stored_as_weight_and_never_learned() {
    let mut core = espresso(36.0);
    let before = core.saw_model_json();
    let mut pour = Pour::from(100, 10.0);
    let stop = run(&mut core, &mut pour, 90_000, lost_at(20.0));
    assert_eq!(stop.map(|s| s.0), Some(StopReason::EstimatedWeight));
    core.on_notification(Source::De1State, &[2, 0], pour.t + 100);
    core.on_tick(pour.t + 10_000);
    let shot = core.pending_shot.as_ref().expect("a completed shot");
    assert_eq!(shot.stop_reason, Some(StopReason::EstimatedWeight));
    let stored = core
        .take_stored_shot(de1_domain::ShotCaptureContext::default())
        .expect("a stored shot");
    assert_eq!(stored.stop_reason, Some(StopReason::Weight));
    assert!(stored.stop_estimated);
    assert_eq!(core.saw_model_json(), before, "no drip learning");
}

/// A scale back from a gap before the gate with a hand on the cup. The gap
/// makes the shot blind (#753 step 2), so neither the hand nor its lifting can
/// move a stop: the backstop ends it, late. (Before step 2 the hand was
/// adopted, and rule (b) kept the zero when it lifted; kept wrong, the shot
/// stopped 7 g early.)
#[test]
fn a_hand_on_the_cup_after_a_gap_before_the_gate_ends_late() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 40.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: match t {
            600..6_600 => None,
            6_600..6_900 => Some(cup + 7.0),
            _ => Some(cup),
        },
    });
    ends_late(stop);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
}

/// REVIEW-2 #6: a trusted reading under 3 g sends the session back to
/// `Tared`, so `last` can't ride back to an empty cup.
#[test]
fn a_trusted_cup_reading_under_3_g_falls_back_to_tared() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 0.0);
    let mut down: Option<f32> = None;
    run(&mut core, &mut pour, 12_000, |_, cup| {
        if cup >= 10.0 {
            down = Some(down.map_or(cup, |g| g - 0.4));
        }
        Step {
            sample: true,
            reading: Some(down.map_or(cup, |g| g.max(1.0))),
        }
    });
    assert_eq!(core.session.map(|s| s.baseline), Some(Baseline::Tared));
}

/// The band never flags a pour: hot water climbing at up to 12 g/s, the
/// band's own rate, read at 5 Hz with one reading a second late, keeps its
/// weight stop and stops by weight at its 120 g.
#[test]
fn a_fast_hot_water_pour_is_never_a_disturbance() {
    for rate in [4.0f32, 8.0, 12.0] {
        let mut core = hot_water_core();
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), 20);
        core.on_notification(Source::De1State, &[6, 5], 100);
        let mut stop = None;
        for t in (200..30_000u64).step_by(100) {
            // The DE1's samples report the same flow the cup gets.
            let mut s = sample((t / 8) as u16);
            s[4..6].copy_from_slice(&((rate * 4096.0) as u16).to_be_bytes());
            let o = core.on_notification(Source::De1ShotSample, &s, t);
            stop = stop.or(stop_reasons(&o).first().copied());
            // 5 Hz, and nothing between 3 s and 4 s.
            if t % 200 == 0 && !(3_000..4_000).contains(&t) {
                let g = (t - 100) as f32 / 1_000.0 * rate;
                let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
                stop = stop.or(stop_reasons(&o).first().copied());
            }
            if stop.is_some() {
                break;
            }
        }
        let baseline = core.session.map(|s| s.baseline);
        assert!(
            !matches!(baseline, Some(Baseline::Refused { .. })),
            "{rate} g/s: {baseline:?}"
        );
        assert_eq!(stop, Some(StopReason::Weight), "{rate} g/s");
    }
}

/// A stop the machine ignored needed a retry: what landed after it is
/// overshoot, not drip, so it never trains the drip model. Otherwise the
/// next shot would stop short by the learned "drip".
#[test]
fn a_retried_stop_never_trains_the_drip_model() {
    let mut core = espresso(36.0);
    let before = core.saw_model_json();
    let mut pour = Pour::from(100, 10.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup),
    });
    assert_eq!(stop.map(|s| s.0), Some(StopReason::Weight));
    // The machine ignores the stop: it keeps pouring and the core retries.
    let until = pour.t + 3_000;
    run(&mut core, &mut pour, until, |_, cup| Step {
        sample: true,
        reading: Some(cup),
    });
    core.on_notification(Source::De1State, &[4, 6], pour.t + 100);
    core.on_notification(Source::De1State, &[2, 0], pour.t + 1_100);
    for t in (pour.t + 1_200..pour.t + 12_000).step_by(100) {
        core.on_notification(Source::ScaleWeight, &bookoo(pour.cup_g()), t);
        core.on_tick(t);
    }
    assert!(core.pending_shot.is_some() || core.post_shot_settle.is_none());
    assert_eq!(core.saw_model_json(), before, "no drip learning");
}

/// An auto-tare-off espresso opened at `load` g, with a 36 g target, a 40 ml
/// limit and 60 s max time, pouring past a 10 ml headspace.
fn auto_tare_off_shot(load: f32) -> (CremaCore, Option<(StopReason, f32)>) {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.set_test_volume_limit(Some(40.0));
    core.set_max_shot_duration(Some(60.0));
    core.on_notification(Source::ScaleWeight, &bookoo(load), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(load), 50);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let mut pour = Pour::from(100, 10.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + load),
    });
    (core, stop)
}

/// §3.5: with auto-tare off, last shot's 35 g left on the scale when the shot
/// opens refuses the weight stop: it can't be told from coffee, and weight
/// would have stopped the shot at a true 2.7 g. The volume limit ends it
/// instead, and the row says so.
#[test]
fn an_untared_cup_with_auto_tare_off_refuses_the_weight_stop() {
    let (core, stop) = auto_tare_off_shot(35.0);
    let (reason, _) = stop.expect("a stop");
    assert_eq!(reason, StopReason::Volume, "the limit, not weight");
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
    let json: serde_json::Value =
        serde_json::from_str(&core.stop_targets_projection_json()).expect("json");
    assert_eq!(
        json["weightBlockedNote"],
        "Scale wasn't tared \u{2014} weight stop off for this shot"
    );
}

/// The same shot on a tared cup still stops on its 36 g target, and a scale
/// within the 5 g allowance at open still counts.
#[test]
fn a_tared_cup_with_auto_tare_off_still_stops_on_target() {
    for load in [0.0f32, 4.0] {
        let (_, stop) = auto_tare_off_shot(load);
        let (reason, cup) = stop.expect("a stop");
        assert_eq!(reason, StopReason::Weight, "{load} g");
        assert!(
            cup + load > 33.0 && cup + load < 37.0,
            "{load} g: read {}",
            cup + load
        );
    }
}

/// With no limit and no max time, a refused untared cup gets the backstop an
/// unseen session gets, `60 + 1.5 × target` (114 ml at 36 g), never a weight
/// stop.
#[test]
fn an_untared_cup_with_no_limits_stops_at_the_backstop() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(35.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let mut pour = Pour::from(100, 10.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + 35.0),
    });
    assert_eq!(stop.map(|s| s.0), Some(StopReason::Volume));
    assert!(
        (114.0..117.0).contains(&core.pour_ml()),
        "{} ml",
        core.pour_ml()
    );
}

/// An espresso with auto-tare on that heats from 100 ms and flows at
/// `flow_at`. Before flow the scale reads `preheat(t)` every `period` ms; the
/// test plays the scale, so a tare lands only where `preheat` says it does.
/// Returns the core, flowing, and the times the core sent a tare.
fn preheat_then_flow(
    period: u64,
    flow_at: u64,
    preheat: impl Fn(u64) -> f32,
) -> (CremaCore, Vec<u64>, Vec<f32>) {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 100);
    let (mut tares, mut zeroed) = (vec![], vec![]);
    for t in (period..flow_at).step_by(period as usize) {
        let o = core.on_notification(Source::ScaleWeight, &bookoo(preheat(t)), t);
        if o.commands
            .iter()
            .any(|c| matches!(c, Command::WriteScale { .. }))
        {
            tares.push(t);
        }
        zeroed.extend(o.events.iter().filter_map(|e| match e {
            Event::SawAutoZeroed { offset_g } => Some(*offset_g),
            _ => None,
        }));
    }
    core.on_notification(Source::De1State, &[4, 5], flow_at);
    (core, tares, zeroed)
}

/// #389: a spoon set down in preheat after the tare reads as coffee unless
/// the step detector watches from the tare. It does: set down 1.3 s before
/// flow, it's dealt with in preheat and the shot stops at a true 36 g. Set
/// down 0.3 s before flow, its settle is still in flight at first flow, so the
/// shot is blind (#753 step 2): late, never early.
#[test]
fn a_spoon_set_down_in_preheat_moves_the_zero() {
    // 10 Hz; the shot-start tare fires at 400 ms.
    let (mut core, _, _) = preheat_then_flow(100, 2_500, |t| if t >= 1_200 { 6.0 } else { 0.0 });
    let mut pour = Pour::from(2_500, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + 6.0),
    });
    near_target(stop, StopReason::Weight);
    // Too late for the re-tare's four settled readings, and for the settle.
    let (mut core, tares, zeroed) =
        preheat_then_flow(100, 1_500, |t| if t >= 1_200 { 6.0 } else { 0.0 });
    assert_eq!(tares.len(), 1, "the shot-start tare only: {tares:?}");
    assert!(zeroed.is_empty(), "the settle is still in flight at flow");
    let mut pour = Pour::from(1_500, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + 6.0),
    });
    ends_late(stop);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-disturbed"));
}

/// A 5 g spoon settles inside the empty cup's range (rule (b)'s up to 5 g),
/// but higher than before it landed: a load arriving, not one leaving, so the
/// zero moves by it. Kept, the zero would count the spoon as coffee and stop
/// the shot 5 g early.
#[test]
fn a_light_spoon_set_down_in_preheat_moves_the_zero() {
    // 2 Hz: the spoon lands at 3 s and settles into a virtual zero at 4 s,
    // before the late-cup re-tare's four readings are in. With rule (b) gone
    // (#753 step 2) a preheat settle always moves the zero by the step.
    let (mut core, _, zeroed) =
        preheat_then_flow(500, 4_500, |t| if t >= 3_000 { 5.0 } else { 0.0 });
    assert_eq!(zeroed, vec![5.0]);
    core.on_notification(Source::ScaleWeight, &bookoo(5.0), 4_500);
    let mut pour = Pour::from(4_500, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: t.is_multiple_of(500).then_some(cup + 5.0),
    });
    near_target(stop, StopReason::Weight);
}

/// A slow scale (2 Hz) settles the spoon into a virtual zero before the
/// late-cup re-tare's four readings are in. The re-tare then lands and zeroes
/// the spoon too, so the virtual zero goes: kept, it would count the spoon
/// twice and the shot would run 6 g over.
#[test]
fn a_retare_that_lands_over_a_virtual_zero_clears_it() {
    // The shot-start tare fires at 2 s and lands at 2.5 s; the spoon lands at
    // 3 s; the virtual zero latches at 4 s and the re-tare fires at 4.5 s.
    let (mut core, tares, zeroed) = preheat_then_flow(500, 6_000, |t| match t {
        3_000..5_000 => 6.0,
        _ => 0.0,
    });
    assert_eq!(tares, vec![2_000, 4_500]);
    assert_eq!(zeroed, vec![6.0]);
    // The scale's next reading, at first flow.
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 6_000);
    let mut pour = Pour::from(6_000, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: t.is_multiple_of(500).then_some(cup),
    });
    near_target(stop, StopReason::Weight);
}

/// A late-cup re-tare the scale never honours times out, and the settle it
/// fired over still stands: the spoon latches a virtual zero and the shot
/// stops at a true 36 g. Ending the settle when the re-tare fired would leave
/// the spoon reading as coffee, 6 g early.
#[test]
fn a_retare_that_never_lands_leaves_the_virtual_zero() {
    let (mut core, tares, zeroed) =
        preheat_then_flow(100, 4_500, |t| if t >= 2_000 { 6.0 } else { 0.0 });
    assert_eq!(tares.first(), Some(&400), "the shot-start tare");
    assert_eq!(tares.get(1), Some(&2_300), "the re-tare, which never lands");
    assert_eq!(zeroed, vec![6.0]);
    let mut pour = Pour::from(4_500, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + 6.0),
    });
    near_target(stop, StopReason::Weight);
}

/// A hand rested on the cup in preheat and lifted again settles back at the
/// empty cup, so the zero stays (rule (b)) and the core says nothing: no
/// "re-zeroed, 0 g was on it". The shot stops at a true 36 g.
#[test]
fn a_hand_lifted_in_preheat_leaves_the_zero_quietly() {
    let (mut core, _, zeroed) = preheat_then_flow(100, 4_000, |t| match t {
        2_000..2_500 => 8.0,
        _ => 0.0,
    });
    assert!(zeroed.is_empty(), "{zeroed:?}");
    let mut pour = Pour::from(4_000, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup),
    });
    near_target(stop, StopReason::Weight);
}

/// An auto-tare-off espresso that opens in preheat at 100 ms on the scale's
/// readings so far (`before`), then reads `preheat(t)` every 100 ms from
/// 400 ms, after a dropout across the open, and flows at 3 s. Runs it to its
/// stop with `load` g on the cup.
fn auto_tare_off_dropout_shot(
    before: &[(u64, f32)],
    preheat: impl Fn(u64) -> f32,
    load: f32,
) -> (CremaCore, Option<(StopReason, f32)>) {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.set_max_shot_duration(Some(60.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    for &(t, g) in before {
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
    }
    core.on_notification(Source::De1State, &[4, 1], 100);
    for t in (400..3_000).step_by(100) {
        core.on_notification(Source::ScaleWeight, &bookoo(preheat(t)), t);
    }
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    let mut pour = Pour::from(3_000, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + load),
    });
    (core, stop)
}

/// The 2026-11-25 model case: auto-tare off, the scale reads 0 g, then drops
/// out across the open, and a spoon lands on the cup before its next reading.
/// The shot-start reset forgot the user's zero, so that reading was the
/// step detector's first and the spoon read as coffee: the shot stopped at a
/// true 29 g of 36. The detector judges it from the zero, so the spoon
/// settles, the zero moves by it, and the shot stops near 36 g.
#[test]
fn a_spoon_set_down_in_a_dropout_across_an_auto_tare_off_open_moves_the_zero() {
    let (_, stop) = auto_tare_off_dropout_shot(&[(0, 0.0), (50, 0.0)], |_| 6.0, 6.0);
    near_target(stop, StopReason::Weight);
}

/// With auto-tare off, a shot that opens before the scale's first reading has
/// no zero yet: that reading is the user's zero, judged as one at the open
/// is. 6 g, over the 5 g allowance, can't be told from coffee and refuses the
/// weight stop (it would stop the shot at a true 30 g); a tared cup still
/// stops on target.
#[test]
fn an_auto_tare_off_open_before_the_first_reading_takes_the_zero_from_it() {
    let (core, stop) = auto_tare_off_dropout_shot(&[], |_| 6.0, 6.0);
    assert_ne!(stop.map(|s| s.0), Some(StopReason::Weight), "{stop:?}");
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
    let (_, stop) = auto_tare_off_dropout_shot(&[], |_| 0.0, 0.0);
    near_target(stop, StopReason::Weight);
}

/// A weight stop the machine honours, its Idle, and the first drips: the
/// shot is in its post-shot settle. Returns the clock and the cup's weight.
pub(super) fn honoured_stop_into_settle(core: &mut CremaCore) -> (u64, f32) {
    let mut pour = Pour::from(100, 10.0);
    let stop = run(core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup),
    });
    assert_eq!(stop.map(|s| s.0), Some(StopReason::Weight));
    let (t, cup) = (pour.t, pour.cup_g());
    core.on_notification(Source::De1State, &[4, 6], t + 100);
    core.on_notification(Source::De1State, &[2, 0], t + 300);
    core.on_notification(Source::ScaleWeight, &bookoo(cup + 0.4), t + 400);
    core.on_notification(Source::ScaleWeight, &bookoo(cup + 0.8), t + 500);
    assert!(core.post_shot_settle.is_some());
    (t + 500, cup + 0.8)
}

/// A settle that runs its course trains the drip model; one a Disconnect cut
/// short (#320) measured only part of the drip, so it never does (REVIEW-399
/// S1).
#[test]
fn a_settle_cut_short_by_a_reset_never_trains_the_drip_model() {
    let mut settled = espresso(36.0);
    let before = settled.saw_model_json();
    let (t, cup) = honoured_stop_into_settle(&mut settled);
    for at in (t + 100..t + 4_000).step_by(100) {
        settled.on_notification(Source::ScaleWeight, &bookoo(cup + 1.0), at);
        settled.on_tick(at);
    }
    assert!(settled.post_shot_settle.is_none());
    assert_ne!(settled.saw_model_json(), before, "a full settle learns");

    let mut cut = espresso(36.0);
    honoured_stop_into_settle(&mut cut);
    let o = cut.reset();
    assert!(
        o.events
            .iter()
            .any(|e| matches!(e, Event::ShotCompleted { .. }))
    );
    assert_eq!(cut.saw_model_json(), before, "no drip learning");
}

/// REVIEW-404 M1: the slow scale's re-tare lands, but the scale reads 0.5 g
/// after it, over the wait's 0.3 g, so the wait times out with the drop of
/// the load inside it. The reading is nearer 0 than the virtual zero, so the
/// scale zeroed the load and the virtual zero goes. Kept, it would count the
/// load twice: a true 41 g of 36 with a 6 g spoon, 54 g with 20 g.
#[test]
fn a_retare_that_lands_a_little_over_zero_clears_the_virtual_zero() {
    for load in [6.0, 20.0] {
        let (mut core, tares, zeroed) = preheat_then_flow(500, 6_000, |t| match t {
            ..3_000 => 0.0,
            3_000..5_000 => load,
            _ => 0.5,
        });
        assert_eq!(tares, vec![2_000, 4_500], "{load} g");
        assert_eq!(zeroed, vec![load], "{load} g");
        // The scale's next reading, at first flow.
        core.on_notification(Source::ScaleWeight, &bookoo(0.5), 6_000);
        let mut pour = Pour::from(6_000, 30.0);
        let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
            sample: true,
            reading: t.is_multiple_of(500).then_some(cup + 0.5),
        });
        near_target(stop, StopReason::Weight);
    }
}

/// REVIEW-404 M2: the Preinfusion report is lost, so the state says Heating
/// from 1.5 s to 9 s while the cup fills at 2.6 g/s, and the scale goes quiet
/// for 0.9 s at 2 s (over 1 s, a gap in the pour before the gate is blind,
/// #753 step 2). Two samples showing flow, after the still ones of
/// heating, end the preheat, so the step
/// detector stops judging the readings as preheat, and the late-cup re-tare
/// stops too. The shot stops at a true 36 g, on a scale that ignores tares and
/// on one that honours them. Still judged as preheat, the reading back went
/// to a settle that never held, so weight was refused and the backstop
/// stopped the pour at 133 g; and a scale that honours the re-tare zeroed
/// 18 g of coffee, to stop at 54 g.
#[test]
fn a_pour_heard_as_heating_is_not_preheat() {
    for honours_tares in [false, true] {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::De1State, &[4, 1], 100);
        let (mut cup, mut zero, mut tare_at) = (0.0f32, 0.0f32, None::<u64>);
        let mut stops = vec![];
        for t in (200..90_000).step_by(100) {
            if t == 9_000 {
                core.on_notification(Source::De1State, &[4, 5], t);
            }
            if t >= 1_500 {
                let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
                stops.extend(stop_reasons(&o));
                cup += 0.26;
            } else {
                // Heating: samples with no flow.
                let mut still = sample((t / 8) as u16);
                still[2..6].copy_from_slice(&[0, 0, 0, 0]);
                core.on_notification(Source::De1ShotSample, &still, t);
            }
            if tare_at.is_some_and(|at| t >= at) {
                zero = cup;
                tare_at = None;
            }
            if !(2_000..2_800).contains(&t) {
                let o = core.on_notification(Source::ScaleWeight, &bookoo(cup - zero), t + 1);
                if honours_tares
                    && o.commands
                        .iter()
                        .any(|c| matches!(c, Command::WriteScale { .. }))
                {
                    tare_at = Some(t + 200);
                }
                stops.extend(stop_reasons(&o));
            }
            if !stops.is_empty() {
                break;
            }
        }
        let stop = stops.first().map(|r| (*r, cup));
        assert_eq!(
            stop.map(|s| s.0),
            Some(StopReason::Weight),
            "tares honoured: {honours_tares}, true {cup} g"
        );
        near_target(stop, StopReason::Weight);
    }
}

/// The tail of a flow just before the shot (a flush, the last shot) runs
/// into its heating with the reported flow still high. That isn't this
/// shot's pour: preheat is watched until a still sample has come and two
/// flowing ones after it. So a spoon set down 1.3 s before flow is preheat's:
/// it settles or is re-tared away, and the shot stops at a true 36 g. Taking
/// the tail for flow, the spoon read as coffee and stopped the shot 6 g early
/// (and since #753 step 2 it would be a step in the pour: blind).
#[test]
fn a_flows_tail_into_heating_is_not_the_pour() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 100);
    for t in (200..2_500).step_by(100) {
        let mut s = sample((t / 8) as u16);
        if t >= 1_000 {
            s[4..6].copy_from_slice(&[0, 0]);
        }
        core.on_notification(Source::De1ShotSample, &s, t);
        let g = if t >= 1_200 { 6.0 } else { 0.0 };
        core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
    }
    core.on_notification(Source::De1State, &[4, 5], 2_500);
    let mut pour = Pour::from(2_500, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup + 6.0),
    });
    near_target(stop, StopReason::Weight);
}

/// A shot sample with this group pressure, bar, and flow, ml/s.
fn sample_at(t: u64, bar: f32, ml_s: f32) -> [u8; 19] {
    let mut s = sample((t / 8) as u16);
    s[2..4].copy_from_slice(&((bar * 4096.0) as u16).to_be_bytes());
    s[4..6].copy_from_slice(&((ml_s * 4096.0) as u16).to_be_bytes());
    s
}

/// REVIEW-404 M3, in the captures' shape: espresso goes from Idle straight
/// to FinalHeating, 5.5 s of it, whose samples report about 2 ml/s at 0 bar
/// while nothing reaches the cup. A spoon or a light cup set down 3 s in is
/// still preheat's: the step detector and the late-cup re-tare see it, and
/// the shot stops at a true 36 g. Counting FinalHeating's flow as the pour
/// (no pressure floor) ended preheat 0.4 s in: the spoon read as coffee
/// (28.9 g) and the cup stopped the shot at once.
#[test]
fn final_heatings_flow_is_still_preheat() {
    for load in [6.0f32, 40.0] {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::De1State, &[4, 2], 100);
        let (mut cup, mut zero, mut tare_at) = (0.0f32, 0.0f32, None::<u64>);
        let mut stops = vec![];
        for t in (200..90_000).step_by(100) {
            if t == 5_600 {
                core.on_notification(Source::De1State, &[4, 5], t);
            }
            if t.is_multiple_of(200) {
                let s = match t {
                    ..5_600 if t == 200 => sample_at(t, 0.0, 0.14),
                    ..5_600 => sample_at(t, 0.0, 2.0),
                    _ => sample_at(t, 6.0, 2.0),
                };
                stops.extend(stop_reasons(&core.on_notification(
                    Source::De1ShotSample,
                    &s,
                    t,
                )));
            }
            if t >= 5_600 {
                cup += 0.2;
            }
            let gross = cup + if t >= 3_000 { load } else { 0.0 };
            if tare_at.is_some_and(|at| t >= at) {
                zero = gross;
                tare_at = None;
            }
            let o = core.on_notification(Source::ScaleWeight, &bookoo(gross - zero), t + 1);
            if o.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
            {
                tare_at = Some(t + 300);
            }
            stops.extend(stop_reasons(&o));
            if !stops.is_empty() {
                break;
            }
        }
        let cup_true = cup;
        assert!(
            (33.0..39.0).contains(&cup_true),
            "{load} g set down: stopped at a true {cup_true} g ({stops:?})"
        );
    }
}

/// A shot-start tare still waiting (the scale never settled in preheat) when
/// the samples show the pour, with the Preinfusion report lost: it fires on
/// that sample, as at first flow, before the cup gains weight.
#[test]
fn a_waiting_shot_start_tare_fires_when_the_samples_show_the_pour() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 2], 100);
    let mut tared_at = None;
    for t in (200..4_000).step_by(100) {
        // A ringing scale: four readings never sit within 1 g.
        let g = if (t / 100) % 2 == 0 { 1.5 } else { -1.5 };
        let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        assert!(o.commands.is_empty(), "no tare on an unsettled reading");
        // FinalHeating to 2 s, then a pour the state never reports.
        let bar = if t >= 2_000 { 2.0 } else { 0.0 };
        let o = core.on_notification(Source::De1ShotSample, &sample_at(t, bar, 2.0), t + 1);
        if o.commands
            .iter()
            .any(|c| matches!(c, Command::WriteScale { .. }))
        {
            tared_at.get_or_insert(t);
        }
    }
    assert_eq!(tared_at, Some(2_100), "on the second sample of the pour");
}

/// #705: a hand on the cup when the shot-start tare lands is zeroed in; it
/// lifts in preheat, so the step detector moves the zero back by 6 g. Before
/// the gate the scale disconnects and reconnects. The new link may read from
/// another zero, here the empty cup's, and kept, the old virtual zero counted
/// 6 g of nothing as coffee: the shot stopped 6 g early. Whichever zero the
/// scale comes back on, weight is off for the session and the backstop ends
/// the shot, late but never early.
#[test]
fn a_scale_reconnected_before_the_gate_drops_a_virtual_zero() {
    // (what the reconnected scale reads over the true cup)
    for zero in [0.0, -6.0] {
        let (mut core, tares, zeroed) = preheat_then_flow(100, 4_000, |t| match t {
            ..500 => 6.0,
            500..1_500 => 0.0,
            _ => -6.0,
        });
        assert_eq!(tares, vec![400], "the shot-start tare");
        assert_eq!(zeroed, vec![-6.0], "the hand's lift moves the zero");
        let mut pour = Pour::from(4_000, 30.0);
        let early = run(&mut core, &mut pour, 6_000, |_, cup| Step {
            sample: true,
            reading: Some(cup - 6.0),
        });
        assert_eq!(early, None);
        core.disconnect_scale();
        core.connect_scale("BOOKOO_SC", &[]);
        let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
            sample: true,
            reading: Some(cup + zero),
        });
        let (reason, cup) = stop.expect("the backstop");
        assert_eq!(reason, StopReason::Volume, "{zero}: a true {cup} g");
        assert!(core.pour_ml() >= 114.0, "{zero}");
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
    }
}

/// #705 after the gate (#715's review): the same zeroed-in hand, lifted in
/// preheat, then a reconnect once the cup holds 10 g. The returning check's
/// band widens with the gap, so it took the new link's first reading, 6 g
/// heavy, and the weight stop fired 6 g early. Now the reconnect refuses
/// weight, and the estimate finishes from `last` near target.
#[test]
fn a_scale_reconnected_after_the_gate_drops_a_virtual_zero() {
    for zero in [0.0, -6.0] {
        let (mut core, _, zeroed) = preheat_then_flow(100, 4_000, |t| match t {
            ..500 => 6.0,
            500..1_500 => 0.0,
            _ => -6.0,
        });
        assert_eq!(zeroed, vec![-6.0], "the hand's lift moves the zero");
        let mut pour = Pour::from(4_000, 30.0);
        let early = run(&mut core, &mut pour, 20_000, |_, cup| Step {
            sample: true,
            reading: Some(cup - 6.0),
        });
        assert_eq!(early, None);
        assert!(
            matches!(core.session.map(|s| s.baseline), Some(Baseline::Trusted(_))),
            "the gate has opened"
        );
        core.disconnect_scale();
        let gap = run(&mut core, &mut pour, 21_500, |_, _| Step {
            sample: true,
            reading: None,
        });
        assert_eq!(gap, None);
        core.connect_scale("BOOKOO_SC", &[]);
        let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
            sample: true,
            reading: Some(cup + zero),
        });
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-rezeroed"));
        let (reason, cup) = stop.expect("a stop");
        assert_eq!(
            reason,
            StopReason::EstimatedWeight,
            "{zero}: a true {cup} g"
        );
        assert!((33.0..39.0).contains(&cup), "{zero}: a true {cup} g");
    }
}

/// #711 (c): before the gate, a scale back from a 1.5 s gap with 40 g on a
/// cup that holds 7 g of the 7.5 ml poured. No pour makes that step, nor puts
/// that much in the cup: a disturbance, so `Blind`, and the backstop ends the
/// shot. With headspace, the same 40 g fits what the pour could have put in
/// the cup, and reads as coffee: §3.5's known limit.
#[test]
fn a_return_no_pour_could_make_leaves_the_shot_blind() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 0.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: match t {
            ..1_500 => Some(cup),
            1_500..3_000 => None,
            _ => Some(cup + 40.0),
        },
    });
    let (reason, cup) = stop.expect("the backstop");
    assert_eq!(reason, StopReason::Volume, "a true {cup} g");
    assert!(core.pour_ml() >= 114.0);
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
}

/// #711 (b): auto-tare off and no scale when the shot opens. The scale that
/// connects in preheat reads 8 g: whatever is on it can't be told from
/// coffee, so the weight stop is off for the shot, as at an open.
#[test]
fn a_scale_connected_after_an_auto_tare_off_open_is_checked() {
    let mut core = CremaCore::new();
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 100);
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(8.0), 300);
    assert_eq!(
        core.session.map(|s| s.baseline),
        Some(Baseline::Refused {
            why: Blocked::ScaleNotTared,
            last: None
        })
    );
    // One that reads 0 takes the user's zero.
    let mut core = CremaCore::new();
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 100);
    core.connect_scale("BOOKOO_SC", &[]);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 300);
    assert_eq!(core.session.map(|s| s.baseline), Some(Baseline::Tared));
}

/// #711 (e): a scale connected before the shot but silent through its start,
/// so the shot-start tare never reaches it. Its first reading comes 3.5 s into
/// the flow with 31 g on the cup. The tare's wait has given up without seeing
/// it land, so the zero is unknown and weight is refused until a reading near
/// 0 shows the tare: a filling cup never reads 0, and the weight stop is off
/// for the shot (Decenza #1900).
#[test]
fn a_scales_first_reading_mid_shot_meets_the_untared_guard() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 200);
    let mut pour = Pour::from(200, 0.0);
    let stop = run(&mut core, &mut pour, 30_000, |t, cup| Step {
        sample: true,
        reading: (t >= 3_700).then_some(cup + 31.0),
    });
    assert!(
        !matches!(
            stop,
            Some((StopReason::Weight | StopReason::EstimatedWeight, _))
        ),
        "{stop:?}"
    );
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
}

/// #717: in preheat a 12 g bump opens a settle, and the scale disconnects
/// before it ends. The step detector kept the bump as the old link's last
/// reading, so the new link's first, at the empty cup, opened a settle from
/// 12 g; it outlived the late-cup re-tare that a 6 g hand set off, and when
/// the hand lifted the zero latched at -18 g, not -6: 12 g early. A
/// disconnect now drops the detector's last reading, and a tare that lands
/// ends a settle in flight, so the zero moves by the hand alone.
#[test]
fn a_preheat_reconnect_judges_the_new_link_on_its_own() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 100);
    let mut tares = vec![];
    let mut zeroed = vec![];
    let mut feed = |core: &mut CremaCore, from: u64, to: u64, g: &dyn Fn(u64) -> f32| {
        for t in (from..to).step_by(100) {
            let o = core.on_notification(Source::ScaleWeight, &bookoo(g(t)), t);
            if o.commands
                .iter()
                .any(|c| matches!(c, Command::WriteScale { .. }))
            {
                tares.push(t);
            }
            zeroed.extend(o.events.iter().filter_map(|e| match e {
                Event::SawAutoZeroed { offset_g } => Some(*offset_g),
                _ => None,
            }));
        }
    };
    // The shot-start tare lands; a 12 g bump at 1 s opens a settle.
    feed(&mut core, 200, 1_600, &|t| match t {
        1_000..1_300 => 12.0,
        _ => 0.0,
    });
    core.disconnect_scale();
    core.connect_scale("BOOKOO_SC", &[]);
    // Back on the empty cup. A 6 g hand sets off the re-tare, which lands
    // with the hand on; then the hand lifts.
    feed(&mut core, 2_100, 6_000, &|t| match t {
        ..2_600 => 0.0,
        2_600..3_000 => 6.0,
        3_000..3_300 => 0.0,
        _ => -6.0,
    });
    assert_eq!(tares.last(), Some(&2_900), "the re-tare: {tares:?}");
    assert_eq!(zeroed, vec![-6.0], "the hand's lift alone moves the zero");
    core.on_notification(Source::De1State, &[4, 5], 6_000);
    let mut pour = Pour::from(6_000, 30.0);
    let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
        sample: true,
        reading: Some(cup - 6.0),
    });
    near_target(stop, StopReason::Weight);
}

/// #717: a tare that lands zeroes whatever a settle in flight was weighing,
/// so the settle ends with it: settled later, it would move the zero by a
/// step measured from before the tare. Here the late-cup re-tare lands over
/// a spoon still settling.
#[test]
fn a_tare_that_lands_ends_a_settle_in_flight() {
    let (core, tares, zeroed) = preheat_then_flow(100, 2_700, |t| match t {
        2_000..2_500 => 6.0,
        _ => 0.0,
    });
    assert_eq!(tares.get(1), Some(&2_300), "the re-tare");
    assert!(zeroed.is_empty(), "{zeroed:?}");
    assert!(
        core.untared_settle.is_none(),
        "the settle ended with the tare"
    );
}

/// #726's review: before the gate, a scale disconnects and comes back heavy
/// by a load set down across the gap. The step detector's last reading was
/// the cup's, so the new link's first is judged against it, and a step no
/// pour makes in that gap is a disturbance: `Blind`, and the backstop ends
/// the shot. Resetting the detector on every disconnect lost that and stopped
/// these early (a true 16.8 to 22.8 g of 36). It resets only when a settle
/// held its readings back (#717).
#[test]
fn a_load_set_down_across_a_reconnect_before_the_gate_is_a_disturbance() {
    // (gap ms, load g)
    for (gap, load) in [(300, 12.0), (1_000, 18.0), (2_000, 25.0)] {
        let mut core = espresso(36.0);
        let mut pour = Pour::from(100, 0.0);
        let before = run(&mut core, &mut pour, 1_500, |_, cup| Step {
            sample: true,
            reading: Some(cup),
        });
        assert_eq!(before, None);
        core.disconnect_scale();
        let gapped = run(&mut core, &mut pour, 1_500 + gap, |_, _| Step {
            sample: true,
            reading: None,
        });
        assert_eq!(gapped, None);
        core.connect_scale("BOOKOO_SC", &[]);
        let stop = run(&mut core, &mut pour, 90_000, |_, cup| Step {
            sample: true,
            reading: Some(cup + load),
        });
        let (reason, cup) = stop.expect("the backstop");
        assert_eq!(
            reason,
            StopReason::Volume,
            "{gap} ms, {load} g: a true {cup} g"
        );
        assert_eq!(
            core.weight_stop_blocked_by(),
            Some("scale-lost"),
            "{gap} ms, {load} g"
        );
    }
}

/// #748: a scale that read 0 g while the cup filled stalls 0.9 s and comes
/// back with a 5 g touch on the cup. The step is inside the step band, so it
/// reads as coffee (§3.5's limit for a load set down while the scale isn't
/// reporting; a stall over 1 s would make the shot blind, #753 step 2), and
/// the gate opens with the touch in `last`. The touch lifts on
/// a live reading: that fall comes out of `last`, so the estimate counts from
/// the cup, not from the cup and the touch (a true 28.2 g of 36 on main).
#[test]
fn a_load_lifted_after_the_gate_comes_out_of_last() {
    let mut core = espresso(36.0);
    let mut pour = Pour::from(100, 0.0);
    let mut stall = 0..0;
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| {
        if stall.is_empty() && cup >= 5.0 {
            stall = t..t + 800;
        }
        let reading = if stall.is_empty() {
            Some(0.0)
        } else if stall.contains(&t) {
            None
        } else if t < stall.end + 1_500 {
            Some(cup + 5.0)
        } else {
            Some(cup)
        };
        Step {
            sample: true,
            reading,
        }
    });
    let (reason, cup) = stop.expect("a stop");
    assert!(
        matches!(reason, StopReason::Weight | StopReason::EstimatedWeight),
        "{reason:?} at a true {cup} g"
    );
    assert!((33.0..39.0).contains(&cup), "{reason:?} at a true {cup} g");
}

/// #748, from model seed `cc bc333960…`: last shot's 60 g cup still on the
/// scale when the next shot's tare goes out, and the scale drops out while it
/// lands. It comes back reading 12 g: zeroed, with a 12 g load set down since.
/// The wait times out short of 0.3 g, and the 12 g read as coffee: an 18 g
/// shot stopped by weight at a true 10 g. A first tare not seen landing now
/// leaves the zero unknown and weight refused until a reading near 0: a
/// filling cup with 12 g on it never reads 0, and the weight stop is off for
/// the shot.
#[test]
fn a_load_set_down_while_the_tare_lands_unseen_is_never_coffee() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(18.0));
    core.on_notification(Source::ScaleWeight, &bookoo(60.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 1], 100);
    // The settled 60 g fires the shot-start tare at 500 ms; the scale drops
    // out from 700 ms.
    let mut tared = false;
    for t in (200..700).step_by(100) {
        let o = core.on_notification(Source::ScaleWeight, &bookoo(60.0), t);
        tared |= o
            .commands
            .iter()
            .any(|c| matches!(c, Command::WriteScale { .. }));
    }
    assert!(tared, "the shot-start tare");
    core.on_notification(Source::De1State, &[4, 5], 1_400);
    let mut pour = Pour::from(1_400, 0.0);
    let stop = run(&mut core, &mut pour, 90_000, |t, cup| Step {
        sample: true,
        reading: (t >= 1_500).then_some(cup + 12.0),
    });
    assert!(
        !matches!(
            stop,
            Some((StopReason::Weight | StopReason::EstimatedWeight, _))
        ),
        "{stop:?}"
    );
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-not-tared"));
}

/// An espresso with a 36 g target, auto-tare off, entering `substate` at
/// 100 ms (#721's review harness). Then 100 ms steps up to 120 s: a sample
/// each, the true cup being the water dispensed past `headspace` ml, and the
/// scale's reading from `read(t, cup)`; preinfusion turns to pouring at
/// `pour_at`. Returns the first stop and the true cup then.
fn slow_shot(
    target: f32,
    substate: u8,
    pour_at: u64,
    headspace: f32,
    mut read: impl FnMut(u64, f32) -> Option<f32>,
) -> (CremaCore, Option<(StopReason, f32)>) {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_auto_tare(false);
    core.set_test_profile_yield(Some(target));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 50);
    core.on_notification(Source::De1State, &[4, substate], 100);
    let mut t = 100;
    while t < 120_000 {
        t += 100;
        if t == pour_at {
            core.on_notification(Source::De1State, &[4, 5], t);
        }
        let mut reasons = vec![];
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        reasons.extend(stop_reasons(&o));
        let cup = (core.volume_integrator.dispensed_ml() - headspace).max(0.0);
        if let Some(g) = read(t, cup) {
            let o = core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
            reasons.extend(stop_reasons(&o));
        }
        let o = core.on_tick(t + 2);
        reasons.extend(stop_reasons(&o));
        if let Some(reason) = reasons.first() {
            return (core, Some((*reason, cup)));
        }
    }
    (core, None)
}

/// #721's review: #412's scale that reads 0 g while the cup fills, then a
/// 1.6 s gap and the truth, with the gap just after preinfusion. #721 adopted
/// the return because the water dispensed, preinfusion's included, could
/// explain it, and the shot stopped by weight. Since #748 a return past the
/// step band is a disturbance whatever the pour: `Blind`, and the backstop
/// ends it, by the pour's 150 ml plus the preinfusion's water. This records
/// that cost (#750's review).
#[test]
fn a_return_after_preinfusion_goes_the_late_way() {
    for (pour_at, gap_at_g) in [(8_000, 20.0), (12_000, 30.0)] {
        let mut gap = 0..0;
        let (core, stop) = slow_shot(60.0, 4, pour_at, 0.0, |t, cup| {
            if gap.is_empty() && cup >= gap_at_g {
                gap = t..t + 1_600;
            }
            if gap.contains(&t) {
                None
            } else if gap.is_empty() {
                Some(0.0)
            } else {
                Some(cup)
            }
        });
        let (reason, cup) = stop.expect("a stop");
        assert_eq!(reason, StopReason::Volume, "{pour_at}: a true {cup} g");
        assert!((57.0..=185.0).contains(&cup), "{pour_at}: a true {cup} g");
        assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
    }
}
