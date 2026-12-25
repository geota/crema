//! A remote's recipe taps on the hub (§7.1, M6), through the real frame
//! decode, arm, tick and state-report paths.
use super::super::super::relayed::{RELAY_TAP_MAX_AGE_MS, RELAY_TAP_MAX_AHEAD_MS};
use super::*;

const STEP: &str = "recipeStep";
const END: &str = "endRecipe";
const LATE: &str = "That tap came too late";
const MOVED: &str = "That has already moved on";

fn evidence(core: &CremaCore) -> de1_history::capture::RecipeCaptureGroupEvidence {
    de1_history::capture::RecipeCaptureGroupEvidence {
        stamp: de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "local-test".into(),
            revision: 1,
        },
        run_id: run_id(core),
        has_linked_rows: false,
    }
}

/// The frame as the hub got it, applied at `at`.
fn frame(
    core: &mut CremaCore,
    method: &str,
    args: &str,
    at: u64,
) -> Result<RecipeHandChange, RecipeActionError> {
    let evidence = evidence(core);
    let change = core.hub_apply_relay_command(method, args, now(at), None, Some(&evidence));
    core.pending_recipe_handoffs.clear();
    change
}

/// `recipeStep`'s args for `action` on the step shown, tapped at `tapped`.
fn args(core: &CremaCore, action: &str, tapped: u64) -> String {
    let step = core.recipe_run_view().unwrap().current.unwrap();
    format!("{},{step},{action},{tapped}", run_id(core))
}

fn refusal(result: Result<RecipeHandChange, RecipeActionError>) -> String {
    match result {
        Err(RecipeActionError::Refused(message)) => message,
        other => panic!("not refused: {other:?}"),
    }
}

fn state(core: &CremaCore) -> String {
    core.session_state_json(60_000, WALL0 + 60_000)
}

fn output(change: RecipeHandChange) -> CoreOutput {
    match change {
        RecipeHandChange::Machine(output) | RecipeHandChange::Checkpoint { output, .. } => output,
        RecipeHandChange::Observed(_) => CoreOutput::default(),
    }
}

fn three_steps() -> Value {
    json!([hand_step("s_one00001"), water(), hand_step("s_two00001")])
}

/// Every tap does what the same tap does on the hub's own runner.
#[test]
fn a_remotes_tap_is_the_same_tap_on_the_hub() {
    for (on, word, kind) in [
        (0, "next", RunActionKind::Next),
        (0, "skip", RunActionKind::Skip),
        (1, "skip", RunActionKind::Skip),
        (1, "back", RunActionKind::Back),
        (2, "back", RunActionKind::Back),
        (1, "startMachine", RunActionKind::StartMachine),
        (0, "", RunActionKind::End),
        (1, "", RunActionKind::End),
    ] {
        let mut here = running_on(&three_steps(), on);
        let mut hub = running_on(&three_steps(), on);
        let local = naming(&here, kind);
        let local = here
            .recipe_action(
                local,
                &ActionOrigin::LocalTap,
                now(10_000),
                None,
                Some(&evidence(&here)),
            )
            .unwrap();
        let (method, args) = if kind == RunActionKind::End {
            (END, args(&hub, "x", 10_000).replace(",x,", ","))
        } else {
            (STEP, args(&hub, word, 10_000))
        };
        let relayed = frame(&mut hub, method, &args, 10_000)
            .unwrap_or_else(|e| panic!("{word} on {on}: {e:?}"));
        assert_eq!(statuses(&hub), statuses(&here), "{word} on {on}");
        let (a, b) = (
            hub.recipe_run_view().unwrap(),
            here.recipe_run_view().unwrap(),
        );
        assert_eq!((a.phase, a.current), (b.phase, b.current), "{word} on {on}");
        assert_eq!(
            flow_requests(&output(relayed)),
            flow_requests(&output(local)),
            "{word} on {on}"
        );
    }
}

