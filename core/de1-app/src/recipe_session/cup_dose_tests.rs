//! A hand brew's dose from the cup's weigh, and one weigh per Shot step
//! (#861), through the real arm, hand input, shot and resume paths.
use std::time::Duration;

use de1_domain::{
    CupDoseFrom, CupField, DeviceRole, MachineSession, RecipeDoc, RecipeFacts, ResolveCup,
    ResolvedBrew, RunAction, RunActionKind, RunArm, RunNow, RunPhase, RunReading,
};
use serde_json::{Value, json};

use super::{RecipeHandChange, RecipeHandInput};
use crate::CremaCore;

const WALL0: u64 = 1_790_000_000_000;

fn now(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: WALL0 + ms,
    }
}

fn authority() -> de1_domain::CaptureAuthority {
    de1_domain::CaptureAuthority {
        generation: 1,
        epoch: "epoch:test".into(),
    }
}

fn pour(id: &str, total: f32) -> Value {
    json!({"id": id, "kind": "pour", "advance": "manual",
           "target": {"mode": "total", "g": total, "on": "cupScale"}})
}

/// 15 g at 1:16, or 240 g as grams: pours to 60 g and 240 g.
fn v60(mode: &str) -> RecipeDoc {
    let value = if mode == "ratio" { 16 } else { 240 };
    doc(
        Some(json!({"method": "pourover", "doseG": 15,
                    "water": {"mode": mode, "value": value}})),
        json!([pour("s_pour0001", 60.0), pour("s_pour0002", 240.0)]),
    )
}

fn doc(brew: Option<Value>, steps: Value) -> RecipeDoc {
    let mut v = json!({"v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1,
                       "updatedAt": 1, "steps": steps});
    if let Some(brew) = brew {
        v["brew"] = brew;
    }
    RecipeDoc::from_value(v).unwrap()
}

fn core() -> CremaCore {
    let mut core = CremaCore::new();
    core.set_shot_selections(de1_domain::ShotSelections::default());
    core
}

fn arm_with(core: &mut CremaCore, doc: RecipeDoc, cup: ResolveCup, at: u64) {
    let arm = RunArm {
        cup,
        start_on_pour: true,
        ..RunArm::default()
    };
    core.recipe_attributed_arm(doc, arm, &RecipeFacts::default(), &authority(), now(at))
        .expect("armed");
}

fn arm(core: &mut CremaCore, doc: RecipeDoc, at: u64) {
    let cup = ResolveCup {
        scales: Some(vec![DeviceRole::CupScale]),
        ..ResolveCup::default()
    };
    arm_with(core, doc, cup, at);
}

fn weigh(core: &mut CremaCore, g: f32, at: u64) {
    let _ = core.set_cup_dose_reading(g, Duration::from_millis(at), WALL0 + at);
}

fn act(core: &mut CremaCore, action: RunActionKind, at: u64) -> RecipeHandChange {
    let view = core.recipe_run_view().unwrap();
    core.recipe_live_hand_input(
        RecipeHandInput::Action(RunAction {
            run_id: view.run_id.unwrap(),
            step_id: view.current.filter(|_| action == RunActionKind::Next),
            action,
        }),
        now(at),
        None,
    )
    .unwrap()
}

fn brew(core: &CremaCore) -> ResolvedBrew {
    core.recipe_run_view().unwrap().brew.unwrap()
}

/// The dose, its source, the water and the two pours' totals.
fn cup(core: &CremaCore) -> (f32, CupDoseFrom, f32, Vec<f32>) {
    let b = brew(core);
    let run = core.user_session.recipe_run.as_ref().unwrap();
    let totals = de1_domain::resolve_steps(
        run.doc(),
        &ResolveCup {
            dose_g: run.cup_dose_g(),
            dose_from: b.dose_from,
            ..ResolveCup::default()
        },
    )
    .steps
    .iter()
    .filter_map(|s| s.target.map(|t| t.g))
    .collect();
    (b.dose_g, b.dose_from, b.water_g, totals)
}

