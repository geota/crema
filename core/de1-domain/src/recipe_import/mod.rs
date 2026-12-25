//! Pure preview/apply for foreign recipe files (§7.3). No command, selected
//! recipe, or current machine setting is changed by an import.

mod fit;
mod rows;
mod sources;

pub(crate) use rows::unusable_line;
pub use rows::{ImportChoice, ImportOption, ImportRow, ImportRowKind};

pub(crate) use sources::crema_profile_id;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use typeshare::typeshare;

use crate::crema_profile::{CremaProfile, ProfileSource, to_wire};
use crate::recipe::{RecipeDoc, RecipeEntry, StepKind, migrated_step_id};
use crate::recipe_view::{ViewUnits, recipe_doc_summary};

/// An imported profile reference with no content match or explicit local choice.
/// Not a profile id; the editor can replace it with a real profile.
pub(crate) const UNRESOLVED_PROFILE_ID: &str = "import:unresolved-profile";

/// Foreign profile references may only have a title, or carry a frozen copy.
#[derive(Debug, Clone)]
struct ProfileRef {
    name: String,
    embedded: Option<CremaProfile>,
    /// The Shot steps that use it name this id (a Crema share file); `None`
    /// = every Shot step (the outside formats have one profile).
    source_id: Option<String>,
    /// The embedded profile's fingerprint as the file has it, before it is
    /// fitted to the editor's ranges ([`fit`]): a profile Crema already has
    /// (a built-in tea at 105 °C) still matches it.
    fingerprint: Option<String>,
    /// What fitting it changed, said when it is added as a new profile.
    changed: Vec<ImportRow>,
}

impl ProfileRef {
    fn new(name: &str, embedded: Option<CremaProfile>, source_id: Option<&str>) -> Self {
        Self {
            name: name.to_owned(),
            fingerprint: embedded.as_ref().map(import_profile_fingerprint),
            embedded,
            source_id: source_id.map(str::to_owned),
            changed: Vec::new(),
        }
    }
}

/// A normalized reference and the source values that depend on it.
#[derive(Debug, Clone)]
struct Reference {
    name: Option<String>,
    qualifier: Option<String>,
    weight_g: Option<f32>,
    step: Option<usize>,
    settings: Value,
}

impl Reference {
    fn coffee(name: &str, roaster: Option<&str>) -> Self {
        Self {
            name: Some(name.into()),
            qualifier: roaster.map(str::to_owned),
            weight_g: None,
            step: None,
            settings: Value::Null,
        }
    }
    fn grinder(preset: Option<&str>, name: Option<&str>, settings: Value) -> Self {
        Self {
            name: name.map(str::to_owned),
            qualifier: preset.map(str::to_owned),
            weight_g: None,
            step: None,
            settings,
        }
    }
    fn container(step: usize, name: &str, weight_g: Option<f32>) -> Self {
        Self {
            name: Some(name.into()),
            qualifier: None,
            weight_g,
            step: Some(step),
            settings: Value::Null,
        }
    }
}

#[derive(Debug, Clone)]
struct Draft {
    format: String,
    name: String,
    source: Value,
    steps: Vec<Value>,
    brew: Value,
    notes: Option<String>,
    drinker: Option<String>,
    /// In the order the steps use them. Only a Crema share file has several.
    profiles: Vec<ProfileRef>,
    coffee: Option<Reference>,
    grinder: Option<Reference>,
    grind: Option<String>,
    containers: Vec<Reference>,
    /// In the file's order, each tag once.
    requires: Vec<String>,
    required: HashSet<String>,
    /// What an outside file says of the drink, as the preview shows it.
    facts: Vec<ImportRow>,
    /// What doesn't come along.
    left_out: Vec<ImportRow>,
    /// The values moved inside the editors' ranges ([`fit`]).
    changed: Vec<ImportRow>,
    /// The steps from a newer Crema, by number and name: kept as they are,
    /// skipped when it runs.
    newer_steps: Vec<(usize, Option<String>)>,
    /// Grinder settings by model, carried as they are (a Crema share file).
    grinder_settings: Vec<Value>,
    /// Other top-level recipe fields, carried as they are (a Crema share file).
    extra: serde_json::Map<String, Value>,
    /// A step of a kind this build doesn't know is kept as it is (a Crema
    /// share file).
    steps_may_be_newer: bool,
}

