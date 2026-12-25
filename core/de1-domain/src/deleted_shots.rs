//! The deleted-shots ledger (#723): what keeps a deleted shot deleted when the
//! same file is imported again.
//!
//! An archive import mints fresh shot ids, so [`crate::imported_shot_plan`]
//! knows a shot by its dedupe key: its completion time to the second and its
//! bag's name (trimmed, any case). A shot deleted here has no row left to
//! match (web removes a shot that never reached Visualizer outright, and
//! drops a tombstone once the remote delete lands; Android removes every
//! deleted shot), so without a record of it a re-import brings it back.
//!
//! Each shell keeps the ledger on the device and adds an entry on every shot
//! delete ([`record_deleted_shots`]). An import passes the ledger's entries
//! as `deleted`, with its tombstones (its live rows go as `existing`): an
//! entry has the shape of a shot key (`completedAt`, `beanName`), so it goes
//! in as it is, and the import's summary counts the shots left out. Erase all
//! data clears it.
//!
//! It travels in backups (#944, X28), as a `deletedShots` line
//! ([`crate::backup_plan::DeletedShotsLine`]), so a restored or new device
//! doesn't re-import a shot deleted on the old one. A restore adds the
//! backup's entries to the device's, in either mode: `ledger` is both
//! ledgers and `deleted` is empty, so each key keeps its newer delete and the
//! cap holds. A Merge restore also leaves out a backup shot the device's
//! ledger proves was deleted (#956, [`crate::backup_plan::ShotPlan::deleted_left_out`]);
//! Replace restores it.
//!
//! An entry written since #1013 also holds the shot's id and its exact
//! completion time, so Merge knows that very shot: backup shots keep their
//! ids, and two shots in the same second on the same bag (or both bagless)
//! are two shots. Older entries hold neither; Merge matches one of them only
//! on the exact time it holds (already cut to the second) and the bag, never
//! on the coarse key. Beans import still matches every entry on its key.
//!
//! - One entry per shot id, or per dedupe key for an entry without one:
//!   deleting the same shot again (a shot imported twice and deleted twice)
//!   refreshes its time.
//! - At most [`DELETED_SHOTS_CAP`] entries, the newest kept, so the ledger
//!   can't grow without bound.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::archive_plan::ShotKey;

/// The most entries the ledger keeps; the oldest deletes go first.
pub const DELETED_SHOTS_CAP: usize = 5000;

/// One deleted shot, as the ledger keeps it. Its first two fields are a shot
/// key's, so an entry passes to [`crate::imported_shot_plan`] as `deleted`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedShot {
    /// When the shot completed, Unix ms: exact on an entry with a `shotId`,
    /// down to the whole second on an older one.
    #[typeshare(serialized_as = "I64")]
    pub completed_at: i64,
    /// Its bag's name, trimmed and lowercased; empty for a shot with no bag.
    pub bean_name: String,
    /// When it was deleted, Unix ms.
    #[typeshare(serialized_as = "I64")]
    pub deleted_at: i64,
    /// The deleted shot's id (#1013); absent on entries written before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_id: Option<String>,
}

/// A shot being deleted, as the shell has it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletingShot {
    /// When it completed, Unix ms.
    #[typeshare(serialized_as = "I64")]
    pub completed_at: i64,
    /// Its bag's name, as stored; `None` for a shot with no bag.
    #[serde(default)]
    pub bean_name: Option<String>,
    /// Its id, so a Merge restore knows this very shot (#1013).
    #[serde(default)]
    pub shot_id: Option<String>,
}

/// [`record_deleted_shots`]' input. Every field but `restored` is required.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordDeletedInput {
    /// The ledger as it stands.
    pub ledger: Vec<DeletedShot>,
    /// The shots just deleted.
    pub deleted: Vec<DeletingShot>,
    /// Now, Unix ms: the entries' `deletedAt`.
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
    /// A backup's entries, added on a restore (#944). Each `deletedAt` is
    /// held to `nowMs` at most: a file from a device whose clock ran ahead
    /// would otherwise pin every later delete's time to its future one, and
    /// at the cap its entries would outlast this device's own.
    #[serde(default)]
    pub restored: Vec<DeletedShot>,
}