/// A remote's Redo names the step it showed, which must still be the one the
/// run is on: never the done step before, which the hub's own Redo means.
#[test]
fn a_redo_names_the_step_on_screen() {
    let mut hub = running_on(&three_steps(), 0);
    let next = args(&hub, "next", 10_000);
    frame(&mut hub, STEP, &next, 10_000).unwrap();
    let redo = |step: &str, hub: &CremaCore| format!("{},{step},redo,10000", run_id(hub));
    let before = state(&hub);
    for step in ["s_one00001", "s_two00001"] {
        let tap = redo(step, &hub);
        assert_eq!(
            refusal(frame(&mut hub, STEP, &tap, 10_000)),
            MOVED,
            "{step}"
        );
        assert_eq!(state(&hub), before, "{step}");
    }
}

/// A Redo for a lost step that the hub has marked done since: it would redo
/// that step again, undoing the hub's own Mark done.
#[test]
fn a_redo_on_a_step_since_marked_done_is_refused() {
    let steps = json!([hand_step("s_one00001"), shot(), hand_step("s_two00001")]);
    let mut hub = running_on(&steps, 1);
    // A shot with no telemetry.
    let _ = hub.on_notification(Source::De1State, &[4, 5], 10_100);
    let _ = hub.on_notification(Source::De1State, &[2, 0], 23_000);
    hub.pending_recipe_handoffs.clear();
    assert_eq!(statuses(&hub)[1], StepStatus::Unconfirmed);
    let redo = args(&hub, "redo", 23_100);
    let done = args(&hub, "done", 23_100);
    frame(&mut hub, STEP, &done, 23_100).unwrap();
    assert_eq!(statuses(&hub)[1], StepStatus::Done);
    let before = state(&hub);
    assert_eq!(refusal(frame(&mut hub, STEP, &redo, 23_200)), MOVED);
    assert_eq!(state(&hub), before);
}

/// A tap on a step or run since left is refused with that, whatever it asks,
/// and changes nothing.
#[test]
fn a_tap_on_what_the_hub_has_left_is_refused() {
    for word in ["next", "skip", "back", "done", "start", "startMachine", ""] {
        let mut hub = running_on(&three_steps(), 0);
        let (method, shown) = if word.is_empty() {
            (END, args(&hub, "x", 10_000).replace(",x,", ","))
        } else {
            (STEP, args(&hub, word, 10_000))
        };
        let other_run = shown.replacen("run:", "run:0", 1);
        let next = naming(&hub, RunActionKind::Next);
        tap(&mut hub, &next, now(10_000)).unwrap();
        hub.pending_recipe_handoffs.clear();
        let before = state(&hub);
        for stale in [shown, other_run] {
            assert_eq!(
                refusal(frame(&mut hub, method, &stale, 10_000)),
                MOVED,
                "{word}"
            );
            assert_eq!(state(&hub), before, "{word}");
        }
    }
}

/// The step is still current, but the link held the tap back: the machine
/// doesn't start, and nothing else happens either.
#[test]
fn a_tap_the_link_held_back_is_refused() {
    let taps = [
        (1, "startMachine"),
        (1, "skip"),
        (0, "next"),
        (2, "back"),
        (0, ""),
    ];
    for (on, word) in taps {
        for (tapped, acts) in [
            (20_000, true),
            (20_000 - RELAY_TAP_MAX_AGE_MS, true),
            (20_000 - RELAY_TAP_MAX_AGE_MS - 1, false),
            (0, false),
            // Its reading of this hub's clock is off.
            (20_000 + RELAY_TAP_MAX_AHEAD_MS, true),
            (20_000 + RELAY_TAP_MAX_AHEAD_MS + 1, false),
            (u64::MAX, false),
        ] {
            let mut hub = running_on(&three_steps(), on);
            let (method, args) = if word.is_empty() {
                (END, args(&hub, "x", tapped).replace(",x,", ","))
            } else {
                (STEP, args(&hub, word, tapped))
            };
            let before = state(&hub);
            let result = frame(&mut hub, method, &args, 20_000);
            if acts {
                result.unwrap_or_else(|e| panic!("{word} tapped {tapped}: {e:?}"));
            } else {
                assert_eq!(refusal(result), LATE, "{word} tapped {tapped}");
                assert_eq!(state(&hub), before, "{word} tapped {tapped}");
            }
        }
    }
}

