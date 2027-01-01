//! Each bag's weight in history.db (X70): what a row takes from its bag, once,
//! in the row's own transaction; what tells that a shot is paid; and how the
//! file and the bean library agree at the start.
mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, reopen, row};
use de1_domain::{BagWeight, BrewDebitBag};
use de1_history::store::{
    Applied, HistoryBags, LibraryBags, OpenOptions, RecipeCaptureCommit, RecipeEntryTaken,
    RecipeEntryWrite, Recovery, Role, RowIn, SetBags, Store, StoreError, WaitingDebit, Write,
    Written,
};
use serde_json::{Value, json};

const A: &str = "bean:a";
const B: &str = "bean:b";
const SHOT: &str = "shot:example";

fn bag(id: &str, remaining: f32, bag_size: f32) -> BrewDebitBag {
    BrewDebitBag {
        bean_id: id.into(),
        weight: BagWeight {
            remaining,
            bag_size,
        },
    }
}

fn library(id: Option<&str>, bags: &[BrewDebitBag]) -> LibraryBags {
    LibraryBags {
        id: id.map(str::to_owned),
        bags: bags.to_vec(),
        waiting: vec![],
    }
}

/// A store whose bags are A and B at these weights, each of 250 g.
fn store(a: f32, b: f32) -> (common::TestDir, Store) {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let bags = [bag(A, a, 250.0), bag(B, b, 250.0)];
    s.reconcile_bags(&library(None, &bags)).unwrap();
    (d, s)
}

fn weight(s: &mut Store, id: &str) -> Option<f32> {
    s.bags()
        .unwrap()?
        .bags
        .into_iter()
        .find(|b| b.bean_id == id)
        .map(|b| b.weight.remaining)
}

fn weights(s: &mut Store) -> (f32, f32) {
    (weight(s, A).unwrap(), weight(s, B).unwrap())
}

/// A shot's row that says nothing about the bags.
fn plain(id: &str, bean: Option<&str>, dose: Option<f32>) -> Value {
    let mut v: Value = serde_json::from_str(&row(id, 1_000, json!({}))).unwrap();
    v["metadata"]["dose"] = json!(dose);
    if let Some(bean) = bean {
        v["bean"] = json!({"beanId": bean, "name": "Example bean"});
    }
    v
}

/// The same row, asking to take.
fn taking(mut v: Value, kind: &str, dose: Option<f32>) -> Value {
    v["debitNow"] = json!({"kind": kind, "doseG": dose});
    v
}

fn new(id: &str, bean: &str, dose: f32) -> Value {
    taking(plain(id, Some(bean), Some(dose)), "new", None)
}

fn edit(id: &str, bean: Option<&str>, dose: Option<f32>) -> Value {
    taking(plain(id, bean, dose), "edit", None)
}

fn put(s: &mut Store, v: &Value) -> Written {
    s.upsert(&[RowIn::new(v.to_string())]).unwrap()
}

fn stored(s: &mut Store, id: &str) -> Option<Value> {
    let rows = s.get(&[id.into()]).unwrap();
    rows.first()
        .map(|r| serde_json::from_str(&r.row_json).unwrap())
}

fn debit(s: &mut Store, id: &str) -> Option<f64> {
    stored(s, id).expect("a row")["bagDebit"].as_f64()
}

fn receipts(s: &Store) -> Vec<(String, Option<String>, Option<f64>)> {
    s.raw()
        .prepare("SELECT shot_id, bean_id, grams FROM shot_debit ORDER BY shot_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn receipt(bean: Option<&str>, grams: Option<f64>) -> (String, Option<String>, Option<f64>) {
    (SHOT.into(), bean.map(str::to_owned), grams)
}

// ── Until an app asks ──────────────────────────────────────────────────────

#[test]
fn until_an_app_asks_rows_and_bags_are_as_before() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let mut v = plain(SHOT, Some(A), Some(18.0));
    v["bagDebit"] = json!(18.0);
    let w = put(&mut s, &v);
    assert_eq!(w.bags, Default::default());
    // A row's bagDebit is what the app sends, byte for byte.
    for sent in [json!(8.5), Value::Null] {
        v["bagDebit"] = sent;
        put(&mut s, &v);
        let raw = s.get(&[SHOT.into()]).unwrap()[0].row_json.clone();
        assert_eq!(raw, v.to_string());
    }
    s.delete(&[SHOT.into()]).unwrap();
    assert_eq!(receipts(&s), vec![]);
    assert_eq!(s.bags().unwrap(), None);
    let walk = s.portable_export_begin().unwrap();
    assert_eq!(s.portable_export_bags(walk.token).unwrap(), None);
}

#[test]
fn a_row_that_takes_waits_for_the_reconcile_and_keeps_its_place() {
    let d = dir();
    let p = file(&d, "test.db");
    let first = library(None, &[bag(A, 100.0, 250.0)]);
    let mut s = create(&p);
    for round in 0..2 {
        // On a new file, and again at every later open.
        let id = format!("shot:{round}");
        let shot = RowIn::new(new(&id, A, 18.0).to_string());
        let write = Write::Upsert(vec![shot.clone()]);
        let seq = s.write_seq();
        assert_eq!(
            s.upsert(std::slice::from_ref(&shot)),
            Err(StoreError::BagsNotReady)
        );
        assert_eq!(
            s.apply(&format!("tab:{round}"), 1, 0, &write),
            Err(StoreError::BagsNotReady)
        );
        assert_eq!(
            s.add_debit(&id, Some(A), Some(18.0)),
            Err(StoreError::BagsNotReady)
        );
        assert_eq!(
            s.set_bags(&SetBags::default()),
            Err(StoreError::BagsNotReady)
        );
        assert_eq!(s.write_seq(), seq);
        // An ordinary row lands.
        put(&mut s, &plain("shot:other", Some(A), Some(18.0)));
        let library = match s.bags().unwrap() {
            Some(HistoryBags { id, bags }) => library(Some(&id), &bags),
            None => first.clone(),
        };
        s.reconcile_bags(&library).unwrap();
        // The same write, under the same number.
        assert!(matches!(
            s.apply(&format!("tab:{round}"), 1, 0, &write),
            Ok(Applied::Done(_))
        ));
        assert_eq!(weight(&mut s, A), Some([82.0, 64.0][round]));
        drop(s);
        s = reopen(&p);
    }
}

