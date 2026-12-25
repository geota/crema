//! The store's upgrades (recipes-unified §4.2) on files a v1 build wrote,
//! one per shell. Nothing stored is lost or rewritten. Schema 3 raises
//! both reader and writer floors for the X42 portable export cut.
//!
//! `fixtures/v1/*.db` were written by the v1 store (origin/main at 0b42f281)
//! from the first 60 rows of each shell's cross-shell fixture, with 20 heavy
//! rows, the live library, three deleted rows and the derive and search work
//! finished: `v1-web.db` (authority, truncate journal, web row shape),
//! `v1-web-index.db` (index, truncate journal) and `v1-android.db` (authority,
//! WAL, Android row shape). The web shell opens its files as WAL in
//! exclusive locking mode, and Android keeps an index in WAL too, so the web
//! files also run converted to WAL: `ExclusiveWal` for web, `Wal` for the
//! index as Android opens it.

// Reads the fixture files with `std::fs`: native only. The upgrade's SQL is
// the same on wasm32, where `store_open`'s new-file test runs it.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{dir, file, int, raw_conn, stored_rows};
use de1_history::schema::{MIN_READER_V, MIN_WRITER_V, SCHEMA_V};
use de1_history::store::{JournalMode, OpenOptions, Role, Store, StoreError};
use de1_history::{Chip, HistoryQuery};

struct Fixture {
    name: &'static str,
    role: Role,
    journal: JournalMode,
    /// Convert the copy to WAL before the first open.
    to_wal: bool,
}

const FIXTURES: [Fixture; 6] = [
    Fixture {
        name: "v1-web.db",
        role: Role::Authority,
        journal: JournalMode::Truncate,
        to_wal: false,
    },
    Fixture {
        name: "v1-web-index.db",
        role: Role::Index,
        journal: JournalMode::Truncate,
        to_wal: false,
    },
    Fixture {
        name: "v1-android.db",
        role: Role::Authority,
        journal: JournalMode::Wal,
        to_wal: false,
    },
    Fixture {
        name: "v1-web.db",
        role: Role::Authority,
        journal: JournalMode::ExclusiveWal,
        to_wal: true,
    },
    Fixture {
        name: "v1-web-index.db",
        role: Role::Index,
        journal: JournalMode::ExclusiveWal,
        to_wal: true,
    },
    Fixture {
        name: "v1-web-index.db",
        role: Role::Index,
        journal: JournalMode::Wal,
        to_wal: true,
    },
];

/// A copy of fixture `name` in a temp dir.
fn copy(d: &common::TestDir, name: &str) -> PathBuf {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/v1")
        .join(name);
    let to = file(d, "history.db");
    fs::copy(src, &to).expect("copies");
    to
}

/// A copy of fixture `f`, in the journal mode it opens with.
fn copy_fixture(d: &common::TestDir, f: &Fixture) -> PathBuf {
    let path = copy(d, f.name);
    if f.to_wal {
        let c = rusqlite::Connection::open(&path).expect("opens");
        let mode: String = c
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .expect("converts");
        assert_eq!(mode, "wal");
    }
    path
}

fn open(path: &Path, f: &Fixture) -> Result<Store, StoreError> {
    let mut opts = OpenOptions::new(f.role);
    opts.journal = f.journal;
    Store::open(path, opts)
}

/// Everything the upgrade must keep, read behind the store's back.
#[derive(Debug, PartialEq)]
struct Kept {
    rows: Vec<(String, String)>,
    state: Vec<(String, i64, i64, i64)>,
    heavy: Vec<(i64, Option<String>, Option<String>)>,
    tags: Vec<(String, i64)>,
    live: Vec<String>,
    meta: Vec<(String, String)>,
}

