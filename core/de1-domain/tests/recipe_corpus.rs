//! The v2 corpus (`recipes-unified.md` §2.9): recipes and runs as a newer
//! Crema would write them, in `tests/fixtures/recipes/v2-corpus/`. On this
//! build each case loads, is opaque or Unknown exactly where it should be,
//! and saves value-equal, both on its own and through `recipe_store_load`.
//!
//! The shells' stores, the backup restore and the share file add their own
//! lines to the corpus in the PRs that read them (§11, PRs 5, 10–12).

use std::fs;
use std::path::Path;

use de1_domain::{
    MeasurementEntry, RecipeEntry, RunPart, RunRecord, StepGroup, StepKind, json_value_eq,
    recipe_store_load_json,
};
use serde_json::{Value, json};

fn corpus(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/recipes/v2-corpus")
        .join(name);
    serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
}

/// `t` as written, read back as JSON (so an `f32` reads as written).
fn written<T: serde::Serialize>(t: &T) -> Value {
    serde_json::from_str(&serde_json::to_string(t).unwrap()).unwrap()
}

fn indices(v: &Value) -> Vec<usize> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|i| usize::try_from(i.as_u64().unwrap()).unwrap())
        .collect()
}

#[test]
fn every_recipe_loads_as_it_should_and_saves_value_equal() {
    let file = corpus("recipes.json");
    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let entry = RecipeEntry::from_value(c["recipe"].clone());
        match (c["expect"].as_str().unwrap(), &entry) {
            ("doc", RecipeEntry::Doc(doc)) => {
                let unknown: Vec<usize> = doc
                    .steps
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| matches!(s.kind, StepKind::Unknown(_)))
                    .map(|(i, _)| i)
                    .collect();
                assert_eq!(unknown, indices(&c["unknownSteps"]), "{name}");
            }
            ("opaque", RecipeEntry::Opaque(_)) => {}
            (want, got) => panic!("{name}: expected {want}, got {got:?}"),
        }
        let saved = written(&entry);
        assert!(
            json_value_eq(&saved, &c["recipe"]),
            "{name}:\n  in  {}\n  out {saved}",
            c["recipe"]
        );
    }
}

#[test]
fn unknown_steps_keep_their_group_and_words() {
    let file = corpus("recipes.json");
    let docs: Vec<_> = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| match RecipeEntry::from_value(c["recipe"].clone()) {
            RecipeEntry::Doc(d) => Some(d),
            RecipeEntry::Opaque(_) => None,
        })
        .collect();
    let flush = &docs[0].steps[0];
    assert_eq!(
        flush.group(),
        StepGroup::Machine,
        "a machine step is skipped here"
    );
    assert_eq!(flush.label.as_deref(), Some("Flush"));
    let shake = &docs[1].steps[1];
    assert_eq!(
        shake.group(),
        StepGroup::Hand,
        "a hand step is shown as an instruction"
    );
    assert_eq!(shake.label.as_deref(), Some("Shake"));
}

#[test]
fn the_whole_corpus_loads_through_the_store_unchanged() {
    let file = corpus("recipes.json");
    let rows: Vec<Value> = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["recipe"].clone())
        .collect();
    let input = json!({"newRecipes": rows, "now": 1});
    let out: Value =
        serde_json::from_str(&recipe_store_load_json(&input.to_string()).unwrap()).unwrap();
    assert_eq!(
        out["writeNew"], false,
        "nothing to rewrite: every row saves value-equal"
    );
    assert!(json_value_eq(&out["library"], &input["newRecipes"]));
    assert_eq!(out["notes"]["opaque"], 3);
    assert_eq!(out["notes"]["migrated"], 0);
}

#[test]
fn every_run_loads_and_saves_value_equal() {
    let file = corpus("runs.json");
    for c in file["cases"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let run = RunRecord::from_value(c["run"].clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let unknown_parts: Vec<usize> = run
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p, RunPart::Unknown(_)))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(unknown_parts, indices(&c["unknownParts"]), "{name}");
        let unknown_measured: Vec<usize> = run
            .measured
            .iter()
            .enumerate()
            .filter(|(_, m)| matches!(m, MeasurementEntry::Unknown(_)))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(unknown_measured, indices(&c["unknownMeasured"]), "{name}");
        let opaque = matches!(run.recipe, RecipeEntry::Opaque(_));
        assert_eq!(opaque, c["recipe"] == "opaque", "{name}");
        let saved = written(&run);
        assert!(
            json_value_eq(&saved, &c["run"]),
            "{name}:\n  in  {}\n  out {saved}",
            c["run"]
        );
    }
}
