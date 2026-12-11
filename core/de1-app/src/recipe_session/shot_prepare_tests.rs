//! The core-applied Shot prepare (M3) and its resume rule (M10), through
//! the real arm, tick, desired-profile, shot and resume paths.
use std::collections::BTreeMap;
use std::time::Duration;

use de1_domain::{
    BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, FlowEnd, MachineSession,
    RecipeDoc, RecipeFacts, RunArm, RunEvent, RunNow, RunPhase, StoredBrewSelection,
};
use serde_json::{Value, json};

use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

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

fn shot(step_id: &str, profile_id: &str, yield_g: f32) -> Value {
    json!({"id": step_id, "kind": "shot",
           "profile": {"type": "profile", "id": profile_id, "name": profile_id},
           "doseG": 20, "yieldTarget": {"mode": "grams", "value": yield_g},
           "tempOffsetC": 2, "preinfS": 6})
}

fn water() -> Value {
    json!({"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 120}})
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

/// An idle, model-known core whose link has settled, with `held` the
/// desired profile and on the DE1.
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
    assert_eq!(uploads(&out), 1);
    let _ = ack(&mut core, &out, 30);
    core
}

/// Arm `steps` through the real attributed arm, with the frozen profiles.
fn arm(core: &mut CremaCore, steps: Value, profiles: &[(&str, &CremaProfile)]) {
    let profiles: BTreeMap<String, CremaProfile> = profiles
        .iter()
        .map(|(step, p)| ((*step).to_owned(), (*p).clone()))
        .collect();
    let at = now(crate::duration_to_ms(core.clock) + 1);
    core.recipe_attributed_arm_with_profiles(
        doc(steps),
        RunArm::default(),
        profiles,
        &RecipeFacts::default(),
        &authority(),
        at,
    )
    .expect("armed");
}

fn uploads(out: &CoreOutput) -> usize {
    out.events
        .iter()
        .filter(|e| matches!(e, Event::ProfileUploadStarted { .. }))
        .count()
}

fn stored(out: &CoreOutput) -> Vec<StoredBrewSelection> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::StoreSelection { stored } => Some(stored.clone()),
            _ => None,
        })
        .collect()
}

/// Ack the upload's header and every frame; the events of the last ack.
fn ack(core: &mut CremaCore, out: &CoreOutput, at_ms: u64) -> Vec<Event> {
    let header = out
        .commands
        .iter()
        .find_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ProfileHeader,
                data,
            } => Some(data.clone()),
            _ => None,
        })
        .expect("an upload");
    let _ = core.on_notification(Source::De1HeaderAck, &header, at_ms);
    let mut last = Vec::new();
    for c in &out.commands {
        if let Command::WriteCharacteristic {
            target: WriteTarget::De1ProfileFrame,
            data,
        } = c
        {
            last = core
                .on_notification(Source::De1FrameAck, data, at_ms)
                .events;
        }
    }
    last
}

fn desired(core: &CremaCore) -> (String, CupChanges) {
    let (p, qc) = core
        .profile_sync
        .desired_profile()
        .expect("a desired profile");
    (p.id.clone(), *qc)
}

/// The step's values as the core applies them to `p`.
fn step_qc(p: &CremaProfile, yield_g: f32) -> CupChanges {
    CupChanges {
        dose: Some(20.0),
        yield_g: Some(yield_g),
        ratio: None,
        brew_temp: Some(de1_domain::brew_temp_anchor(p) + 2.0),
        preinf: Some(6.0),
    }
}

fn phase(core: &CremaCore) -> RunPhase {
    core.user_session
        .recipe_run
        .as_ref()
        .expect("a run")
        .phase()
}

/// A shot counted for the run's Shot step, standing in for its telemetry.
fn counted(core: &mut CremaCore, at: u64) {
    let run = core.user_session.recipe_run.as_mut().unwrap();
    let (claim, _) = run.flow_started(MachineSession::Shot, now(at));
    assert!(claim.is_some());
    let _ = run.flow_ended(
        &FlowEnd {
            kind: MachineSession::Shot,
            id: format!("shot:{at}"),
            kept: true,
            ran_s: Some(25.0),
            weighed_g: Some(45.0),
            previous_profile: false,
            started_ms: now(at).wall_ms,
        },
        now(at + 1_000),
    );
}

