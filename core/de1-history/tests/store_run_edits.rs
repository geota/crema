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
    expected["parts"][0]["detachedFrom"] = json!({"run": shot()["run"], "recipeName": "Example drink", "status": "done", "runStatus": "complete"});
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

/// Two shots and a steam, all linked.
fn two_shots(store: &mut Store) -> (Value, [Value; 2]) {
    let mut rec = record();
    rec["parts"].as_array_mut().unwrap().insert(
        1,
        json!({"kind":"shot","stepId":"s_shot2","status":"redone","shotId":"shot:second"}),
    );
    let mut second = shot();
    second["id"] = json!("shot:second");
    second["run"] = json!({"runId":"run:example","stepId":"s_shot2","stepNo":2,"stepCount":4});
    seed(store, &rec);
    store.upsert(&[RowIn::new(second.to_string())]).unwrap();
    (rec, [shot(), second])
}

fn row_of(store: &mut Store, id: &str) -> Value {
    let rows = store.get(&[id.into()]).unwrap();
    serde_json::from_str(&rows[0].row_json).unwrap()
}

#[test]
fn undo_puts_the_shot_and_the_run_back_as_they_were() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    store.detach_from_run("shot:example", 30).unwrap();
    let written = store
        .reattach_to_run("run:example", "shot:example", 5)
        .unwrap();
    assert_eq!(written.change.upserted, ["shot:example"]);
    assert_eq!(row(&store), shot());
    assert_eq!(int(&store, "SELECT in_recipe FROM shot"), 1);
    let mut expected = record();
    expected["updatedAt"] = json!(31);
    assert_eq!(stored_run(&mut store), expected);
    assert!(store.derived_mismatches().unwrap().is_empty());
    // And it can be taken out again.
    store.detach_from_run("shot:example", 40).unwrap();
    assert!(row(&store).get("run").is_none());
}

#[test]
fn undo_keeps_what_was_edited_in_between() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    store.detach_from_run("shot:example", 30).unwrap();
    let mut edited = row(&store);
    edited["metadata"] = json!({"notes":"A later note","rating":5});
    store.upsert(&[RowIn::new(edited.to_string())]).unwrap();
    store
        .run_add_measurement("run:example", None, &measurement(), 35)
        .unwrap();
    let mut expected_run = stored_run(&mut store);
    store
        .reattach_to_run("run:example", "shot:example", 40)
        .unwrap();
    edited["run"] = shot()["run"].clone();
    edited["recipeName"] = json!("Example drink");
    assert_eq!(row(&store), edited);
    expected_run["parts"][0] = record()["parts"][0].clone();
    expected_run["status"] = json!("complete");
    expected_run["updatedAt"] = json!(40);
    assert_eq!(stored_run(&mut store), expected_run);
}

#[test]
fn two_shots_taken_out_come_back_in_either_order() {
    for order in [
        ["shot:example", "shot:second"],
        ["shot:second", "shot:example"],
    ] {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        let (mut rec, rows) = two_shots(&mut store);
        store.detach_from_run("shot:example", 30).unwrap();
        store.detach_from_run("shot:second", 31).unwrap();
        store.reattach_to_run("run:example", order[0], 32).unwrap();
        // One is still out, so the run isn't whole.
        assert_eq!(stored_run(&mut store)["status"], json!("partial"));
        store.reattach_to_run("run:example", order[1], 33).unwrap();
        rec["updatedAt"] = json!(33);
        assert_eq!(stored_run(&mut store), rec, "{order:?}");
        assert_eq!(row_of(&mut store, "shot:example"), rows[0]);
        assert_eq!(row_of(&mut store, "shot:second"), rows[1]);
    }
}

#[test]
fn undo_failure_between_the_two_writes_rolls_back_both() {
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
        store.detach_from_run("shot:example", 30).unwrap();
        let (shot, run, seq) = (row(&store), stored_run(&mut store), store.write_seq());
        store.faults().fail_at(point, 0);
        assert!(
            store
                .reattach_to_run("run:example", "shot:example", 40)
                .is_err(),
            "{point}"
        );
        assert_eq!(row(&store), shot, "{point}");
        assert_eq!(stored_run(&mut store), run, "{point}");
        assert_eq!(store.write_seq(), seq, "{point}");
    }
}

