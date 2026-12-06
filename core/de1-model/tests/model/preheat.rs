//! Loads, gaps and reconnects during preheat, and the preheat grid (X30, X31).

use super::*;

pub(crate) fn preheat_case(
    name: &str,
    auto_tare: bool,
    heating_ms: u64,
    at: &[(u64, Op)],
) -> World {
    let params = De1Params {
        heating_ms,
        ..De1Params::default()
    };
    let mut world = World::new(params, 50.0, 5_000, false, false);
    world.apply(&Op::SetAutoTare(auto_tare));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    let start = world.now_ms();
    for (when, op) in at {
        while world.now_ms() < start + when {
            world.apply(&Op::Advance { ms: 100 });
        }
        world.apply(op);
    }
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "{name}: a stop");
    }
    world.apply(&Op::Advance { ms: 5_000 });
    assert_eq!(world.coverage.unseen_loads, 0, "{name}: judged by I13");
    assert!(
        world.violations.is_empty(),
        "{name}: {:?}",
        world.violations
    );
    world
}

/// #389: a load set down during preheat, after the tare, too late for the
/// late-cup re-tare (the reading hasn't settled, or it's inside the hold-off)
/// and too light for the untared-cup guard. The step detector watches the
/// session from the tare onward, so the load settles and moves the zero, and
/// the shot stops at a true 36 g. The sim's preheat is 1.5 s, the tare lands
/// at about 0.6 s, and its hold-off runs to about 1.4 s, so this sweeps every
/// path: a load inside the hold-off, one the re-tare catches, one landing at
/// first flow, and the untared-cup guard's 60 g, with auto-tare on and off.
/// One still settling at first flow makes the shot blind (#753 step 2).
/// A long preheat lets the late-cup re-tare fire over a settle in flight or a
/// virtual zero already latched: the tare outranks it. With preheat
/// unwatched, the loads from 6 g to 40 g stop early, past I13's 6 g.
#[test]
fn a_load_set_down_in_preheat_moves_the_zero() {
    let times = [
        (1_000, &[700, 900, 1_100, 1_300, 1_400, 1_500][..]),
        (6_000, &[2_000, 5_000, 6_100, 6_400][..]),
    ];
    for auto_tare in [true, false] {
        for grams in [4.5, 5.0, 6.0, 20.0, 40.0, 60.0] {
            for (heating_ms, ats) in times {
                for &at in ats {
                    let name = format!(
                        "{grams} g at {at} ms of {heating_ms} ms heating, auto-tare {auto_tare}"
                    );
                    let world = preheat_case(
                        &name,
                        auto_tare,
                        heating_ms,
                        &[(at, Op::Scale(ScaleMode::StepUp { grams }))],
                    );
                    // A load whose settle is still in flight at first flow
                    // makes the shot blind (#753 step 2): late, never early.
                    near_target_or_blind(&world, &name);
                }
            }
        }
    }
}

/// A hand on the cup for 3 s of a long preheat, moving, then lifted before
/// flow. Before flow there's no coffee to lose, so the settle doesn't
/// give up after 2 s: the hand lifts, the reading settles back at the empty
/// cup, and the zero stays (rule (b)). Giving up at 2 s from the step would
/// refuse the weight stop for a harmless hand.
#[test]
fn a_hand_in_preheat_keeps_the_weight_stop() {
    let mut ops = Vec::new();
    for i in 0..30u64 {
        let grams = if i % 2 == 0 { 8.0 } else { 14.0 };
        ops.push((1_000 + 100 * i, Op::Scale(ScaleMode::StepUp { grams })));
    }
    ops.push((4_000, Op::Scale(ScaleMode::Healthy)));
    let world = preheat_case("a hand", true, 6_000, &ops);
    assert_eq!(world.coverage.weight_stops, 1, "on weight");
    let cup = world.true_cup_g();
    assert!((33.0..40.0).contains(&cup), "stopped at a true {cup} g");
}