#[test]
fn a_shot_step_becomes_the_desired_profile_with_its_values() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
        &[("s_shot0001", &latte)],
    );
    // Arming applies nothing; the next drive prepares the step.
    assert_eq!(desired(&core).0, "profile:daily");
    let out = core.on_tick(1_000);
    assert_eq!(
        stored(&out),
        vec![StoredBrewSelection {
            active_profile_id: Some("profile:latte".into()),
            active_recipe_id: Some("recipe:t".into()),
        }]
    );
    assert_eq!(
        desired(&core),
        ("profile:latte".into(), step_qc(&latte, 45.0))
    );
    // The stop target is the step's yield.
    assert_eq!(core.target_source().unwrap().1.yield_g, Some(45.0));
    // The upload waits out the settle, then goes once, with the step's
    // values in it.
    assert!(out.events.iter().any(|e| matches!(e, Event::WakeAt { .. })));
    assert_eq!(uploads(&out), 0);
    let out = core.on_tick(2_000);
    assert_eq!(uploads(&out), 1);
    let fingerprint =
        de1_domain::effective_profile_fingerprint(&latte, &step_qc(&latte, 45.0)).unwrap();
    let landed = ack(&mut core, &out, 2_100);
    assert!(landed.contains(&Event::ProfileSyncHolds { fingerprint }));
    // Prepared once: later drives change nothing.
    let out = core.on_tick(3_000);
    assert!(stored(&out).is_empty() && uploads(&out) == 0);
}

#[test]
fn the_shell_re_sending_the_profile_keeps_the_steps_values_under_its_own() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    // The shell writes the selection and re-sends the profile: the same
    // fingerprint, so nothing uploads and the run goes on.
    let out = core.set_desired_profile_settling(
        Some(&latte),
        &CupChanges::default(),
        Duration::from_millis(3_000),
        false,
    );
    assert_eq!(uploads(&out), 0);
    assert_eq!(phase(&core), RunPhase::Armed);
    assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
    // A Quick Controls change is this cup's: it wins over the step's value
    // and keeps the rest.
    let _ = core.set_desired_profile_settling(
        Some(&latte),
        &CupChanges {
            yield_g: Some(50.0),
            ..CupChanges::default()
        },
        Duration::from_millis(4_000),
        false,
    );
    assert_eq!(desired(&core).1, step_qc(&latte, 50.0));
    assert_eq!(phase(&core), RunPhase::Armed);
}

#[test]
fn another_profile_ends_the_run_and_takes_the_steps_values_off() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let out = core.set_desired_profile_settling(
        Some(&daily),
        &CupChanges::default(),
        Duration::from_millis(1_500),
        false,
    );
    assert_eq!(phase(&core), RunPhase::Ended);
    // The user's pick stands, with none of the step's values.
    assert_eq!(
        desired(&core),
        ("profile:daily".into(), CupChanges::default())
    );
    assert!(stored(&out).is_empty());
    // The close is queued for the shell, recorded as Partial.
    let change = core.take_recipe_session_change().expect("the close");
    // Nothing was made: the run-only row is its History row.
    assert!(!change.session_only && change.summary_row.as_ref().unwrap().run_only);
    let closed = change
        .events
        .iter()
        .find_map(|e| match e {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        })
        .expect("closed");
    assert_eq!(closed.record.end_reason.as_deref(), Some("profileChanged"));
    assert_eq!(closed.record.status, de1_domain::RunStatus::Partial);
    // Nothing is prepared again.
    let out = core.on_tick(3_000);
    assert!(stored(&out).is_empty());
    assert_eq!(desired(&core).0, "profile:daily");
}