/// The clock moves on with every notification while a tap waits for the
/// store. Within its age it counts as now; its age is measured on the clock,
/// not on the time the shell read before the wait.
#[test]
fn a_tap_that_waited_for_the_store_counts_as_now() {
    let mut hub = running_on(&three_steps(), 0);
    let next = args(&hub, "next", 9_900);
    let _ = hub.on_tick(10_500);
    frame(&mut hub, STEP, &next, 9_950).unwrap();
    assert_eq!(hub.clock, Duration::from_millis(10_500));
    assert_eq!(hub.wall_ms_at(hub.clock), WALL0 + 10_500);

    let mut hub = running_on(&three_steps(), 0);
    let next = args(&hub, "next", 9_900);
    let _ = hub.on_tick(15_000);
    assert_eq!(refusal(frame(&mut hub, STEP, &next, 9_950)), LATE);
}

/// Start begins the recipe, and only that: a second one on a recipe that
/// begins with steam doesn't open the steam.
#[test]
fn a_second_start_never_steams() {
    let latte = profile("profile:latte");
    let mut hub = synced(&profile("profile:daily"));
    arm_local(&mut hub, json!([steam(), shot()]), &latte);
    let start = format!("{},s_milk0001,start,2000", run_id(&hub));
    // Not the step it would begin.
    let other = format!("{},s_shot0001,start,2000", run_id(&hub));
    assert_eq!(refusal(frame(&mut hub, STEP, &other, 2_000)), MOVED);
    // Nor its steam, before the recipe has begun.
    let flow = format!("{},s_milk0001,startMachine,2000", run_id(&hub));
    assert_eq!(
        refusal(frame(&mut hub, STEP, &flow, 2_000)),
        "Start the recipe first, then the steam"
    );
    let begun = output(frame(&mut hub, STEP, &start, 2_000).unwrap());
    assert!(flow_requests(&begun).is_empty());
    assert_eq!(hub.recipe_run_view().unwrap().phase, RunPhase::Running);
    let before = state(&hub);
    assert_eq!(
        refusal(frame(&mut hub, STEP, &start, 2_100)),
        "It has already started"
    );
    assert_eq!(state(&hub), before);
}

/// The machine is asked for a flow by `startMachine` alone, on the current
/// machine step alone, with nothing flowing.
#[test]
fn only_start_machine_on_its_own_step_asks_for_a_flow() {
    let words = [
        "next",
        "skip",
        "back",
        "redo",
        "done",
        "start",
        "startMachine",
    ];
    for on in 0..3 {
        for word in words {
            for step in ["s_one00001", "s_water001", "s_two00001", "s_none0001"] {
                let mut hub = running_on(&three_steps(), on);
                let args = format!("{},{step},{word},10000", run_id(&hub));
                let sent = frame(&mut hub, STEP, &args, 10_000)
                    .map(|c| flow_requests(&output(c)).len())
                    .unwrap_or_default();
                let starts = word == "startMachine" && on == 1 && step == "s_water001";
                assert_eq!(sent, usize::from(starts), "{word} on {step}, at {on}");
            }
        }
    }
    let mut hub = running_on(&three_steps(), 1);
    let _ = hub.on_notification(Source::De1State, &[5, 5], 10_100);
    let start = args(&hub, "startMachine", 10_100);
    assert_eq!(
        refusal(frame(&mut hub, STEP, &start, 10_100)),
        "Finish steaming first"
    );
}

/// A recipe that doesn't use the DE1 stays on this device (O1), and a device
/// that is itself a remote runs nothing.
#[test]
fn a_run_that_isnt_relayed_takes_no_remote_tap() {
    let mut hub = running_on(
        &json!([hand_step("s_one00001"), hand_step("s_two00001")]),
        0,
    );
    let next = args(&hub, "next", 10_000);
    let before = state(&hub);
    assert_eq!(refusal(frame(&mut hub, STEP, &next, 10_000)), MOVED);
    assert_eq!(state(&hub), before);

    let mut mirror = running_on(&three_steps(), 1);
    let start = args(&mirror, "startMachine", 10_000);
    mirror.read_only = true;
    assert_eq!(
        refusal(frame(&mut mirror, STEP, &start, 10_000)),
        "Start needs the local recipe run"
    );
}

