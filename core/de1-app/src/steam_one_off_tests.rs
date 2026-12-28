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
    saved(core);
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
fn restart(core: &mut CremaCore, held_s: u8) -> CremaCore {
    restart_with(core, held_s, |_| {})
}

/// [`restart`], with what comes `before` the run is taken up.
fn restart_with(
    core: &mut CremaCore,
    held_s: u8,
    before: impl FnOnce(&mut CremaCore),
) -> CremaCore {
    saved(core);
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
    before(&mut next);
    let later = RunNow {
        mono_ms: crate::duration_to_ms(next.clock),
        wall_ms: now.wall_ms + 5_000,
    };
    next.recipe_resume_local(&checkpoint, &stamp, later)
        .unwrap();
    next
}

fn step_view(core: &CremaCore) -> SteamStepView {
    core.steam_from_milk_view().step.expect("a pending step")
}

/// The last cup's Done card: what goes back for the next one.
fn reset_line(core: &CremaCore) -> Option<String> {
    let view = core.recipe_run_view().expect("a run");
    view.done.expect("a Done card").reset_line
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
    let back = "Back to 130 g milk for next cup";
    assert_eq!(reset_line(&core).as_deref(), Some(back));
    // Nothing set for that one: no line.
    assert!(steam(&mut core, 60_000, 29).is_some());
    assert_eq!(reset_line(&core), None);

    // With another step to do, the time is back as soon as the steam ends.
    let mut core = at_25_s(&json!([by_milk(), pour()]));
    assert!(steam(&mut core, 5_000, 25).is_none());
    own_time_is_back(&mut core);
}

/// A paired remote's edit (`setSteamStep`) is the hub's own: this cup only,
/// refused late, on a step since left, or out of the step's range.
#[test]
fn a_remote_sets_the_step_for_this_cup() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = tick(&mut core, 10_000);
    let ask = |core: &mut CremaCore, step: &str, value: &str, age_ms: u64| {
        saved(core);
        let now = at(core);
        let args = format!("{},{step},{value},{}", run_id(core), now.mono_ms - age_ms);
        match core.hub_apply_relay_command("setSteamStep", &args, now, None, None) {
            Ok(RecipeHandChange::Checkpoint { mut output, .. }) => {
                report(core, &mut output, true);
                Ok(timeouts(&output))
            }
            Err(RecipeActionError::Refused(message)) => Err(message),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(ask(&mut core, STEP, "25s", 0), Ok(vec![25.0]));
    assert_eq!(step_view(&core).set_s, Some(25.0));
    assert_eq!(ask(&mut core, STEP, "150g", 0).map(|_| ()), Ok(()));
    assert_eq!(step_view(&core).set_milk_g, Some(150.0));
    let before = wanted(&core);
    for (step, value, age_ms, why) in [
        (STEP, "20s", 3_001, "That tap came too late"),
        ("s_gone0001", "20s", 0, de1_domain::MOVED_ON),
        (STEP, "4s", 0, "Set 5 to 120 s"),
        (STEP, "9g", 0, "Set 10 to 1000 g"),
    ] {
        assert_eq!(ask(&mut core, step, value, age_ms), Err(why.to_owned()));
        assert_eq!(wanted(&core), before, "{value}");
    }
    assert_eq!(ask(&mut core, STEP, "reset", 0), Ok(vec![29.0]));
    assert_eq!(step_view(&core).set_milk_g, None);
}

/// The runner's row shows what this cup has, and ↺ the recipe's.
#[test]
fn the_steps_row_shows_what_was_set() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let row = |core: &CremaCore| core.recipe_run_view().unwrap().steps[0].primary.clone();
    for (to, shown) in [
        (Some(SteamSetTo::MilkG(150.0)), "150 g milk"),
        (Some(SteamSetTo::SteamS(25.0)), "25 s"),
        (None, "130 g milk"),
    ] {
        let _ = try_set(&mut core, STEP, to).unwrap();
        assert_eq!(row(&core).as_deref(), Some(shown));
    }
}

/// The Done card's "Back to … for next cup" names what the recipe has.
#[test]
fn the_done_card_names_what_the_step_goes_back_to() {
    let plain = json!({"id": STEP, "kind": "steam"});
    for (step, back) in [
        (for_a_time(STEP, 40.0), "Back to 40 s steam for next cup"),
        (
            plain,
            "Back to the machine\u{2019}s steam time for next cup",
        ),
    ] {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([step]));
        let _ = set(&mut core, SteamSetTo::SteamS(25.0));
        assert!(steam(&mut core, 5_000, 25).is_some());
        assert_eq!(reset_line(&core).as_deref(), Some(back));
    }
}

