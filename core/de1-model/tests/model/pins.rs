//! Hand-built pins: shapes the generators found or reviews asked for, each replayed exactly.

use super::*;

/// A world whose core opens on a shot already pouring, with a heavy cup.
pub(crate) fn unseen_shot() -> World {
    let mut world = plain_world();
    world.cup.grams = 60.0;
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::Attach);
    world.apply(&Op::SetStepWeight(Some(3.6)));
    // Past the 5 s arming delay, so a weight leg or a skip could fire.
    world.apply(&Op::Advance { ms: 8_000 });
    world
}

/// I6 on the plainest case: the app opens mid-pour over a cup past target.
#[test]
fn an_attach_mid_pour_leaves_the_cup_alone() {
    let world = unseen_shot();
    assert_eq!(world.coverage.unseen, 1, "the core attached mid-pour");
    let broken: Vec<_> = world
        .violations
        .iter()
        .filter(|v| v.invariant == Invariant::UnseenShotNeverWeighed)
        .collect();
    assert!(broken.is_empty(), "{broken:?}");
}

/// §7, "Start tapped during hot water": Idle and Espresso, as plain writes,
/// with the pour stopped. Whether a DE1 takes an Espresso that lands while the
/// pour winds down is H22's question; the sim's doesn't.
#[test]
fn a_start_tapped_during_hot_water_stops_it_and_pulls_the_shot() {
    let mut world = plain_world();
    // A first shot loads the profile, so the second start needs no upload,
    // which would wait for the pour to end.
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::UserStop);
    world.apply(&Op::Advance { ms: 10_000 });
    assert_eq!(world.de1.state, MachineState::Idle);
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 2_000 });
    let before = world.requests.len();
    world.apply(&Op::AppStart { yield_g: 36.0 });
    let idle = MachineState::Idle as u8;
    let espresso = MachineState::Espresso as u8;
    assert_eq!(world.requests[before..], [(idle, false), (espresso, false)]);
    world.apply(&Op::Advance { ms: 3_000 });
    assert_ne!(world.de1.state, MachineState::HotWater);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// A flow begun after the tap is never bounced: the start stands down and
/// steam carries on.
#[test]
fn a_flow_begun_after_the_tap_stands_the_start_down() {
    let mut world = World::new(De1Params::default(), 0.0, 5_000, false, true);
    world.apply(&Op::LoseWrites(1));
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 40_000 });
    assert_eq!(world.coverage.started, 0);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Review of #364, departure 4: Steam tapped while hot water pours and a
/// profile uploads waits out the guard, then goes out as the user's tap.
#[test]
fn a_users_held_tap_goes_out_once_the_guard_clears() {
    let mut world = plain_world();
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 100 });
    world.apply(&Op::AppRequest(MachineState::Steam));
    world.apply(&Op::Advance { ms: 3_000 });
    assert_eq!(world.coverage.held_releases, 1, "{:?}", world.requests);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Review of #373, must-fix 1: the machine honours a stop but its `Ending`
/// and `Idle` reports are lost, and the user starts a new shot soon after. The
/// new shot's pre-flow report is a new session, so the old owed stop never
/// fires at it.
#[test]
fn a_lost_idle_report_never_lets_an_old_stop_end_the_next_shot() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    while world.coverage.weight_stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a weight stop");
    }
    world.apply(&Op::LoseStates(2));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    // Back within the read-back's reach: attempt 5 would read the new
    // shot's state, which is Espresso too.
    world.apply(&Op::Advance { ms: 1_500 });
    let before = world.requests.len();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 15_000 });
    let stops = world.requests[before..]
        .iter()
        .filter(|(_, stop)| *stop)
        .count();
    assert_eq!(stops, 0, "{:?}", &world.requests[before..]);
    assert_eq!(world.de1.state, MachineState::Espresso, "the new shot runs");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Review of #373, must-fix 2: the shrunk case where the core and the oracle
/// settled the 1 s outage-evidence boundary differently. A sample at or past
/// the wait is late for both.
#[test]
fn the_outage_evidence_boundary_is_settled_the_same_way() {
    for read_only in [false, true] {
        let mut world = World::new(
            De1Params {
                preinfusion: false,
                ending: Ending::None,
                ..De1Params::default()
            },
            0.0,
            5_000,
            read_only,
            false,
        );
        world.apply(&Op::Scale(ScaleMode::Stall));
        world.apply(&Op::GroupHead(MachineState::Espresso));
        world.apply(&Op::Advance { ms: 1_200 });
        world.apply(&Op::MuteSamples { ms: 7_400 });
        world.apply(&Op::LinkDown { ms: 6_500 });
        world.apply(&Op::Advance { ms: 20_000 });
        assert!(world.violations.is_empty(), "{:?}", world.violations);
    }
}

/// Review of #369, with auto-tare off: a hot-water pour that starts while the
/// scale's last reading is stale gets no weight target. When readings come
/// back, the weight is trusted but no weight stop is armed, so the app's `V`
/// leg must stay live. Without it, only the machine's 250 ml packet would
/// end the pour.
#[test]
fn hot_water_started_on_a_stale_scale_still_stops_at_its_volume() {
    let mut world = plain_world();
    // A dose the sim pours well inside the packet's 60 s timeout.
    world.set_hot_water_ml(60.0);
    world.apply(&Op::SetAutoTare(false));
    world.apply(&Op::SetSteamTarget(148.0));
    world.apply(&Op::Advance { ms: 2_000 });
    // The scale goes quiet right after a tick, and the pour's first report
    // lands a second later, before a tick can rewrite the packet to V: the
    // gap a connection-priority change or an HDS wake makes at a flow's start.
    while !world.now_ms().is_multiple_of(1_000) {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::Scale(ScaleMode::Stall));
    world.apply(&Op::Advance { ms: 900 });
    let before = world.requests.len();
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 300 });
    world.apply(&Op::Scale(ScaleMode::Healthy));
    world.apply(&Op::Advance { ms: 120_000 });
    let stops = world.requests[before..]
        .iter()
        .filter(|(_, stop)| *stop)
        .count();
    assert!(stops >= 1, "an app stop: {:?}", &world.requests[before..]);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #316.1: a newer firmware's pour substate is a byte the app doesn't know, so
/// the core hears Heating, then `Unknown`. That is first flow (`DESIGN.md`
/// §3.3): the shot stops by weight at its 36 g target. Before, it never
/// armed a stop and ran to the end of its frames.
#[test]
fn a_pour_heard_only_as_unknown_stops_at_its_target() {
    for preinfusion in [false, true] {
        let mut world = World::new(
            De1Params {
                preinfusion,
                unknown_pour: true,
                ..De1Params::default()
            },
            0.0,
            5_000,
            false,
            false,
        );
        world.apply(&Op::GroupHead(MachineState::Espresso));
        world.apply(&Op::Advance { ms: 90_000 });
        assert_eq!(world.coverage.weight_stops, 1, "a weight stop");
        assert!(
            (34.0..40.0).contains(&world.cup.grams),
            "stopped at {} g",
            world.cup.grams
        );
        assert!(world.violations.is_empty(), "{:?}", world.violations);
    }
}

/// I20 after a lost Idle report: the next shot's pre-flow report opens a new
/// session, which counts its volume from zero and gets a fresh auto-stop, so
/// it too stops at its target.
#[test]
fn a_shot_after_a_lost_idle_report_gets_its_own_stop() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    while world.coverage.weight_stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a weight stop");
    }
    world.apply(&Op::LoseStates(2));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::Advance { ms: 1_500 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 60_000 });
    assert_eq!(world.coverage.replaced, 1, "a new session in espresso");
    assert_eq!(world.coverage.weight_stops, 2, "the new shot's own stop");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #769: a short espresso, stopped and its stop honoured, whose Idle report
/// is lost; then, after a while idle, an espresso whose pre-flow reports are
/// lost too. Both end and begin on frame 0, so no lower frame splits them.
/// Rebuilt by hand from #769's seeds d16b8fae and a36f1fb6, which replay
/// other cases since #784 moved the generator.
/// Returns the world, and whether the core had heard Idle before the second.
pub(crate) fn lost_end_then_another_shot(no_scale: bool) -> (World, bool) {
    let mut world = plain_world();
    if no_scale {
        world.apply(&Op::FlowEstimateStop(true));
        world.apply(&Op::ScaleDisconnect);
    }
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 12_000 });
    assert!(world.de1.group_flow() > 0.3, "pouring");
    world.apply(&Op::UserStop);
    while world.de1.sub != SubState::Ending {
        world.apply(&Op::Advance { ms: 100 });
    }
    // Ending is heard, which honours the stop; the Idle report is lost.
    world.apply(&Op::Advance { ms: 200 });
    world.apply(&Op::LoseStates(1));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    assert_eq!(world.de1.frame, 0, "the short shot ended on frame 0");
    assert_ne!(world.heard(), Some(MachineState::Idle), "its end unheard");
    world.apply(&Op::Advance { ms: 20_000 });
    let heard_idle = world.heard() == Some(MachineState::Idle);
    world.apply(&Op::LoseStates(2));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    (world, heard_idle)
}

/// The DE1 streams samples in Idle at no flow: 5 s of them after a flowing
/// espresso make the core ask the machine its state, and the Idle answer
/// closes the first session. The second shot opens its own, and stops on
/// its weight; before, it ran on in the first one's session with no stop.
#[test]
fn a_lost_end_is_read_back_and_the_next_shot_stops_on_its_weight() {
    let (world, heard_idle) = lost_end_then_another_shot(false);
    assert!(heard_idle, "the quiet samples asked, and Idle answered");
    assert_eq!(world.coverage.replaced, 0, "nothing left to replace");
    assert_eq!(world.stops.len(), 1, "{:?}", world.stops);
    assert!(world.stops[0].1 > 34.0, "on its weight: {:?}", world.stops);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The same with no scale: the second shot, its start unheard, runs blind
/// and stops on the late-only water bound (#753); before, it had no stop.
#[test]
fn a_lost_end_is_read_back_and_the_next_no_scale_shot_gets_a_stop() {
    let (world, heard_idle) = lost_end_then_another_shot(true);
    assert!(heard_idle, "the quiet samples asked, and Idle answered");
    assert_eq!(world.stops.len(), 1, "{:?}", world.stops);
    assert!(world.stops[0].1 >= 36.0, "never early: {:?}", world.stops);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #769: the DE1's link drops after the shot-start tare landed, and the pour
/// begins during the outage. The coffee reaching the scale is no cup put
/// down in preheat: nothing tares it while the core can't tell the machine
/// is pre-flow, and the shot stops on a weight counted from the cup's zero.
/// Before, each settled reading of the pour re-tared it, and the stop came
/// on a weight counted from the last of those zeros. Rebuilt by hand from
/// #769's third case, the committed sample's 10,267th before #784.
#[test]
fn an_outage_over_the_pours_start_never_tares_the_coffee() {
    // review-750's 30 s case comes back with 61 g in the cup, inside the
    // untared-cup guard's window: still bounded, by the water leg or the
    // backstop, never by the profile's end alone.
    for outage_ms in [25_000, 30_000] {
        let params = De1Params {
            heating_ms: 6_000,
            preinfusion: false,
            ..De1Params::default()
        };
        let mut world = World::new(params, 0.0, 5_000, false, false);
        // The realistic oracle: I13-late's outer bound judges a shot no leg
        // ends (an untared cup had none before #753 step 2).
        world.set_strict();
        world.apply(&Op::GroupHead(MachineState::Espresso));
        while world.coverage.tares == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 10_000, "a shot-start tare");
        }
        world.apply(&Op::Advance { ms: 600 });
        assert!(!world.de1.flowing(), "landed, and still pre-flow");
        world.apply(&Op::LinkDown { ms: outage_ms });
        world.apply(&Op::Advance { ms: 60_000 });
        assert_eq!(world.coverage.tares, 1, "the shot-start tare alone");
        assert!(world.violations.is_empty(), "{:?}", world.violations);
        assert_eq!(world.stops.len(), 1, "{outage_ms} ms: {:?}", world.stops);
    }
}

/// I20 on the sample path: a shot ends and another starts during an outage.
/// The link comes back on the new one's first frame, a lower frame than the
/// last sample before the drop, so the core splits on that sample.
#[test]
fn a_shot_begun_during_an_outage_starts_from_zero() {
    let mut world = plain_world();
    world.apply(&Op::SetProfileTarget(None));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    // Frame 2, 45 s into the mode.
    world.apply(&Op::Advance { ms: 45_000 });
    world.apply(&Op::LinkDown { ms: 32_000 });
    world.apply(&Op::Advance { ms: 24_000 });
    assert_eq!(world.de1.state, MachineState::Idle, "the first shot ended");
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 20_000 });
    assert_eq!(world.coverage.replaced, 1, "split on the frame");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// §7's model case, `[AppStart, Advance 4 s, Bump 18]`, on the capture's
/// shape, where water reaches the cup late: a hand on the cup, or a spoon left
/// on the scale, lands in the pour before the gate on a still cup. A step past
/// the band there makes the shot blind (#753 step 2): the backstop ends it.
/// (Before step 2 a settle moved the zero and it stopped at a true 36 g.)
#[test]
fn a_hand_or_a_spoon_on_a_still_cup_before_the_gate_ends_on_the_backstop() {
    for load in [
        ScaleMode::Bump {
            grams: 18.0,
            ms: 3_000,
        },
        ScaleMode::StepUp { grams: 18.0 },
    ] {
        let mut world = World::new(De1Params::default(), 50.0, 5_000, false, false);
        world.apply(&Op::AppStart { yield_g: 36.0 });
        world.apply(&Op::Advance { ms: 4_000 });
        world.apply(&Op::Scale(load));
        while world.coverage.stops == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 120_000, "{load:?}: a stop");
        }
        ended_on_the_backstop(&world, &format!("{load:?}"));
    }
}

/// The same load landing before the gate while the cup is already filling
/// can't hold still to the settle's 1 g band, so after 2 s the scale is
/// refused as disturbed: `Blind`, and the backstop ends the shot at 114 ml.
/// Never an early weight stop.
#[test]
fn a_load_on_a_filling_cup_before_the_gate_leaves_the_shot_to_the_backstop() {
    let mut world = plain_world();
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::Advance { ms: 4_000 });
    world.apply(&Op::Scale(ScaleMode::StepUp { grams: 18.0 }));
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a stop");
    }
    assert_eq!(world.coverage.volume_stops, 1, "the backstop");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Rule (b)'s shrunk repro: the scale stalls before the shot pours into the