// ── What a row takes ───────────────────────────────────────────────────────

#[test]
fn a_new_shot_takes_its_dose_with_its_row_and_only_once() {
    let (_d, mut s) = store(100.0, 100.0);
    let v = new(SHOT, A, 18.1);
    let w = put(&mut s, &v);
    assert_eq!(w.bags.bags, vec![bag(A, 81.9, 250.0)]);
    assert!(w.bags.emptied.is_empty());
    assert_eq!(w.bags.debits.len(), 1);
    assert_eq!(w.bags.debits[0].bag_debit, Some(18.1));
    let row = stored(&mut s, SHOT).unwrap();
    assert_eq!(row["bagDebit"], json!(18.1));
    assert!(row.get("debitNow").is_none(), "{row}");
    // The same write again, after a lost answer.
    let again = put(&mut s, &v);
    assert!(again.bags.bags.is_empty());
    assert_eq!(again.bags.debits, w.bags.debits);
    assert_eq!(weights(&mut s), (81.9, 100.0));
}

#[test]
fn a_shot_takes_no_more_than_its_bag_has() {
    let (_d, mut s) = store(10.0, 100.0);
    let w = put(&mut s, &new(SHOT, A, 18.0));
    assert_eq!(w.bags.emptied, vec![A.to_owned()]);
    assert_eq!(debit(&mut s, SHOT), Some(10.0));
    assert_eq!(weight(&mut s, A), Some(0.0));
    // From an empty bag, nothing; and it doesn't run empty twice.
    let w = put(&mut s, &new("shot:2", A, 18.0));
    assert!(w.bags.emptied.is_empty() && w.bags.bags.is_empty());
    assert_eq!(debit(&mut s, "shot:2"), Some(0.0));
}

#[test]
fn a_smaller_dose_after_the_floor_gives_back_only_what_was_taken() {
    for (dose, left, taken) in [(8.0, 2.0, 8.0), (15.0, 0.0, 10.0)] {
        let (_d, mut s) = store(10.0, 100.0);
        put(&mut s, &new(SHOT, A, 18.0));
        put(&mut s, &edit(SHOT, Some(A), Some(dose)));
        assert_eq!(weight(&mut s, A), Some(left), "{dose}");
        assert_eq!(debit(&mut s, SHOT), Some(taken), "{dose}");
    }
}

#[test]
fn two_shots_waiting_on_one_bag_take_in_order() {
    let (_d, mut s) = store(20.0, 100.0);
    let rows = [new("shot:1", A, 18.0), new("shot:2", A, 18.0)];
    let w = s.upsert(&rows.map(|v| RowIn::new(v.to_string()))).unwrap();
    assert_eq!(w.bags.bags, vec![bag(A, 0.0, 250.0)]);
    assert_eq!(debit(&mut s, "shot:1"), Some(18.0));
    assert_eq!(debit(&mut s, "shot:2"), Some(2.0));
    for id in ["shot:1", "shot:2"] {
        put(&mut s, &edit(id, Some(B), Some(18.0)));
    }
    assert_eq!(weights(&mut s), (20.0, 64.0));
}

#[test]
fn an_edit_moves_the_difference_and_a_repeat_moves_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &new(SHOT, A, 18.0));
    // A bag and a dose at once; then to no bag; then back.
    for (bean, dose, left) in [
        (Some(B), 20.0, (100.0, 80.0)),
        (Some(B), 15.0, (100.0, 85.0)),
        (None, 15.0, (100.0, 100.0)),
        (Some(A), 15.0, (85.0, 100.0)),
    ] {
        for _ in 0..2 {
            put(&mut s, &edit(SHOT, bean, Some(dose)));
            assert_eq!(weights(&mut s), left, "{bean:?} {dose}");
            assert_eq!(debit(&mut s, SHOT), bean.map(|_| f64::from(dose)));
        }
    }
}

#[test]
fn a_shot_with_no_dose_of_its_own_takes_the_fallback_and_moves_with_it() {
    let (_d, mut s) = store(100.0, 100.0);
    put(
        &mut s,
        &taking(plain(SHOT, Some(A), None), "new", Some(18.0)),
    );
    assert_eq!(weights(&mut s), (82.0, 100.0));
    // Its dose is typed later: only what it adds is taken.
    put(&mut s, &edit(SHOT, Some(A), Some(20.0)));
    assert_eq!(weights(&mut s), (80.0, 100.0));
    assert_eq!(debit(&mut s, SHOT), Some(20.0));
    // Another one, moved while it still has no dose.
    put(
        &mut s,
        &taking(plain("shot:2", Some(A), None), "new", Some(18.0)),
    );
    put(&mut s, &edit("shot:2", Some(B), None));
    assert_eq!(weights(&mut s), (80.0, 82.0));
}

#[test]
fn an_edit_of_a_shot_the_store_never_had_takes_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    let mut v = edit(SHOT, Some(A), Some(18.0));
    v["bagDebit"] = json!(12.0);
    put(&mut s, &v);
    assert_eq!(weights(&mut s), (100.0, 100.0));
    assert_eq!(debit(&mut s, SHOT), Some(12.0));
}

#[test]
fn replays_mirror_copies_and_unknown_bags_take_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    for flag in ["replay", "mirrorCopy"] {
        let mut v = new(flag, A, 18.0);
        v[flag] = json!(true);
        put(&mut s, &v);
        assert_eq!(debit(&mut s, flag), Some(0.0), "{flag}");
        let mut v = edit(flag, Some(B), Some(20.0));
        v[flag] = json!(true);
        put(&mut s, &v);
        assert_eq!(debit(&mut s, flag), Some(0.0), "{flag}");
    }
    put(&mut s, &new("shot:gone", "bean:gone", 18.0));
    assert_eq!(debit(&mut s, "shot:gone"), Some(0.0));
    put(
        &mut s,
        &taking(plain("shot:none", None, Some(18.0)), "new", None),
    );
    assert_eq!(debit(&mut s, "shot:none"), None);
    assert_eq!(weights(&mut s), (100.0, 100.0));
}

