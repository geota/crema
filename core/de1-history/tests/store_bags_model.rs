//! The bags (X70) under ordinary use, with kills: random shots, edits,
//! deletes, typed weights, imports, restores and an older version in between,
//! through a shell's journal, against a library that is a second file.
//!
//! The app is killed before and after each commit and each library save, and
//! for a while the library can't be saved at all. After every start:
//! 1. the library's weights are history.db's;
//! 2. they, and every row's `bagDebit`, are a second store's that was given
//!    each write once and never killed;
//! 3. unless a bag was full, each bag holds what it began with less what the
//!    rows and receipts on it took;
//! 4. no shot has both a row and a receipt.
#![cfg(not(target_arch = "wasm32"))]
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::{create, dir, file, reopen, row};
use de1_domain::{BagWeight, BrewDebitBag};
use de1_history::store::{LibraryBags, Recovery, RowIn, SetBags, Store};
use serde_json::{Value, json};

const BEANS: [&str; 3] = ["bean:a", "bean:b", "bean:c"];

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Clone>(&mut self, of: &[T]) -> Option<T> {
        (!of.is_empty()).then(|| of[usize::try_from(self.below(of.len() as u64)).unwrap()].clone())
    }
}

type Weights = BTreeMap<String, BagWeight>;

fn to_bags(of: &Weights) -> Vec<BrewDebitBag> {
    of.iter()
        .map(|(id, w)| BrewDebitBag {
            bean_id: id.clone(),
            weight: *w,
        })
        .collect()
}

fn from_bags(of: Vec<BrewDebitBag>) -> Weights {
    of.into_iter().map(|b| (b.bean_id, b.weight)).collect()
}

/// A line of the shell's journal.
#[derive(Clone, PartialEq, Debug)]
enum Line {
    Row(Value),
    /// A new shot deleted before its row was written.
    Debit(String, Option<String>, f32),
}

impl Line {
    fn id(&self) -> &str {
        match self {
            Line::Row(v) => v["id"].as_str().unwrap(),
            Line::Debit(id, ..) => id,
        }
    }
}

struct Model {
    rng: Rng,
    dir: common::TestDir,
    files: u32,
    /// Three things on disk.
    path: PathBuf,
    journal: Vec<Line>,
    library: (Option<String>, Weights),
    /// The app's memory.
    store: Option<Store>,
    id: String,
    bags: Weights,
    /// The store that is never killed.
    twin: Store,
    /// The library can't be saved.
    full: bool,
    /// Bags have a size, so what goes back can be cut off at it.
    sized: bool,
    began: BTreeMap<String, f64>,
    shots: u32,
    backup: Option<(Vec<Value>, Weights)>,
    seen: BTreeMap<&'static str, u32>,
}

fn write(store: &mut Store, line: &Line) -> de1_history::store::Result<Vec<BrewDebitBag>> {
    let out = match line {
        Line::Row(v) => store.upsert(&[RowIn::new(v.to_string())]),
        Line::Debit(id, bean, dose) => store.add_debit(id, bean.as_deref(), Some(*dose)),
    };
    out.map(|w| w.bags.bags)
}

