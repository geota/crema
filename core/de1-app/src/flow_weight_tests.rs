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
    // #778: with no ledger the stop takes the top of the range a machine
    // keeps out (0.95 × 18 + 15 g), never before the cup; the estimate shown
    // stays the best guess (Decenza's 6 g), so it reads 9 g over at the stop.
    let est = est.unwrap_or_default();
    assert!(
        (44.5..45.5).contains(&est),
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

// ---- The learned retention (#675) -------------------------------------------

const SERIAL: u32 = 1790;

/// A ledger of 20 weighed 18 g shots on machine `SERIAL` whose puck and group
/// keep `0.95 × 18 + base` (with a little noise), at ×1.00.
fn ledger(base: f32) -> String {
    ledger_of(base, 20)
}

/// [`ledger`] with `shots` rows.
fn ledger_of(base: f32, shots: usize) -> String {
    use de1_domain::flow_calibration::{FlowCalibrationState, LedgerRow, RULE_VERSION, RowOutcome};
    let mut state = FlowCalibrationState::default();
    for i in 0..shots {
        let noise = [0.2_f32, -0.3, 0.1, -0.1, 0.25][i % 5];
        let settled = 36.0 + (i % 3) as f32;
        state.append(
            SERIAL,
            LedgerRow {
                shot_id: format!("w{i}"),
                seq: 0,
                profile_id: Some("p".into()),
                profile_fingerprint: Some("fp".into()),
                beverage_type: de1_domain::BeverageType::Espresso,
                fw_build: Some(1352),
                scale_model: Some("Bookoo".into()),
                c_shot: Some(1.0),
                rule_version: RULE_VERSION,
                outcome: RowOutcome::Ideal(1.0),
                window: None,
                v_cup_ml: settled + 0.95 * 18.0 + base + noise,
                settled_g: Some(settled),
                dose_g: Some(18.0),
                scale_trusted_whole_shot: true,
            },
        );
    }
    state.to_json()
}

fn mmr(core: &mut CremaCore, register: de1_protocol::MmrRegister, value: u32) {
    let addr = register.address().to_be_bytes();
    let mut data = vec![4, addr[1], addr[2], addr[3]];
    data.extend_from_slice(&value.to_le_bytes());
    data.resize(20, 0);
    core.on_notification(Source::De1MmrRead, &data, 5);
}

/// [`scale_less_shot`] on an identified DE1 whose ledger is `blob`.
fn learned_shot(blob: Option<&str>, opt_in: bool) -> CremaCore {
    let mut core = CremaCore::new();
    core.load_flow_calibration_json(blob);
    mmr(&mut core, de1_protocol::MmrRegister::FirmwareVersion, 1352);
    mmr(&mut core, de1_protocol::MmrRegister::MachineModel, 2);
    mmr(&mut core, de1_protocol::MmrRegister::SerialNumber, SERIAL);
    core.set_test_profile_yield(Some(36.0));
    core.set_flow_estimate_stop(opt_in);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core
}

#[test]
fn the_live_estimate_uses_the_adopted_model() {
    let blob = ledger(10.0);
    let mut learned = learned_shot(Some(&blob), false);
    let mut default = scale_less_shot(false);
    let (_, a) = pour(&mut learned, 200, 20_000);
    let (_, b) = pour(&mut default, 200, 20_000);
    let (a, b) = (a.unwrap(), b.unwrap());
    // The machine keeps 4 g more than Decenza's 6 g: its estimate reads 4 g
    // less, never more.
    assert!(((b - a) - 4.0).abs() < 0.4, "learned {a} vs default {b}");
    let view = learned.retention_view();
    assert!(view.fit.adopted, "{view:?}");
    assert_eq!(view.machine, FlowCalMachine::Ready);
    assert_eq!(
        serde_json::from_str::<RetentionView>(&learned.retention_view_json()).ok(),
        Some(view.clone())
    );
    assert!((view.base_in_use_g - 10.0).abs() < 0.4);
    assert!(
        view.row.starts_with("Learned from 20 weighed shots"),
        "{}",
        view.row
    );
}

/// #747: a remote shows the hub's learned estimate and its row, from the
/// view the hub sends in its relay snapshot, not its own default; with no
/// view (an older hub) it keeps the default and "Change on the hub.".
#[test]
fn a_remote_shows_the_hubs_estimate_model() {
    let blob = ledger(10.0);
    let mut hub = learned_shot(Some(&blob), false);
    let view = hub.retention_view_json();
    let remote = |hub_view: Option<&str>| {
        let mut core = CremaCore::new();
        core.set_read_only(true);
        core.set_hub_retention_json(hub_view);
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::De1State, &[2, 0], 10);
        core.on_notification(Source::De1State, &[4, 5], 100);
        core
    };
    let mut mirror = remote(Some(&view));
    let mut older = remote(None);
    let (_, on_hub) = pour(&mut hub, 200, 20_000);
    let (_, on_mirror) = pour(&mut mirror, 200, 20_000);
    let (_, on_older) = pour(&mut older, 200, 20_000);
    let (on_hub, on_mirror, on_older) = (on_hub.unwrap(), on_mirror.unwrap(), on_older.unwrap());
    assert!(
        (on_hub - on_mirror).abs() < 0.05,
        "hub {on_hub} vs remote {on_mirror}"
    );
    assert!(
        on_older - on_hub > 3.5,
        "the default reads higher: {on_older}"
    );
    let shown = mirror.retention_view();
    let hubs = hub.retention_view();
    assert_eq!(shown.row, hubs.row);
    assert_eq!(shown.fit, hubs.fit);
    assert_eq!(shown.machine, FlowCalMachine::Remote);
    assert!(!shown.button_enabled);
    assert_eq!(older.retention_view().row, "Change on the hub.");
    // A view that doesn't parse is none.
    let mut broken = remote(Some("{"));
    let (_, est) = pour(&mut broken, 200, 20_000);
    assert!((est.unwrap() - on_older).abs() < 0.05);
}