/// Over JSON: the transition as for a tap here, a refusal as a result, and an
/// error for anything that isn't a recipe tap.
#[test]
fn the_shells_json_carries_the_frame() {
    let mut hub = running_on(&three_steps(), 0);
    hub.pending_recipe_handoffs.clear();
    let request = |method: &str, args: &str| {
        json!({
            "facts": {
                "authority": authority(), "expected": null, "marker": null,
                "bags": [], "fallbackDoseG": null,
            },
            "at": now(10_000), "method": method, "args": args, "groupEvidence": null,
        })
        .to_string()
    };
    let next = args(&hub, "next", 10_000);
    let late = args(&hub, "next", 1);
    let mut send = |method: &str, args: &str| {
        hub.hub_apply_relay_command_json(&request(method, args))
            .map(|t| serde_json::from_str::<Value>(&t).unwrap())
    };
    assert_eq!(send(STEP, &late).unwrap(), json!({ "refused": LATE }));
    assert_eq!(
        send(STEP, "next").unwrap(),
        json!({ "refused": "recipeStep takes <run>,<step>,<action>,<tapped ms>" })
    );
    let done = send(STEP, &next).unwrap();
    assert!(done["capture"].is_object(), "{done}");
    assert!(send("startShot", "10000").is_err());
}

/// Every flow asked for in `outs`.
fn sent(outs: &[CoreOutput]) -> Vec<u8> {
    outs.iter().flat_map(flow_requests).collect()
}

/// On `step` after a hand step, with nothing uploaded for it yet.
fn on_machine_step(step: &Value) -> CremaCore {
    let mut hub = synced(&profile("profile:daily"));
    arm_local(
        &mut hub,
        json!([hand_step("s_one00001"), step, hand_step("s_two00001")]),
        &profile("profile:latte"),
    );
    act(&mut hub, RunActionKind::Start, None, 1_000);
    act(&mut hub, RunActionKind::Next, Some("s_one00001"), 2_000);
    hub
}

/// A remote's Start on `step`, tapped at `tapped` and applied at `at`, held
/// behind an upload: the shot's own profile, or another one before a pour.
fn held_start(step: &Value, tapped: u64, at: u64) -> (CremaCore, CoreOutput, CoreOutput) {
    let mut hub = on_machine_step(step);
    let other = (step["kind"] == "water").then(|| {
        hub.set_desired_profile_settling(
            Some(&profile("profile:other")),
            &CupChanges::default(),
            Duration::from_millis(at - 50),
            false,
        )
    });
    let start = args(&hub, "startMachine", tapped);
    let out = output(frame(&mut hub, STEP, &start, at).unwrap());
    assert!(flow_requests(&out).is_empty(), "held behind the upload");
    (hub, other.unwrap_or_else(|| out.clone()), out)
}

/// A remote can't see the group head, so its Start never lights a button
/// there: it goes only to a DE1 known to start from the app. The hub's own
/// button keeps doing both (#808).
#[test]
fn a_remote_never_arms_the_group_head() {
    for first in [shot(), water()] {
        for ghc in [Some(3), None] {
            let steps = json!([hand_step("s_one00001"), first, hand_step("s_two00001")]);
            let mut hub = running_on(&steps, 1);
            hub.set_ghc_info_for_test(ghc);
            let start = args(&hub, "startMachine", 10_000);
            let before = state(&hub);
            assert_eq!(
                refusal(frame(&mut hub, STEP, &start, 10_000)),
                "Start this step at the DE1",
                "{ghc:?}"
            );
            assert_eq!(state(&hub), before, "{ghc:?}");
            assert!(!hub.shot_starting() && !hub.request_held());
            let here = naming(&hub, RunActionKind::StartMachine);
            hub.recipe_action(here, &ActionOrigin::LocalTap, now(10_000), None, None)
                .unwrap_or_else(|e| panic!("{ghc:?}: {e:?}"));
        }
    }
}

