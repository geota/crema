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
use crate::{Command, CoreOutput, CremaCore, Event, RecipeHandChange, Source, WriteTarget};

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
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    let out = core.set_desired_profile_settling(
        Some(held),
        &CupChanges::default(),
        Duration::from_millis(20),
        false,
    );
    ack(&mut core, &out, 30);
    core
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

    // A pour, relayed from a remote: the same rule.
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([water(), shot()]), &latte);
    let relayed = ActionOrigin::Relayed(RelayToken::mint());
    let out = start(&mut core, "s_water001", &relayed, 2_000).unwrap();
    assert_eq!(
        flow_requests(&out),
        vec![requested_state(MachineState::HotWater)]
    );
    let _ = core.on_notification(Source::De1State, &[6, 5], 3_000);
    let _ = core.on_notification(Source::De1State, &[2, 0], 20_000);
    assert_eq!(statuses(&core)[0], StepStatus::Done);

    // Steam, each Start one tap.
    let mut core = synced(&profile("profile:daily"));
    arm_local(&mut core, json!([steam()]), &latte);
    let out = start(&mut core, "s_milk0001", &ActionOrigin::LocalTap, 2_000).unwrap();
    assert_eq!(
        flow_requests(&out),
        vec![requested_state(MachineState::Steam)]
    );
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
