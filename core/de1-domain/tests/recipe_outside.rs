//! Recipes as decaid and Decenza files, checked against a model of what each
//! app reads (the parsers named in `recipe_outside`). All names invented.
use de1_domain::crema_profile::{CremaProfile, ProfileSource, from_wire};
use de1_domain::recipe_import::{
    ImportChoices, ImportContainer, ImportGrinder, ImportLibraryFacts, recipe_import_apply,
    recipe_import_preview,
};
use de1_domain::{
    ShareFormat, ShareItemKind, ShotProfile, TemplateCtx, recipe_from_template,
    recipe_share_formats, recipe_templates,
};
use serde_json::{Value, json};

const CUSTOM: &str = "0191-custom";

/// Two steps, so a pre-infusion and a limiter travel; 92 °C, 36 g.
fn profile() -> CremaProfile {
    let v2 = json!({"version": "2", "title": "Example profile", "notes": "", "author": "",
        "beverage_type": "espresso", "target_volume": 120, "target_weight": 36, "tank_temperature": 0,
        "target_volume_count_start": 1, "steps": [
            {"name": "Fill", "temperature": 92, "sensor": "coffee", "pump": "flow", "transition": "fast",
             "flow": 4.1, "seconds": 8, "volume": 100, "exit": {"type": "pressure", "condition": "over", "value": 3.3}},
            {"name": "Pull", "temperature": 91.5, "sensor": "coffee", "pump": "pressure", "transition": "smooth",
             "pressure": 8.6, "seconds": 25, "volume": 0, "weight": 30.5, "limiter": {"value": 3.5, "range": 0.6}}]});
    let mut p = from_wire(&de1_domain::profile_import::import_v2_json(&v2.to_string()).unwrap());
    p.id = CUSTOM.into();
    p.source = ProfileSource::Custom;
    p
}

fn shot(extra: &Value) -> Value {
    let mut step = json!({"id": "s_shot0001", "kind": "shot",
        "profile": {"type": "profile", "id": CUSTOM, "name": "Example profile"}});
    for (k, v) in extra.as_object().unwrap() {
        step[k] = v.clone();
    }
    step
}

fn recipe(steps: &[Value]) -> Value {
    json!({"v": 1, "id": "recipe:01910f80-7a3b-7c54-b2d1-23a4f8e9cd00", "name": "Morning cup",
        "notes": "Example note", "drinker": "Example person", "createdAt": 1, "updatedAt": 1,
        "usually": {"grinderId": "g1", "coffee": {"coffeeKey": "k", "name": "Example coffee", "roaster": "Example roaster"}},
        "steps": steps})
}

fn formats(doc: &Value) -> Vec<ShareFormat> {
    recipe_share_formats(
        doc,
        &[profile()],
        &[ImportGrinder {
            id: "g1".into(),
            name: "Example grinder".into(),
            preset_id: None,
        }],
        &[ImportContainer {
            id: "cup1".into(),
            name: "Example cup".into(),
            empty_weight_g: 210.0,
        }],
    )
    .unwrap()
    .formats
}

/// The `format` row of `doc`: its words and its file.
fn made(doc: &Value, format: &str) -> (String, Option<Value>) {
    let row = formats(doc)
        .into_iter()
        .find(|f| f.format == format)
        .unwrap();
    let file = row.file.map(|f| serde_json::from_str(&f.text).unwrap());
    (row.detail, file)
}

/// Import `file`; the stored recipe.
fn imported(file: &Value) -> Value {
    let preview =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    serde_json::to_value(&result).unwrap()["recipes"][0].clone()
}

fn choices() -> ImportChoices {
    ImportChoices {
        recipe_id: "recipe:01910f80-7a3b-7c54-b2d1-23a4f8e9cd01".into(),
        now_ms: 2,
        new_profile_ids: vec!["01910f80-7a3b-7c54-b2d1-23a4f8e9cd02".into()],
        grind_bag_id: None,
        references: Default::default(),
    }
}

