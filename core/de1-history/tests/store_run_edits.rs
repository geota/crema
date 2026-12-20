//! Closed run edits must update their two-way links atomically without
//! rebuilding unrelated history or losing opaque fields.
mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, int};
use de1_history::store::{RowIn, Store};
use serde_json::{Value, json};

fn record() -> Value {
    json!({"id":"run:example","recipeId":"recipe:example","recipeName":"Example drink",
        "startedAt":10,"endedAt":20,"updatedAt":20,"status":"complete","recipe":{"v":99},
        "parts":[{"kind":"shot","stepId":"s_shot","status":"done","shotId":"shot:example","previousProfile":true,"future":{"x":1}},
            {"kind":"water","stepId":"s_water","status":"done","measured":[{"future":42}]},
            {"kind":"future","stepId":"s_unknown","payload":{"values":[1,2,3]}}],"future":{"untouched":true}})
}

fn shot() -> Value {
    json!({"id":"shot:example","completedAt":12,"recipeName":"Example drink","bagDebit":18,"run":{"runId":"run:example","stepId":"s_shot","stepNo":1,"stepCount":3},"future":{"a":1}})
}

fn seed(store: &mut Store, record: &Value) {
    store.put_run(&record.to_string()).unwrap();
    store.upsert(&[RowIn::new(shot().to_string())]).unwrap();
}

fn stored_run(store: &mut Store) -> Value {
    serde_json::from_str(&store.get_run("run:example").unwrap().unwrap()).unwrap()
}

fn row(store: &Store) -> Value {
    let s: String = store
        .raw()
        .query_row(
            "SELECT row_json FROM shot WHERE id = 'shot:example'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&s).unwrap()
}

#[test]
fn detach_keeps_history_and_unrelated_run_parts() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    store.detach_from_run("shot:example", 5).unwrap();
    let mut expected = shot();
    expected.as_object_mut().unwrap().remove("run");
    expected.as_object_mut().unwrap().remove("recipeName");
    assert_eq!(row(&store), expected);
    assert_eq!(int(&store, "SELECT in_recipe FROM shot"), 0);
    let mut expected = record();
    expected["parts"][0]["shotId"] = Value::Null;
    expected["parts"][0]["detachedShotId"] = json!("shot:example");
    expected["parts"][0]["status"] = json!("notRun");
    expected["status"] = json!("partial");
    expected["updatedAt"] = json!(21);
    assert_eq!(stored_run(&mut store), expected);
    assert!(store.derived_mismatches().unwrap().is_empty());
}

#[test]
fn detach_failure_between_the_two_writes_rolls_back_both() {
    for point in [
        "run.row",
        "detach.run",
        "upsert.row",
        "upsert.tags",
        "detach.commit",
    ] {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        seed(&mut store, &record());
        let seq = store.write_seq();
        store.faults().fail_at(point, 0);
        assert!(
            store.detach_from_run("shot:example", 30).is_err(),
            "{point}"
        );
        assert_eq!(row(&store), shot(), "{point}");
        assert_eq!(stored_run(&mut store), record(), "{point}");
        assert_eq!(store.write_seq(), seq, "{point}");
    }
}

