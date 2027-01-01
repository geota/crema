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
    OpenRunProjection, OwnedShot, OwnerRelease, RecipeCaptureCommit, RecipeCaptureDelivery,
    RecipeCaptureJournalItem, RecipeCaptureLibraryEffects, RecipeEntryWrite, Role, RowIn, Store,
    Write,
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
        replaced_shots: vec![],
        released_shots: vec![],
        brew_debit: None,
        component_debit: None,
        aborted_ground: None,
        prior_abort: None,
        expected_library_effect: None,
        session_only: false,
        run_only_if_no_rows: false,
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
fn closing_redo_requires_exact_former_owner_and_redone_new_row() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let first = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &first), Applied::Done(_)));
    let old_owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
    let old_raw = s.get(&[SHOT.into()]).unwrap()[0].row_json.clone();
    let mut close = close_after(&mut s, &first);
    let mut row: Value = serde_json::from_str(&first.rows[0].row_json).unwrap();
    row["id"] = json!("shot:replacement");
    close.rows = vec![RowIn::new(row.to_string())];
    let mut record: Value = serde_json::from_str(close.closed_run_json.as_ref().unwrap()).unwrap();
    record["parts"][0]["shotId"] = json!("shot:replacement");
    record["parts"][0]["status"] = json!("redone");
    close.closed_run_json = Some(record.to_string());
    close.replaced_shots = vec![old_owner.clone()];
    let mut wrong_owner = close.clone();
    wrong_owner.replaced_shots[0].id = "shot:not-the-owner".into();
    let mut duplicate = close.clone();
    duplicate.replaced_shots.push(old_owner);
    let mut wrong_part = close.clone();
    record["parts"][0]["status"] = json!("done");
    wrong_part.closed_run_json = Some(record.to_string());
    let mut wrong_lineage = close.clone();
    wrong_lineage.checkpoint.stamp.lineage = "another-example".into();
    wrong_lineage.checkpoint.stamp.revision = 1;
    for (i, wrong) in [wrong_owner, duplicate, wrong_part, wrong_lineage]
        .iter()
        .enumerate()
    {
        assert!(matches!(
            apply(&mut s, "tab", i as u64 + 2, wrong),
            Applied::Refused { .. }
        ));
        assert!(s.recipe_capture_committed(&first).unwrap());
        assert!(s.get_run(RUN).unwrap().is_none());
        assert!(s.get(&["shot:replacement".into()]).unwrap().is_empty());
    }
    assert!(matches!(apply(&mut s, "tab", 6, &close), Applied::Done(_)));
    assert!(s.recipe_capture_committed(&close).unwrap());
    assert_eq!(s.get_run(RUN).unwrap(), close.closed_run_json);
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, old_raw);
}

#[test]
fn release_requires_exact_prior_owner_and_keeps_the_active_group_fenced() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let first = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &first), Applied::Done(_)));
    let owner = first.checkpoint.open_run.as_ref().unwrap().shots[0].clone();
    let old_raw = s.get(&[SHOT.into()]).unwrap()[0].row_json.clone();
    let mut release = first.clone();
    release.expected = Some(first.checkpoint.stamp.clone());
    release.checkpoint.stamp.revision += 1;
    release.rows.clear();
    release.checkpoint.open_run.as_mut().unwrap().shots.clear();
    release.released_shots = vec![OwnerRelease::Unconfirmed {
        owner: owner.clone(),
    }];
    let mut unknown = release.clone();
    unknown.released_shots = vec![OwnerRelease::Unconfirmed {
        owner: OwnedShot {
            id: "shot:unrelated".into(),
            link: owner.link.clone(),
        },
    }];
    let mut duplicate = release.clone();
    duplicate
        .released_shots
        .push(duplicate.released_shots[0].clone());
    let mut kept = release.clone();
    kept.checkpoint
        .open_run
        .as_mut()
        .unwrap()
        .shots
        .push(owner.clone());
    let mut mixed = release.clone();
    mixed.rows = vec![capture_row()];
    let mut name = release.clone();
    name.released_shots = vec![OwnerRelease::Detach {
        owner,
        recipe_name: "Unrelated recipe".into(),
    }];
    for (i, wrong) in [unknown, duplicate, kept, mixed, name].iter().enumerate() {
        assert!(matches!(
            apply(&mut s, "tab", i as u64 + 2, wrong),
            Applied::Refused { .. }
        ));
        assert!(s.recipe_capture_committed(&first).unwrap());
        assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, old_raw);
    }
    assert!(matches!(
        apply(&mut s, "tab", 7, &release),
        Applied::Done(_)
    ));
    assert!(s.recipe_capture_committed(&release).unwrap());
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, old_raw);
    let cut = s.portable_export_begin().unwrap();
    assert_eq!(cut.count, 1);
    s.export_end(cut.token).unwrap();
    // The positive projection is empty, but an old linked row still makes
    // this the active X42 group. An import/pick cannot abandon it silently.
    assert!(s.put_run(&closed_record()).is_err());
    let mut another = active();
    another.expected = Some(release.checkpoint.stamp.clone());
    another.checkpoint.stamp = release.checkpoint.stamp.clone();
    another.checkpoint.stamp.lineage = "another-example".into();
    another.checkpoint.stamp.revision = 1;
    another.run_id = "run:another".into();
    let next = another.checkpoint.open_run.as_mut().unwrap();
    next.run_id = another.run_id.clone();
    next.shots[0].id = "shot:another".into();
    next.shots[0].link.run_id = another.run_id.clone();
    let mut row: Value = serde_json::from_str(&another.rows[0].row_json).unwrap();
    row["id"] = json!(next.shots[0].id);
    row["run"] = json!(next.shots[0].link);
    another.rows[0] = RowIn::new(row.to_string());
    assert!(matches!(
        apply(&mut s, "tab", 8, &another),
        Applied::Refused { .. }
    ));
    // Even the explicit session-only path may replace only an actually
    // unused group (not an empty positive projection after loss).
    another.session_only = true;
    another.rows.clear();
    another.checkpoint.open_run.as_mut().unwrap().shots.clear();
    assert!(matches!(
        apply(&mut s, "tab", 9, &another),
        Applied::Refused { .. }
    ));
    let mut park = release.clone();
    park.expected = Some(release.checkpoint.stamp.clone());
    park.checkpoint.stamp.revision += 1;
    park.checkpoint.open_run = None;
    park.released_shots.clear();
    park.session_only = true;
    assert!(matches!(
        apply(&mut s, "tab", 10, &park),
        Applied::Refused { .. }
    ));
    assert!(s.recipe_capture_committed(&release).unwrap());
    assert!(s.get(&["shot:another".into()]).unwrap().is_empty());
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, old_raw);
}

