//! The core-applied Shot prepare (M3) and its resume rule (M10), through
//! the real arm, tick, desired-profile, shot and resume paths.
use std::collections::BTreeMap;
use std::time::Duration;

use de1_domain::recipe_pick::{PickOrigin, PickRequest, PickTarget, PickVerdict, RunEffect};
use de1_domain::{
    BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, DoseSource, FlowEnd,
    MachineSession, RecipeDoc, RecipeFacts, RunAction, RunActionKind, RunArm, RunEvent, RunNow,
    RunPhase, StoredBrewSelection,
};
use de1_history::capture::RecipeCaptureGroupEvidence;
use serde_json::{Value, json};

use super::{ActionOrigin, RecipeActionError};
use crate::profile_sync::DesiredFrom;
use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

const WALL0: u64 = 1_790_000_000_000;

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: WALL0 + ms,
    }
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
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

/// How often `out` has the shell read the next cup again.
fn cup_changes(out: &CoreOutput) -> usize {
    let changed = |e: &&Event| matches!(e, Event::CupChanged);
    out.events.iter().filter(changed).count()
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
                ..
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
            ..
        } = c
        {
            last = core
                .on_notification(Source::De1FrameAck, data, at_ms)
                .events;
        }
    }
    last
}

/// The desired profile's id, and the values it runs that differ from the
/// saved profile of that id (every test profile is `profile(id)`): the
/// recipe step's layer and anything over it, as uploaded.
/// The yield the stop targets resolve to, g.
fn stop_g(core: &CremaCore) -> f32 {
    let (p, qc) = core.target_source().expect("a target source");
    de1_domain::resolved_yield_g(p, qc, None)
}

fn desired(core: &CremaCore) -> (String, CupChanges) {
    let (p, qc) = core
        .profile_sync
        .desired_profile()
        .expect("a desired profile");
    let saved = profile(&p.id);
    let e = de1_domain::effective_crema_profile(p, qc);
    let differs = |a: f32, b: f32| (a != b).then_some(a);
    let changes = CupChanges {
        dose: differs(e.dose, saved.dose),
        yield_g: differs(e.yield_out, saved.yield_out),
        ratio: None,
        brew_temp: differs(
            de1_domain::brew_temp_anchor(&e),
            de1_domain::brew_temp_anchor(&saved),
        ),
        preinf: differs(
            de1_domain::preinfusion_seconds(&e),
            de1_domain::preinfusion_seconds(&saved),
        ),
    };
    (p.id.clone(), changes)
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
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let (claim, _) = run.flow_started(MachineSession::Shot, now(at));
    assert!(claim.is_some());
    let _ = run.flow_ended(
        &FlowEnd {
            kind: MachineSession::Shot,
            id: format!("shot:{at}"),
            kept: true,
            ran_s: Some(25.0),
            weighed_g: Some(45.0),
            finish_measured_c: None,
            steam_ran: None,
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
    assert_eq!(stop_g(&core), 45.0);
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

/// The shell's plain send of `p`, or of none.
fn send(core: &mut CremaCore, p: Option<&CremaProfile>, at: u64) -> CoreOutput {
    core.set_desired_profile_settling(p, &CupChanges::default(), Duration::from_millis(at), false)
}

/// The recipe `recipe:t` still holds its step's `latte` at `yield_g`, and
/// `out` has the shell store that, once.
#[track_caller]
fn assert_kept(core: &CremaCore, out: &CoreOutput, latte: &CremaProfile, yield_g: f32) {
    assert_eq!(desired(core), (latte.id.clone(), step_qc(latte, yield_g)));
    assert_eq!(stop_g(core), yield_g);
    let kept = StoredBrewSelection {
        active_profile_id: Some(latte.id.clone()),
        active_recipe_id: Some("recipe:t".into()),
    };
    assert_eq!(stored(out), [kept]);
}

/// #1396: a send of another profile, or of none, while a step is prepared is
/// an older one of the shell's: the step's body stays, and the shell is told
/// to store it again, each time once. Only the pick itself leaves the run.
#[test]
fn only_a_pick_leaves_the_recipe_never_a_send_of_another_profile() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let steps = json!([shot("s_shot0001", "profile:latte", 41.0)]);
    let mut core = synced(&daily);
    arm(&mut core, steps, &[("s_shot0001", &latte)]);
    while core.take_recipe_session_change().is_some() {}
    // The connect push of the profile before, ahead of any tick: the step is
    // prepared in this very call.
    let out = send(&mut core, Some(&daily), 500);
    assert_kept(&core, &out, &latte, 41.0);
    let _ = ack(&mut core, &out, 600);
    // Its own profile, sent back as stored, says nothing more.
    let out = send(&mut core, Some(&latte), 1_000);
    assert!(stored(&out).is_empty() && uploads(&out) == 0);
    // Again, and none: its profile was deleted.
    for (sent, at) in [(Some(&daily), 2_000), (None, 3_000)] {
        let out = send(&mut core, sent, at);
        assert_kept(&core, &out, &latte, 41.0);
        assert_eq!(uploads(&out), 0, "the DE1 holds it");
        assert!(stored(&core.on_tick(at + 500)).is_empty());
    }
    assert_eq!(phase(&core), RunPhase::Armed);
    assert!(core.take_recipe_session_change().is_none());

    // A person's pick: the run goes, then the send counts.
    quiet_commit(
        &mut core,
        &pick_of(PickTarget::Profile, "profile:daily"),
        4_000,
    );
    let out = send(&mut core, Some(&daily), 4_000);
    assert_eq!(phase(&core), RunPhase::Ended);
    assert_eq!(uploads(&out), 1);
    assert!(stored(&out).is_empty());
    let picked = ("profile:daily".into(), CupChanges::default());
    assert_eq!(desired(&core), picked);
    // Nothing was made: no close, so no History row and no debit. The entry
    // only keeps a relaunch from arming it again (X69).
    assert_left_without_a_trace(&mut core);
    let out = core.on_tick(5_000);
    assert!(stored(&out).is_empty());
    assert_eq!(desired(&core), picked);
}

/// Between steps, in a shot of its own, and once its shots are done.
#[test]
fn a_send_of_another_profile_never_ends_a_started_recipe() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    core.recipe_shot_claim = core.recipe_flow_claim(
        MachineSession::Shot,
        Duration::from_millis(2_000),
        &mut CoreOutput::default(),
    );
    let out = send(&mut core, Some(&daily), 3_000);
    assert_kept(&core, &out, &latte, 45.0);
    core.recipe_shot_claim = None;
    counted(&mut core, 4_000);
    for sent in [Some(&daily), None] {
        let out = send(&mut core, sent, 6_000);
        assert_kept(&core, &out, &latte, 45.0);
        assert_eq!(phase(&core), RunPhase::Running);
    }
}

/// Parked, the recipe holds nothing (a pick leaves it parked): what is sent
/// is the desired profile.
#[test]
fn a_parked_recipe_holds_no_profile() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let run = core.user_session.recipe_run.for_test().as_mut().unwrap();
    let _ = run.de1_slept();
    assert_eq!(phase(&core), RunPhase::Parked);
    let out = send(&mut core, Some(&daily), 2_000);
    assert!(stored(&out).is_empty());
    let _ = core.on_tick(3_000);
    assert_eq!(
        desired(&core),
        ("profile:daily".into(), CupChanges::default())
    );
    assert_eq!(phase(&core), RunPhase::Parked);
}

/// The step exits the core sends mid-shot are the recipe's profile's too,
/// also when the shell activates the one it showed before.
#[test]
fn an_older_activation_keeps_the_recipes_step_exits() {
    let daily = profile("profile:daily");
    let mut latte = profile("profile:latte");
    latte.segments[0].weight = Some(4.0);
    let wire = |p: &CremaProfile| de1_domain::to_wire(p);
    let exits = de1_domain::StepWeightExit::for_profile(&wire(&latte))
        .weights()
        .to_vec();
    assert!(exits.iter().any(Option::is_some));
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    assert_eq!(core.active_step_weights(), exits);
    for sent in [Some(wire(&daily)), None] {
        core.set_active_profile(sent.as_ref());
        assert_eq!(core.active_step_weights(), exits);
    }
    quiet_commit(
        &mut core,
        &pick_of(PickTarget::Profile, "profile:daily"),
        2_000,
    );
    core.set_active_profile(Some(&wire(&daily)));
    assert!(core.active_step_weights().iter().all(Option::is_none));
}

/// Leaving an armed run needs no History row, so a recipe with a step this
/// build doesn't know, which can have none, is left as any other.
#[test]
fn an_armed_run_that_could_have_no_row_is_left_too() {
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
    while core.take_recipe_session_change().is_some() {}
    let out = core.on_tick(1_000);
    assert_eq!(stored(&out).len(), 1);
    quiet_commit(
        &mut core,
        &pick_of(PickTarget::Profile, "profile:daily"),
        2_000,
    );
    let _ = send(&mut core, Some(&daily), 2_000);
    assert_eq!(phase(&core), RunPhase::Ended);
    assert_left_without_a_trace(&mut core);
    assert_eq!(
        desired(&core),
        ("profile:daily".into(), CupChanges::default())
    );
}

