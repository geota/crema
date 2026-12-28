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

/// A Shot a person pinned stays, and so does one with nothing to use now.
#[test]
fn a_pinned_profile_and_one_with_no_other_stay() {
    let mut core = armed(|id| doc(json!([shot(STEP, id, 45.0)])));
    let own = doc(json!([shot(STEP, "profile:a", 45.0)]));
    let _ = pick(&mut core, &own, "profile:b", 3_000);
    all_on(&core, "profile:a");
    let mut core = armed(drink);
    let d = serde_json::to_string(&drink("")).unwrap();
    let _ = core
        .set_picked_recipe_json(Some(&d), Some("{}"), 3_000)
        .unwrap();
    all_on(&core, "profile:a");
    // Nor does the word on another recipe move it.
    let _ = pick(&mut core, &own, "profile:b", 4_000);
    all_on(&core, "profile:a");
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
