//! Atomic recipe capture (R6, M7/M8). The core supplies the actual new row
//! identities and its post-transition session, not a request to reconstruct
//! a run from history. The local checkpoint is not a portable run record.

use std::collections::{BTreeMap, BTreeSet};

use de1_domain::{RunRecord, RunRef, RunStatus};

use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::bags::{self, Kind, RecipeEntryTaken, Take};
use super::error::{Fail, Result, StoreError};
use super::faults::Faults;
use super::write::{Outcome, RowIn, upsert_in, upsert_with_active};
use super::{Store, TxState};

const CHECKPOINT_KEY: &str = "recipe_capture_checkpoint";
const AUTHORITY_KEY: &str = "recipe_capture_authority";
const GROUND_KEY: &str = "recipe_capture_ground";
/// The generation the capture authority was made in, once the row upgrade has
/// carried it into a file of a later one ([`carry_authority`]).
const CARRIED_KEY: &str = "recipe_capture_generation";
/// A recovery made this file ([`mark_recovered`]).
const RECOVERED_KEY: &str = "recovered";
const DETACH_KEY_PREFIX: &str = "recipe_capture_detach:";

use crate::capture::{
    CaptureAuthority, CaptureCheckpoint, OpenRunProjection, OwnedShot, OwnerRelease,
    RecipeCaptureBagUpdate, RecipeCaptureCommit, RecipeCaptureDelivery, RecipeCaptureEffectMarker,
    RecipeCaptureGroupEvidence, RecipeCaptureJournalItem, RecipeCaptureLibraryEffects,
    RecipeCapturePlain, RecipeEntryWrite, RecipePlainDebit, RecipePlainPart,
};

/// The RPC that actually landed the immutable payload. A later payload-only
/// replay is still idempotent, but cannot claim to be its original delivery.
#[derive(Debug, Serialize, Deserialize)]
struct CaptureRpcIdentity {
    tab: String,
    seq: u64,
    at_ms: i64,
}

impl CaptureRpcIdentity {
    fn matches(&self, item: &RecipeCaptureJournalItem) -> bool {
        self.tab == item.tab && self.seq == item.seq && self.at_ms == item.at_ms
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Receipt {
    checkpoint: CaptureCheckpoint,
    fingerprint: [u8; 32],
    /// Older dormant receipts can still prove payload-only commits. Missing
    /// original delivery identity can never acknowledge a shell journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rpc: Option<CaptureRpcIdentity>,
    /// A newer capture must wait for the acknowledged library marker of
    /// this physical abort, even when its debit did not change a bag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ground_id: Option<String>,
    /// A numbered entry the store refused (X66): its number is used, its
    /// shots went in as plain rows, and nothing of the capture itself
    /// landed, so it proves no library effect.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    set_aside: bool,
    /// Its bags changed with it (X70): the library has no effect to apply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    took: bool,
}

/// Compact, local proof for an actual aborted pull still eligible for
/// attributed Undo. Its full telemetry stays in the one pending journal,
/// not in this map or the history table before Undo is actually kept.
#[derive(Debug, Serialize, Deserialize)]
struct GroundProof {
    run_id: String,
    marker: RecipeCaptureEffectMarker,
    row_hash: [u8; 32],
    acknowledged: bool,
}

type GroundProofs = BTreeMap<String, GroundProof>;

fn read_ground(conn: &rusqlite::Connection) -> std::result::Result<GroundProofs, Fail> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key=?1", [GROUND_KEY], |r| {
            r.get(0)
        })
        .optional()?;
    raw.map(|raw| {
        serde_json::from_str(&raw).map_err(|_| refused("Unreadable aborted-ground proof"))
    })
    .transpose()
    .map(Option::unwrap_or_default)
}

fn write_ground(tx: &Transaction<'_>, proofs: &GroundProofs) -> std::result::Result<(), Fail> {
    if proofs.is_empty() {
        tx.execute("DELETE FROM meta WHERE key=?1", [GROUND_KEY])?;
    } else {
        let raw =
            serde_json::to_string(proofs).map_err(|_| refused("Invalid aborted-ground proof"))?;
        tx.execute("INSERT INTO meta (key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", (GROUND_KEY, raw))?;
    }
    Ok(())
}

/// Whether `shot_id` is an aborted pull whose coffee is off the bag.
pub(super) fn has_ground_proof(
    conn: &rusqlite::Connection,
    shot_id: &str,
) -> std::result::Result<bool, Fail> {
    Ok(read_ground(conn)?.contains_key(shot_id))
}

/// No proof waits for a library any more (X70): the bags are here.
pub(super) fn acknowledge_all_ground(tx: &Transaction<'_>) -> std::result::Result<(), Fail> {
    let mut proofs = read_ground(tx)?;
    if proofs.values().all(|p| p.acknowledged) {
        return Ok(());
    }
    for proof in proofs.values_mut() {
        proof.acknowledged = true;
    }
    write_ground(tx, &proofs)
}

fn ground_acknowledged(receipt: Option<&Receipt>, proofs: &GroundProofs) -> bool {
    receipt.is_none_or(|receipt| {
        receipt.ground_id.as_ref().is_none_or(|id| {
            proofs.get(id).is_some_and(|proof| {
                proof.acknowledged
                    && proof.marker.stamp == receipt.checkpoint.stamp
                    && proof.marker.fingerprint == receipt.fingerprint
            })
        })
    })
}

// Bind the actual retained row, excluding only the link/name attached on
// Undo. Keep unknown raw fields in the hash as well as all telemetry/debit.
fn ground_row_hash(raw: &str) -> std::result::Result<[u8; 32], Fail> {
    let mut row: Value = serde_json::from_str(raw).map_err(|_| refused("Invalid aborted row"))?;
    let row = row
        .as_object_mut()
        .ok_or_else(|| refused("Invalid aborted row"))?;
    row.remove("run");
    row.remove("recipeName");
    let bytes = serde_json::to_vec(row).map_err(|_| refused("Invalid aborted row"))?;
    Ok(Sha256::digest(bytes).into())
}

fn refused(why: impl Into<String>) -> Fail {
    StoreError::Refused(why.into()).into()
}

/// A copied recovery file is a different authority even if a generation
/// number happens to be reused. No local checkpoint or receipt survives.
pub(super) fn invalidate_authority(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM meta WHERE key IN (?1, ?2, ?3, ?4)",
        (AUTHORITY_KEY, CHECKPOINT_KEY, GROUND_KEY, CARRIED_KEY),
    )?;
    Ok(())
}

/// This file replaces a lost one (S9), so an entry of the lost one keeps its
/// shots here ([`keep_lost_in`]). Only a recovery says so: a file made after
/// an erase has no mark, and an erase never brings a shot back (#1343).
pub(super) fn mark_recovered(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')",
        [RECOVERED_KEY],
    )
    .map(drop)
}

/// The row upgrade's copy goes on as the same authority (#1333): it holds all
/// the source held, and once the copy is the truth the source is only the old copy. So its authority
/// stays as it was, epoch and generation, and with it everything that names
/// it: the checkpoint with its open run, the abort proofs, the library's
/// marker and the inbox's entries. Before the copy takes its own `generation`.
/// One the source couldn't use, its own or another's, isn't made valid here.
pub(super) fn carry_authority(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let authority = match read_authority(tx) {
        Ok(authority) => authority,
        Err(Fail::Sql(e, _)) => return Err(e),
        Err(_) => None,
    };
    match authority {
        Some(authority) => tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (CARRIED_KEY, authority.generation.to_string()),
        ),
        None => tx.execute("DELETE FROM meta WHERE key = ?1", [CARRIED_KEY]),
    }
    .map(drop)
}

/// Whether an authority made in `made_in` is this file's: made here, or
/// carried here ([`carry_authority`]). Either will do: an older version that
/// doesn't know the carried one makes its own here.
fn authority_is_here(conn: &rusqlite::Connection, made_in: u32) -> std::result::Result<bool, Fail> {
    if made_in == generation(conn)? {
        return Ok(true);
    }
    let carried: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [CARRIED_KEY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(carried.is_some_and(|c| c.parse() == Ok(made_in)))
}

fn generation(conn: &rusqlite::Connection) -> std::result::Result<u32, Fail> {
    let raw: String =
        conn.query_row("SELECT value FROM meta WHERE key = 'generation'", [], |r| {
            r.get(0)
        })?;
    raw.parse()
        .map_err(|_| refused("Unreadable authority generation"))
}

fn read_authority(
    conn: &rusqlite::Connection,
) -> std::result::Result<Option<CaptureAuthority>, Fail> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [AUTHORITY_KEY],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    let authority: CaptureAuthority =
        serde_json::from_str(&raw).map_err(|_| refused("Unreadable capture authority"))?;
    if authority.epoch.trim().is_empty() {
        return Err(refused("Missing authority epoch"));
    }
    Ok(authority_is_here(conn, authority.generation)?.then_some(authority))
}

fn read_receipt(conn: &rusqlite::Connection) -> std::result::Result<Option<Receipt>, Fail> {
    let Some(authority) = read_authority(conn)? else {
        return Ok(None);
    };
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [CHECKPOINT_KEY],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    let receipt: Receipt =
        serde_json::from_str(&raw).map_err(|_| refused("Unreadable capture checkpoint"))?;
    if receipt.checkpoint.stamp.authority != authority {
        return Err(refused("Capture receipt belongs to another authority"));
    }
    Ok(Some(receipt))
}

fn current_open(
    conn: &rusqlite::Connection,
) -> std::result::Result<Option<OpenRunProjection>, Fail> {
    Ok(read_receipt(conn)?.and_then(|r| r.checkpoint.open_run))
}