/// A gap in preheat is judged: nothing pours before flow, so the step band is
/// 3 g however long the gap, and the first reading back is judged too (in a
/// flowing session it's the returning check's). Auto-tare is off, so no
/// late-cup re-tare steps in. A spoon that lands while the scale is silent,
/// back on a reading 1.2 s later (a return) or 0.5 s later (not one), moves
/// the zero; with the flow's 12 g/s allowance, the band would take both as
/// coffee and stop the shot 7 to 10 g early. A sim re-zero during a gap,
/// after a 20 g load had moved the zero: the scale comes back reading 0 with
/// the load gone, and the zero moves back; taken as it reads, the shot would
/// run 20 g over.
#[test]
fn a_gap_in_preheat_is_judged() {
    let cases = [
        (
            "a spoon back on a return",
            1_000,
            vec![
                (200, Op::Scale(ScaleMode::Stall)),
                (1_300, Op::Scale(ScaleMode::StepUp { grams: 10.0 })),
            ],
        ),
        (
            "a spoon back inside the stale window",
            1_000,
            vec![
                (900, Op::Scale(ScaleMode::Stall)),
                (1_300, Op::Scale(ScaleMode::StepUp { grams: 7.0 })),
            ],
        ),
        (
            "a re-zero in a gap",
            6_000,
            vec![
                (700, Op::Scale(ScaleMode::StepUp { grams: 20.0 })),
                (3_000, Op::Scale(ScaleMode::GapRezero { ms: 1_500 })),
            ],
        ),
    ];
    for (name, heating_ms, ops) in cases {
        let world = preheat_case(name, false, heating_ms, &ops);
        // A gap across first flow (the first case's) is blind (#753 step 2).
        near_target_or_blind(&world, name);
    }
}

/// §3.5's known limit, from the model: a hand on the cup when the tare lands
/// is zeroed in; it lifts in preheat, and the step detector moves the zero
/// back by 6 g. Then, before the gate, the scale goes silent and comes back
/// re-zeroed. `Tared` has no returning check, so the core keeps the virtual
/// zero, which no longer applies, and the shot stops 6 g early. The oracle
/// skips I13 for exactly that: a re-zero during a gap before the gate, with
/// the load moved since the old zero.
#[test]
fn a_rezero_in_a_gap_before_the_gate_is_the_known_limit() {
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
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Scale(ScaleMode::Bump {
        grams: 6.0,
        ms: 1_400,
    }));
    world.apply(&Op::Advance { ms: 2_500 });
    world.apply(&Op::Scale(ScaleMode::GapRezero { ms: 1_000 }));
    world.apply(&Op::Advance { ms: 90_000 });
    assert_eq!(world.coverage.unseen_loads, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// A scale that stalls across first flow and comes back in its first 3 s with
/// a 60 g cup on it: the stall makes the shot blind (#753 step 2), so the cup
/// can't be read as coffee and the backstop ends it. (Before step 2 the
/// untared-cup guard latched a virtual zero and the shot stopped at 36 g; the
/// guard keeps that part for a cup set down on a live scale.)
#[test]
fn a_heavy_cup_on_a_scale_back_in_early_flow_is_blind() {
    let mut world = World::new(De1Params::default(), 50.0, 5_000, false, false);
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::Scale(ScaleMode::Stall));
    world.apply(&Op::Advance { ms: 1_600 });
    world.apply(&Op::Scale(ScaleMode::StepUp { grams: 60.0 }));
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a stop");
    }
    ended_on_the_backstop(&world, "a 60 g cup");
}

/// One preheat shape for [`preheat_grid`]: a 6 s preheat, then a 36 g shot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PreheatShape {
    /// The scale's pace: (`every_ms`, `burst_ms`).
    pub(crate) pace: (u64, u64),
    pub(crate) auto_tare: bool,
    /// What happens to the scale in preheat, at `at_ms` after the start.
    pub(crate) event: PreheatEvent,
    pub(crate) at_ms: u64,
    /// The tare's latency, ms, and whether the next tare is lost.
    pub(crate) tare: (u64, bool),
    /// A real scale's imperfect zero: a tare landing 0.05–0.3 g over the
    /// load, and ±0.1 g of noise at rest (X31).
    pub(crate) noisy: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PreheatEvent {
    /// A load of so many grams, on for so long (`None` for good, past first
    /// flow included).
    Load(f32, Option<u64>),
    /// The scale disconnects and reconnects.
    Reconnect,
    /// The scale stalls for 1.5 s.
    Stall,
}

