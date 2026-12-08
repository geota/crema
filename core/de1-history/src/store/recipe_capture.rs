//! Atomic recipe capture (R6, M7/M8). The core supplies the actual new row
//! identities and its post-transition session, not a request to reconstruct
//! a run from history. The local checkpoint is not a portable run record.

use std::collections::{BTreeMap, BTreeSet};

use de1_domain::{RunRecord, RunRef, RunStatus};

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::error::{Fail, Result, StoreError};
use super::faults::Faults;
use super::write::{Outcome, RowIn, upsert_in};
use super::{Store, TxState};

const CHECKPOINT_KEY: &str = "recipe_capture_checkpoint";

/// Local session identity and the revision of its last durable capture.
/// Ordinary preferences may contain newer discrete edits; they must match
/// this lineage before using the checkpoint for recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRevision {
    pub lineage: String,
    pub revision: u64,
}

/// Device-local compact cup/run checkpoint. Never included in the portable
/// run table or its backup walk. The active id is not a closed record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureCheckpoint {
    pub stamp: CaptureRevision,
    pub open_run: Option<OpenRunProjection>,
    pub session_json: String,
}

/// Local projection of the active run's exact positive shot ownership.
/// Not a RunRecord and never exposed as closed history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRunProjection {
    pub run_id: String,
    pub shots: Vec<OwnedShot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedShot {
    pub id: String,
    pub link: de1_domain::RunRef,
}

/// One immutable capture of a newly kept shot (including Undo), a run close,
/// or both. The first slice handles machine shot rows, not hand-brew or
/// run-only reverse links. Existing rows and closed runs are never replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecipeCaptureCommit {
    /// Exact predecessor, or None for the first capture in this authority.
    pub expected: Option<CaptureRevision>,
    pub checkpoint: CaptureCheckpoint,
    /// The run affected by this capture, not necessarily the newly rearmed run.
    pub run_id: String,
    pub rows: Vec<RowIn>,
    /// New closed record as originally encoded by the core, including extras.
    pub closed_run_json: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Receipt {
    checkpoint: CaptureCheckpoint,
    fingerprint: [u8; 32],
}

fn refused(why: impl Into<String>) -> Fail {
    StoreError::Refused(why.into()).into()
}

fn read_receipt(conn: &rusqlite::Connection) -> std::result::Result<Option<Receipt>, Fail> {
    let raw: Option<String> = conn
        .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
        .query_row([CHECKPOINT_KEY], |r| r.get(0))
        .optional()?;
    raw.map(|s| serde_json::from_str(&s).map_err(|_| refused("Unreadable capture checkpoint")))
        .transpose()
}

fn validate_stamp(
    c: &RecipeCaptureCommit,
    previous: Option<&Receipt>,
) -> std::result::Result<(), Fail> {
    let stamp = &c.checkpoint.stamp;
    let actual = previous.map(|r| &r.checkpoint.stamp);
    if c.expected.as_ref() != actual || stamp.lineage.trim().is_empty() {
        return Err(refused("Capture checkpoint changed"));
    }
    let next = actual
        .filter(|old| old.lineage == stamp.lineage)
        .map_or(Some(1), |old| old.revision.checked_add(1));
    if next != Some(stamp.revision) {
        return Err(refused("Invalid capture revision"));
    }
    let session: Value = serde_json::from_str(&c.checkpoint.session_json)
        .map_err(|_| refused("Invalid session checkpoint"))?;
    if !session.is_object() || c.run_id.trim().is_empty() {
        return Err(refused("Missing session or run identity"));
    }
    if let Some(open) = &c.checkpoint.open_run {
        if open.run_id.trim().is_empty() {
            return Err(refused("Invalid active run identity"));
        }
        let mut ids = BTreeSet::new();
        let mut steps = BTreeSet::new();
        for owner in &open.shots {
            if !ids.insert(&owner.id)
                || !steps.insert(&owner.link.step_id)
                || owner.id.trim().is_empty()
                || owner.link.run_id != open.run_id
                || owner.link.step_id.trim().is_empty()
                || owner.link.step_no == 0
                || owner.link.step_no > owner.link.step_count
            {
                return Err(refused("Invalid active run owner"));
            }
        }
    }
    Ok(())
}

