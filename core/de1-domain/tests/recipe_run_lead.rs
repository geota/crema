//! What leads the runner's card and what it stands on
//! (`planning/specs/recipe-brew-page.md` §3): for every step kind and end
//! rule, by the runner's own rules.

use de1_domain::{
    DeviceRole, FlowEnd, MachineSession, RecipeDoc, RecipeRun, RecipeRunView, RunAction,
    RunActionKind, RunArm, RunLead, RunNow, RunReading, StepResult, StepStatus,
};
use serde_json::{Value, json};

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: 1_790_000_000_000 + ms,
    }
}

/// `steps`, started at 0.
fn started(steps: Value) -> RecipeRun {
    let doc = RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1, "steps": steps
    }))
    .unwrap();
    let mut run = RecipeRun::arm(doc, RunArm::default(), "run:1".into(), now(0));
    act(&mut run, RunActionKind::Start, 0);
    run
}

fn act(run: &mut RecipeRun, action: RunActionKind, at: u64) {
    let step_id = run.current_index().map(|i| run.doc().steps[i].id.clone());
    let run_id = run.run_id().to_owned();
    run.action(
        &RunAction {
            run_id,
            step_id,
            action,
        },
        now(at),
    );
    run.tick(now(at));
}

fn weigh(run: &mut RecipeRun, g: f32, at: u64) {
    run.reading(
        &RunReading {
            role: DeviceRole::CupScale,
            weight_g: g,
            flow_g_s: None,
        },
        now(at),
    );
}

/// The view at `at`, with its scale reading or not.
fn view(run: &RecipeRun, reads: bool, at: u64) -> RecipeRunView {
    let mut view = run.view(now(at));
    run.put_lead(&mut view, |_| reads, None, now(at));
    view
}

fn lead(run: &RecipeRun, reads: bool, at: u64) -> (RunLead, bool) {
    let v = view(run, reads, at);
    (v.lead.expect("a run in progress"), v.waits_for_next)
}

fn total(kind: &str, g: u32, more: Value) -> Value {
    let mut step = json!({"id": "s_step0001", "kind": kind,
                          "target": {"mode": "total", "g": g, "on": "cupScale"}});
    let more = more.as_object().unwrap().clone();
    step.as_object_mut().unwrap().extend(more);
    step
}

fn wait() -> Value {
    json!({"id": "s_last0001", "kind": "wait", "durationS": 30})
}

/// A step that only a tap ends has nothing to measure, whatever its kind.
#[test]
fn steps_with_no_measure_lead_with_the_instruction() {
    for kind in [
        "add",
        "pour",
        "bloom",
        "stir",
        "press",
        "wait",
        "steep",
        "instruction",
        "drawdown",
    ] {
        let run = started(json!([{"id": "s_step0001", "kind": kind, "advance": "manual"}, wait()]));
        for reads in [true, false] {
            assert_eq!(
                lead(&run, reads, 5_000),
                (RunLead::Instruction, true),
                "{kind}"
            );
        }
    }
    // A hand step of a newer Crema.
    let run = started(json!([
        {"id": "s_step0001", "group": "hand", "kind": "swirl", "label": "Swirl", "body": "Gently"},
        wait()
    ]));
    assert_eq!(lead(&run, true, 5_000), (RunLead::Instruction, true));
}

/// Time left leads a timed step; it holds for a tap only once it is up, and
/// only if it is to.
#[test]
fn a_timed_step_leads_with_its_clock() {
    for kind in ["wait", "steep", "stir", "press"] {
        for (advance, held) in [("auto", false), ("manual", true)] {
            let run = started(json!([
                {"id": "s_step0001", "kind": kind, "durationS": 20, "advance": advance}, wait()
            ]));
            assert_eq!(lead(&run, false, 5_000), (RunLead::Time, false), "{kind}");
            assert_eq!(lead(&run, false, 20_000), (RunLead::Time, held), "{kind}");
        }
    }
    // A Drawdown's guide time never ends it.
    let run = started(json!([
        {"id": "s_step0001", "kind": "drawdown", "durationS": 60, "advance": "manual"}, wait()
    ]));
    assert_eq!(lead(&run, true, 5_000), (RunLead::Time, true));
}