#[test]
fn journal_recovery_distinguishes_an_exact_receipt_from_a_consumed_or_stale_sequence() {
    use RecipeCaptureDelivery::{Blocked, Committed, Ready};
    let d = dir();
    let path = file(&d, "test.db");
    let mut s = create(&path);
    let item = RecipeCaptureJournalItem {
        tab: "local-recipe-example".into(),
        seq: 1,
        at_ms: 100,
        capture: bind(&mut s, active()),
    };
    let bytes = serde_json::to_vec(&item).unwrap();
    let recovered: RecipeCaptureJournalItem = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(recovered, item);
    assert_eq!(serde_json::to_vec(&recovered).unwrap(), bytes);
    let mut extra = serde_json::to_value(&item).unwrap();
    extra["unexpected"] = json!(true);
    assert!(serde_json::from_value::<RecipeCaptureJournalItem>(extra).is_err());
    let mut extra = serde_json::to_value(&item).unwrap();
    extra["capture"]["unexpected"] = json!(true);
    assert!(serde_json::from_value::<RecipeCaptureJournalItem>(extra).is_err());
    let mut gap = item.clone();
    gap.seq = 2;
    assert!(matches!(
        s.recipe_capture_delivery(&gap).unwrap(),
        Blocked { .. }
    ));
    assert_eq!(s.recipe_capture_delivery(&item).unwrap(), Ready);
    let write = Write::RecipeCapture(Box::new(item.capture.clone()));
    s.faults().fail_at("recipe_capture.checkpoint", 0);
    assert!(s.apply(&item.tab, item.seq, item.at_ms, &write).is_err());
    drop(s);
    let mut s = reopen(&path);
    assert_eq!(s.recipe_capture_delivery(&recovered).unwrap(), Ready);
    s.faults().fail_at("apply.committed", 0);
    assert!(s.apply(&item.tab, item.seq, item.at_ms, &write).is_err());
    drop(s);
    let mut s = reopen(&path);
    assert_eq!(s.recipe_capture_delivery(&recovered).unwrap(), Committed);
    let mut different_tab = recovered.clone();
    different_tab.tab = "other-recipe-tab".into();
    let mut different_seq = recovered.clone();
    different_seq.seq += 1;
    let mut different_time = recovered.clone();
    different_time.at_ms += 1;
    for different in [&different_tab, &different_seq, &different_time] {
        assert!(matches!(
            s.recipe_capture_delivery(different).unwrap(),
            Blocked { .. }
        ));
    }
    // Payload-only replay under a new RPC is still idempotent, but even
    // its successful response cannot overwrite the original receipt's RPC.
    let seq = s.write_seq();
    assert!(matches!(
        s.apply(
            &different_tab.tab,
            different_tab.seq,
            different_tab.at_ms,
            &write
        )
        .unwrap(),
        Applied::Done(_)
    ));
    assert_eq!(s.write_seq(), seq);
    assert!(s.recipe_capture_committed(&different_tab.capture).unwrap());
    assert!(matches!(
        s.recipe_capture_delivery(&different_tab).unwrap(),
        Blocked { .. }
    ));
    assert_eq!(s.recipe_capture_delivery(&recovered).unwrap(), Committed);
    assert!(
        matches!(
            s.recipe_capture_library_effects(&recovered, None, &[])
                .unwrap(),
            RecipeCaptureLibraryEffects::Blocked { .. }
        ),
        "a bare component row is not proof its already-ground dose was applied"
    );
    let mut conflict = recovered.clone();
    let mut row: Value = serde_json::from_str(&conflict.capture.rows[0].row_json).unwrap();
    row["future"] = json!("different payload");
    conflict.capture.rows[0].row_json = row.to_string();
    assert!(matches!(
        s.recipe_capture_delivery(&conflict).unwrap(),
        Blocked { .. }
    ));
    // Ready permits the same attempt but is not a success receipt; the
    // transaction validates every owner, row and record again.
    let mut bad = RecipeCaptureJournalItem {
        seq: 2,
        capture: close_after(&mut s, &item.capture),
        ..item.clone()
    };
    bad.capture.session_only = true;
    assert_eq!(s.recipe_capture_delivery(&bad).unwrap(), Ready);
    let write = Write::RecipeCapture(Box::new(bad.capture.clone()));
    assert!(matches!(
        s.apply(&bad.tab, bad.seq, bad.at_ms, &write).unwrap(),
        Applied::Refused { .. }
    ));
    assert!(matches!(
        s.apply(&bad.tab, bad.seq, bad.at_ms, &write).unwrap(),
        Applied::AlreadyApplied { .. }
    ));
    assert!(matches!(
        s.recipe_capture_delivery(&bad).unwrap(),
        Blocked { .. }
    ));
    assert_eq!(s.recipe_capture_delivery(&recovered).unwrap(), Committed);
    let close = RecipeCaptureJournalItem {
        seq: 3,
        capture: close_after(&mut s, &item.capture),
        ..item.clone()
    };
    assert_eq!(s.recipe_capture_delivery(&close).unwrap(), Ready);
    assert!(matches!(
        s.apply(
            &close.tab,
            close.seq,
            close.at_ms,
            &Write::RecipeCapture(Box::new(close.capture.clone()))
        )
        .unwrap(),
        Applied::Done(_)
    ));
    assert_eq!(s.recipe_capture_delivery(&close).unwrap(), Committed);
    assert_eq!(
        s.recipe_capture_library_effects(&close, None, &[]).unwrap(),
        RecipeCaptureLibraryEffects::NoChange
    );
    // Behind a later one it can never land again; its shot is already there.
    assert!(matches!(
        s.recipe_capture_delivery(&recovered).unwrap(),
        RecipeCaptureDelivery::Refused { .. }
    ));
    let plain = s.plain_recipe_capture(&recovered).unwrap();
    assert!(plain.parts.is_empty() && plain.left_out.is_empty());
    let mut other = close;
    other.capture.checkpoint.stamp.authority.epoch = "other-example-epoch".into();
    assert!(matches!(
        s.recipe_capture_delivery(&other).unwrap(),
        Blocked { .. }
    ));
}