#[test]
fn wrong_or_opaque_reverse_link_never_changes_the_shot() {
    let mut wrong = record();
    wrong["parts"][0]["shotId"] = json!("shot:replacement");
    let mut ambiguous = record();
    ambiguous["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"future","stepId":"s_shot"}));
    for rec in [
        wrong,
        ambiguous,
        json!({"id":"run:example","status":{"future":true},"updatedAt":20}),
    ] {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        seed(&mut store, &rec);
        let seq = store.write_seq();
        assert!(store.detach_from_run("shot:example", 50).is_err());
        assert_eq!(row(&store), shot());
        assert_eq!(stored_run(&mut store), rec);
        assert_eq!(store.write_seq(), seq);
    }
}

fn measurement() -> Value {
    json!({"quantity":"tds","asked":null,"value":1.4,"source":{"role":"refractometer","model":"Example meter"},"basis":"measured","atMs":30,"future":{"x":true}})
}

#[test]
fn late_measurements_append_without_overwriting_unrelated_fields() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    let mut expected = record();
    expected["parts"][1]["measured"]
        .as_array_mut()
        .unwrap()
        .push(measurement());
    expected["updatedAt"] = json!(30);
    store
        .run_add_measurement("run:example", Some("s_water"), &measurement(), 30)
        .unwrap();
    assert_eq!(stored_run(&mut store), expected);
    expected["measured"] = json!([measurement()]);
    expected["updatedAt"] = json!(31);
    store
        .run_add_measurement("run:example", None, &measurement(), 25)
        .unwrap();
    assert_eq!(stored_run(&mut store), expected);
    for step in ["s_shot", "s_unknown", "s_missing"] {
        assert!(
            store
                .run_add_measurement("run:example", Some(step), &measurement(), 40)
                .is_err()
        );
    }
    assert_eq!(stored_run(&mut store), expected);
    assert_eq!(row(&store), shot());
}

#[test]
fn backup_merge_keeps_newer_run_and_roundtrips_opaque_bytes() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    let newer = record().to_string();
    let opaque = r#"{ "id": "run:future", "updatedAt": 22, "future": [null, true] }"#.to_owned();
    store.put_run(&newer).unwrap();
    let mut older = record();
    older["updatedAt"] = json!(19);
    assert_eq!(
        store
            .merge_runs(&[older.to_string(), opaque.clone()])
            .unwrap()
            .0,
        1
    );
    let page = ["run:future", "run:gone", "run:example"].map(str::to_owned);
    assert_eq!(
        store.get_runs(&page).unwrap(),
        [opaque.clone(), newer.clone()]
    );
    assert_eq!(store.runs_after("", 1).unwrap(), [newer]);
    assert_eq!(store.runs_after("run:example", 1).unwrap(), [opaque]);
    assert!(store.runs_after("run:future", 1).unwrap().is_empty());
    let before = store.write_seq();
    let invalid = [r#"{"id":"run:additional"}"#.to_owned(), "{}".to_owned()];
    assert!(store.merge_runs(&invalid).is_err());
    assert_eq!(store.write_seq(), before);
    assert_eq!(store.get_run("run:additional").unwrap(), None);
}

fn detached_record() -> Value {
    de1_domain::detach_run_shot(shot(), record(), 30)
        .unwrap()
        .run
}

#[test]
fn restoring_in_either_order_never_revives_the_detached_link() {
    for runs_first in [true, false] {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        seed(&mut store, &record());
        let old = record().to_string();
        let detached = detached_record().to_string();
        if runs_first {
            store.merge_runs(std::slice::from_ref(&detached)).unwrap();
            store.merge_runs(&[old]).unwrap();
        }
        store
            .restore_batch(&[RowIn::new(shot().to_string())])
            .unwrap();
        if !runs_first {
            store.merge_runs(std::slice::from_ref(&detached)).unwrap();
        }
        let expected = de1_domain::detach_run_shot(shot(), record(), 30)
            .unwrap()
            .shot;
        assert_eq!(row(&store), expected);
        assert_eq!(
            stored_run(&mut store),
            serde_json::from_str::<Value>(&detached).unwrap()
        );
        // A delayed cache save also cannot bring the old ownership back.
        store.upsert(&[RowIn::new(shot().to_string())]).unwrap();
        assert_eq!(row(&store), expected);
        assert!(store.derived_mismatches().unwrap().is_empty());
    }
}

