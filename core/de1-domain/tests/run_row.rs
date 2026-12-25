//! A recipe run's rows in the History list (`recipes-unified.md` §4.6).

use de1_domain::{RunRowView, recipe_call};
use serde_json::{Value, json};

fn step(id: &str, kind: &str) -> Value {
    json!({"id": id, "kind": kind})
}

fn shot_step(id: &str) -> Value {
    json!({"id": id, "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Example profile"}})
}

fn steam_step() -> Value {
    json!({"id": "s_steam001", "kind": "steam", "milkG": 130, "milk": "oat"})
}

fn run(steps: Value, parts: Value) -> Value {
    json!({
        "id": "run:1", "recipeId": "recipe:example", "recipeName": "Flat white",
        "recipe": {
            "v": 1, "id": "recipe:example", "name": "Flat white", "createdAt": 1, "updatedAt": 1,
            "icon": {"type": "glyph", "name": "flatwhite"}, "steps": steps
        },
        "startedAt": 1_000, "endedAt": 126_000, "status": "complete", "endReason": "done", "parts": parts
    })
}

fn shot_part(step: &str, shot: &str) -> Value {
    json!({"kind": "shot", "stepId": step, "status": "done", "shotId": shot})
}

fn milk() -> Value {
    json!({"kind": "steam", "stepId": "s_steam001", "status": "done", "weighedG": 151.6, "ranS": 33.2})
}

fn flat_white() -> Value {
    run(
        json!([shot_step("s_shot0001"), steam_step()]),
        json!([shot_part("s_shot0001", "shot:1"), milk()]),
    )
}

fn row(id: &str) -> Value {
    json!({"id": id, "run": {"runId": "run:1", "stepId": "x", "stepNo": 1, "stepCount": 2},
           "record": {"duration": 214_000}, "metadata": {}})
}

fn views(input: &Value) -> Vec<Option<RunRowView>> {
    serde_json::from_str(&recipe_call("run_row_views", &input.to_string()).unwrap()).unwrap()
}

fn view(run: &Value, row: &Value) -> RunRowView {
    views(&json!({"rows": [row], "runs": [run]}))
        .remove(0)
        .unwrap()
}

fn parts(run: &Value, id: &str) -> Option<String> {
    view(run, &row(id)).parts
}

fn tags(v: &RunRowView) -> Vec<&str> {
    v.tags.iter().map(|t| t.text.as_str()).collect()
}

#[test]
fn a_shots_row_says_what_the_other_steps_did() {
    let mut r = row("shot:1");
    r["metadata"]["drinker"] = json!(" Sam ");
    let v = view(&flat_white(), &r);
    assert_eq!(v.name, "Flat white");
    assert_eq!(v.icon.as_deref(), Some("flatwhite"));
    assert_eq!(v.drinker.as_deref(), Some("Sam"));
    assert_eq!(v.parts.as_deref(), Some("+ milk 152 g \u{b7} 33 s"));
    assert_eq!((v.tags.len(), v.note, v.time), (0, None, None));

    // Nothing was weighed or timed: it still ran. A shot alone has no line.
    let mut bare = flat_white();
    bare["parts"][1] = json!({"kind": "steam", "stepId": "s_steam001", "status": "done"});
    assert_eq!(parts(&bare, "shot:1").as_deref(), Some("+ milk"));
    bare["parts"].as_array_mut().unwrap().pop();
    assert_eq!(parts(&bare, "shot:1"), None);
    // Water after a shot, in ounces.
    let mut water = flat_white();
    water["parts"][1] = json!({"kind": "water", "stepId": "s_steam001", "status": "done", "measuredG": 109, "source": "scale"});
    let v = views(
        &json!({"rows": [row("shot:1")], "runs": [water], "units": {"weight": "oz", "temp": "C"}}),
    );
    assert_eq!(
        v[0].as_ref().unwrap().parts.as_deref(),
        Some("+ water 3.84 oz")
    );
}