#[test]
fn a_ledger_bounds_the_no_scale_stop_never_under_decenzas() {
    // #778: a machine whose shots say it keeps almost nothing stops on its
    // ledger's bound, which never goes under Decenza's 0.95 × dose + 6 g: the
    // estimate (Decenza's, the fit not adopted) reads the target there.
    let blob = ledger(0.5);
    let mut learned = learned_shot(Some(&blob), true);
    let mut default = scale_less_shot(true);
    let (a, est) = pour(&mut learned, 200, 60_000);
    let (b, _) = pour(&mut default, 200, 60_000);
    assert!(!learned.retention_view().fit.adopted);
    let est = est.unwrap_or_default();
    assert!(
        (35.8..36.6).contains(&est),
        "the floor: an estimated {est} g"
    );
    // With no ledger, the conservative default stops later.
    assert!(a.unwrap().1 < b.unwrap().1, "{a:?} vs {b:?}");
    // A machine that keeps more stops later than one that keeps less.
    let blob = ledger(12.0);
    let mut more = learned_shot(Some(&blob), true);
    let (c, _) = pour(&mut more, 200, 60_000);
    assert!(c.unwrap().1 > a.unwrap().1, "later: {c:?} vs {a:?}");
}

#[test]
fn a_stored_shot_records_the_model_shots() {
    let blob = ledger(10.0);
    let mut core = learned_shot(Some(&blob), true);
    pour(&mut core, 200, 60_000);
    core.on_notification(Source::De1State, &[2, 0], 60_100);
    for t in (60_200..70_000).step_by(500) {
        core.on_tick(t);
    }
    let shot = core
        .take_stored_shot(ShotCaptureContext::default())
        .expect("a stored shot");
    assert!(shot.estimated_yield.is_some());
    assert_eq!(shot.estimate_model_shots, Some(20));
    // With the default, nothing.
    let mut plain = scale_less_shot(true);
    pour(&mut plain, 200, 60_000);
    plain.on_notification(Source::De1State, &[2, 0], 60_100);
    for t in (60_200..70_000).step_by(500) {
        plain.on_tick(t);
    }
    let shot = plain
        .take_stored_shot(ShotCaptureContext::default())
        .unwrap();
    assert_eq!(shot.estimate_model_shots, None);
    assert!(
        !serde_json::to_string(&shot)
            .unwrap()
            .contains("estimateModelShots")
    );
}

