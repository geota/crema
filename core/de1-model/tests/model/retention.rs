//! The weight-estimate model (#675): refits on weighed rows, honest and not.

use super::*;

/// The sim machine's serial (`World::reconnect_identity`).
pub(crate) const SIM_SERIAL: u32 = 1790;

/// A weighed 18 g shot in the ledger: `v_ml` reached the puck, the scale
/// settled at `settled_g`.
pub(crate) fn weighed_row(
    i: usize,
    v_ml: f32,
    settled_g: f32,
) -> de1_domain::flow_calibration::LedgerRow {
    use de1_domain::flow_calibration::{LedgerRow, RULE_VERSION, RowOutcome};
    LedgerRow {
        shot_id: format!("bad-{i}"),
        seq: 0,
        profile_id: Some("model-profile".into()),
        profile_fingerprint: Some("fp".into()),
        beverage_type: de1_domain::BeverageType::Espresso,
        fw_build: Some(1352),
        scale_model: Some("Bookoo".into()),
        c_shot: Some(1.0),
        rule_version: RULE_VERSION,
        outcome: RowOutcome::Ideal(1.0),
        window: None,
        v_cup_ml: v_ml,
        settled_g: Some(settled_g),
        dose_g: Some(18.0),
        scale_trusted_whole_shot: true,
    }
}

/// A no-scale shot on a machine whose puck and group keep 22 g (Decenza's
/// default says 23.1 g at 18 g: its estimate is honest to a gram), stopping
/// on the estimate, after the ledger gets `rows`. Returns the world after.
pub(crate) fn no_scale_shot_after(rows: &[de1_domain::flow_calibration::LedgerRow]) -> World {
    no_scale_shot_keeping(22.0, rows)
}

/// [`no_scale_shot_after`] on a machine whose puck and group keep
/// `headspace_ml`.
pub(crate) fn no_scale_shot_keeping(
    headspace_ml: f32,
    rows: &[de1_domain::flow_calibration::LedgerRow],
) -> World {
    let mut world = World::new(De1Params::default(), headspace_ml, 5_000, false, false);
    let (mut ledger, _) =
        de1_domain::flow_calibration::FlowCalibrationState::load_json(Some(&world.ledger_json()));
    for row in rows {
        ledger.append(SIM_SERIAL, row.clone());
    }
    world.load_ledger(&ledger.to_json());
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::ScaleDisconnect);
    world.set_flow_estimate_stop(true);
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    world
}

/// The true cup at the shot's flow-estimate stop.
pub(crate) fn estimate_stop_g(world: &World) -> f32 {
    assert_eq!(world.coverage.flow_estimate_stops, 1, "{:?}", world.stops);
    world
        .stops
        .iter()
        .find(|(r, _)| *r == StopReason::FlowEstimate)
        .map(|(_, g)| *g)
        .expect("a flow-estimate stop")
}