/// A start with the profile the shell showed before runs the recipe's shot.
#[test]
fn a_shot_started_on_another_profile_is_the_recipes() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    for prepared in [true, false] {
        let mut core = synced(&daily);
        arm(
            &mut core,
            json!([shot("s_shot0001", "profile:latte", 45.0)]),
            &[("s_shot0001", &latte)],
        );
        if prepared {
            let _ = core.on_tick(1_000);
        }
        let started = core.start_shot(&daily, &CupChanges::default(), Duration::from_millis(1_500));
        assert!(started.accepted);
        assert_kept(&core, &started.output, &latte, 45.0);
        assert_eq!(phase(&core), RunPhase::Armed);
    }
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
    let _ = core
        .user_session
        .recipe_run
        .for_test()
        .as_mut()
        .unwrap()
        .action(
            &de1_domain::RunAction {
                run_id,
                step_id: None,
                action: de1_domain::RunActionKind::End,
            },
            at,
        );
    // The shell reads the next cup again, once.
    assert_eq!(cup_changes(&core.on_tick(6_000)), 1);
    assert_eq!(cup_changes(&core.on_tick(6_100)), 0);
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
    assert!(core.user_session.recipe_run.as_ref().is_none());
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
/// there, the shell's automatic send of the same profile included (Codex
/// #1039 (3)); the user's start uploads the step's values.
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
        // The shell's automatic send of its stored profile at startup or a
        // reconnect is the same fingerprint: still nothing uploads.
        let out = core.set_desired_profile_settling(
            Some(&latte),
            &CupChanges::default(),
            Duration::from_millis(64_000),
            false,
        );
        assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
        for t in [64_000, 65_000, 66_000] {
            let out = core.on_tick(t);
            assert_eq!(uploads(&out), 0, "shell_first {shell_first}, at {t}");
        }
        assert_eq!(uploads(&out), 0, "shell_first {shell_first}");
        // A start is the user there: it uploads the step's values first.
        let out = core.start_shot(
            &latte,
            &CupChanges::default(),
            Duration::from_millis(67_000),
        );
        assert_eq!(uploads(&out.output), 1, "shell_first {shell_first}");
        assert_eq!(desired(&core).1, step_qc(&latte, 45.0));
    }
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
    assert_eq!(stop_g(&core), 45.0);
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

const SAMPLE: [u8; 19] = [
    0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60,
    0x40, 0x03, 0x96,
];

/// A shot through the real telemetry: a start, one sample, the stop.
fn real_shot(core: &mut CremaCore, at: u64) -> CoreOutput {
    let _ = core.on_notification(Source::De1State, &[4, 5], at);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, at + 250);
    core.on_notification(Source::De1State, &[2, 0], at + 12_000)
}

/// The layered body step `step` of a run prepares: `p` with the step's
/// values.
fn layered(p: &CremaProfile, yield_g: f32) -> CremaProfile {
    de1_domain::effective_crema_profile(p, &step_qc(p, yield_g))
}

fn run_id(core: &CremaCore) -> String {
    core.user_session
        .recipe_run
        .as_ref()
        .unwrap()
        .run_id()
        .to_owned()
}

/// Codex #1039 (1): a two-profile recipe completed with a one-off on its
/// second shot re-arms on the first step's profile. The cup's own refresh
/// is no pick, so the new run stays armed, and the only capture is the
/// completed shot's, closing the old run.
#[test]
fn a_completed_two_profile_recipe_re_arms_and_its_capture_goes_first() {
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
    let _ = core.on_tick(1_000);
    let first_run = run_id(&core);
    let _ = real_shot(&mut core, 2_000);
    let _ = core.take_recipe_captured_shot(Default::default());
    while core.take_recipe_session_change().is_some() {}
    let _ = core.on_tick(15_000);
    assert_eq!(desired(&core).0, "profile:b");
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(48.0),
        Duration::from_millis(16_000),
        WALL0 + 16_000,
    );
    assert_eq!(stop_g(&core), 48.0);
    let _ = real_shot(&mut core, 20_000);
    let _ = core.on_tick(33_000);
    let _ = core.on_tick(34_000);
    // The run closed with the shot and re-armed, on profile A's step.
    assert_ne!(run_id(&core), first_run);
    assert_eq!(phase(&core), RunPhase::Armed);
    assert_eq!(desired(&core), ("profile:a".into(), step_qc(&a, 45.0)));
    let capture = core
        .take_recipe_captured_shot(Default::default())
        .expect("the shot's capture");
    assert_eq!(capture.shot.run.as_ref().unwrap().run_id, first_run);
    while let Some(change) = core.take_recipe_session_change() {
        assert!(
            change
                .events
                .iter()
                .all(|e| !matches!(e, RunEvent::Closed(_))),
            "nothing else closes a run"
        );
    }
}

/// Codex #1039 (2): the frozen body is pinned. The shell re-sending the
/// step's profile id with an edited body (a library edit) never replaces
/// it, and uploads nothing.
#[test]
fn an_edited_body_with_the_steps_profile_id_never_replaces_the_frozen_one() {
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
    let fingerprint = core.profile_sync.desired_fingerprint().unwrap().to_owned();
    let mut edited = latte.clone();
    edited.brew_temp += 4.0;
    edited.yield_out = 30.0;
    for from in [
        DesiredFrom::Pick {
            saved: Some(&edited),
        },
        DesiredFrom::Refresh,
    ] {
        let out = core.set_desired_profile_as(
            Some(&edited),
            &CupChanges::default(),
            Duration::from_millis(3_000),
            false,
            from,
        );
        assert_eq!(uploads(&out), 0, "{from:?}");
        let (body, _) = core.profile_sync.desired_profile().unwrap();
        assert_eq!(*body, layered(&latte, 45.0), "{from:?}");
        assert_eq!(
            core.profile_sync.desired_fingerprint(),
            Some(fingerprint.as_str())
        );
    }
    assert_eq!(phase(&core), RunPhase::Armed);
}

/// Codex #1039 (4): a resume after the step's shot is done keeps the
/// layer through the snapshot's owner record, whatever is sent next.
#[test]
fn a_resume_after_the_shot_keeps_its_layer() {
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
    let _ = core.on_tick(4_000);
    let checkpoint = core.recipe_local_checkpoint(now(4_500)).unwrap();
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
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(60_000))
        .unwrap();
    let out = core.set_desired_profile_settling(
        Some(&latte),
        &CupChanges::default(),
        Duration::from_millis(61_000),
        false,
    );
    assert_eq!(uploads(&out), 0);
    assert_eq!(
        desired(&core),
        ("profile:latte".into(), step_qc(&latte, 45.0))
    );
    assert_eq!(stop_g(&core), 45.0);
    // The shot is done: its yield can't change any more (#1494).
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(42.0),
        Duration::from_millis(61_500),
        WALL0 + 61_500,
    );
    assert_eq!(uploads(&core.on_tick(62_500)), 0);
    assert_eq!(stop_g(&core), 45.0);
    let out = send(&mut core, Some(&daily), 63_000);
    assert_eq!(stored(&out).len(), 1);
    assert_eq!(phase(&core), RunPhase::Running);
    assert_eq!(desired(&core).0, "profile:latte");
}

/// A snapshot written before the next Shot step was prepared holds the
/// last step's record. The resume holds the pending step instead, so it
/// prepares nothing and uploads nothing.
#[test]
fn a_resume_holds_the_pending_step_over_a_snapshots_older_record() {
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
    let _ = core.on_tick(1_000);
    counted(&mut core, 2_000);
    let checkpoint = core.recipe_local_checkpoint(now(2_500)).unwrap();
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
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(60_000))
        .unwrap();
    let out = core.set_desired_profile_settling(
        Some(&b),
        &CupChanges::default(),
        Duration::from_millis(61_000),
        false,
    );
    assert_eq!(uploads(&out), 0);
    for t in [62_000, 63_000, 64_000] {
        let out = core.on_tick(t);
        assert!(uploads(&out) == 0 && stored(&out).is_empty(), "at {t}");
    }
    assert_eq!(desired(&core), ("profile:b".into(), step_qc(&b, 50.0)));
}

/// Codex #1039 (5): arming a recipe with no Shot step takes the last
/// recipe's layer off through its record, so a plain shot after it runs
/// the saved profile.
#[test]
fn arming_a_recipe_with_no_shot_takes_the_last_ones_values_off() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 50.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    assert_eq!(stop_g(&core), 50.0);
    arm(&mut core, json!([water()]), &[]);
    assert_eq!(cup_changes(&core.on_tick(2_000)), 1);
    assert_eq!(
        desired(&core),
        ("profile:latte".into(), CupChanges::default())
    );
    assert_eq!(stop_g(&core), 36.0);
    assert!(core.user_session.recipe_prepared.is_none());
}

/// Codex #1039 (6): a one-off is normalised against the step's value, the
/// layer below it: the saved profile's own 36 g over the step's 45 g
/// stays, and the resolved cup shows it.
#[test]
fn a_one_off_back_to_the_saved_value_stays_over_the_step() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    assert_eq!(
        core.resolved_cup(&BrewDefaults::default()).yield_g.value,
        45.0
    );
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(latte.yield_out),
        Duration::from_millis(2_000),
        WALL0 + 2_000,
    );
    assert_eq!(core.user_session.cup.changes.yield_g, Some(36.0));
    assert_eq!(stop_g(&core), 36.0);
    assert_eq!(
        core.resolved_cup(&BrewDefaults::default()).yield_g.value,
        36.0
    );
    // The step's own value is no one-off.
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(45.0),
        Duration::from_millis(3_000),
        WALL0 + 3_000,
    );
    assert_eq!(core.user_session.cup.changes.yield_g, None);
}

/// Codex #1039 (7): a one-off on the first shot is that step's. The next
/// Shot step on the same profile ends it and runs its own value.
#[test]
fn a_one_off_on_one_shot_step_is_not_the_next_ones() {
    let daily = profile("profile:daily");
    let a = profile("profile:a");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:a", 36.0),
            shot("s_shot0002", "profile:a", 50.0)
        ]),
        &[("s_shot0001", &a), ("s_shot0002", &a)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(40.0),
        Duration::from_millis(1_500),
        WALL0 + 1_500,
    );
    assert_eq!(stop_g(&core), 40.0);
    counted(&mut core, 2_000);
    let out = core.on_tick(4_000);
    assert!(
        out.events
            .iter()
            .any(|e| matches!(e, Event::CupEnded { .. }))
    );
    assert!(out.events.iter().any(|e| matches!(e, Event::CupChanged)));
    assert!(core.user_session.cup.changes.is_empty());
    assert_eq!(stop_g(&core), 50.0);
    assert_eq!(desired(&core), ("profile:a".into(), step_qc(&a, 50.0)));
}

/// Codex #1039 (9): the target is one value. A ratio from the shell's
/// Quick Controls over the step's grams replaces it whole.
#[test]
fn a_ratio_over_the_steps_grams_replaces_it() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.set_desired_profile_settling(
        Some(&latte),
        &CupChanges {
            ratio: Some(2.5),
            ..CupChanges::default()
        },
        Duration::from_millis(2_000),
        false,
    );
    // 20 g dose (the step's) × 2.5.
    assert_eq!(stop_g(&core), 50.0);
}