fn kept(path: &Path) -> Kept {
    let c = raw_conn(path);
    let all = |sql: &str| -> Vec<String> {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    Kept {
        rows: c
            .prepare("SELECT id, row_json FROM shot ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap(),
        state: c
            .prepare("SELECT id, rid, created_seq, hold_delete FROM shot ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap(),
        heavy: c
            .prepare("SELECT rid, profile_json, brew_series_json FROM shot_heavy ORDER BY rid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap(),
        tags: c
            .prepare("SELECT tag, rid FROM shot_tag ORDER BY tag, rid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap(),
        live: [
            all("SELECT bean_id || '|' || IFNULL(coffee_key, '') || '|' || IFNULL(name, '') FROM live_bean ORDER BY bean_id"),
            all("SELECT tag || '|' || bean_id FROM live_bean_tag ORDER BY tag, bean_id"),
            all("SELECT method || '|' || label_folded FROM live_method ORDER BY method"),
            all("SELECT id FROM migration_source ORDER BY id"),
        ]
        .concat(),
        // Every meta row but the ones an open or the upgrade moves.
        meta: c
            .prepare(
                "SELECT key, value FROM meta WHERE key NOT IN \
                 ('schema_v', 'min_reader_v', 'min_writer_v', 'open', 'quick_check_ms', 'derive_v', 'write_seq') ORDER BY key",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap(),
    }
}

fn schema_sql(path: &Path) -> Vec<String> {
    let c = raw_conn(path);
    c.prepare("SELECT IFNULL(sql, name) FROM sqlite_schema ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_v1_file_from_each_shell_upgrades_and_keeps_everything_stored() {
    for f in &FIXTURES {
        let d = dir();
        let path = copy_fixture(&d, f);
        let before = kept(&path);
        assert!(!before.rows.is_empty(), "{}", f.name);
        assert_eq!(
            int_raw(&path, "SELECT value FROM meta WHERE key = 'schema_v'"),
            1
        );

        let mut store = open(&path, f).expect("opens");
        assert!(
            store.health().quick_checked,
            "{}: a pending upgrade checks the file first",
            f.name
        );
        let info = store.info().clone();
        assert_eq!(
            (info.schema_v, info.min_reader_v, info.min_writer_v),
            (SCHEMA_V, MIN_READER_V, MIN_WRITER_V),
            "{} {:?}",
            f.name,
            f.journal
        );
        assert!(store.health().writable);
        assert!(
            store.health().derive_pending,
            "the new columns wait for the rewrite"
        );
        assert_eq!(int(&store, "SELECT count(*) FROM run"), 0);
        // The new columns start at their default: nothing was rewritten.
        assert_eq!(
            int(
                &store,
                "SELECT count(*) FROM shot WHERE in_recipe <> 0 OR run_only <> 0"
            ),
            0
        );
        assert_eq!(
            int(&store, "SELECT count(*) FROM shot WHERE derive_v <> 1"),
            0
        );
        // Lists answer straight away, on the old columns.
        let all = store.count(&HistoryQuery::default()).expect("counts");
        while store.maintain_all(100).expect("maintains") > 0 {}
        assert!(!store.health().derive_pending);
        assert_eq!(store.count(&HistoryQuery::default()).expect("counts"), all);
        store.close().expect("closes");

        let after = kept(&path);
        assert_eq!(
            after, before,
            "{}: a stored row, hold, tag or heavy changed",
            f.name
        );
        // The rewrite derived the Recipes chip from what each row already had.
        let mut store = open(&path, f).expect("reopens");
        assert!(
            !store.health().quick_checked,
            "{}: once upgraded, the check is back on its schedule",
            f.name
        );
        let with_name = stored_rows(&store)
            .iter()
            .filter(|(_, j)| {
                let v: serde_json::Value = serde_json::from_str(j).unwrap();
                v.get("deletedAt").is_none_or(serde_json::Value::is_null)
                    && v["recipeName"]
                        .as_str()
                        .is_some_and(|n| !n.trim().is_empty())
            })
            .count();
        let recipes = HistoryQuery {
            chip: Chip::Recipes,
            ..HistoryQuery::default()
        };
        assert_eq!(
            store.count(&recipes).expect("counts") as usize,
            with_name,
            "{}",
            f.name
        );
        store.close().expect("closes");
    }
}

fn int_raw(path: &Path, sql: &str) -> i64 {
    let c = raw_conn(path);
    c.query_row(sql, [], |r| {
        let v: String = r.get(0)?;
        Ok(v.parse().unwrap())
    })
    .unwrap()
}

#[test]
fn v2_to_v3_raises_both_floors_without_rewriting_a_run_or_raw_rows() {
    let d = dir();
    let f = &FIXTURES[0];
    let path = copy_fixture(&d, f);
    let c = raw_conn(&path);
    c.execute_batch(de1_history::schema::V2).unwrap();
    c.execute_batch("UPDATE meta SET value = '2' WHERE key IN ('schema_v', 'min_writer_v')")
        .unwrap();
    let run = r#"{"id":"run:example","recipeId":"recipe:example","startedAt":1,"endedAt":20,"updatedAt":20,"status":"complete","recipe":{"v":99},"parts":[],"future":{"keep":true}}"#;
    c.execute("INSERT INTO run (id, recipe_id, started_at, status, updated_at, row_json) VALUES ('run:example', 'recipe:example', 1, 'complete', 20, ?1)", [run]).unwrap();
    drop(c);
    let before = kept(&path);
    let schema = schema_sql(&path);
    assert_eq!(
        int_raw(&path, "SELECT value FROM meta WHERE key = 'min_reader_v'"),
        1
    );
    let mut db = open(&path, f).unwrap();
    assert_eq!(
        (
            db.info().schema_v,
            db.info().min_reader_v,
            db.info().min_writer_v
        ),
        (4, 3, 3)
    );
    assert_eq!(db.get_run("run:example").unwrap().as_deref(), Some(run));
    db.close().unwrap();
    assert_eq!(kept(&path), before);
    // What was there is as it was; schema 4 adds the bags' two tables.
    let c = raw_conn(&path);
    c.execute_batch("DROP TABLE bag_weight; DROP TABLE shot_debit")
        .unwrap();
    drop(c);
    assert_eq!(schema_sql(&path), schema);
}

#[test]
fn the_upgrade_runs_once() {
    for f in &FIXTURES {
        let d = dir();
        let path = copy_fixture(&d, f);
        open(&path, f).expect("opens").close().expect("closes");
        let schema = schema_sql(&path);
        let rows = kept(&path);
        let mut again = open(&path, f).expect("reopens");
        assert_eq!(again.info().schema_v, SCHEMA_V);
        while again.maintain_all(100).expect("maintains") > 0 {}
        again.close().expect("closes");
        open(&path, f).expect("reopens").close().expect("closes");
        assert_eq!(
            schema_sql(&path),
            schema,
            "{}: the schema moved again",
            f.name
        );
        assert_eq!(kept(&path), rows);
    }
}

#[test]
fn a_new_file_is_v3_through_the_same_steps() {
    let d = dir();
    let path = file(&d, "history.db");
    let store = Store::open(&path, OpenOptions::new(Role::Authority).create(0)).expect("opens");
    assert_eq!(
        (store.info().schema_v, store.info().min_writer_v),
        (SCHEMA_V, MIN_WRITER_V)
    );
    store.close().expect("closes");
    // The same tables and columns as an upgraded v1 file.
    let up = dir();
    let upgraded = copy(&up, "v1-web.db");
    open(&upgraded, &FIXTURES[0])
        .expect("opens")
        .close()
        .expect("closes");
    let shape = |p: &Path| -> Vec<String> {
        schema_sql(p)
            .into_iter()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };
    // A v1 file's shot table carries the added columns as ALTER appended
    // them; compare the column list rather than the text.
    let cols = |p: &Path| -> Vec<(String, String, i64, Option<String>)> {
        let c = raw_conn(p);
        c.prepare("SELECT name, type, \"notnull\", dflt_value FROM pragma_table_info('shot') ORDER BY cid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    assert_eq!(cols(&path), cols(&upgraded));
    let others = |p: &Path| -> Vec<String> {
        shape(p)
            .into_iter()
            .filter(|s| !s.starts_with("CREATE TABLE shot ("))
            .collect()
    };
    assert_eq!(others(&path), others(&upgraded));
}

/// An older build (`min_writer_v` above its schema) opens an upgraded file
/// read-only: it lists every row and writes nothing, not even its open
/// mark, and never re-derives the new rules away.
#[test]
fn a_build_that_may_not_write_reads_an_upgraded_file_and_leaves_it_alone() {
    let d = dir();
    let path = copy(&d, "v1-web.db");
    let mut store = open(&path, &FIXTURES[0]).expect("opens");
    while store.maintain_all(100).expect("maintains") > 0 {}
    let all = store.count(&HistoryQuery::default()).expect("counts");
    store.close().expect("closes");
    // What a v1 build sees: a file it may read but not write.
    let c = raw_conn(&path);
    c.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'min_writer_v'",
        [(SCHEMA_V + 1).to_string()],
    )
    .unwrap();
    // And rules that aren't its own, as a v1 build sees `derive_v = 2`: it
    // must not rewrite them to its own.
    c.execute("UPDATE meta SET value = '99' WHERE key = 'derive_v'", [])
        .unwrap();
    drop(c);
    let bytes = fs::read(&path).unwrap();
    let mut ro = open(&path, &FIXTURES[0]).expect("opens read-only");
    assert!(ro.health().derive_pending);
    assert!(!ro.health().writable);
    assert_eq!(ro.count(&HistoryQuery::default()).expect("reads"), all);
    assert!(matches!(
        ro.put_run(r#"{"id":"run:1"}"#),
        Err(StoreError::ReadOnlyTooNew { .. })
    ));
    assert_eq!(ro.maintain_all(10).expect("no work"), 0);
    ro.close().expect("closes");
    assert!(fs::read(&path).unwrap() == bytes, "the file changed");
}

/// A file a newer build upgraded past this one, which still lets this build
/// write, is never upgraded "down" or touched by the upgrade.
#[test]
fn a_newer_schema_this_build_may_write_is_not_upgraded() {
    let d = dir();
    let path = copy(&d, "v1-web.db");
    open(&path, &FIXTURES[0])
        .expect("opens")
        .close()
        .expect("closes");
    let c = raw_conn(&path);
    c.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'schema_v'",
        [(SCHEMA_V + 1).to_string()],
    )
    .unwrap();
    drop(c);
    let schema = schema_sql(&path);
    let store = open(&path, &FIXTURES[0]).expect("opens");
    assert_eq!(store.info().schema_v, SCHEMA_V + 1);
    assert!(store.health().writable);
    store.close().expect("closes");
    assert_eq!(schema_sql(&path), schema);
}

/// A v1 file this build may not write (`min_writer_v` above 2) isn't
/// upgraded either: a refused file stays exactly as it was.
#[test]
fn a_v1_file_this_build_may_not_write_is_left_as_it_was() {
    let d = dir();
    let path = copy(&d, "v1-web.db");
    let c = raw_conn(&path);
    c.execute("UPDATE meta SET value = '9' WHERE key = 'min_writer_v'", [])
        .unwrap();
    drop(c);
    let bytes = fs::read(&path).unwrap();
    let store = open(&path, &FIXTURES[0]).expect("opens read-only");
    assert_eq!(store.info().schema_v, 1);
    assert!(!store.health().writable);
    store.close().expect("closes");
    assert!(fs::read(&path).unwrap() == bytes, "the file changed");
}