/// Arming and ending send no event of the Steam card's: its view names the
/// step, or none, as soon as it is read again.
#[test]
fn the_view_has_the_step_as_soon_as_the_run_changes() {
    let mut core = ready();
    assert_eq!(core.steam_from_milk_view().step, None);
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    assert_eq!(step_view(&core).step_id, STEP);
    act(&mut core, RunActionKind::Start);
    act(&mut core, RunActionKind::End);
    assert_eq!(core.steam_from_milk_view().step, None);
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
    let mut next = restart(&mut core, 25);
    let _ = state(&mut next, 2, 0, 1_000);
    assert_eq!(wanted(&next).0, 25.0);
    assert_eq!(step_view(&next).set_s, Some(25.0));
    act(&mut next, RunActionKind::End);
    own_time_is_back(&mut next);

    let _ = weigh(&mut core, 200.0, 2_000);
    assert_eq!(wanted(&core).0, 45.0);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    assert_eq!(wanted(&core).0, 34.0, "150 g × 0.225 s/g");
    let mut next = after(core, Upset::Restart, JUG_G + 200.3, 34);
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
    // From the moment its Start is accepted, to the end of its steam, the DE1
    // keeps the time it began with; a Stop in between frees it.
    let to = Some(SteamSetTo::SteamS(20.0));
    let _ = core.request_machine_state(MachineState::Steam);
    let why = try_set(&mut core, STEP, to).unwrap_err();
    assert_eq!(why, "Finish steaming first");
    let _ = core.request_machine_state(MachineState::Idle);
    assert!(try_set(&mut core, STEP, to).is_ok());
    let _ = state(&mut core, 5, 7, 2_000);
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
        let _ = core.packet_result(&data, false);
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

/// What comes between a value and the steam.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Upset {
    Nothing,
    Restart,
    De1Drop,
    ScaleDrop,
}

const UPSETS: [Upset; 4] = [
    Upset::Nothing,
    Upset::Restart,
    Upset::De1Drop,
    Upset::ScaleDrop,
];

/// `core` after `upset`, with `g` on the cup scale all along: the milk jug
/// when there is anything on it. A jug a scale's new link finds standing
/// there says nothing by itself, so the person names it. The DE1 is Idle, and
/// holds `held_s` after a restart or its own drop.
fn after(mut core: CremaCore, upset: Upset, g: f32, held_s: u8) -> CremaCore {
    let mut t = crate::duration_to_ms(core.clock) + 100;
    match upset {
        Upset::Nothing => {}
        Upset::Restart => {
            core = restart(&mut core, held_s);
            t = 1_000;
        }
        Upset::De1Drop => {
            let _ = core.de1_link_lost();
            let _ = core.reset();
            core.set_ghc_info_for_test(Some(0));
            core.link.settled = true;
            let _ = hold(&mut core, g, t, t + 2_000);
            core.steam_timeout_on_de1 = Some(held_s);
            let mut out = state(&mut core, 2, 0, t + 2_100);
            report(&mut core, &mut out, true);
            let mut out = core.set_steam_flow(1.5);
            report(&mut core, &mut out, true);
            let mut out = mmr(&mut core, MmrRegister::SerialNumber, SERIAL, t + 2_200);
            report(&mut core, &mut out, true);
            t += 2_300;
        }
        Upset::ScaleDrop => {
            core.disconnect_scale();
            let _ = tick(&mut core, t);
            core.connect_scale("BOOKOO_SC", &[]);
            t += 100;
        }
    }
    let _ = hold(&mut core, g, t, t + 1_500);
    if g > 0.0 && matches!(upset, Upset::Restart | Upset::ScaleDrop) {
        let _ = core.pick_container(de1_domain::ScaleRole::Cup, Some("container:jug"));
    }
    let _ = hold(&mut core, g, t + 1_600, t + 4_000);
    core
}

/// The timeout the DE1 holds as steam starts now.
fn steams_for(core: &mut CremaCore) -> Option<f32> {
    let t = crate::duration_to_ms(core.clock) + 100;
    let _ = tick(core, t);
    let _ = state(core, 5, 7, t + 100);
    core.known_steam_timeout()
}

