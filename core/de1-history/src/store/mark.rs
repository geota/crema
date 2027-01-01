//! The shot to match ([`de1_domain::shot_behind`]): which shot has the mark,
//! and which shots can be behind the graph.
//!
//! The marks are a set of shot ids in `meta`. They are never in a row: the
//! apps write whole rows from copies that may be older than a mark. Of a
//! coffee and profile's ids, the newest shot that is listed, pinned and can be
//! drawn is the one to match ([`winners`]). That is worked out at each read,
//! so two that meet (coffees renamed into one, a restore half way) cost no
//! choice; only what a person does to the shot to match clears the others, and
//! then no older mark comes back.
//!
//! A shot is marked and pinned in one transaction, and while its id is in the
//! set no row written over it takes its pin off ([`guard_row`]):
//! [`Store::unpin`] does. So cleanup, which spares pins, spares it. A build
//! from before marks can still unpin or delete it. Then the id doesn't count,
//! and goes when the shot is pinned or written again.
//!
//! The coffee is the effective one, as in every list: the live bag's when the
//! bag is in the library, else the row's own.

use std::collections::{BTreeMap, BTreeSet};

use de1_domain::{BehindShot, BehindShots, ShotPair, behind_curve, usable_profile_id};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::Value;

use super::error::{Fail, Result, StoreError};
use super::faults::Faults;
use super::write::{Outcome, Written, visible};
use super::{Store, TxState};
use crate::change::ChangeKinds;
use crate::derive::{Derived, coffee_key, derive_row, row_id};
use crate::sql::coffee;

const MARKS: &str = "match_marks";

/// The marked ids, the ones that don't count too.
type Ids = BTreeSet<String>;

/// The effective coffee, `None` for no bag, and the profile's id.
type Pair = (Option<String>, String);

/// A listed, pinned shot of the set.
struct Shot {
    completed_at: i64,
    id: String,
    pair: Pair,
}

pub(super) fn ids(conn: &Connection) -> rusqlite::Result<Ids> {
    Ok(conn
        .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
        .query_row([MARKS], |r| r.get::<_, String>(0))
        .optional()?
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default())
}

/// Writes the set if it changed. That is a write of its own: the sequence
/// moves, and the notice says so.
fn save(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
    was: &Ids,
    set: &Ids,
) -> std::result::Result<(), Fail> {
    if was == set {
        return Ok(());
    }
    let raw = serde_json::to_string(set).map_err(|e| StoreError::Refused(e.to_string()))?;
    tx.prepare_cached(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )?
    .execute((MARKS, raw))?;
    st.next();
    out.kinds.marks = true;
    Ok(())
}

/// The listed shot `id`, and whether it is pinned.
fn listed(conn: &Connection, id: &str) -> rusqlite::Result<Option<(Shot, bool)>> {
    let sql = format!(
        "SELECT s.completed_at, {}, json_extract(s.row_json, '$.profileId'), s.pinned \
         FROM shot s LEFT JOIN live_bean lb ON lb.bean_id = s.bean_id \
         WHERE s.id = ?1 AND s.deleted_at IS NULL AND s.hold_delete = 0",
        coffee("s", "lb")
    );
    conn.prepare_cached(&sql)?
        .query_row([id], |r| {
            let profile = match r.get::<_, rusqlite::types::Value>(2)? {
                rusqlite::types::Value::Text(t) => t.trim().to_owned(),
                _ => String::new(),
            };
            let shot = Shot {
                completed_at: r.get(0)?,
                id: id.to_owned(),
                pair: (r.get(1)?, profile),
            };
            Ok((shot, r.get(3)?))
        })
        .optional()
}

/// Whether the shot `id` can be drawn.
fn usable(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT s.row_json, h.profile_json FROM shot s \
         LEFT JOIN shot_heavy h ON h.rid = s.rid WHERE s.id = ?1",
    )?
    .query_row([id], |r| {
        let (raw, heavy): (String, Option<String>) = (r.get(0)?, r.get(1)?);
        Ok(usable_profile_id(&raw, heavy.as_deref()).is_some())
    })
}

