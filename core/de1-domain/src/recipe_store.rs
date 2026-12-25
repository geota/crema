//! Unified recipes (`recipes-unified.md` §8): reading a shell's recipe store,
//! and migrating today's guided brews (`BrewRecipe`) into [`RecipeDoc`]s.
//!
//! Crema is pre-production: behaviour may change, but **no stored data may be
//! lost**. One core function decides what to read, [`recipe_store_load`]:
//!
//! - **The new key wins.** When the new store exists, the old one is ignored.
//!   Each row with a `v` is read as a recipe ([`RecipeEntry::from_value`]);
//!   a row without one is an old-shape `BrewRecipe` (a restored backup line,
//!   say) and is migrated.
//! - **Only the old key:** the legacy cleanup runs first (untouched "…
//!   classic" starters and stored built-in copies are dropped, as
//!   [`migrate_recipe_library`](crate::migrate_recipe_library) does today),
//!   then every recipe is migrated, and each per-method default pointer
//!   becomes `last_used_at`.
//! - **Nothing is dropped beyond that.** A recipe that can't be migrated is
//!   kept as an opaque row (its old JSON, unchanged); a step that can't be
//!   migrated is kept whole inside a `legacyBrewStep` Unknown step; any key
//!   the old shape didn't define is kept in `extra`.
//!
//! It is pure, deterministic and idempotent: loading what it returns gives
//! the same library again, on both shells (the migrated step ids are
//! [`migrated_step_id`]s).
//!
//! # The migration (§2.12)
//!
//! | `BrewRecipe` | [`RecipeDoc`] |
//! |---|---|
//! | `method`, `doseG`, `waterG`, `tempC` | `brew: { method, doseG, water: {grams, waterG}, tempC }` |
//! | `favourite: true` | `pinRank`, in today's list order (most recently updated first, then id) |
//! | `notes`, `credit`, `sourceUrl`, timestamps, `deletedAt` | the same fields |
//! | `steps[i]` | a hand step with id [`migrated_step_id`]`(id, i)`; `targetWaterG` → `target: {total, g, cupScale}` with contents water; `label`, `durationS`, `advance` unchanged (a fractional `durationS` rounds to whole seconds, kept as stored under the step's `legacyFields`); kind `other` → `instruction` |
//! | no steps | one explicit Pour to `waterG` (what the session ran implicitly) |
//! | the method's default pointer | `lastUsedAt` = `now` − its rank in the method order; a pointer at a built-in goes to `builtinLastUsedAt` |

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use typeshare::typeshare;

use crate::brew::{BrewRecipe, BrewStep, BrewStepKind, StepAdvance, brew_method_presets};
use crate::brew_builtin::{default_builtin_recipe_id, is_builtin_recipe, is_legacy_default_recipe};
use crate::container::{Contents, DeviceRole, Target, TargetMode};
use crate::recipe::{
    DecodeError, HandBrew, HandWater, HandWaterTarget, ManualKind, ManualStep, RECIPE_DOC_V,
    RecipeDoc, RecipeEntry, RecipeStep, StepKind, StepTarget, Usually, finite_f32, json_value_eq,
    migrated_step_id,
};
use crate::yield_target::YieldTarget;

/// The kind of the Unknown step that holds an old step the migration
/// couldn't convert, whole, under `legacy`.
pub const LEGACY_STEP_KIND: &str = "legacyBrewStep";

/// Rows with their place in the stored list.
type Indexed = Vec<(usize, Value)>;

/// The key, in a migrated object's `extra`, that holds old keys whose names
/// the new shape uses for something else.
pub const LEGACY_FIELDS_KEY: &str = "legacyFields";

/// [`recipe_store_load`]'s input: the shell's raw stores, parsed as JSON.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoreLoadInput {
    /// The new store's list (web `crema.recipes.v1`, Android `recipes.json`),
    /// or `null` when it doesn't exist.
    pub new_recipes: Option<Value>,
    /// The old store's recipe list (web `crema.brewRecipes.v1`, Android
    /// `brew-recipes.json`'s `recipes`), or `null`.
    pub old_recipes: Option<Value>,
    /// The old per-method default pointers (web `lastUsed`, Android
    /// `lastUsedByMethod`): method → recipe id. Read only with the old store.
    pub pointers: BTreeMap<String, String>,
    /// Unix ms: the migration time.
    pub now: i64,
}

/// What a load did, for the "Your 3 guided brews are recipes now" notice.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreLoadNotes {
    /// Old-shape recipes migrated by this load.
    pub migrated: u32,
    /// Rows in the library kept opaque.
    pub opaque: u32,
    /// Old ids dropped by the legacy cleanup (untouched starters, stored
    /// built-in copies).
    pub dropped_ids: Vec<String>,
}

/// [`recipe_store_load`]'s answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreLoadOutput {
    /// The library to keep, as the new store's list. The shell holds it as
    /// opaque JSON.
    pub library: Vec<RecipeEntry>,
    /// Whether the shell should write `library` to the new store: the old
    /// store was migrated, or a row changed shape on load.
    pub write_new: bool,
    /// Built-ins a default pointer named: id → the `lastUsedAt` it would
    /// have had. Built-ins are never stored, so the shell keeps this beside
    /// the library (device-local, like the profiles' last-used, X27).
    pub builtin_last_used_at: BTreeMap<String, i64>,
    pub notes: StoreLoadNotes,
}

