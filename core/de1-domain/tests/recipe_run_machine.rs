//! `RecipeRun`'s machine steps (recipes-unified §3.9, §3.12, §3.14): matching
//! flows to steps, kept and discarded shots, `LinkLost` and Unconfirmed,
//! "Not part of this recipe", parking when the DE1 sleeps, and the snapshot
//! and resume with its stale bounds. M7 (matching) and M10 (resume) end in
//! property tests.

use std::collections::BTreeMap;

use de1_domain::{
    DETACH_WINDOW_MS, DeviceRole, FlowEnd, MachineSession, PartDetail, PartStatus, PendingWater,
    RUN_TIMEOUT_MS, RecipeDoc, RecipeRun, ResolveCup, ResumeFacts, RunAction, RunActionKind,
    RunArm, RunClosed, RunEvent, RunNow, RunPart, RunPhase, RunReading, RunRecord, RunRef,
    RunStatus, StepStatus, end_reason,
};
use serde_json::{Value, json};

const WALL0: u64 = 1_790_000_000_000;

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: WALL0 + ms,
    }
}

fn doc(steps: Value, brew: Value) -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "drinker": "Sam", "steps": steps, "brew": brew
    }))
    .unwrap()
}

fn shot(id: &str) -> Value {
    json!({"id": id, "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Adaptive"},
           "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}})
}

fn steam(id: &str) -> Value {
    json!({"id": id, "kind": "steam", "milkG": 130})
}

fn water(id: &str, amount: Value) -> Value {
    json!({"id": id, "kind": "water", "amount": amount})
}

fn tap(id: &str) -> Value {
    json!({"id": id, "kind": "instruction", "label": "Add ice"})
}

fn flat_white() -> RecipeDoc {
    doc(
        json!([shot("s_shot0001"), steam("s_milk0001")]),
        Value::Null,
    )
}

fn americano() -> RecipeDoc {
    doc(
        json!([
            shot("s_shot0001"),
            {"id": "s_flush001", "group": "machine", "kind": "flush"},
            water("s_water001", json!({"mode": "timesShot", "value": 3}))
        ]),
        Value::Null,
    )
}

fn armed(d: RecipeDoc) -> RecipeRun {
    RecipeRun::arm(d, RunArm::default(), "run:1".into(), now(0))
}

fn act_on(run: &mut RecipeRun, kind: RunActionKind, step: Option<&str>, at: u64) -> Vec<RunEvent> {
    let a = RunAction {
        run_id: run.run_id().to_owned(),
        step_id: step.map(str::to_owned),
        action: kind,
    };
    run.action(&a, now(at))
}

fn act(run: &mut RecipeRun, kind: RunActionKind, at: u64) -> Vec<RunEvent> {
    let step = run.view(now(at)).current;
    act_on(run, kind, step.as_deref(), at)
}

fn ended(kind: MachineSession, id: &str) -> FlowEnd {
    FlowEnd {
        kind,
        id: id.to_owned(),
        kept: true,
        ran_s: Some(30.0),
        weighed_g: None,
        finish_measured_c: None,
        steam_ran: None,
        previous_profile: false,
        // At the first run's arm: an end with no start seen counts in it.
        started_ms: WALL0,
    }
}

/// A flow from start to end, `ms` long.
fn flow(run: &mut RecipeRun, f: &FlowEnd, at: u64, ms: u64) -> (Option<RunRef>, Vec<RunEvent>) {
    let (r, mut evs) = run.flow_started(f.kind, now(at));
    let f = FlowEnd {
        started_ms: now(at).wall_ms,
        ..f.clone()
    };
    evs.extend(run.flow_ended(&f, now(at + ms)));
    (r, evs)
}

fn statuses(run: &RecipeRun, at: u64) -> Vec<StepStatus> {
    run.view(now(at)).steps.iter().map(|s| s.status).collect()
}

fn counted(evs: &[RunEvent]) -> Vec<(String, RunRef)> {
    evs.iter()
        .filter_map(|e| match e {
            RunEvent::FlowCounted { flow_id, run_ref } => Some((flow_id.clone(), run_ref.clone())),
            _ => None,
        })
        .collect()
}

fn closed(evs: &[RunEvent]) -> Option<&RunClosed> {
    evs.iter().find_map(|e| match e {
        RunEvent::Closed(c) => Some(c.as_ref()),
        _ => None,
    })
}

fn refused(evs: &[RunEvent]) -> Option<&str> {
    match evs {
        [RunEvent::Refused { message }] => Some(message),
        _ => None,
    }
}

fn part(r: &RunRecord, step_id: &str) -> de1_domain::PartRecord {
    r.parts
        .iter()
        .find_map(|p| match p {
            RunPart::Known(k) if k.step_id == step_id => Some(k.clone()),
            _ => None,
        })
        .unwrap()
}

fn shot_id(r: &RunRecord, step_id: &str) -> Option<String> {
    match part(r, step_id).detail {
        PartDetail::Shot { shot_id, .. } => shot_id,
        _ => None,
    }
}

// ── §3.9's table ──

#[test]
fn a_kept_shot_counts_for_the_next_shot_step_in_order_and_starts_an_armed_run() {
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002")]),
        Value::Null,
    ));
    let (r1, evs) = flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:a"),
        1_000,
        30_000,
    );
    assert!(
        evs.contains(&RunEvent::Started),
        "a group-head shot starts it"
    );
    let r1 = r1.expect("part of the recipe");
    assert_eq!(
        (r1.run_id.as_str(), r1.step_id.as_str()),
        ("run:1", "s_shot0001")
    );
    assert_eq!((r1.step_no, r1.step_count), (1, 2));
    assert_eq!(counted(&evs), vec![("shot:a".to_owned(), r1)]);
    let (r2, evs) = flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        40_000,
        30_000,
    );
    assert_eq!(r2.unwrap().step_id, "s_shot0002");
    let c = closed(&evs).expect("both shots: done");
    assert_eq!(c.record.status, RunStatus::Complete);
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:a"));
    assert_eq!(shot_id(&c.record, "s_shot0002").as_deref(), Some("shot:b"));
}

#[test]
fn a_shot_on_the_previous_profile_is_recorded_tagged_and_the_run_carries_on() {
    let mut run = armed(flat_white());
    let f = FlowEnd {
        previous_profile: true,
        ..ended(MachineSession::Shot, "shot:a")
    };
    flow(&mut run, &f, 0, 30_000);
    let v = run.view(now(30_000));
    assert_eq!(v.phase, RunPhase::Running);
    assert_eq!(v.current.as_deref(), Some("s_milk0001"));
    assert_eq!(
        v.steps[0].note.as_deref(),
        Some("Ran on the previous profile")
    );
    let evs = act(&mut run, RunActionKind::End, 31_000);
    let c = closed(&evs).unwrap();
    assert_eq!(
        part(&c.record, "s_shot0001").detail,
        PartDetail::Shot {
            shot_id: Some("shot:a".into()),
            previous_profile: true
        }
    );
}

#[test]
fn water_counts_only_for_the_current_step_or_the_next_machine_step_after_hand_steps() {
    // Cup-warming water before an americano's shot is outside the recipe,
    // and doesn't start it.
    let mut run = armed(americano());
    let (r, evs) = flow(
        &mut run,
        &ended(MachineSession::Water, "water:warm"),
        0,
        5_000,
    );
    assert_eq!((r, evs), (None, Vec::new()));
    assert_eq!(run.phase(), RunPhase::Armed);
    // After the shot (the flush never runs here) the water counts, and × 3
    // follows the shot as the cup scale weighed it.
    let poured = FlowEnd {
        weighed_g: Some(40.0),
        ..ended(MachineSession::Shot, "shot:a")
    };
    flow(&mut run, &poured, 10_000, 30_000);
    let f = FlowEnd {
        weighed_g: Some(118.0),
        ..ended(MachineSession::Water, "water:a")
    };
    let (r, evs) = flow(&mut run, &f, 50_000, 10_000);
    assert_eq!(r.unwrap().step_id, "s_water001");
    let c = closed(&evs).expect("done");
    assert_eq!(c.record.status, RunStatus::Complete);
    match part(&c.record, "s_water001").detail {
        PartDetail::Water {
            asked_g,
            measured_g,
            ..
        } => {
            assert_eq!(asked_g, Some(120.0), "3 × the 40 g poured");
            assert_eq!(measured_g, Some(118.0));
        }
        other => panic!("{other:?}"),
    }

    // Water never reaches past a machine step still to do.
    let mut run = armed(doc(
        json!([
            shot("s_shot0001"),
            water("s_water001", json!({"mode": "grams", "value": 100}))
        ]),
        Value::Null,
    ));
    act(&mut run, RunActionKind::Start, 0);
    let (r, _) = flow(
        &mut run,
        &ended(MachineSession::Water, "water:a"),
        1_000,
        5_000,
    );
    assert_eq!(r, None);
    assert_eq!(statuses(&run, 6_000)[1], StepStatus::Pending);
}

#[test]
fn a_machine_press_while_a_hand_step_is_current_completes_the_hand_steps_before_it() {
    let mut run = armed(doc(
        json!([
            tap("s_ice00001"),
            steam("s_milk0001"),
            tap("s_stir0001"),
            shot("s_shot0001")
        ]),
        Value::Null,
    ));
    act(&mut run, RunActionKind::Start, 0);
    let (r, evs) = run.flow_started(MachineSession::Shot, now(2_000));
    assert_eq!(r.unwrap().step_id, "s_shot0001");
    assert!(evs.contains(&RunEvent::StepChanged {
        index: 3,
        step_id: "s_shot0001".into()
    }));
    assert_eq!(
        statuses(&run, 2_000),
        vec![
            StepStatus::Done,
            StepStatus::Pending,
            StepStatus::Done,
            StepStatus::Current
        ],
        "the hand steps before it are done; the steam in between is not"
    );
    run.flow_ended(&ended(MachineSession::Shot, "shot:a"), now(30_000));
    assert_eq!(
        run.view(now(30_000)).current.as_deref(),
        Some("s_milk0001"),
        "the steam passed over is next"
    );
}

#[test]
fn steam_counts_for_the_first_steam_step_even_before_the_shot() {
    // A steam-first cortado: the shot stays to do.
    let mut run = armed(flat_white());
    act(&mut run, RunActionKind::Start, 0);
    let (r, evs) = flow(
        &mut run,
        &ended(MachineSession::Steam, "steam:a"),
        1_000,
        30_000,
    );
    assert_eq!(r.unwrap().step_id, "s_milk0001");
    assert_eq!(counted(&evs).len(), 1);
    assert_eq!(
        statuses(&run, 31_000),
        vec![StepStatus::Current, StepStatus::Done]
    );
    let (_, evs) = flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:a"),
        40_000,
        30_000,
    );
    assert_eq!(closed(&evs).unwrap().record.status, RunStatus::Complete);
}