/// #675, #778: bad weighings never stop a no-scale shot early. With no
/// ledger that can say, the water leg takes the top of the range (0.95 ×
/// dose + 15 g); a ledger that disagrees with itself bounds nothing, and one
/// that agrees bounds what its shots kept, never under Decenza's. I13 judges
/// the stop on the sim's true cup.
#[test]
fn a_refit_on_bad_weighings_never_stops_a_no_scale_shot_early() {
    let default = no_scale_shot_after(&[]);
    let default_g = estimate_stop_g(&default);
    assert!(default.violations.is_empty(), "{:?}", default.violations);
    assert!(
        (36.0..50.0).contains(&default_g),
        "the default stops past 36 g, not before: {default_g}"
    );
    // Outliers: a scale that read the cup and its saucer, settling far above
    // what poured (each says the group keeps under nothing), and a few
    // stalled scales that settled at a few grams.
    let mut outliers: Vec<_> = (0..17).map(|i| weighed_row(i, 50.0, 60.0)).collect();
    outliers.extend((17..20).map(|i| weighed_row(i, 60.0, 4.0)));
    // A scale that stalled on every shot: each settled at 10 g, so the fit
    // reads a group that keeps a lot.
    let stalls: Vec<_> = (0..20).map(|i| weighed_row(i, 60.0, 10.0)).collect();
    // One wild row amid honest ones (the machine keeps its 22 g).
    let mut one_wild: Vec<_> = (0..19)
        .map(|i| {
            let settled = 36.0 + (i % 3) as f32;
            weighed_row(i, settled + 22.0, settled)
        })
        .collect();
    one_wild.push(weighed_row(19, 40.0, 300.0));
    for (name, rows) in [
        ("outliers", outliers),
        ("stalls", stalls),
        ("one wild", one_wild),
    ] {
        let world = no_scale_shot_after(&rows);
        let grams = estimate_stop_g(&world);
        assert!(
            world.violations.is_empty(),
            "{name}: {:?}",
            world.violations
        );
        // #675's guarantee, kept: never earlier than Decenza's default would
        // have stopped. That one stopped once the water less 0.95 × 18 + 6 g
        // reached 36 g, less its look-ahead (under 1 g at the sim's flow);
        // on this 22 ml machine, a true 37.1 g less that. The bound's floor
        // and the estimate's own keep (the max guard) are both at least
        // Decenza's, so no ledger path skips it.
        let decenza_g = 36.0 + 0.95 * 18.0 + 6.0 - 22.0 - 1.0;
        assert!(
            grams >= decenza_g,
            "{name}: stopped at a true {grams} g, Decenza's default at {decenza_g} g ({:?})",
            world.retention_view()
        );
        let view = world.retention_view();
        assert!(view.base_in_use_g >= 6.0, "{name}: {view:?}");
    }
}

/// #675, #778: honest weighings of a machine that keeps more than Decenza's
/// default (28 g at 18 g: a 10.9 g base) teach the refit, and the water leg
/// stops on what they kept plus the margin: past the target by about the
/// margin, never before it. The default (0.95 × 18 + 15 = 32.1 g) covers
/// the 28 g too.
#[test]
fn an_honest_refit_moves_the_stop_to_the_true_cup() {
    let honest: Vec<_> = (0..20)
        .map(|i| {
            let settled = 36.0 + (i % 3) as f32;
            weighed_row(i, settled + 28.0, settled)
        })
        .collect();
    let default = no_scale_shot_keeping(28.0, &[]);
    let learned = no_scale_shot_keeping(28.0, &honest);
    let (default_g, learned_g) = (estimate_stop_g(&default), estimate_stop_g(&learned));
    let view = learned.retention_view();
    assert!(view.fit.adopted, "{view:?}");
    assert!((view.base_in_use_g - 10.9).abs() < 0.3, "{view:?}");
    assert!(
        (36.0..43.0).contains(&learned_g),
        "learned {learned_g} g, default {default_g} g"
    );
    assert!((36.0..43.0).contains(&default_g), "default {default_g} g");
    // Decenza's 6 g default stopped this 28 g machine early, at a true
    // 36 + 23.1 - 28 = 31.1 g: the bug #778 fixes. Both stops are past it,
    // and past the target.
    assert!(learned.violations.is_empty(), "{:?}", learned.violations);
    assert!(default.violations.is_empty(), "{:?}", default.violations);
}

/// [`no_scale_shot_keeping`], its state reports lost (#897): `n` of them,
/// from the shot's first (`after` `None`) or from the one after the sim's
/// `after` substate.
fn no_scale_shot_losing(
    headspace_ml: f32,
    rows: &[de1_domain::flow_calibration::LedgerRow],
    after: Option<SubState>,
    n: u32,
) -> World {
    let mut world = World::new(De1Params::default(), headspace_ml, 5_000, false, false);
    let (mut ledger, _) =
        de1_domain::flow_calibration::FlowCalibrationState::load_json(Some(&world.ledger_json()));
    for row in rows {
        ledger.append(SIM_SERIAL, row.clone());
    }
    world.load_ledger(&ledger.to_json());
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::ScaleDisconnect);
    world.set_flow_estimate_stop(true);
    world.apply(&Op::Advance { ms: 1_000 });
    let mut spent = 0;
    match after {
        None => {
            world.apply(&Op::LoseStates(n));
            world.apply(&Op::GroupHead(MachineState::Espresso));
        }
        Some(sub) => {
            world.apply(&Op::GroupHead(MachineState::Espresso));
            while world.de1.sub != sub && spent < 30_000 {
                world.apply(&Op::Advance { ms: 100 });
                spent += 100;
            }
            assert_eq!(world.de1.sub, sub, "the shot reaches {sub:?}");
            world.apply(&Op::LoseStates(n));
        }
    }
    world.apply(&Op::Advance { ms: 90_000 - spent });
    world
}