/// cup and comes back with a 7 g hand on it. Since #753 step 2 the stall makes
/// the shot blind, so neither the hand nor its lifting can move a stop: the
/// backstop ends it. (Rule (b) kept the zero when the hand lifted; kept wrong,
/// the shot stopped 7 g early.)
#[test]
fn a_stall_and_a_hand_before_the_gate_end_on_the_backstop() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        50.0,
        5_000,
        false,
        false,
    );
    for op in [
        Op::Advance { ms: 200 },
        Op::AppStart { yield_g: 36.0 },
        Op::Advance { ms: 500 },
        Op::Scale(ScaleMode::Stall),
        Op::Advance { ms: 5_900 },
        Op::Scale(ScaleMode::Bump {
            grams: 7.0,
            ms: 300,
        }),
    ] {
        world.apply(&op);
    }
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a stop");
    }
    ended_on_the_backstop(&world, "a stall, then a hand");
}

/// §3.5's band, 3 g + 12 g/s × dt, after the gate: a 5 g or 7 g load is a
/// disturbance and the estimate finishes near target. A 4 g one sits on the
/// band's edge at 10 Hz (4.2 g with the pour's own gain): read as coffee, it
/// costs at most I13's 6 g.
#[test]
fn a_load_after_the_gate_stays_within_tolerance() {
    // 7 g is the band's own check: under a band widened to 8 g it would read
    // as coffee and stop the shot about 8 g early, which I13 catches.
    for grams in [7.0, 4.0, 5.0] {
        let mut world = plain_world();
        world.apply(&Op::GroupHead(MachineState::Espresso));
        while world.true_cup_g() < 25.0 {
            world.apply(&Op::Advance { ms: 100 });
        }
        world.apply(&Op::Scale(ScaleMode::Bump { grams, ms: 2_000 }));
        while world.coverage.stops == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 120_000, "{grams} g: a stop");
        }
        // I13 first: the oracle's exemption doesn't cover a load seen
        // arriving on a live reading.
        assert!(
            world.violations.is_empty(),
            "{grams} g: {:?}",
            world.violations
        );
        let cup = world.true_cup_g();
        assert!(cup >= 30.0, "{grams} g: stopped at a true {cup} g");
        if grams >= 5.0 {
            assert_eq!(world.coverage.estimated_stops, 1, "{grams} g: on estimate");
        }
    }
}

/// The known limit (`DESIGN.md` §3.5): a scale back from a gap before the gate
/// already carrying a load reads it as coffee and can stop early. The oracle
/// skips I13 for exactly this shape, while the load stays.
#[test]
fn a_scale_back_loaded_before_the_gate_is_the_known_limit() {
    let mut world = World::new(De1Params::default(), 50.0, 5_000, false, false);
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::Scale(ScaleMode::Silent));
    world.apply(&Op::Advance { ms: 5_000 });
    world.apply(&Op::Scale(ScaleMode::StepUp { grams: 23.0 }));
    world.apply(&Op::Advance { ms: 90_000 });
    assert_eq!(world.coverage.unseen_loads, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Drip learning skips a stop that needed a retry. Three shots lose their
/// stop's first writes, so each overshoots while the core retries; that
/// overshoot is not drip. The next, clean shot still stops on target.
#[test]
fn a_clean_shot_after_ignored_stops_stops_on_target() {
    let mut world = plain_world();
    for shot in 0..4 {
        world.apply(&Op::GroupHead(MachineState::Espresso));
        if shot < 3 {
            // Lost before the stop goes out: two writes per shot, retried.
            world.apply(&Op::Advance { ms: 15_000 });
            world.apply(&Op::LoseWrites(2));
        }
        let stops = world.coverage.stops;
        while world.coverage.stops == stops {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 600_000, "shot {shot} stops");
        }
        if shot == 3 {
            let cup = world.true_cup_g();
            assert!((33.0..40.0).contains(&cup), "stopped at a true {cup} g");
        }
        while world.de1.state != MachineState::Idle {
            world.apply(&Op::Advance { ms: 100 });
        }
        world.apply(&Op::Advance { ms: 15_000 });
    }
    assert!(world.coverage.retries >= 3, "the first stops were retried");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The returning check's bounds, each in the model: after the gate the scale
/// stalls for 2 s and comes back 20 g heavier than the cup could be (the
/// upper bound), or zeroed (the lower bound). Both are refused, and the
/// estimate stops the shot near target. Without the upper bound the 20 g is
/// adopted and I13 fails; without the lower bound the re-zero is adopted and
/// the shot runs on past target, which only this case's bound sees (I13 is an
/// early-stop invariant).
#[test]
fn a_returning_scale_outside_the_band_is_refused() {
    for back in [
        ScaleMode::StepUp { grams: 20.0 },
        ScaleMode::GapRezero { ms: 2_000 },
    ] {
        let mut world = plain_world();
        world.apply(&Op::GroupHead(MachineState::Espresso));
        while world.true_cup_g() < 20.0 {
            world.apply(&Op::Advance { ms: 100 });
        }
        if back == (ScaleMode::StepUp { grams: 20.0 }) {
            world.apply(&Op::Scale(ScaleMode::Stall));
            world.apply(&Op::Advance { ms: 2_000 });
        }
        world.apply(&Op::Scale(back));
        while world.coverage.stops == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 120_000, "{back:?}: a stop");
        }
        assert!(
            world.violations.is_empty(),
            "{back:?}: {:?}",
            world.violations
        );
        assert_eq!(world.coverage.estimated_stops, 1, "{back:?}: on estimate");
        let cup = world.true_cup_g();
        assert!(
            (33.0..40.0).contains(&cup),
            "{back:?}: stopped at a true {cup} g"
        );
    }
}

/// Run an espresso to its stop, the ops after `GroupHead` applied at their
/// times (ms after it); the shot must stop near target with nothing broken.
/// Never early, and only late for a reason: near a 36 g target, or blind
/// before the gate (#753 step 2) and ended on the backstop, with no weight
/// stop at all.
pub(crate) fn near_target_or_blind(world: &World, name: &str) {
    let cup = world.true_cup_g();
    assert!(cup >= 33.0, "{name}: stopped at a true {cup} g");
    if cup >= 40.0 {
        assert_eq!(world.coverage.weight_stops, 0, "{name}: a true {cup} g");
        assert_eq!(world.coverage.volume_stops, 1, "{name}: the backstop");
    }
}

/// The backstop ended a shot that was blind before the gate (#753 step 2):
/// no weight stop, nothing early, nothing broken.
pub(crate) fn ended_on_the_backstop(world: &World, name: &str) {
    assert_eq!(world.coverage.weight_stops, 0, "{name}: no weight stop");
    assert_eq!(world.coverage.volume_stops, 1, "{name}: the backstop");
    assert!(
        world.true_cup_g() >= 36.0,
        "{name}: a true {} g",
        world.true_cup_g()
    );
    assert!(
        world.violations.is_empty(),
        "{name}: {:?}",
        world.violations
    );
}

/// Two drops with no state heard between them are one outage, measured from
/// the first, as the core measures it. Six lost reports hide everything after
/// the first drop: shot 1's pour, Idle, a steam session and a new shot's
/// pre-flow. The core next hears the new shot pouring 60.1 s after the first
/// drop, past the 60 s limit, so it can't tell the shot and refuses its weight
/// as unseen. A new shot did begin unseen; the oracle had counted the outage
/// from the second drop and called it the same shot (I6).
#[test]
fn two_drops_with_nothing_heard_between_are_one_outage() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        0.0,
        5_000,
        false,
        false,
    );
    for op in [
        Op::Scale(ScaleMode::TransientZero),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 200 },
        Op::LoseStates(6),
        Op::LinkDown { ms: 1_300 },
        Op::Advance { ms: 1_200 },
        Op::AppRequest(MachineState::Steam),
        Op::Advance { ms: 3_500 },
        Op::LinkDown { ms: 8_800 },
        Op::Advance { ms: 53_900 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 5_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// I20's oracle compares frames within one shot, as the core does (`DESIGN.md`
/// §3.3, outage evidence). Two lost reports hide shot 1's end; the core next
/// hears shot 2 from Heating, a new session since flow can't go backwards.
/// Its samples are muted, then the link drops before the core hears one. The
/// first sample back is on frame 0 of shot 2, lower than shot 1's last, but
/// shot 2 was seen from its start: the core keeps its session and the
/// auto-stop it built at first flow. The oracle had kept shot 1's frame across
/// the replacement and called shot 2 one begun during the outage.
#[test]
fn a_replaced_shot_forgets_the_old_shots_frame() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::Prompt,
            ..De1Params::default()
        },
        0.0,
        5_000,
        true,
        false,
    );
    for op in [
        Op::Advance { ms: 8_700 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 7_100 },
        Op::LoseStates(2),
        Op::Advance { ms: 3_300 },
        Op::Advance { ms: 13_200 },
        Op::Advance { ms: 12_700 },
        Op::Advance { ms: 28_400 },
        Op::Advance { ms: 2_900 },
        Op::GroupHead(MachineState::Espresso),
        Op::MuteSamples { ms: 3_400 },
        Op::Advance { ms: 2_000 },
        Op::LinkDown { ms: 5_600 },
        Op::Advance { ms: 100 },
    ] {
        world.apply(&op);
    }
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(world.coverage.replaced >= 1, "shot 2 replaced shot 1");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// §3.5's known limit, a scale back loaded before the gate, where the gap is
/// a reconnect: mid-shot, before water reaches the cup, the scale drops and a
/// new connection comes back with a hand on the cup. Its first reading has
/// nothing before it to compare with, so the hand reads as coffee; when it
/// lifts, the step detector moves the zero by the step alone, keeping the
/// hand in, and the shot stops 6 g early. The oracle counts a connect as a
/// gap and skips I13 for it, as for a scale back from a gap.
#[test]
fn a_scale_connected_mid_shot_with_a_hand_on_it_is_the_known_limit() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        50.0,
        5_000,
        false,
        false,
    );
    for op in [
        Op::AppStart { yield_g: 18.0 },
        Op::Advance { ms: 5_600 },
        Op::Advance { ms: 27_700 },
        Op::Advance { ms: 8_900 },
        Op::Advance { ms: 100 },
        Op::AppStart { yield_g: 36.0 },
        Op::Advance { ms: 8_200 },
        Op::ScaleDisconnect,
        Op::ScaleConnect,
        Op::Scale(ScaleMode::Bump {
            grams: 6.0,
            ms: 300,
        }),
        Op::Advance { ms: 100 },
    ] {
        world.apply(&op);
    }
    world.apply(&Op::Advance { ms: 90_000 });
    assert_eq!(world.coverage.unseen_loads, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The 4 committed seeds whose cases the scale pace moved, as the shrunk cases
/// their lines record: each still runs the shape it was added for.
#[test]
fn committed_cases_the_pace_moved() {
    let base = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 0.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: Vec::new(),
    };
    let cases = [
        // 4a044bc1, #373: a new shot is never stopped by the last one's owed
        // stop.
        Case {
            ops: vec![
                Op::GroupHead(MachineState::Espresso),
                Op::LinkDown { ms: 5_100 },
                Op::Advance { ms: 9_900 },
                Op::LoseStates(1),
                Op::Advance { ms: 24_800 },
                Op::Advance { ms: 26_800 },
                Op::GroupHead(MachineState::Espresso),
            ],
            ..base.clone()
        },
        // 2d86449a, #388: a 7 g hand on a scale back from a stall, before
        // water reaches the cup.
        Case {
            headspace_ml: 50.0,
            ops: vec![
                Op::Advance { ms: 100 },
                Op::Advance { ms: 100 },
                Op::AppStart { yield_g: 18.0 },
                Op::Advance { ms: 500 },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: 5_900 },
                Op::Scale(ScaleMode::Bump {
                    grams: 7.0,
                    ms: 300,
                }),
                Op::Advance { ms: 100 },
            ],
            ..base.clone()
        },
        // 09fe8463, #388: a re-zero in a second shot after a dialled 60 g.
        Case {
            ops: vec![
                Op::UserStop,
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: 3_000 },
                Op::Dial(Some(60.0)),
                Op::Advance { ms: 10_500 },
                Op::Advance { ms: 3_100 },
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: 5_000 },
                Op::Scale(ScaleMode::Rezero),
                Op::Advance { ms: 100 },
            ],
            ..base.clone()
        },
        // 76e298a3, #388: a re-zero as a flush follows lost states.
        Case {
            pre_flush: true,
            ops: vec![
                Op::AppStart { yield_g: 18.0 },
                Op::Advance { ms: 21_000 },
                Op::LoseStates(2),
                Op::AppRequest(MachineState::HotWaterRinse),
                Op::Scale(ScaleMode::Rezero),
            ],
            ..base
        },
    ];
    for case in &cases {
        let world = run(case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        assert!(broken.is_empty(), "{:?}: {broken:#?}", case.ops);
    }
}

/// An espresso of `target_g` on a scale at `pace`, lost for good at a true
/// `lost_at_g` if given, run to its end.
pub(crate) fn paced_shot(
    pace: ScaleMode,
    target_g: f32,
    headspace_ml: f32,
    lost_at_g: Option<f32>,
) -> World {
    let mut world = World::new(De1Params::default(), headspace_ml, 5_000, false, false);
    world.apply(&Op::Scale(pace));
    world.apply(&Op::SetProfileTarget(Some(target_g)));
    if let Some(grams) = lost_at_g {
        world.apply(&Op::StallAt { grams });
    }
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 120_000 });
    world
}

