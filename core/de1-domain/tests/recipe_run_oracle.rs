//! The hand-step engine's proof (recipes-unified §3.1, Arch 3): `RecipeRun`
//! on a migrated recipe gives the same events, cues, stage marks and series
//! as `BrewSessionMonitor`, the engine the first guided brew ran on, does on
//! the original, for generated recipes and event traces, and for each of the
//! monitor's own scenarios. Only this test has the monitor now.

#[path = "recipe_run_oracle/monitor.rs"]
mod monitor;

use std::time::Duration;

use de1_domain::{
    BrewCue, BrewRecipe, BrewStep, BrewStepKind, DeviceRole, MigrateCtx, RecipeRun, RunAction,
    RunActionKind, RunArm, RunEvent, RunNow, RunReading, StepAdvance, migrate_recipe,
};

use monitor::{BrewSessionEvent, BrewSessionMonitor};

/// A seeded SplitMix64: the same cases on every run (cargo-deny bans
/// proptest here).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn grams(&mut self, max: u64) -> f32 {
        // Tenths of a gram, so targets and weights meet exactly sometimes.
        f32::from(u16::try_from(self.below(max * 10)).unwrap()) / 10.0
    }
}

const CASES: u64 = 3_000;

/// What a trace does, in the monitor's terms.
#[derive(Debug, Clone, Copy)]
enum Op {
    Start,
    Pause,
    Resume,
    /// The monitor's `skip`: a Next on the current hand step.
    Skip,
    /// The monitor's `finish`: End.
    Finish,
    Weight(f32, Option<f32>),
    Tick,
    /// A tick at the time the run asks for one (`next_wake_ms`), as the
    /// shells tick on `WakeAt`: boundaries hit exactly.
    TickAtWake,
}

/// One event both sides speak.
#[derive(Debug, Clone, PartialEq)]
enum Ev {
    Started,
    Step(usize),
    Cue(BrewCue, usize),
    Closed {
        duration_ms: u64,
        final_weight_g: Option<f32>,
        series: de1_domain::BrewSeries,
    },
}

fn from_monitor(evs: Vec<BrewSessionEvent>) -> Vec<Ev> {
    evs.into_iter()
        .map(|e| match e {
            BrewSessionEvent::Started => Ev::Started,
            BrewSessionEvent::StepChanged { step_index } => Ev::Step(step_index),
            BrewSessionEvent::Cue { cue, step_index } => Ev::Cue(cue, step_index),
            BrewSessionEvent::Completed(s) => Ev::Closed {
                duration_ms: s.duration_ms,
                final_weight_g: s.final_weight_g,
                series: s.series,
            },
        })
        .collect()
}

fn from_run(evs: Vec<RunEvent>) -> Vec<Ev> {
    evs.into_iter()
        .filter_map(|e| match e {
            RunEvent::Started => Some(Ev::Started),
            RunEvent::StepChanged { index, .. } => Some(Ev::Step(index)),
            RunEvent::Cue { cue, index, .. } => Some(Ev::Cue(cue, index)),
            RunEvent::Closed(c) => Some(Ev::Closed {
                duration_ms: c.duration_ms,
                final_weight_g: c.final_weight_g,
                series: c.series,
            }),
            // The monitor has no sample event, no refusal (it ignores the
            // call) and no cup.
            RunEvent::Sample(_) | RunEvent::Refused { .. } | RunEvent::CupEnded => None,
            e @ (RunEvent::FlowCounted { .. } | RunEvent::Detached { .. } | RunEvent::Parked) => {
                panic!("no machine flow in a hand brew: {e:?}")
            }
        })
        .collect()
}

/// The monitor and the run, side by side.
struct Pair {
    monitor: BrewSessionMonitor,
    run: RecipeRun,
    closed: bool,
}

impl Pair {
    fn new(recipe: &BrewRecipe, start_on_pour: bool, lag_ms: u64) -> Self {
        let doc = migrate_recipe(
            &serde_json::to_value(recipe).unwrap(),
            MigrateCtx::default(),
        )
        .expect("migrates");
        let arm = RunArm {
            start_on_pour,
            sensor_lag_ms: lag_ms,
            ..RunArm::default()
        };
        Self {
            monitor: BrewSessionMonitor::new(
                recipe.clone(),
                start_on_pour,
                Duration::from_millis(lag_ms),
            ),
            run: RecipeRun::arm(doc, arm, "run:test".into(), now(0)),
            closed: false,
        }
    }

