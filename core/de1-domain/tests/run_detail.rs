//! The Recipe section of a history row (`recipes-unified.md` §4.6): what each
//! step asked against what it did, how the run ended, and Make again.

use de1_domain::{RunDetailView, recipe_call};
use serde_json::{Value, json};

/// A shot (18 g, 1:2), then 130 g of milk.
fn flat_white() -> Value {
    json!({
        "v": 1, "id": "recipe:example", "name": "Flat white", "createdAt": 1, "updatedAt": 1,
        "steps": [
            {"id": "s_shot0001", "kind": "shot", "doseG": 18,
             "profile": {"type": "profile", "id": "p", "name": "Example profile"},
             "yieldTarget": {"mode": "ratio", "value": 2}},
            {"id": "s_steam001", "kind": "steam", "milkG": 130, "milk": "oat"}
        ]
    })
}

fn run(recipe: &Value, parts: Value) -> Value {
    json!({
        "id": "run:1", "recipeId": "recipe:example", "recipeName": "Flat white", "recipe": recipe,
        "startedAt": 1_000, "endedAt": 191_000, "status": "complete", "endReason": "done",
        "parts": parts
    })
}

fn parts() -> Value {
    json!([
        {"kind": "shot", "stepId": "s_shot0001", "status": "done", "shotId": "shot:1"},
        {"kind": "steam", "stepId": "s_steam001", "status": "done", "weighedG": 151.6, "ranS": 33.2}
    ])
}

fn shot(asked: f32) -> Value {
    json!({
        "id": "shot:1", "profileName": "Example profile", "yieldTarget": asked,
        "metadata": {"dose": 18.1, "doseSource": "scale", "yieldOut": 36.4},
        "record": {"duration": 29_400, "samples": []}
    })
}

fn view(input: &Value) -> RunDetailView {
    let out = recipe_call("run_detail_view", &input.to_string()).unwrap();
    serde_json::from_str(&out).unwrap()
}

/// Each step as one line: "title | value | note", the quiet words as they are.
fn lines(v: &RunDetailView) -> Vec<String> {
    v.parts
        .iter()
        .map(|p| {
            let value: String = p.value.iter().map(|t| t.text.as_str()).collect();
            let note = p.note.as_deref().unwrap_or("-");
            format!("{} {} | {value} | {note}", p.number, p.title)
        })
        .collect()
}

#[test]
fn a_run_shows_each_step_asked_against_measured() {
    let v = view(&json!({"run": run(&flat_white(), parts()), "shots": [shot(36.0)]}));
    assert_eq!(
        lines(&v),
        [
            "1 Shot | Example profile \u{b7} 18.1 g weighed \u{2192} 36.4 g (asked 1:2) \u{b7} 29 s | -",
            "2 Steam | 152 g weighed (asked 130 g) \u{b7} ran 33 s | Oat",
        ]
    );
    assert_eq!(v.parts[0].shot_id.as_deref(), Some("shot:1"));
    assert_eq!(v.status.as_deref(), Some("Complete"));
    assert_eq!(v.facts, ["3 min 10 s"]);
    let quiet: Vec<&str> = v
        .parts
        .iter()
        .flat_map(|p| &p.value)
        .filter(|t| t.quiet)
        .map(|t| t.text.as_str())
        .collect();
    assert_eq!(quiet, ["(asked 1:2)", "(asked 130 g)"]);

    // Set to another target for this cup: both, as the recipe's isn't what ran.
    let v = view(&json!({"run": run(&flat_white(), parts()), "shots": [shot(45.0)]}));
    assert!(lines(&v)[0].contains("(asked 1:2 \u{b7} this cup 45 g)"));
}

/// A shot row that is gone, on another profile or of an odd shape costs only
/// its own words.
#[test]
fn a_shot_row_that_cannot_be_read_costs_only_its_own_words() {
    let v = view(&json!({"run": run(&flat_white(), parts())}));
    assert_eq!(
        lines(&v)[0],
        "1 Shot | Done | Its shot isn\u{2019}t in History any more"
    );
    assert_eq!(v.parts[0].shot_id, None);
    assert_eq!(v.parts.len(), 2);

    let odd = json!({"id": "shot:1", "metadata": 7, "record": null, "yieldTarget": "x"});
    let v = view(&json!({"run": run(&flat_white(), parts()), "shots": [odd, 3, null]}));
    assert_eq!(
        lines(&v)[0],
        "1 Shot | Example profile \u{b7} (asked 1:2) | -"
    );

    let mut p = parts();
    p[0]["previousProfile"] = json!(true);
    let v = view(&json!({"run": run(&flat_white(), p), "shots": [shot(36.0)]}));
    assert_eq!(
        lines(&v)[0],
        "1 Shot | Example profile \u{b7} 18.1 g weighed \u{2192} 36.4 g \u{b7} 29 s | Ran on the profile that was loaded before"
    );
}

