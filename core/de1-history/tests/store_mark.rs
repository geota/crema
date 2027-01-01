//! The shot to match, and the shots that can be behind the graph.

mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use std::path::Path;

use common::{create, dir, file, merge, reopen, row, rows_in};
use de1_domain::ShotPair;
use de1_history::store::{Applied, Heavy, OpenOptions, Role, Store, StoreError, Write};
use de1_history::{Live, LiveBean};
use serde_json::{Value, json};

fn sample(ms: u64) -> Value {
    json!({
        "elapsed": ms,
        "sample": {
            "sampleTime": 0, "groupPressure": 9.0, "groupFlow": 2.0, "headTemp": 92.0,
            "mixTemp": 90.0, "setMixTemp": 92.0, "setHeadTemp": 92.0,
            "setGroupPressure": 9.0, "setGroupFlow": 0.0, "frameNumber": 1, "steamTemp": 0.0
        },
        "scaleWeight": 20.0
    })
}

/// A shot of bag `bag` of coffee `name`, on profile `p1`, as the core writes
/// it: its samples in the row, and no summary.
fn shot(id: &str, at: i64, extra: Value) -> String {
    let mut v: Value = serde_json::from_str(&row(
        id,
        at,
        json!({
            "profileId": "p1",
            "bean": { "beanId": "bag-1", "name": "Halo", "roasterName": "Moss" },
            "record": { "samples": [sample(0), sample(100)] }
        }),
    ))
    .unwrap();
    v.as_object_mut().unwrap().remove("summary");
    merge(&mut v, extra);
    v.to_string()
}

fn pair() -> ShotPair {
    ShotPair {
        profile_id: "p1".into(),
        bean_id: Some("bag-1".into()),
        bean_name: Some("Halo".into()),
        roaster_name: Some("Moss".into()),
    }
}

fn stored(s: &mut Store, id: &str) -> Value {
    serde_json::from_str(&s.get(&[id.to_owned()]).unwrap()[0].row_json).unwrap()
}

/// The shots to match, sorted; each must be pinned.
fn marks(s: &mut Store) -> Vec<String> {
    let mut out = s.match_marks().unwrap();
    out.sort();
    for id in &out {
        assert_eq!(stored(s, id)["pinned"], true, "{id}");
    }
    out
}

/// The whole set, the ids that don't count too.
fn set(s: &mut Store) -> Vec<String> {
    s.marked_ids().unwrap()
}

/// What another build does to the file at `path`, with no store open on it:
/// on wasm a second connection's write isn't seen by an open one.
fn elsewhere(s: Store, path: &Path, sql: &str) -> Store {
    drop(s);
    common::raw_conn(path).execute_batch(sql).unwrap();
    reopen(path)
}

const UNPIN: &str = "UPDATE shot SET pinned = 0, row_json = json_remove(row_json, '$.pinned')";

/// The coffee of `pair()`'s bag and another's, made one.
fn one_coffee() -> Live {
    Live {
        beans: vec![bean("bag-1", "Ember"), bean("bag-2", "Ember")],
        ..Live::default()
    }
}

/// `a` and `b` of two coffees, both marked, then made one coffee.
fn two_met(path: &Path) -> Store {
    let mut s = create(path);
    let two = json!({ "bean": { "beanId": "bag-2", "name": "Ember", "roasterName": "Moss" } });
    s.upsert(&rows_in(&[shot("a", 1, json!({})), shot("b", 2, two)]))
        .unwrap();
    s.mark_to_match("b", true).unwrap();
    s.mark_to_match("a", true).unwrap();
    assert_eq!(marks(&mut s), ["a", "b"]);
    let change = s.set_live(&one_coffee()).unwrap();
    assert!(change.kinds.marks && change.upserted.is_empty());
    s
}

/// The ids the `pinned` column has, sorted.
fn pinned(s: &Store) -> Vec<String> {
    let mut q = s
        .raw()
        .prepare("SELECT id FROM shot WHERE pinned = 1 ORDER BY id")
        .unwrap();
    let ids = q.query_map([], |r| r.get(0)).unwrap();
    ids.map(Result::unwrap).collect()
}

