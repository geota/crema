//! Numbered recipe entries (X66): the core numbers every durable change
//! when it queues it, and the store writes them strictly in order, once.
//! A number already used is a no-op, one past the next waits, a refusal
//! sets the entry aside for good with its shots kept, and an entry from a
//! history that is gone is discarded with nothing kept.
mod common;

#[cfg(target_arch = "wasm32")]
use common::test;

use common::{create, dir, file, reopen};
use de1_domain::RunRef;
use de1_history::store::{
    CaptureAuthority, CaptureCheckpoint, CaptureRevision, OpenRunProjection, OwnedShot,
    RecipeCaptureCommit, RecipeCaptureLibraryEffects, RecipeEntryWrite, RowIn, Store,
};
use serde_json::{Value, json};

const RUN: &str = "run:example";
const SHOT: &str = "shot:example";
const OTHER_RUN: &str = "run:other";
const OTHER_SHOT: &str = "shot:other";

fn link(run: &str) -> RunRef {
    RunRef {
        run_id: run.into(),
        step_id: "s_shot".into(),
        step_no: 1,
        step_count: 2,
    }
}

fn row(id: &str, run: &str) -> RowIn {
    RowIn::new(
        json!({"formatVersion":1,"id":id,"completedAt":12,"recipeName":"Example drink","run":link(run),"record":{"duration":1000,"samples":[]}})
            .to_string(),
    )
}

fn stamp(authority: &CaptureAuthority, n: u64) -> CaptureRevision {
    CaptureRevision {
        authority: authority.clone(),
        lineage: "local-example".into(),
        revision: n,
    }
}

/// Entry `n`, built on `n - 1` as the core builds it from its own number.
fn numbered(
    authority: &CaptureAuthority,
    n: u64,
    mut c: RecipeCaptureCommit,
) -> RecipeCaptureCommit {
    c.checkpoint.stamp = stamp(authority, n);
    c.expected = (n > 1).then(|| stamp(authority, n - 1));
    c
}

/// Run `run` armed and owning shot `shot`.
fn active(run: &str, shot: &str) -> RecipeCaptureCommit {
    RecipeCaptureCommit {
        expected: None,
        checkpoint: CaptureCheckpoint {
            stamp: stamp(
                &CaptureAuthority {
                    generation: 0,
                    epoch: "unbound".into(),
                },
                1,
            ),
            open_run: Some(OpenRunProjection {
                run_id: run.into(),
                shots: vec![OwnedShot {
                    id: shot.into(),
                    link: link(run),
                }],
            }),
            session_json: json!({"v":1,"cup":{},"run":{"id":run}}).to_string(),
        },
        run_id: run.into(),
        rows: vec![row(shot, run)],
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

/// Run [`RUN`] closed, its shot done.
fn close() -> RecipeCaptureCommit {
    let mut c = active(RUN, SHOT);
    c.rows.clear();
    c.checkpoint.open_run = None;
    c.checkpoint.session_json = r#"{"v":1,"cup":{},"run":null}"#.into();
    c.closed_run_json = Some(json!({"id":RUN,"recipeId":"recipe:example","recipeName":"Example drink","startedAt":1,"endedAt":20,"updatedAt":20,"status":"complete","recipe":{"v":99},"parts":[{"kind":"shot","stepId":"s_shot","status":"done","shotId":SHOT},{"kind":"water","stepId":"s_water","status":"done"}]}).to_string());
    c
}

/// A checkpoint that changes no history: the ended run is still named.
fn checkpoint() -> RecipeCaptureCommit {
    let mut c = close();
    c.closed_run_json = None;
    c.session_only = true;
    c
}

/// What a reader sees: every row, the run, the checkpoint.
fn database(s: &mut Store) -> (Vec<String>, Option<String>, Option<CaptureCheckpoint>) {
    let mut rows: Vec<String> = s
        .get(&[SHOT.into(), OTHER_SHOT.into()])
        .unwrap()
        .into_iter()
        .map(|r| r.row_json)
        .collect();
    rows.sort();
    (
        rows,
        s.get_run(RUN).unwrap(),
        s.recipe_capture_checkpoint().unwrap(),
    )
}

fn write(s: &mut Store, c: &RecipeCaptureCommit) -> RecipeEntryWrite {
    s.write_recipe_entry(c).unwrap()
}

#[test]
fn entries_land_in_order_once_whatever_order_and_how_often_they_come() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let authority = s.prepare_recipe_capture_authority().unwrap();
    let entries = [
        numbered(&authority, 1, active(RUN, SHOT)),
        numbered(&authority, 2, close()),
        numbered(&authority, 3, checkpoint()),
    ];
    // Ahead of the store: waits, and writes nothing.
    for early in &entries[1..] {
        assert!(matches!(
            write(&mut s, early),
            RecipeEntryWrite::NotYet { .. }
        ));
    }
    assert_eq!(database(&mut s), (vec![], None, None));

    for entry in &entries {
        assert_eq!(write(&mut s, entry), RecipeEntryWrite::Written);
    }
    let landed = database(&mut s);
    assert_eq!(landed.0.len(), 1);
    assert!(landed.1.is_some());
    let seq = s.write_seq();
    // Every entry again, newest first and then in order: nothing changes.
    for entry in entries.iter().rev().chain(&entries) {
        assert_eq!(write(&mut s, entry), RecipeEntryWrite::AlreadyWritten);
    }
    assert_eq!(s.write_seq(), seq);
    assert_eq!(database(&mut s), landed);
}

#[test]
fn a_kill_around_the_write_leaves_it_whole_or_absent() {
    for (point, landed) in [("apply.commit", false), ("apply.committed", true)] {
        let d = dir();
        let p = file(&d, "test.db");
        let mut s = create(&p);
        let authority = s.prepare_recipe_capture_authority().unwrap();
        let first = numbered(&authority, 1, active(RUN, SHOT));
        s.faults().fail_at(point, 0);
        assert!(s.write_recipe_entry(&first).is_err(), "{point}");
        drop(s);
        let mut s = reopen(&p);
        assert_eq!(
            write(&mut s, &first),
            if landed {
                RecipeEntryWrite::AlreadyWritten
            } else {
                RecipeEntryWrite::Written
            },
            "{point}"
        );
        assert_eq!(database(&mut s).0.len(), 1, "{point}");
    }
}

#[test]
fn a_refused_entry_is_set_aside_with_its_shot_and_uses_up_its_number() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let authority = s.prepare_recipe_capture_authority().unwrap();
    let first = numbered(&authority, 1, active(RUN, SHOT));
    assert_eq!(write(&mut s, &first), RecipeEntryWrite::Written);
    let before = s.recipe_capture_checkpoint().unwrap().unwrap();

    // Another run's shot while this run is open: the store refuses it.
    let refused = numbered(&authority, 2, active(OTHER_RUN, OTHER_SHOT));
    let RecipeEntryWrite::SetAside { reason, plain } = write(&mut s, &refused) else {
        panic!("a verdict")
    };
    assert!(reason.contains("Close the previous active run"), "{reason}");
    let [part] = plain.parts.as_slice() else {
        panic!("its shot is kept")
    };
    // The shot is in History as a plain row, with no recipe.
    let kept = s.get(&[OTHER_SHOT.into()]).unwrap();
    let row: Value = serde_json::from_str(&kept[0].row_json).unwrap();
    assert_eq!(Some(kept[0].row_json.as_str()), part.row_json.as_deref());
    assert!(row.get("run").is_none() && row.get("recipeName").is_none());
    // Its number is used; the checkpoint is still the one before it.
    let after = s.recipe_capture_checkpoint().unwrap().unwrap();
    assert_eq!(after.stamp, refused.checkpoint.stamp);
    assert_eq!(
        (after.open_run, after.session_json),
        (before.open_run, before.session_json)
    );
    // It proves nothing for the recipe, and comes back as a no-op: a kill
    // before the inbox lets go of it doesn't block the consumer, as its
    // library effects settle with nothing (its plain debit went with the
    // verdict).
    assert!(!s.recipe_capture_committed(&refused).unwrap());
    let seq = s.write_seq();
    assert_eq!(write(&mut s, &refused), RecipeEntryWrite::AlreadyWritten);
    assert_eq!(s.write_seq(), seq);
    assert_eq!(
        s.recipe_entry_library_effects(&refused, None, &[]).unwrap(),
        RecipeCaptureLibraryEffects::NoChange
    );

    // The next number is not held up by it.
    assert_eq!(
        write(&mut s, &numbered(&authority, 3, close())),
        RecipeEntryWrite::Written
    );
    assert!(s.get_run(RUN).unwrap().is_some());
}

