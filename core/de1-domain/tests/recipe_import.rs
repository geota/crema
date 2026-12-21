//! Import fixtures use the real source serializers' shapes and invented
//! names/values. No source file is executed and no machine state is loaded.
use de1_domain::recipe_import::{
    ImportChoices, ImportCoffee, ImportContainer, ImportGrinder, ImportLibraryFacts, ImportPreview,
    import_profile_fingerprint, recipe_import_apply, recipe_import_preview,
};
use de1_domain::{RecipeEntry, StepKind};
use serde_json::{Value, json};

const DSX2: &str = "app {\nprofile {Example profile}\nprofile_title {Example profile}\nprofile_filename example.tcl\ngrinder_dose_weight 18\ngrinder_setting 5.2\nsteam_disabled 0\nsteam_flow 250\nsteam_temperature 155\nsteam_timeout 37\nflush_seconds 3\nhotwater_flow 7.0\nwater_temperature 85\nwater_volume 120\n}\nskin {\nworkflow espresso\njug_size s\njug_auto 1\nwf_grind_show 1\n}\n";

fn choices() -> ImportChoices {
    ImportChoices {
        recipe_id: "recipe:01910f80-7a3b-7c54-b2d1-23a4f8e9cd00".into(),
        now_ms: 1790000000000,
        new_profile_ids: vec!["01910f80-7a3b-7c54-b2d1-23a4f8e9cd01".into()],
        grind_bag_id: None,
        references: Default::default(),
    }
}

fn profile() -> Value {
    json!({"version":"2", "title":"Example profile", "notes":"", "author":"", "beverage_type":"espresso", "steps":[{"name":"Pull", "temperature":92,"sensor":"coffee","pump":"pressure","transition":"fast","pressure":9,"seconds":25,"volume":0}],"target_volume":0,"target_weight":36,"target_volume_count_start":0,"tank_temperature":0})
}

#[test]
fn dsx2_favorite_has_no_embedded_profile_and_does_not_resolve_by_title() {
    let mut p = de1_domain::crema_profile::from_wire(
        &de1_domain::profile_import::import_v2_json(&profile().to_string()).unwrap(),
    );
    p.id = "local-profile".into();
    let library = ImportLibraryFacts {
        recipe_names: vec!["Example profile".into(), "example PROFILE (2)".into()],
        profiles: vec![p],
        grinders: vec![ImportGrinder {
            id: "grinder-1".into(),
            preset_id: Some("hand".into()),
            name: "Example grinder".into(),
        }],
        ..Default::default()
    };
    let preview = recipe_import_preview(DSX2.as_bytes(), &library).unwrap();
    assert_eq!(preview.name, "Example profile (3)");
    assert!(preview.matches.iter().all(|m| m.suggested_id.is_none()));
    let mut decisions = choices();
    decisions
        .references
        .insert("profile".into(), Some("local-profile".into()));
    decisions
        .references
        .insert("grinder".into(), Some("grinder-1".into()));
    let result = recipe_import_apply(&preview, &decisions).unwrap();
    assert!(result.profiles.is_empty());
    assert_eq!(result.writes.len(), 1);
    let RecipeEntry::Doc(recipe) = &result.recipes[0] else {
        panic!("espresso should be typed")
    };
    assert_eq!(recipe.steps.len(), 1);
    let StepKind::Shot(step) = &recipe.steps[0].kind else {
        panic!("shot step")
    };
    assert_eq!(step.dose_g, Some(18.0));
    assert!(step.yield_target.is_none(), "profile owns yield");
    assert_eq!(recipe.extra["importSource"], DSX2);
    assert_eq!(preview.grind.as_deref(), Some("5.2"));
    assert!(
        recipe.grinder_settings.is_empty(),
        "grind is never a recipe setting"
    );
}

