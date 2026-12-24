//! The write-behind model where history.db holds the bags (X70): each entry
//! takes in its own transaction, and the library is a copy, saved afterwards
//! in a file of its own. Kills fall around the store's commit and around the
//! library's save, and the library can refuse to be saved for a while.
//!
//! After every start both say the same, and the weight is always what the bag
//! began with less what the rows and receipts say was taken.
use de1_history::store::{HistoryBags, LibraryBags, RecipeEntryTaken, SetBags, WaitingDebit};

use super::*;

/// The library file: its one bag, and which history.db it copies.
pub(super) struct Library {
    id: Option<String>,
    remaining: f32,
    /// It can't be saved.
    full: bool,
    /// Test's own: the history whose id was last taken, what the bag held
    /// before anything here was taken from it, and what was reached.
    history: Option<(u32, String)>,
    began: f32,
    /// The aborted pulls the store answered for: a receipt, or Undo's row.
    aborted: BTreeSet<String>,
    seen: Seen,
}

#[derive(Default)]
struct Seen {
    planned_again: u32,
    killed: u32,
    unsaved: u32,
    grounds: u32,
}

fn bag(remaining: f32) -> BrewDebitBag {
    BrewDebitBag {
        bean_id: BEAN.into(),
        weight: de1_domain::BagWeight {
            remaining,
            bag_size: BAG_G,
        },
    }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap().to_owned()
}

/// The debits an older version froze for an inbox head, still to be checked
/// off: the entry's plans, or a set-aside's parts.
fn frozen(head: Option<&Inboxed>, plain: Option<&RecipeCapturePlain>) -> Vec<WaitingDebit> {
    let waiting = |shot_id: String, before: f32, remaining: f32, written| WaitingDebit {
        shot_id,
        bean_id: BEAN.into(),
        before,
        grams: before - remaining,
        written,
    };
    if let Some(plain) = plain {
        return plain
            .parts
            .iter()
            .filter_map(|p| {
                let debit = p.debit.as_ref()?;
                let row: Value = serde_json::from_str(p.row_json.as_deref()?).unwrap();
                Some(waiting(
                    text(&row, "id"),
                    debit.before,
                    debit.remaining,
                    true,
                ))
            })
            .collect();
    }
    let Some(raw) = head.and_then(|h| h.commit.as_deref()) else {
        return vec![];
    };
    let commit: RecipeCaptureCommit = serde_json::from_str(raw).unwrap();
    commit
        .component_debit
        .iter()
        .chain(commit.aborted_ground.iter().map(|g| &g.plan))
        .map(|p| (&p.row_id, &p.bag, &p.debit))
        .chain(
            commit
                .brew_debit
                .iter()
                .map(|p| (&p.row_id, &p.bag, &p.debit)),
        )
        .filter_map(|(id, bag, debit)| {
            let before = bag.as_ref()?.weight.remaining;
            Some(waiting(id.clone(), before, debit.remaining?, false))
        })
        .collect()
}

impl Model {
    fn taking(seed: u64) -> Self {
        let mut m = Self::new(seed);
        m.switch(vec![]);
        m
    }

    /// The build where history.db holds the bags starts for the first time.
    fn switch(&mut self, waiting: Vec<WaitingDebit>) {
        self.durable.library = Some(Library {
            id: None,
            remaining: self.durable.bag,
            full: false,
            history: None,
            began: self.durable.bag,
            aborted: BTreeSet::new(),
            seen: Seen::default(),
        });
        self.reconcile_with(waiting);
    }

    pub(super) fn reconcile_library(&mut self) {
        self.reconcile_with(vec![]);
    }

    fn reconcile_with(&mut self, waiting: Vec<WaitingDebit>) {
        let Some(library) = &mut self.durable.library else {
            return;
        };
        let theirs = LibraryBags {
            id: library.id.clone(),
            bags: vec![bag(library.remaining)],
            waiting,
        };
        let HistoryBags { id, bags } = self.durable.store.reconcile_bags(&theirs).unwrap();
        match &library.history {
            Some((history, known)) if *history == self.durable.history => {
                assert_eq!(*known, id, "a start never drops this file's weights");
            }
            // A new history: the library is right, and nothing is taken yet.
            _ => {
                library.began = library.remaining;
                library.aborted.clear();
            }
        }
        library.history = Some((self.durable.history, id.clone()));
        self.durable.bag = bags[0].weight.remaining;
        if library.full {
            library.seen.unsaved += 1;
            return;
        }
        library.id = Some(id.clone());
        library.remaining = self.durable.bag;
        // A kill may fall before the store hears of the save.
        if self.rng.chance(70) {
            self.durable.store.confirm_bags(&id).unwrap();
        }
    }