#[test]
fn steam_under_5_s_is_a_purge_and_changes_nothing() {
    let purge = |s: f32| FlowEnd {
        ran_s: Some(s),
        ..ended(MachineSession::Steam, "steam:p")
    };
    // On an armed run, a purge doesn't start it.
    let mut run = armed(flat_white());
    let before = run.view(now(10_000));
    let (_, evs) = flow(&mut run, &purge(4.9), 5_000, 4_900);
    assert!(evs.is_empty());
    assert_eq!(run.view(now(10_000)), before);
    // 5.0 s counts.
    let (_, evs) = flow(&mut run, &purge(5.0), 20_000, 5_000);
    assert!(evs.contains(&RunEvent::Started));
    assert_eq!(statuses(&run, 25_000)[1], StepStatus::Done);
    // A steam with no time is not known to be more than a purge.
    let mut run = armed(flat_white());
    let f = FlowEnd {
        ran_s: None,
        ..ended(MachineSession::Steam, "steam:x")
    };
    assert!(flow(&mut run, &f, 0, 9_000).1.is_empty());
}

/// The step whose values go to the DE1 (§3.6) is the one a steam counts
/// for, and `in_progress` says when its heater may warm.
#[test]
fn the_pending_steam_is_the_step_a_steam_counts_for() {
    let mut second = steam("s_milk0002");
    second["milk"] = json!("oat");
    second["steamS"] = json!(30);
    second["steamTempC"] = json!(150);
    let mut run = armed(doc(
        json!([shot("s_shot0001"), steam("s_milk0001"), second]),
        Value::Null,
    ));
    let first = run.pending_steam().expect("before the shot");
    assert_eq!(first.step_id, "s_milk0001");
    assert_eq!((first.milk_g, first.steam_s), (Some(130.0), None));
    assert_eq!(first.finish_c, 60.0, "no milk named: 60 °C");
    assert!(!first.in_progress, "only armed");

    let _ = flow(
        &mut run,
        &ended(MachineSession::Steam, "steam:a"),
        1_000,
        20_000,
    );
    let next = run.pending_steam().expect("the second");
    assert_eq!(next.step_id, "s_milk0002");
    assert_eq!((next.steam_s, next.steam_temp_c), (Some(30.0), Some(150.0)));
    assert_eq!(next.finish_c, 55.0, "oat");
    assert!(next.in_progress);

    let _ = act(&mut run, RunActionKind::Pause, 40_000);
    assert!(run.pending_steam().is_some_and(|s| s.in_progress), "paused");
    let _ = act(&mut run, RunActionKind::End, 41_000);
    assert!(run.pending_steam().is_none());
}

/// What a run holds on the machine asks this, with no tick to close it.
#[test]
fn a_run_left_alone_is_due_to_time_out_before_its_tick() {
    let mut run = armed(flat_white());
    let limit = de1_domain::RUN_TIMEOUT_MS;
    assert!(!run.timeout_due(now(limit * 2)), "armed never times out");
    let _ = act(&mut run, RunActionKind::Start, 1_000);
    assert!(!run.timeout_due(now(limit + 999)));
    assert!(run.timeout_due(now(limit + 1_000)));
    assert!(closed(&run.tick(now(limit + 1_000))).is_some());
    assert!(!run.timeout_due(now(limit * 3)), "closed");
}

#[test]
fn a_discarded_shot_leaves_its_step_to_do_until_it_is_kept() {
    let mut run = armed(flat_white());
    let f = FlowEnd {
        kept: false,
        ..ended(MachineSession::Shot, "shot:a")
    };
    let (r, evs) = flow(&mut run, &f, 0, 30_000);
    let r = r.unwrap();
    assert!(counted(&evs).is_empty());
    assert_eq!(statuses(&run, 30_000)[0], StepStatus::Current);
    assert!(run.shot_kept("shot:other", now(31_000)).is_empty());
    let evs = run.shot_kept("shot:a", now(32_000));
    assert_eq!(counted(&evs), vec![("shot:a".to_owned(), r)]);
    assert_eq!(statuses(&run, 32_000)[0], StepStatus::Done);
    assert!(run.shot_kept("shot:a", now(33_000)).is_empty(), "once");
}

#[test]
fn a_shot_kept_after_another_took_its_step_counts_for_the_next_shot_step() {
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002")]),
        Value::Null,
    ));
    let discard = FlowEnd {
        kept: false,
        ..ended(MachineSession::Shot, "shot:a")
    };
    flow(&mut run, &discard, 0, 30_000);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        40_000,
        30_000,
    );
    let evs = run.shot_kept("shot:a", now(80_000));
    let c = closed(&evs).unwrap();
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0002");
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:b"));
    assert_eq!(shot_id(&c.record, "s_shot0002").as_deref(), Some("shot:a"));
}

#[test]
fn water_counts_for_the_next_water_step_after_the_current_hand_steps() {
    let grams = || json!({"mode": "grams", "value": 100});
    let mut run = armed(doc(
        json!([
            tap("s_ice00001"),
            tap("s_stir0001"),
            water("s_water001", grams())
        ]),
        Value::Null,
    ));
    act(&mut run, RunActionKind::Start, 0);
    let (r, evs) = flow(
        &mut run,
        &ended(MachineSession::Water, "water:a"),
        1_000,
        5_000,
    );
    assert_eq!(r.unwrap().step_id, "s_water001");
    let c = closed(&evs).expect("the hand steps before it are done too");
    assert_eq!(c.record.status, RunStatus::Complete);

    // It looks forward from the current step, not back at one taken out of
    // the run before it.
    let mut run = armed(doc(
        json!([
            water("s_water001", grams()),
            tap("s_ice00001"),
            water("s_water002", grams())
        ]),
        Value::Null,
    ));
    flow(&mut run, &ended(MachineSession::Water, "water:a"), 0, 5_000);
    act_on(&mut run, RunActionKind::Detach, Some("s_water001"), 6_000);
    assert_eq!(run.view(now(6_000)).current.as_deref(), Some("s_ice00001"));
    let (r, _) = flow(
        &mut run,
        &ended(MachineSession::Water, "water:b"),
        7_000,
        5_000,
    );
    assert_eq!(r.unwrap().step_id, "s_water002");
}

#[test]
fn a_shot_counts_for_the_step_its_start_claimed_even_if_an_earlier_one_reopens() {
    // Taking the first shot out of the run while the second runs: the
    // second still lands where its row's RunRef says.
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002")]),
        Value::Null,
    ));
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    let (r, _) = run.flow_started(MachineSession::Shot, now(40_000));
    assert_eq!(r.as_ref().unwrap().step_id, "s_shot0002");
    act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 50_000);
    let evs = run.flow_ended(&ended(MachineSession::Shot, "shot:b"), now(70_000));
    assert_eq!(counted(&evs), vec![("shot:b".to_owned(), r.unwrap())]);
    assert_eq!(run.view(now(70_000)).current.as_deref(), Some("s_shot0001"));
}

#[test]
fn a_machine_step_a_shot_passes_over_is_pending_while_the_shot_runs() {
    let mut run = armed(doc(
        json!([steam("s_milk0001"), shot("s_shot0001")]),
        Value::Null,
    ));
    act(&mut run, RunActionKind::Start, 0);
    run.flow_started(MachineSession::Shot, now(1_000));
    assert_eq!(
        statuses(&run, 2_000),
        vec![StepStatus::Pending, StepStatus::Current],
        "one current step"
    );
}

#[test]
fn a_new_shot_after_back_replaces_the_old_one_and_is_marked_redone() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    act(&mut run, RunActionKind::Back, 31_000);
    assert_eq!(statuses(&run, 31_000)[0], StepStatus::Current);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        40_000,
        30_000,
    );
    assert_eq!(statuses(&run, 70_000)[0], StepStatus::Redone);
    let evs = act(&mut run, RunActionKind::End, 80_000);
    let c = closed(&evs).unwrap();
    assert_eq!(part(&c.record, "s_shot0001").status, PartStatus::Redone);
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:b"));
}

// ── Start from the runner (§3.7, M4) ──

fn start(run: &RecipeRun, step: &str) -> Result<MachineSession, String> {
    run.start_flow(&RunAction {
        run_id: run.run_id().to_owned(),
        step_id: Some(step.to_owned()),
        action: RunActionKind::StartMachine,
    })
}

/// A Start names the machine step a flow would count for now; anything
/// else is refused and starts nothing. The run only moves on the flow.
#[test]
fn a_start_is_for_the_machine_step_a_flow_would_count_for() {
    let mut run = armed(americano());
    assert_eq!(start(&run, "s_shot0001"), Ok(MachineSession::Shot));
    assert!(start(&run, "s_water001").is_err(), "the shot comes first");
    assert!(
        start(&run, "s_flush001").is_err(),
        "a flush isn't a flow step"
    );
    assert!(start(&run, "s_nothere1").is_err());
    let stale = RunAction {
        run_id: "run:other".into(),
        step_id: Some("s_shot0001".into()),
        action: RunActionKind::StartMachine,
    };
    assert!(run.start_flow(&stale).is_err());
    let not_start = RunAction {
        action: RunActionKind::Next,
        ..stale
    };
    assert!(run.start_flow(&not_start).is_err());
    // The action itself never moves the run.
    let evs = act_on(
        &mut run,
        RunActionKind::StartMachine,
        Some("s_shot0001"),
        500,
    );
    assert!(refused(&evs).is_some());
    assert_eq!(run.phase(), RunPhase::Armed);
    // With the shot running, nothing else starts; then the water.
    let (claim, _) = run.flow_started_claim(MachineSession::Shot, now(1_000));
    assert_eq!(
        start(&run, "s_shot0001").unwrap_err(),
        "The machine is already running a step"
    );
    run.flow_lost_claimed(&claim.unwrap(), MachineSession::Shot);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:a"),
        2_000,
        30_000,
    );
    act_on(&mut run, RunActionKind::Skip, Some("s_flush001"), 40_000);
    assert_eq!(start(&run, "s_water001"), Ok(MachineSession::Water));
    assert!(start(&run, "s_shot0001").is_err(), "already done");
    act(&mut run, RunActionKind::Pause, 41_000);
    assert_eq!(
        start(&run, "s_water001").unwrap_err(),
        "It's paused \u{b7} Resume first"
    );
    // Only the step the card shows: steam that a press could count
    // before the shot isn't started from the shot's card.
    let run = armed(flat_white());
    assert!(start(&run, "s_milk0001").is_err());
    // Steam takes a tap of its own, once the recipe has started (#856).
    let mut run = armed(doc(
        json!([steam("s_milk0001"), shot("s_shot0001")]),
        Value::Null,
    ));
    assert_eq!(
        start(&run, "s_milk0001").unwrap_err(),
        "Start the recipe first, then the steam"
    );
    act(&mut run, RunActionKind::Start, 500);
    assert_eq!(start(&run, "s_milk0001"), Ok(MachineSession::Steam));
    // A parked run starts nothing.
    let mut run = armed(flat_white());
    let _ = run.de1_slept();
    assert_eq!(
        start(&run, "s_shot0001").unwrap_err(),
        "The DE1 slept \u{b7} Arm the recipe again"
    );
}

// ── LinkLost ──

#[test]
fn a_link_lost_mid_shot_leaves_the_step_unconfirmed_until_its_record_settles_it() {
    let mut run = armed(flat_white());
    let (r, _) = run.flow_started(MachineSession::Shot, now(0));
    run.link_lost();
    let v = run.view(now(10_000));
    assert_eq!(v.steps[0].status, StepStatus::Unconfirmed);
    assert_eq!(
        v.steps[0].note.as_deref(),
        Some("Lost the DE1 during the shot")
    );
    assert!(v.steps[0].actions.mark_done && v.steps[0].actions.redo && v.steps[0].actions.skip);
    assert!(!v.steps[0].actions.next);
    assert!(refused(&act(&mut run, RunActionKind::Next, 11_000)).is_some());
    // The last-shot record after the reconnect: no start seen, it settles
    // the step it was stamped for.
    let evs = run.flow_ended(&ended(MachineSession::Shot, "shot:a"), now(60_000));
    assert_eq!(counted(&evs), vec![("shot:a".to_owned(), r.unwrap())]);
    assert_eq!(
        statuses(&run, 60_000),
        vec![StepStatus::Done, StepStatus::Current]
    );
}

