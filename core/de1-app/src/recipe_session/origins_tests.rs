//! The arm-only headless entry (M5) and Start from the runner (M4), through
//! the real arm, tick, action and state-report paths.
use std::collections::BTreeMap;
use std::time::Duration;

use de1_domain::{
    BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, HeadlessSource, RecipeDoc,
    RecipeFacts, RunAction, RunActionKind, RunArm, RunNow, RunPhase, StepStatus,
};
use de1_protocol::{MachineState, requested_state};
use serde_json::{Value, json};

use super::{ActionOrigin, HeadlessArm, RelayToken};
use crate::{
    Command, CoreOutput, CremaCore, Event, RecipeActionError, RecipeHandChange, Source, WriteTarget,
};

const WALL0: u64 = 1_790_000_000_000;

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: WALL0 + ms,
    }
}

fn profile(id: &str) -> CremaProfile {
    let mut p = de1_domain::blank_profile(&BrewDefaults::default());
    p.id = id.into();
    p.name = id.into();
    p
}

fn shot() -> Value {
    json!({"id": "s_shot0001", "kind": "shot",
           "profile": {"type": "profile", "id": "profile:latte", "name": "Latte"},
           "doseG": 20, "yieldTarget": {"mode": "grams", "value": 45}})
}

fn water() -> Value {
    json!({"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 120}})
}

fn water2() -> Value {
    json!({"id": "s_water002", "kind": "water", "amount": {"mode": "grams", "value": 120}})
}

fn steam() -> Value {
    json!({"id": "s_milk0001", "kind": "steam", "milkG": 130})
}

fn doc(steps: Value) -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "steps": steps
    }))
    .unwrap()
}

fn authority() -> de1_domain::CaptureAuthority {
    de1_domain::CaptureAuthority {
        generation: 1,
        epoch: "epoch:test".into(),
    }
}

/// An idle core on a machine that takes app starts, its link settled and
/// `held` the profile on the DE1.
fn synced(held: &CremaProfile) -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let sweep = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    let _ = steam_times(&mut core, &sweep, Some(true));
    let out = core.set_desired_profile_settling(
        Some(held),
        &CupChanges::default(),
        Duration::from_millis(20),
        false,
    );
    ack(&mut core, &out, 30);
    core
}

/// The steam timeouts `out` writes to an idle DE1, seconds, each with its
/// outcome reported (`None`: the shell lost it).
fn steam_times(core: &mut CremaCore, out: &CoreOutput, delivered: Option<bool>) -> Vec<u8> {
    let mut times = Vec::new();
    for c in &out.commands {
        if let Command::WriteCharacteristic {
            target: WriteTarget::De1ShotSettingsWhenIdle,
            data,
        } = c
        {
            times.push(data[2]);
            if let Some(delivered) = delivered {
                let _ = core.shot_settings_write_result(data, delivered);
            }
        }
    }
    times
}

fn ack(core: &mut CremaCore, out: &CoreOutput, at_ms: u64) {
    for c in &out.commands {
        if let Command::WriteCharacteristic { target, data } = c {
            let source = match target {
                WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            let _ = core.on_notification(source, data, at_ms);
        }
    }
}

/// `latte` for the Shot step, when `steps` has one.
fn profiles(steps: &Value, latte: &CremaProfile) -> BTreeMap<String, CremaProfile> {
    let has_shot = steps
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s["id"] == "s_shot0001"));
    has_shot
        .then(|| ("s_shot0001".to_owned(), latte.clone()))
        .into_iter()
        .collect()
}

fn arm_local(core: &mut CremaCore, steps: Value, latte: &CremaProfile) {
    let at = now(crate::duration_to_ms(core.clock) + 1);
    core.recipe_attributed_arm_with_profiles(
        doc(steps.clone()),
        RunArm::default(),
        profiles(&steps, latte),
        &RecipeFacts::default(),
        &authority(),
        at,
    )
    .expect("armed");
}

fn arm_headless(core: &mut CremaCore, steps: Value, latte: &CremaProfile) {
    let at = now(crate::duration_to_ms(core.clock) + 1);
    core.recipe_arm_headless(
        HeadlessArm {
            source: HeadlessSource::HomeAssistant,
            shot_profiles: profiles(&steps, latte),
            recipe: doc(steps),
            plan: RunArm::default(),
        },
        &RecipeFacts::default(),
        &authority(),
        at,
    )
    .expect("armed");
}

fn run_id(core: &CremaCore) -> String {
    core.user_session
        .recipe_run
        .as_ref()
        .unwrap()
        .run_id()
        .to_owned()
}

fn start_action(core: &CremaCore, step: &str) -> RunAction {
    RunAction {
        run_id: run_id(core),
        step_id: Some(step.into()),
        action: RunActionKind::StartMachine,
    }
}

fn start(
    core: &mut CremaCore,
    step: &str,
    origin: &ActionOrigin,
    at: u64,
) -> Result<CoreOutput, String> {
    let action = start_action(core, step);
    match core.recipe_action(action, origin, now(at), None, None)? {
        RecipeHandChange::Machine(out) => Ok(out),
        other => panic!("not a machine start: {other:?}"),
    }
}

/// A flow start the output asks for: a state request other than Idle or
/// Sleep.
fn flow_requests(out: &CoreOutput) -> Vec<u8> {
    let quiet = [
        requested_state(MachineState::Idle),
        requested_state(MachineState::Sleep),
    ];
    out.state_requests()
        .into_iter()
        .filter(|b| !quiet.contains(b))
        .collect()
}

fn grinder_writes(out: &CoreOutput) -> usize {
    out.commands
        .iter()
        .filter(|c| matches!(c, Command::WriteGrinder { .. }))
        .count()
}

fn statuses(core: &CremaCore) -> Vec<StepStatus> {
    core.recipe_run_view()
        .unwrap()
        .steps
        .iter()
        .map(|s| s.status)
        .collect()
}

/// M5: a headless arm arms, and only arms. It is the local arm, with its
/// source on the card; the core then prepares the Shot step's profile
/// (uploaded while idle) and sends nothing else, whatever the machine does.
#[test]
fn a_headless_arm_arms_and_only_arms() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_headless(&mut core, json!([shot(), water()]), &latte);
    let view = core.recipe_run_view().unwrap();
    assert_eq!(view.phase, RunPhase::Armed);
    assert_eq!(view.armed_by, Some(HeadlessSource::HomeAssistant));
    let mut uploaded = 0;
    for (i, (s, sub)) in [(2, 0), (2, 0), (0, 0), (2, 0), (2, 0)]
        .into_iter()
        .enumerate()
    {
        let t = 1_000 + 5_000 * i as u64;
        let out = core.on_tick(t);
        assert!(flow_requests(&out).is_empty() && grinder_writes(&out) == 0);
        uploaded += out
            .events
            .iter()
            .filter(|e| matches!(e, Event::ProfileUploadStarted { .. }))
            .count();
        ack(&mut core, &out, t + 10);
        let out = core.on_notification(Source::De1State, &[s, sub], t + 100);
        assert!(flow_requests(&out).is_empty() && grinder_writes(&out) == 0);
    }
    assert_eq!(uploaded, 1, "the Shot step's profile, once, while idle");

    // The source is kept with the session, and a local arm has none.
    while core.take_recipe_session_change().is_some() {}
    let checkpoint = core.recipe_local_checkpoint(now(40_000)).unwrap();
    assert!(checkpoint.session_json.contains("homeAssistant"));
    let stamp = de1_domain::CaptureRevision {
        authority: authority(),
        lineage: "local-test".into(),
        revision: 1,
    };
    let saved = de1_domain::CaptureCheckpoint {
        stamp: stamp.clone(),
        open_run: checkpoint.open_run,
        session_json: checkpoint.session_json,
    };
    let mut resumed = CremaCore::new_app_start(1);
    let _ = resumed.on_notification(Source::De1State, &[2, 0], 0);
    let _ = resumed
        .recipe_resume_local(&saved, &stamp, now(60_000))
        .unwrap();
    assert_eq!(
        resumed.recipe_run_view().unwrap().armed_by,
        Some(HeadlessSource::HomeAssistant)
    );
    arm_local(&mut core, json!([water()]), &latte);
    assert_eq!(core.recipe_run_view().unwrap().armed_by, None);
}

/// M4: Start on a headless machine starts the named step's flow: the shot
/// through the app's start sequence on the step's profile and values, the
/// pour and the steam as the app's buttons request them. The flow then
/// counts for the step as any press does.
#[test]
fn start_on_a_headless_machine_starts_the_steps_flow() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    ack(&mut core, &out, 2_100);
    let out = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 3_000).unwrap();
    assert!(core.shot_starting());
    assert_eq!(
        flow_requests(&out),
        vec![requested_state(MachineState::Espresso)],
        "the DE1 holds the step's profile: no upload first"
    );
    // The step's layered body (`shot_prepare`): its values are in it.
    let (id, yield_g) = core
        .profile_sync
        .desired_profile()
        .map(|(p, _)| (p.id.clone(), p.yield_out))
        .unwrap();
    assert_eq!((id.as_str(), yield_g), ("profile:latte", 45.0));

    // A pour, relayed from a remote: the same rule, once the recipe runs.
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water(), shot()]), &latte);
    let relayed = ActionOrigin::Relayed(RelayToken::mint(u64::MAX));
    let begin = naming(&core, RunActionKind::Start);
    core.recipe_action(begin, &relayed, now(1_500), None, None)
        .unwrap();
    core.pending_recipe_handoffs.clear();
    let out = start(&mut core, "s_water001", &relayed, 2_000).unwrap();
    assert_eq!(
        flow_requests(&out),
        vec![requested_state(MachineState::HotWater)]
    );
    let _ = core.on_notification(Source::De1State, &[6, 5], 3_000);
    let _ = core.on_notification(Source::De1State, &[2, 0], 20_000);
    assert_eq!(statuses(&core)[0], StepStatus::Done);
}

