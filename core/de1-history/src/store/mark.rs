//! The shot to match ([`de1_domain::shot_behind`]): which shot has the mark,
//! and which shots can be behind the graph.
//!
//! The mark is `matchMark` in the row. One shot of a coffee and profile has
//! it, and only while it is listed and pinned. The store keeps both rules in
//! every write, because the apps write whole rows from copies that may be
//! older than a mark:
//!
//! - A row that is here keeps the mark the file has for it. Only
//!   [`Store::mark_to_match`] and a Replace change it; unpinning or deleting
//!   the shot drops it, and no older mark comes back.
//! - A row that is new here (a Merge's, a copied file's, an undone delete)
//!   brings its mark only when its coffee and profile have none.
//! - A Replace takes the backup's marks over the file's.
//! - Two marks that end up on one pair (two in a backup, two coffees renamed
//!   into one) leave the newest shot's.
//!
//! The coffee is the effective one, as in every list: the live bag's when the
//! bag is in the library, else the row's own.

use std::collections::BTreeMap;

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

const MARK: &str = "matchMark";

/// The restore a batch belongs to, for its marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRun {
    /// What [`Store::restore_begin`] gave.
    pub begin_seq: u64,
    /// Replace: the backup's marks win. Merge: this file's do.
    pub replace: bool,
}

/// The effective coffee, `None` for no bag, and the profile's id.
type Pair = (Option<String>, String);

/// A listed shot that has the mark.
struct Marked {
    id: String,
    completed_at: i64,
    created_seq: u64,
    changed_seq: u64,
    pair: Pair,
}

fn is_marked(row: &Value) -> bool {
    row.get(MARK).and_then(Value::as_bool) == Some(true)
}

fn set_mark(row: &mut Value, on: bool) {
    if let Some(o) = row.as_object_mut() {
        if on {
            o.insert(MARK.to_owned(), Value::Bool(true));
        } else {
            o.remove(MARK);
        }
    }
}