/// Exact local detach evidence belongs to the shot, not the latest receipt.
/// A later capture replaces that receipt but must not resurrect the old link.
/// Only an actual detach writes this fact: missing positive ownership by
/// itself says nothing about superseded, opaque or dangling history rows.
/// Like the row itself, the evidence survives a local recovery copy; it is
/// not a session authority or a portable record.
pub(super) fn clear_local_detach(
    tx: &Transaction<'_>,
    row: &mut Value,
) -> std::result::Result<bool, Fail> {
    let Some(link) = row.get("run").and_then(RunRef::from_value) else {
        return Ok(false);
    };
    let Some(id) = crate::derive::row_id(row) else {
        return Ok(false);
    };
    let raw: Option<String> = tx
        .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
        .query_row([format!("{DETACH_KEY_PREFIX}{id}")], |r| r.get(0))
        .optional()?;
    let Some(raw) = raw else {
        return Ok(false);
    };
    let release: OwnerRelease =
        serde_json::from_str(&raw).map_err(|_| refused("Unreadable local detach evidence"))?;
    let OwnerRelease::Detach { owner, recipe_name } = release else {
        return Err(refused("Invalid local detach evidence"));
    };
    if owner.id != id {
        return Err(refused(
            "Local detach evidence has a different shot identity",
        ));
    }
    if owner.link != link {
        return Ok(false);
    }
    let obj = row
        .as_object_mut()
        .ok_or_else(|| refused("Unreadable detached shot"))?;
    obj.remove("run");
    if obj.get("recipeName").and_then(Value::as_str) == Some(recipe_name.as_str()) {
        obj.remove("recipeName");
    }
    Ok(true)
}

/// The ordinary row writer may edit a shot's metadata, but never sever
/// active ownership or delete/tombstone it outside a recipe transaction.
pub(super) fn guard_active_row(
    open: Option<&OpenRunProjection>,
    row: &Value,
) -> std::result::Result<(), Fail> {
    let Some(owner) = open.and_then(|open| {
        open.shots
            .iter()
            .find(|o| crate::derive::row_id(row) == Some(o.id.as_str()))
    }) else {
        return Ok(());
    };
    if row.get("run").and_then(RunRef::from_value).as_ref() != Some(&owner.link)
        || row.get("deletedAt").is_some_and(|v| !v.is_null())
    {
        return Err(refused("Active shot ownership needs a recipe transaction"));
    }
    Ok(())
}

pub(super) fn active_projection(
    conn: &rusqlite::Connection,
) -> std::result::Result<Option<OpenRunProjection>, Fail> {
    current_open(conn)
}

pub(super) fn guard_active_delete(
    conn: &rusqlite::Connection,
    ids: &[String],
) -> std::result::Result<(), Fail> {
    if current_open(conn)?.is_some_and(|open| open.shots.iter().any(|o| ids.contains(&o.id))) {
        return Err(refused("Cannot delete an actively owned shot"));
    }
    Ok(())
}

pub(super) fn guard_active_run(
    conn: &rusqlite::Connection,
    id: &str,
) -> std::result::Result<(), Fail> {
    if current_open(conn)?.is_some_and(|open| open.run_id == id) {
        return Err(refused("An active run cannot be replaced by history"));
    }
    Ok(())
}