/// A weight step leads with the weight on a scale that reads; else with the
/// amount to add, on Next.
#[test]
fn a_weight_step_leads_with_the_weight_while_the_scale_reads() {
    for kind in ["add", "pour", "bloom"] {
        let mut run = started(json!([total(kind, 100, json!({})), wait()]));
        assert_eq!(
            lead(&run, true, 0),
            (RunLead::Instruction, true),
            "no reading"
        );
        weigh(&mut run, 40.0, 1_000);
        assert_eq!(lead(&run, true, 1_000), (RunLead::Weight, false), "{kind}");
        let lost = view(&run, false, 3_000);
        assert_eq!(lost.lead, Some(RunLead::Instruction), "{kind}");
        assert_eq!(lost.steps[0].weighs_from_g, None, "no old reading");
        assert!(lost.waits_for_next);
        assert_eq!(lost.steps[0].target.unwrap().g, 100.0);
    }
}

/// An Add counts from its start, a Pour is the vessel's total.
#[test]
fn add_counts_from_its_start_and_pour_is_a_total() {
    let mut run = started(json!([
        total("pour", 100, json!({})),
        {"id": "s_add00001", "kind": "add", "target": {"mode": "add", "g": 50, "on": "cupScale"}},
        wait()
    ]));
    weigh(&mut run, 40.0, 1_000);
    assert_eq!(view(&run, true, 1_000).steps[0].weighs_from_g, Some(0.0));
    weigh(&mut run, 102.0, 2_000);
    let v = view(&run, true, 2_000);
    assert_eq!(v.steps[1].weighs_from_g, Some(102.0));
    assert_eq!(v.steps[0].weighs_from_g, None, "only the current step's");
    weigh(&mut run, 130.0, 3_000);
    assert_eq!(view(&run, true, 3_000).steps[1].weighs_from_g, Some(102.0));
    weigh(&mut run, 153.0, 4_000);
    let done = view(&run, true, 4_000).steps[1].result.unwrap();
    assert_eq!(done.weight_g, Some(51.0));
}

/// A timed Pour or Bloom: the weight, then once it is reached the time left.
/// Above the target nothing goes back. A lost scale leaves the timer.
#[test]
fn a_timed_pour_leads_with_the_time_after_its_weight() {
    for kind in ["pour", "bloom"] {
        for (advance, held) in [("auto", false), ("manual", true)] {
            let steps = || {
                let more = json!({"durationS": 45, "advance": advance});
                json!([total(kind, 50, more), wait()])
            };
            let mut run = started(steps());
            weigh(&mut run, 20.0, 1_000);
            assert_eq!(lead(&run, true, 1_000), (RunLead::Weight, false));
            assert_eq!(lead(&run, false, 1_000), (RunLead::Time, false), "lost");
            assert!(!view(&run, true, 1_000).steps[0].target_met);
            for (g, at) in [(51.0, 8_000), (58.0, 9_000), (49.0, 10_000)] {
                weigh(&mut run, g, at);
                assert_eq!(lead(&run, true, at), (RunLead::Time, false), "{g}");
                assert!(view(&run, true, at).steps[0].target_met);
            }
            assert_eq!(lead(&run, true, 45_000), (RunLead::Time, held));
        }
    }
}

/// A pour that holds for a tap waits for Next from its weight on. Tapped past
/// it, the step keeps what was really poured.
#[test]
fn a_manual_pour_past_its_target_waits_and_records_what_was_poured() {
    let steps = json!([total("pour", 100, json!({"advance": "manual"})), wait()]);
    let mut run = started(steps);
    weigh(&mut run, 90.0, 4_000);
    assert_eq!(lead(&run, true, 4_000), (RunLead::Weight, false));
    weigh(&mut run, 101.0, 5_000);
    assert_eq!(lead(&run, true, 5_000), (RunLead::Weight, true));
    weigh(&mut run, 112.0, 7_000);
    act(&mut run, RunActionKind::Next, 8_000);
    let v = view(&run, true, 8_000);
    let recorded = StepResult {
        weight_g: Some(112.0),
        seconds: Some(8.0),
    };
    assert_eq!(v.steps[0].result, Some(recorded));
    assert_eq!(v.steps[1].result, None);
}

