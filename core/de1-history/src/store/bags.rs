//! Each bag's weight (X70). This file is its authority: a row and what it
//! takes from its bag land in one transaction, worked out here from the
//! weight held here. The library's weight is a copy.
//!
//! - **A row asks to take** with one extra field,
//!   `debitNow: {kind: "new" | "edit", doseG}`, which is read, removed and
//!   never stored. What it takes is `de1_domain`'s rule ([`settle_row`]).
//! - **A shot is charged once.** It has a row, or a receipt in `shot_debit`
//!   (an aborted pull, a deleted row), and either one says it is paid.
//! - **The library and the file agree first** ([`Store::reconcile_bags`]):
//!   until then a write that takes is [`StoreError::BagsNotReady`].
//! - **Until an app has asked for this**, there is no `meta.bags_id`: the
//!   tables stay empty and a row's `bagDebit` is whatever the app sent.

use std::collections::{BTreeMap, BTreeSet};

use de1_domain::{
    BagWeight, BrewDebitBag, ShotBagMoveInput, ShotDebitInput, debit_remaining, resettle_remaining,
    resettled_bag_debit, shot_bag_move, shot_debit,
};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::error::{Fail, Result, StoreError};
use super::write::{Outcome, Written};
use super::{Role, Store, TxState};
use crate::capture::{RecipeCaptureEffectMarker, RecipeEntryWrite};

/// Which library the weights belong to. Its presence is an app having asked
/// for this model.
const ID_KEY: &str = "bags_id";
/// The library, id and weights, as [`Store::reconcile_bags`] took it over,
/// kept until the library has saved the new id.
const ADOPTED_KEY: &str = "bags_adopted";

const DEBIT_NOW: &str = "debitNow";
const BAG_DEBIT: &str = "bagDebit";

/// What a write did to the bags, for the library's copy and the app's rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BagMoves {
    /// The bags whose weight changed, as they are now.
    pub bags: Vec<BrewDebitBag>,
    /// Those that ran empty.
    pub emptied: Vec<String>,
    /// The `bagDebit` this file holds for each shot that asked to take, or
    /// whose row came with another one.
    pub debits: Vec<RowDebit>,
}

/// What one shot took from its bag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowDebit {
    /// The shot.
    pub shot_id: String,
    /// Its row's `bagDebit`; `None` for a shot with no bag.
    pub bag_debit: Option<f32>,
}

/// Weights set, not worked out: typed, imported, restored, a new bag.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SetBags {
    /// These bags' weights and sizes.
    pub bags: Vec<BrewDebitBag>,
    /// Deleted bags: their weights are forgotten.
    pub forget: Vec<String>,
    /// `bags` are all the bags there are: any other is forgotten.
    pub all: bool,
}

/// The library as [`Store::reconcile_bags`] finds it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct LibraryBags {
    /// The id it was last saved with.
    pub id: Option<String>,
    /// Its bags, without the deleted ones.
    pub bags: Vec<BrewDebitBag>,
    /// The debits an older version froze for the head of its inbox, in
    /// order, as far as its progress still lists them.
    pub waiting: Vec<WaitingDebit>,
}

/// One debit frozen by an older version, which wrote the row and the bag
/// apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaitingDebit {
    /// The shot.
    pub shot_id: String,
    /// Its bag.
    pub bean_id: String,
    /// The bag's weight the debit was worked out from.
    pub before: f32,
    /// What it takes.
    pub grams: f32,
    /// The store has answered for its entry already: a set-aside's part. A
    /// shot with neither row nor abort proof would otherwise count as not
    /// started.
    #[serde(default)]
    pub written: bool,
}

/// The weights this file holds, and their id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryBags {
    /// What the library is saved with.
    pub id: String,
    /// Every bag, by id.
    pub bags: Vec<BrewDebitBag>,
}