#[test]
fn an_unconfirmed_step_is_settled_by_mark_done_redo_or_skip() {
    let lost = || {
        let mut run = armed(flat_white());
        run.flow_started(MachineSession::Shot, now(0));
        run.link_lost();
        run
    };
    let mut run = lost();
    act(&mut run, RunActionKind::MarkDone, 5_000);
    assert_eq!(
        statuses(&run, 5_000),
        vec![StepStatus::Done, StepStatus::Current]
    );
    let c = act(&mut run, RunActionKind::End, 6_000);
    let c = closed(&c).unwrap();
    assert_eq!(part(&c.record, "s_shot0001").status, PartStatus::Done);
    assert_eq!(
        shot_id(&c.record, "s_shot0001"),
        None,
        "with what was recorded"
    );

    let mut run = lost();
    act(&mut run, RunActionKind::Redo, 5_000);
    assert_eq!(statuses(&run, 5_000)[0], StepStatus::Current);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        10_000,
        30_000,
    );
    assert_eq!(statuses(&run, 40_000)[0], StepStatus::Redone);

    let mut run = lost();
    act(&mut run, RunActionKind::Skip, 5_000);
    assert_eq!(statuses(&run, 5_000)[0], StepStatus::Skipped);

    // Ended while unconfirmed, the record says so.
    let mut run = lost();
    let evs = act(&mut run, RunActionKind::End, 5_000);
    assert_eq!(
        part(&closed(&evs).unwrap().record, "s_shot0001").status,
        PartStatus::Unconfirmed
    );
}

#[test]
fn the_next_shot_takes_a_step_the_de1_lost() {
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002")]),
        Value::Null,
    ));
    run.flow_started(MachineSession::Shot, now(0));
    run.link_lost();
    let (r, _) = flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        60_000,
        30_000,
    );
    assert_eq!(r.unwrap().step_id, "s_shot0001");
    assert_eq!(
        statuses(&run, 90_000),
        vec![StepStatus::Done, StepStatus::Current]
    );
}

#[test]
fn while_the_machine_runs_a_step_it_cant_be_skipped_or_left() {
    let mut run = armed(flat_white());
    run.flow_started(MachineSession::Shot, now(0));
    let v = run.view(now(1_000));
    assert!(!v.steps[0].actions.skip && !v.steps[0].actions.back);
    for k in [RunActionKind::Skip, RunActionKind::Back] {
        assert_eq!(
            refused(&act(&mut run, k, 1_000)),
            Some("The machine is running this step"),
            "{k:?}"
        );
    }
}

#[test]
fn ending_during_a_shot_leaves_its_step_unconfirmed_and_its_end_changes_nothing() {
    let mut run = armed(flat_white());
    let (r, _) = run.flow_started(MachineSession::Shot, now(0));
    let evs = act(&mut run, RunActionKind::End, 10_000);
    let c = closed(&evs).unwrap();
    assert_eq!(c.record.id, r.unwrap().run_id);
    assert_eq!(
        part(&c.record, "s_shot0001").status,
        PartStatus::Unconfirmed
    );
    assert!(
        run.flow_ended(&ended(MachineSession::Shot, "shot:a"), now(30_000))
            .is_empty()
    );
}

// ── Redo and "Not part of this recipe" ──

#[test]
fn a_redone_shot_replaces_the_old_one_and_is_marked_redone() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 31_000);
    assert_eq!(
        statuses(&run, 31_000),
        vec![StepStatus::Current, StepStatus::Pending]
    );
    let (r, _) = flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        40_000,
        30_000,
    );
    assert_eq!(r.unwrap().step_id, "s_shot0001");
    let evs = act(&mut run, RunActionKind::End, 80_000);
    let c = closed(&evs).unwrap();
    assert_eq!(part(&c.record, "s_shot0001").status, PartStatus::Redone);
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:b"));
}

#[test]
fn not_part_of_this_recipe_lasts_60_s_and_puts_the_step_back() {
    let setup = || {
        let mut run = armed(flat_white());
        flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
        run
    };
    let mut run = setup();
    let offer = run.view(now(30_000)).detach_offer.unwrap();
    assert_eq!(offer.step_id, "s_shot0001");
    assert_eq!(offer.until_ms, WALL0 + 30_000 + DETACH_WINDOW_MS);
    assert_eq!(run.next_wake_ms(), Some(30_000 + DETACH_WINDOW_MS));
    let evs = act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 89_900);
    assert_eq!(
        evs,
        vec![RunEvent::Detached {
            run_id: "run:1".into(),
            step_id: "s_shot0001".into(),
            flow_id: Some("shot:a".into()),
            closed: false,
        }]
    );
    assert_eq!(
        statuses(&run, 89_900),
        vec![StepStatus::Pending, StepStatus::Current]
    );
    assert_eq!(run.view(now(89_900)).detach_offer, None);
    // Steamed, then the shot again: back to the shot, then done.
    flow(
        &mut run,
        &ended(MachineSession::Steam, "steam:a"),
        90_000,
        30_000,
    );
    assert_eq!(
        run.view(now(120_000)).current.as_deref(),
        Some("s_shot0001")
    );

    let mut run = setup();
    assert!(
        refused(&act_on(
            &mut run,
            RunActionKind::Detach,
            Some("s_shot0001"),
            90_000
        ))
        .is_some()
    );
    assert_eq!(statuses(&run, 90_000)[0], StepStatus::Done);
    let mut run = setup();
    run.tick(now(90_000));
    assert_eq!(
        run.view(now(90_000)).detach_offer,
        None,
        "the tick clears it"
    );
}

#[test]
fn the_done_card_offers_not_part_of_this_recipe_for_the_run_that_closed() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    let (_, evs) = flow(
        &mut run,
        &ended(MachineSession::Steam, "steam:a"),
        40_000,
        30_000,
    );
    assert!(closed(&evs).is_some());
    assert_ne!(run.run_id(), "run:1", "armed for the next cup");
    let offer = run.view(now(70_000)).detach_offer.unwrap();
    assert_eq!(
        (offer.run_id.as_str(), offer.step_id.as_str()),
        ("run:1", "s_milk0001")
    );
    let a = RunAction {
        run_id: "run:1".into(),
        step_id: Some("s_milk0001".into()),
        action: RunActionKind::Detach,
    };
    assert_eq!(
        run.action(&a, now(129_000)),
        vec![RunEvent::Detached {
            run_id: "run:1".into(),
            step_id: "s_milk0001".into(),
            flow_id: Some("steam:a".into()),
            closed: true,
        }]
    );
    assert_eq!(run.phase(), RunPhase::Armed, "the next cup is untouched");
}

// ── Parking (§3.12) ──

#[test]
fn an_armed_recipe_that_needs_the_de1_parks_when_it_sleeps() {
    let cup = ResolveCup {
        dose_g: Some(20.0),
        ..ResolveCup::default()
    };
    let mut run = RecipeRun::arm(
        flat_white(),
        RunArm {
            cup,
            ..RunArm::default()
        },
        "run:1".into(),
        now(0),
    );
    assert_eq!(run.de1_slept(), vec![RunEvent::Parked]);
    let v = run.view(now(1_000));
    assert_eq!((v.phase, v.current), (RunPhase::Parked, None));
    assert_eq!(v.holds, de1_domain::RunHolds::default());
    // A flow while parked is a plain shot.
    assert_eq!(
        flow(
            &mut run,
            &ended(MachineSession::Shot, "shot:a"),
            2_000,
            30_000
        ),
        (None, Vec::new())
    );
    assert!(refused(&act_on(&mut run, RunActionKind::Start, None, 40_000)).is_some());
    // A tap arms it again, with a new run id and this cup's one-offs.
    run.arm_again(now(50_000));
    assert_eq!(run.phase(), RunPhase::Armed);
    assert_ne!(run.run_id(), "run:1");
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        60_000,
        30_000,
    );
    let evs = act(&mut run, RunActionKind::End, 100_000);
    let c = closed(&evs).unwrap();
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:b"));
}

#[test]
fn only_an_armed_run_that_needs_the_de1_parks() {
    let mut hand = armed(doc(json!([tap("s_ice00001")]), Value::Null));
    assert!(hand.de1_slept().is_empty());
    assert_eq!(hand.phase(), RunPhase::Armed);
    let mut live = armed(flat_white());
    act(&mut live, RunActionKind::Start, 0);
    assert!(live.de1_slept().is_empty());
    assert_eq!(live.phase(), RunPhase::Running);
}

// ── Snapshot and resume (§3.14, M10) ──

fn resumed(run: &RecipeRun, saved: RunNow, at: RunNow, slept: bool) -> (RecipeRun, Vec<RunEvent>) {
    RecipeRun::resume(
        run.snapshot(saved),
        at,
        ResumeFacts {
            de1_slept: slept,
            ..Default::default()
        },
    )
    .unwrap()
}

/// `ms` later on the wall clock, with the monotonic clock restarted at
/// `base`.
fn later(saved: RunNow, ms: u64, base: u64) -> RunNow {
    RunNow {
        mono_ms: base,
        wall_ms: saved.wall_ms + ms,
    }
}

#[test]
fn a_web_reload_and_an_android_restart_give_the_same_elapsed_time() {
    let mut run = armed(doc(
        json!([{"id": "s_steep001", "kind": "steep", "durationS": 600}]),
        json!({"method": "aeropress", "doseG": 15, "water": {"mode": "grams", "value": 250}}),
    ));
    act(&mut run, RunActionKind::Start, 1_000);
    let saved = now(61_000);
    for base in [0, 5_000_000_000] {
        let at = later(saved, 30_000, base);
        let (r, evs) = resumed(&run, saved, at, false);
        assert!(evs.is_empty(), "{evs:?}");
        let v = r.view(at);
        assert_eq!(v.clock.elapsed_ms, 90_000, "base {base}");
        assert!(v.clock.running);
        assert_eq!(
            r.next_wake_ms().map(|w| w - base),
            Some(600_000 - 90_000 - 3_000),
            "the approach cue, 3 s before the end"
        );
    }
}

#[test]
fn a_paused_run_stays_paused_across_the_gap() {
    let mut run = armed(doc(json!([tap("s_ice00001")]), Value::Null));
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Pause, 10_000);
    let saved = now(20_000);
    let at = later(saved, 5 * 60_000, 0);
    let (r, _) = resumed(&run, saved, at, false);
    let v = r.view(at);
    assert_eq!(
        (v.phase, v.clock.elapsed_ms, v.clock.running),
        (RunPhase::Paused, 10_000, false)
    );
}