/// REVIEW-414 M1: on a pulsing scale, every on-window is a return. A core
/// that restarted its own flow estimate on each one never opened the gate, so
/// a scale lost later left the session `Blind`, and a 36 g shot ran to the
/// 114 ml backstop (on 034f33d5). I22 judges that session: an honest scale
/// lost for good after the gate must be stopped near target by the estimate,
/// and with no stop at all a 60 g shot runs on to its frames' end, which I22
/// judges too. The sparse paces M1 also named are refused since X13
/// ([`a_too_slow_scale_is_refused_and_ends_late`]). A flap or pulse whose off
/// windows are gaps of 1 s or more before the gate is blind since #753 step 2,
/// and ends late instead.
#[test]
fn a_slow_scale_lost_after_the_gate_stops_on_the_estimate() {
    let paces = [
        ScaleMode::Healthy,
        ScaleMode::Flap { period_ms: 2_000 },
        ScaleMode::Pulse {
            on_ms: 500,
            off_ms: 1_100,
        },
        ScaleMode::Pulse {
            on_ms: 1_000,
            off_ms: 1_100,
        },
        ScaleMode::Pulse {
            on_ms: 200,
            off_ms: 1_100,
        },
    ];
    for pace in paces {
        for (target, lost_at) in [(36.0, 25.0), (60.0, 40.0)] {
            for headspace in [0.0, 50.0] {
                let world = paced_shot(pace, target, headspace, Some(lost_at));
                let what = format!("{pace:?}, {target} g, {headspace} ml, lost at {lost_at} g");
                if world.coverage.estimated_stops == 0 {
                    assert!(pace != ScaleMode::Healthy, "{what}: on estimate");
                    assert!(world.true_cup_g() >= target, "{what}: late, never early");
                } else {
                    assert_eq!(world.coverage.lost_judged, 1, "{what}: judged");
                }
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
            }
        }
    }
}

/// A pulsing scale, honest to the end: each stops within I22's 6 g, or, its
/// 1.1 s off-windows being gaps before the gate, is blind (#753 step 2) and
/// ends late on the backstop. Never early.
#[test]
fn a_slow_scale_stops_near_target() {
    for pace in [
        ScaleMode::Pulse {
            on_ms: 200,
            off_ms: 1_100,
        },
        ScaleMode::Pulse {
            on_ms: 500,
            off_ms: 1_100,
        },
    ] {
        for target in [18.0, 36.0, 60.0] {
            for headspace in [0.0, 50.0] {
                let world = paced_shot(pace, target, headspace, None);
                let what = format!("{pace:?}, {target} g, {headspace} ml");
                let blind = world.coverage.weight_stops == 0;
                if blind {
                    assert!(world.true_cup_g() >= target, "{what}: late, never early");
                }
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
            }
        }
    }
}

/// DECISIONS X13: a scale whose readings are mostly over 600 ms apart is
/// refused for stop-on-weight once the core has judged its pace (5
/// intervals). At 1 s and 1.1 s that is before the gate can open, so the shot
/// never stops on weight: the volume backstop ends it, or with a 60 g target
/// the profile's own end, late either way and never early. At 1.5 s the gate
/// can open on the first readings, before the pace is judged; the core then
/// keeps the trusted reading as the estimate's base (`Lost`), and the shot
/// stops near target on the estimate. Lost for good partway changes nothing.
/// I22 doesn't judge a refused scale ([`SimScale::too_slow`]).
#[test]
fn a_too_slow_scale_is_refused_and_ends_late() {
    for every_ms in [1_000, 1_100, 1_500] {
        let pace = ScaleMode::Sparse { every_ms };
        for (target, lost_at) in [
            (18.0, None),
            (36.0, None),
            (60.0, None),
            (36.0, Some(25.0)),
            (60.0, Some(40.0)),
        ] {
            for headspace in [0.0, 50.0] {
                let world = paced_shot(pace, target, headspace, lost_at);
                let what = format!("{pace:?}, {target} g, {headspace} ml, lost at {lost_at:?}");
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
                assert_eq!(world.coverage.lost_judged, 0, "{what}: not judged");
                for &(reason, poured) in &world.stops {
                    match reason {
                        StopReason::Volume => assert!(poured >= target, "{what}: late, {poured} g"),
                        StopReason::EstimatedWeight => {
                            assert_eq!(
                                every_ms, 1_500,
                                "{what}: only a scale trusted before its pace was judged"
                            );
                            assert!(
                                (target - 2.0..=target).contains(&poured),
                                "{what}: near target, {poured} g"
                            );
                        }
                        other => panic!("{what}: {other:?} at {poured} g"),
                    }
                }
                if every_ms < 1_500 {
                    assert_eq!(world.coverage.weight_stops, 0, "{what}: never on weight");
                }
            }
        }
    }
}

/// REVIEW-451 S1: a 10 Hz scale silent for 2 to 3 s over the shot-start tare
/// comes back with coffee on it, so the tare's wait never sees a reading near
/// 0 and holds readings back until it times out. A hand on the cup 0.2 to 1 s
/// after the return used to land inside that wait: the reading that ended it
/// was judged as the scale's return, with no disturbance band, and the hand
/// read as coffee. An 18 g shot stopped at a true 11 g. The hand is a
/// disturbance at any rate, and the shot stops within 6 g of its target.
#[test]
fn a_bump_just_after_a_dropout_over_the_tare_is_a_disturbance() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        ..De1Params::default()
    };
    let mut runs = 0;
    for silence_ms in [2_000u64, 3_000] {
        for gap_ms in [200u64, 500, 1_000] {
            for grams in [6.0f32, 10.0] {
                for start_at in (100_000u64..=106_000).step_by(600) {
                    runs += 1;
                    let ops = [
                        Op::Advance { ms: start_at },
                        Op::AppStart { yield_g: 18.0 },
                        Op::Advance {
                            ms: 4_700 - gap_ms - silence_ms,
                        },
                        Op::Scale(ScaleMode::Stall),
                        Op::Advance { ms: silence_ms },
                        Op::Scale(ScaleMode::Healthy),
                        Op::Advance { ms: gap_ms },
                        Op::Scale(ScaleMode::Bump { grams, ms: 1_300 }),
                        Op::Advance { ms: 90_000 },
                    ];
                    let mut world = World::new(params, 0.0, 5_000, false, false);
                    for op in &ops {
                        world.apply(op);
                    }
                    let broken: Vec<_> = world
                        .violations
                        .iter()
                        .filter(|v| v.invariant.status() == Status::Enforced)
                        .collect();
                    assert!(
                        broken.is_empty(),
                        "silent {silence_ms} ms, bump {grams} g {gap_ms} ms after, \
                         start at {start_at}: {broken:?}"
                    );
                }
            }
        }
    }
    assert_eq!(runs, 132);
}

/// REVIEW-454 B1: the scale wakes too late to settle in preheat, so the
/// shot-start tare goes out at first flow, on an untared cup, and a hand
/// steadies the cup while that tare is still in flight. The readings held
/// before the landing are the cup before the tare, so the touch proves
/// nothing about it. The wait sees the landing, which zeroes the cup and the
/// hand, and the shot stops by weight at its target, as on main. A first
/// fix for S1 ended the wait at the touch, and the landing then read as a
/// load leaving: no stop at 119 g, or the backstop at 113 g, of 36.
#[test]
fn a_touch_before_the_first_flow_tare_lands_keeps_the_weight_stop() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        ..De1Params::default()
    };
    let mut runs = 0;
    for cup_g in [10.0f32, 30.0, 200.0] {
        for latency_ms in [300u64, 500, 1_000] {
            for grams in [5.0f32, 20.0] {
                for touch_at in (0..latency_ms).step_by(100) {
                    runs += 1;
                    // The shot starts at 101 s; flow, and the tare, at 102.7 s.
                    let ops = [
                        Op::Advance { ms: 100_000 },
                        Op::Scale(ScaleMode::Stall),
                        Op::AppStart { yield_g: 36.0 },
                        Op::Advance { ms: 1_400 },
                        Op::Scale(ScaleMode::Healthy),
                        Op::Advance { ms: 300 + touch_at },
                        Op::Scale(ScaleMode::Bump { grams, ms: 60_000 }),
                        Op::Advance { ms: 90_000 },
                    ];
                    let mut world = World::new(params, 0.0, 5_000, false, false);
                    world.set_tare_latency(latency_ms);
                    world.set_untared_cup(cup_g);
                    for op in &ops {
                        world.apply(op);
                    }
                    let what = format!(
                        "{cup_g} g cup, {latency_ms} ms tare, {grams} g touch {touch_at} ms after it"
                    );
                    assert_eq!(world.coverage.weight_stops, 1, "{what}: a weight stop");
                    let cup = world.true_cup_g();
                    assert!(cup < 42.0, "{what}: stopped at a true {cup} g of 36");
                }
            }
        }
    }
    assert_eq!(runs, 108);
}

/// REVIEW-454 Q2: a scale silent for 3 to 8 s from the start of a shot
/// comes back to a cup already filling, and a 3 to 5 g touch lands 0.2 to 2 s
/// later. The step is inside the 10 Hz band, so it reads as coffee, but no
/// more than the band's known limit allows. The lead's flow doesn't count it:
/// on the few readings since the return it read as 8 g/s, and the lead
/// stopped an 18 g shot at a true 10.6 g.
#[test]
fn a_touch_inside_the_band_after_a_return_doesnt_stop_early() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        ..De1Params::default()
    };
    let mut runs = 0;
    for silence_ms in [3_000u64, 5_000, 8_000] {
        for gap_ms in [200u64, 500, 1_000, 2_000] {
            for (grams, ms) in [(3.0f32, 1_300u64), (4.0, 1_300), (4.0, 500), (5.0, 1_300)] {
                for target in [18.0f32, 36.0] {
                    runs += 1;
                    let ops = [
                        Op::Advance { ms: 100_000 },
                        Op::AppStart { yield_g: target },
                        Op::Scale(ScaleMode::Stall),
                        Op::Advance { ms: silence_ms },
                        Op::Scale(ScaleMode::Healthy),
                        Op::Advance { ms: gap_ms },
                        Op::Scale(ScaleMode::Bump { grams, ms }),
                        Op::Advance { ms: 90_000 },
                    ];
                    let mut world = World::new(params, 0.0, 5_000, false, false);
                    for op in &ops {
                        world.apply(op);
                    }
                    let broken: Vec<_> = world
                        .violations
                        .iter()
                        .filter(|v| v.invariant.status() == Status::Enforced)
                        .collect();
                    assert!(
                        broken.is_empty(),
                        "silent {silence_ms} ms, {grams} g for {ms} ms {gap_ms} ms after, \
                         {target} g: {broken:?}"
                    );
                }
            }
        }
    }
    assert_eq!(runs, 96);
}

/// REVIEW-451 N2: the user's Stop, owed after a live split while the core
/// last heard the old flow's `Ending`, is retried into what the split found.
/// The split is a new flow to the core, so the old flow's wind-down doesn't
/// make the retry a stop while winding down (I2).
#[test]
fn a_stop_retried_after_a_split_is_not_one_while_winding_down() {
    let case = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::Prompt,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 0.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: vec![
            Op::GroupHead(MachineState::Espresso),
            Op::LoseWrites(5),
            Op::Advance { ms: 24_200 },
            Op::LoseStates(1),
            Op::Advance { ms: 1_000 },
            Op::LoseStates(2),
            Op::GroupHead(MachineState::Espresso),
            Op::LoseStates(2),
            Op::Advance { ms: 1_600 },
            Op::UserStop,
            Op::Advance { ms: 100 },
        ],
    };
    let world = run(&case);
    assert!(world.coverage.replaced >= 1, "the split");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// No preinfusion and no `Ending`: the reviews' probe machine.
pub(crate) fn bare_world() -> World {
    World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        0.0,
        5_000,
        false,
        false,
    )
}

/// REVIEW-433 R1, the converse of #427: shot A's samples, heard before the
/// reconnected link's first state, carry it from frame 0 to frame 1. The user
/// stops it, its end is lost, the link drops again and shot B begins on
/// frame 0. A sample before the first state still raises the frame, so B is
/// a new session, with no poured volume and its own auto-stop (I20).
#[test]
fn samples_before_the_first_state_still_raise_the_frame() {
    let mut world = bare_world();
    for op in [
        Op::SetProfileTarget(None),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 10_000 },
        Op::LinkDown { ms: 1_000 },
        Op::LoseStates(2),
        Op::Advance { ms: 1_500 },
        Op::Advance { ms: 20_000 },
        Op::UserStop,
        Op::Advance { ms: 2_000 },
        Op::LinkDown { ms: 5_000 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 6_000 },
        Op::Advance { ms: 10_000 },
    ] {
        world.apply(&op);
    }
    assert_eq!(world.coverage.replaced, 1, "B is a new session");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// REVIEW-433 R4 (B1): shot A's samples, then shot B's, all heard on a link
