//! The shot to match, and the shots that can be behind the graph.

mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, merge, reopen, row, rows_in};
use de1_domain::ShotPair;
use de1_history::store::{Applied, Heavy, OpenOptions, RestoreRun, Role, Store, StoreError, Write};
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

/// The ids with the mark, sorted; each must be pinned.
fn marks(s: &mut Store) -> Vec<String> {
    let mut out = Vec::new();
    for (id, raw) in common::stored_rows(s) {
        let v: Value = serde_json::from_str(&raw).unwrap();
        if v["matchMark"] == true {
            assert_eq!(v["pinned"], true, "{id}");
            out.push(id);
        }
    }
    out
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
    assert_eq!(w.change.upserted, ["a", "b"], "the app reloads both");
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
    for at in ["mark.cleared", "mark.commit"] {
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
                json!({ "pinned": true, "matchMark": true, "deletedAt": 9 }),
            )]))),
        }
        assert!(marks(&mut s).is_empty(), "{gone}");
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
        shot(
            "a",
            1,
            json!({ "pinned": true, "matchMark": true, "nextPlan": "finer" }),
        ),
        shot("b", 2, json!({ "pinned": true, "nextPlan": "coarser" })),
    ]))
    .unwrap();
    assert_eq!(marks(&mut s), ["b"]);
    assert_eq!(stored(&mut s, "b")["nextPlan"], "coarser");
}

#[test]
fn an_edit_from_before_the_mark_keeps_it_and_its_pin() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[shot("a", 1, json!({}))])).unwrap();
    s.mark_to_match("a", true).unwrap();
    let old = || rows_in(&[shot("a", 1, json!({ "nextPlan": "finer" }))]);
    s.upsert(&old()).unwrap();
    assert_eq!(marks(&mut s), ["a"]);
    assert_eq!(pinned(&s), ["a"], "the column too");
    assert_eq!(stored(&mut s, "a")["nextPlan"], "finer");

    // A restore's row with no run to go by (an older journal), and a Merge's.
    let merge = RestoreRun {
        begin_seq: s.restore_begin().unwrap(),
        replace: false,
    };
    for run in [None, Some(merge)] {
        s.restore_batch(&old(), run).unwrap();
        assert_eq!(marks(&mut s), ["a"]);
    }

    // With the mark off, the pin is as any shot's.
    s.mark_to_match("a", false).unwrap();
    s.upsert(&old()).unwrap();
    assert_eq!(stored(&mut s, "a").get("pinned"), None);
}

#[test]
fn a_flag_an_older_build_left_on_an_unpinned_shot_is_no_mark() {
    let d = dir();
    let path = file(&d, "h.db");
    let mut s = create(&path);
    s.upsert(&rows_in(&[shot("a", 1, json!({}))])).unwrap();
    let left = |s: &mut Store| {
        s.mark_to_match("a", true).unwrap();
        // What that build does: the pin goes, a field it doesn't know stays.
        common::raw_conn(&path)
            .execute_batch(
                "UPDATE shot SET pinned = 0, row_json = json_remove(row_json, '$.pinned')",
            )
            .unwrap();
        assert_eq!(stored(s, "a")["matchMark"], true);
        assert_eq!(behind(s, &pair()).0, None);
    };
    left(&mut s);
    s.mark_to_match("a", true).unwrap();
    assert_eq!(behind(&mut s, &pair()).0, some("a"), "marked again");

    left(&mut s);
    let pin = json!({ "pinned": true, "matchMark": true });
    s.upsert(&rows_in(&[shot("a", 1, pin)])).unwrap();
    assert!(
        marks(&mut s).is_empty(),
        "a pin alone doesn't bring it back"
    );
    assert_eq!(pinned(&s), ["a"]);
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
fn a_renamed_coffee_takes_its_mark_along_and_two_made_one_keep_the_newest() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let two = json!({ "bean": { "beanId": "bag-2", "name": "Ember", "roasterName": "Moss" } });
    s.upsert(&rows_in(&[shot("a", 1, json!({})), shot("b", 2, two)]))
        .unwrap();
    s.mark_to_match("b", true).unwrap();
    s.mark_to_match("a", true).unwrap();
    let live = |beans: Vec<LiveBean>| Live {
        beans,
        ..Live::default()
    };
    s.set_live(&live(vec![bean("bag-1", "Halo 2"), bean("bag-2", "Ember")]))
        .unwrap();
    let renamed = ShotPair {
        bean_name: Some("Halo 2".into()),
        ..pair()
    };
    assert_eq!(behind(&mut s, &renamed).0, some("a"));
    assert_eq!(marks(&mut s), ["a", "b"]);

    let change = s
        .set_live(&live(vec![bean("bag-1", "Ember"), bean("bag-2", "Ember")]))
        .unwrap();
    assert_eq!(
        change.upserted,
        ["a"],
        "the app reloads the one that lost it"
    );
    assert_eq!(marks(&mut s), ["b"]);

    // An edit that moves a marked shot onto a pair with a mark gives way.
    let three = json!({ "pinned": true, "bean": { "beanId": "bag-3", "name": "Third" } });
    s.upsert(&rows_in(&[shot("c", 3, three)])).unwrap();
    s.mark_to_match("c", true).unwrap();
    s.upsert(&rows_in(&[shot(
        "c",
        3,
        json!({ "pinned": true, "matchMark": true }),
    )]))
    .unwrap();
    assert_eq!(marks(&mut s), ["b"]);
}