/// #1241: a DSx2 latte steams. The flow and the jug are named as left out;
/// steam turned off in the file is no Steam step.
#[test]
fn a_dsx2_latte_gets_a_plain_steam_step() {
    let source = DSX2.replace("workflow espresso", "workflow latte");
    let preview = recipe_import_preview(source.as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(!preview.needs_newer_crema);
    let left: Vec<_> = preview
        .rows
        .iter()
        .filter(|r| r.what == "Steam flow" || r.what == "Jug")
        .map(|r| (r.what.as_str(), r.theirs.as_str()))
        .collect();
    assert_eq!(
        left,
        [("Steam flow", "2.5 ml/s"), ("Jug", "size s \u{b7} auto")]
    );
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    let RecipeEntry::Doc(recipe) = &result.recipes[0] else {
        panic!("a latte is a recipe Crema makes")
    };
    let StepKind::Steam(s) = &recipe.steps[1].kind else {
        panic!("steam step")
    };
    assert_eq!((s.steam_s, s.steam_temp_c), (Some(37.0), Some(155.0)));
    assert_eq!(
        (s.flow_ml_per_sec, s.disabled, s.heater_off),
        (None, None, None)
    );
    assert!(
        recipe.steps[1].extra.is_empty(),
        "{:?}",
        recipe.steps[1].extra
    );
    assert_eq!(recipe.extra["importSource"], source);

    let off = source.replace("steam_disabled 0", "steam_disabled 1");
    let preview = recipe_import_preview(off.as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert_eq!(preview.steps.len(), 1);
    assert!(
        preview
            .rows
            .iter()
            .any(|r| r.what == "Steam" && r.theirs == "steam off")
    );
}

#[test]
fn decenza_native_and_mcp_flow_units_match_and_water_order_is_explicit() {
    let mut file = json!({"id":3,"name":"Example drink","profileTitle":"Example profile", "coffeeName":"Example coffee","roasterName":"Example roaster", "doseG":19,"yieldMode":"ratio","yieldValue":2.1,"hotWaterJson":json!({"hasWater":true,"volume":110,"mode":"weight","flowRate":65,"temperatureC":88,"order":"before","vesselName":"Example cup","emptyWeightG":123.4}).to_string()});
    let library = ImportLibraryFacts {
        coffees: vec![ImportCoffee {
            coffee_key: "coffee-a".into(),
            name: "example coffee".into(),
            roaster: Some("Example roaster".into()),
            bag_ids: vec!["bag-a".into()],
        }],
        containers: vec![
            ImportContainer {
                id: "cup-a".into(),
                name: "Example cup".into(),
                empty_weight_g: 123.4,
            },
            ImportContainer {
                id: "cup-b".into(),
                name: "Example cup".into(),
                empty_weight_g: 90.0,
            },
        ],
        ..Default::default()
    };
    let preview = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    assert_eq!(
        preview
            .matches
            .iter()
            .find(|r| r.key == "container:0")
            .unwrap()
            .suggested_id
            .as_deref(),
        Some("cup-a")
    );
    let result = serde_json::to_value(recipe_import_apply(&preview, &choices()).unwrap()).unwrap();
    let steps = &result["recipes"][0]["steps"];
    assert_eq!(steps[0]["kind"], "water");
    assert_eq!(steps[0]["flowMlPerSec"], 6.5);
    assert_eq!(steps[0]["vesselId"], "cup-a");
    let step = de1_domain::RecipeStep::from_value(steps[0].clone(), "s_water");
    let StepKind::Water(w) = step.kind else {
        panic!("typed water")
    };
    let snapshot = w.vessel_snapshot.unwrap();
    assert_eq!(snapshot.name, "Example cup");
    assert_eq!(snapshot.empty_g, Some(123.4));
    assert_eq!(steps[1]["yieldTarget"]["mode"], "ratio");
    assert_eq!(
        result["recipes"][0]["usually"]["coffee"]["coffeeKey"],
        "coffee-a"
    );
    file.as_object_mut().unwrap().remove("hotWaterJson");
    file["hotWater"] = json!({"hasWater":true,"volumeMl":110,"mode":"weight","flowMlPerSec":6.5,"temperatureC":88,"order":"before"});
    let preview = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    let result = serde_json::to_value(recipe_import_apply(&preview, &choices()).unwrap()).unwrap();
    assert_eq!(result["recipes"][0]["steps"][0]["flowMlPerSec"], 6.5);
}

// A real local profile selection must not mask unrepresentable source facts.
fn local_profile_choice() -> (ImportLibraryFacts, ImportChoices) {
    let mut local = de1_domain::crema_profile::from_wire(
        &de1_domain::profile_import::import_v2_json(&profile().to_string()).unwrap(),
    );
    local.id = "local-profile".into();
    let library = ImportLibraryFacts {
        profiles: vec![local],
        ..Default::default()
    };
    let mut selected = choices();
    selected
        .references
        .insert("profile".into(), Some("local-profile".into()));
    (library, selected)
}

#[test]
fn decenza_rejects_malformed_overrides_even_with_selected_profile() {
    let (library, selected) = local_profile_choice();
    let source = json!({"id":1,"name":"Example drink","profileTitle":"Example profile",
        "hotWater":{"hasWater":true,"mode":"weight","volume":100}});
    let preview = recipe_import_preview(source.to_string().as_bytes(), &library).unwrap();
    let valid = recipe_import_apply(&preview, &selected).unwrap();
    let RecipeEntry::Doc(doc) = &valid.recipes[0] else {
        panic!("supported drink")
    };
    assert!(
        !de1_domain::validate_recipe(doc, &Default::default())
            .iter()
            .any(|i| i.code == de1_domain::IssueCode::ProfileMissing)
    );
    for patch in [
        json!({"yieldMode":"unknown"}),
        json!({"yieldMode":null}),
        json!({"yieldMode":"absolute"}),
        json!({"yieldMode":"ratio","yieldValue":0}),
        json!({"yieldMode":"none","yieldValue":36}),
        json!({"yieldValue":36}),
        json!({"yieldG":"bad"}),
        json!({"yieldG":"36"}),
        json!({"yieldRatio":{}}),
        json!({"yieldG":36,"yieldRatio":0}),
        json!({"yieldG":36,"yieldMode":"none"}),
        json!({"doseG":"bad"}),
        json!({"tempOffsetC":null}),
        json!({"tempOffsetC":true}),
        json!({"temperatureOverrideC":92}),
        json!({"profileTitle":false}),
        json!({"hotWaterJson":"bad"}),
    ] {
        let mut bad = source.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(
            recipe_import_preview(bad.to_string().as_bytes(), &library).is_err(),
            "{bad}"
        );
        let mut edited = serde_json::to_value(&preview).unwrap();
        edited["source"] = json!(bad.to_string());
        assert!(
            recipe_import_apply(&serde_json::from_value(edited).unwrap(), &selected).is_err(),
            "{bad}"
        );
    }
    for (key, value) in [
        ("order", json!(null)),
        ("order", json!(true)),
        ("order", json!("")),
        ("order", json!("middle")),
        ("temperatureC", json!("bad")),
        ("temperatureC", json!(null)),
        ("volumeMl", json!("bad")),
        ("flowRate", json!("bad")),
    ] {
        let mut bad = source.clone();
        bad["hotWater"][key] = value;
        assert!(
            recipe_import_preview(bad.to_string().as_bytes(), &library).is_err(),
            "{bad}"
        );
        let mut edited = serde_json::to_value(&preview).unwrap();
        edited["source"] = json!(bad.to_string());
        assert!(
            recipe_import_apply(&serde_json::from_value(edited).unwrap(), &selected).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn decenza_valid_sparse_and_native_none_keep_profile_defaults() {
    let (library, selected) = local_profile_choice();
    for fields in [
        json!({}),
        json!({"yieldMode":"none"}),
        json!({"yieldMode":"none","yieldValue":0}),
        json!({"yieldG":0}),
        json!({"yieldRatio":-1}),
    ] {
        let mut source = json!({"id":1,"name":"Example drink","profileTitle":"Example profile",
            "doseG":0,"tempOffsetC":-2,"hotWater":{"hasWater":true,"mode":"weight","volume":100,"temperatureC":87}});
        source
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let p = recipe_import_preview(source.to_string().as_bytes(), &library).unwrap();
        let result = recipe_import_apply(&p, &selected).unwrap();
        let RecipeEntry::Doc(doc) = &result.recipes[0] else {
            panic!("supported drink")
        };
        let StepKind::Shot(shot) = &doc.steps[0].kind else {
            panic!("absent order means after")
        };
        assert!(shot.yield_target.is_none());
        assert_eq!(shot.dose_g, None);
        assert_eq!(shot.temp_offset_c, Some(-2.0));
        assert!(matches!(doc.steps[1].kind, StepKind::Water(_)));
        assert_eq!(doc.extra["importSource"], source);
    }
    let water_only = json!({"id":1,"name":"Example water","profileTitle":"","doseG":0,
        "yieldMode":"none","yieldValue":0,"tempOffsetC":0,
        "hotWater":{"hasWater":true,"mode":"weight","volume":100}});
    let p = recipe_import_preview(water_only.to_string().as_bytes(), &library).unwrap();
    let result = recipe_import_apply(&p, &choices()).unwrap();
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("water only")
    };
    assert_eq!(doc.steps.len(), 1);
    assert!(matches!(doc.steps[0].kind, StepKind::Water(_)));
}

#[test]
fn explicit_decaid_volume_disable_is_not_a_profile_default() {
    let (mut library, selected) = local_profile_choice();
    let mut embedded = profile();
    embedded["target_volume"] = json!(42);
    let mut local = de1_domain::crema_profile::from_wire(
        &de1_domain::profile_import::import_v2_json(&embedded.to_string()).unwrap(),
    );
    local.id = "local-profile".into();
    library.profiles = vec![local];
    let source = json!({"id":"example-workflow","name":"Example workflow","profile":embedded,
        "steamSettings":{},"context":{"targetDoseWeight":17,"targetYield":34,"targetWaterVolume":0}});
    let p = recipe_import_preview(source.to_string().as_bytes(), &library).unwrap();
    let result = recipe_import_apply(&p, &selected).unwrap();
    let RecipeEntry::Opaque(raw) = &result.recipes[0] else {
        panic!("volume disable must gate")
    };
    assert_eq!(raw["steps"][0]["targetVolumeMl"], 0.0);
    assert_eq!(raw["importSource"], source);
    let mut sparse = source.clone();
    sparse["context"]["targetWaterVolume"] = Value::Null;
    let p = recipe_import_preview(sparse.to_string().as_bytes(), &library).unwrap();
    assert!(matches!(
        recipe_import_apply(&p, &selected).unwrap().recipes[0],
        RecipeEntry::Doc(_)
    ));
    for (key, value) in [
        ("targetDoseWeight", json!("bad")),
        ("targetDoseWeight", json!(-1)),
        ("targetYield", json!("bad")),
        ("targetYield", json!(0)),
        ("targetWaterVolume", json!("bad")),
    ] {
        let mut bad = sparse.clone();
        bad["context"][key] = value;
        assert!(
            recipe_import_preview(bad.to_string().as_bytes(), &library).is_err(),
            "{bad}"
        );
    }
    let bad = DSX2.replace("grinder_dose_weight 18", "grinder_dose_weight invalid");
    assert!(recipe_import_preview(bad.as_bytes(), &library).is_err());
}

#[test]
fn decaid_frozen_profile_matches_by_content_without_local_ids() {
    let file = json!({"id":"example-workflow", "name":"Example workflow","description":"A saved workflow","profile":profile(),"steamSettings":{},"hotWaterData":{},"rinseData":{},"context":{"targetDoseWeight":17,"targetYield":34,"grinderModel":"Example grinder","grinderSetting":"4"}});
    let mut local = de1_domain::crema_profile::from_wire(
        &de1_domain::profile_import::import_v2_json(&profile().to_string()).unwrap(),
    );
    let fp = import_profile_fingerprint(&local);
    local.id = "local-p".into();
    local.name = "Renamed".into();
    local.segments[0].id = "other-id".into();
    local.segments[0].name = "Renamed step".into();
    assert_eq!(import_profile_fingerprint(&local), fp);
    let mut another = local.clone();
    another.segments[0].target = 8.0;
    assert_ne!(import_profile_fingerprint(&another), fp);
    let library = ImportLibraryFacts {
        profiles: vec![local],
        grinders: vec![ImportGrinder {
            id: "g1".into(),
            name: "Example grinder".into(),
            preset_id: Some("hand".into()),
        }],
        ..Default::default()
    };
    let preview = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    assert_eq!(preview.matches[0].suggested_id.as_deref(), Some("local-p"));
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    assert!(result.profiles.is_empty());
    let RecipeEntry::Doc(recipe) = &result.recipes[0] else {
        panic!("workflow is a shot")
    };
    assert_eq!(
        recipe.steps.len(),
        1,
        "stored defaults do not make drink steps"
    );
    assert_eq!(recipe.extra["importSource"], file);
}

#[test]
fn xbloom_pours_keep_per_pour_settings_and_pause_after_pour() {
    let source = json!({"id":"local-example","name":"Example filter","dose_g":15,"ratio":"1:16","water_ratio":240,"grind_size":55,"grinder_speed_rpm":80,"pour_count":2,"pours":[{"id":0,"volume_ml":40,"temperature_c":93,"pattern":1,"flow_rate":3,"pause_s":30,"agitate_before":2,"agitate_after":2},{"id":1,"volume_ml":200,"temperature_c":90,"pattern":1,"flow_rate":3,"pause_s":0,"agitate_before":2,"agitate_after":2}]});
    let preview = recipe_import_preview(
        source.to_string().as_bytes(),
        &ImportLibraryFacts::default(),
    )
    .unwrap();
    let output = serde_json::to_value(recipe_import_apply(&preview, &choices()).unwrap()).unwrap();
    let recipe = &output["recipes"][0];
    assert_eq!(recipe["steps"][0]["pourSettings"]["volumeMl"], 40.0);
    assert_eq!(
        recipe["brew"]["water"],
        json!({"mode":"volumeMl","value":240.0,"ratioMlPerG":16.0})
    );
    assert_eq!(recipe["steps"][0]["pourSettings"]["agitateBefore"], false);
    assert_eq!(recipe["steps"][1]["kind"], "wait");
    assert_eq!(recipe["steps"][1]["durationS"], 30);
    assert_eq!(recipe["steps"][2]["sourcePour"], source["pours"][1]);
    assert_eq!(recipe["importSource"], source);
}

/// #1241: Decenza's milk becomes a plain Steam step; its "Heater off"
/// choice, which wins over a pitcher, is no Steam step and is named.
#[test]
fn decenza_milk_steams_and_heater_off_does_not() {
    let file = json!({"id":2,"name":"Example drink","profileTitle":"Example profile","steam":{"hasMilk":true,"pitcherName":"Example pitcher","milkWeightG":130,"durationSec":30,"flow":150}});
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(!p.needs_newer_crema);
    assert!(
        p.rows
            .iter()
            .any(|r| r.what == "Steam flow" && r.theirs == "1.5 ml/s")
    );
    let r = recipe_import_apply(&p, &choices()).unwrap();
    let RecipeEntry::Doc(recipe) = &r.recipes[0] else {
        panic!("a milk drink is a recipe Crema makes")
    };
    let StepKind::Steam(s) = &recipe.steps[1].kind else {
        panic!("typed steam")
    };
    assert_eq!((s.milk_g, s.steam_s), (Some(130.0), Some(30.0)));
    assert_eq!((s.heater_off, s.flow_ml_per_sec), (None, None));
    assert!(s.vessel_id.is_none());
    assert_eq!(s.vessel_snapshot.as_ref().unwrap().empty_g, None);

    // A time past the editor's: the milk's weight times it on a calibrated
    // machine, so the preview says the file's time is only the fallback
    // (#1274 review).
    let file = json!({"id":2,"name":"Example drink","profileTitle":"Example profile","steam":{"hasMilk":true,"milkWeightG":130,"durationSec":150}});
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    let row = p
        .rows
        .iter()
        .find(|r| r.what == "Step 2 steam time")
        .unwrap();
    assert_eq!(
        (row.theirs.as_str(), row.ours.as_str()),
        (
            "150 s",
            "120 s: the most Crema takes; used only when the milk\u{2019}s weight gives no time (a calibrated machine times it by the milk)"
        )
    );
    // Without milk the time is the time.
    let file = json!({"id":2,"name":"Example drink","profileTitle":"Example profile","steam":{"hasMilk":true,"durationSec":150}});
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    let row = p
        .rows
        .iter()
        .find(|r| r.what == "Step 2 steam time")
        .unwrap();
    assert_eq!(row.ours, "120 s: the most Crema takes");

    for steam in [
        json!({"hasMilk":false,"heaterOff":true}),
        json!({"hasMilk":true,"heaterOff":true,"pitcherName":"Example pitcher"}),
    ] {
        let file =
            json!({"id":1,"name":"Example drink","profileTitle":"Example profile","steam":steam});
        let p = recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default())
            .unwrap();
        assert!(!p.needs_newer_crema);
        assert_eq!(p.steps.len(), 1, "{steam}");
        assert!(
            p.rows
                .iter()
                .any(|r| r.what == "Steam" && r.theirs == "Heater off"),
            "{steam}"
        );
    }
}

#[test]
fn xbloom_bypass_and_agitation_keep_distinct_per_pour_facts() {
    let mut source = json!({"name":"Example filter","dose_g":15,"ratio":"1:16","water_ratio":240,"pours":[{"volume_ml":40,"temperature_c":93,"pattern":2,"flow_rate":3,"pause_s":30,"agitate_before":1,"agitate_after":2},{"volume_ml":200,"temperature_c":90,"pattern":3,"flow_rate":4,"pause_s":0,"agitate_before":2,"agitate_after":1}],"bypass_water_enabled":1,"bypass_volume_ml":20,"bypass_temp_c":85});
    let p = recipe_import_preview(
        source.to_string().as_bytes(),
        &ImportLibraryFacts::default(),
    )
    .unwrap();
    let r = recipe_import_apply(&p, &choices()).unwrap();
    let RecipeEntry::Opaque(v) = &r.recipes[0] else {
        panic!("pour settings gated")
    };
    assert_eq!(v["steps"].as_array().unwrap().len(), 4);
    let settings = |i: usize| {
        let step = de1_domain::RecipeStep::from_value(v["steps"][i].clone(), "s_pour");
        let StepKind::Manual(m) = step.kind else {
            panic!("typed pour")
        };
        assert!(m.target.is_none());
        m.pour_settings.unwrap()
    };
    let first = settings(0);
    assert_eq!(first.pattern, Some(de1_domain::PourPattern::Spiral));
    assert_eq!(first.agitate_before, Some(true));
    assert_eq!(first.agitate_after, Some(false));
    let second = settings(2);
    assert_eq!(second.pattern, Some(de1_domain::PourPattern::Circular));
    assert_eq!(second.temp_c, Some(90.0));
    assert_eq!(second.flow_ml_per_sec, Some(4.0));
    assert_eq!(second.agitate_before, Some(false));
    assert_eq!(second.agitate_after, Some(true));
    let bypass = settings(3);
    assert_eq!(bypass.bypass, Some(true));
    assert_eq!(bypass.volume_ml, Some(20.0));
    assert_eq!(bypass.temp_c, Some(85.0));
    assert_eq!(v["importSource"], source);
    source["pours"][0]["agitate_before"] = json!(99);
    assert!(
        recipe_import_preview(
            source.to_string().as_bytes(),
            &ImportLibraryFacts::default()
        )
        .is_err()
    );
}

#[test]
fn malformed_file_returns_no_preview_or_write_plan() {
    for source in [
        "",
        "app { profile_title x } skin {",
        "{\"id\":1,\"profileTitle\":\"Example\",\"name\":\"Drink\",\"hotWaterJson\":\"{oops\"}",
        "{\"id\":1,\"profileTitle\":\"Example\",\"name\":\"Drink\",\"steam\":{\"hasMilk\":\"true\"}}",
        r#"{"id":1,"name":"Example","profileTitle":"Example","hotWater":{"hasWater":true,"volume":120,"mode":"weight","flowMlPerSec":"bad"}}"#,
    ] {
        assert!(
            recipe_import_preview(source.as_bytes(), &ImportLibraryFacts::default()).is_err(),
            "{source}"
        );
    }
}

#[test]
fn imported_grind_writes_only_an_explicit_open_bag_and_selected_grinder() {
    let library = ImportLibraryFacts {
        coffees: vec![ImportCoffee {
            coffee_key: "coffee-a".into(),
            name: "Example coffee".into(),
            roaster: None,
            bag_ids: vec!["bag-a".into()],
        }],
        grinders: vec![ImportGrinder {
            id: "grinder-a".into(),
            name: "Example grinder".into(),
            preset_id: Some("example".into()),
        }],
        ..Default::default()
    };
    let preview = recipe_import_preview(DSX2.as_bytes(), &library).unwrap();
    let mut chosen = choices();
    chosen.grind_bag_id = Some("bag-a".into());
    assert!(
        recipe_import_apply(&preview, &chosen).is_err(),
        "no selected grinder"
    );
    chosen
        .references
        .insert("grinder".into(), Some("grinder-a".into()));
    let result = serde_json::to_value(recipe_import_apply(&preview, &chosen).unwrap()).unwrap();
    assert_eq!(
        result["writes"][1],
        json!({"kind":"bagGrind","bagId":"bag-a","grinderId":"grinder-a","family":"espresso","grind":"5.2"})
    );
    assert_eq!(result["recipes"][0]["grinderSettings"], json!([]));
    chosen.grind_bag_id = Some("foreign-bag".into());
    assert!(recipe_import_apply(&preview, &chosen).is_err());
}

/// Apply reads the file again: a preview edited to drop a step that needs
/// a newer Crema still saves a recipe that can't be made.
#[test]
fn an_edited_preview_does_not_make_a_gated_drink_armable() {
    let source = DSX2.replace("workflow espresso", "workflow long");
    let preview = recipe_import_preview(source.as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(preview.needs_newer_crema);
    let mut saved = serde_json::to_value(preview).unwrap();
    saved["needsNewerCrema"] = json!(false);
    saved["steps"] = json!([]);
    let result = recipe_import_apply(&serde_json::from_value(saved).unwrap(), &choices()).unwrap();
    assert!(matches!(result.recipes[0], RecipeEntry::Opaque(_)));
}

#[test]
fn imports_are_deterministic_for_truncated_and_varied_documents() {
    let library = ImportLibraryFacts::default();
    let fixture = json!({"id":1,"name":"Example","profileTitle":"Example profile","hotWater":{"hasWater":true,"volume":120,"mode":"weight","order":"after"}}).to_string();
    for source in [DSX2.as_bytes(), fixture.as_bytes()] {
        for len in 0..=source.len() {
            let text = &source[..len];
            let first = recipe_import_preview(text, &library).map(|p| {
                serde_json::to_value(recipe_import_apply(&p, &choices()).unwrap()).unwrap()
            });
            let second = recipe_import_preview(text, &library).map(|p| {
                serde_json::to_value(recipe_import_apply(&p, &choices()).unwrap()).unwrap()
            });
            assert_eq!(first, second);
        }
    }
    // Deterministic corpus variation across optional/source fields, rather
    // than treating all malformed JSON as one parse failure.
    for value in [
        json!(null),
        json!(true),
        json!(0),
        json!(-1),
        json!(123),
        json!("123"),
        json!({}),
        json!([]),
        json!("invalid"),
    ] {
        for key in ["hasWater", "volume", "mode", "order"] {
            let mut v: Value = serde_json::from_str(&fixture).unwrap();
            v["hotWater"][key] = value.clone();
            if let Ok(p) = recipe_import_preview(v.to_string().as_bytes(), &library) {
                let saved =
                    serde_json::to_value(recipe_import_apply(&p, &choices()).unwrap()).unwrap();
                assert_eq!(saved["recipes"][0]["importSource"], v);
            }
        }
    }
}

#[test]
fn unchosen_profile_is_unarmable_even_without_a_library_snapshot() {
    let preview = recipe_import_preview(DSX2.as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(
        preview
            .matches
            .iter()
            .find(|m| m.key == "profile")
            .unwrap()
            .required
    );
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("missing profile is editable")
    };
    let issues = de1_domain::validate_recipe(doc, &de1_domain::RecipeFacts::default());
    assert!(
        issues
            .iter()
            .any(|i| i.code == de1_domain::IssueCode::ProfileMissing
                && i.tier == de1_domain::IssueTier::BlocksRun)
    );
}

#[test]
fn fuzz_corpus_replays() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus/fuzz_recipe_import");
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        de1_domain::recipe_import::fuzz_import(&std::fs::read(entry.unwrap().path()).unwrap());
        n += 1;
    }
    assert!(n >= 8);
}

#[test]
fn model_preset_matches_before_grinder_name() {
    let source = json!({"id":"example-workflow","name":"Example workflow","description":"","profile":profile(),"steamSettings":{},"context":{"grinderModel":"motto","grinderSetting":"5"}});
    let library = ImportLibraryFacts {
        grinders: vec![
            ImportGrinder {
                id: "preset-match".into(),
                name: "Example grinder".into(),
                preset_id: Some("motto".into()),
            },
            ImportGrinder {
                id: "name-match".into(),
                name: "motto".into(),
                preset_id: Some("other".into()),
            },
        ],
        ..Default::default()
    };
    let preview = recipe_import_preview(source.to_string().as_bytes(), &library).unwrap();
    assert_eq!(
        preview
            .matches
            .iter()
            .find(|m| m.key == "grinder")
            .unwrap()
            .suggested_id
            .as_deref(),
        Some("preset-match")
    );
}

#[test]
fn decaid_shot_volume_override_is_not_hot_water_or_weight() {
    let source = json!({"id":"example-workflow","name":"Example workflow","description":"","profile":profile(),"steamSettings":{},"context":{"targetDoseWeight":17,"targetYield":34,"targetWaterVolume":42}});
    let preview = recipe_import_preview(
        source.to_string().as_bytes(),
        &ImportLibraryFacts::default(),
    )
    .unwrap();
    assert!(preview.needs_newer_crema);
    let result = serde_json::to_value(recipe_import_apply(&preview, &choices()).unwrap()).unwrap();
    let recipe = &result["recipes"][0];
    assert_eq!(recipe["steps"].as_array().unwrap().len(), 1);
    assert_eq!(recipe["steps"][0]["targetVolumeMl"], 42.0);
    assert_eq!(recipe["steps"][0]["yieldTarget"]["value"], 34.0);
}

#[test]
fn import_never_overwrites_an_existing_recipe_or_uses_a_builtin_id() {
    let c = choices();
    let library = ImportLibraryFacts {
        recipe_ids: vec![c.recipe_id.clone()],
        ..Default::default()
    };
    let p = recipe_import_preview(DSX2.as_bytes(), &library).unwrap();
    assert!(recipe_import_apply(&p, &c).is_err());
    let mut c = choices();
    c.recipe_id = "builtin:espresso".into();
    assert!(recipe_import_apply(&p, &c).is_err());
}

fn custom(id: &str) -> de1_domain::crema_profile::CremaProfile {
    let mut p = de1_domain::crema_profile::from_wire(
        &de1_domain::profile_import::import_v2_json(&profile().to_string()).unwrap(),
    );
    p.id = id.into();
    p.source = de1_domain::crema_profile::ProfileSource::Custom;
    p
}

/// A recipe as a Crema share file names a custom and a built-in profile, a
/// grinder and a vessel, and carries a field this build doesn't know.
fn shared() -> String {
    let doc = json!({"v": 1, "id": "recipe:shared", "name": "Example drink", "pinRank": 3,
    "lastUsedAt": 9, "notes": "Example note", "future": {"kept": 1},
    "usually": {"grinderId": "g-home", "coffee": {"coffeeKey": "k", "name": "Example coffee", "roaster": "Example roaster"}},
    "grinderSettings": [{"grinderModel": "example-model", "settings": {"rpm": 900}}],
    "steps": [
        {"id": "s_1", "kind": "shot", "profile": {"type": "profile", "id": "p-home", "name": "Example profile"}, "doseG": 18.0},
        {"id": "s_2", "kind": "shot", "profile": {"type": "profile", "id": "builtin-x", "name": "Built-in example"}},
        {"id": "s_3", "kind": "water", "amount": {"mode": "grams", "value": 100.0}, "vesselId": "v-home"}
    ]});
    let plan = de1_domain::recipe_export_plan(
        &doc,
        &[custom("p-home"), {
            let mut b = custom("builtin-x");
            b.source = de1_domain::crema_profile::ProfileSource::Builtin;
            b
        }],
        &[ImportGrinder {
            id: "g-home".into(),
            name: "Example grinder".into(),
            preset_id: Some("example-model".into()),
        }],
        &[ImportContainer {
            id: "v-home".into(),
            name: "Example cup".into(),
            empty_weight_g: 210.0,
        }],
    )
    .unwrap();
    assert_eq!(plan.file_name, "Example drink.crema-recipe.json");
    plan.text
}

#[test]
fn a_crema_share_file_round_trips_into_another_library() {
    let text = shared();
    let file: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        file["profiles"].as_array().unwrap().len(),
        1,
        "built-ins go by id"
    );
    let library = ImportLibraryFacts {
        recipe_names: vec!["Example drink".into()],
        grinders: vec![ImportGrinder {
            id: "g-away".into(),
            name: "Other name".into(),
            preset_id: Some("example-model".into()),
        }],
        containers: vec![ImportContainer {
            id: "v-away".into(),
            name: "Example cup".into(),
            empty_weight_g: 210.0,
        }],
        coffees: vec![ImportCoffee {
            coffee_key: "k-away".into(),
            name: "Example coffee".into(),
            roaster: Some("Example roaster".into()),
            bag_ids: vec![],
        }],
        ..Default::default()
    };
    let preview = recipe_import_preview(text.as_bytes(), &library).unwrap();
    assert_eq!(preview.format, "crema");
    assert_eq!(preview.name, "Example drink (2)");
    assert!(!preview.needs_newer_crema);
    let suggested = |k: &str| {
        preview
            .matches
            .iter()
            .find(|m| m.key == k)
            .and_then(|m| m.suggested_id.clone())
    };
    assert_eq!(suggested("grinder").as_deref(), Some("g-away"));
    assert_eq!(suggested("container:2").as_deref(), Some("v-away"));
    assert_eq!(suggested("coffee").as_deref(), Some("k-away"));
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    assert_eq!(
        result.profiles.len(),
        1,
        "the custom profile comes along as a new copy"
    );
    let new_profile = &result.profiles[0].id;
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("typed")
    };
    let raw = serde_json::to_value(doc.as_ref()).unwrap();
    assert_eq!(raw["steps"][0]["profile"]["id"], json!(new_profile));
    assert_eq!(
        raw["steps"][1]["profile"]["id"], "builtin-x",
        "a built-in keeps its id"
    );
    assert_eq!(raw["steps"][2]["vesselId"], "v-away");
    assert_eq!(raw["usually"]["grinderId"], "g-away");
    assert_eq!(raw["usually"]["coffee"]["coffeeKey"], "k-away");
    assert_eq!(raw["grinderSettings"][0]["grinderModel"], "example-model");
    assert_eq!(raw["notes"], "Example note");
    assert_eq!(raw["future"], json!({"kept": 1}));
    assert!(raw.get("pinRank").is_none_or(Value::is_null));
    assert_eq!(raw["provenance"]["format"], "crema");
}