/// What [`Store::take_recipe_entry`] did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[allow(clippy::large_enum_variant)] // one at a time, on its way out
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RecipeEntryTaken {
    /// The store's verdict, with the bags already changed.
    Done {
        /// As [`Store::write_recipe_entry`] gives it. A set-aside's parts
        /// have no debit left to apply.
        write: RecipeEntryWrite,
        /// The proof of an aborted pull this entry wrote, now or before: its
        /// Undo carries it.
        ground: Option<RecipeCaptureEffectMarker>,
        /// What it did to the bags.
        bags: BagMoves,
    },
    /// The entry's plan was worked out from another weight. Nothing was
    /// written: build it again from these.
    PlanAgain {
        /// The bags the plan names, as this file has them.
        bags: Vec<BrewDebitBag>,
    },
}

/// May this write take from a bag?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// An index holds no weights.
    Never,
    /// Not before the reconcile.
    NotYet,
    Now,
}

/// How a row that takes counts when the store knows nothing of its shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// It was just made: it takes its dose.
    New,
    /// It was changed: it never takes a whole dose.
    Edit,
}

/// A row asks to take.
#[derive(Debug, Clone, Copy)]
pub(super) struct Take {
    pub(super) kind: Kind,
    /// The dose when the row has none.
    pub(super) dose_g: Option<f32>,
}

/// What [`Bags::take_of`] found on a row.
pub(super) struct Asked {
    pub(super) take: Option<Take>,
    /// The field was there, and is gone.
    pub(super) stripped: bool,
}

/// A write's bag state, in its [`TxState`].
#[derive(Debug, Clone)]
pub(crate) struct Bags {
    mode: Mode,
    /// The rows replace what is stored whole, and leave the bags alone.
    pub(super) whole: bool,
    /// A recipe entry's rows ask here, by id: their bytes are sealed.
    pub(super) takes: BTreeMap<String, Take>,
    /// Each changed bag's weight before this write, and now.
    changed: BTreeMap<String, (BagWeight, BagWeight)>,
    debits: Vec<RowDebit>,
}

impl Bags {
    pub(super) fn new(role: Role, ready: bool) -> Bags {
        Bags {
            mode: match (role, ready) {
                (Role::Index, _) => Mode::Never,
                (Role::Authority, false) => Mode::NotYet,
                (Role::Authority, true) => Mode::Now,
            },
            whole: false,
            takes: BTreeMap::new(),
            changed: BTreeMap::new(),
            debits: Vec::new(),
        }
    }

    /// The file is an index, a copy of the truth file's rows.
    pub(super) fn index(&self) -> bool {
        self.mode == Mode::Never
    }

    /// A write that takes may go on.
    pub(super) fn ready(&self) -> Result<()> {
        match self.mode {
            Mode::Now => Ok(()),
            Mode::NotYet => Err(StoreError::BagsNotReady),
            Mode::Never => Err(StoreError::Refused(
                "bags belong to the truth file only".into(),
            )),
        }
    }

    /// Whether row `id` asks to take; its field is removed either way.
    pub(super) fn take_of(&mut self, id: &str, row: &mut Value) -> Result<Asked> {
        let field = row.as_object_mut().and_then(|o| o.remove(DEBIT_NOW));
        let stripped = field.is_some();
        // An unreadable kind is an edit: that never takes a whole dose.
        let take = self.takes.remove(id).or_else(|| {
            field.map(|f| Take {
                kind: if f["kind"] == "new" {
                    Kind::New
                } else {
                    Kind::Edit
                },
                dose_g: grams(f.get("doseG")),
            })
        });
        let take = take.filter(|_| !self.whole && self.mode != Mode::Never);
        if take.is_some() {
            self.ready()?;
        }
        Ok(Asked { take, stripped })
    }

    fn note(&mut self, shot_id: &str, bag_debit: Option<f32>) {
        self.debits.push(RowDebit {
            shot_id: shot_id.to_owned(),
            bag_debit,
        });
    }