    fn action(&mut self, kind: RunActionKind, at: u64) -> Vec<RunEvent> {
        let step_id = self
            .run
            .current_index()
            .map(|i| self.run.doc().steps[i].id.clone());
        let a = RunAction {
            run_id: self.run.run_id().to_owned(),
            step_id,
            action: kind,
        };
        self.run.action(&a, now(at))
    }

    /// Apply `op` at `at` ms to both, and return what each said.
    fn apply(&mut self, op: Op, at: u64) -> (Vec<Ev>, Vec<Ev>) {
        let t = Duration::from_millis(at);
        let (m, r) = match op {
            Op::Start => (self.monitor.start(t), self.action(RunActionKind::Start, at)),
            Op::Pause => {
                self.monitor.pause(t);
                (Vec::new(), self.action(RunActionKind::Pause, at))
            }
            Op::Resume => {
                self.monitor.resume(t);
                (Vec::new(), self.action(RunActionKind::Resume, at))
            }
            Op::Skip => (self.monitor.skip(t), self.action(RunActionKind::Next, at)),
            Op::Finish => (self.monitor.finish(t), self.action(RunActionKind::End, at)),
            Op::Weight(w, f) => (
                self.monitor.on_weight(t, w, f),
                self.run.reading(
                    &RunReading {
                        role: DeviceRole::CupScale,
                        weight_g: w,
                        flow_g_s: f,
                    },
                    now(at),
                ),
            ),
            Op::Tick | Op::TickAtWake => (self.monitor.on_tick(t), self.run.tick(now(at))),
        };
        let (m, r) = (from_monitor(m), from_run(r));
        if r.iter().any(|e| matches!(e, Ev::Closed { .. })) {
            self.closed = true;
        }
        (m, r)
    }

    /// Apply `op` and assert both said the same; return it.
    fn same(&mut self, op: Op, at: u64) -> Vec<Ev> {
        let (m, r) = self.apply(op, at);
        assert_eq!(r, m, "{op:?} at {at} ms");
        m
    }
}

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: 1_790_000_000_000 + ms,
    }
}

fn recipe() -> BrewRecipe {
    BrewRecipe {
        id: "recipe:v60".into(),
        name: "Morning V60".into(),
        method: "pourover".into(),
        dose_g: 15.0,
        water_g: 250.0,
        temp_c: Some(94.0),
        steps: vec![
            BrewStep {
                kind: BrewStepKind::Bloom,
                target_water_g: Some(45.0),
                duration_s: Some(45),
                ..BrewStep::default()
            },
            BrewStep {
                kind: BrewStepKind::Pour,
                target_water_g: Some(250.0),
                ..BrewStep::default()
            },
            BrewStep {
                kind: BrewStepKind::Wait,
                duration_s: Some(30),
                ..BrewStep::default()
            },
            BrewStep {
                kind: BrewStepKind::Drawdown,
                advance: StepAdvance::Manual,
                ..BrewStep::default()
            },
        ],
        notes: None,
        favourite: false,
        created_at: 0,
        updated_at: 0,
        deleted_at: None,
        credit: None,
        source_url: None,
    }
}