#[test]
fn a_crema_share_file_matches_its_profile_already_here() {
    let library = ImportLibraryFacts {
        profiles: vec![custom("p-local")],
        ..Default::default()
    };
    let preview = recipe_import_preview(shared().as_bytes(), &library).unwrap();
    let mut c = choices();
    c.new_profile_ids.clear();
    let result = recipe_import_apply(&preview, &c).unwrap();
    assert!(result.profiles.is_empty());
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("typed")
    };
    let raw = serde_json::to_value(doc.as_ref()).unwrap();
    assert_eq!(raw["steps"][0]["profile"]["id"], "p-local");
    assert!(
        raw["steps"][2].get("vesselId").is_none_or(Value::is_null),
        "an unmatched vessel is dropped"
    );
}

#[test]
fn a_newer_crema_share_file_is_refused_whole() {
    let mut file: Value = serde_json::from_str(&shared()).unwrap();
    file["version"] = json!(2);
    let err = recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default())
        .unwrap_err();
    assert_eq!(err, de1_domain::NEEDS_NEWER_CREMA);
    let mut file: Value = serde_json::from_str(&shared()).unwrap();
    file["recipe"]["v"] = json!(2);
    let err = recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default())
        .unwrap_err();
    assert_eq!(err, de1_domain::NEEDS_NEWER_CREMA);
    file["version"] = json!("1");
    assert!(
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).is_err()
    );
}