#[test]
fn an_entry_from_a_history_that_is_gone_is_discarded_with_nothing_kept() {
    let d = dir();
    let mut gone = create(&file(&d, "gone.db"));
    let old = gone.prepare_recipe_capture_authority().unwrap();
    // Erased and made again: a new identity, even at the same generation.
    let mut s = create(&file(&d, "test.db"));
    let authority = s.prepare_recipe_capture_authority().unwrap();
    assert_ne!(authority, old);
    for n in [1, 2] {
        let late = numbered(&old, n, active(RUN, SHOT));
        assert_eq!(write(&mut s, &late), RecipeEntryWrite::Discarded);
    }
    assert_eq!(database(&mut s), (vec![], None, None));
    // The new history's own first entry still lands.
    assert_eq!(
        write(&mut s, &numbered(&authority, 1, active(RUN, SHOT))),
        RecipeEntryWrite::Written
    );
}

#[test]
fn a_landed_entry_settles_its_library_effects_without_a_delivery_identity() {
    let d = dir();
    let mut s = create(&file(&d, "test.db"));
    let authority = s.prepare_recipe_capture_authority().unwrap();
    let first = numbered(&authority, 1, active(RUN, SHOT));
    let closed = numbered(&authority, 2, close());
    assert_eq!(write(&mut s, &first), RecipeEntryWrite::Written);
    assert!(matches!(
        s.recipe_entry_library_effects(&closed, None, &[]).unwrap(),
        RecipeCaptureLibraryEffects::Blocked { .. }
    ));
    assert_eq!(write(&mut s, &closed), RecipeEntryWrite::Written);
    assert_eq!(
        s.recipe_entry_library_effects(&closed, None, &[]).unwrap(),
        RecipeCaptureLibraryEffects::NoChange
    );
    // Another payload under the same number proves nothing.
    let mut other = closed.clone();
    other.checkpoint.session_json = r#"{"v":1,"cup":{},"run":null,"x":1}"#.into();
    assert!(matches!(
        s.recipe_entry_library_effects(&other, None, &[]).unwrap(),
        RecipeCaptureLibraryEffects::Blocked { .. }
    ));
}
