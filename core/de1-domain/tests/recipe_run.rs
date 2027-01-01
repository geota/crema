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

#[test]
fn resumed_complete_brew_summary_uses_the_old_cups_resolved_dose_once() {
    let recipe = doc(
        json!([{"id": "s_wait0001", "kind": "wait", "durationS": 30}]),
        json!({"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 15}}),
    );
    let mut run = armed(
        recipe,
        RunArm {
            cup: ResolveCup {
                dose_g: Some(18.0),
                dose_from: CupDoseFrom::Typed,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    act(&mut run, RunActionKind::Start, 0);
    let old_id = run.run_id().to_owned();
    let (rearmed, mut events) = RecipeRun::resume(
        run.snapshot(now(1_000)),
        RunNow {
            mono_ms: 0,
            wall_ms: now(31_000).wall_ms,
        },
        Default::default(),
    )
    .unwrap();
    let closed = events
        .iter_mut()
        .find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        })
        .unwrap();
    assert_eq!(closed.record.status, RunStatus::Complete);
    assert_ne!(rearmed.run_id(), old_id);
    let row = closed
        .recovered_brew_row(&de1_domain::ShotSelections::default())
        .unwrap();
    assert_eq!(row.metadata.dose, Some(18.0));
    assert_eq!(row.metadata.water_g, Some(270.0));
    assert_eq!(row.run.as_ref().unwrap().run_id, old_id);
    assert_eq!(
        closed.record.summary_shot_id.as_deref(),
        Some(row.id.as_str())
    );
    assert!(
        closed
            .recovered_brew_row(&de1_domain::ShotSelections::default())
            .is_none()
    );
    assert_eq!(
        closed.record.summary_shot_id.as_deref(),
        Some(row.id.as_str())
    );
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
        Some("Press Espresso on the machine, or Skip on screen")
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
    assert_eq!(refused(&r), Some("That has already moved on"));
    // An action for another run.
    let a = RunAction {
        run_id: "run:old".into(),
        step_id: Some("s_bloom001".into()),
        action: RunActionKind::Skip,
    };
    assert_eq!(
        refused(&run.action(&a, now(1_000))),
        Some("That has already moved on")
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
    // How long the cup took: the card's "done · 3:00".
    assert_eq!(card.duration_ms, 180_000);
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
    run.arm_again(now(60_000));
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

/// Each step of the record's recipe: its id, and whether it is a known
/// machine step (Shot, Steam, Water).
fn run_doc_steps(record: &de1_domain::RunRecord) -> Vec<(String, bool)> {
    let de1_domain::RecipeEntry::Doc(doc) = &record.recipe else {
        return Vec::new();
    };
    doc.steps
        .iter()
        .map(|s| {
            let machine = matches!(
                s.kind,
                de1_domain::StepKind::Shot(_)
                    | de1_domain::StepKind::Steam(_)
                    | de1_domain::StepKind::Water(_)
            );
            (s.id.clone(), machine)
        })
        .collect()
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
        let start_on_pour = r.below(2) == 0;
        let mut run = armed(
            d,
            RunArm {
                start_on_pour,
                ..RunArm::default()
            },
        );
        let mut at = 0;
        let mut weight = 0.0_f32;
        // Step ids a Skip tap named and the run took.
        let mut skipped: Vec<String> = Vec::new();
        // After a Done, the cup scale has read under the start threshold.
        let mut lifted_since_done = true;
        for _ in 0..r.below(80) {
            at += r.below(120_000);
            let run_before = run.run_id().to_owned();
            let statuses: Vec<StepStatus> =
                run.view(now(at)).steps.iter().map(|s| s.status).collect();
            let pick = r.below(10);
            let evs = match pick {
                0..=4 => {
                    let kind = KINDS[usize::try_from(r.below(8)).unwrap()];
                    let step = match kind {
                        RunActionKind::Redo => run
                            .current_index()
                            .and_then(|i| i.checked_sub(1))
                            .map(|i| run.doc().steps[i].id.clone()),
                        _ => run.current_index().map(|i| run.doc().steps[i].id.clone()),
                    };
                    let evs = act_on(&mut run, kind, step.clone(), at);
                    if kind == RunActionKind::Skip
                        && !evs.iter().any(|e| matches!(e, RunEvent::Refused { .. }))
                        && let Some(id) = step
                    {
                        skipped.push(id);
                    }
                    evs
                }
                5..=7 => {
                    if r.below(8) == 0 {
                        // The cup lifted off, or a tare.
                        weight = 0.0;
                    } else {
                        weight += f32::from(u8::try_from(r.below(60)).unwrap());
                    }
                    if weight < 2.0 {
                        lifted_since_done = true;
                    }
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
            // A start-on-pour run never starts itself on the cup that just
            // finished: only after the scale read under the threshold.
            if (5..=7).contains(&pick) && evs.contains(&RunEvent::Started) {
                assert!(lifted_since_done, "seed {seed}: started on the last cup");
            }
            if let Some(c) = closes.first() {
                if c.record.status == RunStatus::Complete {
                    lifted_since_done = weight < 2.0;
                }
                // A machine step is skipped only by a Skip that named it.
                for (part, step) in c.record.parts.iter().zip(&run_doc_steps(&c.record)) {
                    if let (RunPart::Known(k), true) = (part, step.1)
                        && k.status == PartStatus::Skipped
                    {
                        assert!(
                            skipped.contains(&step.0),
                            "seed {seed}: {} skipped by itself",
                            step.0
                        );
                    }
                }
                skipped.clear();
                assert_eq!(c.record.id, run_before, "seed {seed}");
                assert_eq!(evs.last(), Some(&RunEvent::CupEnded), "seed {seed}");
                if c.record.status == RunStatus::Complete {
                    assert!(
                        c.record.parts.iter().all(|p| matches!(
                            p,
                            RunPart::Known(k) if matches!(k.status, PartStatus::Done | PartStatus::Redone | PartStatus::Skipped)
                        )),
                        "seed {seed}: done with a step left {statuses:?}"
                    );
                }
            }
        }
    }
}

// ── review-937's probes ──

/// Must-fix 1: after Done the finished brew is still on the scale. The next
/// cup's start-on-pour run waits for the scale to read under the threshold,
/// then for a new pour.
#[test]
fn a_start_on_pour_run_after_done_waits_for_the_cup_to_come_off() {
    let mut run = armed(
        v60(),
        RunArm {
            start_on_pour: true,
            ..RunArm::default()
        },
    );
    weigh(&mut run, DeviceRole::CupScale, 3.0, 0);
    weigh(&mut run, DeviceRole::CupScale, 30.0, 1_000);
    assert_eq!(run.phase(), RunPhase::Running);
    run.tick(now(46_000));
    weigh(&mut run, DeviceRole::CupScale, 251.0, 90_000);
    let evs = act(&mut run, RunActionKind::Next, 150_000);
    assert!(closed(&evs).is_some());
    assert_eq!(run.phase(), RunPhase::Armed);
    // The finished brew sits there: nothing starts, and the view says why
    // (#940), with Start still there.
    for t in 0..10 {
        let evs = weigh(&mut run, DeviceRole::CupScale, 251.0, 151_000 + t * 500);
        assert!(evs.is_empty(), "{evs:?}");
    }
    let v = run.view(now(160_000));
    assert_eq!(
        v.start_note.as_deref(),
        Some("Lift the cup or tare to start on the pour")
    );
    let mut tapped = run.clone();
    assert!(act(&mut tapped, RunActionKind::Start, 160_000).contains(&RunEvent::Started));
    assert!(run.tick(now(151_000 + RUN_TIMEOUT_MS)).is_empty());
    assert_eq!(run.phase(), RunPhase::Armed);
    // The cup comes off; a new pour starts the next cup.
    weigh(&mut run, DeviceRole::CupScale, 0.3, 2_000_000);
    assert_eq!(run.view(now(2_000_000)).start_note, None);
    weigh(&mut run, DeviceRole::CupScale, 2.5, 2_001_000);
    let evs = weigh(&mut run, DeviceRole::CupScale, 4.0, 2_002_000);
    assert!(evs.contains(&RunEvent::Started), "{evs:?}");
}

/// "Lift the cup or tare": a tare from Brew's weight tile, with the finished
/// brew left standing, is enough for the next pour to start the cup.
#[test]
fn a_start_on_pour_run_after_done_starts_on_the_pour_after_a_tare() {
    let mut run = armed(
        v60(),
        RunArm {
            start_on_pour: true,
            ..RunArm::default()
        },
    );
    act(&mut run, RunActionKind::Start, 1_000);
    act(&mut run, RunActionKind::Skip, 2_000);
    act(&mut run, RunActionKind::Skip, 3_000);
    weigh(&mut run, DeviceRole::CupScale, 251.0, 3_500);
    assert!(closed(&act(&mut run, RunActionKind::Next, 4_000)).is_some());
    weigh(&mut run, DeviceRole::CupScale, 251.0, 5_000);
    assert_eq!(
        run.view(now(5_000)).start_note.as_deref(),
        Some("Lift the cup or tare to start on the pour")
    );
    // The screen is let go, and the view still says what starts it.
    assert!(run.view(now(5_000)).starts_on_pour);
    assert_eq!(run.view(now(5_000)).holds.screen_until_ms, None);
    // The scale zeroes under the cup. That alone starts nothing.
    assert!(weigh(&mut run, DeviceRole::CupScale, 0.0, 6_000).is_empty());
    assert_eq!(run.view(now(6_000)).start_note, None);
    assert_eq!(run.phase(), RunPhase::Armed);
    weigh(&mut run, DeviceRole::CupScale, 2.5, 7_000);
    let evs = weigh(&mut run, DeviceRole::CupScale, 4.0, 8_000);
    assert!(evs.contains(&RunEvent::Started), "{evs:?}");
}

/// Only a recipe that begins with a pour starts on one. A step of the
/// machine's above all waits for Start.
#[test]
fn only_a_recipe_that_begins_with_a_pour_starts_on_one() {
    let on_pour = || RunArm {
        start_on_pour: true,
        ..RunArm::default()
    };
    let pour = json!({"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 250}});
    let firsts = [
        json!({"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "profile:example", "name": "Example"}, "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}}),
        json!({"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 200}, "tempC": 90}),
        json!({"id": "s_steam001", "kind": "steam", "milkG": 130}),
        json!({"id": "s_hand0001", "kind": "instruction", "body": "Warm the cup"}),
        json!({"id": "s_wait0001", "kind": "wait", "durationS": 30}),
    ];
    for first in firsts {
        let name = first["kind"].to_string();
        let mut run = armed(doc(json!([first, pour]), Value::Null), on_pour());
        for (at, g) in [(0, 0.0), (1_000, 30.0), (2_000, 60.0), (3_000, 90.0)] {
            let evs = weigh(&mut run, DeviceRole::CupScale, g, at);
            assert!(evs.is_empty(), "{name}: {evs:?}");
        }
        let v = run.view(now(4_000));
        assert_eq!(v.phase, RunPhase::Armed, "{name}");
        assert!(!v.starts_on_pour, "{name}");
        assert_eq!(v.start_note, None, "{name}");
    }
    // A pour first: it starts the run, and the view says so until it has.
    let mut run = armed(v60(), on_pour());
    assert!(run.view(now(0)).starts_on_pour);
    weigh(&mut run, DeviceRole::CupScale, 3.0, 0);
    weigh(&mut run, DeviceRole::CupScale, 30.0, 1_000);
    assert_eq!(run.phase(), RunPhase::Running);
    assert!(!run.view(now(1_000)).starts_on_pour);
    // Armed without it, as a hub's own arm is: Start only.
    assert!(!armed(v60(), RunArm::default()).view(now(0)).starts_on_pour);
}

/// #940 F5, Q1: holds end at Done. Only an arm the person makes starts the
/// armed screen hold; Done's automatic re-arm for the next cup holds
/// nothing, across a snapshot and resume too.
#[test]
fn only_a_persons_arm_holds_the_screen_and_dones_re_arm_does_not() {
    let mut run = armed(
        v60(),
        RunArm {
            start_on_pour: true,
            ..RunArm::default()
        },
    );
    assert_eq!(
        run.holds().screen_until_ms,
        Some(now(0).wall_ms + ARMED_SCREEN_HOLD_MS)
    );
    act(&mut run, RunActionKind::Start, 1_000);
    act(&mut run, RunActionKind::Skip, 2_000);
    act(&mut run, RunActionKind::Skip, 3_000);
    let evs = act(&mut run, RunActionKind::Next, 4_000);
    assert!(closed(&evs).is_some());
    assert_eq!(run.phase(), RunPhase::Armed);
    assert_eq!(run.holds(), de1_domain::RunHolds::default());
    let (resumed, _) =
        RecipeRun::resume(run.snapshot(now(5_000)), now(6_000), Default::default()).unwrap();
    assert_eq!(resumed.phase(), RunPhase::Armed);
    assert_eq!(resumed.holds(), de1_domain::RunHolds::default());
    // The person's next arm (End, then Arm) holds the screen again.
    act(&mut run, RunActionKind::Start, 7_000);
    act(&mut run, RunActionKind::End, 8_000);
    run.arm_again(now(9_000));
    assert_eq!(
        run.holds().screen_until_ms,
        Some(now(9_000).wall_ms + ARMED_SCREEN_HOLD_MS)
    );
}

#[test]
fn an_ended_start_on_pour_run_armed_again_waits_for_the_cup_too() {
    let mut run = armed(
        v60(),
        RunArm {
            start_on_pour: true,
            ..RunArm::default()
        },
    );
    weigh(&mut run, DeviceRole::CupScale, 3.0, 0);
    weigh(&mut run, DeviceRole::CupScale, 40.0, 1_000);
    act_on(&mut run, RunActionKind::End, None, 2_000);
    run.arm_again(now(3_000));
    assert!(weigh(&mut run, DeviceRole::CupScale, 40.0, 4_000).is_empty());
    assert!(weigh(&mut run, DeviceRole::CupScale, 41.0, 5_000).is_empty());
    assert_eq!(run.phase(), RunPhase::Armed);
}

/// Must-fix 2: a slow pour to weight is progress while the weight rises.
#[test]
fn a_slow_pour_to_weight_never_times_out_while_it_rises() {
    let d = doc(
        json!([{"id": "s_drip0001", "kind": "pour", "target": {"mode": "total", "g": 500, "on": "cupScale"}}]),
        Value::Null,
    );
    let mut run = armed(d.clone(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    // 2 g a minute: a reading every 15 s, a tick every 15 s.
    let mut done = None;
    for k in 1..=1_100u64 {
        let at = k * 15_000;
        #[allow(clippy::cast_precision_loss)]
        let w = (k as f32) * 0.5;
        let mut evs = weigh(&mut run, DeviceRole::CupScale, w, at);
        evs.extend(run.tick(now(at)));
        if let Some(c) = closed(&evs) {
            done = Some((c.record.status.clone(), w));
            break;
        }
    }
    assert_eq!(done, Some((RunStatus::Complete, 500.0)));
    // Noise on an abandoned cup is not progress.
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    let mut timed_out = false;
    for k in 1..=100u64 {
        let at = k * 15_000;
        let w = if k % 2 == 0 { 100.4 } else { 100.0 };
        let mut evs = weigh(&mut run, DeviceRole::CupScale, w, at);
        evs.extend(run.tick(now(at)));
        if closed(&evs).is_some_and(|c| c.record.end_reason.as_deref() == Some("timedOut")) {
            timed_out = true;
            break;
        }
    }
    assert!(timed_out);
}

/// #940: once a pour that holds for a tap has met its target, weight is no
/// longer progress, so a scale drifting up can't hold the run open.
#[test]
fn a_scale_drifting_up_after_the_target_doesnt_hold_the_run_open() {
    let d = doc(
        json!([{"id": "s_hold0001", "kind": "pour", "target": {"mode": "total", "g": 100, "on": "cupScale"}, "advance": "manual"}]),
        Value::Null,
    );
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 100.0, 10_000);
    assert_eq!(run.phase(), RunPhase::Running, "it holds for a tap");
    // 1.5 g more every 10 minutes: each a new high, none of it progress.
    let mut ended = None;
    for k in 1..=12u64 {
        let at = 10_000 + k * 600_000;
        #[allow(clippy::cast_precision_loss)]
        let w = 100.0 + (k as f32) * 1.5;
        let mut evs = weigh(&mut run, DeviceRole::CupScale, w, at);
        evs.extend(run.tick(now(at)));
        if let Some(c) = closed(&evs) {
            ended = Some((at, c.record.end_reason.clone()));
            break;
        }
    }
    assert_eq!(
        ended,
        Some((10_000 + 2 * 600_000, Some("timedOut".to_owned()))),
        "20 minutes after the target"
    );
}

/// #940: the reached high starts again at each step. A slow Add after a
/// 200 g pour counts from its own baseline, so it doesn't time out while it
/// rises.
#[test]
fn a_slow_add_after_a_heavy_pour_never_times_out_while_it_rises() {
    let d = doc(
        json!([
            {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 200, "on": "cupScale"}},
            {"id": "s_add00001", "kind": "add", "contents": "milk", "target": {"mode": "add", "g": 30, "on": "cupScale"}}
        ]),
        Value::Null,
    );
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::CupScale, 200.0, 10_000);
    assert_eq!(current(&run).as_deref(), Some("s_add00001"));
    // 1 g every 15 minutes: under the timeout each time.
    let mut done = None;
    for k in 1..=40u64 {
        let at = 10_000 + k * 900_000;
        #[allow(clippy::cast_precision_loss)]
        let w = 200.0 + k as f32;
        let mut evs = weigh(&mut run, DeviceRole::CupScale, w, at);
        evs.extend(run.tick(now(at)));
        if let Some(c) = closed(&evs) {
            done = Some((c.record.status.clone(), c.record.end_reason.clone(), k));
            break;
        }
    }
    assert_eq!(
        done,
        Some((RunStatus::Complete, Some("done".to_owned()), 30))
    );
}

/// Must-fix 3: a timer end that is already due when a late tick comes is
/// applied before the timeout.
#[test]
fn a_late_tick_completes_a_run_ending_on_a_steep() {
    let d = doc(
        json!([
            {"id": "s_pour0001", "kind": "pour", "advance": "manual"},
            {"id": "s_steep001", "kind": "steep", "durationS": 240}
        ]),
        Value::Null,
    );
    let mut run = armed(d.clone(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 10_000);
    let evs = run.tick(now(250_000 + 21 * 60_000));
    let c = closed(&evs).expect("closes");
    assert_eq!(c.record.status, RunStatus::Complete);
    assert_eq!(c.record.end_reason.as_deref(), Some("done"));
    // A tap step after the steep still times out where on-time ticks would.
    let d = doc(
        json!([
            {"id": "s_steep001", "kind": "steep", "durationS": 240},
            {"id": "s_press001", "kind": "press"}
        ]),
        Value::Null,
    );
    let mut run = armed(d, RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    let evs = run.tick(now(240_000 + RUN_TIMEOUT_MS - 1));
    assert!(closed(&evs).is_none(), "{evs:?}");
    assert_eq!(current(&run).as_deref(), Some("s_press001"));
    let evs = run.tick(now(240_000 + RUN_TIMEOUT_MS));
    assert_eq!(
        closed(&evs).map(|c| c.record.end_reason.clone()),
        Some(Some("timedOut".into()))
    );
}

/// F3: Back goes past a step the run skipped by itself.
#[test]
fn back_steps_over_a_step_the_run_skipped_by_itself() {
    let mut run = armed(americano(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Skip, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_water001"));
    let evs = act(&mut run, RunActionKind::Back, 2_000);
    assert_eq!(
        evs,
        [RunEvent::StepChanged {
            index: 0,
            step_id: "s_shot0001".into()
        }]
    );
    assert!(!run.view(now(2_000)).steps[2].actions.back);
    // From the water step, the view offers Back and Redo of the shot only
    // when it was done; it was skipped, so Redo is refused.
    act(&mut run, RunActionKind::Skip, 3_000);
    let r = act_on(
        &mut run,
        RunActionKind::Redo,
        Some("s_shot0001".into()),
        4_000,
    );
    assert_eq!(refused(&r), Some("Only a done step can be redone"));
}

/// F4: an armed doc with no steps (one `validate_recipe` would refuse)
/// draws without a panic.
#[test]
fn an_empty_doc_draws_without_a_panic() {
    let run = armed(doc(json!([]), Value::Null), RunArm::default());
    let v = run.view(now(0));
    assert!(v.steps.is_empty() && v.next_wake_ms.is_none());
}

/// §3.10 on a hand step: after Back its result stands (a run ended there
/// records it as it was, not the scale now); after Redo the next result
/// replaces it, marked Redone.
#[test]
fn a_hand_steps_result_stands_until_its_next_result_replaces_it() {
    let record = |evs: &[RunEvent]| closed(evs).unwrap().record.clone();
    let known = |r: &de1_domain::RunRecord, id: &str| {
        r.parts
            .iter()
            .find_map(|p| match p {
                RunPart::Known(k) if k.step_id == id => Some(k.clone()),
                _ => None,
            })
            .unwrap()
    };
    let mut run = armed(v60(), RunArm::default());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 1_000);
    weigh(&mut run, DeviceRole::CupScale, 250.0, 2_000);
    let done = known(
        &record(&act(&mut run.clone(), RunActionKind::End, 3_000)),
        "s_pour0001",
    );
    // Back, more water, End: the 250 g pour stands.
    let mut back = run.clone();
    act(&mut back, RunActionKind::Back, 3_000);
    weigh(&mut back, DeviceRole::CupScale, 262.0, 4_000);
    let p = known(
        &record(&act(&mut back, RunActionKind::End, 5_000)),
        "s_pour0001",
    );
    assert_eq!(p, done);
    // Redo, then the next weight over the target: replaced, Redone.
    act_on(
        &mut run,
        RunActionKind::Redo,
        Some("s_pour0001".into()),
        3_000,
    );
    weigh(&mut run, DeviceRole::CupScale, 255.0, 4_000);
    let p = known(
        &record(&act(&mut run, RunActionKind::End, 5_000)),
        "s_pour0001",
    );
    assert_eq!(p.status, PartStatus::Redone);
}

// ── A recipe that weighs on the dose scale (#877, DECISIONS X48) ──

/// `d`, remembering the dose scale.
fn on_dose_scale(mut d: RecipeDoc) -> RecipeDoc {
    d.weigh_on = DeviceRole::DoseScale;
    d
}

fn arm_with(scales: &[DeviceRole], start_on_pour: bool) -> RunArm {
    RunArm {
        cup: ResolveCup {
            scales: Some(scales.to_vec()),
            ..ResolveCup::default()
        },
        start_on_pour,
        ..RunArm::default()
    }
}

#[test]
fn a_dose_scale_recipe_runs_on_that_scale_alone() {
    let both = [DeviceRole::CupScale, DeviceRole::DoseScale];
    let mut run = armed(on_dose_scale(v60()), arm_with(&both, false));
    assert_eq!(run.view(now(0)).weighs_on, DeviceRole::DoseScale);
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    // The cup scale, with a mug of tea on it, says nothing here.
    let evs = weigh(&mut run, DeviceRole::CupScale, 300.0, 2_000);
    assert!(evs.is_empty(), "{evs:?}");
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    let evs = weigh(&mut run, DeviceRole::DoseScale, 250.0, 3_000);
    assert!(evs.iter().any(|e| matches!(e, RunEvent::Sample(_))));
    assert_eq!(current(&run).as_deref(), Some("s_drawdn01"));
    weigh(&mut run, DeviceRole::CupScale, 12.0, 4_000);
    let evs = act(&mut run, RunActionKind::Next, 5_000);
    let c = closed(&evs).expect("the last step closes the run");
    assert_eq!(c.final_weight_g, Some(250.0));
}

#[test]
fn a_dose_scale_run_waits_for_its_scale_and_never_takes_the_other() {
    // Armed with only the cup scale there, or losing the dose scale mid-run:
    // either way it waits, and takes the dose scale up when it reports.
    let mut run = armed(
        on_dose_scale(v60()),
        arm_with(&[DeviceRole::CupScale], false),
    );
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::DoseScale, 30.0, 8_000);
    // The scale is lost. The bloom's timer still ends it.
    run.tick(now(45_000));
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    weigh(&mut run, DeviceRole::CupScale, 400.0, 50_000);
    run.tick(now(120_000));
    let v = run.view(now(120_000));
    assert_eq!(v.phase, RunPhase::Running);
    assert_eq!(v.current.as_deref(), Some("s_pour0001"));
    assert!(v.steps[1].actions.next, "a tap goes on without the scale");
    weigh(&mut run, DeviceRole::DoseScale, 251.0, 121_000);
    assert_eq!(current(&run).as_deref(), Some("s_drawdn01"));
}

#[test]
fn beans_on_the_dose_scale_never_start_the_run() {
    let both = [DeviceRole::CupScale, DeviceRole::DoseScale];
    let mut run = armed(on_dose_scale(v60()), arm_with(&both, true));
    for at in [100, 200, 300, 400] {
        weigh(&mut run, DeviceRole::DoseScale, 15.0, at);
        weigh(&mut run, DeviceRole::CupScale, 15.0, at + 50);
    }
    let v = run.view(now(500));
    assert_eq!(v.phase, RunPhase::Armed);
    assert_eq!(v.start_note.as_deref(), Some("Tap Start when you pour"));
    assert!(!v.starts_on_pour);
    act(&mut run, RunActionKind::Start, 600);
    assert_eq!(run.view(now(600)).phase, RunPhase::Running);
}

#[test]
fn a_recipe_with_a_machine_step_keeps_the_cup_scale() {
    let d = on_dose_scale(doc(
        json!([
            {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 100, "on": "cupScale"}},
            {"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 120}}
        ]),
        Value::Null,
    ));
    let both = [DeviceRole::CupScale, DeviceRole::DoseScale];
    let mut run = armed(d, arm_with(&both, false));
    assert_eq!(run.view(now(0)).weighs_on, DeviceRole::CupScale);
    act(&mut run, RunActionKind::Start, 0);
    weigh(&mut run, DeviceRole::DoseScale, 150.0, 1_000);
    assert_eq!(current(&run).as_deref(), Some("s_pour0001"));
    weigh(&mut run, DeviceRole::CupScale, 100.0, 2_000);
    assert_eq!(current(&run).as_deref(), Some("s_water001"));
}

/// A run saved before the milk of a finished cup was kept has no such field,
/// and still resumes.
#[test]
fn a_run_saved_without_the_finished_cups_milk_resumes() {
    let run = armed(v60(), RunArm::default());
    let saved = run.snapshot(now(5_000));
    let text = saved.to_string();
    assert!(!text.contains("done_steam") && !text.contains("doneSteam"));
    let (back, _) = RecipeRun::resume(saved, now(6_000), Default::default()).unwrap();
    assert_eq!(back.run_id(), run.run_id());
}