/// The newest of `shots` that can be drawn.
fn newest(conn: &Connection, mut shots: Vec<Shot>) -> rusqlite::Result<Option<String>> {
    shots.sort_by(|a, b| (b.completed_at, &b.id).cmp(&(a.completed_at, &a.id)));
    for shot in shots {
        if usable(conn, &shot.id)? {
            return Ok(Some(shot.id));
        }
    }
    Ok(None)
}

/// The shot to match of `pair`.
fn winner(conn: &Connection, set: &Ids, pair: &Pair) -> rusqlite::Result<Option<String>> {
    let mut shots = Vec::new();
    for id in set {
        if let Some((shot, true)) = listed(conn, id)?
            && shot.pair == *pair
        {
            shots.push(shot);
        }
    }
    newest(conn, shots)
}

/// The newest drawable shot of each pair in `set`; of pinned shots only,
/// unless `any`.
fn winners(conn: &Connection, set: &Ids, any: bool) -> rusqlite::Result<BTreeMap<Pair, String>> {
    let mut by_pair: BTreeMap<Pair, Vec<Shot>> = BTreeMap::new();
    for id in set {
        if let Some((shot, pinned)) = listed(conn, id)?
            && (pinned || any)
        {
            by_pair.entry(shot.pair.clone()).or_default().push(shot);
        }
    }
    let mut out = BTreeMap::new();
    for (pair, shots) in by_pair {
        if let Some(id) = newest(conn, shots)? {
            out.insert(pair, id);
        }
    }
    Ok(out)
}

/// [`Store::match_marks`]'s answer.
pub(super) fn matches(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    Ok(winners(conn, &ids(conn)?, false)?.into_values().collect())
}

/// Takes every id of `pair` out of `set`, and every one that doesn't count.
fn clear_pair(conn: &Connection, set: &mut Ids, pair: &Pair) -> rusqlite::Result<()> {
    for id in set.clone() {
        if !matches!(listed(conn, &id)?, Some((shot, true)) if shot.pair != *pair) {
            set.remove(&id);
        }
    }
    Ok(())
}

/// A person took the mark, the pin or the shot `id` away. The pair's other
/// ids go with its shot to match, so no older one takes its place. Any other
/// shot loses only its own.
fn clear_of(conn: &Connection, set: &mut Ids, id: &str) -> rusqlite::Result<()> {
    if !set.contains(id) {
        return Ok(());
    }
    if let Some((shot, true)) = listed(conn, id)?
        && winner(conn, set, &shot.pair)?.as_deref() == Some(id)
    {
        clear_pair(conn, set, &shot.pair)?;
    }
    set.remove(id);
    Ok(())
}

/// Sets the pin of the stored row `id`, and nothing else of it.
fn put_pin(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
    id: &str,
    pin: bool,
) -> std::result::Result<(), Fail> {
    let raw: String = tx
        .prepare_cached("SELECT row_json FROM shot WHERE id = ?1")?
        .query_row([id], |r| r.get(0))?;
    let mut row: Value =
        serde_json::from_str(&raw).map_err(|e| StoreError::Refused(e.to_string()))?;
    if (row.get("pinned").and_then(Value::as_bool) == Some(true)) == pin {
        return Ok(());
    }
    set_pin(&mut row, pin);
    let next = row.to_string();
    let seq =
        i64::try_from(st.next()).map_err(|_| StoreError::Refused("write_seq overflow".into()))?;
    tx.prepare_cached(
        "UPDATE shot SET row_json = ?1, pinned = ?2, changed_seq = ?3 WHERE id = ?4",
    )?
    .execute((&next, pin, seq, id))?;
    out.kinds = out.kinds.union(ChangeKinds::between(
        visible(derive_row(&raw).ok(), false).as_ref(),
        visible(derive_row(&next).ok(), false).as_ref(),
        true,
    ));
    // An id already in the set counts again, or no longer: an older build took
    // its pin and left the id.
    out.kinds.marks |= ids(tx)?.contains(id);
    out.upserted.push(id.to_owned());
    Ok(())
}