#[test]
fn of_several_shots_the_first_says_the_rest_and_how_the_run_ended() {
    let mut r = run(
        json!([
            shot_step("s_shot0001"),
            shot_step("s_shot0002"),
            steam_step()
        ]),
        json!([
            shot_part("s_shot0001", "shot:1"),
            shot_part("s_shot0002", "shot:2"),
            {"kind": "steam", "stepId": "s_steam001", "status": "notRun"}
        ]),
    );
    r["status"] = json!("partial");
    r["endReason"] = json!("ended");
    let first = view(&r, &row("shot:1"));
    assert_eq!(
        first.parts.as_deref(),
        Some("milk not run \u{b7} ended early")
    );
    assert_eq!(tags(&first), ["1 of 3", "partial"]);
    assert_eq!(
        first.tags.iter().map(|t| t.warn).collect::<Vec<_>>(),
        [false, true]
    );
    let second = view(&r, &row("shot:2"));
    assert_eq!((tags(&second), &second.parts), (vec!["2 of 3"], &None));
    // A row the run doesn't name has the recipe's name only.
    let stray = view(&r, &row("shot:other"));
    assert_eq!(
        (stray.name.as_str(), stray.tags.len(), stray.parts),
        ("Flat white", 0, None)
    );
}

#[test]
fn a_step_that_was_skipped_lost_or_taken_out_says_so() {
    let with = |part: Value| {
        let mut r = flat_white();
        r["parts"][1] = part;
        parts(&r, "shot:1")
    };
    let steam = |status: &str| {
        with(json!({"kind": "steam", "stepId": "s_steam001", "status": status, "weighedG": 150}))
    };
    assert_eq!(steam("skipped").as_deref(), Some("+ milk skipped"));
    assert_eq!(
        steam("unconfirmed").as_deref(),
        Some("+ milk not confirmed")
    );
    assert_eq!(steam("redone").as_deref(), Some("+ milk 150 g"));
    let detached = json!({"kind": "shot", "stepId": "s_shot0002", "status": "notRun", "shotId": null, "detachedShotId": "shot:2"});
    assert_eq!(with(detached), None);
}

fn v60() -> Value {
    let target = |g: u32| json!({"mode": "total", "g": g});
    let part = |id: &str, g: Value, s: u32| json!({"kind": "manual", "stepId": id, "status": "done", "reachedG": g, "tookS": s});
    let mut r = run(
        json!([
            {"id": "s_bloom001", "kind": "bloom", "target": target(45)},
            {"id": "s_pour0001", "kind": "pour", "target": target(160)},
            {"id": "s_pour0002", "kind": "pour", "target": target(270)},
            step("s_draw0001", "drawdown")
        ]),
        json!([
            part("s_bloom001", json!(51), 45),
            part("s_pour0001", json!(163.2), 30),
            part("s_pour0002", json!(271), 30),
            part("s_draw0001", Value::Null, 109)
        ]),
    );
    r["recipe"]["brew"] =
        json!({"method": "v60", "doseG": 16, "water": {"mode": "grams", "value": 270}});
    r["summaryShotId"] = json!("shot:brew");
    r
}

#[test]
fn a_hand_brews_row_says_its_pours_and_its_time() {
    let v = view(&v60(), &row("shot:brew"));
    assert_eq!(
        v.parts.as_deref(),
        Some("bloom 51 \u{b7} pours 163, 271 \u{b7} 3:34")
    );
    assert_eq!(v.method.as_deref(), Some("v60"));
    assert_eq!((v.note, v.time), (None, None));
    // Not weighed: its time is left.
    let mut unweighed = v60();
    for p in unweighed["parts"].as_array_mut().unwrap() {
        p["reachedG"] = Value::Null;
    }
    assert_eq!(parts(&unweighed, "shot:brew").as_deref(), Some("3:34"));

    // Beside a shot each row says its own steps.
    let mut both = v60();
    both["recipe"]["steps"]
        .as_array_mut()
        .unwrap()
        .extend([shot_step("s_shot0001"), steam_step()]);
    both["parts"]
        .as_array_mut()
        .unwrap()
        .extend([shot_part("s_shot0001", "shot:1"), milk()]);
    assert_eq!(
        parts(&both, "shot:1").as_deref(),
        Some("+ milk 152 g \u{b7} 33 s")
    );
    assert_eq!(
        parts(&both, "shot:brew").as_deref(),
        Some("bloom 51 \u{b7} pours 163, 271 \u{b7} 3:34")
    );
}