/// #1187: a capture an older version refused, whose sequence is consumed,
/// was never sent again: the app stayed closed. Its sequence is given back
/// only while the receipt is still exactly its predecessor, so never for a
/// capture that landed, and the receipt check itself doesn't change.
#[test]
fn a_refused_captures_sequence_is_given_back_only_when_it_never_landed() {
    use RecipeCaptureDelivery::{Blocked, Committed, Ready};
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let item = RecipeCaptureJournalItem {
        tab: "recipe:example".into(),
        seq: 1,
        at_ms: 100,
        capture: bind(&mut s, active()),
    };
    // Nothing consumed: nothing to give back.
    assert!(!s.give_back_refused_recipe_capture(&item).unwrap());
    let consume = |s: &Store, tab: &str, at_ms: i64| {
        s.raw()
            .execute(
                "INSERT INTO rpc_applied (tab, seq, at_ms) VALUES (?1, 1, ?2)",
                (tab, at_ms),
            )
            .unwrap();
    };
    consume(&s, &item.tab, item.at_ms);
    assert!(matches!(
        s.recipe_capture_delivery(&item).unwrap(),
        Blocked { .. }
    ));
    // Another delivery's sequence is not this item's refusal.
    let mut other_time = item.clone();
    other_time.at_ms += 1;
    assert!(!s.give_back_refused_recipe_capture(&other_time).unwrap());
    // Nor is it given back against another predecessor or authority.
    let mut other_stamp = item.clone();
    other_stamp.capture.checkpoint.stamp.revision += 1;
    assert!(!s.give_back_refused_recipe_capture(&other_stamp).unwrap());
    let mut other_epoch = item.clone();
    other_epoch.capture.checkpoint.stamp.authority.epoch = "other-example-epoch".into();
    assert!(!s.give_back_refused_recipe_capture(&other_epoch).unwrap());
    assert!(matches!(
        s.recipe_capture_delivery(&item).unwrap(),
        Blocked { .. }
    ));

    assert!(s.give_back_refused_recipe_capture(&item).unwrap());
    assert_eq!(s.recipe_capture_delivery(&item).unwrap(), Ready);
    assert!(matches!(
        s.apply_recipe_capture_journal(&item).unwrap(),
        Applied::Done(_)
    ));
    assert_eq!(s.recipe_capture_delivery(&item).unwrap(), Committed);
    // Landed: never given back, so never applied twice.
    assert!(!s.give_back_refused_recipe_capture(&item).unwrap());
    assert!(matches!(
        s.apply_recipe_capture_journal(&item).unwrap(),
        Applied::AlreadyApplied { .. }
    ));
}

/// #1187: the shot of a capture the store refuses is kept without its
/// recipe. Nothing is offered for a capture that landed, nor a row history
/// already holds.
#[test]
fn a_refused_captures_shot_is_kept_without_its_recipe() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let item = |c: RecipeCaptureCommit| RecipeCaptureJournalItem {
        tab: "recipe:example".into(),
        seq: 1,
        at_ms: 100,
        capture: c,
    };
    let shot = json!({"formatVersion":1,"id":SHOT,"completedAt":12,"record":{"duration":1000,"samples":[]},"future":{"keep":[1,2]}});
    let mut first = item(bind(&mut s, active()));
    let mut linked = shot.clone();
    linked["run"] = json!(link());
    linked["recipeName"] = "Example drink".into();
    first.capture.rows[0].row_json = linked.to_string();
    let plain = s.plain_recipe_capture(&first).unwrap();
    assert!(plain.left_out.is_empty());
    let [part] = plain.parts.as_slice() else {
        panic!("one shot")
    };
    assert_eq!(part.debit, None);
    let row: Value = serde_json::from_str(part.row_json.as_deref().unwrap()).unwrap();
    assert_eq!(row, shot, "every other field stays");
    // A whole-run row says nothing without its run.
    let mut summary = first.clone();
    linked["runOnly"] = true.into();
    summary.capture.rows[0].row_json = linked.to_string();
    assert!(s.plain_recipe_capture(&summary).unwrap().parts.is_empty());

    // Already in history: left as it is.
    s.upsert(&[RowIn::new(part.row_json.clone().unwrap())])
        .unwrap();
    assert!(s.plain_recipe_capture(&first).unwrap().parts.is_empty());

    // Landed: never offered as a plain shot too.
    let mut s = create(&file(&d, "landed.db"));
    let landed = item(bind(&mut s, active()));
    assert!(matches!(
        s.apply_recipe_capture_journal(&landed).unwrap(),
        Applied::Done(_)
    ));
    assert!(s.plain_recipe_capture(&landed).is_err());
}