/// Per-recipe facts the migration takes from the whole library.
#[derive(Debug, Clone, Copy, Default)]
pub struct MigrateCtx {
    pub pin_rank: Option<u32>,
    pub last_used_at: Option<i64>,
}

/// The old `BrewRecipe` keys the migration reads.
const OLD_KEYS: &[&str] = &[
    "id",
    "name",
    "method",
    "doseG",
    "waterG",
    "tempC",
    "steps",
    "notes",
    "favourite",
    "createdAt",
    "updatedAt",
    "deletedAt",
    "credit",
    "sourceUrl",
];

/// The old `BrewStep` keys the migration reads.
const OLD_STEP_KEYS: &[&str] = &["kind", "label", "targetWaterG", "durationS", "advance"];

/// The keys a migrated hand step writes.
const NEW_STEP_KEYS: &[&str] = &[
    "id",
    "group",
    "label",
    "prep",
    "requires",
    "kind",
    "body",
    "target",
    "contents",
    "durationS",
    "advance",
    "vesselId",
    // Old arbitrary extras must not be mistaken for imported capability intent.
    "pourSettings",
    "targetVolumeMl",
    "flowMlPerSec",
    "heaterOff",
    "disabled",
    "vesselSnapshot",
];

/// Split `map` into the keys the migration reads and the rest; the rest
/// goes to `extra`, except keys the new shape uses, which go under
/// [`LEGACY_FIELDS_KEY`] so nothing is overwritten.
fn leftover(map: &Map<String, Value>, read: &[&str], new_keys: &[&str]) -> Map<String, Value> {
    let mut extra = Map::new();
    let mut clashes = Map::new();
    for (k, v) in map {
        if read.contains(&k.as_str()) {
            continue;
        }
        if new_keys.contains(&k.as_str()) || k == LEGACY_FIELDS_KEY {
            clashes.insert(k.clone(), v.clone());
        } else {
            extra.insert(k.clone(), v.clone());
        }
    }
    if !clashes.is_empty() {
        extra.insert(LEGACY_FIELDS_KEY.to_owned(), Value::Object(clashes));
    }
    extra
}

/// An integer, or a float with no fraction (a JS number), as `i64`.
fn integer(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| {
        let f = v.as_f64()?;
        // In range and integral: the cast is exact.
        #[allow(clippy::cast_possible_truncation)]
        let ok = (f.fract() == 0.0 && f.abs() < 9.0e15).then_some(f as i64);
        ok
    })
}

fn get_str(map: &Map<String, Value>, k: &str) -> Result<Option<String>, DecodeError> {
    match map.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(DecodeError(format!("{k}: not a string"))),
    }
}

fn req_str(map: &Map<String, Value>, k: &str) -> Result<String, DecodeError> {
    get_str(map, k)?.ok_or_else(|| DecodeError(format!("{k}: missing")))
}

fn get_f32(map: &Map<String, Value>, k: &str) -> Result<Option<f32>, DecodeError> {
    match map.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => finite_f32(v, k).map(Some),
    }
}

fn req_f32(map: &Map<String, Value>, k: &str) -> Result<f32, DecodeError> {
    get_f32(map, k)?.ok_or_else(|| DecodeError(format!("{k}: missing")))
}

fn get_i64(map: &Map<String, Value>, k: &str) -> Result<Option<i64>, DecodeError> {
    match map.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => integer(v)
            .map(Some)
            .ok_or_else(|| DecodeError(format!("{k}: not an integer"))),
    }
}

fn req_i64(map: &Map<String, Value>, k: &str) -> Result<i64, DecodeError> {
    get_i64(map, k)?.ok_or_else(|| DecodeError(format!("{k}: missing")))
}

/// A water target as a hand step stores it: a running total on the cup scale.
fn water_target(g: f32) -> StepTarget {
    StepTarget::new(Target {
        mode: TargetMode::Total,
        g,
        on: DeviceRole::CupScale,
    })
}

/// Migrate one old step, or say why it can't be converted faithfully.
fn migrate_step_typed(v: &Value, id: String) -> Result<RecipeStep, DecodeError> {
    let map = v
        .as_object()
        .ok_or_else(|| DecodeError("step: not an object".into()))?;
    // `BrewStep` reads a missing kind as a pour (`#[serde(default)]`).
    let kind = match get_str(map, "kind")?.as_deref() {
        None | Some("pour") => ManualKind::Pour,
        Some("bloom") => ManualKind::Bloom,
        Some("wait") => ManualKind::Wait,
        Some("steep") => ManualKind::Steep,
        Some("stir") => ManualKind::Stir,
        Some("press") => ManualKind::Press,
        Some("drawdown") => ManualKind::Drawdown,
        Some("other") => ManualKind::Instruction,
        Some(other) => return Err(DecodeError(format!("kind {other:?}"))),
    };
    let target_g = get_f32(map, "targetWaterG")?;
    // A fractional duration (the web editor's number field takes 30.5,
    // #930) rounds to whole seconds, so the step keeps its timer; the value
    // as stored is kept under the step's `legacyFields`.
    let (duration_s, fractional) = match map.get("durationS").filter(|v| !v.is_null()) {
        None => (None, None),
        Some(v) => match integer(v) {
            Some(n) => (
                Some(u32::try_from(n).map_err(|_| DecodeError("durationS: out of range".into()))?),
                None,
            ),
            None => {
                let f = v
                    .as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0 && f.round() <= f64::from(u32::MAX))
                    .ok_or_else(|| DecodeError("durationS: not a duration".into()))?;
                // Whole, non-negative and in range, checked just above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let s = f.round() as u32;
                (Some(s), Some(v.clone()))
            }
        },
    };
    let advance = match get_str(map, "advance")?.as_deref() {
        None | Some("auto") => StepAdvance::Auto,
        Some("manual") => StepAdvance::Manual,
        Some(other) => return Err(DecodeError(format!("advance {other:?}"))),
    };
    Ok(RecipeStep {
        id,
        label: get_str(map, "label")?,
        prep: None,
        kind: StepKind::Manual(ManualStep {
            kind,
            body: None,
            target: target_g.map(water_target),
            contents: target_g.map(|_| Contents::Water),
            duration_s,
            advance,
            vessel_id: None,
            pour_settings: None,
        }),
        extra: {
            let mut extra = leftover(map, OLD_STEP_KEYS, NEW_STEP_KEYS);
            if let Some(v) = fractional
                && let Value::Object(kept) = extra
                    .entry(LEGACY_FIELDS_KEY)
                    .or_insert_with(|| Value::Object(Map::new()))
            {
                kept.insert("durationS".into(), v);
            }
            extra
        },
    })
}