/// Seconds set beside a weighed jug hold while that jug stands there.
#[test]
fn seconds_hold_while_the_same_jug_stands() {
    for upset in UPSETS {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
        let _ = weigh(&mut core, 200.0, 1_000);
        let _ = set(&mut core, SteamSetTo::SteamS(25.0));
        let mut core = after(core, upset, JUG_G + 200.3, 25);
        assert_eq!(wanted(&core).0, 25.0, "{upset:?}");
        // The jug lifted and put back is a new weigh.
        let t = crate::duration_to_ms(core.clock) + 100;
        let _ = hold(&mut core, 0.0, t, t + 1_500);
        let mut core = after(core, upset, 0.0, 25);
        assert_eq!(wanted(&core).0, 25.0, "{upset:?}, lifted");
        let t = crate::duration_to_ms(core.clock) + 100;
        let _ = weigh(&mut core, 200.0, t);
        assert_eq!(steams_for(&mut core), Some(45.0), "{upset:?}, put back");
    }
}

/// Milk weighed after a value is the newer one, with the jug at the wand.
#[test]
fn a_newer_weigh_stays_newer() {
    for upset in UPSETS {
        for to in [SteamSetTo::SteamS(25.0), SteamSetTo::MilkG(150.0)] {
            let mut core = ready();
            arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
            let _ = set(&mut core, to);
            let _ = weigh(&mut core, 200.0, 1_000);
            assert_eq!(wanted(&core).0, 45.0);
            let _ = hold(&mut core, 0.0, 6_000, 8_000);
            let mut core = after(core, upset, 0.0, 45);
            assert_eq!(steams_for(&mut core), Some(45.0), "{upset:?} {to:?}");
        }
    }
}

/// A weigh that gave a time ended the seconds for good: milk poured off after
/// it, too little to time, falls to the recipe's.
#[test]
fn seconds_a_weigh_replaced_never_come_back() {
    for upset in UPSETS {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
        let _ = set(&mut core, SteamSetTo::SteamS(90.0));
        let _ = weigh(&mut core, 200.0, 1_000);
        assert_eq!(wanted(&core).0, 45.0);
        let mut core = after(core, upset, JUG_G + 200.3, 45);
        let t = crate::duration_to_ms(core.clock) + 100;
        let _ = hold(&mut core, JUG_G + 30.3, t, t + 2_000);
        assert_eq!(wanted(&core).0, 25.0, "{upset:?}: the recipe's seconds");
        let mut core = after(core, upset, JUG_G + 30.3, 25);
        assert_eq!(steams_for(&mut core), Some(25.0), "{upset:?}");
        assert_eq!(step_view(&core).set_s, None);
    }
}

/// The reset takes off what the person set and leaves the milk they weighed
/// (settings-layering §2.4).
#[test]
fn the_reset_leaves_the_weigh() {
    for to in [SteamSetTo::SteamS(25.0), SteamSetTo::MilkG(150.0)] {
        for upset in UPSETS {
            let mut core = ready();
            arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
            let _ = weigh(&mut core, 200.0, 1_000);
            let _ = set(&mut core, to);
            assert_ne!(wanted(&core).0, 45.0);
            let mut core = after(core, upset, JUG_G + 200.3, 25);
            let _ = try_set(&mut core, STEP, None).unwrap();
            assert_eq!(wanted(&core).0, 45.0, "{upset:?} {to:?}");
            assert_eq!(steams_for(&mut core), Some(45.0), "{upset:?} {to:?}");
        }
    }
}

/// The Steam part of the record the run closed with, in `events`.
fn steam_part_of(events: Vec<RunEvent>) -> Value {
    let record = events.into_iter().find_map(|e| match e {
        RunEvent::Closed(c) => Some(c.record),
        _ => None,
    });
    serde_json::to_value(&record.expect("closed").parts[0]).unwrap()
}

/// A Redo set to other milk and never steamed changes nothing of what the
/// record says of the steam that ran.
#[test]
fn a_redo_that_never_ran_leaves_the_record() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = tick(&mut core, 1_000);
    let _ = steam(&mut core, 5_000, 29);
    let action = |core: &CremaCore, step: Option<&str>, action| RunAction {
        run_id: run_id(core),
        step_id: step.map(str::to_owned),
        action,
    };
    let redo = action(&core, Some(STEP), RunActionKind::Redo);
    let now = at(&core);
    core.recipe_live_runner_action(redo, now, None, None)
        .unwrap();
    let _ = set(&mut core, SteamSetTo::MilkG(180.0));
    let (end, now) = (action(&core, None, RunActionKind::End), at(&core));
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let part = steam_part_of(run.action(&end, now));
    assert_eq!(part["targetG"], 130.0, "{part}");
    assert_eq!(
        (&part["setS"], &part["timeSource"]),
        (&json!(29.0), &json!("planned"))
    );
}

