//! "Update … from this" (`recipes-unified.md` §4.6): the differences a run
//! offers, which start ticked, and the edit the ticked ones make.

use std::time::Duration;

use de1_domain::{
    AsRunShot, CompletedShot, CremaProfile, CupChanges, CupDoseFrom, DeviceRole, DoseProvenance,
    DoseSource, EditRefusal, RecipeDoc, RecipeFacts, RecipeRun, RecipeUpdateDiff, ResolveCup,
    RunAction, RunActionKind, RunArm, RunEvent, RunNow, RunReading, RunRecord, ShotCaptureContext,
    ShotRecord, ShotSelections, StepKind, TimedSample, ViewUnits, apply_recipe_update,
    assemble_stored_shot, blank_profile, effective_crema_profile, recipe_edit, recipe_update_diff,
    resolve_steps,
};
use serde_json::{Value, json};

const SHOT: &str = "s_shot0001";

fn doc(steps: Value, brew: Value) -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:example", "name": "Example", "steps": steps, "brew": brew,
        "createdAt": 1, "updatedAt": 1
    }))
    .unwrap()
}

/// A shot (18 g, `target`), 130 g of milk, water and a timed steam.
fn drink(target: Value) -> RecipeDoc {
    doc(
        json!([
            {"id": SHOT, "kind": "shot",
             "profile": {"type": "profile", "id": "p", "name": "Example profile"},
             "doseG": 18, "yieldTarget": target},
            {"id": "s_steam001", "kind": "steam", "milkG": 130, "steamS": 25},
            {"id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": 3}},
            {"id": "s_steam002", "kind": "steam", "steamS": 10}
        ]),
        Value::Null,
    )
}

fn grams(g: f32) -> Value {
    json!({"mode": "grams", "value": g})
}

fn ratio(x: f32) -> Value {
    json!({"mode": "ratio", "value": x})
}

fn run_of(doc: &RecipeDoc, parts: Value) -> RunRecord {
    RunRecord::from_value(json!({
        "id": "run:1", "recipeId": doc.id, "recipeName": doc.name, "recipe": doc,
        "startedAt": 1, "endedAt": 2, "status": "complete", "parts": parts
    }))
    .unwrap()
}

fn shot_part() -> Value {
    json!({"kind": "shot", "stepId": SHOT, "status": "done", "shotId": "shot:1"})
}

fn sample() -> TimedSample {
    serde_json::from_value(json!({"elapsed": 250, "sample": {
        "sampleTime": 0, "groupPressure": 9.0, "groupFlow": 2.0, "mixTemp": 92.0,
        "headTemp": 93.0, "setMixTemp": 92.0, "setHeadTemp": 93.0, "setGroupPressure": 9.0,
        "setGroupFlow": 0.0, "frameNumber": 0, "steamTemp": 140.0
    }}))
    .unwrap()
}

/// The history row of `doc`'s shot, built as a real capture is: the step's
/// values in the profile, this cup's changes over them.
fn row(doc: &RecipeDoc, cup: CupChanges, dose: DoseSource, poured: f32) -> Value {
    let StepKind::Shot(step) = &doc.steps[0].kind else {
        panic!("a Shot step");
    };
    let mut profile: CremaProfile = blank_profile(&Default::default());
    profile.name = "Example profile".into();
    profile.dose = 17.0;
    profile.yield_out = 40.0;
    let body = effective_crema_profile(&profile, &step.cup_changes(&profile));
    let shot = CompletedShot {
        record: ShotRecord {
            duration: Duration::from_secs(30),
            samples: vec![sample()],
        },
        as_run: Some(AsRunShot {
            profile: body,
            qc: cup,
        }),
        profile_title: None,
        stop_reason: None,
        stopped_by_user: false,
        stop_target_g: None,
        step_skips: None,
        first_step_guard: false,
        final_weight: Some(poured),
        estimated_weight: None,
        stop_on_weight: true,
        auto_tare: true,
        selections: ShotSelections::default(),
        grinder_observed: None,
        flow_multiplier: None,
        estimate_model_shots: None,
        dose: Some(DoseProvenance {
            source: dose,
            weighed: None,
        }),
    };
    let ctx = ShotCaptureContext {
        id: Some("shot:1".into()),
        ..ShotCaptureContext::default()
    };
    serde_json::from_str(&serde_json::to_string(&assemble_stored_shot(shot, ctx).unwrap()).unwrap())
        .unwrap()
}