/// The ids behind the graph for `p`: the marked one and the last one.
fn behind(s: &mut Store, p: &ShotPair) -> (Option<String>, Option<String>) {
    let b = s.shots_behind(p).unwrap();
    (b.marked.map(|m| m.id), b.last.map(|m| m.id))
}

fn some(id: &str) -> Option<String> {
    Some(id.to_owned())
}

fn bean(id: &str, name: &str) -> LiveBean {
    LiveBean {
        bean_id: id.into(),
        name: name.into(),
        roaster: Some("Moss".into()),
        ..LiveBean::default()
    }
}

#[test]
fn a_mark_moves_to_the_new_shot_and_both_stay_pinned() {
    let d = dir();
    let path = file(&d, "h.db");
    let mut s = create(&path);
    s.upsert(&rows_in(&[
        shot("a", 1, json!({})),
        shot("b", 2, json!({ "metadata": { "rating": 5 } })),
    ]))
    .unwrap();
    assert_eq!(
        behind(&mut s, &pair()),
        (None, some("b")),
        "a rating never marks"
    );

    let w = s.mark_to_match("a", true).unwrap();
    assert_eq!(w.change.upserted, ["a"]);
    assert_eq!(behind(&mut s, &pair()), (some("a"), some("b")));

    let w = s.mark_to_match("b", true).unwrap();
    assert_eq!(w.change.upserted, ["b"], "no other row is written");
    assert!(w.change.kinds.marks);
    assert_eq!(marks(&mut s), ["b"]);
    assert_eq!(stored(&mut s, "a")["pinned"], true);

    let before = s.write_seq();
    s.mark_to_match("b", true).unwrap();
    assert_eq!(s.write_seq(), before, "marked already");

    drop(s);
    let mut s = reopen(&path);
    s.mark_to_match("b", false).unwrap();
    assert_eq!(behind(&mut s, &pair()), (None, some("b")));
    assert!(marks(&mut s).is_empty(), "the older mark never comes back");
    assert_eq!(stored(&mut s, "b")["pinned"], true, "the pin stays");
}

#[test]
fn a_mark_that_fails_half_way_changes_nothing() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[
        shot("a", 1, json!({})),
        shot("b", 2, json!({})),
    ]))
    .unwrap();
    s.mark_to_match("a", true).unwrap();
    for at in ["mark.set", "mark.commit"] {
        s.faults().fail_at(at, 0);
        assert!(s.mark_to_match("b", true).is_err(), "{at}");
        assert_eq!(marks(&mut s), ["a"], "{at}");
        assert_eq!(stored(&mut s, "b").get("pinned"), None, "{at}");
    }
}

#[test]
fn deleting_or_unpinning_the_marked_shot_leaves_none() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let all = [shot("a", 1, json!({})), shot("b", 2, json!({}))];
    for gone in 0..3 {
        s.upsert(&rows_in(&all)).unwrap();
        s.mark_to_match("a", true).unwrap();
        s.mark_to_match("b", true).unwrap();
        match gone {
            0 => drop(s.delete(&["b".to_owned()]).unwrap()),
            1 => {
                let w = s.unpin("b").unwrap();
                assert_eq!(w.change.upserted, ["b"]);
                assert_eq!(stored(&mut s, "b").get("pinned"), None);
                assert_eq!(pinned(&s), ["a"], "the column too");
            }
            _ => drop(s.upsert(&rows_in(&[shot(
                "b",
                2,
                json!({ "pinned": true, "deletedAt": 9 }),
            )]))),
        }
        assert!(set(&mut s).is_empty(), "{gone}");
        assert_eq!(behind(&mut s, &pair()).0, None, "{gone}");
    }
}

#[test]
fn an_edit_from_an_older_copy_neither_drops_nor_brings_back_a_mark() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[
        shot("a", 1, json!({})),
        shot("b", 2, json!({})),
    ]))
    .unwrap();
    s.mark_to_match("a", true).unwrap();
    s.mark_to_match("b", true).unwrap();
    // `a` from when it had the mark, `b` from before it got one.
    s.upsert(&rows_in(&[
        shot("a", 1, json!({ "pinned": true, "nextPlan": "finer" })),
        shot("b", 2, json!({ "nextPlan": "coarser" })),
    ]))
    .unwrap();
    assert_eq!(set(&mut s), ["b"]);
    assert_eq!(pinned(&s), ["a", "b"], "the column too");
    assert_eq!(stored(&mut s, "b")["nextPlan"], "coarser");
    s.restore_batch(&rows_in(&[shot("b", 2, json!({}))]))
        .unwrap();
    assert_eq!(marks(&mut s), ["b"]);

    // With the mark off, the pin is as any shot's.
    s.mark_to_match("b", false).unwrap();
    s.upsert(&rows_in(&[shot("b", 2, json!({}))])).unwrap();
    assert_eq!(pinned(&s), ["a"]);
}

