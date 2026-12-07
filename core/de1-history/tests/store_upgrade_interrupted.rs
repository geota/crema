//! An upgrade cut short (recipes-unified §4.2): the open fails, the v1 file is
//! left exactly as it was, and the next open upgrades it. Its own test
//! binary, because the fault switch is process-wide.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use common::{dir, file, raw_conn};
use de1_history::schema::SCHEMA_V;
use de1_history::store::faults::FAIL_UPGRADE_FOR_TEST;
use de1_history::store::{JournalMode, OpenOptions, Role, Store};

#[test]
fn an_interrupted_upgrade_leaves_the_v1_file_and_the_next_open_upgrades_it() {
    for (name, journal) in [
        ("v1-web.db", JournalMode::Truncate),
        ("v1-android.db", JournalMode::Wal),
    ] {
        let d = dir();
        let path = file(&d, "history.db");
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/v1")
                .join(name),
            &path,
        )
        .expect("copies");
        let mut opts = OpenOptions::new(Role::Authority);
        opts.journal = journal;
        let rows = |p: &PathBuf| -> Vec<(String, String)> {
            let c = raw_conn(p);
            c.prepare("SELECT id, row_json FROM shot ORDER BY id")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let schema = |p: &PathBuf| -> Vec<String> {
            let c = raw_conn(p);
            c.prepare("SELECT IFNULL(sql, name) FROM sqlite_schema ORDER BY name")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let before_rows = rows(&path);
        let before_schema = schema(&path);
        let before_bytes = fs::read(&path).unwrap();

        FAIL_UPGRADE_FOR_TEST.store(true, Ordering::Relaxed);
        let err = Store::open(&path, opts.clone());
        FAIL_UPGRADE_FOR_TEST.store(false, Ordering::Relaxed);
        assert!(err.is_err(), "{name}: the open should fail");
        if journal == JournalMode::Truncate {
            assert!(
                fs::read(&path).unwrap() == before_bytes,
                "{name}: the file changed"
            );
        }
        assert_eq!(schema(&path), before_schema, "{name}");
        assert_eq!(rows(&path), before_rows, "{name}");
        let v: String = raw_conn(&path)
            .query_row("SELECT value FROM meta WHERE key = 'schema_v'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(v, "1");

        let store = Store::open(&path, opts).expect("the next open upgrades");
        assert_eq!(store.info().schema_v, SCHEMA_V);
        store.close().expect("closes");
        assert_eq!(rows(&path), before_rows, "{name}");
    }
}