/// Another jug weighed while this one steams isn't its milk.
#[test]
fn a_jug_weighed_during_the_steam_is_not_its_milk() {
    for before in [None, Some(200.0_f32)] {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk()]));
        let _ = tick(&mut core, 500);
        if let Some(g) = before {
            let _ = weigh(&mut core, g, 1_000);
            let _ = hold(&mut core, 0.0, 6_000, 7_500);
        }
        // An empty jug is on the scale as steam starts.
        let _ = place_jug(&mut core, 8_000);
        let _ = state(&mut core, 5, 7, 11_000);
        let _ = hold(&mut core, JUG_G + 160.3, 12_000, 16_000);
        let _ = state(&mut core, 2, 0, 41_000);
        let change = core.take_recipe_session_change().expect("closed");
        let part = steam_part_of(change.events);
        let weighed = part["weighedG"].as_f64().map(f64::round);
        assert_eq!(weighed, before.map(f64::from), "{part}");
        assert_eq!(part["targetG"], 130.0);
    }
}

/// A recipe nobody set anything on, over the same drops: as before #1207.
#[test]
fn with_nothing_set_the_time_is_as_it_was() {
    let first = |then: Option<f32>, upset| {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
        let _ = weigh(&mut core, 200.0, 1_000);
        let g = then.map_or(0.0, |milk| JUG_G + 0.3 + milk);
        let _ = hold(&mut core, g, 6_000, 8_000);
        wanted(&after(core, upset, g, 45)).0
    };
    for upset in UPSETS {
        // That weigh isn't saved: a restart with the jug gone loses it.
        let lifted = if upset == Upset::Restart { 29.0 } else { 45.0 };
        assert_eq!(first(None, upset), lifted, "{upset:?}");
        assert_eq!(first(Some(200.0), upset), 45.0, "{upset:?}");
        assert_eq!(first(Some(160.0), upset), 36.0, "{upset:?}");
        assert_eq!(first(Some(30.0), upset), 25.0, "{upset:?}");
    }
}

/// The jug a drop finds still standing is no new weigh, so what was typed on
/// the Steam card holds, and a second drink doesn't take the first one's jug.
/// Only a restart, or a scale's own drop for a step with no weigh yet, can't
/// tell.
#[test]
fn a_drop_makes_no_standing_jug_new() {
    for (upset, typed, next) in [
        (Upset::Nothing, 40.0, 29.0),
        (Upset::Restart, 45.0, 45.0),
        (Upset::De1Drop, 40.0, 29.0),
        (Upset::ScaleDrop, 40.0, 45.0),
    ] {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
        let _ = weigh(&mut core, 200.0, 1_000);
        let mut out = core.set_steam_time(40.0);
        report(&mut core, &mut out, true);
        let core = after(core, upset, JUG_G + 200.3, 40);
        assert_eq!(wanted(&core).0, typed, "{upset:?}");

        let mut core = ready();
        let mut second = by_milk();
        second["id"] = json!("s_steam002");
        let steps = json!([by_milk(), second, pour()]);
        arm(&mut core, "recipe:example", &steps);
        let _ = weigh(&mut core, 200.0, 1_000);
        let _ = steam(&mut core, 6_000, 45);
        let _ = hold(&mut core, JUG_G + 200.3, 52_100, 54_000);
        let core = after(core, upset, JUG_G + 200.3, 29);
        assert_eq!(wanted(&core).0, next, "{upset:?}, the second drink");
    }
}

/// A weigh is saved only where the person set a step, and only when it
/// changes what sets it.
#[test]
fn only_a_weigh_that_changes_the_step_is_saved() {
    let count = |core: &mut CremaCore| {
        let mut n = 0;
        while let Some(change) = core.take_recipe_session_change() {
            assert!(change.session_only && change.events.is_empty());
            n += 1;
        }
        n
    };
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    saved(&mut core);
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = hold(&mut core, 0.0, 6_000, 8_000);
    assert_eq!(count(&mut core), 0, "nothing set");

    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    let _ = weigh(&mut core, 200.0, 9_000);
    assert_eq!(count(&mut core), 1, "the weigh");
    let _ = hold(&mut core, JUG_G + 200.3, 14_000, 60_000);
    assert_eq!(count(&mut core), 0, "standing there");
    let _ = hold(&mut core, 0.0, 60_100, 62_000);
    assert_eq!(count(&mut core), 1, "lifted");
}

/// A jug weighed before the recipe was armed stands there as the step is set:
/// it is older.
#[test]
fn a_jug_from_before_the_recipe_is_older() {
    let mut core = ready();
    let _ = weigh(&mut core, 200.0, 1_000);
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    let _ = hold(&mut core, JUG_G + 200.3, 6_000, 8_000);
    assert_eq!(wanted(&core).0, 25.0);
}

// ── Before Start (#1494) ────────────────────────────────────────────────

