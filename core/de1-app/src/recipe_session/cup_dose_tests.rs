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
    assert_eq!(view.brew.unwrap().dose_g, 15.0);
    weigh(&mut core, 16.5, 1_000);
    let view = ready(&core);
    assert_eq!(view.brew.unwrap().water_g, 264.0);
    let line = view.brew_dose.unwrap().line;
    assert!(line.as_deref().unwrap().contains("264 g"), "{line:?}");
    // The same words once armed, and no stepper to say them while it runs.
    arm(&mut core, v60("ratio"), 2_000);
    let armed = |core: &CremaCore| core.recipe_run_view().unwrap().brew_dose.unwrap();
    assert_eq!(armed(&core).line, line);
    act(&mut core, RunActionKind::Start, 3_000);
    assert!(!armed(&core).open);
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
    let out = core
        .set_picked_recipe_json(json.as_deref(), None, at)
        .unwrap();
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

/// Hold `g` on the dose scale for 1.2 s. It writes nothing but the dose
/// scale's own settings queries.
fn hold(core: &mut CremaCore, g: f32, from: u64) {
    for i in 0..=12 {
        let out = core.on_notification(
            crate::Source::DoseScaleWeight,
            &crate::scale_trust_tests::bookoo(g),
            from + i * 100,
        );
        assert!(
            out.commands
                .iter()
                .all(crate::dose_scale_settings_tests::is_connect_query),
            "{:?}",
            out.commands
        );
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

// ── A dose typed for the hand brew (#1215) ──────────────────────────────

fn type_dose(
    core: &mut CremaCore,
    g: Option<f32>,
    keep_water: Option<bool>,
    at: u64,
) -> Result<crate::CoreOutput, String> {
    let out = core.set_brew_dose(
        "recipe:t",
        g,
        keep_water,
        Duration::from_millis(at),
        WALL0 + at,
    );
    if let Ok(out) = &out {
        assert!(out.commands.is_empty(), "it writes nothing: {out:?}");
    }
    out
}

/// The ready card of `doc`: its dose, source, water and buttons.
fn card(core: &CremaCore, doc: &RecipeDoc) -> (f32, CupDoseFrom, f32, Vec<String>) {
    let request = json!({ "doc": doc }).to_string();
    let view = core.recipe_ready_view_json(&request).unwrap();
    let view: de1_domain::RecipeRunView = serde_json::from_str(&view).unwrap();
    shown(&view)
}

fn shown(view: &de1_domain::RecipeRunView) -> (f32, CupDoseFrom, f32, Vec<String>) {
    let d = view.brew_dose.clone().unwrap();
    let buttons = d.water_action.map(|a| a.label).into_iter();
    let water = view.brew.as_ref().unwrap().water_g;
    (d.g, d.from, water, buttons.chain(d.back_label).collect())
}

/// The chip, and the ready card's lines.
fn chip(core: &CremaCore, at: u64) -> (Option<String>, Vec<String>) {
    let view = core.cup_view(&de1_domain::CupViewRequest {
        defaults: de1_domain::BrewDefaults::default(),
        grind: None,
        now_ms: WALL0 + at,
        tz_offset_min: 0,
        temp_unit: "C".into(),
        weight_unit: "g".into(),
    });
    (view.chip, view.lines.into_iter().map(|l| l.text).collect())
}

fn words(of: &[&str]) -> Vec<String> {
    of.iter().map(|&s| s.to_owned()).collect()
}

fn to_done(core: &mut CremaCore, at: u64) {
    act(core, RunActionKind::Start, at);
    act(core, RunActionKind::Next, at + 1_000);
    act(core, RunActionKind::Next, at + 2_000);
    assert_eq!(core.recipe_run_view().unwrap().phase, RunPhase::Armed);
}

/// Typed before any run, on both kinds of recipe: the pours follow, "Keep"
/// puts the recipe's back, and "Back to" ends it. The espresso cup is as it was.
#[test]
fn a_typed_dose_is_the_ready_cards_until_back() {
    for mode in ["grams", "ratio"] {
        let mut core = on_dose_scale();
        let recipe = v60(mode);
        pick(&mut core, Some(&recipe), 0);
        type_dose(&mut core, Some(20.0), None, 1_000).unwrap();
        let typed = CupDoseFrom::Typed;
        let follows = words(&["Keep 240 g", "Back to 15 g"]);
        assert_eq!(
            card(&core, &recipe),
            (20.0, typed, 320.0, follows),
            "{mode}"
        );
        assert_eq!(
            chip(&core, 1_500),
            (Some("This cup \u{b7} 20 g".into()), vec![])
        );
        assert_eq!(shot_values(&core), OWN);

        type_dose(&mut core, Some(20.0), Some(true), 2_000).unwrap();
        // A new number keeps what was asked of the water.
        type_dose(&mut core, Some(18.0), None, 3_000).unwrap();
        let kept = words(&["Scale to 288 g", "Back to 15 g"]);
        assert_eq!(card(&core, &recipe), (18.0, typed, 240.0, kept), "{mode}");

        type_dose(&mut core, None, None, 4_000).unwrap();
        assert_eq!(
            card(&core, &recipe),
            (15.0, CupDoseFrom::Recipe, 240.0, vec![])
        );
        assert_eq!(chip(&core, 4_500), (None, vec![]));
        let _ = core.undo_cup_end(Duration::from_millis(5_000));
        assert_eq!(card(&core, &recipe).0, 18.0);
    }
}

#[test]
fn the_newest_of_the_typed_dose_and_the_weigh_wins() {
    let mut core = core();
    let recipe = v60("grams");
    pick(&mut core, Some(&recipe), 0);
    type_dose(&mut core, Some(20.0), None, 1_000).unwrap();
    weigh(&mut core, 16.2, 2_000);
    // The weighed rule comes with it: a grams recipe keeps its water.
    let weighed = (16.2, CupDoseFrom::Scale, 240.0, vec![]);
    assert_eq!(card(&core, &recipe), weighed);
    assert_eq!(chip(&core, 2_500), (None, vec![]));
    type_dose(&mut core, Some(20.0), None, 3_000).unwrap();
    let over = words(&["Keep 240 g", "Back to 16.2 g weighed"]);
    assert_eq!(
        card(&core, &recipe),
        (20.0, CupDoseFrom::Typed, 320.0, over)
    );
    // The recipe's own dose is a change too while a weigh is under it.
    type_dose(&mut core, Some(15.0), None, 4_000).unwrap();
    assert_eq!(card(&core, &recipe).0, 15.0);
    type_dose(&mut core, None, None, 5_000).unwrap();
    assert_eq!(card(&core, &recipe), weighed);
}

/// Once the hand steps begin the pours made were for the old total.
#[test]
fn a_typed_dose_locks_at_the_first_hand_step_and_ends_at_done() {
    let mut core = core();
    let recipe = v60("grams");
    pick(&mut core, Some(&recipe), 0);
    type_dose(&mut core, Some(20.0), None, 1_000).unwrap();
    arm(&mut core, recipe.clone(), 2_000);
    let pours = |core: &CremaCore| {
        let view = core.recipe_run_view().unwrap();
        let of = |s: &de1_domain::StepView| s.primary.clone();
        view.steps.iter().filter_map(of).collect::<Vec<_>>()
    };
    assert_eq!(pours(&core), ["to 80 g", "to 320 g"]);
    act(&mut core, RunActionKind::Start, 3_000);
    let locked = Err(de1_domain::BREW_DOSE_LOCKED.to_owned());
    for (g, keep) in [(Some(18.0), None), (Some(20.0), Some(true)), (None, None)] {
        assert_eq!(type_dose(&mut core, g, keep, 3_500), locked);
    }
    let dose = core.recipe_run_view().unwrap().brew_dose.unwrap();
    assert!(!dose.open);
    let line = "Coffee 20 g \u{b7} typed for this cup";
    assert_eq!(dose.locked_line.as_deref(), Some(line));
    assert_eq!(chip(&core, 3_600), (None, vec![]));

    act(&mut core, RunActionKind::Next, 4_000);
    let RecipeHandChange::Checkpoint { change, .. } = act(&mut core, RunActionKind::Next, 5_000)
    else {
        panic!("closed");
    };
    let record = change
        .events
        .iter()
        .find_map(|e| match e {
            de1_domain::RunEvent::Closed(c) => Some(&c.record),
            _ => None,
        })
        .expect("a record");
    let brew = record.resolved_brew.as_ref().unwrap();
    assert_eq!((brew.dose_g, brew.dose_from), (20.0, CupDoseFrom::Typed));
    assert_eq!(brew.water_g, 320.0);
    // The next cup is the recipe's, and says so with its own Save.
    assert_eq!(pours(&core), ["to 60 g", "to 240 g"]);
    let back = words(&["Back to 15 g dose for next cup"]);
    assert_eq!(chip(&core, 5_500), (None, back));
    // Its Save brings the dose back and writes it, as a profile's does.
    assert_eq!(core.recipe_quick_save(&recipe), None);
    let _ = core.undo_cup_end(Duration::from_millis(6_000));
    assert_eq!(pours(&core), ["to 80 g", "to 320 g"]);
    let plan = core.recipe_quick_save(&recipe).expect("Save");
    assert_eq!(plan.doc["brew"]["doseG"], json!(20.0));
}

/// A typed dose a weigh replaced is over: nothing speaks of it later.
#[test]
fn a_replaced_typed_dose_ends_unsaid() {
    let recipe = v60("grams");
    let typed_then_weighed = || {
        let mut core = core();
        pick(&mut core, Some(&recipe), 0);
        type_dose(&mut core, Some(20.0), None, 1_000).unwrap();
        weigh(&mut core, 16.2, 2_000);
        core
    };
    let mut core = typed_then_weighed();
    arm(&mut core, recipe.clone(), 3_000);
    to_done(&mut core, 4_000);
    assert_eq!(chip(&core, 7_000), (None, vec![]));

    let mut core = typed_then_weighed();
    let json = serde_json::to_string(&big("recipe:other", 30.0)).unwrap();
    let out = core
        .set_picked_recipe_json(Some(&json), None, 3_000)
        .unwrap();
    let ended = |e: &crate::Event| matches!(e, crate::Event::CupEnded { .. });
    assert!(!out.events.iter().any(ended), "{:?}", out.events);
}

/// The recipe's id says whose it is; another pick ends it, with Undo.
#[test]
fn a_typed_dose_is_one_recipes_only() {
    let mut core = core();
    let other = big("recipe:other", 30.0);
    pick(&mut core, Some(&other), 0);
    let refused = Err(de1_domain::BREW_DOSE_OTHER_RECIPE.to_owned());
    assert_eq!(type_dose(&mut core, Some(20.0), None, 500), refused);
    let recipe = v60("grams");
    pick(&mut core, Some(&recipe), 1_000);
    for g in [0.0, 201.0, f32::NAN] {
        assert!(type_dose(&mut core, Some(g), None, 1_500).is_err());
    }
    type_dose(&mut core, Some(20.0), None, 2_000).unwrap();
    let json = serde_json::to_string(&other).unwrap();
    let out = core
        .set_picked_recipe_json(Some(&json), None, 3_000)
        .unwrap();
    assert!(out.events.iter().any(|e| matches!(
        e,
        crate::Event::CupEnded { brew_g: Some(g), .. } if *g == 20.0
    )));
    assert_eq!(card(&core, &other).0, 30.0);
    // The shell's Undo picks the recipe back too, after or before.
    let _ = core.undo_cup_end(Duration::from_millis(3_500));
    pick(&mut core, Some(&recipe), 4_000);
    assert_eq!(card(&core, &recipe).0, 20.0);
}

#[test]
fn a_relaunch_keeps_a_typed_dose_and_whether_its_water_was_kept() {
    let mut core = core();
    let recipe = v60("grams");
    pick(&mut core, Some(&recipe), 0);
    type_dose(&mut core, Some(20.0), Some(true), 1_000).unwrap();
    let before = card(&core, &recipe);
    let mut next = CremaCore::new();
    let _ = next.load_cup_json(Some(&core.cup_json()), Duration::ZERO);
    pick(&mut next, Some(&recipe), 10);
    assert_eq!(card(&next, &recipe), before);
}

/// A typed dose uses no weigh: the beans on the scale stay the shot's.
#[test]
fn a_weigh_under_a_typed_dose_is_left_for_the_shot() {
    let shot = json!({"id": "s_shot0001", "kind": "shot",
                      "profile": {"type": "profile", "id": "profile:daily", "name": "daily"}});
    let steps = json!([pour("s_pour0001", 240.0), shot]);
    let brew = json!({"method": "pourover", "doseG": 15, "water": {"mode": "grams", "value": 240}});
    let recipe = doc(Some(brew), steps);
    for typed in [false, true] {
        let mut core = core();
        pick(&mut core, Some(&recipe), 0);
        weigh(&mut core, 16.2, 1_000);
        if typed {
            type_dose(&mut core, Some(20.0), None, 2_000).unwrap();
        }
        arm(&mut core, recipe.clone(), 3_000);
        act(&mut core, RunActionKind::Start, 4_000);
        let spent = core.user_session.cup.dose_reading.unwrap().spent;
        assert_eq!(spent, !typed);
    }
}

/// Behind a Shot step a weigh is the shot's, but a typed number says whose it
/// is: open until the first hand step.
#[test]
fn a_brew_behind_a_shot_takes_a_typed_dose_and_no_weigh() {
    let shot = json!({"id": "s_shot0001", "kind": "shot",
                      "profile": {"type": "profile", "id": "profile:daily", "name": "daily"}});
    let brew = json!({"method": "pourover", "doseG": 15, "water": {"mode": "grams", "value": 240}});
    let recipe = doc(Some(brew), json!([shot, pour("s_pour0001", 240.0)]));
    let mut core = core();
    pick(&mut core, Some(&recipe), 0);
    type_dose(&mut core, Some(20.0), None, 1_000).unwrap();
    weigh(&mut core, 18.0, 2_000);
    let follows = words(&["Keep 240 g", "Back to 15 g"]);
    assert_eq!(
        card(&core, &recipe),
        (20.0, CupDoseFrom::Typed, 320.0, follows)
    );
    let view = core.recipe_ready_view_json(&json!({ "doc": recipe }).to_string());
    assert!(view.unwrap().contains("Pour-over dose"));
}

/// Save makes the recipe the cup, with no run armed too, and changes nothing
/// of this one; its Undo neither. A later edit of the recipe stands.
#[test]
fn saving_a_typed_dose_leaves_the_cup_as_it_is() {
    for keep in [false, true] {
        let mut core = core();
        let recipe = v60("grams");
        pick(&mut core, Some(&recipe), 0);
        assert_eq!(core.recipe_quick_save(&recipe), None);
        type_dose(&mut core, Some(20.0), Some(keep), 1_000).unwrap();
        let before = card(&core, &recipe);
        let plan = core.recipe_quick_save(&recipe).unwrap();
        assert!(plan.changed && !plan.copy);
        let saved = RecipeDoc::from_value(plan.doc).unwrap();
        pick(&mut core, Some(&saved), 2_000);
        let after = card(&core, &saved);
        let own = CupDoseFrom::Recipe;
        assert_eq!(after, (before.0, own, before.2, vec![]), "kept: {keep}");
        assert_eq!(chip(&core, 2_500), (None, vec![]));
        assert_eq!(core.recipe_quick_save(&saved), None);

        pick(&mut core, Some(&recipe), 3_000);
        assert_eq!(card(&core, &recipe), before);

        pick(&mut core, Some(&saved), 4_000);
        let mut edited = saved.clone();
        edited.brew.as_mut().unwrap().dose_g = 22.0;
        pick(&mut core, Some(&edited), 5_000);
        assert_eq!(card(&core, &edited).0, 22.0);
    }
}

/// A run armed before the Save runs on its own copy, as this cup.
#[test]
fn an_armed_run_makes_the_same_cup_after_a_save() {
    let mut core = core();
    let recipe = v60("grams");
    pick(&mut core, Some(&recipe), 0);
    arm(&mut core, recipe.clone(), 500);
    type_dose(&mut core, Some(20.0), None, 1_000).unwrap();
    let before = brew(&core);
    let plan = core.recipe_quick_save(&recipe).unwrap();
    let saved = RecipeDoc::from_value(plan.doc).unwrap();
    let cup = serde_json::from_value(plan.cup).unwrap();
    let facts = RecipeFacts::default();
    core.recipe_saved(
        saved.clone(),
        Default::default(),
        &facts,
        &cup,
        false,
        now(2_000),
    )
    .unwrap();
    pick(&mut core, Some(&saved), 2_100);
    assert_eq!(brew(&core), before);
    let (_, from, _, buttons) = shown(&core.recipe_run_view().unwrap());
    assert_eq!((from, buttons), (CupDoseFrom::Recipe, vec![]));
    to_done(&mut core, 3_000);
    assert_eq!(chip(&core, 6_000), (None, vec![]));
    let next = brew(&core);
    let own = (20.0, CupDoseFrom::Recipe, 320.0);
    assert_eq!((next.dose_g, next.dose_from, next.water_g), own);
}

/// The owner's second answer: Save on a built-in is the person's own copy.
#[test]
fn a_built_in_is_saved_as_a_copy() {
    let builtin = de1_domain::builtin_recipe_docs()[0].clone();
    let mut core = core();
    pick(&mut core, Some(&builtin), 0);
    assert_eq!(core.recipe_quick_save(&builtin), None);
    let at = Duration::from_millis(1_000);
    core.set_brew_dose(&builtin.id, Some(20.0), None, at, WALL0)
        .unwrap();
    let recipe = core.recipe_quick_save(&builtin).unwrap();
    assert!(recipe.copy);
    let water = &recipe.doc["brew"]["water"]["value"];
    assert_eq!(water, &json!(333.0));
    let plan = de1_domain::quick_save_plan(&de1_domain::QuickSaveInput {
        recipe: Some(recipe),
        ..Default::default()
    });
    assert!(plan.enabled && plan.needs_name);
    assert_eq!(plan.label, "Save copy\u{2026}");
    assert_eq!(plan.copy_name_seed, format!("{} (copy)", builtin.name));
}

/// A paired remote types the dose of the run it shows (`setBrewDose`): the
/// same rule and the same words as on the hub, never from a late or stale tap.
#[test]
fn a_remote_types_the_dose_of_the_hubs_run() {
    let water = json!({"id": "s_water0001", "kind": "water", "volumeMl": 200});
    let mut recipe = serde_json::to_value(v60("grams")).unwrap();
    let steps = recipe["steps"].as_array_mut().unwrap();
    steps.insert(0, water);
    let recipe = RecipeDoc::from_value(recipe).unwrap();
    let mut core = core();
    pick(&mut core, Some(&recipe), 900);
    arm(&mut core, recipe, 1_000);
    let ask = |core: &mut CremaCore, run: Option<&str>, value: &str, at: u64, age: u64| {
        let own = core.recipe_run_view().unwrap().run_id.unwrap();
        let run = run.unwrap_or(&own);
        let args = format!("{run},s_water0001,{value},{}", at - age);
        match core.hub_apply_relay_command("setBrewDose", &args, now(at), None, None) {
            Ok(RecipeHandChange::Checkpoint { .. }) => Ok(()),
            Err(super::RecipeActionError::Refused(why)) => Err(why),
            other => panic!("{other:?}"),
        }
    };
    let made = |core: &CremaCore| (brew(core).dose_g, brew(core).water_g);

    assert_eq!(ask(&mut core, None, "200", 5_000, 0), Ok(()));
    assert_eq!(made(&core), (20.0, 320.0));
    assert_eq!(ask(&mut core, None, "200keep", 6_000, 0), Ok(()));
    assert_eq!(made(&core), (20.0, 240.0));
    // The water stays kept while the dose changes, until told to scale.
    assert_eq!(ask(&mut core, None, "180", 7_000, 0), Ok(()));
    assert_eq!(made(&core), (18.0, 240.0));
    for (run, value, age, why) in [
        (None, "210", 3_001, "That tap came too late"),
        (Some("run:other"), "210", 0, de1_domain::MOVED_ON),
        (None, "9", 0, "The coffee can be 1 to 200 g"),
    ] {
        assert_eq!(ask(&mut core, run, value, 12_000, age), Err(why.to_owned()));
        assert_eq!(made(&core), (18.0, 240.0), "{why}");
    }
    assert_eq!(ask(&mut core, None, "reset", 13_000, 0), Ok(()));
    assert_eq!(made(&core), (15.0, 240.0));

    // A recipe that doesn't use the DE1 isn't on the remote (O1).
    let mut core = self::core();
    arm(&mut core, v60("grams"), 1_000);
    let moved_on = Err(de1_domain::MOVED_ON.to_owned());
    assert_eq!(ask(&mut core, None, "200", 5_000, 0), moved_on);
}