/// The hub's runner has no Start on a step whose flow was lost, nor does a
/// remote: Redo opens it again.
#[test]
fn a_remote_starts_no_unconfirmed_step() {
    let steps = json!([hand_step("s_one00001"), shot(), hand_step("s_two00001")]);
    let mut hub = running_on(&steps, 1);
    // A shot with no telemetry.
    let _ = hub.on_notification(Source::De1State, &[4, 5], 10_100);
    let _ = hub.on_notification(Source::De1State, &[2, 0], 23_000);
    hub.pending_recipe_handoffs.clear();
    assert_eq!(statuses(&hub)[1], StepStatus::Unconfirmed);
    let start = args(&hub, "startMachine", 23_100);
    assert_eq!(
        refusal(frame(&mut hub, STEP, &start, 23_100)),
        "Redo this step first"
    );
    assert!(!hub.shot_starting());
    let redo = args(&hub, "redo", 23_200);
    frame(&mut hub, STEP, &redo, 23_200).unwrap();
    let start = args(&hub, "startMachine", 23_300);
    frame(&mut hub, STEP, &start, 23_300).unwrap();
    assert!(hub.shot_starting());
}

/// A remote's Start waiting on an upload goes while its tap is fresh, and is
/// dropped after that: the phone may be gone, and nobody by the machine
/// expects it. The hub hears why. A tap here waits as long as it did.
#[test]
fn a_remotes_held_start_goes_only_while_its_tap_is_fresh() {
    let tapped = 10_100;
    let end = tapped + RELAY_TAP_MAX_AGE_MS;
    for (first, flow) in [
        (water(), MachineState::HotWater),
        (shot(), MachineState::Espresso),
    ] {
        // The upload's last ack; the guard clears 500 ms later.
        for (acked, goes) in [(end - 500, true), (end - 499, false)] {
            let (mut hub, upload, _) = held_start(&first, tapped, 10_200);
            let mut outs = ack_out(&mut hub, &upload, acked);
            outs.push(hub.on_tick(acked + 500));
            outs.extend((14..40).map(|s| hub.on_tick(s * 1_000)));
            let want: &[u8] = if goes { &[requested_state(flow)] } else { &[] };
            assert_eq!(sent(&outs), want, "{flow:?} acked at {acked}");
        }
    }
}

/// The wait ends by itself: no ack and no change of the run is needed.
#[test]
fn a_remotes_held_start_ends_with_its_tap() {
    for (first, is_shot, tapped, last) in [
        (water(), false, 9_900, 12_900_u32),
        // Read a little ahead: it counts from now at the latest.
        (shot(), true, 10_900, 13_200),
    ] {
        let (mut hub, _, held) = held_start(&first, tapped, 10_200);
        let wake = held
            .events
            .iter()
            .filter_map(|e| match e {
                Event::WakeAt { at_ms } => Some(*at_ms),
                _ => None,
            })
            .next_back();
        assert_eq!(wake, Some(f64::from(last + 1)), "shot {is_shot}");
        let _ = hub.on_tick(last.into());
        assert!(hub.shot_starting() || hub.request_held(), "shot {is_shot}");
        let out = hub.on_tick((last + 1).into());
        assert!(!hub.shot_starting() && !hub.request_held());
        if is_shot {
            assert_eq!(start_ends(&out), vec![crate::StartEnd::Cancelled]);
        } else {
            assert!(
                out.events.iter().any(|e| matches!(
                    e,
                    Event::MachineRequestDropped {
                        reason: crate::MachineRequestDrop::TookTooLong,
                        ..
                    }
                )),
                "{out:?}"
            );
        }
    }
}

/// The ticks `out` asks for before `now`: each would be followed by another
/// at once, for as long as it is asked for.
fn overdue_wakes(out: &CoreOutput, now: u64) -> Vec<f64> {
    let now = Duration::from_millis(now).as_secs_f64() * 1_000.0;
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::WakeAt { at_ms } if *at_ms < now => Some(*at_ms),
            _ => None,
        })
        .collect()
}

/// A Stop drops the waiting Start, and its tap's limit with it.
fn a_stop_leaves_no_overdue_tick(step: &Value) {
    let (mut hub, _, _) = held_start(step, 10_100, 10_200);
    assert!(hub.shot_starting() || hub.request_held());
    let _ = hub.request_machine_state(MachineState::Idle);
    assert!(!hub.shot_starting() && !hub.request_held());
    for at in [13_101, 13_200, 14_000, 20_000] {
        let out = hub.on_tick(at);
        assert_eq!(overdue_wakes(&out, at), Vec::<f64>::new(), "at {at}");
    }
}