    /// What the write did.
    pub(super) fn moves(&self) -> BagMoves {
        BagMoves {
            bags: self
                .changed
                .iter()
                .filter(|(_, (before, now))| before != now)
                .map(|(id, (_, now))| bag(id, *now))
                .collect(),
            emptied: self
                .changed
                .iter()
                .filter(|(_, (before, now))| before.remaining > 0.0 && now.remaining <= 0.0)
                .map(|(id, _)| id.clone())
                .collect(),
            debits: self.debits.clone(),
        }
    }
}

fn bag(id: &str, weight: BagWeight) -> BrewDebitBag {
    BrewDebitBag {
        bean_id: id.to_owned(),
        weight,
    }
}

/// `g` as JSON and the file hold it: 18.1, not 18.100000381469727.
fn exact(g: f32) -> f64 {
    g.to_string().parse().unwrap_or_else(|_| f64::from(g))
}

/// Every weight and dose is an `f32` in the core.
#[allow(clippy::cast_possible_truncation)]
fn narrow(g: f64) -> f32 {
    g as f32
}

fn grams(v: Option<&Value>) -> Option<f32> {
    v.and_then(Value::as_f64).map(narrow)
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn meta(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.prepare_cached("SELECT value FROM meta WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()
}

fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )?
    .execute((key, value))
    .map(|_| ())
}

/// Whether this file alone writes `bagDebit`: once an app has asked for its
/// weights to be here.
pub(super) fn owns_debits(tx: &Transaction<'_>, st: &TxState) -> rusqlite::Result<bool> {
    Ok(st.bags.mode != Mode::Never && meta(tx, ID_KEY)?.is_some())
}

/// A copied recovery file: its weights are older than the library's.
/// The receipts stay, as its rows do: those shots are paid.
pub(super) fn forget_all(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM bag_weight", [])?;
    tx.execute(
        "DELETE FROM meta WHERE key IN (?1, ?2)",
        (ID_KEY, ADOPTED_KEY),
    )?;
    Ok(())
}

fn weight(conn: &Connection, bean_id: Option<&str>) -> rusqlite::Result<Option<BagWeight>> {
    let Some(bean_id) = bean_id else {
        return Ok(None);
    };
    conn.prepare_cached("SELECT remaining, bag_size FROM bag_weight WHERE bean_id = ?1")?
        .query_row([bean_id], |r| {
            Ok(BagWeight {
                remaining: narrow(r.get(0)?),
                bag_size: narrow(r.get(1)?),
            })
        })
        .optional()
}

fn all_weights(conn: &Connection) -> rusqlite::Result<Vec<BrewDebitBag>> {
    conn.prepare_cached("SELECT bean_id, remaining, bag_size FROM bag_weight ORDER BY bean_id")?
        .query_map([], |r| {
            Ok(BrewDebitBag {
                bean_id: r.get(0)?,
                weight: BagWeight {
                    remaining: narrow(r.get(1)?),
                    bag_size: narrow(r.get(2)?),
                },
            })
        })?
        .collect()
}

/// The weights and their id, when this file holds them.
pub(super) fn held(conn: &Connection) -> rusqlite::Result<Option<HistoryBags>> {
    meta(conn, ID_KEY)?
        .map(|id| {
            Ok(HistoryBags {
                id,
                bags: all_weights(conn)?,
            })
        })
        .transpose()
}

fn set_weight(tx: &Transaction<'_>, bean_id: &str, w: BagWeight) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO bag_weight (bean_id, remaining, bag_size) VALUES (?1, ?2, ?3) \
         ON CONFLICT(bean_id) DO UPDATE SET \
         remaining = excluded.remaining, bag_size = excluded.bag_size",
    )?
    .execute((bean_id, exact(w.remaining), exact(w.bag_size)))
    .map(|_| ())
}

