//! Steam time from milk weight (#847): the core sets the steam timeout from
//! a milk jug on the cup scale only while the DE1 is idle, and a packet that
//! waited in the queue never reaches a DE1 that left Idle (I31); milk on the
//! scale never lights steam that is off (I9). A recipe's Steam step (#855)
//! sets its time and temperature on the same rules, and the user's come back
//! after it. Pins, and a property over weighs interleaved with a milk drink,
//! steam, sleep, slow writes, resets, link drops and steam on and off.

use super::*;
use de1_domain::{RunActionKind, RunPhase};
use de1_model::MILK_JUG_G;

/// The scale cleared, the empty jug set on it, then `milk_g` poured into it
/// and left `hold_ms` before it comes off (a load replaces the one on).
fn weigh(milk_g: f32, hold_ms: u64) -> Vec<Op> {
    vec![
        Op::Load {
            grams: 0.0,
            ms: None,
        },
        Op::Advance { ms: 1_500 },
        Op::Load {
            grams: MILK_JUG_G,
            ms: None,
        },
        Op::Advance { ms: 3_000 },
        Op::Load {
            grams: MILK_JUG_G + milk_g,
            ms: Some(hold_ms),
        },
        Op::Advance { ms: 2_000 },
    ]
}

/// An idle DE1 with the jug in the library and a calibration of 0.2 s/g at
/// the sweep's flow.
pub(super) fn milk_world() -> World {
    let mut world = plain_world();
    world.apply(&Op::MilkSetup);
    world.apply(&Op::Advance { ms: 2_000 });
    world
}

fn run_ops(world: &mut World, ops: &[Op]) {
    for op in ops {
        world.apply(op);
    }
}

#[test]
fn a_milk_weigh_sets_the_steam_time_while_idle() {
    let mut world = milk_world();
    run_ops(&mut world, &weigh(150.0, 10_000));
    world.apply(&Op::Advance { ms: 3_000 });
    // 150 g × 0.2 s/g.
    assert_eq!(world.de1_steam_timeout(), Some(30.0));
    assert_eq!(world.coverage.milk_times, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // Steam then runs to the time set.
    world.apply(&Op::Advance { ms: 8_000 });
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 45_000 });
    assert_eq!(world.de1.state, MachineState::Idle);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Milk poured once steam has started is set after this one: nothing is
/// written mid-steam, and the time goes out once the DE1 is idle again.
#[test]
fn a_milk_weigh_during_steam_waits_for_idle() {
    let mut world = milk_world();
    world.apply(&Op::Load {
        grams: MILK_JUG_G,
        ms: None,
    });
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 500 });
    world.apply(&Op::Load {
        grams: MILK_JUG_G + 150.0,
        ms: None,
    });
    world.apply(&Op::Advance { ms: 4_000 });
    assert_eq!(world.de1.state, MachineState::Steam);
    assert_eq!(
        world.steam_from_milk().status,
        de1_app::SteamMilkStatus::Waiting
    );
    assert_ne!(world.de1_steam_timeout(), Some(30.0));
    // The sweep's 12 s timer ends the steam; the next reading sets the time.
    world.apply(&Op::Advance { ms: 30_000 });
    assert_eq!(world.de1.state, MachineState::Idle);
    assert_eq!(world.de1_steam_timeout(), Some(30.0));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Milk weighed while the DE1 sleeps is set once it wakes to Idle.