/// A local checkpoint of `core` now, as a resume reads it.
fn saved(
    core: &CremaCore,
    at: u64,
) -> (de1_domain::CaptureCheckpoint, de1_domain::CaptureRevision) {
    let checkpoint = core.recipe_local_checkpoint(now(at)).unwrap();
    let stamp = de1_domain::CaptureRevision {
        authority: authority(),
        lineage: "local-test".into(),
        revision: 1,
    };
    (
        de1_domain::CaptureCheckpoint {
            stamp: stamp.clone(),
            open_run: checkpoint.open_run,
            session_json: checkpoint.session_json,
        },
        stamp,
    )
}

/// A new process, connected.
fn fresh() -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    let _ = core.on_notification(Source::De1State, &[2, 0], 0);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 10);
    core
}

/// Codex #1039b (1), rule A: the next step's layered body is adopted even
/// when its fingerprint matches what is desired (a one-off on shot 1 that
/// equals shot 2's value). A later change goes over shot 2's body, so its
/// yield stays.
#[test]
fn a_matching_fingerprint_still_adopts_the_next_steps_body() {
    let daily = profile("profile:daily");
    let a = profile("profile:a");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:a", 36.0),
            shot("s_shot0002", "profile:a", 50.0)
        ]),
        &[("s_shot0001", &a), ("s_shot0002", &a)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(50.0),
        Duration::from_millis(1_500),
        WALL0 + 1_500,
    );
    let before = core.profile_sync.desired_fingerprint().unwrap().to_owned();
    counted(&mut core, 2_000);
    let _ = core.on_tick(4_000);
    assert_eq!(
        core.profile_sync.desired_fingerprint(),
        Some(before.as_str())
    );
    assert_eq!(
        core.profile_sync.desired_profile().unwrap().0.yield_out,
        50.0
    );
    // A temperature one-off now goes over shot 2's body.
    let _ = core.set_cup_value(
        de1_domain::CupField::BrewTemp,
        Some(de1_domain::brew_temp_anchor(&a) + 4.0),
        Duration::from_millis(5_000),
        WALL0 + 5_000,
    );
    assert_eq!(stop_g(&core), 50.0);
}

/// A step on the profile already desired, with other values, still
/// uploads: the same id is not the same body.
#[test]
fn a_step_on_the_desired_profile_with_its_own_values_uploads() {
    let latte = profile("profile:latte");
    let mut core = synced(&latte);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let out = core.on_tick(1_000);
    assert_eq!(stored(&out).len(), 1);
    let out = core.on_tick(2_000);
    assert_eq!(uploads(&out), 1);
    assert_eq!(
        desired(&core),
        ("profile:latte".into(), step_qc(&latte, 45.0))
    );
}

/// A relaunch whose shell still has the profile from before the recipe: the
/// recipe goes on with its own, whichever comes first, and uploads nothing
/// with nobody there (M10).
#[test]
fn a_resume_onto_another_profile_goes_on_with_the_recipes_in_either_order() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let (checkpoint, stamp) = saved(&core, 1_500);
    for shell_first in [true, false] {
        let mut core = fresh();
        if shell_first {
            let _ = send(&mut core, Some(&daily), 20);
        }
        let _ = core
            .recipe_resume_local(&checkpoint, &stamp, now(60_000))
            .unwrap();
        let out = if shell_first {
            core.on_tick(60_500)
        } else {
            send(&mut core, Some(&daily), 60_500)
        };
        assert_kept(&core, &out, &latte, 45.0);
        assert_eq!(uploads(&out), 0, "shell first {shell_first}");
        let out = core.on_tick(62_000);
        assert!(stored(&out).is_empty() && uploads(&out) == 0);
        assert_eq!(phase(&core), RunPhase::Armed);
    }
}

/// Codex #1039b (3), rule B: the start checks read the shot's effective
/// profile. A recipe's 45 g on a profile with no weight target warns with
/// no scale, and Require Scale refuses it.
#[test]
fn a_recipes_weight_target_is_what_the_start_checks() {
    let daily = profile("profile:daily");
    let mut latte = profile("profile:latte");
    latte.yield_out = 0.0;
    for require in [false, true] {
        let mut core = synced(&daily);
        core.set_start_settings(false, require, false);
        arm(
            &mut core,
            json!([shot("s_shot0001", "profile:latte", 45.0)]),
            &[("s_shot0001", &latte)],
        );
        let started = core.start_shot(&latte, &CupChanges::default(), Duration::from_millis(1_000));
        if require {
            assert!(!started.accepted);
            assert_eq!(started.refusal, Some(crate::StartRefusal::ScaleRequired));
        } else {
            assert!(started.accepted);
            assert!(
                started
                    .output
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::StartNotice { .. })),
                "the missing-scale warning"
            );
        }
    }
}

/// What leaving an armed run queues is an entry the history store accepts:
/// for a run with nothing made, and for a hand brew with a Shot step, whose
/// row its frozen selections recover.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_history_store_accepts_leaving_an_armed_run() {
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
            run_only_if_no_rows: change.run_only_if_no_rows,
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
        quiet_commit(
            &mut core,
            &pick_of(PickTarget::Profile, "profile:daily"),
            1_500,
        );
        assert_eq!(phase(&core), RunPhase::Ended, "hand brew: {hand_brew}");
        let change = core.take_recipe_session_change().expect("the entry");
        assert!(change.session_only && change.summary_row.is_none());
        let close = commit(change, Some(first.checkpoint.stamp), &authority);
        let applied = store
            .apply("tab", 2, 0, &Write::RecipeCapture(Box::new(close)))
            .unwrap();
        assert!(
            matches!(applied, Applied::Done(_)),
            "hand brew {hand_brew}: {applied:?}"
        );
        let rows: i64 = store
            .raw()
            .query_row("SELECT COUNT(*) FROM shot", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "nothing was made");
        // A relaunch finds the run ended, not armed.
        let checkpoint = store.recipe_capture_checkpoint().unwrap().unwrap();
        let mut core = CremaCore::new_app_start(1);
        let _ = core
            .recipe_resume_local(&checkpoint, &checkpoint.stamp, now(9_000))
            .unwrap();
        assert!(
            core.user_session
                .recipe_run
                .as_ref()
                .is_none_or(|run| run.phase() == RunPhase::Ended)
        );
    }
}

fn weigh(core: &mut CremaCore, g: f32, at: u64) {
    let _ = core.set_cup_dose_reading(g, Duration::from_millis(at), WALL0 + at);
}

/// The dose the desired profile runs with.
fn dose(core: &CremaCore) -> f32 {
    let (p, qc) = core.profile_sync.desired_profile().unwrap();
    de1_domain::effective_crema_profile(p, qc).dose
}

/// The last shot's capture, with everything queued after it taken.
fn take_shot(core: &mut CremaCore) -> super::RecipeCapturedShot {
    let row = core
        .take_recipe_captured_shot(Default::default())
        .expect("a capture");
    while core.take_recipe_session_change().is_some() {}
    row
}

/// Where the completed shot's dose came from, with its capture taken.
fn dose_source(core: &mut CremaCore) -> Option<DoseSource> {
    let source = core.completed_dose_source();
    let _ = take_shot(core);
    source
}

fn two_shots() -> CremaCore {
    let a = profile("profile:a");
    let mut core = synced(&profile("profile:daily"));
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:a", 45.0),
            shot("s_shot0002", "profile:a", 50.0)
        ]),
        &[("s_shot0001", &a), ("s_shot0002", &a)],
    );
    let _ = core.on_tick(1_000);
    core
}

/// #861: one weigh is one shot's. The next Shot step runs its own dose.
#[test]
fn a_weigh_is_the_first_shot_steps_and_the_next_runs_its_own_dose() {
    let mut core = two_shots();
    weigh(&mut core, 18.4, 1_500);
    assert_eq!(dose(&core), 18.4);
    let _ = real_shot(&mut core, 2_000);
    assert_eq!(dose_source(&mut core), Some(DoseSource::Scale));
    let _ = core.on_tick(15_000);
    assert_eq!(desired(&core).1.yield_g, Some(50.0), "the second step");
    assert_eq!(dose(&core), 20.0);
    let _ = real_shot(&mut core, 20_000);
    assert_ne!(dose_source(&mut core), Some(DoseSource::Scale));
}

#[test]
fn a_weigh_between_or_during_the_shots_is_the_next_steps() {
    for at in [8_000, 16_000] {
        let mut core = two_shots();
        weigh(&mut core, 18.4, 1_500);
        if at == 8_000 {
            // Held until the first shot completes.
            let _ = core.on_notification(Source::De1State, &[4, 5], 2_000);
            let _ = core.set_cup_held_reading(19.1, Duration::from_millis(at), WALL0 + at);
        }
        let _ = real_shot(&mut core, 2_000);
        assert_eq!(dose_source(&mut core), Some(DoseSource::Scale));
        let _ = core.on_tick(15_000);
        if at == 16_000 {
            weigh(&mut core, 19.1, at);
        }
        assert_eq!(dose(&core), 19.1, "weighed at {at}");
        let _ = real_shot(&mut core, 20_000);
        assert_eq!(dose_source(&mut core), Some(DoseSource::Scale));
        // The run's end leaves the next cup with no weigh.
        let _ = core.on_tick(34_000);
        assert!(core.user_session.cup.dose_reading.unwrap().spent);
        assert_eq!(dose(&core), 20.0);
    }
}

#[test]
fn a_discarded_shot_keeps_the_weigh_until_undo_keeps_the_shot() {
    let mut core = two_shots();
    weigh(&mut core, 18.4, 1_500);
    let _ = core.on_notification(Source::De1State, &[4, 5], 2_000);
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 2_250);
    let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
    let mut discard = take_shot(&mut core);
    assert_eq!(
        discard.disposition,
        de1_domain::ShotDisposition::DiscardAborted
    );
    assert_eq!(dose(&core), 18.4, "the beans are still this shot's");
    discard.plan_aborted_ground(None, Some(18.4)).unwrap();
    let _ = core.recipe_shot_kept(&mut discard, 5_000).unwrap();
    let _ = core.on_tick(6_000);
    assert_eq!(dose(&core), 20.0);
}