fn diff(doc: &RecipeDoc, run: &RunRecord, shots: &[Value]) -> RecipeUpdateDiff {
    recipe_update_diff(doc, run, shots, &ViewUnits::default()).unwrap()
}

/// `(label, from, to, ticked)`.
fn rows(d: &RecipeUpdateDiff) -> Vec<(&str, &str, &str, bool)> {
    d.rows
        .iter()
        .map(|r| (&*r.label, &*r.from, &*r.to, r.default_ticked))
        .collect()
}

fn apply(doc: &RecipeDoc, d: &RecipeUpdateDiff, ticked: &[bool]) -> de1_domain::RecipeEditResult {
    apply_recipe_update(
        doc.clone(),
        d,
        ticked,
        &RecipeFacts::default(),
        &ViewUnits::default(),
    )
    .unwrap()
}

#[test]
fn a_yield_the_person_set_is_ticked_and_the_pour_is_not() {
    for (target, cup, from, to) in [
        (
            grams(36.0),
            CupChanges {
                yield_g: Some(45.0),
                ..Default::default()
            },
            "36 g",
            "45 g",
        ),
        (
            grams(36.0),
            CupChanges {
                ratio: Some(2.5),
                ..Default::default()
            },
            "36 g",
            "1:2.5",
        ),
        (
            ratio(2.0),
            CupChanges {
                ratio: Some(2.5),
                ..Default::default()
            },
            "1:2",
            "1:2.5",
        ),
        (
            ratio(2.0),
            CupChanges {
                yield_g: Some(45.0),
                ..Default::default()
            },
            "1:2",
            "45 g",
        ),
    ] {
        let recipe = drink(target);
        let run = run_of(&recipe, json!([shot_part()]));
        let shot = row(&recipe, cup, DoseSource::Profile, 45.6);
        let d = diff(&recipe, &run, &[shot]);
        assert_eq!(rows(&d), [("Yield", from, to, true)]);
        // The drawn row shows what was poured when nothing was set.
        let shot = row(&recipe, CupChanges::default(), DoseSource::Profile, 38.3);
        let d = diff(&recipe, &run, &[shot]);
        let poured = if from == "36 g" { "38.3 g" } else { "1:2.1" };
        assert_eq!(rows(&d), [("Yield", from, poured, false)]);
    }
}

/// A weighed dose moves a ratio recipe's grams: not the person's target.
#[test]
fn a_weighed_dose_ticks_nothing() {
    for target in [grams(36.0), ratio(2.0)] {
        let recipe = drink(target);
        let run = run_of(&recipe, json!([shot_part()]));
        for source in [DoseSource::Scale, DoseSource::Typed] {
            let cup = CupChanges {
                dose: Some(19.0),
                ..Default::default()
            };
            let d = diff(&recipe, &run, &[row(&recipe, cup, source, 38.0)]);
            assert_eq!(rows(&d)[0], ("Dose", "18 g", "19 g", false));
            assert!(d.rows.iter().all(|r| !r.default_ticked), "{d:?}");
        }
    }
}

/// Not every build keeps the yield's mode on a row: the grams of the recipe's
/// own ratio aren't the person's change.
#[test]
fn a_ratio_stored_as_grams_is_not_a_change() {
    let recipe = drink(ratio(2.0));
    let run = run_of(&recipe, json!([shot_part()]));
    for (dose, asked, ticked) in [
        (json!(18.2), 36.4, false),
        // The recipe's own 18 g set it; the cup was weighed after.
        (json!(19.0), 36.0, false),
        (json!(null), 36.0, false),
        (json!(18.2), 45.0, true),
    ] {
        let shot = json!({"id": "shot:1", "yieldTarget": asked, "metadata": {"dose": dose, "yieldOut": 45.0}});
        let d = diff(&recipe, &run, &[shot]);
        assert_eq!(d.rows.iter().any(|r| r.default_ticked), ticked, "{d:?}");
    }
}

