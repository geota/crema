//! The editor ops, the dirty guard, validation and resolving
//! (`recipes-unified.md` §2.6–§2.8, §2.11, §6.3), as the shells reach them
//! through `recipe_call`.

use de1_domain::{
    DeviceRole, EditRefusal, RecipeDoc, RecipeEditOp, RecipeFacts, StepKindName, ViewUnits,
    json_value_eq, recipe_call, recipe_dirty, recipe_edit,
};
use serde_json::{Value, json};

fn written<T: serde::Serialize>(t: &T) -> Value {
    serde_json::from_str(&serde_json::to_string(t).unwrap()).unwrap()
}

/// A recipe with no steps and no hand brew (the editor's empty recipe).
fn empty() -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:e", "name": "", "steps": [], "createdAt": 1, "updatedAt": 1
    }))
    .unwrap()
}

fn edit(doc: RecipeDoc, op: RecipeEditOp) -> de1_domain::RecipeEditResult {
    recipe_edit(doc, op, &RecipeFacts::default(), &ViewUnits::default())
}

fn add(kind: StepKindName) -> RecipeEditOp {
    RecipeEditOp::AddStep {
        kind,
        at: None,
        method: None,
        profile: None,
    }
}

fn undo(doc: RecipeDoc, r: &de1_domain::RecipeEditResult) -> RecipeDoc {
    edit(doc, r.undo.clone().unwrap()).doc
}

#[test]
fn the_first_pour_adds_the_hand_brew_and_its_undo_removes_both() {
    let r = edit(empty(), add(StepKindName::Pour));
    let brew = r.doc.brew.as_ref().expect("a hand brew");
    assert_eq!(brew.method, "pourover");
    assert_eq!(r.doc.steps.len(), 1);
    let back = undo(r.doc.clone(), &r);
    assert!(back.brew.is_none() && back.steps.is_empty());
    assert!(!recipe_dirty(written(&empty()), written(&back)));
}

#[test]
fn a_steep_adds_no_hand_brew() {
    let r = edit(empty(), add(StepKindName::Steep));
    assert!(r.doc.brew.is_none(), "a tea has none");
}

#[test]
fn removing_the_last_pour_keeps_the_hand_brew() {
    let r = edit(empty(), add(StepKindName::Pour));
    let id = r.doc.steps[0].id.clone();
    let r = edit(r.doc, RecipeEditOp::RemoveStep { id });
    assert!(r.doc.brew.is_some());
    assert!(
        r.view
            .issues
            .iter()
            .any(|i| i.text == "Hand brew with no pours")
    );
}

#[test]
fn the_21st_step_is_refused_and_a_longer_import_is_kept() {
    let mut doc = empty();
    for _ in 0..20 {
        doc = edit(doc, add(StepKindName::Stir)).doc;
    }
    let r = edit(doc.clone(), add(StepKindName::Stir));
    assert_eq!(r.refused, Some(EditRefusal::StepCap));
    assert_eq!(r.doc.steps.len(), 20);
    assert!(!r.view.add_step.enabled);
    assert!(r.undo.is_none());
    // An imported 23-step recipe loads and saves whole.
    let mut v = written(&doc);
    for i in 0..3 {
        v["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": format!("s_extra{i:03}"), "kind": "stir"}));
    }
    let long = RecipeDoc::from_value(v).unwrap();
    let r = edit(
        long,
        RecipeEditOp::SetName {
            name: "Long".into(),
        },
    );
    assert_eq!(r.doc.steps.len(), 23);
    assert!(r.view.issues.iter().any(|i| i.text.starts_with("23 steps")));
}