/// A shot leaves `bean_id` at `remaining`; `None` changes nothing.
fn leave_at(
    tx: &Transaction<'_>,
    st: &mut TxState,
    bean_id: Option<&str>,
    remaining: Option<f32>,
) -> rusqlite::Result<()> {
    let (Some(bean_id), Some(remaining)) = (bean_id, remaining) else {
        return Ok(());
    };
    let Some(before) = weight(tx, Some(bean_id))? else {
        return Ok(());
    };
    let now = BagWeight {
        remaining,
        ..before
    };
    set_weight(tx, bean_id, now)?;
    st.next();
    st.bags
        .changed
        .entry(bean_id.to_owned())
        .or_insert((before, now))
        .1 = now;
    Ok(())
}

/// What a row says about its bag.
struct RowBag {
    bean_id: Option<String>,
    dose_g: Option<f32>,
    bag_debit: Option<f32>,
    replay: bool,
    mirror_copy: bool,
}

impl RowBag {
    fn of(row: &Value) -> RowBag {
        let yes = |k: &str| row.get(k).and_then(Value::as_bool) == Some(true);
        RowBag {
            bean_id: text(row.pointer("/bean/beanId")),
            dose_g: grams(row.pointer("/metadata/dose")).or_else(|| grams(row.get("doseG"))),
            bag_debit: grams(row.get(BAG_DEBIT)).or_else(|| grams(row.get("bagDebitG"))),
            replay: yes("replay"),
            mirror_copy: yes("mirrorCopy"),
        }
    }

    /// Recorded here, so it may take.
    fn takes(&self) -> bool {
        !self.replay && !self.mirror_copy
    }
}

/// Puts `debit` on the row; whether that changed it.
fn put_debit(row: &mut Value, debit: Option<f32>) -> bool {
    let Some(obj) = row.as_object_mut() else {
        return false;
    };
    if grams(obj.get(BAG_DEBIT)) == debit {
        return false;
    }
    match debit {
        Some(g) => obj.insert(BAG_DEBIT.into(), json!(exact(g))),
        None => obj.remove(BAG_DEBIT),
    };
    true
}

/// A shot moves from one bag to another, and its new `bagDebit`.
fn move_bag(
    tx: &Transaction<'_>,
    st: &mut TxState,
    from: Option<&str>,
    taken: Option<f32>,
    dose_g: Option<f32>,
    row: &RowBag,
) -> rusqlite::Result<Option<f32>> {
    let to = row.bean_id.as_deref();
    let plan = shot_bag_move(&ShotBagMoveInput {
        from_bag_id: from.map(str::to_owned),
        from_bag: weight(tx, from)?,
        to_bag_id: to.map(str::to_owned),
        to_bag: weight(tx, to)?,
        bag_debit: taken,
        dose_g,
        replay: row.replay,
        mirror_copy: Some(row.mirror_copy),
        ..ShotBagMoveInput::default()
    });
    leave_at(tx, st, from, plan.from_remaining)?;
    leave_at(tx, st, to, plan.to_remaining)?;
    Ok(plan.bag_debit)
}

/// The stored row `old` becomes `new`: the bags follow the difference, as
/// both apps' editors have it. The new `bagDebit`.
fn edit_debit(
    tx: &Transaction<'_>,
    st: &mut TxState,
    old: &RowBag,
    new: &RowBag,
) -> rusqlite::Result<Option<f32>> {
    // A row with no dose took a fallback one: what it recorded.
    let old_dose = old.dose_g.or(old.bag_debit).unwrap_or(0.0);
    let mut debit = old.bag_debit;
    if old.bean_id != new.bean_id {
        debit = move_bag(
            tx,
            st,
            old.bean_id.as_deref(),
            old.bag_debit,
            Some(old_dose),
            new,
        )?;
    }
    let new_dose = new.dose_g.unwrap_or(0.0);
    let same_dose = old.dose_g.unwrap_or(0.0) == new_dose;
    if same_dose || !new.takes() {
        return Ok(debit);
    }
    // A bag that is gone gets nothing back, and the row keeps its record.
    if let Some(w) = weight(tx, new.bean_id.as_deref())? {
        let left = resettle_remaining(w.remaining, w.bag_size, debit, old_dose, new_dose);
        debit = Some(resettled_bag_debit(
            w.remaining,
            w.bag_size,
            debit,
            old_dose,
            new_dose,
        ));
        leave_at(tx, st, new.bean_id.as_deref(), left)?;
    }
    Ok(debit)
}