const RECIPES: (f32, CupDoseFrom) = (15.0, CupDoseFrom::Recipe);

fn dose(core: &CremaCore) -> (f32, CupDoseFrom) {
    let b = brew(core);
    (b.dose_g, b.dose_from)
}

#[test]
fn an_armed_hand_brew_follows_the_weigh_and_its_pours_scale() {
    let mut core = core();
    arm(&mut core, v60("ratio"), 1_000);
    assert_eq!(
        cup(&core),
        (15.0, CupDoseFrom::Recipe, 240.0, vec![60.0, 240.0])
    );
    weigh(&mut core, 16.5, 2_000);
    assert_eq!(
        cup(&core),
        (16.5, CupDoseFrom::Scale, 264.0, vec![66.0, 264.0])
    );
    weigh(&mut core, 15.5, 3_000);
    assert_eq!(
        cup(&core),
        (15.5, CupDoseFrom::Scale, 248.0, vec![62.0, 248.0])
    );
}

#[test]
fn grams_mode_takes_the_dose_and_scales_nothing() {
    let mut core = core();
    weigh(&mut core, 16.5, 1_000);
    arm(&mut core, v60("grams"), 2_000);
    assert_eq!(
        cup(&core),
        (16.5, CupDoseFrom::Scale, 240.0, vec![60.0, 240.0])
    );
}

#[test]
fn the_dose_locks_at_start_and_the_next_weigh_is_the_next_cups() {
    let mut core = core();
    // Weighed before the arm: one tap arms and starts.
    weigh(&mut core, 16.5, 1_000);
    arm(&mut core, v60("ratio"), 2_000);
    act(&mut core, RunActionKind::Start, 2_100);
    weigh(&mut core, 14.0, 5_000);
    assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale));
    act(&mut core, RunActionKind::Next, 30_000);
    let RecipeHandChange::Checkpoint { change, .. } = act(&mut core, RunActionKind::Next, 60_000)
    else {
        panic!("the brew is done");
    };
    let row = change.summary_row.expect("a row");
    assert_eq!(row.metadata.dose, Some(16.5));
    let record = serde_json::to_value(&change.events).unwrap().to_string();
    assert!(record.contains(r#""doseFrom":"scale""#), "{record}");
    // Re-armed for the next cup, with the weigh made meanwhile.
    assert_eq!(dose(&core), (14.0, CupDoseFrom::Scale));
    assert!(!core.user_session.cup.dose_reading.unwrap().spent);
}

#[test]
fn the_first_pour_locks_it_too_and_done_spends_it() {
    let mut core = core();
    arm(&mut core, v60("ratio"), 1_000);
    weigh(&mut core, 16.5, 2_000);
    for (g, at) in [(0.0, 3_000), (6.0, 3_200), (9.0, 3_400), (12.0, 3_600)] {
        let reading = RunReading {
            role: DeviceRole::CupScale,
            weight_g: g,
            flow_g_s: Some(4.0),
        };
        core.recipe_live_hand_input(RecipeHandInput::Reading(reading), now(at), None)
            .unwrap();
    }
    assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Running);
    weigh(&mut core, 14.0, 4_000);
    assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale));
    // Without another weigh the next cup is the recipe's again.
    let mut core = self::core();
    weigh(&mut core, 16.5, 1_000);
    arm(&mut core, v60("ratio"), 2_000);
    act(&mut core, RunActionKind::Start, 2_100);
    act(&mut core, RunActionKind::Next, 30_000);
    act(&mut core, RunActionKind::Next, 60_000);
    assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Armed);
    assert_eq!(dose(&core), RECIPES);
    assert!(core.user_session.cup.dose_reading.unwrap().spent);
}