#[test]
fn a_run_whose_shot_is_its_row_closes_on_it_and_a_lost_shot_is_left_to_the_user() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    for lost in [false, true] {
        let mut core = synced(&daily);
        arm(
            &mut core,
            json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
            &[("s_shot0001", &latte)],
        );
        let _ = core.on_tick(1_000);
        if lost {
            let run = core.user_session.recipe_run.as_mut().unwrap();
            let (claim, _) = run.flow_started_claim(MachineSession::Shot, now(2_000));
            run.flow_lost_claimed(&claim.unwrap(), MachineSession::Shot);
        } else {
            counted(&mut core, 2_000);
        }
        let _ = core.set_desired_profile_settling(
            Some(&daily),
            &CupChanges::default(),
            Duration::from_millis(4_000),
            false,
        );
        assert_eq!(
            desired(&core),
            ("profile:daily".into(), CupChanges::default()),
            "lost {lost}, {:?}",
            phase(&core)
        );
        if lost {
            // Whether the lost shot has a row only the history knows: the
            // run stays for the user to end, and is not prepared again.
            assert_eq!(phase(&core), RunPhase::Running);
            assert!(core.pending_recipe_handoffs.is_empty());
            let out = core.on_tick(5_000);
            assert!(stored(&out).is_empty());
            assert_eq!(desired(&core).0, "profile:daily");
            assert_eq!(phase(&core), RunPhase::Running);
            // Back on the step's profile, its values apply again.
            let _ = core.set_desired_profile_settling(
                Some(&latte),
                &CupChanges::default(),
                Duration::from_millis(6_000),
                false,
            );
            assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
        } else {
            assert_eq!(phase(&core), RunPhase::Ended);
            let change = core.take_recipe_session_change().expect("the close");
            assert!(change.summary_row.is_none(), "the shot is the run's row");
        }
    }
}

/// A pick while one of the run's flows is in flight ends the run only once
/// that flow is over: a shot until it is captured, a pour until it ends.
/// A close the store would refuse is never made: a recipe with a step this
/// build doesn't know has no run-only row, so the run stays for the user.
#[test]
fn a_run_with_no_row_to_close_on_stays() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            {"id": "s_future01", "kind": "futureMachine", "group": "machine"},
            shot("s_shot0001", "profile:latte", 45.0)
        ]),
        &[("s_shot0001", &latte)],
    );
    let out = core.on_tick(1_000);
    assert_eq!(stored(&out).len(), 1);
    let _ = core.set_desired_profile_settling(
        Some(&daily),
        &CupChanges::default(),
        Duration::from_millis(2_000),
        false,
    );
    assert_eq!(phase(&core), RunPhase::Armed);
    assert!(core.pending_recipe_handoffs.is_empty());
    assert_eq!(
        desired(&core),
        ("profile:daily".into(), CupChanges::default())
    );
}

#[test]
fn a_flow_in_flight_holds_the_end_until_it_is_over() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let pick = |core: &mut CremaCore, at: u64| {
        let _ = core.set_desired_profile_settling(
            Some(&daily),
            &CupChanges::default(),
            Duration::from_millis(at),
            false,
        );
    };
    // A shot.
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    core.recipe_shot_claim =
        core.recipe_flow_claim(MachineSession::Shot, Duration::from_millis(2_000));
    pick(&mut core, 3_000);
    let _ = core.on_tick(4_000);
    assert_eq!(phase(&core), RunPhase::Running);
    let claim = core.recipe_shot_claim.take().unwrap();
    let run = core.user_session.recipe_run.as_mut().unwrap();
    let _ = run.flow_ended_claimed(
        &claim,
        &FlowEnd {
            kind: MachineSession::Shot,
            id: "shot:a".into(),
            kept: true,
            ran_s: Some(25.0),
            weighed_g: Some(45.0),
            previous_profile: false,
            started_ms: claim.started_ms(),
        },
        now(5_000),
    );
    let _ = core.on_tick(6_000);
    assert_eq!(phase(&core), RunPhase::Ended);
    // A second shot, while the first one's row already holds its step.
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:latte", 45.0),
            shot("s_shot0002", "profile:latte", 50.0)
        ]),
        &[("s_shot0001", &latte), ("s_shot0002", &latte)],
    );
    let _ = core.on_tick(1_000);
    counted(&mut core, 2_000);
    let _ = core.on_tick(4_000);
    core.recipe_shot_claim =
        core.recipe_flow_claim(MachineSession::Shot, Duration::from_millis(5_000));
    pick(&mut core, 6_000);
    let _ = core.on_tick(7_000);
    assert_eq!(phase(&core), RunPhase::Running);
    assert!(core.pending_recipe_handoffs.is_empty());
    // A pour.
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([water(), shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    core.recipe_water_started(Duration::from_millis(2_000));
    assert!(core.recipe_water_claim.is_some());
    pick(&mut core, 3_000);
    let _ = core.on_tick(4_000);
    assert_eq!(phase(&core), RunPhase::Running);
    let mut out = CoreOutput::default();
    core.recipe_water_completed(
        Duration::from_secs(8),
        Duration::from_millis(5_000),
        &mut out,
    );
    let _ = core.on_tick(6_000);
    assert_eq!(phase(&core), RunPhase::Ended);
}

#[test]
fn a_shot_started_on_another_profile_ends_the_run_before_it_counts() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let started = core.start_shot(&daily, &CupChanges::default(), Duration::from_millis(1_500));
    assert!(started.accepted);
    assert_eq!(phase(&core), RunPhase::Ended);
}