/// `steps` picked, and not armed.
fn picked(core: &mut CremaCore, steps: &Value) -> RecipeDoc {
    let doc = recipe(steps);
    let json = serde_json::to_string(&doc).unwrap();
    let now = crate::duration_to_ms(core.clock);
    let _ = core
        .set_picked_recipe_json(Some(&json), Some("{}"), now)
        .unwrap();
    doc
}

fn set_ready(core: &mut CremaCore, to: SteamSetTo) {
    let now = at(core);
    let _ = core
        .recipe_set_steam_step("", STEP, Some(to), now)
        .expect("set");
}

fn ready_step(core: &CremaCore, doc: &RecipeDoc) -> Option<SteamStepView> {
    let request = json!({ "doc": doc }).to_string();
    let view: Value =
        serde_json::from_str(&core.recipe_ready_view_json(&request).unwrap()).unwrap();
    serde_json::from_value(view["steam"].clone()).unwrap()
}

/// The ready view's Steam step is the one Start gives, whatever was set or
/// weighed, in either order. Seconds that equal the recipe's own fallback
/// (25 s) are set all the same, over the calibration's 29 s.
/// Milk that stood there when a value was set is older than it, and milk
/// weighed since is newer, as on an armed run.
#[test]
fn the_ready_views_steam_step_is_the_armed_one() {
    let milk = |core: &mut CremaCore| {
        let _ = weigh(core, 200.0, 1_000);
    };
    let seconds = |core: &mut CremaCore| set_ready(core, SteamSetTo::SteamS(25.0));
    let grams = |core: &mut CremaCore| set_ready(core, SteamSetTo::MilkG(150.0));
    let off = |core: &mut CremaCore| {
        let _ = core.set_steam_from_milk(false);
    };
    let later = |core: &CremaCore| crate::duration_to_ms(core.clock) + 100;
    let refill = |core: &mut CremaCore| {
        let t = later(core);
        let _ = hold(core, JUG_G + 230.3, t, t + 2_000);
    };
    let lift = |core: &mut CremaCore| {
        let t = later(core);
        let _ = hold(core, 0.0, t, t + 3_000);
    };
    let again = |core: &mut CremaCore| {
        let t = later(core);
        let _ = weigh(core, 200.0, t);
    };
    let reset = |core: &mut CremaCore| {
        let now = at(core);
        core.recipe_set_steam_step("", STEP, None, now)
            .expect("reset");
    };
    type Does<'a> = &'a dyn Fn(&mut CremaCore);
    // Named, what is done, the seconds and grams shown as set, and the time
    // of a step by milk.
    type Case<'a> = (&'a str, &'a [Does<'a>], Option<f32>, Option<f32>, f32);
    let cases: [Case; 14] = [
        ("as stored", &[], None, None, 29.0),
        ("seconds", &[&seconds], Some(25.0), None, 25.0),
        ("grams", &[&grams], None, Some(150.0), 34.0),
        (
            "grams, then seconds",
            &[&grams, &seconds],
            Some(25.0),
            None,
            25.0,
        ),
        ("milk", &[&milk], None, None, 45.0),
        (
            "milk, then seconds",
            &[&milk, &seconds],
            Some(25.0),
            None,
            25.0,
        ),
        (
            "milk, then grams",
            &[&milk, &grams],
            None,
            Some(150.0),
            34.0,
        ),
        (
            "seconds, then a weigh",
            &[&seconds, &milk],
            None,
            None,
            45.0,
        ),
        (
            "milk, seconds, refill",
            &[&milk, &seconds, &refill],
            None,
            None,
            52.0,
        ),
        (
            "milk, grams, refill",
            &[&milk, &grams, &refill],
            None,
            Some(150.0),
            52.0,
        ),
        (
            "milk, seconds, lift",
            &[&milk, &seconds, &lift],
            Some(25.0),
            None,
            25.0,
        ),
        (
            "milk, seconds, back",
            &[&milk, &seconds, &lift, &again],
            None,
            None,
            45.0,
        ),
        (
            "milk, seconds, reset",
            &[&milk, &seconds, &reset],
            None,
            None,
            45.0,
        ),
        ("no steam from milk", &[&milk, &off], None, None, 29.0),
    ];
    for (case, does, set_s, set_milk_g, by_milk_s) in cases {
        for (steps, timed) in [
            (json!([by_milk(), pour()]), false),
            (json!([pour(), for_a_time(STEP, 25.0)]), true),
        ] {
            if timed && case.contains("grams") {
                continue;
            }
            // A weigh gives a step for a time none, so it ends no seconds.
            let set_s = if timed && case.contains("seconds") && !case.contains("reset") {
                Some(25.0)
            } else {
                set_s
            };
            let mut core = ready();
            let doc = picked(&mut core, &steps);
            for step in does {
                step(&mut core);
            }
            let shown = ready_step(&core, &doc).expect("a Steam step");
            assert_eq!(
                (shown.set_s, shown.set_milk_g),
                (set_s, set_milk_g),
                "{case}"
            );
            assert!(!shown.on_de1, "{case}");
            let time_s = if timed { 25.0 } else { by_milk_s };
            assert_eq!(shown.time.seconds, Some(time_s), "{case}, timed: {timed}");
            assert!(
                core.take_recipe_session_change().is_none(),
                "{case}: nothing to save before Start"
            );
            let on_scale = core.milk_on_scales().map(|w| w.milk_g);
            arm(&mut core, "recipe:example", &steps);
            hold_on(&mut core, on_scale);
            assert_eq!(wanted(&core).0, time_s, "{case}: what the DE1 gets");
            let armed = SteamStepView {
                on_de1: false,
                ..step_view(&core)
            };
            assert_eq!(shown, armed, "{case}, timed: {timed}");
        }
    }
}