    /// One step of the inbox head: its write with its debit, the library's
    /// save, and letting it go.
    pub(super) fn take_step(&mut self, entry: &RecipeCaptureEntry, head: &Inboxed) -> bool {
        let library = self.durable.library.as_mut().unwrap();
        if self.head_written {
            if library.remaining != self.durable.bag && !library.full {
                library.remaining = self.durable.bag;
                return true;
            }
            self.durable.inbox.pop_front();
            self.head_written = false;
            return true;
        }
        // Killed around the commit: with it, or without it.
        let point = match self.rng.below(100) {
            0..=2 => Some("commit"),
            3..=5 => Some("committed"),
            _ => None,
        };
        let faults = |store: &Store, call: &str| {
            if let Some(point) = point {
                store.faults().fail_at(
                    match (call, point) {
                        ("upsert", "commit") => "upsert.commit",
                        ("upsert", _) => "upsert.committed",
                        (_, "commit") => "apply.commit",
                        _ => "apply.committed",
                    },
                    0,
                );
            }
        };
        let moved = if let RecipeCaptureEntry::Unowned { shot, .. } = entry {
            let mut row: Value = serde_json::from_str(&shot.to_json().unwrap()).unwrap();
            row["debitNow"] = json!({"kind": "new", "doseG": 18.0});
            faults(&self.durable.store, "upsert");
            match self.durable.store.upsert(&[RowIn::new(row.to_string())]) {
                Ok(written) => written.bags,
                Err(_) => return self.killed(),
            }
        } else {
            let commit: RecipeCaptureCommit =
                serde_json::from_str(head.commit.as_deref().unwrap()).unwrap();
            faults(&self.durable.store, "apply");
            match self.durable.store.take_recipe_entry(&commit) {
                Err(_) => return self.killed(),
                Ok(RecipeEntryTaken::PlanAgain { bags }) => {
                    self.durable.bag = bags[0].weight.remaining;
                    self.durable.inbox[0].commit = None;
                    self.durable.library.as_mut().unwrap().seen.planned_again += 1;
                    self.durable.store.faults().clear();
                    return true;
                }
                Ok(RecipeEntryTaken::Done {
                    write,
                    ground,
                    bags,
                }) => {
                    if !self.took(entry, &commit, write, ground) {
                        return true;
                    }
                    bags
                }
            }
        };
        if let Some(b) = moved.bags.first() {
            self.durable.bag = b.weight.remaining;
        }
        self.head_written = true;
        true
    }

    fn killed(&mut self) -> bool {
        self.durable.library.as_mut().unwrap().seen.killed += 1;
        let dir = self.durable.dir.path();
        let path = dir.join(format!("history-{}.db", self.durable.history));
        let gone = Store::open(
            dir.join(format!("gone-{}.db", self.now)),
            OpenOptions::new(Role::Authority).create(1),
        );
        // A file opens once: the killed app's handle goes first.
        self.durable.store = gone.unwrap();
        self.durable.store = Store::open(path, OpenOptions::new(Role::Authority)).unwrap();
        if self.core.recipe_write_behind.is_none() {
            // Killed while it started: the start begins again.
            self.reconcile_library();
        } else {
            self.restart();
        }
        true
    }

    /// The store's verdict; whether the head still has a step to go.
    fn took(
        &mut self,
        entry: &RecipeCaptureEntry,
        commit: &RecipeCaptureCommit,
        write: RecipeEntryWrite,
        ground: Option<RecipeCaptureEffectMarker>,
    ) -> bool {
        let n = commit.checkpoint.stamp.revision;
        // After a kill the first answer may be "already written".
        let first = self.ledger.numbers.last().is_none_or(|last| *last < n);
        match write {
            RecipeEntryWrite::Discarded => {
                self.ledger.discarded += 1;
                if let RecipeCaptureEntry::Shot { capture, .. } = entry {
                    self.ledger.shots.remove(&capture.shot.id);
                }
                self.durable.inbox.pop_front();
                return false;
            }
            RecipeEntryWrite::NotYet { reason } => panic!("the head waits: {reason}"),
            RecipeEntryWrite::SetAside { plain, .. } => {
                assert!(plain.parts.iter().all(|p| p.debit.is_none()));
                self.ledger.set_aside += 1;
                self.ledger.left.remove(&commit.run_id);
                self.reseed = true;
                self.note_number(commit);
            }
            RecipeEntryWrite::Written => {
                self.note_number(commit);
                self.ledger.written.push(commit.clone());
                assert_eq!(ground.is_some(), commit.aborted_ground.is_some());
                // The old way finds nothing left to charge the library.
                let left = self.durable.store.recipe_entry_library_effects(
                    commit,
                    None,
                    &[bag(self.durable.bag)],
                );
                assert_eq!(left.unwrap(), RecipeCaptureLibraryEffects::NoChange);
            }
            RecipeEntryWrite::AlreadyWritten => {
                if first {
                    self.note_number(commit);
                    if ground.is_none() {
                        // Perhaps set aside: the run is as the store has it.
                        self.ledger.left.remove(&commit.run_id);
                    }
                }
            }
        }
        if let Some(effect) = &commit.aborted_ground {
            let library = self.durable.library.as_mut().unwrap();
            library.aborted.insert(effect.plan.row_id.clone());
        }
        if let Some(marker) = ground {
            self.durable.library.as_mut().unwrap().seen.grounds += 1;
            self.durable.marker = Some(marker);
        }
        true
    }