/// `Workflow.fromJson` then `toJson`, for what it keeps and what it throws
/// on (a missing number, title or step field).
fn through_decaid(v: &Value) -> Value {
    let n = |v: &Value| v.as_f64().expect("decaid throws on a missing number");
    let int = |v: &Value| json!(n(v).trunc());
    let s = |v: &Value| {
        v.as_str()
            .expect("decaid throws on a missing string")
            .to_owned()
    };
    let some =
        |v: &Value, f: &dyn Fn(&Value) -> Value| if v.is_null() { Value::Null } else { f(v) };
    let p = &v["profile"];
    assert!(!s(&p["title"]).is_empty());
    let steps: Vec<Value> = p["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|st| {
            let pump = s(&st["pump"]);
            json!({"name": s(&st["name"]), "pump": pump, "transition": s(&st["transition"]),
                "exit": some(&st["exit"], &|e| json!({"type": s(&e["type"]), "condition": s(&e["condition"]), "value": n(&e["value"])})),
                "volume": n(&st["volume"]), "seconds": n(&st["seconds"]), "weight": some(&st["weight"], &|w| json!(n(w))),
                "temperature": n(&st["temperature"]), "sensor": s(&st["sensor"]), pump.clone(): n(&st[&pump]),
                "limiter": some(&st["limiter"], &|l| json!({"value": n(&l["value"]), "range": n(&l["range"])}))})
        })
        .collect();
    let mut out = json!({"id": s(&v["id"]), "name": s(&v["name"]), "description": s(&v["description"]),
        "profile": {"version": p["version"], "title": p["title"], "notes": p["notes"], "author": p["author"],
            "beverage_type": p["beverage_type"], "steps": steps, "target_volume": n(&p["target_volume"]),
            "target_weight": n(&p["target_weight"]), "target_volume_count_start": int(&p["target_volume_count_start"]),
            "tank_temperature": n(&p["tank_temperature"])},
        "context": v["context"],
        "steamSettings": {"targetTemperature": 150, "duration": 50, "flow": 0.8, "stopAtTemperature": 0.0},
        "hotWaterData": {"targetTemperature": 75, "duration": 30, "volume": 50, "flow": 10.0},
        "rinseData": {"targetTemperature": 90, "duration": 10, "flow": 6.0}});
    for (block, whole) in [
        ("steamSettings", &["targetTemperature", "duration"][..]),
        (
            "hotWaterData",
            &["targetTemperature", "duration", "volume"][..],
        ),
    ] {
        if !v[block].is_null() {
            for key in whole {
                out[block][key] = int(&v[block][key]);
            }
            out[block]["flow"] = json!(n(&v[block]["flow"]));
        }
    }
    out
}

