//! The dose scale (#664, #773, #774): weighs, sources and locks across shots.

use super::*;

/// #664: a dose scale weighs 14 g for a 1:2 shot (28 g), the next dose is
/// weighed at 22 g mid-shot and the dose scale drops before the shot ends.
/// The shot stops at its own locked dose's target; the held weigh is the next
/// shot's (44 g). I13 judges both on the sim's true cup.
#[test]
fn a_mid_shot_weigh_is_the_next_shots_and_a_drop_changes_nothing() {
    let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
    for op in [
        // The profile's own 1:2 (a dialled ratio would end with the cup).
        Op::SetProfileRatio(Some(2.0)),
        Op::DoseScaleConnect,
        Op::DoseWeigh { grams: 14.0 },
        Op::Advance { ms: 1_500 },
        Op::DoseWeigh { grams: 0.0 },
        Op::Advance { ms: 1_500 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 8_000 },
        Op::DoseWeigh { grams: 22.0 },
        Op::Advance { ms: 1_500 },
        Op::DoseScaleDrop,
        Op::Advance { ms: 60_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let first = world.stops.first().copied().expect("a weight stop");
    assert_eq!(first.0, StopReason::Weight);
    assert!(
        (26.0..30.0).contains(&first.1),
        "the 14 g dose's 28 g: {first:?}"
    );
    assert_eq!(world.coverage.held_weighs, 1);
    // The next shot runs on the held 22 g: 44 g.
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let second = world.stops.last().copied().expect("a second stop");
    assert!(
        (42.0..46.0).contains(&second.1),
        "the held 22 g's 44 g: {second:?}"
    );
    assert_eq!(world.coverage.weighed_shots, 2);
}

/// #773: with dose-scale ops in the realistic model, a shot whose end the
/// oracle saw blurred (an unnamed pour, a link down, states lost, a relaunch)
/// had started on a weighed dose. The core kept it and spent the reading, so
/// the next ratio shot ran at the profile's (or the typed) dose, and the
/// oracle, unable to call kept, judged it at the reading: an "early" Weight
/// stop at a true 26 g of 33, or a "late" one. The oracle now takes the
/// core's own verdict for that shot (I29 holds the core's spend to it) and
/// judges the next one strictly. 20,000 dose cases ([`sweep_cases`]), every
/// unlisted violation.
#[test]
fn dose_weighs_keep_a_clean_shots_target_773() {
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[11; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    let strategy = realistic_case_with_dose();
    let broken: Vec<String> = (0..sweep_cases(20_000))
        .map(|_| strategy.new_tree(&mut runner).expect("a case").current())
        .flat_map(|case| unlisted(&case))
        .take(3)
        .collect();
    assert!(broken.is_empty(), "{broken:#?}");
}

/// #773's shrunk cases, as the original oracle failed them on main: a Weight
/// stop at a true 25.9 g of 33 and at 26.8 g of 39, and no stop at 21 g of
/// 15. Each now holds, with every ratio stop judged at one dose.
#[test]
fn the_shrunk_dose_cases_hold_773() {
    use MachineState::*;
    use Op::*;
    let cases = [
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: true,
                    ending: Ending::None,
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
                tare_latency_ms: 100,
                ghc_info: Some(4),
                ledger: vec![
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 52.412827,
                        settled_g: 34.28946,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 67.86775,
                        settled_g: 300.0,
                        dose_g: 8.259639,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 52.230762,
                        settled_g: 34.986553,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 53.03301,
                        settled_g: 38.86099,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.0,
                        v_ml: 3.3196836,
                        settled_g: 33.129047,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 56.496555,
                        settled_g: 31.716135,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 52.26395,
                        settled_g: 31.32166,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 66.07754,
                        settled_g: 35.02947,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 2.0,
                        v_ml: 130.85358,
                        settled_g: 300.0,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 60.87286,
                        settled_g: 0.2,
                        dose_g: 4.986407,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 33.295193,
                        settled_g: 0.2,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 49.266674,
                        settled_g: 42.358868,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 48.784565,
                        settled_g: 38.15855,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 47.827763,
                        settled_g: 39.546196,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.0,
                        v_ml: 68.49223,
                        settled_g: 87.01487,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 65.273575,
                        settled_g: 39.1571,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 44.51968,
                        settled_g: 32.192867,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 91.47535,
                        settled_g: 0.2,
                        dose_g: 9.920428,
                        machine: false,
                    },
                ],
                ops: vec![DoseScaleConnect],
            },
            pace: ScalePace {
                every_ms: 100,
                burst_ms: 0,
                jitter_ms: 40,
            },
            jitter_seed: 727309591274442741,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![
                (
                    vec![
                        Advance { ms: 100 },
                        Advance { ms: 100 },
                        DoseWeigh { grams: 18.0 },
                        DoseWeigh { grams: 22.0 },
                        Advance { ms: 100 },
                        Advance { ms: 100 },
                        Advance { ms: 900 },
                    ],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![(100, LinkDown { ms: 1400 })],
                    },
                ),
                (
                    vec![DialRatio(Some(1.5))],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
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
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: true,
                    heating_ms: 1000,
                },
                headspace_ml: 0.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(0),
                ledger: vec![LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 54.96639,
                    settled_g: 30.0,
                    dose_g: 18.0,
                    machine: false,
                }],
                ops: vec![DoseScaleConnect],
            },
            pace: ScalePace {
                every_ms: 500,
                burst_ms: 0,
                jitter_ms: 40,
            },
            jitter_seed: 9599686971475646855,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![(
                vec![
                    DoseWeigh { grams: 26.0 },
                    AppStart { yield_g: 18.0 },
                    SetProfileRatio(Some(1.5)),
                    Advance { ms: 100 },
                    Advance { ms: 900 },
                    DoseScaleDrop,
                    DoseWeigh { grams: 22.0 },
                    DoseScaleDrop,
                    Advance { ms: 3800 },
                    Advance { ms: 27900 },
                ],
                RealShot {
                    start: GroupHead(Espresso),
                    disturbance: None,
                    during: vec![],
                },
            )],
        },
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 50.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: true,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(0),
                ledger: vec![],
                ops: vec![DoseScaleConnect],
            },
            pace: ScalePace {
                every_ms: 100,
                burst_ms: 0,
                jitter_ms: 40,
            },
            jitter_seed: 7003653776602433455,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![
                (
                    vec![DoseWeigh { grams: 10.0 }, LoseStates(2)],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![(1500, LinkDown { ms: 100 })],
                    },
                ),
                (
                    vec![DialRatio(Some(1.5))],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![],
                    },
                ),
            ],
        },
    ];
    for (i, case) in cases.iter().enumerate() {
        let broken = unlisted(case);
        assert!(broken.is_empty(), "case {i}: {broken:#?}");
        let (world, _) = run_realistic(case);
        assert_eq!(
            world.coverage.ratio_i13_doubted, 0,
            "case {i}: judged at one dose"
        );
    }
}