fn fingerprint(c: &RecipeCaptureCommit) -> std::result::Result<[u8; 32], Fail> {
    c.fingerprint()
        .map_err(|_| refused("Invalid capture payload"))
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
    if let Some(marker) = &c.expected_library_effect
        && (marker.stamp.authority != stamp.authority
            || (marker.stamp.lineage == stamp.lineage && marker.stamp.revision >= stamp.revision)
            || (c.component_debit.is_none()
                && c.brew_debit.is_none()
                && c.aborted_ground.is_none()))
    {
        return Err(refused("Invalid library effect predecessor"));
    }
    // Empty current ownership need not mean an empty active history group:
    // a lost redo may have left superseded linked rows. Do not replace this
    // run by a pick until an explicit terminal/abandon contract exists.
    if !c.session_only
        && let Some(previous) = previous
        && let Some(open) = previous.checkpoint.open_run.as_ref()
        && (c.run_id != open.run_id
            || (c.closed_run_json.is_none() && previous.checkpoint.stamp.lineage != stamp.lineage))
    {
        return Err(refused(
            "Close the previous active run before replacing its ownership",
        ));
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

/// Use the canonical raw link parser, including held or tombstoned rows:
/// empty current positive ownership is not proof of an unused group.
fn group_has_rows(tx: &Connection, id: &str) -> std::result::Result<bool, Fail> {
    group_has(tx, id, |_| true)
}

/// A whole-run row is unique even if it is held or tombstoned. A mixed run
/// may legitimately already have older linked machine shots.
fn group_has_summary(tx: &Transaction<'_>, id: &str) -> std::result::Result<bool, Fail> {
    group_has(tx, id, |row| {
        row.get("runOnly").and_then(Value::as_bool) == Some(true)
            || row.get("brewMethod").is_some_and(|v| !v.is_null())
    })
}

fn group_has(
    tx: &Connection,
    id: &str,
    matches: impl Fn(&Value) -> bool,
) -> std::result::Result<bool, Fail> {
    let mut stmt = tx.prepare("SELECT row_json FROM shot")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        if let Ok(row) = serde_json::from_str::<Value>(&raw)
            && row
                .get("run")
                .and_then(RunRef::from_value)
                .is_some_and(|link| link.run_id == id)
            && matches(&row)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn validate_session_only(
    tx: &Transaction<'_>,
    previous: Option<&Receipt>,
    c: &RecipeCaptureCommit,
) -> std::result::Result<(), Fail> {
    if !c.rows.is_empty()
        || c.closed_run_json.is_some()
        || c.brew_debit.is_some()
        || c.component_debit.is_some()
        || (c.expected_library_effect.is_some() && c.aborted_ground.is_none())
        || c.prior_abort.is_some()
        || !c.replaced_shots.is_empty()
        || !c.released_shots.is_empty()
    {
        return Err(refused("Session-only checkpoint cannot change history"));
    }
    let old = previous.and_then(|r| r.checkpoint.open_run.as_ref());
    let next = c.checkpoint.open_run.as_ref();
    if next.is_some_and(|open| open.run_id != c.run_id) {
        return Err(refused("Invalid session run identity"));
    }
    if let (Some(old), Some(next)) = (old, next)
        && old.run_id == next.run_id
    {
        if old != next
            || previous.is_some_and(|r| r.checkpoint.stamp.lineage != c.checkpoint.stamp.lineage)
        {
            return Err(refused(
                "Session-only checkpoint changed active owners or lineage",
            ));
        }
        return Ok(());
    }
    if let Some(old) = old
        && (!old.shots.is_empty() || group_has_rows(tx, &old.run_id)?)
    {
        return Err(refused("Close the previous active history group first"));
    }
    if let Some(next) = next
        && (!next.shots.is_empty() || group_has_rows(tx, &next.run_id)?)
    {
        return Err(refused("A new arm cannot attach existing history"));
    }
    Ok(())
}

/// New captures use a strict link even though existing history is read
/// leniently. No rewrite of a prior row, including held/deleted rows.
fn new_links(
    tx: &Transaction<'_>,
    c: &RecipeCaptureCommit,
    summary: Option<&OwnedShot>,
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
            || (value.get("runOnly").and_then(Value::as_bool) == Some(true)
                && !summary.is_some_and(|s| s.id == id && s.link == link))
            || (value.get("brewMethod").and_then(Value::as_str).is_some()
                && !summary.is_some_and(|s| s.id == id && s.link == link))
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
    tx: &rusqlite::Connection,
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

fn preserve_previous_owners(
    tx: &Transaction<'_>,
    previous: Option<&Receipt>,
    c: &RecipeCaptureCommit,
    closed: Option<&Value>,
    incoming: &BTreeMap<String, RunRef>,
) -> std::result::Result<(), Fail> {
    let Some(previous) = previous else {
        return if c.replaced_shots.is_empty() && c.released_shots.is_empty() {
            Ok(())
        } else {
            Err(refused("No previous capture to replace or release"))
        };
    };
    let closing_release = !c.released_shots.is_empty();
    if closing_release
        && (closed.and_then(|r| r.get("status")).and_then(Value::as_str) != Some("partial")
            || !c.rows.is_empty()
            || !c.replaced_shots.is_empty()
            || c.checkpoint.open_run.is_some()
            || previous.checkpoint.stamp.lineage != c.checkpoint.stamp.lineage)
    {
        return Err(refused(
            "Closing owner release requires a rowless Partial close",
        ));
    }
    let mut released = 0;
    let mut replaced = 0;
    if let Some(old) = &previous.checkpoint.open_run {
        for owner in &old.shots {
            let part = closed.and_then(|closed| {
                closed
                    .get("parts")?
                    .as_array()?
                    .get(usize::try_from(owner.link.step_no.checked_sub(1)?).ok()?)
                    .filter(|p| {
                        p.get("stepId").and_then(Value::as_str) == Some(owner.link.step_id.as_str())
                    })
            });
            let target_id = if closed.is_some() {
                part.and_then(|p| p.get("shotId")).and_then(Value::as_str)
            } else {
                c.checkpoint
                    .open_run
                    .as_ref()
                    .filter(|open| open.run_id == old.run_id)
                    .and_then(|open| open.shots.iter().find(|next| next.link == owner.link))
                    .map(|next| next.id.as_str())
            };
            if target_id == Some(owner.id.as_str()) {
                continue;
            }
            if closing_release && c.released_shots.iter().any(|release| matches!(release, OwnerRelease::Unconfirmed { owner: released } if released == owner)) {
                // The actual interrupted redo's result was lost, not
                // detached. Keep its prior linked row byte-identical. Only
                // the exact closed part may become Unconfirmed without it.
                let parts = closed.and_then(|r| r.get("parts")).and_then(Value::as_array).ok_or_else(|| refused("Missing closing parts"))?;
                if owner.link.run_id != c.run_id
                    || usize::try_from(owner.link.step_count).ok() != Some(parts.len())
                    || parts.iter().filter(|p| p.get("stepId").and_then(Value::as_str) == Some(owner.link.step_id.as_str())).count() != 1
                    || !part.is_some_and(|p| p.get("kind").and_then(Value::as_str) == Some("shot")
                        && p.get("status").and_then(Value::as_str) == Some("unconfirmed")
                        && p.get("shotId").is_none_or(Value::is_null))
                {
                    return Err(refused("Closing release needs the exact Unconfirmed shot part"));
                }
                check_owner(tx, &BTreeMap::new(), &owner.id, &owner.link)?;
                released += 1;
                continue;
            }
            // A real replacement is an explicit exact prior-owner proof plus
            // a new row with the same RunRef, positively owned at the new
            // checkpoint (or Redone in the closing record). The superseded
            // row stays linked, byte-identical, and part of X42's active cut.
            if previous.checkpoint.stamp.lineage != c.checkpoint.stamp.lineage
                || !c.replaced_shots.contains(owner)
                || target_id.and_then(|id| incoming.get(id)) != Some(&owner.link)
                || (closed.is_some()
                    && part.and_then(|p| p.get("status")).and_then(Value::as_str) != Some("redone"))
            {
                return Err(refused(
                    "Active detach, redo or abandon needs an ownership transaction",
                ));
            }
            check_owner(tx, &BTreeMap::new(), &owner.id, &owner.link)?;
            replaced += 1;
        }
    }
    if replaced != c.replaced_shots.len() || released != c.released_shots.len() {
        return Err(refused("Unexpected or duplicate replacement/release owner"));
    }
    Ok(())
}

fn active_release_rows(
    tx: &Transaction<'_>,
    previous: Option<&Receipt>,
    c: &RecipeCaptureCommit,
) -> std::result::Result<Vec<RowIn>, Fail> {
    let old = previous
        .and_then(|r| r.checkpoint.open_run.as_ref())
        .ok_or_else(|| refused("No active owners to release"))?;
    let next = c
        .checkpoint
        .open_run
        .as_ref()
        .ok_or_else(|| refused("Release requires the same open run"))?;
    if old.run_id != c.run_id
        || next.run_id != old.run_id
        || !c.rows.is_empty()
        || c.closed_run_json.is_some()
        || !c.replaced_shots.is_empty()
    {
        return Err(refused(
            "Owner release must be a standalone active run transition",
        ));
    }
    let mut released = BTreeSet::new();
    let mut patches = Vec::new();
    for release in &c.released_shots {
        let owner = release.owner();
        if !old.shots.contains(owner) || !released.insert(&owner.id) {
            return Err(refused("Unknown or repeated active owner release"));
        }
        check_owner(tx, &BTreeMap::new(), &owner.id, &owner.link)?;
        if let OwnerRelease::Detach { recipe_name, .. } = release {
            let raw: String = tx.query_row("SELECT row_json FROM shot WHERE id = ?1 AND hold_delete = 0 AND deleted_at IS NULL", [&owner.id], |r| r.get(0))?;
            let mut row: Value =
                serde_json::from_str(&raw).map_err(|_| refused("Unreadable detached shot"))?;
            if row
                .get("recipeName")
                .is_some_and(|name| !name.is_null() && name.as_str() != Some(recipe_name.as_str()))
            {
                return Err(refused("Shot has a different recipe name"));
            }
            let row_obj = row
                .as_object_mut()
                .ok_or_else(|| refused("Unreadable detached shot"))?;
            row_obj.remove("run");
            row_obj.remove("recipeName");
            patches.push(RowIn::new(row.to_string()));
        }
    }
    if old.shots.len() - released.len() != next.shots.len()
        || old
            .shots
            .iter()
            .filter(|owner| !released.contains(&owner.id))
            .any(|owner| !next.shots.contains(owner))
    {
        return Err(refused("Release changed an unrelated positive owner"));
    }
    Ok(patches)
}

/// `debit` when it is for `shot`'s own bag, never another's.
fn own_debit(
    debit: Option<RecipePlainDebit>,
    shot: &Value,
    left_out: &mut Vec<String>,
) -> Option<RecipePlainDebit> {
    let debit = debit?;
    if shot.pointer("/bean/beanId").and_then(Value::as_str) == Some(debit.bean_id.as_str()) {
        return Some(debit);
    }
    left_out.push("A bag update was for another bag than its shot's; no bag was changed".into());
    None
}

/// One exact independent whole-run summary, never a positive shot part.
/// Mixed hand brews may also close actual machine owners in this transaction.
fn validate_summary(
    tx: &Transaction<'_>,
    previous: Option<&Receipt>,
    c: &RecipeCaptureCommit,
    closed: Option<&Value>,
) -> std::result::Result<Option<OwnedShot>, Fail> {
    let Some(closed) = closed else {
        return if c.brew_debit.is_none() {
            Ok(None)
        } else {
            Err(refused("Brew debit has no closing run"))
        };
    };
    let record =
        RunRecord::from_value(closed.clone()).map_err(|_| refused("Invalid summary record"))?;
    let requires_brew =
        matches!(&record.recipe, de1_domain::RecipeEntry::Doc(doc) if doc.brew.is_some());
    let Some(id) = record.summary_shot_id.as_deref() else {
        return if requires_brew
            || record.resolved_brew.is_some()
            || record.summary_brew_live
            || c.brew_debit.is_some()
        {
            Err(refused("Hand-brew close requires its exact summary row"))
        } else {
            Ok(None)
        };
    };
    let old = previous
        .and_then(|r| r.checkpoint.open_run.as_ref())
        .filter(|old| old.run_id == c.run_id)
        .ok_or_else(|| refused("Summary close requires exact previous active group"))?;
    if !c.released_shots.is_empty() {
        return Err(refused(
            "Summary and interrupted owner release require a separate close contract",
        ));
    }
    let mut rows = c.rows.iter().filter(|row| {
        serde_json::from_str::<Value>(&row.row_json)
            .ok()
            .is_some_and(|v| crate::derive::row_id(&v) == Some(id))
    });
    let row = rows.next().ok_or_else(|| refused("Missing summary row"))?;
    if rows.next().is_some() || row.heavy.is_some() || row.pulled {
        return Err(refused("Invalid or duplicate summary payload"));
    }
    let actual = de1_domain::StoredShot::from_json(&row.row_json)
        .map_err(|_| refused("Invalid summary row"))?;
    if actual.run_only {
        if c.rows.len() != 1
            || !c.replaced_shots.is_empty()
            || !old.shots.is_empty()
            || c.brew_debit.is_some()
            || group_has_rows(tx, &c.run_id)?
            || record
                .run_only_row_for_empty_group(actual.record.duration)
                .as_ref()
                != Some(&actual)
        {
            return Err(refused("Run-only row does not match an empty closed group"));
        }
    } else {
        let matches = c.brew_debit.as_ref().map_or_else(
            || record.matches_recovered_brew_row(&actual),
            |plan| record.matches_live_brew_row(&actual, plan),
        );
        if !matches || group_has_summary(tx, &c.run_id)? {
            return Err(refused("Hand-brew summary is not an exact new close row"));
        }
        // A same-bag component in this closing transaction must already
        // carry its existing shot debit. The trusted shell supplies the
        // ordered post-component balance in the summary plan, not a new
        // speculative debit over the pre-component bag.
        if c.brew_debit.is_some()
            && let Some(bean_id) = actual
                .bean
                .as_ref()
                .and_then(|bean| bean.bean_id.as_deref())
        {
            for component in &c.rows {
                let row: Value = serde_json::from_str(&component.row_json)
                    .map_err(|_| refused("Invalid summary component"))?;
                if crate::derive::row_id(&row) != Some(id)
                    && row.pointer("/bean/beanId").and_then(Value::as_str) == Some(bean_id)
                    && !row
                        .get("bagDebit")
                        .and_then(Value::as_f64)
                        .is_some_and(|g| g.is_finite() && g >= 0.0)
                {
                    return Err(refused("Closing component's bag effect is missing"));
                }
            }
        }
    }
    let link = actual
        .run
        .ok_or_else(|| refused("Missing summary locator"))?;
    Ok(Some(OwnedShot {
        id: actual.id,
        link,
    }))
}

/// A planned physical component is exactly one new actual machine row,
/// independent of any summary. A same-bag live summary must use its
/// exact post-component facts, not just a row with a nonnegative stamp.
fn validate_component_debit(
    c: &RecipeCaptureCommit,
    summary: Option<&OwnedShot>,
) -> std::result::Result<(), Fail> {
    let Some(plan) = &c.component_debit else {
        return Ok(());
    };
    let mut rows = c.rows.iter().filter(|r| {
        serde_json::from_str::<Value>(&r.row_json)
            .ok()
            .is_none_or(|v| {
                summary.is_none_or(|summary| crate::derive::row_id(&v) != Some(summary.id.as_str()))
            })
    });
    let row = rows
        .next()
        .ok_or_else(|| refused("Missing planned component row"))?;
    if rows.next().is_some() || row.pulled {
        return Err(refused("Invalid planned component rows"));
    }
    let actual = de1_domain::StoredShot::from_json(&row.row_json)
        .map_err(|_| refused("Unreadable component row"))?;
    if !plan.matches(&actual) {
        return Err(refused("Component debit does not match its actual row"));
    }
    if let Some(summary_plan) = &c.brew_debit
        && let Some(bean_id) = actual
            .bean
            .as_ref()
            .and_then(|bean| bean.bean_id.as_deref())
    {
        let summary_row = c
            .rows
            .iter()
            .find_map(|row| {
                let shot = de1_domain::StoredShot::from_json(&row.row_json).ok()?;
                (shot.id == summary_plan.row_id).then_some(shot)
            })
            .ok_or_else(|| refused("Missing planned summary"))?;
        if summary_row
            .bean
            .as_ref()
            .and_then(|bean| bean.bean_id.as_deref())
            == Some(bean_id)
            && summary_plan.bag != plan.post_bag()
        {
            return Err(refused(
                "Summary debit does not follow component bag balance",
            ));
        }
    }
    Ok(())
}

/// Add a new physical-abort proof as part of its rowless capture, or
/// consume the exact acknowledged proof of a row kept later by Undo.
fn validate_ground(
    tx: &Transaction<'_>,
    c: &RecipeCaptureCommit,
    previous: Option<&Receipt>,
    summary: Option<&OwnedShot>,
    hash: [u8; 32],
    takes: bool,
    proofs: &mut GroundProofs,
) -> std::result::Result<Option<String>, Fail> {
    if let Some(ground) = &c.aborted_ground {
        let row = de1_domain::StoredShot::from_json(&ground.shot_json)
            .map_err(|_| refused("Unreadable actual abort"))?;
        let old = previous.and_then(|r| r.checkpoint.open_run.as_ref());
        let next = c.checkpoint.open_run.as_ref();
        let raw: Value =
            serde_json::from_str(&ground.shot_json).map_err(|_| refused("Invalid actual abort"))?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM shot WHERE id=?1)",
            [&row.id],
            |r| r.get(0),
        )?;
        if !c.session_only
            || c.prior_abort.is_some()
            || old.is_none()
            || old != next
            || crate::derive::row_id(&raw) != Some(row.id.as_str())
            || row.id.trim().is_empty()
            || !ground.plan.matches_aborted(&row)
            || row.deleted_at.is_some()
            || exists
            || proofs.contains_key(&row.id)
        {
            return Err(refused(
                "Invalid or duplicate rowless aborted-ground effect",
            ));
        }
        proofs.insert(
            row.id.clone(),
            GroundProof {
                run_id: c.run_id.clone(),
                marker: RecipeCaptureEffectMarker {
                    stamp: c.checkpoint.stamp.clone(),
                    fingerprint: hash,
                },
                row_hash: ground_row_hash(&ground.shot_json)?,
                acknowledged: takes,
            },
        );
        return Ok(Some(row.id));
    }
    let mut consumed = false;
    let mut components = 0;
    for row in &c.rows {
        let raw: Value =
            serde_json::from_str(&row.row_json).map_err(|_| refused("Invalid capture row"))?;
        let id = crate::derive::row_id(&raw).ok_or_else(|| refused("Missing capture row id"))?;
        if summary.is_some_and(|summary| summary.id == id) {
            continue;
        }
        components += 1;
        let Some(proof) = proofs.get(id) else {
            continue;
        };
        if consumed
            || c.component_debit.is_some()
            || c.prior_abort.as_ref() != Some(&proof.marker)
            || !proof.acknowledged
            || proof.run_id != c.run_id
            || proof.marker.stamp.authority != c.checkpoint.stamp.authority
            || proof.row_hash != ground_row_hash(&row.row_json)?
            || row.heavy.is_some()
        {
            return Err(refused(
                "Undo does not match acknowledged original aborted-ground effect",
            ));
        }
        proofs.remove(id);
        consumed = true;
    }
    if c.prior_abort.is_some() != consumed || (consumed && components != 1) {
        return Err(refused("Missing exact prior-abort proof"));
    }
    // Undo can remain ordinary after the group closes. No proof from a
    // closed or superseded group may authorize a new attributed row.
    let active = c
        .checkpoint
        .open_run
        .as_ref()
        .map(|open| open.run_id.as_str());
    proofs.retain(|_, proof| Some(proof.run_id.as_str()) == active);
    Ok(None)
}

// Fold component and summary in actual capture order against the caller's
// current library. Output is one CAS per changed bag, never intermediate
// writes. A missing component plan cannot be treated as already debited;
// discarded/Undo's prior effect needs its separate durable proof first.
fn library_effect_updates(
    c: &RecipeCaptureCommit,
    bags: &[de1_domain::BrewDebitBag],
) -> std::result::Result<Vec<RecipeCaptureBagUpdate>, String> {
    let mut rows: Vec<_> = c
        .rows
        .iter()
        .map(|row| {
            de1_domain::StoredShot::from_json(&row.row_json)
                .map_err(|_| "Invalid captured row".to_owned())
        })
        .collect::<std::result::Result<_, _>>()?;
    if rows.iter().any(|row| {
        !row.run_only
            && row.brew_method.is_none()
            && c.prior_abort.is_none()
            && c.component_debit
                .as_ref()
                .is_none_or(|plan| plan.row_id != row.id)
    }) {
        return Err("Missing exact component debit or prior-abort effect proof".into());
    }
    if let Some(ground) = &c.aborted_ground {
        rows.push(
            de1_domain::StoredShot::from_json(&ground.shot_json)
                .map_err(|_| "Invalid actual abort".to_owned())?,
        );
    }
    let mut working = BTreeMap::new();
    for bag in bags {
        if working.insert(bag.bean_id.as_str(), bag.weight).is_some() {
            return Err("Duplicate local bag identity".into());
        }
    }
    let mut updates = BTreeMap::<String, RecipeCaptureBagUpdate>::new();
    let plans = c
        .component_debit
        .as_ref()
        .or_else(|| c.aborted_ground.as_ref().map(|g| &g.plan))
        .map(|p| (&p.row_id, p.bag.as_ref(), &p.debit))
        .into_iter()
        .chain(
            c.brew_debit
                .as_ref()
                .map(|p| (&p.row_id, p.bag.as_ref(), &p.debit)),
        );
    for (row_id, bag, debit) in plans {
        let row = rows
            .iter()
            .find(|row| row.id == *row_id)
            .ok_or("Missing exact effect row")?;
        let Some(bean_id) = row.bean.as_ref().and_then(|bean| bean.bean_id.as_deref()) else {
            continue;
        };
        let current = working.get(bean_id).copied();
        if current != bag.map(|b| b.weight) {
            return Err("Local bag balance changed before capture effects".into());
        }
        if let Some(remaining) = debit.remaining {
            let before = current.ok_or("Missing local debit bag")?;
            let update = updates
                .entry(bean_id.to_owned())
                .or_insert(RecipeCaptureBagUpdate {
                    bean_id: bean_id.to_owned(),
                    before,
                    remaining,
                    emptied: false,
                });
            update.remaining = remaining;
            update.emptied |= debit.emptied;
            working.insert(
                bean_id,
                de1_domain::BagWeight {
                    remaining,
                    ..before
                },
            );
        }
    }
    Ok(updates.into_values().collect())
}

fn validate_owners(
    tx: &Transaction<'_>,
    previous: Option<&Receipt>,
    c: &RecipeCaptureCommit,
    closed: Option<&Value>,
    incoming: &BTreeMap<String, RunRef>,
    summary: Option<&OwnedShot>,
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
        if let Some(summary) = summary {
            if !matched.insert(summary.id.clone()) {
                return Err(refused("Summary cannot be a positive shot part"));
            }
            check_owner(tx, incoming, &summary.id, &summary.link)?;
        }
        // A validated closing Unconfirmed release or an exact prior active
        // group's canonical linked row represents this run. An empty positive
        // projection alone does not mean it needs a new summary. Check raw
        // evidence again in the commit transaction, never trust a shell flag.
        if matched.is_empty()
            && c.released_shots.is_empty()
            && (previous
                .and_then(|r| r.checkpoint.open_run.as_ref())
                .is_none_or(|open| open.run_id != c.run_id)
                || !group_has_rows(tx, &c.run_id)?)
        {
            return Err(refused("Shot-less close needs a separate row contract"));
        }
    }
    if incoming.keys().any(|id| !matched.contains(id)) {
        return Err(refused("Capture row has no positive run owner"));
    }
    Ok(())
}

/// The close without its run-only row, for a run that already has a row
/// in History (X66): the stored record then names no summary row.
fn without_run_only(c: &RecipeCaptureCommit) -> std::result::Result<RecipeCaptureCommit, Fail> {
    let raw = c
        .closed_run_json
        .as_ref()
        .ok_or_else(|| refused("A run-only row needs its close"))?;
    let mut record: Value = serde_json::from_str(raw).map_err(|_| refused("Invalid closed run"))?;
    let id = record
        .as_object_mut()
        .and_then(|o| o.remove("summaryShotId"))
        .and_then(|id| id.as_str().map(str::to_owned))
        .ok_or_else(|| refused("A run-only row needs its close"))?;
    let mut trimmed = c.clone();
    let before = trimmed.rows.len();
    trimmed.rows.retain(|row| {
        serde_json::from_str::<Value>(&row.row_json)
            .ok()
            .is_none_or(|v| {
                crate::derive::row_id(&v) != Some(id.as_str())
                    || v.get("runOnly").and_then(Value::as_bool) != Some(true)
            })
    });
    if trimmed.rows.len() + 1 != before {
        return Err(refused("Only a run-only row can wait on its run's rows"));
    }
    trimmed.closed_run_json =
        Some(serde_json::to_string(&record).map_err(|_| refused("Invalid closed run"))?);
    trimmed.run_only_if_no_rows = false;
    Ok(trimmed)
}

/// Which of the entry's rows take, and at what dose. One with no plan, an
/// Undo's or a recovered one, never takes a whole dose.
fn entry_takes(c: &RecipeCaptureCommit, rows: &[RowIn]) -> BTreeMap<String, Take> {
    let own = |bag: Option<&de1_domain::BrewDebitBag>, row: &Value| {
        bag.is_none_or(|b| bean_of(row).as_deref() == Some(b.bean_id.as_str()))
    };
    rows.iter()
        .filter_map(|row| serde_json::from_str::<Value>(&row.row_json).ok())
        .filter_map(|row| {
            let id = crate::derive::row_id(&row)?.to_owned();
            let component = c
                .component_debit
                .as_ref()
                .filter(|d| d.row_id == id && own(d.bag.as_ref(), &row));
            let brew = c
                .brew_debit
                .as_ref()
                .filter(|d| d.row_id == id && own(d.bag.as_ref(), &row));
            let take = Take {
                kind: if component.is_some() || brew.is_some() {
                    Kind::New
                } else {
                    Kind::Edit
                },
                dose_g: component.and_then(|d| d.dose_g),
            };
            Some((id, take))
        })
        .collect()
}

fn bean_of(row: &Value) -> Option<String> {
    row.pointer("/bean/beanId")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The bags whose weight here isn't the one the entry's plan was worked out
/// from: `None` when it can be written as it is. A plan for a shot that is
/// paid already has nothing to say, and what follows it on its bag is worked
/// out here.
fn plan_again(
    conn: &Connection,
    c: &RecipeCaptureCommit,
) -> std::result::Result<Option<Vec<de1_domain::BrewDebitBag>>, Fail> {
    let ground = c.aborted_ground.as_ref();
    let shots: Vec<Value> = c
        .rows
        .iter()
        .map(|r| r.row_json.as_str())
        .chain(ground.map(|g| g.shot_json.as_str()))
        .filter_map(|raw| serde_json::from_str(raw).ok())
        .collect();
    let plans = c
        .component_debit
        .as_ref()
        .or(ground.map(|g| &g.plan))
        .map(|p| (&p.row_id, p.bag.as_ref(), &p.debit))
        .into_iter()
        .chain(
            c.brew_debit
                .as_ref()
                .map(|p| (&p.row_id, p.bag.as_ref(), &p.debit)),
        );
    let mut named = BTreeSet::new();
    let mut paid = BTreeSet::new();
    let mut now = BTreeMap::new();
    let mut stale = false;
    for (row_id, bag, debit) in plans {
        let Some(bean_id) = shots
            .iter()
            .find(|row| crate::derive::row_id(row) == Some(row_id.as_str()))
            .and_then(bean_of)
        else {
            continue;
        };
        if bags::is_paid(conn, row_id)? {
            paid.insert(bean_id);
            continue;
        }
        if paid.contains(&bean_id) {
            continue;
        }
        named.insert(bean_id.clone());
        let here = match now.get(&bean_id) {
            Some(weight) => Some(*weight),
            None => bags::weights_of(conn, &BTreeSet::from([bean_id.clone()]))?
                .first()
                .map(|b| b.weight),
        };
        // Another bag's plan is refused below; no weight mends it.
        stale |= bag.is_none_or(|b| b.bean_id == bean_id) && bag.map(|b| b.weight) != here;
        if let (Some(weight), Some(remaining)) = (here, debit.remaining) {
            now.insert(
                bean_id,
                de1_domain::BagWeight {
                    remaining,
                    ..weight
                },
            );
        }
    }
    if stale {
        Ok(Some(bags::weights_of(conn, &named)?))
    } else {
        Ok(None)
    }
}

/// The entry's rows with the machine's shot before a hand brew: their debits
/// follow each other.
fn in_debit_order(c: &RecipeCaptureCommit) -> Vec<RowIn> {
    let mut rows = c.rows.clone();
    rows.sort_by_key(|row| {
        c.brew_debit.as_ref().is_some_and(|brew| {
            serde_json::from_str::<Value>(&row.row_json)
                .ok()
                .is_some_and(|v| crate::derive::row_id(&v) == Some(brew.row_id.as_str()))
        })
    });
    rows
}

/// `takes`: its bags change here, in this transaction (X70). Without it the
/// shell applies them to the library afterwards.
pub(super) fn capture_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    faults: &Faults,
    c: &RecipeCaptureCommit,
    rpc: Option<(&str, u64, i64)>,
    takes: bool,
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
    if read_authority(tx)?.as_ref() != Some(&c.checkpoint.stamp.authority) {
        return Err(refused("Capture authority changed"));
    }
    let fingerprint = fingerprint(c)?;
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
    // The receipt keeps the payload as sent; what lands may leave out the
    // run-only row the run no longer needs.
    let trimmed;
    let c = if c.run_only_if_no_rows && group_has_rows(tx, &c.run_id)? {
        trimmed = without_run_only(c)?;
        &trimmed
    } else {
        c
    };
    validate_stamp(c, previous.as_ref())?;
    let mut ground = read_ground(tx)?;
    if !ground_acknowledged(previous.as_ref(), &ground) {
        return Err(refused(
            "Previous physical abort awaits durable library acknowledgement",
        ));
    }
    if c.session_only {
        validate_session_only(tx, previous.as_ref(), c)?;
    } else if c.closed_run_json.is_none()
        && ((c.rows.is_empty() && c.released_shots.is_empty())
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
    // A session-only checkpoint with no open run records nothing about the
    // run it names (validate_session_only): after an early End the session
    // still holds the ended run, and its next checkpoints name it (#1187).
    let names_only =
        c.session_only && c.checkpoint.open_run.is_none() && c.aborted_ground.is_none();
    if run_exists && !names_only {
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
    if closed.is_some()
        && c.checkpoint
            .open_run
            .as_ref()
            .is_some_and(|open| !open.shots.is_empty())
    {
        return Err(refused("A rearmed run cannot already own shots"));
    }
    let summary = validate_summary(tx, previous.as_ref(), c, closed.as_ref())?;
    validate_component_debit(c, summary.as_ref())?;
    let ground_id = validate_ground(
        tx,
        c,
        previous.as_ref(),
        summary.as_ref(),
        fingerprint,
        takes,
        &mut ground,
    )?;
    let incoming = new_links(tx, c, summary.as_ref())?;
    let patches = if c.released_shots.is_empty() || closed.is_some() {
        preserve_previous_owners(tx, previous.as_ref(), c, closed.as_ref(), &incoming)?;
        Vec::new()
    } else {
        active_release_rows(tx, previous.as_ref(), c)?
    };
    validate_owners(
        tx,
        previous.as_ref(),
        c,
        closed.as_ref(),
        &incoming,
        summary.as_ref(),
    )?;
    if let Some(raw) = &c.closed_run_json {
        super::run::insert_capture_run_in(tx, st, faults, raw)?;
    }
    let out = if c.released_shots.is_empty() || closed.is_some() {
        let ordered;
        let rows = if takes {
            st.bags.takes = entry_takes(c, &c.rows);
            ordered = in_debit_order(c);
            &ordered
        } else {
            &c.rows
        };
        upsert_in(tx, st, faults, rows)?
    } else {
        upsert_with_active(tx, st, faults, &patches, c.checkpoint.open_run.as_ref())?
    };
    for patch in &patches {
        let row: Value =
            serde_json::from_str(&patch.row_json).map_err(|_| refused("Invalid detach patch"))?;
        let id =
            crate::derive::row_id(&row).ok_or_else(|| refused("Missing detached shot identity"))?;
        let landed: Option<String> = tx.query_row("SELECT row_json FROM shot WHERE id = ?1 AND hold_delete = 0 AND deleted_at IS NULL", [id], |r| r.get(0)).optional()?;
        if landed.as_deref() != Some(patch.row_json.as_str()) {
            return Err(refused("Detached shot changed before receipt"));
        }
    }
    // Confirm actual durable links after the ordinary row normalizer, not
    // merely the input. A skipped or rewritten row cannot authorize receipt.
    for (id, link) in &incoming {
        check_owner(tx, &BTreeMap::new(), id, link)?;
    }
    validate_owners(
        tx,
        previous.as_ref(),
        c,
        closed.as_ref(),
        &BTreeMap::new(),
        summary.as_ref(),
    )?;
    if !out.duplicates.is_empty() {
        return Err(refused("Capture row was not inserted"));
    }
    // Retain the exact negative fact independently of the bounded latest
    // receipt, so a subsequent metadata save cannot undo a committed detach.
    for release in &c.released_shots {
        if let OwnerRelease::Detach { owner, .. } = release {
            let raw = serde_json::to_string(release)
                .map_err(|_| refused("Invalid local detach evidence"))?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)",
                (format!("{DETACH_KEY_PREFIX}{}", owner.id), raw),
            )?;
        }
    }
    if let Some(effect) = c.aborted_ground.as_ref().filter(|_| takes) {
        take_ground(tx, st, effect)?;
    }
    write_ground(tx, &ground)?;
    faults.hit("recipe_capture.checkpoint")?;
    let receipt = serde_json::to_string(&Receipt {
        checkpoint: c.checkpoint.clone(),
        fingerprint,
        rpc: rpc.map(|(tab, seq, at_ms)| CaptureRpcIdentity {
            tab: tab.to_owned(),
            seq,
            at_ms,
        }),
        ground_id,
        set_aside: false,
        took: takes,
    })
    .map_err(|_| refused("Invalid capture receipt"))?;
    tx.execute("INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", (CHECKPOINT_KEY, receipt))?;
    st.next();
    Ok(out)
}

/// An aborted pull's coffee, from its own bag.
fn take_ground(
    tx: &Transaction<'_>,
    st: &mut TxState,
    effect: &de1_domain::AbortedGroundEffect,
) -> std::result::Result<(), Fail> {
    let shot: Value = serde_json::from_str(&effect.shot_json).unwrap_or(Value::Null);
    let bean_id = bean_of(&shot);
    bags::add_debit_in(
        tx,
        st,
        &effect.plan.row_id,
        bean_id.as_deref(),
        effect.plan.dose_g,
    )
}

/// The receipt is this exact payload's, landed (not set aside), and when
/// `item` is given, by that very delivery.
fn landed_receipt(
    conn: &Connection,
    c: &RecipeCaptureCommit,
    item: Option<&RecipeCaptureJournalItem>,
) -> std::result::Result<Option<Receipt>, Fail> {
    let hash = fingerprint(c)?;
    Ok(read_receipt(conn)?.filter(|r| {
        r.checkpoint.stamp == c.checkpoint.stamp
            && r.fingerprint == hash
            && !r.set_aside
            && item.is_none_or(|item| r.rpc.as_ref().is_some_and(|rpc| rpc.matches(item)))
    }))
}

/// Whether the store's last receipt is `c`'s own, set aside.
fn set_aside_receipt(
    conn: &Connection,
    c: &RecipeCaptureCommit,
) -> std::result::Result<bool, Fail> {
    let hash = fingerprint(c)?;
    Ok(read_receipt(conn)?.is_some_and(|r| {
        r.set_aside && r.checkpoint.stamp == c.checkpoint.stamp && r.fingerprint == hash
    }))
}

fn library_effects(
    conn: &Connection,
    c: &RecipeCaptureCommit,
    item: Option<&RecipeCaptureJournalItem>,
    marker: Option<&RecipeCaptureEffectMarker>,
    bags: &[de1_domain::BrewDebitBag],
) -> std::result::Result<RecipeCaptureLibraryEffects, Fail> {
    use RecipeCaptureLibraryEffects::{AlreadyApplied, Apply, Blocked, NoChange};
    // A set-aside entry, delivered again after a kill: its plain debits
    // were the shell's to apply with the verdict, and it has no others.
    if item.is_none() && set_aside_receipt(conn, c)? {
        return Ok(NoChange);
    }
    let Some(landed) = landed_receipt(conn, c, item)? else {
        return Ok(Blocked {
            reason: "No exact committed capture receipt".into(),
        });
    };
    if landed.took {
        return Ok(NoChange);
    }
    let next = RecipeCaptureEffectMarker {
        stamp: c.checkpoint.stamp.clone(),
        fingerprint: fingerprint(c)?,
    };
    if marker == Some(&next) {
        return Ok(AlreadyApplied);
    }
    if (c.component_debit.is_some() || c.brew_debit.is_some() || c.aborted_ground.is_some())
        && marker != c.expected_library_effect.as_ref()
    {
        return Ok(Blocked {
            reason: "Local library effect marker changed".into(),
        });
    }
    Ok(match library_effect_updates(c, bags) {
        Ok(updates) if updates.is_empty() && c.aborted_ground.is_none() => NoChange,
        Ok(updates) => Apply {
            marker: next,
            updates,
        },
        Err(reason) => Blocked { reason },
    })
}

fn acknowledge_ground_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    c: &RecipeCaptureCommit,
    item: Option<&RecipeCaptureJournalItem>,
    marker: &RecipeCaptureEffectMarker,
) -> std::result::Result<(), Fail> {
    let hash = fingerprint(c)?;
    let receipt =
        landed_receipt(tx, c, item)?.ok_or_else(|| refused("No exact committed abort receipt"))?;
    let id = receipt
        .ground_id
        .ok_or_else(|| refused("No physical-abort effect in this receipt"))?;
    let mut proofs = read_ground(tx)?;
    let proof = proofs
        .get_mut(&id)
        .ok_or_else(|| refused("Missing aborted-ground proof"))?;
    if &proof.marker != marker
        || marker.stamp != c.checkpoint.stamp
        || marker.fingerprint != hash
        || c.aborted_ground
            .as_ref()
            .is_none_or(|g| g.plan.row_id != id)
    {
        return Err(refused("Mismatched aborted-ground marker"));
    }
    if !proof.acknowledged {
        proof.acknowledged = true;
        write_ground(tx, &proofs)?;
        st.next();
    }
    Ok(())
}