/// New captures use a strict link even though existing history is read
/// leniently. No rewrite of a prior row, including held/deleted rows.
fn new_links(
    tx: &Transaction<'_>,
    c: &RecipeCaptureCommit,
) -> std::result::Result<BTreeMap<String, RunRef>, Fail> {
    let mut links = BTreeMap::new();
    for row in &c.rows {
        let value: Value =
            serde_json::from_str(&row.row_json).map_err(|_| refused("Invalid capture row"))?;
        let id = crate::derive::row_id(&value)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| refused("Missing capture row id"))?;
        let link = value
            .get("run")
            .and_then(RunRef::from_value)
            .ok_or_else(|| refused("Missing capture run link"))?;
        if row.pulled
            || link.run_id != c.run_id
            || link.step_id.trim().is_empty()
            || link.step_no == 0
            || link.step_no > link.step_count
            || value.get("runOnly").and_then(Value::as_bool) == Some(true)
            || value.get("brewMethod").and_then(Value::as_str).is_some()
            || value.get("replay").and_then(Value::as_bool) == Some(true)
            || value.get("mirrorCopy").and_then(Value::as_bool) == Some(true)
            || value.get("deletedAt").is_some_and(|v| !v.is_null())
            || links.insert(id.to_owned(), link).is_some()
        {
            return Err(refused("Invalid or duplicate linked capture row"));
        }
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM shot WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if existing {
            return Err(refused("Capture row already exists"));
        }
    }
    Ok(links)
}

/// The current actual row, never a guessed or reinserted historical one.
/// In this initial slice a missing prior positive owner is refused; the
/// caller must reconcile active-run deletion.
fn check_owner(
    tx: &Transaction<'_>,
    incoming: &BTreeMap<String, RunRef>,
    id: &str,
    link: &RunRef,
) -> std::result::Result<(), Fail> {
    if let Some(actual) = incoming.get(id) {
        if actual == link {
            return Ok(());
        }
    } else {
        let raw: Option<String> = tx.query_row("SELECT row_json FROM shot WHERE id = ?1 AND hold_delete = 0 AND deleted_at IS NULL", [id], |r| r.get(0)).optional()?;
        if let Some(value) = raw.and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            && value.get("run").and_then(RunRef::from_value).as_ref() == Some(link)
        {
            return Ok(());
        }
    }
    Err(refused("Positive shot ownership changed"))
}

fn validate_owners(
    tx: &Transaction<'_>,
    c: &RecipeCaptureCommit,
    closed: Option<&Value>,
    incoming: &BTreeMap<String, RunRef>,
) -> std::result::Result<(), Fail> {
    let mut matched = BTreeSet::new();
    if let Some(open) = &c.checkpoint.open_run {
        for owner in &open.shots {
            check_owner(tx, incoming, &owner.id, &owner.link)?;
            if open.run_id == c.run_id {
                matched.insert(owner.id.clone());
            }
        }
    }
    if let Some(closed) = closed {
        let parts = closed
            .get("parts")
            .and_then(Value::as_array)
            .ok_or_else(|| refused("Missing closed parts"))?;
        let step_count =
            u32::try_from(parts.len()).map_err(|_| refused("Too many closed parts"))?;
        for (i, p) in parts.iter().enumerate() {
            let Some(id) = p.get("shotId").and_then(Value::as_str) else {
                continue;
            };
            let step = p
                .get("stepId")
                .and_then(Value::as_str)
                .filter(|id| !id.trim().is_empty())
                .ok_or_else(|| refused("Missing closed step"))?;
            if id.trim().is_empty()
                || !matched.insert(id.to_owned())
                || p.get("kind").and_then(Value::as_str) != Some("shot")
                || !matches!(
                    p.get("status").and_then(Value::as_str),
                    Some("done" | "redone")
                )
                || parts
                    .iter()
                    .filter(|p| p.get("stepId").and_then(Value::as_str) == Some(step))
                    .count()
                    != 1
            {
                return Err(refused("Invalid closed shot ownership"));
            }
            let step_no = u32::try_from(i + 1).map_err(|_| refused("Too many closed parts"))?;
            check_owner(
                tx,
                incoming,
                id,
                &RunRef {
                    run_id: c.run_id.clone(),
                    step_id: step.to_owned(),
                    step_no,
                    step_count,
                },
            )?;
        }
        if matched.is_empty() {
            return Err(refused("Shot-less close needs a separate row contract"));
        }
    }
    if incoming.keys().any(|id| !matched.contains(id)) {
        return Err(refused("Capture row has no positive run owner"));
    }
    Ok(())
}