/// #1187: a refused close keeps its machine shot and its hand brew, each
/// with its own debit: never another bag's, and never held up by a row
/// that can't be read.
#[test]
fn a_refused_close_keeps_every_shot_with_its_own_debit() {
    const BREW: &str = "brew:example";
    let plan = |row: &str, bag: &str, before: f32, left: f32| {
        json!({"rowId":row,"bag":{"beanId":bag,"weight":{"remaining":before,"bagSize":250.0}},"doseG":before - left,
            "debit":{"remaining":left,"bagDebit":before - left,"emptied":false}})
    };
    let row = |id: &str, hand: bool| {
        let mut row = json!({"formatVersion":1,"id":id,"completedAt":12,"run":link(),"bagDebit":18.0,
            "bean":{"beanId":"bean:example","name":"Example bag"},"record":{"duration":1000,"samples":[]}});
        if hand {
            row["brewMethod"] = "v60".into();
        }
        RowIn::new(row.to_string())
    };
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let mut close = bind(&mut s, active());
    // The hand brew first: the shot's debit still comes before it.
    close.rows = vec![row(BREW, true), row(SHOT, false)];
    let debits = |c: &mut RecipeCaptureCommit, shot_bag: &str| {
        c.component_debit =
            serde_json::from_value(plan(SHOT, shot_bag, 250.0, 232.0)).expect("a component plan");
        let mut brew = plan(BREW, "bean:example", 232.0, 212.0);
        brew.as_object_mut().unwrap().remove("doseG");
        c.brew_debit = serde_json::from_value(brew).expect("a brew plan");
    };
    debits(&mut close, "bean:example");
    let mut item = RecipeCaptureJournalItem {
        tab: "recipe:example".into(),
        seq: 1,
        at_ms: 100,
        capture: close,
    };
    // Each part as (id, bagDebit, the bag before, the bag after).
    let mut parts = |item: &RecipeCaptureJournalItem| {
        let plain = s.plain_recipe_capture(item).unwrap();
        let parts: Vec<_> = plain
            .parts
            .iter()
            .map(|p| {
                let row: Value = serde_json::from_str(p.row_json.as_deref().unwrap()).unwrap();
                assert!(row.get("run").is_none());
                (
                    row["id"].as_str().unwrap().to_owned(),
                    row["bagDebit"].as_f64().unwrap(),
                    p.debit.as_ref().map(|d| (d.before, d.remaining)),
                )
            })
            .collect();
        (parts, plain.left_out.len(), plain.shot_lost)
    };
    let shot = (SHOT.to_owned(), 18.0, Some((250.0, 232.0)));
    let brew = (BREW.to_owned(), 18.0, Some((232.0, 212.0)));
    assert_eq!(parts(&item), (vec![shot.clone(), brew.clone()], 0, false));

    // Planned for another bag: the shot is kept, and no bag pays for it.
    debits(&mut item.capture, "bean:other");
    let undebited = (SHOT.to_owned(), 0.0, None);
    assert_eq!(parts(&item), (vec![undebited, brew], 1, false));

    // An unreadable brew, and then one that isn't a shot at all: not kept.
    debits(&mut item.capture, "bean:example");
    for damaged in ["{", r#"{"id":"brew:example"}"#] {
        item.capture.rows[0].row_json = damaged.into();
        assert_eq!(parts(&item), (vec![shot.clone()], 1, true), "{damaged}");
    }
}

#[test]
fn older_payload_receipt_without_original_rpc_cannot_acknowledge_journal() {
    let d = dir();
    let path = file(&d, "test.db");
    let mut s = create(&path);
    let item = RecipeCaptureJournalItem {
        tab: "example-old".into(),
        seq: 1,
        at_ms: 100,
        capture: bind(&mut s, active()),
    };
    let write = Write::RecipeCapture(Box::new(item.capture.clone()));
    assert!(matches!(
        s.apply(&item.tab, item.seq, item.at_ms, &write).unwrap(),
        Applied::Done(_)
    ));
    assert_eq!(
        s.recipe_capture_delivery(&item).unwrap(),
        RecipeCaptureDelivery::Committed
    );
    // Exact shape of the previous dormant receipt format (no rpc key).
    let raw: String = s
        .raw()
        .query_row(
            "SELECT value FROM meta WHERE key = 'recipe_capture_checkpoint'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut old: Value = serde_json::from_str(&raw).unwrap();
    assert!(old.as_object_mut().unwrap().remove("rpc").is_some());
    s.raw()
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'recipe_capture_checkpoint'",
            [old.to_string()],
        )
        .unwrap();
    drop(s);
    let mut s = reopen(&path);
    assert!(s.recipe_capture_committed(&item.capture).unwrap());
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(item.capture.checkpoint.clone())
    );
    assert!(matches!(
        s.recipe_capture_delivery(&item).unwrap(),
        RecipeCaptureDelivery::Blocked { .. }
    ));
    assert!(matches!(
        s.apply(&item.tab, item.seq, item.at_ms, &write).unwrap(),
        Applied::AlreadyApplied { .. }
    ));
    let mut replay = item.clone();
    replay.tab = "example-replay".into();
    assert!(matches!(
        s.apply(&replay.tab, replay.seq, replay.at_ms, &write)
            .unwrap(),
        Applied::Done(_)
    ));
    assert!(s.recipe_capture_committed(&item.capture).unwrap());
    assert!(matches!(
        s.recipe_capture_delivery(&item).unwrap(),
        RecipeCaptureDelivery::Blocked { .. }
    ));
    assert!(matches!(
        s.recipe_capture_delivery(&replay).unwrap(),
        RecipeCaptureDelivery::Blocked { .. }
    ));
    let raw: String = s
        .raw()
        .query_row(
            "SELECT value FROM meta WHERE key = 'recipe_capture_checkpoint'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), old);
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
    let rescued = s.get(&[SHOT.into()]).unwrap()[0].row_json.clone();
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
    // Rescued rows that retain the old run link are no longer linked to
    // an active local run. They must remain eligible for portable backups.
    let cut = s.portable_export_begin().unwrap();
    assert_eq!(cut.count, 1);
    assert_eq!(s.export_next(cut.token, 10).unwrap()[0].row_json, rescued);
    assert!(
        s.portable_export_runs_after(cut.token, "", 10)
            .unwrap()
            .is_empty()
    );
    s.export_end(cut.token).unwrap();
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

#[test]
fn portable_cut_keeps_every_active_linked_row_and_leaves_out_only_the_open_run() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    // X42 (amended): an earlier kept row from a redone step, the current
    // owner, an ordinary row and an orphan link are all backed up; only the
    // open run record waits for the first backup after it closes.
    let mut older: Value = serde_json::from_str(&c.rows[0].row_json).unwrap();
    older["id"] = json!("shot:earlier");
    older["completedAt"] = json!(9);
    let ordinary = json!({"id":"shot:ordinary","completedAt":3,"future":true}).to_string();
    let orphan=json!({"id":"shot:orphan","completedAt":4,"run":{"runId":"run:missing","stepId":"s","stepNo":1,"stepCount":1}}).to_string();
    s.upsert(&[
        RowIn::new(older.to_string()),
        RowIn::new(ordinary.clone()),
        RowIn::new(orphan.clone()),
    ])
    .unwrap();
    let opaque = r#"{ "id": "run:future", "updatedAt": 1, "future": [1,2] }"#;
    s.put_run(opaque).unwrap();
    let old = s.portable_export_begin().unwrap();
    assert_eq!(old.count, 4);
    assert_eq!(
        s.portable_export_runs_after(old.token, "", 250).unwrap(),
        vec![opaque]
    );
    let full = s.export_begin().unwrap();
    assert_eq!(full.count, 4);
    assert_eq!(s.export_next(full.token, 10).unwrap().len(), 4);
    s.export_end(full.token).unwrap();
    let close = close_after(&mut s, &c);
    assert!(matches!(apply(&mut s, "tab", 2, &close), Applied::Done(_)));
    assert_eq!(
        s.portable_export_runs_after(old.token, "", 250).unwrap(),
        vec![opaque]
    );
    let rows = s.export_next(old.token, 10).unwrap();
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, [SHOT, "shot:earlier", "shot:orphan", "shot:ordinary"]);
    // The owner's bytes as they were at the cut, run link included.
    assert_eq!(rows[0].row_json, c.rows[0].row_json);
    assert_eq!(rows[1].row_json, older.to_string());
    assert_eq!(rows[2].row_json, orphan);
    assert_eq!(rows[3].row_json, ordinary);
    s.export_rewind(old.token).unwrap();
    assert_eq!(s.export_next(old.token, 10).unwrap(), rows);
    let new = s.portable_export_begin().unwrap();
    assert_eq!(new.count, 4);
    let new_runs = s.portable_export_runs_after(new.token, "", 1).unwrap();
    assert_eq!(new_runs, vec![closed_record()]);
    assert_eq!(
        s.portable_export_runs_after(new.token, RUN, 1).unwrap(),
        vec![opaque]
    );
    let rows = s.export_next(new.token, 10).unwrap();
    assert!(rows.iter().any(|row| row.id == SHOT));
    assert!(rows.iter().any(|row| row.id == "shot:earlier"));
    assert_eq!(
        rows.iter()
            .find(|row| row.id == "shot:orphan")
            .unwrap()
            .row_json,
        orphan
    );
    s.export_end(old.token).unwrap();
    s.export_end(new.token).unwrap();
    assert!(s.portable_export_runs_after(new.token, "", 1).is_err());
}