#[test]
fn a_shared_import_leaves_the_source_file_and_its_drinker_home() {
    let file = json!({"id":"example-workflow", "name":"Example workflow","profile":profile(),
        "steamSettings":{},"hotWaterData":{},"rinseData":{},
        "context":{"targetDoseWeight":17,"targetYield":34,"drinkerName":"Example Drinker","privateNote":"kept-at-home"}});
    let preview =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("typed")
    };
    let raw = serde_json::to_value(doc.as_ref()).unwrap();
    // Kept on this device, for re-import.
    assert_eq!(raw["drinker"], "Example Drinker");
    assert_eq!(
        raw["importSource"]["context"]["privateNote"],
        "kept-at-home"
    );
    let plan = de1_domain::recipe_export_plan(&raw, &result.profiles, &[], &[]).unwrap();
    assert!(!plan.text.contains("Example Drinker"));
    assert!(!plan.text.contains("kept-at-home"));
    assert!(!plan.text.contains("importSource"));
    let shared: Value = serde_json::from_str(&plan.text).unwrap();
    assert_eq!(
        shared["recipe"]["provenance"],
        json!({"type": "imported", "format": "decaid"})
    );
}

#[test]
fn a_file_over_the_cap_is_refused_before_parsing() {
    let big = format!(
        "{{\"name\":\"{}\"}}",
        "x".repeat(de1_domain::recipe_import::IMPORT_MAX_BYTES)
    );
    assert_eq!(
        recipe_import_preview(big.as_bytes(), &ImportLibraryFacts::default()).unwrap_err(),
        de1_domain::recipe_import::TOO_LARGE
    );
    // What the shells ask before they read a file whole.
    let limits: Value =
        serde_json::from_str(&de1_domain::recipe_call("recipe_file_limits", "{}").unwrap())
            .unwrap();
    assert_eq!(
        limits,
        json!({"maxBytes": de1_domain::recipe_import::IMPORT_MAX_BYTES,
            "tooLarge": de1_domain::recipe_import::TOO_LARGE})
    );
    let at_cap = vec![b' '; de1_domain::recipe_import::IMPORT_MAX_BYTES];
    assert_ne!(
        recipe_import_preview(&at_cap, &ImportLibraryFacts::default()).unwrap_err(),
        de1_domain::recipe_import::TOO_LARGE
    );
}

