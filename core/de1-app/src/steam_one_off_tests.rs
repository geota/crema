//! A Steam step set for this cup (#1207), on the wire: the person's own steam
//! time (60 s here) is never written, and is back on the DE1 once the cup or
//! the step is over, whichever way that comes.
use de1_domain::{
    CaptureAuthority, CaptureCheckpoint, CaptureRevision, RecipeDoc, RecipeFacts, RunAction,
    RunActionKind, RunArm, RunEvent, RunNow, RunRecord, SteamSetTo, SteamTimeSource,
};
use serde_json::{Value, json};

use super::steam_step::{STEP, by_milk, for_a_time, pour, step_statuses, tick, users, wanted};
use super::*;

const WALL0: u64 = 1_790_000_000_000;

fn at(core: &CremaCore) -> RunNow {
    let mono_ms = crate::duration_to_ms(core.clock);
    RunNow {
        mono_ms,
        wall_ms: WALL0 + mono_ms,
    }
}

fn authority() -> CaptureAuthority {
    CaptureAuthority {
        generation: 1,
        epoch: "epoch:test".into(),
    }
}

fn stamp() -> CaptureRevision {
    CaptureRevision {
        authority: authority(),
        lineage: "local-test".into(),
        revision: 1,
    }
}

/// Arm `steps` as recipe `id`, as a pick does.
fn arm(core: &mut CremaCore, id: &str, steps: &Value) {
    saved(core);
    let doc = RecipeDoc::from_value(json!({
        "v": 1, "id": id, "name": "Example drink", "steps": steps,
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap();
    let now = at(core);
    let facts = RecipeFacts::default();
    core.recipe_attributed_arm(doc, RunArm::default(), &facts, &authority(), now)
        .expect("armed");
}

/// The shell stored what the core queued.
fn saved(core: &mut CremaCore) {
    while core.take_recipe_session_change().is_some() {}
}

fn run_id(core: &CremaCore) -> String {
    let run = core.user_session.recipe_run.as_ref().expect("a run");
    run.run_id().to_owned()
}

fn try_set(core: &mut CremaCore, step: &str, to: Option<SteamSetTo>) -> Result<CoreOutput, String> {
    let (run, now) = (run_id(core), at(core));
    match core.recipe_set_steam_step(&run, step, to, now) {
        Ok(RecipeHandChange::Checkpoint { change, mut output }) => {
            assert!(change.session_only && change.summary_row.is_none());
            report(core, &mut output, true);
            Ok(output)
        }
        Ok(other) => panic!("{other:?}"),
        Err(RecipeActionError::Refused(message)) => Err(message),
        Err(failed) => panic!("{failed:?}"),
    }
}

fn set(core: &mut CremaCore, to: SteamSetTo) -> CoreOutput {
    try_set(core, STEP, Some(to)).expect("set")
}

fn act(core: &mut CremaCore, action: RunActionKind) {
    let action = RunAction {
        run_id: run_id(core),
        step_id: (action != RunActionKind::Start && action != RunActionKind::End)
            .then(|| STEP.to_owned()),
        action,
    };
    let now = at(core);
    let evidence = de1_history::capture::RecipeCaptureGroupEvidence {
        run_id: action.run_id.clone(),
        stamp: stamp(),
        has_linked_rows: false,
    };
    core.recipe_live_machine_step_action(action, now, None, Some(&evidence))
        .expect("taken");
    saved(core);
}

/// Steam from `from` for `ran_s`, back to Idle; the run's record if it closed.
fn steam(core: &mut CremaCore, from: u64, ran_s: u64) -> Option<RunRecord> {
    let _ = state(core, 5, 7, from);
    let mut out = state(core, 2, 0, from + ran_s * 1_000);
    report(core, &mut out, true);
    let mut record = None;
    while let Some(change) = core.take_recipe_session_change() {
        for event in change.events {
            if let RunEvent::Closed(closed) = event {
                record = Some(closed.record);
            }
        }
    }
    record
}

/// A new core from what the shell saved, as after a restart, its DE1 idle
/// and holding `held_s`.
fn restart(core: &CremaCore, held_s: u8) -> CremaCore {
    let now = at(core);
    let change = core.recipe_local_checkpoint(now).unwrap();
    let stamp = stamp();
    let checkpoint = CaptureCheckpoint {
        stamp: stamp.clone(),
        open_run: change.open_run,
        session_json: change.session_json,
    };
    let mut next = ready();
    next.steam_timeout_on_de1 = Some(held_s);
    let later = RunNow {
        mono_ms: 0,
        wall_ms: now.wall_ms + 5_000,
    };
    next.recipe_resume_local(&checkpoint, &stamp, later)
        .unwrap();
    next
}

fn step_view(core: &CremaCore) -> SteamStepView {
    core.steam_from_milk_view().step.expect("a pending step")
}

/// A started run with [`STEP`] set to 25 s, the DE1 holding it.
fn at_25_s(steps: &Value) -> CremaCore {
    let mut core = ready();
    arm(&mut core, "recipe:example", steps);
    act(&mut core, RunActionKind::Start);
    let _ = tick(&mut core, 1_000);
    assert_eq!(wanted(&core).0, 29.0, "the recipe's 130 g");
    let mine = users(&core);
    assert_eq!(timeouts(&set(&mut core, SteamSetTo::SteamS(25.0))), [25.0]);
    assert_eq!(users(&core), mine, "the person's own time isn't written");
    core
}

/// The DE1, idle, is given the person's own 60 s back.
#[track_caller]
fn own_time_is_back(core: &mut CremaCore) {
    let _ = tick(core, crate::duration_to_ms(core.clock) + 1_000);
    assert_eq!(core.known_steam_timeout(), Some(60.0));
    assert_eq!(users(core).unwrap().steam_timeout_s, 60.0);
}

#[test]
fn the_reset_gives_the_steps_own_time_back() {
    // A step that names nothing: its own time is the machine's.
    let plain = json!([{"id": STEP, "kind": "steam"}, pour()]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &plain);
    assert_eq!(timeouts(&set(&mut core, SteamSetTo::SteamS(25.0))), [25.0]);
    assert_eq!(step_view(&core).set_s, Some(25.0));
    let out = try_set(&mut core, STEP, None).unwrap();
    assert_eq!(timeouts(&out), [60.0]);
    assert_eq!(step_view(&core).set_s, None);
    own_time_is_back(&mut core);

    let mut core = at_25_s(&json!([by_milk(), pour()]));
    assert_eq!(timeouts(&try_set(&mut core, STEP, None).unwrap()), [29.0]);
}

#[test]
fn done_gives_the_persons_time_back() {
    let mut core = at_25_s(&json!([by_milk()]));
    assert!(steam(&mut core, 5_000, 25).is_some(), "the run closed");
    // It is armed again for the next cup, at the recipe's own grams.
    assert_eq!(wanted(&core).0, 29.0);
    assert_eq!(step_view(&core).set_s, None);

    // With another step to do, the time is back as soon as the steam ends.
    let mut core = at_25_s(&json!([by_milk(), pour()]));
    assert!(steam(&mut core, 5_000, 25).is_none());
    own_time_is_back(&mut core);
}

#[test]
fn end_gives_the_persons_time_back() {
    let mut core = at_25_s(&json!([by_milk(), pour()]));
    act(&mut core, RunActionKind::End);
    own_time_is_back(&mut core);
}

#[test]
fn another_recipe_gives_the_persons_time_back() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    // Even one whose step has the same id.
    let plain = json!([{"id": STEP, "kind": "steam"}, pour()]);
    arm(&mut core, "recipe:other", &plain);
    own_time_is_back(&mut core);
    assert_eq!(step_view(&core).set_s, None);
}

/// A restart mid-run keeps what was set, also with the jug it was set beside
/// still on the scale; a jug weighed since is newer.
#[test]
fn a_restart_keeps_what_was_set() {
    let mut core = at_25_s(&json!([by_milk(), pour()]));
    let mut next = restart(&core, 25);
    let _ = state(&mut next, 2, 0, 1_000);
    assert_eq!(wanted(&next).0, 25.0);
    assert_eq!(step_view(&next).set_s, Some(25.0));
    act(&mut next, RunActionKind::End);
    own_time_is_back(&mut next);

    let _ = weigh(&mut core, 200.0, 2_000);
    assert_eq!(wanted(&core).0, 45.0);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    assert_eq!(wanted(&core).0, 34.0, "150 g × 0.225 s/g");
    let mut next = restart(&core, 34);
    let _ = weigh(&mut next, 200.0, 1_000);
    assert_eq!(wanted(&next).0, 34.0, "the same jug");
    let _ = hold(&mut next, JUG_G + 160.3, 6_000, 8_000);
    assert_eq!(wanted(&next).0, 36.0, "milk poured off since");
}

/// The newest wins: grams replace the weigh before them and stay the target
/// after the next one; seconds hold until milk is weighed that gives a time.
#[test]
fn the_newest_of_a_weigh_and_a_value_set_wins() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let step = step_view(&core);
    assert_eq!((step.set_milk_g, step.milk_g), (Some(150.0), None));
    assert_eq!(step.time.source, SteamTimeSource::Planned);
    assert_eq!(wanted(&core).0, 34.0);
    // The jug still standing there says nothing new.
    let _ = hold(&mut core, JUG_G + 200.3, 6_000, 8_000);
    assert_eq!(wanted(&core).0, 34.0);
    let _ = hold(&mut core, JUG_G + 160.3, 8_100, 10_000);
    let step = step_view(&core);
    assert_eq!(
        (step.set_milk_g, step.time.seconds),
        (Some(150.0), Some(36.0))
    );
    assert_eq!(step.time.source, SteamTimeSource::Weighed);

    let _ = set(&mut core, SteamSetTo::SteamS(20.0));
    assert_eq!(wanted(&core).0, 20.0);
    assert_eq!(step_view(&core).time.source, SteamTimeSource::Typed);
    // Too little to time.
    let _ = hold(&mut core, JUG_G + 30.3, 11_000, 13_000);
    assert_eq!(wanted(&core).0, 20.0);
    let _ = hold(&mut core, JUG_G + 200.3, 13_100, 15_000);
    assert_eq!(wanted(&core).0, 45.0);
    assert_eq!(step_view(&core).set_s, None, "the weigh is the time now");

    // A step for a time takes none from milk.
    let mut core = ready();
    arm(
        &mut core,
        "recipe:example",
        &json!([for_a_time(STEP, 12.0)]),
    );
    let _ = set(&mut core, SteamSetTo::SteamS(20.0));
    let _ = weigh(&mut core, 200.0, 1_000);
    assert_eq!(wanted(&core).0, 20.0);
}

/// Set while the DE1 can't take it (a shot runs, another step's steam runs),
/// it goes out once the DE1 is idle and never before.
#[test]
fn one_set_while_the_de1_is_busy_goes_out_at_idle() {
    let late = "s_steam002";
    let mut second = by_milk();
    second["id"] = json!(late);
    for (busy, step) in [((4, 5), STEP), ((5, 7), late)] {
        let mut core = ready();
        arm(
            &mut core,
            "recipe:example",
            &json!([by_milk(), second, pour()]),
        );
        act(&mut core, RunActionKind::Start);
        let _ = tick(&mut core, 1_000);
        let _ = state(&mut core, busy.0, busy.1, 2_000);
        let mut sent = try_set(&mut core, step, Some(SteamSetTo::SteamS(25.0))).unwrap();
        for t in 3..9 {
            sent.commands.extend(core.on_tick(t * 1_000).commands);
        }
        assert!(timeouts(&sent).is_empty(), "{busy:?}");
        assert!(plain_timeouts(&sent).iter().all(|&t| t == 29.0));
        let mut out = state(&mut core, 2, 0, 12_000);
        report(&mut core, &mut out, true);
        out.commands.extend(tick(&mut core, 13_000).commands);
        assert_eq!(timeouts(&out), [25.0], "{busy:?}");
    }
}

/// Asleep, the armed recipe is parked: what is set waits for it to be armed
/// again, and only then goes to the DE1.
#[test]
fn one_set_while_the_de1_sleeps_waits_for_the_recipe() {
    let steps = json!([by_milk(), pour()]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &steps);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let _ = state(&mut core, 0, 0, 2_000);
    saved(&mut core);
    assert!(packets(&set(&mut core, SteamSetTo::SteamS(25.0))).is_empty());
    let mut out = state(&mut core, 2, 0, 5_000);
    report(&mut core, &mut out, true);
    let _ = tick(&mut core, 6_000);
    assert_eq!(core.known_steam_timeout(), Some(60.0), "parked still");
    arm(&mut core, "recipe:example", &steps);
    let _ = tick(&mut core, 7_000);
    assert_eq!(core.known_steam_timeout(), Some(25.0));
}

#[test]
fn what_the_step_does_not_take_is_refused() {
    let mut core = ready();
    let steps = json!([by_milk(), for_a_time("s_steam002", 12.0), pour()]);
    arm(&mut core, "recipe:example", &steps);
    let _ = tick(&mut core, 1_000);
    for (step, to, why) in [
        (STEP, SteamSetTo::MilkG(9.0), "Set 10 to 1000 g"),
        (STEP, SteamSetTo::MilkG(f32::NAN), "Set 10 to 1000 g"),
        (STEP, SteamSetTo::SteamS(4.0), "Set 5 to 120 s"),
        (STEP, SteamSetTo::SteamS(121.0), "Set 5 to 120 s"),
        (
            "s_steam002",
            SteamSetTo::MilkG(150.0),
            "This step steams for a time, not by milk",
        ),
        (
            "s_pour0001",
            SteamSetTo::SteamS(20.0),
            "That step isn't a Steam step",
        ),
        ("s_gone0001", SteamSetTo::SteamS(20.0), de1_domain::MOVED_ON),
    ] {
        assert_eq!(try_set(&mut core, step, Some(to)).unwrap_err(), why);
    }
    let now = at(&core);
    let other = core.recipe_set_steam_step("run:other", STEP, None, now);
    assert_eq!(other.unwrap_err().message(), de1_domain::MOVED_ON);
    // Its own steam runs: the DE1 keeps the time it began with.
    let _ = state(&mut core, 5, 7, 2_000);
    let to = Some(SteamSetTo::SteamS(20.0));
    let why = try_set(&mut core, STEP, to).unwrap_err();
    assert_eq!(why, "Finish steaming first");
    let _ = state(&mut core, 2, 0, 40_000);
    saved(&mut core);
    assert_eq!(
        try_set(&mut core, STEP, to).unwrap_err(),
        de1_domain::MOVED_ON
    );
}

/// The time keeps to 5–120 s whatever the milk asks for.
#[test]
fn the_time_stays_in_bounds() {
    for (g, want) in [(1000.0, 120.0), (80.0, 18.0)] {
        let mut core = ready();
        core.set_containers(vec![jug(None)]);
        arm(&mut core, "recipe:example", &json!([by_milk()]));
        let _ = set(&mut core, SteamSetTo::MilkG(g));
        assert_eq!(wanted(&core).0, want, "{g} g");
    }
    for s in [5.0, 120.0] {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk()]));
        let _ = set(&mut core, SteamSetTo::SteamS(s));
        assert_eq!(wanted(&core).0, s);
    }
    // A calibration that would steam 60 g for under 5 s.
    let mut core = ready();
    let _ = core.remove_steam_calibration_point(point().at_ms);
    core.add_steam_calibration_point(CalibrationPoint {
        milk_g: 600.0,
        seconds: 20.0,
        ..point()
    })
    .unwrap();
    arm(&mut core, "recipe:example", &json!([by_milk()]));
    let _ = set(&mut core, SteamSetTo::MilkG(60.0));
    assert_eq!(wanted(&core).0, 5.0);
}

