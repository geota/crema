//! A run that hasn't started follows the bag and Brew's profile (#1488): the
//! profile the card names, the one uploaded and the one the shot runs are one.
use de1_domain::StepDetail;

use super::*;

const STEP: &str = "s_shot0001";

/// A built-in drink's one Shot, as the shells build it with `id` to use.
fn drink(id: &str) -> RecipeDoc {
    let mut d = doc(json!([shot(STEP, id, 45.0)]));
    d.id = "builtin:drink-espresso".into();
    d
}

/// A person's recipe on "the bean's profile".
fn bean(_: &str) -> RecipeDoc {
    doc(json!([{
        "id": STEP, "kind": "shot", "doseG": 20,
        "yieldTarget": {"mode": "grams", "value": 45.0}, "tempOffsetC": 2, "preinfS": 6,
        "profile": {"type": "beanProfile", "fallbackId": "profile:a", "fallbackName": "Fallback"}
    }]))
}

const FOLLOWERS: [fn(&str) -> RecipeDoc; 2] = [drink, bean];

/// The shell's word: `d` is picked, and an arm now would take `id`.
fn pick(core: &mut CremaCore, d: &RecipeDoc, id: &str, at: u64) -> CoreOutput {
    let d = serde_json::to_string(d).unwrap();
    let profiles = json!({ STEP: profile(id) }).to_string();
    core.set_picked_recipe_json(Some(&d), Some(&profiles), at)
        .unwrap()
}

fn arm_on(core: &mut CremaCore, d: RecipeDoc, id: &str) {
    core.recipe_attributed_arm_with_profiles(
        d,
        RunArm::default(),
        [(STEP.to_owned(), profile(id))].into(),
        &RecipeFacts::default(),
        &authority(),
        now(crate::duration_to_ms(core.clock) + 1),
    )
    .expect("armed");
}

/// Armed on profile A, uploaded and on the DE1.
fn armed(of: fn(&str) -> RecipeDoc) -> CremaCore {
    let mut core = synced(&profile("profile:daily"));
    let _ = pick(&mut core, &of("profile:a"), "profile:a", 50);
    arm_on(&mut core, of("profile:a"), "profile:a");
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    while core.take_recipe_session_change().is_some() {}
    core
}

/// The profile the run's card names, by its line and by its sheet.
fn named(core: &CremaCore) -> String {
    let step = core.recipe_run_view().unwrap().steps.remove(0);
    let Some(StepDetail::Shot {
        profile_name,
        profile_id,
        ..
    }) = step.detail
    else {
        panic!("a shot")
    };
    assert_eq!(step.secondary.as_ref(), Some(&profile_name));
    assert_eq!(profile_id, profile_name);
    profile_name
}

/// The card, the DE1's profile and the frozen one are all `id`.
#[track_caller]
fn all_on(core: &CremaCore, id: &str) {
    assert_eq!(named(core), id);
    assert_eq!(desired(core).0, id);
    let on_de1 = core.profile_sync.held_profile().map(|(p, _)| p.id.clone());
    assert_eq!(on_de1.as_deref(), Some(id), "uploaded");
    let next = core.next_shot_profile(&profile("profile:daily"));
    assert_eq!(next.id, id);
    assert_eq!(core.next_shot_pair().unwrap().profile_id, id);
}

/// The shots behind the graph are the pending step's, and its shot keeps them.
#[test]
fn a_recipe_shot_has_its_own_steps_shots_behind_the_graph() {
    let mut core = armed(drink);
    let last = de1_domain::BehindShot {
        id: "l".into(),
        completed_at: 1,
        yield_g: None,
        duration_ms: 1,
        points: Vec::new(),
    };
    let found = de1_domain::BehindShots {
        marked: None,
        last: Some(last.clone()),
    };
    let pair = core.next_shot_pair().unwrap();
    assert_eq!(pair.profile_id, "profile:a", "not Brew's own");
    core.set_shots_behind(pair, found);
    let _ = core.on_notification(Source::De1State, &[4, 5], 3_000);
    assert!(core.shot_started.is_some());
    assert_eq!(
        core.graph_behind(de1_domain::GraphBehind::Last, true),
        Some(&last)
    );
}