#[test]
fn a_crema_share_file_with_several_custom_profiles_round_trips() {
    let doc = json!({"v": 1, "id": "recipe:two", "name": "Two shots", "steps": [
        {"id": "s_1", "kind": "shot", "profile": {"type": "profile", "id": "p-a", "name": "A"}},
        {"id": "s_2", "kind": "shot", "profile": {"type": "beanProfile", "fallbackId": "p-b", "fallbackName": "B"}},
        {"id": "s_3", "kind": "shot", "profile": {"type": "profile", "id": "p-a", "name": "A"}}
    ]});
    let plan =
        de1_domain::recipe_export_plan(&doc, &[custom("p-a"), custom("p-b")], &[], &[]).unwrap();
    let keys = |library: &ImportLibraryFacts| {
        let preview = recipe_import_preview(plan.text.as_bytes(), library).unwrap();
        assert!(preview.matches.iter().all(|m| m.required));
        preview
            .matches
            .into_iter()
            .map(|m| m.key)
            .collect::<Vec<_>>()
    };
    let empty = ImportLibraryFacts::default();
    assert_eq!(keys(&empty), ["profile", "profile:2"]);
    let preview = recipe_import_preview(plan.text.as_bytes(), &empty).unwrap();
    let ids = |c: &ImportChoices| {
        let result = recipe_import_apply(&preview, c)?;
        let doc = serde_json::to_value(&result.recipes[0]).unwrap();
        let of = |i: usize, key: &str| doc["steps"][i]["profile"][key].as_str().unwrap().to_owned();
        assert_eq!(of(2, "id"), of(0, "id"), "a shared profile comes once");
        let names: Vec<_> = result.profiles.iter().map(|p| p.name.clone()).collect();
        assert_eq!(names, ["Example profile", "Example profile (2)"]);
        assert_eq!(of(1, "fallbackName"), names[1]);
        let own: Vec<_> = result.profiles.iter().map(|p| p.id.clone()).collect();
        assert_eq!(own, [of(0, "id"), of(1, "fallbackId")]);
        Ok::<_, String>(own)
    };
    let mut c = choices();
    assert!(ids(&c).is_err(), "each needs its own fresh id");
    c.new_profile_ids.push(c.new_profile_ids[0].clone());
    assert!(ids(&c).is_err(), "and not the same one");
    c.new_profile_ids[1] = "01910f80-7a3b-7c54-b2d1-23a4f8e9cd09".into();
    assert_eq!(ids(&c).unwrap(), c.new_profile_ids);
}

#[test]
fn a_crema_bean_profile_fallback_is_relinked() {
    let doc = json!({"v": 1, "id": "recipe:bean", "name": "Bean shot", "steps": [
        {"id": "s_1", "kind": "shot", "profile": {"type": "beanProfile", "fallbackId": "p-a", "fallbackName": "A"}}
    ]});
    let plan = de1_domain::recipe_export_plan(&doc, &[custom("p-a")], &[], &[]).unwrap();
    let preview =
        recipe_import_preview(plan.text.as_bytes(), &ImportLibraryFacts::default()).unwrap();
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("typed")
    };
    let raw = serde_json::to_value(doc.as_ref()).unwrap();
    assert_eq!(raw["steps"][0]["profile"]["type"], "beanProfile");
    assert_eq!(
        raw["steps"][0]["profile"]["fallbackId"],
        json!(result.profiles[0].id)
    );
    assert!(raw["steps"][0]["profile"].get("id").is_none());
}

/// Files made to fill the app: a recipe of very many steps, whoever wrote it.
#[test]
fn a_recipe_of_too_many_steps_is_refused() {
    use de1_domain::recipe_import::{IMPORT_MAX_STEPS, TOO_MANY_STEPS};
    let steps = |n: usize| vec![json!({"kind": "stir", "advance": "manual"}); n];
    let crema = |n: usize| {
        json!({"format": "crema.recipe", "version": 1, "profiles": [], "refs": {},
            "recipe": {"v": 1, "id": "recipe:x", "name": "Long", "steps": steps(n)}})
    };
    let pour = json!({"volume_ml": 10, "pattern": 1, "pause_s": 5});
    let xbloom = |n: usize| json!({"name": "Long", "dose_g": 10, "ratio": "1:15", "water_ratio": 150, "pours": vec![pour.clone(); n]});
    let library = ImportLibraryFacts::default();
    // Each xBloom pour is a pour and a wait.
    for (file, ok) in [
        (crema(IMPORT_MAX_STEPS), true),
        (crema(IMPORT_MAX_STEPS + 1), false),
        (xbloom(IMPORT_MAX_STEPS / 2), true),
        (xbloom(IMPORT_MAX_STEPS / 2 + 1), false),
    ] {
        let read = recipe_import_preview(file.to_string().as_bytes(), &library);
        assert_eq!(
            read.map(|p| p.steps.len()).map_err(|e| e == TOO_MANY_STEPS),
            if ok { Ok(IMPORT_MAX_STEPS) } else { Err(true) }
        );
    }
    // Nor through a preview handed back with another source.
    let mut preview = recipe_import_preview(crema(1).to_string().as_bytes(), &library)
        .map(|p| serde_json::to_value(p).unwrap())
        .unwrap();
    preview["source"] = json!(crema(IMPORT_MAX_STEPS + 1).to_string());
    let preview = serde_json::from_value(preview).unwrap();
    assert_eq!(
        recipe_import_apply(&preview, &choices()).unwrap_err(),
        TOO_MANY_STEPS
    );
}