#[test]
fn an_old_row_with_no_record_gives_back_its_dose_as_today() {
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &plain(SHOT, Some(A), Some(18.0)));
    put(&mut s, &edit(SHOT, Some(B), Some(18.0)));
    assert_eq!(weights(&mut s), (118.0, 82.0));
}

// ── Who writes bagDebit ────────────────────────────────────────────────────

#[test]
fn an_ordinary_save_keeps_what_the_store_recorded() {
    let (_d, mut s) = store(10.0, 100.0);
    put(&mut s, &new(SHOT, A, 18.0));
    // A rating from the app's older copy: no bagDebit, or another one.
    for sent in [Value::Null, json!(18.0)] {
        let mut v = plain(SHOT, Some(A), Some(18.0));
        v["metadata"]["rating"] = json!(5);
        v["bagDebit"] = sent;
        let w = put(&mut s, &v);
        assert_eq!(debit(&mut s, SHOT), Some(10.0));
        assert_eq!(w.bags.debits[0].bag_debit, Some(10.0), "the app hears it");
    }
    assert_eq!(
        stored(&mut s, SHOT).unwrap()["metadata"]["rating"],
        json!(5)
    );
    // It holds before the next reconcile too, and a new row keeps its own.
    drop(s);
    let mut s = reopen(&file(&_d, "test.db"));
    put(&mut s, &plain(SHOT, Some(A), Some(18.0)));
    assert_eq!(debit(&mut s, SHOT), Some(10.0));
    let mut other = plain("shot:other", Some(A), Some(18.0));
    other["bagDebit"] = json!(4.0);
    put(&mut s, &other);
    assert_eq!(debit(&mut s, "shot:other"), Some(4.0));
}

/// Android's rows moved from its old store keep that store's shape until the
/// row upgrade, with other names for the dose and what the shot took.
#[test]
fn a_flat_android_rows_record_counts() {
    let flat = json!({
        "id": SHOT, "completedAtMs": 1_000, "durationMs": 28_000, "doseG": 18.0, "bagDebitG": 10.0,
        "bean": {"beanId": A, "name": "Example bean"},
    });
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &flat);
    put(&mut s, &plain(SHOT, Some(A), Some(18.0)));
    assert_eq!(debit(&mut s, SHOT), Some(10.0), "a rating keeps it");

    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &flat);
    put(&mut s, &edit(SHOT, None, Some(18.0)));
    assert_eq!(
        weights(&mut s),
        (110.0, 100.0),
        "a move gives back what it took"
    );
}

#[test]
fn a_restore_replaces_rows_whole_and_leaves_the_bags() {
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &new(SHOT, A, 18.0));
    let mut v = new(SHOT, B, 20.0);
    v["bagDebit"] = json!(3.0);
    let rows = vec![RowIn::new(v.to_string())];
    s.restore_batch(&rows, None).unwrap();
    assert_eq!(debit(&mut s, SHOT), Some(3.0));
    assert!(stored(&mut s, SHOT).unwrap().get("debitNow").is_none());
    v["bagDebit"] = Value::Null;
    let rows = vec![RowIn::new(v.to_string())];
    assert!(matches!(
        s.apply("tab", 1, 0, &Write::Restore(rows, None)),
        Ok(Applied::Done(_))
    ));
    assert_eq!(debit(&mut s, SHOT), None);
    assert_eq!(weights(&mut s), (82.0, 100.0));
}

// ── Shots with no row ──────────────────────────────────────────────────────

#[test]
fn an_aborted_pull_takes_once_and_its_undo_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    for _ in 0..2 {
        let w = s.add_debit(SHOT, Some(A), Some(18.0)).unwrap();
        assert_eq!(w.bags.debits[0].bag_debit, Some(18.0));
        assert_eq!(weights(&mut s), (82.0, 100.0));
    }
    assert_eq!(receipts(&s), vec![receipt(Some(A), Some(18.0))]);
    put(&mut s, &new(SHOT, A, 18.0));
    assert_eq!(weights(&mut s), (82.0, 100.0));
    assert_eq!(debit(&mut s, SHOT), Some(18.0));
    // A shot has a row or a receipt.
    assert_eq!(receipts(&s), vec![]);
    s.add_debit(SHOT, Some(A), Some(18.0)).unwrap();
    assert_eq!(weights(&mut s), (82.0, 100.0));
    assert!(matches!(
        s.add_debit(" ", Some(A), Some(18.0)),
        Err(StoreError::Refused(_))
    ));
}

#[test]
fn an_aborted_pull_kept_on_another_bag_moves_what_it_took() {
    let (_d, mut s) = store(100.0, 100.0);
    s.add_debit(SHOT, Some(A), Some(18.0)).unwrap();
    put(&mut s, &new(SHOT, B, 18.0));
    assert_eq!(weights(&mut s), (100.0, 82.0));
    // One pulled with no bag has taken nothing yet.
    s.add_debit("shot:2", None, Some(18.0)).unwrap();
    put(&mut s, &new("shot:2", B, 18.0));
    assert_eq!(weights(&mut s), (100.0, 64.0));
}

#[test]
fn a_late_write_of_a_deleted_shot_moves_no_bag() {
    type Delete = fn(&mut Store);
    let ways: [(&str, Delete); 3] = [
        ("deleted", |s| {
            put(s, &new(SHOT, A, 18.0));
            s.delete(&[SHOT.into()]).unwrap();
        }),
        ("held for a backup", |s| {
            put(s, &new(SHOT, A, 18.0));
            s.portable_export_begin().unwrap();
            s.delete(&[SHOT.into()]).unwrap();
        }),
        ("deleted before its row was written", |s| {
            s.add_debit(SHOT, Some(A), Some(18.0)).unwrap();
            s.delete(&[SHOT.into()]).unwrap();
        }),
    ];
    for (how, delete) in ways {
        for (bean, dose, says) in [
            (Some(A), 18.0, Some(18.0)),
            (Some(A), 40.0, Some(18.0)),
            (Some(B), 8.0, Some(0.0)),
            (None, 18.0, None),
        ] {
            let (_d, mut s) = store(100.0, 100.0);
            delete(&mut s);
            assert_eq!(weights(&mut s), (82.0, 100.0), "{how}");
            let late = taking(plain(SHOT, bean, Some(dose)), "new", None);
            put(&mut s, &late);
            assert_eq!(weights(&mut s), (82.0, 100.0), "{how}: {late}");
            assert_eq!(debit(&mut s, SHOT), says, "{how}: {late}");
            assert_eq!(receipts(&s), vec![], "{how}: the row says it");
        }
    }
    // B gave nothing, so a smaller dose gives it nothing back.
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &new(SHOT, A, 18.0));
    s.delete(&[SHOT.into()]).unwrap();
    put(&mut s, &new(SHOT, B, 18.0));
    put(&mut s, &edit(SHOT, Some(B), Some(8.0)));
    assert_eq!(weights(&mut s), (82.0, 100.0));
}