/// Migrate one old step. Never fails: a step that can't be converted
/// faithfully is kept whole under `legacy` in a [`LEGACY_STEP_KIND`] Unknown
/// hand step, shown as an instruction with its label.
#[must_use]
pub fn migrate_step(v: &Value, recipe_id: &str, index: usize) -> RecipeStep {
    let id = migrated_step_id(recipe_id, index);
    migrate_step_typed(v, id.clone()).unwrap_or_else(|_| {
        let label = v
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Step");
        let mut obj = Map::new();
        obj.insert("id".into(), Value::String(id.clone()));
        obj.insert("group".into(), Value::String("hand".into()));
        obj.insert("label".into(), Value::String(label.to_owned()));
        obj.insert("kind".into(), Value::String(LEGACY_STEP_KIND.into()));
        obj.insert("legacy".into(), v.clone());
        RecipeStep::from_value(Value::Object(obj), &id)
    })
}

/// Migrate one old-shape recipe (§8). `Err` means its envelope can't be read
/// (no string `id` or `name`, a missing or non-finite dose or water, a
/// missing timestamp): the caller keeps the old JSON as an opaque row.
///
/// # Errors
/// A [`DecodeError`] naming the field.
pub fn migrate_recipe(v: &Value, ctx: MigrateCtx) -> Result<RecipeDoc, DecodeError> {
    let map = v
        .as_object()
        .ok_or_else(|| DecodeError("recipe: not an object".into()))?;
    let id = req_str(map, "id")?;
    let water_g = req_f32(map, "waterG")?;
    let old_steps = match map.get("steps") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err(DecodeError("steps: not a list".into())),
    };
    let steps = if old_steps.is_empty() {
        // The session ran a step-less recipe as one implicit pour to the
        // water (`BrewSessionMonitor::new`); it is now explicit.
        vec![RecipeStep {
            id: migrated_step_id(&id, 0),
            label: None,
            prep: None,
            kind: StepKind::Manual(ManualStep {
                kind: ManualKind::Pour,
                target: Some(water_target(water_g)),
                contents: Some(Contents::Water),
                ..ManualStep::default()
            }),
            extra: Map::new(),
        }]
    } else {
        old_steps
            .iter()
            .enumerate()
            .map(|(i, s)| migrate_step(s, &id, i))
            .collect()
    };
    let brew = HandBrew {
        method: req_str(map, "method")?,
        dose_g: req_f32(map, "doseG")?,
        water: HandWater::new(YieldTarget::Grams(water_g)),
        temp_c: get_f32(map, "tempC")?,
        extra: Map::new(),
    };
    Ok(RecipeDoc {
        v: RECIPE_DOC_V,
        requires: Vec::new(),
        name: req_str(map, "name")?,
        steps,
        brew: Some(brew),
        usually: Usually::default(),
        weigh_on: DeviceRole::default(),
        grinder_settings: Vec::new(),
        icon: None,
        pin_rank: ctx.pin_rank,
        drinker: None,
        notes: get_str(map, "notes")?,
        credit: get_str(map, "credit")?,
        source_url: get_str(map, "sourceUrl")?,
        provenance: None,
        created_at: req_i64(map, "createdAt")?,
        updated_at: req_i64(map, "updatedAt")?,
        last_used_at: ctx.last_used_at,
        deleted_at: get_i64(map, "deletedAt")?,
        extra: leftover(map, OLD_KEYS, RecipeDoc::KEYS),
        id,
    })
}

fn is_favourite(v: &Value) -> bool {
    v.get("favourite").and_then(Value::as_bool) == Some(true)
}

/// Pin ranks for the favourites among `rows`, in today's list order: most
/// recently updated first, then by id. Both shells get the same ranks for
/// the same rows, whatever order they stored them in.
fn pin_ranks(rows: &[&Value]) -> BTreeMap<String, u32> {
    let mut favs: Vec<(i64, &str)> = rows
        .iter()
        .filter(|v| is_favourite(v))
        .filter_map(|v| {
            let id = v.get("id")?.as_str()?;
            Some((v.get("updatedAt").and_then(integer).unwrap_or(0), id))
        })
        .collect();
    favs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    favs.dedup_by(|a, b| a.1 == b.1);
    (0u32..)
        .zip(favs)
        .map(|(rank, (_, id))| (id.to_owned(), rank))
        .collect()
}