/// whose states are lost. The user stops B, the write is lost, and the link
/// drops and comes back with B still pouring on frame 0, lower than A's. The
/// core can't tell B from a shot begun during the outage, so the owed Stop
/// carries into the new session and goes out (I1).
#[test]
fn a_stop_owed_on_samples_with_no_state_survives_a_lower_frame() {
    let mut world = bare_world();
    for op in [
        Op::SetProfileTarget(None),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 25_000 },
        Op::LinkDown { ms: 1_000 },
        Op::LoseStates(5),
        Op::Advance { ms: 1_500 },
        Op::Advance { ms: 40_000 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 3_000 },
        Op::LoseWrites(1),
        Op::UserStop,
        Op::Advance { ms: 500 },
        Op::LinkDown { ms: 1_000 },
        Op::Advance { ms: 2_000 },
    ] {
        world.apply(&op);
    }
    assert_ne!(world.de1.state, MachineState::Espresso, "B was stopped");
    world.apply(&Op::Advance { ms: 5_000 });
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// REVIEW-433 R2, #427 on a live link: espresso A's end and a hot-water
/// pour's states are lost with no drop between, so the hot water is heard as
/// A's samples, on frame 0, on a link that's up. The user's Stop lands on it.
/// Then a drop, and a new espresso: it starts with no poured volume and its
/// own auto-stop (I20).
#[test]
fn a_flow_heard_on_a_lower_frame_on_a_live_link_is_a_new_session() {
    let mut world = bare_world();
    for op in [
        Op::SetProfileTarget(None),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 40_000 },
        Op::LoseStates(3),
        Op::Advance { ms: 25_000 },
        Op::GroupHead(MachineState::HotWater),
        Op::UserStop,
        Op::Advance { ms: 2_700 },
        Op::LinkDown { ms: 6_500 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 10_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// REVIEW-433 gap (2): shot A's Idle and shot B's two heating reports are
/// lost on a link that stays up, so B is first heard pouring, as A's session.
/// B's first sample, on a lower frame than A's, opens B's own session: no
/// pour, auto-stop clock or tare from A (I20).
#[test]
fn a_shot_whose_start_was_lost_on_a_live_link_is_its_own_session() {
    let mut world = bare_world();
    world.apply(&Op::SetProfileTarget(None));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    while world.de1.frame < 2 {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::LoseStates(3));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 60_000 });
    assert_eq!(world.coverage.replaced, 1, "B is a new session");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// 2026-11-23 (CI run 45181334811): a 6 g bump drawn on the instant a slow
/// scale (one reading every 1.2 s) turned healthy. Its first reading is the
/// first after the pace's last gap, so the load landed while the scale wasn't
/// reporting: §3.5's known limit for a bump on a slow scale. The 6 g read as
/// coffee, the gate opened on it, the bump's lift refused weight, and the
/// estimate, counting from a `last` that carried the 6 g, stopped the 36 g
/// shot at a true 28.8 g, the top of the limit's documented 24.8 to 28.8 g.
///
/// The generator no longer draws that shape
/// ([`without_slow_scale_disturbances`]). This pins what each gap of 10 Hz
/// readings before the bump does, since some of it no invariant judges
/// (REVIEW-553 S1). Since X13 the core refuses a 1.2 s scale for
/// stop-on-weight, so the gate never opens on the slow pace:
/// - 0 ms to 1.1 s: the gate is still shut when the bump lands, so the bump
///   refuses weight before the gate, the session goes `Blind`, and the 114 ml
///   backstop ends the shot at a true 63.6 g. Not early, so I13 holds; late,
///   but I22 skips a bumped scale and a refused one, so nothing else judges
///   it. (Before X13 the gate opened on the slow readings at about 16 g,
///   §3.5's F1, and up to 1 s of 10 Hz readings stopped near target.)
/// - 2 s: the same since REVIEW-762 MF1. The refusal holds for the session
///   once coffee was read while the scale was slow, so the 10 Hz readings
///   never open the gate (it used to open and stop on the estimate at 34.8 g).
///
/// A core change that moves any of these shows here. The generator rule stays
/// for now; whether the slow pace stays in the model at all is the slow-scale
/// audit's to decide.
#[test]
fn a_bump_as_a_slow_scale_turns_healthy_stops_near_target() {
    let case = |gap_ms: Option<u64>, grams: f32| Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::Prompt,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 50.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: Some(Pace {
            mode: ScaleMode::Sparse { every_ms: 1_200 },
            stall_at_g: None,
        }),
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: [
            Op::UserStop,
            Op::Advance { ms: 100 },
            Op::Advance { ms: 200 },
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 8_900 },
            Op::Advance { ms: 24_300 },
            Op::Scale(ScaleMode::Healthy),
        ]
        .into_iter()
        .chain(gap_ms.map(|ms| Op::Advance { ms }))
        .chain([
            Op::Scale(ScaleMode::Bump { grams, ms: 1_200 }),
            Op::Advance { ms: 100 },
        ])
        .collect(),
    };
    let one_stop = |world: &World| -> (StopReason, f32) {
        assert_eq!(world.stops.len(), 1, "{:?}", world.stops);
        world.stops[0]
    };

    // Refused while slow (X13), and the refusal holds once the pace is back
    // (REVIEW-762 MF1: coffee was read while it was slow), so whatever the gap
    // before the bump, the backstop ends the shot, late.
    for (gap_ms, grams) in [
        (None, 6.0),
        (None, 8.0),
        (Some(100), 6.0),
        (Some(500), 6.0),
        (Some(1_000), 6.0),
        (Some(1_100), 6.0),
        (Some(2_000), 6.0),
    ] {
        let world = run(&case(gap_ms, grams));
        let (reason, poured) = one_stop(&world);
        let what = format!("{gap_ms:?} ms, {grams} g");
        assert_eq!(
            reason,
            StopReason::Volume,
            "{what}: the backstop, the gate still shut"
        );
        assert!((63.0..=64.5).contains(&poured), "{what}: {poured} g");
        assert!(
            world.violations.is_empty(),
            "{what}: {:?}",
            world.violations
        );
    }
    // The generator draws the bump only once the scale has read at 10 Hz.
    let drawn = without_slow_scale_disturbances(true, case(None, 6.0).ops);
    assert!(
        !drawn
            .iter()
            .any(|op| matches!(op, Op::Scale(ScaleMode::Bump { .. })))
    );
    let drawn = without_slow_scale_disturbances(true, case(Some(100), 6.0).ops);
    assert!(
        drawn
            .iter()
            .any(|op| matches!(op, Op::Scale(ScaleMode::Bump { .. })))
    );
}

/// REVIEW-553 F2: on a 10 Hz scale, a stall of 1.6 s or 1.8 s and then a 7 g
/// bump returns a reading on the core's band edge (17.4 g on a band of 17.4 g).
/// The core accepted it as coffee, and the estimate stopped the 36 g shot at a
/// true 27.6 g; the oracle, rebuilding the band from the true cup, had called
/// the reading refused and so judged the stop: I13, in 58 of 2,196 such cases
/// (stall start 30.0 to 36.0 s, 1 to 2 s, 5 to 10 g). Inside the oracle's
/// `BAND_AMBIGUITY_G` the load counts as unseen, §3.5's limit for a load that
/// lands while the scale isn't reporting. Since #748 the bump's lift, seen on
/// a live reading, comes out of `last`, so the estimate stops near target, and
/// the oracle judges the session again once the load is off.
#[test]
fn a_bump_on_the_return_bands_edge_comes_out_of_last_when_it_lifts() {
    for (start_ms, stall_ms) in [(30_300, 1_600), (30_300, 1_800), (30_700, 1_600)] {
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops: vec![
                Op::UserStop,
                Op::Advance { ms: 100 },
                Op::Advance { ms: 200 },
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: start_ms - 300 },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: stall_ms },
                Op::Scale(ScaleMode::Bump {
                    grams: 7.0,
                    ms: 1_200,
                }),
                Op::Advance { ms: 100 },
            ],
        };
        let world = run(&case);
        assert_eq!(
            world.coverage.unseen_loads, 1,
            "{start_ms}/{stall_ms}: counted unseen"
        );
        assert!(
            world.violations.is_empty(),
            "{start_ms}/{stall_ms}: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, StopReason::EstimatedWeight, "{start_ms}/{stall_ms}");
        assert!(
            (33.0..=40.0).contains(&grams),
            "{start_ms}/{stall_ms}: a true {grams} g"
        );
    }
}

/// The 2026-11-25 scheduled run (seed 21b31f38): auto-tare off, the scale
/// stalls as an espresso opens on its 0 g, and comes back 6 g heavier in
/// preheat. The core's shot-start reset forgot the user's zero, so that
/// reading started the step detector afresh and the 6 g read as coffee: a
/// weight stop at a true 29 g of 36, which I13 caught. Not a regression: the
/// same at v0.11.0. The detector now judges it from the zero, so the load
/// settles into the zero and the shot stops on target. On a slow scale that
/// never read before the open (the seed's other shrink) the first reading is
/// the user's zero: 6 g refuses the weight stop.
#[test]
fn a_load_in_a_stall_across_an_auto_tare_off_open_is_judged() {
    let case = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 2,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 50.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: vec![
            Op::Advance { ms: 100 },
            Op::Advance { ms: 100 },
            Op::Scale(ScaleMode::Stall),
            Op::Advance { ms: 100 },
            Op::GroupHead(MachineState::Espresso),
            Op::SetAutoTare(false),
            Op::Advance { ms: 100 },
            Op::LinkDown { ms: 19_100 },
            Op::Advance { ms: 100 },
            Op::Scale(ScaleMode::StepUp { grams: 6.0 }),
            Op::Advance { ms: 100 },
        ],
    };
    let slow = Case {
        pace: Some(Pace {
            mode: ScaleMode::Sparse { every_ms: 1_300 },
            stall_at_g: None,
        }),
        ops: [&case.ops[..3], &[Op::Advance { ms: 100 }], &case.ops[3..]].concat(),
        ..case.clone()
    };
    for (name, case, stop) in [("10 Hz", &case, true), ("slow", &slow, false)] {
        let world = run(case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        assert!(broken.is_empty(), "{name}: {broken:#?}");
        let weight = world
            .stops
            .iter()
            .find(|(reason, _)| *reason == StopReason::Weight);
        if stop {
            let (_, cup) = weight.expect("a weight stop");
            assert!((33.0..39.0).contains(cup), "{name}: a true {cup} g");
        } else {
            assert!(weight.is_none(), "{name}: {:?}", world.stops);
        }
    }
}

/// CI's model job on #698 (a new seed, 2026-12-03; not a regression: the
/// same at v0.11.0). A 5 g load set down on the still-empty cup 9.2 s into a
/// 36 g espresso with 50 ml of headspace, then a re-zero once coffee reaches
/// the cup. The load settled at 5 g, inside the empty cup's range, so rule (b)
/// took it for a load leaving and kept the zero: the 5 g read as coffee. The
/// gate opened on it, the re-zero refused weight, and the estimate, counting
/// from a `last` 5 g heavy and short by its lead, stopped the shot at a true
/// 29.8 g (I13). With no re-zero the weight leg stopped at a true 30.0 g, on
/// I13's edge. Since #753 step 2 the load is a step in the pour before the
/// gate, so the shot is blind from it, and the backstop ends it whatever the
/// re-zero does.
#[test]
fn a_light_load_on_the_empty_cup_before_the_gate_ends_on_the_backstop() {
    // (re-zero this long after the load, the stop it gets)
    let runs = [
        (Some(18_900), StopReason::Volume),
        (None, StopReason::Volume),
        (Some(21_000), StopReason::Volume),
    ];
    for (rezero, expected) in runs {
        let mut ops = vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 9_200 },
            Op::Scale(ScaleMode::StepUp { grams: 5.0 }),
            Op::Advance {
                ms: rezero.unwrap_or(18_900),
            },
        ];
        if rezero.is_some() {
            ops.push(Op::Scale(ScaleMode::Rezero));
        }
        ops.push(Op::Advance { ms: 100 });
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops,
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{rezero:?}: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, expected, "{rezero:?}");
        if reason != StopReason::Volume {
            assert!(
                (33.0..40.0).contains(&grams),
                "{rezero:?}: stopped at a true {grams} g"
            );
        }
    }
}

/// A case for #711's regressions: no preinfusion, no ending, 200 ms tares.
pub(crate) fn case_711(
    heating_ms: u64,
    headspace_ml: f32,
    pace: Option<Pace>,
    untared_cup_g: Option<f32>,
    ops: Vec<Op>,
) -> Case {
    Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms,
        },
        headspace_ml,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace,
        untared_cup_g,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops,
    }
}