/// The world after `shape`'s shot.
pub(crate) fn run_preheat(shape: PreheatShape, seed: u64) -> World {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        idle_ignored: 0,
        two_tap_steam: false,
        unknown_pour: false,
        heating_ms: 6_000,
    };
    let mut world = World::new(params, 0.0, 5_000, false, false);
    world.set_tare_latency(shape.tare.0);
    world.set_scale_pace(
        ScalePace {
            every_ms: shape.pace.0,
            burst_ms: shape.pace.1,
            jitter_ms: 0,
        },
        seed,
    );
    if shape.noisy {
        world.set_scale_noise((0.05, 0.3), 0.1, seed);
    }
    world.apply(&Op::SetAutoTare(shape.auto_tare));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    if shape.tare.1 {
        // After the shot-start tare: it's the re-tare that's lost.
        world.apply(&Op::Advance { ms: 1_000 });
        world.apply(&Op::LoseTare);
        world.apply(&Op::Advance {
            ms: shape.at_ms.saturating_sub(1_000),
        });
    } else {
        world.apply(&Op::Advance { ms: shape.at_ms });
    }
    match shape.event {
        PreheatEvent::Load(grams, ms) => world.apply(&Op::Load { grams, ms }),
        PreheatEvent::Reconnect => {
            world.apply(&Op::ScaleDisconnect);
            world.apply(&Op::Advance { ms: 500 });
            world.apply(&Op::ScaleConnect);
        }
        PreheatEvent::Stall => {
            world.apply(&Op::Scale(ScaleMode::Stall));
            world.apply(&Op::Advance { ms: 1_500 });
            world.apply(&Op::Scale(ScaleMode::Healthy));
        }
    }
    world.apply(&Op::Advance { ms: 90_000 });
    world
}

/// Every preheat shape: loads of 1 to 30 g and touches of 0.3 to 3 s, set
/// down 0.2 to 5 s into a 6 s preheat, lifted before flow, after it or never;
/// reconnects and stalls; at 10, 5 and 2 Hz and burst; auto-tare on and off;
/// a re-tare on time, 1.5 or 3 s late, or lost; an exact or a noisy scale.
pub(crate) fn preheat_grid(stride: usize) -> Vec<PreheatShape> {
    let mut events = vec![PreheatEvent::Reconnect, PreheatEvent::Stall];
    for grams in [1.0, 3.0, 6.0, 12.0, 30.0] {
        for ms in [Some(300), Some(1_000), Some(3_000), Some(9_000), None] {
            events.push(PreheatEvent::Load(grams, ms));
        }
    }
    let mut shapes = Vec::new();
    for pace in [(100, 0), (200, 0), (500, 0), (100, 500)] {
        for auto_tare in [true, false] {
            for &event in &events {
                for at_ms in [200, 1_500, 3_500, 5_000] {
                    for tare in [(200, false), (1_500, false), (3_000, false), (200, true)] {
                        for noisy in [false, true] {
                            shapes.push(PreheatShape {
                                pace,
                                auto_tare,
                                event,
                                at_ms,
                                tare,
                                noisy,
                            });
                        }
                    }
                }
            }
        }
    }
    shapes.into_iter().step_by(stride).collect()
}

/// X30/X31: no preheat shape stops a shot early (I13), on either auto-tare
/// path. Every eleventh shape of the grid; `report_preheat_grid` runs all.
#[test]
fn no_preheat_shape_stops_early() {
    let early: Vec<String> = preheat_grid(11)
        .into_iter()
        .enumerate()
        .flat_map(|(i, shape)| {
            run_preheat(shape, i as u64)
                .violations
                .into_iter()
                .filter(|v| v.invariant == Invariant::NoEarlyStop)
                .map(move |v| format!("{shape:?}: {v}"))
        })
        .take(5)
        .collect();
    assert!(early.is_empty(), "{early:#?}");
}