/// Each pointer's `lastUsedAt`: `now` minus its method's rank, methods in
/// the presets' order, then any other method by name. A recipe two methods
/// point at keeps the most recent.
fn pointer_times(pointers: &BTreeMap<String, String>, now: i64) -> BTreeMap<String, i64> {
    let order: Vec<String> = brew_method_presets().into_iter().map(|p| p.id).collect();
    let mut methods: Vec<(&String, &String)> = pointers.iter().collect();
    methods.sort_by_key(|(m, _)| {
        (
            order.iter().position(|o| o == *m).unwrap_or(order.len()),
            (*m).clone(),
        )
    });
    let mut out = BTreeMap::new();
    for (rank, (_, id)) in (0i64..).zip(methods) {
        out.entry(id.clone()).or_insert(now - rank);
    }
    out
}

fn as_list(v: Option<Value>, what: &str) -> Result<Option<Vec<Value>>, String> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => Ok(Some(items)),
        Some(_) => Err(format!("{what}: not a list")),
    }
}

/// Migrate old-shape rows: each one a recipe, or kept opaque. Their pin
/// ranks start at `first_rank`, after any the library already holds.
fn migrate_rows(
    rows: Vec<Value>,
    times: &BTreeMap<String, i64>,
    first_rank: u32,
    notes: &mut StoreLoadNotes,
) -> Vec<(usize, RecipeEntry)> {
    let refs: Vec<&Value> = rows.iter().collect();
    let ranks: BTreeMap<String, u32> = pin_ranks(&refs)
        .into_iter()
        .map(|(id, rank)| (id, rank.saturating_add(first_rank)))
        .collect();
    rows.into_iter()
        .enumerate()
        .map(|(i, v)| {
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let ctx = MigrateCtx {
                pin_rank: ranks.get(id).copied(),
                last_used_at: times.get(id).copied(),
            };
            let entry = match migrate_recipe(&v, ctx) {
                Ok(doc) => {
                    notes.migrated += 1;
                    RecipeEntry::Doc(Box::new(doc))
                }
                Err(_) => RecipeEntry::Opaque(v),
            };
            (i, entry)
        })
        .collect()
}

/// Read stored rows in place: a row with a `v` is the new shape; any other
/// is an old-shape `BrewRecipe` and migrates, with pointer times `times`.
fn load_rows(
    rows: Vec<Value>,
    times: &BTreeMap<String, i64>,
    notes: &mut StoreLoadNotes,
) -> Vec<RecipeEntry> {
    let (new, old): (Indexed, Indexed) = rows
        .into_iter()
        .enumerate()
        .partition(|(_, v)| v.get("v").is_some());
    let (old_idx, old_rows): (Vec<usize>, Vec<Value>) = old.into_iter().unzip();
    // Old rows restored into the new store (#930) pin after the library's
    // own pins, so no two recipes share a rank.
    let first_rank = new
        .iter()
        .filter_map(|(_, v)| v.get("pinRank").and_then(integer))
        .filter_map(|r| u32::try_from(r).ok())
        .max()
        .map_or(0, |r| r.saturating_add(1));
    let mut all: Vec<(usize, RecipeEntry)> = new
        .into_iter()
        .map(|(i, v)| (i, RecipeEntry::from_value(v)))
        .collect();
    all.extend(
        migrate_rows(old_rows, times, first_rank, notes)
            .into_iter()
            .map(|(j, e)| (old_idx[j], e)),
    );
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, e)| e).collect()
}

/// Read a shell's recipe store (§8). See the module docs.
///
/// # Errors
/// When a store that exists isn't a JSON list: the shell's corrupt-store
/// path keeps the file aside, as it does today.
pub fn recipe_store_load(input: StoreLoadInput) -> Result<StoreLoadOutput, String> {
    let mut notes = StoreLoadNotes::default();
    let mut builtin_last_used_at = BTreeMap::new();
    let new_rows = as_list(input.new_recipes, "newRecipes")?;
    let (library, write_new) = if let Some(rows) = new_rows {
        let original = Value::Array(rows.clone());
        let library = load_rows(rows, &BTreeMap::new(), &mut notes);
        // What would be written, read back from its text (so an f32 reads
        // as written, not widened), against what is stored, numbers by value.
        let written: Value =
            serde_json::from_str(&written_text(&library)?).map_err(|e| e.to_string())?;
        let changed = !json_value_eq(&written, &original);
        (library, changed)
    } else if let Some(rows) = as_list(input.old_recipes, "oldRecipes")? {
        // The legacy cleanup, as `migrate_recipe_library`: drop untouched
        // "… classic" starters and stored built-in copies, and repoint a
        // pointer at one to the method's built-in (or drop it).
        let mut kept = Vec::with_capacity(rows.len());
        for v in rows {
            let id = v.get("id").and_then(Value::as_str).map(str::to_owned);
            // Only a starter with nothing but `BrewRecipe`'s own keys: one
            // with any other key carries something to keep.
            let only_old_keys = v
                .as_object()
                .is_some_and(|m| m.keys().all(|k| OLD_KEYS.contains(&k.as_str())));
            let legacy = only_old_keys
                && serde_json::from_value::<BrewRecipe>(v.clone())
                    .is_ok_and(|r| is_legacy_default_recipe(&r));
            match id {
                Some(id) if is_builtin_recipe(&id) || legacy => notes.dropped_ids.push(id),
                _ => kept.push(v),
            }
        }
        let pointers: BTreeMap<String, String> = input
            .pointers
            .into_iter()
            .filter_map(|(method, id)| {
                if notes.dropped_ids.contains(&id) && !is_builtin_recipe(&id) {
                    default_builtin_recipe_id(&method).map(|b| (method, b.to_owned()))
                } else {
                    Some((method, id))
                }
            })
            .collect();
        let times = pointer_times(&pointers, input.now);
        for (id, t) in &times {
            if is_builtin_recipe(id) {
                builtin_last_used_at.insert(id.clone(), *t);
            }
        }
        (load_rows(kept, &times, &mut notes), true)
    } else {
        (Vec::new(), false)
    };
    notes.opaque = u32::try_from(
        library
            .iter()
            .filter(|e| matches!(e, RecipeEntry::Opaque(_)))
            .count(),
    )
    .unwrap_or(u32::MAX);
    Ok(StoreLoadOutput {
        library,
        write_new,
        builtin_last_used_at,
        notes,
    })
}