    /// Someone types a weight; the shell writes what waits first, but the
    /// store mustn't depend on it.
    fn type_weight(&mut self) {
        let next = 400.0 + 25.0 * f32::from(u16::try_from(self.rng.below(25)).unwrap());
        let set = SetBags {
            bags: vec![bag(next)],
            ..SetBags::default()
        };
        self.durable.store.set_bags(&set).unwrap();
        let library = self.durable.library.as_mut().unwrap();
        library.began += next - self.durable.bag;
        self.durable.bag = next;
        if !library.full {
            library.remaining = next;
        }
    }

    fn sum(&self, sql: &str) -> f64 {
        self.durable
            .store
            .raw()
            .query_row(sql, [], |r| r.get(0))
            .unwrap()
    }

    fn check_taken(&mut self) {
        let store = self.durable.store.bags().unwrap().unwrap();
        let library = self.durable.library.as_ref().unwrap();
        assert_eq!(store.bags, vec![bag(self.durable.bag)]);
        if !library.full {
            assert_eq!(library.remaining, self.durable.bag);
        }
        let took = self.sum("SELECT total(json_extract(row_json, '$.bagDebit')) FROM shot")
            + self.sum("SELECT total(grams) FROM shot_debit");
        let left = f64::from(library.began) - took;
        assert!(
            (left - f64::from(self.durable.bag)).abs() < 0.01,
            "{left} is left, the bag says {}",
            self.durable.bag
        );
        assert_eq!(
            self.sum("SELECT count(*) + 0.0 FROM shot JOIN shot_debit ON shot_id = id"),
            0.0,
            "a row or a receipt"
        );
        for id in &library.aborted {
            assert_eq!(
                self.sum(&format!(
                    "SELECT (SELECT total(grams) FROM shot_debit WHERE shot_id = '{id}')
                     + (SELECT total(json_extract(row_json, '$.bagDebit')) FROM shot
                        WHERE id = '{id}')"
                )),
                18.0,
                "{id}"
            );
        }
        let ids: Vec<String> = self.ledger.shots.keys().cloned().collect();
        let rows = self.durable.store.get(&ids).unwrap();
        assert_eq!(rows.len(), ids.len(), "one row per shot");
        for row in rows {
            let row: Value = serde_json::from_str(&row.row_json).unwrap();
            assert_eq!(row["bagDebit"].as_f64(), Some(18.0), "{row}");
        }
    }

    fn run_taking(&mut self, steps: u32) {
        for _ in 0..steps {
            match self.rng.below(24) {
                0 => self.restart(),
                1 if self.rng.chance(15) => self.erase(),
                1 if self.rng.chance(30) => self.backup(),
                1 => {
                    let replace = self.rng.chance(50);
                    self.restore(replace);
                }
                2 if self.rng.chance(30) => self.pick(),
                2..=8 => self.tap(),
                9..=13 => {
                    self.intake_step();
                }
                14 if self.rng.chance(40) => self.type_weight(),
                15 if self.rng.chance(20) => {
                    let library = self.durable.library.as_mut().unwrap();
                    library.full = !library.full;
                    if !library.full {
                        // The next save has the id too.
                        library.id = library.history.clone().map(|(_, id)| id);
                        library.remaining = self.durable.bag;
                    }
                }
                _ => {
                    self.deliver_step();
                    self.reseed_if_quiet();
                }
            }
            if self.durable.bag < 200.0 {
                self.type_weight();
            }
        }
        self.drain();
        assert!(self.durable.inbox.is_empty() && self.core.recipe_waiting() == 0);
    }
}