/// #1249 review 8: an armed recipe whose first step doesn't run here (a
/// kind from a newer Crema) starts on its Hot water in one tap, exactly as
/// one that begins with Hot water; the skipped step takes no Start.
#[test]
fn a_first_step_that_doesnt_run_here_starts_the_next_ones_water_in_one_tap() {
    let latte = profile("profile:latte");
    let newer = json!({"id": "s_newer001", "kind": "exampleFutureKind"});
    for steps in [json!([water()]), json!([newer, water()])] {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, steps.clone(), &latte);
        let view = core.recipe_run_view().unwrap();
        assert_eq!(view.phase, RunPhase::Armed);
        assert_eq!(view.current.as_deref(), Some("s_water001"), "{steps}");
        if view.steps.len() == 2 {
            assert!(
                start(&mut core, "s_newer001", &ActionOrigin::LocalTap, 1_500).is_err(),
                "the step that doesn't run here takes no Start"
            );
        }
        let out = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 2_000).unwrap();
        assert_eq!(
            flow_requests(&out),
            vec![requested_state(MachineState::HotWater)],
            "{steps}"
        );
        let _ = core.on_notification(Source::De1State, &[6, 5], 3_000);
        let running = core.recipe_run_view().unwrap();
        assert_eq!(running.phase, RunPhase::Running);
        assert_eq!(running.current.as_deref(), Some("s_water001"), "{steps}");
    }
}

/// Steam takes a tap of its own (#856): never the Start that begins the
/// recipe, nor the end of the step before it. Its Start asks for Steam once,
/// and the steam counts for the step.
#[test]
fn a_steam_starts_only_on_its_own_tap() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([steam(), water()]), &latte);
    let armed = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 2_000);
    assert_eq!(armed.unwrap_err(), "Start the recipe first, then the steam");
    assert!(!core.request_held());

    // The water before it ends by itself: no tick or report starts steam.
    arm_local(&mut core, json!([water(), steam(), water2()]), &latte);
    let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 3_000).unwrap();
    let _ = core.on_notification(Source::De1State, &[6, 5], 4_000);
    let mut outs = vec![core.on_notification(Source::De1State, &[2, 0], 20_000)];
    outs.extend((21_000..60_000).step_by(1_000).map(|t| core.on_tick(t)));
    assert!(outs.iter().all(|o| flow_requests(o).is_empty()));
    assert_eq!(
        statuses(&core)[..2],
        [StepStatus::Done, StepStatus::Current]
    );

    let out = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 61_000).unwrap();
    assert_eq!(
        flow_requests(&out),
        vec![requested_state(MachineState::Steam)]
    );
    let _ = core.on_notification(Source::De1State, &[5, 7], 62_000);
    let again = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 63_000);
    assert_eq!(again.unwrap_err(), "Finish steaming first");
    let _ = core.on_notification(Source::De1State, &[2, 0], 90_000);
    assert_eq!(statuses(&core)[1], StepStatus::Done);
}

/// A started recipe on its first step, 10 s of steam, on a DE1 in `state`.
fn on_a_10_s_steam(state: MachineState) -> CremaCore {
    let mut core = synced(&profile("profile:daily"));
    let _ = core.on_notification(Source::De1State, &[requested_state(state), 0], 1_000);
    let step = json!({"id": "s_milk0001", "kind": "steam", "steamS": 10});
    arm_local(&mut core, json!([step, water()]), &profile("profile:latte"));
    let begin = RunAction {
        run_id: run_id(&core),
        step_id: None,
        action: RunActionKind::Start,
    };
    core.recipe_action(begin, &ActionOrigin::LocalTap, now(2_000), None, None)
        .unwrap();
    core.pending_recipe_handoffs.clear();
    core
}

const SETTING_TIME: &str = "Setting the steam time · try again in a moment";
const TIME_NOT_TAKEN: &str = "The DE1 didn’t take the steam time · Reconnect it, or skip this step";

/// The DE1 takes a new steam time only while idle, and steams for the one it
/// holds (#1193 review): a Steam step starts only once it holds the step's.
#[test]
fn a_steam_step_waits_for_its_own_time_on_the_de1() {
    let steam = vec![requested_state(MachineState::Steam)];
    for (state, why) in [
        (MachineState::Sleep, "Wake the DE1 first"),
        (MachineState::Descale, "Wait until the DE1 is idle"),
    ] {
        let mut core = on_a_10_s_steam(state);
        let out = core.on_tick(3_000);
        assert!(steam_times(&mut core, &out, None).is_empty(), "{state:?}");
        let r = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 3_100);
        assert_eq!(r.unwrap_err(), why);
        assert!(!core.request_held());

        // Idle: the time goes out, and Start waits until it has landed.
        let idle = core.on_notification(Source::De1State, &[2, 0], 4_000);
        let r = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 4_100);
        assert_eq!(r.unwrap_err(), SETTING_TIME);
        assert_eq!(steam_times(&mut core, &idle, Some(true)), [10]);
        let out = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 4_200).unwrap();
        assert_eq!(flow_requests(&out), steam);
    }
}

/// A steam time the DE1 never takes (each write refused, or its outcome
/// lost) isn't an endless "try again": after 10 s the message names the ways
/// on, and both work.
#[test]
fn a_steam_time_the_de1_never_takes_leaves_a_way_on() {
    for outcome in [Some(false), None] {
        let mut core = on_a_10_s_steam(MachineState::Idle);
        for s in 3..50 {
            let out = core.on_tick(s * 1_000);
            let _ = steam_times(&mut core, &out, outcome);
            let at = s * 1_000 + 100;
            let r = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, at);
            let why = if s < 13 { SETTING_TIME } else { TIME_NOT_TAKEN };
            assert_eq!(r.unwrap_err(), why, "{outcome:?} at {s} s");
        }
        // A new link writes it afresh.
        let mut again = on_a_10_s_steam(MachineState::Idle);
        let out = again.on_tick(3_000);
        let _ = steam_times(&mut again, &out, outcome);
        let _ = again.de1_link_lost();
        let r = start(&mut again, "s_milk0001", &ActionOrigin::LocalTap, 20_000);
        assert_eq!(r.unwrap_err(), "The DE1 isn’t connected");
        let _ = again.on_notification(Source::De1State, &[2, 0], 21_000);
        let sweep = again.connect_sweep(&ConnectSweepSettings::default(), 21_100);
        assert_eq!(steam_times(&mut again, &sweep, Some(true)), [10]);
        assert!(start(&mut again, "s_milk0001", &ActionOrigin::LocalTap, 21_200).is_ok());
        // Or the step is skipped.
        let skip = RunAction {
            action: RunActionKind::Skip,
            ..start_action(&core, "s_milk0001")
        };
        core.recipe_action(skip, &ActionOrigin::LocalTap, now(51_000), None, None)
            .unwrap();
        assert_eq!(statuses(&core)[0], StepStatus::Skipped);
    }
}

/// A steam Start held behind an upload goes once that is over, for its own
/// step only: not once that is skipped, nor with the recipe paused.
#[test]
fn a_held_steam_start_is_bound_to_its_run_and_step() {
    let latte = profile("profile:latte");
    for then in [None, Some(RunActionKind::Skip), Some(RunActionKind::Pause)] {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, json!([water(), steam(), water2()]), &latte);
        let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 1_000).unwrap();
        let _ = core.on_notification(Source::De1State, &[6, 5], 1_100);
        let _ = core.on_notification(Source::De1State, &[2, 0], 20_000);
        // The shell has saved the water.
        core.pending_recipe_handoffs.clear();
        let upload = core.set_desired_profile_settling(
            Some(&profile("profile:other")),
            &CupChanges::default(),
            Duration::from_millis(21_000),
            false,
        );
        let out = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 21_100).unwrap();
        assert!(flow_requests(&out).is_empty(), "held behind the upload");
        assert!(core.request_held());
        if let Some(action) = then {
            let step = start_action(&core, "s_milk0001");
            let step_id = step.step_id.filter(|_| action == RunActionKind::Skip);
            let act = RunAction {
                step_id,
                action,
                run_id: step.run_id,
            };
            core.recipe_action(act, &ActionOrigin::LocalTap, now(21_200), None, None)
                .unwrap();
        }
        let mut outs = ack_out(&mut core, &upload, 21_500);
        outs.push(core.on_tick(22_000));
        outs.push(core.on_tick(23_000));
        let sent: Vec<u8> = outs.iter().flat_map(flow_requests).collect();
        let want: &[u8] = match then {
            None => &[requested_state(MachineState::Steam)],
            Some(_) => &[],
        };
        assert_eq!(sent, want, "{then:?}");
    }
}