fn written_text(library: &[RecipeEntry]) -> Result<String, String> {
    serde_json::to_string(library).map_err(|e| e.to_string())
}

/// JSON-bridged [`recipe_store_load`]: a [`StoreLoadInput`] JSON in, a
/// [`StoreLoadOutput`] JSON out. Reached through
/// [`recipe_call`](crate::recipe_call).
///
/// # Errors
/// Malformed input, or a store that isn't a list.
pub fn recipe_store_load_json(input_json: &str) -> Result<String, String> {
    let input: StoreLoadInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_store_load(input)?).map_err(|e| e.to_string())
}

/// The old `BrewRecipe` a recipe stands for, when it is exactly what the
/// migration makes of one: a hand brew in grams whose steps are all hand
/// steps that `BrewStep` can hold (water targets as running totals on the
/// cup scale, no body, vessel, prep or unknown keys). Today's shells still
/// read built-ins as `BrewRecipe`, so [`builtin_brew_recipes`] is this
/// projection of the new `builtin.json`; a test proves it gives today's
/// file exactly.
///
/// [`builtin_brew_recipes`]: crate::builtin_brew_recipes
#[must_use]
pub fn legacy_brew_recipe(doc: &RecipeDoc) -> Option<BrewRecipe> {
    let brew = doc.brew.as_ref()?;
    let HandWaterTarget::Mass(YieldTarget::Grams(water_g)) = brew.water.target else {
        return None;
    };
    let plain = brew.extra.is_empty()
        && brew.water.extra.is_empty()
        && brew.water.ratio_ml_per_g.is_none()
        && doc.extra.is_empty()
        && doc.requires.is_empty()
        && doc.usually == Usually::default()
        && doc.grinder_settings.is_empty()
        && doc.icon.is_none()
        && doc.weigh_on == DeviceRole::CupScale
        && doc.drinker.is_none()
        && doc.provenance.is_none();
    if !plain {
        return None;
    }
    let mut ids = HashSet::new();
    let steps = doc
        .steps
        .iter()
        .map(|s| {
            let StepKind::Manual(m) = &s.kind else {
                return None;
            };
            if s.prep.is_some()
                || !s.extra.is_empty()
                || m.body.is_some()
                || m.vessel_id.is_some()
                || m.pour_settings.is_some()
                || !ids.insert(s.id.as_str())
            {
                return None;
            }
            let target_water_g = match (&m.target, &m.contents) {
                (None, None) => None,
                (Some(t), None | Some(Contents::Water))
                    if t.target.mode == TargetMode::Total
                        && t.target.on == DeviceRole::CupScale
                        && t.extra.is_empty() =>
                {
                    Some(t.target.g)
                }
                _ => return None,
            };
            let kind = match m.kind {
                ManualKind::Bloom => BrewStepKind::Bloom,
                ManualKind::Pour => BrewStepKind::Pour,
                ManualKind::Wait => BrewStepKind::Wait,
                ManualKind::Steep => BrewStepKind::Steep,
                ManualKind::Stir => BrewStepKind::Stir,
                ManualKind::Press => BrewStepKind::Press,
                ManualKind::Drawdown => BrewStepKind::Drawdown,
                ManualKind::Instruction => BrewStepKind::Other,
                ManualKind::Add => return None,
            };
            Some(BrewStep {
                kind,
                label: s.label.clone(),
                target_water_g,
                duration_s: m.duration_s.map(u64::from),
                advance: m.advance,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(BrewRecipe {
        id: doc.id.clone(),
        name: doc.name.clone(),
        method: brew.method.clone(),
        dose_g: brew.dose_g,
        water_g,
        temp_c: brew.temp_c,
        steps,
        notes: doc.notes.clone(),
        favourite: doc.pin_rank.is_some(),
        created_at: doc.created_at,
        updated_at: doc.updated_at,
        deleted_at: doc.deleted_at,
        credit: doc.credit.clone(),
        source_url: doc.source_url.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn load(input: Value) -> Value {
        serde_json::from_str(&recipe_store_load_json(&input.to_string()).unwrap()).unwrap()
    }

    fn old_v60() -> Value {
        json!({
            "id": "recipe:a", "name": "Mine", "method": "pourover", "doseG": 15.0, "waterG": 250.0,
            "tempC": 96.0, "favourite": true, "createdAt": 1, "updatedAt": 2,
            "steps": [
                {"kind": "bloom", "label": "Swirl", "targetWaterG": 50.0, "durationS": 45, "advance": "auto"},
                {"kind": "other", "label": "Rinse the paper", "advance": "manual"}
            ]
        })
    }

    #[test]
    fn integer_reads_whole_floats_in_the_exact_range_only() {
        assert_eq!(integer(&json!(2)), Some(2));
        assert_eq!(integer(&json!(2.0)), Some(2));
        assert_eq!(integer(&json!(-3.0)), Some(-3));
        assert_eq!(integer(&json!(8.9e15)), Some(8_900_000_000_000_000));
        assert_eq!(integer(&json!(9.0e15)), None);
        assert_eq!(integer(&json!(1.0e300)), None);
        assert_eq!(integer(&json!(2.5)), None);
        assert_eq!(integer(&json!("2")), None);
    }

    #[test]
    fn a_guided_brew_migrates_with_every_number() {
        let out = load(
            json!({"oldRecipes": [old_v60()], "pointers": {"pourover": "recipe:a"}, "now": 1000}),
        );
        assert_eq!(out["writeNew"], true);
        let doc = &out["library"][0];
        assert_eq!(doc["v"], 1);
        assert_eq!(
            doc["brew"],
            json!({"method": "pourover", "doseG": 15.0,
            "water": {"mode": "grams", "value": 250.0}, "tempC": 96.0})
        );
        assert_eq!(doc["pinRank"], 0);
        assert_eq!(doc["lastUsedAt"], 1000);
        let s0 = &doc["steps"][0];
        assert_eq!(s0["id"], migrated_step_id("recipe:a", 0));
        assert_eq!(s0["kind"], "bloom");
        assert_eq!(
            s0["target"],
            json!({"mode": "total", "g": 50.0, "on": "cupScale"})
        );
        assert_eq!(s0["contents"], "water");
        assert_eq!(s0["durationS"], 45);
        assert_eq!(doc["steps"][1]["kind"], "instruction");
        assert_eq!(doc["steps"][1]["advance"], "manual");
        assert_eq!(doc["steps"][1]["target"], Value::Null);
    }

    #[test]
    fn loading_the_result_again_changes_nothing() {
        let first = load(json!({"oldRecipes": [old_v60()], "now": 5}));
        let again = load(json!({"newRecipes": first["library"], "now": 99}));
        assert_eq!(again["library"], first["library"]);
        assert_eq!(again["writeNew"], false);
    }

    #[test]
    fn the_new_store_wins_over_the_old_one() {
        let first = load(json!({"oldRecipes": [old_v60()], "now": 5}));
        let out = load(json!({"newRecipes": first["library"], "oldRecipes": [], "now": 5}));
        assert_eq!(out["library"], first["library"]);
    }

    #[test]
    fn a_step_less_recipe_gets_an_explicit_pour_to_its_water() {
        let mut r = old_v60();
        r["steps"] = json!([]);
        let doc = &load(json!({"oldRecipes": [r]}))["library"][0];
        assert_eq!(doc["steps"].as_array().unwrap().len(), 1);
        assert_eq!(doc["steps"][0]["kind"], "pour");
        assert_eq!(doc["steps"][0]["target"]["g"], 250.0);
    }

    #[test]
    fn a_fractional_duration_rounds_and_keeps_what_was_stored() {
        let mut v60 = old_v60();
        v60["steps"][0]["durationS"] = json!(30.5);
        v60["steps"][1]["durationS"] = json!(44.999_999);
        v60["steps"][1]["legacyFields"] = json!({"x": 1});
        let out = load(json!({"oldRecipes": [v60]}));
        let steps = &out["library"][0]["steps"];
        assert_eq!(steps[0]["kind"], "bloom");
        assert_eq!(steps[0]["durationS"], 31);
        assert_eq!(steps[0]["legacyFields"], json!({"durationS": 30.5}));
        assert_eq!(steps[1]["durationS"], 45);
        assert_eq!(
            steps[1]["legacyFields"],
            json!({"legacyFields": {"x": 1}, "durationS": 44.999_999})
        );
        for bad in [json!(-1.5), json!(1e12), json!("30")] {
            let mut v = old_v60();
            v["steps"][0]["durationS"] = bad.clone();
            let out = load(json!({"oldRecipes": [v]}));
            assert_eq!(
                out["library"][0]["steps"][0]["kind"], LEGACY_STEP_KIND,
                "{bad}"
            );
        }
    }

    #[test]
    fn nothing_unreadable_is_dropped() {
        let broken = json!({"id": "recipe:b", "name": "No dose", "method": "v60", "waterG": 200.0,
            "createdAt": 1, "updatedAt": 1});
        let mut odd = old_v60();
        odd["steps"][1] = json!({"kind": "swirl", "durationS": 2.5, "label": "Swirl it"});
        odd["future"] = json!({"x": 1});
        odd["brew"] = json!("clash");
        let out = load(json!({"oldRecipes": [broken.clone(), odd]}));
        assert_eq!(out["library"][0], broken);
        assert_eq!(out["notes"]["opaque"], 1);
        let doc = &out["library"][1];
        assert_eq!(doc["future"], json!({"x": 1}));
        assert_eq!(doc["legacyFields"], json!({"brew": "clash"}));
        let step = &doc["steps"][1];
        assert_eq!(step["kind"], LEGACY_STEP_KIND);
        assert_eq!(step["group"], "hand");
        assert_eq!(step["label"], "Swirl it");
        assert_eq!(
            step["legacy"],
            json!({"kind": "swirl", "durationS": 2.5, "label": "Swirl it"})
        );
    }

    #[test]
    fn starters_and_built_in_copies_are_dropped_and_pointers_repointed() {
        let starter = json!({"id": "recipe:s", "name": "V60 classic", "method": "pourover",
        "doseG": 15.0, "waterG": 250.0, "tempC": 96.0, "createdAt": 1, "updatedAt": 1,
        "steps": [
            {"kind": "bloom", "targetWaterG": 45.0, "durationS": 45, "advance": "auto"},
            {"kind": "pour", "targetWaterG": 150.0, "advance": "auto"},
            {"kind": "wait", "durationS": 30, "advance": "auto"},
            {"kind": "pour", "targetWaterG": 250.0, "advance": "auto"},
            {"kind": "drawdown", "advance": "manual"}
        ]});
        let copy = json!({"id": "builtin:hoffmann-moka", "name": "x", "method": "moka",
            "doseG": 1.0, "waterG": 1.0, "createdAt": 0, "updatedAt": 0});
        let out = load(json!({"oldRecipes": [starter, copy, old_v60()],
            "pointers": {"pourover": "recipe:s", "aeropress": "recipe:a"}, "now": 100}));
        assert_eq!(
            out["notes"]["droppedIds"],
            json!(["recipe:s", "builtin:hoffmann-moka"])
        );
        assert_eq!(out["library"].as_array().unwrap().len(), 1);
        // pourover ranks before aeropress in the presets.
        assert_eq!(
            out["builtinLastUsedAt"],
            json!({"builtin:hoffmann-1-cup-v60": 100})
        );
        assert_eq!(out["library"][0]["lastUsedAt"], 99);
    }

    #[test]
    fn a_starter_with_a_key_of_its_own_is_kept() {
        let starter = json!({"id": "recipe:s", "name": "Clever classic", "method": "clever",
        "doseG": 18.0, "waterG": 300.0, "tempC": 94.0, "createdAt": 1, "updatedAt": 1,
        "steps": [
            {"kind": "pour", "targetWaterG": 300.0, "advance": "auto"},
            {"kind": "steep", "durationS": 150, "advance": "auto"},
            {"kind": "drawdown", "advance": "manual"}
        ]});
        assert_eq!(
            load(json!({"oldRecipes": [starter.clone()]}))["notes"]["droppedIds"],
            json!(["recipe:s"])
        );
        let mut own = starter;
        own["photo"] = json!("a.jpg");
        let out = load(json!({"oldRecipes": [own]}));
        assert_eq!(out["notes"]["droppedIds"], json!([]));
        assert_eq!(out["library"][0]["photo"], "a.jpg");
    }

    #[test]
    fn a_new_shape_row_in_the_old_store_is_read_as_it_is() {
        let first = load(json!({"oldRecipes": [old_v60()]}));
        let out = load(json!({"oldRecipes": first["library"]}));
        assert_eq!(out["library"], first["library"]);
        assert_eq!(out["notes"]["migrated"], 0);
    }

    #[test]
    fn favourites_rank_most_recent_first_whatever_the_stored_order() {
        let mk = |id: &str, updated: i64, fav: bool| {
            let mut r = old_v60();
            r["id"] = json!(id);
            r["updatedAt"] = json!(updated);
            r["favourite"] = json!(fav);
            r
        };
        let rows = [
            mk("recipe:1", 10, true),
            mk("recipe:2", 30, true),
            mk("recipe:3", 20, false),
            mk("recipe:4", 30, true),
        ];
        let a = load(json!({"oldRecipes": rows}));
        let mut rev = rows.to_vec();
        rev.reverse();
        let b = load(json!({"oldRecipes": rev}));
        let rank = |out: &Value, id: &str| {
            out["library"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["id"] == id)
                .unwrap()["pinRank"]
                .clone()
        };
        for out in [&a, &b] {
            assert_eq!(rank(out, "recipe:2"), 0);
            assert_eq!(rank(out, "recipe:4"), 1);
            assert_eq!(rank(out, "recipe:1"), 2);
            assert_eq!(rank(out, "recipe:3"), Value::Null);
        }
    }

    #[test]
    fn old_rows_in_the_new_store_migrate_in_place() {
        let first = load(json!({"oldRecipes": [old_v60()]}));
        let mut rows = first["library"].as_array().unwrap().clone();
        let mut other = old_v60();
        other["id"] = json!("recipe:restored");
        rows.insert(0, other);
        let out = load(json!({"newRecipes": rows}));
        assert_eq!(out["writeNew"], true);
        assert_eq!(out["library"][0]["id"], "recipe:restored");
        assert_eq!(out["library"][0]["v"], 1);
        assert_eq!(out["library"][1], first["library"][0]);
    }

    #[test]
    fn old_rows_restored_into_the_new_store_pin_after_its_pins() {
        let mut fav = old_v60();
        fav["favourite"] = json!(true);
        let mut library = Vec::new();
        for (id, rank) in [
            ("recipe:a", json!(0)),
            ("recipe:b", json!(4)),
            ("recipe:c", json!(null)),
        ] {
            let mut doc = load(json!({"oldRecipes": [fav.clone()]}))["library"][0].clone();
            doc["id"] = json!(id);
            doc["pinRank"] = rank;
            library.push(doc);
        }
        let mut restored = Vec::new();
        for (id, at) in [("recipe:r1", 5), ("recipe:r2", 9)] {
            let mut row = fav.clone();
            row["id"] = json!(id);
            row["updatedAt"] = json!(at);
            restored.push(row);
        }
        let rows: Vec<Value> = restored.into_iter().chain(library).collect();
        let out = load(json!({"newRecipes": rows}));
        let rank = |id: &str| {
            out["library"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["id"] == id)
                .unwrap()["pinRank"]
                .clone()
        };
        // The newest restored row first, after the library's highest rank.
        assert_eq!(rank("recipe:r2"), 5);
        assert_eq!(rank("recipe:r1"), 6);
        assert_eq!(rank("recipe:a"), 0);
        assert_eq!(rank("recipe:b"), 4);
        // With no pins in the library they start at 0, as before.
        let mut alone = fav;
        alone["id"] = json!("recipe:r3");
        let out = load(json!({"newRecipes": [alone]}));
        assert_eq!(out["library"][0]["pinRank"], 0);
    }

    #[test]
    fn a_store_that_is_not_a_list_is_refused() {
        assert!(recipe_store_load_json(r#"{"newRecipes": {"a": 1}}"#).is_err());
        assert!(recipe_store_load_json(r#"{"oldRecipes": "oops"}"#).is_err());
        let empty = load(json!({}));
        assert_eq!(empty["library"], json!([]));
        assert_eq!(empty["writeNew"], false);
    }

    /// Every field `BrewRecipe` can't hold makes the projection refuse, so a
    /// shell that still writes `BrewRecipe` can never be handed a recipe it
    /// would save back without that field.
    #[test]
    fn the_projection_refuses_what_brew_recipe_cannot_hold() {
        let doc = migrate_recipe(&old_v60(), MigrateCtx::default()).unwrap();
        let base = serde_json::to_value(RecipeEntry::Doc(Box::new(doc))).unwrap();
        let project = |v: &Value| match RecipeDoc::from_value(v.clone()) {
            Ok(d) => legacy_brew_recipe(&d),
            Err(e) => panic!("not a recipe ({e:?}): {v}"),
        };
        assert!(project(&base).is_some());
        let step0 = "/steps/0";
        type Change = Box<dyn Fn(&mut Value)>;
        let cases: Vec<(&str, Change)> = vec![
            (
                "brew extra",
                Box::new(|v| v["brew"]["grindNote"] = json!("fine")),
            ),
            (
                "water extra",
                Box::new(|v| v["brew"]["water"]["unit"] = json!("oz")),
            ),
            ("doc extra", Box::new(|v| v["colour"] = json!("teal"))),
            (
                "usually",
                Box::new(|v| v["usually"] = json!({"grinderId": "grinder:a"})),
            ),
            (
                "grinder settings",
                Box::new(|v| {
                    v["grinderSettings"] = json!([{"grinderModel": "m", "settings": {"a": 1}}])
                }),
            ),
            ("icon", Box::new(|v| v["icon"] = json!("cup"))),
            (
                "drinker",
                Box::new(|v| v["drinker"] = json!("Sample Person")),
            ),
            (
                "provenance",
                Box::new(|v| v["provenance"] = json!({"type": "template", "slug": "x"})),
            ),
            (
                "step prep",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["prep"] = json!("Rinse")),
            ),
            (
                "step extra",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["colour"] = json!("teal")),
            ),
            (
                "step body",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["body"] = json!("Slowly")),
            ),
            (
                "step vessel",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["vesselId"] = json!("vessel:a")),
            ),
            (
                "target not a running total",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["target"]["mode"] = json!("add")),
            ),
            (
                "target on another scale",
                Box::new(move |v| {
                    v.pointer_mut(step0).unwrap()["target"]["on"] = json!("doseScale")
                }),
            ),
            (
                "target extra",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["target"]["tolerance"] = json!(2)),
            ),
            (
                "not water",
                Box::new(move |v| v.pointer_mut(step0).unwrap()["contents"] = json!("milk")),
            ),
        ];
        // A water volume per gram is read only on import: set it on the doc.
        let mut doc = migrate_recipe(&old_v60(), MigrateCtx::default()).unwrap();
        doc.brew.as_mut().unwrap().water.ratio_ml_per_g = Some(16.0);
        assert!(
            legacy_brew_recipe(&doc).is_none(),
            "projected despite a water ratio"
        );
        // So are pour settings.
        let mut doc = migrate_recipe(&old_v60(), MigrateCtx::default()).unwrap();
        let StepKind::Manual(m) = &mut doc.steps[0].kind else {
            panic!("a hand step")
        };
        m.pour_settings = Some(crate::recipe::PourSettings {
            volume_ml: None,
            temp_c: Some(90.0),
            pattern: None,
            flow_ml_per_sec: None,
            agitate_before: None,
            agitate_after: None,
            bypass: None,
            extra: Map::new(),
        });
        assert!(
            legacy_brew_recipe(&doc).is_none(),
            "projected despite pour settings"
        );
        // And a repeated step id (a decode repairs one, so set it here).
        let mut doc = migrate_recipe(&old_v60(), MigrateCtx::default()).unwrap();
        doc.steps[1].id = doc.steps[0].id.clone();
        assert!(
            legacy_brew_recipe(&doc).is_none(),
            "projected despite duplicate ids"
        );
        for (what, change) in cases {
            let mut v = base.clone();
            change(&mut v);
            assert!(project(&v).is_none(), "projected despite {what}: {v}");
        }
    }

    #[test]
    fn the_projection_inverts_the_migration() {
        let doc = migrate_recipe(
            &old_v60(),
            MigrateCtx {
                pin_rank: Some(0),
                last_used_at: None,
            },
        )
        .unwrap();
        let back = legacy_brew_recipe(&doc).unwrap();
        let expected: BrewRecipe = serde_json::from_value(old_v60()).unwrap();
        assert_eq!(back, expected);
    }
}