#[test]
fn a_write_that_comes_back_after_a_delete_is_not_charged_again() {
    let (_d, mut s) = store(100.0, 100.0);
    let sent = new(SHOT, A, 18.0);
    put(&mut s, &sent);
    s.delete(&[SHOT.into()]).unwrap();
    assert_eq!(
        weights(&mut s),
        (82.0, 100.0),
        "a delete gives nothing back"
    );
    assert_eq!(receipts(&s), vec![receipt(Some(A), Some(18.0))]);
    s.add_debit(SHOT, Some(A), Some(18.0)).unwrap();
    put(&mut s, &sent);
    assert_eq!(weights(&mut s), (82.0, 100.0));
    assert_eq!(debit(&mut s, SHOT), Some(18.0));
    // Deleted before its row was written: its coffee was used all the same.
    s.add_debit("shot:2", Some(A), Some(18.0)).unwrap();
    assert_eq!(weights(&mut s), (64.0, 100.0));
}

#[test]
fn a_deleted_old_row_that_comes_back_still_has_no_record() {
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &plain(SHOT, Some(A), Some(18.0)));
    s.delete(&[SHOT.into()]).unwrap();
    assert_eq!(receipts(&s), vec![receipt(Some(A), None)]);
    put(&mut s, &edit(SHOT, Some(A), Some(18.0)));
    assert_eq!(debit(&mut s, SHOT), None);
    assert_eq!(weights(&mut s), (100.0, 100.0));
}

#[test]
fn a_row_deleted_during_a_backup_leaves_a_receipt_too() {
    let (_d, mut s) = store(100.0, 100.0);
    let sent = new(SHOT, A, 18.0);
    put(&mut s, &sent);
    let walk = s.portable_export_begin().unwrap();
    s.delete(&[SHOT.into()]).unwrap();
    s.export_end(walk.token).unwrap();
    let held = s.release_holds().unwrap();
    s.delete_held(&held).unwrap();
    put(&mut s, &sent);
    assert_eq!(weights(&mut s), (82.0, 100.0));
    assert_eq!(receipts(&s), vec![]);
}

#[test]
fn a_row_put_back_during_a_backup_has_no_receipt_beside_it() {
    let (_d, mut s) = store(100.0, 100.0);
    let sent = new(SHOT, A, 18.0);
    put(&mut s, &sent);
    let walk = s.portable_export_begin().unwrap();
    s.delete(&[SHOT.into()]).unwrap();
    assert_eq!(receipts(&s).len(), 1);
    put(&mut s, &sent);
    s.export_end(walk.token).unwrap();
    assert_eq!(receipts(&s), vec![]);
    assert_eq!(weights(&mut s), (82.0, 100.0));
}

// ── Weights set ────────────────────────────────────────────────────────────

#[test]
fn weights_are_set_forgotten_and_replaced() {
    let (_d, mut s) = store(100.0, 100.0);
    let set = |bags: &[BrewDebitBag], forget: &[&str], all| SetBags {
        bags: bags.to_vec(),
        forget: forget.iter().map(|s| (*s).to_owned()).collect(),
        all,
    };
    // A refill, and a bag deleted.
    s.set_bags(&set(&[bag(A, 250.0, 250.0)], &[B], false))
        .unwrap();
    assert_eq!(weight(&mut s, A), Some(250.0));
    assert_eq!(weight(&mut s, B), None);
    // The same bag, imported again, has the file's weight; in one call too.
    s.set_bags(&set(&[bag(B, 40.0, 250.0)], &[B], false))
        .unwrap();
    assert_eq!(weights(&mut s), (250.0, 40.0));
    // A Replace: these bags and no other, through the ordered writes.
    let write = Write::SetBags(set(&[bag(B, 7.0, 0.0)], &[], true));
    assert!(matches!(s.apply("tab", 1, 0, &write), Ok(Applied::Done(_))));
    assert_eq!(s.bags().unwrap().unwrap().bags, vec![bag(B, 7.0, 0.0)]);
}

#[test]
fn an_index_has_no_bags() {
    let d = dir();
    let opts = OpenOptions::new(Role::Index).create(0);
    let mut s = Store::open(file(&d, "index.db"), opts).unwrap();
    assert!(s.reconcile_bags(&LibraryBags::default()).is_err());
    assert!(matches!(
        s.add_debit(SHOT, Some(A), Some(18.0)),
        Err(StoreError::Refused(_))
    ));
    // A row that asks is indexed all the same, without the field.
    put(&mut s, &new(SHOT, A, 18.0));
    assert!(stored(&mut s, SHOT).unwrap().get("debitNow").is_none());
}

// ── The library and the file ───────────────────────────────────────────────

#[test]
fn the_same_id_makes_the_file_right() {
    let (d, mut s) = store(100.0, 100.0);
    let id = s.bags().unwrap().unwrap().id;
    put(&mut s, &new(SHOT, A, 18.0));
    drop(s);
    let mut s = reopen(&file(&d, "test.db"));
    // An older copy of the library: B is gone from it, and it has a new bag.
    let theirs = [bag(A, 100.0, 250.0), bag("bean:c", 30.0, 30.0)];
    let out = s.reconcile_bags(&library(Some(&id), &theirs)).unwrap();
    assert_eq!(out.id, id);
    assert_eq!(
        out.bags,
        vec![bag(A, 82.0, 250.0), bag("bean:c", 30.0, 30.0)]
    );
}