/// The scale gave the number, whatever its age, so the record never says the
/// person typed it ("Update … from this" ticks a typed dose).
#[test]
fn a_weigh_past_its_window_is_still_weighed() {
    let past = 31 * 60_000;
    for started in [false, true] {
        let mut core = core();
        let daily = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
        let _ = core.set_desired_profile(
            Some(&daily),
            &de1_domain::CupChanges::default(),
            Duration::ZERO,
        );
        weigh(&mut core, 16.5, 1_000);
        arm(&mut core, v60("ratio"), 2_000);
        if started {
            act(&mut core, RunActionKind::Start, 2_100);
        }
        let _ = core.on_tick(past);
        assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale), "started {started}");
        // The window itself is as it was, but for a run that holds the weigh.
        let typed = (!started).then_some(16.5);
        assert_eq!(core.user_session.cup.changes.dose, typed);
        // Armed after the window, or weighed again: still the scale's.
        if !started {
            arm(&mut core, v60("ratio"), past + 1_000);
            assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale));
            weigh(&mut core, 15.5, past + 2_000);
            assert_eq!(dose(&core), (15.5, CupDoseFrom::Scale));
        }
    }
}

#[test]
fn a_dose_typed_for_a_profile_is_not_the_hand_brews() {
    let mut core = core();
    weigh(&mut core, 18.2, 1_000);
    let _ = core.set_cup_value(
        CupField::Dose,
        Some(19.0),
        Duration::from_millis(1_500),
        WALL0 + 1_500,
    );
    arm(&mut core, v60("ratio"), 2_000);
    assert_eq!(dose(&core), RECIPES);
}

#[test]
fn a_dose_typed_for_the_brew_stays_until_the_next_weigh() {
    let mut core = core();
    weigh(&mut core, 16.5, 1_000);
    let typed = ResolveCup {
        dose_g: Some(17.0),
        dose_from: CupDoseFrom::Typed,
        ..ResolveCup::default()
    };
    arm_with(&mut core, v60("ratio"), typed, 2_000);
    let _ = core.set_cup_value(
        CupField::BrewTemp,
        Some(91.0),
        Duration::from_millis(2_500),
        WALL0 + 2_500,
    );
    assert_eq!(dose(&core), (17.0, CupDoseFrom::Typed));
    weigh(&mut core, 15.8, 3_000);
    assert_eq!(dose(&core), (15.8, CupDoseFrom::Scale));
}

#[test]
fn a_relaunch_keeps_the_dose_of_an_armed_and_of_a_running_brew() {
    for started in [false, true] {
        let mut old = core();
        arm(&mut old, v60("ratio"), 1_000);
        weigh(&mut old, 16.5, 2_000);
        if started {
            act(&mut old, RunActionKind::Start, 3_000);
            weigh(&mut old, 14.0, 4_000);
        }
        let at = now(5_000);
        let change = old.recipe_local_checkpoint(at).unwrap();
        let revision = de1_domain::CaptureRevision {
            authority: authority(),
            lineage: "test".into(),
            revision: 1,
        };
        let checkpoint = de1_domain::CaptureCheckpoint {
            stamp: revision.clone(),
            session_json: change.session_json,
            open_run: change.open_run,
        };
        let mut core = core();
        core.recipe_resume_local(&checkpoint, &revision, now(6_000))
            .unwrap();
        assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale), "started {started}");
    }
}

/// The DE1's hot water first: the beans weighed while it runs are still this
/// brew's, until its first hand step begins.
#[test]
fn a_weigh_during_the_water_before_the_brew_counts() {
    let mut core = core();
    let brew = json!({"method": "pourover", "doseG": 15,
                      "water": {"mode": "ratio", "value": 16}});
    let water = json!({"id": "s_water001", "kind": "water",
                       "amount": {"mode": "grams", "value": 240}});
    arm(
        &mut core,
        doc(Some(brew), json!([water, pour("s_pour0001", 240.0)])),
        1_000,
    );
    let mut out = crate::CoreOutput::default();
    core.recipe_rowless_started(
        MachineSession::Water,
        Duration::from_millis(2_000),
        &mut crate::CoreOutput::default(),
    );
    weigh(&mut core, 16.5, 3_000);
    assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale));
    core.recipe_rowless_completed(
        MachineSession::Water,
        Duration::from_secs(8),
        None,
        Duration::from_millis(10_000),
        &mut out,
    );
    let seq = core.user_session.cup.dose_reading.map(|r| r.seq);
    assert_eq!(core.user_session.recipe_reading_seq, seq);
    weigh(&mut core, 14.0, 11_000);
    assert_eq!(dose(&core), (16.5, CupDoseFrom::Scale));
}