/// Where a numbered entry stands against the store's last number, before
/// any write: `None` when it is the next one.
fn entry_order(
    tx: &Transaction<'_>,
    c: &RecipeCaptureCommit,
) -> std::result::Result<Option<RecipeEntryWrite>, Fail> {
    let stamp = &c.checkpoint.stamp;
    if read_authority(tx)?.as_ref() != Some(&stamp.authority) {
        return Ok(Some(RecipeEntryWrite::Discarded));
    }
    let receipt = read_receipt(tx)?;
    let not_yet = || {
        Ok(Some(RecipeEntryWrite::NotYet {
            reason: "An earlier entry isn't written yet".into(),
        }))
    };
    match receipt.as_ref().map(|r| &r.checkpoint.stamp) {
        Some(old) if old.lineage == stamp.lineage => {
            if stamp.revision <= old.revision {
                return Ok(Some(RecipeEntryWrite::AlreadyWritten));
            }
            if old.revision.checked_add(1) != Some(stamp.revision) {
                return not_yet();
            }
        }
        None if stamp.revision > 1 => return not_yet(),
        _ => {}
    }
    if !ground_acknowledged(receipt.as_ref(), &read_ground(tx)?) {
        return Ok(Some(RecipeEntryWrite::NotYet {
            reason: "Previous physical abort awaits durable library acknowledgement".into(),
        }));
    }
    Ok(None)
}