#[test]
fn another_id_or_none_makes_the_library_right() {
    let (d, mut s) = store(100.0, 100.0);
    let id = s.bags().unwrap().unwrap().id;
    put(&mut s, &new(SHOT, A, 18.0));
    s.confirm_bags(&id).unwrap();
    for theirs in [None, Some("another")] {
        drop(s);
        s = reopen(&file(&d, "test.db"));
        let out = s
            .reconcile_bags(&library(theirs, &[bag(A, 55.5, 250.0)]))
            .unwrap();
        assert_ne!(out.id, id);
        assert_eq!(out.bags, vec![bag(A, 55.5, 250.0)]);
    }
    // The shot is still paid.
    put(&mut s, &new(SHOT, A, 18.0));
    assert_eq!(weight(&mut s, A), Some(55.5));
}

#[test]
fn a_library_that_could_not_be_saved_does_not_get_its_coffee_back() {
    let (d, mut s) = store(100.0, 100.0);
    let id = s.bags().unwrap().unwrap().id;
    let before = [bag(A, 100.0, 250.0), bag(B, 100.0, 250.0)];
    for n in 0..3_u8 {
        put(&mut s, &new(&format!("shot:{n}"), A, 18.0));
        drop(s);
        s = reopen(&file(&d, "test.db"));
        let out = s.reconcile_bags(&library(None, &before)).unwrap();
        assert_eq!(out.id, id);
        let left = 100.0 - 18.0 * (f32::from(n) + 1.0);
        assert_eq!(weights(&mut s), (left, 100.0));
    }
    // An older version changed it meanwhile: it kept the weights there.
    drop(s);
    let mut s = reopen(&file(&d, "test.db"));
    let theirs = [bag(A, 28.0, 250.0), bag(B, 100.0, 250.0)];
    assert_ne!(s.reconcile_bags(&library(None, &theirs)).unwrap().id, id);
    assert_eq!(weights(&mut s), (28.0, 100.0));
}

#[test]
fn a_saved_library_that_lost_its_id_later_is_right_again() {
    let (d, mut s) = store(100.0, 100.0);
    let id = s.bags().unwrap().unwrap().id;
    // Saved with the id: either told so, or seen at the next start.
    s.confirm_bags("another").unwrap();
    assert!(s.meta_value("bags_adopted").unwrap().is_some());
    drop(s);
    let mut s = reopen(&file(&d, "test.db"));
    let full = [bag(A, 100.0, 250.0), bag(B, 100.0, 250.0)];
    s.reconcile_bags(&library(Some(&id), &full)).unwrap();
    assert!(s.meta_value("bags_adopted").unwrap().is_none());
    // A shot, then an older build that refilled the bag to where it began.
    put(&mut s, &new(SHOT, A, 18.0));
    drop(s);
    let mut s = reopen(&file(&d, "test.db"));
    s.reconcile_bags(&library(None, &full)).unwrap();
    assert_eq!(weights(&mut s), (100.0, 100.0));
}

#[test]
fn a_recovered_snapshot_takes_the_librarys_weights() {
    let (d, mut s) = store(100.0, 100.0);
    let id = s.bags().unwrap().unwrap().id;
    s.raw()
        .execute(
            "INSERT INTO meta (key, value) VALUES ('migration', '{\"state\":\"done\"}')",
            [],
        )
        .unwrap();
    let init = Recovery {
        migration_source: vec![],
        late_baseline: String::new(),
    };
    s.set_recovery(2, &init).unwrap();
    assert_eq!(s.bags().unwrap(), None);
    let shot = RowIn::new(new(SHOT, A, 18.0).to_string());
    assert_eq!(s.upsert(&[shot]), Err(StoreError::BagsNotReady));
    let theirs = library(Some(&id), &[bag(A, 60.0, 250.0)]);
    let out = s.reconcile_bags(&theirs).unwrap();
    assert_eq!(out.bags, vec![bag(A, 60.0, 250.0)]);
    // The library can't be saved: at the next start it still has the old id.
    put(&mut s, &new(SHOT, A, 18.0));
    drop(s);
    let mut s = reopen(&file(&d, "test.db"));
    assert_eq!(s.reconcile_bags(&theirs).unwrap().id, out.id);
    assert_eq!(weight(&mut s, A), Some(42.0));
}

#[test]
fn a_damaged_library_reconciles_what_can_be_read() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let theirs = [
        bag(A, 40.0, 250.0),
        bag(A, 90.0, 250.0),
        bag(B, f32::NAN, f32::INFINITY),
        bag("", 1.0, 1.0),
    ];
    let out = s.reconcile_bags(&library(None, &theirs)).unwrap();
    assert_eq!(out.bags, vec![bag(A, 40.0, 250.0), bag(B, 0.0, 0.0)]);
}

// ── What an older version left half done ───────────────────────────────────

fn waiting(shot: &str, before: f32, written: bool) -> WaitingDebit {
    WaitingDebit {
        shot_id: shot.into(),
        bean_id: A.into(),
        before,
        grams: 18.0,
        written,
    }
}

/// Two debits on one bag, 100 → 82 → 64, at each place the older version can
/// have stopped, with none, one or both rows written.
#[test]
fn the_librarys_weight_says_which_debits_are_paid() {
    for (at, paid) in [(100.0, 0), (82.0, 1), (64.0, 2), (50.0, 2)] {
        for rows in 0..=2_usize {
            let d = dir();
            let mut s = create(&file(&d, "test.db"));
            let shots = ["shot:1", "shot:2"];
            for id in &shots[..rows] {
                let mut v = plain(id, Some(A), Some(18.0));
                v["bagDebit"] = json!(18.0);
                put(&mut s, &v);
            }
            let mut theirs = library(None, &[bag(A, at, 250.0)]);
            theirs.waiting = vec![
                waiting(shots[0], 100.0, false),
                waiting(shots[1], 82.0, false),
            ];
            s.reconcile_bags(&theirs).unwrap();
            // The head is delivered again, the new way.
            for id in shots {
                put(&mut s, &new(id, A, 18.0));
                assert_eq!(debit(&mut s, id), Some(18.0));
            }
            let unpaid = [2.0, 1.0, 0.0][paid];
            assert_eq!(
                weight(&mut s, A),
                Some(at - 18.0 * unpaid),
                "at {at} with {rows} rows"
            );
            assert_eq!(receipts(&s), vec![]);
        }
    }
}