fn rows(store: &Store) -> Vec<Value> {
    store
        .raw()
        .prepare("SELECT row_json FROM shot ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| serde_json::from_str(&r.unwrap()).unwrap())
        .collect()
}

fn reconcile(store: &mut Store, id: Option<&str>, bags: &Weights) -> (String, Weights) {
    let out = store
        .reconcile_bags(&LibraryBags {
            id: id.map(str::to_owned),
            bags: to_bags(bags),
            waiting: vec![],
        })
        .unwrap();
    (out.id, from_bags(out.bags))
}

impl Model {
    fn new(seed: u64) -> Self {
        let dir = dir();
        let path = file(&dir, "history.db");
        let twin = create(&file(&dir, "twin.db"));
        let sized = seed.is_multiple_of(2);
        let full = BagWeight {
            remaining: 250.0,
            bag_size: if sized { 250.0 } else { 0.0 },
        };
        let bags: Weights = BEANS.iter().map(|b| ((*b).to_owned(), full)).collect();
        let mut m = Model {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            store: Some(create(&path)),
            dir,
            files: 0,
            path,
            journal: vec![],
            library: (None, bags),
            id: String::new(),
            bags: Weights::new(),
            twin,
            full: false,
            sized,
            began: BTreeMap::new(),
            shots: 0,
            backup: None,
            seen: BTreeMap::new(),
        };
        m.start();
        m.same_again();
        m
    }

    fn saw(&mut self, what: &'static str) {
        *self.seen.entry(what).or_default() += 1;
    }

    fn store(&mut self) -> &mut Store {
        self.store.as_mut().unwrap()
    }

    /// The app starts: the two agree, and then the journal is written.
    fn start(&mut self) {
        let (id, bags) = self.library.clone();
        let (id, bags) = reconcile(self.store(), id.as_deref(), &bags);
        self.id = id;
        self.bags = bags;
        self.save();
        if self.library.0.as_ref() == Some(&self.id) && self.rng.chance(60) {
            let id = self.id.clone();
            self.store().confirm_bags(&id).unwrap();
        }
    }

    fn kill(&mut self) {
        self.saw("kill");
        self.store = None;
        self.store = Some(reopen(&self.path));
        let known = self.id.clone();
        self.start();
        assert_eq!(self.id, known, "a start never drops this file's weights");
        // A bag made or deleted while the library couldn't be saved: the
        // library says which bags there are, and nothing else.
        let twin = from_bags(self.twin.bags().unwrap().unwrap().bags);
        let both = |of: &Weights, with: &Weights| -> Weights {
            of.iter()
                .filter(|(id, _)| with.contains_key(*id))
                .map(|(id, w)| (id.clone(), *w))
                .collect()
        };
        assert_eq!(both(&self.bags, &twin), both(&twin, &self.bags));
        if !self.bags.keys().eq(twin.keys()) {
            self.same_again();
        }
    }

    fn save(&mut self) {
        if self.full {
            self.saw("unsaved");
        } else {
            self.library = (Some(self.id.clone()), self.bags.clone());
        }
    }

    /// After a change that isn't a shot's: the twin starts again from here,
    /// and the bags begin anew.
    fn same_again(&mut self) {
        self.files += 1;
        let path = file(&self.dir, &format!("twin-{}.db", self.files));
        let to = path.to_str().unwrap().to_owned();
        self.store().raw().execute("VACUUM INTO ?1", [to]).unwrap();
        self.twin = reopen(&path);
        let (id, bags) = (self.id.clone(), self.bags.clone());
        reconcile(&mut self.twin, Some(&id), &bags);
        let took = self.took();
        self.began = self
            .bags
            .iter()
            .map(|(id, w)| {
                (
                    id.clone(),
                    f64::from(w.remaining) + took.get(id).unwrap_or(&0.0),
                )
            })
            .collect();
    }

    /// What the rows and receipts took, by bag.
    fn took(&mut self) -> BTreeMap<String, f64> {
        self.store()
            .raw()
            .prepare(
                "SELECT bean, total(g) FROM (
                    SELECT json_extract(row_json, '$.bean.beanId') bean,
                           json_extract(row_json, '$.bagDebit') g FROM shot
                    UNION ALL SELECT bean_id, grams FROM shot_debit)
                 WHERE bean IS NOT NULL GROUP BY bean",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// The journal's lines for one shot become one: the latest, still new if
    /// the first was.
    fn fold(&self) -> Vec<Line> {
        let mut out: Vec<Line> = vec![];
        for line in &self.journal {
            let earlier = out.iter_mut().find(|l| l.id() == line.id());
            match (earlier, line) {
                (Some(Line::Row(old)), Line::Row(new)) => {
                    let kind = old["debitNow"]["kind"].clone();
                    *old = new.clone();
                    if kind == "new" {
                        old["debitNow"]["kind"] = kind;
                    }
                }
                (Some(_), _) => panic!("a deleted shot isn't edited"),
                (None, line) => out.push(line.clone()),
            }
        }
        out
    }

    /// Writes the journal, killed anywhere in between, until it is empty.
    fn deliver(&mut self) {
        // Lines that landed, as they were: a second run changes nothing.
        let mut landed: Vec<Line> = vec![];
        while let Some(line) = self.fold().first().cloned() {
            let point = match (&line, self.rng.below(100)) {
                (Line::Row(_), 0..=4) => Some("upsert.commit"),
                (Line::Row(_), 5..=9) => Some("upsert.committed"),
                (Line::Debit(..), 0..=14) => Some("bags.commit"),
                (Line::Debit(..), 15..=29) => Some("bags.committed"),
                _ => None,
            };
            if let Some(point) = point {
                self.store().faults().fail_at(point, 0);
            }
            let out = write(self.store(), &line);
            if !point.is_some_and(|p| p.ends_with(".commit")) && !landed.contains(&line) {
                write(&mut self.twin, &line).unwrap();
                landed.push(line.clone());
            }
            let Ok(moved) = out else {
                self.kill();
                continue;
            };
            self.bags.extend(from_bags(moved));
            if self.rng.chance(5) {
                self.kill();
                continue;
            }
            self.save();
            if self.rng.chance(5) {
                self.kill();
                continue;
            }
            self.journal.retain(|l| l.id() != line.id());
        }
    }

    fn queue(&mut self, line: Line) {
        self.journal.push(line);
        if self.rng.chance(60) {
            self.deliver();
        }
        if self.rng.chance(5) {
            self.kill();
        }
    }

    fn shot(&mut self, id: &str, kind: &str) -> Value {
        let mut v: Value = serde_json::from_str(&row(id, 1_000, json!({}))).unwrap();
        let dose = [
            None,
            Some(8.5),
            Some(15.0),
            Some(18.0),
            Some(18.1),
            Some(40.0),
        ];
        v["metadata"]["dose"] = json!(self.rng.pick(&dose).unwrap());
        // Now and then a bag that isn't there, or none.
        if let Some(bean) = self
            .rng
            .pick(&["bean:a", "bean:b", "bean:c", "bean:gone", ""])
            .filter(|b| !b.is_empty())
        {
            v["bean"] = json!({"beanId": bean, "name": "Example bean"});
        }
        v["debitNow"] = json!({"kind": kind, "doseG": 18.0});
        v
    }

    fn step(&mut self) {
        let shown = rows(self.store.as_ref().unwrap());
        let ids: Vec<String> = shown
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect();
        match self.rng.below(24) {
            0..=6 => {
                self.shots += 1;
                let v = self.shot(&format!("shot:{:04}", self.shots), "new");
                self.queue(Line::Row(v));
            }
            7..=11 => {
                // A shot, written or still waiting.
                let mut ids = ids;
                ids.extend(self.journal.iter().filter_map(|l| match l {
                    Line::Row(v) => Some(v["id"].as_str().unwrap().to_owned()),
                    Line::Debit(..) => None,
                }));
                let Some(id) = self.rng.pick(&ids) else {
                    return;
                };
                let mut v = self.shot(&id, "edit");
                if self.rng.chance(30) {
                    // A rating, from a copy without what the store recorded.
                    let waiting = self.fold();
                    let now = waiting.iter().find_map(|l| match l {
                        Line::Row(v) if l.id() == id => Some(v.clone()),
                        _ => None,
                    });
                    v = now
                        .or_else(|| shown.iter().find(|r| r["id"] == id.as_str()).cloned())
                        .unwrap();
                    v["metadata"]["rating"] = json!(5);
                    v.as_object_mut().unwrap().remove("bagDebit");
                    self.saw("rating");
                } else if let Some(bean) = self.waiting_undo(&id) {
                    // Another bag would leave the coffee on the first one:
                    // `an_undone_pulls_coffee_moves_with_an_edit_not_with_its_first_write`.
                    v["bean"] = bean;
                }
                self.queue(Line::Row(v));
            }
            12 | 13 => self.delete(&ids),
            14 => {
                // An aborted pull, and sometimes its Undo.
                self.shots += 1;
                let id = format!("shot:{:04}", self.shots);
                let v = self.shot(&id, "new");
                let bean = v["bean"]["beanId"].as_str().map(str::to_owned);
                self.queue(Line::Debit(id, bean, 18.0));
                if self.rng.chance(50) {
                    self.deliver();
                    self.queue(Line::Row(v));
                    self.saw("undo");
                }
            }
            15 => self.kill(),
            16 => self.set(),
            17 => self.library_edit(),
            18 => self.back_up(),
            19 => {
                let replace = self.rng.chance(50);
                self.restore(replace);
            }
            20 => self.older_version(),
            21 if self.rng.chance(40) => self.recover(),
            22 => {
                self.full = !self.full && self.rng.chance(50);
                self.save();
            }
            _ => self.deliver(),
        }
    }

    /// The bag of an aborted pull whose Undo still waits to be written.
    fn waiting_undo(&self, id: &str) -> Option<Value> {
        let paid: bool = self
            .store
            .as_ref()
            .unwrap()
            .raw()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM shot_debit WHERE shot_id = ?1)",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        self.fold().iter().find_map(|l| match l {
            Line::Row(v) if paid && l.id() == id => Some(v["bean"].clone()),
            _ => None,
        })
    }

    fn delete(&mut self, ids: &[String]) {
        let waiting: Vec<Line> = self.fold();
        if let Some(line) = self.rng.pick(&waiting).filter(|_| self.rng.chance(40)) {
            // One still waiting: its coffee is used, whether the store has
            // its row already or not.
            let Line::Row(v) = &line else { return };
            if v["debitNow"]["kind"] == "new" {
                let dose = v["metadata"]["dose"].as_f64().unwrap_or(18.0);
                self.journal.retain(|l| l.id() != line.id());
                let bean = v["bean"]["beanId"].as_str().map(str::to_owned);
                #[allow(clippy::cast_possible_truncation)]
                self.queue(Line::Debit(line.id().to_owned(), bean, dose as f32));
                self.saw("delete waiting");
            }
            return;
        }
        let Some(id) = self.rng.pick(ids) else {
            return;
        };
        if self.journal.iter().any(|l| l.id() == id) {
            return;
        }
        let last = rows(self.store.as_ref().unwrap())
            .into_iter()
            .find(|r| r["id"] == id.as_str())
            .unwrap();
        self.store().delete(std::slice::from_ref(&id)).unwrap();
        self.twin.delete(std::slice::from_ref(&id)).unwrap();
        if self.rng.chance(40) {
            // Its line couldn't be removed: it comes back, and is paid.
            // It may be an older one, from before its bag or dose changed.
            let mut v = last;
            if self.rng.chance(50) {
                v = self.shot(&id, "new");
                self.saw("comes back older");
            }
            v["debitNow"] = json!({"kind": "new", "doseG": 18.0});
            self.deliver();
            let before = self.bags.clone();
            self.queue(Line::Row(v));
            self.deliver();
            for (bean, w) in &self.bags {
                assert_eq!(before.get(bean).unwrap_or(w), w, "{bean} was paid");
            }
            // What it took is off a bag it may not name any more.
            self.same_again();
            self.saw("comes back");
        }
    }

    fn weight(&mut self) -> BagWeight {
        BagWeight {
            remaining: self.rng.pick(&[0.0, 5.0, 60.5, 250.0]).unwrap(),
            bag_size: if self.sized { 250.0 } else { 0.0 },
        }
    }

    /// A weight changes by hand, or a bag goes: what waits is written first.
    fn set(&mut self) {
        self.deliver();
        let bean = self.rng.pick(&BEANS).unwrap().to_owned();
        let mut set = SetBags::default();
        if self.rng.chance(30) {
            self.bags.remove(&bean);
            set.forget.push(bean);
            self.saw("bag deleted");
        } else {
            let w = self.weight();
            self.bags.insert(bean.clone(), w);
            set.bags = to_bags(&Weights::from([(bean, w)]));
        }
        self.store().set_bags(&set).unwrap();
        self.twin.set_bags(&set).unwrap();
        if self.rng.chance(20) {
            self.kill();
        }
        self.save();
        self.same_again();
    }

    /// A bag enters the library with its own weight, whatever the store
    /// last knew of it, and the store hears of it at the next start.
    fn library_edit(&mut self) {
        let bean = self.rng.pick(&BEANS).unwrap();
        if self.full || self.bags.contains_key(bean) {
            return;
        }
        self.deliver();
        let w = self.weight();
        self.bags.insert(bean.to_owned(), w);
        self.save();
        self.kill();
        assert_eq!(self.bags.get(bean), Some(&w));
        self.same_again();
        self.saw("new bag");
    }

    fn back_up(&mut self) {
        self.deliver();
        let walk = self.store().portable_export_begin().unwrap();
        let bags = self.store().portable_export_bags(walk.token).unwrap();
        let bags = from_bags(bags.unwrap());
        assert_eq!(bags, self.bags);
        self.store().export_end(walk.token).unwrap();
        self.backup = Some((rows(self.store.as_ref().unwrap()), bags));
    }

    fn restore(&mut self, replace: bool) {
        let Some((saved, bags)) = self.backup.clone() else {
            return;
        };
        self.deliver();
        let here = rows(self.store.as_ref().unwrap());
        let has = |of: &[Value], r: &Value| of.iter().any(|h| h["id"] == r["id"]);
        let put: Vec<RowIn> = saved
            .iter()
            .filter(|r| replace || !has(&here, r))
            .map(|r| RowIn::new(r.to_string()))
            .collect();
        if replace {
            let set = SetBags {
                bags: to_bags(&bags),
                all: true,
                ..SetBags::default()
            };
            self.store().set_bags(&set).unwrap();
            self.bags = bags;
            let gone: Vec<String> = here
                .iter()
                .filter(|r| !has(&saved, r))
                .map(|r| r["id"].as_str().unwrap().to_owned())
                .collect();
            self.store().delete(&gone).unwrap();
            self.saw("replace");
        } else {
            let set = SetBags {
                bags: to_bags(&bags)
                    .into_iter()
                    .filter(|b| !self.bags.contains_key(&b.bean_id))
                    .collect(),
                ..SetBags::default()
            };
            self.store().set_bags(&set).unwrap();
            self.bags.extend(from_bags(set.bags));
            self.saw("merge");
        }
        let before = self.store().bags().unwrap();
        self.store().restore_batch(&put).unwrap();
        assert_eq!(self.store().bags().unwrap(), before);
        for r in &saved {
            let id = r["id"].as_str().unwrap().to_owned();
            if replace {
                let now = self.store().get(&[id]).unwrap();
                assert_eq!(now[0].row_json, r.to_string(), "whole");
            }
        }
        self.save();
        self.same_again();
    }

    /// An older version runs for a while. It keeps the weights in the
    /// library, writes `bagDebit` itself and drops the id.
    fn older_version(&mut self) {
        if self.full {
            return;
        }
        self.deliver();
        self.shots += 1;
        let mut v = self.shot(&format!("shot:{:04}", self.shots), "new");
        v.as_object_mut().unwrap().remove("debitNow");
        v["bean"] = json!({"beanId": "bean:a", "name": "Example bean"});
        if let Some(w) = self.library.1.get_mut("bean:a") {
            let taken = w.remaining.min(18.0);
            w.remaining -= taken;
            v["bagDebit"] = json!(taken);
        }
        self.store()
            .restore_batch(&[RowIn::new(v.to_string())])
            .unwrap();
        self.library.0 = None;
        let theirs = self.library.1.clone();
        self.store = None;
        self.store = Some(reopen(&self.path));
        self.start();
        assert_eq!(self.bags, theirs, "the older version kept them there");
        self.same_again();
        self.saw("older version");
    }

    /// The file is lost; an earlier copy of it takes its place.
    fn recover(&mut self) {
        self.deliver();
        self.files += 1;
        let path = file(&self.dir, &format!("copy-{}.db", self.files));
        let to = path.to_str().unwrap().to_owned();
        self.store().raw().execute("VACUUM INTO ?1", [to]).unwrap();
        for _ in 0..2 {
            self.shots += 1;
            let v = self.shot(&format!("shot:{:04}", self.shots), "new");
            self.journal.push(Line::Row(v));
        }
        self.deliver();
        let theirs = self.library.1.clone();
        self.path = path;
        self.store = Some(reopen(&self.path));
        self.store()
            .raw()
            .execute(
                "INSERT INTO meta (key, value) VALUES ('migration', '{\"state\":\"done\"}')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )
            .unwrap();
        let init = Recovery {
            migration_source: vec![],
            late_baseline: String::new(),
        };
        self.store().set_recovery(2, &init).unwrap();
        self.start();
        assert_eq!(self.bags, theirs, "newer than the copy");
        self.same_again();
        self.saw("recovery");
    }

    fn check(&mut self) {
        let store = self.store().bags().unwrap().unwrap();
        assert_eq!(from_bags(store.bags), self.bags);
        if !self.full {
            assert_eq!(self.library, (Some(self.id.clone()), self.bags.clone()));
        }
        let twin = from_bags(self.twin.bags().unwrap().unwrap().bags);
        assert_eq!(self.bags, twin);
        assert_eq!(rows(self.store.as_ref().unwrap()), rows(&self.twin));
        let took = self.took();
        if !self.sized {
            for (id, w) in &self.bags {
                let left = self.began[id] - took.get(id).unwrap_or(&0.0);
                assert!(
                    (left - f64::from(w.remaining)).abs() < 0.01,
                    "{id}: {left} is left, the bag says {}",
                    w.remaining
                );
            }
        }
        let both: i64 = self
            .store()
            .raw()
            .query_row(
                "SELECT count(*) FROM shot JOIN shot_debit ON shot_id = id",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(both, 0, "a row or a receipt");
    }
}

#[test]
fn the_bags_are_right_after_any_kill() {
    let mut seen = BTreeMap::new();
    for seed in 1..=40 {
        let mut m = Model::new(seed);
        for _ in 0..150 {
            m.step();
            if m.journal.is_empty() {
                m.check();
            }
        }
        m.deliver();
        m.kill();
        m.check();
        for (what, n) in m.seen {
            *seen.entry(what).or_insert(0) += n;
        }
    }
    for what in [
        "kill",
        "unsaved",
        "rating",
        "undo",
        "delete waiting",
        "comes back",
        "comes back older",
        "bag deleted",
        "new bag",
        "merge",
        "replace",
        "older version",
        "recovery",
    ] {
        assert!(seen.get(what).is_some_and(|n| *n > 10), "{what}: {seen:?}");
    }
}