/// The recipe follows its profile's yield: the record can't say whether the
/// cup's target is the profile's or the person's.
#[test]
fn a_target_with_no_recipe_value_to_compare_is_never_ticked() {
    let recipe = drink(Value::Null);
    let run = run_of(&recipe, json!([shot_part()]));
    let cup = CupChanges {
        yield_g: Some(45.0),
        ..Default::default()
    };
    let d = diff(
        &recipe,
        &run,
        &[row(&recipe, cup, DoseSource::Profile, 46.0)],
    );
    assert_eq!(rows(&d), [("Yield", "the profile’s", "46 g", false)]);
    assert_eq!(d.rows[0].note, "as poured; the target was 45 g");
}

#[test]
fn an_edit_made_since_the_run_is_not_ticked_away() {
    let asked = drink(grams(36.0));
    let run = run_of(&asked, json!([shot_part()]));
    let cup = CupChanges {
        yield_g: Some(45.0),
        ..Default::default()
    };
    let shot = row(&asked, cup, DoseSource::Profile, 45.0);
    let d = diff(&drink(grams(40.0)), &run, std::slice::from_ref(&shot));
    assert_eq!(rows(&d), [("Yield", "40 g", "45 g", false)]);
    // Already what this cup asked for.
    assert!(diff(&drink(grams(45.0)), &run, &[shot]).rows.is_empty());
}

#[test]
fn what_was_measured_is_offered_unticked() {
    let recipe = drink(grams(36.0));
    let run = run_of(
        &recipe,
        json!([
            {"kind": "steam", "stepId": "s_steam001", "status": "done", "weighedG": 150.4, "ranS": 31},
            {"kind": "water", "stepId": "s_water001", "status": "redone", "askedG": 108, "measuredG": 119},
            {"kind": "steam", "stepId": "s_steam002", "status": "done", "weighedG": 90, "ranS": 12.2}
        ]),
    );
    let d = diff(&recipe, &run, &[]);
    assert_eq!(
        rows(&d),
        [
            ("Milk", "130 g", "150 g", false),
            ("Water", "× 3 the shot", "× 3.3 the shot", false),
            ("Steam time", "10 s", "12 s", false),
        ]
    );
    assert!(d.note.as_deref().unwrap().contains("nothing is ticked"));
}

/// Milk or a time the person set for the cup starts ticked, with what they set
/// and not what was weighed; only a weigh stays unticked, and so does a value
/// the recipe has moved on from.
#[test]
fn a_steam_step_set_for_the_cup_is_ticked() {
    let recipe = drink(grams(36.0));
    let milk = |target: f32| {
        json!({"kind": "steam", "stepId": "s_steam001", "status": "done", "targetG": target,
               "weighedG": 152.2, "setS": 34, "timeSource": "weighed", "ranS": 34})
    };
    let timed = |source: &str| {
        json!({"kind": "steam", "stepId": "s_steam002", "status": "done", "setS": 15,
               "timeSource": source, "ranS": 13.8})
    };
    let run = run_of(&recipe, json!([milk(150.0), timed("typed")]));
    let d = diff(&recipe, &run, &[]);
    assert_eq!(
        rows(&d),
        [
            ("Milk", "130 g", "150 g", true),
            ("Steam time", "10 s", "15 s", true),
        ]
    );
    assert!(d.rows.iter().all(|r| r.note == "you set it for this cup"));
    let made = apply(&recipe, &d, &[true, true]).doc;
    assert!(diff(&made, &run, &[]).rows.is_empty(), "it says so already");

    // Edited since the run.
    let mut edited = serde_json::to_value(&recipe).unwrap();
    for step in edited["steps"].as_array_mut().unwrap() {
        match step["id"].as_str().unwrap() {
            "s_steam001" => step["milkG"] = json!(140),
            "s_steam002" => step["steamS"] = json!(12),
            _ => {}
        }
    }
    let edited = RecipeDoc::from_value(edited).unwrap();
    assert_eq!(
        rows(&diff(&edited, &run, &[])),
        [
            ("Milk", "140 g", "150 g", false),
            ("Steam time", "12 s", "15 s", false),
        ]
    );

    // Nothing was set: what was weighed and how long it ran, as before.
    let run = run_of(&recipe, json!([milk(130.0), timed("step")]));
    assert_eq!(
        rows(&diff(&recipe, &run, &[])),
        [
            ("Milk", "130 g", "152 g", false),
            ("Steam time", "10 s", "14 s", false),
        ]
    );
}