#[test]
fn an_armed_run_follows_the_bag_until_its_first_start() {
    for of in FOLLOWERS {
        let mut core = armed(of);
        all_on(&core, "profile:a");
        assert!(!core.recipe_keeps_profile(), "the bag's profile loads");
        // The bag links B: named at once, uploaded once as any change is.
        let out = pick(&mut core, &of("profile:b"), "profile:b", 3_000);
        assert_eq!(named(&core), "profile:b");
        assert_eq!(uploads(&out), 0, "it settles first");
        let ids: Vec<_> = stored(&out)
            .into_iter()
            .map(|s| s.active_profile_id)
            .collect();
        assert_eq!(ids, [Some("profile:b".into())]);
        let out = core.on_tick(4_000);
        assert_eq!(uploads(&out), 1);
        let _ = ack(&mut core, &out, 4_100);
        all_on(&core, "profile:b");
        assert_eq!(stop_g(&core), 45.0, "with the step's values");
        // Said again, nothing.
        let out = pick(&mut core, &of("profile:b"), "profile:b", 4_500);
        assert!(stored(&out).is_empty());
        assert_eq!(uploads(&core.on_tick(6_000)), 0);

        // The shot started on B stays on B.
        let _ = core.on_notification(Source::De1State, &[4, 5], 7_000);
        let _ = pick(&mut core, &of("profile:c"), "profile:c", 7_500);
        let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 8_000);
        assert_eq!(phase(&core), RunPhase::Running);
        all_on(&core, "profile:b");
        // The next cup is armed on what the bag links now.
        let _ = core.on_notification(Source::De1State, &[2, 0], 20_000);
        let _ = core.take_recipe_captured_shot(Default::default());
        while core.take_recipe_session_change().is_some() {}
        let mut sent = 0;
        for at in [21_000, 22_000, 23_000] {
            let out = core.on_tick(at);
            if uploads(&out) > 0 {
                sent += 1;
                let _ = ack(&mut core, &out, at + 100);
            }
        }
        assert_eq!((phase(&core), sent), (RunPhase::Armed, 1));
        all_on(&core, "profile:c");
    }
}

/// Between two steps of a started run, nothing follows.
#[test]
fn a_started_run_keeps_its_profile_between_steps() {
    let of = |id: &str| {
        let mut d = drink(id);
        let first = json!([{"id": "s_note0001", "kind": "instruction", "text": "Example"}]);
        d.steps.insert(0, doc(first).steps.remove(0));
        d
    };
    let mut core = synced(&profile("profile:daily"));
    arm_on(&mut core, of("profile:a"), "profile:a");
    let _ = core.on_tick(1_000);
    let out = core.on_tick(2_000);
    let _ = ack(&mut core, &out, 2_100);
    hand(&mut core, RunActionKind::Start, 2_500);
    assert_eq!(phase(&core), RunPhase::Running);
    let _ = pick(&mut core, &of("profile:b"), "profile:b", 4_000);
    let _ = core.on_tick(5_000);
    assert_eq!(desired(&core).0, "profile:a");
    assert!(core.recipe_keeps_profile());
}

/// A Shot a person pinned stays, whatever the pick says of it.
#[test]
fn a_pinned_profile_stays() {
    let pinned = |id: &str| doc(json!([shot(STEP, id, 45.0)]));
    let mut core = armed(pinned);
    let own = pinned("profile:a");
    let _ = pick(&mut core, &own, "profile:b", 3_000);
    all_on(&core, "profile:a");
    // Nor an edit of it, nor its deletion.
    for (at, profiles) in [
        (4_000, json!({ STEP: edited("profile:a") })),
        (5_000, json!({})),
    ] {
        let _ = told(&mut core, &own, &profiles, at);
        assert_eq!(uploads(&core.on_tick(at + 900)), 0);
        all_on(&core, "profile:a");
        assert_eq!(frozen(&core), Some(profile("profile:a")));
    }
    // Nor does the word on another recipe move a drink's.
    let mut core = armed(drink);
    let _ = pick(&mut core, &own, "profile:b", 4_000);
    all_on(&core, "profile:a");
}

/// The shell's word: `d` is picked, and an arm now would take `profiles`.
fn told(core: &mut CremaCore, d: &RecipeDoc, profiles: &Value, at: u64) -> CoreOutput {
    let d = serde_json::to_string(d).unwrap();
    core.set_picked_recipe_json(Some(&d), Some(&profiles.to_string()), at)
        .unwrap()
}

/// `id` as a person edited it: the same profile, brewed hotter.
fn edited(id: &str) -> CremaProfile {
    let mut p = profile(id);
    for segment in &mut p.segments {
        segment.temp += 3.0;
    }
    p
}