impl Draft {
    fn new(format: &str, name: &str, source: Value) -> Self {
        Self {
            format: format.into(),
            name: name.trim().into(),
            source,
            steps: Vec::new(),
            brew: Value::Null,
            notes: None,
            drinker: None,
            profiles: Vec::new(),
            coffee: None,
            grinder: None,
            grind: None,
            containers: Vec::new(),
            requires: Vec::new(),
            required: HashSet::new(),
            facts: Vec::new(),
            left_out: Vec::new(),
            changed: Vec::new(),
            newer_steps: Vec::new(),
            grinder_settings: Vec::new(),
            extra: serde_json::Map::new(),
            steps_may_be_newer: false,
        }
    }
    /// "Grind: 14 (Example grinder, 80 rpm)".
    fn grind_note(&self) -> Option<String> {
        let grind = self.grind.as_ref()?;
        let name = self.grinder.as_ref().and_then(|g| g.name.clone());
        let rpm = self
            .grinder
            .as_ref()
            .and_then(|g| g.settings["rpm"].as_f64())
            .map(|rpm| format!("{rpm:.0} rpm"));
        let on: Vec<String> = name.into_iter().chain(rpm).collect();
        Some(if on.is_empty() {
            format!("Grind: {grind}")
        } else {
            format!("Grind: {grind} ({})", on.join(", "))
        })
    }
    fn require(&mut self, tag: &str) {
        if self.required.insert(tag.to_owned()) {
            self.requires.push(tag.into());
        }
    }
}

/// Facts supplied by a library snapshot. The existing validation facts are
/// an id-only view; import needs the identifying content as well.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportLibraryFacts {
    pub recipe_names: Vec<String>,
    pub recipe_ids: Vec<String>,
    pub profiles: Vec<CremaProfile>,
    pub coffees: Vec<ImportCoffee>,
    pub grinders: Vec<ImportGrinder>,
    pub containers: Vec<ImportContainer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCoffee {
    pub coffee_key: String,
    pub name: String,
    pub roaster: Option<String>,
    /// The open bags of this coffee. Only an explicit bag choice writes grind.
    #[serde(default)]
    pub bag_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportGrinder {
    pub id: String,
    pub name: String,
    pub preset_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportContainer {
    pub id: String,
    pub name: String,
    pub empty_weight_g: f32,
}

/// A candidate is identified locally, never by an outside app's row id.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportMatch {
    pub key: String,
    pub name: Option<String>,
    pub candidates: Vec<String>,
    /// The recipe needs this reference to run. Other matches are optional.
    pub required: bool,
    /// Default only for a unique content match. A profile's title alone is
    /// never evidence the two profiles are the same.
    pub suggested_id: Option<String>,
}

/// A complete normalized draft plus its proposed local matches. Retaining
/// this snapshot makes apply deterministic even if a caller's UI re-renders.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub format: String,
    /// What kind of file it is, in words: "decaid workflow".
    #[serde(default)]
    pub format_label: String,
    pub name: String,
    pub matches: Vec<ImportMatch>,
    pub clashes: Vec<String>,
    /// What becomes of each thing the file names, for the person to read.
    /// For display only, like `steps`.
    #[serde(default)]
    pub rows: Vec<ImportRow>,
    /// The recipe as a library row shows it; `None` when this build can't
    /// make it.
    #[serde(default)]
    pub summary: Option<crate::RecipeSummary>,
    pub needs_newer_crema: bool,
    pub grind: Option<String>,
    /// Normalized proposed steps for display only. Apply reconstructs them
    /// from the retained source, rather than trusting a modified preview.
    pub steps: Vec<Value>,
    source: String,
    library: ImportLibraryFacts,
}

