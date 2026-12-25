use serde_json::{Value, json};

use super::*;

const MOTTO: &str = "bookoo-motto-80";

fn doc(brew: Value, grinder_settings: Value) -> Value {
    let steps = if brew.is_null() {
        json!([{"id": "s_shot0001", "kind": "shot", "label": null, "profile": null}])
    } else {
        json!([{"id": "s_pour0001", "kind": "pour", "label": null,
                "target": {"mode": "total", "g": 240.0, "on": "cupScale"}}])
    };
    json!({"v": 1, "id": "recipe:placeholder", "name": "Placeholder", "steps": steps,
           "brew": brew, "usually": {"coffee": null, "grinderId": null},
           "grinderSettings": grinder_settings, "createdAt": 1, "updatedAt": 1})
}

fn motto(settings: Value) -> Value {
    json!([{"grinderModel": "niche-zero", "settings": {"grindRpm": 600}},
           {"grinderModel": MOTTO, "settings": settings}])
}

fn bag(grinds: Value) -> Value {
    json!({"id": "bean:placeholder", "name": "Placeholder Blend", "metadata": null,
           "createdAt": 1, "updatedAt": 1, "grinds": grinds})
}

fn input(doc: &Value, bag: &Value, origin: &Value, active: Option<&str>) -> Value {
    json!({"doc": doc, "origin": origin, "bag": bag, "activeGrinderId": active,
           "grinders": [
               {"id": "grinder:motto", "name": "Motto 80", "presetId": MOTTO},
               {"id": "grinder:niche", "name": "Niche Zero", "presetId": "niche-zero"},
               {"id": "grinder:own", "name": "My grinder"}]})
}

fn answer(v: &Value) -> Value {
    serde_json::from_str(&recipe_grinder_apply_json(&v.to_string()).unwrap()).unwrap()
}

/// The target only.
fn run(v: &Value) -> Value {
    answer(v)["target"].clone()
}

fn picker() -> Value {
    json!({"kind": "picker"})
}

#[test]
fn the_recipe_wins_over_the_bag_field_by_field() {
    let bag = bag(json!([
        {"grinderId": "grinder:motto", "grind": "480", "settings": {"grindRpm": 900, "feedRpm": 30}}
    ]));
    let d = doc(Value::Null, motto(json!({"grindRpm": 1200})));
    assert_eq!(
        run(&input(&d, &bag, &picker(), Some("grinder:motto"))),
        json!({"beanId": "bean:placeholder", "grinderId": "grinder:motto",
               "grinderName": "Motto 80", "recipeId": "recipe:placeholder", "model": MOTTO,
               "settings": {"grindRpm": 1200, "feedRpm": 30}})
    );
    // The bag fills nothing in: the target doesn't hang on it.
    let d = doc(Value::Null, motto(json!({"grindRpm": 1200, "feedRpm": 40})));
    for b in [bag, Value::Null] {
        let got = run(&input(&d, &b, &picker(), Some("grinder:motto")));
        assert_eq!(got["beanId"], "");
        assert_eq!(got["settings"], json!({"grindRpm": 1200, "feedRpm": 40}));
    }
}

#[test]
fn a_hand_brew_takes_the_bags_settings_of_its_own_family() {
    let bag = bag(json!([
        {"grinderId": "grinder:motto", "grind": "480", "settings": {"feedRpm": 30}},
        {"grinderId": "grinder:motto", "grind": "700", "family": "v60", "settings": {"feedRpm": 50}}
    ]));
    let brew = json!({"method": "v60", "doseG": 15.0, "water": {"mode": "grams", "value": 240.0}});
    let d = doc(brew, motto(json!({"grindRpm": 1200})));
    let got = run(&input(&d, &bag, &picker(), Some("grinder:motto")));
    assert_eq!(got["family"], "v60");
    assert_eq!(got["settings"], json!({"grindRpm": 1200, "feedRpm": 50}));
}

#[test]
fn only_a_matching_model_crema_can_set_gets_a_target() {
    let d = doc(Value::Null, motto(json!({"grindRpm": 1200})));
    for active in [
        Some("grinder:niche"),
        Some("grinder:own"),
        Some("grinder:gone"),
        None,
    ] {
        let got = answer(&input(&d, &Value::Null, &picker(), active));
        assert_eq!(got, json!({"otherModel": "BOOKOO Motto 80"}), "{active:?}");
    }
    // Nothing to set: none, the bag's included.
    let bag = bag(json!([
        {"grinderId": "grinder:motto", "grind": "480", "settings": {"grindRpm": 900}}
    ]));
    for settings in [json!([]), motto(json!({}))] {
        let d = doc(Value::Null, settings);
        let got = answer(&input(&d, &bag, &picker(), Some("grinder:motto")));
        assert_eq!(got, json!({}));
    }
}

#[test]
fn a_value_it_cant_read_skips_the_whole_set_and_says_so() {
    let bag = bag(json!([
        {"grinderId": "grinder:motto", "grind": "480", "settings": {"grindRpm": 900}}
    ]));
    for settings in [
        json!({"grindRpm": -1, "feedRpm": 30}),
        json!({"grindRpm": "fast"}),
        json!({"grindRpm": 1200.5}),
        json!({"preset": {"name": "No slot"}, "grindRpm": 1200}),
    ] {
        let d = doc(Value::Null, motto(settings.clone()));
        let got = answer(&input(&d, &bag, &picker(), Some("grinder:motto")));
        assert_eq!(got, json!({"unreadable": "BOOKOO Motto 80"}), "{settings}");
    }
    // Only the active model's entry counts.
    let d = doc(
        Value::Null,
        json!([{"grinderModel": "niche-zero", "settings": {"grindRpm": -1}},
               {"grinderModel": MOTTO, "settings": {"grindRpm": 1200}}]),
    );
    let got = run(&input(&d, &bag, &picker(), Some("grinder:motto")));
    assert_eq!(got["settings"], json!({"grindRpm": 1200}));
}

#[test]
fn only_a_persons_pick_gets_a_target() {
    let d = doc(Value::Null, motto(json!({"grindRpm": 1200})));
    let ask = |origin: Value| run(&input(&d, &Value::Null, &origin, Some("grinder:motto")));
    for here in ["picker", "favourite", "makeAgain", "saveAsNew"] {
        assert!(!ask(json!({ "kind": here })).is_null(), "{here}");
    }
    for source in ["mqtt", "homeAssistant", "widget"] {
        assert!(ask(json!({"kind": "headless", "content": source})).is_null());
    }
    // A paired remote is the hub's remote control.
    assert!(!ask(json!({"kind": "relay", "content": "token"})).is_null());
    // Who asks is required.
    let mut v = input(&d, &Value::Null, &picker(), Some("grinder:motto"));
    v.as_object_mut().unwrap().remove("origin");
    assert!(recipe_grinder_apply_json(&v.to_string()).is_err());
}