/// A backup's rows: `a` marked, and `n`, marked, on another profile.
fn backup() -> Vec<String> {
    let on = json!({ "pinned": true, "matchMark": true });
    let mut n = on.clone();
    merge(&mut n, json!({ "profileId": "p2" }));
    vec![shot("a", 1, on), shot("b", 2, json!({})), shot("n", 3, n)]
}

#[test]
fn a_merge_keeps_this_devices_mark_and_adds_the_backups_where_there_is_none() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[shot("b", 2, json!({}))])).unwrap();
    s.mark_to_match("b", true).unwrap();
    let run = RestoreRun {
        begin_seq: s.restore_begin().unwrap(),
        replace: false,
    };
    // A Merge writes only the rows that aren't here.
    let all = backup();
    let new = [all[0].clone(), all[2].clone()];
    s.restore_batch(&rows_in(&new), Some(run)).unwrap();
    assert_eq!(marks(&mut s), ["b", "n"]);

    // The same id: this device's choice stays, a cleared mark too.
    s.mark_to_match("n", false).unwrap();
    s.restore_batch(&rows_in(&new), Some(run)).unwrap();
    assert_eq!(marks(&mut s), ["b"]);
}

#[test]
fn a_replace_takes_the_backups_marks_and_an_older_backup_has_none() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let mine = [shot("b", 2, json!({})), shot("z", 9, json!({}))];
    for local in ["b", "z"] {
        s.upsert(&rows_in(&mine)).unwrap();
        s.mark_to_match(local, true).unwrap();
        let run = RestoreRun {
            begin_seq: s.restore_begin().unwrap(),
            replace: true,
        };
        s.restore_batch(&rows_in(&backup()), Some(run)).unwrap();
        assert_eq!(marks(&mut s), ["a", "n"], "over {local}, here before");
    }
    let old = [
        shot("a", 1, json!({ "pinned": true })),
        shot("n", 3, json!({ "profileId": "p2" })),
    ];
    let run = RestoreRun {
        begin_seq: s.restore_begin().unwrap(),
        replace: true,
    };
    s.restore_batch(&rows_in(&old), Some(run)).unwrap();
    assert!(marks(&mut s).is_empty());
}

#[test]
fn two_marks_for_one_pair_in_a_backup_settle_the_same_in_any_order() {
    let on = json!({ "pinned": true, "matchMark": true });
    let two = [shot("a", 1, on.clone()), shot("b", 2, on.clone())];
    for replace in [false, true] {
        for order in [[0, 1], [1, 0]] {
            for batch in [1, 2] {
                let d = dir();
                let mut s = create(&file(&d, "h.db"));
                let run = RestoreRun {
                    begin_seq: s.restore_begin().unwrap(),
                    replace,
                };
                let rows = order.map(|i| two[i].clone());
                for part in rows.chunks(batch) {
                    s.restore_batch(&rows_in(part), Some(run)).unwrap();
                }
                assert_eq!(marks(&mut s), ["b"], "{replace} {order:?} {batch}");
            }
        }
    }
}