/// Caller-minted identity and timestamp; no clock or entropy inside apply.
/// The reference map is keyed by `ImportMatch.key`. A null explicitly leaves
/// it unmatched (or creates an embedded profile as a new copy), while an
/// omitted choice accepts only a unique suggestion. The caller must re-preview
/// if the library snapshot changed before these writes are persisted.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportChoices {
    pub recipe_id: String,
    pub now_ms: i64,
    /// A fresh id for each `profile` match, in order; those matched to a
    /// local profile leave theirs unused.
    #[serde(default)]
    pub new_profile_ids: Vec<String>,
    /// Opt-in, specific bag on which to save the source grind.
    pub grind_bag_id: Option<String>,
    #[serde(default)]
    pub references: std::collections::BTreeMap<String, Option<String>>,
}

/// Records to persist together; no active selection or machine writes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub recipes: Vec<RecipeEntry>,
    pub profiles: Vec<CremaProfile>,
    pub writes: Vec<ImportWrite>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ImportWrite {
    Profile {
        id: String,
    },
    Recipe {
        id: String,
    },
    BagGrind {
        bag_id: String,
        grinder_id: String,
        family: String,
        grind: String,
    },
}

pub(crate) fn read_profile(source: &str) -> Result<CremaProfile, String> {
    let obj = serde_json::from_str(source).map_err(|e| e.to_string())?;
    let mut p = crate::profile_file::read_v2(obj).map_err(|e| e.to_string())?;
    p.source = ProfileSource::Custom;
    p.tags.retain(|s| s != "Built-in");
    Ok(p)
}