#[test]
fn a_set_asides_aborted_pull_is_charged_though_it_has_no_row() {
    for (at, left) in [(100.0, 82.0), (82.0, 82.0)] {
        let d = dir();
        let mut s = create(&file(&d, "test.db"));
        let mut theirs = library(None, &[bag(A, at, 250.0)]);
        theirs.waiting = vec![waiting(SHOT, 100.0, true)];
        s.reconcile_bags(&theirs).unwrap();
        assert_eq!(weight(&mut s, A), Some(left));
        assert_eq!(receipts(&s), vec![receipt(Some(A), Some(18.0))]);
        // A kill before the library is saved: the same library again.
        drop(s);
        let mut s = reopen(&file(&d, "test.db"));
        s.reconcile_bags(&theirs).unwrap();
        assert_eq!(weight(&mut s, A), Some(left));
    }
}

#[test]
fn a_library_with_an_id_has_nothing_half_done() {
    let (_d, mut s) = store(100.0, 100.0);
    let mut theirs = library(Some("another"), &[bag(A, 100.0, 250.0)]);
    theirs.waiting = vec![waiting(SHOT, 100.0, true)];
    s.reconcile_bags(&theirs).unwrap();
    assert_eq!(weight(&mut s, A), Some(100.0));
}

#[test]
fn what_an_older_version_left_is_settled_once() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let mut theirs = library(None, &[bag(A, 100.0, 250.0)]);
    theirs.waiting = vec![waiting(SHOT, 100.0, true)];
    s.reconcile_bags(&theirs).unwrap();
    // The older version again, with the head still there and a new bag.
    theirs.bags.push(bag(B, 30.0, 250.0));
    s.reconcile_bags(&theirs).unwrap();
    assert_eq!(
        weights(&mut s),
        (100.0, 30.0),
        "its receipt says it is paid"
    );
}

#[test]
fn another_files_library_is_right_even_at_the_same_weights() {
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &new(SHOT, A, 18.0));
    let full = [bag(A, 100.0, 250.0), bag(B, 100.0, 250.0)];
    s.reconcile_bags(&library(Some("another"), &full)).unwrap();
    assert_eq!(weights(&mut s), (100.0, 100.0));
}

/// A recipe entry's row with no debit plan was recovered after a restart:
/// like today, it never takes.
#[test]
fn a_recipe_row_with_no_plan_takes_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    let authority = s.prepare_recipe_capture_authority().unwrap();
    let run = json!({"runId": "run:example", "stepId": "s_shot", "stepNo": 1, "stepCount": 1});
    let mut v = plain(SHOT, Some(A), Some(18.0));
    v["run"] = run.clone();
    let commit = serde_json::from_value(json!({
        "expected": null, "run_id": "run:example", "closed_run_json": null,
        "rows": [{"row_json": v.to_string(), "heavy": null, "pulled": false}],
        "checkpoint": {
            "stamp": {"authority": authority, "lineage": "local-example", "revision": 1},
            "openRun": {"runId": "run:example", "shots": [{"id": SHOT, "link": run}]},
            "sessionJson": r#"{"v":1,"cup":{},"run":{"id":"run:example"}}"#
        }
    }))
    .unwrap();
    let out = s.take_recipe_entry(&commit).unwrap();
    assert!(
        matches!(
            out,
            RecipeEntryTaken::Done {
                write: RecipeEntryWrite::Written,
                ..
            }
        ),
        "{out:?}"
    );
    assert_eq!(weights(&mut s), (100.0, 100.0));
    assert!(stored(&mut s, SHOT).is_some());
}

// ── A lost history's entries (#1343) ───────────────────────────────────────

/// An entry of another file: a shot of 18 g from bag A at 100 g, or with
/// `aborted` a pull with no row.
fn lost_entry(id: &str, aborted: bool) -> RecipeCaptureCommit {
    let run = json!({"runId": "run:example", "stepId": "s_shot", "stepNo": 1, "stepCount": 1});
    let mut v = plain(id, Some(A), Some(18.0));
    v["formatVersion"] = 1.into();
    v["record"] = json!({"duration": 1000, "samples": []});
    v["run"] = run.clone();
    v["recipeName"] = "Example drink".into();
    let plan = json!({
        "rowId": id, "bag": bag(A, 100.0, 250.0), "doseG": 18.0,
        "debit": {"bagDebit": 18.0, "remaining": 82.0, "emptied": false}
    });
    let mut c = json!({
        "expected": null, "run_id": "run:example", "closed_run_json": null, "rows": [],
        "checkpoint": {
            "stamp": {"authority": {"generation": 0, "epoch": "lost"}, "lineage": "local-example", "revision": 1},
            "openRun": {"runId": "run:example", "shots": [{"id": id, "link": run}]},
            "sessionJson": r#"{"v":1,"cup":{},"run":{"id":"run:example"}}"#
        }
    });
    if aborted {
        c["checkpoint"]["openRun"]["shots"] = json!([]);
        c["aborted_ground"] = json!({"plan": plan, "shotJson": v.to_string()});
    } else {
        c["rows"] = json!([{"row_json": v.to_string(), "heavy": null, "pulled": false}]);
        c["component_debit"] = plan;
    }
    serde_json::from_value(c).unwrap()
}

/// Each file a recovery makes, with bag A at 60 g by the library.
fn recovered() -> Vec<(common::TestDir, Store)> {
    let init = Recovery {
        migration_source: vec![],
        late_baseline: String::new(),
    };
    let d = dir();
    let empty = Store::create_recovery(
        file(&d, "test.db"),
        OpenOptions::new(Role::Authority),
        &init,
    )
    .unwrap();
    let (copy_dir, mut copy) = store(100.0, 100.0);
    copy.raw()
        .execute(
            "INSERT INTO meta (key, value) VALUES ('migration', '{\"state\":\"done\"}')",
            [],
        )
        .unwrap();
    copy.set_recovery(2, &init).unwrap();
    let mut out = vec![(d, empty), (copy_dir, copy)];
    for (_, s) in &mut out {
        s.prepare_recipe_capture_authority().unwrap();
        s.reconcile_bags(&library(None, &[bag(A, 60.0, 250.0)]))
            .unwrap();
    }
    out
}