/// A hand brew, then a shot: the brew's beans aren't the shot's.
#[test]
fn a_shot_after_a_hand_brew_runs_its_own_dose() {
    let a = profile("profile:a");
    let mut core = synced(&profile("profile:daily"));
    core.set_shot_selections(de1_domain::ShotSelections::default());
    let recipe = RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "brew": {"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 16}},
        "steps": [
            {"id": "s_pour0001", "kind": "pour", "advance": "manual",
             "target": {"mode": "total", "g": 240, "on": "cupScale"}},
            shot("s_shot0001", "profile:a", 45.0)
        ]
    }))
    .unwrap();
    core.recipe_attributed_arm_with_profiles(
        recipe,
        RunArm::default(),
        BTreeMap::from([("s_shot0001".to_owned(), a)]),
        &RecipeFacts::default(),
        &authority(),
        now(100),
    )
    .unwrap();
    weigh(&mut core, 16.5, 500);
    let _ = core.on_tick(1_000);
    let action = de1_domain::RunAction {
        run_id: run_id(&core),
        step_id: None,
        action: de1_domain::RunActionKind::Start,
    };
    let _ = core
        .recipe_live_hand_input(super::RecipeHandInput::Action(action), now(2_000), None)
        .unwrap();
    let brew = core.recipe_run_view().unwrap().brew.unwrap();
    assert_eq!((brew.dose_g, brew.water_g), (16.5, 264.0));
    assert_eq!(dose(&core), 20.0);
}

/// The run just left is one session entry, with nothing for History.
fn assert_left_without_a_trace(core: &mut CremaCore) {
    let change = core.take_recipe_session_change().expect("the entry");
    assert!(change.session_only && change.open_run.is_none() && change.events.is_empty());
    assert!(change.summary_row.is_none() && change.brew_debit.is_none());
    assert!(core.take_recipe_session_change().is_none());
}

fn pick_of(target: PickTarget, id: &str) -> PickRequest {
    PickRequest {
        target,
        id: id.into(),
        origin: PickOrigin::Picker,
        bag_changes_profile: None,
    }
}

fn quiet_commit(core: &mut CremaCore, request: &PickRequest, at: u64) {
    let (verdict, out) = core.commit_pick(request, now(at)).unwrap();
    assert!(
        matches!(
            verdict,
            PickVerdict::Allowed {
                run_effect: RunEffect::Ended { partial: false },
                offer_undo: true
            }
        ),
        "{verdict:?}"
    );
    assert!(out.commands.is_empty(), "a pick writes nothing: {out:?}");
}

/// #1286: the pick of another recipe, of the step's own profile, or of any
/// profile over a recipe with no Shot, leaves the armed run. No later shot
/// or pour counts for it, and the DE1 goes back to the saved profile.
#[test]
fn a_pick_over_an_armed_run_leaves_it_with_no_row() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    for (with_shot, request) in [
        (true, pick_of(PickTarget::Recipe, "recipe:other")),
        (true, pick_of(PickTarget::Profile, "profile:latte")),
        (true, pick_of(PickTarget::LibraryLoad, "profile:latte")),
        (false, pick_of(PickTarget::Recipe, "recipe:other")),
        (false, pick_of(PickTarget::Profile, "profile:daily")),
    ] {
        let mut core = synced(&daily);
        if with_shot {
            arm(
                &mut core,
                json!([shot("s_shot0001", "profile:latte", 45.0)]),
                &[("s_shot0001", &latte)],
            );
        } else {
            arm(&mut core, json!([water()]), &[]);
        }
        let _ = core.on_tick(1_000);
        while core.take_recipe_session_change().is_some() {}
        quiet_commit(&mut core, &request, 2_000);
        assert_eq!(phase(&core), RunPhase::Ended, "{request:?}");
        assert_eq!(desired(&core).1, CupChanges::default(), "{request:?}");
        assert_left_without_a_trace(&mut core);
        for kind in [MachineSession::Shot, MachineSession::Water] {
            assert!(
                core.recipe_flow_claim(kind, core.clock, &mut CoreOutput::default())
                    .is_none()
            );
        }
        let _ = core.on_tick(3_000);
        assert_eq!(phase(&core), RunPhase::Ended);
        // Its own recipe can be armed again.
        arm(&mut core, json!([water()]), &[]);
        assert_eq!(phase(&core), RunPhase::Armed);
    }
}

/// Picking the armed recipe itself leaves it armed; so does a bag.
#[test]
fn a_pick_that_keeps_the_run_changes_nothing() {
    let daily = profile("profile:daily");
    let mut core = synced(&daily);
    arm(&mut core, json!([water()]), &[]);
    while core.take_recipe_session_change().is_some() {}
    for request in [
        pick_of(PickTarget::Recipe, "recipe:t"),
        pick_of(PickTarget::Bag, "bag:other"),
        pick_of(PickTarget::Grinder, "grinder:other"),
    ] {
        let (verdict, _) = core.commit_pick(&request, now(2_000)).unwrap();
        assert!(matches!(verdict, PickVerdict::Allowed { .. }));
        assert_eq!(phase(&core), RunPhase::Armed, "{request:?}");
        assert!(core.take_recipe_session_change().is_none());
    }
}

/// This cup's one-offs were the armed step's: they end with it (§2.14).
#[test]
fn leaving_an_armed_shot_ends_its_one_offs() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.adjust_cup(
        &CupChanges {
            yield_g: Some(50.0),
            ..CupChanges::default()
        },
        Duration::from_millis(1_500),
        now(1_500).wall_ms,
    );
    assert_eq!(stop_g(&core), 50.0);
    let (_, out) = core
        .commit_pick(&pick_of(PickTarget::Profile, "profile:latte"), now(2_000))
        .unwrap();
    let ended = |out: &CoreOutput| {
        let end = |e: &Event| matches!(e, Event::CupEnded { .. });
        out.events.iter().any(end)
    };
    assert!(!ended(&out), "the shell's pick ends them");
    let on_profile = ("profile:latte".into(), CupChanges::default());
    assert_eq!(desired(&core), on_profile);
    let out = core.set_picked_recipe_json(None, None, 2_100).unwrap();
    assert!(ended(&out));
    assert_eq!(uploads(&out), 0);
    assert_eq!(desired(&core), on_profile);
}

/// A profile edited while its recipe was armed: whichever way the recipe is
/// left, the saved edit is what comes back, never the body frozen at arm.
#[test]
fn leaving_a_recipe_keeps_an_edit_of_its_profile() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut edited = latte.clone();
    edited.yield_out = 30.0;
    for by_pick in [true, false] {
        let mut core = synced(&daily);
        arm(
            &mut core,
            json!([shot("s_shot0001", "profile:latte", 45.0)]),
            &[("s_shot0001", &latte)],
        );
        let _ = core.on_tick(1_000);
        let _ = core.set_desired_profile(
            Some(&edited),
            &CupChanges::default(),
            Duration::from_millis(1_500),
        );
        assert_eq!(stop_g(&core), 45.0, "the armed step keeps its own");
        if by_pick {
            quiet_commit(
                &mut core,
                &pick_of(PickTarget::Recipe, "recipe:other"),
                2_000,
            );
        } else {
            // A phone arms another recipe over it.
            arm(&mut core, json!([water()]), &[]);
        }
        let (body, _) = core.profile_sync.desired_profile().unwrap();
        assert_eq!(*body, edited, "by_pick {by_pick}");
    }
}

/// The runner's own `action`, on the current step.
fn runner(
    core: &mut CremaCore,
    kind: RunActionKind,
    step: Option<&str>,
    at: u64,
) -> Result<super::RecipeHandChange, RecipeActionError> {
    let run_id = run_id(core);
    let evidence = RecipeCaptureGroupEvidence {
        stamp: de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "local-test".into(),
            revision: 1,
        },
        run_id: run_id.clone(),
        has_linked_rows: false,
    };
    let action = RunAction {
        run_id,
        step_id: step.map(str::to_owned),
        action: kind,
    };
    let evidence = (kind == RunActionKind::End).then_some(&evidence);
    core.recipe_action(action, &ActionOrigin::LocalTap, now(at), None, evidence)
}

/// Every way a body enters while a step is prepared: only one the shell sent
/// as the saved profile comes back when the recipe is left, never the step's
/// layered body the core starts or refreshes from its own state.
#[test]
fn a_started_recipe_gives_the_saved_profile_back() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Edit {
        None,
        BeforeStart,
        DuringShot,
        /// The shell's own Start carries the library's body.
        WithStart,
        /// Update profile from this cup, whose body comes with it.
        CupSaved,
        /// The cup was saved without a body: the core reads its own.
        CupSavedBare,
    }
    let daily = profile("profile:daily");
    let mut latte = profile("profile:latte");
    latte.yield_out = 30.0;
    let mut edited = latte.clone();
    edited.yield_out = 33.0;
    let none = CupChanges::default();
    for edit in [
        Edit::None,
        Edit::BeforeStart,
        Edit::DuringShot,
        Edit::WithStart,
        Edit::CupSaved,
        Edit::CupSavedBare,
    ] {
        let mut core = synced(&daily);
        arm(
            &mut core,
            json!([shot("s_shot0001", "profile:latte", 45.0), water()]),
            &[("s_shot0001", &latte)],
        );
        let _ = core.on_tick(1_000);
        match edit {
            Edit::BeforeStart => {
                let _ = core.set_desired_profile(Some(&edited), &none, ms(1_100));
            }
            Edit::CupSaved => {
                let _ = core.cup_saved(Some(&edited), ms(1_100));
            }
            Edit::CupSavedBare => {
                let _ = core.cup_saved(None, ms(1_100));
            }
            _ => {}
        }
        let out = if edit == Edit::WithStart {
            let started = core.start_shot(&edited, &none, ms(1_200));
            assert!(started.accepted, "{:?}", started.message);
            started.output
        } else {
            let change = runner(
                &mut core,
                RunActionKind::StartMachine,
                Some("s_shot0001"),
                1_200,
            );
            let Ok(super::RecipeHandChange::Machine(out)) = change else {
                panic!("{edit:?}: not started");
            };
            out
        };
        assert!(core.shot_starting());
        assert_eq!(stop_g(&core), 45.0, "{edit:?}: the shot runs the step's");
        let _ = ack(&mut core, &out, 1_300);
        let _ = core.on_notification(Source::De1State, &[4, 5], 2_000);
        if edit == Edit::DuringShot {
            let _ = core.set_desired_profile(Some(&edited), &none, ms(2_100));
        }
        let _ = real_shot(&mut core, 2_200);
        let _ = core.on_tick(30_000);
        let shot = core
            .take_recipe_captured_shot(Default::default())
            .expect("the shot counted");
        drop(shot);
        core.pending_recipe_handoffs.clear();
        assert_eq!(stop_g(&core), 45.0, "{edit:?}: until the run ends");
        runner(&mut core, RunActionKind::End, None, 31_000).expect("ended");
        let _ = core.on_tick(32_000);
        assert_eq!(phase(&core), RunPhase::Ended);
        let (body, _) = core.profile_sync.desired_profile().unwrap();
        let saved = match edit {
            Edit::None | Edit::CupSavedBare => &latte,
            _ => &edited,
        };
        assert_eq!(body, saved, "{edit:?}");
    }
}