/// Compare the operational profile, not local profile/segment IDs, title or
/// author. Unlike the upload-cache fingerprint this works across libraries.
#[must_use]
pub fn import_profile_fingerprint(p: &CremaProfile) -> String {
    let mut wire = to_wire(p);
    for step in &mut wire.steps {
        step.name.clear();
    }
    let content = json!({"steps": wire.steps, "preinfuse": wire.preinfuse_step_count,
        "volume": wire.max_total_volume_ml, "tank": wire.tank_temperature,
        "dose": wire.dose, "yield": wire.target_weight, "yieldMode": wire.yield_mode,
        "targetRatio":wire.target_ratio, "beverageType":wire.beverage_type,
        "stopOnWeight":p.stop_on_weight, "autoTare":p.auto_tare});
    crate::firmware_image::sha256_hex(content.to_string().as_bytes())
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn unique_name(name: &str, existing: &[String]) -> String {
    if !existing.iter().any(|s| same(s, name)) {
        return name.into();
    }
    // Each occupied name consumes one candidate, so this loop is bounded.
    for i in 2..=existing.len() + 2 {
        let n = format!("{name} ({i})");
        if !existing.iter().any(|s| same(s, &n)) {
            return n;
        }
    }
    name.into()
}

fn matches(
    key: &str,
    name: Option<String>,
    mut candidates: Vec<String>,
    automatic: bool,
) -> ImportMatch {
    candidates.sort();
    candidates.dedup();
    let suggested_id = if automatic && candidates.len() == 1 {
        candidates.first().cloned()
    } else {
        None
    };
    ImportMatch {
        key: key.into(),
        name,
        candidates,
        required: is_profile_key(key),
        suggested_id,
    }
}

/// The match key of the `i`th profile: `profile`, `profile:2`, …
fn profile_key(i: usize) -> String {
    if i == 0 {
        "profile".into()
    } else {
        format!("profile:{}", i + 1)
    }
}

fn is_profile_key(key: &str) -> bool {
    key == "profile" || key.starts_with("profile:")
}

/// Two containers of one name are the same when their empty weights are this
/// close (the drawing's "within 5 g"): scales and wear differ.
const CONTAINER_WITHIN_G: f32 = 5.0;

/// The key a coffee goes by, as the shells make it: roaster and name, with
/// case and spacing evened out.
fn coffee_key(name: &str, roaster: Option<&str>) -> String {
    let norm = |s: &str| {
        s.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    format!("{}|{}", norm(roaster.unwrap_or_default()), norm(name))
}

fn find_matches(d: &Draft, l: &ImportLibraryFacts) -> Vec<ImportMatch> {
    let mut out = Vec::new();
    let local: Vec<(String, &str)> = if d.profiles.iter().any(|p| p.embedded.is_some()) {
        l.profiles
            .iter()
            .map(|p| (import_profile_fingerprint(p), p.id.as_str()))
            .collect()
    } else {
        Vec::new()
    };
    for (i, p) in d.profiles.iter().enumerate() {
        let fp = p.fingerprint.clone();
        let mut candidates: Vec<String> = local
            .iter()
            .filter(|(local, _)| fp.as_ref() == Some(local))
            .map(|(_, id)| (*id).to_owned())
            .collect();
        let automatic = !candidates.is_empty();
        if fp.is_none() {
            // Without an embedded profile only title matches can be shown;
            // also allow choosing a different installed profile explicitly.
            candidates = l.profiles.iter().map(|p| p.id.clone()).collect();
        }
        out.push(matches(
            &profile_key(i),
            Some(p.name.clone()),
            candidates,
            automatic,
        ));
    }
    if let Some(r) = &d.coffee {
        let candidates = l
            .coffees
            .iter()
            .filter(|c| {
                r.name.as_ref().is_some_and(|n| same(n, &c.name))
                    && same(
                        r.qualifier.as_deref().unwrap_or(""),
                        c.roaster.as_deref().unwrap_or(""),
                    )
            })
            .map(|c| c.coffee_key.clone())
            .collect();
        out.push(matches("coffee", r.name.clone(), candidates, true));
    }
    if let Some(r) = &d.grinder {
        let mut candidates: Vec<String> = l
            .grinders
            .iter()
            .filter(|g| {
                r.qualifier
                    .as_ref()
                    .zip(g.preset_id.as_ref())
                    .is_some_and(|(a, b)| same(a, b))
            })
            .map(|g| g.id.clone())
            .collect();
        if candidates.is_empty() {
            candidates = l
                .grinders
                .iter()
                .filter(|g| r.name.as_ref().is_some_and(|n| same(n, &g.name)))
                .map(|g| g.id.clone())
                .collect();
        }
        let automatic = !candidates.is_empty();
        if !automatic && r.name.is_none() && r.qualifier.is_none() {
            candidates = l.grinders.iter().map(|g| g.id.clone()).collect();
        }
        out.push(matches("grinder", r.name.clone(), candidates, automatic));
    }
    for r in &d.containers {
        let candidates = l
            .containers
            .iter()
            .filter(|c| {
                r.name.as_ref().is_some_and(|n| same(n, &c.name))
                    && r.weight_g
                        .is_none_or(|g| (g - c.empty_weight_g).abs() <= CONTAINER_WITHIN_G)
            })
            .map(|c| c.id.clone())
            .collect();
        out.push(matches(
            &format!("container:{}", r.step.unwrap_or_default()),
            r.name.clone(),
            candidates,
            r.weight_g.is_some(),
        ));
    }
    out
}

/// The most steps an import takes. The editor stops at 20
/// ([`RECIPE_STEP_CAP`](crate::recipe_rules::RECIPE_STEP_CAP)); a longer
/// recipe from a friend still comes in, a file made to fill the app doesn't.
pub const IMPORT_MAX_STEPS: usize = 100;

/// What the import says of a recipe over [`IMPORT_MAX_STEPS`].
pub const TOO_MANY_STEPS: &str = "This recipe has too many steps to import";

fn parse_source(original: &str, units: &ViewUnits) -> Result<Draft, String> {
    if original.len() > IMPORT_MAX_BYTES {
        return Err(TOO_LARGE.to_owned());
    }
    let mut draft = read_source(original, units)?;
    if draft.steps.len() > IMPORT_MAX_STEPS {
        return Err(TOO_MANY_STEPS.to_owned());
    }
    fit::fit_draft(&mut draft, units);
    if !fits(&draft) {
        return Err("This recipe has parts Crema can\u{2019}t read".into());
    }
    Ok(draft)
}

/// Whether the recipe model holds `d`, so that a preview never shows a recipe
/// the import then refuses. One that asks for a newer Crema is kept whole; a
/// Crema file may have steps of a newer one (kept, and skipped when run), but
/// a step of a known kind is read in full or the file is refused, as for
/// every step of the outside formats.
fn fits(d: &Draft) -> bool {
    !d.requires.is_empty()
        || typed(d).is_some_and(|doc| {
            doc.steps.iter().all(|s| {
                !matches!(s.kind, StepKind::Unknown(_)) || (d.steps_may_be_newer && s.is_newer())
            })
        })
}

/// `d` as the recipe model holds it, with no id or references of its own yet.
fn typed(d: &Draft) -> Option<Box<RecipeDoc>> {
    if !d.requires.is_empty() {
        return None;
    }
    let mut raw = d.extra.clone();
    if let Value::Object(own) = json!({"v":1,"id":"recipe:import","name":d.name,"steps":d.steps,
        "brew":d.brew,"grinderSettings":d.grinder_settings,"createdAt":0,"updatedAt":0})
    {
        raw.extend(own);
    }
    match RecipeEntry::from_value(Value::Object(raw)) {
        RecipeEntry::Doc(doc) => Some(doc),
        RecipeEntry::Opaque(_) => None,
    }
}

fn read_source(original: &str, units: &ViewUnits) -> Result<Draft, String> {
    let source = original.trim_start_matches('\u{feff}').trim();
    if source.starts_with('{') {
        let v: Value = serde_json::from_str(source).map_err(|e| e.to_string())?;
        if v.get("format").and_then(Value::as_str) == Some(crate::recipe_share::CREMA_RECIPE_FORMAT)
        {
            sources::crema(&v)
        } else if v.get("profileTitle").is_some() && v.get("id").is_some() {
            sources::decenza(&v, units)
        } else if v.get("profile").is_some()
            && (v.get("steamSettings").is_some() || v.get("context").is_some())
        {
            sources::decaid(&v, units)
        } else if v.get("pours").is_some() && v.get("dose_g").is_some() {
            sources::xbloom(&v)
        } else {
            Err("Unrecognized recipe format".into())
        }
    } else {
        let mut draft = sources::dsx2(source)?;
        draft.source = json!(original);
        Ok(draft)
    }
}

/// The largest file a recipe import reads: one recipe, its profiles and
/// refs fit in far less. It comes from outside, so it is capped before parsing.
pub const IMPORT_MAX_BYTES: usize = 1024 * 1024;

/// What the import says of a file over [`IMPORT_MAX_BYTES`].
pub const TOO_LARGE: &str = "This file is too large to be a recipe";

/// What a shell needs to turn a file away before it reads it whole.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeFileLimits {
    /// The largest file a recipe import reads, bytes.
    pub max_bytes: u32,
    /// What to say of a larger one.
    pub too_large: String,
}

/// [`RecipeFileLimits`] as JSON.
#[must_use]
pub fn recipe_file_limits_json() -> String {
    json!(RecipeFileLimits {
        max_bytes: u32::try_from(IMPORT_MAX_BYTES).unwrap_or(u32::MAX),
        too_large: TOO_LARGE.into(),
    })
    .to_string()
}

/// Parse one foreign file. Every error refuses the file, with no partial
/// result and no write plan. Format discrimination uses the real source keys.
///
/// # Errors
/// The file is malformed, unsupported or does not describe a complete recipe.
pub fn recipe_import_preview(
    bytes: &[u8],
    library: &ImportLibraryFacts,
) -> Result<ImportPreview, String> {
    recipe_import_preview_in(bytes, library, &ViewUnits::default())
}

/// [`recipe_import_preview`] with its rows in the person's units.
///
/// # Errors
/// As [`recipe_import_preview`].
pub fn recipe_import_preview_in(
    bytes: &[u8],
    library: &ImportLibraryFacts,
    units: &ViewUnits,
) -> Result<ImportPreview, String> {
    let original = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let draft = parse_source(original, units)?;
    let name = unique_name(&draft.name, &library.recipe_names);
    let clashes = if name == draft.name {
        Vec::new()
    } else {
        vec![draft.name.clone()]
    };
    let matches = find_matches(&draft, library);
    Ok(ImportPreview {
        format: draft.format.clone(),
        format_label: rows::format_label(&draft.format).to_owned(),
        rows: rows::import_rows(&draft, &name, library, &matches, units),
        summary: typed(&draft).map(|doc| recipe_doc_summary(&doc, units)),
        matches,
        clashes,
        needs_newer_crema: !draft.requires.is_empty(),
        grind: draft.grind,
        steps: draft.steps,
        name,
        source: original.into(),
        library: library.clone(),
    })
}

/// The profiles the Crema share file `text` embeds and uses, by the id its
/// steps have for each, as an import reads them.
///
/// # Errors
/// What the import would say: it refuses the file.
pub(crate) fn crema_file_profiles(text: &str) -> Result<Vec<(String, CremaProfile)>, String> {
    let draft = parse_source(text, &ViewUnits::default())?;
    Ok(draft
        .profiles
        .into_iter()
        .filter_map(|p| Some((p.source_id?, p.embedded?)))
        .collect())
}

fn selected<'a>(
    key: &str,
    matches: &'a [ImportMatch],
    choices: &'a ImportChoices,
) -> Result<Option<&'a str>, String> {
    let Some(m) = matches.iter().find(|m| m.key == key) else {
        return Ok(None);
    };
    match choices.references.get(key) {
        Some(None) => Ok(None),
        Some(Some(id)) if m.candidates.contains(id) => Ok(Some(id)),
        Some(Some(_)) => Err(format!("Unknown choice for {key}")),
        None => Ok(m.suggested_id.as_deref()),
    }
}