/// What a shot with no row took.
struct Receipt {
    bean_id: Option<String>,
    grams: Option<f32>,
    /// Someone deleted the shot: a write of it is a late one. An aborted
    /// pull's is its Undo.
    deleted: bool,
}

impl Receipt {
    /// What a deleted row leaves.
    fn of_deleted(row_json: &str) -> Self {
        let row = serde_json::from_str(row_json).unwrap_or(Value::Null);
        let row = RowBag::of(&row);
        Receipt {
            bean_id: row.bean_id,
            grams: row.bag_debit,
            deleted: true,
        }
    }
}

fn receipt(conn: &Connection, shot_id: &str) -> rusqlite::Result<Option<Receipt>> {
    conn.prepare_cached("SELECT bean_id, grams, deleted FROM shot_debit WHERE shot_id = ?1")?
        .query_row([shot_id], |r| {
            Ok(Receipt {
                bean_id: r.get(0)?,
                grams: r.get::<_, Option<f64>>(1)?.map(narrow),
                deleted: r.get(2)?,
            })
        })
        .optional()
}

fn put_receipt(tx: &Transaction<'_>, shot_id: &str, receipt: &Receipt) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "INSERT INTO shot_debit (shot_id, bean_id, grams, deleted) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(shot_id) DO UPDATE SET bean_id = excluded.bean_id, \
         grams = excluded.grams, deleted = excluded.deleted",
    )?
    .execute((
        shot_id,
        &receipt.bean_id,
        receipt.grams.map(exact),
        receipt.deleted,
    ))
    .map(|_| ())
}

/// A deleted row leaves what it took: a write of it that comes back later
/// isn't charged again.
pub(super) fn leave_receipt(
    tx: &Transaction<'_>,
    shot_id: &str,
    row_json: &str,
) -> rusqlite::Result<()> {
    put_receipt(tx, shot_id, &Receipt::of_deleted(row_json))
}

/// A shot deleted before its row was written: its receipt, if it has one.
pub(super) fn mark_deleted(tx: &Transaction<'_>, shot_id: &str) -> rusqlite::Result<()> {
    tx.prepare_cached("UPDATE shot_debit SET deleted = 1 WHERE shot_id = ?1")?
        .execute([shot_id])
        .map(|_| ())
}

fn has_row(conn: &Connection, shot_id: &str) -> rusqlite::Result<bool> {
    conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM shot WHERE id = ?1)")?
        .query_row([shot_id], |r| r.get(0))
}