/// The next readings, the scale as it is.
fn hold_on(core: &mut CremaCore, milk_g: Option<f32>) {
    let t = crate::duration_to_ms(core.clock) + 100;
    let g = milk_g.map_or(0.0, |g| JUG_G + g);
    let _ = hold(core, g, t, t + 1_000);
}

#[test]
fn a_ready_view_with_no_steam_step_has_none() {
    let mut core = ready();
    let doc = picked(&mut core, &json!([pour()]));
    assert_eq!(ready_step(&core, &doc), None);
}

/// The second drink's seconds, set while the scale is away: the first one's
/// jug, there when the scale is back, is older too.
#[test]
fn a_value_set_while_the_scale_is_away_holds() {
    let late = "s_steam002";
    let mut second = by_milk();
    second["id"] = json!(late);
    let mut core = ready();
    let steps = json!([by_milk(), second, pour()]);
    arm(&mut core, "recipe:example", &steps);
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = steam(&mut core, 6_000, 45);
    core.disconnect_scale();
    let _ = try_set(&mut core, late, Some(SteamSetTo::SteamS(25.0))).unwrap();
    let core = after(core, Upset::ScaleDrop, JUG_G + 200.3, 25);
    assert_eq!(wanted(&core).0, 25.0);
}

/// A weigh the DE1's calibration times only once it is back, with the jug at
/// the wand by then, ends the seconds before it all the same.
#[test]
fn a_weigh_timed_with_the_jug_lifted_ends_the_seconds() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = set(&mut core, SteamSetTo::SteamS(90.0));
    let _ = core.de1_link_lost();
    let _ = core.reset();
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = hold(&mut core, 0.0, 6_000, 8_000);
    let mut core = after(core, Upset::De1Drop, 0.0, 90);
    assert_eq!(wanted(&core).0, 45.0);
    let _ = core.remove_steam_calibration_point(point().at_ms);
    assert_eq!(steams_for(&mut core), Some(25.0), "the recipe's seconds");
}

/// A scale found empty says the jug is gone: the next one is a new weigh,
/// though it holds as much as the last.
#[test]
fn an_empty_scale_means_the_jug_is_gone() {
    for upset in [Upset::Restart, Upset::ScaleDrop] {
        let mut core = ready();
        arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
        let _ = weigh(&mut core, 200.0, 1_000);
        let _ = set(&mut core, SteamSetTo::SteamS(25.0));
        let mut core = after(core, upset, 0.0, 25);
        assert_eq!(wanted(&core).0, 25.0, "{upset:?}");
        // Put down full, and named: no empty jug is seen first.
        let t = crate::duration_to_ms(core.clock) + 100;
        let _ = hold(&mut core, JUG_G + 200.3, t, t + 1_500);
        let _ = core.pick_container(de1_domain::ScaleRole::Cup, Some("container:jug"));
        let _ = hold(&mut core, JUG_G + 200.3, t + 1_600, t + 4_000);
        assert_eq!(steams_for(&mut core), Some(45.0), "{upset:?}");
    }
}

/// The same with the scale found empty before the saved run is taken up.
#[test]
fn a_run_taken_up_after_the_scale_read_empty_has_no_jug() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    let mut next = restart_with(&mut core, 25, |next| {
        let _ = hold(next, 0.0, 1_000, 3_000);
    });
    let _ = hold(&mut next, 0.0, 3_100, 3_200);
    let _ = hold(&mut next, JUG_G + 200.3, 3_300, 4_800);
    let _ = next.pick_container(de1_domain::ScaleRole::Cup, Some("container:jug"));
    let _ = hold(&mut next, JUG_G + 200.3, 4_900, 7_000);
    assert_eq!(wanted(&next).0, 45.0);
}