/// The body the run holds for its Shot, before the step's values.
fn frozen(core: &CremaCore) -> Option<CremaProfile> {
    core.user_session.recipe_shot_profiles.get(STEP).cloned()
}

fn temp(core: &CremaCore) -> f32 {
    core.next_shot_profile(&profile("profile:daily")).segments[0].temp
}

#[test]
fn an_edit_of_the_same_profile_reaches_the_shot_before_its_first_start() {
    for of in FOLLOWERS {
        let mut core = armed(of);
        let before = temp(&core);
        let of = of("profile:a");
        let _ = told(&mut core, &of, &json!({ STEP: edited("profile:a") }), 3_000);
        assert_eq!(temp(&core), before + 3.0);
        let out = core.on_tick(4_000);
        assert_eq!(uploads(&out), 1, "the edited body");
        let _ = ack(&mut core, &out, 4_100);
        all_on(&core, "profile:a");
        assert_eq!(stop_g(&core), 45.0, "with the step's values");

        // Edited back while the shot runs: the next cup's.
        let _ = core.on_notification(Source::De1State, &[4, 5], 7_000);
        let _ = pick(&mut core, &of, "profile:a", 7_500);
        let _ = core.on_notification(Source::De1ShotSample, &SAMPLE, 8_000);
        assert_eq!(
            (phase(&core), temp(&core)),
            (RunPhase::Running, before + 3.0)
        );
        let _ = core.on_notification(Source::De1State, &[2, 0], 20_000);
        let _ = core.take_recipe_captured_shot(Default::default());
        while core.take_recipe_session_change().is_some() {}
        let sent: usize = [21_000, 22_000]
            .map(|at| uploads(&core.on_tick(at)))
            .iter()
            .sum();
        assert_eq!((phase(&core), sent), (RunPhase::Armed, 1));
        assert_eq!(temp(&core), before);
    }
}

/// A restart: an edited body uploads at the start, not before (M10).
#[test]
fn a_resumed_run_takes_an_edit_and_uploads_it_at_the_start() {
    let (checkpoint, stamp) = saved(&armed(drink), 3_000);
    let mut core = fresh();
    core.recipe_resume_local(&checkpoint, &stamp, now(60_000))
        .unwrap();
    let edit = json!({ STEP: edited("profile:a") });
    let _ = told(&mut core, &drink("profile:a"), &edit, 60_100);
    let _ = send(&mut core, Some(&edited("profile:a")), 60_200);
    for at in [61_000, 62_000, 70_000] {
        assert_eq!(uploads(&core.on_tick(at)), 0);
    }
    assert_eq!(frozen(&core), Some(edited("profile:a")));
    let r = start_with(&mut core, None, 71_000);
    assert_eq!(uploads_in(&r), 1);
}

/// The last profile is deleted: the card says there is none, and Start is
/// refused in words. One picked again is taken.
#[test]
fn a_shot_left_with_no_profile_says_so_and_does_not_start() {
    for of in FOLLOWERS {
        let mut core = armed(of);
        let _ = told(&mut core, &of("profile:a"), &json!({}), 3_000);
        let step = core.recipe_run_view().unwrap().steps.remove(0);
        assert_eq!(step.secondary.as_deref(), Some("No profile"));
        let r = start_with(&mut core, None, 3_500);
        assert_eq!(r["refused"], "Pick a profile first: the shot needs one");
        assert!(!core.shot_starting());
        let _ = pick(&mut core, &of("profile:b"), "profile:b", 4_000);
        let out = core.on_tick(5_000);
        let _ = ack(&mut core, &out, 5_100);
        all_on(&core, "profile:b");
        // Not told is not none.
        let d = serde_json::to_string(&of("profile:b")).unwrap();
        let _ = core.set_picked_recipe_json(Some(&d), None, 6_000).unwrap();
        all_on(&core, "profile:b");
    }
}

/// This app's Start on the run's Shot, with what its selection gives it now.
fn start_with(core: &mut CremaCore, profiles: Option<&Value>, at: u64) -> Value {
    let view = core.recipe_run_view().unwrap();
    let mut request = json!({
        "at": now(at),
        "action": {"runId": view.run_id, "stepId": STEP, "action": "startMachine"},
    });
    if let Some(profiles) = profiles {
        request["picked"] = json!({"recipeId": view.recipe_id, "shotProfiles": profiles});
    }
    let answer = core.recipe_start_machine_outcome_json(&request.to_string());
    serde_json::from_str(&answer.unwrap()).unwrap()
}