/// Grind lives on the bag: the file's goes to the notes, or to the bag the
/// person picks, never to both.
#[test]
fn an_imported_grind_is_kept_in_the_notes() {
    let mut file = json!({"id":"w","name":"Example workflow","description":"","profile":profile(),
        "context":{"grinderModel":"Example grinder","grinderSetting":"14"}});
    let notes = |file: &Value| {
        let p = recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default())
            .unwrap();
        serde_json::to_value(recipe_import_apply(&p, &choices()).unwrap()).unwrap()["recipes"][0]["notes"].clone()
    };
    assert_eq!(notes(&file), "Grind: 14 (Example grinder)");
    file["description"] = json!("Sweet");
    assert_eq!(notes(&file), "Sweet\nGrind: 14 (Example grinder)");
    let decenza = json!({"id":1,"name":"Example","profileTitle":"Example profile","grindPinned":"4.5","rpmPinned":80});
    assert_eq!(notes(&decenza), "Grind: 4.5 (80 rpm)");
}

/// Ext F4 and the drawn "Step 4 · Flush": a friend's newer step comes along,
/// and the preview says so.
#[test]
fn a_crema_file_with_a_step_from_a_newer_crema_imports_it_as_it_is() {
    let file = |step: Value| {
        json!({"format": "crema.recipe", "version": 1, "profiles": [], "refs": {},
            "recipe": {"v": 1, "id": "recipe:x", "name": "Cup", "createdAt": 1, "updatedAt": 1,
                "steps": [{"id": "s_1", "kind": "stir", "advance": "manual"}, step]}})
        .to_string()
    };
    let library = ImportLibraryFacts::default();
    let text = file(
        json!({"id": "s_2", "kind": "flush", "group": "machine", "label": "Flush", "seconds": 5}),
    );
    let preview = recipe_import_preview(text.as_bytes(), &library).unwrap();
    assert_eq!(
        said(&preview),
        ["Info | Step 2 | Flush · from a newer Crema | kept as it is, skipped when run here"]
    );
    assert!(!preview.needs_newer_crema, "the rest of it runs");
    let result = recipe_import_apply(&preview, &choices()).unwrap();
    let RecipeEntry::Doc(doc) = &result.recipes[0] else {
        panic!("a recipe with a step to skip is still typed")
    };
    let StepKind::Unknown(step) = &doc.steps[1].kind else {
        panic!("flush is unknown here")
    };
    assert_eq!(step["seconds"], 5);
    // Not a step at all: refused in the preview, never a crash on Import.
    for junk in [json!(5), json!([]), Value::Null] {
        assert!(recipe_import_preview(file(junk).as_bytes(), &library).is_err());
    }
    let brew = text.replace("\"name\":\"Cup\"", "\"name\":\"Cup\",\"brew\":7");
    assert_ne!(brew, text);
    assert!(recipe_import_preview(brew.as_bytes(), &library).is_err());
}

fn crema_file(steps: Value) -> String {
    json!({"format": "crema.recipe", "version": 1, "profiles": [], "refs": {},
        "recipe": {"v": 1, "id": "recipe:x", "name": "Cup", "steps": steps}})
    .to_string()
}

/// Review of #1227: a step this build knows but can't read was saved as one
/// to skip, so the recipe would run without its shot.
#[test]
fn a_known_step_with_a_bad_value_is_refused() {
    let library = ImportLibraryFacts::default();
    let stir = json!({"id": "s_1", "kind": "stir", "advance": "manual"});
    for bad in [
        json!({"kind": "shot", "profile": {"type": "profile", "id": "p", "name": "P"}, "doseG": "18"}),
        json!({"kind": "shot"}),
        json!({"kind": "stir", "advance": "manual", "label": 5}),
        json!({"kind": "stir", "advance": "manual", "requires": "later"}),
        json!({"kind": 5}),
        json!({"label": "No kind"}),
    ] {
        let file = crema_file(json!([stir, bad]));
        assert!(
            recipe_import_preview(file.as_bytes(), &library).is_err(),
            "{bad}"
        );
    }
    // A newer Crema's step says so with its kind or what it requires.
    for newer in [
        json!({"kind": "flush"}),
        json!({"kind": "stir", "advance": "manual", "requires": ["later"]}),
    ] {
        let file = crema_file(json!([stir, newer]));
        assert!(
            recipe_import_preview(file.as_bytes(), &library).is_ok(),
            "{newer}"
        );
    }
}

/// The count is checked before a step is read: the file's steps are all bad,
/// and the answer is that there are too many.
#[test]
fn steps_are_counted_before_they_are_read() {
    use de1_domain::recipe_import::{IMPORT_MAX_STEPS, TOO_MANY_STEPS};
    let many = IMPORT_MAX_STEPS + 1;
    let crema = crema_file(json!(vec![Value::Null; many]));
    let pours = |pours: Value, bypass: u8| {
        json!({"name": "Long", "dose_g": 10, "ratio": "1:15", "water_ratio": 150, "pours": pours,
            "bypass_water_enabled": bypass})
        .to_string()
    };
    let half = IMPORT_MAX_STEPS / 2;
    for file in [
        crema,
        pours(json!(vec![Value::Null; many]), 2),
        // A wait after each pour, and the bypass pour, count too.
        pours(json!(vec![json!({"pause_s": 5}); half + 1]), 2),
        pours(json!(vec![json!({"pause_s": 5}); half]), 1),
    ] {
        let err = recipe_import_preview(file.as_bytes(), &ImportLibraryFacts::default());
        assert_eq!(err.unwrap_err(), TOO_MANY_STEPS);
    }
}

/// The rows as "kind | what | theirs | ours", with `?` on one to choose for.
fn said(p: &ImportPreview) -> Vec<String> {
    p.rows
        .iter()
        .map(|r| {
            let ask = if r.choice.is_some() { "?" } else { "" };
            format!("{:?}{ask} | {} | {} | {}", r.kind, r.what, r.theirs, r.ours)
        })
        .collect()
}

#[test]
fn a_decenza_file_says_what_becomes_of_each_part() {
    let file = json!({"id": 3, "name": "Example long black", "profileTitle": "Example profile",
        "profileJson": profile().to_string(), "doseG": 19, "yieldMode": "ratio", "yieldValue": 2.1,
        "coffeeName": "Example coffee", "roasterName": "Example roaster", "grindPinned": "4.5",
        "hotWaterJson": json!({"hasWater": true, "vesselName": "Example cup", "volume": 110,
            "mode": "weight", "flowRate": 65, "temperatureC": 88, "order": "before"}).to_string()});
    let see = |library: &ImportLibraryFacts| {
        said(&recipe_import_preview(file.to_string().as_bytes(), library).unwrap())
    };
    let rows = see(&ImportLibraryFacts::default());
    for row in [
        "New | Profile | Example profile · in the file | new: added to Profiles",
        "Ok | Dose, yield | 19 g → 1:2.1 | in the Shot step",
        "Ok | Water | 110 g · 88 °C · order: before | Hot water step first",
        "Info | Coffee | Example coffee · Example roaster | no open bag: kept as Usually with",
        "Info | Grind | “4.5” | moved to Notes: grind lives on the bag",
        "Drop | Container | Example cup | not in your containers: none",
    ] {
        assert!(rows.iter().any(|r| r == row), "{row}\n{rows:#?}");
    }
    let library = ImportLibraryFacts {
        recipe_names: vec!["Example long black".into()],
        ..Default::default()
    };
    assert_eq!(
        see(&library)[0],
        "Warn | Name | Example long black | you have one: imports as “Example long black (2)”"
    );
}

#[test]
fn a_decaid_file_names_the_settings_it_leaves_out() {
    let file = json!({"id": "w", "name": "Example", "description": "", "profile": profile(),
        "steamSettings": {"targetTemperature": 150, "duration": 50, "flow": 0.8},
        "hotWaterData": {"targetTemperature": 75, "duration": 30, "volume": 50, "flow": 10},
        "rinseData": {"targetTemperature": 90, "duration": 10, "flow": 6},
        "context": {"targetDoseWeight": 17, "targetYield": 34}});
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    let rows = said(&p);
    for row in [
        "Drop | Steam | 50 s · 150 °C | not carried: decaid keeps this with every workflow",
        "Drop | Hot water | 50 ml · 75 °C | not carried: decaid keeps this with every workflow",
        "Drop | Rinse | 10 s · 90 °C | not carried: decaid keeps this with every workflow",
    ] {
        assert!(rows.iter().any(|r| r == row), "{row}\n{rows:#?}");
    }
    assert_eq!(p.steps.len(), 1, "the shot only");
}