#[test]
fn resumed_past_the_timeout_ends_partial_timed_out_while_closed() {
    let mut run = armed(flat_white());
    act(&mut run, RunActionKind::Start, 0);
    let saved = now(60_000);
    let (r, evs) = resumed(&run, saved, later(saved, RUN_TIMEOUT_MS, 0), false);
    let c = closed(&evs).expect("timed out");
    assert_eq!(c.record.status, RunStatus::Partial);
    assert_eq!(
        c.record.end_reason.as_deref(),
        Some(end_reason::TIMED_OUT_CLOSED)
    );
    assert_eq!(r.phase(), RunPhase::Ended);
    // Short of it, the run carries on.
    let (r, evs) = resumed(&run, saved, later(saved, RUN_TIMEOUT_MS - 60_001, 0), false);
    assert!(evs.is_empty());
    assert_eq!(r.phase(), RunPhase::Running);
}

#[test]
fn resumed_mid_steep_it_runs_on_and_a_timer_that_ended_in_the_gap_ends_with_no_cue() {
    let cold = doc(
        json!([
            {"id": "s_steep001", "kind": "steep", "durationS": 43_200},
            {"id": "s_strain01", "kind": "steep", "durationS": 60},
            tap("s_serve001")
        ]),
        json!({"method": "coldbrew", "doseG": 100, "water": {"mode": "grams", "value": 1000}}),
    );
    let mut run = armed(cold);
    act(&mut run, RunActionKind::Start, 0);
    let saved = now(3_600_000);
    // Mid-steep: running, nothing ends.
    let (r, evs) = resumed(&run, saved, later(saved, 3_600_000, 0), false);
    assert!(evs.is_empty());
    assert_eq!(
        r.view(later(saved, 3_600_000, 0)).current.as_deref(),
        Some("s_steep001")
    );
    // Past the steep's end: it ends now, with no cue, and the next step's
    // timer starts now; within 20 minutes of the steep's end, no timeout.
    let at = later(saved, 43_200_000 - 3_600_000 + 10 * 60_000, 0);
    let (r, evs) = resumed(&run, saved, at, false);
    assert!(
        evs.iter()
            .all(|e| !matches!(e, RunEvent::Cue { .. } | RunEvent::Closed(_))),
        "{evs:?}"
    );
    assert!(evs.contains(&RunEvent::StepChanged {
        index: 1,
        step_id: "s_strain01".into()
    }));
    assert_eq!(r.view(at).step_clock.unwrap().remaining_ms, 60_000);
    // A second before the steep's end: the open run would cue the
    // approach; nobody is there to hear it at resume.
    let near = later(saved, 43_200_000 - 3_600_000 - 1_000, 0);
    let mut open = run.clone();
    let cued = open.tick(now(43_200_000 - 1_000));
    assert!(
        cued.iter().any(|e| matches!(e, RunEvent::Cue { .. })),
        "{cued:?}"
    );
    let (_, evs) = resumed(&run, saved, near, false);
    assert!(
        evs.iter().all(|e| !matches!(e, RunEvent::Cue { .. })),
        "{evs:?}"
    );
}

#[test]
fn a_group_head_shot_while_crema_was_closed_finds_its_step() {
    let run = armed(flat_white());
    let saved = now(0);
    let at = later(saved, 120_000, 0);
    let (mut r, _) = resumed(&run, saved, at, false);
    let evs = r.flow_ended(&ended(MachineSession::Shot, "shot:a"), at);
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0001");
    assert!(evs.contains(&RunEvent::Started));
    assert_eq!(run.run_id(), r.run_id());
}

#[test]
fn resumed_armed_after_the_de1_slept_it_parks_and_never_starts() {
    let run = armed(flat_white());
    let saved = now(0);
    let (r, evs) = resumed(&run, saved, later(saved, 1_000, 0), true);
    assert_eq!(evs, vec![RunEvent::Parked]);
    assert_eq!(r.phase(), RunPhase::Parked);
    let (r, evs) = resumed(&run, saved, later(saved, 1_000, 0), false);
    assert!(evs.is_empty());
    assert_eq!(r.phase(), RunPhase::Armed);
}

#[test]
fn a_flow_running_at_the_snapshot_is_unconfirmed_at_resume() {
    let mut run = armed(flat_white());
    run.flow_started(MachineSession::Shot, now(0));
    let saved = now(10_000);
    let at = later(saved, 5_000, 0);
    let (r, _) = resumed(&run, saved, at, false);
    assert_eq!(statuses(&r, 0)[0], StepStatus::Unconfirmed);
}

#[test]
fn a_snapshot_this_build_didnt_write_is_refused() {
    let run = armed(flat_white());
    let mut v = run.snapshot(now(0));
    v["v"] = json!(2);
    assert!(RecipeRun::resume(v, now(0), ResumeFacts::default()).is_err());
    assert!(RecipeRun::resume(json!({"v": 1}), now(0), ResumeFacts::default()).is_err());
    let mut v = run.snapshot(now(0));
    v["run"]["current"] = json!(9);
    assert!(RecipeRun::resume(v, now(0), ResumeFacts::default()).is_err());
}

#[test]
fn a_resumed_run_armed_again_keeps_the_callers_clock() {
    let mut run = armed(doc(
        json!([{"id": "s_wait0001", "kind": "wait", "durationS": 60}]),
        Value::Null,
    ));
    act(&mut run, RunActionKind::Start, 0);
    let saved = now(10_000);
    let at = later(saved, 1_000, 0);
    let (mut r, _) = resumed(&run, saved, at, false);
    act(&mut r, RunActionKind::End, 0);
    r.arm_again(RunNow {
        mono_ms: 2_000,
        wall_ms: at.wall_ms + 2_000,
    });
    act_on(&mut r, RunActionKind::Start, None, 3_000);
    assert_eq!(
        r.next_wake_ms(),
        Some(3_000 + 60_000 - 3_000),
        "the wait's approach cue, on the caller's clock"
    );
}

// ── Properties ──

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick(&mut self, n: usize) -> usize {
        usize::try_from(self.below(u64::try_from(n).unwrap())).unwrap()
    }
}

fn mixed() -> RecipeDoc {
    doc(
        json!([
            tap("s_ice00001"),
            shot("s_shot0001"),
            steam("s_milk0001"),
            {"id": "s_wait0001", "kind": "wait", "durationS": 20},
            shot("s_shot0002"),
            water("s_water001", json!({"mode": "timesShot", "value": 2})),
            {"id": "s_flush001", "group": "machine", "kind": "flush"},
            tap("s_stir0001")
        ]),
        Value::Null,
    )
}

fn flow_kind(rule: &de1_domain::EndRule) -> Option<MachineSession> {
    match rule {
        de1_domain::EndRule::MachineSession { session, .. } => Some(*session),
        _ => None,
    }
}

/// What a random input was, for the properties that follow flows.
#[derive(Debug, Clone)]
enum Op {
    Started(MachineSession, Option<RunRef>),
    Ended(FlowEnd),
    Lost,
    Action(RunActionKind),
    Other,
}

/// One random input to a run, `at` ms in on the wall clock; `clock` gives
/// the time on the caller's clocks. Flow ids are `flow:<k>`, or now and
/// then an earlier one again (a record delivered twice).
fn step(
    run: &mut RecipeRun,
    r: &mut Rng,
    at: u64,
    k: u64,
    clock: &dyn Fn(u64) -> RunNow,
) -> Vec<RunEvent> {
    step_op(run, r, at, k, clock).0
}

fn step_op(
    run: &mut RecipeRun,
    r: &mut Rng,
    at: u64,
    k: u64,
    clock: &dyn Fn(u64) -> RunNow,
) -> (Vec<RunEvent>, Op) {
    let kinds = [
        MachineSession::Shot,
        MachineSession::Steam,
        MachineSession::Water,
    ];
    let t = clock(at);
    let other = |evs: Vec<RunEvent>| (evs, Op::Other);
    match r.below(14) {
        0..=1 => {
            let kind = kinds[r.pick(3)];
            let (rr, evs) = run.flow_started(kind, t);
            (evs, Op::Started(kind, rr))
        }
        2..=4 => {
            let kind = kinds[r.pick(3)];
            let id = if r.below(4) == 0 { r.below(k + 1) } else { k };
            let f = FlowEnd {
                kind,
                id: format!("flow:{id}"),
                kept: r.below(4) != 0,
                ran_s: [None, Some(4.9), Some(5.0), Some(30.0)][r.pick(4)],
                weighed_g: (r.below(2) == 0).then_some(36.0),
                finish_measured_c: None,
                steam_ran: None,
                previous_profile: r.below(5) == 0,
                started_ms: t.wall_ms.saturating_sub(r.below(90_000)),
            };
            (run.flow_ended(&f, t), Op::Ended(f))
        }
        5 => (run.link_lost(), Op::Lost),
        6 => other(run.shot_kept(&format!("flow:{}", r.below(k + 1)), t)),
        7 => other(run.tick(t)),
        8 => {
            let ks = [
                RunActionKind::Start,
                RunActionKind::Next,
                RunActionKind::Skip,
                RunActionKind::Back,
                RunActionKind::Redo,
                RunActionKind::MarkDone,
                RunActionKind::End,
                RunActionKind::Pause,
                RunActionKind::Resume,
            ];
            let kind = ks[r.pick(ks.len())];
            let v = run.view(t);
            let id = match kind {
                RunActionKind::Redo => v
                    .steps
                    .iter()
                    .find(|s| s.actions.redo)
                    .map(|s| s.id.clone())
                    .or(v.current),
                _ => v.current,
            };
            let a = RunAction {
                run_id: run.run_id().to_owned(),
                step_id: id,
                action: kind,
            };
            (run.action(&a, t), Op::Action(kind))
        }
        9 => other(match run.view(t).detach_offer {
            Some(o) => run.action(
                &RunAction {
                    run_id: o.run_id,
                    step_id: Some(o.step_id),
                    action: RunActionKind::Detach,
                },
                t,
            ),
            None => Vec::new(),
        }),
        10 => {
            run.arm_again(t);
            other(Vec::new())
        }
        11 => other(run.de1_slept()),
        _ => other(run.reading(
            &RunReading {
                role: DeviceRole::CupScale,
                weight_g: 30.0,
                flow_g_s: None,
            },
            t,
        )),
    }
}

fn done(s: StepStatus) -> bool {
    matches!(s, StepStatus::Done | StepStatus::Redone)
}