fn key_of(completed_at: i64, bean_name: Option<&str>) -> (u64, String) {
    ShotKey {
        completed_at: u64::try_from(completed_at).unwrap_or(0),
        bean_name: bean_name.map(str::to_owned),
    }
    .key()
}

/// What one entry stands for: a shot by id, or (an entry without one) a key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum EntryKey {
    Id(String),
    Key(u64, String),
}

/// An entry in its stored form: with an id, the exact time and the bag's
/// name normalised; without one, the dedupe key's time and name.
fn entry_of(
    completed_at: i64,
    bean_name: Option<&str>,
    shot_id: Option<&str>,
    deleted_at: i64,
) -> (EntryKey, DeletedShot) {
    let (secs, name) = key_of(completed_at, bean_name);
    let (key, completed_at, shot_id) = match shot_id.filter(|id| !id.is_empty()) {
        Some(id) => (
            EntryKey::Id(id.to_owned()),
            completed_at.max(0),
            Some(id.to_owned()),
        ),
        None => (
            EntryKey::Key(secs, name.clone()),
            i64::try_from(secs).unwrap_or(i64::MAX).saturating_mul(1000),
            None,
        ),
    };
    let entry = DeletedShot {
        completed_at,
        bean_name: name,
        deleted_at,
        shot_id,
    };
    (key, entry)
}

/// The ledger with `deleted` added: see the module docs. Newest delete first.
///
/// A new entry's `deletedAt` is never older than any entry already held: a
/// device clock that jumped back would otherwise sort a fresh delete as the
/// oldest, and the cap would drop it first (#729).
#[must_use]
pub fn record_deleted_shots(input: &RecordDeletedInput) -> Vec<DeletedShot> {
    let mut by_key: HashMap<EntryKey, DeletedShot> = HashMap::new();
    let now = input
        .ledger
        .iter()
        .map(|e| e.deleted_at)
        .fold(input.now_ms, i64::max);
    // Every entry is keyed again, held ones too: a backup's entries (#944)
    // come from a file, so their time and name are put in the stored form.
    let incoming = input.deleted.iter().map(|d| {
        entry_of(
            d.completed_at,
            d.bean_name.as_deref(),
            d.shot_id.as_deref(),
            now,
        )
    });
    let kept = input.ledger.iter().map(|e| {
        entry_of(
            e.completed_at,
            Some(&e.bean_name),
            e.shot_id.as_deref(),
            e.deleted_at,
        )
    });
    let restored = input.restored.iter().map(|e| {
        entry_of(
            e.completed_at,
            Some(&e.bean_name),
            e.shot_id.as_deref(),
            e.deleted_at.min(input.now_ms),
        )
    });
    for (key, entry) in kept.chain(restored).chain(incoming) {
        match by_key.get(&key) {
            Some(held) if held.deleted_at >= entry.deleted_at => {}
            _ => {
                by_key.insert(key, entry);
            }
        }
    }
    let mut out: Vec<DeletedShot> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| b.completed_at.cmp(&a.completed_at))
            .then_with(|| a.bean_name.cmp(&b.bean_name))
            .then_with(|| a.shot_id.cmp(&b.shot_id))
    });
    out.truncate(DELETED_SHOTS_CAP);
    out
}