#[test]
fn only_a_positive_unambiguous_detach_clears_a_link() {
    let mut no_marker = detached_record();
    no_marker["parts"][0]
        .as_object_mut()
        .unwrap()
        .remove("detachedShotId");
    let mut wrong = detached_record();
    wrong["parts"][0]["detachedShotId"] = json!("other-shot");
    let mut ambiguous = detached_record();
    ambiguous["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"future","stepId":"future","shotId":"shot:example"}));
    let mut opaque = detached_record();
    opaque["status"] = json!({"future":true});
    let mut wrong_step = detached_record();
    wrong_step["parts"][0]["stepId"] = json!("different-step");
    for rec in [no_marker, wrong, ambiguous, opaque, wrong_step] {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        seed(&mut store, &record());
        store.merge_runs(&[rec.to_string()]).unwrap();
        store
            .restore_batch(&[RowIn::new(shot().to_string())])
            .unwrap();
        assert_eq!(row(&store), shot());
        assert_eq!(stored_run(&mut store), rec);
    }
}

#[test]
fn merging_a_detach_rolls_back_both_rows_on_failure() {
    for point in ["run.row", "upsert.row", "upsert.tags", "runs.commit"] {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        seed(&mut store, &record());
        let seq = store.write_seq();
        store.faults().fail_at(point, 0);
        assert!(
            store.merge_runs(&[detached_record().to_string()]).is_err(),
            "{point}"
        );
        assert_eq!(row(&store), shot());
        assert_eq!(stored_run(&mut store), record());
        assert_eq!(store.write_seq(), seq);
    }
}

#[test]
fn neither_closed_edit_can_wrap_or_reuse_the_maximum_timestamp() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    let mut rec = record();
    rec["updatedAt"] = json!(i64::MAX);
    seed(&mut store, &rec);
    let seq = store.write_seq();
    assert!(store.detach_from_run("shot:example", 10).is_err());
    assert!(
        store
            .run_add_measurement("run:example", None, &measurement(), 10)
            .is_err()
    );
    assert_eq!(row(&store), shot());
    assert_eq!(stored_run(&mut store), rec);
    assert_eq!(store.write_seq(), seq);
}

#[test]
fn run_merge_does_not_unhold_a_deleted_shot() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    let _walk = store.export_begin().unwrap();
    store.delete(&["shot:example".into()]).unwrap();
    store.merge_runs(&[detached_record().to_string()]).unwrap();
    assert_eq!(int(&store, "SELECT hold_delete FROM shot"), 1);
    assert_eq!(row(&store), shot());
    assert_eq!(stored_run(&mut store), detached_record());
}

#[test]
fn only_the_final_winning_run_version_reconciles_shots() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    let mut later = record();
    later["updatedAt"] = json!(40);
    store
        .merge_runs(&[detached_record().to_string(), later.to_string()])
        .unwrap();
    assert_eq!(row(&store), shot());
    assert_eq!(stored_run(&mut store), later);
}

#[test]
fn run_merge_journal_replays_without_changing_rows_or_sequence() {
    use de1_history::store::{Applied, Write};
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    let write = Write::MergeRuns(vec![detached_record().to_string()]);
    let Applied::Done(written) = store.apply("tab:example", 1, 30, &write).unwrap() else {
        panic!("not applied")
    };
    assert_eq!(written.change.upserted, ["shot:example"]);
    let seq = store.write_seq();
    assert_eq!(
        store.apply("tab:example", 1, 40, &write).unwrap(),
        Applied::AlreadyApplied { last: 1 }
    );
    assert_eq!(store.write_seq(), seq);
    assert!(row(&store).get("run").is_none());
}

#[test]
fn a_newer_explicit_owner_is_not_cleared_by_an_old_detach() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    store.detach_from_run("shot:example", 30).unwrap();
    let mut newer = record();
    newer["updatedAt"] = json!(40);
    store.merge_runs(&[newer.to_string()]).unwrap();
    store.merge_runs(&[detached_record().to_string()]).unwrap();
    store
        .restore_batch(&[RowIn::new(shot().to_string())])
        .unwrap();
    assert_eq!(row(&store), shot());
    assert_eq!(stored_run(&mut store), newer);
}