/// One portable backup, as the shells write it: the shot rows and the raw
/// run records from the same cut.
struct Backup {
    rows: Vec<de1_history::store::RowOut>,
    runs: Vec<String>,
}

fn portable_backup(s: &mut Store) -> Backup {
    let cut = s.portable_export_begin().unwrap();
    let rows = s.export_next(cut.token, 100).unwrap();
    let runs = s.portable_export_runs_after(cut.token, "", 100).unwrap();
    assert_eq!(u32::try_from(rows.len()).unwrap(), cut.count);
    s.export_end(cut.token).unwrap();
    Backup { rows, runs }
}

fn live_rows(s: &mut Store) -> Vec<de1_history::store::RowOut> {
    let walk = s.export_begin().unwrap();
    let rows = s.export_next(walk.token, 100).unwrap();
    s.export_end(walk.token).unwrap();
    rows
}

/// A Merge restore as both shells run it: the core's plan decides which
/// rows are added (rows merge by id), then the run records merge.
fn merge_restore(s: &mut Store, b: &Backup) -> de1_domain::backup_plan::RestorePlan {
    use de1_domain::backup_plan::{
        BackupManifest, LocalShot, LocalState, ManifestHeader, ManifestShot, RestoreMode,
        RestoreOpts, Verdict, plan_restore,
    };
    let manifest = BackupManifest {
        header: Some(ManifestHeader {
            shot_count: Some(u32::try_from(b.rows.len()).unwrap()),
            run_count: Some(u32::try_from(b.runs.len()).unwrap()),
            ..ManifestHeader::default()
        }),
        shots: b
            .rows
            .iter()
            .map(|r| ManifestShot {
                id: r.id.clone(),
                bean_id: None,
                bean_name: None,
                has_samples: false,
                completed_at: 0,
                pinned: false,
            })
            .collect(),
        runs: b
            .runs
            .iter()
            .map(|r| {
                serde_json::from_str::<Value>(r).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .into()
            })
            .collect(),
        ..BackupManifest::default()
    };
    let local = LocalState {
        shots: live_rows(s)
            .into_iter()
            .map(|r| LocalShot {
                id: r.id,
                has_samples: false,
                pinned: false,
                deleted: false,
            })
            .collect(),
        runs: Some(vec![]),
        ..LocalState::default()
    };
    let plan = plan_restore(
        &manifest,
        &local,
        RestoreMode::Merge,
        RestoreOpts::default(),
    );
    assert_eq!(plan.verdict, Verdict::Ok, "{:?}", plan.refusals);
    let add: Vec<RowIn> = b
        .rows
        .iter()
        .filter(|r| plan.shots.add.contains(&r.id))
        .map(|r| RowIn::new(r.row_json.clone()))
        .collect();
    if !add.is_empty() {
        s.restore_batch(&add, None).unwrap();
    }
    if !b.runs.is_empty() {
        s.merge_runs(&b.runs).unwrap();
    }
    plan
}