#[test]
fn a_step_that_did_not_run_says_why() {
    let ended = |reason: &str, part: Value| {
        let mut r = run(&flat_white(), parts());
        r["status"] = json!("partial");
        r["endReason"] = json!(reason);
        r["parts"][1] = part;
        view(&json!({"run": r}))
    };
    let not_run = json!({"kind": "steam", "stepId": "s_steam001", "status": "notRun"});
    for (reason, facts, why) in [
        (
            "ended",
            vec!["ended early", "3 min 10 s"],
            "The run was ended before this step",
        ),
        (
            "timedOut",
            vec!["timed out"],
            "The run timed out before this step",
        ),
        ("later", vec!["3 min 10 s"], "-"),
    ] {
        let v = ended(reason, not_run.clone());
        assert!(v.partial);
        assert_eq!(v.facts, facts, "{reason}");
        assert_eq!(lines(&v)[1], format!("2 Steam | Not run | {why}"));
    }
    let lost =
        json!({"kind": "steam", "stepId": "s_steam001", "status": "unconfirmed", "weighedG": 150});
    assert_eq!(
        lines(&ended("ended", lost))[1],
        "2 Steam | Not confirmed \u{b7} 150 g weighed (asked 130 g) | The link was lost, so how it ended isn\u{2019}t known"
    );
    let skipped = json!({"kind": "steam", "stepId": "s_steam001", "status": "skipped"});
    assert_eq!(lines(&ended("done", skipped))[1], "2 Steam | Skipped | -");
    // "Not part of a recipe" took the shot away.
    let mut r = run(&flat_white(), parts());
    r["status"] = json!("partial");
    r["parts"][0] = json!({"kind": "shot", "stepId": "s_shot0001", "status": "notRun", "shotId": null, "detachedShotId": "shot:1"});
    assert_eq!(
        lines(&view(&json!({"run": r})))[0],
        "1 Shot | Not run | Its shot was taken out of this run"
    );
}

#[test]
fn make_again_needs_the_recipe_and_a_deleted_one_says_so() {
    let with =
        |library: Value| view(&json!({"run": run(&flat_white(), parts()), "library": library}));
    let v = with(json!([{"id": "recipe:example", "name": "Renamed"}]));
    assert_eq!(
        (v.make_again.as_deref(), v.deleted),
        (Some("recipe:example"), false)
    );
    assert_eq!(v.made_as, None);

    let v = with(json!([{"id": "recipe:example", "name": "Flat white", "deletedAt": 5}]));
    assert_eq!(
        (v.make_again, v.deleted, v.deleted_at),
        (None, true, Some(5))
    );
    assert_eq!(
        v.made_as.as_deref(),
        Some("Shot 18 \u{2192} 36 g, then Steam 130 g milk")
    );
    // A tombstone that was cleared away.
    let v = with(json!([]));
    assert_eq!((v.make_again, v.deleted, v.deleted_at), (None, true, None));
    // There, but made on a newer Crema; and a library that can't be read.
    let v = with(json!([{"id": "recipe:example", "unreadable": true}]));
    assert_eq!((v.make_again, v.deleted), (None, false));
    let v = with(Value::Null);
    assert_eq!((v.make_again, v.deleted), (None, false));
}

/// A newer build's recipe or step leaves the rest of the section.
#[test]
fn what_this_build_cannot_read_is_left_out() {
    let mut p = parts();
    p.as_array_mut().unwrap().insert(
        1,
        json!({"kind": "grind", "stepId": "s_new00001", "status": "done"}),
    );
    let v = view(&json!({"run": run(&json!({"v": 99}), p), "shots": [shot(36.0)]}));
    assert_eq!(
        lines(&v),
        [
            "1 Shot | Example profile \u{b7} 18.1 g weighed \u{2192} 36.4 g \u{b7} 29 s | -",
            "3 Steam | 152 g weighed \u{b7} ran 33 s | -",
        ]
    );
}