#[test]
fn use_defaults_stops_the_refit_until_learn_again() {
    let blob = ledger(10.0);
    let mut core = learned_shot(Some(&blob), false);
    let out = core.retention_use_defaults();
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::FlowCalibrationChanged))
    );
    let view = core.retention_view();
    assert!(view.use_defaults);
    assert_eq!(view.button, "Learn again");
    assert!((view.base_in_use_g - 6.0).abs() < 1e-6);
    assert!(
        view.row.starts_with("Using standard values"),
        "{}",
        view.row
    );
    assert_eq!(
        core.retention_in_use().0,
        de1_domain::flow_weight::DECENZA_RETENTION
    );
    // It survives the ledger's round trip.
    let saved = core.flow_calibration_json();
    let mut again = learned_shot(Some(&saved), false);
    assert!(again.retention_view().use_defaults);
    again.retention_learn_again();
    let view = again.retention_view();
    assert!(!view.use_defaults && view.fit.adopted);
    assert_eq!(view.button, "Use defaults");
}

#[test]
fn a_missing_or_corrupt_ledger_or_a_remote_keeps_the_default() {
    let blob = ledger(10.0);
    let unseeded = {
        let mut c = learned_shot(None, false);
        c.flow_cal.ledger_ok = false;
        c
    };
    assert_eq!(
        unseeded.retention_in_use().0,
        de1_domain::flow_weight::DECENZA_RETENTION
    );
    let corrupt = learned_shot(Some(&blob[..blob.len() / 2]), false);
    assert_eq!(corrupt.retention_view().machine, FlowCalMachine::NoLedger);
    assert!(!corrupt.retention_view().button_enabled);
    assert_eq!(
        corrupt.retention_in_use().0,
        de1_domain::flow_weight::DECENZA_RETENTION
    );
    let mut remote = learned_shot(Some(&blob), false);
    remote.read_only = true;
    assert_eq!(
        remote.retention_in_use().0,
        de1_domain::flow_weight::DECENZA_RETENTION
    );
    let view = remote.retention_view();
    assert_eq!(view.row, "Change on the hub.");
    assert!(!view.button_enabled);
    assert!(remote.retention_use_defaults().events.is_empty());
    // Too few shots.
    let few = learned_shot(Some(r#"{"machines":{}}"#), false);
    assert!(few.retention_view().row.contains("Weigh 8 or more shots"));
}

#[test]
fn a_fit_not_adopted_says_why() {
    // Shots that say about 6.1 g: the fit doesn't beat the default by 0.3 g.
    let blob = ledger_of(6.0, 8);
    let core = learned_shot(Some(&blob), false);
    let view = core.retention_view();
    assert_eq!(view.fit.shots, 8);
    assert!(!view.fit.adopted, "{view:?}");
    assert!(view.fit.base_g > 6.0, "{view:?}");
    assert_eq!(
        view.row,
        "Standard values are still more accurate on your shots."
    );
    // Shots that say under 6 g: the fit sits on its floor.
    let blob = ledger_of(2.0, 20);
    let view = learned_shot(Some(&blob), false).retention_view();
    assert!(!view.fit.adopted);
    assert_eq!(
        view.row,
        "This machine keeps back less than the standard values. Crema keeps them, so shots never stop early."
    );
    let blob = ledger_of(6.0, 7);
    let view = learned_shot(Some(&blob), false).retention_view();
    assert!(view.row.contains("Weigh 8 or more shots"), "{}", view.row);
}

#[test]
fn a_weighed_shot_on_a_learned_machine_records_no_model_shots() {
    let blob = ledger(10.0);
    let mut core = CremaCore::new();
    core.load_flow_calibration_json(Some(&blob));
    mmr(&mut core, de1_protocol::MmrRegister::FirmwareVersion, 1352);
    mmr(&mut core, de1_protocol::MmrRegister::MachineModel, 2);
    mmr(&mut core, de1_protocol::MmrRegister::SerialNumber, SERIAL);
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    let mut g = 0.0;
    for t in (200..30_000u64).step_by(100) {
        core.on_notification(Source::De1ShotSample, &sample((t / 8) as u16), t);
        g += 0.15;
        core.on_notification(Source::ScaleWeight, &bookoo(g), t + 1);
    }
    core.on_notification(Source::De1State, &[2, 0], 30_100);
    for t in (30_200..40_000).step_by(500) {
        core.on_notification(Source::ScaleWeight, &bookoo(g), t);
        core.on_tick(t);
    }
    let shot = core
        .take_stored_shot(ShotCaptureContext::default())
        .expect("a stored shot");
    assert!(shot.metadata.yield_out.is_some());
    assert_eq!(shot.estimated_yield, None);
    assert_eq!(shot.estimate_model_shots, None);
}

#[test]
fn the_shot_suffix_names_the_weighed_shots() {
    assert_eq!(
        retention_shot_suffix(Some(12)),
        " · learned from 12 weighed shots"
    );
    assert_eq!(
        retention_shot_suffix(Some(1)),
        " · learned from 1 weighed shot"
    );
    assert_eq!(retention_shot_suffix(Some(0)), "");
    assert_eq!(retention_shot_suffix(None), "");
}

// ---- The blind water leg (#753) ---------------------------------------------

/// A tared shot with a scale on an identified DE1 whose ledger is `blob`,
/// the scale then lost before the cup had weight: `Blind`, with a weight
/// target and no estimate leg.
fn blind_shot(blob: Option<&str>) -> CremaCore {
    blind_shot_with(blob, false)
}

/// [`blind_shot`], with "use standard values" on before the shot.
fn blind_shot_with(blob: Option<&str>, use_defaults: bool) -> CremaCore {
    let mut core = CremaCore::new();
    core.load_flow_calibration_json(blob);
    mmr(&mut core, de1_protocol::MmrRegister::FirmwareVersion, 1352);
    mmr(&mut core, de1_protocol::MmrRegister::MachineModel, 2);
    mmr(&mut core, de1_protocol::MmrRegister::SerialNumber, SERIAL);
    if use_defaults {
        core.retention_use_defaults();
    }
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 0);
    core.on_notification(Source::De1State, &[2, 0], 10);
    core.on_notification(Source::De1State, &[4, 5], 100);
    core.on_notification(Source::ScaleWeight, &bookoo(0.0), 200);
    core.disconnect_scale();
    assert_eq!(core.weight_stop_blocked_by(), Some("scale-lost"));
    core
}

/// A blind shot on a machine whose weighed shots agree stops once the
/// water less what the machine keeps out of the cup reaches the target:
/// `36 + 0.95 × 18 + 10.25 + 5` ≈ 68.4 g of water (the residuals' 90th
/// percentile is 10.25). With no ledger, the backstop, 114 ml of pour.
#[test]
fn a_blind_shot_stops_on_the_machines_water_bound() {
    let blob = ledger(10.0);
    let mut core = blind_shot(Some(&blob));
    let (bound, estimate) = pour(&mut core, 200, 90_000);
    let (backstop, _) = pour(&mut blind_shot(None), 200, 90_000);
    let (reason, _) = bound.expect("a stop");
    assert_eq!(reason, StopReason::Volume);
    // The estimate is the same water less the adopted retention: the water at
    // the stop is the estimate plus it, within one 100 ms sample (0.25 ml).
    let base = core.retention_view().base_in_use_g;
    let water = estimate.expect("an estimate") + 0.95 * 18.0 + base;
    assert!(
        (68.0..68.9).contains(&water),
        "stopped at {water} g of water"
    );
    let (reason, at) = backstop.expect("the backstop");
    assert_eq!(reason, StopReason::Volume);
    let first = bound.map_or(0, |(_, t)| t);
    // 114 ml of pour against about 68: some 18 s later at 2.5 ml/s.
    assert!(
        at > first + 15_000,
        "the backstop at {at} ms, the bound at {first} ms"
    );
}

/// Shots that disagree by more than 10 g, too few shots, or "use standard
/// values" bound nothing: the backstop alone.
#[test]
fn a_ledger_that_cant_say_leaves_the_backstop() {
    let (fallback, _) = pour(&mut blind_shot(None), 200, 90_000);
    let few = ledger_of(10.0, 7);
    let (a, _) = pour(&mut blind_shot(Some(&few)), 200, 90_000);
    assert_eq!(a, fallback, "7 shots");
    let mut split: de1_domain::flow_calibration::FlowCalibrationState =
        serde_json::from_str(&ledger_of(5.0, 10)).expect("a ledger");
    let more: de1_domain::flow_calibration::FlowCalibrationState =
        serde_json::from_str(&ledger_of(20.0, 10)).expect("a ledger");
    for row in more.rows(SERIAL) {
        let mut row = row.clone();
        row.shot_id = format!("more-{}", row.shot_id);
        split.append(SERIAL, row);
    }
    assert_eq!(split.rows(SERIAL).len(), 20);
    let (b, _) = pour(&mut blind_shot(Some(&split.to_json())), 200, 90_000);
    assert_eq!(b, fallback, "a 15 g spread");
    let blob = ledger(10.0);
    let (c, _) = pour(&mut blind_shot_with(Some(&blob), true), 200, 90_000);
    assert_eq!(c, fallback, "use standard values");
}

/// #897: a still sample (no flow), as the DE1 streams at rest.
fn still(t: u64) -> [u8; 19] {
    let mut s = sample((t / 8) as u16);
    s[4..6].copy_from_slice(&0u16.to_be_bytes());
    s
}

/// #897: samples every 100 ms from `from` to `to`, flowing (2.5 ml/s at
/// 9 bar) or still.
fn samples(core: &mut CremaCore, from: u64, to: u64, flowing: bool) {
    for t in (from..to).step_by(100) {
        let s = if flowing {
            sample((t / 8) as u16)
        } else {
            still(t)
        };
        core.on_notification(Source::De1ShotSample, &s, t);
    }
}

/// The water the estimate counted toward the cup so far, ml.
fn poured(core: &CremaCore) -> f32 {
    core.flow_weight.map_or(0.0, |e| e.poured_ml())
}

/// An espresso from Idle that pours from 1 s. `heard`: its Preinfusion
/// report at 1 s; otherwise lost with Heating and FinalHeating, and the
/// session opens on Pouring at 3 s (#891's shape). Its water to 5 s.
fn opened_on_pouring(heard: bool) -> f32 {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    samples(&mut core, 100, 1_000, false);
    if heard {
        core.on_notification(Source::De1State, &[4, 4], 1_000);
    }
    samples(&mut core, 1_000, 3_000, true);
    core.on_notification(Source::De1State, &[4, 5], 3_000);
    samples(&mut core, 3_000, 5_000, true);
    poured(&core)
}

/// #897 shape (a): the session opens on Pouring after the reports of the
/// water already moving were lost. The estimate gets that water too, as
/// when they're heard, never more.
#[test]
fn a_session_opened_on_pouring_gets_the_water_lost_reports_hid() {
    let heard = opened_on_pouring(true);
    let lost = opened_on_pouring(false);
    assert!((9.0..11.0).contains(&heard), "4 s at 2.5 ml/s: {heard}");
    assert!(
        lost <= heard + 1e-3,
        "never more than heard: {lost} vs {heard}"
    );
    assert!(
        lost > heard - 0.3,
        "the 2 s before the open count: {lost} vs {heard}"
    );
}

/// #921: the flow-calibration ledger's cup water takes the same credit as
/// the estimate, so a row whose start reports were lost doesn't read low.
#[test]
fn the_ledgers_cup_water_gets_the_water_lost_reports_hid() {
    let run = |heard: bool| {
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::De1State, &[2, 0], 10);
        samples(&mut core, 100, 1_000, false);
        if heard {
            core.on_notification(Source::De1State, &[4, 4], 1_000);
        }
        samples(&mut core, 1_000, 3_000, true);
        core.on_notification(Source::De1State, &[4, 5], 3_000);
        samples(&mut core, 3_000, 5_000, true);
        (
            core.flow_cal_cup_ml().expect("the shot's tracking"),
            poured(&core),
        )
    };
    let (heard, heard_estimate) = run(true);
    let (lost, lost_estimate) = run(false);
    assert!(
        (heard - heard_estimate).abs() < 1e-3,
        "{heard} vs {heard_estimate}"
    );
    assert!(
        (lost - lost_estimate).abs() < 1e-3,
        "{lost} vs {lost_estimate}"
    );
    assert!(
        lost <= heard + 1e-3,
        "never more than heard: {lost} vs {heard}"
    );
    assert!(
        lost > heard - 0.3,
        "the 2 s before the open count: {lost} vs {heard}"
    );
}

