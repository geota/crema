//! #941 F4: how long the first open of a schema-1 file takes on this build,
//! at 100,000 real-shaped rows (the bench generator's). That open runs the
//! forced `quick_check` (#939 F3) and then the schema-2 upgrade in one
//! `IMMEDIATE` transaction, whose two `ADD COLUMN`s each scan `shot`
//! (SQLite checks every row of a STRICT table). A measurement, not a gate:
//!
//! ```sh
//! cd core
//! # native
//! cargo test --release -p de1-history --test store_upgrade_time -- --ignored --nocapture
//! # wasm32 in Node, on the in-memory VFS
//! CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
//!   cargo test --release -p de1-history --target wasm32-unknown-unknown \
//!   --test store_upgrade_time -- --include-ignored --nocapture
//! ```
//!
//! `UPGRADE_ROWS` (native only) picks another size.

mod common;

#[allow(dead_code)]
#[path = "../benches/history/seed.rs"]
mod seed;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{dir, file, raw_conn, rows_in};
use de1_history::schema::{SCHEMA_V, V2};
use de1_history::store::{JournalMode, OpenOptions, Role, Store};

/// Milliseconds on a clock that runs on wasm32 too.
fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    return js_sys::Date::now();
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

/// A line of the report: stdout natively, the console on wasm32 (where
/// `println!` goes nowhere).
fn report(line: &str) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("{line}");
    #[cfg(not(target_arch = "wasm32"))]
    println!("{line}");
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = now_ms();
    let out = f();
    (out, now_ms() - t)
}

fn rows() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(n) = std::env::var("UPGRADE_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return n;
    }
    100_000
}

fn opts(journal: JournalMode) -> OpenOptions {
    let mut o = OpenOptions::new(Role::Authority);
    o.journal = journal;
    o
}

#[test]
#[ignore = "a measurement: run in release with --ignored --nocapture"]
fn the_first_open_of_a_v1_file_at_100k_rows() {
    let journals: &[JournalMode] = if cfg!(target_arch = "wasm32") {
        &[JournalMode::Truncate]
    } else {
        &[JournalMode::Truncate, JournalMode::Wal]
    };
    let n = rows();
    let generated: Vec<String> = seed::rows(n).iter().map(ToString::to_string).collect();
    for &journal in journals {
        let d = dir();
        let path = file(&d, "history.db");
        let mut store = Store::open(&path, opts(journal).create(1)).expect("creates");
        for batch in generated.chunks(500) {
            store.upsert(&rows_in(batch)).expect("writes");
        }
        store.close().expect("closes");
        // The same file as schema 1 left it: no `run` table, no columns.
        let c = raw_conn(&path);
        c.execute_batch(
            "DROP TABLE run;
             ALTER TABLE shot DROP COLUMN in_recipe;
             ALTER TABLE shot DROP COLUMN run_only;
             UPDATE meta SET value = '1' WHERE key IN ('schema_v', 'min_writer_v');
             VACUUM;",
        )
        .expect("makes a v1 file");
        let pages: i64 = c
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .expect("pages");
        let page_size: i64 = c
            .query_row("PRAGMA page_size", [], |r| r.get(0))
            .expect("page size");
        // Each part alone: the quick_check, then the upgrade's statements in
        // a transaction rolled back.
        let ((), check_ms) = timed(|| {
            let ok: String = c
                .query_row("PRAGMA quick_check", [], |r| r.get(0))
                .expect("checks");
            assert_eq!(ok, "ok");
        });
        let ((), upgrade_ms) = timed(|| {
            c.execute_batch(&format!("BEGIN IMMEDIATE; {V2} ROLLBACK;"))
                .expect("upgrades");
        });
        drop(c);
        // The real first open: the check, the upgrade and the open mark.
        let (store, open_ms) = timed(|| Store::open(&path, opts(journal)).expect("opens"));
        assert_eq!(store.info().schema_v, SCHEMA_V);
        assert!(store.health().writable);
        store.close().expect("closes");
        let (store, reopen_ms) = timed(|| Store::open(&path, opts(journal)).expect("opens"));
        store.close().expect("closes");
        // A file under 2^53 bytes: exact in f64.
        #[allow(clippy::cast_precision_loss)]
        let mib = (pages * page_size) as f64 / 1024.0 / 1024.0;
        report(&format!(
            "upgrade at {n} rows, {journal:?}, {mib:.0} MiB on {}: first open {open_ms:.0} ms \
             (quick_check alone {check_ms:.0} ms, the upgrade's statements alone {upgrade_ms:.0} ms); \
             the next open {reopen_ms:.0} ms",
            if cfg!(target_arch = "wasm32") {
                "wasm32 (Node, memvfs)"
            } else {
                std::env::consts::ARCH
            }
        ));
    }
}