/// Write an entry's new shots as plain rows, with what they take.
fn keep_plain_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    faults: &Faults,
    c: &RecipeCaptureCommit,
    takes: bool,
) -> std::result::Result<RecipeCapturePlain, Fail> {
    let mut plain = plain_parts(tx, c)?;
    let rows: Vec<RowIn> = plain
        .parts
        .iter()
        .filter_map(|p| p.row_json.clone().map(RowIn::new))
        .collect();
    if !rows.is_empty() {
        tx.execute_batch("SAVEPOINT entry_plain")?;
        let before = st.mark();
        if takes {
            st.bags.takes = entry_takes(c, &rows);
        }
        match upsert_in(tx, st, faults, &rows) {
            Ok(_) => tx.execute_batch("RELEASE entry_plain")?,
            Err(Fail::Store(StoreError::Refused(why))) => {
                tx.execute_batch("ROLLBACK TO entry_plain; RELEASE entry_plain")?;
                st.rewind(before);
                plain
                    .left_out
                    .push(format!("The set-aside shots couldn't be saved: {why}"));
                plain.parts.retain(|p| p.row_json.is_none());
                plain.shot_lost = true;
            }
            Err(other) => return Err(other),
        }
    }
    if takes {
        take_plain(tx, st, c, &mut plain)?;
    }
    Ok(plain)
}