#[test]
fn mid_run_backup_restores_unchanged_here_and_dedupes_when_the_run_closes() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let ordinary = json!({"id":"shot:ordinary","completedAt":3}).to_string();
    s.upsert(&[RowIn::new(ordinary.clone())]).unwrap();
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));

    // X42 (amended): a backup taken mid-run holds the linked shot, with its
    // link, and not the open run record.
    let mid = portable_backup(&mut s);
    let ids: Vec<&str> = mid.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, [SHOT, "shot:ordinary"]);
    assert_eq!(mid.rows[0].row_json, c.rows[0].row_json);
    assert!(mid.runs.is_empty());

    // Restoring it on the same device changes nothing: every row is kept by
    // id, nothing is written, and the open run stays open.
    let seq = s.write_seq();
    let rows = live_rows(&mut s);
    let plan = merge_restore(&mut s, &mid);
    assert!(plan.shots.add.is_empty());
    assert_eq!(plan.shots.keep, 2);
    assert_eq!(s.write_seq(), seq);
    assert_eq!(live_rows(&mut s), rows);
    assert!(s.get_run(RUN).unwrap().is_none());
    assert_eq!(
        s.recipe_capture_checkpoint().unwrap(),
        Some(c.checkpoint.clone())
    );

    // Another device takes the mid-run backup: the shot arrives as ordinary
    // history, its link to a run the file doesn't hold kept, never stripped.
    let mut other = create(&file(&d, "other.db"));
    let plan = merge_restore(&mut other, &mid);
    assert_eq!(plan.shots.add.len(), 2);
    assert_eq!(
        other.get(&[SHOT.into()]).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    assert!(other.get_run(RUN).unwrap().is_none());
    assert!(other.recipe_capture_checkpoint().unwrap().is_none());

    // The run closes; a later backup brings the closed record. Restoring it
    // there adds the run and no second copy of any shot.
    let close = close_after(&mut s, &c);
    assert!(matches!(apply(&mut s, "tab", 2, &close), Applied::Done(_)));
    let later = portable_backup(&mut s);
    assert_eq!(later.runs, vec![closed_record()]);
    let plan = merge_restore(&mut other, &later);
    assert!(plan.shots.add.is_empty());
    assert_eq!(plan.shots.keep, 2);
    let there = live_rows(&mut other);
    assert_eq!(there.len(), 2);
    assert_eq!(there, live_rows(&mut s));
    assert_eq!(other.get_run(RUN).unwrap(), close.closed_run_json);
    assert!(other.recipe_capture_checkpoint().unwrap().is_none());
    // And the later backup restores on the first device unchanged too.
    let seq = s.write_seq();
    let plan = merge_restore(&mut s, &later);
    assert!(plan.shots.add.is_empty());
    assert_eq!(s.write_seq(), seq);
}

#[test]
fn portable_cut_preserves_exact_old_links_and_run_version_during_detach() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, close_now());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    let before = s.portable_export_begin().unwrap();
    let ordinary_walk = s.export_begin().unwrap();
    assert_eq!(
        s.export_next(before.token, 1).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    s.detach_from_run(SHOT, 100).unwrap();
    let after = s.portable_export_begin().unwrap();
    let detached = s.get(&[SHOT.into()]).unwrap()[0].row_json.clone();
    let updated = s.get_run(RUN).unwrap().unwrap();
    assert_eq!(
        s.portable_export_runs_after(before.token, "", 10).unwrap(),
        vec![closed_record()]
    );
    s.export_rewind(before.token).unwrap();
    assert_eq!(
        s.export_next(before.token, 1).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    assert_eq!(
        s.export_next(ordinary_walk.token, 1).unwrap()[0].row_json,
        detached
    );
    assert_eq!(
        s.portable_export_runs_after(after.token, "", 10).unwrap(),
        vec![updated]
    );
    // The run's other step keeps it in History, in the new walk only.
    let rows = s.export_next(after.token, 2).unwrap();
    assert!(rows[0].row_json.contains("\"runOnly\":true"));
    assert_eq!(rows[1].row_json, detached);
    s.export_end(before.token).unwrap();
    s.export_end(after.token).unwrap();
    s.export_end(ordinary_walk.token).unwrap();
}

#[test]
fn portable_cut_does_not_rewrite_an_ordinary_row_that_later_acquires_a_link() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let ordinary = json!({"id":SHOT,"completedAt":3,"future":{"opaque":1}}).to_string();
    s.upsert(&[RowIn::new(ordinary.clone())]).unwrap();
    let cut = s.portable_export_begin().unwrap();
    s.merge_runs(&[closed_record()]).unwrap();
    // A restore may add a link after the cut. The previous exact row bytes
    // are retained by the walk, so it never exports a post-cut orphan.
    s.upsert(&[capture_row()]).unwrap();
    assert!(
        s.portable_export_runs_after(cut.token, "", 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(s.export_next(cut.token, 10).unwrap()[0].row_json, ordinary);
    s.export_end(cut.token).unwrap();
    let next = s.portable_export_begin().unwrap();
    assert_eq!(
        s.portable_export_runs_after(next.token, "", 10).unwrap(),
        vec![closed_record()]
    );
    assert_eq!(
        s.export_next(next.token, 10).unwrap()[0].row_json,
        capture_row().row_json
    );
    s.export_end(next.token).unwrap();
}

#[test]
fn overlapping_portable_cuts_keep_first_snapshots_during_repeated_upserts() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let row = |note: &str| json!({"id":SHOT,"completedAt":3,"notes":note}).to_string();
    let original = row("Original");
    let revised = row("First revision");
    s.upsert(&[RowIn::new(original.clone())]).unwrap();
    let first = s.portable_export_begin().unwrap();
    s.upsert(&[RowIn::new(revised.clone())]).unwrap();
    let second = s.portable_export_begin().unwrap();
    let legacy = s.export_begin().unwrap();

    // Ordinary UPSERT edits continue to work even when one or both cuts
    // already have saved bytes for the row. Neither snapshot is replaced.
    for note in ["Second revision", "Third revision"] {
        let current = row(note);
        s.upsert(&[RowIn::new(current.clone())]).unwrap();
        assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, current);
        for (cut, snapshot) in [(first, &original), (second, &revised)] {
            s.export_rewind(cut.token).unwrap();
            assert_eq!(&s.export_next(cut.token, 10).unwrap()[0].row_json, snapshot);
        }
        s.export_rewind(legacy.token).unwrap();
        assert_eq!(
            s.export_next(legacy.token, 10).unwrap()[0].row_json,
            current
        );
    }
    s.export_end(first.token).unwrap();
    let final_row = row("Final revision");
    s.upsert(&[RowIn::new(final_row.clone())]).unwrap();
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, final_row);
    s.export_rewind(second.token).unwrap();
    assert_eq!(
        s.export_next(second.token, 10).unwrap()[0].row_json,
        revised
    );
    s.export_end(second.token).unwrap();
    s.export_end(legacy.token).unwrap();
}

