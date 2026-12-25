//! The row upgrade's store calls (Android, #1262): the copy of a finished
//! truth file marked `upgrading`, the batch that writes rows in the core's
//! shape and drops their `shot_heavy`, and `done` with `row_shape = core`.
//! A fault at each point leaves a file no build reads as the truth, and the
//! source untouched.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{dir, file, int, row, rows_in, stored_rows};
use de1_history::store::{
    FlipInit, FtsCheck, Heavy, OpenOptions, ROW_SHAPE_CORE, Role, RowIn, Store, StoreError,
    UPGRADING,
};
use serde_json::json;

/// A finished truth file with `n` rows, each with heavy parts, as the flip leaves it.
fn finished_truth(path: &std::path::Path, n: usize) -> Store {
    let d = path.parent().expect("dir");
    let index_path = d.join("history-index.db");
    let mut index =
        Store::open(&index_path, OpenOptions::new(Role::Index).create(0)).expect("opens");
    let rows: Vec<String> = (0..n)
        .map(|i| {
            row(
                &format!("r{i:03}"),
                i64::try_from(i).expect("small"),
                json!({}),
            )
        })
        .collect();
    index.upsert(&rows_in(&rows)).expect("writes");
    let init = FlipInit {
        generation: 0,
        source_seq: 1,
        source_count: n as u64,
        migration_source: (0..n).map(|i| format!("r{i:03}")).collect(),
        late_baseline: "{}".into(),
        p3_migration: None,
    };
    index
        .flip_copy_to(path, None, common::journal(), &init)
        .expect("copies");
    drop(index);
    let mut truth = common::reopen(path);
    let heavy: Vec<RowIn> = (0..n)
        .map(|i| RowIn {
            row_json: row(
                &format!("r{i:03}"),
                i64::try_from(i).expect("small"),
                json!({}),
            ),
            heavy: Some(Heavy {
                profile_json: Some(r#"{"title":"Turbo"}"#.into()),
                brew_series_json: None,
            }),
            pulled: false,
        })
        .collect();
    truth.upsert(&heavy).expect("heavy parts");
    truth.set_migration_done(1).expect("done");
    truth
}

/// `id`'s row in the core's shape: its samples and profile in the row.
fn core_row(id: &str, at: i64) -> String {
    json!({
        "formatVersion": 3,
        "id": id,
        "completedAt": at,
        "profileName": "Turbo",
        "profile": { "title": "Turbo" },
        "metadata": { "dose": 18.0, "yieldOut": 36.0, "rating": 3 },
        "record": { "duration": 30000, "samples": [{ "t": 0, "pressure": 1.0 }] },
        "tags": []
    })
    .to_string()
}

fn heavy_rows(store: &Store) -> i64 {
    int(store, "SELECT count(*) FROM shot_heavy")
}

#[test]
fn the_copy_is_upgrading_at_its_generation_and_the_source_stays() {
    let d = dir();
    let src_path = file(&d, "history.db");
    let src = finished_truth(&src_path, 3);
    let before = stored_rows(&src);
    let dest = file(&d, "history-1.db");
    src.upgrade_copy_to(&dest, None, common::journal(), 1)
        .expect("copies");

    let copy = common::reopen(&dest);
    assert_eq!(
        copy.migration_state().expect("reads").as_deref(),
        Some(UPGRADING)
    );
    assert_eq!(copy.info().generation, 1);
    assert_eq!(copy.meta_value("row_shape").expect("reads"), None);
    assert_eq!(stored_rows(&copy), before);
    assert_eq!(heavy_rows(&copy), 3);
    // The source is as it was: still done, generation 0, its rows and heavy parts.
    assert_eq!(
        src.migration_state().expect("reads").as_deref(),
        Some("done")
    );
    assert_eq!(src.info().generation, 0);
    assert_eq!(stored_rows(&src), before);
    assert_eq!(heavy_rows(&src), 3);
}

#[test]
fn only_a_finished_truth_is_copied_and_only_an_upgrading_copy_takes_rows() {
    let d = dir();
    let index_path = file(&d, "history-index.db");
    let index = Store::open(&index_path, OpenOptions::new(Role::Index).create(0)).expect("opens");
    assert!(matches!(
        index.upgrade_copy_to(&file(&d, "a.db"), None, common::journal(), 1),
        Err(StoreError::Refused(_))
    ));
    drop(index);
    let truth_path = file(&d, "history.db");
    let mut truth = finished_truth(&truth_path, 1);
    // The truth itself never takes the upgrade's batch.
    assert!(matches!(
        truth.upgrade_rows(&[core_row("r000", 0)]),
        Err(StoreError::Refused(_))
    ));
    // Nor does a copy that isn't the upgrade's (`create` has no migration record).
    let mut plain = common::create(&file(&d, "plain.db"));
    assert!(matches!(
        plain.upgrade_rows(&[core_row("r000", 0)]),
        Err(StoreError::Refused(_))
    ));
}

#[test]
fn a_batch_writes_core_rows_drops_their_heavy_parts_and_names_the_ids_it_lacks() {
    let d = dir();
    let src = finished_truth(&file(&d, "history.db"), 3);
    let dest = file(&d, "history-1.db");
    src.upgrade_copy_to(&dest, None, common::journal(), 1)
        .expect("copies");
    let mut copy = common::reopen(&dest);
    let seq = copy.write_seq();

    let missing = copy
        .upgrade_rows(&[
            core_row("r000", 0),
            core_row("r001", 1),
            core_row("nope", 9),
        ])
        .expect("writes");
    assert_eq!(missing, vec!["nope".to_owned()]);
    assert!(copy.write_seq() > seq);
    let rows: std::collections::HashMap<String, String> = stored_rows(&copy).into_iter().collect();
    assert_eq!(rows.len(), 3, "nothing added");
    assert_eq!(rows["r000"], core_row("r000", 0));
    assert_eq!(rows["r001"], core_row("r001", 1));
    assert!(
        !rows["r002"].contains("formatVersion"),
        "a row not in the batch stays"
    );
    assert_eq!(heavy_rows(&copy), 1, "only r002 keeps its heavy parts");
    assert!(copy.derived_mismatches().expect("checks").is_empty());
    assert_eq!(copy.fts_integrity_check().expect("checks"), FtsCheck::Ok);
    assert!(copy.integrity_check().expect("checks").is_empty());
}

#[test]
fn done_from_upgrading_says_the_rows_are_core_and_a_flip_done_never_does() {
    let d = dir();
    let src = finished_truth(&file(&d, "history.db"), 1);
    assert_eq!(
        src.meta_value("row_shape").expect("reads"),
        None,
        "a flip's done has no row shape"
    );
    let dest = file(&d, "history-1.db");
    src.upgrade_copy_to(&dest, None, common::journal(), 1)
        .expect("copies");
    let mut copy = common::reopen(&dest);
    copy.upgrade_rows(&[core_row("r000", 0)]).expect("writes");
    copy.set_migration_done(5).expect("done");
    copy.set_migration_done(6).expect("done twice is a no-op");
    drop(copy);
    let copy = common::reopen(&dest);
    assert_eq!(
        copy.migration_state().expect("reads").as_deref(),
        Some("done")
    );
    assert_eq!(
        copy.meta_value("row_shape").expect("reads").as_deref(),
        Some(ROW_SHAPE_CORE)
    );
    assert_eq!(copy.info().generation, 1);
}

#[test]
fn a_fault_at_every_upgrade_point_leaves_no_truth_the_source_untouched_and_the_next_try_passes() {
    for point in [
        "upgrade.copied",
        "upgrade.mark.commit",
        "upgrade.commit",
        "upgrade.row",
        "flip.done.commit",
    ] {
        let d = dir();
        let src_path = file(&d, "history.db");
        let src = finished_truth(&src_path, 2);
        let before = stored_rows(&src);
        let dest = file(&d, "history-1.db");
        let copy_fault = point.starts_with("upgrade.copied") || point.starts_with("upgrade.mark");
        if copy_fault {
            src.faults().fail_at(point, 0);
            assert!(
                src.upgrade_copy_to(&dest, None, common::journal(), 1)
                    .is_err(),
                "{point}"
            );
            src.faults().clear();
        } else {
            src.upgrade_copy_to(&dest, None, common::journal(), 1)
                .expect("copies");
            let mut copy = common::reopen(&dest);
            copy.faults().fail_at(point, 0);
            let failed = if point == "flip.done.commit" {
                copy.upgrade_rows(&[core_row("r000", 0), core_row("r001", 1)])
                    .expect("writes");
                copy.set_migration_done(1).is_err()
            } else {
                copy.upgrade_rows(&[core_row("r000", 0), core_row("r001", 1)])
                    .is_err()
            };
            assert!(failed, "{point}");
        }
        // What's left at dest is no truth of generation 1: a copy that is
        // `upgrading`, or (a fault before the mark) a finished copy that
        // still says generation 0, which no scan takes for history-1.db.
        if dest.exists() {
            let left = common::reopen(&dest);
            let done = left.migration_state().expect("reads").as_deref() == Some("done");
            assert!(
                !done || left.info().generation == 0,
                "{point}: a truth of generation 1 was left"
            );
            assert_eq!(
                left.meta_value("row_shape").expect("reads"),
                None,
                "{point}"
            );
        }
        assert_eq!(stored_rows(&src), before, "{point}: the source moved");
        assert_eq!(
            src.migration_state().expect("reads").as_deref(),
            Some("done")
        );
        // The next try overwrites what was left, in place, and passes.
        src.upgrade_copy_to(&dest, None, common::journal(), 1)
            .expect("the next try copies");
        let mut copy = common::reopen(&dest);
        copy.upgrade_rows(&[core_row("r000", 0), core_row("r001", 1)])
            .expect("writes");
        copy.set_migration_done(2).expect("done");
        assert_eq!(
            copy.meta_value("row_shape").expect("reads").as_deref(),
            Some(ROW_SHAPE_CORE),
            "{point}"
        );
        assert_eq!(heavy_rows(&copy), 0, "{point}");
    }
}