#[test]
fn a_shot_an_older_build_unpinned_or_deleted_is_not_marked_again_by_itself() {
    let d = dir();
    let path = file(&d, "h.db");
    let mut s = create(&path);
    let pin = || rows_in(&[shot("a", 1, json!({ "pinned": true }))]);
    s.upsert(&pin()).unwrap();
    s.mark_to_match("a", true).unwrap();
    s = elsewhere(s, &path, UNPIN);
    assert_eq!(behind(&mut s, &pair()).0, None);
    // A note saved there or here, with the pin still off.
    s.upsert(&rows_in(&[shot("a", 1, json!({ "nextPlan": "finer" }))]))
        .unwrap();
    assert!(marks(&mut s).is_empty() && pinned(&s).is_empty());
    s.upsert(&pin()).unwrap();
    assert!(set(&mut s).is_empty(), "a pin alone doesn't mark");
    assert_eq!(pinned(&s), ["a"]);

    s.mark_to_match("a", true).unwrap();
    s = elsewhere(s, &path, UNPIN);
    let again = s.mark_to_match("a", true).unwrap();
    assert!(
        again.change.kinds.marks,
        "the set is the same, the match isn't"
    );
    assert_eq!(behind(&mut s, &pair()).0, some("a"), "marked again");

    s = elsewhere(s, &path, "DELETE FROM shot");
    assert_eq!(set(&mut s), ["a"]);
    s.upsert(&pin()).unwrap();
    assert!(set(&mut s).is_empty(), "a shot brought back has no mark");
}

#[test]
fn an_id_that_doesnt_count_goes_at_the_next_choice() {
    let d = dir();
    let path = file(&d, "h.db");
    let mut s = create(&path);
    let other = json!({ "profileId": "p2" });
    s.upsert(&rows_in(&[shot("a", 1, json!({})), shot("b", 2, other)]))
        .unwrap();
    s.mark_to_match("a", true).unwrap();
    s = elsewhere(s, &path, UNPIN);
    s.mark_to_match("b", true).unwrap();
    assert_eq!(set(&mut s), ["b"]);
}

#[test]
fn a_profile_kept_beside_the_row_says_it_is_a_pour_over() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let mut rows = rows_in(&[shot("a", 1, json!({})), shot("f", 2, json!({}))]);
    rows[1].heavy = Some(Heavy {
        profile_json: Some(json!({ "beverage_type": "pourover" }).to_string()),
        brew_series_json: None,
    });
    s.upsert(&rows).unwrap();
    assert!(s.mark_to_match("f", true).is_err());
    assert_eq!(behind(&mut s, &pair()), (None, some("a")));
}

#[test]
fn each_coffee_and_profile_has_its_own() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let bag = |id: &str, name: &str| json!({ "bean": { "beanId": id, "name": name } });
    s.upsert(&rows_in(&[
        shot("a", 1, json!({})),
        shot("other-bag", 2, bag("bag-2", "  HALO ")),
        shot("other-coffee", 3, bag("bag-3", "Ember")),
        shot("other-profile", 4, json!({ "profileId": "p2" })),
        shot("no-bag", 5, json!({ "bean": null })),
    ]))
    .unwrap();
    for id in ["a", "other-coffee", "other-profile", "no-bag"] {
        s.mark_to_match(id, true).unwrap();
    }
    assert_eq!(
        marks(&mut s),
        ["a", "no-bag", "other-coffee", "other-profile"]
    );
    assert_eq!(
        behind(&mut s, &pair()),
        (some("a"), some("other-bag")),
        "another bag of the coffee counts, another coffee or profile doesn't"
    );
    let none = ShotPair {
        bean_id: None,
        bean_name: None,
        roaster_name: None,
        ..pair()
    };
    assert_eq!(behind(&mut s, &none), (some("no-bag"), some("no-bag")));

    s.mark_to_match("other-bag", true).unwrap();
    assert_eq!(behind(&mut s, &pair()).0, some("other-bag"));
    let unknown = ShotPair {
        profile_id: " ".into(),
        ..pair()
    };
    assert_eq!(behind(&mut s, &unknown), (None, None));
}