#[test]
fn portable_cut_keeps_active_and_orphan_links_verbatim() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    // X42 (amended): a row linked to the open run, even through repeated
    // JSON keys, and an orphan link are backed up byte for byte.
    let active_link =
        r#"{"id":"shot:raw","completedAt":1,"run":null,"run":{"runId":"run:example"}}"#;
    let orphan_link = r#"{"id":"shot:orphan","completedAt":2,"run":{"runId":"run:missing"}}"#;
    s.upsert(&[RowIn::new(active_link), RowIn::new(orphan_link)])
        .unwrap();
    let cut = s.portable_export_begin().unwrap();
    assert_eq!(cut.count, 3);
    let rows = s.export_next(cut.token, 10).unwrap();
    assert!(rows.iter().any(|row| row.row_json == active_link));
    assert!(rows.iter().any(|row| row.row_json == orphan_link));
    assert!(rows.iter().any(|row| row.row_json == c.rows[0].row_json));
    assert!(
        s.portable_export_runs_after(cut.token, "", 10)
            .unwrap()
            .is_empty()
    );
    s.export_end(cut.token).unwrap();
    let full = s.export_begin().unwrap();
    assert_eq!(full.count, 3);
    s.export_end(full.token).unwrap();
}

#[test]
fn local_authority_snapshot_does_not_filter_out_active_capture_or_checkpoint() {
    let d = dir();
    let path = file(&d, "test.db");
    let snap = file(&d, "snapshot.db");
    let mut s = create(&path);
    let c = bind(&mut s, active());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    let cut = s.portable_export_begin().unwrap();
    assert_eq!(cut.count, 1);
    s.copy_to(&snap, None, common::journal()).unwrap();
    s.export_end(cut.token).unwrap();
    let mut snapshot = reopen(&snap);
    assert_eq!(
        snapshot.get(&[SHOT.into()]).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    assert_eq!(
        snapshot.recipe_capture_checkpoint().unwrap(),
        Some(c.checkpoint.clone())
    );
    assert!(snapshot.recipe_capture_committed(&c).unwrap());
}

#[test]
fn portable_cut_cleanup_failure_leaves_walk_open_and_retryable() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let c = bind(&mut s, close_now());
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    let cut = s.portable_export_begin().unwrap();
    s.detach_from_run(SHOT, 100).unwrap();
    // Inject failure midway through the TEMP cleanup, after deleting the
    // membership and saved row bytes. The transaction must roll back.
    s.raw().execute_batch("CREATE TEMP TRIGGER test_cleanup_fault BEFORE DELETE ON portable_run BEGIN SELECT RAISE(ABORT, 'cleanup fault'); END;").unwrap();
    assert!(s.export_end(cut.token).is_err());
    assert_eq!(
        s.portable_export_runs_after(cut.token, "", 10).unwrap(),
        vec![closed_record()]
    );
    s.export_rewind(cut.token).unwrap();
    assert_eq!(
        s.export_next(cut.token, 10).unwrap()[0].row_json,
        c.rows[0].row_json
    );
    s.raw()
        .execute_batch("DROP TRIGGER temp.test_cleanup_fault")
        .unwrap();
    s.export_end(cut.token).unwrap();
    assert!(s.export_rewind(cut.token).is_err());
    assert!(s.portable_export_runs_after(cut.token, "", 10).is_err());
}