/// #711 (b), from the model (seed `cc 4d1c11e4…`; on main too). Auto-tare
/// off, and the core attaches while the espresso heats: the session opens
/// before the scale connects, and with no scale the user's zero stood. The
/// scale's first reading was an 8 g bump, which was never checked against
/// that zero; the step detector then took the bump's lift and a 6 g load set
/// down for coffee, and the weight stop fired at a true 27.0 g of 36. A scale
/// that connects after the open now has its first reading checked as at the
/// open: over 5 g, weight is off for the session, and the backstop ends it.
#[test]
fn a_scale_connected_after_an_auto_tare_off_open_is_checked() {
    let world = run(&case_711(
        1_000,
        50.0,
        None,
        None,
        vec![
            Op::SetAutoTare(false),
            Op::GroupHead(MachineState::Espresso),
            Op::Attach,
            Op::Scale(ScaleMode::Bump {
                grams: 8.0,
                ms: 1_800,
            }),
            Op::Advance { ms: 2_400 },
            Op::Scale(ScaleMode::StepUp { grams: 6.0 }),
            Op::Advance { ms: 100 },
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
}

/// #711 (c), from the model (seed `cc 5672a23f…`; on main too, shrunk by
/// hand). DE1 samples stop for 8.6 s from 3 s into the pour, so the gate can't
/// pair a `last` and the session stays `Tared`. The scale stalls at a true
/// 14 g and comes back 1.3 s later with 87 g on the cup, which read as coffee:
/// the weight stop fired at a true 15.8 g of 36. A return the returning check
/// can't judge now gets the step band across the gap, and one past both it
/// and what the poured water can put in the cup is a disturbance: `Blind`,
/// and the backstop ends the shot.
#[test]
fn a_return_no_pour_could_make_is_a_disturbance_before_the_gate() {
    let world = run(&case_711(
        1_000,
        0.0,
        None,
        None,
        vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 3_000 },
            Op::MuteSamples { ms: 8_600 },
            Op::Advance { ms: 5_000 },
            Op::Scale(ScaleMode::Stall),
            Op::Advance { ms: 1_300 },
            Op::Scale(ScaleMode::StepUp { grams: 87.0 }),
            Op::Advance { ms: 100 },
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
}

/// #711 (d), from the model (seed `cc c8793f63…`; on main too, shrunk by
/// hand). A pulsing scale reads 0 g while the cup fills, so the session stays
/// `Tared`, then comes back with 165 g on the cup. The spike gate let the
/// plateau through on its third reading, unjudged, and the weight stop fired
/// at a true 23.4 g of 36. Now the plateau is a step past the band and past
/// what the pour can put in the cup: `Blind`, and the backstop.
#[test]
fn a_plateau_after_a_scale_that_read_zero_is_a_disturbance() {
    let pace = Pace {
        mode: ScaleMode::Pulse {
            on_ms: 900,
            off_ms: 1_100,
        },
        stall_at_g: Some(14.0),
    };
    let world = run(&case_711(
        6_000,
        50.0,
        Some(pace),
        Some(30.0),
        vec![
            Op::GroupHead(MachineState::Espresso),
            Op::AppStart { yield_g: 36.0 },
            Op::Scale(ScaleMode::TransientZero),
            Op::Advance { ms: 42_900 },
            Op::Scale(ScaleMode::Healthy),
            Op::Scale(ScaleMode::StepUp { grams: 165.0 }),
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
}

/// #711 (e), from #715's review (seed `cc f1ddce4b…`; on main too). A scale
/// connects and stalls before the shot, so the shot-start tare never reaches
/// it, and its wait times out with no readings. The scale's first reading
/// comes 3.5 s into the flow with 31 g on the cup, just after the untared
/// guard's 3 s window closed, and read as coffee: a weight stop at a true
/// 9.6 g of 36. A scale's first reading since it connected now meets the
/// guard as one arriving mid-shot does, so a reading over the target settles
/// or turns the weight stop off. The same with the link dead by then.
#[test]
fn a_scales_first_reading_mid_shot_meets_the_untared_guard() {
    for silent_ms in [4_400, 8_400] {
        let world = run(&case_711(
            1_000,
            0.0,
            None,
            None,
            vec![
                Op::ScaleDisconnect,
                Op::ScaleConnect,
                Op::Scale(ScaleMode::Stall),
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: silent_ms },
                Op::Scale(ScaleMode::StepUp { grams: 31.0 }),
                Op::Advance { ms: 100 },
            ],
        ));
        assert!(
            world.violations.is_empty(),
            "{silent_ms} ms: {:?}",
            world.violations
        );
        assert!(
            world.stops.iter().all(|&(reason, grams)| {
                !matches!(reason, StopReason::Weight | StopReason::EstimatedWeight) || grams >= 33.0
            }),
            "{silent_ms} ms: {:?}",
            world.stops
        );
    }
}

/// #706, from the model while reviewing #703 (I4; on main too). A shot runs
/// with no scale, showing "no scale". At 21.3 s a scale connects and never
/// sends a reading, and the DE1 link drops for 6.8 s at the same moment. The
/// session is `Unknown` and the link `Silent`, which is `Pending`: no leg and
/// no reason, as a blip shows nothing. The link turns `Dead` 6 s after the
/// connect, but with no DE1 samples only a tick could see it, and the 1 s tick
/// saw it at 27.9 s: 6.6 s unguarded, past I4's 6.5 s. The core now asks for a
/// tick at the dead timeout. Each connect time puts it at another point
/// between two regular ticks. #716's review: the link may also drop later,
/// after the tick that asked for the wake and before the deadline (5.8 s
/// after the connect), and the wake must still land: the shells no longer
/// cancel it on a drop.
#[test]
fn a_silent_scale_connected_mid_flow_is_judged_dead_on_time() {
    let cases = [
        (20_000, 0),
        (20_200, 0),
        (20_500, 0),
        (20_900, 0),
        (20_200, 5_800),
    ];
    for (at, drop_after) in cases {
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops: vec![
                Op::ScaleDisconnect,
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: at },
                Op::ScaleConnect,
                Op::Scale(ScaleMode::Silent),
                Op::Advance { ms: drop_after },
                Op::LinkDown { ms: 6_800 },
                Op::Advance { ms: 10_000 },
            ],
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{at} {drop_after}: {:?}",
            world.violations
        );
    }
}

/// #705, from the model while reviewing #703 (seed `cc 9f49d029…`; on main
/// too). A 6 g bump is on the cup when the shot-start tare lands, so the tare
/// zeroes it in; it lifts, and the step detector moves the zero back by 6 g.
/// Then, in early flow, before the gate, the scale reconnects reading from
/// another zero, the empty cup's. The core kept the old virtual zero, so 6 g
/// of nothing read as coffee and the weight stop fired at a true 29.0 g of
/// 36. A connect before the gate with a virtual zero in force now refuses
/// weight for the session: the backstop ends the shot, late but not early.
#[test]
fn a_scale_reconnected_before_the_gate_drops_a_virtual_zero() {
    for (preinfusion, ending) in [(false, Ending::None), (true, Ending::Prompt)] {
        let case = Case {
            params: De1Params {
                preinfusion,
                ending,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 6_000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops: vec![
                Op::SetAutoTare(false),
                Op::GroupHead(MachineState::Espresso),
                Op::Scale(ScaleMode::Bump {
                    grams: 6.0,
                    ms: 600,
                }),
                Op::Advance { ms: 6_400 },
                Op::ScaleDisconnect,
                Op::ScaleConnect,
            ],
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{preinfusion}: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(
            reason,
            StopReason::Volume,
            "{preinfusion}: a true {grams} g"
        );
        assert!(grams >= 36.0, "{preinfusion}: stopped at a true {grams} g");
    }
}

/// #705 after the gate, from #715's review (on main too). A virtual zero, a
/// gate opened at 9.0 s so the session has a `last`, then a reconnect: with a
/// 1.5 s gap the returning check's band (`last + 1.5 × poured + 5 g`) took
/// 9.6 g to 18.8 g, the old zero's 6 g included, and the weight stop fired at
/// a true 29.2 g of 36. A connect with a software zero in force refuses
/// weight, and after the gate the estimate finishes from `last`. Since X30
/// only auto-tare off makes a preheat virtual zero (a cup set down after
/// start); with auto-tare on, the same bump lifted below its tare's zero is
/// blind at first flow, before the reconnect matters.
#[test]
fn a_scale_reconnected_after_the_gate_drops_a_virtual_zero() {
    for gap_ms in [1_500, 0] {
        let mut ops = vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Scale(ScaleMode::Bump {
                grams: 6.0,
                ms: 600,
            }),
            Op::Advance { ms: 8_400 },
            Op::ScaleDisconnect,
        ];
        if gap_ms > 0 {
            ops.push(Op::Advance { ms: gap_ms });
        }
        ops.push(Op::ScaleConnect);
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 3_000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops,
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{gap_ms} ms: {:?}",
            world.violations
        );
        // X30: the bump lifts in preheat, below the zero its shot-start tare
        // took, and no re-tare fixes that: blind at first flow, before the
        // reconnect matters. Late, never early.
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, StopReason::Volume, "{gap_ms} ms: a true {grams} g");
        assert!(grams >= 36.0, "{gap_ms} ms: a true {grams} g");
    }
}

/// The same #705 reconnect after the gate on the path that still makes a
/// preheat virtual zero (X31): auto-tare off, a 6 g load set down in preheat
/// settles into it, the gate opens, and the scale reconnects. Weight is
/// refused as re-zeroed, and the estimate finishes from `last` near 36 g.
#[test]
fn an_auto_tare_off_reconnect_after_the_gate_drops_a_virtual_zero() {
    for gap_ms in [1_500, 0] {
        let mut ops = vec![
            Op::SetAutoTare(false),
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 500 },
            Op::Load {
                grams: 6.0,
                ms: None,
            },
            Op::Advance { ms: 8_400 },
            Op::ScaleDisconnect,
        ];
        if gap_ms > 0 {
            ops.push(Op::Advance { ms: gap_ms });
        }
        ops.push(Op::ScaleConnect);
        let world = run(&case_711(3_000, 0.0, None, None, ops));
        assert!(
            world.violations.is_empty(),
            "{gap_ms} ms: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(
            reason,
            StopReason::EstimatedWeight,
            "{gap_ms} ms: a true {grams} g"
        );
        assert!(
            (33.0..40.0).contains(&grams),
            "{gap_ms} ms: a true {grams} g"
        );
    }
}

/// #717, from #715's review (on main too). In preheat a 12 g bump comes and
/// goes, the scale reconnects, and a 6 g bump follows. The step detector
/// judged the new link's first reading against the old link's last, so the
/// second bump's settle measured from a stale level and the zero latched at
/// -18 g instead of -6: the weight stop fired at a true 23.0 g of 36 (27.0 g
/// and 29.0 g after an 8 g and a 6 g first bump). A disconnect now drops the
/// detector's last reading, and a tare that lands drops a settle in flight.
#[test]
fn a_preheat_reconnect_judges_the_new_link_on_its_own() {
    for first in [12.0, 8.0, 6.0] {
        let world = run(&case_711(
            6_000,
            0.0,
            None,
            None,
            vec![
                Op::SetAutoTare(false),
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: 1_000 },
                Op::Scale(ScaleMode::Bump {
                    grams: first,
                    ms: 300,
                }),
                Op::Advance { ms: 500 },
                Op::ScaleDisconnect,
                Op::ScaleConnect,
                Op::Advance { ms: 500 },
                Op::Scale(ScaleMode::Bump {
                    grams: 6.0,
                    ms: 600,
                }),
            ],
        ));
        assert!(
            world.violations.is_empty(),
            "{first} g: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, StopReason::Weight, "{first} g: a true {grams} g");
        assert!((33.0..40.0).contains(&grams), "{first} g: a true {grams} g");
    }
}

/// #726's review: the stale zero #715 re-judges in preheat. A 6 g bump is on
/// the cup when the shot-start tare lands; it lifts, and the scale reconnects
/// before flow, on the empty cup's zero. Resetting the step detector on every
/// disconnect once left the stale zero standing, and the shot stopped at a
/// true 29.0 g. Since X30 the lift is an anomaly no re-tare resolves (the
/// scale reads below its zero), and a preheat reconnect is blind anyway: the
/// shot ends late, on volume.
#[test]
fn a_preheat_reconnect_re_judges_a_stale_zero() {
    let world = run(&case_711(
        6_000,
        0.0,
        None,
        None,
        vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Scale(ScaleMode::Bump {
                grams: 6.0,
                ms: 600,
            }),
            Op::Advance { ms: 3_000 },
            Op::ScaleDisconnect,
            Op::ScaleConnect,
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // X30: the lift leaves the scale below its zero, which no re-tare fixes,
    // and the reconnect is in preheat: blind at first flow, late.
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
    assert!(grams >= 36.0, "a true {grams} g");
}

/// #674: a flow-multiplier write held in the shell's lane lands after a
/// group-head shot began: that shot has no `C_shot` (I25), and no write went
/// out of the core while it ran or before the machine was heard Idle (I24).
#[test]
fn a_flow_write_landing_in_a_shot_leaves_its_multiplier_unknown() {
    let mut world = plain_world();
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::SwitchProfile);
    // The write goes out after the profile's upload; catch it in the lane.
    while world.coverage.flow_writes == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 20_000, "a flow write");
    }
    world.apply(&Op::DelayWrite { ms: 2_500 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 4_000 });
    assert_eq!(
        world.coverage.flow_writes_in_shot, 1,
        "{:?}",
        world.coverage
    );
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #674: a profile switch during a flow and across a link drop: no write
/// until the machine is heard Idle on a live link (I24).
#[test]
fn a_profile_switch_mid_flow_or_offline_waits_for_a_quiet_link() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 500 });
    world.apply(&Op::SwitchProfile);
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::LinkDown { ms: 2_000 });
    world.apply(&Op::SwitchProfile);
    world.apply(&Op::Advance { ms: 60_000 });
    world.apply(&Op::AppRequest(MachineState::HotWater));
    world.apply(&Op::SwitchProfile);
    world.apply(&Op::Advance { ms: 60_000 });
    // b's write never went (a flow, then no link); back on a, the DE1 holds
    // a's ×1.00 already; then b's goes out once the hot water is over.
    assert_eq!(world.coverage.flow_writes, 1, "{:?}", world.coverage);
    assert_eq!(world.flow_cal_view().read_back, Some(1400));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #659 / #740: an aborted shot keeps this cup, and the next, kept shot runs
/// it. Pinned so the PR gate (256 cases) catches a core that ends the cup on
/// any `ShotCompleted`, not only a kept one: that core stops the second shot
/// at the profile's 36 g instead of the dialled 60 g (I13). The aborted shot
/// runs with no scale, so the oracle knows it was aborted (the core weighed
/// nothing) without calling its weight.
#[test]
fn an_aborted_shot_keeps_the_cup_for_the_kept_shot_after_it() {
    let mut world = plain_world();
    world.apply(&Op::ScaleDisconnect);
    world.apply(&Op::Dial(Some(60.0)));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::UserStop);
    world.apply(&Op::Advance { ms: 5_000 });
    world.apply(&Op::ScaleConnect);
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(world.coverage.weight_stops >= 1, "{:?}", world.coverage);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

// ---- #675: the weight estimate's learned retention -------------------------

/// #808, review-739: on a group-head machine whose firmware keeps the button
/// lit, Coffee's request lights Espresso; nobody presses within the core's
/// 60 s, so the start ends quietly. A press after that opens an ordinary
/// group-head shot on the synced profile, with no stale start. A firmware
/// whose light went out at 30 s leaves the user's plain Espresso press, to
/// the same end. Nothing the core starts by itself goes out (I23), and no
/// flow-calibration write lands while the button may be lit (I24).
#[test]
fn a_press_after_the_cores_wait_is_an_ordinary_group_head_shot() {
    for lit_for in [None, Some(30_000)] {
        let mut world = World::new_with_ghc(De1Params::default(), 0.0, 5_000, false, true, Some(3));
        world.set_tare_latency(200);
        let mut ops = vec![
            Op::FirmwareLitFor(lit_for),
            Op::AppStart { yield_g: 36.0 },
            Op::Advance { ms: 70_000 },
            Op::PressLit,
        ];
        if lit_for.is_some() {
            ops.push(Op::GroupHead(MachineState::Espresso));
        }
        ops.push(Op::Advance { ms: 90_000 });
        for op in &ops {
            world.apply(op);
        }
        assert!(
            world.violations.is_empty(),
            "{lit_for:?}: {:?}",
            world.violations
        );
        let c = world.coverage;
        assert!(
            c.group_head_arms >= 1,
            "{lit_for:?}: the request lit the button"
        );
        assert_eq!(
            c.late_lit_presses,
            u32::from(lit_for.is_none()),
            "{lit_for:?}"
        );
        assert_eq!(c.started, 0, "{lit_for:?}: the app's start had ended");
        assert_eq!(c.shots, 1, "{lit_for:?}: one ordinary group-head shot");
    }
}