#[test]
fn a_shot_that_cant_be_drawn_is_never_marked_or_last() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let odd = [
        ("brew", json!({ "brewMethod": "pourover" })),
        ("run", json!({ "runOnly": true })),
        ("replay", json!({ "replay": true })),
        ("bare", json!({ "record": { "samples": [] } })),
        ("no-profile", json!({ "profileId": null })),
        (
            "filter",
            json!({ "profile": { "beverage_type": "pourover" } }),
        ),
        (
            "light-filter",
            json!({ "record": { "samples": [] }, "summary": { "sampleCount": 90, "pourover": true } }),
        ),
    ];
    let mut rows = vec![shot("a", 1, json!({}))];
    rows.extend(
        odd.iter()
            .zip(10..)
            .map(|((id, x), at)| shot(id, at, x.clone())),
    );
    rows.push(shot("dead", 99, json!({ "deletedAt": 100 })));
    s.upsert(&rows_in(&rows)).unwrap();
    for id in odd.iter().map(|(id, _)| *id).chain(["dead", "nowhere"]) {
        assert!(
            matches!(s.mark_to_match(id, true), Err(StoreError::Refused(_))),
            "{id}"
        );
    }
    assert_eq!(behind(&mut s, &pair()), (None, some("a")));
}

#[test]
fn a_row_says_its_label_and_a_short_curve_or_leaves_it_to_the_app() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let long: Vec<Value> = (0..2_000).map(|i| sample(i * 100)).collect();
    s.upsert(&rows_in(&[shot(
        "a",
        7,
        json!({ "record": { "samples": long } }),
    )]))
    .unwrap();
    let last = s.shots_behind(&pair()).unwrap().last.unwrap();
    assert_eq!(
        (last.completed_at, last.yield_g, last.duration_ms),
        (7, Some(36.0), 30_000)
    );
    assert_eq!(last.points.len(), de1_domain::BEHIND_POINTS);
    assert_eq!(last.points.last().unwrap().t_ms, 199_900);

    // A light row: the web keeps its samples beside the store.
    let light = json!({ "record": { "samples": [] }, "summary": { "v": 1, "sampleCount": 90 } });
    s.upsert(&rows_in(&[shot("b", 8, light)])).unwrap();
    let last = s.shots_behind(&pair()).unwrap().last.unwrap();
    assert_eq!((last.id.as_str(), last.points.len()), ("b", 0));
}

#[test]
fn a_renamed_coffee_takes_its_mark_along() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[shot("a", 1, json!({}))])).unwrap();
    s.mark_to_match("a", true).unwrap();
    let live = Live {
        beans: vec![bean("bag-1", "Halo 2")],
        ..Live::default()
    };
    s.set_live(&live).unwrap();
    let renamed = ShotPair {
        bean_name: Some("Halo 2".into()),
        ..pair()
    };
    assert_eq!(behind(&mut s, &renamed).0, some("a"));
}

#[test]
fn of_two_that_meet_the_newest_is_the_one_and_no_choice_is_lost() {
    let d = dir();
    let path = file(&d, "h.db");
    let mut s = two_met(&path);
    assert_eq!(marks(&mut s), ["b"]);
    assert_eq!(behind(&mut s, &pair()).0, some("b"));
    drop(s);
    let mut s = reopen(&path);
    assert_eq!(set(&mut s), ["a", "b"], "opening the file takes none");
    // Apart again: each coffee has its own back.
    let apart = Live {
        beans: vec![bean("bag-1", "Halo"), bean("bag-2", "Ember")],
        ..Live::default()
    };
    s.set_live(&apart).unwrap();
    assert_eq!(marks(&mut s), ["a", "b"]);
}