#[test]
fn the_backups_newest_mark_wins_whatever_is_here_already() {
    let on = json!({ "pinned": true, "matchMark": true });
    let two = [shot("a", 1, on.clone()), shot("b", 2, on.clone())];
    // Replace: `b` is here, marked, exactly as in the backup.
    // Merge: `a` was deleted here, and comes back.
    for replace in [true, false] {
        for order in [[0, 1], [1, 0]] {
            let d = dir();
            let path = file(&d, "h.db");
            let mut s = create(&path);
            if replace {
                s.upsert(&rows_in(&[two[1].clone()])).unwrap();
                assert_eq!(marks(&mut s), ["b"]);
            } else {
                let gone = shot("a", 1, json!({ "deletedAt": 5 }));
                s.upsert(&rows_in(&[gone])).unwrap();
            }
            let run = RestoreRun {
                begin_seq: s.restore_begin().unwrap(),
                replace,
            };
            for i in order {
                s.restore_batch(&rows_in(&[two[i].clone()]), Some(run))
                    .unwrap();
                // What is left of a restore runs after a restart.
                drop(s);
                s = reopen(&path);
            }
            assert_eq!(marks(&mut s), ["b"], "{replace} {order:?}");
        }
    }
}

#[test]
fn what_is_left_of_a_replace_never_beats_a_later_choice() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    let on = json!({ "pinned": true, "matchMark": true });
    s.upsert(&rows_in(&[
        shot("old", 1, on.clone()),
        shot("mine", 2, json!({})),
    ]))
    .unwrap();
    let run = RestoreRun {
        begin_seq: s.restore_begin().unwrap(),
        replace: true,
    };
    s.mark_to_match("mine", true).unwrap();
    let theirs = rows_in(&[shot("theirs", 9, on)]);
    s.restore_batch(&theirs, Some(run)).unwrap();
    assert_eq!(marks(&mut s), ["mine"]);

    // Nor the marks of a restore that began later.
    let later = RestoreRun {
        begin_seq: s.restore_begin().unwrap(),
        replace: true,
    };
    s.restore_batch(&theirs, Some(later)).unwrap();
    assert_eq!(marks(&mut s), ["theirs"]);
    let left = shot("old", 99, json!({ "pinned": true, "matchMark": true }));
    s.restore_batch(&rows_in(&[left]), Some(run)).unwrap();
    assert_eq!(marks(&mut s), ["theirs"]);
}

#[test]
fn a_mark_without_its_pin_is_no_mark_and_an_undone_delete_brings_it_back_if_free() {
    let d = dir();
    let mut s = create(&file(&d, "h.db"));
    s.upsert(&rows_in(&[shot("a", 1, json!({ "matchMark": true }))]))
        .unwrap();
    assert!(marks(&mut s).is_empty());
    s.mark_to_match("a", true).unwrap();
    let was = stored(&mut s, "a").to_string();
    s.delete(&["a".to_owned()]).unwrap();
    s.upsert(&rows_in(std::slice::from_ref(&was))).unwrap();
    assert_eq!(marks(&mut s), ["a"]);
    s.delete(&["a".to_owned()]).unwrap();
    s.upsert(&rows_in(&[shot("b", 2, json!({}))])).unwrap();
    s.mark_to_match("b", true).unwrap();
    s.upsert(&rows_in(&[was])).unwrap();
    assert_eq!(marks(&mut s), ["b"]);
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
    let raw = shot("a", 1, json!({ "matchMark": true }));
    index.upsert(&rows_in(std::slice::from_ref(&raw))).unwrap();
    assert_eq!(common::stored_rows(&index)[0].1, raw);
    assert!(index.mark_to_match("a", false).is_err());
}