fn random_recipe(r: &mut Rng) -> BrewRecipe {
    const KINDS: [BrewStepKind; 8] = [
        BrewStepKind::Bloom,
        BrewStepKind::Pour,
        BrewStepKind::Wait,
        BrewStepKind::Steep,
        BrewStepKind::Stir,
        BrewStepKind::Press,
        BrewStepKind::Drawdown,
        BrewStepKind::Other,
    ];
    let n = r.below(6);
    let mut total = 0.0_f32;
    let steps = (0..n)
        .map(|_| {
            let kind = KINDS[usize::try_from(r.below(8)).unwrap()];
            let target = r.chance(50).then(|| {
                total += 1.0 + r.grams(80);
                total
            });
            let duration = r.chance(50).then(|| 1 + r.below(90));
            BrewStep {
                kind,
                target_water_g: target,
                duration_s: duration,
                advance: if r.chance(30) {
                    StepAdvance::Manual
                } else {
                    StepAdvance::Auto
                },
                ..BrewStep::default()
            }
        })
        .collect();
    BrewRecipe {
        id: format!("recipe:r{}", r.below(1000)),
        name: "Generated".into(),
        method: "pourover".into(),
        dose_g: 15.0,
        water_g: 1.0 + r.grams(400),
        temp_c: None,
        steps,
        notes: None,
        favourite: false,
        created_at: 0,
        updated_at: 0,
        deleted_at: None,
        credit: None,
        source_url: None,
    }
}

/// A trace that keeps under the 20-minute timeout the monitor doesn't have.
fn random_trace(r: &mut Rng) -> Vec<(Op, u64)> {
    let mut at = 0;
    let mut weight = 0.0_f32;
    (0..r.below(160))
        .map(|_| {
            at += r.below(4_000);
            let op = match r.below(100) {
                0..=4 => Op::Start,
                5..=6 => Op::Pause,
                7..=8 => Op::Resume,
                9..=13 => Op::Skip,
                14 => Op::Finish,
                15..=59 => {
                    weight = (weight + r.grams(12) - if r.chance(10) { 5.0 } else { 0.0 }).max(0.0);
                    let flow = r.chance(70).then(|| r.grams(8));
                    Op::Weight(weight, flow)
                }
                60..=79 => Op::TickAtWake,
                _ => Op::Tick,
            };
            (op, at)
        })
        .collect()
}

#[test]
fn the_engine_matches_the_monitor_on_generated_recipes_and_traces() {
    for seed in 0..CASES {
        let mut r = Rng(seed ^ 0x0ac1e);
        let recipe = random_recipe(&mut r);
        // The monitor starts on the first weight whatever comes first; the
        // engine only where that is a pour.
        let pours = recipe
            .steps
            .first()
            .is_some_and(|s| matches!(s.kind, BrewStepKind::Bloom | BrewStepKind::Pour));
        let start_on_pour = r.chance(40) && pours;
        let lag = r.below(800);
        let trace = random_trace(&mut r);
        let mut pair = Pair::new(&recipe, start_on_pour, lag);
        // Time only moves forward, past any wake tick taken early.
        let mut clock = 0;
        for (op, at) in trace {
            let (op, at) = match op {
                Op::TickAtWake => match pair.run.next_wake_ms() {
                    // Not the 20-minute timeout: the monitor has none.
                    Some(wake) if wake >= clock && wake < clock + 600_000 => (Op::Tick, wake),
                    _ => (Op::Tick, at.max(clock)),
                },
                op => (op, at.max(clock)),
            };
            clock = at;
            let (m, ev) = pair.apply(op, at);
            assert_eq!(
                ev, m,
                "seed {seed}: {op:?} at {at} ms\n  recipe {recipe:?}\n  start on pour {start_on_pour}, lag {lag}"
            );
            if pair.closed {
                break;
            }
        }
    }
}

// ── The monitor's scenarios, run on both ──

fn lag() -> u64 {
    380
}

#[test]
fn manual_start_stamps_step_zero() {
    let mut p = Pair::new(&recipe(), false, lag());
    assert_eq!(p.same(Op::Start, 1_000), [Ev::Started, Ev::Step(0)]);
    assert_eq!(p.run.elapsed_ms(3_500), 2_500);
    assert!(p.same(Op::Start, 4_000).is_empty());
}

#[test]
fn start_on_pour_needs_two_sustained_readings() {
    let mut p = Pair::new(&recipe(), true, lag());
    assert!(p.same(Op::Weight(5.0, None), 100).is_empty());
    assert!(p.same(Op::Weight(0.1, None), 200).is_empty());
    assert!(p.same(Op::Weight(2.5, Some(1.0)), 300).is_empty());
    assert!(
        p.same(Op::Weight(4.0, Some(2.0)), 400)
            .contains(&Ev::Started)
    );
    assert_eq!(p.run.elapsed_ms(1_400), 1_000);
}