#[test]
fn a_flat_white_as_a_decaid_workflow_makes_the_same_shot_there() {
    let doc = recipe(&[
        shot(
            &json!({"doseG": 18.2, "yieldTarget": {"mode": "ratio", "value": 2.0}, "tempOffsetC": 1.5}),
        ),
        json!({"id": "s_steam001", "kind": "steam", "milkG": 130, "steamS": 28}),
        shot(&json!({"id": "s_shot0002"})),
        json!({"id": "s_stir0001", "kind": "stir", "advance": "manual"}),
    ]);
    let (detail, file) = made(&doc, "decaid");
    assert_eq!(
        detail,
        "one shot, steam; order, shot 2 and hand steps dropped"
    );
    let there = through_decaid(&file.unwrap());
    assert_eq!(there["context"]["targetDoseWeight"], 18.2);
    assert_eq!(there["context"]["targetYield"], 36.4);
    let temps: Vec<_> = there["profile"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["temperature"].as_f64().unwrap())
        .collect();
    assert_eq!(temps, [93.5, 93.0]);
    assert_eq!(there["profile"]["target_weight"], 36.4);
    assert_eq!(there["steamSettings"]["duration"], 28.0);
    assert_eq!(there["steamSettings"]["targetTemperature"], 150.0);
    assert!(!there.to_string().contains("Example person"));

    // Back from decaid it is the recipe that left, whole.
    let back = imported(&there);
    assert_eq!(back["name"], "Morning cup");
    assert_eq!(back["notes"], "Example note");
    assert_eq!(back["provenance"]["format"], "decaid");
    let steps = back["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[0]["tempOffsetC"], 1.5);
    assert_eq!(steps[0]["yieldTarget"]["mode"], "ratio");
    assert_eq!(steps[1]["milkG"], 130.0);
}

#[test]
fn a_shot_changed_in_decaid_comes_back_as_decaid_has_it() {
    let doc = recipe(&[
        shot(&json!({"doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}})),
        json!({"id": "s_steam001", "kind": "steam", "steamS": 28}),
    ]);
    let there = through_decaid(&made(&doc, "decaid").1.unwrap());
    let edits: [(&str, Value); 4] = [
        ("/context/targetDoseWeight", json!(20.0)),
        ("/context/targetYield", json!(45)),
        ("/profile/steps/1/pressure", json!(6)),
        ("/context/extras/crema.recipe/version", json!(2)),
    ];
    for (path, value) in edits {
        let mut v = there.clone();
        *v.pointer_mut(path).unwrap() = value;
        let back = imported(&v);
        assert_eq!(back["steps"].as_array().unwrap().len(), 1, "{path}");
        assert_eq!(
            back["steps"][0]["doseG"], v["context"]["targetDoseWeight"],
            "{path}"
        );
        let said = recipe_import_preview(v.to_string().as_bytes(), &ImportLibraryFacts::default())
            .unwrap()
            .rows;
        assert!(
            said.iter().any(|r| r.what == "Other steps"),
            "{path}: {said:?}"
        );
    }
    // A new name there is kept; it isn't the shot.
    let mut v = there;
    v["name"] = json!("Renamed cup");
    let back = imported(&v);
    assert_eq!(back["name"], "Renamed cup");
    assert_eq!(back["steps"].as_array().unwrap().len(), 2);
}

#[test]
fn a_long_black_as_a_decenza_recipe_keeps_its_order_and_whole_numbers() {
    let doc = recipe(&[
        json!({"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 100.4}, "tempC": 85, "vesselId": "cup1"}),
        shot(
            &json!({"doseG": 18.2, "yieldTarget": {"mode": "ratio", "value": 2.2}, "tempOffsetC": -1, "preinfS": 12}),
        ),
    ]);
    let (detail, file) = made(&doc, "decenza");
    assert_eq!(
        detail,
        "one shot, water before; pre-infusion time, notes, grinder and who it\u{2019}s for dropped"
    );
    let file = file.unwrap();
    assert_eq!(file["profileTitle"], "Example profile");
    let embedded: Value = serde_json::from_str(file["profileJson"].as_str().unwrap()).unwrap();
    assert_eq!(
        embedded["steps"][0]["temperature"], 92.0,
        "the offset is its own field"
    );
    assert_eq!(
        (&file["doseG"], &file["yieldRatio"], &file["tempOffsetC"]),
        (&json!(18.2), &json!(2.2), &json!(-1.0))
    );
    assert!(file.get("yieldG").is_none());
    // Qt's `toInt` reads a fraction as 0.
    assert_eq!(
        file["hotWater"],
        json!({"hasWater": true, "vesselName": "Example cup", "volume": 100, "mode": "weight",
            "order": "before", "temperatureC": 85})
    );
    assert!(!file.to_string().contains("Example person"));

    let back = imported(&file);
    let steps = back["steps"].as_array().unwrap();
    assert_eq!(
        (&steps[0]["kind"], &steps[1]["kind"]),
        (&json!("water"), &json!("shot"))
    );
    assert_eq!(steps[1]["yieldTarget"]["value"], json!(2.2_f32));
    assert_eq!(back["requires"], json!([]), "it can run here");
}

#[test]
fn water_as_a_multiple_of_the_shot_is_its_grams() {
    let water =
        json!({"id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": 3}});
    // The step's yield, else the profile's 36 g.
    for (yield_target, grams) in [
        (json!({"mode": "grams", "value": 40}), 120),
        (Value::Null, 108),
    ] {
        let doc = recipe(&[shot(&json!({"yieldTarget": yield_target})), water.clone()]);
        let decenza = made(&doc, "decenza").1.unwrap();
        assert_eq!(decenza["hotWater"]["volume"], grams);
        assert_eq!(decenza["hotWater"]["order"], "after");
        assert_eq!(
            decenza["hotWater"]["vesselName"], "Morning cup",
            "Decenza drops water without a vessel"
        );
        let decaid = made(&doc, "decaid").1.unwrap();
        assert_eq!(decaid["hotWaterData"]["volume"], grams);
    }
    // Before the shot there is nothing to multiply.
    let doc = recipe(&[water, shot(&json!({}))]);
    let (detail, file) = made(&doc, "decenza");
    assert_eq!(
        detail,
        "one shot; the water, notes, grinder and who it\u{2019}s for dropped"
    );
    assert!(file.unwrap().get("hotWater").is_none());
}

#[test]
fn a_recipe_without_the_machine_has_only_cremas_format() {
    let hand = recipe(&[
        json!({"id": "s_pour0001", "kind": "pour", "advance": "auto",
        "target": {"mode": "total", "g": 250, "on": "cupScale"}}),
    ]);
    let rows = formats(&hand);
    let shown: Vec<_> = rows
        .iter()
        .map(|f| (f.format.as_str(), f.detail.as_str(), f.file.is_some()))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "crema",
                ".crema-recipe.json \u{b7} everything but who it\u{2019}s for, read back exactly",
                true
            ),
            ("decaid", "Machine recipes only", false),
            ("decenza", "Machine recipes only", false),
        ]
    );
    let tea = recipe(&[
        json!({"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 250}}),
    ]);
    assert_eq!(
        made(&tea, "decaid"),
        ("Recipes with a shot only".into(), None)
    );
    let file = made(&tea, "decenza").1.unwrap();
    assert_eq!(file["profileTitle"], "");
    assert_eq!(imported(&file)["steps"][0]["kind"], "water");

    let mut newer = recipe(&[shot(&json!({}))]);
    newer["requires"] = json!(["frothing"]);
    assert_eq!(made(&newer, "decaid"), ("Needs a newer Crema".into(), None));
    assert!(made(&newer, "crema").1.is_some());

    let mut lost = recipe(&[shot(&json!({}))]);
    lost["steps"][0]["profile"]["id"] = json!("gone");
    assert!(made(&lost, "decenza").1.is_none());
}

#[test]
fn a_built_in_profile_travels_whole() {
    let id = &de1_domain::builtin_profiles()[0];
    let mut doc = recipe(&[shot(&json!({}))]);
    doc["steps"][0]["profile"]["id"] = json!(id.id);
    let file = made(&doc, "decaid").1.unwrap();
    assert_eq!(file["profile"]["title"], id.title);
    assert_eq!(
        file["profile"]["steps"].as_array().unwrap().len(),
        id.steps.len()
    );
}

/// The drinks people start from, through both apps and back.
#[test]
fn every_template_exports_to_files_that_import() {
    let ctx = TemplateCtx {
        bag_profile_link: true,
        current_profile: Some(ShotProfile {
            id: CUSTOM.into(),
            name: "Example profile".into(),
            bean_profile: false,
        }),
    };
    let mut decaid = 0;
    for t in recipe_templates() {
        let doc = recipe_from_template(&t.slug, &ctx, "recipe:t", 1).unwrap();
        let doc = serde_json::to_value(doc).unwrap();
        for row in formats(&doc) {
            let Some(file) = row.file else { continue };
            let file: Value = serde_json::from_str(&file.text).unwrap();
            let back = imported(&file);
            assert_eq!(back["provenance"]["format"], row.format, "{}", t.slug);
            if row.format == "decaid" {
                decaid += 1;
                let back = imported(&through_decaid(&file));
                let kinds = |v: &Value| -> Vec<Value> {
                    let steps = v["steps"].as_array().unwrap();
                    steps.iter().map(|s| s["kind"].clone()).collect()
                };
                assert_eq!(kinds(&back), kinds(&doc), "{}", t.slug);
            }
        }
    }
    assert!(decaid >= 8, "{decaid}");
}

/// Both apps refuse a recipe or a profile without a name.
#[test]
fn an_unnamed_recipe_gets_a_name_outside() {
    let mut doc = recipe(&[shot(&json!({}))]);
    doc["name"] = json!(" ");
    let mut unnamed = profile();
    unnamed.name = String::new();
    let rows = recipe_share_formats(&doc, &[unnamed], &[], &[])
        .unwrap()
        .formats;
    for (row, title) in rows[1..].iter().zip(["/profile/title", "/profileTitle"]) {
        let file: Value = serde_json::from_str(&row.file.as_ref().unwrap().text).unwrap();
        assert_eq!(file["name"], "Untitled recipe", "{}", row.format);
        assert_eq!(file.pointer(title).unwrap(), "Untitled profile");
    }
}

/// The fuzz corpus holds what Crema writes; `CREMA_WRITE_CORPUS=1` renews it.
#[test]
fn the_fuzz_corpus_holds_cremas_own_files() {
    let doc = recipe(&[
        shot(
            &json!({"doseG": 18.2, "yieldTarget": {"mode": "ratio", "value": 2.0}, "tempOffsetC": 1.5}),
        ),
        json!({"id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": 2}}),
        json!({"id": "s_stir0001", "kind": "stir", "advance": "manual"}),
    ]);
    for row in formats(&doc) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fuzz/corpus/fuzz_recipe_import")
            .join(format!("crema-writes-{}.json", row.format));
        let text = row.file.unwrap().text;
        if std::env::var_os("CREMA_WRITE_CORPUS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{path:?}");
    }
}

/// A file from elsewhere can hold a dose below zero; both apps refuse one.
#[test]
fn amounts_below_zero_are_left_out() {
    let doc = recipe(&[
        shot(&json!({"doseG": -5, "yieldTarget": {"mode": "grams", "value": -36}})),
        json!({"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": -100}}),
    ]);
    let decenza = made(&doc, "decenza").1.unwrap();
    for key in ["doseG", "yieldG", "hotWater"] {
        assert!(decenza.get(key).is_none(), "{key}");
    }
    let decaid = made(&doc, "decaid").1.unwrap();
    assert!(decaid["context"].get("targetDoseWeight").is_none());
    assert_eq!(
        decaid["context"]["targetYield"], 36.0,
        "the profile's, as here"
    );
}

#[test]
fn the_sheet_lists_what_each_file_holds() {
    let doc = recipe(&[
        json!({"id": "s_water001", "kind": "water", "vesselId": "cup1",
            "amount": {"mode": "grams", "value": 100}}),
        shot(&json!({"doseG": 18})),
        json!({"id": "s_shot0002", "kind": "shot",
            "profile": {"type": "profile", "id": "gone", "name": "Example lost profile"}}),
    ]);
    let rows = formats(&doc);
    let list = |format: &str| -> Vec<String> {
        let row = rows.iter().find(|f| f.format == format).unwrap();
        row.contents
            .iter()
            .map(|i| format!("{:?}: {} | {}", i.kind, i.title, i.detail))
            .collect()
    };
    assert_eq!(
        list("crema"),
        [
            "Recipe: Morning cup | 3 steps",
            "Profile: Example profile | custom \u{b7} embedded in full",
            "Profile: Example lost profile | by id \u{b7} not on this device",
            "Coffee: Example coffee \u{b7} Example roaster | usually with, by name",
            "Container: Example cup \u{b7} 210 g empty | container ref",
            "Grinder: Example grinder | grinder ref (usually with)",
            "LeftOut: Left out | who it\u{2019}s for",
        ]
    );
    assert_eq!(
        list("decaid"),
        [
            "Recipe: Morning cup | with the whole Crema recipe inside",
            "Profile: Example profile | embedded in full",
            "Coffee: Example coffee \u{b7} Example roaster | by name",
            "Grinder: Example grinder | by name",
            "LeftOut: Left out | order, shot 2 and who it\u{2019}s for",
        ]
    );
    assert_eq!(
        list("decenza"),
        [
            "Recipe: Morning cup | 2 of 3 steps",
            "Profile: Example profile | embedded in full",
            "Coffee: Example coffee \u{b7} Example roaster | by name",
            "Container: Example cup | by name",
            "LeftOut: Left out | shot 2, notes, grinder and who it\u{2019}s for",
        ]
    );
    let cup = rows[0]
        .contents
        .iter()
        .find(|i| i.kind == ShareItemKind::Container);
    assert_eq!(
        cup.unwrap().id.as_deref(),
        Some("cup1"),
        "the cup here, to draw it"
    );
    // Every title is in the file it is listed for, the drinker in none.
    for row in &rows {
        let text = &row.file.as_ref().unwrap().text;
        assert!(!text.contains("Example person"), "{}", row.format);
        for item in row
            .contents
            .iter()
            .filter(|i| !matches!(i.kind, ShareItemKind::Coffee | ShareItemKind::LeftOut))
        {
            let name = item.title.split(" \u{b7} ").next().unwrap();
            assert!(text.contains(name), "{}: {name}", row.format);
        }
    }
}

#[test]
fn the_note_fits_the_recipe() {
    let note = |doc: &Value| {
        recipe_share_formats(doc, &[profile()], &[], &[])
            .unwrap()
            .note
    };
    let mut doc = recipe(&[shot(&json!({}))]);
    assert!(note(&doc).unwrap().starts_with("Your coffee goes by name"));
    doc["usually"] = json!({});
    assert_eq!(note(&doc), None);
    let hand = recipe(&[json!({"id": "s_pour0001", "kind": "pour",
        "target": {"mode": "total", "g": 250, "on": "cupScale"}, "advance": "auto"})]);
    assert!(note(&hand).unwrap().starts_with("No other app"));
    let refused = &recipe_share_formats(&hand, &[], &[], &[]).unwrap().formats[1];
    assert!(refused.file.is_none() && refused.contents.is_empty());
}

/// What a person set on a profile, without what is this device's own: its id,
/// pin, last use and its segments' ids.
fn profile_facts(p: &CremaProfile) -> Value {
    let mut v = serde_json::to_value(p).unwrap();
    for key in ["id", "source", "pinned", "lastUsed"] {
        v.as_object_mut().unwrap().remove(key);
    }
    for segment in v["segments"].as_array_mut().unwrap() {
        segment.as_object_mut().unwrap().remove("id");
    }
    v
}

/// Review of #1227: a profile with "Stop on weight" off came back with it on.
#[test]
fn a_custom_profile_comes_back_from_a_crema_file_as_it_was() {
    let mut plain = profile();
    plain.notes = "Example notes".into();
    plain.author = "Example author".into();
    plain.tags.clear();
    let mut off = plain.clone();
    off.stop_on_weight = false;
    off.auto_tare = false;
    off.tags = vec!["Example tag".into()];
    off.roast = Some(de1_domain::crema_profile::Roast::Dark);
    let mut ratio = plain.clone();
    ratio.dose = 18.0;
    ratio.yield_mode = de1_domain::YieldMode::Ratio;
    ratio.target_ratio = 2.5;
    ratio.yield_out = 45.0;
    for (what, p) in [("plain", plain), ("stops off", off), ("ratio", ratio)] {
        let mut doc = recipe(&[shot(&json!({}))]);
        doc["drinker"] = Value::Null;
        let rows = recipe_share_formats(&doc, std::slice::from_ref(&p), &[], &[]);
        let row = &rows.unwrap().formats[0];
        assert!(
            row.detail.contains("everything, read back exactly"),
            "{what}: {}",
            row.detail
        );
        let text = &row.file.as_ref().unwrap().text;
        let preview = recipe_import_preview(text.as_bytes(), &ImportLibraryFacts::default());
        let result = recipe_import_apply(&preview.unwrap(), &choices()).unwrap();
        assert_eq!(
            profile_facts(&result.profiles[0]),
            profile_facts(&p),
            "{what}"
        );
    }
}

/// Review of #1227: the Decenza row said "one shot, steam" of a recipe whose
/// notes it left out. Since #1241 its steam comes back as a Steam step, so
/// the row no longer warns of "Needs a newer Crema".
#[test]
fn the_decenza_row_names_what_it_leaves_out() {
    let steam = json!({"id": "s_steam001", "kind": "steam", "steamS": 28});
    let (detail, file) = made(&recipe(&[shot(&json!({})), steam]), "decenza");
    assert!(detail.contains("notes"), "{detail}");
    assert!(detail.contains("grinder"), "{detail}");
    assert!(!detail.contains("newer"), "{detail}");
    let back = imported(&file.unwrap());
    assert_eq!(back["steps"][1]["kind"], "steam");
    assert_eq!(back["steps"][1]["steamS"], 28.0);
    assert_eq!(back["requires"], json!([]), "{back}");
}

/// Crema steams for 120 s at most; a longer time can come from a file.
#[test]
fn no_file_steams_longer_than_crema_does() {
    for steam_s in [120.4, 121.0, 600.0] {
        let doc = recipe(&[
            shot(&json!({})),
            json!({"id": "s_steam001", "kind": "steam", "steamS": steam_s}),
        ]);
        let decaid = made(&doc, "decaid").1.unwrap();
        assert_eq!(decaid["steamSettings"]["duration"], 120, "{steam_s}");
        let decenza = made(&doc, "decenza").1.unwrap();
        assert_eq!(decenza["steam"]["durationSec"], 120, "{steam_s}");
    }
}

/// A file carries the recipe, not this household: the grinder goes by its
/// model and name, the cup by its name.
#[test]
fn no_file_carries_a_local_grinder_or_vessel_id() {
    let mut doc = recipe(&[
        shot(&json!({})),
        json!({"id": "s_water001", "kind": "water", "vesselId": "local-cup-7",
            "amount": {"mode": "grams", "value": 100}}),
    ]);
    doc["usually"]["grinderId"] = json!("local-grinder-7");
    let grinder = |id: &str| ImportGrinder {
        id: id.into(),
        name: "Example grinder".into(),
        preset_id: Some("example-model".into()),
    };
    let cup = |id: &str| ImportContainer {
        id: id.into(),
        name: "Example cup".into(),
        empty_weight_g: 210.0,
    };
    for (grinders, cups) in [
        (vec![grinder("local-grinder-7")], vec![cup("local-cup-7")]),
        // Neither is in the library any more.
        (vec![], vec![]),
    ] {
        let listed = !grinders.is_empty();
        for row in recipe_share_formats(&doc, &[profile()], &grinders, &cups)
            .unwrap()
            .formats
        {
            let text = row.file.unwrap().text;
            assert!(!text.contains("local-"), "{} {listed}: {text}", row.format);
            if row.format == "crema" {
                let library = ImportLibraryFacts {
                    grinders: vec![grinder("there-grinder")],
                    containers: vec![cup("there-cup")],
                    ..Default::default()
                };
                let preview = recipe_import_preview(text.as_bytes(), &library).unwrap();
                let back = recipe_import_apply(&preview, &choices()).unwrap();
                let back = serde_json::to_value(&back.recipes[0]).unwrap();
                let found = |id: &str| if listed { json!(id) } else { Value::Null };
                assert_eq!(back["usually"]["grinderId"], found("there-grinder"));
                assert_eq!(back["steps"][1]["vesselId"], found("there-cup"));
            }
        }
    }
}

/// "Read back exactly" is said of a file only when it is; one Crema itself
/// would refuse isn't offered.
#[test]
fn the_crema_row_promises_what_the_importer_does() {
    let row = |doc: &Value| made(doc, "crema");
    let mut own = recipe(&[shot(&json!({}))]);
    own["drinker"] = Value::Null;
    assert!(row(&own).0.ends_with("everything, read back exactly"));

    let mut gone = own.clone();
    gone["steps"][0]["profile"]["id"] = json!("gone");
    let (detail, file) = row(&gone);
    assert!(
        detail.contains("a profile that isn\u{2019}t on this device"),
        "{detail}"
    );
    assert!(file.is_some());

    let mut newer = own.clone();
    newer["v"] = json!(2);
    let (detail, file) = row(&newer);
    assert!(detail.ends_with("read by a newer Crema only"), "{detail}");
    assert!(file.is_some());

    let stir = json!({"kind": "stir", "advance": "manual"});
    let mut long = own.clone();
    long["steps"] = json!(vec![stir; 101]);
    let mut broken = own;
    broken["steps"][0]["doseG"] = json!("18");
    for (doc, why) in [
        (long, "This recipe has too many steps to import"),
        (broken, "This recipe has parts Crema can\u{2019}t read"),
    ] {
        assert_eq!(row(&doc), (why.to_owned(), None));
    }
}

/// Notes and steam edited in decaid: the notes are taken over, the steam is
/// named. Neither is lost without a word.
#[test]
fn what_else_was_changed_in_decaid_is_not_lost_silently() {
    let doc = recipe(&[
        shot(&json!({"doseG": 18})),
        json!({"id": "s_steam001", "kind": "steam", "steamS": 28}),
    ]);
    let there = through_decaid(&made(&doc, "decaid").1.unwrap());
    let parts = |v: &Value| {
        recipe_import_preview(v.to_string().as_bytes(), &ImportLibraryFacts::default())
            .unwrap()
            .rows
            .into_iter()
            .filter(|r| r.theirs == "changed in decaid")
            .map(|r| r.what)
            .collect::<Vec<_>>()
    };
    assert!(
        parts(&there).is_empty(),
        "decaid's own defaults are no change"
    );
    let mut v = there;
    v["description"] = json!("Less sweet");
    v["steamSettings"]["duration"] = json!(35);
    assert_eq!(parts(&v), ["Steam"]);
    let back = imported(&v);
    assert_eq!(back["notes"], "Less sweet");
    assert_eq!(back["steps"].as_array().unwrap().len(), 2);
    v["description"] = json!("");
    assert_eq!(imported(&v)["notes"], Value::Null);
}

/// Every field Crema writes to a recipe, and whether a file carries it. A new
/// one fails here until somebody has thought about what it says of the
/// person, their devices or their account.
#[test]
fn no_field_crema_writes_carries_private_data_into_a_file() {
    let travels = [
        "v",
        "requires",
        "id",
        "name",
        "steps",
        "brew",
        "usually",
        "weighOn",
        "grinderSettings",
        "icon",
        "notes",
        "credit",
        "sourceUrl",
        "provenance",
        "createdAt",
        "updatedAt",
    ];
    let home = ["pinRank", "drinker", "lastUsedAt", "deletedAt"];
    let mut known: Vec<&str> = travels.into_iter().chain(home).collect();
    let mut keys = de1_domain::RecipeDoc::KEYS.to_vec();
    known.sort_unstable();
    keys.sort_unstable();
    assert_eq!(keys, known, "does the new field belong in a file?");

    // Where a reference to this household can be, one is.
    let secret = "PRIVATE-00:11:22:33:44:55";
    let vessel = |mut step: Value| {
        step["vesselId"] = json!(secret);
        step
    };
    let mut doc = recipe(&[
        shot(&json!({})),
        vessel(json!({"id": "s_2", "kind": "steam", "steamS": 20})),
        vessel(json!({"id": "s_3", "kind": "water", "amount": {"mode": "grams", "value": 90}})),
        vessel(json!({"id": "s_4", "kind": "pour", "advance": "auto",
            "target": {"mode": "total", "g": 250, "on": "cupScale"}})),
    ]);
    doc["usually"]["grinderId"] = json!(secret);
    doc["drinker"] = json!(secret);
    doc["provenance"] = json!({"type": "fromShot", "shotId": secret});
    doc["importSource"] = json!({"machine": {"serialNumber": secret}, "account": secret});
    doc["grinderSettings"] = json!([{"grinderModel": "example-model", "settings": {"rpm": 900}}]);
    let library = (
        [ImportGrinder {
            id: secret.into(),
            name: "Example grinder".into(),
            preset_id: None,
        }],
        [ImportContainer {
            id: secret.into(),
            name: "Example cup".into(),
            empty_weight_g: 210.0,
        }],
    );
    for row in recipe_share_formats(&doc, &[profile()], &library.0, &library.1)
        .unwrap()
        .formats
    {
        let file = row.file.unwrap();
        assert!(!file.text.contains(secret), "{}: {}", row.format, file.text);
    }
}