/// #774: a typed dose, a shot the oracle can't call kept (an abort at
/// once), and a profile switch during the next shot. That next shot opened
/// while the oracle didn't know which cup applied, and the switch cleared the
/// doubt before it completed, so I28 judged a source recorded under it
/// ("typed", the oracle's "profile"). A shot that opens under a doubt now
/// records none. The realistic sample and the multi-fault one, with I28
/// ([`sweep_cases`]).
#[test]
fn a_typed_dose_and_a_profile_switch_keep_the_dose_source_774() {
    let broken: Vec<String> = sample_real_trees(sweep_cases(20_000))
        .into_iter()
        .map(|tree| run_realistic(&tree.current()).0)
        .chain(
            sample_cases(sweep_cases(5_000))
                .iter()
                .map(run)
                .collect::<Vec<_>>(),
        )
        .flat_map(|world| world.violations)
        .filter(|v| v.invariant == Invariant::DoseSourceIsTheLockedOne)
        .map(|v| v.to_string())
        .take(3)
        .collect();
    assert!(broken.is_empty(), "{broken:#?}");
}

/// #774's shrunk case, from the multi-fault generator on main: a typed 22 g,
/// a 60 g dial, a group-head shot stopped at once, then another with a
/// profile switch in it.
#[test]
fn the_shrunk_profile_switch_case_holds_774() {
    use MachineState::*;
    use Op::*;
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
        lane_timeout_ms: 5000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: vec![],
        ops: vec![
            SetDose(Some(22.0)),
            Dial(Some(60.0)),
            GroupHead(Espresso),
            Advance { ms: 100 },
            Advance { ms: 100 },
            Advance { ms: 100 },
            Advance { ms: 100 },
            UserStop,
            Advance { ms: 200 },
            GroupHead(Espresso),
            Advance { ms: 100 },
            SwitchProfile,
        ],
    };
    let world = run(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #773's guard on the doubts: the oracle's doubt over a reading's spend,
/// or over a shot's dose source, must not quietly swallow the checks. On
/// 2,000 dose cases, nearly every I13 judgement of a ratio stop is at one
/// dose (the core's verdict decides it), most completed shots have their
/// source judged, and the verdicts decide spends.
#[test]
fn dose_doubts_leave_the_checks_strict_773() {
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[13; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    let strategy = realistic_case_with_dose();
    let (mut strict, mut doubted, mut judged, mut skipped, mut adopted) = (0, 0, 0, 0, 0);
    let (mut in_doubt, mut blurred, mut since) = (0, 0, 0);
    for _ in 0..2_000 {
        let case = strategy.new_tree(&mut runner).expect("a case").current();
        let c = run_realistic(&case).0.coverage;
        strict += c.ratio_i13_strict;
        doubted += c.ratio_i13_doubted;
        judged += c.i28_judged;
        skipped += c.i28_skipped;
        adopted += c.verdicts_adopted;
        in_doubt += c.i28_skipped_opened_in_doubt;
        blurred += c.i28_skipped_blurred;
        since += c.i28_skipped_doubt_since;
    }
    println!(
        "ratio I13 strict {strict}, doubted {doubted}; I28 judged {judged}, skipped {skipped} \
         (opened in doubt {in_doubt}, blurred {blurred}, doubt since {since}); verdicts {adopted}"
    );
    assert_eq!(
        in_doubt + blurred + since,
        skipped,
        "every skip has its reason"
    );
    assert!(
        strict >= FLOOR_RATIO_I13_STRICT,
        "{strict} ratio stops judged at one dose"
    );
    assert!(
        doubted * 20 <= strict,
        "{doubted} judged at two candidates, of {strict}"
    );
    assert!(judged >= FLOOR_I28_JUDGED, "{judged} sources judged");
    assert!(
        judged >= skipped,
        "{judged} sources judged, {skipped} skipped"
    );
    assert!(
        adopted >= FLOOR_VERDICTS,
        "{adopted} spends the core's verdict decided"
    );
}

// Floors for `dose_doubts_leave_the_checks_strict_773`, about half of what the
// 2,000 cases reach today, so a looser doubt fails it.
pub(crate) const FLOOR_RATIO_I13_STRICT: u32 = 130;

pub(crate) const FLOOR_I28_JUDGED: u32 = 640;

pub(crate) const FLOOR_VERDICTS: u32 = 140;

/// review-750's I28 at seed 61 (multi-fault, main e3d28b74), shrunk: two
/// dose weighs before the shell told the core the wall clock, lost states,
/// then a relaunch (`Attach`) and a group-head shot. The first capture's
/// unknown time set a made-up wall offset, so the relaunched core read the
/// second weigh as decades old and turned it typed: the shot said `typed`
/// for a dose the scale weighed. Fixed in the core (`note_wall_clock`).
#[test]
fn weighs_before_the_wall_clock_and_a_relaunch_keep_the_scale_source() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        idle_ignored: 0,
        two_tap_steam: false,
        unknown_pour: false,
        heating_ms: 1_000,
    };
    let mut world = World::new_with_ghc(params, 0.0, 5_000, false, false, Some(0));
    world.set_tare_latency(200);
    let step = |ms| Op::Advance { ms };
    let mut ops = vec![Op::DoseScaleConnect, Op::DoseWeigh { grams: 10.0 }];
    ops.extend((0..5).map(|_| step(100)));
    ops.push(Op::LoseStates(2));
    ops.extend([
        step(100),
        step(100),
        step(100),
        step(200),
        Op::DoseWeigh { grams: 18.0 },
    ]);
    ops.extend((0..5).map(|_| step(100)));
    ops.extend([
        step(900),
        Op::Attach,
        Op::Dial(Some(36.0)),
        Op::GroupHead(MachineState::Espresso),
    ]);
    ops.extend((0..7).map(|_| step(100)));
    ops.push(step(3_200));
    ops.extend((0..6).map(|_| step(100)));
    ops.extend([step(200), step(15_600), step(100), step(100), step(90_000)]);
    for op in &ops {
        world.apply(op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert_eq!(
        world.coverage.weighed_shots, 1,
        "the shot opened on the weigh"
    );
}

/// #1019, from the nightly's case by hand: a weigh, a dose typed over it, so
/// the first shot runs typed and leaves the reading unclaimed; mid-shot the
/// pan is emptied and the next dose, the same 19 g, goes on. It is held for
/// the next shot, which the kept first shot's cup end leaves on the weigh:
/// I28 judges it `scale`. The core used to drop it as noise against the
/// running cup's reading, which that cup then spent, and the next shot ran
/// on the profile's dose.
#[test]
fn a_mid_shot_weigh_matching_an_unclaimed_reading_is_the_next_shots_1019() {
    use MachineState::*;
    use Op::*;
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
        lane_timeout_ms: 5000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: vec![],
        ops: vec![
            DoseScaleConnect,
            DoseWeigh { grams: 19.0 },
            Advance { ms: 2_000 },
            SetDose(Some(19.0)),
            Advance { ms: 1_000 },
            GroupHead(Espresso),
            Advance { ms: 3_000 },
            DoseWeigh { grams: 0.0 },
            Advance { ms: 2_000 },
            DoseWeigh { grams: 19.0 },
            Advance { ms: 20_000 },
            UserStop,
            Advance { ms: 15_000 },
            GroupHead(Espresso),
            Advance { ms: 20_000 },
            UserStop,
            Advance { ms: 15_000 },
        ],
    };
    let world = run(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert_eq!(world.coverage.i28_judged, 2, "{:?}", world.coverage);
}