/// A Start held behind an upload goes with the step it was tapped on: after
/// Skip, Back to the step takes a new tap, for a pour and a steam alike.
#[test]
fn a_held_start_does_not_outlive_a_skip_and_a_back() {
    let latte = profile("profile:latte");
    let hand = || json!({"id": "s_hand0001", "kind": "instruction", "body": "Wipe"});
    for (steps, id) in [
        (json!([hand(), steam(), water2()]), "s_milk0001"),
        (json!([hand(), water(), water2()]), "s_water001"),
    ] {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, steps, &latte);
        let act = |core: &mut CremaCore, action, step_id: Option<&str>, at| {
            let action = RunAction {
                run_id: run_id(core),
                step_id: step_id.map(str::to_owned),
                action,
            };
            core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
                .unwrap();
            core.pending_recipe_handoffs.clear();
        };
        act(&mut core, RunActionKind::Start, None, 1_000);
        act(&mut core, RunActionKind::Next, Some("s_hand0001"), 2_000);
        let upload = core.set_desired_profile_settling(
            Some(&profile("profile:other")),
            &CupChanges::default(),
            Duration::from_millis(21_000),
            false,
        );
        let _ = start(&mut core, id, &ActionOrigin::LocalTap, 21_100).unwrap();
        assert!(core.request_held(), "{id}");
        act(&mut core, RunActionKind::Skip, Some(id), 21_200);
        assert!(!core.request_held(), "{id}");
        act(&mut core, RunActionKind::Back, Some("s_water002"), 21_300);
        let run = core.user_session.recipe_run.as_ref().unwrap();
        assert_eq!(run.view(now(21_300)).current.as_deref(), Some(id));
        let mut outs = ack_out(&mut core, &upload, 21_500);
        outs.push(core.on_tick(23_000));
        let sent: Vec<u8> = outs.iter().flat_map(flow_requests).collect();
        assert!(sent.is_empty(), "{id}: {sent:?}");
    }
}

/// The run's step `step` takes `action`, as a tap on the runner.
fn act(
    core: &mut CremaCore,
    action: RunActionKind,
    step: Option<&str>,
    at: u64,
) -> RecipeHandChange {
    let action = RunAction {
        run_id: run_id(core),
        step_id: step.map(str::to_owned),
        action,
    };
    let evidence = de1_history::capture::RecipeCaptureGroupEvidence {
        stamp: de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "local-test".into(),
            revision: 1,
        },
        run_id: run_id(core),
        has_linked_rows: false,
    };
    let evidence = (action.action == RunActionKind::End).then_some(&evidence);
    let change = core
        .recipe_action(action, &ActionOrigin::LocalTap, now(at), None, evidence)
        .unwrap();
    core.pending_recipe_handoffs.clear();
    change
}

/// How each start reported in `out` ended.
fn start_ends(out: &CoreOutput) -> Vec<crate::StartEnd> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::ShotStartEnded { end, .. } => Some(end.clone()),
            _ => None,
        })
        .collect()
}

/// A shot Start not yet sent goes with its step too, whether it waits for
/// its profile or, in the last 500 ms, for the guard to let its Espresso or
/// its pre-shot flush out: a Skip, a Pause or an End drops it, and coming
/// back takes a new tap.
#[test]
fn a_pending_shot_start_does_not_outlive_its_step() {
    let latte = profile("profile:latte");
    let hand = json!({"id": "s_hand0001", "kind": "instruction", "body": "Wipe"});
    for (guarded, pre_flush) in [(false, false), (true, false), (true, true)] {
        for (leave, back) in [
            (
                RunActionKind::Skip,
                Some((RunActionKind::Back, Some("s_water002"))),
            ),
            (RunActionKind::Pause, Some((RunActionKind::Resume, None))),
            (RunActionKind::End, None),
        ] {
            let case = format!("{leave:?}, guarded {guarded}, flush {pre_flush}");
            let first = vec![requested_state(if pre_flush {
                MachineState::HotWaterRinse
            } else {
                MachineState::Espresso
            })];
            let mut core = synced(&profile("profile:daily"));
            core.set_start_settings(pre_flush, false, false);
            arm_local(&mut core, json!([hand, shot(), water2()]), &latte);
            act(&mut core, RunActionKind::Start, None, 1_000);
            act(&mut core, RunActionKind::Next, Some("s_hand0001"), 2_000);
            let upload = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 21_100).unwrap();
            let mut outs = Vec::new();
            if guarded {
                outs.extend(ack_out(&mut core, &upload, 21_150));
                assert!(core.request_held(), "{case}");
            }
            assert!(core.shot_starting(), "{case}");
            let step = (leave == RunActionKind::Skip).then_some("s_shot0001");
            let left = act(&mut core, leave, step, 21_200);
            assert!(!core.shot_starting() && !core.request_held(), "{case}");
            // The shells hear of it: their "Starting" ends.
            let RecipeHandChange::Checkpoint { output, .. } = left else {
                panic!("{case}: {left:?}");
            };
            assert_eq!(
                start_ends(&output),
                vec![crate::StartEnd::Cancelled],
                "{case}"
            );
            if let Some((action, step)) = back {
                act(&mut core, action, step, 21_300);
            }
            if !guarded {
                outs.extend(ack_out(&mut core, &upload, 21_500));
            }
            outs.extend((22..30).map(|s| core.on_tick(s * 1_000)));
            let sent: Vec<u8> = outs.iter().flat_map(flow_requests).collect();
            assert!(sent.is_empty(), "{case}: {sent:?}");
            if back.is_some() {
                let out = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 31_000).unwrap();
                let mut outs = vec![out.clone()];
                outs.extend(ack_out(&mut core, &out, 31_500));
                outs.push(core.on_tick(32_000));
                let sent: Vec<u8> = outs.iter().flat_map(flow_requests).collect();
                assert_eq!(sent, first, "{case}: the new tap goes");
            }
        }
    }
}

/// Once Espresso has gone out the start is the machine's, so leaving the step
/// reports nothing cancelled and the shot still ends it: at once when the
/// DE1 already holds the profile, or when the guard lets it out.
#[test]
fn a_shot_start_already_sent_is_not_the_steps_to_drop() {
    let latte = profile("profile:latte");
    for loaded in [true, false] {
        let mut core = synced(&profile("profile:daily"));
        let hand = json!({"id": "s_hand0001", "kind": "instruction", "body": "Wipe"});
        arm_local(&mut core, json!([hand, shot(), water2()]), &latte);
        act(&mut core, RunActionKind::Start, None, 1_000);
        act(&mut core, RunActionKind::Next, Some("s_hand0001"), 2_000);
        if loaded {
            // The step's own body uploads ahead of the tap.
            for s in 3..10 {
                let out = core.on_tick(s * 1_000);
                ack(&mut core, &out, s * 1_000 + 100);
            }
        }
        let mut out = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 10_000).unwrap();
        if !loaded {
            assert!(flow_requests(&out).is_empty());
            ack(&mut core, &out, 10_100);
            out = core.on_tick(11_000);
        }
        assert_eq!(
            flow_requests(&out),
            vec![requested_state(MachineState::Espresso)],
            "loaded {loaded}"
        );
        let left = act(&mut core, RunActionKind::Pause, None, 11_100);
        let RecipeHandChange::Checkpoint { output, .. } = left else {
            panic!("{left:?}");
        };
        assert_eq!(start_ends(&output), vec![], "loaded {loaded}");
        assert!(core.shot_starting(), "loaded {loaded}");
        let began = core.on_notification(Source::De1State, &[4, 5], 11_500);
        assert_eq!(start_ends(&began), vec![crate::StartEnd::Started]);
    }
}

/// A runner's start stays bound through its pre-shot flush, which is not a
/// flow of the recipe's: the shot follows it.
#[test]
fn a_runner_start_goes_on_after_its_pre_shot_flush() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    core.set_start_settings(true, false, false);
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let upload = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_000).unwrap();
    ack(&mut core, &upload, 1_100);
    let rinse = requested_state(MachineState::HotWaterRinse);
    assert_eq!(flow_requests(&core.on_tick(2_000)), vec![rinse]);
    let _ = core.on_notification(Source::De1State, &[15, 5], 2_500);
    let mut outs = vec![core.on_notification(Source::De1State, &[2, 0], 7_000)];
    outs.extend((8..12).map(|s| core.on_tick(s * 1_000)));
    let sent: Vec<u8> = outs.iter().flat_map(flow_requests).collect();
    assert_eq!(sent, vec![requested_state(MachineState::Espresso)]);
}

/// A run changes by more than the runner's buttons. Each of these takes a
/// waiting shot Start along: the shells hear it end in the change's output
/// or the next one, and a plain Start on Brew is accepted at once.
#[test]
fn every_change_of_the_run_takes_its_waiting_shot_start_along() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let other = profile("profile:other");
    let gone = |core: &mut CremaCore, change: &CoreOutput, at: u64, case: &str| {
        assert!(!core.shot_starting(), "{case}");
        let mut ends = start_ends(change);
        ends.extend(start_ends(&core.on_tick(at)));
        assert_eq!(ends, vec![crate::StartEnd::Cancelled], "{case}");
        let qc = CupChanges::default();
        let plain = core.start_shot(&other, &qc, Duration::from_millis(at + 100));
        assert!(plain.accepted, "{case}: {:?}", plain.message);
    };

    // Another recipe, armed from Home Assistant.
    let mut core = synced(&daily);
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let _ = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_000).unwrap();
    arm_headless(&mut core, json!([water()]), &latte);
    gone(&mut core, &CoreOutput::default(), 1_500, "another recipe");

    // Detach: the first shot is to do again, so the second's Start isn't due.
    let mut core = synced(&daily);
    let mut second = shot();
    second["id"] = "s_shot0002".into();
    second["profile"]["id"] = "profile:other".into();
    let at = now(40);
    core.recipe_attributed_arm_with_profiles(
        doc(json!([shot(), second])),
        RunArm::default(),
        [("s_shot0001", &latte), ("s_shot0002", &other)]
            .map(|(id, p)| (id.to_owned(), p.clone()))
            .into(),
        &RecipeFacts::default(),
        &authority(),
        at,
    )
    .unwrap();
    let captured = pull(&mut core, 1_000, 30_000);
    let _ = start(&mut core, "s_shot0002", &ActionOrigin::LocalTap, 31_500).unwrap();
    assert!(core.shot_starting(), "detach");
    let detach = RunAction {
        run_id: run_id(&core),
        step_id: Some("s_shot0001".into()),
        action: RunActionKind::Detach,
    };
    core.recipe_detach_active_shot(&detach, &captured.shot.id, 31_600)
        .unwrap();
    gone(&mut core, &CoreOutput::default(), 32_000, "detach");

    // A lost shot leaves its step to do again; another profile picked then
    // ends the run with only its close waiting.
    let mut core = synced(&daily);
    arm_local(&mut core, json!([shot()]), &latte);
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let (claim, _) = run.flow_started_claim(de1_domain::MachineSession::Shot, now(1_000));
    run.flow_lost_claimed(&claim.unwrap(), de1_domain::MachineSession::Shot);
    let _ = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 2_000).unwrap();
    assert!(core.shot_starting(), "a pick");
    let picked = core.set_desired_profile_settling(
        Some(&daily),
        &CupChanges::default(),
        Duration::from_millis(2_100),
        false,
    );
    assert!(core.recipe_close_waits());
    gone(&mut core, &picked, 2_500, "a pick");

    // Undo of a discard: the kept shot counts after all.
    let mut core = synced(&daily);
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let mut discard = pull(&mut core, 1_000, 2_000);
    assert_eq!(
        discard.disposition,
        de1_domain::ShotDisposition::DiscardAborted
    );
    let _ = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 3_500).unwrap();
    assert!(core.shot_starting(), "undo");
    discard.plan_aborted_ground(None, Some(18.0)).unwrap();
    let kept = core.recipe_shot_kept(&mut discard, 3_600).unwrap();
    gone(&mut core, &kept, 4_000, "undo");
}