fn set_pin(row: &mut Value, pin: bool) {
    if let Some(o) = row.as_object_mut() {
        if pin {
            o.insert("pinned".to_owned(), Value::Bool(true));
        } else {
            o.remove("pinned");
        }
    }
}

/// Before `row` is written over `stored` (the row here now, unless it is
/// held): keeps the pin of a marked shot, and ends the mark of one this write
/// deletes, pins again or brings back. `true` when `row` changed.
pub(super) fn guard_row(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
    row: &mut Value,
    derived: &mut Derived,
    stored: Option<&str>,
) -> std::result::Result<bool, Fail> {
    if st.bags.index() {
        return Ok(false);
    }
    let was = ids(tx)?;
    let id = row_id(row).unwrap_or_default();
    if !was.contains(id) {
        return Ok(false);
    }
    out.kinds.marks = true;
    let here = stored
        .and_then(|raw| derive_row(raw).ok())
        .filter(Derived::is_live);
    let mut set = was.clone();
    match here {
        Some(here) if here.pinned => {
            if derived.is_live() {
                if derived.pinned {
                    return Ok(false);
                }
                set_pin(row, true);
                derived.pinned = true;
                return Ok(true);
            }
            clear_of(tx, &mut set, id)?;
        }
        Some(_) if !derived.pinned => return Ok(false),
        _ => drop(set.remove(id)),
    }
    save(tx, st, out, &was, &set)?;
    Ok(false)
}

/// Before the rows `gone` are deleted.
pub(super) fn guard_delete(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
    gone: &[String],
) -> std::result::Result<(), Fail> {
    if st.bags.index() {
        return Ok(());
    }
    let was = ids(tx)?;
    if was.is_empty() {
        return Ok(());
    }
    let mut set = was.clone();
    for id in gone {
        clear_of(tx, &mut set, id)?;
    }
    save(tx, st, out, &was, &set)
}

/// What a person does to a shot's mark.
#[derive(Debug, Clone, Copy)]
pub(super) enum Change {
    /// "Use this".
    Mark,
    /// "Use this" again: the pin stays.
    Clear,
    /// The pin goes, and the mark with it.
    Unpin,
}

fn refused(why: &str) -> Fail {
    StoreError::Refused(why.to_owned()).into()
}

/// The marks are the truth file's only.
fn truth_only(st: &TxState) -> std::result::Result<(), Fail> {
    if st.bags.index() {
        return Err(refused("the marks live in the truth file only"));
    }
    Ok(())
}

/// The body of [`Store::mark_to_match`] and [`Store::unpin`].
pub(super) fn mark_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    shot_id: &str,
    change: Change,
) -> std::result::Result<Outcome, Fail> {
    truth_only(st)?;
    let (shot, _) = listed(tx, shot_id)?.ok_or_else(|| refused("Shot not found"))?;
    let mut out = Outcome::default();
    let was = ids(tx)?;
    let mut set = was.clone();
    if matches!(change, Change::Mark) {
        if !usable(tx, shot_id)? {
            return Err(refused("This shot can\u{2019}t be the one to match"));
        }
        clear_pair(tx, &mut set, &shot.pair)?;
        set.insert(shot_id.to_owned());
    } else {
        clear_of(tx, &mut set, shot_id)?;
    }
    save(tx, st, &mut out, &was, &set)?;
    f.hit("mark.set")?;
    match change {
        Change::Mark => put_pin(tx, st, &mut out, shot_id, true)?,
        Change::Unpin => put_pin(tx, st, &mut out, shot_id, false)?,
        Change::Clear => {}
    }
    Ok(out)
}