#[test]
fn the_next_shot_step_prepares_its_own_profile() {
    let daily = profile("profile:daily");
    let a = profile("profile:a");
    let b = profile("profile:b");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:a", 45.0),
            shot("s_shot0002", "profile:b", 50.0)
        ]),
        &[("s_shot0001", &a), ("s_shot0002", &b)],
    );
    let out = core.on_tick(1_000);
    assert_eq!(
        stored(&out)[0].active_profile_id.as_deref(),
        Some("profile:a")
    );
    counted(&mut core, 2_000);
    let out = core.on_tick(4_000);
    assert_eq!(
        stored(&out)[0].active_profile_id.as_deref(),
        Some("profile:b")
    );
    assert_eq!(desired(&core), ("profile:b".into(), step_qc(&b, 50.0)));
    // Two steps on one profile: the second step's values replace the first's.
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:a", 45.0),
            shot("s_shot0002", "profile:a", 50.0)
        ]),
        &[("s_shot0001", &a), ("s_shot0002", &a)],
    );
    let _ = core.on_tick(1_000);
    assert_eq!(desired(&core).1, step_qc(&a, 45.0));
    counted(&mut core, 2_000);
    let _ = core.on_tick(4_000);
    assert_eq!(desired(&core).1, step_qc(&a, 50.0));
}

#[test]
fn the_values_stay_after_the_last_shot_and_go_when_the_run_ends() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    counted(&mut core, 2_000);
    // The Water step is next: the shot's profile keeps its values.
    let out = core.on_tick(4_000);
    assert!(stored(&out).is_empty());
    assert_eq!(
        desired(&core),
        ("profile:latte".into(), step_qc(&latte, 45.0))
    );
    // An End: the profile stays, its values come off.
    let at = core.recipe_now(Duration::from_millis(5_000));
    let run_id = core
        .user_session
        .recipe_run
        .as_ref()
        .unwrap()
        .run_id()
        .to_owned();
    let _ = core.user_session.recipe_run.as_mut().unwrap().action(
        &de1_domain::RunAction {
            run_id,
            step_id: None,
            action: de1_domain::RunActionKind::End,
        },
        at,
    );
    let _ = core.on_tick(6_000);
    assert_eq!(
        desired(&core),
        ("profile:latte".into(), CupChanges::default())
    );
    assert_eq!(phase(&core), RunPhase::Ended);
}

#[test]
fn nothing_uploads_when_the_desired_profile_already_matches() {
    let latte = profile("profile:latte");
    let mut core = synced(&latte);
    let out = core.set_desired_profile_settling(
        Some(&latte),
        &step_qc(&latte, 45.0),
        Duration::from_millis(100),
        false,
    );
    let _ = ack(&mut core, &out, 200);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    for t in [1_000, 2_000, 3_000] {
        let out = core.on_tick(t);
        assert!(uploads(&out) == 0 && stored(&out).is_empty(), "at {t}");
    }
    assert_eq!(phase(&core), RunPhase::Armed);
}

#[test]
fn a_step_without_a_frozen_profile_is_not_prepared() {
    let daily = profile("profile:daily");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[],
    );
    let out = core.on_tick(1_000);
    assert!(stored(&out).is_empty());
    assert_eq!(
        desired(&core),
        ("profile:daily".into(), CupChanges::default())
    );
    // Nor does the DE1's profile end it.
    assert_eq!(phase(&core), RunPhase::Armed);
}