#[test]
fn kills_of_the_store_and_the_library_leave_each_shot_charged_once() {
    let mut all = Seen::default();
    let (mut shots, mut set_aside, mut discarded) = (0, 0, 0);
    for seed in 1..=60 {
        let mut m = Model::taking(seed);
        m.refusals = 4;
        m.run_taking(400);
        m.check_taken();
        let bags = m.durable.store.bags().unwrap();
        for commit in m.ledger.written.clone() {
            let again = m.durable.store.take_recipe_entry(&commit).unwrap();
            assert!(
                matches!(
                    again,
                    RecipeEntryTaken::Done {
                        write: RecipeEntryWrite::AlreadyWritten | RecipeEntryWrite::Discarded,
                        ..
                    }
                ),
                "{again:?}"
            );
        }
        assert_eq!(m.durable.store.bags().unwrap(), bags);
        m.restart();
        m.check_taken();
        let seen = &m.durable.library.as_ref().unwrap().seen;
        all.planned_again += seen.planned_again;
        all.killed += seen.killed;
        all.unsaved += seen.unsaved;
        all.grounds += seen.grounds;
        shots += m.ledger.shots.len();
        set_aside += m.ledger.set_aside;
        discarded += m.ledger.discarded;
    }
    assert!(
        shots > 100 && set_aside > 10 && discarded > 0,
        "shots {shots}, set aside {set_aside}, discarded {discarded}"
    );
    assert!(
        all.planned_again > 10 && all.killed > 50 && all.unsaved > 10 && all.grounds > 10,
        "planned again {}, killed {}, unsaved {}, grounds {}",
        all.planned_again,
        all.killed,
        all.unsaved,
        all.grounds
    );
}

/// An older version, killed anywhere in its inbox head, and then this one.
#[test]
fn a_head_an_older_version_left_half_done_is_charged_once() {
    let mut states = BTreeMap::new();
    for seed in 1..=300 {
        let mut m = Model::new(seed);
        m.refusals = 40;
        for _ in 0..60 {
            match m.rng.below(10) {
                0..=4 => m.tap(),
                5 | 6 => {
                    m.intake_step();
                }
                _ => {
                    m.deliver_step();
                    m.reseed_if_quiet();
                }
            }
        }
        // On to an entry with a debit, at any place in it.
        while m.rng.chance(60)
            || frozen(m.durable.inbox.front(), m.plain_pending.as_ref()).is_empty()
        {
            if !m.deliver_step() && !m.intake_step() {
                break;
            }
        }
        let plain = m.plain_pending.take();
        let waiting = frozen(m.durable.inbox.front(), plain.as_ref());
        let state = match (&plain, m.head_written) {
            _ if waiting.is_empty() => "no debit",
            (Some(_), _) => "set aside",
            (None, true) => "written",
            (None, false) => "not written",
        };
        // One in three: killed after the library's save, before the head
        // was let go.
        let last = waiting.last().map(|w| w.before - w.grams);
        let paid = ["written", "set aside"].contains(&state) && m.rng.chance(40);
        if let Some(last) = last.filter(|_| paid) {
            for w in &waiting {
                m.ledger.debits.insert(w.shot_id.clone(), w.grams);
            }
            m.durable.bag = last;
        }
        *states.entry((state, paid)).or_insert(0) += 1;
        m.head_written = false;
        m.switch(waiting);
        // The aborted pulls before the head: paid, with neither row nor
        // receipt. The ordinary shots before it took nothing in this model.
        let known = m.durable.store.raw();
        let unrecorded: f32 = m
            .ledger
            .debits
            .iter()
            .filter(|(id, _)| {
                known
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM shot WHERE id = ?1) \
                         OR EXISTS(SELECT 1 FROM shot_debit WHERE shot_id = ?1)",
                        [id],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap()
                    == 0
            })
            .map(|(_, grams)| grams)
            .sum();
        let library = m.durable.library.as_mut().unwrap();
        library.began = BAG_G - unrecorded;
        m.ledger.shots.retain(|_, attributed| *attributed);
        m.run_taking(30);
        m.check_taken();
    }
    for state in ["written", "set aside"] {
        for paid in [false, true] {
            assert!(
                states.get(&(state, paid)).is_some_and(|n| *n > 5),
                "{states:?}"
            );
        }
    }
    assert!(states[&("not written", false)] > 5, "{states:?}");
}