#[test]
fn a_stop_ends_a_remotes_held_water_and_its_tick() {
    a_stop_leaves_no_overdue_tick(&water());
}

#[test]
fn a_stop_ends_a_remotes_held_shot_and_its_tick() {
    a_stop_leaves_no_overdue_tick(&shot());
}

/// The policy is read again when the Start would go: a DE1 no longer known
/// to start from the app gets nothing.
#[test]
fn a_remotes_held_start_reads_the_start_policy_again() {
    for first in [water(), shot()] {
        let (mut hub, upload, _) = held_start(&first, 10_100, 10_100);
        hub.set_ghc_info_for_test(Some(3));
        let mut outs = ack_out(&mut hub, &upload, 10_300);
        outs.extend((11..40).map(|s| hub.on_tick(s * 1_000)));
        assert!(sent(&outs).is_empty(), "{:?}", sent(&outs));
    }
}

/// The pre-shot flush is the start's own first write: once it is out the
/// tap has been acted on, and the shot follows it however long it takes.
#[test]
fn a_remotes_shot_follows_its_pre_shot_flush() {
    let steps = json!([hand_step("s_one00001"), shot(), hand_step("s_two00001")]);
    let mut hub = running_on(&steps, 1);
    hub.set_start_settings(true, false, false);
    let start = args(&hub, "startMachine", 10_000);
    let upload = output(frame(&mut hub, STEP, &start, 10_000).unwrap());
    let mut outs = vec![upload.clone()];
    outs.extend(ack_out(&mut hub, &upload, 10_100));
    outs.push(hub.on_tick(10_700));
    let rinse = requested_state(MachineState::HotWaterRinse);
    assert_eq!(sent(&outs), vec![rinse]);
    let _ = hub.on_notification(Source::De1State, &[15, 5], 11_000);
    let mut outs = vec![hub.on_notification(Source::De1State, &[2, 0], 17_000)];
    outs.extend((18..22).map(|s| hub.on_tick(s * 1_000)));
    assert_eq!(sent(&outs), vec![requested_state(MachineState::Espresso)]);
}

/// One Start at a time: while the first waits, or is out and the DE1 hasn't
/// answered, another is refused and leaves the first as it was.
#[test]
fn a_second_remote_start_is_refused_while_one_is_under_way() {
    for (first, flow) in [
        (water(), MachineState::HotWater),
        (shot(), MachineState::Espresso),
    ] {
        for waits in [true, false] {
            let case = format!("{flow:?}, waits {waits}");
            let (mut hub, upload, _) = held_start(&first, 10_100, 10_100);
            let mut outs = Vec::new();
            if !waits {
                outs.extend(ack_out(&mut hub, &upload, 10_200));
                outs.push(hub.on_tick(10_800));
                assert_eq!(sent(&outs), vec![requested_state(flow)], "{case}");
            }
            let again = args(&hub, "startMachine", 11_000);
            assert_eq!(
                refusal(frame(&mut hub, STEP, &again, 11_000)),
                "It\u{2019}s already starting",
                "{case}"
            );
            if waits {
                outs.extend(ack_out(&mut hub, &upload, 11_100));
            }
            outs.extend([12_000, 12_500, 13_000].map(|ms| hub.on_tick(ms)));
            assert_eq!(sent(&outs), vec![requested_state(flow)], "{case}");
        }
    }
}