/// The run's view says what runs on the DE1, not whether a pick is allowed:
/// while a start waits for the group head, Pause still goes.
#[test]
fn a_start_still_waiting_is_no_flow() {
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
    let _ = core.on_tick(4_000);
    let flowing = |core: &CremaCore| core.recipe_run_view().unwrap().flow_running;
    let _ = core.request_machine_state(de1_protocol::MachineState::HotWater);
    assert!(matches!(
        core.pick(&pick_of(PickTarget::Profile, "x")),
        PickVerdict::Refused { .. }
    ));
    assert!(!flowing(&core));
    runner(&mut core, RunActionKind::Pause, None, 4_100).expect("paused");
    core.pending_recipe_handoffs.clear();
    runner(&mut core, RunActionKind::Resume, None, 4_200).expect("resumed");
    core.pending_recipe_handoffs.clear();
    let _ = core.on_notification(Source::De1State, &[6, 5], 4_300);
    assert!(flowing(&core));
    assert!(runner(&mut core, RunActionKind::Pause, None, 4_400).is_err());
    let _ = core.on_notification(Source::De1State, &[2, 0], 9_000);
    let _ = core.on_tick(12_000);
    assert!(!flowing(&core));
}

/// An edit sent for one step's profile never comes back in a later step
/// after another profile ran between: the shell sent nothing for it then.
#[test]
fn an_edit_kept_for_one_profile_goes_when_another_is_prepared() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:latte", 45.0),
            shot("s_shot0002", "profile:daily", 30.0)
        ]),
        &[("s_shot0001", &latte), ("s_shot0002", &daily)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.set_desired_profile(
        Some(&latte),
        &CupChanges::default(),
        Duration::from_millis(1_500),
    );
    assert!(core.user_session.recipe_sent_profile.is_some());
    counted(&mut core, 2_000);
    let _ = core.on_tick(4_000);
    assert_eq!(desired(&core).0, "profile:daily");
    assert!(core.user_session.recipe_sent_profile.is_none());
}

/// A pick is refused from the tap on a machine Start until the flow begins,
/// with what is starting; the start goes on.
#[test]
fn a_start_on_its_way_refuses_every_pick() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([shot("s_shot0001", "profile:latte", 45.0)]),
        &[("s_shot0001", &latte)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.start_shot(&latte, &CupChanges::default(), Duration::from_millis(1_100));
    assert!(core.start_under_way() && core.pick_lock().is_none());
    while core.take_recipe_session_change().is_some() {}
    for target in [PickTarget::Recipe, PickTarget::Profile, PickTarget::Bag] {
        let (verdict, out) = core.commit_pick(&pick_of(target, "x"), now(1_200)).unwrap();
        assert!(
            matches!(&verdict, PickVerdict::Refused { message, .. }
                if message == "Finish the current shot first"),
            "{verdict:?}"
        );
        assert!(out.commands.is_empty() && out.events.is_empty());
    }
    assert!(core.start_under_way() && phase(&core) == RunPhase::Armed);
    assert!(core.take_recipe_session_change().is_none());
    // Steam asked for, not begun: its own words.
    let mut core = synced(&daily);
    let _ = core.request_machine_state(de1_protocol::MachineState::Steam);
    let verdict = core.pick(&pick_of(PickTarget::Profile, "x"));
    assert!(
        matches!(&verdict, PickVerdict::Refused { message, .. }
            if message == "Finish steaming first"),
        "{verdict:?}"
    );
    // A wake or a sleep makes nothing.
    let mut core = synced(&daily);
    let _ = core.request_machine_state(de1_protocol::MachineState::Sleep);
    assert!(matches!(
        core.pick(&pick_of(PickTarget::Profile, "x")),
        PickVerdict::Allowed { .. }
    ));
}

/// Without the write-behind route a pick can't end a started run: it says so
/// and changes nothing.
#[test]
fn a_started_run_needs_the_write_behind_route() {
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
    while core.take_recipe_session_change().is_some() {}
    let before = core.user_session.recipe_run.as_ref().unwrap().clone();
    assert!(
        core.commit_pick(&pick_of(PickTarget::Profile, "profile:daily"), now(4_000))
            .is_err()
    );
    let after = core.user_session.recipe_run.as_ref().unwrap();
    assert_eq!(after.run_id(), before.run_id());
    assert_eq!(after.phase(), before.phase());
    assert!(core.take_recipe_session_change().is_none());
}

/// After a relaunch the restored profile uploads nothing by itself (M10). A
/// pick is somebody there: the profile Brew shows already, picked, goes to
/// the DE1, whatever another app put on it meanwhile.
#[test]
fn a_pick_after_a_relaunch_uploads_the_profile_already_shown() {
    let latte = profile("profile:latte");
    let mut old = synced(&latte);
    let plain = json!({"id": "s_shot0001", "kind": "shot",
        "profile": {"type": "profile", "id": "profile:latte", "name": "Latte"}});
    arm(&mut old, json!([plain]), &[("s_shot0001", &latte)]);
    let _ = old.on_tick(1_000);
    let checkpoint = old.recipe_local_checkpoint(now(1_500)).unwrap();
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
    let mut core = CremaCore::new_app_start(1);
    let send = |core: &mut CremaCore, at| {
        core.set_desired_profile(
            Some(&latte),
            &CupChanges::default(),
            Duration::from_millis(at),
        )
    };
    let _ = send(&mut core, 10);
    let _ = core
        .recipe_resume_local(&saved, &stamp, now(60_000))
        .unwrap();
    let _ = core.on_notification(Source::De1State, &[2, 0], 60_100);
    let _ = core.connect_sweep(&ConnectSweepSettings::default(), 60_200);
    let mut sent = uploads(&send(&mut core, 60_300));
    sent += uploads(&core.on_tick(62_000));
    assert_eq!(sent, 0, "nobody is there");
    quiet_commit(
        &mut core,
        &pick_of(PickTarget::Profile, "profile:latte"),
        63_000,
    );
    let mut sent = uploads(&send(&mut core, 63_000));
    sent += uploads(&core.on_tick(64_000));
    assert_eq!(sent, 1);
}

/// A bag linked to another profile, picked while a recipe is armed (#1307).
#[test]
fn a_bag_pick_loads_its_linked_profile_only_when_no_armed_step_names_its_own() {
    let latte = profile("profile:latte");
    let pick = |core: &CremaCore| -> Value {
        let mut bag: Value = serde_json::from_str(
            &de1_domain::blank_bean_json(r#"{"id":"bean:new","nowMs":1}"#).unwrap(),
        )
        .unwrap();
        bag["name"] = json!("Example bag");
        bag["linkedProfileId"] = json!("profile:daily");
        bag["grinds"] = json!([{"grinderId": "grinder:a", "grinderName": "Example grinder", "grind": "14", "starred": true}]);
        let input = json!({
            "bag": bag,
            "activeBeanId": "bean:old", "activeProfileId": "profile:latte",
            "linkedProfileName": "Daily", "grinders": [{"id": "grinder:a", "name": "Example grinder"}],
        });
        serde_json::from_str(&core.resolve_bag_selection_json(&input.to_string()).unwrap()).unwrap()
    };
    let loads = |out: &Value| out["change"]["profileId"]["value"] == "profile:daily";
    let own = json!([shot("s_shot0001", "profile:latte", 45.0)]);
    let armed = |steps: &Value, profiles: &[(&str, &CremaProfile)]| {
        let mut core = synced(&latte);
        arm(&mut core, steps.clone(), profiles);
        let _ = core.on_tick(1_000);
        core
    };

    // It names its own: the grinder and grind apply, the profile stays.
    let core = armed(&own, &[("s_shot0001", &latte)]);
    let out = pick(&core);
    assert!(!loads(&out), "{out}");
    assert_eq!(out["message"], "Example bag: Example grinder at 14");
    assert_eq!(
        out["notices"],
        json!([{"kind": "profileNotLoaded",
                "text": "Recipe keeps its profile \u{2014} \u{201c}Daily\u{201d} not loaded"}])
    );
    assert_eq!(phase(&core), RunPhase::Armed);

    // Between steps, and once its shots are done: the recipe goes on.
    let hand = |id: &str| json!({"id": id, "kind": "instruction", "body": "Example"});
    let steps = json!([
        hand("s_cup00001"),
        shot("s_shot0001", "profile:latte", 45.0),
        hand("s_serve001")
    ]);
    let mut core = armed(&steps, &[("s_shot0001", &latte)]);
    runner(&mut core, RunActionKind::Start, None, 2_000).expect("started");
    runner(&mut core, RunActionKind::Next, Some("s_cup00001"), 2_100).expect("next");
    assert!(!loads(&pick(&core)));
    counted(&mut core, 3_000);
    let _ = core.on_tick(5_000);
    assert_eq!(phase(&core), RunPhase::Running);
    assert!(!loads(&pick(&core)));

    // A recipe with no Shot step, or one on the bean's profile, holds none.
    assert!(loads(&pick(&armed(&json!([water()]), &[]))));
    let mut bean = own.clone();
    bean[0]["profile"] =
        json!({"type": "beanProfile", "fallbackId": "profile:latte", "fallbackName": "Latte"});
    assert!(loads(&pick(&armed(&bean, &[("s_shot0001", &latte)]))));

    // No run, or one that was left.
    assert!(loads(&pick(&synced(&latte))));
    let mut left = armed(&own, &[("s_shot0001", &latte)]);
    let request = PickRequest {
        target: PickTarget::Profile,
        id: "profile:latte".into(),
        origin: PickOrigin::Picker,
        bag_changes_profile: None,
    };
    left.commit_pick(&request, now(2_000)).unwrap();
    assert!(loads(&pick(&left)));
}

/// A 1:2 shot of an 18 g profile and hot water × 2, with a 25 g pour-over
/// before them (`Some(true)`), after them or none, armed with 28 g weighed.
fn brew_and_shot(shot_dose: Option<f32>, brew: Option<bool>) -> CremaCore {
    brew_and_shot_after(&[], shot_dose, brew)
}

/// [`brew_and_shot`] with `first`'s steps before it.
fn brew_and_shot_after(first: &[Value], shot_dose: Option<f32>, brew: Option<bool>) -> CremaCore {
    let shot = ratio_shot("s_shot0001", "profile:a", shot_dose);
    let steps = match brew {
        Some(true) => vec![pour_over(), shot, times_two()],
        Some(false) => vec![shot, times_two(), pour_over()],
        None => vec![shot, times_two()],
    };
    cup_of(
        json!([first, &steps[..]].concat()),
        brew.is_some(),
        &[("s_shot0001", &dosed("profile:a", 18.0))],
        28.0,
    )
}

fn dosed(id: &str, dose_g: f32) -> CremaProfile {
    CremaProfile {
        dose: dose_g,
        ..profile(id)
    }
}

/// A 1:2 shot.
fn ratio_shot(step_id: &str, profile_id: &str, dose_g: Option<f32>) -> Value {
    json!({"id": step_id, "kind": "shot", "doseG": dose_g,
           "profile": {"type": "profile", "id": profile_id, "name": profile_id},
           "yieldTarget": {"mode": "ratio", "value": 2}})
}

fn pour_over() -> Value {
    json!({"id": "s_pour0001", "kind": "pour", "advance": "manual",
           "target": {"mode": "total", "g": 400, "on": "cupScale"}})
}

/// Hot water × 2 the shot.
fn times_two() -> Value {
    json!({"id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": 2}})
}