/// A step that names no time steams for the machine's: seconds set for the cup
/// can go on the recipe.
#[test]
fn a_time_set_on_a_step_with_none_is_offered() {
    let mut recipe = serde_json::to_value(drink(grams(36.0))).unwrap();
    for step in recipe["steps"].as_array_mut().unwrap() {
        if step["id"] == "s_steam002" {
            step.as_object_mut().unwrap().remove("steamS");
        }
    }
    let recipe = RecipeDoc::from_value(recipe).unwrap();
    let part = |source: &str| {
        run_of(
            &recipe,
            json!([{"kind": "steam", "stepId": "s_steam002", "status": "done", "setS": 15,
                    "timeSource": source, "ranS": 13.8}]),
        )
    };
    let d = diff(&recipe, &part("typed"), &[]);
    assert_eq!(
        rows(&d),
        [("Steam time", "the machine\u{2019}s", "15 s", true)]
    );
    assert!(diff(&recipe, &part("machine"), &[]).rows.is_empty());
}

/// A step that didn't finish, a shot on another profile, a row that is gone
/// and a number that isn't one say nothing about the recipe.
#[test]
fn nothing_is_offered_from_what_did_not_run() {
    let recipe = drink(grams(36.0));
    let cup = CupChanges {
        yield_g: Some(45.0),
        ..Default::default()
    };
    let shot = row(&recipe, cup, DoseSource::Scale, 45.0);
    let mut early = shot_part();
    early["previousProfile"] = json!(true);
    for status in ["skipped", "unconfirmed", "notRun"] {
        let parts = json!([
            {"kind": "shot", "stepId": SHOT, "status": status, "shotId": "shot:1"},
            {"kind": "steam", "stepId": "s_steam001", "status": status, "weighedG": 150}
        ]);
        assert!(
            diff(
                &recipe,
                &run_of(&recipe, parts),
                std::slice::from_ref(&shot)
            )
            .rows
            .is_empty()
        );
    }
    let run = run_of(&recipe, json!([early]));
    assert!(diff(&recipe, &run, &[shot]).rows.is_empty());
    let run = run_of(&recipe, json!([shot_part()]));
    assert!(diff(&recipe, &run, &[]).rows.is_empty());
    let bad =
        json!({"id": "shot:1", "yieldTarget": 1e300, "metadata": {"dose": -1, "yieldOut": 0}});
    let d = diff(&recipe, &run, &[bad]);
    assert!(d.rows.is_empty() && d.note.is_none(), "{d:?}");
}

#[test]
fn another_recipes_run_is_refused() {
    let recipe = drink(grams(36.0));
    let mut run = run_of(&recipe, json!([]));
    run.recipe_id = "recipe:other".into();
    assert!(recipe_update_diff(&recipe, &run, &[], &ViewUnits::default()).is_err());
}