/// A remote's `start` begins any armed recipe and asks the DE1 for nothing,
/// a first shot or water included; its `startMachine` is the next tap.
#[test]
fn a_remotes_start_begins_any_recipe() {
    for (first, flow) in [
        (water(), Some(MachineState::HotWater)),
        (shot(), None),
        (steam(), None),
        (hand_step("s_one00001"), None),
    ] {
        let mut hub = synced(&profile("profile:daily"));
        let id = first["id"].as_str().unwrap().to_owned();
        arm_local(
            &mut hub,
            json!([first, water2()]),
            &profile("profile:latte"),
        );
        let word = |hub: &CremaCore, word: &str| format!("{},{id},{word},2000", run_id(hub));
        if id == "s_water001" {
            // The hub's runner starts it with one tap; a remote's is two.
            let flow = word(&hub, "startMachine");
            assert_eq!(
                refusal(frame(&mut hub, STEP, &flow, 2_000)),
                "Start the recipe first"
            );
        }
        let start = word(&hub, "start");
        let begun =
            output(frame(&mut hub, STEP, &start, 2_000).unwrap_or_else(|e| panic!("{id}: {e:?}")));
        assert!(flow_requests(&begun).is_empty(), "{id}");
        let view = hub.recipe_run_view().unwrap();
        assert_eq!(view.phase, RunPhase::Running, "{id}");
        assert_eq!(view.current.as_deref(), Some(id.as_str()));
        assert_eq!(statuses(&hub)[0], StepStatus::Current, "{id}");
        if let Some(flow) = flow {
            let start = word(&hub, "startMachine");
            let out = output(frame(&mut hub, STEP, &start, 2_100).unwrap());
            assert_eq!(flow_requests(&out), vec![requested_state(flow)]);
        }
    }
}

/// X61: a remote's plain Coffee, Steam or Hot water while this hub's recipe
/// runs or is paused is refused: the remote's step button names its step. An
/// armed recipe, one that stays on this device, or none refuses nothing.
#[test]
fn a_plain_start_waits_for_no_running_recipe() {
    const FROM_RECIPE: &str = "Start it from the recipe";
    for on in 0..3 {
        let hub = running_on(&three_steps(), on);
        assert_eq!(
            hub.hub_relay_start_refusal(10_000, 10_000),
            Some(FROM_RECIPE),
            "on {on}"
        );
    }
    let mut hub = running_on(&three_steps(), 0);
    let pause = naming(&hub, RunActionKind::Pause);
    tap(&mut hub, &pause, now(10_000)).unwrap();
    assert_eq!(hub.recipe_run_view().unwrap().phase, RunPhase::Paused);
    assert_eq!(
        hub.hub_relay_start_refusal(10_000, 10_000),
        Some(FROM_RECIPE),
        "paused"
    );

    let mut armed = synced(&profile("profile:daily"));
    arm_local(&mut armed, three_steps(), &profile("profile:latte"));
    let _ = armed.on_tick(10_000);
    assert_eq!(armed.recipe_run_view().unwrap().phase, RunPhase::Armed);
    assert_eq!(armed.hub_relay_start_refusal(10_000, 10_000), None, "armed");

    let local = running_on(
        &json!([hand_step("s_one00001"), hand_step("s_two00001")]),
        0,
    );
    assert_eq!(
        local.hub_relay_start_refusal(10_000, 10_000),
        None,
        "a recipe this device keeps"
    );

    let mut none = synced(&profile("profile:daily"));
    let _ = none.on_tick(10_000);
    assert_eq!(
        none.hub_relay_start_refusal(10_000, 10_000),
        None,
        "no recipe"
    );
}

/// X61: a plain start is as late as a recipe tap at the same age, measured on
/// the later of the shell's reading and the core's clock.
#[test]
fn a_plain_start_the_link_held_back_is_refused() {
    let mut hub = synced(&profile("profile:daily"));
    let _ = hub.on_tick(20_000);
    for (tapped, at, acts) in [
        (20_000, 20_000, true),
        (20_000 - RELAY_TAP_MAX_AGE_MS, 20_000, true),
        (20_000 - RELAY_TAP_MAX_AGE_MS - 1, 20_000, false),
        (0, 20_000, false),
        (20_000 + RELAY_TAP_MAX_AHEAD_MS, 20_000, true),
        (20_000 + RELAY_TAP_MAX_AHEAD_MS + 1, 20_000, false),
        (u64::MAX, 20_000, false),
        // The shell read its time before the core's clock moved on.
        (16_000, 18_000, false),
        // Its own reading is later.
        (20_000, 23_500, false),
    ] {
        let refusal = hub.hub_relay_start_refusal(tapped, at);
        assert_eq!(
            refusal.is_none(),
            acts,
            "tapped {tapped} at {at}: {refusal:?}"
        );
        if !acts {
            assert_eq!(refusal, Some(LATE));
        }
    }
}
