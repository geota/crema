//! Recipe capture writes: real rows, ownership and the device-local
//! checkpoint land together, or not at all. Ordered retries cannot rewrite
//! a row that was subsequently edited, detached or deleted.
mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, reopen};
use de1_domain::RunRef;
use de1_history::store::{
    Applied, CaptureCheckpoint, CaptureRevision, Heavy, OpenOptions, OpenRunProjection, OwnedShot,
    RecipeCaptureCommit, Role, RowIn, Store, Write,
};
use serde_json::{Value, json};

const RUN: &str = "run:example";
const SHOT: &str = "shot:example";

fn link() -> RunRef {
    RunRef {
        run_id: RUN.into(),
        step_id: "s_shot".into(),
        step_no: 1,
        step_count: 2,
    }
}

fn revision(n: u64) -> CaptureRevision {
    CaptureRevision {
        lineage: "local-example".into(),
        revision: n,
    }
}

fn capture_row() -> RowIn {
    RowIn {
        row_json: json!({"id":SHOT,"completedAt":12,"recipeName":"Example drink","run":link(),"record":{"duration":1000},"future":{"keep":[1,2]}}).to_string(),
        heavy: Some(Heavy { profile_json: Some(r#"{"title":"Example profile"}"#.into()), brew_series_json: Some(r#"{"samples":[]}"#.into()) }),
        pulled: false,
    }
}

fn closed_record() -> String {
    json!({"id":RUN,"recipeId":"recipe:example","recipeName":"Example drink","startedAt":1,"endedAt":20,"updatedAt":20,"status":"complete","recipe":{"v":99},"parts":[{"kind":"shot","stepId":"s_shot","status":"done","shotId":SHOT,"extraFuture":42},{"kind":"water","stepId":"s_water","status":"done"}],"future":{"keep":true}}).to_string()
}

fn active() -> RecipeCaptureCommit {
    RecipeCaptureCommit {
        expected: None,
        checkpoint: CaptureCheckpoint {
            stamp: revision(1),
            open_run: Some(OpenRunProjection {
                run_id: RUN.into(),
                shots: vec![OwnedShot {
                    id: SHOT.into(),
                    link: link(),
                }],
            }),
            session_json: r#"{"v":1,"cup":{},"run":{"id":"run:example"}}"#.into(),
        },
        run_id: RUN.into(),
        rows: vec![capture_row()],
        closed_run_json: None,
    }
}

fn close_now() -> RecipeCaptureCommit {
    let mut c = active();
    c.checkpoint.open_run = None;
    c.checkpoint.session_json = r#"{"v":1,"cup":{},"run":null}"#.into();
    c.closed_run_json = Some(closed_record());
    c
}

fn apply(s: &mut Store, tab: &str, seq: u64, c: &RecipeCaptureCommit) -> Applied {
    s.apply(tab, seq, 0, &Write::RecipeCapture(c.clone()))
        .unwrap()
}

fn all_absent(s: &mut Store) {
    assert!(s.get(&[SHOT.into()]).unwrap().is_empty());
    assert!(s.get_run(RUN).unwrap().is_none());
    assert!(s.recipe_capture_checkpoint().unwrap().is_none());
}

#[test]
fn capture_close_and_checkpoint_rollback_at_every_boundary() {
    for point in [
        "run.row",
        "upsert.row",
        "upsert.tags",
        "upsert.heavy",
        "recipe_capture.checkpoint",
        "apply.commit",
    ] {
        let d = dir();
        let mut s = create(&file(&d, "test.db"));
        let before = s.write_seq();
        s.faults().fail_at(point, 0);
        assert!(
            s.apply("tab", 1, 0, &Write::RecipeCapture(close_now()))
                .is_err(),
            "{point}"
        );
        all_absent(&mut s);
        assert_eq!(s.write_seq(), before, "{point}");
        assert_eq!(s.applied_seq("tab").unwrap(), 0, "{point}");
    }
}

#[test]
fn committed_but_unacknowledged_capture_is_recovered_without_rewriting() {
    let d = dir();
    let p = file(&d, "test.db");
    let mut s = create(&p);
    let c = close_now();
    s.faults().fail_at("apply.committed", 0);
    assert!(
        s.apply("tab", 1, 0, &Write::RecipeCapture(c.clone()))
            .is_err()
    );
    drop(s);
    let mut s = reopen(&p);
    assert_eq!(
        s.get(&[SHOT.into()]).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    assert_eq!(s.get_run(RUN).unwrap(), c.closed_run_json);
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(c.checkpoint.clone())
    );
    assert_eq!(s.applied_seq("tab").unwrap(), 1);
    assert!(matches!(
        apply(&mut s, "tab", 1, &c),
        Applied::AlreadyApplied { .. }
    ));
    let seq = s.write_seq();
    assert!(matches!(
        apply(&mut s, "recovered-journal", 1, &c),
        Applied::Done(_)
    ));
    assert_eq!(s.write_seq(), seq);
    assert!(s.derived_mismatches().unwrap().is_empty());
    let heavy: String = s
        .raw()
        .query_row("SELECT profile_json FROM shot_heavy", [], |r| r.get(0))
        .unwrap();
    assert_eq!(Some(heavy), c.rows[0].heavy.as_ref().unwrap().profile_json);
}

#[test]
fn active_capture_is_visible_but_never_exported_as_a_closed_run() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = active();
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    assert_eq!(
        s.get(&[SHOT.into()]).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    assert!(s.runs_after("", 100).unwrap().is_empty());
    assert!(s.get_run(RUN).unwrap().is_none());
    assert!(s.detach_from_run(SHOT, 30).is_err());
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(c.checkpoint.clone())
    );
    // An edit after capture belongs to the history row, not the checkpoint.
    let mut edited: Value = serde_json::from_str(&c.rows[0].row_json).unwrap();
    edited["metadata"] = json!({"notes":"Keep this later edit", "future":true});
    s.upsert(&[RowIn::new(edited.to_string())]).unwrap();
    let mut close = close_now();
    close.expected = Some(revision(1));
    close.checkpoint.stamp = revision(2);
    close.rows.clear();
    assert!(matches!(apply(&mut s, "tab", 2, &close), Applied::Done(_)));
    assert_eq!(
        s.get(&[SHOT.into()]).unwrap()[0].row_json,
        edited.to_string()
    );
    assert_eq!(s.get_run(RUN).unwrap(), close.closed_run_json);
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(close.checkpoint)
    );
    assert!(matches!(
        apply(&mut s, "fresh-tab", 1, &c),
        Applied::Refused { .. }
    ));
    assert_eq!(
        s.get(&[SHOT.into()]).unwrap()[0].row_json,
        edited.to_string()
    );
}

#[test]
fn replay_after_a_later_detach_does_not_restore_the_link_or_run() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = close_now();
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    s.detach_from_run(SHOT, 30).unwrap();
    let row = s.get(&[SHOT.into()]).unwrap()[0].row_json.clone();
    let run = s.get_run(RUN).unwrap();
    let seq = s.write_seq();
    assert!(matches!(apply(&mut s, "new-tab", 1, &c), Applied::Done(_)));
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, row);
    assert_eq!(s.get_run(RUN).unwrap(), run);
    assert_eq!(s.write_seq(), seq);
    let mut conflicting = c.clone();
    conflicting.checkpoint.session_json = r#"{"different":true}"#.into();
    assert!(matches!(
        apply(&mut s, "new-tab", 2, &conflicting),
        Applied::Refused { .. }
    ));
    assert_eq!(s.write_seq(), seq);
}