/// #897 shape (b): Heating heard, Preinfusion lost: the session is open on
/// Heating's word while the pour runs, and its water counts once proven.
#[test]
fn a_lost_preinfusion_report_still_counts_its_water() {
    let run = |heard: bool| {
        let mut core = CremaCore::new();
        core.set_test_profile_yield(Some(36.0));
        core.on_notification(Source::De1State, &[2, 0], 10);
        samples(&mut core, 100, 1_000, false);
        core.on_notification(Source::De1State, &[4, 1], 1_000);
        samples(&mut core, 1_000, 2_000, false);
        if heard {
            core.on_notification(Source::De1State, &[4, 4], 2_000);
        }
        samples(&mut core, 2_000, 4_000, true);
        core.on_notification(Source::De1State, &[4, 5], 4_000);
        samples(&mut core, 4_000, 6_000, true);
        poured(&core)
    };
    let (heard, lost) = (run(true), run(false));
    assert!(lost <= heard + 1e-3, "{lost} vs {heard}");
    assert!(lost > heard - 0.3, "{lost} vs {heard}");
}

/// #897 (review-750 1): a whole shot whose every report was lost (the core
/// heard Idle throughout), 5 s at rest, then the next espresso: none of the
/// first shot's water reaches the second's estimate.
#[test]
fn a_lost_shot_s_water_never_reaches_the_next_one() {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    samples(&mut core, 100, 1_000, false);
    samples(&mut core, 1_000, 21_000, true);
    samples(&mut core, 21_000, 26_000, false);
    core.on_notification(Source::De1State, &[4, 1], 26_000);
    samples(&mut core, 26_000, 27_000, false);
    assert!(core.flow_weight.is_some(), "the next shot is estimated");
    assert_eq!(poured(&core), 0.0, "nothing carried from the lost shot");
    core.on_notification(Source::De1State, &[4, 4], 27_000);
    samples(&mut core, 27_000, 29_000, true);
    // Its own 2 s, as the integrator times them (about 5 ml): nowhere near
    // the lost shot's 50.
    assert!(poured(&core) < 5.5, "only its own 2 s: {}", poured(&core));
}