/// The body of [`Store::restore_marks`].
pub(super) fn restore_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    backup: &[String],
    replace: bool,
) -> std::result::Result<Outcome, Fail> {
    truth_only(st)?;
    let mut out = Outcome::default();
    let was = ids(tx)?;
    let mut theirs = winners(tx, &backup.iter().cloned().collect(), true)?;
    let mut set = Ids::new();
    if !replace {
        let mine = winners(tx, &was, false)?;
        theirs.retain(|pair, _| !mine.contains_key(pair));
        set.clone_from(&was);
    }
    set.extend(theirs.values().cloned());
    save(tx, st, &mut out, &was, &set)?;
    f.hit("mark.set")?;
    for id in theirs.values() {
        put_pin(tx, st, &mut out, id, true)?;
    }
    Ok(out)
}

/// The effective coffee of a bag: the live one's when it is in the library,
/// else `own`.
fn effective_coffee(
    conn: &Connection,
    bean_id: Option<&str>,
    own: Option<String>,
) -> rusqlite::Result<Option<String>> {
    let Some(bean_id) = bean_id else {
        return Ok(own);
    };
    Ok(conn
        .prepare_cached("SELECT coffee_key FROM live_bean WHERE bean_id = ?1")?
        .query_row([bean_id], |r| r.get(0))
        .optional()?
        .unwrap_or(own))
}

/// The shot in a row, to draw behind the graph. Its samples are read here
/// when the row has them.
fn behind(raw: &str) -> Option<BehindShot> {
    #[derive(Deserialize)]
    struct Row {
        record: Record,
    }
    #[derive(Deserialize)]
    struct Record {
        samples: Vec<de1_domain::TimedSample>,
    }
    let d = derive_row(raw).ok()?;
    let id = serde_json::from_str::<Value>(raw).ok()?;
    let samples = serde_json::from_str::<Row>(raw).map(|r| r.record.samples);
    #[allow(clippy::cast_possible_truncation)] // grams
    let grams = d.sort_yield as f32;
    Some(BehindShot {
        id: row_id(&id)?.to_owned(),
        completed_at: d.completed_at,
        yield_g: (grams > 0.0).then_some(grams),
        duration_ms: u32::try_from(d.sort_time).unwrap_or(0),
        points: behind_curve(&samples.unwrap_or_default()),
    })
}

/// The newest listed shot of `pair` that can be drawn: the walk stops there.
fn last_of(conn: &Connection, pair: &Pair) -> rusqlite::Result<Option<BehindShot>> {
    let sql = format!(
        "SELECT s.row_json, h.profile_json FROM shot s \
         LEFT JOIN live_bean lb ON lb.bean_id = s.bean_id \
         LEFT JOIN shot_heavy h ON h.rid = s.rid \
         WHERE s.deleted_at IS NULL AND s.hold_delete = 0 \
         AND s.is_brew_log = 0 AND s.run_only = 0 AND {} IS ?1 \
         ORDER BY s.completed_at DESC, s.id DESC",
        coffee("s", "lb")
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query([&pair.0])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        let heavy: Option<String> = row.get(1)?;
        if usable_profile_id(&raw, heavy.as_deref()).as_deref() == Some(pair.1.as_str())
            && let Some(shot) = behind(&raw)
        {
            return Ok(Some(shot));
        }
    }
    Ok(None)
}

impl Store {
    /// "Use this" on a shot, and its way back. On: the shot becomes the one
    /// to match for its coffee and profile and is pinned, and the one that
    /// was keeps its pin. Off: the shot loses the mark and keeps its pin, and
    /// no other shot gets it. One transaction.
    ///
    /// # Errors
    /// [`StoreError::Refused`] for a shot that isn't listed, and for one that
    /// can't be drawn ([`de1_domain::can_match`]); nothing is written.
    pub fn mark_to_match(&mut self, shot_id: &str, on: bool) -> Result<Written> {
        self.write("mark.commit", "mark.committed", |tx, st, f| {
            let change = if on { Change::Mark } else { Change::Clear };
            mark_in(tx, st, f, shot_id, change)
        })
        .map(|(out, st)| out.written(&st))
    }