#[test]
fn bloom_boundary_cue_fires_at_target_but_advance_waits_for_the_countdown() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    assert_eq!(
        p.same(Op::Weight(42.5, Some(4.0)), 5_000),
        [Ev::Cue(BrewCue::Approach, 0)]
    );
    assert_eq!(
        p.same(Op::Weight(45.5, Some(4.0)), 9_000),
        [Ev::Cue(BrewCue::Boundary, 0)]
    );
    assert!(p.same(Op::Tick, 30_000).is_empty());
    assert_eq!(p.same(Op::Tick, 45_100), [Ev::Step(1)]);
}

#[test]
fn pure_pour_step_auto_advances_at_target() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Weight(46.0, Some(4.0)), 9_000);
    p.same(Op::Tick, 45_100);
    assert_eq!(
        p.same(Op::Weight(245.0, Some(4.5)), 80_000),
        [Ev::Cue(BrewCue::Approach, 1)]
    );
    assert_eq!(p.same(Op::Weight(250.2, Some(4.0)), 83_000), [Ev::Step(2)]);
}

#[test]
fn timed_wait_cues_approach_then_advances() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Weight(46.0, Some(4.0)), 9_000);
    p.same(Op::Tick, 45_100);
    p.same(Op::Weight(250.2, Some(4.0)), 83_000);
    assert!(p.same(Op::Tick, 100_000).is_empty());
    assert_eq!(p.same(Op::Tick, 110_500), [Ev::Cue(BrewCue::Approach, 2)]);
    assert_eq!(p.same(Op::Tick, 113_200), [Ev::Step(3)]);
}

#[test]
fn open_drawdown_holds_until_skip_and_skip_on_last_step_completes() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Weight(46.0, Some(4.0)), 9_000);
    p.same(Op::Tick, 45_100);
    p.same(Op::Weight(250.2, Some(4.0)), 83_000);
    p.same(Op::Tick, 113_200);
    assert!(p.same(Op::Tick, 150_000).is_empty());
    p.same(Op::Weight(251.0, None), 160_000);
    let ev = p.same(Op::Skip, 185_000);
    let [
        Ev::Closed {
            duration_ms,
            final_weight_g,
            series,
        },
    ] = ev.as_slice()
    else {
        panic!("expected the close, got {ev:?}");
    };
    assert_eq!(*duration_ms, 185_000);
    assert_eq!(*final_weight_g, Some(251.0));
    assert_eq!(series.stage_marks.len(), 4);
    assert_eq!(series.stage_marks[3].elapsed_ms, 113_200);
}

#[test]
fn stage_marks_snapshot_each_steps_planned_target() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Weight(46.0, Some(4.0)), 9_000);
    p.same(Op::Tick, 45_100);
    p.same(Op::Weight(250.2, Some(4.0)), 83_000);
    p.same(Op::Tick, 113_200);
    let ev = p.same(Op::Skip, 185_000);
    let [Ev::Closed { series, .. }] = ev.as_slice() else {
        panic!("expected the close");
    };
    let targets: Vec<_> = series
        .stage_marks
        .iter()
        .map(|m| m.target_water_g)
        .collect();
    assert_eq!(targets, [Some(45.0), Some(250.0), None, None]);
}

#[test]
fn a_skip_records_the_skipped_to_steps_target() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Skip, 5_000);
    let ev = p.same(Op::Finish, 6_000);
    let [Ev::Closed { series, .. }] = ev.as_slice() else {
        panic!("expected the close");
    };
    assert_eq!(series.stage_marks.len(), 2);
    assert_eq!(series.stage_marks[1].elapsed_ms, 5_000);
    assert_eq!(series.stage_marks[1].step_index, 1);
    assert_eq!(series.stage_marks[1].target_water_g, Some(250.0));
}

#[test]
fn an_implicit_single_step_marks_the_recipe_water_target() {
    let mut r = recipe();
    r.steps.clear();
    let mut p = Pair::new(&r, false, lag());
    p.same(Op::Start, 0);
    let ev = p.same(Op::Finish, 1_000);
    let [Ev::Closed { series, .. }] = ev.as_slice() else {
        panic!("expected the close");
    };
    assert_eq!(series.stage_marks[0].target_water_g, Some(250.0));
}