fn uploads_in(answer: &Value) -> usize {
    let out: CoreOutput = serde_json::from_value(answer["output"].clone()).unwrap();
    uploads(&out)
}

/// A bag picked and Start tapped at once: the pick is still on its way, and
/// the Start runs the new bag's profile all the same.
#[test]
fn a_start_runs_the_pick_that_has_not_arrived() {
    for of in FOLLOWERS {
        let mut core = armed(of);
        let r = start_with(
            &mut core,
            Some(&json!({ STEP: profile("profile:b") })),
            3_000,
        );
        assert_eq!(uploads_in(&r), 1);
        assert!(core.shot_starting());
        // The pick, and one older still, land behind it and change nothing.
        let _ = pick(&mut core, &of("profile:a"), "profile:a", 3_010);
        let _ = pick(&mut core, &of("profile:b"), "profile:b", 3_020);
        assert_eq!(named(&core), "profile:b");
        assert_eq!(desired(&core).0, "profile:b");
        // One the core refused keeps the Start's word, whatever tick comes
        // before the pick.
        let mut core = armed(of);
        let _ = core.on_notification(Source::De1State, &[5, 0], 2_900);
        let to_b = json!({ STEP: profile("profile:b") });
        let r = start_with(&mut core, Some(&to_b), 3_000);
        assert!(r.get("refused").is_some(), "{r}");
        let _ = core.on_notification(Source::De1State, &[2, 0], 9_000);
        let _ = core.on_tick(9_100);
        assert_eq!(named(&core), "profile:b");

        // An edited body, and none.
        let mut core = armed(of);
        let edit = json!({ STEP: edited("profile:a") });
        let _ = start_with(&mut core, Some(&edit), 3_000);
        assert_eq!(frozen(&core), Some(edited("profile:a")));
        let mut core = armed(of);
        let r = start_with(&mut core, Some(&json!({})), 3_000);
        assert_eq!(r["refused"], "Pick a profile first: the shot needs one");
        assert!(!core.shot_starting());

        // The Coffee button's Start on the armed run, the same.
        let mut core = armed(of);
        let recipe = core.recipe_run_view().unwrap().recipe_id;
        let picked = json!({"recipeId": recipe, "shotProfiles": {STEP: profile("profile:b")}});
        let r = core.start_shot_json(
            &serde_json::to_string(&profile("profile:b")).unwrap(),
            None,
            Some(&picked.to_string()),
            3_000,
            crate::shot_start::StartOrigin::Here,
        );
        assert!(r.accepted);
        assert_eq!(desired(&core).0, "profile:b");
    }
    // A pinned Shot's start takes none of it.
    let mut core = armed(|id| doc(json!([shot(STEP, id, 45.0)])));
    let _ = start_with(
        &mut core,
        Some(&json!({ STEP: profile("profile:b") })),
        3_000,
    );
    assert!(core.shot_starting());
    assert_eq!(desired(&core).0, "profile:a");
}

/// The Start that begins a recipe ahead of its Shot freezes the profile, so
/// it brings the pick too: this app's, and a remote's through its hub.
#[test]
fn the_start_of_the_recipe_brings_the_pick_here_and_from_a_remote() {
    let of = |id: &str| {
        let mut d = bean(id);
        let first = json!([{"id": "s_note0001", "kind": "instruction", "text": "Example"}]);
        d.steps.insert(0, doc(first).steps.remove(0));
        d
    };
    for relayed in [false, true] {
        let mut core = synced(&profile("profile:daily"));
        let open = json!({"authority": authority(), "checkpoint": null, "at": now(40)});
        core.recipe_open_route_json(&open.to_string()).unwrap();
        arm_on(&mut core, of("profile:a"), "profile:a");
        let view = core.recipe_run_view().unwrap();
        let run = view.run_id.unwrap();
        let picked = json!({
            "recipeId": view.recipe_id,
            "shotProfiles": {STEP: profile("profile:b")},
        });
        let answer = if relayed {
            let args = format!("{run},s_note0001,start,1000");
            core.hub_apply_relay_command_json(
                &json!({"at": now(1_000), "method": "recipeStep", "args": args, "picked": picked})
                    .to_string(),
            )
        } else {
            let input = json!({"kind": "action", "action": {"runId": run, "action": "start"}});
            core.recipe_hand_input_outcome_json(
                &json!({"at": now(1_000), "input": input, "picked": picked}).to_string(),
            )
        };
        let answer: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        assert!(answer.get("refused").is_none(), "{answer}");
        assert_eq!(phase(&core), RunPhase::Running);
        assert_eq!(frozen(&core), Some(profile("profile:b")), "{relayed}");
        // The pick lands late.
        let _ = pick(&mut core, &of("profile:c"), "profile:c", 1_100);
        assert_eq!(frozen(&core), Some(profile("profile:b")));
    }
}