/// Nothing is made up: a skipped step has no result, one with no scale its
/// time alone.
#[test]
fn a_finished_step_says_only_what_was_recorded() {
    let steps = || json!([total("pour", 100, json!({})), wait()]);
    let mut run = started(steps());
    act(&mut run, RunActionKind::Skip, 3_000);
    assert_eq!(view(&run, true, 3_000).steps[0].result, None);
    let mut run = started(steps());
    act(&mut run, RunActionKind::Next, 3_000);
    let recorded = StepResult {
        weight_g: None,
        seconds: Some(3.0),
    };
    assert_eq!(view(&run, true, 3_000).steps[0].result, Some(recorded));
}

/// Back to a step: it won't end on a weight again, so it waits for Next. One
/// left early was never reached.
#[test]
fn a_step_gone_back_to_waits_for_next() {
    for (g, met) in [(101.0, true), (60.0, false)] {
        let mut run = started(json!([total("pour", 100, json!({})), wait()]));
        weigh(&mut run, g, 2_000);
        if !met {
            act(&mut run, RunActionKind::Next, 3_000);
        }
        act(&mut run, RunActionKind::Back, 4_000);
        let v = view(&run, true, 4_000);
        assert_eq!((v.lead, v.waits_for_next), (Some(RunLead::Weight), true));
        assert_eq!(v.steps[0].target_met, met, "{g}");
        assert_eq!(v.steps[0].result, None, "it is current again");
    }
}

/// A machine step leads with its own card, and a lost one with what to do.
#[test]
fn machine_steps_lead_with_their_own() {
    let steps = [
        (
            json!({"id": "s_step0001", "kind": "shot", "doseG": 18,
                   "profile": {"type": "profile", "id": "p", "name": "Example"}}),
            MachineSession::Shot,
            Some(35.5),
            RunLead::Shot,
        ),
        (
            json!({"id": "s_step0001", "kind": "water", "amount": {"mode": "grams", "value": 90}}),
            MachineSession::Water,
            // A cup's water isn't weighed.
            None,
            RunLead::Water,
        ),
        (
            json!({"id": "s_step0001", "kind": "steam", "milkG": 130}),
            MachineSession::Steam,
            None,
            RunLead::Steam,
        ),
    ];
    for (step, session, weighed_g, expected) in steps {
        let mut run = started(json!([step, wait()]));
        assert_eq!(lead(&run, true, 1_000), (expected, false));
        let (claim, _) = run.flow_started_claim(session, now(2_000));
        assert_eq!(lead(&run, true, 9_000), (expected, false));
        let mut lost = run.clone();
        lost.flow_lost_claimed(&claim.unwrap(), session);
        let v = view(&lost, true, 12_000);
        // A steam whose end is missed may have been a purge: its step is
        // still to do.
        let unsure = session != MachineSession::Steam;
        assert_eq!(v.steps[0].status == StepStatus::Unconfirmed, unsure);
        let after = if unsure {
            RunLead::Instruction
        } else {
            expected
        };
        assert_eq!((v.lead, v.waits_for_next), (Some(after), false));
        run.flow_ended(
            &FlowEnd {
                kind: session,
                id: "flow:a".into(),
                kept: true,
                ran_s: Some(20.0),
                weighed_g,
                finish_measured_c: None,
                steam_ran: None,
                previous_profile: false,
                started_ms: now(2_000).wall_ms,
            },
            now(22_000),
        );
        let recorded = StepResult {
            weight_g: weighed_g,
            seconds: Some(20.0),
        };
        assert_eq!(view(&run, true, 22_000).steps[0].result, Some(recorded));
    }
}