#[test]
fn an_arm_refuses_a_profile_for_another_step_or_another_profile() {
    let latte = profile("profile:latte");
    let mut core = synced(&latte);
    let steps = json!([shot("s_shot0001", "profile:latte", 45.0), water()]);
    for (step, p) in [
        ("s_water001", latte.clone()),
        ("s_missing1", latte.clone()),
        ("s_shot0001", profile("profile:other")),
    ] {
        let err = core
            .recipe_attributed_arm_with_profiles(
                doc(steps.clone()),
                RunArm::default(),
                BTreeMap::from([(step.to_owned(), p)]),
                &RecipeFacts::default(),
                &authority(),
                now(100),
            )
            .unwrap_err();
        assert!(err.contains("profile"), "{err}");
    }
    assert!(core.user_session.recipe_run.is_none());
    // Nor does a run in progress give way to a new arm.
    arm(&mut core, steps.clone(), &[("s_shot0001", &latte)]);
    counted(&mut core, 1_000);
    assert_eq!(phase(&core), RunPhase::Running);
    assert!(core.pick_lock().is_none());
    assert!(
        core.recipe_attributed_arm_with_profiles(
            doc(steps),
            RunArm::default(),
            BTreeMap::new(),
            &RecipeFacts::default(),
            &authority(),
            now(3_000),
        )
        .is_err()
    );
}

#[test]
fn a_mirror_prepares_nothing() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    core.read_only = true;
    let out = core.on_tick(1_000);
    assert!(stored(&out).is_empty());
    assert_eq!(desired(&core).0, "profile:daily");
}

/// M10: a resumed run prepares nothing, so it uploads nothing with nobody
/// there; the shell's own re-send then carries the step's values.
#[test]
fn a_resume_uploads_nothing() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let checkpoint = core.recipe_local_checkpoint(now(1_500)).unwrap();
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
    // A new process, connected and in sync with what the DE1 held.
    for shell_first in [false, true] {
        let mut core = CremaCore::new_app_start(1);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
        if shell_first {
            let out = core.set_desired_profile_settling(
                Some(&latte),
                &CupChanges::default(),
                Duration::from_millis(20),
                false,
            );
            let _ = ack(&mut core, &out, 30);
        }
        let change = core
            .recipe_resume_local(&saved, &stamp, now(60_000))
            .unwrap();
        assert!(change.is_some_and(|c| c.session_only));
        for t in [61_000, 62_000, 63_000] {
            let out = core.on_tick(t);
            assert!(uploads(&out) == 0 && stored(&out).is_empty(), "at {t}");
        }
        assert_eq!(phase(&core), RunPhase::Armed);
        if !shell_first {
            // The shell's own send of its stored profile carries the step's
            // values: one upload, the shell's.
            let out = core.set_desired_profile_settling(
                Some(&latte),
                &CupChanges::default(),
                Duration::from_millis(64_000),
                false,
            );
            assert_eq!(uploads(&out), 1);
            assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
        }
    }
    // A resume whose stored profile is another ends the run when the shell
    // sends it, as Decenza deactivates a restored recipe whose profile is
    // not the loaded one.
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(60_000))
        .unwrap();
    let _ = core.set_desired_profile_settling(
        Some(&daily),
        &CupChanges::default(),
        Duration::from_millis(61_000),
        false,
    );
    assert_eq!(phase(&core), RunPhase::Ended);
}

/// M10 and the resume order: the shell sends its profile, then the run
/// resumes. The step's values go back on the desired profile as state (the
/// stop target follows) with nothing uploaded; the user's start uploads
/// them before the shot.
#[test]
fn a_resume_after_the_shells_send_restores_the_steps_values_for_the_next_start() {
    let latte = profile("profile:latte");
    let mut core = synced(&profile("profile:daily"));
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let checkpoint = core.recipe_local_checkpoint(now(1_500)).unwrap();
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

    let mut core = synced(&latte);
    assert_eq!(desired(&core).1, CupChanges::default());
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(60_000))
        .unwrap();
    assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
    assert_eq!(core.target_source().unwrap().1.yield_g, Some(45.0));
    for t in [61_000, 62_000, 70_000] {
        let out = core.on_tick(t);
        assert!(uploads(&out) == 0 && stored(&out).is_empty(), "at {t}");
    }
    assert!(!core.profile_sync_upload_owed());
    // The user starts a shot: the step's values upload before it.
    let started = core.start_shot(
        &latte,
        &CupChanges::default(),
        Duration::from_millis(71_000),
    );
    assert!(started.accepted);
    assert_eq!(uploads(&started.output), 1);
    assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
    assert_eq!(phase(&core), RunPhase::Armed);
}