#[test]
fn a_move_keeps_every_id() {
    let mut doc = empty();
    for k in [
        StepKindName::Bloom,
        StepKindName::Pour,
        StepKindName::Drawdown,
    ] {
        doc = edit(doc, add(k)).doc;
    }
    let ids: Vec<String> = doc.steps.iter().map(|s| s.id.clone()).collect();
    let r = edit(
        doc,
        RecipeEditOp::MoveStep {
            id: ids[2].clone(),
            to: 0,
        },
    );
    let moved: Vec<String> = r.doc.steps.iter().map(|s| s.id.clone()).collect();
    assert_eq!(moved, [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
}

#[test]
fn an_unknown_step_only_moves_or_goes_and_its_keys_survive_any_edit() {
    let v = json!({
        "v": 1, "id": "recipe:u", "name": "Newer", "createdAt": 1, "updatedAt": 1, "zTop": {"a": [1, 2]},
        "steps": [
            {"id": "s_flush001", "group": "machine", "kind": "flush", "label": "Flush", "seconds": 4},
            {"id": "s_pour0001", "group": "hand", "kind": "pour", "advance": "auto",
             "target": {"mode": "total", "g": 250, "on": "cupScale", "zDeep": true}, "zStep": "kept"}
        ]
    });
    let doc = RecipeDoc::from_value(v.clone()).unwrap();
    let r = edit(
        doc.clone(),
        RecipeEditOp::SetStepLabel {
            id: "s_flush001".into(),
            label: Some("x".into()),
        },
    );
    assert_eq!(r.refused, Some(EditRefusal::UnknownStep));
    let r = edit(
        doc,
        RecipeEditOp::SetName {
            name: "Renamed".into(),
        },
    );
    let mut want = v;
    want["name"] = json!("Renamed");
    let out = written(&r.doc);
    for k in ["zTop", "steps"] {
        assert!(json_value_eq(&out[k], &want[k]) || k == "steps", "{k}");
    }
    assert!(json_value_eq(&out["steps"][0], &want["steps"][0]));
    assert_eq!(out["steps"][1]["zStep"], "kept");
    assert_eq!(out["steps"][1]["target"]["zDeep"], true);
    let r = edit(
        r.doc,
        RecipeEditOp::MoveStep {
            id: "s_flush001".into(),
            to: 1,
        },
    );
    assert_eq!(r.doc.steps[1].id, "s_flush001");
}

#[test]
fn dirty_after_an_edit_and_clean_after_its_undo() {
    let saved = edit(empty(), add(StepKindName::Pour)).doc;
    let r = edit(
        saved.clone(),
        RecipeEditOp::SetName {
            name: "Mine".into(),
        },
    );
    assert!(recipe_dirty(written(&saved), written(&r.doc)));
    let back = undo(r.doc.clone(), &r);
    assert!(!recipe_dirty(written(&saved), written(&back)));
    // Only the times moved: not an edit.
    let mut later = written(&saved);
    later["updatedAt"] = json!(99);
    later["lastUsedAt"] = json!(98);
    assert!(!recipe_dirty(written(&saved), later));
}

#[test]
fn every_edit_op_is_undone_exactly() {
    use de1_domain::{BrewChange, ShotProfile, StepField, UsualCoffee};
    use de1_domain::{DeviceRole, Target, TargetMode, YieldTarget};
    let profile = ShotProfile {
        id: "p".into(),
        name: "Adaptive".into(),
        bean_profile: false,
    };
    let mut doc = empty();
    doc = edit(doc, add(StepKindName::Pour)).doc;
    doc = edit(
        doc,
        RecipeEditOp::AddStep {
            kind: StepKindName::Shot,
            at: Some(0),
            method: None,
            profile: Some(profile.clone()),
        },
    )
    .doc;
    doc = edit(doc, add(StepKindName::Water)).doc;
    let pour = doc.steps[1].id.clone();
    let shot = doc.steps[0].id.clone();
    let ops = vec![
        RecipeEditOp::SetName { name: "N".into() },
        RecipeEditOp::SetDetails {
            drinker: Some("Sam".into()),
            notes: Some("n".into()),
        },
        RecipeEditOp::SetPinned { rank: Some(2) },
        RecipeEditOp::SetIcon {
            glyph: Some("tea".into()),
        },
        RecipeEditOp::SetUsually {
            coffee: Some(UsualCoffee {
                coffee_key: "k".into(),
                name: "Guji".into(),
                roaster: None,
            }),
            grinder_id: Some("g".into()),
        },
        RecipeEditOp::SetGrinderSettings {
            model: "motto".into(),
            settings_json: Some(r#"{"rpm":80}"#.into()),
        },
        RecipeEditOp::SetBrew {
            change: BrewChange::DoseG { g: 16.5 },
        },
        RecipeEditOp::SetBrew {
            change: BrewChange::Water {
                water: YieldTarget::Ratio(16.0),
            },
        },
        RecipeEditOp::SetBrew {
            change: BrewChange::WaterMode {
                mode: de1_domain::YieldMode::Ratio,
            },
        },
        RecipeEditOp::RemoveHandBrew,
        RecipeEditOp::SetStepLabel {
            id: pour.clone(),
            label: Some("Swirl".into()),
        },
        RecipeEditOp::SetStepField {
            id: pour.clone(),
            field: StepField::Target {
                target: Some(Target {
                    mode: TargetMode::Add,
                    g: 50.0,
                    on: DeviceRole::DoseScale,
                }),
            },
        },
        RecipeEditOp::SetStepField {
            id: pour.clone(),
            field: StepField::DurationS { s: Some(30) },
        },
        RecipeEditOp::SetStepField {
            id: shot.clone(),
            field: StepField::ShotYield {
                yield_target: Some(YieldTarget::Grams(36.0)),
            },
        },
        RecipeEditOp::SetStepField {
            id: shot.clone(),
            field: StepField::Profile {
                profile: ShotProfile {
                    bean_profile: true,
                    ..profile
                },
            },
        },
        RecipeEditOp::RemoveStep { id: shot.clone() },
        RecipeEditOp::MoveStep { id: shot, to: 2 },
        RecipeEditOp::AddStep {
            kind: StepKindName::Instruction,
            at: Some(1),
            method: None,
            profile: None,
        },
    ];
    for op in ops {
        let r = edit(doc.clone(), op.clone());
        assert_eq!(r.refused, None, "{op:?}");
        assert!(
            recipe_dirty(written(&doc), written(&r.doc)),
            "{op:?} changed nothing"
        );
        let back = undo(r.doc.clone(), &r);
        assert!(json_value_eq(&written(&doc), &written(&back)), "{op:?}");
    }
}

#[test]
fn a_field_of_another_kind_or_a_bad_number_is_refused() {
    use de1_domain::StepField;
    let doc = edit(empty(), add(StepKindName::Pour)).doc;
    let id = doc.steps[0].id.clone();
    let r = edit(
        doc.clone(),
        RecipeEditOp::SetStepField {
            id: id.clone(),
            field: StepField::MilkG { g: Some(100.0) },
        },
    );
    assert_eq!(r.refused, Some(EditRefusal::NotThisKind));
    let r = edit(
        doc.clone(),
        RecipeEditOp::SetBrew {
            change: de1_domain::BrewChange::DoseG { g: -1.0 },
        },
    );
    assert_eq!(r.refused, Some(EditRefusal::BadValue));
    let r = edit(
        doc,
        RecipeEditOp::AddStep {
            kind: StepKindName::Shot,
            at: None,
            method: None,
            profile: None,
        },
    );
    assert_eq!(r.refused, Some(EditRefusal::NeedsProfile));
}

#[test]
fn the_bridge_answers_every_listed_fn() {
    let doc = written(&edit(empty(), add(StepKindName::Pour)).doc);
    let out = recipe_call(
        "recipe_edit",
        &json!({"doc": doc, "op": {"type": "setName", "content": {"name": "V60"}}}).to_string(),
    )
    .unwrap();
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["doc"]["name"], "V60");
    assert_eq!(out["view"]["name"], "V60");
    assert_eq!(out["undo"]["type"], "restoreFields");
    let builtins: Value =
        serde_json::from_str(&recipe_call("builtin_recipes", "{}").unwrap()).unwrap();
    assert_eq!(builtins.as_array().unwrap().len(), 13);
    let templates: Value =
        serde_json::from_str(&recipe_call("recipe_templates", "null").unwrap()).unwrap();
    assert_eq!(templates.as_array().unwrap().len(), 17);
    let drinks = recipe_call(
        "builtin_drinks",
        r#"{"bean": null, "brew": {"id": "p-1", "name": "Adaptive"}}"#,
    );
    let drinks: Value = serde_json::from_str(&drinks.unwrap()).unwrap();
    assert_eq!(drinks[0]["id"], "builtin:drink-espresso");
    assert_eq!(drinks[0]["steps"][0]["profile"]["name"], "Adaptive");
}

#[test]
fn the_roundtrip_vectors_change_only_the_name() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/conformance/recipe_roundtrip.json"
    );
    let file: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for c in file["cases"].as_array().unwrap() {
        let mut want = c["input"]["doc"].clone();
        want["name"] = c["input"]["op"]["content"]["name"].clone();
        assert!(json_value_eq(&c["expected"]["doc"], &want), "{}", c["name"]);
    }
}

