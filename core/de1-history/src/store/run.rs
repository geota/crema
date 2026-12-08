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

use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

use super::error::{Fail, Result, StoreError};
use super::faults::Faults;
use super::write::{RowIn, Written, upsert_in};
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
     WHERE excluded.updated_at >= run.updated_at";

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

impl Store {
    /// Merges a bounded batch of raw backup run records by updatedAt in one transaction.
    /// Unknown records with an id are accepted without a typed decode.
    ///
    /// # Errors
    /// Malformed identity or a store error. No partial batch is committed.
    pub fn merge_runs(&mut self, records: &[String]) -> Result<u32> {
        let columns = records
            .iter()
            .map(|r| cols(r).map_err(StoreError::Refused))
            .collect::<Result<Vec<_>>>()?;
        self.write("runs.commit", "runs.committed", |tx, st, f| {
            let mut count = 0_u32;
            for (c, row) in columns.iter().zip(records) {
                if put_run_in(tx, st, f, c, row)? {
                    count = count.saturating_add(1);
                }
            }
            Ok::<_, Fail>(count)
        })
        .map(|(n, _)| n)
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
    /// records and apply the domain plan inside the same transaction.
    ///
    /// # Errors
    /// Missing, deleted, held, unreadable or inconsistently linked row/run;
    /// or a store error. Neither record changes on failure.
    pub fn detach_from_run(&mut self, shot_id: &str, now_ms: i64) -> Result<Written> {
        let (out, st) = self.write("detach.commit", "detach.committed", |tx, st, f| {
            let read: Option<String> = tx.prepare_cached("SELECT row_json FROM shot WHERE id = ?1 AND hold_delete = 0 AND deleted_at IS NULL")?
                .query_row([shot_id], |r| r.get(0)).optional()?;
            let raw = read.ok_or_else(|| StoreError::Refused("Shot not found".into()))?;
            let shot: Value = serde_json::from_str(&raw).map_err(|e| StoreError::Refused(e.to_string()))?;
            let link = shot.get("run").and_then(de1_domain::RunRef::from_value)
                .ok_or_else(|| StoreError::Refused("Shot has no recipe run".into()))?;
            let raw: Option<String> = tx.prepare_cached("SELECT row_json FROM run WHERE id = ?1")?.query_row([&link.run_id], |r| r.get(0)).optional()?;
            let raw = raw.ok_or_else(|| StoreError::Refused("Run not found".into()))?;
            let record = serde_json::from_str(&raw).map_err(|e| StoreError::Refused(e.to_string()))?;
            let plan = de1_domain::detach_run_shot(shot, record, now_ms).map_err(StoreError::Refused)?;
            let updated = plan.run.to_string();
            let c = cols(&updated).map_err(StoreError::Refused)?;
            if !put_run_in(tx, st, f, &c, &updated)? {
                return Err(StoreError::Refused("Run changed before detach".into()).into());
            }
            f.hit("detach.run")?;
            upsert_in(tx, st, f, &[RowIn::new(plan.shot.to_string())])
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
    /// record); an equal one is replaced. Answers whether the record was
    /// written. A record kept back writes nothing and leaves the write
    /// sequence where it was.
    ///
    /// # Errors
    /// [`StoreError::Refused`] when `row_json` isn't a JSON object with a
    /// non-empty string `id`; otherwise as any write.
    pub fn put_run(&mut self, row_json: &str) -> Result<bool> {
        let c = cols(row_json).map_err(StoreError::Refused)?;
        self.write("run.commit", "run.committed", |tx, st, f| {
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
