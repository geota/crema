//! `RecipeRun` beyond the hand-step oracle (recipes-unified §3.1–§3.13): this
//! cup's targets, compare-and-set actions, Back and Redo, the timeout, Done
//! and the next cup, End, holds, the clocks and the record; and M8, the cup
//! ending only when the run closes.

use de1_domain::{
    ARMED_SCREEN_HOLD_MS, BrewCue, ClockCounts, CupDoseFrom, DONE_FADE_MS, DeviceRole, PartDetail,
    PartStatus, RUN_TIMEOUT_MS, RecipeDoc, RecipeRun, ResolveCup, RunAction, RunActionKind, RunArm,
    RunEvent, RunNow, RunPart, RunPhase, RunReading, RunStatus, StepStatus,
};
use serde_json::{Value, json};

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: 1_790_000_000_000 + ms,
    }
}

fn doc(steps: Value, brew: Value) -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "drinker": "Sam", "steps": steps, "brew": brew
    }))
    .unwrap()
}

fn v60() -> RecipeDoc {
    doc(
        json!([
            {"id": "s_bloom001", "kind": "bloom", "target": {"mode": "total", "g": 30, "on": "cupScale"}, "durationS": 45},
            {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 250, "on": "cupScale"}},
            {"id": "s_drawdn01", "kind": "drawdown", "advance": "manual"}
        ]),
        json!({"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 16.67}}),
    )
}

fn americano() -> RecipeDoc {
    doc(
        json!([
            {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Adaptive"},
             "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}},
            {"id": "s_flush001", "group": "machine", "kind": "flush"},
            {"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 120}}
        ]),
        Value::Null,
    )
}

fn armed(d: RecipeDoc, arm: RunArm) -> RecipeRun {
    RecipeRun::arm(d, arm, "run:1".into(), now(0))
}

fn act(run: &mut RecipeRun, kind: RunActionKind, at: u64) -> Vec<RunEvent> {
    let step_id = run.current_index().map(|i| run.doc().steps[i].id.clone());
    act_on(run, kind, step_id, at)
}

fn act_on(
    run: &mut RecipeRun,
    kind: RunActionKind,
    step_id: Option<String>,
    at: u64,
) -> Vec<RunEvent> {
    let a = RunAction {
        run_id: run.run_id().to_owned(),
        step_id,
        action: kind,
    };
    run.action(&a, now(at))
}

fn weigh(run: &mut RecipeRun, role: DeviceRole, g: f32, at: u64) -> Vec<RunEvent> {
    run.reading(
        &RunReading {
            role,
            weight_g: g,
            flow_g_s: None,
        },
        now(at),
    )
}

fn current(run: &RecipeRun) -> Option<String> {
    run.view(now(0)).current
}

fn refused(evs: &[RunEvent]) -> Option<&str> {
    match evs {
        [RunEvent::Refused { message }] => Some(message),
        _ => None,
    }
}

fn closed(evs: &[RunEvent]) -> Option<&de1_domain::RunClosed> {
    evs.iter().find_map(|e| match e {
        RunEvent::Closed(c) => Some(c.as_ref()),
        _ => None,
    })
}

// ── This cup's targets ──

#[test]
fn a_ratio_brew_scales_its_targets_to_this_cups_dose() {
    // 18 g instead of 15: the bloom's 30 g and the pour's 250 g scale by 1.2.
    let cup = ResolveCup {
        dose_g: Some(18.0),
        dose_from: CupDoseFrom::Scale,
        ..ResolveCup::default()
    };
    let mut run = armed(
        v60(),
        RunArm {
            cup,
            ..RunArm::default()
        },
    );
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    let evs = weigh(&mut run, DeviceRole::CupScale, 290.0, 2_000);
    assert!(
        !evs.iter()
            .any(|e| matches!(e, RunEvent::StepChanged { .. }))
    );
    let evs = weigh(&mut run, DeviceRole::CupScale, 300.0, 3_000);
    assert!(evs.contains(&RunEvent::StepChanged {
        index: 2,
        step_id: "s_drawdn01".into()
    }));
}

#[test]
fn an_add_target_counts_from_the_weight_when_the_step_began() {
    let d = doc(
        json!([
            {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 100, "on": "cupScale"}},
            {"id": "s_add00001", "kind": "add", "target": {"mode": "add", "g": 50, "on": "cupScale"}, "contents": "ice"}
        ]),
        json!({"method": "pourover", "doseG": 15, "water": {"mode": "grams", "value": 100}}),
    );
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 100.0, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_add00001"));
    // 140 g on the scale is 40 g added: not yet.
    assert!(
        weigh(&mut run, DeviceRole::CupScale, 140.0, 2_000)
            .iter()
            .all(|e| !matches!(e, RunEvent::Closed(_)))
    );
    let evs = weigh(&mut run, DeviceRole::CupScale, 150.0, 3_000);
    let c = closed(&evs).expect("the last step's target ends the run");
    let RunPart::Known(add) = &c.record.parts[1] else {
        panic!()
    };
    let PartDetail::Manual { reached_g, .. } = &add.detail else {
        panic!()
    };
    assert_eq!(*reached_g, Some(50.0));
}

#[test]
fn a_target_is_weighed_on_its_own_scale_or_the_cup_scale() {
    let d = doc(
        json!([
            {"id": "s_add00001", "kind": "add", "target": {"mode": "total", "g": 20, "on": "doseScale"}},
            {"id": "s_wait0001", "kind": "wait", "durationS": 30}
        ]),
        Value::Null,
    );
    // With a dose scale: the cup scale's reading doesn't end it.
    let cup = ResolveCup {
        scales: Some(vec![DeviceRole::CupScale, DeviceRole::DoseScale]),
        ..ResolveCup::default()
    };
    let mut run = armed(
        d.clone(),
        RunArm {
            cup,
            ..RunArm::default()
        },
    );
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 25.0, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_add00001"));
    weigh(&mut run, DeviceRole::DoseScale, 20.0, 2_000);
    assert_eq!(current(&run).as_deref(), Some("s_wait0001"));
    // Without one: the cup scale weighs it.
    let cup = ResolveCup {
        scales: Some(vec![DeviceRole::CupScale]),
        ..ResolveCup::default()
    };
    let mut run = armed(
        d.clone(),
        RunArm {
            cup,
            ..RunArm::default()
        },
    );
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 20.0, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_wait0001"));
    // With no scale at all: only a tap ends it.
    let cup = ResolveCup {
        scales: Some(Vec::new()),
        ..ResolveCup::default()
    };
    let mut run = armed(
        d,
        RunArm {
            cup,
            ..RunArm::default()
        },
    );
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 20.0, 1_000);
    weigh(&mut run, DeviceRole::DoseScale, 20.0, 1_100);
    assert_eq!(current(&run).as_deref(), Some("s_add00001"));
}

// ── Machine steps and Unknown steps ──

#[test]
fn a_machine_step_ends_only_by_skip_and_an_unknown_machine_step_never_runs() {
    let mut run = armed(americano(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    assert_eq!(current(&run).as_deref(), Some("s_shot0001"));
    // Nothing here ends a shot: not a tap, not a weight, not time.
    let r = act(&mut run, RunActionKind::Next, 1_000);
    assert_eq!(
        refused(&r),
        Some("This step ends with the machine \u{b7} Skip it on screen")
    );
    weigh(&mut run, DeviceRole::CupScale, 36.0, 2_000);
    run.tick(now(600_000));
    assert_eq!(current(&run).as_deref(), Some("s_shot0001"));
    // Skip: the flush (Unknown, machine) is skipped by itself.
    act(&mut run, RunActionKind::Skip, 601_000);
    let v = run.view(now(601_000));
    assert_eq!(v.current.as_deref(), Some("s_water001"));
    assert_eq!(v.steps[1].status, StepStatus::Skipped);
    assert!(!v.steps[2].actions.next && v.steps[2].actions.skip);
}

// ── Compare-and-set ──

#[test]
fn a_stale_or_misdirected_action_is_refused_and_changes_nothing() {
    let mut run = armed(v60(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    let before = run.view(now(1_000));
    // A Next naming the step that already moved on.
    let r = act_on(
        &mut run,
        RunActionKind::Next,
        Some("s_pour0001".into()),
        1_000,
    );
    assert_eq!(refused(&r), Some("That step has already moved on"));
    // An action for another run.
    let a = RunAction {
        run_id: "run:old".into(),
        step_id: Some("s_bloom001".into()),
        action: RunActionKind::Skip,
    };
    assert_eq!(
        refused(&run.action(&a, now(1_000))),
        Some("That run has ended")
    );
    // Back on the first step; Redo with nothing done.
    let r = act(&mut run, RunActionKind::Back, 1_000);
    assert_eq!(refused(&r), Some("This is the first step"));
    let r = act_on(
        &mut run,
        RunActionKind::Redo,
        Some("s_bloom001".into()),
        1_000,
    );
    assert_eq!(refused(&r), Some("Nothing to redo"));
    // Paused: step actions wait.
    act(&mut run, RunActionKind::Pause, 1_000);
    let r = act_on(
        &mut run,
        RunActionKind::Next,
        Some("s_bloom001".into()),
        1_000,
    );
    assert_eq!(refused(&r), Some("It's paused \u{b7} Resume first"));
    act(&mut run, RunActionKind::Resume, 1_000);
    assert_eq!(run.view(now(1_000)).steps, before.steps);
}

#[test]
fn back_keeps_the_result_and_redo_replaces_it() {
    let mut run = armed(v60(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 1_000);
    weigh(&mut run, DeviceRole::CupScale, 250.0, 2_000);
    assert_eq!(current(&run).as_deref(), Some("s_drawdn01"));
    // Back to the pour: its 250 g stands, so the scale doesn't end it again.
    act(&mut run, RunActionKind::Back, 3_000);
    let v = run.view(now(3_000));
    assert_eq!(v.current.as_deref(), Some("s_pour0001"));
    assert_eq!(v.steps[2].status, StepStatus::Pending);
    weigh(&mut run, DeviceRole::CupScale, 251.0, 4_000);
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    act(&mut run, RunActionKind::Next, 5_000);
    // Redo the pour: the next reading over the target ends it again.
    let r = act_on(
        &mut run,
        RunActionKind::Redo,
        Some("s_pour0001".into()),
        6_000,
    );
    assert!(refused(&r).is_none(), "{r:?}");
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    weigh(&mut run, DeviceRole::CupScale, 252.0, 7_000);
    assert_eq!(current(&run).as_deref(), Some("s_drawdn01"));
}

// ── The timeout ──

#[test]
fn twenty_minutes_with_no_progress_ends_the_run_as_partial() {
    let mut run = armed(v60(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 1_000);
    assert!(run.tick(now(1_000 + RUN_TIMEOUT_MS - 1)).is_empty());
    assert_eq!(run.view(now(0)).next_wake_ms, Some(1_000 + RUN_TIMEOUT_MS));
    let evs = run.tick(now(1_000 + RUN_TIMEOUT_MS));
    let c = closed(&evs).expect("timed out");
    assert_eq!(c.record.status, RunStatus::Partial);
    assert_eq!(c.record.end_reason.as_deref(), Some("timedOut"));
    assert!(evs.contains(&RunEvent::CupEnded));
    assert_eq!(run.phase(), RunPhase::Ended);
}

#[test]
fn a_running_step_timer_is_progress_but_a_paused_one_is_not() {
    let d = doc(
        json!([
            {"id": "s_steep001", "kind": "steep", "durationS": 43_200},
            {"id": "s_press001", "kind": "press"}
        ]),
        Value::Null,
    );
    let mut run = armed(d.clone(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    // A cold brew's 12-hour steep never times out…
    for h in 1..12 {
        assert!(run.tick(now(h * 3_600_000)).is_empty(), "hour {h}");
    }
    run.tick(now(43_200_000));
    assert_eq!(current(&run).as_deref(), Some("s_press001"));
    // …but the step after it does.
    let evs = run.tick(now(43_200_000 + RUN_TIMEOUT_MS));
    assert!(closed(&evs).is_some());
    // Paused, the timer isn't running.
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Pause, 1_000);
    assert!(closed(&run.tick(now(1_000 + RUN_TIMEOUT_MS))).is_some());
}

// ── Done, the next cup, and End ──

#[test]
fn done_closes_the_run_ends_the_cup_and_arms_the_next_cup() {
    let cup = ResolveCup {
        dose_g: Some(18.0),
        dose_from: CupDoseFrom::Scale,
        ..ResolveCup::default()
    };
    let mut run = armed(
        v60(),
        RunArm {
            cup,
            ..RunArm::default()
        },
    );
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 36.0, 10_000);
    run.tick(now(45_000));
    weigh(&mut run, DeviceRole::CupScale, 300.0, 90_000);
    let evs = act(&mut run, RunActionKind::Next, 180_000);
    let c = closed(&evs).expect("done");
    assert_eq!(c.record.id, "run:1");
    assert_eq!(c.record.status, RunStatus::Complete);
    assert_eq!(c.record.drinker.as_deref(), Some("Sam"));
    assert_eq!(c.record.started_at, 1_790_000_000_000);
    assert_eq!(c.duration_ms, 180_000);
    assert_eq!(evs.last(), Some(&RunEvent::CupEnded));
    // The next cup: armed with a new run id, the Done card on it.
    assert_eq!(run.phase(), RunPhase::Armed);
    assert_ne!(run.run_id(), "run:1");
    assert!(run.run_id().starts_with("run:"));
    let v = run.view(now(180_000));
    let card = v.done.as_ref().expect("the Done card");
    assert_eq!(card.run_id, "run:1");
    assert_eq!(
        card.lines,
        [
            "Bloom \u{b7} 36 g \u{b7} 0:45",
            "Pour \u{b7} 300 g \u{b7} 0:45",
            "Drawdown \u{b7} 1:30"
        ]
    );
    assert_eq!(card.fades_at_ms, 1_790_000_000_000 + 180_000 + DONE_FADE_MS);
    assert_eq!(v.next_wake_ms, Some(180_000 + DONE_FADE_MS));
    // The cup's dose was spent: the next cup's pour is the recipe's 250 g.
    assert_eq!(v.steps[1].target.map(|t| t.g), Some(250.0));
    // A late tap on the closed run is refused.
    let a = RunAction {
        run_id: "run:1".into(),
        step_id: Some("s_drawdn01".into()),
        action: RunActionKind::Next,
    };
    assert!(refused(&run.action(&a, now(181_000))).is_some());
    // The card fades.
    run.tick(now(180_000 + DONE_FADE_MS));
    assert!(run.view(now(240_000)).done.is_none());
}

#[test]
fn end_records_what_was_done_and_waits_to_be_armed_again() {
    let mut run = armed(v60(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 30.0, 5_000);
    run.tick(now(45_000));
    let evs = act(&mut run, RunActionKind::End, 50_000);
    let c = closed(&evs).expect("ended");
    assert_eq!(c.record.status, RunStatus::Partial);
    assert_eq!(c.record.end_reason.as_deref(), Some("ended"));
    let statuses: Vec<PartStatus> = c
        .record
        .parts
        .iter()
        .map(|p| match p {
            RunPart::Known(k) => k.status,
            RunPart::Unknown(_) => panic!(),
        })
        .collect();
    assert_eq!(
        statuses,
        [PartStatus::Done, PartStatus::NotRun, PartStatus::NotRun]
    );
    assert!(evs.contains(&RunEvent::CupEnded));
    let v = run.view(now(50_000));
    assert_eq!((v.phase, v.current), (RunPhase::Ended, None));
    assert_eq!(v.steps[1].status, StepStatus::NotRun);
    // Nothing more happens until it is armed again.
    assert!(refused(&act_on(&mut run, RunActionKind::Start, None, 51_000)).is_some());
    run.rearm_after_end(now(60_000));
    assert_eq!(run.phase(), RunPhase::Armed);
    assert_ne!(run.run_id(), "run:1");
}

#[test]
fn an_armed_run_has_nothing_to_end() {
    let mut run = armed(v60(), RunArm::default());
    let r = act_on(&mut run, RunActionKind::End, None, 0);
    assert_eq!(refused(&r), Some("Nothing has started"));
}

// ── Holds (§3.13) ──

#[test]
fn holds_follow_the_table_one_field_per_surface() {
    // Armed: nothing, except a hand brew waiting for the first pour holds
    // the screen for 15 minutes.
    let run = armed(v60(), RunArm::default());
    assert_eq!(run.holds(), de1_domain::RunHolds::default());
    let run = armed(
        v60(),
        RunArm {
            start_on_pour: true,
            ..RunArm::default()
        },
    );
    assert_eq!(
        run.holds().screen_until_ms,
        Some(1_790_000_000_000 + ARMED_SCREEN_HOLD_MS)
    );
    // A hand-only run: no DE1 hold (Q1b), everything else.
    let mut run = armed(v60(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    let h = run.holds();
    assert!(!h.de1_awake);
    assert!(h.saver && h.screen && h.keep_alive && h.flash_blocked && h.reload_waits);
    assert_eq!(h.screen_until_ms, None);
    // A recipe that needs the DE1 holds it for the whole run.
    let mut run = armed(americano(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    assert!(run.holds().de1_awake);
    // A step of 15 minutes or more lets the screen sleep.
    let d = doc(
        json!([
            {"id": "s_steep001", "kind": "steep", "durationS": 899},
            {"id": "s_steep002", "kind": "steep", "durationS": 900}
        ]),
        Value::Null,
    );
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    assert!(run.holds().screen);
    run.tick(now(899_000));
    assert!(!run.holds().screen && run.holds().saver);
}

// ── Clocks ──

#[test]
fn the_view_carries_anchored_clocks_and_the_next_wake() {
    let mut run = armed(v60(), RunArm::default());
    let v = run.view(now(0));
    assert_eq!(v.current.as_deref(), Some("s_bloom001"));
    assert_eq!(v.steps[0].status, StepStatus::Current);
    assert_eq!(v.next_wake_ms, None);
    act(&mut run, RunActionKind::Start, 1_000);
    let v = run.view(now(11_000));
    assert_eq!(v.clock.elapsed_ms, 10_000);
    assert_eq!(v.clock.at_ms, 1_790_000_011_000);
    assert!(v.clock.running);
    let sc = v.step_clock.unwrap();
    assert_eq!(
        (sc.remaining_ms, sc.counts, sc.running),
        (35_000, ClockCounts::Down, true)
    );
    // The bloom's approach at 42 s, its end at 45 s (from 1 s).
    assert_eq!(v.next_wake_ms, Some(43_000));
    let cues = run.tick(now(43_000));
    assert_eq!(
        cues,
        [RunEvent::Cue {
            cue: BrewCue::Approach,
            index: 0,
            step_id: "s_bloom001".into()
        }]
    );
    assert_eq!(run.view(now(43_000)).next_wake_ms, Some(46_000));
    // Paused: the clocks stop.
    act(&mut run, RunActionKind::Pause, 44_000);
    let v = run.view(now(50_000));
    assert_eq!((v.clock.elapsed_ms, v.clock.running), (43_000, false));
    assert!(!v.step_clock.unwrap().running);
    // An untimed step counts up.
    act(&mut run, RunActionKind::Resume, 50_000);
    run.tick(now(52_000));
    let sc = run.view(now(54_000)).step_clock.unwrap();
    assert_eq!((sc.remaining_ms, sc.counts), (2_000, ClockCounts::Up));
}

#[test]
fn recording_stops_at_the_cap_and_the_run_carries_on() {
    let d = doc(
        json!([{"id": "s_steep001", "kind": "steep", "durationS": 43_200}]),
        Value::Null,
    );
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    for i in 0..5_000u64 {
        weigh(&mut run, DeviceRole::CupScale, 1.0, i * 250);
    }
    let evs = act(&mut run, RunActionKind::Next, 1_300_000);
    assert_eq!(closed(&evs).unwrap().series.samples.len(), 4_500);
}

// ── M8: the cup ends only when the run closes ──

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
}

/// settings-layering §2.4: while a recipe is armed, the run's Done or End
/// ends the cup, and nothing else does: no step, tap, weight or tick. Each
/// close ends it exactly once, after the record, and a Done closes only when
/// every step is done or skipped.
#[test]
fn the_cup_ends_once_per_closed_run_and_never_mid_run() {
    const KINDS: [RunActionKind; 8] = [
        RunActionKind::Start,
        RunActionKind::Pause,
        RunActionKind::Resume,
        RunActionKind::Next,
        RunActionKind::Skip,
        RunActionKind::Back,
        RunActionKind::Redo,
        RunActionKind::End,
    ];
    for seed in 0..2_000 {
        let mut r = Rng(seed ^ 0xc0ffee);
        let d = if r.below(2) == 0 { v60() } else { americano() };
        let mut run = armed(d, RunArm::default());
        let mut at = 0;
        let mut weight = 0.0_f32;
        for _ in 0..r.below(80) {
            at += r.below(120_000);
            let run_before = run.run_id().to_owned();
            let statuses: Vec<StepStatus> =
                run.view(now(at)).steps.iter().map(|s| s.status).collect();
            let evs = match r.below(10) {
                0..=4 => {
                    let kind = KINDS[usize::try_from(r.below(8)).unwrap()];
                    let step = match kind {
                        RunActionKind::Redo => run
                            .current_index()
                            .and_then(|i| i.checked_sub(1))
                            .map(|i| run.doc().steps[i].id.clone()),
                        _ => run.current_index().map(|i| run.doc().steps[i].id.clone()),
                    };
                    act_on(&mut run, kind, step, at)
                }
                5..=7 => {
                    weight += f32::from(u8::try_from(r.below(60)).unwrap());
                    weigh(&mut run, DeviceRole::CupScale, weight, at)
                }
                _ => run.tick(now(at)),
            };
            let ends = evs.iter().filter(|e| **e == RunEvent::CupEnded).count();
            let closes: Vec<&de1_domain::RunClosed> = evs
                .iter()
                .filter_map(|e| match e {
                    RunEvent::Closed(c) => Some(c.as_ref()),
                    _ => None,
                })
                .collect();
            assert_eq!(ends, closes.len(), "seed {seed}: {evs:?}");
            assert!(ends <= 1, "seed {seed}");
            if let Some(c) = closes.first() {
                assert_eq!(c.record.id, run_before, "seed {seed}");
                assert_eq!(evs.last(), Some(&RunEvent::CupEnded), "seed {seed}");
                if c.record.status == RunStatus::Complete {
                    assert!(
                        c.record.parts.iter().all(|p| matches!(
                            p,
                            RunPart::Known(k) if matches!(k.status, PartStatus::Done | PartStatus::Skipped)
                        )),
                        "seed {seed}: done with a step left {statuses:?}"
                    );
                }
            }
        }
    }
}
