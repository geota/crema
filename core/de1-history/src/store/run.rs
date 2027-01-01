//! The `run` table (recipes-unified §4.1): one row per recipe run, keyed by
//! the run id, holding its `RunRecord` as `row_json`. It is never listed:
//! the History list stays on `shot`, and a row in a run links here by its
//! `run` ref.
//!
//! The store doesn't decode the record. It reads the few keys its columns
//! index (`id`, `recipeId`, `startedAt`, `status`, `updatedAt`), each
//! leniently, and keeps `row_json` byte for byte, so a record this build
//! can't read (a newer build's, or a damaged one) is written back exactly as
//! it came (opaque run rows).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::Value;

use super::error::{Fail, Result, StoreError};
use super::faults::Faults;
use super::write::{Outcome, RowIn, Written, delete_in, upsert_in};
use super::{Store, TxState};

/// The index columns of one run row, read from its record.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RunCols {
    id: String,
    recipe_id: Option<String>,
    started_at: i64,
    status: String,
    updated_at: i64,
}

/// A whole number of ms, from a JSON number; anything else is 0.
fn ms(v: Option<&Value>) -> i64 {
    if let Some(n) = v.and_then(Value::as_i64) {
        return n;
    }
    v.and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map_or(0, |n| {
            // `as` saturates at the ends of i64.
            #[allow(clippy::cast_possible_truncation)]
            let ms = n.round() as i64;
            ms
        })
}

/// Reads the index columns. Only `id` is required: a non-empty string.
fn cols(row_json: &str) -> std::result::Result<RunCols, String> {
    let v: Value = serde_json::from_str(row_json).map_err(|e| format!("not JSON: {e}"))?;
    let o = v.as_object().ok_or("not a JSON object")?;
    let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
    let id = text("id")
        .filter(|id| !id.trim().is_empty())
        .ok_or("no run id")?;
    Ok(RunCols {
        id,
        recipe_id: text("recipeId"),
        started_at: ms(o.get("startedAt")),
        status: text("status").unwrap_or_default(),
        updated_at: ms(o.get("updatedAt")),
    })
}

const UPSERT_RUN: &str = "INSERT INTO run (id, recipe_id, started_at, status, updated_at, row_json) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
     ON CONFLICT(id) DO UPDATE SET recipe_id = excluded.recipe_id, \
     started_at = excluded.started_at, status = excluded.status, \
     updated_at = excluded.updated_at, row_json = excluded.row_json \
     WHERE excluded.updated_at > run.updated_at";

fn put_run_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    c: &RunCols,
    row_json: &str,
) -> std::result::Result<bool, Fail> {
    f.hit("run.row")?;
    let n = tx.prepare_cached(UPSERT_RUN)?.execute((
        &c.id,
        &c.recipe_id,
        c.started_at,
        &c.status,
        c.updated_at,
        row_json,
    ))?;
    if n > 0 {
        st.next();
    }
    Ok(n > 0)
}

/// Fresh locally closed run in the capture transaction. Never merge or
/// overwrite a record from an earlier close or an import.
pub(super) fn insert_capture_run_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    raw: &str,
) -> std::result::Result<(), Fail> {
    let c = cols(raw).map_err(StoreError::Refused)?;
    if !put_run_in(tx, st, f, &c, raw)? {
        return Err(StoreError::Refused("Capture run already exists".into()).into());
    }
    Ok(())
}

/// The run half of a restore. Apply only the final winning version of each
/// id in this transaction before patching a shot. Otherwise an earlier
/// duplicate's detach could erase a link the later winning version owns.
pub(super) fn merge_runs_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    records: &[String],
) -> std::result::Result<(u32, Outcome), Fail> {
    let mut winners = BTreeSet::new();
    let mut count = 0_u32;
    for row in records {
        let c = cols(row).map_err(StoreError::Refused)?;
        super::recipe_capture::guard_active_run(tx, &c.id)?;
        if put_run_in(tx, st, f, &c, row)? {
            winners.insert(c.id);
            count = count.saturating_add(1);
        }
    }
    let mut patches = Vec::new();
    for id in winners {
        let raw: String = tx
            .prepare_cached("SELECT row_json FROM run WHERE id = ?1")?
            .query_row([&id], |r| r.get(0))?;
        let record: Value =
            serde_json::from_str(&raw).map_err(|e| StoreError::Refused(e.to_string()))?;
        for p in record
            .get("parts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let named = |key| p.get(key).and_then(Value::as_str);
            let Some(shot_id) = named("detachedShotId").or_else(|| named("shotId")) else {
                continue;
            };
            // A held or deleted shot must not come back because a run was
            // merged. An explicit later shot restore handles those rows.
            let raw: Option<String> = tx.prepare_cached("SELECT row_json FROM shot WHERE id = ?1 AND hold_delete = 0 AND deleted_at IS NULL")?.query_row([shot_id], |r| r.get(0)).optional()?;
            let Some(raw) = raw else {
                continue;
            };
            let Ok(mut shot) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if de1_domain::clear_detached_run_ref(&mut shot, &record)
                || de1_domain::link_owned_shot(&mut shot, &record)
            {
                patches.push(RowIn::new(shot.to_string()));
            }
        }
    }
    Ok((count, upsert_in(tx, st, f, &patches)?))
}

