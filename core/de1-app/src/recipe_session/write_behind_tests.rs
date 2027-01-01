//! The write-behind route (X66) against the real store: every durable
//! change is a numbered entry, written afterwards, in order, once.
//!
//! The model runs random taps and shots through the shell's consumer as
//! each shell runs it (core queue, inbox, store, library), and kills the
//! app between any two of its steps: the core and the consumer's memory go,
//! the store, the inbox and the library stay. After a restart the inbox is
//! written first, then the route opens from the store. Whatever the kills,
//! every shot that reached the inbox has exactly one row and one debit, the
//! numbers have no gap, and delivering any entry again, in any order,
//! changes nothing.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use de1_domain::{
    BrewDebitBag, CaptureCheckpoint, MachineSession, RunPhase, ShotCaptureContext, ShotDisposition,
};
use de1_history::capture::{RecipeCaptureCommit, RecipeCaptureEffectMarker, RecipeCapturePlain};
use de1_history::store::{
    OpenOptions, RecipeCaptureLibraryEffects, RecipeEntryWrite, Role, RowIn, Store,
};
use serde_json::{Value, json};

/// The same model where history.db holds the bags (X70).
mod bags;

use super::{RecipeCaptureEntry, RecipeShotHandoff, recipe_waiting_line};
use crate::{CremaCore, Source};

const BEAN: &str = "bean:example";
const BAG_G: f32 = 1_000.0;

const SHOT_SAMPLE: [u8; 19] = [
    0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00, 0x60,
    0x40, 0x03, 0x96,
];