#[test]
fn what_a_person_does_to_the_shot_to_match_brings_no_older_mark_back() {
    for act in 0..4 {
        let d = dir();
        let mut s = two_met(&file(&d, "h.db"));
        s.upsert(&rows_in(&[shot("c", 3, json!({}))])).unwrap();
        let left: &[&str] = match act {
            0 => {
                s.mark_to_match("b", false).unwrap();
                &[]
            }
            1 => {
                s.unpin("b").unwrap();
                &[]
            }
            2 => {
                s.delete(&["b".to_owned()]).unwrap();
                &[]
            }
            _ => {
                s.mark_to_match("c", true).unwrap();
                &["c"]
            }
        };
        assert_eq!(set(&mut s), left, "{act}");
        assert_eq!(stored(&mut s, "a")["pinned"], true, "{act}");
    }
}

#[test]
fn what_is_done_to_another_shot_leaves_the_mark() {
    for act in 0..3 {
        let d = dir();
        let mut s = two_met(&file(&d, "h.db"));
        s.upsert(&rows_in(&[shot("c", 3, json!({ "pinned": true }))]))
            .unwrap();
        // `a` met `b` and isn't the one; `c` never had a mark.
        for id in ["c", "a"] {
            match act {
                0 => drop(s.mark_to_match(id, false).unwrap()),
                1 => drop(s.unpin(id).unwrap()),
                _ => drop(s.delete(&[id.to_owned()]).unwrap()),
            }
            assert_eq!(marks(&mut s), ["b"], "{act} {id}");
        }
        assert_eq!(set(&mut s), ["b"], "{act}");
    }
}

#[test]
fn every_change_of_the_set_moves_the_sequence_and_says_so() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[
        shot("a", 1, json!({ "pinned": true })),
        shot("b", 2, json!({})),
    ]))
    .unwrap();
    let mut seq = s.write_seq();
    let mut moved = |s: &Store, w: de1_history::store::Written| {
        assert!(w.change.kinds.marks && s.write_seq() > seq);
        seq = s.write_seq();
    };
    // `a` is pinned already: no row changes, only the set.
    let w = s.mark_to_match("a", true).unwrap();
    assert!(w.change.upserted.is_empty());
    moved(&s, w);
    let w = s.mark_to_match("a", false).unwrap();
    moved(&s, w);
    let w = s.restore_marks(&["a".to_owned()], false).unwrap();
    moved(&s, w);
    let w = s.restore_marks(&[], true).unwrap();
    moved(&s, w);
    let w = s.copy_marks(&["a".to_owned()]).unwrap();
    moved(&s, w);
    let change = s.delete(&["a".to_owned()]).unwrap();
    assert!(change.kinds.marks);
    let change = s.delete(&["b".to_owned()]).unwrap();
    assert!(!change.kinds.marks, "no mark, no reread");
}

/// A backup's rows: `a` and `b` of one coffee, and `n` on another profile.
fn backup() -> Vec<String> {
    vec![
        shot("a", 1, json!({ "pinned": true })),
        shot("b", 2, json!({})),
        shot("n", 3, json!({ "profileId": "p2" })),
    ]
}

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn a_merge_keeps_this_devices_mark_and_adds_the_backups_where_there_is_none() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    // `n` is here already: a Merge doesn't write it, and its mark counts.
    let all = backup();
    s.upsert(&rows_in(&all[1..])).unwrap();
    s.mark_to_match("b", true).unwrap();
    for _again in 0..2 {
        s.restore_batch(&rows_in(&all[..1])).unwrap();
        s.restore_marks(&ids(&["a", "n", "refused"]), false)
            .unwrap();
        assert_eq!(set(&mut s), ["b", "n"]);
        assert_eq!(pinned(&s), ["a", "b", "n"]);
    }
    assert_eq!(stored(&mut s, "n")["profileId"], "p2");
}

#[test]
fn a_replace_takes_the_backups_marks_only() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let mine = [shot("b", 2, json!({})), shot("z", 9, json!({}))];
    for local in ["b", "z"] {
        s.upsert(&rows_in(&mine)).unwrap();
        s.mark_to_match(local, true).unwrap();
        for _again in 0..2 {
            s.restore_batch(&rows_in(&backup())).unwrap();
            s.restore_marks(&ids(&["a", "n"]), true).unwrap();
            assert_eq!(set(&mut s), ["a", "n"], "over {local}, here before");
        }
    }
    s.restore_marks(&[], true).unwrap();
    assert!(set(&mut s).is_empty(), "a backup with shots and no marks");
}