/// The positive detach invariant applies to any later row write. A stale
/// shell save arriving after restore must not undo the detach either. This
/// does not alter backup precedence or infer missing links.
pub(super) fn guard_shot_ref(
    tx: &Transaction<'_>,
    shot: &mut Value,
) -> std::result::Result<bool, Fail> {
    let Some(link) = shot.get("run").and_then(de1_domain::RunRef::from_value) else {
        return Ok(false);
    };
    Ok(readable_run(tx, &link.run_id)?
        .is_some_and(|record| de1_domain::clear_detached_run_ref(shot, &record)))
}

fn readable_run(conn: &Connection, id: &str) -> rusqlite::Result<Option<Value>> {
    let raw: Option<String> = conn
        .prepare_cached("SELECT row_json FROM run WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
}

/// The run each stored record says owns a shot, by shot id.
pub(super) type Owners = BTreeMap<String, String>;

/// Reads only the ids: every record is walked, so none is decoded whole.
fn owners(tx: &Transaction<'_>) -> std::result::Result<Owners, Fail> {
    #[derive(serde::Deserialize)]
    struct Parts {
        id: String,
        #[serde(default)]
        parts: Vec<Part>,
    }
    #[derive(serde::Deserialize)]
    struct Part {
        #[serde(rename = "shotId")]
        shot_id: Option<String>,
    }
    let mut stmt = tx.prepare_cached("SELECT row_json FROM run")?;
    let mut rows = stmt.query([])?;
    let mut out = Owners::new();
    while let Some(row) = rows.next()? {
        // A record with other shapes here is one `link_owned_shot` refuses.
        let Ok(run) = serde_json::from_str::<Parts>(&row.get::<_, String>(0)?) else {
            continue;
        };
        for shot in run.parts.into_iter().filter_map(|p| p.shot_id) {
            out.insert(shot, run.id.clone());
        }
    }
    Ok(out)
}

/// The other way round: a row with no link gets it back when its run still
/// owns it, so a backup from while the shot was out doesn't split the pair.
/// `stored` is the row it replaces; `known` is read once per batch, and only
/// for a row that isn't here.
pub(super) fn relink(
    tx: &Transaction<'_>,
    shot: &mut Value,
    stored: Option<&str>,
    known: &mut Option<Owners>,
) -> std::result::Result<bool, Fail> {
    if shot.get("run").is_some_and(|v| !v.is_null()) {
        return Ok(false);
    }
    let run_id = if let Some(stored) = stored {
        link_of(stored).map(|l| l.run_id)
    } else {
        if known.is_none() {
            *known = Some(owners(tx)?);
        }
        crate::derive::row_id(shot)
            .and_then(|id| known.as_ref()?.get(id))
            .cloned()
    };
    let Some(run_id) = run_id else {
        return Ok(false);
    };
    Ok(readable_run(tx, &run_id)?.is_some_and(|record| de1_domain::link_owned_shot(shot, &record)))
}

/// A stored row's link.
pub(super) fn link_of(row_json: &str) -> Option<de1_domain::RunRef> {
    if !row_json.contains("\"run\"") {
        return None;
    }
    let row: Value = serde_json::from_str(row_json).ok()?;
    row.get("run").and_then(de1_domain::RunRef::from_value)
}

/// A run's light "no shot" row goes once one of its shots is linked again,
/// unless the person wrote on it.
pub(super) fn drop_run_only_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    run_id: &str,
) -> std::result::Result<Outcome, Fail> {
    let Some(record) = readable_run(tx, run_id)? else {
        return Ok(Outcome::default());
    };
    let Ok(run) = de1_domain::RunRecord::from_value(record.clone()) else {
        return Ok(Outcome::default());
    };
    let mut stmt = tx.prepare_cached(
        "SELECT row_json FROM shot WHERE completed_at = ?1 AND run_only = 1 \
         AND hold_delete = 0 AND deleted_at IS NULL",
    )?;
    let rows = stmt
        .query_map([run.light_row_at()], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let ids: Vec<String> = rows
        .iter()
        .filter(|raw| link_of(raw).is_some_and(|l| l.run_id == run_id))
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(|row| !crate::derive::written_on(row))
        .filter_map(|row| crate::derive::row_id(&row).map(str::to_owned))
        .collect();
    if ids.is_empty() {
        return Ok(Outcome::default());
    }
    for shot_id in record["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("shotId")?.as_str())
    {
        if live_row(tx, shot_id)?
            .and_then(|raw| link_of(&raw))
            .is_some_and(|l| l.run_id == run_id)
        {
            let walking = st.walking;
            return delete_in(tx, st, f, &ids, walking);
        }
    }
    Ok(Outcome::default())
}

/// Whether History still lists a row of `run_id`: a shot or a hand brew, or
/// with `or_run_only` the run's own.
fn has_live_row(conn: &Connection, run_id: &str, or_run_only: bool) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(
        "SELECT row_json FROM shot WHERE in_recipe = 1 AND run_only <= ?1 \
         AND hold_delete = 0 AND deleted_at IS NULL",
    )?;
    let mut rows = stmt.query([or_run_only])?;
    while let Some(row) = rows.next()? {
        if link_of(&row.get::<_, String>(0)?).is_some_and(|l| l.run_id == run_id) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The run-only rows a Replace leaves, by `rid`: a backup from before a run's
/// last shot was taken out has no such row, but the newer run stays, and
/// without it nothing in History would show what else ran.
pub(super) fn kept_by_replace(conn: &Connection) -> rusqlite::Result<BTreeSet<i64>> {
    let rows = conn
        .prepare(
            "SELECT rid, row_json FROM shot WHERE run_only = 1 \
             AND hold_delete = 0 AND deleted_at IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    let mut out = BTreeSet::new();
    for (rid, raw) in rows {
        let Some(link) = link_of(&raw) else { continue };
        let shot_out = readable_run(conn, &link.run_id)?.is_some_and(|run| {
            run["parts"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p["detachedShotId"].is_string()))
        });
        if shot_out && !has_live_row(conn, &link.run_id, false)? {
            out.insert(rid);
        }
    }
    Ok(out)
}

fn refused(why: impl Into<String>) -> Fail {
    StoreError::Refused(why.into()).into()
}

pub(super) fn live_row(
    tx: &Transaction<'_>,
    shot_id: &str,
) -> std::result::Result<Option<String>, Fail> {
    Ok(tx
        .prepare_cached(
            "SELECT row_json FROM shot WHERE id = ?1 AND hold_delete = 0 AND deleted_at IS NULL",
        )?
        .query_row([shot_id], |r| r.get(0))
        .optional()?)
}

/// A live shot's row.
fn live_shot(tx: &Transaction<'_>, shot_id: &str) -> std::result::Result<Value, Fail> {
    serde_json::from_str(&live_row(tx, shot_id)?.ok_or_else(|| refused("Shot not found"))?)
        .map_err(|e| refused(e.to_string()))
}

fn stored_run(tx: &Transaction<'_>, run_id: &str) -> std::result::Result<Value, Fail> {
    let raw: Option<String> = tx
        .prepare_cached("SELECT row_json FROM run WHERE id = ?1")?
        .query_row([run_id], |r| r.get(0))
        .optional()?;
    serde_json::from_str(&raw.ok_or_else(|| refused("Run not found"))?)
        .map_err(|e| refused(e.to_string()))
}

/// Both records of a detach or its undo.
fn write_pair(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    plan: &de1_domain::DetachRunShot,
) -> std::result::Result<Outcome, Fail> {
    let updated = plan.run.to_string();
    let c = cols(&updated).map_err(refused)?;
    if !put_run_in(tx, st, f, &c, &updated)? {
        return Err(refused("Run changed before this"));
    }
    f.hit("detach.run")?;
    upsert_in(tx, st, f, &[RowIn::new(plan.shot.to_string())])
}

pub(super) fn detach_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    shot_id: &str,
    now_ms: i64,
) -> std::result::Result<Outcome, Fail> {
    let shot = live_shot(tx, shot_id)?;
    let link = shot
        .get("run")
        .and_then(de1_domain::RunRef::from_value)
        .ok_or_else(|| refused("Shot has no recipe run"))?;
    let record = stored_run(tx, &link.run_id)?;
    let plan = de1_domain::detach_run_shot(shot, record, now_ms).map_err(refused)?;
    let mut out = write_pair(tx, st, f, &plan)?;
    // That was the run's last row: what else ran gets one of its own.
    if !has_live_row(tx, &link.run_id, true)?
        && let Some(left) = de1_domain::RunRecord::from_value(plan.run)
            .map_err(|e| refused(e.to_string()))?
            .row_for_what_is_left(de1_domain::new_shot_id())
    {
        let raw = serde_json::to_string(&left).map_err(|e| refused(e.to_string()))?;
        let added = upsert_in(tx, st, f, &[RowIn::new(raw)])?;
        out.upserted.extend(added.upserted);
        out.kinds = out.kinds.union(added.kinds);
    }
    Ok(out)
}

pub(super) fn reattach_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    run_id: &str,
    shot_id: &str,
    now_ms: i64,
) -> std::result::Result<Outcome, Fail> {
    super::recipe_capture::guard_active_run(tx, run_id)?;
    let shot = live_shot(tx, shot_id)?;
    let record = stored_run(tx, run_id)?;
    let plan = de1_domain::reattach_run_shot(shot, record, now_ms).map_err(refused)?;
    let out = write_pair(tx, st, f, &plan)?;
    // The row writer takes out a link that other evidence says is gone. Then
    // the run must not say it owns the shot.
    if live_shot(tx, shot_id)?.get("run") != plan.shot.get("run") {
        return Err(refused("The shot can\u{2019}t be linked again"));
    }
    Ok(out)
}

impl Store {
    /// Restore in both Merge and Replace (§7.2): union by run id, with only
    /// strictly newer `updatedAt` replacing an existing record. Equal and
    /// older records keep the local bytes; a run omitted by the backup is
    /// not deleted, even in Replace. In particular, an older backup without
    /// a run table cannot discard unknown run records or detach evidence.
    /// Exact linked-shot reconciliation shares the same transaction.
    /// Unknown records with an id are accepted without a typed decode.
    ///
    /// # Errors
    /// Malformed identity or a store error. No partial batch is committed.
    pub fn merge_runs(&mut self, records: &[String]) -> Result<(u32, Written)> {
        self.write("runs.commit", "runs.committed", |tx, st, f| {
            merge_runs_in(tx, st, f, records)
        })
        .map(|((n, out), st)| (n, out.written(&st)))
    }

    /// Keyset page of raw run records for the backup walk. No typed decode.
    ///
    /// # Errors
    /// As any read.
    pub fn runs_after(&mut self, after_id: &str, limit: u32) -> Result<Vec<String>> {
        self.read(|conn, _, _| {
            Ok(conn
                .prepare_cached("SELECT row_json FROM run WHERE id > ?1 ORDER BY id LIMIT ?2")?
                .query_map((after_id, limit.clamp(1, 500)), |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }

    /// Detach a positively owned shot from its closed run. Read both truth
    /// records and apply the domain plan inside the same transaction. When
    /// that was the run's last row and something else ran, the run gets a
    /// light row of its own, which the undo takes away again.
    ///
    /// # Errors
    /// Missing, deleted, held, unreadable or inconsistently linked row/run;
    /// or a store error. Neither record changes on failure.
    pub fn detach_from_run(&mut self, shot_id: &str, now_ms: i64) -> Result<Written> {
        let (out, st) = self.write("detach.commit", "detach.committed", |tx, st, f| {
            detach_in(tx, st, f, shot_id, now_ms)
        })?;
        Ok(out.written(&st))
    }

    /// The way back from [`Store::detach_from_run`], against both records as
    /// they are now, in one transaction.
    ///
    /// # Errors
    /// As [`Store::detach_from_run`], and a shot or run that changed so that
    /// the shot's place isn't free any more. Neither record changes.
    pub fn reattach_to_run(&mut self, run_id: &str, shot_id: &str, now_ms: i64) -> Result<Written> {
        let (out, st) = self.write("detach.commit", "detach.committed", |tx, st, f| {
            reattach_in(tx, st, f, run_id, shot_id, now_ms)
        })?;
        Ok(out.written(&st))
    }

    /// Append a reading to a closed run against the current record, never a
    /// stale caller-supplied copy. Returns the updated raw record.
    ///
    /// # Errors
    /// Invalid reading/target or unreadable/missing record; as any write.
    pub fn run_add_measurement(
        &mut self,
        run_id: &str,
        step_id: Option<&str>,
        measurement: &Value,
        now_ms: i64,
    ) -> Result<String> {
        self.write(
            "measurement.commit",
            "measurement.committed",
            |tx, st, f| {
                let raw: Option<String> = tx
                    .prepare_cached("SELECT row_json FROM run WHERE id = ?1")?
                    .query_row([run_id], |r| r.get(0))
                    .optional()?;
                let raw = raw.ok_or_else(|| StoreError::Refused("Run not found".into()))?;
                let record =
                    serde_json::from_str(&raw).map_err(|e| StoreError::Refused(e.to_string()))?;
                let updated =
                    de1_domain::run_add_measurement(record, step_id, measurement.clone(), now_ms)
                        .map_err(StoreError::Refused)?
                        .to_string();
                let c = cols(&updated).map_err(StoreError::Refused)?;
                if c.id != run_id || !put_run_in(tx, st, f, &c, &updated)? {
                    return Err(StoreError::Refused("Run changed before measurement".into()).into());
                }
                Ok(updated)
            },
        )
        .map(|(r, _)| r)
    }

    /// Writes one run's record, keyed by its `id`: a new run, or a new
    /// version of one (a late measurement, a detach). `row_json` is kept as
    /// given.
    ///
    /// A stored record with a later `updatedAt` stays (§4.4: a restore
    /// merges by `updated_at`, so an older backup never replaces a newer
    /// record); an equal one also stays (idempotent retry). Answers whether
    /// the record was written. A record kept back writes nothing and leaves the write
    /// sequence where it was.
    ///
    /// # Errors
    /// [`StoreError::Refused`] when `row_json` isn't a JSON object with a
    /// non-empty string `id`; otherwise as any write.
    pub fn put_run(&mut self, row_json: &str) -> Result<bool> {
        let c = cols(row_json).map_err(StoreError::Refused)?;
        self.write("run.commit", "run.committed", |tx, st, f| {
            super::recipe_capture::guard_active_run(tx, &c.id)?;
            put_run_in(tx, st, f, &c, row_json)
        })
        .map(|(written, _)| written)
    }

    /// One run's record, exactly as it was written, or `None`.
    ///
    /// # Errors
    /// As any read.
    pub fn get_run(&mut self, id: &str) -> Result<Option<String>> {
        self.read(|conn, _, _| {
            Ok(conn
                .prepare_cached("SELECT row_json FROM run WHERE id = ?1")?
                .query_row([id], |r| r.get(0))
                .optional()?)
        })
    }

    /// The records of `ids`, exactly as they were written, for a page of the
    /// History list: one call, however many rows. A missing one is left out.
    ///
    /// # Errors
    /// As any read.
    pub fn get_runs(&mut self, ids: &[String]) -> Result<Vec<String>> {
        self.read(|conn, _, _| {
            let mut stmt = conn.prepare_cached("SELECT row_json FROM run WHERE id = ?1")?;
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                out.extend(stmt.query_row([id], |r| r.get::<_, String>(0)).optional()?);
            }
            Ok(out)
        })
    }

    /// The ids of every run of `recipe_id`, newest start first.
    ///
    /// # Errors
    /// As any read.
    pub fn runs_of_recipe(&mut self, recipe_id: &str) -> Result<Vec<String>> {
        self.read(|conn, _, _| {
            Ok(conn
                .prepare_cached(
                    "SELECT id FROM run WHERE recipe_id = ?1 ORDER BY started_at DESC, id DESC",
                )?
                .query_map([recipe_id], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_read_leniently_and_only_the_id_is_required() {
        let c = cols(r#"{"id":"run:1","recipeId":"recipe:a","startedAt":5.4,"status":"complete","updatedAt":9}"#)
            .unwrap();
        assert_eq!(
            c,
            RunCols {
                id: "run:1".into(),
                recipe_id: Some("recipe:a".into()),
                started_at: 5,
                status: "complete".into(),
                updated_at: 9,
            }
        );
        let odd = cols(r#"{"id":"run:2","startedAt":"soon","status":7,"v":99}"#).unwrap();
        assert_eq!((odd.started_at, odd.status.as_str()), (0, ""));
        assert!(cols(r#"{"recipeId":"x"}"#).is_err());
        assert!(cols(r#"{"id":"  "}"#).is_err());
        assert!(cols("[1]").is_err());
        assert!(cols("nope").is_err());
    }
}