/// An entry of a history that is gone. Where a recovery replaced a lost one
/// ([`mark_recovered`]) its new shots are kept as plain rows, each charged
/// once; the run and the checkpoint are not (#1343). Its number means nothing
/// here, so no receipt says it came: sent again, its shots are there already.
fn keep_lost_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    faults: &Faults,
    c: &RecipeCaptureCommit,
) -> std::result::Result<RecipeEntryWrite, Fail> {
    let recovered = tx
        .query_row("SELECT 1 FROM meta WHERE key = ?1", [RECOVERED_KEY], |_| {
            Ok(())
        })
        .optional()?
        .is_some();
    if !recovered {
        return Ok(RecipeEntryWrite::Discarded);
    }
    let plain = keep_plain_in(tx, st, faults, c, true)?;
    if plain.parts.is_empty() && plain.left_out.is_empty() {
        return Ok(RecipeEntryWrite::Discarded);
    }
    Ok(RecipeEntryWrite::SetAside {
        reason: "The history it belonged to was lost".into(),
        plain,
    })
}

/// Use up a refused entry's number and keep its new shots as plain rows, in
/// the same transaction. The checkpoint stays what the store last had: the
/// refused change never happened here.
fn set_aside_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    faults: &Faults,
    c: &RecipeCaptureCommit,
    reason: String,
    takes: bool,
) -> std::result::Result<RecipeEntryWrite, Fail> {
    let plain = keep_plain_in(tx, st, faults, c, takes)?;
    let previous = read_receipt(tx)?;
    // Only the next number is used up: an entry from another lineage can't
    // be numbered here, so it keeps its shots and leaves the chain alone.
    let next = previous.as_ref().map_or(Some(1), |r| {
        (r.checkpoint.stamp.lineage == c.checkpoint.stamp.lineage)
            .then(|| r.checkpoint.stamp.revision.saturating_add(1))
    });
    if next != Some(c.checkpoint.stamp.revision) {
        return Ok(RecipeEntryWrite::SetAside { reason, plain });
    }
    let checkpoint = CaptureCheckpoint {
        stamp: c.checkpoint.stamp.clone(),
        open_run: previous
            .as_ref()
            .and_then(|r| r.checkpoint.open_run.clone()),
        session_json: previous.map_or_else(|| "{}".to_owned(), |r| r.checkpoint.session_json),
    };
    let receipt = serde_json::to_string(&Receipt {
        checkpoint,
        fingerprint: fingerprint(c)?,
        rpc: None,
        ground_id: None,
        set_aside: true,
        took: takes,
    })
    .map_err(|_| refused("Invalid capture receipt"))?;
    tx.execute("INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", (CHECKPOINT_KEY, receipt))?;
    st.next();
    Ok(RecipeEntryWrite::SetAside { reason, plain })
}

/// The set-aside's parts have taken their coffee: no debit is left for the
/// shell, and each row is as it was stored.
fn take_plain(
    tx: &Transaction<'_>,
    st: &mut TxState,
    c: &RecipeCaptureCommit,
    plain: &mut RecipeCapturePlain,
) -> std::result::Result<(), Fail> {
    for part in &mut plain.parts {
        part.debit = None;
        let Some(raw) = &part.row_json else { continue };
        let row: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        let stored: Option<String> = tx
            .prepare_cached("SELECT row_json FROM shot WHERE id = ?1")?
            .query_row([crate::derive::row_id(&row)], |r| r.get(0))
            .optional()?;
        part.row_json = stored.or(part.row_json.take());
    }
    let Some(effect) = &c.aborted_ground else {
        return Ok(());
    };
    let shot: Value = serde_json::from_str(&effect.shot_json).unwrap_or(Value::Null);
    if effect
        .plan
        .bag
        .as_ref()
        .is_none_or(|b| bean_of(&shot).as_deref() == Some(b.bean_id.as_str()))
    {
        take_ground(tx, st, effect)?;
    }
    Ok(())
}