/// Before Start there is no run: the ready card asks with the recipe.
#[test]
fn the_ready_view_has_the_weighed_dose_before_any_run() {
    let mut core = core();
    let recipe = json!({"doc": v60("ratio")}).to_string();
    let ready = |core: &CremaCore| -> de1_domain::RecipeRunView {
        serde_json::from_str(&core.recipe_ready_view_json(&recipe).unwrap()).unwrap()
    };
    let view = ready(&core);
    assert_eq!(view.run_id, None);
    assert_eq!((view.brew.unwrap().dose_g, view.brew_note), (15.0, None));
    weigh(&mut core, 16.5, 1_000);
    let view = ready(&core);
    assert_eq!(view.brew.unwrap().water_g, 264.0);
    assert!(view.brew_note.unwrap().starts_with("Coffee 16.5 g weighed"));
    // The same words once armed, and none while it runs.
    arm(&mut core, v60("ratio"), 2_000);
    assert!(core.recipe_run_view().unwrap().brew_note.is_some());
    act(&mut core, RunActionKind::Start, 3_000);
    assert_eq!(core.recipe_run_view().unwrap().brew_note, None);
}

// ── More than 30 g (#1216) ──────────────────────────────────────────────

/// A 1:16 hand brew of `dose_g`, one pour.
fn big(id: &str, dose_g: f32) -> RecipeDoc {
    let mut d = doc(
        Some(json!({"method": "pourover", "doseG": dose_g,
                    "water": {"mode": "ratio", "value": 16}})),
        json!([pour("s_pour0001", dose_g * 16.0)]),
    );
    d.id = id.to_owned();
    d
}

fn pick(core: &mut CremaCore, doc: Option<&RecipeDoc>, at: u64) {
    let json = doc.map(|d| serde_json::to_string(d).unwrap());
    let out = core.set_picked_recipe_json(json.as_deref(), at).unwrap();
    assert!(out.commands.is_empty(), "a pick writes nothing: {out:?}");
}

/// A core on an 18 g profile at 1:2, its dose scale connected.
fn on_dose_scale() -> CremaCore {
    let mut core = core();
    let daily = de1_domain::CremaProfile {
        id: "profile:daily".into(),
        dose: 18.0,
        yield_mode: de1_domain::YieldMode::Ratio,
        target_ratio: 2.0,
        ..de1_domain::blank_profile(&de1_domain::BrewDefaults::default())
    };
    let _ = core.set_desired_profile(
        Some(&daily.with_ratio_yield()),
        &de1_domain::CupChanges::default(),
        Duration::ZERO,
    );
    core.set_wall_clock(0, WALL0);
    assert!(core.connect_dose_scale("BOOKOO_SC", &[]).is_some());
    core
}

/// Hold `g` on the dose scale for 1.2 s. It never writes to the DE1.
fn hold(core: &mut CremaCore, g: f32, from: u64) {
    for i in 0..=12 {
        let out = core.on_notification(
            crate::Source::DoseScaleWeight,
            &crate::scale_trust_tests::bookoo(g),
            from + i * 100,
        );
        assert!(out.commands.is_empty(), "{:?}", out.commands);
    }
}

/// What a shot would run: its dose, where it came from, its yield.
fn shot_values(core: &CremaCore) -> (f32, Option<de1_domain::SourceNote>, f32) {
    let r = core.resolved_cup(&de1_domain::BrewDefaults::default());
    (r.dose.value, r.dose.note, r.yield_g.value)
}

