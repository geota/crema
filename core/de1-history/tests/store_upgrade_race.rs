//! A newer build upgrading the file between this build's first read of
//! `meta` and its upgrade's write lock (#941 F1): this build must open it
//! read-only, as if it had read the newer `min_writer_v` first, and write
//! nothing. Its own test binary, because the switch is process-wide.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use common::{dir, file};
use de1_history::HistoryQuery;
use de1_history::schema::SCHEMA_V;
use de1_history::store::faults::RACE_UPGRADE_FOR_TEST;
use de1_history::store::{JournalMode, OpenOptions, Role, Store, StoreError};

#[test]
fn a_file_a_newer_build_upgraded_under_the_lock_opens_read_only_and_unchanged() {
    let d = dir();
    let path = file(&d, "history.db");
    fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1/v1-web.db"),
        &path,
    )
    .expect("copies");
    let mut opts = OpenOptions::new(Role::Authority);
    opts.journal = JournalMode::Truncate;
    let bytes = fs::read(&path).unwrap();

    RACE_UPGRADE_FOR_TEST.store(true, Ordering::Relaxed);
    let opened = Store::open(&path, opts.clone());
    RACE_UPGRADE_FOR_TEST.store(false, Ordering::Relaxed);
    let mut store = opened.expect("opens read-only");
    assert!(!store.health().writable, "a newer build's file");
    assert_eq!(store.info().min_writer_v, SCHEMA_V + 1);
    assert!(store.count(&HistoryQuery::default()).expect("reads") > 0);
    assert!(matches!(
        store.put_run(r#"{"id":"run:1"}"#),
        Err(StoreError::ReadOnlyTooNew { .. })
    ));
    store.close().expect("closes");
    assert!(fs::read(&path).unwrap() == bytes, "the file changed");

    // Without the race, the same file upgrades as usual.
    let store = Store::open(&path, opts).expect("opens");
    assert!(store.health().writable);
    assert_eq!(store.info().schema_v, SCHEMA_V);
    store.close().expect("closes");
}