#[test]
fn a_milk_weigh_while_asleep_waits_for_idle() {
    let mut world = milk_world();
    world.apply(&Op::GroupHead(MachineState::Sleep));
    world.apply(&Op::Advance { ms: 1_000 });
    assert_eq!(world.heard(), Some(MachineState::Sleep));
    run_ops(&mut world, &weigh(150.0, 20_000));
    assert_eq!(
        world.steam_from_milk().status,
        de1_app::SteamMilkStatus::Waiting
    );
    assert_ne!(world.de1_steam_timeout(), Some(30.0));
    // Stop wakes it.
    world.apply(&Op::UserStop);
    world.apply(&Op::Advance { ms: 2_000 });
    assert_eq!(world.heard(), Some(MachineState::Idle));
    assert_eq!(world.de1_steam_timeout(), Some(30.0));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The packet that sets the time waits in the shell's queue behind a slow
/// write, and steam starts at the group head meanwhile: the shell's guard
/// holds it, the DE1 steams on its old time, and the next idle DE1 gets it.
#[test]
fn a_queued_time_never_reaches_a_steaming_de1() {
    let mut world = milk_world();
    run_ops(
        &mut world,
        &[
            Op::Load {
                grams: 0.0,
                ms: None,
            },
            Op::Advance { ms: 1_500 },
            Op::Load {
                grams: MILK_JUG_G,
                ms: None,
            },
            Op::Advance { ms: 3_000 },
            // The next write hangs until the lane's timeout.
            Op::HangWrite,
            Op::SetSteamTarget(150.0),
            Op::Load {
                grams: MILK_JUG_G + 150.0,
                ms: None,
            },
            Op::Advance { ms: 1_500 },
            Op::GroupHead(MachineState::Steam),
            Op::Advance { ms: 9_000 },
        ],
    );
    assert!(world.coverage.idle_writes_held >= 1, "held by the guard");
    assert_eq!(world.de1_steam_timeout(), Some(12.0), "steams its old time");
    world.apply(&Op::Advance { ms: 20_000 });
    assert_eq!(world.heard(), Some(MachineState::Idle));
    assert_eq!(world.de1_steam_timeout(), Some(30.0));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Milk on the scale lifts eco while steam is on (A9), and never when steam
/// is off: the packet's steam stays at 0 °C (I9) and eco isn't lifted.
#[test]
fn milk_lifts_eco_but_never_lights_steam_that_is_off() {
    let mut world = milk_world();
    world.apply(&Op::Advance { ms: 610_000 });
    let before = world.coverage.eco_lifts;
    run_ops(&mut world, &weigh(150.0, 10_000));
    world.apply(&Op::Advance { ms: 3_000 });
    assert_eq!(world.coverage.eco_lifts, before + 1, "eco lifted");
    assert!(world.violations.is_empty(), "{:?}", world.violations);

    let mut world = milk_world();
    world.apply(&Op::SetSteamTarget(0.0));
    world.apply(&Op::Advance { ms: 610_000 });
    let before = world.coverage.eco_lifts;
    run_ops(&mut world, &weigh(150.0, 10_000));
    world.apply(&Op::Advance { ms: 3_000 });
    assert_eq!(world.coverage.eco_lifts, before, "no lift with steam off");
    assert_eq!(world.de1_steam_timeout(), Some(60.0), "nothing set");
    assert_eq!(
        world.steam_from_milk().status,
        de1_app::SteamMilkStatus::SteamOff
    );
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// A milk drink armed: its time is on the DE1, the heater isn't warmed.
/// Started: the step's temperature. Steamed: the user's values again.
#[test]
fn a_steam_step_sets_its_values_and_gives_the_users_back() {
    let mut world = milk_world();
    world.apply(&Op::ArmMilkDrink);
    world.apply(&Op::Advance { ms: 3_000 });
    assert_eq!(world.steam_step_pending(), Some(RunPhase::Armed));
    // 110 g × 0.2 s/g.
    assert_eq!(world.de1_steam_timeout(), Some(22.0));
    assert_eq!(world.coverage.step_temps, 0, "arming warms nothing");
    world.apply(&Op::RecipeAct(RunActionKind::Start));
    world.apply(&Op::Advance { ms: 3_000 });
    assert!(world.coverage.step_temps >= 1);
    let hot = world.coverage.step_temps;
    // The milk weighed for it wins over the step's grams.
    run_ops(&mut world, &weigh(150.0, 10_000));
    world.apply(&Op::Advance { ms: 12_000 });
    assert_eq!(world.de1_steam_timeout(), Some(30.0));
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 45_000 });
    assert_eq!(world.de1.state, MachineState::Idle);
    assert_eq!(world.steam_step_pending(), None);
    world.apply(&Op::RecipeAct(RunActionKind::Pause));
    assert_eq!(world.coverage.steps_steamed, 1);
    assert!(
        world.coverage.step_temps > hot,
        "the weigh's packet kept it"
    );
    assert_eq!(world.de1_steam_timeout(), Some(12.0), "the user's time");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Eco stays on at the arm, is lifted once the run starts, and never with
/// the user's steam off (M2).
#[test]
fn a_started_steam_step_lifts_eco_and_an_armed_one_does_not() {
    for (target, lifts) in [(148.0, 1), (0.0, 0)] {
        let mut world = milk_world();
        world.apply(&Op::SetSteamTarget(target));
        world.apply(&Op::Advance { ms: 610_000 });
        let before = world.coverage.eco_lifts;
        world.apply(&Op::ArmMilkDrink);
        world.apply(&Op::Advance { ms: 10_000 });
        assert_eq!(world.coverage.eco_lifts, before, "armed, {target} °C");
        world.apply(&Op::RecipeAct(RunActionKind::Start));
        world.apply(&Op::Advance { ms: 700_000 });
        assert_eq!(world.coverage.eco_lifts, before + lifts, "{target} °C");
        assert_eq!(world.coverage.step_temps > 0, lifts > 0);
        assert!(world.violations.is_empty(), "{:?}", world.violations);
    }
}

/// −5 s stops the DE1 that much before its timer, which keeps its time
/// (#848, A12).
#[test]
fn five_seconds_less_stops_the_de1_before_its_timer() {
    let mut world = milk_world();
    run_ops(&mut world, &weigh(150.0, 10_000));
    world.apply(&Op::Advance { ms: 10_000 });
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 10_000 });
    let steaming = world.steam_from_milk().running.expect("a steam");
    assert_eq!(steaming.stops_at_s, Some(30.0));
    world.apply(&Op::SteamStopSooner);
    world.apply(&Op::SteamStopSooner);
    world.apply(&Op::Advance { ms: 7_000 });
    assert_eq!(world.de1.state, MachineState::Steam);
    world.apply(&Op::Advance { ms: 7_000 });
    assert_eq!(world.de1.state, MachineState::Idle, "24 s after it began");
    assert_eq!(world.de1_steam_timeout(), Some(30.0));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// A top-up and the calibration sheet put 5 s and 120 s on an idle DE1, and
/// the time before comes back (#848).
#[test]
fn a_top_up_and_the_calibration_sheet_give_the_time_back() {
    let mut world = milk_world();
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 25_000 });
    assert_eq!(world.de1.state, MachineState::Idle);
    world.apply(&Op::SteamTopUp);
    world.apply(&Op::Advance { ms: 2_000 });
    assert_eq!(world.de1_steam_timeout(), Some(5.0));
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 20_000 });
    assert_eq!(world.de1_steam_timeout(), Some(12.0), "the user's time");

    world.apply(&Op::SteamCalibrating(true));
    world.apply(&Op::Advance { ms: 2_000 });
    assert_eq!(world.de1_steam_timeout(), Some(120.0));
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 5_000 });
    world.apply(&Op::SteamCalibrating(false));
    world.apply(&Op::Advance { ms: 5_000 });
    assert_eq!(world.de1_steam_timeout(), Some(120.0), "not mid-steam");
    world.apply(&Op::UserStop);
    world.apply(&Op::Advance { ms: 10_000 });
    assert_eq!(world.de1_steam_timeout(), Some(12.0));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// One step of the steam-from-milk property.