const OWN: (f32, Option<de1_domain::SourceNote>, f32) = (18.0, None, 36.0);

fn ready_dose(core: &CremaCore, doc: &RecipeDoc) -> (f32, CupDoseFrom) {
    let view: de1_domain::RecipeRunView = serde_json::from_str(
        &core
            .recipe_ready_view_json(&json!({ "doc": doc }).to_string())
            .unwrap(),
    )
    .unwrap();
    let b = view.brew.unwrap();
    (b.dose_g, b.dose_from)
}

/// More beans than a shot takes, weighed for the hand brew before a Shot
/// step: the shot runs its own dose before the brew, during it and after it,
/// with hot water before the brew too.
#[test]
fn a_big_brews_beans_never_reach_the_shot_after_it() {
    let shot = json!({"id": "s_shot0001", "kind": "shot",
                      "profile": {"type": "profile", "id": "profile:daily", "name": "daily"},
                      "yieldTarget": {"mode": "ratio", "value": 2}});
    let water = json!({"id": "s_water001", "kind": "water",
                       "amount": {"mode": "grams", "value": 200}});
    for water_first in [false, true] {
        let mut d = big("recipe:two", 32.0);
        let mut steps = vec![pour("s_pour0001", 512.0), shot.clone()];
        if water_first {
            steps.insert(0, water.clone());
        }
        d.steps = doc(None, json!(steps)).steps;
        let mut core = on_dose_scale();
        pick(&mut core, Some(&d), 10);
        arm(&mut core, d, 50);
        hold(&mut core, 31.0, 100);
        assert_eq!(dose(&core), (31.0, CupDoseFrom::Scale));
        let runs = |core: &CremaCore, when: &str| {
            assert_eq!(shot_values(core), OWN, "{when}, water first {water_first}");
            assert_eq!(core.desired_target_yield(), Some(36.0), "{when}");
        };
        runs(&core, "armed");
        if water_first {
            let out = &mut crate::CoreOutput::default();
            core.recipe_rowless_started(MachineSession::Water, Duration::from_secs(2), out);
            core.recipe_rowless_completed(
                MachineSession::Water,
                Duration::from_secs(8),
                None,
                Duration::from_secs(10),
                out,
            );
            while core.take_recipe_session_change().is_some() {}
        } else {
            act(&mut core, RunActionKind::Start, 3_000);
        }
        runs(&core, "brewing");
        act(&mut core, RunActionKind::Next, 60_000);
        runs(&core, "at the shot");
        assert_eq!(dose(&core), (31.0, CupDoseFrom::Scale), "still the brew's");
    }
}

/// The pick is the user's, not the DE1 link's: a Disconnect or another DE1
/// resets the core, and the shells don't pick again.
#[test]
fn a_disconnect_keeps_the_picked_brew() {
    let d = big("recipe:two", 32.0);
    let mut core = on_dose_scale();
    pick(&mut core, Some(&d), 10);
    let _ = core.reset();
    hold(&mut core, 31.0, 100);
    assert_eq!(ready_dose(&core, &d), (31.0, CupDoseFrom::Scale));
    assert_eq!(shot_values(&core), OWN);
}

