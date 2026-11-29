//! A shot with no scale: the cup weight is estimated from the DE1's flow
//! (`de1_domain::flow_weight`, Decenza's `FlowScale`), shown and recorded as an
//! estimate, and stops the shot at the weight target only on the opt-in.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
use crate::*;

/// A no-scale shot seen from Idle, flowing from 100 ms, 36 g target on the
/// default 18 g dose.
fn scale_less_shot(opt_in: bool) -> CremaCore {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    core.set_flow_estimate_stop(opt_in);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core
}

/// The Telemetry event's estimate in `out`.
fn estimate(out: &CoreOutput) -> Option<f32> {
    out.events.iter().find_map(|e| match e {
        Event::Telemetry {
            estimated_weight, ..
        } => *estimated_weight,
        _ => None,
    })
}

/// Pour 2.5 ml/s from `from` to `to`, returning the first stop, its time and
/// the last estimate seen.
fn pour(core: &mut CremaCore, from: u64, to: u64) -> (Option<(StopReason, u64)>, Option<f32>) {
    let mut last = None;
    for t in (from..to).step_by(100) {
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        last = estimate(&o).or(last);
        if let Some(reason) = stop_reasons(&o).first() {
            return (Some((*reason, t)), last);
        }
    }
    (None, last)
}

#[test]
fn a_scale_less_shot_reports_the_flow_estimate_and_no_scale_weight() {
    let mut core = scale_less_shot(false);
    let (stop, est) = pour(&mut core, 200, 20_000);
    assert_eq!(stop, None, "off by default: nothing stops on the estimate");
    // ~20 s at 2.5 ml/s is ~50 ml; the puck and group keep 0.95 × 18 + 6.
    let est = est.expect("an estimate");
    assert!((20.0..32.0).contains(&est), "estimated {est} g");
    assert!(
        core.stop_targets_projection().1.weight.is_none(),
        "no weight leg"
    );
}

#[test]
fn the_estimate_stops_the_shot_only_on_the_opt_in() {
    let mut core = scale_less_shot(true);
    assert_eq!(
        core.weight_blocked_note(),
        Some(de1_domain::stop::FLOW_ESTIMATE_NOTE)
    );
    let (stop, est) = pour(&mut core, 200, 60_000);
    let (reason, _) = stop.expect("a stop on the estimate");
    assert_eq!(reason, StopReason::FlowEstimate);
    let est = est.unwrap_or_default();
    assert!(
        (32.0..36.5).contains(&est),
        "stopped at an estimated {est} g"
    );
}

#[test]
fn the_completed_shot_carries_the_estimate_beside_no_yield() {
    let mut core = scale_less_shot(true);
    pour(&mut core, 200, 60_000);
    let out = core.on_notification(Source::De1State, &[2, 0], 60_100);
    let completed = out.events.iter().find_map(|e| match e {
        Event::ShotCompleted {
            final_weight,
            estimated_weight,
            ..
        } => Some((*final_weight, *estimated_weight)),
        _ => None,
    });
    let (final_weight, estimated) = completed.expect("a ShotCompleted");
    assert_eq!(final_weight, None);
    assert!(estimated.is_some_and(|g| g > 30.0), "{estimated:?}");
    let stored = core.pending_shot.take().expect("a pending shot");
    assert_eq!(stored.estimated_weight, estimated);
    assert_eq!(stored.stop_reason, Some(StopReason::FlowEstimate));
}

#[test]
fn a_reporting_scale_hides_the_estimate() {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.set_flow_estimate_stop(true);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    for t in (200..5_000u64).step_by(100) {
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        assert_eq!(estimate(&o), None);
        core.on_notification(Source::ScaleWeight, &bookoo(0.0), t + 1);
    }
}

#[test]
fn no_dose_no_estimate_and_the_limit_stays() {
    let mut core = CremaCore::new();
    core.edit_test_desired(|p, _| {
        p.dose = 0.0;
        p.yield_out = 36.0;
    });
    core.set_test_volume_limit(Some(36.0));
    core.set_flow_estimate_stop(true);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let (stop, est) = pour(&mut core, 200, 60_000);
    assert_eq!(est, None);
    assert_eq!(stop.map(|s| s.0), Some(StopReason::Volume));
}

#[test]
fn a_pour_over_profile_gets_no_estimate() {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    core.set_active_beverage_type(de1_domain::BeverageType::Pourover);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let (_, est) = pour(&mut core, 200, 20_000);
    assert_eq!(est, None);
}

/// B1: a pour-over gets no estimate, so the flow leg must not stand in and
/// take its volume limit away.
#[test]
fn a_pour_over_with_the_opt_in_keeps_its_volume_limit() {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    core.set_test_volume_limit(Some(36.0));
    core.set_active_beverage_type(de1_domain::BeverageType::Pourover);
    core.set_flow_estimate_stop(true);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let (stop, est) = pour(&mut core, 200, 120_000);
    assert_eq!(est, None);
    assert_eq!(stop.map(|s| s.0), Some(StopReason::Volume));
}

/// B1: a shot that opened with no dose has no estimator; a dose dialled
/// mid-shot doesn't make the flow leg stand in.
#[test]
fn a_dose_dialled_mid_shot_keeps_the_volume_limit() {
    let mut core = CremaCore::new();
    core.edit_test_desired(|p, _| {
        p.dose = 0.0;
        p.yield_out = 36.0;
    });
    core.set_test_volume_limit(Some(36.0));
    core.set_flow_estimate_stop(true);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    pour(&mut core, 200, 2_000);
    core.edit_test_desired(|p, _| p.dose = 18.0);
    let (stop, est) = pour(&mut core, 2_000, 120_000);
    assert_eq!(est, None);
    assert_eq!(stop.map(|s| s.0), Some(StopReason::Volume));
}

/// S1: a scale connecting mid-shot doesn't drop the flow leg and bring the
/// volume limit back live past what the cup holds.
#[test]
fn a_scale_connecting_mid_shot_keeps_the_flow_leg() {
    let mut core = scale_less_shot(true);
    core.set_test_volume_limit(Some(36.0));
    let (stop, _) = pour(&mut core, 200, 20_000);
    assert_eq!(stop, None, "50 ml in, 36 ml limit off");
    core.connect_scale("BOOKOO_SC", &[]);
    let mut t = 20_000;
    let mut first = None;
    while t < 60_000 && first.is_none() {
        let o = core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        first = stop_reasons(&o).first().copied().map(|r| (r, t));
        // The scale reads the cup as it fills, from about what the estimate says.
        let cup = 27.0 + (t - 20_000) as f32 * 0.0025;
        let o = core.on_notification(Source::ScaleWeight, &bookoo(cup), t + 1);
        first = first.or(stop_reasons(&o).first().copied().map(|r| (r, t)));
        t += 100;
    }
    let (reason, at) = first.expect("a stop");
    assert_ne!(reason, StopReason::Volume, "the limit stayed off");
    assert!(at > 22_000, "not at once: {reason:?} at {at}");
}