/// What to keep of a refused capture (#1197): each new shot without its
/// recipe. A row already in history is left as it is, a run's own summary
/// says nothing without its run, and a row that can't be read is skipped.
fn plain_parts(
    conn: &Connection,
    c: &RecipeCaptureCommit,
) -> std::result::Result<RecipeCapturePlain, Fail> {
    let mut plain = RecipeCapturePlain::default();
    if let Some(ground) = &c.aborted_ground {
        let debit = RecipePlainDebit::new(ground.plan.bag.as_ref(), &ground.plan.debit);
        let own = serde_json::from_str(&ground.shot_json).unwrap_or(Value::Null);
        if let Some(debit) = own_debit(debit, &own, &mut plain.left_out) {
            plain.parts.push(RecipePlainPart {
                row_json: None,
                debit: Some(debit),
            });
        }
        return Ok(plain);
    }
    let mut brews = Vec::new();
    for row in &c.rows {
        let value = serde_json::from_str::<Value>(&row.row_json).ok();
        let id = value.as_ref().and_then(crate::derive::row_id);
        let known = conn
            .query_row("SELECT 1 FROM shot WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_some();
        if known {
            continue;
        }
        // What neither app could save would only block the others.
        let readable = de1_domain::StoredShot::from_json(&row.row_json).is_ok();
        let (Some(id), Some(mut row), true) = (id.map(str::to_owned), value, readable) else {
            plain
                .left_out
                .push("A captured shot can't be read; it stays set aside".into());
            plain.shot_lost = true;
            continue;
        };
        if row.get("runOnly").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let component = c.component_debit.as_ref().filter(|d| d.row_id == id);
        let brew = c.brew_debit.as_ref().filter(|d| d.row_id == id);
        let planned = component
            .and_then(|d| RecipePlainDebit::new(d.bag.as_ref(), &d.debit))
            .or_else(|| brew.and_then(|d| RecipePlainDebit::new(d.bag.as_ref(), &d.debit)));
        let had = planned.is_some();
        let debit = own_debit(planned, &row, &mut plain.left_out);
        let hand = row.get("brewMethod").is_some_and(|m| !m.is_null());
        let has_bag = row.pointer("/bean/beanId").is_some_and(Value::is_string);
        if let Some(obj) = row.as_object_mut() {
            obj.remove("run");
            obj.remove("recipeName");
            // Nothing taken from its bag, so nothing to give back.
            if had && debit.is_none() && has_bag {
                obj.insert("bagDebit".into(), 0.into());
            }
        }
        let part = RecipePlainPart {
            row_json: Some(row.to_string()),
            debit,
        };
        if hand {
            brews.push(part);
        } else {
            plain.parts.push(part);
        }
    }
    plain.parts.append(&mut brews);
    Ok(plain)
}

/// The next numbered entry, written or set aside.
fn write_entry_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    faults: &Faults,
    c: &RecipeCaptureCommit,
    takes: bool,
) -> std::result::Result<RecipeEntryWrite, Fail> {
    tx.execute_batch("SAVEPOINT entry_body")?;
    let before = st.mark();
    match capture_in(tx, st, faults, c, None, takes) {
        Ok(_) => {
            tx.execute_batch("RELEASE entry_body")?;
            Ok(RecipeEntryWrite::Written)
        }
        Err(Fail::Store(StoreError::Refused(reason))) => {
            tx.execute_batch("ROLLBACK TO entry_body; RELEASE entry_body")?;
            st.rewind(before);
            set_aside_in(tx, st, faults, c, reason, takes)
        }
        Err(other) => Err(other),
    }
}

impl Store {
    /// The actual shell capture API is unavailable until both reader and
    /// writer compatibility floors protect the active portable group.
    ///
    /// # Errors
    /// Not a compatible writable authority.
    pub fn require_recipe_capture_compatibility(&self) -> Result<()> {
        if self.info.role != super::Role::Authority
            || !self.writable
            || self.info.schema_v < 3
            || self.info.min_reader_v < 3
            || self.info.min_writer_v < 3
        {
            return Err(StoreError::Refused(
                "Recipe capture requires schema 3 local history authority".into(),
            ));
        }
        self.usable()
    }

    /// Deliver the exact journal envelope through the ordinary ordered RPC.
    /// Do not rewrite its identity or infer acknowledgement from this result.
    ///
    /// # Errors
    /// Invalid identity, incompatible authority or store write failure.
    pub fn apply_recipe_capture_journal(
        &mut self,
        item: &RecipeCaptureJournalItem,
    ) -> Result<super::Applied> {
        self.require_recipe_capture_compatibility()?;
        if !item.valid_identity() {
            return Err(StoreError::Refused(
                "Invalid recipe capture delivery identity".into(),
            ));
        }
        self.apply(
            &item.tab,
            item.seq,
            item.at_ms,
            &super::Write::RecipeCapture(Box::new(item.capture.clone())),
        )
    }

    /// Give back the sequence a refusal of `item` consumed, so recovery can
    /// send the same envelope once more (#1187). [`Store::apply`] consumes a
    /// refused write's sequence so its tab's later writes don't wait on it;
    /// a capture is its own tab's only write, so the refused one could never
    /// be sent again, even by a version that takes it.
    ///
    /// Only a capture proven never to have landed: landing moves the receipt
    /// in the same transaction, and the receipt is still exactly the item's
    /// predecessor. The consumed sequence must be this very delivery's. It is
    /// no receipt: [`Self::recipe_capture_delivery`] judges the item as before.
    ///
    /// # Errors
    /// Invalid identity, incompatible authority or store failure.
    pub fn give_back_refused_recipe_capture(
        &mut self,
        item: &RecipeCaptureJournalItem,
    ) -> Result<bool> {
        self.require_recipe_capture_compatibility()?;
        if !item.valid_identity() {
            return Ok(false);
        }
        self.write("apply.commit", "apply.committed", |tx, _, _| {
            let c = &item.capture;
            if read_authority(tx)?.as_ref() != Some(&c.checkpoint.stamp.authority) {
                return Ok(false);
            }
            match validate_stamp(c, read_receipt(tx)?.as_ref()) {
                Ok(()) => {}
                Err(Fail::Store(StoreError::Refused(_))) => return Ok(false),
                Err(other) => return Err(other),
            }
            let seq = i64::try_from(item.seq).map_err(|_| refused("seq out of range"))?;
            let n = tx.execute(
                "UPDATE rpc_applied SET seq = seq - 1 WHERE tab = ?1 AND seq = ?2 AND at_ms = ?3",
                (&item.tab, seq, item.at_ms),
            )?;
            Ok(n == 1)
        })
        .map(|(given_back, _)| given_back)
    }

    /// What to keep of a capture this store refuses (#1187): each new shot
    /// without its recipe, so a refusal never costs a shot. A row already in
    /// history is left as it is, a run's own summary says nothing without its
    /// run, and a row that can't be read is skipped: the capture set aside
    /// still has it.
    ///
    /// # Errors
    /// The capture landed, or a store failure.
    pub fn plain_recipe_capture(
        &mut self,
        item: &RecipeCaptureJournalItem,
    ) -> Result<RecipeCapturePlain> {
        self.require_recipe_capture_compatibility()?;
        let c = &item.capture;
        self.read(|conn, _, _| {
            if read_receipt(conn)?.is_some_and(|r| r.checkpoint.stamp == c.checkpoint.stamp) {
                return Err(refused("Capture already landed"));
            }
            plain_parts(conn, c)
        })
    }

    /// Write a numbered recipe entry (X66), or give the store's verdict on
    /// it, in one transaction. Entries carry their own number, given by the
    /// core when it queued them, and land strictly in order: a number
    /// already used is a no-op, one past the next waits. A refusal sets the
    /// entry aside for good and uses its number up, its new shots kept as
    /// plain rows; an entry from a history that is gone is discarded with
    /// nothing kept, so an erase never brings a shot back.
    ///
    /// The caller writes one entry at a time, the head of its inbox, and
    /// settles its library effects ([`Store::recipe_entry_library_effects`],
    /// then [`Store::acknowledge_entry_ground`] for spent grounds, after a
    /// kill too) before the next: only the latest receipt proves an entry's
    /// debit.
    ///
    /// # Errors
    /// Not a compatible authority, or a store failure: send it again.
    pub fn write_recipe_entry(&mut self, c: &RecipeCaptureCommit) -> Result<RecipeEntryWrite> {
        self.require_recipe_capture_compatibility()?;
        self.write("apply.commit", "apply.committed", |tx, st, faults| {
            if let Some(done) = entry_order(tx, c)? {
                return Ok(done);
            }
            write_entry_in(tx, st, faults, c, false)
        })
        .map(|(out, _)| out)
    }

    /// [`Self::write_recipe_entry`] where this file holds the bags (X70):
    /// what the entry takes comes off its bags in the same transaction, a
    /// set-aside's plain shots and an aborted pull included, and an abort's
    /// proof waits for nothing. The caller has no library effects to settle
    /// and nothing to acknowledge.
    ///
    /// Before [`Store::reconcile_bags`] the answer is
    /// [`RecipeEntryWrite::NotYet`]. After a lost answer the entry is
    /// [`RecipeEntryWrite::AlreadyWritten`], and [`Store::bags`] has the
    /// weights.
    ///
    /// In a file a recovery made, an entry of the lost history keeps its shots
    /// as a set-aside does (#1343).
    ///
    /// # Errors
    /// As [`Self::write_recipe_entry`].
    pub fn take_recipe_entry(&mut self, c: &RecipeCaptureCommit) -> Result<RecipeEntryTaken> {
        self.require_recipe_capture_compatibility()?;
        let done = |write, ground| RecipeEntryTaken::Done {
            write,
            ground,
            bags: bags::BagMoves::default(),
        };
        let out = self.write("apply.commit", "apply.committed", |tx, st, faults| {
            st.bags.ready()?;
            let write = match entry_order(tx, c)? {
                Some(RecipeEntryWrite::Discarded) => keep_lost_in(tx, st, faults, c)?,
                Some(write) => write,
                None => {
                    if let Some(bags) = plan_again(tx, c)? {
                        return Ok(RecipeEntryTaken::PlanAgain { bags });
                    }
                    write_entry_in(tx, st, faults, c, true)?
                }
            };
            let ground = landed_receipt(tx, c, None)?
                .filter(|r| r.ground_id.is_some())
                .map(|r| RecipeCaptureEffectMarker {
                    stamp: r.checkpoint.stamp,
                    fingerprint: r.fingerprint,
                });
            Ok(done(write, ground))
        });
        match out {
            Err(StoreError::BagsNotReady) => Ok(done(
                RecipeEntryWrite::NotYet {
                    reason: StoreError::BagsNotReady.to_string(),
                },
                None,
            )),
            Err(e) => Err(e),
            Ok((RecipeEntryTaken::Done { write, ground, .. }, st)) => Ok(RecipeEntryTaken::Done {
                write,
                ground,
                bags: st.bags.moves(),
            }),
            Ok((again, _)) => Ok(again),
        }
    }

