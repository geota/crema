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

use rusqlite::OptionalExtension;
use serde_json::Value;

use super::Store;
use super::error::{Fail, Result, StoreError};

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

impl Store {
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
            Ok::<_, Fail>(n > 0)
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
