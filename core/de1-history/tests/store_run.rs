//! The `run` table (recipes-unified §4.1): records kept byte for byte,
//! readable or not; and rows in runs in the list: the chips, the method
//! filter and the stats, against the reference rules.

mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, int, reopen, row, rows_in};
use de1_history::reference::{filter_sort, ref_rows, stats};
use de1_history::store::StoreError;
use de1_history::{Anchor, Chip, Dir, HistoryQuery, Live, Sort, SortKey};
use serde_json::{Value, json};

#[test]
fn a_run_record_is_kept_exactly_as_written_readable_or_not() {
    let d = dir();
    let path = file(&d, "history.db");
    let mut store = create(&path);
    let record = r#"{"id":"run:1","recipeId":"recipe:a","recipeName":"Flat white","startedAt":10,"status":"complete","updatedAt":20,"parts":[],"extra":{"z":1}}"#;
    // A newer build's record: a status and keys this build doesn't know,
    // in its own key order and spacing.
    let opaque = r#"{ "v": 9, "status": {"later": true}, "id": "run:2", "startedAt": "x", "parts": [{"kind": "tea"}] }"#;
    store.put_run(record).expect("writes");
    store.put_run(opaque).expect("writes");
    assert_eq!(store.get_run("run:1").unwrap().as_deref(), Some(record));
    assert_eq!(store.get_run("run:2").unwrap().as_deref(), Some(opaque));
    assert_eq!(store.get_run("run:3").unwrap(), None);
    store.close().expect("closes");

    let mut store = reopen(&path);
    assert_eq!(store.get_run("run:2").unwrap().as_deref(), Some(opaque));
    // A new version replaces the old one in place.
    let later = record.replace("\"updatedAt\":20", "\"updatedAt\":30");
    store.put_run(&later).expect("writes");
    assert_eq!(store.get_run("run:1").unwrap(), Some(later));
    assert_eq!(int(&store, "SELECT count(*) FROM run"), 2);
    assert_eq!(
        int(&store, "SELECT updated_at FROM run WHERE id = 'run:1'"),
        30
    );
}