/// The rules for a row's `bagDebit`, once this file owns it. `row` is about
/// to be written over `stored`; whether it was changed here.
///
/// | The shot has | A row that takes |
/// |---|---|
/// | a row | takes the difference |
/// | an aborted pull's receipt | is its Undo: on another bag, what it took moves with it |
/// | a deleted shot's receipt | is late: no bag moves, whatever it names |
/// | an abort proof | is paid |
/// | nothing, and is new | takes its dose |
/// | nothing, and is an edit | takes nothing |
///
/// A row that leaves the bags alone keeps the stored `bagDebit`.
pub(super) fn settle_row(
    tx: &Transaction<'_>,
    st: &mut TxState,
    shot_id: &str,
    row: &mut Value,
    stored: Option<&str>,
    was_held: bool,
    take: Option<Take>,
) -> std::result::Result<bool, Fail> {
    // A row held for a backup is a deleted one that isn't gone yet.
    let paid = match stored {
        None => receipt(tx, shot_id)?,
        Some(held) if was_held => Some(Receipt::of_deleted(held)),
        Some(_) => None,
    };
    // From here the row says it.
    if paid.is_some() || was_held {
        tx.prepare_cached("DELETE FROM shot_debit WHERE shot_id = ?1")?
            .execute([shot_id])?;
    }
    if st.bags.whole {
        return Ok(false);
    }
    let new = RowBag::of(row);
    let debit = match (stored, take) {
        (Some(stored), take) if !was_held || take.is_none() => {
            let old = serde_json::from_str(stored).unwrap_or(Value::Null);
            let old = RowBag::of(&old);
            if take.is_some() {
                edit_debit(tx, st, &old, &new)?
            } else {
                old.bag_debit
            }
        }
        (_, None) => return Ok(false),
        (_, Some(take)) => match paid {
            Some(paid) if paid.bean_id == new.bean_id => paid.grams.or(new.bag_debit),
            // Nothing of it came from this bag, so no edit gives it any back.
            Some(paid) if paid.deleted => new.bean_id.is_some().then_some(0.0),
            Some(paid) => {
                let dose = new.dose_g.or(take.dose_g);
                move_bag(tx, st, paid.bean_id.as_deref(), paid.grams, dose, &new)?
            }
            None if take.kind == Kind::Edit
                || super::recipe_capture::has_ground_proof(tx, shot_id)? =>
            {
                new.bag_debit
            }
            None => {
                let out = shot_debit(&ShotDebitInput {
                    has_bag: new.bean_id.is_some(),
                    bag: weight(tx, new.bean_id.as_deref())?,
                    dose_g: new.dose_g.or(take.dose_g),
                    debit: new.takes(),
                });
                leave_at(tx, st, new.bean_id.as_deref(), out.remaining)?;
                out.bag_debit
            }
        },
    };
    let changed = put_debit(row, debit);
    if changed || take.is_some() {
        st.bags.note(shot_id, debit);
    }
    Ok(changed)
}

/// A shot with no row uses coffee: once, and a receipt says so.
pub(super) fn add_debit_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    shot_id: &str,
    bean_id: Option<&str>,
    dose_g: Option<f32>,
) -> std::result::Result<(), Fail> {
    st.bags.ready()?;
    if shot_id.trim().is_empty() {
        return Err(StoreError::Refused("a debit needs its shot's id".into()).into());
    }
    if let Some(paid) = receipt(tx, shot_id)? {
        st.bags.note(shot_id, paid.grams);
        return Ok(());
    }
    if has_row(tx, shot_id)? || super::recipe_capture::has_ground_proof(tx, shot_id)? {
        return Ok(());
    }
    let bean_id = bean_id.filter(|id| !id.trim().is_empty());
    let out = shot_debit(&ShotDebitInput {
        has_bag: bean_id.is_some(),
        bag: weight(tx, bean_id)?,
        dose_g,
        debit: true,
    });
    leave_at(tx, st, bean_id, out.remaining)?;
    let taken = Receipt {
        bean_id: bean_id.map(str::to_owned),
        grams: out.bag_debit,
        deleted: false,
    };
    put_receipt(tx, shot_id, &taken)?;
    st.next();
    st.bags.note(shot_id, out.bag_debit);
    Ok(())
}

/// The first of each id, with numbers a file can hold.
fn clean(bags: &[BrewDebitBag]) -> BTreeMap<String, BagWeight> {
    let finite = |g: f32| if g.is_finite() { g } else { 0.0 };
    let mut out = BTreeMap::new();
    for b in bags.iter().filter(|b| !b.bean_id.trim().is_empty()) {
        out.entry(b.bean_id.clone()).or_insert(BagWeight {
            remaining: finite(b.weight.remaining),
            bag_size: finite(b.weight.bag_size),
        });
    }
    out
}

pub(super) fn set_bags_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    set: &SetBags,
) -> std::result::Result<(), Fail> {
    st.bags.ready()?;
    if set.all {
        tx.execute("DELETE FROM bag_weight", [])?;
    }
    for id in &set.forget {
        tx.prepare_cached("DELETE FROM bag_weight WHERE bean_id = ?1")?
            .execute([id])?;
    }
    for (id, w) in clean(&set.bags) {
        set_weight(tx, &id, w)?;
    }
    st.next();
    Ok(())
}