/// [`record_deleted_shots`] over JSON: a [`RecordDeletedInput`] in, the ledger
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// missing a field.
pub fn record_deleted_shots_json(input_json: &str) -> Result<String, String> {
    let input: RecordDeletedInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&record_deleted_shots(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive_plan::{ImportedShotInput, imported_shot_plan};

    fn deleting(completed_at: i64, bean: Option<&str>) -> DeletingShot {
        DeletingShot {
            completed_at,
            bean_name: bean.map(str::to_owned),
            shot_id: None,
        }
    }

    fn record(
        ledger: Vec<DeletedShot>,
        deleted: Vec<DeletingShot>,
        now_ms: i64,
    ) -> Vec<DeletedShot> {
        record_deleted_shots(&RecordDeletedInput {
            ledger,
            deleted,
            now_ms,
            restored: Vec::new(),
        })
    }

    #[test]
    fn a_restored_entry_from_the_future_is_held_to_now() {
        let entry = |completed_at: i64, deleted_at: i64| DeletedShot {
            completed_at,
            bean_name: "sample bag".into(),
            deleted_at,
            shot_id: None,
        };
        let l = record_deleted_shots(&RecordDeletedInput {
            ledger: vec![entry(1_000, 50)],
            deleted: Vec::new(),
            now_ms: 100,
            restored: vec![entry(2_000, 9_999), entry(3_000, 70)],
        });
        assert_eq!(
            l.iter()
                .map(|e| (e.completed_at, e.deleted_at))
                .collect::<Vec<_>>(),
            vec![(2_000, 100), (3_000, 70), (1_000, 50)]
        );
        // The next delete here isn't pinned to the file's future time.
        let next = record(
            l,
            vec![DeletingShot {
                completed_at: 4_000,
                bean_name: None,
                shot_id: None,
            }],
            110,
        );
        assert_eq!(next[0].deleted_at, 110);
    }

    #[test]
    fn an_entry_is_the_import_key() {
        let l = record(
            Vec::new(),
            vec![deleting(1_700_000_123_456, Some("  Kenya AA "))],
            9,
        );
        assert_eq!(
            l,
            vec![DeletedShot {
                completed_at: 1_700_000_123_000,
                bean_name: "kenya aa".into(),
                deleted_at: 9,
                shot_id: None,
            }]
        );
        let none = record(Vec::new(), vec![deleting(5_000, None)], 9);
        assert_eq!(none[0].bean_name, "");
    }

    #[test]
    fn the_same_shot_deleted_again_is_one_entry_with_the_newer_time() {
        let l = record(Vec::new(), vec![deleting(1_000_400, Some("Kenya"))], 1);
        let l = record(l, vec![deleting(1_000_900, Some("kenya"))], 2);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].deleted_at, 2);
    }

    #[test]
    fn the_cap_drops_the_oldest_deletes() {
        let full: Vec<DeletedShot> = (0..DELETED_SHOTS_CAP as i64)
            .map(|i| DeletedShot {
                completed_at: i * 1000,
                bean_name: String::new(),
                deleted_at: i,
                shot_id: None,
            })
            .collect();
        let l = record(full, vec![deleting(99_999_000, Some("new"))], 1_000_000);
        assert_eq!(l.len(), DELETED_SHOTS_CAP);
        assert_eq!(l[0].bean_name, "new");
        assert!(l.iter().all(|e| e.deleted_at != 0), "the oldest went");
    }

    #[test]
    fn a_clock_that_jumped_back_still_keeps_the_newest_delete() {
        let full: Vec<DeletedShot> = (0..DELETED_SHOTS_CAP as i64)
            .map(|i| DeletedShot {
                completed_at: i * 1000,
                bean_name: String::new(),
                deleted_at: 1_000_000 + i,
                shot_id: None,
            })
            .collect();
        // Now reads earlier than every entry held.
        let l = record(full, vec![deleting(99_999_000, Some("new"))], 5);
        assert_eq!(l.len(), DELETED_SHOTS_CAP);
        assert_eq!(
            l[0].bean_name, "new",
            "the fresh delete is kept, as the newest"
        );
        assert_eq!(l[0].deleted_at, 1_000_000 + DELETED_SHOTS_CAP as i64 - 1);
        assert!(
            l.iter().all(|e| e.deleted_at != 1_000_000),
            "the oldest went"
        );
    }

    #[test]
    fn a_ledger_entry_keeps_a_reimported_shot_out() {
        let l = record(
            Vec::new(),
            vec![deleting(1_700_000_123_456, Some("Kenya"))],
            9,
        );
        let existing: Vec<ShotKey> =
            serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        // The ledger passed as `deleted` (#729): counted apart.
        let plan = imported_shot_plan(&ImportedShotInput {
            incoming: vec![
                ShotKey {
                    completed_at: 1_700_000_123_000,
                    bean_name: Some("KENYA".into()),
                },
                ShotKey {
                    completed_at: 1_700_000_200_000,
                    bean_name: Some("Kenya".into()),
                },
            ],
            existing: Vec::new(),
            deleted: existing,
        });
        assert_eq!(plan.keep, vec![1]);
        assert_eq!((plan.duplicates, plan.deleted), (0, 1));
    }

    fn deleting_id(id: &str, completed_at: i64, bean: Option<&str>) -> DeletingShot {
        DeletingShot {
            shot_id: Some(id.into()),
            ..deleting(completed_at, bean)
        }
    }

    /// #1013: an entry keeps the shot's id and exact time, and two shots in
    /// one second on one bag (or both bagless) are two entries.
    #[test]
    fn an_entry_with_an_id_keeps_the_exact_time_and_is_one_per_shot() {
        let l = record(
            Vec::new(),
            vec![
                deleting_id("shot-a", 1_700_000_000_100, Some(" Sample Bag ")),
                deleting_id("shot-b", 1_700_000_000_900, Some("sample bag")),
                deleting_id("shot-c", 1_700_000_000_100, None),
                deleting_id("shot-d", 1_700_000_000_900, Some("  ")),
            ],
            9,
        );
        let mut got: Vec<(Option<&str>, i64, &str)> = l
            .iter()
            .map(|e| (e.shot_id.as_deref(), e.completed_at, e.bean_name.as_str()))
            .collect();
        got.sort_unstable();
        assert_eq!(
            got,
            vec![
                (Some("shot-a"), 1_700_000_000_100, "sample bag"),
                (Some("shot-b"), 1_700_000_000_900, "sample bag"),
                (Some("shot-c"), 1_700_000_000_100, ""),
                (Some("shot-d"), 1_700_000_000_900, ""),
            ]
        );
        // The same shot deleted again is still one entry, the newer delete.
        let again = record(l, vec![deleting_id("shot-a", 1_700_000_000_100, None)], 10);
        assert_eq!(again.len(), 4);
        assert_eq!(again[0].shot_id.as_deref(), Some("shot-a"));
        assert_eq!(again[0].deleted_at, 10);
    }

    /// Older entries (no id) still load, keep their key, and sit beside an
    /// entry with an id for a shot in the same second.
    #[test]
    fn an_older_entry_without_an_id_still_loads_and_folds() {
        let old: Vec<DeletedShot> = serde_json::from_str(
            r#"[{"completedAt":1700000000000,"beanName":"sample bag","deletedAt":5}]"#,
        )
        .unwrap();
        assert_eq!(old[0].shot_id, None);
        let l = record(
            old,
            vec![deleting_id("shot-a", 1_700_000_000_400, Some("Sample Bag"))],
            9,
        );
        assert_eq!(l.len(), 2);
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(json.matches("shotId").count(), 1, "{json}");
    }

    #[test]
    fn the_input_is_checked() {
        assert!(record_deleted_shots_json("{}").is_err());
        assert!(record_deleted_shots_json(r#"{"ledger":[],"deleted":[]}"#).is_err());
        assert_eq!(
            record_deleted_shots_json(r#"{"ledger":[],"deleted":[],"nowMs":1}"#).unwrap(),
            "[]"
        );
    }
}