/// Apply preview choices into a pure save plan. No selection or activation.
///
/// # Errors
/// Invalid selection or missing identity for a new embedded profile.
pub fn recipe_import_apply(
    preview: &ImportPreview,
    choices: &ImportChoices,
) -> Result<ImportResult, String> {
    let d = parse_source(&preview.source, &ViewUnits::default())?;
    let library = &preview.library;
    let matches = find_matches(&d, library);
    if !choices
        .recipe_id
        .strip_prefix("recipe:")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|u| u.get_version_num() == 7))
    {
        return Err("A fresh recipe UUID v7 is needed".into());
    }
    if library.recipe_ids.contains(&choices.recipe_id) {
        return Err("Recipe id already exists".into());
    }
    if choices
        .references
        .keys()
        .any(|k| !matches.iter().any(|m| m.key == *k))
    {
        return Err("Unknown reference choice".into());
    }
    let mut steps = d.steps.clone();
    let mut profiles: Vec<CremaProfile> = Vec::new();
    // The file's id of each profile, and the one here. Filled in after the
    // loop, so an id from the file is never mistaken for one just written.
    let mut relinked = Vec::new();
    for (i, p) in d.profiles.iter().enumerate() {
        let key = profile_key(i);
        let (profile_id, profile_name) = if let Some(id) = selected(&key, &matches, choices)? {
            let local = library
                .profiles
                .iter()
                .find(|p| p.id == id)
                .ok_or("Profile choice no longer exists")?;
            (id.to_owned(), local.name.clone())
        } else if let Some(embedded) = &p.embedded {
            if !choices.references.contains_key(&key)
                && matches
                    .iter()
                    .any(|m| m.key == key && !m.candidates.is_empty())
            {
                return Err("Choose an existing or new profile".into());
            }
            let id = choices
                .new_profile_ids
                .get(i)
                .filter(|id| uuid::Uuid::parse_str(id).is_ok_and(|u| u.get_version_num() == 7))
                .ok_or("A fresh profile UUID v7 is needed")?;
            let taken = || library.profiles.iter().chain(&profiles);
            if taken().any(|p| p.id == *id) {
                return Err("Profile id already exists".into());
            }
            let mut p = embedded.clone();
            p.id.clone_from(id);
            p.name = unique_name(
                &p.name,
                &taken().map(|p| p.name.clone()).collect::<Vec<_>>(),
            );
            let name = p.name.clone();
            profiles.push(p);
            (id.clone(), name)
        } else {
            (UNRESOLVED_PROFILE_ID.into(), p.name.clone())
        };
        relinked.push((p.source_id.as_deref(), profile_id, profile_name));
    }
    for step in steps.iter_mut().filter(|s| s["kind"] == "shot") {
        let from = sources::crema_profile_id(step).map(str::to_owned);
        let Some((_, id, name)) = relinked
            .iter()
            .find(|(source, ..)| source.is_none() || *source == from.as_deref())
        else {
            continue;
        };
        let choice = &mut step["profile"];
        let (id_key, name_key) = if choice["type"] == "beanProfile" {
            ("fallbackId", "fallbackName")
        } else {
            ("id", "name")
        };
        choice[id_key] = json!(id);
        choice[name_key] = json!(name);
    }
    let mut usually = json!({});
    if let Some(id) = selected("coffee", &matches, choices)?
        && let Some(c) = library.coffees.iter().find(|c| c.coffee_key == id)
    {
        usually["coffee"] = json!({"coffeeKey":id, "name":c.name, "roaster":c.roaster});
    } else if !choices.references.contains_key("coffee")
        && let Some((name, r)) = d.coffee.as_ref().and_then(|r| Some((r.name.as_ref()?, r)))
    {
        // No bag of it is open: it is still what the drink is usually made
        // with, and matches when there is one.
        usually["coffee"] = json!({"coffeeKey":coffee_key(name, r.qualifier.as_deref()),
            "name":name, "roaster":r.qualifier});
    }
    let mut grinder_settings = d.grinder_settings.clone();
    let grinder_id = selected("grinder", &matches, choices)?;
    if let Some(id) = grinder_id
        && let (Some(g), Some(r)) = (library.grinders.iter().find(|g| g.id == id), &d.grinder)
    {
        usually["grinderId"] = json!(id);
        if let Some(preset) = &g.preset_id
            && r.settings.as_object().is_some_and(|s| !s.is_empty())
        {
            grinder_settings.push(json!({"grinderModel":preset, "settings":r.settings}));
        }
    }
    for (i, step) in steps.iter_mut().enumerate() {
        step["id"] = json!(migrated_step_id(&choices.recipe_id, i));
        if let Some(id) = selected(&format!("container:{i}"), &matches, choices)? {
            step["vesselId"] = json!(id);
        }
    }
    // Grind lives on the bag (drinks/50 §3): unless it goes to one, it is kept
    // in the notes.
    let notes = match d.grind_note() {
        Some(grind) if choices.grind_bag_id.is_none() => Some(match &d.notes {
            Some(notes) => format!("{notes}\n{grind}"),
            None => grind,
        }),
        _ => d.notes.clone(),
    };
    let fixed = json!({"v":1,"id":choices.recipe_id,"name":unique_name(&d.name,&library.recipe_names),
        "steps":steps,"brew":d.brew,"usually":usually,"grinderSettings":grinder_settings,
        "requires":d.requires,"notes":notes,"drinker":d.drinker,"createdAt":choices.now_ms,"updatedAt":choices.now_ms,
        "provenance":{"type":"imported","format":d.format},"importSource":d.source});
    let mut raw = d.extra.clone();
    if let Value::Object(fixed) = fixed {
        raw.extend(fixed);
    }
    let recipe = RecipeEntry::from_value(Value::Object(raw));
    let mut writes: Vec<_> = profiles
        .iter()
        .map(|p| ImportWrite::Profile { id: p.id.clone() })
        .collect();
    writes.push(ImportWrite::Recipe {
        id: choices.recipe_id.clone(),
    });
    if let Some(bag_id) = &choices.grind_bag_id {
        let grind = d.grind.ok_or("The source has no grind")?;
        let grinder_id = grinder_id.ok_or("Choose a grinder for the saved grind")?;
        let bag_coffee = library
            .coffees
            .iter()
            .find(|c| c.bag_ids.contains(bag_id))
            .ok_or("Choose an open bag")?;
        if d.coffee.is_some()
            && selected("coffee", &matches, choices)? != Some(bag_coffee.coffee_key.as_str())
        {
            return Err("The grind bag does not match the chosen coffee".into());
        }
        writes.push(ImportWrite::BagGrind {
            bag_id: bag_id.clone(),
            grinder_id: grinder_id.into(),
            family: d.brew["method"].as_str().unwrap_or("espresso").into(),
            grind,
        });
    }
    Ok(ImportResult {
        recipes: vec![recipe],
        profiles,
        writes,
    })
}