/// Only the ticked rows are written, as one edit that Undo takes back whole;
/// a run already armed keeps its own copy.
#[test]
fn applying_is_one_edit_of_the_ticked_rows() {
    let mut raw = serde_json::to_value(drink(grams(36.0))).unwrap();
    raw["fromANewerCrema"] = json!({"kept": true});
    let recipe = RecipeDoc::from_value(raw).unwrap();
    let armed = RecipeRun::arm(recipe.clone(), RunArm::default(), "run:2".into(), at(0));
    let run = run_of(
        &recipe,
        json!([shot_part(), {"kind": "steam", "stepId": "s_steam001", "status": "done", "weighedG": 150}]),
    );
    let cup = CupChanges {
        yield_g: Some(45.0),
        dose: Some(18.4),
        ..Default::default()
    };
    let d = diff(&recipe, &run, &[row(&recipe, cup, DoseSource::Scale, 45.0)]);
    assert_eq!(
        rows(&d),
        [
            ("Dose", "18 g", "18.4 g", false),
            ("Yield", "36 g", "45 g", true),
            ("Milk", "130 g", "150 g", false),
        ]
    );
    let out = apply(&recipe, &d, &[false, true, true]);
    let saved = serde_json::to_value(&out.doc).unwrap();
    assert_eq!(saved["steps"][0]["doseG"], 18.0);
    assert_eq!(saved["steps"][0]["yieldTarget"], grams(45.0));
    assert_eq!(saved["steps"][1]["milkG"], 150.0);
    assert_eq!(saved["fromANewerCrema"], json!({"kept": true}));
    assert_eq!(saved["updatedAt"], 1);
    let back = recipe_edit(
        out.doc,
        out.undo.unwrap(),
        &RecipeFacts::default(),
        &ViewUnits::default(),
    );
    assert_eq!(back.doc, recipe);
    assert_eq!(armed.doc(), &recipe);

    assert!(apply(&recipe, &d, &[false; 3]).undo.is_none(), "no change");
    let facts = RecipeFacts::default();
    let units = ViewUnits::default();
    assert!(apply_recipe_update(recipe.clone(), &d, &[true], &facts, &units).is_err());
    // A ticked step is gone: none of it is written.
    let mut gone = recipe.clone();
    gone.steps.remove(1);
    let out = apply(&gone, &d, &[true; 3]);
    assert_eq!(out.refused, Some(EditRefusal::NoSuchStep));
    assert_eq!(out.doc, gone);
}

fn at(ms: u64) -> RunNow {
    RunNow {
        mono_ms: ms,
        wall_ms: 1_700_000_000_000 + ms,
    }
}

fn v60(water: Value) -> RecipeDoc {
    doc(
        json!([
            {"id": "s_bloom001", "kind": "bloom", "durationS": 45, "target": {"mode": "total", "g": 45}},
            {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 150}},
            {"id": "s_pour0002", "kind": "pour", "target": {"mode": "total", "g": 240}},
            {"id": "s_draw0001", "kind": "drawdown", "durationS": 105, "advance": "manual"}
        ]),
        json!({"method": "pourover", "doseG": 15, "water": water}),
    )
}

/// A hand brew run by the real runner with a 16.5 g dose, 4 g over on every
/// pour and 109 s of drawdown, as its close records it.
fn brewed(recipe: &RecipeDoc, dose_from: CupDoseFrom) -> RunRecord {
    let cup = ResolveCup {
        dose_g: Some(16.5),
        dose_from,
        ..Default::default()
    };
    brewed_with(recipe, cup)
}

fn brewed_with(recipe: &RecipeDoc, cup: ResolveCup) -> RunRecord {
    let arm = RunArm {
        cup,
        ..Default::default()
    };
    let mut run = RecipeRun::arm(recipe.clone(), arm, "run:1".into(), at(0));
    let act = |run: &mut RecipeRun, action, ms| {
        let step_id = run.current_index().map(|i| run.doc().steps[i].id.clone());
        let run_id = run.run_id().to_owned();
        run.action(
            &RunAction {
                run_id,
                step_id,
                action,
            },
            at(ms),
        )
    };
    act(&mut run, RunActionKind::Start, 0);
    let mut ms = 0;
    let mut closed = None;
    for g in [54.0, 169.0, 268.0] {
        let here = run.current_index();
        run.reading(
            &RunReading {
                role: DeviceRole::CupScale,
                weight_g: g,
                flow_g_s: None,
            },
            at(ms + 10_000),
        );
        ms += 45_000;
        run.tick(at(ms));
        if run.current_index() == here {
            act(&mut run, RunActionKind::Next, ms);
        }
    }
    // The last pour ended on its weight, 35 s before `ms`.
    for e in act(&mut run, RunActionKind::Next, ms - 35_000 + 109_000) {
        if let RunEvent::Closed(c) = e {
            closed = Some(c);
        }
    }
    let mut closed = closed.expect("the last step closes the run");
    closed.live_brew_draft(&ShotSelections::default()).unwrap();
    serde_json::from_str(&serde_json::to_string(&closed.record).unwrap()).unwrap()
}