/// `steps`, with a 25 g hand brew or none, armed with `weighed` g weighed.
fn cup_of(steps: Value, brew: bool, profiles: &[(&str, &CremaProfile)], weighed: f32) -> CremaCore {
    let mut core = synced(&profile("profile:daily"));
    core.set_shot_selections(de1_domain::ShotSelections::default());
    let mut doc = json!({"v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
                         "steps": steps});
    if brew {
        doc["brew"] = json!({"method": "pourover", "doseG": 25,
                             "water": {"mode": "ratio", "value": 16}});
    }
    core.recipe_attributed_arm_with_profiles(
        RecipeDoc::from_value(doc).unwrap(),
        RunArm::default(),
        profiles
            .iter()
            .map(|(id, p)| ((*id).to_owned(), (*p).clone()))
            .collect(),
        &RecipeFacts::default(),
        &authority(),
        now(100),
    )
    .unwrap();
    let _ = core.on_tick(400);
    weigh(&mut core, weighed, 500);
    let _ = core.on_tick(1_000);
    core
}

/// What the runner shows for the shot and its hot water, and the grams the
/// DE1 is given for that water.
fn shown(core: &CremaCore) -> (String, String, Option<f32>) {
    let view = core.recipe_run_view().unwrap();
    let words = |id: &str| {
        let step = view.steps.iter().find(|s| s.id == id).unwrap();
        step.primary.clone().unwrap_or_default()
    };
    let run = core.user_session.recipe_run.as_ref().unwrap();
    let water = run.pending_water(|| core.recipe_shot_previews());
    (
        words("s_shot0001"),
        words("s_water001"),
        water.and_then(|w| w.water_g),
    )
}

fn hand(core: &mut CremaCore, action: RunActionKind, at: u64) {
    let view = core.recipe_run_view().unwrap();
    let action = RunAction {
        run_id: run_id(core),
        step_id: view.current.filter(|_| action != RunActionKind::Start),
        action,
    };
    let _ = core
        .recipe_action(action, &ActionOrigin::LocalTap, now(at), None, None)
        .unwrap();
    let _ = core.on_tick(at + 1_000);
}

/// A hand brew's weigh is the brew's alone: the shot after it, and the hot
/// water × that shot, follow the shot's own dose, before the brew, during it
/// and after a shot no scale weighed. A weighed one gives its grams.
#[test]
fn a_shot_after_a_hand_brew_never_gets_its_dose() {
    for (shot_dose, target, water) in [(None, 36.0, 72.0), (Some(17.0), 34.0, 68.0)] {
        let mut core = brew_and_shot(shot_dose, Some(true));
        let says = |core: &CremaCore, when: &str| {
            let (shot, hot, set) = shown(core);
            assert!(shot.ends_with(&format!("{target} g")), "{when}: {shot}");
            assert!(hot.contains(&format!("{water} g")), "{when}: {hot}");
            // Hot water goes to the DE1 once the shot is done.
            let after = when.starts_with("after");
            assert_eq!(set, after.then_some(water), "{when}");
        };
        says(&core, "armed");
        assert_eq!(core.recipe_run_view().unwrap().brew.unwrap().dose_g, 28.0);
        hand(&mut core, RunActionKind::Start, 2_000);
        says(&core, "brewing");
        hand(&mut core, RunActionKind::Next, 30_000);
        says(&core, "before the shot");
        assert_eq!(
            core.desired_target_yield(),
            Some(target),
            "what the shot runs to"
        );
        let _ = real_shot(&mut core, 40_000);
        says(&core, "after the shot, not weighed");
        // On a cup scale: the shot as weighed, 45 g.
        let mut core = brew_and_shot(shot_dose, Some(true));
        hand(&mut core, RunActionKind::Start, 2_000);
        hand(&mut core, RunActionKind::Next, 30_000);
        counted(&mut core, 40_000);
        assert_eq!(shown(&core).2, Some(90.0));
    }
}

/// Hot water first, then the hand brew, then the shot: the brew begins with
/// the water's end, or a Skip of it, and its weigh is used up there too.
#[test]
fn a_shot_after_hot_water_and_a_hand_brew_never_gets_its_dose() {
    let first = json!({"id": "s_water000", "kind": "water",
                       "amount": {"mode": "grams", "value": 240}});
    for skipped in [false, true] {
        let mut core = brew_and_shot_after(std::slice::from_ref(&first), None, Some(true));
        let mut out = CoreOutput::default();
        core.recipe_rowless_started(MachineSession::Water, ms(2_000), &mut out);
        if skipped {
            core.recipe_rowless_lost();
            hand(&mut core, RunActionKind::Skip, 10_000);
        } else {
            let ran = Duration::from_secs(8);
            core.recipe_rowless_completed(MachineSession::Water, ran, None, ms(10_000), &mut out);
            let _ = core.on_tick(11_000);
        }
        let label = format!("skipped={skipped}");
        let brew = core.recipe_run_view().unwrap().brew.unwrap();
        assert_eq!((brew.dose_g, brew.water_g), (28.0, 448.0), "{label}");
        assert_eq!(
            core.desired_target_yield(),
            Some(36.0),
            "{label}: as the brew begins"
        );
        while core.take_recipe_session_change().is_some() {}
        hand(&mut core, RunActionKind::Next, 30_000);
        assert_eq!(
            core.desired_target_yield(),
            Some(36.0),
            "{label}: at the shot"
        );
        let (shot, hot, _) = shown(&core);
        assert!(shot.ends_with("36 g"), "{label}: {shot}");
        assert!(hot.contains("72 g"), "{label}: {hot}");
        let _ = real_shot(&mut core, 40_000);
        assert_eq!(shown(&core).2, Some(72.0), "{label}");
        assert_eq!(
            core.completed_dose_source(),
            Some(DoseSource::Profile),
            "{label}"
        );
        let _ = take_shot(&mut core);
        core.recipe_rowless_started(MachineSession::Water, ms(60_000), &mut out);
        let ran = Duration::from_secs(8);
        core.recipe_rowless_completed(MachineSession::Water, ran, None, ms(70_000), &mut out);
        // The record: the brew's own dose, and the water × what the shot ran
        // to.
        let closed = std::iter::from_fn(|| core.take_recipe_session_change())
            .flat_map(|change| change.events)
            .find_map(|event| match event {
                RunEvent::Closed(closed) => Some(closed),
                _ => None,
            })
            .expect("the run closed");
        let kept = closed.record.resolved_brew.expect("a hand brew");
        assert_eq!((kept.dose_g, kept.water_g), (28.0, 448.0), "{label}");
        let de1_domain::RunPart::Known(last) = &closed.record.parts[3] else {
            panic!("{label}: the last step's part");
        };
        assert!(
            matches!(last.detail, de1_domain::PartDetail::Water { asked_g: Some(g), .. } if g == 72.0),
            "{label}: {last:?}"
        );
    }
}

/// This cup's own change to the shot is what it runs to, and is what shows.
#[test]
fn a_shot_after_a_hand_brew_shows_this_cups_yield() {
    let mut core = brew_and_shot(None, Some(true));
    hand(&mut core, RunActionKind::Start, 2_000);
    hand(&mut core, RunActionKind::Next, 30_000);
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(40.0),
        ms(31_000),
        WALL0 + 31_000,
    );
    assert_eq!(core.desired_target_yield(), Some(40.0));
    let (shot, hot, _) = shown(&core);
    assert!(shot.ends_with("40 g"), "{shot}");
    assert!(hot.contains("80 g"), "{hot}");
    let _ = real_shot(&mut core, 40_000);
    assert_eq!(shown(&core).2, Some(80.0));
}

/// Brew the pour-over: Start, then Next.
fn brew(core: &mut CremaCore) {
    hand(core, RunActionKind::Start, 2_000);
    hand(core, RunActionKind::Next, 30_000);
}

/// The shot's target on its step, the water × 2 on its step, and the grams
/// the DE1 is given.
fn assert_ran(core: &CremaCore, target: f32, when: &str) {
    let (shot, hot, set) = shown(core);
    assert!(shot.ends_with(&format!(" {target} g")), "{when}: {shot}");
    let water = target * 2.0;
    assert!(hot.contains(&format!("{water} g")), "{when}: {hot}");
    assert_eq!(set, Some(water), "{when}");
}