/// The debits an older version was in the middle of (design section 7). It
/// saved the bag and the row apart, so the library's weight says how far it
/// came: the debits before that place in the chain are paid, that one and
/// those after it aren't. A weight that is no place in it is from after
/// them all.
fn settle_waiting(
    tx: &Transaction<'_>,
    st: &mut TxState,
    library: &BTreeMap<String, BagWeight>,
    waiting: &[WaitingDebit],
) -> std::result::Result<(), Fail> {
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    for debit in waiting {
        let bean_id = debit.bean_id.as_str();
        if library
            .get(bean_id)
            .is_some_and(|w| w.remaining == debit.before)
        {
            reached.insert(bean_id);
        }
        if receipt(tx, &debit.shot_id)?.is_some() {
            continue;
        }
        let row = has_row(tx, &debit.shot_id)?;
        let paid = !reached.contains(bean_id);
        if !paid {
            let landed = row
                || debit.written
                || super::recipe_capture::has_ground_proof(tx, &debit.shot_id)?;
            if !landed {
                // Not started: it takes when it lands.
                continue;
            }
            let left =
                weight(tx, Some(bean_id))?.and_then(|w| debit_remaining(w.remaining, debit.grams));
            leave_at(tx, st, Some(bean_id), left)?;
        }
        if !row {
            let taken = Receipt {
                bean_id: Some(bean_id.to_owned()),
                grams: Some(debit.grams),
                deleted: false,
            };
            put_receipt(tx, &debit.shot_id, &taken)?;
        }
    }
    Ok(())
}

fn reconcile_in(
    tx: &Transaction<'_>,
    st: &mut TxState,
    library: &LibraryBags,
) -> std::result::Result<HistoryBags, Fail> {
    // No abort proof waits for a library any more. An older build may have
    // left one, also under a library that still has its id.
    super::recipe_capture::acknowledge_all_ground(tx)?;
    let theirs = clean(&library.bags);
    let weights: Vec<_> = theirs.iter().map(|(id, w)| bag(id, *w)).collect();
    let taken_over = serde_json::to_string(&(&library.id, weights))
        .map_err(|e| StoreError::Refused(e.to_string()))?;
    let id = meta(tx, ID_KEY)?;
    let same = id.is_some() && library.id == id;
    // It is as it was taken over: never saved since.
    let unsaved = id.is_some() && meta(tx, ADOPTED_KEY)?.as_deref() == Some(taken_over.as_str());
    if let Some(id) = id.filter(|_| same || unsaved) {
        if same {
            confirm_in(tx)?;
        }
        for known in all_weights(tx)? {
            if !theirs.contains_key(&known.bean_id) {
                tx.prepare_cached("DELETE FROM bag_weight WHERE bean_id = ?1")?
                    .execute([&known.bean_id])?;
                st.next();
            }
        }
        for (bean_id, w) in &theirs {
            if weight(tx, Some(bean_id))?.is_none() {
                set_weight(tx, bean_id, *w)?;
                st.next();
            }
        }
        return Ok(HistoryBags {
            id,
            bags: all_weights(tx)?,
        });
    }
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute("DELETE FROM bag_weight", [])?;
    for (bean_id, w) in &theirs {
        set_weight(tx, bean_id, *w)?;
    }
    set_meta(tx, ID_KEY, &id)?;
    set_meta(tx, ADOPTED_KEY, &taken_over)?;
    // A library with an id was never an older version's.
    if library.id.is_none() {
        settle_waiting(tx, st, &theirs, &library.waiting)?;
    }
    st.next();
    Ok(HistoryBags {
        id,
        bags: all_weights(tx)?,
    })
}

fn confirm_in(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM meta WHERE key = ?1", [ADOPTED_KEY])
        .map(|_| ())
}

/// Whether the shot is paid already, so its plan has nothing to say.
pub(super) fn is_paid(conn: &Connection, shot_id: &str) -> rusqlite::Result<bool> {
    Ok(receipt(conn, shot_id)?.is_some() || has_row(conn, shot_id)?)
}