fn milk_step() -> impl Strategy<Value = Vec<Op>> {
    prop_oneof![
        6 => (40.0_f32..450.0, 3_000_u64..40_000).prop_map(|(g, ms)| weigh(g, ms)),
        // More milk into a jug that's on (or a jug set down full, which
        // isn't recognised), at any time: mid-steam too.
        3 => (40.0_f32..450.0, 3_000_u64..40_000).prop_map(|(g, ms)| vec![
            Op::Load { grams: MILK_JUG_G + g, ms: Some(ms) },
            Op::Advance { ms: 1_500 },
        ]),
        4 => (100_u64..20_000).prop_map(|ms| vec![Op::Advance { ms }]),
        // Past the eco delay.
        2 => Just(vec![Op::Advance { ms: 610_000 }]),
        2 => Just(vec![Op::GroupHead(MachineState::Steam)]),
        2 => Just(vec![Op::AppRequest(MachineState::Steam)]),
        // A milk drink, armed and often started (#855).
        2 => Just(vec![Op::ArmMilkDrink]),
        3 => Just(vec![Op::ArmMilkDrink, Op::RecipeAct(RunActionKind::Start)]),
        3 => prop::sample::select(vec![
            RunActionKind::Start,
            RunActionKind::Next,
            RunActionKind::Skip,
            RunActionKind::Pause,
            RunActionKind::Resume,
            RunActionKind::End,
        ])
        .prop_map(|a| vec![Op::RecipeAct(a)]),
        // The Steam card's −5 s and Top up 5 s, and the calibration sheet
        // (#848).
        2 => Just(vec![Op::GroupHead(MachineState::Steam), Op::Advance { ms: 8_000 },
            Op::SteamStopSooner]),
        1 => Just(vec![Op::SteamStopSooner]),
        3 => (0_u64..40_000).prop_map(|ms| vec![
            Op::GroupHead(MachineState::Steam),
            Op::Advance { ms: 6_000 },
            Op::UserStop,
            Op::Advance { ms: 3_000 },
            Op::SteamTopUp,
            Op::Advance { ms },
        ]),
        2 => Just(vec![Op::SteamTopUp]),
        2 => any::<bool>().prop_map(|open| vec![Op::SteamCalibrating(open)]),
        // The DE1 goes to sleep by itself; Stop (an Idle request) wakes it.
        1 => Just(vec![Op::GroupHead(MachineState::Sleep)]),
        1 => Just(vec![Op::UserStop]),
        1 => Just(vec![Op::GroupHead(MachineState::HotWater)]),
        1 => prop_oneof![Just(0.0_f32), Just(148.0)].prop_map(|c| vec![Op::SetSteamTarget(c)]),
        1 => (500_u64..8_000).prop_map(|ms| vec![Op::LinkDown { ms }]),
        1 => Just(vec![Op::De1Reset]),
        1 => Just(vec![Op::LoseStates(1)]),
        // A slow write: what queues behind it waits.
        1 => Just(vec![Op::HangWrite]),
    ]
}