/// A runner tick that changes nothing has no output of its own, so a start
/// dropped by the arm before it is told in the next one.
#[test]
fn a_dropped_start_outlasts_a_tick_with_no_output() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let _ = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_000).unwrap();
    arm_headless(&mut core, json!([water()]), &latte);
    let tick = core
        .recipe_live_hand_input(crate::RecipeHandInput::Tick, now(1_200), None)
        .unwrap();
    assert!(matches!(tick, RecipeHandChange::Observed(_)), "{tick:?}");
    let told = start_ends(&core.on_tick(1_500));
    assert_eq!(told, vec![crate::StartEnd::Cancelled]);
    assert!(start_ends(&core.on_tick(2_500)).is_empty(), "told once");
}

/// A shot pulled at the group head from `from` to `to`.
fn shoot(core: &mut CremaCore, from: u64, to: u64) {
    const SAMPLE: [u8; 19] = [
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, 0x03, 0x96,
    ];
    let _ = core.on_notification(Source::De1State, &[4, 5], from);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, from + 250);
    let _ = core.on_notification(Source::De1State, &[2, 0], to);
    let _ = core.on_tick(to + 1_000);
}

/// [`shoot`], as its capture.
fn pull(core: &mut CremaCore, from: u64, to: u64) -> crate::RecipeCapturedShot {
    shoot(core, from, to);
    let captured = core
        .take_recipe_captured_shot(crate::ShotCaptureContext::default())
        .expect("captured");
    core.pending_recipe_handoffs.clear();
    captured
}

/// A pour held behind an upload when the machine starts one by itself: the
/// flow counts for its step, and the user still hears why theirs went.
#[test]
fn a_held_pour_the_machine_moved_on_from_says_why_it_went() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water(), water2()]), &latte);
    let _ = core.set_desired_profile_settling(
        Some(&profile("profile:other")),
        &CupChanges::default(),
        Duration::from_millis(1_000),
        false,
    );
    let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 1_100).unwrap();
    assert!(core.request_held());
    let mut outs = vec![core.on_notification(Source::De1State, &[6, 5], 1_300)];
    outs.push(core.on_tick(2_000));
    assert!(!core.request_held());
    assert!(outs.iter().all(|o| flow_requests(o).is_empty()));
    assert!(
        outs.iter()
            .flat_map(|o| &o.events)
            .any(|e| matches!(e, Event::MachineRequestDropped { .. })),
        "{outs:?}"
    );
}

/// A plain Start on Brew isn't the recipe's: it goes whatever the run does.
#[test]
fn a_plain_start_outlives_a_skip() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(
        &mut core,
        json!([
            {"id": "s_hand0001", "kind": "instruction", "body": "Wipe"},
            {"id": "s_hand0002", "kind": "instruction", "body": "Stir"},
            water2()
        ]),
        &latte,
    );
    let act = |core: &mut CremaCore, action, step_id: Option<&str>, at| {
        let action = RunAction {
            run_id: run_id(core),
            step_id: step_id.map(str::to_owned),
            action,
        };
        core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
            .unwrap();
        core.pending_recipe_handoffs.clear();
    };
    act(&mut core, RunActionKind::Start, None, 1_000);
    let started = core.start_shot(
        &profile("profile:other"),
        &CupChanges::default(),
        Duration::from_millis(2_000),
    );
    assert!(started.accepted);
    act(&mut core, RunActionKind::Skip, Some("s_hand0001"), 2_100);
    assert!(core.shot_starting());
    let mut outs = ack_out(&mut core, &started.output, 2_500);
    outs.push(core.on_tick(3_500));
    let sent: Vec<u8> = outs.iter().flat_map(flow_requests).collect();
    assert_eq!(sent, vec![requested_state(MachineState::Espresso)]);
}

/// Start is the app's own button (#808): it goes on a group-head machine
/// and before the start mode is known, as Coffee does. It is refused,
/// sending nothing, for a step a flow wouldn't count for, while the
/// machine is busy, and on a mirror. The hand and runner inputs never take
/// it.
#[test]
fn a_start_that_cant_go_sends_nothing() {
    let latte = profile("profile:latte");
    let refused = |core: &mut CremaCore, step: &str| {
        let r = start(core, step, &ActionOrigin::LocalTap, 2_000);
        assert!(!core.shot_starting(), "{step}: {r:?}");
        r.unwrap_err()
    };
    for ghc in [Some(3), None] {
        let mut core = synced(&profile("profile:daily"));
        core.set_ghc_info_for_test(ghc);
        arm_local(&mut core, json!([water(), shot()]), &latte);
        let out = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 2_000).unwrap();
        assert_eq!(
            flow_requests(&out),
            vec![requested_state(MachineState::HotWater)],
            "ghc {ghc:?}"
        );
    }
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water(), shot()]), &latte);
    assert_eq!(
        refused(&mut core, "s_shot0001"),
        "That has already moved on"
    );
    let mut stale = start_action(&core, "s_water001");
    stale.run_id = "run:old".into();
    assert!(
        core.recipe_action(stale, &ActionOrigin::LocalTap, now(2_000), None, None)
            .is_err()
    );
    // The hand and runner inputs never take a Start.
    let action = start_action(&core, "s_water001");
    assert!(
        core.recipe_live_hand_input(
            crate::RecipeHandInput::Action(action.clone()),
            now(2_000),
            None
        )
        .is_err()
    );
    assert!(
        core.recipe_live_runner_action(action, now(2_000), None, None)
            .is_err()
    );
    // The machine steaming: finish that first.
    let _ = core.on_notification(Source::De1State, &[5, 5], 3_000);
    assert_eq!(refused(&mut core, "s_water001"), "Finish steaming first");
    let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
    core.read_only = true;
    assert!(refused(&mut core, "s_water001").contains("local recipe run"));
    core.read_only = false;
    assert_eq!(statuses(&core)[0], StepStatus::Current);
    assert!(start(&mut core, "s_water001", &ActionOrigin::LocalTap, 5_000).is_ok());
}

/// Every output of acking `out`'s upload.
fn ack_out(core: &mut CremaCore, out: &CoreOutput, at_ms: u64) -> Vec<CoreOutput> {
    let mut outs = Vec::new();
    for c in &out.commands {
        if let Command::WriteCharacteristic { target, data } = c {
            let source = match target {
                WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            outs.push(core.on_notification(source, data, at_ms));
        }
    }
    outs
}

/// Codex #1043 (1), rule C: a Start is bound to its run and step. A shot
/// Start waiting on its upload, and a pour held behind it, go no further
/// once another recipe is armed meanwhile.
#[test]
fn a_start_for_a_replaced_run_is_dropped_before_it_goes() {
    let latte = profile("profile:latte");
    // The shot: Start while its profile uploads, then a headless arm.
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let out = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_000).unwrap();
    assert!(flow_requests(&out).is_empty(), "waiting on the upload");
    arm_headless(&mut core, json!([water()]), &latte);
    let mut outs = ack_out(&mut core, &out, 1_500);
    outs.push(core.on_tick(2_000));
    outs.push(core.on_tick(3_000));
    assert!(outs.iter().all(|o| flow_requests(o).is_empty()));
    assert!(outs.iter().flat_map(|o| &o.events).any(|e| matches!(
        e,
        Event::ShotStartEnded {
            end: crate::StartEnd::Cancelled,
            ..
        }
    )));
    assert!(!core.shot_starting());

    // The pour: held behind another upload, then a headless arm.
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water()]), &latte);
    let upload = core.set_desired_profile_settling(
        Some(&profile("profile:other")),
        &CupChanges::default(),
        Duration::from_millis(1_000),
        false,
    );
    let out = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 1_100).unwrap();
    assert!(flow_requests(&out).is_empty(), "held behind the upload");
    arm_headless(&mut core, json!([water()]), &latte);
    let mut outs = ack_out(&mut core, &upload, 1_500);
    outs.push(core.on_tick(2_000));
    assert!(outs.iter().all(|o| flow_requests(o).is_empty()));

    // Unchanged, the same held pour goes.
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water()]), &latte);
    let upload = core.set_desired_profile_settling(
        Some(&profile("profile:other")),
        &CupChanges::default(),
        Duration::from_millis(1_000),
        false,
    );
    let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 1_100).unwrap();
    let mut outs = ack_out(&mut core, &upload, 1_500);
    outs.push(core.on_tick(2_000));
    assert!(
        outs.iter()
            .any(|o| flow_requests(o) == vec![requested_state(MachineState::HotWater)])
    );
}