/// M7: a flow is held by at most one step, the one its last `FlowCounted`
/// named; it counts only for a step of its own kind, and never completes
/// another machine step; with nothing counted, no machine step becomes done
/// except by Mark done.
#[test]
fn every_flow_is_held_by_at_most_one_step_its_run_ref_names() {
    let d = mixed();
    for seed in 1..=1500_u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut run = armed(mixed());
        let mut at = 0;
        // flow id → the RunRef its last FlowCounted carried.
        let mut refs: std::collections::BTreeMap<String, RunRef> = Default::default();
        // Steps done at some point in this run.
        let mut ever_done = std::collections::BTreeSet::new();
        // Each run's arm time on the wall clock, and the flow this run's
        // start claimed, as far as the inputs show.
        let mut armed_wall: std::collections::BTreeMap<String, u64> =
            [(run.run_id().to_owned(), now(0).wall_ms)].into();
        let mut claim: Option<(MachineSession, String)> = None;
        for k in 0..120 {
            at += r.below(40_000);
            let before = run.view(now(at));
            let run_before = run.run_id().to_owned();
            let phase_before = run.phase();
            let (evs, op) = step_op(&mut run, &mut r, at, k, &now);
            // A flow counts in the run its start claimed, or, unclaimed, in
            // a run armed before it started: never one from another run or
            // from while parked.
            if let (Op::Ended(f), Some((_, rr))) = (&op, counted(&evs).first()) {
                let claimed = claim
                    .as_ref()
                    .is_some_and(|(kind, id)| *kind == f.kind && *id == rr.run_id);
                assert!(
                    claimed || f.started_ms >= armed_wall[&rr.run_id],
                    "seed {seed}: {} started before run {} was armed",
                    f.id,
                    rr.run_id
                );
            }
            match &op {
                Op::Started(kind, rr) => claim = rr.as_ref().map(|rr| (*kind, rr.run_id.clone())),
                Op::Ended(f) if claim.as_ref().is_some_and(|(kind, _)| *kind == f.kind) => {
                    claim = None;
                }
                Op::Lost => claim = None,
                _ => {}
            }
            if closed(&evs).is_some()
                || run.run_id() != run_before
                || (run.phase() == RunPhase::Parked && phase_before != RunPhase::Parked)
            {
                claim = None;
            }
            armed_wall
                .entry(run.run_id().to_owned())
                .or_insert(now(at).wall_ms);
            let after = statuses(&run, at);
            let same_run = run.run_id() == run_before;
            let counts = counted(&evs);
            assert!(counts.len() <= 1, "seed {seed}: one flow at a time");
            let held_by = counts.first().map(|(_, rr)| (rr.step_no - 1) as usize);
            if let Some((id, rr)) = counts.first() {
                assert_eq!(rr.run_id, run_before, "seed {seed}");
                let i = (rr.step_no - 1) as usize;
                assert_eq!(d.steps[i].id, rr.step_id, "seed {seed}");
                assert!(
                    flow_kind(&before.steps[i].ends.rule).is_some(),
                    "seed {seed}: counted for a hand step"
                );
                refs.insert(id.clone(), rr.clone());
            }
            if !same_run {
                ever_done.clear();
            }
            if same_run {
                for (j, (b, s)) in before.steps.iter().zip(&after).enumerate() {
                    let machine = flow_kind(&b.ends.rule).is_some();
                    // Closing, or skipping a repeat of the current step,
                    // restores its held result (§3.10).
                    let held = ever_done.contains(&j)
                        && (closed(&evs).is_some()
                            || (matches!(op, Op::Action(RunActionKind::Skip))
                                && before.current.as_deref() == Some(b.id.as_str())));
                    if machine && !done(b.status) && done(*s) && Some(j) != held_by && !held {
                        assert_eq!(
                            b.status,
                            StepStatus::Unconfirmed,
                            "seed {seed}: {} done with no flow of its own",
                            b.id
                        );
                    }
                }
            }
            for (j, s) in after.iter().enumerate() {
                if done(*s) {
                    ever_done.insert(j);
                }
            }
            if let Some(c) = closed(&evs) {
                let mut held = std::collections::BTreeSet::new();
                for p in &c.record.parts {
                    let RunPart::Known(k) = p else { continue };
                    if let PartDetail::Shot {
                        shot_id: Some(id), ..
                    } = &k.detail
                    {
                        assert!(
                            matches!(k.status, PartStatus::Done | PartStatus::Redone),
                            "seed {seed}: {id} linked to an unfinished step"
                        );
                        assert!(held.insert(id.clone()), "seed {seed}: {id} held twice");
                        let rr = refs.get(id).expect("counted before it is held");
                        assert_eq!(
                            (rr.run_id.as_str(), rr.step_id.as_str()),
                            (c.record.id.as_str(), k.step_id.as_str()),
                            "seed {seed}: its RunRef names another part"
                        );
                    }
                }
            }
        }
    }
}

/// A purge, or any flow that isn't part of the recipe, leaves the run as it
/// was.
#[test]
fn a_flow_that_doesnt_count_changes_nothing() {
    for seed in 1..=500_u64 {
        let mut r = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
        let mut run = armed(mixed());
        let mut at = 0;
        for k in 0..60 {
            at += r.below(30_000);
            step(&mut run, &mut r, at, k, &now);
            let mut probe = run.clone();
            probe.link_lost();
            let before = probe.view(now(at + 1));
            let purge = FlowEnd {
                ran_s: Some(4.9),
                ..ended(MachineSession::Steam, "steam:purge")
            };
            let (_, mut evs) = probe.flow_started(MachineSession::Steam, now(at));
            evs.extend(probe.flow_ended(&purge, now(at + 1)));
            assert!(evs.is_empty(), "seed {seed}: {evs:?}");
            assert_eq!(probe.view(now(at + 1)), before, "seed {seed}");
        }
    }
}

/// M10: a snapshot resumed after a gap (none, minutes, or past the
/// timeout), on a monotonic clock that restarted (at 0, or far ahead), and
/// with the DE1 asleep or not, carries on as the run that stayed open and
/// saw the same: the link lost, a tick at the resume, and the sleep. The
/// same events and views from then on; the live series restarts, and
/// resume's own tick drops cues.
#[test]
fn a_resumed_run_carries_on_as_if_it_was_never_closed() {
    for seed in 1..=800_u64 {
        let mut r = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let mut a = armed(mixed());
        let mut at = 0;
        let cut = 5 + r.below(40);
        let mut b: Option<RecipeRun> = None;
        let mut cut_at = 0;
        let base = r.below(2) * 7_000_000_000;
        for k in 0..70 {
            at += r.below(30_000);
            if k == cut {
                let saved = now(at);
                let gap = [0, 0, 90_000, 600_000, RUN_TIMEOUT_MS + 1][r.pick(5)];
                let slept = r.below(3) == 0;
                at += gap;
                cut_at = at;
                let snap = a.snapshot(saved);
                a.link_lost();
                let (resumed, evs) = RecipeRun::resume(
                    snap,
                    RunNow {
                        mono_ms: base,
                        wall_ms: WALL0 + at,
                    },
                    ResumeFacts {
                        de1_slept: slept,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert!(!evs.contains(&RunEvent::Started), "seed {seed}");
                let mut mine = a.tick(now(at));
                mine.retain(|e| !matches!(e, RunEvent::Cue { .. }));
                if slept {
                    mine.extend(a.de1_slept());
                }
                assert_eq!(comparable(&mine), comparable(&evs), "seed {seed}: resume");
                b = Some(resumed);
            }
            let clock_b = |t: u64| RunNow {
                mono_ms: base + (t - cut_at),
                wall_ms: WALL0 + t,
            };
            let mut ra = Rng(r.0);
            let ea = step(&mut a, &mut ra, at, k, &now);
            if let Some(rb) = &mut b {
                let mut rb_rng = Rng(r.0);
                let eb = step(rb, &mut rb_rng, at, k, &clock_b);
                assert_eq!(comparable(&ea), comparable(&eb), "seed {seed} step {k}");
                assert_eq!(
                    view_json(&a, now(at)),
                    view_json(rb, clock_b(at)),
                    "seed {seed} step {k}"
                );
            }
            r = ra;
        }
    }
}

/// The view as JSON with the minted run ids taken out and the wake time on
/// the wall clock's terms.
fn view_json(run: &RecipeRun, t: RunNow) -> Value {
    let mut v = serde_json::to_value(run.view(t)).unwrap();
    v["runId"] = Value::Null;
    if !v["done"].is_null() {
        v["done"]["runId"] = Value::Null;
    }
    if !v["detachOffer"].is_null() {
        v["detachOffer"]["runId"] = Value::Null;
    }
    v["nextWakeMs"] = run.next_wake_ms().map_or(Value::Null, |w| {
        json!(i128::from(w) - i128::from(t.mono_ms))
    });
    v
}

/// Events with what a snapshot doesn't carry taken out (the live series)
/// and the minted run ids masked.
fn comparable(evs: &[RunEvent]) -> Vec<String> {
    evs.iter()
        .filter(|e| !matches!(e, RunEvent::Sample(_)))
        .map(|e| match e {
            RunEvent::Closed(c) => {
                let mut v = serde_json::to_value(&c.record).unwrap();
                v["id"] = Value::Null;
                if v["endReason"] == json!(end_reason::TIMED_OUT_CLOSED) {
                    v["endReason"] = json!(end_reason::TIMED_OUT);
                }
                format!(
                    "closed {v} {:?} {} {:?}",
                    c.series.stage_marks, c.duration_ms, c.final_weight_g
                )
            }
            RunEvent::FlowCounted { flow_id, run_ref } => {
                format!("counted {flow_id} {} {}", run_ref.step_id, run_ref.step_no)
            }
            RunEvent::Detached {
                step_id,
                flow_id,
                closed,
                ..
            } => format!("detached {step_id} {flow_id:?} {closed}"),
            other => format!("{other:?}"),
        })
        .collect()
}

// ── review-951: flows from outside the run, held results, the poured yield ──

/// A flow end whose start this run didn't claim, `started` ms in.
fn ended_at(kind: MachineSession, id: &str, started: u64) -> FlowEnd {
    FlowEnd {
        started_ms: now(started).wall_ms,
        ..ended(kind, id)
    }
}

fn weighed(id: &str, g: f32) -> FlowEnd {
    FlowEnd {
        weighed_g: Some(g),
        ..ended(MachineSession::Shot, id)
    }
}

/// R1: steam on the last cup's Steam step can't be skipped while it runs,
/// and steam from a cup that closed never counts for the next one.
#[test]
fn steam_from_the_cup_that_closed_never_counts_for_the_next_cup() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    let (r, _) = run.flow_started(MachineSession::Steam, now(40_000));
    assert_eq!(r.unwrap().step_id, "s_milk0001");
    // Skip, Back and Redo wait for the steam's end.
    for kind in [
        RunActionKind::Skip,
        RunActionKind::Back,
        RunActionKind::Redo,
    ] {
        let evs = act_on(&mut run, kind, Some("s_milk0001"), 41_000);
        assert_eq!(
            refused(&evs),
            Some("The machine is running this step"),
            "{kind:?}"
        );
    }
    // The cup closes another way (Done after an End is a fresh arm): End,
    // Arm again, then the steam's end.
    act(&mut run, RunActionKind::End, 42_000);
    run.arm_again(now(43_000));
    let evs = run.flow_ended(
        &ended_at(MachineSession::Steam, "steam:1", 40_000),
        now(70_000),
    );
    assert!(evs.is_empty(), "{evs:?}");
    assert_eq!(run.phase(), RunPhase::Armed);
    // Nor after Done's re-arm: the closed cup's flow started before it.
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    run.flow_started(MachineSession::Steam, now(40_000));
    let evs = run.flow_ended(
        &ended_at(MachineSession::Steam, "steam:1", 40_000),
        now(70_000),
    );
    assert!(closed(&evs).is_some(), "the steam completes the cup");
    let evs = run.flow_ended(
        &ended_at(MachineSession::Steam, "steam:2", 69_000),
        now(80_000),
    );
    assert!(evs.is_empty(), "{evs:?}");
    assert_eq!(run.phase(), RunPhase::Armed);
}

/// R2: a shot started while parked is a plain shot (§3.12, O2), even if
/// the recipe is armed again before it ends.
#[test]
fn a_shot_started_while_parked_never_counts_after_arm_again() {
    let mut run = armed(flat_white());
    run.de1_slept();
    let (r, _) = run.flow_started(MachineSession::Shot, now(1_000));
    assert!(r.is_none());
    run.arm_again(now(5_000));
    let evs = run.flow_ended(
        &ended_at(MachineSession::Shot, "shot:plain", 1_000),
        now(31_000),
    );
    assert!(evs.is_empty(), "{evs:?}");
    assert_eq!(run.phase(), RunPhase::Armed);
    // A shot started after the arm, its start unseen, still counts.
    let evs = run.flow_ended(
        &ended_at(MachineSession::Shot, "shot:next", 40_000),
        now(70_000),
    );
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0001");
}

/// R3: a flow a step holds never counts again, whatever delivers it (a
/// reconnect's last-shot record, a kept shot).
#[test]
fn a_flow_a_step_holds_never_counts_again() {
    let mut run = armed(doc(
        json!([
            shot("s_shot0001"),
            shot("s_shot0002"),
            shot("s_shot0003"),
            tap("s_tap00001")
        ]),
        Value::Null,
    ));
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    run.link_lost();
    assert!(
        run.flow_ended(&ended(MachineSession::Shot, "shot:a"), now(40_000))
            .is_empty()
    );
    // A discard, then its record comes in kept: the Undo's keep is nothing.
    let discard = FlowEnd {
        kept: false,
        ..ended(MachineSession::Shot, "shot:b")
    };
    flow(&mut run, &discard, 50_000, 30_000);
    let evs = run.flow_ended(
        &ended_at(MachineSession::Shot, "shot:b", 50_000),
        now(90_000),
    );
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0002");
    assert!(run.shot_kept("shot:b", now(95_000)).is_empty());
    let evs = act(&mut run, RunActionKind::End, 100_000);
    let c = closed(&evs).unwrap();
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:a"));
    assert_eq!(shot_id(&c.record, "s_shot0002").as_deref(), Some("shot:b"));
    assert_eq!(shot_id(&c.record, "s_shot0003"), None);
}

/// R6: an end whose claim was lost settles the Unconfirmed step of its
/// kind first, the one its `RunRef` named.
#[test]
fn a_reconnect_record_settles_the_unconfirmed_step_first() {
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002"), tap("s_tap00001")]),
        Value::Null,
    ));
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    let (r, _) = run.flow_started(MachineSession::Shot, now(35_000));
    assert_eq!(r.unwrap().step_id, "s_shot0002");
    let evs = act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 40_000);
    assert!(matches!(evs[0], RunEvent::Detached { .. }), "{evs:?}");
    run.link_lost();
    assert_eq!(
        statuses(&run, 41_000)[..2],
        [StepStatus::Pending, StepStatus::Unconfirmed]
    );
    let evs = run.flow_ended(
        &ended_at(MachineSession::Shot, "shot:b", 35_000),
        now(70_000),
    );
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0002");
}