#[test]
fn pause_freezes_the_clock_and_recording() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Weight(10.0, Some(2.0)), 1_000);
    p.same(Op::Pause, 2_000);
    assert_eq!(p.run.elapsed_ms(9_000), 2_000);
    p.same(Op::Weight(20.0, Some(2.0)), 5_000);
    p.same(Op::Resume, 10_000);
    assert_eq!(p.run.elapsed_ms(11_000), 3_000);
    let ev = p.same(Op::Finish, 12_000);
    let [
        Ev::Closed {
            duration_ms,
            final_weight_g,
            series,
        },
    ] = ev.as_slice()
    else {
        panic!("expected the close");
    };
    assert_eq!(*duration_ms, 4_000);
    assert_eq!(series.samples.len(), 1, "paused weight not recorded");
    assert_eq!(*final_weight_g, Some(20.0));
}

#[test]
fn manual_hold_timed_step_cues_boundary_once_then_waits() {
    let mut r = recipe();
    r.steps[2].advance = StepAdvance::Manual;
    let mut p = Pair::new(&r, false, lag());
    p.same(Op::Start, 0);
    p.same(Op::Weight(46.0, Some(4.0)), 9_000);
    p.same(Op::Tick, 45_100);
    p.same(Op::Weight(250.2, Some(4.0)), 83_000);
    p.same(Op::Tick, 110_500);
    assert_eq!(p.same(Op::Tick, 113_500), [Ev::Cue(BrewCue::Boundary, 2)]);
    assert!(p.same(Op::Tick, 120_000).is_empty());
    assert_eq!(p.same(Op::Skip, 125_000), [Ev::Step(3)]);
}

#[test]
fn an_expected_drawdown_never_advances_or_cues_on_time() {
    let mut r = recipe();
    r.steps[3].duration_s = Some(60);
    let mut p = Pair::new(&r, false, 0);
    p.same(Op::Start, 0);
    p.same(Op::Weight(45.0, None), 1_000);
    p.same(Op::Tick, 45_000);
    p.same(Op::Weight(250.0, None), 50_000);
    p.same(Op::Tick, 80_000);
    for t in (80_250..=400_000).step_by(250) {
        assert!(p.same(Op::Tick, t).is_empty(), "event at {t} ms");
    }
    let ev = p.same(Op::Skip, 400_000);
    assert!(matches!(ev.as_slice(), [Ev::Closed { .. }]));
}

#[test]
fn sample_recording_is_rate_limited_and_capped() {
    let mut p = Pair::new(&recipe(), false, lag());
    p.same(Op::Start, 0);
    for i in 0..20u64 {
        p.same(
            Op::Weight(f32::from(u8::try_from(i).unwrap()), Some(1.0)),
            i * 100,
        );
    }
    let ev = p.same(Op::Finish, 2_000);
    let [Ev::Closed { series, .. }] = ev.as_slice() else {
        panic!("expected the close");
    };
    assert!((9..=11).contains(&series.samples.len()));
}

#[test]
fn a_stepless_recipe_runs_as_one_open_pour_to_the_water_target() {
    let mut r = recipe();
    r.steps.clear();
    let mut p = Pair::new(&r, false, lag());
    p.same(Op::Start, 0);
    let ev = p.same(Op::Weight(250.5, Some(4.0)), 60_000);
    let Some(Ev::Closed { duration_ms, .. }) = ev.last() else {
        panic!("expected the close, got {ev:?}");
    };
    assert_eq!(*duration_ms, 60_000);
}

#[test]
fn scale_less_session_advances_on_time_and_taps_only() {
    let mut p = Pair::new(&recipe(), false, 0);
    p.same(Op::Start, 0);
    assert_eq!(p.same(Op::Tick, 45_100), [Ev::Step(1)]);
    assert!(p.same(Op::Tick, 90_000).is_empty());
    assert_eq!(p.same(Op::Skip, 95_000), [Ev::Step(2)]);
}