/// Every table's rows and every `meta` value of a file, but for the rows of
/// `shot` and what is derived from them: what the row upgrade must bring over.
fn beside_the_rows(s: &Store) -> std::collections::BTreeMap<String, Vec<String>> {
    let conn = s.raw();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'shot_fts%' AND name NOT IN ('shot', 'shot_tag', 'shot_heavy') ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables
        .into_iter()
        .map(|t| {
            let mut st = conn
                .prepare(&format!("SELECT * FROM {t} ORDER BY 1"))
                .unwrap();
            let n = st.column_count();
            let rows = st
                .query_map([], |r| {
                    (0..n)
                        .map(|i| {
                            r.get::<_, rusqlite::types::Value>(i)
                                .map(|v| format!("{v:?}"))
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .map(|v| v.join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            (t, rows)
        })
        .collect()
}

/// #1333: the row upgrade's copy is a finished truth file of the next
/// generation, and goes on with the recipe the source had open.
fn upgraded(s: &Store, dest: &std::path::Path, generation: u32) -> Store {
    s.upgrade_copy_to(dest, None, common::journal(), generation)
        .unwrap();
    let mut copy = reopen(dest);
    copy.set_migration_done(9).unwrap();
    assert_eq!(copy.info().generation, generation);
    copy
}

fn finish_migration(s: &Store) {
    s.raw()
        .execute(
            "INSERT INTO meta (key, value) VALUES ('migration', '{\"state\":\"done\"}')",
            [],
        )
        .unwrap();
}

#[test]
fn the_row_upgrade_brings_over_everything_beside_the_rows() {
    let d = dir();
    let mut s = create(&file(&d, "history.db"));
    finish_migration(&s);
    let c = bind(&mut s, active());
    assert_eq!(c.checkpoint.stamp.authority.generation, 1);
    assert!(matches!(apply(&mut s, "tab", 1, &c), Applied::Done(_)));
    // Something in every table and every kind of `meta` value.
    s.raw()
        .execute_batch(
            "INSERT INTO run (id, started_at, status, updated_at, row_json) VALUES ('run:old', 1, 'complete', 2, '{}');
             INSERT INTO live_bean (bean_id, coffee_key) VALUES ('bean:example', 'k');
             INSERT INTO live_bean_tag (tag, tag_folded, bean_id) VALUES ('T', 't', 'bean:example');
             INSERT INTO live_method (method, label_folded) VALUES ('v60', 'v60');
             INSERT INTO migration_source (id) VALUES ('shot:old');
             INSERT INTO meta (key, value) VALUES ('late_baseline', '{}'), ('p3_migration', '{}'), ('late_ids', '[]'), ('recipe_capture_ground', '{}'), ('recipe_capture_detach:shot:x', '{}');",
        )
        .unwrap();
    // The bags' weights and receipts (X70), once the schema has them.
    for (table, row) in [
        ("bag_weight", "('bean:example', 82, 250)"),
        ("shot_debit", "('shot:gone', 'bean:example', 18, 1)"),
    ] {
        if beside_the_rows(&s).contains_key(table) {
            s.raw()
                .execute(&format!("INSERT INTO {table} VALUES {row}"), [])
                .unwrap();
        }
    }
    let before = beside_the_rows(&s);
    for (table, rows) in &before {
        assert!(
            !rows.is_empty(),
            "{table} needs a row here, and a thought about the row upgrade"
        );
    }
    let copy = upgraded(&s, &file(&d, "history-2.db"), 2);
    let mut after = beside_the_rows(&copy);
    let mut want = before;
    // The file's own: which one it is, how it was made, its session.
    let own = |row: &String| {
        [
            "generation",
            "migration",
            "row_shape",
            "open",
            "quick_check_ms",
            "recipe_capture_generation",
        ]
        .iter()
        .any(|k| row.starts_with(&format!("Text(\"{k}\")|")))
    };
    for side in [&mut after, &mut want] {
        side.get_mut("meta").unwrap().retain(|r| !own(r));
    }
    assert_eq!(after, want);
}

#[test]
fn a_recipe_in_progress_goes_on_after_the_row_upgrade() {
    let d = dir();
    let mut s = create(&file(&d, "history.db"));
    finish_migration(&s);
    let c = bind(&mut s, active());
    assert_eq!(c.checkpoint.stamp.authority.generation, 1);
    assert_eq!(s.write_recipe_entry(&c).unwrap(), RecipeEntryWrite::Written);
    // Twice: a later upgrade carries it on as well.
    let one = upgraded(&s, &file(&d, "history-2.db"), 2);
    one.raw()
        .execute("DELETE FROM meta WHERE key = 'row_shape'", [])
        .unwrap();
    let two = upgraded(&one, &file(&d, "history-3.db"), 3);
    for mut copy in [one, two] {
        assert_eq!(
            copy.prepare_recipe_capture_authority().unwrap(),
            c.checkpoint.stamp.authority
        );
        assert_eq!(
            copy.recipe_capture_checkpoint().unwrap(),
            Some(c.checkpoint.clone())
        );
        // An entry delivered again after a kill is known, and the next one lands.
        assert_eq!(
            copy.write_recipe_entry(&c).unwrap(),
            RecipeEntryWrite::AlreadyWritten
        );
        let close = close_after(&mut copy, &c);
        assert_eq!(
            copy.write_recipe_entry(&close).unwrap(),
            RecipeEntryWrite::Written
        );
        assert!(copy.get_run(RUN).unwrap().is_some());
    }
}

#[test]
fn the_row_upgrade_makes_no_other_authority_valid_and_an_older_version_can_make_its_own() {
    let d = dir();
    let mut s = create(&file(&d, "history.db"));
    finish_migration(&s);
    let c = bind(&mut s, active());
    assert_eq!(c.checkpoint.stamp.authority.generation, 1);
    assert_eq!(s.write_recipe_entry(&c).unwrap(), RecipeEntryWrite::Written);
    // One this file couldn't use is no use in the copy either.
    let stale = s
        .meta_value("recipe_capture_authority")
        .unwrap()
        .unwrap()
        .replace("\"generation\":1", "\"generation\":7");
    let set = |s: &Store, raw: &str| {
        s.raw()
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'recipe_capture_authority'",
                [raw],
            )
            .unwrap();
    };
    set(&s, &stale);
    let mut copy = upgraded(&s, &file(&d, "history-2.db"), 2);
    assert_eq!(copy.recipe_capture_checkpoint().unwrap(), None);
    assert_ne!(
        copy.prepare_recipe_capture_authority().unwrap().epoch,
        c.checkpoint.stamp.authority.epoch
    );

    set(&s, &stale.replace("\"generation\":7", "\"generation\":1"));
    let mut copy = upgraded(&s, &file(&d, "history-4.db"), 4);
    // An older version knows only the file's own generation: it makes its own
    // authority, which this version then keeps.
    set(
        &copy,
        &stale.replace("\"generation\":7", "\"generation\":4"),
    );
    assert_eq!(
        copy.prepare_recipe_capture_authority().unwrap().generation,
        4
    );
    // A recovery is another history: nothing is carried into it.
    set(
        &copy,
        &stale.replace("\"generation\":7", "\"generation\":1"),
    );
    assert!(copy.recipe_capture_checkpoint().unwrap().is_some());
    copy.set_recovery(
        5,
        &de1_history::store::Recovery {
            migration_source: vec![],
            late_baseline: "{}".into(),
        },
    )
    .unwrap();
    assert_eq!(copy.recipe_capture_checkpoint().unwrap(), None);
    assert_eq!(copy.meta_value("recipe_capture_generation").unwrap(), None);
}