/// A small deterministic generator, so a failing seed replays.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// xorshift64*: the scrambled high bits, as the raw low bits of
    /// successive draws are correlated.
    fn below(&mut self, n: u64) -> u64 {
        (self.next().wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// One inbox entry, with the commit built for it once: a retry after a
/// kill sends the same bytes, which the library marker depends on.
#[derive(Clone)]
struct Inboxed {
    entry: String,
    commit: Option<String>,
}

/// What survives a kill: the store, the shell's inbox and the library
/// (one bag and its marker, saved together).
struct Durable {
    dir: tempfile::TempDir,
    store: Store,
    /// Bumped by an erase: each history is its own file.
    history: u32,
    inbox: VecDeque<Inboxed>,
    bag: f32,
    marker: Option<RecipeCaptureEffectMarker>,
    /// The library file, where history.db holds the bags (X70).
    library: Option<bags::Library>,
}

/// What the test knows, outside the app.
#[derive(Default)]
struct Ledger {
    /// Shots whose entries reached the inbox, by id: attributed or not.
    shots: BTreeMap<String, bool>,
    /// Every commit the store took, for delivering again at the end.
    written: Vec<RecipeCaptureCommit>,
    /// The numbers the store used in the current history, in order.
    numbers: Vec<u64>,
    /// Debits applied to the bag: by shot id, grams.
    debits: BTreeMap<String, f32>,
    set_aside: u32,
    discarded: u32,
    /// Run-only rows the store kept, and left out.
    run_only: (u32, u32),
    /// The last backup: the store's rows, and which shots they are.
    backup: Option<(Vec<String>, BTreeMap<String, bool>)>,
    /// Restores by Merge and by Replace.
    restores: (u32, u32),
    /// Plain shots whose debit a kill took before it was applied.
    debit_lost: BTreeSet<String>,
    /// Shots stopped at once, discarded with their grounds debited.
    aborted: u32,
    /// Runs a pick left armed (X69) whose entry is still in the core, which
    /// a kill takes, and those whose entry is durable.
    leaving: BTreeSet<String>,
    left: BTreeSet<String>,
    /// How many picks left an armed run, and ended a started one.
    picks: (u32, u32),
}

/// The ids of a set-aside's plain shots that carry a debit.
fn plain_debited(plain: &RecipeCapturePlain) -> Vec<String> {
    plain
        .parts
        .iter()
        .filter(|p| p.debit.is_some())
        .filter_map(|p| p.row_json.as_deref())
        .map(|row| {
            serde_json::from_str::<Value>(row).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

struct Model {
    rng: Rng,
    durable: Durable,
    ledger: Ledger,
    core: CremaCore,
    /// The consumer's memory: whether the inbox head is written.
    head_written: bool,
    /// The consumer's memory: a set-aside head's plain shots, whose debits
    /// it applies before letting the head go.
    plain_pending: Option<RecipeCapturePlain>,
    /// A verdict was given: the route reopens once everything is written.
    reseed: bool,
    /// How often, in percent, the store refuses an entry it would take.
    refusals: u64,
    now: u64,
}

/// Two drinks: one that begins with its espresso, and one that begins and
/// ends by hand around it, which can close with no shot owned.
fn recipe(variant: u64) -> Value {
    let shot = |id: &str| {
        json!({"id": id, "kind": "shot",
               "profile": {"type":"profile", "id":"profile:example", "name":"Example"},
               "doseG": 18, "yieldTarget": {"mode":"grams", "value": 36}})
    };
    let note = |id: &str| json!({"id": id, "kind": "instruction", "text": "Swirl"});
    let steps = if variant == 0 {
        json!([
            shot("s_shot0000"),
            note("s_note0001"),
            shot("s_shot0001"),
            note("s_note0002")
        ])
    } else {
        json!([note("s_note0000"), shot("s_shot0001"), note("s_note0002")])
    };
    json!({"v": 1, "id": "recipe:example", "name": "Example drink", "createdAt": 1, "updatedAt": 1,
           "steps": steps})
}

fn ctx(now: u64) -> String {
    serde_json::to_string(&ShotCaptureContext {
        completed_at: 1_790_000_000_000 + now,
        ..ShotCaptureContext::default()
    })
    .unwrap()
}

impl Durable {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(
            dir.path().join("history-0.db"),
            OpenOptions::new(Role::Authority).create(1),
        )
        .unwrap();
        Self {
            dir,
            store,
            history: 0,
            inbox: VecDeque::new(),
            bag: BAG_G,
            marker: None,
            library: None,
        }
    }

    fn facts(&self) -> String {
        json!({"bags": [BrewDebitBag {
                   bean_id: BEAN.into(),
                   weight: de1_domain::BagWeight { remaining: self.bag, bag_size: BAG_G },
               }],
               "marker": self.marker,
               "fallbackDoseG": 18.0})
        .to_string()
    }
}

impl Model {
    fn new(seed: u64) -> Self {
        let mut model = Self {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            durable: Durable::new(),
            ledger: Ledger::default(),
            core: CremaCore::new(),
            head_written: false,
            plain_pending: None,
            reseed: false,
            refusals: 0,
            now: 1_000,
        };
        model.restart();
        model
    }

    fn tick(&mut self) -> u64 {
        self.now += 50 + self.rng.below(500);
        self.now
    }

    fn at(&mut self) -> Value {
        let now = self.tick();
        json!({"monoMs": now, "wallMs": 1_790_000_000_000_u64 + now})
    }

    /// A kill: the core and the consumer's memory go; the store, the inbox
    /// and the library stay. Then the app starts again.
    fn restart(&mut self) {
        let mut core = CremaCore::new();
        core.on_notification(Source::De1State, &[2, 0], self.now);
        core.set_wall_clock(self.now, 1_790_000_000_000 + self.now);
        core.set_shot_selections(de1_domain::ShotSelections {
            bean: Some(
                serde_json::from_value(json!({"beanId": BEAN, "name": "Example bean"})).unwrap(),
            ),
            ..Default::default()
        });
        self.core = core;
        self.ledger.leaving.clear();
        self.head_written = false;
        // Known gap until the debit table (PRs 4–6): a kill between a
        // set-aside and its plain debits loses those debits.
        for id in self.plain_pending.take().iter().flat_map(plain_debited) {
            self.ledger.debit_lost.insert(id);
        }
        self.reseed = false;
        self.reconcile_library();
        // The inbox is written before the route opens.
        while self.deliver_step() {}
        self.open_route();
    }

    fn open_request(&mut self) -> String {
        let authority = self
            .durable
            .store
            .prepare_recipe_capture_authority()
            .unwrap();
        let checkpoint: Option<CaptureCheckpoint> =
            self.durable.store.recipe_capture_checkpoint().unwrap();
        let at = self.at();
        json!({"authority": authority, "checkpoint": checkpoint, "at": at}).to_string()
    }

    fn open_route(&mut self) {
        let authority = self
            .durable
            .store
            .prepare_recipe_capture_authority()
            .unwrap();
        let checkpoint: Option<CaptureCheckpoint> =
            self.durable.store.recipe_capture_checkpoint().unwrap();
        let at = self.at();
        self.core
            .recipe_open_route_json(
                &json!({"authority": authority, "checkpoint": checkpoint, "at": at}).to_string(),
            )
            .unwrap();
    }

    /// Erase: a new history with a new identity. What waits goes with it:
    /// the core's queue with the route, and the inbox, but for a numbered
    /// head already on its way to the store, which the store discards.
    fn erase(&mut self) {
        self.core.recipe_retire_route();
        self.ledger.leaving.clear();
        let in_flight = self
            .durable
            .inbox
            .front()
            .filter(|head| head.commit.is_some())
            .cloned();
        self.durable.inbox.clear();
        self.durable.inbox.extend(in_flight);
        // Their rows went with the old history.
        self.ledger.shots.clear();
        // The bag's debits stay: the library isn't history.
        let spent: f32 = self.ledger.debits.values().sum();
        self.ledger.debits.clear();
        self.ledger.debits.insert("before erase".into(), spent);
        self.durable.history += 1;
        let path = self
            .durable
            .dir
            .path()
            .join(format!("history-{}.db", self.durable.history));
        self.durable.store =
            Store::open(path, OpenOptions::new(Role::Authority).create(1)).unwrap();
        // The library keeps its marker: it is the old history's now.
        self.ledger.numbers.clear();
        self.ledger.backup = None;
        self.head_written = false;
        self.plain_pending = None;
        self.reconcile_library();
        while self.deliver_step() {}
        self.open_route();
    }

    /// Nothing waits and no run is live: what backup and restore need.
    fn quiet(&self) -> bool {
        self.durable.inbox.is_empty()
            && self.core.recipe_waiting() == 0
            && self.run_step().is_none()
    }

    /// As a person does before a backup or a restore: end the run, and
    /// wait until everything is written.
    fn settle(&mut self) {
        if self.run_step().is_some() {
            let (run_id, step, _) = self.run_step().unwrap();
            let at = self.at();
            self.core
                .recipe_action_outcome_json(
                    &json!({"at": at, "action": {"runId": run_id, "stepId": step, "action": "end"}})
                        .to_string(),
                )
                .unwrap();
        }
        self.drain();
    }

    /// A backup, once everything is written.
    fn backup(&mut self) {
        self.settle();
        if !self.quiet() {
            return;
        }
        let rows: Vec<String> = self
            .durable
            .store
            .raw()
            .prepare("SELECT row_json FROM shot ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        self.ledger.backup = Some((rows, self.ledger.shots.clone()));
    }

    /// Restore the last backup, by Merge or by Replace, as the shells do:
    /// refused unless nothing waits and no run is live, and behind the
    /// route's barrier. The store keeps its identity and its numbers, so
    /// entries after it go on from where the store is.
    fn restore(&mut self, replace: bool) {
        self.settle();
        if !self.quiet() {
            return;
        }
        let Some((rows, shots)) = self.ledger.backup.clone() else {
            return;
        };
        self.core.recipe_retire_route();
        let stamp = self.durable.store.recipe_capture_checkpoint().unwrap();
        let begin = self.durable.store.restore_begin().unwrap();
        let rows: Vec<RowIn> = rows.into_iter().map(RowIn::new).collect();
        self.durable.store.restore_batch(&rows, None).unwrap();
        self.ledger.shots.extend(shots.clone());
        if replace {
            let wipe: Vec<String> = self
                .durable
                .store
                .ids_created_before(begin, 0, u32::MAX)
                .unwrap()
                .into_iter()
                .map(|r| r.id)
                .filter(|id| !shots.contains_key(id))
                .collect();
            self.durable.store.delete(&wipe).unwrap();
            for id in &wipe {
                self.ledger.shots.remove(id);
            }
            self.ledger.restores.1 += 1;
        } else {
            self.ledger.restores.0 += 1;
        }
        assert_eq!(
            self.durable.store.recipe_capture_checkpoint().unwrap(),
            stamp,
            "a restore leaves the recipe's place alone"
        );
        self.open_route();
    }

    fn run_step(&self) -> Option<(String, String, bool)> {
        let run = self.core.user_session.recipe_run.as_ref()?;
        let step = run
            .active_index()
            .and_then(|i| run.doc().steps.get(i))
            .map(|s| s.id.clone())?;
        let machine = step.starts_with("s_shot");
        Some((run.run_id().to_owned(), step, machine))
    }

    /// One thing a person or the machine does.
    fn tap(&mut self) {
        match self.rng.below(11) {
            0 | 1 => {
                let at = self.at();
                let variant = self.rng.below(2);
                let raw = self
                    .core
                    .recipe_arm_local_outcome_json(
                        &json!({"at": at, "recipe": recipe(variant), "arm": {}, "validation": {}})
                            .to_string(),
                    )
                    .unwrap();
                let _: Value = serde_json::from_str(&raw).unwrap();
            }
            2 | 3 => self.shot(),
            4 => self.lost_shot(),
            5 => self.aborted_shot(),
            _ => {
                let Some((run_id, step, machine)) = self.run_step() else {
                    return;
                };
                let kinds: &[&str] = if machine {
                    &["skip", "end", "pause", "resume", "redo", "back", "markDone"]
                } else {
                    &["next", "skip", "end", "back", "markDone", "start"]
                };
                let kind = kinds[usize::try_from(self.rng.below(kinds.len() as u64)).unwrap()];
                let at = self.at();
                let raw = self
                    .core
                    .recipe_action_outcome_json(
                        &json!({"at": at, "action": {"runId": run_id, "stepId": step, "action": kind}})
                            .to_string(),
                    )
                    .unwrap();
                let out: Value = serde_json::from_str(&raw).unwrap();
                // On this route a change never comes back as a capture.
                assert!(out.get("capture").is_none_or(Value::is_null), "{out}");
            }
        }
    }

    /// A pick of anything, by anyone (X69). What it does to the run is
    /// checked at once; that a run left armed stays without a row, across
    /// kills, in [`check`](Self::check).
    fn pick(&mut self) {
        use de1_domain::recipe_pick::PickTarget as T;
        let target = [T::Recipe, T::Profile, T::LibraryLoad, T::Bag, T::Grinder]
            [usize::try_from(self.rng.below(5)).unwrap()];
        let id = ["recipe:example", "recipe:other"][usize::try_from(self.rng.below(2)).unwrap()];
        let person = self.rng.chance(60);
        let origin = if person {
            json!({"kind": "picker"})
        } else if self.rng.chance(50) {
            json!({"kind": "relay", "content": "remote:1"})
        } else {
            json!({"kind": "headless", "content": "homeAssistant"})
        };
        let state = |core: &CremaCore| {
            core.user_session
                .recipe_run
                .as_ref()
                .map(|run| (run.run_id().to_owned(), run.phase()))
        };
        let before = state(&self.core);
        let waiting = self.core.recipe_waiting();
        let at = self.at();
        let raw = self
            .core
            .commit_pick_json(
                &json!({"at": at, "request": {"target": target, "id": id, "origin": origin}})
                    .to_string(),
            )
            .unwrap();
        let out: Value = serde_json::from_str(&raw).unwrap();
        let after = state(&self.core);
        let ended = out["verdict"]["content"]["runEffect"]["kind"] == "ended";
        let was = before.as_ref().map(|(_, phase)| *phase);
        if !ended {
            // Refused, or a pick that keeps the run.
            assert_eq!(after, before, "{out}");
            assert_eq!(self.core.recipe_waiting(), waiting, "{out}");
            return;
        }
        let left = before.expect("a run to end").0;
        assert_eq!(after, Some((left.clone(), RunPhase::Ended)));
        assert!(
            self.core
                .recipe_flow_claim(
                    MachineSession::Shot,
                    self.core.clock,
                    &mut crate::CoreOutput::default()
                )
                .is_none_or(|claim| claim.run_ref().run_id != left)
        );
        if was == Some(RunPhase::Armed) {
            self.ledger.leaving.insert(left);
            self.ledger.picks.0 += 1;
        } else {
            assert!(person, "only a person here ends a started run");
            self.ledger.picks.1 += 1;
        }
    }

    /// An espresso whose link drops mid-shot: the core resets, and the
    /// machine is idle when it comes back.
    fn lost_shot(&mut self) {
        let start = self.tick();
        self.core.on_notification(Source::De1State, &[4, 5], start);
        self.core
            .on_notification(Source::De1ShotSample, &SHOT_SAMPLE, start + 250);
        self.core.reset();
        self.now = start + 1_000;
        self.core
            .on_notification(Source::De1State, &[2, 0], self.now);
    }

    /// An espresso stopped at once: the shot is discarded, but its
    /// grounds are spent.
    fn aborted_shot(&mut self) {
        let start = self.tick();
        self.core.on_notification(Source::De1State, &[4, 5], start);
        self.core
            .on_notification(Source::De1ShotSample, &SHOT_SAMPLE, start + 250);
        self.now = start + 1_000;
        self.core
            .on_notification(Source::De1State, &[2, 0], self.now);
    }

    /// An espresso pulled at the group head.
    fn shot(&mut self) {
        let start = self.tick();
        self.core.on_notification(Source::De1State, &[4, 5], start);
        self.core
            .on_notification(Source::De1ShotSample, &SHOT_SAMPLE, start + 250);
        self.now = start + 12_000;
        self.core
            .on_notification(Source::De1State, &[2, 0], self.now);
    }

    /// The consumer takes the core's head into the inbox, as one durable
    /// write (an unowned shot with its checkpoint, together), and only then
    /// lets the core release it. A shot counts from here: before intake it
    /// lives only in the core's memory, as today's FIFO, and the shells take
    /// it in the same lane step that queued it.
    fn intake_step(&mut self) -> bool {
        let capture = self.core.recipe_pending_capture();
        let ctx = capture.map(|_| ctx(self.now));
        let Some(entry) = self
            .core
            .recipe_head_entry_json(capture, ctx.as_deref())
            .unwrap()
        else {
            return false;
        };
        let companion = self.core.recipe_head_companion_json().unwrap();
        for raw in std::iter::once(&entry).chain(companion.as_ref()) {
            let parsed = RecipeCaptureEntry::from_json(raw).unwrap();
            match &parsed {
                // A discarded abort has no row; its grounds are debited.
                RecipeCaptureEntry::Shot { capture, .. }
                    if capture.disposition == ShotDisposition::DiscardAborted =>
                {
                    self.ledger.aborted += 1;
                }
                RecipeCaptureEntry::Shot { capture, .. } => {
                    self.ledger.shots.insert(capture.shot.id.clone(), true);
                }
                RecipeCaptureEntry::Unowned { shot, .. } => {
                    self.ledger.shots.insert(shot.id.clone(), false);
                }
                RecipeCaptureEntry::Session { .. } => {}
            }
            self.durable.inbox.push_back(Inboxed {
                entry: raw.clone(),
                commit: None,
            });
        }
        match &companion {
            Some(companion) => self.core.recipe_ack_pair_json(&entry, companion).unwrap(),
            None => self.core.recipe_ack_entry_json(&entry).unwrap(),
        }
        if self.core.recipe_waiting() == 0 {
            self.ledger.left.append(&mut self.ledger.leaving);
        }
        true
    }

    /// One step of writing the inbox head: build its commit once, write
    /// it, settle its library effects, let it go. Each is its own durable
    /// step, so a kill can fall between any two.
    fn deliver_step(&mut self) -> bool {
        let Some(head) = self.durable.inbox.front().cloned() else {
            return false;
        };
        let entry = RecipeCaptureEntry::from_json(&head.entry).unwrap();
        if self.durable.library.is_some()
            && (head.commit.is_some() || matches!(entry, RecipeCaptureEntry::Unowned { .. }))
        {
            return self.take_step(&entry, &head);
        }
        if let RecipeCaptureEntry::Unowned { shot, .. } = &entry {
            // The ordinary row path, keyed by the shot's id.
            self.durable
                .store
                .upsert(&[RowIn::new(shot.to_json().unwrap())])
                .unwrap();
            self.durable.inbox.pop_front();
            return true;
        }
        let Some(raw) = head.commit else {
            let commit = match &entry {
                RecipeCaptureEntry::Shot { .. } => {
                    let mut handoff = RecipeShotHandoff::from_entry_json(&head.entry).unwrap();
                    handoff.prepare_capture_json(&self.durable.facts())
                }
                _ => super::recipe_entry_session_capture_json(&head.entry, &self.durable.facts()),
            };
            let mut commit: RecipeCaptureCommit = match commit {
                Ok(raw) => serde_json::from_str(&raw).unwrap(),
                // Built against another history's identity: a late entry.
                Err(e) => panic!("{e}"),
            };
            assert_eq!(Some(&commit.checkpoint.stamp), entry.revision());
            // Now and then the store refuses an entry mid-queue.
            if self.rng.chance(self.refusals) {
                commit.closed_run_json = Some("{}".into());
            }
            self.durable.inbox[0].commit = Some(serde_json::to_string(&commit).unwrap());
            return true;
        };
        let commit: RecipeCaptureCommit = serde_json::from_str(&raw).unwrap();
        if let Some(plain) = self.plain_pending.take() {
            // The plain shots' debits, applied after the verdict.
            for part in &plain.parts {
                if let (Some(row), Some(debit)) = (&part.row_json, &part.debit) {
                    let id = serde_json::from_str::<Value>(row).unwrap()["id"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    assert_eq!(debit.before, self.durable.bag);
                    self.ledger
                        .debits
                        .insert(id, debit.before - debit.remaining);
                    self.durable.bag = debit.remaining;
                }
            }
            self.durable.inbox.pop_front();
            self.head_written = false;
            return true;
        }
        if !self.head_written {
            match self.durable.store.write_recipe_entry(&commit).unwrap() {
                RecipeEntryWrite::Written => {
                    self.note_number(&commit);
                    self.ledger.written.push(commit.clone());
                    if commit.run_only_if_no_rows {
                        self.check_run_only(&commit);
                    }
                }
                RecipeEntryWrite::AlreadyWritten => {}
                RecipeEntryWrite::SetAside { plain, .. } => {
                    self.note_number(&commit);
                    self.ledger.set_aside += 1;
                    // The run comes back as the store has it.
                    self.ledger.left.remove(&commit.run_id);
                    self.reseed = true;
                    self.head_written = true;
                    self.plain_pending = Some(plain);
                    return true;
                }
                RecipeEntryWrite::Discarded => {
                    self.ledger.discarded += 1;
                    if let RecipeCaptureEntry::Shot { capture, .. } = &entry {
                        self.ledger.shots.remove(&capture.shot.id);
                    }
                    self.durable.inbox.pop_front();
                    return true;
                }
                RecipeEntryWrite::NotYet { reason } => panic!("the head waits: {reason}"),
            }
            self.head_written = true;
            return true;
        }
        let effects = self
            .durable
            .store
            .recipe_entry_library_effects(
                &commit,
                self.durable.marker.as_ref(),
                &serde_json::from_value::<Vec<BrewDebitBag>>(
                    serde_json::from_str::<Value>(&self.durable.facts()).unwrap()["bags"].clone(),
                )
                .unwrap(),
            )
            .unwrap();
        // A ground's proof, there unless the entry was set aside.
        let proven = matches!(
            effects,
            RecipeCaptureLibraryEffects::Apply { .. } | RecipeCaptureLibraryEffects::AlreadyApplied
        );
        match effects {
            RecipeCaptureLibraryEffects::Apply { marker, updates } => {
                for update in updates {
                    assert_eq!(update.before.remaining, self.durable.bag);
                    // The machine shot's debit comes before a hand brew's.
                    let id = commit
                        .component_debit
                        .as_ref()
                        .map(|d| d.row_id.clone())
                        .filter(|id| !self.ledger.debits.contains_key(id))
                        .or_else(|| commit.brew_debit.as_ref().map(|d| d.row_id.clone()))
                        .or_else(|| {
                            commit
                                .aborted_ground
                                .as_ref()
                                .map(|g| g.plan.row_id.clone())
                        })
                        .expect("a debit plan");
                    assert!(
                        self.ledger
                            .debits
                            .insert(id, update.before.remaining - update.remaining)
                            .is_none(),
                        "one debit per shot"
                    );
                    self.durable.bag = update.remaining;
                }
                // Saved with the weights, in one write.
                self.durable.marker = Some(marker);
            }
            RecipeCaptureLibraryEffects::AlreadyApplied | RecipeCaptureLibraryEffects::NoChange => {
            }
            RecipeCaptureLibraryEffects::Blocked { reason } => panic!("blocked: {reason}"),
        }
        // Spent grounds are acknowledged before the head goes, whether the
        // weights were saved just now or before a kill.
        if proven && commit.aborted_ground.is_some() {
            let marker = self.durable.marker.clone().expect("the ground's marker");
            self.durable
                .store
                .acknowledge_entry_ground(&commit, &marker)
                .unwrap();
        }
        self.durable.inbox.pop_front();
        self.head_written = false;
        true
    }

    /// The store kept the run-only row only for a run with no row: else
    /// the stored record names none.
    fn check_run_only(&mut self, commit: &RecipeCaptureCommit) {
        let row: Value = serde_json::from_str(&commit.rows[0].row_json).unwrap();
        let id = row["id"].as_str().unwrap().to_owned();
        let record: Value =
            serde_json::from_str(&self.durable.store.get_run(&commit.run_id).unwrap().unwrap())
                .unwrap();
        let kept = !self
            .durable
            .store
            .get(std::slice::from_ref(&id))
            .unwrap()
            .is_empty();
        let others = self
            .durable
            .store
            .raw()
            .query_row(
                "SELECT COUNT(*) FROM shot WHERE id != ?1 AND instr(row_json, ?2) > 0",
                (&id, &commit.run_id),
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        if kept {
            assert_eq!(record["summaryShotId"].as_str(), Some(id.as_str()));
            assert_eq!(others, 0, "a run-only row beside the run's own rows");
            self.ledger.run_only.0 += 1;
        } else {
            assert!(record.get("summaryShotId").is_none(), "{record}");
            assert!(others > 0, "a run with no row lost its run-only row");
            self.ledger.run_only.1 += 1;
        }
    }

    fn note_number(&mut self, commit: &RecipeCaptureCommit) {
        let n = commit.checkpoint.stamp.revision;
        assert_eq!(
            n,
            self.ledger.numbers.last().map_or(1, |last| last + 1),
            "no gap in entry numbers"
        );
        self.ledger.numbers.push(n);
    }

    /// The route reopens after a verdict, once nothing waits: the run comes
    /// back as the store has it.
    fn reseed_if_quiet(&mut self) {
        if self.reseed && self.durable.inbox.is_empty() {
            let request = self.open_request();
            if self.core.recipe_reopen_route_json(&request).unwrap() {
                self.reseed = false;
            }
        }
    }

    fn drain(&mut self) {
        while self.intake_step() || self.deliver_step() {}
        self.reseed_if_quiet();
        while self.intake_step() || self.deliver_step() {}
    }

    /// Every shot that reached the inbox has exactly one row; every
    /// attributed one debited the bag once, and the debits add up.
    fn check(&mut self) {
        let ids: Vec<String> = self.ledger.shots.keys().cloned().collect();
        let rows = self.durable.store.get(&ids).unwrap();
        let found: BTreeSet<String> = rows
            .iter()
            .map(|r| {
                serde_json::from_str::<Value>(&r.row_json).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(found, ids.iter().cloned().collect(), "one row per shot");
        for run in &self.ledger.left {
            let rows: i64 = self
                .durable
                .store
                .raw()
                .query_row(
                    "SELECT COUNT(*) FROM shot WHERE instr(row_json, ?1) > 0",
                    [run],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(rows, 0, "a run left armed has no row");
        }
        let spent: f32 = self.ledger.debits.values().sum();
        assert!((BAG_G - spent - self.durable.bag).abs() < 0.01);
        for (id, attributed) in &self.ledger.shots {
            if *attributed && !self.ledger.debit_lost.contains(id) {
                assert!(self.ledger.debits.contains_key(id), "{id} debited once");
            }
        }
    }
}

#[test]
fn kills_at_every_step_leave_one_row_and_one_debit_per_shot_and_no_gap() {
    let mut totals = (0, 0, 0, 0);
    let mut run_only = (0, 0);
    let mut restores = (0, 0);
    let mut aborted = 0;
    let mut picks = (0, 0);
    for seed in 1..=60 {
        let mut m = Model::new(seed);
        m.refusals = 4;
        for _ in 0..400 {
            match m.rng.below(20) {
                0 => m.restart(),
                1 if m.rng.chance(15) => m.erase(),
                1 if m.rng.chance(30) => m.backup(),
                1 => {
                    let replace = m.rng.chance(50);
                    m.restore(replace);
                }
                2 if m.rng.chance(30) => m.pick(),
                2..=8 => m.tap(),
                9..=12 => {
                    m.intake_step();
                }
                _ => {
                    m.deliver_step();
                    m.reseed_if_quiet();
                }
            }
        }
        m.drain();
        assert!(m.durable.inbox.is_empty() && m.core.recipe_waiting() == 0);
        m.check();
        totals.0 += m.ledger.shots.len();
        run_only.0 += m.ledger.run_only.0;
        run_only.1 += m.ledger.run_only.1;
        restores.0 += m.ledger.restores.0;
        restores.1 += m.ledger.restores.1;
        totals.1 += m.ledger.written.len();
        totals.2 += m.ledger.set_aside;
        totals.3 += m.ledger.discarded;
        aborted += m.ledger.aborted;
        picks.0 += m.ledger.picks.0;
        picks.1 += m.ledger.picks.1;

        // Every entry the store took, again, newest first and shuffled:
        // nothing changes.
        let seq = m.durable.store.write_seq();
        let checkpoint = m.durable.store.recipe_capture_checkpoint().unwrap();
        let mut again = m.ledger.written.clone();
        again.reverse();
        for i in (1..again.len()).rev() {
            let j = usize::try_from(m.rng.below(i as u64 + 1)).unwrap();
            again.swap(i, j);
        }
        for commit in &again {
            let out = m.durable.store.write_recipe_entry(commit).unwrap();
            assert!(
                matches!(
                    out,
                    RecipeEntryWrite::AlreadyWritten | RecipeEntryWrite::Discarded
                ),
                "{out:?}"
            );
        }
        assert_eq!(m.durable.store.write_seq(), seq);
        assert_eq!(
            m.durable.store.recipe_capture_checkpoint().unwrap(),
            checkpoint
        );
    }
    // The model reached every kind of outcome.
    let (shots, written, set_aside, discarded) = totals;
    assert!(
        shots > 100 && written > 500 && set_aside > 10 && discarded > 0,
        "shots {shots}, written {written}, set aside {set_aside}, discarded {discarded}"
    );
    // Run-only rows both kept and left out for a run that had a row.
    assert!(run_only.0 > 0 && run_only.1 > 0, "{run_only:?}");
    // Restores by Merge and by Replace between the taps.
    assert!(restores.0 > 5 && restores.1 > 5, "{restores:?}");
    // Picks that left an armed run, and that ended a started one.
    assert!(picks.0 > 30 && picks.1 > 10, "{picks:?}");
    // Shots stopped at once, their grounds debited and acknowledged.
    assert!(aborted > 10, "{aborted}");
}

#[test]
fn waiting_is_counted_once_and_named_in_one_line() {
    let mut m = Model::new(7);
    for _ in 0..3 {
        m.shot();
    }
    let queued = m.core.recipe_waiting();
    assert!(queued >= 3);
    m.intake_step();
    let inbox = u32::try_from(m.durable.inbox.len()).unwrap();
    assert!(inbox >= 1);
    // An entry leaves the core's queue as the inbox takes it.
    assert_eq!(m.core.recipe_waiting() + inbox, queued);
    assert_eq!(recipe_waiting_line(0), None);
    assert_eq!(
        recipe_waiting_line(3).as_deref(),
        Some("3 waiting to be saved")
    );
}

/// #1323: said once per recipe, and never that something is in History when
/// it isn't.
#[test]
fn a_refused_change_is_said_once_and_says_what_is_in_history() {
    let mut core = CremaCore::new();
    let mut say = |run: &str, closed: bool, rows: &[Option<&str>], lost: bool| {
        let parts: Vec<_> = rows
            .iter()
            .map(|r| json!({"rowJson": r, "debit": null}))
            .collect();
        let mut plain = json!({"parts": parts, "leftOut": []});
        if lost {
            plain["shotLost"] = true.into();
        }
        let commit = json!({"run_id": run, "rows": [], "closed_run_json": closed.then_some("{}")});
        core.recipe_refused_line(&json!({"commit": commit, "plain": plain}).to_string())
            .unwrap()
    };
    let shot = Some("{}");
    let line = "The recipe\u{2019}s record couldn\u{2019}t be saved";
    let kept = format!("{line}. What it made is in History");
    let lost = format!("{line}, and not everything it made is in History");
    // Only the run's progress, or an aborted pull's coffee: nothing is missing.
    assert_eq!(say("run:a", false, &[], false), None);
    assert_eq!(say("run:a", false, &[None], false), None);
    assert_eq!(say("run:a", false, &[shot], false), Some(kept.clone()));
    // Its later shots and its close are refused too: said already.
    assert_eq!(say("run:a", false, &[shot], false), None);
    assert_eq!(say("run:a", true, &[], false), None);
    // One that isn't in History is news, once.
    assert_eq!(say("run:a", false, &[], true), Some(lost.clone()));
    assert_eq!(say("run:a", true, &[shot], true), None);
    assert_eq!(say("run:b", true, &[], false).as_deref(), Some(line));
    assert_eq!(say("run:c", true, &[shot], true), Some(lost));
    assert!(core.recipe_refused_line("{}").is_err());
}

impl Model {
    fn act(&mut self, kind: &str) -> Value {
        let (run_id, step, _) = self.run_step().expect("a run");
        let at = self.at();
        let raw = self
            .core
            .recipe_action_outcome_json(
                &json!({"at": at, "action": {"runId": run_id, "stepId": step, "action": kind}})
                    .to_string(),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    fn arm(&mut self, recipe: &Value) -> Value {
        let at = self.at();
        let raw = self
            .core
            .recipe_arm_local_outcome_json(
                &json!({"at": at, "recipe": recipe, "arm": {}, "validation": {}}).to_string(),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }
}

/// A tap goes at once while earlier entries wait: nothing is "still
/// saving" on this route, and each change is its own numbered entry.
#[test]
fn taps_queue_behind_what_waits_each_under_the_next_number() {
    let mut m = Model::new(11);
    assert_eq!(m.arm(&recipe(1)), Value::Null);
    assert!(m.act("start").get("refused").is_none());
    m.shot();
    // Nothing is taken into the inbox yet: the tap goes anyway.
    assert!(
        m.core.recipe_waiting() >= 3,
        "the arm, the start and the shot wait"
    );
    let out = m.act("next");
    assert!(out.get("refused").is_none(), "{out}");
    while m.intake_step() {}
    let numbers: Vec<u64> = m
        .durable
        .inbox
        .iter()
        .filter_map(|i| {
            RecipeCaptureEntry::from_json(&i.entry)
                .unwrap()
                .revision()
                .map(|r| r.revision)
        })
        .collect();
    assert_eq!(
        numbers,
        (1..=u64::try_from(numbers.len()).unwrap()).collect::<Vec<_>>()
    );
    assert!(
        numbers.len() >= 4,
        "arm, start, the shot's checkpoint, next: {numbers:?}"
    );
    m.drain();
    assert!(m.durable.inbox.is_empty());
}

/// A Steam step set for this cup (#1207) while a shot runs, behind what waits:
/// its own numbered entry, and a kill later in the shot keeps it.
#[test]
fn a_steam_step_set_mid_shot_survives_a_kill() {
    let mut m = Model::new(13);
    let steps = json!([
        {"id": "s_shot0001", "kind": "shot", "profile": {"type": "current"}},
        {"id": "s_steam001", "kind": "steam", "milkG": 130}
    ]);
    let recipe = json!({"v": 1, "id": "recipe:example", "name": "Example drink",
                        "createdAt": 1, "updatedAt": 1, "steps": steps});
    assert_eq!(m.arm(&recipe), Value::Null);
    let t = m.tick();
    let _ = m.core.on_notification(Source::De1State, &[4, 5], t);
    let waiting = m.core.recipe_waiting();
    let (run_id, ..) = m.run_step().expect("a run");
    let at = m.at();
    let set = json!({"at": at, "runId": run_id, "stepId": "s_steam001", "set": {"milkG": 150}});
    let out = m.core.recipe_set_steam_step_json(&set.to_string()).unwrap();
    let out: Value = serde_json::from_str(&out).unwrap();
    assert!(
        out["capture"].is_null() && out.get("refused").is_none(),
        "{out}"
    );
    assert_eq!(m.core.recipe_waiting(), waiting + 1);
    while m.intake_step() {}
    m.drain();
    m.restart();
    let steam = m.core.overlay_steam().expect("the steam is still to do");
    assert_eq!((steam.run_id, steam.milk_g), (run_id, Some(150.0)));
}

/// Milk weighed after a Steam step was set is saved by itself (#1207): a kill
/// with nothing tapped since keeps it the newer one, on either side of a
/// recipe armed again after the DE1 slept.
#[test]
fn a_weigh_after_a_value_survives_a_kill() {
    use crate::scale_trust_tests::bookoo;
    let jug = de1_domain::Container {
        id: "container:jug".into(),
        name: "Small jug".into(),
        empty_g: 226.0,
        usual_contents: Some(de1_domain::Contents::Milk),
        ..Default::default()
    };
    let mut m = Model::new(17);
    m.core.set_containers(vec![jug]);
    m.core.connect_scale("BOOKOO_SC", &[]);
    let recipe = json!({"v": 1, "id": "recipe:example", "name": "Example drink",
                        "createdAt": 1, "updatedAt": 1,
                        "steps": [{"id": "s_steam001", "kind": "steam", "milkG": 130}]});
    assert_eq!(m.arm(&recipe), Value::Null);
    let (run_id, ..) = m.run_step().expect("a run");
    let at = m.at();
    let set = json!({"at": at, "runId": run_id, "stepId": "s_steam001", "set": {"milkG": 150}});
    let _ = m.core.recipe_set_steam_step_json(&set.to_string()).unwrap();
    m.drain();
    for g in [0.0, 226.3, 426.3, 0.0] {
        for _ in 0..25 {
            m.now += 100;
            let _ = m
                .core
                .on_notification(Source::ScaleWeight, &bookoo(g), m.now);
        }
    }
    m.drain();
    m.restart();
    let steam = m.core.overlay_steam().expect("the steam is still to do");
    let weigh = steam.input.weigh().expect("the newer of the two");
    assert!((weigh.milk_g - 200.0).abs() < 0.5, "{weigh:?}");
    assert!(!steam.input.stands(weigh.milk_g), "lifted since");
    assert_eq!(steam.milk_g, Some(150.0), "still what was asked for");

    let t = m.tick();
    let _ = m.core.on_notification(Source::De1State, &[0, 0], t);
    m.drain();
    m.restart();
    assert_eq!(m.arm(&recipe), Value::Null);
    let steam = m.core.overlay_steam().expect("armed again");
    assert_eq!(steam.input.weigh().map(|w| w.milk_g.round()), Some(200.0));
}

/// History facts belong to the other route, and their absence to this one.
#[test]
fn each_route_takes_only_its_own_facts() {
    let mut m = Model::new(12);
    let at = m.at();
    let facts = json!({"authority": {"generation": 1, "epoch": "epoch:example"}, "expected": null,
                       "marker": null, "bags": [], "fallbackDoseG": null});
    let refused = m.core.recipe_arm_local_json(
        &json!({"facts": facts, "at": at, "recipe": recipe(1), "arm": {}, "validation": {}})
            .to_string(),
    );
    assert_eq!(
        refused.unwrap_err(),
        "The write-behind route takes no history facts"
    );
    assert!(
        m.core.user_session.recipe_run.as_ref().is_none(),
        "nothing changed"
    );

    let mut old = CremaCore::new();
    old.on_notification(Source::De1State, &[2, 0], 0);
    old.recipe_set_local_capture(true);
    let missing = old.recipe_arm_local_json(
        &json!({"at": at, "recipe": recipe(1), "arm": {}, "validation": {}}).to_string(),
    );
    assert_eq!(missing.unwrap_err(), "Missing local recipe authority");
}

/// While writes keep failing, no recipe arms and no recipe Start goes to
/// the machine; both say what waits. The route opening again clears it.
#[test]
fn saves_that_keep_failing_stop_a_new_recipe_until_the_route_reopens() {
    let mut m = Model::new(13);
    m.core.recipe_set_saves_failing(true, 2);
    assert_eq!(
        m.core.recipe_arm_refusal().as_deref(),
        Some("2 waiting to be saved")
    );
    assert_eq!(
        m.arm(&recipe(0)),
        json!({"refused": "2 waiting to be saved"})
    );
    m.core.recipe_set_saves_failing(false, 0);
    assert_eq!(m.arm(&recipe(1)), Value::Null);
    m.act("start");
    m.act("next");
    m.core.recipe_set_saves_failing(true, 1);
    let (run_id, step, machine) = m.run_step().unwrap();
    assert!(machine);
    // Whichever way a Start comes in: this device's tap, or a remote's.
    let refused = json!({"refused": "1 waiting to be saved"});
    assert_eq!(m.act("startMachine"), refused);
    let relayed = |m: &mut Model| -> Value {
        let at = m.at();
        let args = format!("{run_id},{step},startMachine,{}", at["monoMs"]);
        let frame = json!({"at": at, "method": "recipeStep", "args": args});
        let raw = m.core.hub_apply_relay_command_json(&frame.to_string());
        serde_json::from_str(&raw.unwrap()).unwrap()
    };
    assert_eq!(relayed(&mut m), refused);
    // Other taps still go: they only add to what waits.
    assert!(m.act("skip").get("refused").is_none());
    m.drain();
    m.core.recipe_retire_route();
    m.open_route();
    assert_eq!(m.core.recipe_saves_refusal(), None);
}

/// X66: a Start waits for nothing that is only on its way to the shell: the
/// shot before it keeps its place in the queue. (The old route refuses it:
/// `a_start_behind_a_shot_still_saving_loses_nothing`.)
#[test]
fn a_start_goes_while_the_shot_before_it_waits_to_be_saved() {
    let mut m = Model::new(15);
    m.arm(&json!({"v": 1, "id": "recipe:example", "name": "Example drink", "createdAt": 1, "updatedAt": 1,
        "steps": [recipe(0)["steps"][0], {"id": "s_water001", "kind": "water", "amount": {"mode": "grams", "value": 120}}]}));
    m.drain();
    m.shot();
    assert_eq!(m.core.recipe_waiting(), 1, "the shot waits");
    let (run_id, step, _) = m.run_step().unwrap();
    let at = m.at();
    let action = json!({"runId": run_id, "stepId": step, "action": "startMachine"});
    let raw = m
        .core
        .recipe_start_machine_outcome_json(&json!({"at": at, "action": action}).to_string());
    let started: Value = serde_json::from_str(&raw.unwrap()).unwrap();
    assert!(started.get("refused").is_none(), "{started}");
    assert!(!started["output"]["commands"].as_array().unwrap().is_empty());
    assert_eq!(m.core.recipe_waiting(), 1, "a Start queues nothing");
}

/// A detach edits a stored row, so it goes straight to the store under the
/// next number, and only when nothing waits ahead of it.
#[test]
fn a_detach_waits_for_nothing_and_takes_the_next_number() {
    let mut m = Model::new(14);
    m.arm(&recipe(0));
    m.shot();
    let (run_id, _, _) = m.run_step().unwrap();
    let shot_id = m
        .core
        .user_session
        .recipe_run
        .as_ref()
        .unwrap()
        .open_projection()
        .unwrap()
        .shots[0]
        .id
        .clone();
    let detach = |m: &mut Model| {
        let at = m.at();
        let raw = m
            .core
            .recipe_detach_local_outcome_json(
                &json!({"at": at, "action": {"runId": run_id, "stepId": "s_shot0000", "action": "detach"},
                        "shotId": shot_id})
                    .to_string(),
            )
            .unwrap();
        serde_json::from_str::<Value>(&raw).unwrap()
    };
    assert_eq!(detach(&mut m), json!({"refused": super::STILL_SAVING}));
    while m.intake_step() {}
    m.drain();
    let last = m.ledger.numbers.last().copied().unwrap();
    let capture: RecipeCaptureCommit = serde_json::from_value(detach(&mut m)).unwrap();
    assert_eq!(capture.checkpoint.stamp.revision, last + 1);
    assert_eq!(
        m.durable.store.write_recipe_entry(&capture).unwrap(),
        RecipeEntryWrite::Written
    );
}

/// Keeping a discarded shot numbers its capture like a detach: only with
/// nothing waiting in the core, so the shell can store it behind its inbox.
#[test]
fn a_keep_waits_for_nothing_and_takes_the_next_number() {
    let mut m = Model::new(15);
    m.arm(&recipe(0));
    m.aborted_shot();
    while m.intake_step() {}
    // Deliver up to the discarded shot, keeping its handle for Undo.
    let mut kept = None;
    while let Some(head) = m.durable.inbox.front().cloned() {
        if matches!(
            RecipeCaptureEntry::from_json(&head.entry).unwrap(),
            RecipeCaptureEntry::Shot { .. }
        ) {
            let mut handle = RecipeShotHandoff::from_entry_json(&head.entry).unwrap();
            let raw = handle.prepare_capture_json(&m.durable.facts()).unwrap();
            m.durable.inbox[0].commit = Some(raw);
            kept = Some(handle);
        }
        m.deliver_step();
    }
    let mut handle = kept.expect("the discarded shot");
    let proof = m.durable.marker.clone().expect("its ground's marker");
    // Something queued behind it: a checkpoint.
    let at = m.at();
    m.core
        .recipe_checkpoint_local_json(&json!({"at": at}).to_string())
        .unwrap();
    assert!(m.core.recipe_waiting() > 0);
    let keep = |m: &mut Model, handle: &mut RecipeShotHandoff| {
        let at = m.at();
        m.core
            .recipe_keep_discard_json(handle, &json!({"at": at, "proof": proof}).to_string())
    };
    assert_eq!(
        keep(&mut m, &mut handle),
        Err(super::STILL_SAVING.to_owned())
    );
    while m.intake_step() {}
    m.drain();
    let last = m.ledger.numbers.last().copied().unwrap();
    let out: Value = serde_json::from_str(&keep(&mut m, &mut handle).unwrap()).unwrap();
    let capture: RecipeCaptureCommit = serde_json::from_value(out["capture"].clone()).unwrap();
    assert_eq!(capture.checkpoint.stamp.revision, last + 1);
    assert_eq!(
        m.durable.store.write_recipe_entry(&capture).unwrap(),
        RecipeEntryWrite::Written
    );
}

/// The reopen after a verdict drops nothing: while a change waits in the
/// core it changes nothing, and once that is written it reopens.
#[test]
fn a_reopen_waits_for_what_is_queued() {
    let mut m = Model::new(15);
    m.arm(&recipe(0));
    while m.intake_step() {}
    m.drain();
    let at = m.at();
    m.core
        .recipe_checkpoint_local_json(&json!({"at": at}).to_string())
        .unwrap();
    let waiting = m.core.recipe_waiting();
    assert!(waiting > 0);
    let request = m.open_request();
    assert_eq!(m.core.recipe_reopen_route_json(&request), Ok(false));
    assert_eq!(m.core.recipe_waiting(), waiting, "the queued change stays");
    while m.intake_step() {}
    m.drain();
    // Nor while a flow runs on the machine: the run's resume would refuse
    // it once the route was retired.
    let now = m.now;
    m.core.on_notification(Source::De1State, &[4, 5], now);
    let request = m.open_request();
    assert_eq!(m.core.recipe_reopen_route_json(&request), Ok(false));
    assert!(m.core.recipe_run_view().is_some(), "the run stays");
    let now = m.now + 1_000;
    m.core.on_notification(Source::De1State, &[2, 0], now);
    while m.intake_step() {}
    m.drain();
    let request = m.open_request();
    assert_eq!(m.core.recipe_reopen_route_json(&request), Ok(true));
}

/// A hand brew's debit is planned when its close is written, against the
/// bag then: the entry holds the frozen draft, not a debit.
#[test]
fn a_hand_brew_is_debited_when_its_close_is_written() {
    let mut m = Model::new(15);
    let brew = json!({"v": 1, "id": "recipe:brew", "name": "Example pour", "createdAt": 1, "updatedAt": 1,
        "brew": {"method": "pourover", "doseG": 18, "water": {"mode": "grams", "value": 270}},
        "steps": [{"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 270, "on": "cupScale"},
                   "advance": "manual"}]});
    assert_eq!(m.arm(&brew), Value::Null);
    assert!(m.act("start").get("refused").is_none());
    let out = m.act("end");
    assert!(
        out.get("refused").is_none() && out["capture"].is_null(),
        "{out}"
    );
    while m.intake_step() {}
    let close = m.durable.inbox.back().unwrap().entry.clone();
    let RecipeCaptureEntry::Session { change, .. } = RecipeCaptureEntry::from_json(&close).unwrap()
    else {
        panic!("a session entry")
    };
    assert!(
        change.brew_draft.is_some() && change.summary_row.is_none() && change.brew_debit.is_none()
    );
    // The bag moved meanwhile: the close debits what it holds now.
    m.durable.bag = 500.0;
    let before = m.durable.bag;
    m.drain();
    let debit = m
        .ledger
        .written
        .last()
        .unwrap()
        .brew_debit
        .clone()
        .expect("a brew debit");
    assert_eq!(debit.bag.as_ref().map(|b| b.weight.remaining), Some(before));
}

/// A pick between steps ends the run as its End does: the close is an entry
/// of its own, with the run-only row, or the hand brew's debit, it owes.
#[test]
fn a_pick_between_steps_writes_the_close_it_owes() {
    let shot = json!({"id": "s_shot0001", "kind": "shot",
        "profile": {"type":"profile", "id":"profile:example", "name":"Example"}});
    let brew = json!({"v": 1, "id": "recipe:brew", "name": "Example pour", "createdAt": 1, "updatedAt": 1,
        "brew": {"method": "pourover", "doseG": 18, "water": {"mode": "grams", "value": 270}},
        "steps": [{"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 270, "on": "cupScale"},
                   "advance": "manual"}, shot]});
    for (doc, debited) in [(recipe(1), false), (brew, true)] {
        let mut m = Model::new(16);
        assert_eq!(m.arm(&doc), Value::Null);
        assert!(m.act("start").get("refused").is_none());
        if m.run_step().is_some_and(|(_, _, machine)| !machine) {
            assert!(m.act("next").get("refused").is_none());
        }
        let (run_id, step, _) = m.run_step().unwrap();
        assert_eq!(step, "s_shot0001", "between the hand step and the shot");
        let pick = |m: &mut Model, origin: Value| -> Value {
            let at = m.at();
            let raw = m
                .core
                .commit_pick_json(
                    &json!({"at": at, "request":
                        {"target": "recipe", "id": "recipe:next", "origin": origin}})
                    .to_string(),
                )
                .unwrap();
            serde_json::from_str(&raw).unwrap()
        };
        let waiting = m.core.recipe_waiting();
        let refused = pick(&mut m, json!({"kind": "relay", "content": "remote:1"}));
        assert_eq!(
            refused["verdict"]["content"]["message"],
            "Finish the current brew first"
        );
        assert_eq!(m.core.recipe_waiting(), waiting);
        let ended = pick(&mut m, json!({"kind": "picker"}));
        assert_eq!(
            ended["verdict"]["content"]["runEffect"],
            json!({"kind": "ended", "content": {"partial": true}})
        );
        m.drain();
        let close = m.ledger.written.last().unwrap();
        assert_eq!(close.run_id, run_id);
        assert!(close.closed_run_json.is_some());
        assert_eq!(close.brew_debit.is_some(), debited);
        assert_eq!(close.run_only_if_no_rows, !debited);
        let row: Value = serde_json::from_str(&close.rows[0].row_json).unwrap();
        let id = row["id"].as_str().unwrap().to_owned();
        assert_eq!(m.durable.store.get(&[id]).unwrap().len(), 1);
        assert_eq!(m.durable.bag < BAG_G, debited);
    }
}

/// A stored entry of the previous version still reads, with no number.
#[test]
fn a_version_two_entry_still_reads() {
    let mut m = Model::new(16);
    m.arm(&recipe(1));
    while m.intake_step() {}
    let mut entry: Value = serde_json::from_str(&m.durable.inbox[0].entry).unwrap();
    entry["v"] = 2.into();
    entry.as_object_mut().unwrap().remove("revision");
    let read = RecipeCaptureEntry::from_json(&entry.to_string()).unwrap();
    assert!(read.revision().is_none());
    entry["v"] = 4.into();
    assert!(RecipeCaptureEntry::from_json(&entry.to_string()).is_err());
}

/// A remote's tap at the hub: applied once, at once, with no facts, or
/// refused. The same frame again, as a remote whose session ended mid-tap
/// resends it, moves nothing and queues nothing; nor does an End that
/// arrives after the run is over.
#[test]
fn a_remote_tap_is_applied_once_whatever_its_session_does() {
    let mut m = Model::new(17);
    assert_eq!(m.arm(&recipe(1)), Value::Null);
    assert!(m.act("start").get("refused").is_none());
    let (run_id, step, _) = m.run_step().unwrap();
    let send = |m: &mut Model, method: &str, args: &str| -> Value {
        let at = m.at();
        let raw = m
            .core
            .hub_apply_relay_command_json(
                &json!({"at": at, "method": method, "args": args}).to_string(),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    let tapped = m.now;
    let next = format!("{run_id},{step},next,{tapped}");
    let waiting = m.core.recipe_waiting();
    let first = send(&mut m, "recipeStep", &next);
    assert!(
        first.get("refused").is_none() && first["capture"].is_null(),
        "{first}"
    );
    assert_eq!(m.core.recipe_waiting(), waiting + 1, "queued once");
    let moved_on = m.run_step().unwrap().1;
    assert_ne!(moved_on, step);
    for _ in 0..2 {
        let again = send(&mut m, "recipeStep", &next);
        assert!(again.get("refused").is_some(), "{again}");
        assert_eq!(m.core.recipe_waiting(), waiting + 1);
        assert_eq!(m.run_step().unwrap().1, moved_on);
    }
    // The hub ends the run; the remote's own End comes after it.
    let end = format!("{run_id},{moved_on},{}", m.now);
    assert!(m.act("end").get("refused").is_none());
    let after = m.core.recipe_waiting();
    let late = send(&mut m, "endRecipe", &end);
    assert!(late.get("refused").is_some(), "{late}");
    assert_eq!(m.core.recipe_waiting(), after);
    m.drain();
    assert!(m.durable.inbox.is_empty());
}

/// A take with the old route's facts can't build a numbered entry's
/// capture; the entry stays queued rather than being lost.
#[test]
fn a_take_that_fails_keeps_the_entry() {
    let mut m = Model::new(18);
    assert_eq!(m.arm(&recipe(1)), Value::Null);
    let waiting = m.core.recipe_waiting();
    assert!(waiting > 0);
    let facts = json!({"authority": m.durable.store.prepare_recipe_capture_authority().unwrap(),
                       "expected": null, "marker": null, "bags": [], "fallbackDoseG": null});
    assert!(m.core.recipe_take_session_json(&facts.to_string()).is_err());
    assert_eq!(m.core.recipe_waiting(), waiting);
    m.drain();
    assert!(m.durable.inbox.is_empty() && m.core.recipe_waiting() == 0);
    assert_eq!(
        m.ledger.numbers,
        (1..=m.ledger.numbers.len() as u64).collect::<Vec<_>>()
    );
}

/// The old takes leave numbered entries alone: only the inbox's take
/// keeps an entry's number.
#[test]
fn the_old_takes_leave_numbered_entries_alone() {
    let mut m = Model::new(19);
    assert_eq!(m.arm(&recipe(0)), Value::Null);
    m.shot();
    let waiting = m.core.recipe_waiting();
    assert!(waiting >= 2, "the arm and the shot");
    assert!(m.core.take_recipe_session_change().is_none());
    assert!(
        m.core
            .take_recipe_captured_shot(ShotCaptureContext::default())
            .is_none()
    );
    assert_eq!(m.core.recipe_waiting(), waiting);
    m.drain();
    assert_eq!(
        m.ledger.numbers,
        (1..=m.ledger.numbers.len() as u64).collect::<Vec<_>>()
    );
    m.check();
}
