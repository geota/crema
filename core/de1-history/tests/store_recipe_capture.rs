//! Recipe capture writes: real rows, ownership and the device-local
//! checkpoint land together, or not at all. Ordered retries cannot rewrite
//! a row that was subsequently edited, detached or deleted.
mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, reopen};
use de1_domain::RunRef;
use de1_history::store::{
    Applied, CaptureAuthority, CaptureCheckpoint, CaptureRevision, Heavy, OpenOptions,
    OpenRunProjection, OwnedShot, RecipeCaptureCommit, Role, RowIn, Store, Write,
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
        authority: CaptureAuthority {
            generation: 0,
            epoch: "unbound-fixture".into(),
        },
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

fn bind(s: &mut Store, mut c: RecipeCaptureCommit) -> RecipeCaptureCommit {
    let authority = s.prepare_recipe_capture_authority().unwrap();
    c.checkpoint.stamp.authority = authority.clone();
    if let Some(expected) = &mut c.expected {
        expected.authority = authority;
    }
    c
}

fn close_after(s: &mut Store, c: &RecipeCaptureCommit) -> RecipeCaptureCommit {
    let mut close = close_now();
    close.expected = Some(c.checkpoint.stamp.clone());
    close.checkpoint.stamp.revision = c.checkpoint.stamp.revision + 1;
    close.rows.clear();
    bind(s, close)
}

fn apply(s: &mut Store, tab: &str, seq: u64, c: &RecipeCaptureCommit) -> Applied {
    s.apply(tab, seq, 0, &Write::RecipeCapture(Box::new(c.clone())))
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
        let c = bind(&mut s, close_now());
        let before = s.write_seq();
        s.faults().fail_at(point, 0);
        assert!(
            s.apply("tab", 1, 0, &Write::RecipeCapture(Box::new(c)))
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
    let c = bind(&mut s, close_now());
    s.faults().fail_at("apply.committed", 0);
    assert!(
        s.apply("tab", 1, 0, &Write::RecipeCapture(Box::new(c.clone())))
            .is_err()
    );
    drop(s);
    let mut s = reopen(&p);
    assert_eq!(
        s.prepare_recipe_capture_authority().unwrap(),
        c.checkpoint.stamp.authority
    );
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
    assert!(s.recipe_capture_committed(&c).unwrap());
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
    let c = bind(&mut s, active());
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
    let close = close_after(&mut s, &c);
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
    let c = bind(&mut s, close_now());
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
        let c = bind(&mut s, c);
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
    let c = bind(&mut s, close_now());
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
    let c = bind(&mut s, close_now());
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
    assert!(s.prepare_recipe_capture_authority().is_err());
    assert!(matches!(
        apply(&mut s, "tab", 1, &close_now()),
        Applied::Refused { .. }
    ));
    all_absent(&mut s);
}

#[test]
fn active_delete_and_link_edit_refuse_but_notes_and_close_are_allowed() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    let seq = s.write_seq();
    assert!(s.delete(&[SHOT.into()]).is_err());
    let mut changed: Value = serde_json::from_str(&c.rows[0].row_json).unwrap();
    changed.as_object_mut().unwrap().remove("run");
    assert!(s.upsert(&[RowIn::new(changed.to_string())]).is_err());
    let mut changed: Value = serde_json::from_str(&c.rows[0].row_json).unwrap();
    changed["deletedAt"] = json!(30);
    assert!(s.upsert(&[RowIn::new(changed.to_string())]).is_err());
    assert!(s.merge_runs(&[closed_record()]).is_err());
    assert!(s.put_run(&closed_record()).is_err());
    assert_eq!(s.write_seq(), seq);
    assert_eq!(
        s.get(&[SHOT.into()]).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(c.checkpoint.clone())
    );
    let close = close_after(&mut s, &c);
    assert!(matches!(apply(&mut s, "tab", 2, &close), Applied::Done(_)));
    s.delete(&[SHOT.into()]).unwrap();
    assert!(s.get(&[SHOT.into()]).unwrap().is_empty());
}

#[test]
fn active_lineage_replacement_or_redo_cannot_drop_an_owner() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    let mut next = c.clone();
    next.expected = Some(c.checkpoint.stamp.clone());
    next.checkpoint.stamp.lineage = "other-example".into();
    next.checkpoint.stamp.revision = 1;
    next.rows.clear();
    // New row and replacement at the same step would drop the actual owner.
    let mut raw: Value = serde_json::from_str(&c.rows[0].row_json).unwrap();
    raw["id"] = json!("shot:replacement");
    next.rows.push(RowIn::new(raw.to_string()));
    next.checkpoint.open_run.as_mut().unwrap().shots[0].id = "shot:replacement".into();
    assert!(matches!(
        apply(&mut s, "tab", 2, &next),
        Applied::Refused { .. }
    ));
    assert!(!s.recipe_capture_committed(&next).unwrap());
    next.checkpoint.stamp.lineage = c.checkpoint.stamp.lineage.clone();
    next.checkpoint.stamp.revision = 2;
    assert!(matches!(
        apply(&mut s, "tab", 3, &next),
        Applied::Refused { .. }
    ));
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(c.checkpoint.clone())
    );
    assert!(s.get(&["shot:replacement".into()]).unwrap().is_empty());
    // A real close of the old run may advance the lineage and rearm.
    let mut close = close_after(&mut s, &c);
    close.checkpoint.stamp.lineage = "other-example".into();
    close.checkpoint.stamp.revision = 1;
    close.checkpoint.open_run = Some(OpenRunProjection {
        run_id: "run:next".into(),
        shots: vec![],
    });
    assert!(matches!(apply(&mut s, "tab", 4, &close), Applied::Done(_)));
    assert!(s.recipe_capture_committed(&close).unwrap());
}