    /// Takes the pin off a shot, and the mark with it if it has one; no other
    /// shot gets the mark. A row written with no pin doesn't do this for a
    /// marked shot, as its writer may not know of the mark.
    ///
    /// # Errors
    /// [`StoreError::Refused`] for a shot that isn't listed.
    pub fn unpin(&mut self, shot_id: &str) -> Result<Written> {
        self.write("mark.commit", "mark.committed", |tx, st, f| {
            mark_in(tx, st, f, shot_id, Change::Unpin)
        })
        .map(|(out, st)| out.written(&st))
    }

    /// A restore's marks, once its rows and the live bags are in: `ids` are
    /// the backup's, less any whose row didn't land. Merge keeps this file's
    /// shot to match for a pair that has one; Replace takes the backup's only.
    /// Each shot taken is pinned on the row here. Run again, it gives the same.
    ///
    /// # Errors
    /// As any write.
    pub fn restore_marks(&mut self, ids: &[String], replace: bool) -> Result<Written> {
        self.write("mark.commit", "mark.committed", |tx, st, f| {
            restore_in(tx, st, f, ids, replace)
        })
        .map(|(out, st)| out.written(&st))
    }

    /// The shots to match, one for each coffee and profile that has one. Read
    /// them again after a change with [`ChangeKinds::marks`].
    ///
    /// # Errors
    /// As any read.
    pub fn match_marks(&mut self) -> Result<Vec<String>> {
        self.read(|conn, _, _| Ok(matches(conn)?))
    }

    /// The whole set, for a copy of this file made row by row
    /// ([`Store::copy_marks`]).
    ///
    /// # Errors
    /// As any read.
    pub fn marked_ids(&mut self) -> Result<Vec<String>> {
        self.read(|conn, _, _| Ok(ids(conn)?.into_iter().collect()))
    }

    /// Adds another file's [`Store::marked_ids`] as they are, its rows copied.
    ///
    /// # Errors
    /// As any write.
    pub fn copy_marks(&mut self, from: &[String]) -> Result<Written> {
        self.write("mark.commit", "mark.committed", |tx, st, _| {
            truth_only(st)?;
            let mut out = Outcome::default();
            let was = ids(tx)?;
            let mut set = was.clone();
            set.extend(from.iter().cloned());
            save(tx, st, &mut out, &was, &set)?;
            Ok(out)
        })
        .map(|(out, st)| out.written(&st))
    }

    /// The shots that can be behind the graph for a shot of `pair`: the one
    /// to match, and the last one. Read them before a shot, and again after a
    /// shot is saved, marked or deleted, and after a bag or a restore changed.
    ///
    /// # Errors
    /// As any read.
    pub fn shots_behind(&mut self, pair: &ShotPair) -> Result<BehindShots> {
        let own = coffee_key(pair.bean_name.as_deref(), pair.roaster_name.as_deref());
        self.read(|conn, _, _| {
            let pair = (
                effective_coffee(conn, pair.bean_id.as_deref(), own.clone())?,
                pair.profile_id.trim().to_owned(),
            );
            if pair.1.is_empty() {
                return Ok(BehindShots::default());
            }
            let marked = match winner(conn, &ids(conn)?, &pair)? {
                Some(id) => {
                    let raw: String = conn
                        .prepare_cached("SELECT row_json FROM shot WHERE id = ?1")?
                        .query_row([id], |r| r.get(0))?;
                    behind(&raw)
                }
                None => None,
            };
            Ok(BehindShots {
                marked,
                last: last_of(conn, &pair)?,
            })
        })
    }
}