/// #897 (review-750 2): a run that another mode's session takes is dropped,
/// not kept for an espresso that opens after it.
#[test]
fn a_run_another_session_took_is_dropped() {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::De1State, &[2, 0], 10);
    samples(&mut core, 100, 1_000, false);
    samples(&mut core, 1_000, 3_000, true);
    core.on_notification(Source::De1State, &[6, 5], 3_000);
    samples(&mut core, 3_000, 4_000, true);
    core.on_notification(Source::De1State, &[4, 5], 4_000);
    samples(&mut core, 4_000, 4_200, true);
    assert!(
        poured(&core) <= 0.5 + 1e-3,
        "its own two samples: {}",
        poured(&core)
    );
}

/// #897 (review-750 4): an app attached mid-pour heard no still sample, so
/// nothing armed a run: only the water after the session opens counts.
#[test]
fn an_attach_mid_pour_gets_no_hidden_water() {
    let mut core = CremaCore::new();
    core.set_test_profile_yield(Some(36.0));
    samples(&mut core, 0, 2_000, true);
    core.on_notification(Source::De1State, &[4, 5], 2_000);
    samples(&mut core, 2_000, 3_000, true);
    assert!(
        poured(&core) <= 2.5 + 1e-3,
        "1 s at 2.5 ml/s: {}",
        poured(&core)
    );
}