/// The close a foreign profile makes is one the history store accepts:
/// for a run with nothing made, and for a hand brew with a Shot step, whose
/// row its frozen selections recover.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_history_store_accepts_the_close() {
    use de1_history::store::{
        Applied, CaptureCheckpoint, CaptureRevision, OpenOptions, RecipeCaptureCommit, Role, RowIn,
        Store, Write,
    };

    fn commit(
        change: crate::recipe_session::RecipeSessionChange,
        expected: Option<CaptureRevision>,
        authority: &de1_domain::CaptureAuthority,
    ) -> RecipeCaptureCommit {
        let revision = expected.as_ref().map_or(1, |e| e.revision + 1);
        RecipeCaptureCommit {
            expected,
            checkpoint: CaptureCheckpoint {
                stamp: CaptureRevision {
                    authority: authority.clone(),
                    lineage: "local-test".into(),
                    revision,
                },
                open_run: change.open_run,
                session_json: change.session_json,
            },
            run_id: change.run_id,
            rows: change
                .summary_row
                .into_iter()
                .map(|row| RowIn::new(row.to_json().unwrap()))
                .collect(),
            closed_run_json: change.events.into_iter().find_map(|e| match e {
                RunEvent::Closed(closed) => Some(serde_json::to_string(&closed.record).unwrap()),
                _ => None,
            }),
            replaced_shots: vec![],
            released_shots: change.released_shots,
            brew_debit: change.brew_debit,
            component_debit: None,
            aborted_ground: None,
            prior_abort: None,
            expected_library_effect: None,
            session_only: change.session_only,
        }
    }

    let brew = json!({"method": "pourover", "doseG": 18,
                      "water": {"mode": "grams", "value": 270}});
    for hand_brew in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(
            dir.path().join("history.db"),
            OpenOptions::new(Role::Authority).create(1),
        )
        .unwrap();
        let authority = store.prepare_recipe_capture_authority().unwrap();
        let daily = profile("profile:daily");
        let latte = profile("profile:latte");
        let mut core = synced(&daily);
        core.set_shot_selections(de1_domain::ShotSelections::default());
        let mut recipe = json!({
            "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
            "steps": [shot("s_shot0001", "profile:latte", 45.0)]
        });
        if hand_brew {
            recipe["brew"] = brew.clone();
            recipe["steps"].as_array_mut().unwrap().push(
                json!({"id": "s_pour0001", "kind": "pour",
                             "target": {"mode": "total", "g": 270, "on": "cupScale"},
                             "advance": "manual"}),
            );
        }
        let armed = core
            .recipe_attributed_arm_with_profiles(
                RecipeDoc::from_value(recipe).unwrap(),
                RunArm::default(),
                BTreeMap::from([("s_shot0001".to_owned(), latte.clone())]),
                &RecipeFacts::default(),
                &authority,
                now(100),
            )
            .unwrap();
        let first = commit(armed, None, &authority);
        let applied = store
            .apply("tab", 1, 0, &Write::RecipeCapture(Box::new(first.clone())))
            .unwrap();
        assert!(matches!(applied, Applied::Done(_)), "{applied:?}");
        let _ = core.on_tick(1_000);
        let _ = core.set_desired_profile_settling(
            Some(&daily),
            &CupChanges::default(),
            Duration::from_millis(1_500),
            false,
        );
        assert_eq!(phase(&core), RunPhase::Ended, "hand brew: {hand_brew}");
        let change = core.take_recipe_session_change().expect("the close");
        assert_eq!(change.summary_row.as_ref().unwrap().run_only, !hand_brew);
        let close = commit(change, Some(first.checkpoint.stamp), &authority);
        let applied = store
            .apply("tab", 2, 0, &Write::RecipeCapture(Box::new(close)))
            .unwrap();
        assert!(
            matches!(applied, Applied::Done(_)),
            "hand brew {hand_brew}: {applied:?}"
        );
    }
}