/// #743: a profile switch mid-shot holds that shot's target; when the shot
/// ends during a link drop and another starts from the group head before the
/// link returns, the core splits it on its lower frame as a new, unseen shot
/// on the profile desired now (here none with a target). The held target
/// ends with the old shot, as de1app (`device_scale.tcl` `on_espresso_start`)
/// and Decenza (`MainController::onEspressoCycleStarted`) take each shot's
/// target from the profile active at its start: the oracle mustn't judge the
/// new shot against it (I6 would then fault a core with no weight leg to
/// block).
#[test]
fn a_held_target_ends_with_the_shot_a_drop_split() {
    let params = De1Params {
        preinfusion: false,
        ending: de1_model::Ending::Late,
        ..De1Params::default()
    };
    let mut world = World::new_with_ghc(params, 0.0, 5_000, false, false, Some(0));
    world.set_tare_latency(200);
    for op in [
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 20_000 },
        Op::SwitchProfile,
        Op::LinkDown { ms: 6_300 },
        Op::Advance { ms: 1_700 },
        Op::GroupHead(MachineState::Espresso),
        Op::SetProfileTarget(None),
        Op::Advance { ms: 100 },
        Op::Advance { ms: 90_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #748, from the slow-scale audit (on main too). The scale reads 0 g while
/// the cup fills, stalls 1.3 s, just past de1app's 1 s and the core's stale
/// window, and comes back with a 7 g touch on the cup for 1.5 s. On main:
/// - from 10 s, the step was inside the step band and read as coffee, the
///   gate opened with the touch in `last`, and when it lifted the estimate
///   counted it: a true 28.2 g of 36. The oracle skipped I13 for the unseen
///   load, and now judges again once the load is off.
/// - from 15 and 20 s, the step was past the band, but the water dispensed
///   could have put it in the cup, so it was adopted: the estimate stopped at
///   a true 28.2 g, and from 20 s the weight stop fired at 29.8 g.
///
/// A live fall now comes out of `last`, and a return past the step band is a
/// disturbance before the gate, whatever the pour.
#[test]
fn a_touch_after_a_stall_of_a_scale_that_read_zero_is_never_coffee() {
    for t in [10_000, 15_000, 20_000] {
        let world = run(&case_711(
            6_000,
            0.0,
            None,
            None,
            vec![
                Op::GroupHead(MachineState::Espresso),
                Op::Scale(ScaleMode::TransientZero),
                Op::Advance { ms: t },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: 1_300 },
                Op::Scale(ScaleMode::Bump {
                    grams: 7.0,
                    ms: 1_500,
                }),
                Op::Advance { ms: 100 },
            ],
        ));
        assert!(world.violations.is_empty(), "{t}: {:?}", world.violations);
        let (reason, grams) = world.stops[0];
        let weight = matches!(reason, StopReason::Weight | StopReason::EstimatedWeight);
        assert!(
            !weight || grams >= 33.0,
            "{t}: {reason:?} at a true {grams} g"
        );
    }
}

/// #748, model seed `cc bc333960…` as it shrank (on main too): last shot's
/// cup on the scale, a flapping link, and a 12 g load set down in a gap while
/// the next shot's tare lands unseen. The wait timed out short of 0.3 g and
/// the 12 g read as coffee: an 18 g shot stopped by weight at a true 10.0 g.
/// The untared settle now decides the zero, and the shot ends late.
#[test]
fn a_load_set_down_while_a_flapping_scale_tares_is_never_coffee() {
    use Op::{Advance, GroupHead, Load, Scale};
    let a = |ms| Advance { ms };
    let ops = vec![
        Load {
            grams: 6.0,
            ms: Some(1_900),
        },
        a(4_300),
        a(17_000),
        Op::SetProfileTarget(Some(36.0)),
        Op::SetVolumeLimit(None),
        a(22_500),
        Op::SetMaxTime(None),
        Load {
            grams: 15.0,
            ms: Some(300),
        },
        GroupHead(MachineState::HotWater),
        Op::UserStop,
        Scale(ScaleMode::Healthy),
        Op::SetProfileTarget(Some(60.0)),
        Op::SetVolumeLimit(None),
        a(7_900),
        Op::ScaleConnect,
        a(19_100),
        Op::LinkDown { ms: 20_900 },
        a(23_500),
        a(5_500),
        a(7_300),
        a(10_400),
        a(28_200),
        Op::SetMaxTime(Some(30.0)),
        Op::LoseWrites(3),
        Op::SetStepWeight(Some(3.6)),
        a(7_100),
        a(4_600),
        a(4_500),
        a(16_100),
        GroupHead(MachineState::Espresso),
        a(1_400),
        Op::MuteSamples { ms: 100 },
        a(16_600),
        a(14_500),
        a(1_100),
        Op::AppStart { yield_g: 18.0 },
        Op::LinkDown { ms: 11_300 },
        a(16_300),
        a(28_300),
        GroupHead(MachineState::Espresso),
        Scale(ScaleMode::Flap { period_ms: 3_000 }),
        Op::SetStepWeight(None),
        GroupHead(MachineState::Espresso),
        a(1_400),
        Scale(ScaleMode::StepUp { grams: 12.0 }),
        a(23_900),
    ];
    let mut case = case_711(1_000, 0.0, None, None, ops);
    case.tare_latency_ms = 500;
    let world = run(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert!(
        !world
            .stops
            .iter()
            .any(|&(reason, grams)| reason == StopReason::Weight && grams < 12.0),
        "{:?}",
        world.stops
    );
}

/// §3.5's in-band limit at burst pace. A load whose first loaded weighing
/// opens a burst is judged across the 500 ms between bursts, where the step
/// band is 2 Hz's 9.5 g: an 8 g load there reads as coffee, stopping at a
/// true 26.9 g of 36 (shrunk by hand from the committed sample's 7,299th
/// case). Landing mid-burst, its step is 1 ms from an empty reading, and the
/// core catches it. The known list excuses only the first, as "load left on
/// (in-band)": swept over the burst cycle, each landing is either that or
/// caught, and a 10 g load is caught anywhere.
#[test]
fn a_load_in_the_burst_band_is_the_known_limit() {
    let case = |at_ms: u64, grams: f32| RealCase {
        setup: Case {
            params: De1Params::default(),
            headspace_ml: 0.0,
            lane_timeout_ms: 10_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 400,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![],
        },
        pace: ScalePace {
            every_ms: 100,
            burst_ms: 500,
            jitter_ms: 0,
        },
        jitter_seed: 16_154_953_673_104_702_078,
        retention_g: 4.5,
        dose_g: 15.0,
        shots: vec![(
            vec![Op::Advance { ms: 28_300 }],
            RealShot {
                start: Op::GroupHead(MachineState::Espresso),
                disturbance: Some(Disturbance::LoadLeftOn { at_ms, grams }),
                during: vec![],
            },
        )],
    };
    let mut excused = 0;
    for at_ms in (7_200..=7_700).step_by(100) {
        let in_band = case(at_ms, 8.0);
        let blames = blamed(&in_band);
        for blame in &blames {
            assert_eq!(blame.shape, "load left on (in-band) @ burst", "at {at_ms}");
            assert!(known_failure(blame, &in_band).is_some(), "at {at_ms}");
        }
        excused += usize::from(!blames.is_empty());
        assert!(blamed(&case(at_ms, 10.0)).is_empty(), "10 g at {at_ms}");
    }
    assert_eq!(excused, 2, "the two landings that open a burst");
    assert!(blamed(&case(7_400, 8.0)).is_empty(), "mid-burst is caught");
}

/// I22's known 2 Hz limit, before #753 step 2: a 2 Hz scale lost for good
/// after the oracle's gate, where the estimate didn't take over, so the
/// honest session ran late. Rebuilt by hand from seed a0eb8d12
/// (`model.proptest-regressions` until #784's generator change made it
/// replay another case), puck retention off as it was then. The core's gate
/// hadn't opened when the scale went quiet, so since step 2 the shot is
/// blind: the backstop ends it, late, and I22 (the estimate's invariant)
/// doesn't judge it.
#[test]
fn a_2_hz_scale_lost_for_good_before_the_cores_gate_is_blind() {
    let row = |c_shot: f32, v_ml: f32, settled_g: f32, dose_g: f32| LedgerSpec {
        profile_b: false,
        c_shot,
        v_ml,
        settled_g,
        dose_g,
        machine: false,
    };
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![
                row(1.0, 37.137_264, 33.804_75, 18.0),
                row(1.0, 55.417_126, 35.570_66, 18.0),
                row(0.0, 21.163_048, 300.0, 11.153_749),
            ],
            ops: vec![],
        },
        pace: ScalePace {
            every_ms: 500,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 3_563_269_107_153_852_579,
        retention_g: 0.0,
        dose_g: 0.0,
        shots: vec![
            (
                vec![],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![Op::Advance { ms: 10_300 }],
                RealShot {
                    start: Op::AppStart { yield_g: 18.0 },
                    disturbance: Some(Disturbance::StallForGood { grams: 8.0 }),
                    during: vec![],
                },
            ),
        ],
    };
    let (world, _) = run_realistic(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert_eq!(
        world.stops.last().map(|s| s.0),
        Some(StopReason::Volume),
        "the backstop"
    );
    assert!(blamed(&case).is_empty(), "the limit is gone");
    // With a puck the generator draws today (18 g, a 6 g base) it doesn't
    // show. Should it show again, it's the same limit.
    let today = RealCase {
        retention_g: 6.0,
        dose_g: 18.0,
        ..case
    };
    let blames = blamed(&today);
    for blame in &blames {
        assert_eq!(blame.shape, "stall for good @ 2 Hz");
        assert!(
            known_failure(blame, &today).is_some(),
            "{}",
            blame.violation
        );
    }
}

/// §3.5's in-band limit for a touch: a live 5 g touch on a 5 Hz scale is
/// inside its step band (3 g + 12 g/s × 0.2 s), reads as coffee, and stops
/// the shot early. No rule can tell it from coffee, and prior art stops
/// early too. Two shrunk cases (CP's unseeded run, a 5 g touch for 1.7 s at
/// a true 29.8 g of 36; and review-stop2's, for 1.4 s at 28.2 g): the known
/// list excuses them as "touch mid-pour (in-band)", and only that.
#[test]
fn an_in_band_touch_at_5_hz_is_the_known_limit() {
    let cases = [
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::Prompt,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 0.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 800,
                ghc_info: Some(0),
                ledger: vec![
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.0,
                        v_ml: 54.14024,
                        settled_g: 0.2,
                        dose_g: 5.211856,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 37.14105,
                        settled_g: 36.48088,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 38.92321,
                        settled_g: 37.48382,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.0,
                        v_ml: 85.65433,
                        settled_g: 0.2,
                        dose_g: 12.619105,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 40.226322,
                        settled_g: 40.59656,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 16.346214,
                        settled_g: 0.2,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 44.957214,
                        settled_g: 74.0986,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 42.09101,
                        settled_g: 41.70063,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 36.4838,
                        settled_g: 47.836536,
                        dose_g: 18.0,
                        machine: true,
                    },
                ],
                ops: vec![],
            },
            pace: ScalePace {
                every_ms: 200,
                burst_ms: 0,
                jitter_ms: 0,
            },
            jitter_seed: 10217181799687354886,
            retention_g: 7.0,
            dose_g: 14.5,
            shots: vec![
                (
                    vec![
                        Op::Advance { ms: 1500 },
                        Op::Advance { ms: 11100 },
                        Op::Advance { ms: 2100 },
                        Op::Advance { ms: 3700 },
                    ],
                    RealShot {
                        start: Op::GroupHead(MachineState::Espresso),
                        disturbance: None,
                        during: vec![],
                    },
                ),
                (
                    vec![
                        Op::Advance { ms: 6900 },
                        Op::Advance { ms: 19900 },
                        Op::Advance { ms: 4900 },
                        Op::Advance { ms: 1500 },
                    ],
                    RealShot {
                        start: Op::GroupHead(MachineState::Espresso),
                        disturbance: Some(Disturbance::Touch {
                            at_ms: 25400,
                            grams: 5.0,
                            ms: 1700,
                        }),
                        during: vec![],
                    },
                ),
            ],
        },
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 6,
                    two_tap_steam: true,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 50.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(0),
                ledger: vec![],
                ops: vec![],
            },
            pace: ScalePace {
                every_ms: 200,
                burst_ms: 0,
                jitter_ms: 0,
            },
            jitter_seed: 17425259859004553538,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![(
                vec![
                    Op::GroupHead(MachineState::Espresso),
                    Op::Advance { ms: 17400 },
                    Op::Advance { ms: 2400 },
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::Touch {
                        at_ms: 19500,
                        grams: 5.0,
                        ms: 1400,
                    }),
                    during: vec![],
                },
            )],
        },
    ];
    for case in cases {
        let blames = blamed(&case);
        assert!(!blames.is_empty(), "the limit still shows");
        for blame in &blames {
            assert_eq!(
                blame.violation.invariant,
                Invariant::NoEarlyStop,
                "{}",
                blame.violation
            );
            assert_eq!(blame.shape, "touch mid-pour (in-band) @ 5 Hz");
            assert!(known_failure(blame, &case).is_some(), "{}", blame.violation);
        }
    }
}

/// #780's review: an untared 200 g cup, a tare 1 s slow, 50 ml of
/// headspace, and the scale stalls 0.8 s after the press through the tare
/// for 4.4 to 6 s, back with a hand of 52 or 120 g on the cup. The return isn't the landing, so weight is refused, and
/// the hand's readings still reached the weight stop's estimate; when the
/// hand lifted, the 0 g reading showed the landing, weight came back, and
/// the stop fired on the hand's history at a true 0 g. Weight coming back
/// starts its estimate again.
#[test]
fn weight_back_after_a_late_landing_forgets_the_refusals_readings() {
    for stall in [4_400, 6_000] {
        for grams in [52.0, 120.0] {
            let case = Case {
                tare_latency_ms: 1_000,
                ..case_711(
                    1_000,
                    50.0,
                    None,
                    Some(200.0),
                    vec![
                        Op::Advance { ms: 100 },
                        Op::GroupHead(MachineState::Espresso),
                        Op::Advance { ms: 800 },
                        Op::Scale(ScaleMode::Stall),
                        Op::Advance { ms: stall },
                        Op::Scale(ScaleMode::Bump { grams, ms: 1_500 }),
                        Op::Advance { ms: 100 },
                    ],
                )
            };
            let world = run(&case);
            let what = format!("{stall} ms, {grams} g");
            assert!(
                world.violations.is_empty(),
                "{what}: {:?}",
                world.violations
            );
            let (reason, cup) = world.stops[0];
            let weight = matches!(reason, StopReason::Weight | StopReason::EstimatedWeight);
            assert!(
                !weight || cup >= 30.0,
                "{what}: {reason:?} at a true {cup} g"
            );
        }
    }
}