/// With no calibration grams give no time: the step's seconds, else the
/// person's own, as for the recipe's grams. Seconds need none.
#[test]
fn with_no_calibration_grams_change_nothing() {
    for (steam_s, falls_to) in [(json!(25), 25.0), (json!(null), 60.0)] {
        let mut core = ready();
        let _ = core.remove_steam_calibration_point(point().at_ms);
        let mut step = by_milk();
        step["steamS"] = steam_s;
        arm(&mut core, "recipe:example", &json!([step]));
        assert_eq!(wanted(&core).0, falls_to);
        let _ = set(&mut core, SteamSetTo::MilkG(150.0));
        assert_eq!(wanted(&core).0, falls_to);
        assert_eq!(
            step_view(&core).time.not_set,
            Some(SteamNotSet::NotCalibrated)
        );
        let _ = set(&mut core, SteamSetTo::SteamS(40.0));
        assert_eq!(wanted(&core).0, 40.0);
        // Milk weighed gives no time either, so the seconds hold.
        let _ = weigh(&mut core, 200.0, 1_000);
        assert_eq!(wanted(&core).0, 40.0);
    }
}

/// The record: what the cup asked for, what the DE1 was set to and what gave
/// that. The recipe in it stays as it was.
#[test]
fn the_record_keeps_what_was_set() {
    let steam_part = |core: &mut CremaCore, from: u64| {
        let record = steam(core, from, 30).expect("closed");
        serde_json::to_value(&record.parts[0]).unwrap()
    };
    let mut step = by_milk();
    step["milk"] = json!("oat");
    step["finishC"] = json!(55);
    step["vesselId"] = json!("container:jug");
    let begin = || {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([step]));
        let _ = tick(&mut core, 500);
        core
    };
    let mut core = begin();
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let _ = weigh(&mut core, 152.0, 1_000);
    let held = wanted(&core).0;
    let part = steam_part(&mut core, 7_000);
    assert_eq!(part["targetG"], 150.0, "{part}");
    assert_eq!(part["weighedG"].as_f64().map(f64::round), Some(152.0));
    assert_eq!(part["setS"], f64::from(held));
    assert_eq!(part["timeSource"], "weighed");
    assert_eq!(
        (&part["milk"], &part["finishC"]),
        (&json!("oat"), &json!(55.0))
    );
    assert_eq!(part["vesselId"], "container:jug");

    let mut core = begin();
    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    let part = steam_part(&mut core, 7_000);
    assert_eq!(
        (&part["setS"], &part["timeSource"]),
        (&json!(25.0), &json!("typed"))
    );
    assert_eq!(part["targetG"], 130.0);

    // Steam began before the DE1 had the new time: it ran for the old one.
    let mut core = begin();
    let held = core.known_steam_timeout();
    let (run, now) = (run_id(&core), at(&core));
    let set = Some(SteamSetTo::SteamS(25.0));
    let sent = core.recipe_set_steam_step(&run, STEP, set, now).unwrap();
    let RecipeHandChange::Checkpoint { output, .. } = sent else {
        panic!("a checkpoint");
    };
    let _ = state(&mut core, 5, 7, 7_000);
    for data in idle_only(&output) {
        let _ = core.shot_settings_write_result(&data, false);
    }
    let _ = state(&mut core, 2, 0, 37_000);
    assert!(held.is_some());
    let change = core.take_recipe_session_change().expect("closed");
    let record = change.events.into_iter().find_map(|e| match e {
        RunEvent::Closed(c) => Some(c.record),
        _ => None,
    });
    let part = serde_json::to_value(&record.unwrap().parts[0]).unwrap();
    assert_ne!(part["timeSource"], "typed", "{part}");
}