#[test]
fn a_big_brews_beans_reach_only_the_brew() {
    let d = big("recipe:two", 32.0);
    // Picked, then armed; or armed first.
    for armed_first in [false, true] {
        let mut core = on_dose_scale();
        pick(&mut core, Some(&d), 10);
        if armed_first {
            arm(&mut core, d.clone(), 50);
        }
        hold(&mut core, 31.0, 100);
        assert_eq!(ready_dose(&core, &d), (31.0, CupDoseFrom::Scale));
        assert_eq!(shot_values(&core), OWN);
        assert_eq!(core.user_session.cup.dose_reading, None);
        let view = core.dose_follow();
        assert_eq!(view.status, crate::DoseFollowStatus::Captured);
        assert_eq!((view.dose_g, view.above_range), (Some(31.0), false));
        if !armed_first {
            arm(&mut core, d.clone(), 2_000);
        }
        assert_eq!(dose(&core), (31.0, CupDoseFrom::Scale));
        assert_eq!(brew(&core).water_g, 496.0);
        // Its window makes no typed dose of it.
        let past = 40 * 60_000;
        let _ = core.on_tick(past);
        assert_eq!(core.user_session.cup.changes.dose, None);
        assert_eq!(dose(&core), (31.0, CupDoseFrom::Scale));
        act(&mut core, RunActionKind::Start, past + 100);
        act(&mut core, RunActionKind::Next, past + 60_000);
        // The next cup is the recipe's again.
        assert_eq!(dose(&core), (32.0, CupDoseFrom::Recipe));
        assert_eq!(core.user_session.cup.brew_reading, None);
        hold(&mut core, 0.0, past + 61_000);
        assert_eq!(core.dose_follow().status, crate::DoseFollowStatus::Used);
        assert_eq!(shot_values(&core), OWN);
    }
}

/// 18 g on the way to 35 g: never a dose, once the rest is on.
#[test]
fn a_pause_on_the_way_is_not_a_dose() {
    let d = big("recipe:two", 35.0);
    let mut core = on_dose_scale();
    pick(&mut core, Some(&d), 10);
    hold(&mut core, 19.0, 100);
    assert_eq!(shot_values(&core).0, 19.0);
    hold(&mut core, 35.0, 2_000);
    assert_eq!(ready_dose(&core, &d), (35.0, CupDoseFrom::Scale));
    assert_eq!(shot_values(&core), OWN, "19 g was never a dose");
    // Weighed for a shot, taken off, then the brew's beans: both stand.
    let mut core = on_dose_scale();
    pick(&mut core, Some(&d), 10);
    hold(&mut core, 19.0, 100);
    hold(&mut core, 0.0, 2_000);
    hold(&mut core, 35.0, 4_000);
    assert_eq!(ready_dose(&core, &d).0, 35.0);
    assert_eq!(shot_values(&core).0, 19.0);
    // That one's window doesn't take the brew's away.
    let _ = core.on_tick(40 * 60_000);
    assert_eq!(core.user_session.cup.changes.dose, Some(19.0));
    assert_eq!(ready_dose(&core, &d).0, 35.0);
    // A newer weigh, or a dose typed since, does.
    hold(&mut core, 0.0, 2_500_000);
    hold(&mut core, 28.0, 2_502_000);
    assert_eq!(ready_dose(&core, &d).0, 28.0);
    assert_eq!(core.user_session.cup.brew_reading, None);
    hold(&mut core, 35.0, 2_504_000);
    let at = 2_506_000;
    let _ = core.set_cup_value(
        CupField::Dose,
        Some(20.0),
        Duration::from_millis(at),
        WALL0 + at,
    );
    assert_eq!(ready_dose(&core, &d), (35.0, CupDoseFrom::Recipe));
    assert_eq!(core.dose_follow().status, crate::DoseFollowStatus::Typed);
}

#[test]
fn an_untared_cup_is_not_beans() {
    let over = |core: &mut CremaCore, g: f32, at: u64| {
        hold(core, g, at);
        assert_eq!(core.user_session.cup.brew_reading, None, "{g} g");
        assert_eq!(shot_values(core), OWN);
        core.dose_follow().above_range
    };
    // 60 g on a 40 g recipe, and on none, on a recipe that fits 30 g.
    for d in [
        Some(big("recipe:a", 40.0)),
        None,
        Some(big("recipe:b", 15.0)),
    ] {
        let mut core = on_dose_scale();
        pick(&mut core, d.as_ref(), 10);
        assert!(over(&mut core, 60.0, 100));
    }
    // On a 100 g one it is on the way there.
    let mut core = on_dose_scale();
    pick(&mut core, Some(&big("recipe:c", 100.0)), 10);
    assert!(!over(&mut core, 60.0, 100));
}