/// #780's review: a lost tare on a scale already reading 7 or 12 g, 50 ml of
/// headspace, then a 4.4 s stall 3 to 9 s in. The late-landing allowance
/// grows with the water across the stall, so the return, the old zero's
/// offset with the pour on top, passed as the landing and the offset read as
/// coffee: a weight stop at a true 24 to 28 g of 36. A late landing is a
/// fall from the reading before it. (A stall over the wait itself is the
/// in-wait limit, #756's.)
#[test]
fn a_return_after_a_lost_tare_and_a_stall_is_no_landing() {
    for pre in [7.0, 12.0] {
        for at in [3_000, 5_000, 9_000] {
            let world = run(&case_711(
                1_000,
                50.0,
                None,
                Some(pre),
                vec![
                    Op::Advance { ms: 100 },
                    Op::LoseTare,
                    Op::GroupHead(MachineState::Espresso),
                    Op::Advance { ms: at },
                    Op::Scale(ScaleMode::Stall),
                    Op::Advance { ms: 4_400 },
                    Op::Scale(ScaleMode::Healthy),
                    Op::Advance { ms: 100 },
                ],
            ));
            let what = format!("{pre} g, at {at} ms");
            let (reason, cup) = world.stops[0];
            let weight = matches!(reason, StopReason::Weight | StopReason::EstimatedWeight);
            assert!(
                !weight || cup >= 30.0,
                "{what}: {reason:?} at a true {cup} g"
            );
        }
    }
}

/// #780: a Bookoo's tare episode (a 100 ms tare) goes quiet for seconds and
/// swings under 0 before the zeros, so the wait gives up and weight is
/// refused. Its quiet spells after the wait are gaps in the pour before the
/// gate, so the shot is blind (#753 step 2): with this machine's weighed
/// shots, the water leg ends it, late by its margin, never early.
#[test]
fn a_bookoo_tare_episode_is_blind_and_ends_on_the_water_leg() {
    for zero_ms in [0, 4_000, 8_000] {
        let case = RealCase {
            setup: Case {
                tare_latency_ms: 100,
                ledger: machine_ledger(18.0, 0.0),
                ..case_711(1_000, 0.0, None, None, vec![])
            },
            pace: ScalePace::default(),
            jitter_seed: 1,
            retention_g: 6.0,
            dose_g: 18.0,
            shots: vec![(
                vec![],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::BookooTare {
                        swing_ms: 3_000,
                        zero_ms,
                    }),
                    during: vec![],
                },
            )],
        };
        let (world, _) = run_realistic(&case);
        assert!(
            world.violations.is_empty(),
            "{zero_ms} ms: {:?}",
            world.violations
        );
        let (reason, cup) = world.stops[0];
        assert_eq!(reason, StopReason::Volume, "{zero_ms} ms: a true {cup} g");
        assert!((36.0..47.0).contains(&cup), "{zero_ms} ms: a true {cup} g");
    }
}

/// REVIEW-762 MF1: a scale slow from before the shot, a 10 g load set on the
/// cup while it was slow, then the scale healthy from 12 s. While slow, the
/// gate was shut and only the step band judged the load; once the pace
/// recovered the session used to trust the cup with the load in it and stop
/// at a true 25 to 30 g of 36. The too-slow refusal now holds for the
/// session: the shot ends on the backstop, late, never early.
#[test]
fn a_load_while_too_slow_never_counts_once_the_scale_recovers() {
    for (load_at_ms, healthy_at_ms) in [(6_000, 12_000), (6_000, 20_000)] {
        for grams in [5.0, 10.0] {
            let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
            world.apply(&Op::Scale(ScaleMode::Sparse { every_ms: 1_000 }));
            world.apply(&Op::SetProfileTarget(Some(36.0)));
            world.apply(&Op::GroupHead(MachineState::Espresso));
            world.apply(&Op::Advance { ms: load_at_ms });
            world.apply(&Op::Load { grams, ms: None });
            world.apply(&Op::Advance {
                ms: healthy_at_ms - load_at_ms,
            });
            world.apply(&Op::Scale(ScaleMode::Healthy));
            world.apply(&Op::Advance { ms: 120_000 });
            let what = format!("load {grams} g at {load_at_ms} ms, healthy at {healthy_at_ms} ms");
            assert!(
                world.violations.is_empty(),
                "{what}: {:?}",
                world.violations
            );
            for &(reason, poured) in &world.stops {
                assert!(
                    poured >= 36.0 - 6.0,
                    "{what}: {reason:?} at a true {poured} g"
                );
            }
        }
    }
}

/// REVIEW-762 MF2: a 1.5 s scale from the start of the shot, and a touch
/// held 1.5 s at 6 s, before the pace is judged (5 intervals). Without the
/// gap rule's 3 × median interval every reading restarted the weight leg's
/// window, so the one reading carrying the touch fired the weight stop: a
/// true 9.6 g of 18 with 10 g, 0 g with 20 g and 50 ml headspace. With the
/// window kept, no weight stop fires on the touch. (The 10 g case then ends
/// on the estimate at a true 11.8 g, as on main: the touch lands in the
/// trusted `last` before the pace is judged, §3.5's known limit.)
#[test]
fn a_touch_on_a_slow_scale_before_its_pace_is_judged_never_fires_the_weight_stop() {
    for (grams, headspace) in [(10.0, 0.0), (20.0, 50.0)] {
        let mut world = World::new(De1Params::default(), headspace, 5_000, false, false);
        world.apply(&Op::SetProfileTarget(Some(18.0)));
        world.apply(&Op::Scale(ScaleMode::Sparse { every_ms: 1_500 }));
        world.apply(&Op::GroupHead(MachineState::Espresso));
        world.apply(&Op::Advance { ms: 6_000 });
        world.apply(&Op::Load {
            grams,
            ms: Some(1_500),
        });
        world.apply(&Op::Advance { ms: 120_000 });
        let what = format!("touch {grams} g, {headspace} ml");
        assert!(
            !world
                .stops
                .iter()
                .any(|&(reason, _)| reason == StopReason::Weight),
            "{what}: {:?}",
            world.stops
        );
        if headspace > 0.0 {
            // Refused once judged, the gate never opened: the backstop.
            assert_eq!(world.stops.len(), 1, "{what}: {:?}", world.stops);
            assert_eq!(world.stops[0].0, StopReason::Volume, "{what}");
        }
    }
}

/// REVIEW-793 nit (review-stop2): a live 10 Hz pace before the shot, the
/// scale slow from a point in it, judged too slow, then a load 50 ms before
/// it turns healthy again: the first slow reading off the zero, so the
/// Bookoo-return allowance is what is tested. The load must not count as
/// coffee: the shot ends on the backstop or near target, never early.
#[test]
fn a_load_after_a_live_pace_turns_slow_never_passes_as_a_return() {
    // (every_ms, slow from, load at, healthy at, grams), shot offsets in ms.
    for (every_ms, slow_at, load_at, healthy_at, grams) in [
        (1_000, 0, 8_950, 9_000, 12.0),
        (1_000, 2_000, 8_950, 9_000, 12.0),
        (700, 1_000, 7_950, 8_000, 15.0),
        (1_500, 0, 11_950, 12_000, 20.0),
        (1_000, 0, 14_950, 15_000, 12.0),
    ] {
        let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
        world.apply(&Op::SetProfileTarget(Some(36.0)));
        world.apply(&Op::Advance { ms: 5_000 });
        world.apply(&Op::GroupHead(MachineState::Espresso));
        let mut at = 0;
        for (when, op) in [
            (slow_at, Op::Scale(ScaleMode::Sparse { every_ms })),
            (load_at, Op::Load { grams, ms: None }),
            (healthy_at, Op::Scale(ScaleMode::Healthy)),
        ] {
            if when > at {
                world.apply(&Op::Advance { ms: when - at });
                at = when;
            }
            world.apply(&op);
        }
        world.apply(&Op::Advance { ms: 120_000 });
        let what = format!("{every_ms} ms from {slow_at} ms, {grams} g at {load_at} ms");
        assert!(
            world.violations.is_empty(),
            "{what}: {:?}",
            world.violations
        );
        for &(reason, poured) in &world.stops {
            assert!(
                poured >= 36.0 - 6.0,
                "{what}: {reason:?} at a true {poured} g"
            );
        }
    }
}

/// REVIEW-793 MF (review-stop2): a load set down in the last slow interval
/// before the pace recovers. #793's first exception let one slow reading off
/// the zero lift the refusal, so the load counted as coffee: an 8 g load at
/// 4.95 s on a 1 s scale, healthy at 5 s, stopped at a true 27 g of 36. Only
/// the slow-then-recovered rule lifts it now (the slow readings at the zero,
/// then a first reading back within the pour allowance since the last live
/// reading); the load is heavier, so the shot ends late, never early.
#[test]
fn a_load_in_the_last_slow_interval_never_counts_as_coffee() {
    for every_ms in [700, 1_000, 1_500] {
        for grams in [5.0, 8.0, 15.0] {
            let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
            world.apply(&Op::Scale(ScaleMode::Sparse { every_ms }));
            world.apply(&Op::SetProfileTarget(Some(36.0)));
            world.apply(&Op::GroupHead(MachineState::Espresso));
            world.apply(&Op::Advance { ms: 4_950 });
            world.apply(&Op::Load { grams, ms: None });
            world.apply(&Op::Advance { ms: 50 });
            world.apply(&Op::Scale(ScaleMode::Healthy));
            world.apply(&Op::Advance { ms: 120_000 });
            let what = format!("{every_ms} ms scale, {grams} g at 4.95 s");
            assert!(
                world.violations.is_empty(),
                "{what}: {:?}",
                world.violations
            );
            for &(reason, poured) in &world.stops {
                assert!(
                    poured >= 36.0 - 6.0,
                    "{what}: {reason:?} at a true {poured} g"
                );
            }
        }
    }
}

/// Seed 20261203 at 5,000 cases on main after #792, shrunk: a 5 g touch on
/// a 5 Hz scale, drawn "through the tare" but landing on a shot an app start
/// had already poured into (the group head starts nothing), so no tare goes
/// through it. Inside the step band it reads as coffee: §3.5's in-band limit,
/// the same touch as "touch mid-pour (in-band)" and excused as that. On main
/// before #792 too.
#[test]
fn an_in_band_touch_on_a_pour_already_running_is_the_known_limit() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: true,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 38.060257,
                    settled_g: 38.29625,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 34.596992,
                    settled_g: 60.334656,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 31.448683,
                    settled_g: 31.66892,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 40.639038,
                    settled_g: 41.913963,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 34.753563,
                    settled_g: 33.450077,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 35.370983,
                    settled_g: 35.946613,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 40.55705,
                    settled_g: 41.532482,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 33.76563,
                    settled_g: 49.673073,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 30.860563,
                    settled_g: 31.029245,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.438065,
                    settled_g: 31.123783,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.779236,
                    settled_g: 32.120216,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.118053,
                    settled_g: 30.095621,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 44.97254,
                    settled_g: 44.457165,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 32.02412,
                    settled_g: 32.243725,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 43.98022,
                    settled_g: 44.43768,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 44.352894,
                    settled_g: 44.564087,
                    dose_g: 18.0,
                    machine: true,
                },
            ],
            ops: vec![Op::DoseScaleConnect, Op::FlowEstimateStop(true)],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 17749268278310140778,
        retention_g: 4.0,
        dose_g: 17.0,
        shots: vec![(
            vec![
                Op::AppStart { yield_g: 18.0 },
                Op::DoseWeigh { grams: 0.0 },
                Op::DoseScaleConnect,
                Op::Advance { ms: 18200 },
            ],
            RealShot {
                start: Op::GroupHead(MachineState::Espresso),
                disturbance: Some(Disturbance::TouchThroughTare {
                    at_ms: 0,
                    grams: 5.0,
                    ms: 1500,
                }),
                during: vec![],
            },
        )],
    };
    let blames = blamed(&case);
    assert!(!blames.is_empty(), "the limit still shows");
    for blame in &blames {
        assert_eq!(blame.shape, "touch mid-pour (in-band) @ 5 Hz");
        assert!(known_failure(blame, &case).is_some(), "{}", blame.violation);
    }
}

/// The same seed's case unshrunk: three shots, the last with its target moved
/// to 60 g and a ratio dialled before it. I13-late's outer bound took the
/// oracle's 18 g for the backstop and failed a shot the core had bounded. It
/// now reads the core's own legs.
#[test]
fn the_outer_bound_reads_the_cores_own_legs() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: true,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 38.060257,
                    settled_g: 38.29625,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 34.596992,
                    settled_g: 60.334656,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 31.448683,
                    settled_g: 31.66892,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 40.639038,
                    settled_g: 41.913963,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 34.753563,
                    settled_g: 33.450077,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 35.370983,
                    settled_g: 35.946613,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 40.55705,
                    settled_g: 41.532482,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 33.76563,
                    settled_g: 49.673073,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 30.860563,
                    settled_g: 31.029245,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.438065,
                    settled_g: 31.123783,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.779236,
                    settled_g: 32.120216,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.118053,
                    settled_g: 30.095621,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 44.97254,
                    settled_g: 44.457165,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 32.02412,
                    settled_g: 32.243725,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 43.98022,
                    settled_g: 44.43768,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 44.352894,
                    settled_g: 44.564087,
                    dose_g: 18.0,
                    machine: true,
                },
            ],
            ops: vec![Op::DoseScaleConnect, Op::FlowEstimateStop(true)],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 17749268278310140778,
        retention_g: 10.0,
        dose_g: 17.5,
        shots: vec![
            (
                vec![
                    Op::Advance { ms: 16800 },
                    Op::DoseWeigh { grams: 0.0 },
                    Op::DuplicateWrites(1),
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![],
                RealShot {
                    start: Op::AppStart { yield_g: 18.0 },
                    disturbance: Some(Disturbance::LoadLeftOn {
                        at_ms: 33700,
                        grams: 249.0,
                    }),
                    during: vec![
                        (32200, Op::SetVolumeLimit(None)),
                        (59600, Op::DialRatio(None)),
                        (12100, Op::DialRatio(Some(16.0))),
                    ],
                },
            ),
            (
                vec![
                    Op::LinkDown { ms: 9700 },
                    Op::Advance { ms: 23500 },
                    Op::Advance { ms: 16900 },
                    Op::DoseScaleConnect,
                    Op::MuteSamples { ms: 200 },
                    Op::Advance { ms: 24400 },
                    Op::LinkDown { ms: 27500 },
                    Op::GroupHead(MachineState::Espresso),
                    Op::SetProfileTarget(Some(60.0)),
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::ShortStall {
                        at_ms: 33000,
                        ms: 500,
                        backlog: Some((50, 14)),
                    }),
                    during: vec![],
                },
            ),
        ],
    };
    let broken = unlisted(&case);
    assert!(broken.is_empty(), "{broken:#?}");
}