/// The jug stands on the scale whose link went: the other one, empty, says
/// nothing of it.
#[test]
fn another_scale_found_empty_says_nothing_of_the_jug() {
    let mut core = ready();
    arm(&mut core, "recipe:example", &json!([by_milk(), pour()]));
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    core.disconnect_scale();
    core.connect_dose_scale("BOOKOO_SC", &[]);
    for i in 0..30 {
        let _ = core.on_notification(Source::DoseScaleWeight, &bookoo(0.0), 6_000 + i * 100);
    }
    let mut core = after(core, Upset::ScaleDrop, JUG_G + 200.3, 25);
    assert_eq!(steams_for(&mut core), Some(25.0));
}

/// Two Steam steps: what is weighed or typed at one leaves the other's weigh.
#[test]
fn each_step_keeps_its_own_weigh() {
    let late = "s_steam002";
    let mut second = by_milk();
    second["id"] = json!(late);
    for typed in [false, true] {
        let mut core = ready();
        arm(
            &mut core,
            "recipe:example",
            &json!([by_milk(), second, pour()]),
        );
        act(&mut core, RunActionKind::Start);
        let _ = tick(&mut core, 1_000);
        let _ = steam(&mut core, 2_000, 29);
        try_set(&mut core, late, Some(SteamSetTo::MilkG(150.0))).unwrap();
        let _ = weigh(&mut core, 200.0, 40_000);
        assert_eq!(wanted(&core).0, 45.0);
        let _ = hold(&mut core, 0.0, 45_000, 47_000);
        saved(&mut core);
        let (run_id, now) = (run_id(&core), at(&core));
        let redo = RunAction {
            run_id,
            step_id: Some(STEP.to_owned()),
            action: RunActionKind::Redo,
        };
        core.recipe_live_runner_action(redo, now, None, None)
            .expect("taken");
        if typed {
            let _ = core.set_steam_time(50.0);
        } else {
            let _ = weigh(&mut core, 160.0, 48_000);
            assert_eq!(wanted(&core).0, 36.0);
        }
        act(&mut core, RunActionKind::Skip);
        assert_eq!(core.overlay_steam().expect("pending").step_id, late);
        assert_eq!(wanted(&core).0, 45.0, "typed: {typed}");
    }
}

// ── Brew's Save (settings-layering §2.9, #1390) ──

fn recipe(steps: &Value) -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:example", "name": "Example drink", "steps": steps,
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap()
}

/// Tell the core `doc` is stored, by a Save of `plan` or its Undo.
fn tell(core: &mut CremaCore, doc: &RecipeDoc, plan: &de1_domain::QuickSaveRecipe, undo: bool) {
    saved(core);
    let cup = serde_json::from_value(plan.cup.clone()).unwrap();
    let (facts, now) = (RecipeFacts::default(), at(core));
    let change = core.recipe_saved(doc.clone(), Default::default(), &facts, &cup, undo, now);
    let Ok(RecipeHandChange::Checkpoint { mut output, .. }) = change else {
        panic!("{change:?}");
    };
    report(core, &mut output, true);
}

fn save(core: &mut CremaCore, steps: &Value) -> (RecipeDoc, de1_domain::QuickSaveRecipe) {
    let plan = core.recipe_quick_save(&recipe(steps)).expect("to save");
    assert!(plan.changed);
    let doc = RecipeDoc::from_value(plan.doc.clone()).unwrap();
    tell(core, &doc, &plan, false);
    (doc, plan)
}

/// 150 g saved over the recipe's 130 g: this cup's time stays, nothing is
/// "set for this cup" any more, and the next cup asks for 150 g too.
#[test]
fn saved_milk_is_the_next_cups() {
    let steps = json!([by_milk(), pour()]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &steps);
    act(&mut core, RunActionKind::Start);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let _ = tick(&mut core, 1_000);
    let time = wanted(&core).0;
    let (doc, _) = save(&mut core, &steps);
    assert_eq!(wanted(&core).0, time);
    assert_eq!(step_view(&core).set_milk_g, None);
    let row = core.recipe_run_view().unwrap().steps.remove(0);
    assert_eq!(row.primary.as_deref(), Some("150 g milk"));
    let detail = serde_json::to_value(&row.detail).unwrap();
    assert_eq!(detail["content"]["milkG"], json!(150.0));
    // The reset has nothing to take back.
    let _ = try_set(&mut core, STEP, None).unwrap();
    assert_eq!(wanted(&core).0, time);
    assert_eq!(core.recipe_quick_save(&doc), None);

    let only = json!([by_milk()]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &only);
    act(&mut core, RunActionKind::Start);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let _ = save(&mut core, &only);
    let record = steam(&mut core, 5_000, 34).expect("closed");
    let de1_domain::RecipeEntry::Doc(asked) = &record.recipe else {
        panic!("no recipe");
    };
    assert_eq!(**asked, recipe(&only), "what the recipe asked for");
    assert_eq!(reset_line(&core), None);
    assert_eq!(wanted(&core).0, time, "the next cup");
}