/// The weights of `beans` here.
pub(super) fn weights_of(
    conn: &Connection,
    beans: &BTreeSet<String>,
) -> rusqlite::Result<Vec<BrewDebitBag>> {
    let mut out = Vec::new();
    for id in beans {
        if let Some(w) = weight(conn, Some(id))? {
            out.push(bag(id, w));
        }
    }
    Ok(out)
}

impl Store {
    /// The library and this file agree on the bags, once per open and before
    /// any shot takes from one:
    /// - the library has this file's id: this file is right. It adds the bags
    ///   it doesn't know and forgets those the library doesn't have;
    /// - it has no id, or another: the library is right. This file takes its
    ///   weights and a new id, and settles what an older version left half
    ///   done ([`LibraryBags::waiting`]).
    ///
    /// The answer goes into the library, id and weights in one save, and then
    /// [`Store::confirm_bags`]. If the library couldn't be saved, it comes
    /// here next time with the very id and weights that were taken over: this
    /// file is right then too.
    ///
    /// # Errors
    /// [`StoreError::Refused`] on an index; a SQLite error class, with
    /// nothing changed.
    pub fn reconcile_bags(&mut self, library: &LibraryBags) -> Result<HistoryBags> {
        self.bags_here()?;
        let (out, _) = self.write("bags.commit", "bags.committed", |tx, st, _| {
            reconcile_in(tx, st, library)
        })?;
        self.bags_ready = true;
        Ok(out)
    }

    /// The library was saved with `id`: what it held before is no longer
    /// needed to tell that it wasn't.
    ///
    /// # Errors
    /// A SQLite error class.
    pub fn confirm_bags(&mut self, id: &str) -> Result<()> {
        self.bags_here()?;
        self.write("bags.commit", "bags.committed", |tx, _, _| {
            if meta(tx, ID_KEY)?.as_deref() == Some(id) {
                confirm_in(tx)?;
            }
            Ok(())
        })
        .map(|((), _)| ())
    }

    /// The weights here, for the library's copy after an answer was lost;
    /// `None` before any [`Store::reconcile_bags`].
    ///
    /// # Errors
    /// A SQLite error class.
    pub fn bags(&mut self) -> Result<Option<HistoryBags>> {
        self.read(|conn, _, _| Ok(held(conn)?))
    }

    /// Sets weights, in one transaction.
    ///
    /// # Errors
    /// [`StoreError::BagsNotReady`] before [`Store::reconcile_bags`]; a
    /// SQLite error class, with nothing changed.
    pub fn set_bags(&mut self, set: &SetBags) -> Result<Written> {
        let ((), st) = self.write("bags.commit", "bags.committed", |tx, st, _| {
            set_bags_in(tx, st, set)
        })?;
        Ok(Outcome::default().written(&st))
    }

    /// A shot with no row used `dose_g` of its bag: an aborted pull, or one
    /// deleted before its row was written ([`Store::delete`] it afterwards,
    /// so that a late write of it is known as one). Charged once: a shot with
    /// a row, a receipt or an abort proof is paid.
    ///
    /// # Errors
    /// [`StoreError::BagsNotReady`] before [`Store::reconcile_bags`]; a
    /// SQLite error class, with nothing changed.
    pub fn add_debit(
        &mut self,
        shot_id: &str,
        bean_id: Option<&str>,
        dose_g: Option<f32>,
    ) -> Result<Written> {
        let ((), st) = self.write("bags.commit", "bags.committed", |tx, st, _| {
            add_debit_in(tx, st, shot_id, bean_id, dose_g)
        })?;
        Ok(Outcome::default().written(&st))
    }

    fn bags_here(&self) -> Result<()> {
        if self.info.role == Role::Authority {
            Ok(())
        } else {
            Err(StoreError::Refused(
                "bags belong to the truth file only".into(),
            ))
        }
    }
}