#[test]
fn a_hand_brews_typed_dose_is_ticked_and_a_weighed_one_is_not() {
    let recipe = v60(ratio(16.0));
    for (from, ticked) in [(CupDoseFrom::Typed, true), (CupDoseFrom::Scale, false)] {
        let d = diff(&recipe, &brewed(&recipe, from), &[]);
        assert_eq!(
            rows(&d),
            [
                ("Coffee", "15 g", "16.5 g", ticked),
                ("Bloom", "45 g", "49 g", false),
                ("Pour · step 2", "150 g", "154 g", false),
                ("Pour · step 3", "240 g", "244 g", false),
                ("Drawdown", "about 1:45", "about 1:49", false),
            ]
        );
        assert_eq!(d.rows[1].note, "reached 54 g ÷ 1.1");
    }
    let d = diff(&recipe, &brewed(&recipe, CupDoseFrom::Recipe), &[]);
    assert!(d.rows.iter().all(|r| r.label != "Coffee"));
}

/// The recipe with the dose taken asks for what this cup was asked for: its
/// totals move with the dose, a ticked one too. A weighed dose in grams mode,
/// or a typed one with the water kept, moves none.
#[test]
fn a_new_dose_takes_the_pours_with_it_when_they_followed_it() {
    let totals = |d: &RecipeDoc| -> Vec<f32> {
        resolve_steps(d, &ResolveCup::default())
            .steps
            .iter()
            .filter_map(|s| s.target.map(|t| t.g))
            .collect()
    };
    let recipe = v60(ratio(16.0));
    let d = diff(&recipe, &brewed(&recipe, CupDoseFrom::Typed), &[]);
    let dose = apply(&recipe, &d, &[true, false, false, false, false]);
    assert_eq!(totals(&dose.doc), [50.0, 165.0, 264.0]);
    let bloom = apply(&recipe, &d, &[true, true, false, false, false]);
    assert_eq!(totals(&bloom.doc), [54.0, 165.0, 264.0]);
    let only = apply(&recipe, &d, &[false, true, false, false, false]);
    assert_eq!(totals(&only.doc), [49.0, 150.0, 240.0]);

    let brew = |water: Value, dose_from, keep_water| {
        let recipe = v60(water);
        let cup = ResolveCup {
            dose_g: Some(16.5),
            dose_from,
            keep_water,
            ..Default::default()
        };
        let d = diff(&recipe, &brewed_with(&recipe, cup.clone()), &[]);
        let mut ticks = vec![false; d.rows.len()];
        ticks[0] = true;
        let next = apply(&recipe, &d, &ticks).doc;
        let water = |d: &RecipeDoc, cup: &ResolveCup| resolve_steps(d, cup).brew.unwrap().water_g;
        let same = water(&next, &ResolveCup::default());
        assert_eq!(same, water(&recipe, &cup), "the water this cup had");
        (d.rows[1].to.clone(), totals(&next), same)
    };
    let typed = CupDoseFrom::Typed;
    let stays = || ("54 g".to_owned(), vec![45.0, 150.0, 240.0], 240.0);
    let follows = brew(grams(240.0), typed, false);
    assert_eq!(follows, ("49 g".into(), vec![50.0, 165.0, 264.0], 264.0));
    assert_eq!(brew(grams(240.0), typed, true), stays());
    assert_eq!(brew(ratio(16.0), typed, true), stays());
    assert_eq!(brew(grams(240.0), CupDoseFrom::Scale, false), stays());
}

/// An older record with no dose can't place totals that follow it.
#[test]
fn totals_that_follow_an_unknown_dose_are_left_out() {
    let recipe = v60(ratio(16.0));
    let mut run = brewed(&recipe, CupDoseFrom::Typed);
    run.resolved_brew = None;
    let d = diff(&recipe, &run, &[]);
    assert_eq!(rows(&d), [("Drawdown", "about 1:45", "about 1:49", false)]);
}