/// The proof of an aborted pull is acknowledged as it is written: its Undo
/// and the next entry wait for nothing, and Undo takes nothing.
#[test]
fn an_aborted_pull_is_undone_and_followed_with_no_acknowledgement() {
    for undo in [true, false] {
        let mut m = Model::taking(15);
        m.arm(&recipe(0));
        m.aborted_shot();
        while m.intake_step() {}
        let entry = m
            .durable
            .inbox
            .iter()
            .find(|i| {
                matches!(
                    RecipeCaptureEntry::from_json(&i.entry).unwrap(),
                    RecipeCaptureEntry::Shot { .. }
                )
            })
            .unwrap()
            .entry
            .clone();
        m.drain();
        assert_eq!(m.durable.bag, BAG_G - 18.0);
        let mut handle = RecipeShotHandoff::from_entry_json(&entry).unwrap();
        let mut facts: Value = serde_json::from_str(&m.durable.facts()).unwrap();
        facts["bags"] = json!([bag(BAG_G)]);
        facts["marker"] = Value::Null;
        handle.prepare_capture_json(&facts.to_string()).unwrap();
        if undo {
            let proof = m.durable.marker.clone().unwrap();
            let at = m.at();
            let out = m
                .core
                .recipe_keep_discard_json(
                    &mut handle,
                    &json!({"at": at, "proof": proof}).to_string(),
                )
                .unwrap();
            let out: Value = serde_json::from_str(&out).unwrap();
            let capture: RecipeCaptureCommit =
                serde_json::from_value(out["capture"].clone()).unwrap();
            let RecipeEntryTaken::Done { write, bags, .. } =
                m.durable.store.take_recipe_entry(&capture).unwrap()
            else {
                panic!("the plan holds")
            };
            assert_eq!(write, RecipeEntryWrite::Written);
            assert!(bags.bags.is_empty());
            let id = text(
                &serde_json::from_str(&capture.rows[0].row_json).unwrap(),
                "id",
            );
            assert_eq!(bags.debits[0].shot_id, id);
            assert_eq!(bags.debits[0].bag_debit, Some(18.0));
        } else {
            m.shot();
            m.drain();
            assert_eq!(m.durable.bag, BAG_G - 36.0);
        }
        m.check_taken();
    }
}

/// An older version wrote an aborted pull in a file that holds the bags, and
/// was killed before it saved the library: its proof waits under a library
/// that still has the file's id. The next entries are written all the same.
/// That one dose stays on the bag.
#[test]
fn an_older_versions_proof_under_the_same_library_holds_nothing_up() {
    let mut m = Model::taking(15);
    m.arm(&recipe(0));
    m.aborted_shot();
    while m.intake_step() {}
    loop {
        let raw = m.durable.inbox[0].commit.clone();
        let commit = raw.map(|raw| serde_json::from_str::<RecipeCaptureCommit>(&raw).unwrap());
        let Some(commit) = commit.filter(|c| c.aborted_ground.is_some()) else {
            assert!(m.deliver_step());
            continue;
        };
        let out = m.durable.store.write_recipe_entry(&commit).unwrap();
        assert_eq!(out, RecipeEntryWrite::Written);
        m.note_number(&commit);
        break;
    }
    m.durable.inbox.pop_front();
    let known = m.durable.library.as_ref().unwrap().id.clone();
    m.restart();
    assert_eq!(m.durable.library.as_ref().unwrap().id, known);
    assert_eq!(m.durable.bag, BAG_G);
    m.arm(&recipe(0));
    m.shot();
    m.drain();
    assert!(m.durable.inbox.is_empty());
    assert_eq!(m.durable.bag, BAG_G - 18.0);
}

/// An aborted pull an older version charged has a proof and no receipt: a
/// row for it, or a second debit, takes nothing.
#[test]
fn an_older_versions_aborted_pull_is_paid() {
    let mut m = Model::new(15);
    m.arm(&recipe(0));
    m.aborted_shot();
    m.drain();
    assert_eq!(m.durable.bag, BAG_G - 18.0);
    let id = m.ledger.debits.keys().next().unwrap().clone();
    m.switch(vec![]);
    let store = &mut m.durable.store;
    store.add_debit(&id, Some(BEAN), Some(18.0)).unwrap();
    assert_eq!(store.bags().unwrap().unwrap().bags, vec![bag(BAG_G - 18.0)]);
    let row = json!({"id": id, "completedAt": 1, "metadata": {"dose": 18.0}, "bagDebit": 18.0,
        "bean": {"beanId": BEAN, "name": "Example bean"}, "debitNow": {"kind": "new"}});
    store.upsert(&[RowIn::new(row.to_string())]).unwrap();
    assert_eq!(store.bags().unwrap().unwrap().bags, vec![bag(BAG_G - 18.0)]);
}