fn verdict(s: &mut Store, c: &RecipeCaptureCommit) -> RecipeEntryWrite {
    match s.take_recipe_entry(c).unwrap() {
        RecipeEntryTaken::Done { write, .. } => write,
        again => panic!("{again:?}"),
    }
}

#[test]
fn a_recovered_file_keeps_the_shot_of_a_lost_historys_entry_and_charges_it_once() {
    for (d, mut s) in recovered() {
        let entry = lost_entry(SHOT, false);
        let RecipeEntryWrite::SetAside { plain, .. } = verdict(&mut s, &entry) else {
            panic!("its shot is kept")
        };
        assert_eq!(plain.parts.len(), 1, "{:?}", plain.left_out);
        assert!(plain.parts[0].debit.is_none(), "the store took it");
        let row = stored(&mut s, SHOT).unwrap();
        assert!(row.get("run").is_none() && row.get("recipeName").is_none());
        assert_eq!(debit(&mut s, SHOT), Some(18.0));
        assert_eq!(weight(&mut s, A), Some(42.0));
        assert_eq!(s.recipe_capture_checkpoint().unwrap(), None);
        // Sent again after a kill: it is there, and nothing moves.
        drop(s);
        let mut s = reopen(&file(&d, "test.db"));
        s.reconcile_bags(&library(None, &[bag(A, 42.0, 250.0)]))
            .unwrap();
        let before = weight(&mut s, A);
        assert_eq!(verdict(&mut s, &entry), RecipeEntryWrite::Discarded);
        assert_eq!(weight(&mut s, A), before);
    }
}

#[test]
fn a_recovered_file_charges_a_lost_historys_aborted_pull_once_with_no_row() {
    for (_d, mut s) in recovered() {
        for _ in 0..2 {
            let out = verdict(&mut s, &lost_entry(SHOT, true));
            assert!(matches!(out, RecipeEntryWrite::SetAside { .. }), "{out:?}");
            assert_eq!(weight(&mut s, A), Some(42.0));
            assert!(stored(&mut s, SHOT).is_none());
        }
    }
}

#[test]
fn a_file_made_after_an_erase_keeps_nothing_of_the_history_before_it() {
    for aborted in [false, true] {
        let (_d, mut s) = store(100.0, 100.0);
        s.prepare_recipe_capture_authority().unwrap();
        let out = verdict(&mut s, &lost_entry(SHOT, aborted));
        assert_eq!(out, RecipeEntryWrite::Discarded);
        assert!(stored(&mut s, SHOT).is_none());
        assert_eq!(weight(&mut s, A), Some(100.0));
    }
}

#[test]
fn a_recovered_files_own_first_entry_lands_after_a_lost_ones() {
    for (_d, mut s) in recovered() {
        verdict(&mut s, &lost_entry(SHOT, false));
        let mut own = lost_entry("shot:own", false);
        own.checkpoint.stamp.authority = s.prepare_recipe_capture_authority().unwrap();
        own.component_debit = None;
        assert_eq!(verdict(&mut s, &own), RecipeEntryWrite::Written);
        assert!(stored(&mut s, "shot:own").unwrap().get("run").is_some());
    }
}

// ── Kills, backups, older files ────────────────────────────────────────────

#[test]
fn a_kill_around_the_write_leaves_both_the_row_and_its_debit_or_neither() {
    for point in [
        "upsert.row",
        "upsert.tags",
        "upsert.commit",
        "upsert.committed",
    ] {
        let (d, mut s) = store(100.0, 100.0);
        let id = s.bags().unwrap().unwrap().id;
        let sent = RowIn::new(new(SHOT, A, 18.0).to_string());
        s.faults().fail_at(point, 0);
        assert!(s.upsert(std::slice::from_ref(&sent)).is_err(), "{point}");
        let landed = stored(&mut s, SHOT).is_some();
        assert_eq!(landed, point == "upsert.committed");
        let left = if landed { 82.0 } else { 100.0 };
        assert_eq!(weight(&mut s, A), Some(left), "{point}");
        drop(s);
        let mut s = reopen(&file(&d, "test.db"));
        s.reconcile_bags(&library(Some(&id), &[bag(A, 100.0, 250.0)]))
            .unwrap();
        s.upsert(&[sent]).unwrap();
        assert_eq!(weight(&mut s, A), Some(82.0), "{point}");
    }
}

#[test]
fn a_kill_around_the_reconcile_loses_nothing() {
    let theirs = library(None, &[bag(A, 100.0, 250.0)]);
    for point in ["bags.commit", "bags.committed"] {
        let d = dir();
        let mut s = create(&file(&d, "test.db"));
        s.faults().fail_at(point, 0);
        assert!(s.reconcile_bags(&theirs).is_err(), "{point}");
        let shot = RowIn::new(new(SHOT, A, 18.0).to_string());
        assert_eq!(
            s.upsert(std::slice::from_ref(&shot)),
            Err(StoreError::BagsNotReady),
            "{point}"
        );
        s.reconcile_bags(&theirs).unwrap();
        s.upsert(&[shot]).unwrap();
        assert_eq!(weight(&mut s, A), Some(82.0), "{point}");
    }
}

#[test]
fn a_refused_write_takes_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    let rows = vec![RowIn::new(new(SHOT, A, 18.0).to_string()), RowIn::new("[]")];
    let out = s.apply("tab", 1, 0, &Write::Upsert(rows)).unwrap();
    assert!(matches!(out, Applied::Refused { .. }));
    assert_eq!(weights(&mut s), (100.0, 100.0));
    // The next one's answer says only what it did itself.
    let debit = Write::AddDebit {
        shot_id: SHOT.into(),
        bean_id: Some(B.into()),
        dose_g: Some(18.0),
    };
    let Applied::Done(w) = s.apply("tab", 2, 0, &debit).unwrap() else {
        panic!("applies")
    };
    assert_eq!(w.bags.bags, vec![bag(B, 82.0, 250.0)]);
    assert!(matches!(
        s.apply("tab", 2, 0, &debit),
        Ok(Applied::AlreadyApplied { last: 2 })
    ));
}