    /// [`Self::recipe_capture_library_effects`] for a numbered entry (X66):
    /// its exact payload landed, whatever delivery carried it. An entry set
    /// aside proves nothing: its plain shots carry their own debits.
    ///
    /// # Errors
    /// Store/read failure or unreadable receipt metadata.
    pub fn recipe_entry_library_effects(
        &mut self,
        c: &RecipeCaptureCommit,
        marker: Option<&RecipeCaptureEffectMarker>,
        bags: &[de1_domain::BrewDebitBag],
    ) -> Result<RecipeCaptureLibraryEffects> {
        if self.info.role != super::Role::Authority {
            return Ok(RecipeCaptureLibraryEffects::Blocked {
                reason: "Recipe effects require the local history authority".into(),
            });
        }
        self.read(|conn, _, _| library_effects(conn, c, None, marker, bags))
    }

    /// [`Self::acknowledge_aborted_ground`] for a numbered entry (X66).
    ///
    /// # Errors
    /// Mismatched receipt, marker or local proof; store write failure.
    pub fn acknowledge_entry_ground(
        &mut self,
        c: &RecipeCaptureCommit,
        marker: &RecipeCaptureEffectMarker,
    ) -> Result<()> {
        if self.info.role != super::Role::Authority {
            return Err(StoreError::Refused(
                "Invalid local abort acknowledgement".into(),
            ));
        }
        self.write(
            "recipe_ground.commit",
            "recipe_ground.committed",
            |tx, st, _| acknowledge_ground_in(tx, st, c, None, marker),
        )
        .map(|((), _)| ())
    }

    /// Obtain the authority epoch before constructing a pending commit.
    /// Lazily initialized, and renewed when the authority is rebuilt. An
    /// erased/recreated file has no epoch, even if its generation is reused.
    /// Never call to rebind an already prepared journal payload.
    ///
    /// # Errors
    /// Not an authority, unreadable metadata, or any store write error.
    pub fn prepare_recipe_capture_authority(&mut self) -> Result<CaptureAuthority> {
        self.write("recipe_authority.commit", "recipe_authority.committed", |tx, st, _| {
            let role: String = tx.query_row("SELECT value FROM meta WHERE key = 'role'", [], |r| r.get(0))?;
            if role != "authority" { return Err(refused("Recipe capture requires the history authority")); }
            if let Some(authority) = read_authority(tx)? { return Ok(authority); }
            let authority = CaptureAuthority { generation: generation(tx)?, epoch: uuid::Uuid::now_v7().to_string() };
            let raw = serde_json::to_string(&authority).map_err(|_| refused("Invalid authority epoch"))?;
            tx.execute("INSERT INTO meta (key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", (AUTHORITY_KEY, raw))?;
            tx.execute("DELETE FROM meta WHERE key IN (?1,?2,?3)", (CHECKPOINT_KEY, GROUND_KEY, CARRIED_KEY))?;
            st.next();
            Ok(authority)
        }).map(|(authority, _)| authority)
    }

    /// Reconcile the one persisted local capture before resending it,
    /// applying any library effects or retiring its journal entry. An RPC
    /// sequence consumed by a refusal is never mistaken for a receipt.
    /// The authority caller serializes captures through effect acknowledgement
    /// and keeps the journal's tab sequence from being pruned until resolved.
    /// A missing/gapped sequence or changed authority/predecessor blocks;
    /// the caller keeps the payload, never falls back to a row-only insert.
    ///
    /// # Errors
    /// Store/read failure or unreadable receipt metadata.
    pub fn recipe_capture_delivery(
        &mut self,
        item: &RecipeCaptureJournalItem,
    ) -> Result<RecipeCaptureDelivery> {
        use RecipeCaptureDelivery::{Blocked, Committed, Ready, Refused};
        let blocked = |reason: &str| Blocked {
            reason: reason.into(),
        };
        if self.info.role != super::Role::Authority || !item.valid_identity() {
            return Ok(blocked("Invalid local capture delivery"));
        }
        self.read(|conn, _, _| {
            let c = &item.capture;
            if read_authority(conn)?.as_ref() != Some(&c.checkpoint.stamp.authority) {
                return Ok(blocked("Capture authority changed"));
            }
            let receipt = read_receipt(conn)?;
            if let Some(r) = &receipt
                && r.checkpoint.stamp == c.checkpoint.stamp
            {
                return Ok(if r.fingerprint != fingerprint(c)? {
                    blocked("Conflicting capture replay")
                } else if !r.rpc.as_ref().is_some_and(|rpc| rpc.matches(item)) {
                    blocked("Capture receipt has a different or missing original RPC identity")
                } else {
                    Committed
                });
            }
            if !ground_acknowledged(receipt.as_ref(), &read_ground(conn)?) {
                return Ok(blocked(
                    "Previous physical abort awaits durable library acknowledgement",
                ));
            }
            if let Err(err) = validate_stamp(c, receipt.as_ref()) {
                return match err {
                    Fail::Store(StoreError::Refused(reason)) => Ok(Refused { reason }),
                    other => Err(other),
                };
            }
            let last: i64 = conn
                .query_row(
                    "SELECT seq FROM rpc_applied WHERE tab = ?1",
                    [&item.tab],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let last = u64::try_from(last).map_err(|_| refused("Invalid capture RPC sequence"))?;
            if last >= item.seq {
                return Ok(blocked(
                    "Capture RPC sequence consumed without exact receipt",
                ));
            }
            if last.checked_add(1) != Some(item.seq) {
                return Ok(blocked("Capture RPC sequence gap"));
            }
            Ok(Ready)
        })
    }

    /// Derive the local bean-library CAS only after the exact immutable
    /// capture receipt landed. A marker saved atomically with bag changes
    /// makes an uncertain library-save acknowledgement idempotent. Call
    /// under the local library write gate; never apply a Ready/Blocked item,
    /// and never release the gate before durable library acknowledgement.
    ///
    /// # Errors
    /// Store/read failure or unreadable receipt metadata.
    pub fn recipe_capture_library_effects(
        &mut self,
        item: &RecipeCaptureJournalItem,
        marker: Option<&RecipeCaptureEffectMarker>,
        bags: &[de1_domain::BrewDebitBag],
    ) -> Result<RecipeCaptureLibraryEffects> {
        use RecipeCaptureLibraryEffects::Blocked;
        let blocked = |reason: &str| Blocked {
            reason: reason.into(),
        };
        if self.info.role != super::Role::Authority || !item.valid_identity() {
            return Ok(blocked(
                "Recipe effects require the exact local capture delivery",
            ));
        }
        self.read(|conn, _, _| library_effects(conn, &item.capture, Some(item), marker, bags))
    }

    /// Acknowledge an actual abort only after the shell atomically saved
    /// the exact library marker and any bag updates, even for zero debit.
    /// Keep its immutable journal until this write succeeds. An uncertain
    /// postcommit result retries the same original envelope safely.
    ///
    /// # Errors
    /// Mismatched receipt, marker or local proof; store write failure.
    pub fn acknowledge_aborted_ground(
        &mut self,
        item: &RecipeCaptureJournalItem,
        marker: &RecipeCaptureEffectMarker,
    ) -> Result<()> {
        if self.info.role != super::Role::Authority || !item.valid_identity() {
            return Err(StoreError::Refused(
                "Invalid local abort acknowledgement".into(),
            ));
        }
        self.write(
            "recipe_ground.commit",
            "recipe_ground.committed",
            |tx, st, _| acknowledge_ground_in(tx, st, &item.capture, Some(item), marker),
        )
        .map(|((), _)| ())
    }

    /// Confirm the *exact* latest committed payload before retiring a
    /// pending journal item or advancing session prefs. RPC AlreadyApplied
    /// also covers rejected writes whose seq was consumed, so is not proof.
    /// Commit delivery must be serialized through this acknowledgement.
    ///
    /// # Errors
    /// A store or unreadable receipt error.
    pub fn recipe_capture_committed(&mut self, c: &RecipeCaptureCommit) -> Result<bool> {
        self.read(|conn, _, _| {
            let fingerprint = fingerprint(c)?;
            Ok(read_receipt(conn)?.is_some_and(|r| {
                r.checkpoint.stamp == c.checkpoint.stamp
                    && r.fingerprint == fingerprint
                    && !r.set_aside
            }))
        })
    }

    /// Read canonical raw group evidence and its exact durable stamp in one
    /// transaction. The caller must hold its exclusive local input/history
    /// gate until the resulting capture is delivered.
    ///
    /// # Errors
    /// Incompatible authority or unreadable receipt/group.
    pub fn recipe_capture_group_evidence(&mut self) -> Result<Option<RecipeCaptureGroupEvidence>> {
        self.require_recipe_capture_compatibility()?;
        self.read(|conn, _, _| {
            let Some(receipt) = read_receipt(conn)? else {
                return Ok(None);
            };
            let Some(open) = receipt.checkpoint.open_run else {
                return Ok(None);
            };
            if read_authority(conn)?.as_ref() != Some(&receipt.checkpoint.stamp.authority) {
                return Err(refused("Capture authority changed"));
            }
            Ok(Some(RecipeCaptureGroupEvidence {
                stamp: receipt.checkpoint.stamp,
                has_linked_rows: group_has_rows(conn, &open.run_id)?,
                run_id: open.run_id,
            }))
        })
    }

    /// Latest local capture checkpoint. Recovery must match the device's
    /// own lineage/revision after the pending journal drains. Not a run
    /// import API; imported portable history cannot set this key.
    ///
    /// # Errors
    /// A store or unreadable checkpoint error.
    pub fn recipe_capture_checkpoint(&mut self) -> Result<Option<CaptureCheckpoint>> {
        if self.info.role != super::Role::Authority {
            return Ok(None);
        }
        self.read(|conn, _, _| {
            let checkpoint = read_receipt(conn)?.map(|r| r.checkpoint);
            if let Some(open) = checkpoint.as_ref().and_then(|c| c.open_run.as_ref()) {
                for owner in &open.shots {
                    check_owner(conn, &BTreeMap::new(), &owner.id, &owner.link)?;
                }
            }
            Ok(checkpoint)
        })
    }
}