#[test]
fn an_older_record_never_replaces_a_newer_one() {
    // §4.4: a restore merges by `updatedAt`, so an older backup's record
    // keeps back and writes nothing; an equal or later one replaces it.
    let d = dir();
    let mut store = create(&file(&d, "history.db"));
    let at = |t: i64, note: &str| json!({"id": "run:1", "updatedAt": t, "note": note}).to_string();
    assert!(store.put_run(&at(20, "first")).expect("writes"));
    let seq = store.write_seq();
    assert!(!store.put_run(&at(19, "older")).expect("writes"));
    assert_eq!(store.write_seq(), seq, "nothing written");
    assert_eq!(store.get_run("run:1").unwrap(), Some(at(20, "first")));
    // A record with no `updatedAt` reads as 0: older than any stamped one.
    assert!(
        !store
            .put_run(r#"{"id":"run:1","note":"unstamped"}"#)
            .expect("writes")
    );
    assert!(store.put_run(&at(20, "same ms")).expect("writes"));
    assert_eq!(store.get_run("run:1").unwrap(), Some(at(20, "same ms")));
    assert!(store.put_run(&at(21, "newer")).expect("writes"));
    assert_eq!(store.get_run("run:1").unwrap(), Some(at(21, "newer")));
    assert_eq!(store.write_seq(), seq + 2);
}

#[test]
fn a_record_without_an_id_is_refused_and_nothing_is_written() {
    let d = dir();
    let mut store = create(&file(&d, "history.db"));
    let seq = store.write_seq();
    for bad in [
        "not json",
        "[1]",
        r#"{"recipeId":"recipe:a"}"#,
        r#"{"id":"  "}"#,
        r#"{"id":7}"#,
    ] {
        assert!(
            matches!(store.put_run(bad), Err(StoreError::Refused(_))),
            "{bad}"
        );
    }
    assert_eq!(store.write_seq(), seq);
    assert_eq!(int(&store, "SELECT count(*) FROM run"), 0);
}

#[test]
fn a_run_write_moves_the_write_seq_and_runs_list_by_recipe() {
    let d = dir();
    let mut store = create(&file(&d, "history.db"));
    let seq = store.write_seq();
    for (id, recipe, at) in [
        ("run:a", "recipe:x", 30),
        ("run:b", "recipe:y", 40),
        ("run:c", "recipe:x", 50),
        ("run:d", "recipe:x", 10),
    ] {
        store
            .put_run(&json!({"id": id, "recipeId": recipe, "startedAt": at}).to_string())
            .expect("writes");
    }
    assert_eq!(store.write_seq(), seq + 4);
    assert_eq!(
        store.runs_of_recipe("recipe:x").unwrap(),
        ["run:c", "run:a", "run:d"]
    );
    assert!(store.runs_of_recipe("recipe:none").unwrap().is_empty());
}

/// Rows of every kind: plain shots, hand brews, old guided brews (a
/// `recipeName`), rows in a run, and run-only rows.
fn mixed_rows() -> Vec<String> {
    let run = |id: &str| json!({"runId": id, "stepId": "s_1", "stepNo": 1, "stepCount": 2});
    vec![
        row("shot-plain", 1_000, json!({})),
        row("shot-in-run", 2_000, json!({ "run": run("run:1") })),
        row("brew-plain", 3_000, json!({ "brewMethod": "pourover" })),
        row(
            "brew-guided-old",
            4_000,
            json!({ "brewMethod": "pourover", "recipeName": "Morning V60" }),
        ),
        row(
            "brew-in-run",
            5_000,
            json!({ "brewMethod": "aeropress", "run": run("run:2") }),
        ),
        row(
            "brew-blank-name",
            6_000,
            json!({ "brewMethod": "pourover", "recipeName": "  " }),
        ),
        row(
            "run-only",
            7_000,
            json!({
                "runOnly": true, "run": run("run:3"), "profileName": null,
                "metadata": { "dose": null, "yieldOut": null, "rating": 4, "notes": "Hot chocolate" },
                "record": { "duration": 0 }, "summary": null
            }),
        ),
        row(
            "run-only-deleted",
            8_000,
            json!({ "runOnly": true, "run": run("run:4"), "deletedAt": 9_000 }),
        ),
        row("shot-empty-run", 9_000, json!({ "run": { "runId": "" } })),
    ]
}

#[test]
fn chips_the_method_filter_and_stats_match_the_reference_on_rows_in_runs() {
    let d = dir();
    let mut store = create(&file(&d, "history.db"));
    let rows = mixed_rows();
    store.upsert(&rows_in(&rows)).expect("writes");
    let values: Vec<Value> = rows
        .iter()
        .map(|r| serde_json::from_str(r).unwrap())
        .collect();
    let refs = ref_rows(&values);
    let live = Live::default();
    let mut queries = Vec::new();
    for chip in [Chip::All, Chip::Shots, Chip::Recipes] {
        for method in [None, Some("espresso"), Some("pourover")] {
            for key in SortKey::ALL {
                for dir in [Dir::Asc, Dir::Desc] {
                    queries.push(HistoryQuery {
                        chip,
                        method: method.map(str::to_owned),
                        sort: Sort { key, dir },
                        ..HistoryQuery::default()
                    });
                }
            }
        }
        queries.push(HistoryQuery {
            chip,
            text: "chocolate".into(),
            ..HistoryQuery::default()
        });
    }
    for q in &queries {
        let want = filter_sort(&refs, q, &live);
        let page = store.page(q, &Anchor::Start, 100).expect("reads");
        let got: Vec<String> = page.rows.iter().map(|r| r.id.clone()).collect();
        assert_eq!(got, want, "{q:?}");
        assert_eq!(
            store.count(q).expect("counts") as usize,
            want.len(),
            "{q:?}"
        );
        let s = store.stats(q).expect("stats");
        assert!(common::stats_close(&s, &stats(&refs, q, &live)), "{q:?}");
    }
    let ids = |chip: Chip| -> Vec<String> {
        let mut v = filter_sort(
            &refs,
            &HistoryQuery {
                chip,
                ..HistoryQuery::default()
            },
            &live,
        );
        v.sort();
        v
    };
    assert_eq!(
        ids(Chip::Shots),
        ["shot-empty-run", "shot-in-run", "shot-plain"]
    );
    assert_eq!(
        ids(Chip::Recipes),
        ["brew-guided-old", "brew-in-run", "run-only", "shot-in-run"]
    );
    // A run-only row is in All, never in a method, and counts in no stats.
    let espresso = HistoryQuery {
        method: Some("espresso".into()),
        ..HistoryQuery::default()
    };
    assert!(!filter_sort(&refs, &espresso, &live).contains(&"run-only".to_owned()));
    assert!(filter_sort(&refs, &HistoryQuery::default(), &live).contains(&"run-only".to_owned()));
    let methods = store
        .facets(&HistoryQuery::default())
        .expect("facets")
        .methods;
    let espresso_count = methods
        .iter()
        .find(|m| m.0 == "espresso")
        .map(|m| m.1)
        .unwrap_or_default();
    assert_eq!(espresso_count, 3, "{methods:?}");
    // Eight live rows; the stats count the seven that aren't run-only.
    let all = store.stats(&HistoryQuery::default()).expect("stats");
    assert_eq!(store.count(&HistoryQuery::default()).expect("counts"), 8);
    assert_eq!(all.count, 7);
}

#[test]
fn an_unfiltered_query_keeps_its_hash_with_the_chips() {
    // Cursors saved before the chips stay valid: All adds nothing. The
    // numbers are what the store answered before the chips (0b42f281).
    let q = HistoryQuery::default();
    assert_eq!(q.hash(), 16_168_415_956_672_265_752);
    let r = HistoryQuery {
        method: Some("pourover".into()),
        sort: Sort {
            key: SortKey::Rating,
            dir: Dir::Asc,
        },
        pinned_only: true,
        ..HistoryQuery::default()
    };
    assert_eq!(r.hash(), 18_168_692_098_529_105_743);
    let shots = HistoryQuery {
        chip: Chip::Shots,
        ..HistoryQuery::default()
    };
    assert_ne!(shots.hash(), q.hash());
    assert!(shots.is_filtered() && !q.is_filtered());
}