/// Only a run in progress has a lead; paused it keeps it and waits for
/// Resume, not Next.
#[test]
fn only_a_run_in_progress_has_a_lead() {
    let doc = json!([{"id": "s_step0001", "kind": "stir", "advance": "manual"}]);
    let mut run = started(doc);
    act(&mut run, RunActionKind::Pause, 1_000);
    assert_eq!(lead(&run, true, 1_000), (RunLead::Instruction, false));
    act(&mut run, RunActionKind::Resume, 2_000);
    act(&mut run, RunActionKind::Next, 3_000);
    let v = view(&run, true, 3_000);
    assert_eq!((v.lead, v.waits_for_next), (None, false));
}

/// What runs on the DE1 leads whatever step is current, an armed run's too.
/// The step stays the current one, with its own facts.
#[test]
fn a_flow_outside_its_step_leads() {
    let flows = [
        (MachineSession::Shot, RunLead::Shot),
        (MachineSession::Water, RunLead::Water),
        (MachineSession::Steam, RunLead::Steam),
    ];
    let steps = [
        total("pour", 100, json!({"advance": "manual"})),
        wait(),
        json!({"id": "s_step0001", "kind": "steam", "milkG": 130}),
    ];
    for step in steps {
        let doc = RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
            "steps": [step.clone()]
        }))
        .unwrap();
        let armed = RecipeRun::arm(doc, RunArm::default(), "run:1".into(), now(0));
        let mut run = started(json!([step]));
        weigh(&mut run, 40.0, 1_000);
        let own = view(&run, true, 2_000);
        for (flow, lead) in flows {
            let mut v = armed.view(now(2_000));
            armed.put_lead(&mut v, |_| true, None, now(2_000));
            assert_eq!(v.lead, None, "armed");
            armed.put_lead(&mut v, |_| true, Some(flow), now(2_000));
            assert_eq!(v.lead, Some(lead), "armed");

            let mut v = run.view(now(2_000));
            run.put_lead(&mut v, |_| true, Some(flow), now(2_000));
            let expected = RecipeRunView {
                lead: Some(lead),
                ..own.clone()
            };
            assert_eq!(v, expected);
        }
    }
}

/// A waiting Water step has its grams: × the shot as targeted, then as
/// poured, and no more than the DE1 gives.
#[test]
fn a_waiting_water_step_has_its_grams() {
    let shot = json!({"id": "s_shot0001", "kind": "shot", "doseG": 18,
                      "yieldTarget": {"mode": "grams", "value": 36},
                      "profile": {"type": "profile", "id": "p", "name": "Example"}});
    let water = |mode: &str, x: f32| json!({"id": "s_water001", "kind": "water", "amount": {"mode": mode, "value": x}});
    for (step, before, after) in [
        (water("grams", 90.0), 90.0, 90.0),
        (water("timesShot", 3.0), 108.0, 120.0),
        (water("timesShot", 9.0), 250.0, 250.0),
    ] {
        let mut run = started(json!([shot, step]));
        let v = view(&run, true, 1_000);
        assert_eq!(
            (v.steps[0].water_g, v.steps[1].water_g),
            (None, Some(before))
        );
        let _ = run.flow_started_claim(MachineSession::Shot, now(2_000));
        run.flow_ended(
            &FlowEnd {
                kind: MachineSession::Shot,
                id: "shot:a".into(),
                kept: true,
                ran_s: Some(28.0),
                weighed_g: Some(40.0),
                finish_measured_c: None,
                steam_ran: None,
                previous_profile: false,
                started_ms: now(2_000).wall_ms,
            },
            now(30_000),
        );
        assert_eq!(view(&run, true, 30_000).steps[1].water_g, Some(after));
    }
    let run = started(json!([water("timesShot", 3.0)]));
    assert_eq!(view(&run, true, 1_000).steps[0].water_g, None, "no shot");
}