/// Must-fix 2 (R4): End, then Arm again: the ended cup's yield isn't the
/// next pull's target, nor its × shot water's.
#[test]
fn arm_again_after_end_targets_the_recipes_yield_again() {
    let mut run = armed(americano());
    let before = run.view(now(0));
    flow(&mut run, &weighed("shot:a", 24.0), 0, 30_000);
    act(&mut run, RunActionKind::End, 40_000);
    run.arm_again(now(50_000));
    let v = run.view(now(50_000));
    assert_eq!(v.steps[0].primary, before.steps[0].primary);
    assert_eq!(v.steps[2].primary, before.steps[2].primary);
}

/// #1207: a Steam step set for this cup stays with it while the recipe is
/// parked and armed again, and goes with a cup that ended.
#[test]
fn a_steam_step_set_for_the_cup_goes_with_it() {
    let steps = json!([{"id": "s_steam001", "kind": "steam", "milkG": 130},
                       {"id": "s_pour0001", "kind": "pour", "targetWaterG": 250}]);
    let doc = RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:example", "name": "Example drink", "steps": steps,
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap();
    let set = |run: &mut RecipeRun, at: u64| {
        let id = run.run_id().to_owned();
        let to = de1_domain::SteamSetTo::MilkG(150.4);
        run.set_steam_step(&id, "s_steam001", Some(to), None, now(at))
    };
    let milk = |run: &RecipeRun| run.pending_steam().and_then(|s| s.milk_g);
    let mut run = RecipeRun::arm(doc, RunArm::default(), "run:1".into(), now(0));
    set(&mut run, 1_000).unwrap();
    assert_eq!(milk(&run), Some(150.0), "whole grams");
    let recipe = serde_json::to_value(run.doc()).unwrap();
    assert_eq!(recipe["steps"][0]["milkG"], 130.0);
    run.de1_slept();
    assert_eq!(milk(&run), None);
    run.arm_again(now(2_000));
    assert_eq!(milk(&run), Some(150.0));
    act(&mut run, RunActionKind::Start, 3_000);
    act(&mut run, RunActionKind::End, 4_000);
    assert!(set(&mut run, 5_000).is_err(), "it is over");
    run.arm_again(now(6_000));
    assert_eq!(milk(&run), Some(130.0));
}

/// Must-fix 2 (R5): Back to a done Shot step pulls it to the recipe's
/// target, not to the yield it poured; the old shot stands until a new one
/// replaces it.
#[test]
fn back_to_a_done_shot_pulls_to_the_recipes_target() {
    let mut run = armed(americano());
    let before = run.view(now(0)).steps[0].primary.clone();
    let water_before = run.view(now(0)).steps[2].primary.clone();
    flow(&mut run, &weighed("shot:a", 24.0), 0, 30_000);
    let poured = run.view(now(30_000)).steps[2].primary.clone();
    assert_ne!(poured, water_before, "the water follows the 24 g");
    // Back names the step it leaves; Redo, the step it redoes.
    for (kind, named) in [
        (RunActionKind::Back, "s_water001"),
        (RunActionKind::Redo, "s_shot0001"),
    ] {
        let mut r = run.clone();
        let evs = act_on(&mut r, kind, Some(named), 40_000);
        assert!(refused(&evs).is_none(), "{kind:?}: {evs:?}");
        let v = r.view(now(40_000));
        assert_eq!(v.current.as_deref(), Some("s_shot0001"));
        assert_eq!(v.steps[0].primary, before, "{kind:?}");
    }
}

fn amer_tap() -> RecipeDoc {
    doc(
        json!([
            shot("s_shot0001"),
            water("s_water001", json!({"mode": "timesShot", "value": 3})),
            tap("s_tap00001")
        ]),
        Value::Null,
    )
}

#[test]
fn back_then_skip_keeps_the_shots_yield() {
    let mut run = armed(amer_tap());
    flow(&mut run, &weighed("shot:a", 40.0), 0, 30_000);
    let before = run.view(now(31_000)).steps[1].primary.clone();
    assert_eq!(before.as_deref(), Some("× 3 the shot · 120 g"));
    act(&mut run, RunActionKind::Back, 32_000);
    assert_eq!(run.view(now(32_000)).steps[1].primary, before);
    act_on(&mut run, RunActionKind::Skip, Some("s_shot0001"), 34_000);
    assert_eq!(run.view(now(34_000)).steps[1].primary, before);
    let evs = act(&mut run, RunActionKind::End, 35_000);
    let record = &closed(&evs).unwrap().record;
    assert_eq!(part(record, "s_shot0001").status, PartStatus::Done);
    assert_eq!(shot_id(record, "s_shot0001").as_deref(), Some("shot:a"));
}

#[test]
fn back_to_the_shot_then_end_keeps_the_water_record() {
    let mut run = armed(amer_tap());
    flow(&mut run, &weighed("shot:a", 40.0), 0, 30_000);
    flow(
        &mut run,
        &ended(MachineSession::Water, "water:a"),
        31_000,
        10_000,
    );
    let before = act(&mut run.clone(), RunActionKind::End, 42_000);
    let before = part(&closed(&before).unwrap().record, "s_water001");
    assert!(matches!(
        before.detail,
        PartDetail::Water {
            asked_g: Some(120.0),
            ..
        }
    ));
    act(&mut run, RunActionKind::Back, 43_000);
    act(&mut run, RunActionKind::Back, 44_000);
    let evs = act(&mut run, RunActionKind::End, 45_000);
    let record = &closed(&evs).unwrap().record;
    assert_eq!(part(record, "s_water001"), before);
    assert_eq!(part(record, "s_shot0001").status, PartStatus::Done);
}

#[test]
fn a_new_unweighed_shot_replaces_the_old_measured_yield() {
    let mut run = armed(amer_tap());
    let before = run.view(now(0)).steps[1].primary.clone();
    flow(&mut run, &weighed("shot:a", 40.0), 0, 30_000);
    act(&mut run, RunActionKind::Back, 32_000);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        34_000,
        30_000,
    );
    assert_eq!(run.view(now(64_000)).steps[1].primary, before);
}

#[test]
fn detaching_a_held_shot_then_ending_does_not_restore_it() {
    let mut run = armed(amer_tap());
    let before = run.view(now(0)).steps[1].primary.clone();
    flow(&mut run, &weighed("shot:a", 40.0), 0, 30_000);
    act(&mut run, RunActionKind::Back, 32_000);
    let evs = act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 34_000);
    assert!(matches!(evs[0], RunEvent::Detached { closed: false, .. }));
    assert_eq!(run.view(now(34_000)).steps[1].primary, before);
    let evs = act(&mut run, RunActionKind::End, 35_000);
    let record = &closed(&evs).unwrap().record;
    assert_eq!(part(record, "s_shot0001").status, PartStatus::NotRun);
    assert_eq!(shot_id(record, "s_shot0001"), None);
}

/// Choice 5, §3.10: a Back or Redo keeps the step's result until the next
/// one replaces it. Closed first, the step is recorded done with its shot.
#[test]
fn a_redo_keeps_the_old_shot_until_a_new_one_replaces_it() {
    for kind in [RunActionKind::Back, RunActionKind::Redo] {
        let mut run = armed(flat_white());
        flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
        let done = closed(&act(&mut run.clone(), RunActionKind::End, 31_000))
            .map(|c| part(&c.record, "s_shot0001"))
            .unwrap();
        let named = if kind == RunActionKind::Back {
            "s_milk0001"
        } else {
            "s_shot0001"
        };
        let evs = act_on(&mut run, kind, Some(named), 35_000);
        assert!(refused(&evs).is_none(), "{kind:?}: {evs:?}");
        let evs = act(&mut run, RunActionKind::End, 40_000);
        let p = part(&closed(&evs).unwrap().record, "s_shot0001");
        assert_eq!(p.status, PartStatus::Done, "{kind:?}");
        assert_eq!(p, done, "{kind:?}: as it was before");
    }
    // A new shot replaces it, Redone.
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 35_000);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        40_000,
        30_000,
    );
    let evs = act(&mut run, RunActionKind::End, 80_000);
    let c = closed(&evs).unwrap();
    assert_eq!(part(&c.record, "s_shot0001").status, PartStatus::Redone);
    assert_eq!(shot_id(&c.record, "s_shot0001").as_deref(), Some("shot:b"));
}

/// R9: a steam claim that never moved the run may have been a purge: a
/// lost link forgets it.
#[test]
fn a_lost_link_during_unapplied_steam_forgets_it() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    run.flow_started(MachineSession::Steam, now(40_000));
    run.link_lost();
    assert_eq!(
        statuses(&run, 41_000),
        vec![StepStatus::Done, StepStatus::Current]
    );
}