/// #891: the realistic model's case (seed 3 at 5,000 cases). Three state
/// reports are lost as an espresso begins, Preinfusion among them, so the core
/// opens the shot on Pouring, 5 s of water late; the scale power-cycles in
/// preinfusion and comes back re-zeroed at that report. The core goes blind (a
/// scale arriving in flow, #753 step 2) and its water leg counts from the
/// session it opened, so even with a ledger it lands about 17 g past the
/// target. The oracle judged I13-late though the session wasn't heard from
/// its start, which I13-late's own rule excludes: a lost report of water
/// already moving now leaves the session not heard from its start. Without
/// the lost reports the same shape is the accepted no-water-leg cost (X29),
/// which a ledger at the shot's dose clears.
#[test]
fn a_shot_opened_after_a_lost_flowing_report_is_not_judged_late() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: true,
                ending: Ending::BackToPouring,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 10_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 600,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![Op::DoseScaleConnect],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 3_022_396_058_380_588_412,
        retention_g: 2.0,
        dose_g: 14.0,
        shots: vec![(
            vec![
                Op::LoseStates(2),
                Op::DoseWeigh { grams: 40.0 },
                Op::DoseWeigh { grams: 14.0 },
                Op::LoseStates(1),
            ],
            RealShot {
                start: Op::GroupHead(MachineState::Espresso),
                disturbance: Some(Disturbance::PowerCycle {
                    at_ms: 3_800,
                    ms: 2_700,
                }),
                during: vec![],
            },
        )],
    };
    let (world, _) = run_realistic(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // Still blind and late (the backstop), never early.
    assert!(
        matches!(world.stops.as_slice(), [(StopReason::Volume, g)] if *g > 36.0),
        "{:?}",
        world.stops
    );
    // Without the lost reports it is judged, and the known no-water-leg
    // entry excuses it: a ledger at the shot's dose clears it.
    let mut heard = case.clone();
    heard.shots[0]
        .0
        .retain(|op| !matches!(op, Op::LoseStates(_)));
    let blames = blamed(&heard);
    assert!(!blames.is_empty(), "the heard shape is still judged");
    assert!(
        blames.iter().all(|b| known_failure(b, &heard).is_some()),
        "{:?}",
        blames
            .iter()
            .map(|b| b.violation.to_string())
            .collect::<Vec<_>>()
    );
}

/// #1080: the nightly's case (seed b83eef5a), shrunk. On a burst-pace scale a
/// 5 g hand lands on the cup 0.4 s into the pour, at a burst's first reading:
/// judged across the 500 ms between bursts, the step is inside the band and
/// reads as coffee (§3.5's limit), and the flow estimate, a few merged
/// readings long since the tare, carried it over 0.5 g/s for the gate's
/// whole hold. The gate opened on the hand at 4 ml poured; the hand lifting
/// was then a disturbance after the gate, and the estimate ran on from its
/// 5 g, an `EstimatedWeight` stop at a true 19.3 g of 36. The gate now asks
/// the cup to have really gained its flow over the hold (`GATE_RISE_G`), so
/// the lift is a disturbance before it: blind, late, never early. Every 5 to
/// 8 g hand that opens a burst in the first second of flow holds the same.
#[test]
fn a_hand_held_still_at_a_bursts_start_never_stops_the_shot_early() {
    let case = |at_ms: u64, grams: f32| RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 2,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 800,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![Op::DoseScaleConnect],
        },
        pace: ScalePace {
            every_ms: 100,
            burst_ms: 500,
            jitter_ms: 0,
        },
        jitter_seed: 1_351_334_638_987_819_811,
        retention_g: 2.0,
        dose_g: 14.0,
        shots: vec![
            (
                vec![
                    Op::DoseScaleConnect,
                    Op::Advance { ms: 5_200 },
                    Op::DoseScaleDrop,
                    Op::Advance { ms: 8_700 },
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![
                    Op::Advance { ms: 200 },
                    Op::Advance { ms: 21_700 },
                    Op::Advance { ms: 13_400 },
                    Op::DoseWeigh { grams: 0.0 },
                    Op::DoseWeigh { grams: 14.0 },
                    Op::Advance { ms: 23_800 },
                    Op::Advance { ms: 7_800 },
                    Op::DoseWeigh { grams: 14.0 },
                    Op::Advance { ms: 5_900 },
                    Op::Advance { ms: 3_900 },
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::Touch {
                        at_ms,
                        grams,
                        ms: 1_200,
                    }),
                    during: vec![],
                },
            ),
        ],
    };
    for at_ms in [1_900, 2_400] {
        for grams in [5.0, 6.0, 7.0, 8.0] {
            let case = case(at_ms, grams);
            let (world, _) = run_realistic(&case);
            assert!(
                !world
                    .violations
                    .iter()
                    .any(|v| v.invariant == Invariant::NoEarlyStop),
                "{grams} g at {at_ms}: {:?}",
                world.violations
            );
            assert!(
                world.stops.iter().all(|&(_, g)| g >= 33.0),
                "{grams} g at {at_ms}: {:?}",
                world.stops
            );
            let broken = unlisted(&case);
            assert!(broken.is_empty(), "{grams} g at {at_ms}: {broken:#?}");
        }
    }
}

/// #1053: the nightly's case (seed e8329b62), shrunk. The app relaunches
/// while the DE1's link is down, and the next shot's scale power-cycles as
/// water reaches the puck: the session is blind (#753 step 2) and must end on
/// its ledger's water leg. The sim made the relaunched core with no connect
/// setup and on the link's return replayed only build, serial and flow
/// multiplier, never the machine model, so the core knew no machine, used no
/// ledger, and ran to the 114 ml backstop (a true 73.8 g of 36). A shell
/// reads the whole identity table on every connect; so does the sim now.
#[test]
fn a_relaunch_while_the_de1_is_away_still_bounds_a_blind_shot() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: true,
                ending: Ending::None,
                idle_ignored: 5,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 500,
            ghc_info: Some(0),
            ledger: machine_ledger(18.0, 0.0),
            ops: vec![],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 0,
        },
        jitter_seed: 10_297_698_743_881_188_949,
        retention_g: 2.0,
        dose_g: 14.0,
        shots: vec![
            (
                vec![Op::LinkDown { ms: 100 }, Op::Attach],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::PowerCycle {
                        at_ms: 1_500,
                        ms: 1_000,
                    }),
                    during: vec![],
                },
            ),
        ],
    };
    let (world, _) = run_realistic(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // The relaunched core knows its machine once the link is back.
    assert_eq!(
        world.flow_cal_view().machine,
        de1_app::FlowCalMachine::Ready
    );
    // The first shot on weight; the blind one on the water leg, not the
    // backstop.
    assert!(
        matches!(
            world.stops.as_slice(),
            [(StopReason::Weight, _), (StopReason::Volume, g)] if *g < 36.0 + 10.0
        ),
        "{:?}",
        world.stops
    );
    let broken = unlisted(&case);
    assert!(broken.is_empty(), "{broken:#?}");
}

/// #1053: a core made while the DE1's link is down, by a relaunch or a reset,
/// gets the shell's whole connect setup when the link is back, the machine
/// model with it.
#[test]
fn a_core_made_while_the_link_is_down_reads_its_identity_on_return() {
    for op in [Op::Attach, Op::De1Reset] {
        let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
        world.apply(&Op::LinkDown { ms: 1_000 });
        world.apply(&op);
        world.apply(&Op::Advance { ms: 2_000 });
        assert_eq!(
            world.flow_cal_view().machine,
            de1_app::FlowCalMachine::Ready,
            "{op:?}"
        );
    }
}

/// #1090: the nightly's multi-fault case (seed 0d6d5b5c), shrunk. With the
/// DE1's link down, a reset rebuilds the core, and the user asks for Steam
/// before the rebuilt core's next input. The core went back to clock 0, so
/// it stamped the request's hold of machine writes from 0, not the 1.1 s the
/// shells' clock read: the hold ran out 1.1 s early, and once the link was
/// back (#1081's connect setup gives the core its machine) the profile
/// switch's flow write landed inside it, where the oracle allows a second.
/// The reset keeps the clock now.
#[test]
fn a_request_after_a_reset_holds_flow_writes_its_whole_hold() {
    let case = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1000,
        },
        headspace_ml: 0.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: vec![],
        ops: vec![
            Op::LinkDown { ms: 17_400 },
            Op::AppStart { yield_g: 18.0 },
            Op::Advance { ms: 100 },
            Op::PressLit,
            Op::De1Reset,
            Op::MuteSamples { ms: 100 },
            Op::AppRequest(MachineState::Steam),
            Op::SwitchProfile,
        ],
    };
    let world = run(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // The profile switch's write still goes out, after the hold.
    assert!(world.coverage.flow_writes > 0, "a flow write was judged");
}

/// #1111: the nightly's case (seed f6cedbd2), shrunk. A 10 Hz scale goes
/// quiet for 1.5 s at a true 26.8 g, then sends its 15 queued readings 5 ms
/// apart. The long gap restarted the stop's estimate, so the window held only
/// the backlog: two readings about 70 ms apart, 1.6 g of pour between them,
/// read as a flow of over 20 g/s, and the lead stopped the shot at 29.97 g of
/// 36. The backlog is now spaced at the scale's own interval. Swept over the
/// stall's start and the backlog's spacing around the case.
#[test]
fn a_backlog_after_a_long_stall_never_stops_the_shot_early() {
    let case = |at_ms: u64, ms: u64, spacing_ms: u64| RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Late,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10_000,
            read_only: false,
            pre_flush: true,
            pace: None,
            untared_cup_g: Some(10.0),
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![Op::DoseScaleConnect, Op::FlowEstimateStop(true)],
        },
        pace: ScalePace {
            every_ms: 100,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 13_289_589_829_917_463_745,
        retention_g: 2.0,
        dose_g: 16.0,
        shots: vec![(
            vec![
                Op::DoseWeigh { grams: 16.0 },
                Op::DoseWeigh { grams: 16.0 },
                Op::DoseWeigh { grams: 16.0 },
                Op::DoseScaleDrop,
                Op::DoseWeigh { grams: 16.0 },
                Op::DoseScaleDrop,
                Op::DoseScaleConnect,
            ],
            RealShot {
                start: Op::GroupHead(MachineState::Espresso),
                disturbance: Some(Disturbance::ShortStall {
                    at_ms,
                    ms,
                    backlog: Some((100, spacing_ms)),
                }),
                during: vec![],
            },
        )],
    };
    for at_ms in (22_300..=24_300).step_by(500) {
        for ms in [1_000, 1_500] {
            for spacing_ms in [1, 4, 5] {
                let case = case(at_ms, ms, spacing_ms);
                let (world, _) = run_realistic(&case);
                let &[(reason, cup_g)] = &world.stops[..] else {
                    panic!("one stop: {:?}", world.stops);
                };
                assert_eq!(reason, StopReason::Weight);
                assert!(
                    (33.5..38.0).contains(&cup_g),
                    "{cup_g} g: a {ms} ms stall from {at_ms} ms, {spacing_ms} ms apart"
                );
                let broken = unlisted(&case);
                assert!(broken.is_empty(), "{broken:#?}");
            }
        }
    }
}

/// #1404, the nightly's shrunk case. A ratio target of 30 g outlives a shot
/// on a cleaning profile, which the oracle can't call kept or not. In the next
/// shot the profile is switched away and back with 27.9 g in the cup: that ends
/// the ratio, so the target falls to the profile's 18 g and the core stops at
/// once. The target moved mid-shot, so I13-late and I22 don't judge it.
#[test]
fn a_target_a_switch_moved_under_a_cup_in_doubt_is_not_judged_late() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: true,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 500,
            ghc_info: Some(0),
            ledger: vec![
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 27.756527,
                    settled_g: 36.41673,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 26.500595,
                    settled_g: 35.01309,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.641975,
                    settled_g: 39.960606,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 27.972702,
                    settled_g: 36.839104,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 28.589462,
                    settled_g: 35.58727,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.997505,
                    settled_g: 38.83715,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 25.283024,
                    settled_g: 33.094418,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 36.00076,
                    settled_g: 42.481388,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 25.34827,
                    settled_g: 34.60794,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 23.684717,
                    settled_g: 32.242554,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.376305,
                    settled_g: 39.682106,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 24.744991,
                    settled_g: 32.497013,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 29.509624,
                    settled_g: 37.356476,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 34.420795,
                    settled_g: 41.065933,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 24.615986,
                    settled_g: 33.41763,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 23.151094,
                    settled_g: 31.796299,
                    dose_g: 18.0,
                    machine: true,
                },
            ],
            ops: vec![Op::DoseScaleConnect],
        },
        pace: ScalePace {
            every_ms: 100,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 3348469372054643838,
        retention_g: 2.0,
        dose_g: 20.0,
        shots: vec![
            (
                vec![
                    Op::DoseWeigh { grams: 20.0 },
                    Op::DialRatio(Some(1.5)),
                    Op::Advance { ms: 2700 },
                    Op::SetStepWeight(None),
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![
                    Op::AppStart { yield_g: 18.0 },
                    Op::DoseScaleConnect,
                    Op::Advance { ms: 9100 },
                    Op::Advance { ms: 13700 },
                    Op::SwitchProfile,
                    Op::DoseScaleDrop,
                    Op::DoseWeigh { grams: 0.0 },
                    Op::Advance { ms: 13600 },
                    Op::DoseWeigh { grams: 20.0 },
                    Op::SwitchProfile,
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
        ],
    };
    let (world, _) = run_realistic(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // As soon as the target was under the cup.
    assert!(
        matches!(world.stops[..], [_, (StopReason::Weight, g)] if (27.9..28.5).contains(&g)),
        "{:?}",
        world.stops
    );
}