/// The next Shot step is prepared before the water runs: the water is × the
/// shot that was pulled.
#[test]
fn the_next_shots_profile_never_moves_the_water_after_this_one() {
    let mut core = cup_of(
        json!([
            pour_over(),
            ratio_shot("s_shot0001", "profile:a", None),
            times_two(),
            ratio_shot("s_shot0002", "profile:b", None)
        ]),
        true,
        &[
            ("s_shot0001", &dosed("profile:a", 18.0)),
            ("s_shot0002", &dosed("profile:b", 25.0)),
        ],
        18.0,
    );
    brew(&mut core);
    let _ = real_shot(&mut core, 40_000);
    let _ = take_shot(&mut core);
    let _ = core.on_tick(56_000);
    assert_eq!(desired(&core).0, "profile:b");
    assert_eq!(core.desired_target_yield(), Some(50.0));
    assert_ran(&core, 36.0, "B prepared");
}

/// Beans weighed for the shot are used up by it; the water after it still
/// follows what it ran to, with a hand brew before it or none.
#[test]
fn a_spent_weigh_never_moves_the_water_after_its_shot() {
    let mut core = cup_of(
        json!([
            pour_over(),
            ratio_shot("s_shot0001", "profile:a", None),
            times_two()
        ]),
        true,
        &[("s_shot0001", &dosed("profile:a", 20.0))],
        16.0,
    );
    brew(&mut core);
    weigh(&mut core, 16.0, 32_000);
    let _ = core.on_tick(33_000);
    let _ = real_shot(&mut core, 40_000);
    let _ = take_shot(&mut core);
    let _ = core.on_tick(56_000);
    assert_eq!(dose(&core), 20.0, "the weigh is spent");
    assert_ran(&core, 32.0, "after a hand brew");

    let mut core = brew_and_shot(None, None);
    let _ = real_shot(&mut core, 40_000);
    let _ = take_shot(&mut core);
    let _ = core.on_tick(56_000);
    assert_eq!(dose(&core), 18.0, "the weigh is spent");
    assert_ran(&core, 56.0, "no hand brew");
}

/// This cup's yield beats the step's own dose and ratio, before the shot and
/// after it.
#[test]
fn this_cups_yield_over_a_steps_own_dose_is_what_the_water_follows() {
    let mut core = brew_and_shot(Some(20.0), Some(true));
    brew(&mut core);
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(30.0),
        ms(32_000),
        WALL0 + 32_000,
    );
    assert_eq!(core.desired_target_yield(), Some(30.0));
    assert!(shown(&core).0.ends_with(" 30 g"), "{}", shown(&core).0);
    let _ = real_shot(&mut core, 40_000);
    let _ = core.on_tick(56_000);
    assert_ran(&core, 30.0, "after the shot");
}

/// The record and the last run a remote shows keep what ran.
#[test]
fn the_record_and_the_last_run_keep_the_shots_target() {
    let mut core = brew_and_shot(None, Some(true));
    brew(&mut core);
    let _ = real_shot(&mut core, 40_000);
    let _ = take_shot(&mut core);
    let mut out = CoreOutput::default();
    core.recipe_rowless_started(MachineSession::Water, ms(60_000), &mut out);
    let ran = Duration::from_secs(8);
    core.recipe_rowless_completed(MachineSession::Water, ran, None, ms(70_000), &mut out);
    let last = core
        .user_session
        .recipe_run
        .as_ref()
        .and_then(de1_domain::RecipeRun::last_run)
        .expect("a last run");
    let words = |i: usize| last.view.steps[i].primary.clone().unwrap();
    assert!(words(1).ends_with(" 36 g"), "{}", words(1));
    assert!(words(2).contains("72 g"), "{}", words(2));
    let closed = std::iter::from_fn(|| core.take_recipe_session_change())
        .flat_map(|change| change.events)
        .find_map(|event| match event {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        })
        .expect("the run closed");
    let de1_domain::RunPart::Known(water) = &closed.record.parts[2] else {
        panic!("the water's part");
    };
    assert!(
        matches!(water.detail, de1_domain::PartDetail::Water { asked_g: Some(g), .. } if g == 72.0),
        "{water:?}"
    );
}

/// Once a recipe's shot was started nothing changes its dose or yield (#1494):
/// the stop, the step and the water stay as they were at its Start.
#[test]
fn a_change_during_a_recipes_shot_is_refused() {
    use de1_domain::CupField::{Dose, Yield};
    let target = 36.0;
    for (field, value) in [(Dose, 24.0), (Yield, 40.0)] {
        let mut core = brew_and_shot(None, Some(true));
        brew(&mut core);
        let _ = core.on_notification(Source::De1State, &[4, 5], 40_000);
        let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 40_250);
        let out = core.set_cup_value(field, Some(value), ms(41_000), WALL0 + 41_000);
        assert_eq!(out, CoreOutput::default(), "{field:?}");
        assert!(core.cup_change_refusal().is_some());
        assert_eq!(core.effective_target_weight(), Some(target), "{field:?}");
        let (shot, hot, _) = shown(&core);
        assert!(shot.ends_with(&format!(" {target} g")), "{field:?}: {shot}");
        let water = target * 2.0;
        assert!(hot.contains(&format!("{water} g")), "{field:?}: {hot}");
        let _ = core.on_notification(Source::De1State, &[2, 0], 52_000);
        let _ = core.on_tick(56_000);
        assert_ran(&core, target, "after the shot");
    }
}

/// Removes `key` wherever it is, as in a session saved before it existed.
fn without(value: &mut Value, key: &str) -> usize {
    match value {
        Value::Object(map) => {
            let here = usize::from(map.remove(key).is_some());
            here + map.values_mut().map(|v| without(v, key)).sum::<usize>()
        }
        Value::Array(list) => list.iter_mut().map(|v| without(v, key)).sum(),
        _ => 0,
    }
}

/// Crema closed between the shot and the water: the target is in the saved
/// run. One saved before targets were kept falls back to the step's own
/// profile, never the next shot's.
#[test]
fn a_restart_keeps_the_shots_target() {
    let mut core = cup_of(
        json!([
            pour_over(),
            ratio_shot("s_shot0001", "profile:a", None),
            times_two(),
            ratio_shot("s_shot0002", "profile:b", None)
        ]),
        true,
        &[
            ("s_shot0001", &dosed("profile:a", 20.0)),
            ("s_shot0002", &dosed("profile:b", 25.0)),
        ],
        18.0,
    );
    brew(&mut core);
    weigh(&mut core, 16.0, 32_000);
    let _ = core.on_tick(33_000);
    let _ = real_shot(&mut core, 40_000);
    let _ = take_shot(&mut core);
    let _ = core.on_tick(56_000);
    let saved = core.recipe_local_checkpoint(now(57_000)).unwrap();
    for (older, target) in [(false, 32.0), (true, 40.0)] {
        let mut session: Value = serde_json::from_str(&saved.session_json).unwrap();
        if older {
            assert_eq!(without(&mut session, "shotTargets"), 1);
        }
        let stamp = de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "local-test".into(),
            revision: 1,
        };
        let checkpoint = de1_domain::CaptureCheckpoint {
            stamp: stamp.clone(),
            open_run: saved.open_run.clone(),
            session_json: session.to_string(),
        };
        let mut core = CremaCore::new_app_start(1);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let _ = core
            .recipe_resume_local(&checkpoint, &stamp, now(60_000))
            .unwrap();
        let _ = core.on_tick(61_000);
        assert_ran(&core, target, &format!("older={older}"));
    }
}

/// The shot or the water started from the DE1 with the brew never begun in
/// Crema: the flow passes it over, and its beans still aren't the shot's.
#[test]
fn a_flow_that_passes_the_hand_brew_over_uses_up_its_weigh() {
    let mut core = brew_and_shot(None, Some(true));
    let _ = core.on_notification(Source::De1State, &[4, 5], 40_000);
    assert_eq!(core.effective_target_weight(), Some(36.0));
    let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 40_250);
    let _ = core.on_notification(Source::De1State, &[2, 0], 52_000);
    let _ = core.on_tick(56_000);
    assert_ran(&core, 36.0, "the shot");
    assert_eq!(core.completed_dose_source(), Some(DoseSource::Profile));

    let mut core = cup_of(
        json!([
            pour_over(),
            water(),
            ratio_shot("s_shot0001", "profile:a", None)
        ]),
        true,
        &[("s_shot0001", &dosed("profile:a", 18.0))],
        28.0,
    );
    core.recipe_rowless_started(MachineSession::Water, ms(2_000), &mut CoreOutput::default());
    assert_eq!(core.desired_target_yield(), Some(36.0), "the water");
}

/// Beans weighed longer ago than the 30-minute window are still the hand
/// brew's, and go with it: they never become the shot's typed dose.
#[test]
fn an_expired_weigh_goes_with_the_hand_brew() {
    let mut core = brew_and_shot(None, Some(true));
    let _ = core.on_tick(31 * 60_000);
    let typed = core.user_session.cup.changes.dose;
    assert_eq!(typed, None, "expired");
    let at = 31 * 60_000 + 1_000;
    hand(&mut core, RunActionKind::Start, at);
    assert_eq!(
        core.recipe_run_view().unwrap().brew.unwrap().dose_g,
        28.0,
        "the brew's"
    );
    assert_eq!(core.desired_target_yield(), Some(36.0));
    hand(&mut core, RunActionKind::Next, at + 30_000);
    let _ = real_shot(&mut core, at + 40_000);
    let _ = core.on_tick(at + 56_000);
    assert_ran(&core, 36.0, "after the shot");
}

/// A dose typed for the espresso, then beans weighed for the brew: the brew
/// takes the weigh and leaves the typed dose to the shot.
#[test]
fn a_dose_typed_for_the_shot_stays_when_the_brew_takes_its_weigh() {
    let mut core = brew_and_shot(None, Some(true));
    let _ = core.set_cup_value(
        de1_domain::CupField::Dose,
        Some(20.0),
        Duration::from_millis(1_100),
        1_100,
    );
    weigh(&mut core, 28.0, 1_200);
    let _ = core.on_tick(1_300);
    hand(&mut core, RunActionKind::Start, 2_000);
    let brew = core.recipe_run_view().unwrap().brew.unwrap();
    assert_eq!(brew.dose_g, 28.0, "the brew's");
    assert_eq!(core.desired_target_yield(), Some(40.0), "brewing");
    let (shot, hot, _) = shown(&core);
    assert!(
        shot.ends_with("40 g") && hot.contains("80 g"),
        "{shot} {hot}"
    );
    hand(&mut core, RunActionKind::Next, 30_000);
    let _ = real_shot(&mut core, 40_000);
    let _ = core.on_tick(56_000);
    assert_ran(&core, 40.0, "after the shot");
}