/// A sleep drops a claim: steam claimed while armed never counts into the
/// parked run, nor into the run armed again.
#[test]
fn a_sleep_drops_a_claimed_flow() {
    let mut run = armed(flat_white());
    let (r, _) = run.flow_started(MachineSession::Steam, now(1_000));
    assert!(r.is_some());
    run.de1_slept();
    let evs = run.flow_ended(
        &ended_at(MachineSession::Steam, "steam:1", 1_000),
        now(31_000),
    );
    assert!(evs.is_empty(), "{evs:?}");
    assert_eq!(run.phase(), RunPhase::Parked);
}

/// "Not part of this recipe" after End: the ended run stays as it closed,
/// and the offer is for its stored record.
#[test]
fn not_part_of_this_recipe_after_end_is_for_the_closed_record() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    act(&mut run, RunActionKind::End, 35_000);
    let offer = run.view(now(36_000)).detach_offer.expect("still offered");
    let evs = act_on(
        &mut run,
        RunActionKind::Detach,
        Some(&offer.step_id),
        36_000,
    );
    assert!(
        matches!(&evs[..], [RunEvent::Detached { closed: true, flow_id: Some(f), .. }] if f == "shot:a"),
        "{evs:?}"
    );
    assert_eq!(run.phase(), RunPhase::Ended);
    assert_eq!(statuses(&run, 36_000)[0], StepStatus::Done);
}

/// Resumed twice, each time on a restarted clock: the same elapsed time and
/// wake as the run that stayed open.
#[test]
fn a_run_resumed_twice_keeps_its_time() {
    let mut a = armed(doc(
        json!([{"id": "s_steep001", "kind": "steep", "durationS": 600}]),
        json!({"method": "aeropress", "doseG": 15, "water": {"mode": "grams", "value": 250}}),
    ));
    act(&mut a, RunActionKind::Start, 0);
    let (b, _) = RecipeRun::resume(
        a.snapshot(now(40_000)),
        RunNow {
            mono_ms: 0,
            wall_ms: WALL0 + 40_000,
        },
        ResumeFacts::default(),
    )
    .unwrap();
    let saved = RunNow {
        mono_ms: 10_000,
        wall_ms: WALL0 + 50_000,
    };
    let (c, _) = RecipeRun::resume(
        b.snapshot(saved),
        RunNow {
            mono_ms: 5,
            wall_ms: WALL0 + 60_000,
        },
        ResumeFacts::default(),
    )
    .unwrap();
    assert_eq!(a.elapsed_ms(60_000), c.elapsed_ms(5));
    assert_eq!(
        a.next_wake_ms().map(|w| w - 60_000),
        c.next_wake_ms().map(|w| w - 5)
    );
}

/// A new shot after a Redo ends the hold: taken out again by "Not part of
/// this recipe", the step is to do, not the old shot's.
#[test]
fn a_shot_that_replaced_a_held_one_and_was_taken_out_leaves_the_step_to_do() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 35_000);
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:b"),
        40_000,
        30_000,
    );
    let evs = act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 75_000);
    assert!(
        matches!(evs[0], RunEvent::Detached { closed: false, .. }),
        "{evs:?}"
    );
    let evs = act(&mut run, RunActionKind::End, 80_000);
    let c = closed(&evs).unwrap();
    assert_eq!(part(&c.record, "s_shot0001").status, PartStatus::NotRun);
    assert_eq!(shot_id(&c.record, "s_shot0001"), None);
}

/// A discarded shot kept while another shot runs waits: the running one
/// keeps the step its start claimed.
#[test]
fn a_shot_kept_while_another_runs_changes_nothing() {
    let mut run = armed(flat_white());
    let discard = FlowEnd {
        kept: false,
        ..ended(MachineSession::Shot, "shot:a")
    };
    flow(&mut run, &discard, 0, 30_000);
    run.flow_started(MachineSession::Shot, now(40_000));
    assert!(run.shot_kept("shot:a", now(45_000)).is_empty());
    let evs = run.flow_ended(
        &ended_at(MachineSession::Shot, "shot:b", 40_000),
        now(70_000),
    );
    assert_eq!(counted(&evs)[0].0, "shot:b");
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0001");
}

/// The run coming back to a step the DE1 lost keeps it Unconfirmed, for
/// Mark done, Redo, Skip or a flow to settle.
#[test]
fn a_step_the_de1_lost_stays_unconfirmed_when_the_run_comes_back_to_it() {
    let mut run = armed(flat_white());
    run.flow_started(MachineSession::Shot, now(0));
    run.link_lost();
    flow(
        &mut run,
        &ended(MachineSession::Steam, "steam:1"),
        40_000,
        30_000,
    );
    let v = run.view(now(70_000));
    assert_eq!(v.current.as_deref(), Some("s_shot0001"));
    assert_eq!(
        statuses(&run, 70_000),
        vec![StepStatus::Unconfirmed, StepStatus::Done]
    );
}

/// A flow whose end was missed is lost when the next one starts: its step
/// is Unconfirmed, not quietly to do again.
#[test]
fn a_flow_whose_end_was_missed_is_lost_at_the_next_start() {
    let mut run = armed(doc(
        json!([
            water("s_water001", json!({"mode": "grams", "value": 100})),
            shot("s_shot0001")
        ]),
        Value::Null,
    ));
    let (r, _) = run.flow_started(MachineSession::Water, now(0));
    assert_eq!(r.unwrap().step_id, "s_water001");
    run.flow_started(MachineSession::Shot, now(60_000));
    assert_eq!(
        statuses(&run, 60_000),
        vec![StepStatus::Unconfirmed, StepStatus::Current]
    );
}

/// A Redo's new shot lost mid-pull: the step is Unconfirmed with nothing
/// recorded, not with the shot it was replacing.
#[test]
fn a_redos_lost_shot_records_unconfirmed_with_no_shot() {
    for end_mid_flow in [false, true] {
        let mut run = armed(flat_white());
        flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
        act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 35_000);
        run.flow_started(MachineSession::Shot, now(40_000));
        if !end_mid_flow {
            run.link_lost();
        }
        let evs = act(&mut run, RunActionKind::End, 50_000);
        let c = closed(&evs).unwrap();
        assert_eq!(
            part(&c.record, "s_shot0001").status,
            PartStatus::Unconfirmed
        );
        assert_eq!(
            shot_id(&c.record, "s_shot0001"),
            None,
            "end mid-flow: {end_mid_flow}"
        );
    }
}

/// Redo on that Unconfirmed step, then End before a shot: nothing stands.
#[test]
fn a_redo_after_a_lost_redo_shot_ends_with_nothing_recorded() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 35_000);
    run.flow_started(MachineSession::Shot, now(40_000));
    run.link_lost();
    let evs = act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 45_000);
    assert!(refused(&evs).is_none(), "{evs:?}");
    let evs = act(&mut run, RunActionKind::End, 50_000);
    let c = closed(&evs).unwrap();
    assert_eq!(part(&c.record, "s_shot0001").status, PartStatus::NotRun);
    assert_eq!(shot_id(&c.record, "s_shot0001"), None);
}

#[test]
fn stale_same_step_claim_cannot_consume_a_new_physical_start() {
    let mut run = armed(flat_white());
    let (first, _) = run.flow_started_claim(MachineSession::Shot, now(1_000));
    // A real second start after the first link/capture was lost may claim
    // the same step, but is not the same physical flow.
    let (second, _) = run.flow_started_claim(MachineSession::Shot, now(2_000));
    let (first, second) = (first.unwrap(), second.unwrap());
    assert_eq!(first.run_ref(), second.run_ref());
    assert_ne!(first, second);
    assert_eq!(second.started_ms(), now(2_000).wall_ms);
    let wrong_start = ended_at(MachineSession::Shot, "shot:wrong-start", 1_000);
    assert!(
        run.flow_ended_claimed(&second, &wrong_start, now(3_000))
            .is_empty()
    );
    run.flow_lost_claimed(&first, MachineSession::Shot);
    let evs = run.flow_ended_claimed(
        &first,
        &ended_at(MachineSession::Shot, "shot:old", 1_000),
        now(3_000),
    );
    assert!(evs.is_empty());
    let evs = run.flow_ended_claimed(
        &second,
        &ended_at(MachineSession::Shot, "shot:actual", 2_000),
        now(32_000),
    );
    assert_eq!(
        counted(&evs),
        vec![("shot:actual".to_owned(), second.run_ref().clone())]
    );
}

#[test]
fn duplicate_completed_row_does_not_steal_the_next_live_claim() {
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002")]),
        Value::Null,
    ));
    flow(
        &mut run,
        &ended(MachineSession::Shot, "shot:first"),
        1_000,
        30_000,
    );
    let (second, _) = run.flow_started_claim(MachineSession::Shot, now(32_000));
    let second = second.unwrap();
    // Even an otherwise matching start stamp cannot authorize a row id
    // that the other step already owns.
    let duplicate = ended_at(MachineSession::Shot, "shot:first", 32_000);
    assert!(
        run.flow_ended_claimed(&second, &duplicate, now(33_000))
            .is_empty()
    );
    // A duplicate must not clear the current claim: losing this real flow
    // still marks its step Unconfirmed.
    run.flow_lost_claimed(&second, MachineSession::Shot);
    assert_eq!(
        statuses(&run, 34_000),
        vec![StepStatus::Done, StepStatus::Unconfirmed]
    );
}

// ── The Water step the overlay writes (§3.6, M1) ──

fn pending(run: &RecipeRun) -> Option<(String, Option<f32>, Option<f32>)> {
    run.pending_water(BTreeMap::new).map(
        |PendingWater {
             step_id,
             water_g,
             temp_c,
         }| (step_id, water_g, temp_c),
    )
}

/// The hot water's grams, with `preview` what the first Shot step would run
/// to.
fn water_g(run: &RecipeRun, preview: Option<f32>) -> Option<f32> {
    let previews = || {
        preview
            .map(|g| ("s_shot0001".to_owned(), g))
            .into_iter()
            .collect()
    };
    run.pending_water(previews).unwrap().water_g
}

/// A Shot step that leaves its yield to the profile, then water × 3.
fn times_three() -> RecipeRun {
    armed(doc(
        json!([
            {"id": "s_shot0001", "kind": "shot",
             "profile": {"type": "profile", "id": "p", "name": "Adaptive"}},
            water("s_water001", json!({"mode": "timesShot", "value": 3}))
        ]),
        Value::Null,
    ))
}

/// × the shot: as weighed, else the target it ran to, else (none known) what
/// its step would run to (§3.6).
#[test]
fn times_shot_follows_the_target_the_shot_ran_to() {
    let shot_a = ended(MachineSession::Shot, "shot:a");
    let mut run = times_three();
    flow(&mut run, &shot_a, 0, 30_000);
    assert_eq!(water_g(&run, None), None);
    assert_eq!(water_g(&run, Some(36.0)), Some(108.0));
    assert_eq!(water_g(&run, Some(0.0)), None);
    assert_eq!(water_g(&run, Some(f32::NAN)), None);
    // The target it ran to beats a later one, and none (0) is none.
    for (target, grams) in [(30.0, Some(90.0)), (0.0, None)] {
        let mut run = times_three();
        run.flow_started(MachineSession::Shot, now(0));
        run.set_shot_target(36.0);
        run.set_shot_target(target);
        run.flow_ended(&shot_a, now(30_000));
        run.set_shot_target(50.0);
        assert_eq!(water_g(&run, Some(50.0)), grams, "{target}");
    }
    // As weighed, the cup scale's grams win.
    let mut run = times_three();
    run.flow_started(MachineSession::Shot, now(0));
    run.set_shot_target(36.0);
    let poured = FlowEnd {
        weighed_g: Some(40.0),
        ..shot_a.clone()
    };
    run.flow_ended(&poured, now(30_000));
    assert_eq!(water_g(&run, Some(36.0)), Some(120.0));
    // A fixed amount, or × the shot with no shot before it, takes no yield.
    let run = armed(doc(
        json!([
            water("s_water001", json!({"mode": "timesShot", "value": 3})),
            {"id": "s_shot0001", "kind": "shot",
             "profile": {"type": "profile", "id": "p", "name": "Adaptive"}}
        ]),
        Value::Null,
    ));
    assert_eq!(water_g(&run, Some(36.0)), None);
    let run = armed(doc(
        json!([water("s_water001", json!({"mode": "grams", "value": 90}))]),
        Value::Null,
    ));
    assert_eq!(water_g(&run, Some(36.0)), Some(90.0));
}