/// The true cup at a shot's first stop, grams, or at its end with none (the
/// machine ended it: later still).
fn first_stop_g(world: &World) -> f32 {
    world
        .stops
        .first()
        .map_or_else(|| world.true_cup_g(), |(_, g)| *g)
}

/// #897: a no-scale shot whose state reports were lost, at its start or
/// mid-way, counts the proven water those reports hid, and only that. Each
/// stops past its target, never before it, and never before the same shot
/// with every report heard: the hidden water is a part of what that one
/// counts. With 0, 22 and 50 ml kept, with no ledger (not at 50: past its
/// range) and with an honest one.
#[test]
fn lost_reports_never_stop_a_no_scale_shot_early() {
    let report = std::env::var_os("HIDDEN_POUR_REPORT").is_some();
    let shapes: [(Option<SubState>, u32); 8] = [
        (None, 1),
        (None, 2),
        (None, 3),
        (None, 4),
        (Some(SubState::Heating), 1),
        (Some(SubState::Heating), 2),
        (Some(SubState::FinalHeating), 1),
        (Some(SubState::FinalHeating), 2),
    ];
    for keep in [0.0_f32, 22.0, 50.0] {
        let honest: Vec<_> = (0..20)
            .map(|i| {
                let settled = 36.0 + (i % 3) as f32;
                weighed_row(i, settled + keep, settled)
            })
            .collect();
        // A machine keeping 50 g is past the no-ledger range (0.95 × dose +
        // 15 g) whatever was heard: only its ledger can bound it.
        let ledgers: &[(&str, &[_])] = if keep > 40.0 {
            &[("honest ledger", &honest[..])]
        } else {
            &[("no ledger", &[][..]), ("honest ledger", &honest[..])]
        };
        for &(ledger, rows) in ledgers {
            let heard = no_scale_shot_keeping(keep, rows);
            let heard_g = first_stop_g(&heard);
            for (after, n) in shapes {
                let world = no_scale_shot_losing(keep, rows, after, n);
                let what = format!("{keep} ml, {ledger}, {n} lost after {after:?}");
                let grams = first_stop_g(&world);
                if report {
                    eprintln!(
                        "{what}: {grams:.1} g (heard {heard_g:.1} g) {:?}",
                        world.stops.first()
                    );
                }
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
                assert!(grams >= 36.0, "{what}: stopped at a true {grams} g");
                assert!(
                    grams >= heard_g - 0.5,
                    "{what}: {grams} g, heard {heard_g} g"
                );
            }
        }
    }
}

/// The reports a default espresso sends, from its first to Idle after it.
const LOST_SHOT_REPORTS: u32 = 6;

/// #897 (review-750 1): a whole espresso whose every report was lost (the
/// core heard Idle throughout), 5 s at rest, then the next one, heard: it
/// stops where the same shot stops on its own. None of the lost one's water
/// is counted toward it.
#[test]
fn a_lost_espresso_s_water_never_reaches_the_next_one() {
    let alone = no_scale_shot_keeping(22.0, &[]);
    let mut world = World::new(De1Params::default(), 22.0, 5_000, false, false);
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::ScaleDisconnect);
    world.set_flow_estimate_stop(true);
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::LoseStates(LOST_SHOT_REPORTS));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(
        world.stops.is_empty(),
        "the core never saw it: {:?}",
        world.stops
    );
    world.apply(&Op::Advance { ms: 5_000 });
    let before = world.true_cup_g();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    let grams = world.stops.first().map(|(_, g)| *g).expect("a stop");
    // On the true cup since the second shot began: the first one's is in it.
    let alone_g = first_stop_g(&alone);
    assert!(
        (grams - before - alone_g).abs() < 0.5,
        "{grams} g in all ({before} g before it), alone {alone_g} g"
    );
}