/// Codex #1043 (2): a Shot step whose profile wasn't frozen at arm never
/// starts another profile: Start is refused and nothing is sent.
#[test]
fn a_shot_step_with_no_frozen_profile_doesnt_start() {
    let mut core = synced(&profile("profile:daily"));
    let at = now(crate::duration_to_ms(core.clock) + 1);
    core.recipe_attributed_arm_with_profiles(
        doc(json!([shot(), water()])),
        RunArm::default(),
        BTreeMap::new(),
        &RecipeFacts::default(),
        &authority(),
        at,
    )
    .expect("armed");
    let r = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 2_000);
    assert_eq!(
        r.unwrap_err(),
        "This shot's profile wasn't saved with the recipe · Arm it again"
    );
    assert!(!core.shot_starting());
}

/// Codex #1043 (3), rule B: the runner's Start checks Require Scale on the
/// step's effective profile: its 45 g on a profile with no weight target.
#[test]
fn a_runner_start_requires_the_scale_for_the_steps_target() {
    let mut latte = profile("profile:latte");
    latte.yield_out = 0.0;
    let mut core = synced(&profile("profile:daily"));
    core.set_start_settings(false, true, false);
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let r = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 2_000);
    assert_eq!(r.unwrap_err(), crate::StartRefusal::ScaleRequired.message());
    assert!(!core.shot_starting());
}

/// A Shot step counted for the run, standing in for its telemetry.
fn shot_done(core: &mut CremaCore, at: u64) {
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let (claim, _) = run.flow_started(de1_domain::MachineSession::Shot, now(at));
    assert!(claim.is_some());
    let _ = run.flow_ended(
        &de1_domain::FlowEnd {
            kind: de1_domain::MachineSession::Shot,
            id: format!("shot:{at}"),
            kept: true,
            ran_s: Some(25.0),
            weighed_g: Some(45.0),
            finish_measured_c: None,
            previous_profile: false,
            started_ms: at,
        },
        now(at + 25_000),
    );
}

/// Codex #1043 (4), rule E: Skip and End on a machine step are the
/// runner's: after an Americano's shot, its Water step can be skipped or
/// the run ended.
#[test]
fn skip_and_end_work_on_a_machine_step() {
    let latte = profile("profile:latte");
    for kind in [RunActionKind::Skip, RunActionKind::End] {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, json!([shot(), water()]), &latte);
        shot_done(&mut core, 2_000);
        let run = run_id(&core);
        let evidence = de1_history::capture::RecipeCaptureGroupEvidence {
            stamp: de1_domain::CaptureRevision {
                authority: authority(),
                lineage: "local-test".into(),
                revision: 1,
            },
            run_id: run.clone(),
            has_linked_rows: true,
        };
        let action = RunAction {
            run_id: run,
            step_id: Some("s_water001".into()),
            action: kind,
        };
        let change = core
            .recipe_action(
                action,
                &ActionOrigin::LocalTap,
                now(30_000),
                None,
                Some(&evidence),
            )
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert!(
            matches!(change, RecipeHandChange::Checkpoint { .. }),
            "{kind:?}"
        );
        // The run closed: ended, or done and the next cup armed.
        let closed = run_id_of(&change);
        assert!(
            core.user_session
                .recipe_run
                .as_ref()
                .is_none_or(|r| r.run_id() != closed || r.phase() == RunPhase::Ended),
            "{kind:?} closed the run"
        );
    }
}

fn run_id_of(change: &RecipeHandChange) -> String {
    match change {
        RecipeHandChange::Checkpoint { change, .. } => change.run_id.clone(),
        other => panic!("not a checkpoint: {other:?}"),
    }
}

/// Codex #1043 (5) and #1039b (8), rule C: a run deactivated with its close
/// waiting refuses Start, holds nothing, reports itself ended, owns no
/// later cup, and stays so across a resume.
#[test]
fn a_deactivated_run_refuses_start_and_stays_deactivated() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let _ = core.on_tick(1_000);
    // A lost shot, then a pick of another profile: the close can't be
    // proven, so only it waits.
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let (claim, _) = run.flow_started_claim(de1_domain::MachineSession::Shot, now(2_000));
    run.flow_lost_claimed(&claim.unwrap(), de1_domain::MachineSession::Shot);
    assert!(core.run_holds().keep_alive, "a live run holds");
    let _ = core.set_desired_profile_settling(
        Some(&daily),
        &CupChanges::default(),
        Duration::from_millis(3_000),
        false,
    );
    assert!(core.recipe_close_waits());
    let check = |core: &mut CremaCore| {
        let view = core.recipe_run_view().unwrap();
        assert_eq!(view.phase, RunPhase::Ended);
        assert_eq!(view.holds, de1_domain::RunHolds::default());
        assert_eq!(view.next_wake_ms, None);
        assert_eq!(core.run_holds(), de1_domain::RunHolds::default());
        let r = start(core, "s_shot0001", &ActionOrigin::LocalTap, 4_000);
        assert_eq!(
            r.unwrap_err(),
            "This recipe has ended · End it to record it"
        );
        let mut out = CoreOutput::default();
        assert!(
            !core.recipe_shot_finalized(
                de1_domain::ShotDisposition::Record,
                Duration::from_millis(5_000),
                &mut out
            ),
            "a later cup is its own"
        );
    };
    check(&mut core);
    // Across a resume, from the checkpoint its deactivation queued.
    let change = core.take_recipe_session_change().unwrap();
    let mut core = resume_from(change, 60_000);
    assert!(core.recipe_close_waits());
    check(&mut core);
}

/// A single-shot recipe whose shot was lost, then another profile picked:
/// the close can't be proven, so the run is close-pending.
fn deactivated_single_shot(daily: &CremaProfile, latte: &CremaProfile) -> CremaCore {
    let mut core = synced(daily);
    arm_local(&mut core, json!([shot()]), latte);
    let _ = core.on_tick(1_000);
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let (claim, _) = run.flow_started_claim(de1_domain::MachineSession::Shot, now(2_000));
    run.flow_lost_claimed(&claim.unwrap(), de1_domain::MachineSession::Shot);
    let _ = core.set_desired_profile_settling(
        Some(daily),
        &CupChanges::default(),
        Duration::from_millis(3_000),
        false,
    );
    assert!(core.recipe_close_waits());
    core
}

fn resume_from(change: crate::RecipeSessionChange, at_ms: u64) -> CremaCore {
    let stamp = de1_domain::CaptureRevision {
        authority: authority(),
        lineage: "local-test".into(),
        revision: 1,
    };
    let saved = de1_domain::CaptureCheckpoint {
        stamp: stamp.clone(),
        open_run: change.open_run,
        session_json: change.session_json,
    };
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(at_ms))
        .unwrap_or_else(|e| panic!("resume: {e}"));
    core
}

/// Codex #1043b (R8 #8): entering close-pending saves itself, with no
/// manual checkpoint: its handoff resumes close-pending.
#[test]
fn entering_close_pending_queues_its_checkpoint() {
    let mut core = deactivated_single_shot(&profile("profile:daily"), &profile("profile:latte"));
    let change = core
        .take_recipe_session_change()
        .expect("a checkpoint was queued");
    assert!(change.session_only && !change.session_json.is_empty());
    let resumed = resume_from(change, 60_000);
    assert!(resumed.recipe_close_waits());
}

/// Codex #1043b (new P2): a close-pending run resumed after more than the
/// 20-minute timeout comes back close-pending; the timeout never tries a
/// close it can't record.
#[test]
fn a_close_pending_run_resumed_after_the_timeout_stays_close_pending() {
    let mut core = deactivated_single_shot(&profile("profile:daily"), &profile("profile:latte"));
    let change = core.take_recipe_session_change().unwrap();
    let late = 3_000 + de1_domain::recipe_run::RUN_TIMEOUT_MS + 60_000;
    let resumed = resume_from(change, late);
    assert!(resumed.recipe_close_waits());
    assert_eq!(resumed.recipe_run_view().unwrap().phase, RunPhase::Ended);
}

/// Codex #1043b (new P2): Mark done on a deactivated run closes it and
/// ends the recipe: no next cup is armed and nothing is prepared over the
/// profile the user picked.
#[test]
fn closing_a_deactivated_run_arms_no_next_cup() {
    let daily = profile("profile:daily");
    let mut core = deactivated_single_shot(&daily, &profile("profile:latte"));
    while core.take_recipe_session_change().is_some() {}
    let run = run_id(&core);
    let evidence = de1_history::capture::RecipeCaptureGroupEvidence {
        stamp: de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "local-test".into(),
            revision: 1,
        },
        run_id: run.clone(),
        has_linked_rows: false,
    };
    let action = RunAction {
        run_id: run.clone(),
        step_id: Some("s_shot0001".into()),
        action: RunActionKind::MarkDone,
    };
    core.recipe_action(
        action,
        &ActionOrigin::LocalTap,
        now(4_000),
        None,
        Some(&evidence),
    )
    .expect("Mark done closes it");
    let after = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(after.run_id(), run, "no next cup armed");
    assert_eq!(after.phase(), RunPhase::Ended);
    assert!(!core.recipe_close_waits());
    assert!(
        core.user_session.recipe_prepared.is_none(),
        "nothing prepared"
    );
    let out = core.on_tick(5_000);
    assert!(
        !out.commands.iter().any(|c| matches!(
            c,
            Command::WriteCharacteristic {
                target: WriteTarget::De1ProfileHeader,
                ..
            }
        )),
        "no upload over the picked profile"
    );
}

