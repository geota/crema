//! The property tests: every enforced invariant on the realistic model and the multi-fault generator, the committed seeds, and the coverage that proves the generator isn't vacuous.

use super::*;

proptest! {
    /// Every enforced invariant, on every step, on the realistic model: at
    /// most one scale disturbance per espresso shot. A panic in the core
    /// fails this too, which is I12's first half.
    #[test]
    fn enforced_invariants_hold(case in realistic_case_with_dose()) {
        let broken = unlisted(&case);
        prop_assert!(broken.is_empty(), "{broken:#?}");
    }

    /// The multi-fault generator, enforced for what doesn't weigh: the
    /// session, stop and write invariants hold however many faults stack.
    /// I13, I13-late and I22 are the realistic model's, and the stress
    /// report counts them here.
    #[test]
    fn multi_fault_cases_keep_the_non_weight_invariants(case in case()) {
        let world = run(&case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .filter(|v| !WEIGHT_INVARIANTS.contains(&v.invariant))
            .map(ToString::to_string)
            .collect();
        prop_assert!(broken.is_empty(), "{broken:#?}");
    }
}

/// What the multi-fault property leaves to the realistic model and the
/// stress report.
pub(crate) const WEIGHT_INVARIANTS: [Invariant; 3] = [
    Invariant::NoEarlyStop,
    Invariant::StopsNearTargetWhenScaleRecovers,
    Invariant::NoLateStopOnHonestShot,
];

/// The seeds the multi-fault property committed before the realistic model,
/// replayed through its generator and oracle: each was a bug once, and each
/// still holds.
#[test]
fn the_multi_fault_seeds_still_hold() {
    let seeds = include_str!("model-multi-fault.seeds");
    let mut replayed = 0;
    for line in seeds.lines().filter(|l| l.starts_with("cc ")) {
        let hex = &line[3..67];
        let seed: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("hex"))
            .collect();
        let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &seed);
        let mut runner = TestRunner::new_with_rng(Config::default(), rng);
        let case = case().new_tree(&mut runner).expect("a case").current();
        let world = run(&case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        assert!(broken.is_empty(), "seed {hex}: {broken:#?}");
        replayed += 1;
    }
    assert!(replayed >= 30, "replayed {replayed} seeds");
}

/// A model test that never reaches a stop proves nothing, so this pins that
/// the generator gets to everything the invariants watch.
#[test]
fn the_generator_reaches_what_the_invariants_watch() {
    let mut total = de1_model::Coverage::default();
    // The realistic model, and the multi-fault generator for what it doesn't
    // draw: the dose scale (#664), left out of the realistic model while a
    // dose weigh can move a clean shot's ratio target (#773).
    let worlds = sample_real_trees(1_500)
        .into_iter()
        .map(|tree| run_realistic(&tree.current()).0)
        .chain(sample_cases(200).iter().map(run).collect::<Vec<_>>());
    for world in worlds {
        let c = world.coverage;
        total.shots += c.shots;
        total.water += c.water;
        total.steam += c.steam;
        total.stops += c.stops;
        total.weight_stops += c.weight_stops;
        total.estimated_stops += c.estimated_stops;
        total.unseen_loads += c.unseen_loads;
        total.volume_stops += c.volume_stops;
        total.lost_judged += c.lost_judged;
        total.retries += c.retries;
        total.not_honoured += c.not_honoured;
        total.read_states += c.read_states;
        total.skips += c.skips;
        total.unseen += c.unseen;
        total.unknown_flows += c.unknown_flows;
        total.stop_commands += c.stop_commands;
        total.starts_over_a_flow += c.starts_over_a_flow;
        total.tares += c.tares;
        total.stale += c.stale;
        total.dead += c.dead;
        total.drops += c.drops;
        total.starts += c.starts;
        total.started += c.started;
        total.flow_writes += c.flow_writes;
        total.flow_writes_in_shot += c.flow_writes_in_shot;
        total.ratio_weight_stops += c.ratio_weight_stops;
        total.mid_shot_doses += c.mid_shot_doses;
        total.flow_estimate_stops += c.flow_estimate_stops;
        total.dose_captures += c.dose_captures;
        total.held_weighs += c.held_weighs;
        total.weighed_shots += c.weighed_shots;
        total.late_judged += c.late_judged;
        total.unblind_judged += c.unblind_judged;
        total.blind_late_judged += c.blind_late_judged;
        total.bookoo_episodes += c.bookoo_episodes;
        total.garbage_readings += c.garbage_readings;
        total.lost_tares += c.lost_tares;
        total.group_head_arms += c.group_head_arms;
        total.lit_presses += c.lit_presses;
        total.cups_ended += c.cups_ended;
    }
    println!("{total:#?}");
    for (name, count) in [
        ("shots", total.shots),
        ("water", total.water),
        ("steam", total.steam),
        ("stops", total.stops),
        ("weight stops", total.weight_stops),
        ("estimated stops", total.estimated_stops),
        ("volume stops", total.volume_stops),
        ("lost scales judged", total.lost_judged),
        ("retries", total.retries),
        ("not honoured", total.not_honoured),
        ("read states", total.read_states),
        ("skips", total.skips),
        ("unseen", total.unseen),
        ("unknown flows", total.unknown_flows),
        ("stop commands", total.stop_commands),
        ("starts over a flow", total.starts_over_a_flow),
        ("tares", total.tares),
        ("stale", total.stale),
        ("dead", total.dead),
        ("drops", total.drops),
        ("starts", total.starts),
        ("started", total.started),
        ("flow writes", total.flow_writes),
        ("ratio weight stops", total.ratio_weight_stops),
        ("mid-shot doses", total.mid_shot_doses),
        ("flow-estimate stops", total.flow_estimate_stops),
        ("dose captures", total.dose_captures),
        ("held weighs", total.held_weighs),
        ("weighed shots", total.weighed_shots),
        ("shots I13-late judges", total.late_judged),
        ("shots I30 judges", total.unblind_judged),
        ("blind stops I13-late judges", total.blind_late_judged),
        ("Bookoo episodes", total.bookoo_episodes),
        ("garbage readings", total.garbage_readings),
        ("lost tares", total.lost_tares),
        ("group-head arms", total.group_head_arms),
        ("lit presses", total.lit_presses),
        ("cups ended by a kept shot", total.cups_ended),
    ] {
        assert!(count >= 5, "{name} reached only {count} times: {total:#?}");
    }
}