/// The kept target goes with its shot: a Redo's preview and its new shot
/// replace it, "Not part of this recipe" clears it, a lost shot marked done
/// and a discarded one kept by Undo have it.
#[test]
fn the_kept_target_goes_with_its_shot() {
    let shot_words = |run: &RecipeRun, preview: f32| {
        let previews = BTreeMap::from([("s_shot0001".to_owned(), preview)]);
        run.view_with_previews(now(90_000), previews).steps[0]
            .primary
            .clone()
            .unwrap()
    };
    let start = |run: &mut RecipeRun, target: f32, at: u64| {
        let (claim, _) = run.flow_started_claim(MachineSession::Shot, now(at));
        run.set_shot_target(target);
        claim.unwrap()
    };
    let end = |id: &str, at: u64| ended_at(MachineSession::Shot, id, at);

    let mut run = times_three();
    start(&mut run, 30.0, 0);
    assert!(shot_words(&run, 50.0).ends_with(" 30 g"), "running");
    run.flow_ended(&end("shot:a", 0), now(30_000));
    assert!(shot_words(&run, 50.0).ends_with(" 30 g"), "done");
    act_on(&mut run, RunActionKind::Redo, Some("s_shot0001"), 31_000);
    assert!(shot_words(&run, 50.0).ends_with(" 50 g"), "to do again");
    start(&mut run, 44.0, 32_000);
    run.flow_ended(&end("shot:b", 32_000), now(60_000));
    assert_eq!(water_g(&run, Some(50.0)), Some(132.0));
    act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 61_000);
    assert!(shot_words(&run, 50.0).ends_with(" 50 g"), "not part of it");

    let mut run = times_three();
    let claim = start(&mut run, 30.0, 0);
    run.flow_lost_claimed(&claim, MachineSession::Shot);
    act(&mut run, RunActionKind::MarkDone, 31_000);
    assert_eq!(water_g(&run, Some(50.0)), Some(90.0), "lost, marked done");

    let mut run = times_three();
    start(&mut run, 30.0, 1_000);
    let discarded = FlowEnd {
        kept: false,
        ..end("shot:a", 1_000)
    };
    run.flow_ended(&discarded, now(5_000));
    // Through a restart too, with the Undo still offered.
    let saved = run.snapshot(now(5_500));
    let (mut run, _) = RecipeRun::resume(saved, now(6_000), ResumeFacts::default()).unwrap();
    assert!(!run.shot_kept("shot:a", now(7_000)).is_empty());
    assert_eq!(water_g(&run, Some(50.0)), Some(90.0), "kept by Undo");
}

/// Whether a close can prove its group empty from the run alone.
#[test]
fn no_shot_ran_proves_an_empty_group() {
    let mut run = armed(americano());
    assert!(run.no_shot_ran());
    let (claim, _) = run.flow_started_claim(MachineSession::Shot, now(0));
    assert!(!run.no_shot_ran(), "a shot is running");
    run.flow_lost_claimed(&claim.unwrap(), MachineSession::Shot);
    assert!(!run.no_shot_ran(), "a lost shot may have its row");
    let mut run = armed(americano());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    assert!(!run.no_shot_ran());
    // Skipped, never run; a pour running is no shot.
    let mut run = armed(americano());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Skip, 1_000);
    let _ = run.flow_started_claim(MachineSession::Water, now(2_000));
    assert!(run.no_shot_ran());
}

#[test]
fn pending_water_is_the_step_a_water_press_counts_for() {
    // An Americano: nothing before the shot; then × 3 the shot as the cup
    // scale weighed it; nothing once the water has poured.
    let mut run = armed(americano());
    assert_eq!(pending(&run), None, "the shot comes first");
    let poured = FlowEnd {
        weighed_g: Some(40.0),
        ..ended(MachineSession::Shot, "shot:a")
    };
    flow(&mut run, &poured, 10_000, 30_000);
    assert_eq!(
        pending(&run),
        Some(("s_water001".into(), Some(120.0), None))
    );
    let (_, evs) = flow(
        &mut run,
        &ended(MachineSession::Water, "water:a"),
        50_000,
        10_000,
    );
    assert!(closed(&evs).is_some());
    assert_eq!(pending(&run), None, "the run is done");

    // With no weight, × 3 follows the shot's target.
    let mut run = armed(americano());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    assert_eq!(pending(&run).unwrap().1, Some(108.0));

    // After only hand steps, with its own temperature; a second Water step
    // comes after the first one is done.
    let tea = || {
        doc(
            json!([
                tap("s_tap00001"),
                {"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 200}, "tempC": 85},
                water("s_water002", json!({"mode": "grams", "value": 50}))
            ]),
            Value::Null,
        )
    };
    let mut run = armed(tea());
    assert_eq!(
        pending(&run),
        Some(("s_water001".into(), Some(200.0), Some(85.0)))
    );
    flow(
        &mut run,
        &ended(MachineSession::Water, "water:a"),
        0,
        10_000,
    );
    assert_eq!(pending(&run), Some(("s_water002".into(), Some(50.0), None)));

    // Skipped, ended or parked: no Water step is pending.
    let mut run = armed(tea());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Next, 1_000);
    assert_eq!(pending(&run).unwrap().0, "s_water001");
    act(&mut run, RunActionKind::Skip, 2_000);
    assert_eq!(pending(&run).unwrap().0, "s_water002");
    act(&mut run, RunActionKind::End, 3_000);
    assert_eq!(pending(&run), None);
    let mut run = armed(tea());
    run.de1_slept();
    assert_eq!(run.phase(), RunPhase::Parked);
    assert_eq!(pending(&run), None);

    // A Shot or Steam step still to do before it holds it back.
    let run = armed(doc(
        json!([
            steam("s_milk0001"),
            water("s_water001", json!({"mode": "grams", "value": 100}))
        ]),
        Value::Null,
    ));
    assert_eq!(pending(&run), None);
}

// ── The Shot step the core prepares (§3.6, M3) ──

#[test]
fn pending_shot_is_the_step_a_shot_counts_for() {
    let mut run = armed(americano());
    let pending = run.pending_shot().unwrap();
    assert_eq!(pending.step_id, "s_shot0001");
    assert_eq!(pending.step.dose_g, Some(18.0));
    assert!(run.no_shot_ran());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    assert_eq!(run.pending_shot(), None, "only the water is left");
    assert!(!run.no_shot_ran());

    // A lost shot leaves its step pending, Unconfirmed: a row may exist.
    let mut run = armed(americano());
    let (claim, _) = run.flow_started_claim(MachineSession::Shot, now(0));
    assert!(!run.no_shot_ran(), "a shot is running");
    run.flow_lost_claimed(&claim.unwrap(), MachineSession::Shot);
    assert_eq!(run.pending_shot().unwrap().step_id, "s_shot0001");
    assert!(!run.no_shot_ran());

    // Skipped, never run: still no row.
    let mut run = armed(americano());
    act(&mut run, RunActionKind::Start, 0);
    act(&mut run, RunActionKind::Skip, 1_000);
    assert!(run.no_shot_ran());
    assert_eq!(run.pending_shot(), None);
}

#[test]
fn a_profile_from_outside_ends_the_run_as_partial() {
    let mut run = armed(americano());
    let evs = run.end_profile_changed(now(1_000));
    let record = &closed(&evs).unwrap().record;
    assert_eq!(record.status, RunStatus::Partial);
    assert_eq!(
        record.end_reason.as_deref(),
        Some(end_reason::PROFILE_CHANGED)
    );
    assert!(evs.iter().any(|e| matches!(e, RunEvent::CupEnded)));
    assert_eq!(run.phase(), RunPhase::Ended);
    assert_eq!(run.pending_shot(), None);
    // Only once: an ended run has nothing to end.
    assert!(run.end_profile_changed(now(2_000)).is_empty());
    // Nor does a parked one.
    let mut run = armed(americano());
    let _ = run.de1_slept();
    assert_eq!(run.phase(), RunPhase::Parked);
    assert!(run.end_profile_changed(now(1_000)).is_empty());
}

/// #940 (R4b follow-up d): a discarded shot whose record later counted is
/// no Undo target once that hold ends. "Not part of this recipe" took it
/// out, so the discard's Undo must not put it back on a step.
#[test]
fn a_discard_counted_since_is_no_undo_target_after_its_hold_ends() {
    let mut run = armed(doc(
        json!([shot("s_shot0001"), shot("s_shot0002"), tap("s_tap00001")]),
        Value::Null,
    ));
    let discard = FlowEnd {
        kept: false,
        ..ended(MachineSession::Shot, "shot:b")
    };
    flow(&mut run, &discard, 0, 30_000);
    let evs = run.flow_ended(&ended_at(MachineSession::Shot, "shot:b", 0), now(40_000));
    assert_eq!(counted(&evs)[0].1.step_id, "s_shot0001");
    let evs = act_on(&mut run, RunActionKind::Detach, Some("s_shot0001"), 45_000);
    assert!(matches!(evs[0], RunEvent::Detached { closed: false, .. }));
    assert!(run.shot_kept("shot:b", now(50_000)).is_empty());
    let evs = act(&mut run, RunActionKind::End, 60_000);
    let c = closed(&evs).unwrap();
    assert_eq!(shot_id(&c.record, "s_shot0001"), None);
    assert_eq!(shot_id(&c.record, "s_shot0002"), None);
}

/// #940 (R4b follow-up c, §3.10): a steam claim whose end never comes
/// holds its step until End or the 20-minute timeout, and never longer.
#[test]
fn a_steam_whose_end_is_missed_times_out_and_end_stays_offered() {
    let mut run = armed(flat_white());
    flow(&mut run, &ended(MachineSession::Shot, "shot:a"), 0, 30_000);
    run.flow_started(MachineSession::Steam, now(40_000));
    let evs = act_on(&mut run, RunActionKind::Skip, Some("s_milk0001"), 41_000);
    assert_eq!(refused(&evs), Some("The machine is running this step"));
    // End is never refused.
    let evs = act(&mut run.clone(), RunActionKind::End, 42_000);
    assert!(closed(&evs).is_some(), "{evs:?}");
    // The timeout counts from the shot: the unapplied steam isn't progress.
    assert!(closed(&run.tick(now(30_000 + RUN_TIMEOUT_MS - 1))).is_none());
    let evs = run.tick(now(30_000 + RUN_TIMEOUT_MS));
    let c = closed(&evs).expect("timed out");
    assert_eq!(part(&c.record, "s_milk0001").status, PartStatus::NotRun);
}