#[test]
fn an_xbloom_file_says_crema_cant_guide_it() {
    let bytes = std::fs::read("fuzz/corpus/fuzz_recipe_import/xbloom.json").unwrap();
    let p = recipe_import_preview(&bytes, &ImportLibraryFacts::default()).unwrap();
    assert!(p.needs_newer_crema && p.summary.is_none());
    assert_eq!(
        said(&p).last().unwrap(),
        "Warn | To make it | xBloom’s own pours | Crema can’t guide xBloom recipes yet: kept, but it can’t be made here"
    );
}

/// Two of yours with the file's profile: neither is taken without asking, and
/// the file's own can still be added.
#[test]
fn two_profiles_that_match_are_a_question() {
    let (mut library, _) = local_profile_choice();
    let mut twin = library.profiles[0].clone();
    twin.id = "twin".into();
    twin.name = "Example twin".into();
    library.profiles.push(twin);
    let file = json!({"id": "w", "name": "Example", "profile": profile(), "context": {"targetDoseWeight": 17}});
    let p = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    let choice = p.rows.iter().find_map(|r| r.choice.clone()).unwrap();
    assert_eq!(choice.key, "profile");
    assert_eq!(choice.options.len(), 2);
    assert_eq!(choice.none, "Add the one in the file");
    let apply = |pick: Option<&str>| {
        let mut c = choices();
        c.references.insert("profile".into(), pick.map(Into::into));
        recipe_import_apply(&p, &c).unwrap()
    };
    assert!(apply(Some("twin")).profiles.is_empty());
    assert_eq!(apply(None).profiles.len(), 1);
}

/// "Import without it": the recipe is stored, and says its profile is missing.
#[test]
fn a_recipe_can_come_in_without_its_profile() {
    let (library, _) = local_profile_choice();
    let file = json!({"id": 1, "name": "Example", "profileTitle": "Nobody has this"});
    let p = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    assert_eq!(p.rows[0].choice.as_ref().unwrap().none, "Import without it");
    let mut c = choices();
    c.references.insert("profile".into(), None);
    let result = recipe_import_apply(&p, &c).unwrap();
    assert!(matches!(result.recipes[0], RecipeEntry::Doc(_)));
}

/// A profile by title alone, or a container by name alone, is a question.
#[test]
fn only_what_the_file_leaves_open_asks_for_a_choice() {
    let (library, _) = local_profile_choice();
    let asks = |p: &ImportPreview| -> Vec<String> {
        p.rows
            .iter()
            .filter_map(|r| r.choice.as_ref().map(|c| c.key.clone()))
            .collect()
    };
    let title = library.profiles[0].name.clone();
    let by_title = json!({"id": 1, "name": "Example", "profileTitle": title});
    let p = recipe_import_preview(by_title.to_string().as_bytes(), &library).unwrap();
    assert_eq!(asks(&p), ["profile"], "{:#?}", p.rows);
    // None of that name: nothing to choose from, so it is said instead.
    let p = recipe_import_preview(
        by_title.to_string().as_bytes(),
        &ImportLibraryFacts::default(),
    )
    .unwrap();
    assert!(asks(&p).is_empty());
    assert!(said(&p)[0].ends_with("not in the file: choose one in the editor"));
}

/// Two jugs of one name are the same within 5 g, and not beyond.
#[test]
fn a_container_matches_within_five_grams() {
    let mut file: Value = serde_json::from_str(&shared()).unwrap();
    file["recipe"]["steps"] =
        json!([{"id": "s_1", "kind": "steam", "steamS": 20, "vesselId": "vessel:1"}]);
    file["refs"]["containers"] =
        json!([{"id": "vessel:1", "name": "Small jug", "emptyWeightG": 340.0}]);
    let see = |g: f32| {
        let library = ImportLibraryFacts {
            containers: vec![ImportContainer {
                id: "jug".into(),
                name: "Small jug".into(),
                empty_weight_g: g,
            }],
            ..Default::default()
        };
        let p = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
        said(&p)
            .into_iter()
            .find(|r| r.contains("Container"))
            .unwrap()
    };
    assert_eq!(
        see(342.0),
        "Ok | Container | Small jug · 340 g | your Small jug · 342 g"
    );
    assert_eq!(
        see(346.0),
        "Drop | Container | Small jug · 340 g | not in your containers: none"
    );
}