/// Seconds go to a step that steams for a time. On a step by milk they would
/// do nothing next time, so they stay this cup's.
#[test]
fn seconds_are_saved_on_a_timed_step_only() {
    let timed = json!([for_a_time(STEP, 40.0)]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &timed);
    let _ = set(&mut core, SteamSetTo::SteamS(25.0));
    let _ = save(&mut core, &timed);
    assert_eq!(step_view(&core).set_s, None);
    assert_eq!(step_view(&core).time.source, SteamTimeSource::Step);
    assert_eq!(wanted(&core).0, 25.0);
    assert!(steam(&mut core, 5_000, 25).is_some());
    assert_eq!((wanted(&core).0, reset_line(&core)), (25.0, None));

    let steps = json!([by_milk()]);
    let core = at_25_s(&steps);
    assert_eq!(core.recipe_quick_save(&recipe(&steps)), None);
}

/// Each Steam step gets its own value, the later one's too.
#[test]
fn each_steam_step_gets_its_own_value() {
    let steps = json!([by_milk(), for_a_time("s_steam002", 40.0)]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &steps);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let _ = try_set(&mut core, "s_steam002", Some(SteamSetTo::SteamS(20.0))).unwrap();
    let (doc, _) = save(&mut core, &steps);
    let doc = serde_json::to_value(&doc).unwrap();
    assert_eq!(doc["steps"][0]["milkG"], json!(150.0));
    assert_eq!(doc["steps"][0]["steamS"], json!(25.0));
    assert_eq!(doc["steps"][1]["steamS"], json!(20.0));
}

/// Undo while the cup is made: the value is this cup's again, and its reset
/// goes back to the recipe's.
#[test]
fn undo_makes_the_milk_this_cups_again() {
    let steps = json!([by_milk(), pour()]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &steps);
    act(&mut core, RunActionKind::Start);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let time = wanted(&core).0;
    let (_, plan) = save(&mut core, &steps);
    tell(&mut core, &recipe(&steps), &plan, true);
    assert_eq!(step_view(&core).set_milk_g, Some(150.0));
    assert_eq!(wanted(&core).0, time);
    let _ = try_set(&mut core, STEP, None).unwrap();
    assert_eq!(wanted(&core).0, 29.0);
}

/// Save changes neither the time nor which of a weigh and a value is newer.
#[test]
fn a_saved_value_keeps_its_order_against_a_weigh() {
    let steps = json!([by_milk(), pour()]);
    let mut core = ready();
    arm(&mut core, "recipe:example", &steps);
    let _ = weigh(&mut core, 200.0, 1_000);
    let _ = set(&mut core, SteamSetTo::MilkG(150.0));
    let _ = save(&mut core, &steps);
    assert_eq!(wanted(&core).0, 34.0);
    let _ = hold(&mut core, JUG_G + 200.3, 6_000, 8_000);
    assert_eq!(wanted(&core).0, 34.0, "the jug still standing there");
    let _ = hold(&mut core, JUG_G + 160.3, 8_100, 10_000);
    assert_eq!(wanted(&core).0, 36.0, "weighed since");
}

/// The Undo makes the value this cup's own again, unless its steam runs.
#[test]
fn an_undone_save_during_steam_leaves_the_step() {
    let steps = json!([for_a_time(STEP, 12.0), pour()]);
    for steaming in [false, true] {
        let mut core = ready();
        arm(&mut core, "recipe:example", &steps);
        let _ = set(&mut core, SteamSetTo::SteamS(20.0));
        let (_, plan) = save(&mut core, &steps);
        assert_eq!((wanted(&core).0, step_view(&core).set_s), (20.0, None));
        if steaming {
            let _ = state(&mut core, 5, 7, 5_000);
        }
        tell(&mut core, &recipe(&steps), &plan, true);
        assert_eq!(wanted(&core).0, 20.0);
        let own = (!steaming).then_some(20.0);
        assert_eq!(step_view(&core).set_s, own, "{steaming}");
    }
}