/// Over 30 g the brew's beans have a place of their own (#1216): the shot and
/// its water follow the dose typed or weighed for the shot, or the profile's.
#[test]
fn a_big_brews_beans_leave_the_shot_and_its_water_their_own_dose() {
    for (typed, weighed, target) in [
        (None, None, 36.0),
        (Some(20.0), None, 40.0),
        (None, Some(19.0), 38.0),
    ] {
        let mut core = cup_of(
            json!([
                pour_over(),
                ratio_shot("s_shot0001", "profile:a", None),
                times_two()
            ]),
            true,
            &[("s_shot0001", &dosed("profile:a", 18.0))],
            weighed.unwrap_or(0.0),
        );
        let at = Duration::from_millis;
        if typed.is_some() {
            let _ = core.set_cup_value(de1_domain::CupField::Dose, typed, at(1_100), 1_100);
        }
        let _ = core.set_cup_brew_reading(31.0, None, at(1_200));
        let _ = core.on_tick(1_300);
        let case = format!("{typed:?} {weighed:?}");
        let runs = |core: &CremaCore, when: &str| {
            assert_eq!(core.desired_target_yield(), Some(target), "{case} {when}");
            let (shot, hot, _) = shown(core);
            assert!(
                shot.ends_with(&format!(" {target} g")),
                "{case} {when}: {shot}"
            );
            assert!(
                hot.contains(&format!("{} g", target * 2.0)),
                "{case} {when}: {hot}"
            );
            let brew = core.recipe_run_view().unwrap().brew.unwrap();
            assert_eq!(brew.dose_g, 31.0, "{case} {when}: the brew's");
        };
        runs(&core, "armed");
        hand(&mut core, RunActionKind::Start, 2_000);
        runs(&core, "brewing");
        hand(&mut core, RunActionKind::Next, 30_000);
        let _ = real_shot(&mut core, 40_000);
        let _ = core.on_tick(56_000);
        assert_ran(&core, target, &format!("{case} after the shot"));
    }
}

/// With no hand brew the weigh is the shot's, as before; with one after the
/// shot it is too, and the brew keeps the recipe's dose.
#[test]
fn a_weigh_with_no_hand_brew_before_the_shot_is_the_shots() {
    for brew in [None, Some(false)] {
        let core = brew_and_shot(None, brew);
        assert_eq!(core.desired_target_yield(), Some(56.0), "{brew:?}");
        let (shot, hot, _) = shown(&core);
        assert!(shot.ends_with("56 g"), "{shot}");
        assert!(hot.contains("112 g"), "{hot}");
        let view = core.recipe_run_view().unwrap();
        assert_eq!(view.brew.map(|b| b.dose_g), brew.map(|_| 25.0));
    }
}

/// Brew's Save on the armed recipe (#1390).
#[path = "brew_save_tests.rs"]
mod brew_save;

#[path = "profile_follow_tests.rs"]
mod profile_follow;

/// #700: a Shot step started from the runner runs this cup's change, and
/// keeps it out of the shell's own overrides, so the next step has none.
#[test]
fn a_runner_start_runs_the_cup_and_leaves_none_of_it_behind() {
    let daily = profile("profile:daily");
    let latte = profile("profile:latte");
    let mut core = synced(&daily);
    arm(
        &mut core,
        json!([
            shot("s_shot0001", "profile:latte", 45.0),
            shot("s_shot0002", "profile:latte", 30.0)
        ]),
        &[("s_shot0001", &latte), ("s_shot0002", &latte)],
    );
    let _ = core.on_tick(1_000);
    let _ = core.set_cup_value(
        de1_domain::CupField::Yield,
        Some(48.0),
        ms(1_100),
        WALL0 + 1_100,
    );
    let change = runner(
        &mut core,
        RunActionKind::StartMachine,
        Some("s_shot0001"),
        1_200,
    );
    let Ok(super::RecipeHandChange::Machine(out)) = change else {
        panic!("not started");
    };
    assert_eq!(stop_g(&core), 48.0);
    assert_eq!(core.user_session.shell_qc, CupChanges::default());
    let _ = ack(&mut core, &out, 1_300);
    let _ = real_shot(&mut core, 2_200);
    let _ = core.on_tick(30_000);
    assert_eq!(stop_g(&core), 30.0, "the next step's own");
}

/// The ready card's preview of `doc`, with `profiles` as an arm takes them.
fn preview(
    core: &CremaCore,
    doc: &RecipeDoc,
    profiles: &[(&str, &CremaProfile)],
) -> Option<de1_domain::RecipeShotPreview> {
    let profiles: BTreeMap<_, _> = profiles.iter().copied().collect();
    let request =
        json!({"doc": doc, "shotProfiles": profiles, "defaults": BrewDefaults::default()});
    let answer = core.recipe_shot_preview_json(&request.to_string()).unwrap();
    serde_json::from_str(&answer).unwrap()
}

/// What the preview says is what the shot starts with: the step's own profile
/// and this cup, not the profile picked on Brew. Picked, armed and prepared
/// alike, and with a dose weighed or a yield changed for this cup.
#[test]
fn the_preview_is_the_shot_that_starts() {
    let latte = dosed("profile:latte", 18.0);
    for weighed in [None, Some(19.0)] {
        let mut core = synced(&dosed("profile:daily", 15.0));
        // Typed on the picked profile: ends when the recipe's step is up.
        let _ = core.adjust_cup(
            &CupChanges {
                yield_g: Some(50.0),
                ..CupChanges::default()
            },
            ms(200),
            WALL0,
        );
        if let Some(g) = weighed {
            weigh(&mut core, g, 300);
        }
        let steps = json!([ratio_shot("s_shot0001", "profile:latte", None), water()]);
        let profiles = [("s_shot0001", &latte)];
        let picked = preview(&core, &doc(steps.clone()), &profiles).unwrap();
        assert_eq!(picked.step_id, "s_shot0001");
        assert_eq!(picked.profile.id, "profile:latte");
        let dose_g = weighed.unwrap_or(18.0);
        assert_eq!(picked.cup.dose.value, dose_g);
        assert_eq!(picked.cup.yield_g.value, dose_g * 2.0);

        arm(&mut core, steps.clone(), &profiles);
        let armed = preview(&core, &doc(steps.clone()), &[]);
        assert_eq!(armed.as_ref(), Some(&picked), "armed");
        let _ = core.on_tick(1_000);
        let prepared = preview(&core, &doc(steps.clone()), &[]);
        assert_eq!(prepared.as_ref(), Some(&picked), "prepared");
        assert_eq!(picked.cup, core.resolved_cup(&BrewDefaults::default()));
        assert_eq!(core.desired_target_yield(), Some(picked.profile.yield_out));

        let _ = core.adjust_cup(
            &CupChanges {
                yield_g: Some(41.0),
                ..CupChanges::default()
            },
            ms(1_500),
            WALL0,
        );
        let changed = preview(&core, &doc(steps), &[]).unwrap();
        assert_eq!(changed.cup.yield_g.value, 41.0);
        assert_eq!(changed.profile.yield_out, 41.0);
        assert_eq!(core.desired_target_yield(), Some(41.0));
    }
}

/// The step's own values are in it, and its temperature is on every step of
/// the profile.
#[test]
fn the_preview_has_the_steps_values() {
    let latte = dosed("profile:latte", 18.0);
    let core = synced(&profile("profile:daily"));
    let steps = json!([shot("s_shot0001", "profile:latte", 42.0)]);
    let shown = preview(&core, &doc(steps), &[("s_shot0001", &latte)]).unwrap();
    let RecipeDoc { steps, .. } = doc(json!([shot("s_shot0001", "profile:latte", 42.0)]));
    let de1_domain::StepKind::Shot(step) = &steps[0].kind else {
        unreachable!()
    };
    let layered = de1_domain::effective_crema_profile(&latte, &step.cup_changes(&latte));
    assert_eq!(shown.profile, layered);
    assert_eq!(
        (shown.cup.dose.value, shown.cup.yield_g.value),
        (20.0, 42.0)
    );
}

/// Beans weighed for the hand brew before the shot are never the shot's.
#[test]
fn the_preview_leaves_the_hand_brew_its_dose() {
    let mut core = brew_and_shot(None, Some(true));
    let run = core.user_session.recipe_run.as_ref().unwrap();
    let recipe = run.doc().clone();
    let armed = preview(&core, &recipe, &[]).unwrap();
    assert_eq!(
        (armed.cup.dose.value, armed.cup.yield_g.value),
        (18.0, 36.0)
    );
    hand(&mut core, RunActionKind::Start, 2_000);
    hand(&mut core, RunActionKind::Next, 30_000);
    let next = preview(&core, &recipe, &[]).unwrap();
    assert_eq!((next.cup.dose.value, next.cup.yield_g.value), (18.0, 36.0));
}

/// No Shot step, none left, or a profile that isn't known: nothing to show.
/// A profile that isn't the step's is refused, as an arm of it is.
#[test]
fn the_preview_says_nothing_it_does_not_know() {
    let mut core = synced(&profile("profile:daily"));
    assert_eq!(preview(&core, &doc(json!([water()])), &[]), None);
    let steps = json!([shot("s_shot0001", "profile:latte", 42.0), water()]);
    assert_eq!(preview(&core, &doc(steps.clone()), &[]), None);
    let request = json!({
        "doc": doc(steps.clone()),
        "shotProfiles": {"s_shot0001": profile("profile:other")},
        "defaults": BrewDefaults::default(),
    });
    assert!(core.recipe_shot_preview_json(&request.to_string()).is_err());
    arm(
        &mut core,
        steps.clone(),
        &[("s_shot0001", &profile("profile:latte"))],
    );
    let _ = core.on_tick(1_000);
    let _ = real_shot(&mut core, 40_000);
    assert_eq!(preview(&core, &doc(steps), &[]), None);
}

#[path = "recipe_shot_tests.rs"]
mod recipe_shot;