/// A steam-from-milk case: up to 20 steps after the setup.
fn milk_case() -> impl Strategy<Value = Vec<Op>> {
    prop::collection::vec(milk_step(), 1..20).prop_map(|steps| steps.concat())
}

fn run_milk(ops: &[Op]) -> World {
    let mut world = milk_world();
    run_ops(&mut world, ops);
    world.apply(&Op::Advance { ms: 5_000 });
    world
}

proptest! {
    #![proptest_config(Config { cases: 64, ..Config::default() })]

    /// Every enforced invariant, I31 and I9 among them, with milk weighed
    /// around steam, hot water, sleep, resets, link drops and steam on and
    /// off.
    #[test]
    fn steam_from_milk_keeps_every_invariant(ops in milk_case()) {
        let world = run_milk(&ops);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        prop_assert!(broken.is_empty(), "{broken:#?}");
    }
}

/// The property isn't vacuous: its cases set steam times from milk and lift
/// eco, and steam around them.
#[test]
fn the_milk_property_reaches_what_it_watches() {
    let mut runner = TestRunner::new_with_rng(
        Config::default(),
        TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]),
    );
    let (mut times, mut lifts, mut steam, mut held) = (0, 0, 0, 0);
    let (mut step_temps, mut steamed, mut top_ups) = (0, 0, 0);
    for _ in 0..128 {
        let ops = milk_case().new_tree(&mut runner).expect("a case").current();
        let world = run_milk(&ops);
        times += world.coverage.milk_times;
        lifts += world.coverage.eco_lifts;
        steam += world.coverage.steam;
        held += world.coverage.idle_writes_held;
        step_temps += world.coverage.step_temps;
        steamed += world.coverage.steps_steamed;
        top_ups += world.coverage.top_ups;
    }
    println!(
        "times {times}, eco lifts {lifts}, steams {steam}, held {held}, \
         step temps {step_temps}, steps steamed {steamed}, top-ups {top_ups}"
    );
    assert!(times >= 40, "milk times {times}");
    assert!(lifts >= 10, "eco lifts {lifts}");
    assert!(steam >= 30, "steam sessions {steam}");
    assert!(held >= 1, "held packets {held}");
    assert!(step_temps >= 10, "step temperatures {step_temps}");
    assert!(steamed >= 5, "steps steamed {steamed}");
    assert!(top_ups >= 5, "top-ups {top_ups}");
}