#[test]
fn a_restore_stopped_before_its_marks_loses_no_choice_and_finishes_the_same() {
    for replace in [false, true] {
        let d = dir();
        let path = file(&d, "h.db");
        let mut s = create(&path);
        s.upsert(&rows_in(&[shot("b", 2, json!({}))])).unwrap();
        s.mark_to_match("b", true).unwrap();
        s.restore_batch(&rows_in(&backup())).unwrap();
        for at in ["mark.set", "mark.commit"] {
            s.faults().fail_at(at, 0);
            assert!(s.restore_marks(&ids(&["a", "n"]), replace).is_err());
            assert_eq!(marks(&mut s), ["b"], "{at}");
        }
        drop(s);
        let mut s = reopen(&path);
        assert_eq!(marks(&mut s), ["b"]);
        s.restore_batch(&rows_in(&backup())).unwrap();
        s.restore_marks(&ids(&["a", "n"]), replace).unwrap();
        let want = if replace { ["a", "n"] } else { ["b", "n"] };
        assert_eq!(marks(&mut s), want);
    }
}

#[test]
fn two_of_a_backup_that_meet_settle_the_same_in_any_order() {
    // By the bags of the restored library, not the coffee in the rows.
    let other = json!({ "bean": { "beanId": "bag-2", "name": "Ember" } });
    let two = [shot("a", 1, json!({})), shot("b", 2, other)];
    for replace in [false, true] {
        for order in [[0, 1], [1, 0]] {
            let d = dir();
            let mut s = create(&file(&d, "h.db"));
            s.set_live(&one_coffee()).unwrap();
            for i in order {
                s.restore_batch(&rows_in(&[two[i].clone()])).unwrap();
            }
            let given = order.map(|i| ["a", "b"][i]);
            s.restore_marks(&ids(&given), replace).unwrap();
            assert_eq!(set(&mut s), ["b"], "{replace} {order:?}");
            assert_eq!(pinned(&s), ["b"]);
        }
    }
}

#[test]
fn a_copy_of_the_file_has_every_id_and_the_backup_the_shots_to_match() {
    let d = dir();
    let mut s = two_met(&file(&d, "h.db"));
    let walk = s.portable_export_begin().unwrap().token;
    s.mark_to_match("b", false).unwrap();
    assert_eq!(s.portable_export_marks(walk).unwrap(), ["b"], "at the cut");
    s.export_end(walk).unwrap();
    assert!(s.portable_export_marks(walk).is_err());

    let mut s = two_met(&file(&d, "from.db"));
    let all: Vec<String> = common::stored_rows(&s).into_iter().map(|r| r.1).collect();
    let mut copy = create(&file(&d, "copy.db"));
    copy.upsert(&rows_in(&all)).unwrap();
    copy.copy_marks(&set(&mut s)).unwrap();
    assert_eq!(set(&mut copy), ["a", "b"]);
    assert_eq!(marks(&mut copy), ["a", "b"]);
}

#[test]
fn a_tab_marks_in_its_write_order_and_an_index_keeps_its_rows() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[shot("a", 1, json!({}))])).unwrap();
    let mark = |id: &str| Write::MarkToMatch {
        shot_id: id.into(),
        on: true,
    };
    assert!(matches!(
        s.apply("tab", 1, 0, &mark("a")).unwrap(),
        Applied::Done(w) if w.change.upserted == ["a"]
    ));
    assert!(matches!(
        s.apply("tab", 2, 0, &mark("gone")).unwrap(),
        Applied::Refused { .. }
    ));
    let mut index = Store::open(file(&d, "i.db"), OpenOptions::new(Role::Index).create(1)).unwrap();
    let raw = shot("a", 1, json!({ "pinned": true }));
    index.upsert(&rows_in(std::slice::from_ref(&raw))).unwrap();
    assert_eq!(common::stored_rows(&index)[0].1, raw);
    assert!(index.mark_to_match("a", false).is_err());
}