/// Review of #1252, finding 6: a grinder value the file can't have is said
/// in the preview; the recipe comes in as it is, and its pick sends none of
/// that grinder's settings.
#[test]
fn an_unreadable_grinder_setting_is_said() {
    let stir = json!({"id": "s_1", "kind": "stir", "advance": "manual"});
    let file = |settings: Value| {
        let mut v: Value = serde_json::from_str(&crema_file(json!([stir]))).unwrap();
        v["recipe"]["grinderSettings"] = json!([
            {"grinderModel": "bookoo-motto-80", "settings": settings},
            {"grinderModel": "example-model", "settings": {"grindRpm": -1}}
        ]);
        v.to_string()
    };
    let warned = |settings: Value| {
        let p = recipe_import_preview(file(settings).as_bytes(), &ImportLibraryFacts::default())
            .unwrap();
        p.rows
            .iter()
            .filter(|r| r.what == "Grinder settings")
            .map(|r| (r.theirs.clone(), r.ours.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        warned(json!({"grindRpm": -1, "feedRpm": 30})),
        [(
            "BOOKOO Motto 80".to_owned(),
            "a value Crema can\u{2019}t read: none of them is sent".to_owned()
        )]
    );
    assert!(warned(json!({"grindRpm": 1200, "feedRpm": 30})).is_empty());
}

/// The rows the fitting adds (#1240): what, theirs, ours.
fn changed(p: &ImportPreview) -> Vec<(String, String, String)> {
    p.rows
        .iter()
        .filter(|r| {
            r.ours.contains("Crema takes")
                || r.ours.contains("Crema pours")
                || r.ours.contains("\u{201d} takes")
        })
        .map(|r| (r.what.clone(), r.theirs.clone(), r.ours.clone()))
        .collect()
}

fn row(what: &str, theirs: &str, ours: &str) -> (String, String, String) {
    (what.into(), theirs.into(), ours.into())
}

/// #1240: a file's values are kept inside the editor's ranges, and the
/// preview says what was changed, with the old and the new value.
#[test]
fn an_import_keeps_steps_inside_the_editors_bounds_and_says_so() {
    let steps = json!([
        {"id": "s_1", "kind": "steam", "steamS": 121, "milkG": 5, "steamTempC": 130, "finishC": 60},
        {"id": "s_2", "kind": "water", "amount": {"mode": "grams", "value": 900}, "tempC": 30},
        {"id": "s_3", "kind": "wait", "advance": "auto", "durationS": 50000},
        {"id": "s_4", "kind": "steam", "steamS": 30, "steamTempC": 160}
    ]);
    let file = crema_file(steps);
    let library = ImportLibraryFacts::default();
    let p = recipe_import_preview(file.as_bytes(), &library).unwrap();
    assert_eq!(
        changed(&p),
        [
            row("Step 1 milk", "5 g", "10 g: the least Crema takes"),
            row(
                "Step 1 steam time",
                "121 s",
                "120 s: the most Crema takes; used only when the milk\u{2019}s weight gives no time (a calibrated machine times it by the milk)"
            ),
            row(
                "Step 1 steam heater",
                "130 \u{b0}C",
                "135 \u{b0}C: the least Crema takes"
            ),
            row(
                "Step 2 temperature",
                "30 \u{b0}C",
                "40 \u{b0}C: the least Crema takes"
            ),
            row("Step 2 water", "900 g", "250 g: the most Crema takes"),
            row("Step 3 time", "50000 s", "43200 s: the most Crema takes"),
        ]
    );
    let r = serde_json::to_value(recipe_import_apply(&p, &choices()).unwrap()).unwrap();
    let s = &r["recipes"][0]["steps"];
    assert_eq!(
        (
            &s[0]["steamS"],
            &s[0]["milkG"],
            &s[0]["steamTempC"],
            &s[0]["finishC"]
        ),
        (&json!(120.0), &json!(10.0), &json!(135.0), &json!(60.0))
    );
    assert_eq!(s[1]["amount"]["value"], 250.0);
    assert_eq!(s[2]["durationS"], 43200);
    assert_eq!(
        (&s[3]["steamS"], &s[3]["steamTempC"]),
        (&json!(30.0), &json!(160.0))
    );

    // A DSx2 latte's steam time too, in the person's units.
    let source = DSX2
        .replace("workflow espresso", "workflow latte")
        .replace("steam_timeout 37", "steam_timeout 300");
    let units = de1_domain::ViewUnits {
        weight: "oz".into(),
        temp: "F".into(),
    };
    let p = de1_domain::recipe_import_preview_in(source.as_bytes(), &library, &units).unwrap();
    assert_eq!(
        changed(&p),
        [row(
            "Step 2 steam time",
            "300 s",
            "120 s: the most Crema takes"
        )]
    );
    assert_eq!(p.steps[1]["steamS"], 120.0);

    // A DSx2 latte's heater below the range (#1274 review): a step never
    // turns the heater off, so the preview says what will run, the least
    // Crema takes, not "off", and the step keeps it.
    let source = DSX2
        .replace("workflow espresso", "workflow latte")
        .replace("steam_temperature 155", "steam_temperature 120");
    let p = recipe_import_preview(source.as_bytes(), &library).unwrap();
    assert_eq!(
        changed(&p),
        [row(
            "Step 2 steam heater",
            "120 \u{b0}C",
            "135 \u{b0}C: the least Crema takes"
        )]
    );
    assert_eq!(p.steps[1]["steamTempC"], 135.0);
}

/// #1240: a profile the file brings is kept inside the profile editor's
/// ranges; what it leaves unset stays unset.
#[test]
fn an_import_keeps_its_profiles_inside_the_editors_bounds() {
    let mut hot = profile();
    hot["steps"][0]["temperature"] = json!(110);
    hot["steps"][0]["pressure"] = json!(14);
    let file = json!({"id": 1, "name": "Example drink", "profileTitle": "Example profile",
        "profileJson": hot.to_string()});
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert_eq!(
        changed(&p),
        [
            row(
                "\u{201c}Example profile\u{201d} step 1 target",
                "14 bar",
                "12 bar: the most Crema takes"
            ),
            row(
                "\u{201c}Example profile\u{201d} step 1 temperature",
                "110 \u{b0}C",
                "105 \u{b0}C: the most Crema takes"
            ),
        ]
    );
    let r = recipe_import_apply(&p, &choices()).unwrap();
    let saved = &r.profiles[0];
    assert_eq!(
        (saved.segments[0].target, saved.segments[0].temp),
        (12.0, 105.0)
    );
    assert_eq!(saved.brew_temp, 105.0);
    assert_eq!(saved.tank_temperature_c, 0.0, "0 = keep the machine's");

    // Inside the ranges, or off by a file's rounding: nothing is said or
    // changed.
    let mut noisy = profile();
    noisy["steps"][0]["pressure"] = json!(-0.000_000_4);
    let file = json!({"id": 1, "name": "Example drink", "profileTitle": "Example profile",
        "profileJson": noisy.to_string()});
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(changed(&p).is_empty(), "{:?}", p.rows);
}

/// #1240 with Decent's own tea profile (105 °C, above what the editor
/// types): a recipe that embeds it still finds the built-in, matched as the
/// file has it, and a copy of it keeps its 105 °C.
#[test]
fn a_profile_crema_has_matches_before_it_is_fitted() {
    let ours: Vec<de1_domain::crema_profile::CremaProfile> =
        serde_json::from_str(&de1_domain::crema_profile::builtin_crema_profiles_json()).unwrap();
    let ours = ours
        .into_iter()
        .find(|p| p.name == "Tea portafilter/black tea")
        .unwrap();
    assert!(ours.segments.iter().any(|s| s.temp > 100.0), "the case");
    // As a de1app v2 file, which Decenza embeds.
    let tea = de1_domain::export_profile_file(std::slice::from_ref(&ours)).unwrap();
    let file = json!({"id": 1, "name": "Example tea", "profileTitle": "Tea portafilter/black tea",
        "profileJson": tea});
    let library = ImportLibraryFacts {
        profiles: vec![ours.clone()],
        ..Default::default()
    };
    let p = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    let m = p.matches.iter().find(|m| m.key == "profile").unwrap();
    assert_eq!(m.suggested_id.as_deref(), Some(ours.id.as_str()));
    assert!(changed(&p).is_empty(), "{:#?}", p.rows);
    let r = recipe_import_apply(&p, &choices()).unwrap();
    assert!(r.profiles.is_empty(), "no copy is added");

    // Without it here, the copy added keeps its 105 °C: nothing to say.
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(changed(&p).is_empty(), "{:#?}", p.rows);
    let r = recipe_import_apply(&p, &choices()).unwrap();
    assert!(r.profiles[0].segments.iter().any(|s| s.temp == 105.0));

    // A profile of yours past what an import keeps (110 °C) is still found as
    // yours: matched as the file has it, before fitting, and nothing to say.
    let mut hot = ours.clone();
    hot.id = "profile:example-hot-tea".into();
    hot.name = "Example hot tea".into();
    for s in hot.segments.iter_mut().filter(|s| s.temp > 100.0) {
        s.temp = 110.0;
    }
    let file = json!({"id": 1, "name": "Example tea", "profileTitle": "Example hot tea",
        "profileJson": de1_domain::export_profile_file(std::slice::from_ref(&hot)).unwrap()});
    let library = ImportLibraryFacts {
        profiles: vec![hot.clone()],
        ..Default::default()
    };
    let p = recipe_import_preview(file.to_string().as_bytes(), &library).unwrap();
    let m = p.matches.iter().find(|m| m.key == "profile").unwrap();
    assert_eq!(m.suggested_id.as_deref(), Some(hot.id.as_str()));
    assert!(changed(&p).is_empty(), "{:#?}", p.rows);
    // Without it here, the copy added is kept at 105 °C, and the preview says so.
    let p =
        recipe_import_preview(file.to_string().as_bytes(), &ImportLibraryFacts::default()).unwrap();
    assert!(!changed(&p).is_empty(), "{:#?}", p.rows);
    let r = recipe_import_apply(&p, &choices()).unwrap();
    assert!(r.profiles[0].segments.iter().all(|s| s.temp <= 105.0));
}

/// X68: a Water step's × the shot stops where the shot the recipe sets
/// reaches 250 g, what the machine is sent: after a 60 g shot, 4.1 ×.
#[test]
fn an_import_caps_water_times_the_shot_at_what_the_machine_pours() {
    let steps = json!([
        {"id": "s_1", "kind": "shot", "profile": {"type": "profile", "id": "p-a", "name": "A"},
            "doseG": 20.0, "yieldTarget": {"mode": "grams", "value": 60.0}},
        {"id": "s_2", "kind": "water", "amount": {"mode": "timesShot", "value": 6}},
        {"id": "s_3", "kind": "shot", "profile": {"type": "profile", "id": "p-a", "name": "A"},
            "doseG": 20.0, "yieldTarget": {"mode": "ratio", "value": 2.0}},
        {"id": "s_4", "kind": "water", "amount": {"mode": "timesShot", "value": 3}},
        {"id": "s_5", "kind": "water", "amount": {"mode": "timesShot", "value": 9}}
    ]);
    let p = recipe_import_preview(crema_file(steps).as_bytes(), &ImportLibraryFacts::default())
        .unwrap();
    let water: Vec<_> = changed(&p)
        .into_iter()
        .filter(|(what, ..)| what.ends_with("water"))
        .collect();
    assert_eq!(
        water,
        [
            row(
                "Step 2 water",
                "6\u{d7} the shot",
                "4.1\u{d7} the shot: 250 g, the most Crema pours"
            ),
            // Past the editor's 6 ×, and past 250 g after a 40 g shot: one row.
            row(
                "Step 5 water",
                "9\u{d7} the shot",
                "6\u{d7} the shot: the most Crema takes"
            ),
        ]
    );
    assert_eq!(p.steps[1]["amount"]["value"], 4.1_f32);
    assert_eq!(p.steps[3]["amount"]["value"], 3);
}

/// #1274 review: an offset that takes the profile past 100 °C, which the
/// runner refuses whole (it runs the profile's own temperature), stops
/// where it runs, and the preview says so: +15 on a 96 °C profile is +4.
#[test]
fn an_import_keeps_a_temperature_offset_where_the_profile_runs() {
    let mut hot = profile();
    hot["steps"][0]["temperature"] = json!(96);
    let file = |offset: f32| {
        json!({"id": 3, "name": "Example drink", "profileTitle": "Example profile",
            "profileJson": hot.to_string(), "doseG": 18, "tempOffsetC": offset})
    };
    let p = recipe_import_preview(
        file(15.0).to_string().as_bytes(),
        &ImportLibraryFacts::default(),
    )
    .unwrap();
    let offset: Vec<_> = changed(&p)
        .into_iter()
        .filter(|(what, ..)| what.ends_with("temperature offset"))
        .collect();
    assert_eq!(
        offset,
        [row(
            "Step 1 temperature offset",
            "15 \u{b0}C",
            "4 \u{b0}C: the most \u{201c}Example profile\u{201d} takes"
        )]
    );
    assert_eq!(p.steps[0]["tempOffsetC"], 4.0);
    // Within it: kept, nothing said.
    let p = recipe_import_preview(
        file(3.0).to_string().as_bytes(),
        &ImportLibraryFacts::default(),
    )
    .unwrap();
    assert!(
        changed(&p)
            .iter()
            .all(|(what, ..)| !what.ends_with("temperature offset"))
    );
    assert_eq!(p.steps[0]["tempOffsetC"], 3.0);
}