#[test]
fn a_run_with_no_shot_says_its_steps_and_time() {
    let mut tea = run(
        json!([
            {"id": "s_add00001", "kind": "add", "contents": "sencha", "target": {"mode": "add", "g": 3}},
            {"id": "s_add00002", "kind": "add", "target": {"mode": "add", "g": 5}},
            {"id": "s_steep001", "kind": "steep", "durationS": 180},
            step("s_stir0001", "stir")
        ]),
        json!([
            {"kind": "manual", "stepId": "s_add00001", "title": "Add", "status": "done", "reachedG": 3},
            {"kind": "manual", "stepId": "s_add00002", "title": "Add", "status": "done", "reachedG": 5},
            {"kind": "manual", "stepId": "s_steep001", "title": "Steep", "status": "done", "tookS": 180},
            {"kind": "manual", "stepId": "s_stir0001", "title": "Stir well", "status": "skipped"}
        ]),
    );
    tea["summaryShotId"] = json!("shot:tea");
    let mut r = row("shot:tea");
    r["runOnly"] = json!(true);
    let v = view(&tea, &r);
    assert_eq!(
        v.parts.as_deref(),
        Some("sencha 3 g \u{b7} add 5 g \u{b7} steep 3:00 \u{b7} Stir well skipped")
    );
    assert_eq!(v.note.as_deref(), Some("A recipe run \u{b7} no shot"));
    assert_eq!(v.time.as_deref(), Some("2 min 05 s"));
}

#[test]
fn only_a_library_that_can_be_read_calls_a_recipe_deleted() {
    let with = |library: Value| {
        let v =
            views(&json!({"rows": [row("shot:1")], "runs": [flat_white()], "library": library}));
        tags(v[0].as_ref().unwrap()).join(", ")
    };
    assert_eq!(with(json!([{"id": "recipe:example"}])), "");
    assert_eq!(
        with(json!([{"id": "recipe:example", "deletedAt": 5}])),
        "recipe deleted"
    );
    assert_eq!(with(json!([])), "recipe deleted");
    assert_eq!(with(Value::Null), "");
}

/// A page keeps its rows' order, and one bad run or row costs only its own.
#[test]
fn a_row_without_a_readable_run_is_left_as_it_is() {
    let guided = json!({"id": "shot:old", "recipeName": "Office brew", "brewMethod": "aeropress", "metadata": {}});
    let other = |run_id: &str| json!({"id": "shot:x", "run": {"runId": run_id}});
    let v = views(&json!({
        "rows": [{"id": "shot:plain", "profileName": "Example profile"}, guided, other("run:missing"),
                 other("run:broken"), 7, row("shot:1")],
        "runs": [{"id": "run:broken", "parts": 4}, flat_white()]
    }));
    let names: Vec<Option<&str>> = v
        .iter()
        .map(|v| v.as_ref().map(|v| v.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            None,
            Some("Office brew"),
            None,
            None,
            None,
            Some("Flat white")
        ]
    );
    let old = v[1].as_ref().unwrap();
    assert_eq!(old.note.as_deref(), Some("guided, before recipes"));
    assert_eq!(
        (old.method.as_deref(), old.parts.as_deref()),
        (Some("aeropress"), None)
    );

    // A newer build's recipe keeps the run's name and what can be read.
    let mut newer = flat_white();
    newer["recipe"] = json!({"v": 99});
    let v = view(&newer, &row("shot:1"));
    assert_eq!(
        (v.icon, v.parts.as_deref()),
        (None, Some("+ milk 152 g \u{b7} 33 s"))
    );
}