/// A tare not seen landing before the gate leaves the zero unknown, whether
/// or not one was known before it: weight waits for a landing, late, never
/// early. From the preheat grid, all with a tare landing 3 s after it's sent:
/// a 3 g load at 5 Hz (early on main too: the scale's zero, not the load, was
/// the problem), and two loads set down while a re-tare at the landing band's
/// edge was in flight on a noisy scale (early with X31's 0.3 g until this).
#[test]
fn a_tare_not_seen_landing_never_lets_a_load_count_as_coffee() {
    let slow = |pace, event, at_ms, noisy| PreheatShape {
        pace,
        auto_tare: true,
        event,
        at_ms,
        tare: (3_000, false),
        noisy,
    };
    for shape in [
        slow((200, 0), PreheatEvent::Load(3.0, None), 1_500, false),
        slow((100, 0), PreheatEvent::Load(12.0, Some(3_000)), 5_000, true),
        slow((100, 500), PreheatEvent::Load(6.0, None), 5_000, true),
    ] {
        for seed in 0..20 {
            let world = run_preheat(shape, seed);
            let early: Vec<_> = world
                .violations
                .iter()
                .filter(|v| v.invariant == Invariant::NoEarlyStop)
                .collect();
            assert!(early.is_empty(), "{shape:?}, seed {seed}: {early:?}");
        }
    }
}

/// review-750's #802 grid shape: a slow scale (tares land 2.5 s after they're
/// sent) reading 1.5 g in preheat re-tares every 1.6 s at 0.3 g (at 1.5, 3.1
/// and 4.7 s), and a 4.4 s stall begins with the last one's wait open, a load
/// set down in it. The wait ends only on a reading: kept open through the
/// stall, it hid the gap, and the stall's return, coffee and the load, landed
/// as the tare, a weight stop at a true 28.0 g of 36. The wait now hides a
/// gap only for as long as it can last, so the shot is blind: late, never
/// early.
#[test]
fn a_stall_over_an_open_tare_wait_is_still_a_gap() {
    for stall_from in [5_000, 5_500] {
        for grams in [7.0, 9.5, 12.0] {
            let mut world = World::new_with_ghc(
                De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 6_000,
                },
                0.0,
                5_000,
                false,
                false,
                Some(0),
            );
            world.set_tare_latency(2_500);
            world.set_untared_cup(1.5);
            for op in [
                Op::Advance { ms: 100 },
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: stall_from },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: 2_200 },
                Op::Load { grams, ms: None },
                Op::Advance { ms: 2_200 },
                Op::Scale(ScaleMode::Healthy),
                Op::Advance { ms: 60_000 },
            ] {
                world.apply(&op);
            }
            assert!(
                world.violations.is_empty(),
                "{stall_from} ms, {grams} g: {:?}",
                world.violations
            );
            assert!(
                world.stops.first().is_some_and(|(_, g)| *g >= 36.0),
                "{stall_from} ms, {grams} g: {:?}",
                world.stops
            );
        }
    }
}

/// The whole preheat grid: early stops (none expected), and the tares each
/// shot sent, by auto-tare and scale (X31's measurement). Run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a report, not a gate"]
fn report_preheat_grid() {
    use std::collections::BTreeMap;
    let mut tares: BTreeMap<(bool, bool), BTreeMap<u32, u32>> = BTreeMap::new();
    let mut early = Vec::new();
    let mut late = 0u32;
    let shapes = preheat_grid(1);
    for (i, shape) in shapes.iter().enumerate() {
        let world = run_preheat(*shape, i as u64);
        early.extend(
            world
                .violations
                .iter()
                .filter(|v| v.invariant == Invariant::NoEarlyStop)
                .map(|v| format!("{shape:?}: {v}")),
        );
        late += u32::from(world.stops.first().is_some_and(|(_, g)| *g > 42.0));
        *tares
            .entry((shape.auto_tare, shape.noisy))
            .or_default()
            .entry(world.coverage.tares)
            .or_default() += 1;
    }
    println!(
        "{} shapes; early: {}; stopped past 42 g: {late}",
        shapes.len(),
        early.len()
    );
    for e in early.iter().take(40) {
        println!("  EARLY {e}");
    }
    for ((auto_tare, noisy), counts) in &tares {
        println!("auto-tare {auto_tare}, noisy {noisy}: tares per shot {counts:?}");
    }
}