/// Codex #1043b (P1): a second Start refused while the first uploads
/// leaves the first one bound: replacing the run still drops it.
#[test]
fn a_refused_second_start_keeps_the_first_bound() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let out = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_000).unwrap();
    assert!(flow_requests(&out).is_empty(), "waiting on the upload");
    assert!(
        start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_100).is_err(),
        "the second is refused"
    );
    arm_headless(&mut core, json!([water()]), &latte);
    let mut outs = ack_out(&mut core, &out, 1_500);
    outs.push(core.on_tick(2_000));
    outs.push(core.on_tick(3_000));
    assert!(
        outs.iter().all(|o| flow_requests(o).is_empty()),
        "nothing sent"
    );
    assert!(!core.shot_starting());
}

/// On a running hand recipe, End stays the hand input's, which needs no
/// group evidence.
#[test]
fn end_on_a_hand_step_stays_the_hand_inputs() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(
        &mut core,
        json!([{"id": "s_wait0001", "kind": "wait", "durationS": 30, "advance": "manual"}]),
        &latte,
    );
    let act = |core: &mut CremaCore, action: RunActionKind, at: u64| {
        let action = RunAction {
            run_id: run_id(core),
            step_id: None,
            action,
        };
        core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
    };
    act(&mut core, RunActionKind::Start, 2_000).expect("Start");
    act(&mut core, RunActionKind::End, 3_000).expect("End, no group evidence");
}

/// Rule E: Pause and Resume on a machine step are the runner's too.
#[test]
fn pause_and_resume_work_on_a_machine_step() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    shot_done(&mut core, 2_000);
    let act = |core: &mut CremaCore, action: RunActionKind, at: u64| {
        let action = RunAction {
            run_id: run_id(core),
            step_id: None,
            action,
        };
        core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
    };
    let phase = |core: &CremaCore| core.user_session.recipe_run.as_ref().unwrap().phase();
    act(&mut core, RunActionKind::Pause, 30_000).expect("Pause on the Water step");
    assert_eq!(phase(&core), RunPhase::Paused);
    act(&mut core, RunActionKind::Resume, 31_000).expect("Resume on the Water step");
    assert_eq!(phase(&core), RunPhase::Running);
}

/// Rule E: a tick reaches a run waiting on a machine step, so the
/// 20-minute timeout ends it there too; an early tick changes nothing.
#[test]
fn a_run_on_a_machine_step_times_out() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    shot_done(&mut core, 2_000);
    let run = run_id(&core);
    let tick = |core: &mut CremaCore, at: u64| {
        core.recipe_live_hand_input(super::RecipeHandInput::Tick, now(at), None)
    };
    tick(&mut core, 60_000).expect("an early tick");
    assert_eq!(
        core.user_session.recipe_run.as_ref().unwrap().phase(),
        RunPhase::Running
    );
    let late = 27_000 + de1_domain::recipe_run::RUN_TIMEOUT_MS + 1;
    let change = tick(&mut core, late).expect("the timeout's tick");
    assert_eq!(run_id_of(&change), run);
    assert!(
        core.user_session
            .recipe_run
            .as_ref()
            .is_none_or(|r| r.run_id() != run || r.phase() == RunPhase::Ended),
        "the run timed out"
    );
}

/// A runner Start's binding ends when its shot is sent: a later start of
/// the app's own (the Coffee button) goes.
#[test]
fn a_sent_start_leaves_no_binding_behind() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    let out = start(&mut core, "s_shot0001", &ActionOrigin::LocalTap, 1_000).unwrap();
    let mut outs = ack_out(&mut core, &out, 1_500);
    outs.push(core.on_tick(2_000));
    assert!(
        outs.iter()
            .any(|o| flow_requests(o) == vec![requested_state(MachineState::Espresso)])
    );
    let _ = core.on_notification(Source::De1State, &[4, 5], 2_000);
    let _ = core.on_notification(Source::De1State, &[2, 0], 30_000);
    let started = core.start_shot(
        &profile("profile:other"),
        &CupChanges::default(),
        Duration::from_millis(31_000),
    );
    assert!(started.accepted);
    let mut outs = ack_out(&mut core, &started.output, 31_500);
    outs.push(core.on_tick(32_000));
    assert!(
        outs.iter()
            .any(|o| flow_requests(o) == vec![requested_state(MachineState::Espresso)]),
        "the Coffee start goes"
    );
}

/// A runner pour Start's binding ends when its pour is sent: a later hot
/// water of the app's own, held behind an upload, goes.
#[test]
fn a_sent_pour_leaves_no_binding_behind() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water()]), &latte);
    let upload = core.set_desired_profile_settling(
        Some(&profile("profile:other")),
        &CupChanges::default(),
        Duration::from_millis(1_000),
        false,
    );
    let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 1_100).unwrap();
    let mut outs = ack_out(&mut core, &upload, 1_500);
    outs.push(core.on_tick(2_000));
    assert!(
        outs.iter()
            .any(|o| flow_requests(o) == vec![requested_state(MachineState::HotWater)])
    );
    let _ = core.on_notification(Source::De1State, &[6, 5], 3_000);
    let _ = core.on_notification(Source::De1State, &[2, 0], 20_000);
    let upload = core.set_desired_profile_settling(
        Some(&profile("profile:third")),
        &CupChanges::default(),
        Duration::from_millis(21_000),
        false,
    );
    let held = core.request_machine_state(MachineState::HotWater);
    assert!(flow_requests(&held).is_empty(), "held behind the upload");
    let mut outs = ack_out(&mut core, &upload, 21_500);
    outs.push(core.on_tick(22_000));
    assert!(
        outs.iter()
            .any(|o| flow_requests(o) == vec![requested_state(MachineState::HotWater)]),
        "the app's own pour goes"
    );
}

/// An armed run's Start begins the first step that runs here: an
/// unsupported machine step before it is skipped, so the hand step's
/// "Start now" is accepted rather than refused as "not an active hand step".
#[test]
fn an_armed_start_begins_the_first_runnable_step() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(
        &mut core,
        json!([
            {"id": "s_flush001", "group": "machine", "kind": "flush"},
            {"id": "s_pour0001", "kind": "instruction", "text": "Pour"}
        ]),
        &latte,
    );
    let action = RunAction {
        run_id: run_id(&core),
        step_id: None,
        action: RunActionKind::Start,
    };
    core.recipe_live_hand_input(crate::RecipeHandInput::Action(action), now(2_000), None)
        .expect("Start on the first runnable hand step");
    let view = core.recipe_run_view().unwrap();
    assert_eq!(view.phase, RunPhase::Running);
    assert_eq!(view.current.as_deref(), Some("s_pour0001"));
}

/// A recipe that begins with steam (#856): Start begins it and asks the DE1
/// for nothing; its steam is the next tap. A water step first still takes
/// the machine's Start only.
#[test]
fn start_begins_a_recipe_whose_first_step_is_steam() {
    let latte = profile("profile:latte");
    for (first, starts) in [(steam(), true), (water(), false)] {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, json!([first, shot()]), &latte);
        let action = RunAction {
            run_id: run_id(&core),
            step_id: None,
            action: RunActionKind::Start,
        };
        let begun = core.recipe_action(action, &ActionOrigin::LocalTap, now(2_000), None, None);
        assert_eq!(begun.is_ok(), starts, "{begun:?}");
        let view = core.recipe_run_view().unwrap();
        let phase = if starts {
            RunPhase::Running
        } else {
            RunPhase::Armed
        };
        assert_eq!(view.phase, phase);
        if let Ok(change) = begun {
            let crate::RecipeHandChange::Checkpoint { output, .. } = change else {
                panic!("not a change of the run: {change:?}");
            };
            assert!(flow_requests(&output).is_empty());
            assert_eq!(view.current, Some(view.steps[0].id.clone()));
        }
    }
}

/// Only an expected refusal is `Refused`; a change that can't be captured
/// is `Failed`, which the shell halts on rather than showing as a message.
#[test]
fn only_an_expected_refusal_is_typed_refused() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water(), shot()]), &latte);
    let refused = core
        .recipe_action(
            start_action(&core, "s_shot0001"),
            &ActionOrigin::LocalTap,
            now(2_000),
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(
        refused,
        RecipeActionError::Refused("That has already moved on".into())
    );
    let act = |core: &mut CremaCore, action: RunActionKind, at: u64| {
        let action = RunAction {
            run_id: run_id(core),
            step_id: None,
            action,
        };
        core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
    };
    // Pause before the run starts: the run's own refusal.
    assert!(matches!(
        act(&mut core, RunActionKind::Pause, 2_100),
        Err(RecipeActionError::Refused(_))
    ));
    // An imported recipe: a hand step, then a step this app doesn't know.
    // End can't prove a run-only summary, so it fails and nothing changes.
    let mut core = synced(&profile("profile:daily"));
    arm_local(
        &mut core,
        json!([
            {"id": "s_pour0001", "kind": "instruction", "text": "Pour"},
            {"id": "s_shake001", "group": "hand", "kind": "shake"}
        ]),
        &latte,
    );
    act(&mut core, RunActionKind::Start, 3_000).expect("Start");
    let before = core.recipe_run_view();
    let failed = act(&mut core, RunActionKind::End, 4_000).unwrap_err();
    assert_eq!(
        failed,
        RecipeActionError::Failed("No proven run-only summary".into())
    );
    assert_eq!(core.recipe_run_view(), before);
}