/// JSON bridge: UTF-8 file content in `text`, local library snapshot in `library`.
/// # Errors
/// Malformed request or foreign file.
pub fn recipe_import_preview_json(input: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Input {
        text: String,
        #[serde(default)]
        library: ImportLibraryFacts,
        #[serde(default)]
        units: ViewUnits,
    }
    let i: Input = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let preview = recipe_import_preview_in(i.text.as_bytes(), &i.library, &i.units)?;
    serde_json::to_string(&preview).map_err(|e| e.to_string())
}

/// JSON bridge: preview and explicit choices in, pure write plan out.
/// # Errors
/// Malformed request or invalid choice.
pub fn recipe_import_apply_json(input: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Input {
        preview: ImportPreview,
        choices: ImportChoices,
    }
    let i: Input = serde_json::from_str(input).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_import_apply(&i.preview, &i.choices)?).map_err(|e| e.to_string())
}

/// Import arbitrary UTF-8 foreign documents. The nightly target and stable
/// corpus runner share this pure entry point: accepted documents must apply
/// deterministically, and unsupported required semantics remain opaque. The
/// recipe then goes out in every share format, and each file reads back.
#[doc(hidden)]
pub fn fuzz_import(data: &[u8]) {
    let library = ImportLibraryFacts::default();
    let Ok(preview) = recipe_import_preview(data, &library) else {
        return;
    };
    let choices = ImportChoices {
        recipe_id: "recipe:01910f80-7a3b-7c54-b2d1-23a4f8e9cd00".into(),
        new_profile_ids: (0..IMPORT_MAX_STEPS)
            .map(|i| format!("01910f80-7a3b-7c54-b2d1-{i:012x}"))
            .collect(),
        now_ms: 1790000000000,
        grind_bag_id: None,
        references: Default::default(),
    };
    let result = recipe_import_apply(&preview, &choices)
        .expect("an accepted preview applies with fresh ids");
    let repeated = recipe_import_apply(&preview, &choices).expect("repeat apply");
    assert_eq!(
        serde_json::to_string(&result).expect("serialize recipe"),
        serde_json::to_string(&repeated).expect("serialize repeated recipe")
    );
    assert_eq!(result.recipes.len(), 1);
    assert_eq!(result.writes.len(), 1 + result.profiles.len());
    if preview.needs_newer_crema {
        assert!(matches!(result.recipes[0], RecipeEntry::Opaque(_)));
    }
    let doc = serde_json::to_value(&result.recipes[0]).expect("serialize recipe");
    let shared = crate::recipe_share_formats(&doc, &result.profiles, &[], &[]);
    for row in shared.expect("a stored recipe is shared").formats {
        if let Some(file) = row.file.filter(|f| f.text.len() <= IMPORT_MAX_BYTES) {
            recipe_import_preview(file.text.as_bytes(), &library)
                .unwrap_or_else(|e| panic!("{}: {e}", row.format));
        }
    }
}