/// A purge, an aborted steam and a Redo leave the cup, so what was set stays.
#[test]
fn a_purge_and_a_redo_keep_what_was_set() {
    let mut core = at_25_s(&json!([by_milk(), pour()]));
    assert!(steam(&mut core, 3_000, 2).is_none());
    assert_eq!(wanted(&core).0, 25.0);
    let _ = steam(&mut core, 10_000, 25);
    assert_eq!(wanted(&core).0, 60.0);
    let action = RunAction {
        run_id: run_id(&core),
        step_id: Some(STEP.to_owned()),
        action: RunActionKind::Redo,
    };
    let now = at(&core);
    core.recipe_live_runner_action(action, now, None, None)
        .unwrap();
    assert_eq!(step_statuses(&core)[0], de1_domain::StepStatus::Current);
    assert_eq!(wanted(&core).0, 25.0);
}

/// The shells' JSON: a value, `null` for ↺, and an expected refusal as an
/// ordinary answer.
#[test]
fn the_wire() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk()]));
    let facts = json!({"authority": authority()});
    let mut send = |set: Value| {
        let run = run_id(&core);
        let request =
            json!({"facts": facts, "at": at(&core), "runId": run, "stepId": STEP, "set": set});
        core.recipe_set_steam_step_json(&request.to_string())
            .map(|answer| {
                let answer: Value = serde_json::from_str(&answer).unwrap();
                (answer, step_view(&core))
            })
    };
    let (answer, step) = send(json!({"milkG": 150})).unwrap();
    assert!(answer["capture"].is_object() && answer["events"] == json!([]));
    assert_eq!(step.set_milk_g, Some(150.0));
    let (_, step) = send(json!({"steamS": 25})).unwrap();
    assert_eq!((step.set_milk_g, step.set_s), (None, Some(25.0)));
    let (answer, step) = send(json!({"steamS": 300})).unwrap();
    assert_eq!(answer, json!({"refused": "Set 5 to 120 s"}));
    assert_eq!(step.set_s, Some(25.0));
    let (_, step) = send(Value::Null).unwrap();
    assert_eq!((step.set_milk_g, step.set_s), (None, None));
    assert!(send(json!({"grams": 150})).is_err());
}