// ── The scale a recipe weighs on (#877, DECISIONS X48) ──

#[test]
fn a_recipe_without_the_key_weighs_on_the_cup_scale_and_gains_none() {
    let d = empty();
    assert_eq!(d.weigh_on, DeviceRole::CupScale);
    assert!(written(&d).get("weighOn").is_none());
    let mut v = written(&d);
    v["weighOn"] = json!("doseScale");
    let dose = RecipeDoc::from_value(v.clone()).unwrap();
    assert_eq!(dose.weigh_on, DeviceRole::DoseScale);
    assert!(json_value_eq(&written(&dose), &v), "kept as stored");
    // A device that isn't a scale, or one from a newer Crema: kept opaque.
    for odd in ["de1", "kettleScale"] {
        v["weighOn"] = json!(odd);
        assert!(RecipeDoc::from_value(v.clone()).is_err(), "{odd}");
    }
}

#[test]
fn the_scale_is_set_undone_and_offered_without_machine_steps_only() {
    let set = |on| RecipeEditOp::SetWeighOn { on };
    let start = edit(empty(), add(StepKindName::Pour)).doc;
    let r = edit(start.clone(), set(DeviceRole::DoseScale));
    assert_eq!(r.view.weigh_on, Some(DeviceRole::DoseScale));
    assert_eq!(r.view.needs, [DeviceRole::DoseScale]);
    assert!(recipe_dirty(written(&start), written(&r.doc)));
    let back = undo(r.doc.clone(), &r);
    assert!(json_value_eq(&written(&back), &written(&start)));
    // A machine step takes the choice away; removing it brings it back.
    let wet = edit(r.doc, add(StepKindName::Water));
    assert_eq!(wet.view.weigh_on, None);
    assert_eq!(de1_domain::recipe_weighs_on(&wet.doc), DeviceRole::CupScale);
    let dry = undo(wet.doc.clone(), &wet);
    assert_eq!(de1_domain::recipe_weighs_on(&dry), DeviceRole::DoseScale);
    let no = edit(dry, set(DeviceRole::Grinder));
    assert_eq!(no.refused, Some(EditRefusal::BadValue));
}

#[test]
fn a_dose_scale_recipe_without_that_scale_says_it_waits() {
    let mut d = empty();
    d = edit(d, add(StepKindName::Pour)).doc;
    let id = d.steps[0].id.clone();
    let target = Some(de1_domain::Target {
        mode: de1_domain::TargetMode::Total,
        g: 100.0,
        on: DeviceRole::CupScale,
    });
    let field = de1_domain::StepField::Target { target };
    d = edit(d, RecipeEditOp::SetStepField { id, field }).doc;
    d.weigh_on = DeviceRole::DoseScale;
    let texts = |scales: &[DeviceRole]| {
        let facts = RecipeFacts {
            device: Some(de1_domain::RecipeDeviceFacts {
                scales: scales.to_vec(),
                ..de1_domain::RecipeDeviceFacts::default()
            }),
            ..RecipeFacts::default()
        };
        de1_domain::validate_recipe(&d, &facts)
            .into_iter()
            .map(|i| i.text)
            .collect::<Vec<_>>()
    };
    let waits = "No dose scale: it waits for a tap".to_owned();
    assert!(texts(&[DeviceRole::CupScale]).contains(&waits));
    assert!(!texts(&[DeviceRole::DoseScale]).contains(&waits));
}