#[test]
fn conflicting_identity_or_missing_owner_refuses_the_whole_batch() {
    let mut cases = Vec::new();
    let mut c = active();
    c.checkpoint.open_run.as_mut().unwrap().shots.clear();
    cases.push(c);
    let mut c = active();
    c.rows.push(c.rows[0].clone());
    cases.push(c);
    let mut c = close_now();
    let mut r: Value = serde_json::from_str(c.closed_run_json.as_ref().unwrap()).unwrap();
    r["parts"][0]["shotId"] = json!("shot:not-present");
    c.closed_run_json = Some(r.to_string());
    cases.push(c);
    let mut c = close_now();
    c.checkpoint.stamp = revision(2);
    cases.push(c);
    let mut c = close_now();
    c.expected = Some(revision(1));
    cases.push(c);
    for c in cases {
        let d = dir();
        let mut s = create(&file(&d, "test.db"));
        let before = s.write_seq();
        assert!(matches!(
            apply(&mut s, "tab", 1, &c),
            Applied::Refused { .. }
        ));
        all_absent(&mut s);
        assert_eq!(s.write_seq(), before);
    }
}

#[test]
fn imported_history_cannot_set_checkpoint_and_existing_ids_are_not_replaced() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = close_now();
    let raw = c.closed_run_json.as_ref().unwrap().clone();
    s.merge_runs(std::slice::from_ref(&raw)).unwrap();
    assert!(s.recipe_capture_checkpoint().unwrap().is_none());
    assert!(matches!(
        apply(&mut s, "tab", 1, &c),
        Applied::Refused { .. }
    ));
    assert!(s.get(&[SHOT.into()]).unwrap().is_empty());
    assert_eq!(s.get_run(RUN).unwrap(), Some(raw));
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let old = json!({"id":SHOT,"completedAt":5,"future":"existing"}).to_string();
    s.upsert(&[RowIn::new(old.clone())]).unwrap();
    assert!(matches!(
        apply(&mut s, "tab", 1, &c),
        Applied::Refused { .. }
    ));
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, old);
    assert!(s.get_run(RUN).unwrap().is_none());
    assert!(s.recipe_capture_checkpoint().unwrap().is_none());
}

#[test]
fn index_never_becomes_a_checkpoint_authority() {
    let d = dir();
    let mut s = Store::open(
        file(&d, "index.db"),
        OpenOptions::new(Role::Index).create(1),
    )
    .unwrap();
    assert!(matches!(
        apply(&mut s, "tab", 1, &close_now()),
        Applied::Refused { .. }
    ));
    all_absent(&mut s);
}

#[test]
fn missing_prior_owner_refuses_close_without_restoring_it() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = active();
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    s.delete(&[SHOT.into()]).unwrap();
    let mut close = close_now();
    close.expected = Some(revision(1));
    close.checkpoint.stamp = revision(2);
    close.rows.clear();
    let before = s.write_seq();
    assert!(matches!(
        apply(&mut s, "tab", 2, &close),
        Applied::Refused { .. }
    ));
    assert!(s.get(&[SHOT.into()]).unwrap().is_empty());
    assert!(s.get_run(RUN).unwrap().is_none());
    assert_eq!(s.recipe_capture_checkpoint().unwrap(), Some(c.checkpoint));
    assert_eq!(s.write_seq(), before);
}