#[test]
fn a_hand_brew_shows_this_cups_targets() {
    let recipe = |water: Value| {
        json!({
            "v": 1, "id": "recipe:example", "name": "V60", "createdAt": 1, "updatedAt": 1,
            "steps": [
                {"id": "s_bloom001", "kind": "bloom", "durationS": 45, "target": {"mode": "total", "g": 45}},
                {"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 240}},
                {"id": "s_add00001", "kind": "add", "target": {"mode": "add", "g": 20}},
                {"id": "s_draw0001", "kind": "drawdown", "durationS": 105, "advance": "manual"}
            ],
            "brew": {"method": "pourover", "doseG": 15, "water": water}
        })
    };
    let ratio = recipe(json!({"mode": "ratio", "value": 16}));
    let mut r = run(
        &ratio,
        json!([
            {"kind": "manual", "stepId": "s_bloom001", "status": "done", "reachedG": 51, "tookS": 45.4},
            {"kind": "manual", "stepId": "s_pour0001", "status": "done", "reachedG": 268, "tookS": 70},
            {"kind": "manual", "stepId": "s_add00001", "status": "done", "reachedG": 21, "tookS": 8},
            {"kind": "manual", "stepId": "s_draw0001", "status": "done", "tookS": 109}
        ]),
    );
    r["resolvedBrew"] = json!({"method": "pourover", "doseG": 16.5, "doseFrom": "typed", "waterG": 264, "ratio": 16, "factor": 1.1, "tempC": null});
    let v = view(&json!({"run": r}));
    assert_eq!(
        lines(&v),
        [
            "1 Bloom | 51 g (target 50 g) \u{b7} 0:45 | Running total",
            "2 Pour | 268 g (target 264 g) \u{b7} 1:10 | Running total",
            "3 Add | +21 g (add 20 g) \u{b7} 0:08 | -",
            "4 Drawdown | 1:49 (about 1:45) | -",
        ]
    );
    assert_eq!(v.facts, ["3 min 10 s", "ratio 1:16.2 of a 16.5 g dose"]);

    // An older record without its dose: totals that follow it aren't guessed.
    r["resolvedBrew"] = Value::Null;
    r["parts"][0]["reachedG"] = Value::Null;
    r["parts"][0]["tookS"] = json!(30);
    let v = view(&json!({"run": r}));
    assert_eq!(
        lines(&v)[..2],
        [
            "1 Bloom | 0:30 (asked 0:45) | Not weighed",
            "2 Pour | 268 g \u{b7} 1:10 | Running total",
        ]
    );
}

#[test]
fn water_says_where_its_amount_came_from() {
    let recipe = json!({
        "v": 1, "id": "recipe:example", "name": "Americano", "createdAt": 1, "updatedAt": 1,
        "steps": [{"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 108}}]
    });
    for (part, line) in [
        (
            json!({"measuredG": 109, "source": "scale"}),
            "109 g (asked 108 g) | Weighed on the scale",
        ),
        (
            json!({"measuredG": 109, "source": "pumpEstimate"}),
            "109 g (asked 108 g) | Estimated from the pump",
        ),
        (json!({}), "Done (asked 108 g) | Not weighed"),
    ] {
        let mut p =
            json!({"kind": "water", "stepId": "s_water001", "status": "done", "askedG": 108});
        p.as_object_mut()
            .unwrap()
            .extend(part.as_object().unwrap().clone());
        let v = view(&json!({"run": run(&recipe, json!([p]))}));
        assert_eq!(lines(&v), [format!("1 Hot water | {line}")]);
    }
}

/// §4.5: a guided brew from before recipes. Make again needs exactly one
/// recipe of its name.
#[test]
fn a_guided_brew_from_before_recipes_shows_its_marks() {
    let row = json!({
        "id": "shot:1", "recipeName": "Office AeroPress", "record": {"duration": 90_000},
        "brewSeries": {"stageMarks": [
            {"elapsedMs": 0, "stepIndex": 0, "targetWaterG": 40},
            {"elapsedMs": 30_000, "stepIndex": 1}
        ]}
    });
    let with = |library: Value| view(&json!({"row": row, "library": library}));
    let named = |id: &str| json!({"id": id, "name": "Office AeroPress"});
    let v = with(json!([named("a"), {"id": "b", "name": "Other"}]));
    assert_eq!(v.make_again.as_deref(), Some("a"));
    assert!(!v.deleted);
    assert_eq!(v.facts, ["Guided, before recipes"]);
    assert_eq!(
        lines(&v),
        [
            "1 Step 1 | target 40 g \u{b7} 0:30 | -",
            "2 Step 2 | 1:00 | -"
        ]
    );
    assert_eq!(with(json!([named("a"), named("b")])).make_again, None);
    // A built-in drink is newer than the row: its name is no second match.
    let drink = named("builtin:drink-latte");
    let v = with(json!([named("a"), drink]));
    assert_eq!(v.make_again.as_deref(), Some("a"));
    assert_eq!(with(json!([drink])).make_again, None);
    let none = recipe_call(
        "run_detail_view",
        &json!({"row": {"id": "shot:2"}}).to_string(),
    );
    assert_eq!(none.unwrap(), "null");
}

#[test]
fn a_shot_that_can_be_taken_out_says_what_stays() {
    let link = |step: &str| json!({"runId": "run:1", "stepId": step, "stepNo": 1, "stepCount": 2});
    let linked = |id: &str, step: &str| {
        let mut s = shot(36.0);
        s["id"] = json!(id);
        s["run"] = link(step);
        s["recipeName"] = json!("Flat white");
        s
    };
    let said = |parts: Value, shots: Value| -> Vec<Option<String>> {
        let v = view(&json!({"run": run(&flat_white(), parts), "shots": shots}));
        v.parts.into_iter().map(|p| p.take_out).collect()
    };
    let one = linked("shot:1", "s_shot0001");
    assert_eq!(
        said(parts(), json!([one])),
        [
            Some("Removed from Flat white \u{b7} the steam stays in the run".to_owned()),
            None
        ]
    );
    let mut three = parts();
    three.as_array_mut().unwrap().extend([
        json!({"kind": "shot", "stepId": "s_shot0002", "status": "done", "shotId": "shot:2"}),
        json!({"kind": "water", "stepId": "s_water001", "status": "notRun"}),
    ]);
    assert_eq!(
        said(three, json!([one]))[0].as_deref(),
        Some("Removed from Flat white \u{b7} the steam and the other shot stay in the run")
    );
    let alone = json!([parts()[0]]);
    assert_eq!(
        said(alone, json!([one]))[0].as_deref(),
        Some("Removed from Flat white")
    );
    // The history would refuse these, so they aren't offered.
    let mut other = one.clone();
    other["run"]["runId"] = json!("run:other");
    let mut brew = one.clone();
    brew["brewMethod"] = json!("v60");
    for row in [shot(36.0), other, brew] {
        assert_eq!(said(parts(), json!([row])), [None, None]);
    }
}

/// Milk or a time set for the cup shows beside the recipe's, as a shot's
/// target does.
#[test]
fn a_steam_set_for_the_cup_says_both() {
    let steam = |step: Value, part: Value| {
        let mut recipe = flat_white();
        recipe["steps"][1] = step;
        let mut parts = parts();
        parts[1] = part;
        lines(&view(
            &json!({"run": run(&recipe, parts), "shots": [shot(36.0)]}),
        ))[1]
            .clone()
    };
    let by_milk = json!({"id": "s_steam001", "kind": "steam", "milkG": 130});
    let part = |target: f32| {
        json!({"kind": "steam", "stepId": "s_steam001", "status": "done", "targetG": target,
               "weighedG": 152, "setS": 34, "timeSource": "weighed", "ranS": 34})
    };
    assert_eq!(
        steam(by_milk.clone(), part(150.0)),
        "2 Steam | 152 g weighed (asked 130 g \u{b7} this cup 150 g) \u{b7} ran 34 s | -"
    );
    assert_eq!(
        steam(by_milk, part(130.0)),
        "2 Steam | 152 g weighed (asked 130 g) \u{b7} ran 34 s | -"
    );
    let timed = json!({"id": "s_steam001", "kind": "steam", "steamS": 10});
    let part = |source: &str| {
        json!({"kind": "steam", "stepId": "s_steam001", "status": "done", "setS": 15,
               "timeSource": source, "ranS": 15})
    };
    assert_eq!(
        steam(timed.clone(), part("typed")),
        "2 Steam | ran 15 s (asked 10 s \u{b7} this cup 15 s) | -"
    );
    assert_eq!(
        steam(timed, part("machine")),
        "2 Steam | ran 15 s (asked 10 s) | -"
    );
}