#[test]
fn a_recipe_left_or_changed_lets_its_beans_go() {
    let (d, other) = (big("recipe:two", 40.0), big("recipe:other", 40.0));
    for next in [None, Some(&other)] {
        let mut core = on_dose_scale();
        pick(&mut core, Some(&d), 10);
        hold(&mut core, 38.0, 100);
        // The same recipe again keeps them.
        pick(&mut core, Some(&d), 1_900);
        assert_eq!(ready_dose(&core, &d).0, 38.0);
        // Another one never gets them, even before the shell says so.
        assert_eq!(ready_dose(&core, &other), (40.0, CupDoseFrom::Recipe));
        pick(&mut core, next, 2_000);
        assert_eq!(core.user_session.cup.brew_reading, None);
        assert_eq!(core.dose_follow().status, crate::DoseFollowStatus::Waiting);
        pick(&mut core, Some(&d), 2_100);
        assert_eq!(ready_dose(&core, &d), (40.0, CupDoseFrom::Recipe));
        assert_eq!(shot_values(&core), OWN);
    }
    // Edited to a dose they no longer fit.
    let mut core = on_dose_scale();
    pick(&mut core, Some(&d), 10);
    hold(&mut core, 38.0, 100);
    let small = big("recipe:two", 20.0);
    pick(&mut core, Some(&small), 2_000);
    assert_eq!(ready_dose(&core, &small), (20.0, CupDoseFrom::Recipe));
}

/// The cup as the shell saved it, with no run; and an armed run's checkpoint.
#[test]
fn a_restart_keeps_the_brews_beans_for_their_recipe() {
    let d = big("recipe:two", 40.0);
    let mut old = on_dose_scale();
    pick(&mut old, Some(&d), 10);
    hold(&mut old, 38.0, 100);
    let saved = old.cup_json();
    let mut core = on_dose_scale();
    let _ = core.load_cup_json(Some(&saved), Duration::ZERO);
    assert_eq!(shot_values(&core), OWN);
    pick(&mut core, Some(&d), 10);
    assert_eq!(ready_dose(&core, &d), (38.0, CupDoseFrom::Scale));

    arm(&mut old, d, 2_000);
    let change = old.recipe_local_checkpoint(now(5_000)).unwrap();
    let revision = de1_domain::CaptureRevision {
        authority: authority(),
        lineage: "test".into(),
        revision: 1,
    };
    let checkpoint = de1_domain::CaptureCheckpoint {
        stamp: revision.clone(),
        session_json: change.session_json,
        open_run: change.open_run,
    };
    let mut core = on_dose_scale();
    core.recipe_resume_local(&checkpoint, &revision, now(6_000))
        .unwrap();
    assert_eq!(dose(&core), (38.0, CupDoseFrom::Scale));
    assert_eq!(shot_values(&core), OWN);
}

/// Beans for the brew weighed while a shot runs: that shot's weigh stays its
/// own, and the next shot has none.
#[test]
fn a_brews_beans_weighed_during_a_shot_leave_the_shot_alone() {
    let d = big("recipe:two", 40.0);
    let mut core = on_dose_scale();
    pick(&mut core, Some(&d), 10);
    hold(&mut core, 18.5, 100);
    let _ = core.on_notification(crate::Source::De1State, &[4, 5], 2_000);
    hold(&mut core, 38.0, 3_000);
    assert_eq!(core.user_session.cup.dose_reading.unwrap().g, 18.5);
    assert_eq!(ready_dose(&core, &d).0, 38.0);
    // A pause during the shot, held for the next, is taken back too.
    hold(&mut core, 0.0, 5_000);
    hold(&mut core, 20.0, 7_000);
    assert!(core.user_session.cup.held_reading.is_some());
    hold(&mut core, 39.0, 9_000);
    assert_eq!(core.user_session.cup.held_reading, None);
    assert_eq!(ready_dose(&core, &d).0, 39.0);
}