/// Each `FlowNotEntered` in `out`, with its `retry`.
fn not_entered(out: &CoreOutput) -> Vec<(MachineState, bool)> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::FlowNotEntered { state, retry, .. } => Some((*state, *retry)),
            _ => None,
        })
        .collect()
}

/// A recipe's pour that never begins offers no Try again: its retry is the
/// runner's Start, through admission. The mark is on that attempt alone, so
/// a later request of the app's own (here Steam, superseding it) retries,
/// and a Start held behind an upload keeps it when it goes.
#[test]
fn a_recipe_pour_that_never_began_offers_no_bare_retry() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water()]), &latte);
    let out = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 1_000).unwrap();
    assert_eq!(
        flow_requests(&out),
        vec![requested_state(MachineState::HotWater)]
    );
    assert_eq!(
        not_entered(&core.on_tick(7_000)),
        vec![(MachineState::HotWater, false)]
    );
    // Superseded by the app's own Steam: that attempt retries.
    let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 8_000).unwrap();
    let _ = core.request_machine_state(MachineState::Steam);
    assert_eq!(
        not_entered(&core.on_tick(20_000)),
        vec![(MachineState::Steam, true)]
    );
    // Held behind an upload, then sent: still the recipe's.
    let upload = core.set_desired_profile_settling(
        Some(&profile("profile:other")),
        &CupChanges::default(),
        Duration::from_millis(21_000),
        false,
    );
    let _ = start(&mut core, "s_water001", &ActionOrigin::LocalTap, 21_100).unwrap();
    let mut outs = ack_out(&mut core, &upload, 21_500);
    outs.push(core.on_tick(22_000));
    assert!(
        outs.iter()
            .any(|o| flow_requests(o) == vec![requested_state(MachineState::HotWater)])
    );
    let late: Vec<_> = [27_000, 28_000]
        .into_iter()
        .flat_map(|t| not_entered(&core.on_tick(t)))
        .collect();
    assert_eq!(late, vec![(MachineState::HotWater, false)]);
    // The app's own hot water retries.
    let _ = core.request_machine_state(MachineState::HotWater);
    assert_eq!(
        not_entered(&core.on_tick(40_000)),
        vec![(MachineState::HotWater, true)]
    );
}

#[test]
fn a_flow_on_the_de1_refuses_the_arm_and_a_hand_input_by_name() {
    let latte = profile("profile:latte");
    let mut core = synced(&latte);
    let _ = core.on_notification(Source::De1State, &[5, 5], 3_000);
    assert_eq!(
        core.recipe_arm_refusal().as_deref(),
        Some("Finish steaming first")
    );
    let at = now(crate::duration_to_ms(core.clock) + 1);
    let refused = core
        .recipe_attributed_arm_with_profiles(
            doc(json!([water()])),
            RunArm::default(),
            BTreeMap::new(),
            &RecipeFacts::default(),
            &authority(),
            at,
        )
        .unwrap_err();
    assert_eq!(refused, "Finish steaming first");
    let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
    assert_eq!(core.recipe_arm_refusal(), None);
    arm_local(&mut core, json!([water()]), &latte);
    // A hand input while the DE1 steams names the flow, and changes nothing.
    let _ = core.on_notification(Source::De1State, &[5, 5], 5_000);
    let action = start_action(&core, "s_water001");
    let at = now(crate::duration_to_ms(core.clock) + 1);
    let refused = core
        .recipe_live_hand_input(crate::RecipeHandInput::Action(action), at, None)
        .unwrap_err();
    assert_eq!(refused.message(), "Finish steaming first");
    assert_eq!(statuses(&core)[0], StepStatus::Current);
}

fn hand_step(id: &str) -> Value {
    json!({"id": id, "kind": "instruction", "text": "Example"})
}

fn tap(core: &mut CremaCore, action: &RunAction, at: RunNow) -> Result<(), RecipeActionError> {
    let evidence = de1_history::capture::RecipeCaptureGroupEvidence {
        stamp: de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "local-test".into(),
            revision: 1,
        },
        run_id: run_id(core),
        has_linked_rows: false,
    };
    core.recipe_action(
        action.clone(),
        &ActionOrigin::LocalTap,
        at,
        None,
        Some(&evidence),
    )
    .map(|_| ())
}

fn naming(core: &CremaCore, action: RunActionKind) -> RunAction {
    RunAction {
        run_id: run_id(core),
        step_id: core.recipe_run_view().unwrap().current,
        action,
    }
}

/// A started recipe on its `i`th step, its clock at 10 s.
fn running_on(steps: &Value, i: usize) -> CremaCore {
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, steps.clone(), &profile("profile:latte"));
    let mut start = naming(&core, RunActionKind::Start);
    start.step_id = None;
    tap(&mut core, &start, now(2_000)).unwrap();
    for _ in 0..i {
        let skip = naming(&core, RunActionKind::Skip);
        tap(&mut core, &skip, now(3_000)).unwrap();
    }
    let _ = core.on_tick(10_000);
    core
}

/// A tap is stamped before it waits for the store, and a tick moves the
/// core's clock on meanwhile: it counts as now, so it isn't lost, and the
/// clock never goes back. A late reading or tick is still refused.
#[test]
fn a_tap_older_than_the_clock_is_taken_as_now_and_a_reading_or_tick_is_not() {
    use crate::RecipeHandInput;
    let steps = json!([hand_step("s_one00001"), water(), hand_step("s_two00001")]);
    for (on, action, then) in [
        (0, RunActionKind::Next, Some("s_water001")),
        (0, RunActionKind::Skip, Some("s_water001")),
        (0, RunActionKind::Pause, Some("s_one00001")),
        (1, RunActionKind::Skip, Some("s_two00001")),
        (1, RunActionKind::Back, Some("s_one00001")),
        (1, RunActionKind::Pause, Some("s_water001")),
        (2, RunActionKind::Back, Some("s_water001")),
        (2, RunActionKind::End, None),
    ] {
        let mut core = running_on(&steps, on);
        let action = naming(&core, action);
        let mut on_time = running_on(&steps, on);
        let same = naming(&on_time, action.action);
        tap(&mut on_time, &same, now(10_000)).unwrap();

        tap(&mut core, &action, now(9_985)).unwrap_or_else(|e| panic!("{action:?}: {e}"));
        assert_eq!(core.clock, Duration::from_millis(10_000), "{action:?}");
        assert_eq!(core.wall_ms_at(core.clock), WALL0 + 10_000, "{action:?}");
        let (view, timely) = (
            core.recipe_run_view().unwrap(),
            on_time.recipe_run_view().unwrap(),
        );
        assert_eq!(view.clock, timely.clock, "{action:?}");
        assert_eq!(view.phase, timely.phase, "{action:?}");
        assert_eq!(view.current, timely.current, "{action:?}");
        if then.is_some() {
            assert_eq!(view.current.as_deref(), then, "{action:?}");
        } else {
            assert_eq!(view.phase, RunPhase::Ended);
        }
    }
    let mut core = running_on(&steps, 0);
    let before = core.session_state_json(10_000, WALL0 + 10_000);
    let reading = de1_domain::RunReading {
        role: de1_domain::DeviceRole::CupScale,
        weight_g: 20.0,
        flow_g_s: None,
    };
    for input in [RecipeHandInput::Tick, RecipeHandInput::Reading(reading)] {
        assert!(matches!(
            core.recipe_live_hand_input(input, now(9_985), None),
            Err(RecipeActionError::Refused(_))
        ));
    }
    assert_eq!(core.session_state_json(10_000, WALL0 + 10_000), before);
}

/// Only this device's own tap counts as now: a remote's that comes after the
/// clock moved on is refused and changes nothing, and one in time is taken.
#[test]
fn a_relayed_tap_older_than_the_clock_is_refused() {
    let steps = json!([hand_step("s_one00001"), water(), hand_step("s_two00001")]);
    let relayed = ActionOrigin::Relayed(RelayToken::mint(u64::MAX));
    for (on, kind) in [
        (0, RunActionKind::Next),
        (0, RunActionKind::Pause),
        (0, RunActionKind::End),
        (1, RunActionKind::Skip),
        (1, RunActionKind::Back),
    ] {
        let mut core = running_on(&steps, on);
        let action = naming(&core, kind);
        let before = core.session_state_json(10_000, WALL0 + 10_000);
        let late = core.recipe_action(action.clone(), &relayed, now(9_985), None, None);
        assert_eq!(
            late.err(),
            Some(RecipeActionError::Refused("That tap came too late".into())),
            "{kind:?}"
        );
        assert_eq!(
            core.session_state_json(10_000, WALL0 + 10_000),
            before,
            "{kind:?}"
        );
        core.recipe_action(action, &relayed, now(10_000), None, None)
            .unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
    }
}