#[test]
fn undo_is_refused_when_the_place_is_no_longer_free() {
    type Change = fn(&mut Value, &mut Value);
    let cases: [(&str, Change); 8] = [
        ("the step has another shot", |_, run| {
            run["parts"][0]["shotId"] = json!("shot:replacement");
        }),
        ("another step has the shot", |_, run| {
            run["parts"][1]["shotId"] = json!("shot:example");
        }),
        ("the run doesn't say it was taken out", |_, run| {
            run["parts"][0]["detachedShotId"] = Value::Null;
        }),
        ("an older build took it out", |_, run| {
            run["parts"][0]
                .as_object_mut()
                .unwrap()
                .remove("detachedFrom");
        }),
        ("the link is for another run", |_, run| {
            run["parts"][0]["detachedFrom"]["run"]["runId"] = json!("run:other");
        }),
        ("the step's status can't be read", |_, run| {
            run["parts"][0]["detachedFrom"]["status"] = json!("later");
        }),
        ("the shot has another run", |shot, _| {
            shot["run"] = json!({"runId":"run:other","stepId":"s_shot","stepNo":1,"stepCount":1});
        }),
        ("the shot has another recipe's name", |shot, _| {
            shot["recipeName"] = json!("Another drink");
        }),
    ];
    for (why, change) in cases {
        let d = dir();
        let mut store = create(&file(&d, "test.db"));
        seed(&mut store, &record());
        store.detach_from_run("shot:example", 30).unwrap();
        let (mut shot, mut run) = (row(&store), stored_run(&mut store));
        change(&mut shot, &mut run);
        run["updatedAt"] = json!(35);
        store.put_run(&run.to_string()).unwrap();
        store.upsert(&[RowIn::new(shot.to_string())]).unwrap();
        let seq = store.write_seq();
        assert!(
            store
                .reattach_to_run("run:example", "shot:example", 40)
                .is_err(),
            "{why}"
        );
        assert_eq!(row(&store), shot, "{why}");
        assert_eq!(stored_run(&mut store), run, "{why}");
        assert_eq!(store.write_seq(), seq, "{why}");
    }
}

#[test]
fn undo_is_refused_for_a_deleted_shot_and_for_one_that_is_in() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    assert!(
        store
            .reattach_to_run("run:example", "shot:example", 30)
            .is_err()
    );
    assert_eq!(stored_run(&mut store), record());
    store.detach_from_run("shot:example", 30).unwrap();
    let run = stored_run(&mut store);
    store.delete(&["shot:example".into()]).unwrap();
    assert!(
        store
            .reattach_to_run("run:example", "shot:example", 40)
            .is_err()
    );
    assert_eq!(stored_run(&mut store), run);
}

#[test]
fn a_backup_from_before_the_undo_does_not_take_the_shot_out_again() {
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    store.detach_from_run("shot:example", 30).unwrap();
    let backup = (row(&store), stored_run(&mut store));
    store
        .reattach_to_run("run:example", "shot:example", 40)
        .unwrap();
    let run = stored_run(&mut store);
    store.merge_runs(&[backup.1.to_string()]).unwrap();
    assert_eq!(stored_run(&mut store), run);
    assert_eq!(row(&store), shot());
}

#[test]
fn a_resent_detach_and_undo_are_applied_once() {
    use de1_history::store::{Applied, Write};
    let d = dir();
    let mut store = create(&file(&d, "test.db"));
    seed(&mut store, &record());
    let out = Write::DetachFromRun {
        shot_id: "shot:example".into(),
    };
    let back = Write::ReattachToRun {
        run_id: "run:example".into(),
        shot_id: "shot:example".into(),
    };
    let apply =
        |store: &mut Store, seq: u64, w: &Write| store.apply("tab:example", seq, 30, w).unwrap();
    assert!(matches!(apply(&mut store, 1, &out), Applied::Done(_)));
    assert!(matches!(
        apply(&mut store, 1, &out),
        Applied::AlreadyApplied { .. }
    ));
    assert!(matches!(apply(&mut store, 2, &back), Applied::Done(_)));
    assert!(matches!(
        apply(&mut store, 2, &back),
        Applied::AlreadyApplied { .. }
    ));
    assert_eq!(row(&store), shot());
    // Refused for good: nothing written, and the next write isn't held up.
    assert!(matches!(
        apply(&mut store, 3, &back),
        Applied::Refused { .. }
    ));
    assert!(matches!(apply(&mut store, 4, &out), Applied::Done(_)));
}