#[test]
fn a_backups_weights_are_from_the_moment_its_rows_are() {
    let (_d, mut s) = store(100.0, 100.0);
    put(&mut s, &new(SHOT, A, 18.0));
    let walk = s.portable_export_begin().unwrap();
    put(&mut s, &new("shot:2", A, 18.0));
    let cut = Some(vec![bag(A, 82.0, 250.0), bag(B, 100.0, 250.0)]);
    assert_eq!(s.export_next(walk.token, 10).unwrap().len(), 1);
    assert_eq!(s.portable_export_bags(walk.token).unwrap(), cut);
    s.export_end(walk.token).unwrap();
    assert_eq!(
        s.portable_export_bags(walk.token),
        Err(StoreError::UnknownWalk(walk.token))
    );
}

#[test]
fn a_file_of_schema_3_gains_the_tables_and_keeps_every_row() {
    let d = dir();
    let p = file(&d, "test.db");
    let mut s = create(&p);
    let mut v = plain(SHOT, Some(A), Some(18.0));
    v["bagDebit"] = json!(18.0);
    put(&mut s, &v);
    let seq = s.write_seq();
    s.close().unwrap();
    let c = common::raw_conn(&p);
    c.execute_batch(
        "DROP TABLE bag_weight; DROP TABLE shot_debit;
         UPDATE meta SET value = '3' WHERE key = 'schema_v';",
    )
    .unwrap();
    drop(c);
    let mut s = reopen(&p);
    let info = s.info();
    assert_eq!(
        (info.schema_v, info.min_reader_v, info.min_writer_v),
        (4, 3, 3),
        "an older build of schema 3 still opens it"
    );
    assert_eq!(s.write_seq(), seq);
    assert_eq!(s.get(&[SHOT.into()]).unwrap()[0].row_json, v.to_string());
    s.reconcile_bags(&library(None, &[bag(A, 82.0, 250.0)]))
        .unwrap();
    put(&mut s, &edit(SHOT, Some(A), Some(8.0)));
    assert_eq!(weight(&mut s, A), Some(92.0));
}

/// A closed run with `SHOT` and a steam, and the shot's row, which takes its
/// 18 g from A.
fn shot_in_a_run(s: &mut Store) {
    s.put_run(
        &json!({"id":"run:example","recipeId":"recipe:example","recipeName":"Example drink",
            "startedAt":10,"endedAt":2_000,"updatedAt":2_000,"status":"complete",
            "recipe":{"v":1,"id":"recipe:example","name":"Example drink","createdAt":1,"updatedAt":1,
                "steps":[{"id":"s_shot","kind":"shot","profile":{"type":"profile","id":"p","name":"Example profile"}},
                    {"id":"s_steam","kind":"steam","milkG":130}]},
            "parts":[{"kind":"shot","stepId":"s_shot","status":"done","shotId":SHOT},
                {"kind":"steam","stepId":"s_steam","status":"done","ranS":30.0}]})
        .to_string(),
    )
    .unwrap();
    let mut v = new(SHOT, A, 18.0);
    v["recipeName"] = json!("Example drink");
    v["run"] = json!({"runId":"run:example","stepId":"s_shot","stepNo":1,"stepCount":2});
    put(s, &v);
    assert_eq!(weights(s), (82.0, 100.0));
}

#[test]
fn taking_a_shot_out_of_its_run_and_back_moves_no_coffee() {
    let (_d, mut s) = store(100.0, 100.0);
    shot_in_a_run(&mut s);
    let before = stored(&mut s, SHOT);
    for at in [3_000, 5_000] {
        let out = s.detach_from_run(SHOT, at).unwrap();
        // The run gets a row of its own for the steam: it takes nothing.
        assert_eq!(out.change.upserted.len(), 2);
        assert!(out.bags.bags.is_empty());
        assert_eq!(weights(&mut s), (82.0, 100.0));
        assert_eq!(debit(&mut s, SHOT), Some(18.0));
        let back = s.reattach_to_run("run:example", SHOT, at + 1_000).unwrap();
        assert_eq!(back.change.deleted.len(), 1);
        assert!(back.bags.bags.is_empty());
        assert_eq!(weights(&mut s), (82.0, 100.0));
        assert_eq!(stored(&mut s, SHOT), before);
    }
}

#[test]
fn an_edit_while_the_shot_is_out_of_its_run_is_charged_once_and_kept_by_undo() {
    let (_d, mut s) = store(100.0, 100.0);
    shot_in_a_run(&mut s);
    s.detach_from_run(SHOT, 3_000).unwrap();
    // Another bag and a larger dose, as the editor saves it.
    let mut v = stored(&mut s, SHOT).unwrap();
    v["bean"]["beanId"] = json!(B);
    v["metadata"]["dose"] = json!(20.0);
    put(&mut s, &taking(v, "edit", None));
    assert_eq!(weights(&mut s), (100.0, 80.0));
    s.reattach_to_run("run:example", SHOT, 4_000).unwrap();
    assert_eq!(weights(&mut s), (100.0, 80.0));
    assert_eq!(debit(&mut s, SHOT), Some(20.0));
    let row = stored(&mut s, SHOT).unwrap();
    assert_eq!(row["bean"]["beanId"], json!(B));
    assert_eq!(row["run"]["runId"], json!("run:example"));
    // In its run again, a smaller dose gives back the difference only.
    let mut v = row;
    v["metadata"]["dose"] = json!(18.0);
    put(&mut s, &taking(v, "edit", None));
    assert_eq!(weights(&mut s), (100.0, 82.0));
}

#[test]
fn a_shot_deleted_while_out_of_its_run_stays_paid_and_its_undo_moves_nothing() {
    let (_d, mut s) = store(100.0, 100.0);
    shot_in_a_run(&mut s);
    s.detach_from_run(SHOT, 3_000).unwrap();
    s.delete(&[SHOT.into()]).unwrap();
    let refused = s.reattach_to_run("run:example", SHOT, 4_000);
    assert!(matches!(refused, Err(StoreError::Refused(_))));
    assert_eq!(weights(&mut s), (82.0, 100.0));
    assert_eq!(receipts(&s), [receipt(Some(A), Some(18.0))]);
}