/// A step that ended by itself, a run that closed or another run while the
/// tap waited: it is refused, whatever the tap, and changes nothing.
#[test]
fn a_tap_on_a_step_or_run_since_left_is_refused() {
    let moved = || RecipeActionError::Refused("That has already moved on".into());
    let all = [
        RunActionKind::Next,
        RunActionKind::Skip,
        RunActionKind::Back,
        RunActionKind::Redo,
        RunActionKind::MarkDone,
        RunActionKind::Pause,
        RunActionKind::Resume,
        RunActionKind::End,
    ];
    let timed = json!({"id": "s_wait0001", "kind": "wait", "durationS": 5, "advance": "auto"});
    // The step after is a hand step, then the machine's.
    for next in [hand_step("s_two00001"), water()] {
        let steps = json!([
            hand_step("s_one00001"),
            timed,
            next,
            hand_step("s_end00001")
        ]);
        for action in all {
            let mut core = running_on(&steps, 1);
            // `running_on`'s tick reaches no hand step's timer.
            let shown = naming(&core, action);
            assert_eq!(shown.step_id.as_deref(), Some("s_wait0001"));
            core.recipe_live_hand_input(crate::RecipeHandInput::Tick, now(10_100), None)
                .unwrap();
            let on = core.recipe_run_view().unwrap().current;
            assert_eq!(on.as_deref(), next["id"].as_str());
            let before = core.session_state_json(10_100, WALL0 + 10_100);
            // Redo may name the done step before: that is its own button.
            if action == RunActionKind::Redo {
                continue;
            }
            assert_eq!(
                tap(&mut core, &shown, now(10_050)),
                Err(moved()),
                "{action:?}"
            );
            assert_eq!(core.session_state_json(10_100, WALL0 + 10_100), before);
        }
    }
    // Another run, and the same run closed.
    let steps = json!([hand_step("s_one00001"), hand_step("s_two00001")]);
    for action in all {
        let mut core = running_on(&steps, 0);
        let mut other = naming(&core, action);
        other.run_id = "run:old".into();
        assert_eq!(tap(&mut core, &other, now(11_000)), Err(moved()));
        let shown = naming(&core, action);
        let end = naming(&core, RunActionKind::End);
        tap(&mut core, &end, now(11_000)).unwrap();
        core.pending_recipe_handoffs.clear();
        assert_eq!(
            tap(&mut core, &shown, now(11_100)),
            Err(moved()),
            "{action:?}"
        );
    }
    // End with no step named (a pick that ends the run) is for the run.
    let mut core = running_on(&steps, 0);
    let mut end = naming(&core, RunActionKind::End);
    end.step_id = None;
    tap(&mut core, &end, now(11_000)).unwrap();
}

/// What else holds a tap says something the person can act on.
#[test]
fn a_refused_tap_says_what_to_do() {
    let steps = json!([hand_step("s_one00001"), hand_step("s_two00001")]);
    let mut core = running_on(&steps, 0);
    let next = naming(&core, RunActionKind::Next);
    core.read_only = true;
    let remote = tap(&mut core, &next, now(11_000)).unwrap_err();
    assert_eq!(remote.message(), "Do this on the device running the recipe");
    core.read_only = false;

    // A shot just pulled, not saved yet.
    let steps = json!([shot(), hand_step("s_two00001")]);
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, steps, &profile("profile:latte"));
    shoot(&mut core, 2_000, 20_000);
    assert!(!core.pending_recipe_handoffs.is_empty());
    let next = naming(&core, RunActionKind::Next);
    let saving = tap(&mut core, &next, now(30_000)).unwrap_err();
    assert_eq!(
        saving.message(),
        "Still saving what just finished \u{b7} Try again in a moment"
    );
    core.pending_recipe_handoffs.clear();
    tap(&mut core, &next, now(30_000)).unwrap();
}

/// A remote's taps ([`super::super::relayed`]), with the helpers above.
#[path = "relayed_tests.rs"]
mod relayed;

// ── Start without the history cut (X62) ─────────────────────────────────

/// The facts a shell's history cut gives, for a core that has saved nothing.
fn facts_json() -> Value {
    json!({"authority": {"generation": 1, "epoch": "epoch:test"},
           "expected": null, "marker": null, "bags": [], "fallbackDoseG": null})
}

/// The answer to a Start on `step` of a fresh `[shot, water]` run, through
/// the cut's entry and then the facts-free one, each on its own core; the
/// run's random id reads "RUN". `run` names another run.
fn start_answers(step: &str, run: Option<&str>, action: &str) -> [Result<String, String>; 2] {
    let latte = profile("profile:latte");
    [true, false].map(|with_facts| {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, json!([shot(), water()]), &latte);
        let id = run_id(&core);
        let action = json!({"runId": run.unwrap_or(&id), "stepId": step, "action": action});
        let at = json!({"monoMs": 1_000, "wallMs": WALL0 + 1_000});
        let answer = if with_facts {
            core.recipe_action_outcome_json(
                &json!({"facts": facts_json(), "at": at, "action": action}).to_string(),
            )
        } else {
            core.recipe_start_machine_outcome_json(&json!({"at": at, "action": action}).to_string())
        };
        answer.map(|a| a.replace(&id, "RUN"))
    })
}

/// X62: Start needs no history facts, and its answer is the one the cut's
/// entry gives, a start or a refusal alike.
#[test]
fn a_start_without_the_cut_answers_as_with_it() {
    let started = start_answers("s_shot0001", None, "startMachine");
    assert_eq!(started[0], started[1]);
    let out: Value = serde_json::from_str(started[1].as_ref().unwrap()).unwrap();
    assert!(
        out["capture"].is_null() && out.get("refused").is_none(),
        "{out}"
    );
    assert!(
        !out["output"]["commands"].as_array().unwrap().is_empty(),
        "the shot's start goes out"
    );
    // A step the run isn't on, and another run, are refused alike.
    for (step, run) in [("s_water001", None), ("s_shot0001", Some("run:another"))] {
        let refused = start_answers(step, run, "startMachine");
        assert_eq!(refused[0], refused[1], "{step} {run:?}");
        let out: Value = serde_json::from_str(refused[1].as_ref().unwrap()).unwrap();
        assert!(out["refused"].is_string(), "{step} {run:?}: {out}");
    }
    // Any other action needs the cut.
    let skip = start_answers("s_shot0001", None, "skip");
    assert!(
        skip[1]
            .as_ref()
            .is_err_and(|e| e == "Not a Start on a machine step"),
        "{skip:?}"
    );
}

/// X62: a Start while the shot before it is still queued for the shell is
/// refused, as that shot isn't kept yet; once the shell has taken it, the
/// Start goes and the shot is still the shot step's.
#[test]
fn a_start_behind_a_shot_still_saving_loses_nothing() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([shot(), water()]), &latte);
    shoot(&mut core, 1_000, 26_000);
    assert_eq!(
        core.pending_recipe_handoffs.len(),
        1,
        "the shot waits to be saved"
    );
    assert_eq!(
        core.recipe_run_view().unwrap().current.as_deref(),
        Some("s_water001")
    );

    let action = json!({"runId": run_id(&core), "stepId": "s_water001", "action": "startMachine"});
    let at = json!({"monoMs": 28_000, "wallMs": WALL0 + 28_000});
    let request = json!({"at": at, "action": action}).to_string();
    let answer = core.recipe_start_machine_outcome_json(&request).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&answer).unwrap(),
        json!({"refused": super::super::STILL_SAVING})
    );
    assert_eq!(core.pending_recipe_handoffs.len(), 1, "nothing changed");

    let saved = core
        .take_recipe_captured_shot(crate::ShotCaptureContext::default())
        .expect("the shot is still there to save");
    let answer = core.recipe_start_machine_outcome_json(&request).unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert!(answer.get("refused").is_none(), "{answer}");
    let output: CoreOutput = serde_json::from_value(answer["output"].clone()).unwrap();
    assert_eq!(
        flow_requests(&output),
        [requested_state(MachineState::HotWater)]
    );
    let owners = saved
        .open_run
        .as_ref()
        .map(|r| r.shots.clone())
        .unwrap_or_default();
    assert!(
        owners.iter().any(|o| o.link.step_id == "s_shot0001"),
        "and still the shot step's: {owners:?}"
    );
}

/// X62: a remote's Start needs no history facts either, and gets the answer
/// the cut's entry gives for the same frame; any other frame needs the cut.
#[test]
fn a_remotes_start_without_the_cut_answers_as_with_it() {
    let latte = profile("profile:latte");
    let answers = [true, false].map(|with_facts| {
        let mut core = synced(&profile("profile:daily"));
        arm_local(&mut core, json!([shot(), water()]), &latte);
        // The shot is pulled and taken by the shell; the remote starts the
        // water.
        shoot(&mut core, 1_000, 26_000);
        let _ = core.take_recipe_captured_shot(crate::ShotCaptureContext::default());
        let id = run_id(&core);
        let at = json!({"monoMs": 28_000, "wallMs": WALL0 + 28_000});
        let frame = |action: &str| format!("{id},s_water001,{action},27900");
        let request = |action: &str| {
            let mut r = json!({"at": at, "method": "recipeStep", "args": frame(action)});
            if with_facts {
                r["facts"] = facts_json();
                r["groupEvidence"] = Value::Null;
            }
            r.to_string()
        };
        let start = if with_facts {
            core.hub_apply_relay_command_json(&request("startMachine"))
        } else {
            core.hub_relay_start_machine_outcome_json(&request("startMachine"))
        };
        let other =
            (!with_facts).then(|| core.hub_relay_start_machine_outcome_json(&request("skip")));
        (start.map(|a| a.replace(&id, "RUN")), other)
    });
    assert_eq!(answers[0].0, answers[1].0);
    let out: Value = serde_json::from_str(answers[1].0.as_ref().unwrap()).unwrap();
    assert!(
        out.get("refused").is_none() && out["capture"].is_null(),
        "{out}"
    );
    let output: CoreOutput = serde_json::from_value(out["output"].clone()).unwrap();
    assert_eq!(
        flow_requests(&output),
        [requested_state(MachineState::HotWater)]
    );
    assert!(
        answers[1]
            .1
            .as_ref()
            .unwrap()
            .as_ref()
            .is_err_and(|e| e == "Not a remote's Start on a machine step"),
        "{:?}",
        answers[1].1
    );
}