/// Every marked shot. Only pinned rows are read.
fn marked(conn: &Connection) -> rusqlite::Result<Vec<Marked>> {
    let sql = format!(
        "SELECT s.id, s.completed_at, s.created_seq, s.changed_seq, {}, \
         json_extract(s.row_json, '$.profileId') \
         FROM shot s LEFT JOIN live_bean lb ON lb.bean_id = s.bean_id \
         WHERE s.pinned = 1 AND s.deleted_at IS NULL AND s.hold_delete = 0 \
         AND json_extract(s.row_json, '$.{MARK}') = 1",
        coffee("s", "lb")
    );
    let seq = |n: i64| u64::try_from(n).unwrap_or(0);
    conn.prepare_cached(&sql)?
        .query_map([], |r| {
            let profile: Option<String> = r.get(5)?;
            Ok(Marked {
                id: r.get(0)?,
                completed_at: r.get(1)?,
                created_seq: seq(r.get(2)?),
                changed_seq: seq(r.get(3)?),
                pair: (r.get(4)?, profile.unwrap_or_default().trim().to_owned()),
            })
        })?
        .collect()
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

/// Sets or clears the mark of the row `id`. Setting it pins the shot;
/// clearing it leaves the pin.
fn put_mark(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
    id: &str,
    on: bool,
) -> std::result::Result<(), Fail> {
    let raw: String = tx
        .prepare_cached("SELECT row_json FROM shot WHERE id = ?1")?
        .query_row([id], |r| r.get(0))?;
    let mut row: Value =
        serde_json::from_str(&raw).map_err(|e| StoreError::Refused(e.to_string()))?;
    set_mark(&mut row, on);
    if on && let Some(o) = row.as_object_mut() {
        o.insert("pinned".to_owned(), Value::Bool(true));
    }
    let next = row.to_string();
    let seq =
        i64::try_from(st.next()).map_err(|_| StoreError::Refused("write_seq overflow".into()))?;
    tx.prepare_cached(
        "UPDATE shot SET row_json = ?1, pinned = (pinned OR ?2), changed_seq = ?3 WHERE id = ?4",
    )?
    .execute((&next, on, seq, id))?;
    out.kinds = out.kinds.union(ChangeKinds::between(
        visible(derive_row(&raw).ok(), false).as_ref(),
        visible(derive_row(&next).ok(), false).as_ref(),
        true,
    ));
    if !out.upserted.iter().any(|u| u == id) {
        out.upserted.push(id.to_owned());
    }
    Ok(())
}

/// Decides the mark of `row`, about to be written over `stored` (the row here
/// now, unless it is held), and takes it from the shots that lose it. `true` when
/// `row` changed.
pub(super) fn settle_row(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
    row: &mut Value,
    derived: &Derived,
    stored: Option<&str>,
) -> std::result::Result<bool, Fail> {
    // An index copies the truth file's rows as they are.
    if st.bags.index() {
        return Ok(false);
    }
    let asked = is_marked(row);
    if !asked && !stored.is_some_and(|raw| raw.contains(MARK)) {
        return Ok(false);
    }
    let replace = st.restoring.is_some_and(|r| r.replace);
    let here = stored
        .filter(|_| !replace)
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(|v| v.get("deletedAt").is_none_or(Value::is_null))
        .map(|v| is_marked(&v));
    let mut mark = here.unwrap_or(asked) && derived.pinned && derived.is_live();
    if mark {
        let id = row_id(row).unwrap_or_default();
        let profile = row.get("profileId").and_then(Value::as_str);
        let pair = (
            effective_coffee(tx, derived.bean_id.as_deref(), derived.coffee_key.clone())?,
            profile.unwrap_or_default().trim().to_owned(),
        );
        let others: Vec<Marked> = marked(tx)?
            .into_iter()
            .filter(|m| m.id != id && m.pair == pair)
            .collect();
        let beats = |other: &Marked| {
            st.restoring.is_some_and(|r| {
                let restored = if r.replace {
                    other.changed_seq
                } else {
                    other.created_seq
                } > r.begin_seq;
                if restored {
                    (derived.completed_at, id) > (other.completed_at, other.id.as_str())
                } else {
                    r.replace
                }
            })
        };
        mark = !pair.1.is_empty() && others.iter().all(beats);
        if mark {
            for other in &others {
                put_mark(tx, st, out, &other.id, false)?;
            }
        }
    }
    if mark == asked {
        return Ok(false);
    }
    set_mark(row, mark);
    Ok(true)
}

/// After the library changed: coffees renamed into one may leave two marks
/// on a pair.
pub(super) fn settle_pairs(
    tx: &Transaction<'_>,
    st: &mut TxState,
    out: &mut Outcome,
) -> std::result::Result<(), Fail> {
    if st.bags.index() {
        return Ok(());
    }
    let mut by_pair: BTreeMap<Pair, Vec<(i64, String)>> = BTreeMap::new();
    for m in marked(tx)? {
        by_pair
            .entry(m.pair)
            .or_default()
            .push((m.completed_at, m.id));
    }
    for mut shots in by_pair.into_values() {
        shots.sort();
        shots.pop();
        for (_, id) in shots {
            put_mark(tx, st, out, &id, false)?;
        }
    }
    Ok(())
}

/// [`Store::mark_to_match`]'s body.
pub(super) fn mark_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    f: &Faults,
    shot_id: &str,
    on: bool,
) -> std::result::Result<Outcome, Fail> {
    let refused = |why: &str| Fail::from(StoreError::Refused(why.to_owned()));
    if st.bags.index() {
        return Err(refused("the mark lives in the truth file only"));
    }
    let raw = super::run::live_row(tx, shot_id)?.ok_or_else(|| refused("Shot not found"))?;
    let mut out = Outcome::default();
    let has = serde_json::from_str::<Value>(&raw).is_ok_and(|v| is_marked(&v));
    if on == has {
        return Ok(out);
    }
    if on {
        let profile = usable_profile_id(&raw)
            .ok_or_else(|| refused("This shot can\u{2019}t be the one to match"))?;
        let d = derive_row(&raw).map_err(|e| refused(&e.to_string()))?;
        let pair = (
            effective_coffee(tx, d.bean_id.as_deref(), d.coffee_key)?,
            profile,
        );
        for other in marked(tx)?.into_iter().filter(|m| m.pair == pair) {
            put_mark(tx, st, &mut out, &other.id, false)?;
        }
        f.hit("mark.cleared")?;
    }
    put_mark(tx, st, &mut out, shot_id, on)?;
    Ok(out)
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
        "SELECT s.row_json FROM shot s LEFT JOIN live_bean lb ON lb.bean_id = s.bean_id \
         WHERE s.deleted_at IS NULL AND s.hold_delete = 0 \
         AND s.is_brew_log = 0 AND s.run_only = 0 AND {} IS ?1 \
         ORDER BY s.completed_at DESC, s.id DESC",
        coffee("s", "lb")
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query([&pair.0])?;
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        if usable_profile_id(&raw).as_deref() == Some(pair.1.as_str())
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
    /// was loses the mark and keeps its pin. Off: the shot loses the mark and
    /// keeps its pin, and no other shot gets it. One transaction; the change
    /// names every row it wrote.
    ///
    /// # Errors
    /// [`StoreError::Refused`] for a shot that isn't listed, and for one that
    /// can't be drawn ([`de1_domain::can_match`]); nothing is written.
    pub fn mark_to_match(&mut self, shot_id: &str, on: bool) -> Result<Written> {
        self.write("mark.commit", "mark.committed", |tx, st, f| {
            mark_in(tx, st, f, shot_id, on)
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
            let holder = marked(conn)?.into_iter().find(|m| m.pair == pair);
            let raw: Option<String> = match holder {
                Some(m) => conn
                    .prepare_cached("SELECT row_json FROM shot WHERE id = ?1")?
                    .query_row([&m.id], |r| r.get(0))
                    .optional()?,
                None => None,
            };
            Ok(BehindShots {
                marked: raw
                    .filter(|raw| usable_profile_id(raw).is_some())
                    .and_then(|raw| behind(&raw)),
                last: last_of(conn, &pair)?,
            })
        })
    }
}