pub(super) fn capture_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    faults: &Faults,
    c: &RecipeCaptureCommit,
) -> std::result::Result<Outcome, Fail> {
    let role: String = tx.query_row("SELECT value FROM meta WHERE key = 'role'", [], |r| {
        r.get(0)
    })?;
    if role != "authority" {
        return Err(refused("Recipe capture requires the history authority"));
    }
    // A bounded receipt for the most recent immutable payload. Existing RPC
    // sequence tracking handles older same-client retries; a stale checkpoint
    // under a different client cannot overwrite newer state.
    let bytes = serde_json::to_vec(c).map_err(|_| refused("Invalid capture payload"))?;
    let fingerprint: [u8; 32] = Sha256::digest(bytes).into();
    let previous = read_receipt(tx)?;
    if let Some(r) = &previous
        && r.checkpoint.stamp == c.checkpoint.stamp
    {
        return if r.fingerprint == fingerprint {
            Ok(Outcome::default())
        } else {
            Err(refused("Conflicting capture replay"))
        };
    }
    validate_stamp(c, previous.as_ref())?;
    if c.closed_run_json.is_none()
        && (c.rows.is_empty()
            || c.checkpoint.open_run.as_ref().map(|o| o.run_id.as_str()) != Some(c.run_id.as_str()))
    {
        return Err(refused("Capture has no active or closing run"));
    }
    // A capture is a new record, never an edit or an import. Later detach or
    // measurement uses the existing transactional edit APIs.
    let run_exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM run WHERE id = ?1)",
        [&c.run_id],
        |r| r.get(0),
    )?;
    if run_exists {
        return Err(refused("Capture run already closed or imported"));
    }
    let closed = c
        .closed_run_json
        .as_ref()
        .map(|raw| {
            let v: Value = serde_json::from_str(raw).map_err(|_| refused("Invalid closed run"))?;
            let record =
                RunRecord::from_value(v.clone()).map_err(|_| refused("Unreadable closed run"))?;
            if record.id != c.run_id
                || record.mirror
                || !matches!(record.status, RunStatus::Complete | RunStatus::Partial)
                || c.checkpoint.open_run.as_ref().map(|o| o.run_id.as_str())
                    == Some(c.run_id.as_str())
                || !v.get("parts").is_some_and(Value::is_array)
            {
                return Err(refused("Invalid closed run identity or status"));
            }
            Ok(v)
        })
        .transpose()?;
    let incoming = new_links(tx, c)?;
    validate_owners(tx, c, closed.as_ref(), &incoming)?;
    if let Some(raw) = &c.closed_run_json {
        super::run::insert_capture_run_in(tx, st, faults, raw)?;
    }
    let out = upsert_in(tx, st, faults, &c.rows)?;
    faults.hit("recipe_capture.checkpoint")?;
    let receipt = serde_json::to_string(&Receipt {
        checkpoint: c.checkpoint.clone(),
        fingerprint,
    })
    .map_err(|_| refused("Invalid capture receipt"))?;
    tx.execute("INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", (CHECKPOINT_KEY, receipt))?;
    st.next();
    Ok(out)
}

impl Store {
    /// Latest local capture checkpoint. Recovery must match the device's
    /// own lineage/revision after the pending journal drains. Not a run
    /// import API; imported portable history cannot set this key.
    ///
    /// # Errors
    /// A store or unreadable checkpoint error.
    pub fn recipe_capture_checkpoint(&mut self) -> Result<Option<CaptureCheckpoint>> {
        self.read(|conn, _, _| Ok(read_receipt(conn)?.map(|r| r.checkpoint)))
    }
}