#[test]
fn refused_sequence_is_not_a_committed_receipt() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let mut c = bind(&mut s, active());
    c.checkpoint.open_run.as_mut().unwrap().shots.clear();
    assert!(matches!(
        apply(&mut s, "tab", 1, &c),
        Applied::Refused { .. }
    ));
    assert!(matches!(
        apply(&mut s, "tab", 1, &c),
        Applied::AlreadyApplied { .. }
    ));
    assert!(!s.recipe_capture_committed(&c).unwrap());
    let valid = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 2, &valid), Applied::Done(_)));
    assert!(s.recipe_capture_committed(&valid).unwrap());
    assert!(!s.recipe_capture_committed(&c).unwrap());
}

#[test]
fn authority_rebuild_or_erased_recreated_file_fences_old_payload() {
    let d = dir();
    use de1_history::store::Recovery;
    let init = Recovery {
        migration_source: vec![],
        late_baseline: "{}".into(),
    };
    let path = file(&d, "test.db");
    let mut s =
        Store::create_recovery(&path, OpenOptions::new(Role::Authority).create(1), &init).unwrap();
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    // Actual recovery adoption of a finished local authority with copied metadata.
    s.set_recovery(2, &init).unwrap();
    assert!(s.recipe_capture_checkpoint().unwrap().is_none());
    assert!(!s.recipe_capture_committed(&c).unwrap());
    let authority = s.prepare_recipe_capture_authority().unwrap();
    assert_eq!(authority.generation, 2);
    assert_ne!(authority.epoch, c.checkpoint.stamp.authority.epoch);
    assert!(matches!(
        apply(&mut s, "later", 1, &c),
        Applied::Refused { .. }
    ));
    assert!(!s.recipe_capture_committed(&c).unwrap());
    // An erased/recreated authority can reuse the very same generation.
    // A distinct epoch prevents reintroducing the old capture anyway.
    let mut fresh = create(&file(&d, "fresh.db"));
    let fresh_authority = fresh.prepare_recipe_capture_authority().unwrap();
    assert_eq!(
        fresh_authority.generation,
        c.checkpoint.stamp.authority.generation
    );
    assert_ne!(fresh_authority.epoch, c.checkpoint.stamp.authority.epoch);
    assert!(matches!(
        apply(&mut fresh, "tab", 1, &c),
        Applied::Refused { .. }
    ));
    assert!(!fresh.recipe_capture_committed(&c).unwrap());
    all_absent(&mut fresh);
}

#[test]
fn a_landed_link_mismatch_refuses_the_whole_capture_before_receipt() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, close_now());
    let seq = s.write_seq();
    // Test-only fault: the row writer's final stored value disagrees with
    // the capture plan, regardless of how normalization produced it.
    s.raw().execute_batch("CREATE TRIGGER test_link_fault AFTER INSERT ON shot BEGIN UPDATE shot SET row_json = json_remove(row_json, '$.run') WHERE rid = NEW.rid; END;").unwrap();
    assert!(matches!(
        apply(&mut s, "tab", 1, &c),
        Applied::Refused { .. }
    ));
    all_absent(&mut s);
    assert_eq!(s.write_seq(), seq);
    assert!(!s.recipe_capture_committed(&c).unwrap());
}