/// The bag's profile may be sent before the pick is: it isn't put back at
/// once (#1396), only if no word follows.
#[test]
fn the_bags_profile_sent_first_waits_for_the_pick() {
    let mut core = armed(drink);
    let out = send(&mut core, Some(&profile("profile:b")), 3_000);
    assert!(stored(&out).is_empty());
    let out = pick(&mut core, &drink("profile:b"), "profile:b", 3_100);
    let ids: Vec<_> = stored(&out)
        .into_iter()
        .map(|s| s.active_profile_id)
        .collect();
    assert_eq!(ids, [Some("profile:b".into())]);
    assert_eq!(desired(&core).0, "profile:b");

    let mut core = armed(drink);
    let _ = send(&mut core, Some(&profile("profile:b")), 3_000);
    assert!(stored(&core.on_tick(3_900)).is_empty());
    let back = stored(&core.on_tick(4_100));
    assert_eq!(back[0].active_profile_id.as_deref(), Some("profile:a"));
    assert!(stored(&core.on_tick(5_500)).is_empty(), "once");
    all_on(&core, "profile:a");
}

/// A restart: the run follows with nothing uploaded until somebody acts, and
/// the start then runs what the card names (M10).
#[test]
fn a_resumed_run_follows_and_uploads_at_the_start() {
    for of in FOLLOWERS {
        for pick_first in [false, true] {
            let (checkpoint, stamp) = saved(&armed(of), 3_000);
            let mut core = fresh();
            if pick_first {
                let _ = pick(&mut core, &of("profile:b"), "profile:b", 50);
            }
            core.recipe_resume_local(&checkpoint, &stamp, now(60_000))
                .unwrap();
            let _ = pick(&mut core, &of("profile:b"), "profile:b", 60_100);
            let _ = send(&mut core, Some(&profile("profile:b")), 60_200);
            for at in [61_000, 62_000, 70_000] {
                assert_eq!(uploads(&core.on_tick(at)), 0, "{pick_first}");
            }
            assert_eq!(named(&core), "profile:b");
            let started = core.start_shot(
                &profile("profile:b"),
                &CupChanges::default(),
                Duration::from_millis(71_000),
            );
            assert!(started.accepted);
            assert_eq!(uploads(&started.output), 1);
            let _ = ack(&mut core, &started.output, 71_100);
            all_on(&core, "profile:b");
        }
    }
}

/// Parked by the DE1's sleep it names the new one too, sends nothing, and
/// runs it once armed again.
#[test]
fn a_parked_run_follows_when_armed_again() {
    let mut core = armed(drink);
    let _ = core.on_notification(Source::De1State, &[0, 0], 3_000);
    let _ = core.on_notification(Source::De1State, &[2, 0], 4_000);
    assert_eq!(phase(&core), RunPhase::Parked);
    let _ = pick(&mut core, &drink("profile:b"), "profile:b", 5_000);
    assert_eq!(named(&core), "profile:b");
    core.change_recipe_run(|run| run.arm_again(now(6_000)));
    let _ = core.on_tick(6_000);
    let out = core.on_tick(7_000);
    assert_eq!(uploads(&out), 1);
    let _ = ack(&mut core, &out, 7_100);
    all_on(&core, "profile:b");
}

/// Before the arm the card names the resolved profile, or that there is none.
#[test]
fn the_ready_card_names_the_profile_it_would_start() {
    let core = synced(&profile("profile:daily"));
    let ready = |profiles: Value| {
        let request = json!({"doc": bean(""), "shotProfiles": profiles}).to_string();
        let view = core.recipe_ready_view_json(&request).unwrap();
        let view: Value = serde_json::from_str(&view).unwrap();
        view["steps"][0]["secondary"].clone()
    };
    assert_eq!(ready(json!({ STEP: profile("profile:b") })), "profile:b");
    assert_eq!(ready(json!({})), "No profile");
}
