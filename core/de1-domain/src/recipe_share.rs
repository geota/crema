//! The Crema share file (recipes-unified §7.3, Core A.15): one recipe as
//! `<name>.crema-recipe.json`,
//! `{ format: "crema.recipe", version: 1, recipe, profiles, refs }`.
//!
//! - **recipe**: the stored document, unknown steps and fields included,
//!   without what is this device's own (pin, last used, deleted).
//! - **profiles**: the custom profiles its Shot steps use, each as
//!   `{ id, profile }` with the profile in community v2 (the profile file's
//!   encoding). Built-in profiles go by id.
//! - **refs**: the grinder and vessels it names, `{ id, name, … }`, so the
//!   reader can match its own by name. Those ids mean something in the file
//!   only (`grinder`, `vessel:1`): this library's own stay home, and a
//!   grinder or vessel that is no longer in it isn't named.
//!
//! The reader is `recipe_import_preview` (`recipe_import::sources::crema`).
//! `version` changes only for a breaking change; a reader that sees a higher
//! one refuses the file, "Needs a newer Crema" (Ext F7).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use typeshare::typeshare;

use crate::crema_profile::{CremaProfile, ProfileSource};
use crate::recipe_import::{ImportContainer, ImportGrinder};

/// The share file's `format`.
pub const CREMA_RECIPE_FORMAT: &str = "crema.recipe";

/// The share file's `version`: changes only for a breaking change.
pub const CREMA_RECIPE_VERSION: u32 = 1;

/// What a reader says of a file from a newer Crema.
pub const NEEDS_NEWER_CREMA: &str = "Needs a newer Crema";

/// Top-level keys that are this device's own, left out of the file.
/// `drinker` ("For") is often a person's name: it stays home.
/// `importSource` is the whole file this recipe was imported from, with
/// whatever the source app put in it (a decaid `context.drinkerName`); it
/// stays for re-import here, and the share carries attribution only through
/// the recipe's own credit, source link and `provenance: imported`.
const LOCAL_KEYS: &[&str] = &[
    "lastUsedAt",
    "deletedAt",
    "pinRank",
    "drinker",
    "importSource",
];

/// Provenance kinds that still mean something on another device: a
/// template slug and an import format. The rest name this device's runs,
/// shots and recipes (or come from a newer Crema), so they are dropped.
const SHARED_PROVENANCE: &[&str] = &["template", "imported"];

/// The longest file-name stem.
const STEM_MAX: usize = 60;

/// What [`recipe_export_plan`] gives the shell to write.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPlan {
    /// `<name>.crema-recipe.json`.
    pub file_name: String,
    /// The format's name for the share sheet.
    pub label: String,
    /// The file's text, UTF-8 JSON.
    pub text: String,
}

/// `name` as a file-name stem: no path or reserved characters, at most
/// [`STEM_MAX`] characters, "recipe" when nothing is left.
pub(crate) fn stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let joined = words.join(" ");
    let trimmed: String = joined.trim_matches('.').chars().take(STEM_MAX).collect();
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        "recipe".into()
    } else {
        trimmed.into()
    }
}

/// The share file for the stored recipe `doc`, embedding the custom profiles
/// from `profiles` that its Shot steps use, and naming the grinder and
/// vessels from `grinders` and `containers` it uses.
///
/// # Errors
/// `doc` isn't a JSON object, or a profile fails to encode.
pub fn recipe_export_plan(
    doc: &Value,
    profiles: &[CremaProfile],
    grinders: &[ImportGrinder],
    containers: &[ImportContainer],
) -> Result<ExportPlan, String> {
    let file = share_file(doc, profiles, grinders, containers)?;
    let name = file["recipe"]["name"].as_str().unwrap_or_default();
    Ok(ExportPlan {
        file_name: format!("{}.crema-recipe.json", stem(name)),
        label: "Crema format".into(),
        text: serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?,
    })
}

/// The share file's content ([`recipe_export_plan`]).
pub(crate) fn share_file(
    doc: &Value,
    profiles: &[CremaProfile],
    grinders: &[ImportGrinder],
    containers: &[ImportContainer],
) -> Result<Value, String> {
    let mut recipe = doc.as_object().ok_or("A recipe is an object")?.clone();
    for k in LOCAL_KEYS {
        recipe.remove(*k);
    }
    let shared = |p: &Value| {
        p.get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| SHARED_PROVENANCE.contains(&t))
    };
    if recipe
        .get("provenance")
        .is_some_and(|p| !p.is_null() && !shared(p))
    {
        recipe.insert("provenance".into(), Value::Null);
    }
    let steps = recipe
        .get("steps")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut used: Vec<&str> = steps
        .iter()
        .filter(|s| s["kind"] == "shot")
        .filter_map(crate::recipe_import::crema_profile_id)
        .collect();
    used.sort_unstable();
    used.dedup();
    let mut embedded = Vec::new();
    for id in used {
        if let Some(p) = profiles
            .iter()
            .find(|p| p.id == id && p.source == ProfileSource::Custom)
        {
            let v2 = crate::profile_file::export_profile_file(std::slice::from_ref(p))
                .map_err(|e| e.to_string())?;
            let v2: Value = serde_json::from_str(&v2).map_err(|e| e.to_string())?;
            embedded.push(json!({"id": id, "profile": v2}));
        }
    }
    let mut grinder_refs = Vec::new();
    if let Some(Value::Object(usually)) = recipe.get_mut("usually")
        && let Some(id) = usually.get_mut("grinderId")
    {
        let own = grinders.iter().find(|g| Some(g.id.as_str()) == id.as_str());
        *id = own.map_or(Value::Null, |g| {
            grinder_refs.push(json!({"id": "grinder", "name": g.name, "presetId": g.preset_id}));
            json!("grinder")
        });
    }
    let mut container_refs: Vec<Value> = Vec::new();
    let mut vessels: BTreeMap<&str, String> = BTreeMap::new();
    if let Some(Value::Array(steps)) = recipe.get_mut("steps") {
        for step in steps.iter_mut().filter_map(Value::as_object_mut) {
            let Some(id) = step.get_mut("vesselId") else {
                continue;
            };
            let own = containers
                .iter()
                .find(|c| Some(c.id.as_str()) == id.as_str());
            *id = own.map_or(Value::Null, |c| {
                let at = vessels.len() + 1;
                json!(vessels.entry(&c.id).or_insert_with(|| {
                    let token = format!("vessel:{at}");
                    container_refs.push(
                        json!({"id": token, "name": c.name, "emptyWeightG": c.empty_weight_g}),
                    );
                    token
                }))
            });
        }
    }
    Ok(json!({
        "format": CREMA_RECIPE_FORMAT,
        "version": CREMA_RECIPE_VERSION,
        "recipe": recipe,
        "profiles": embedded,
        "refs": {"grinders": grinder_refs, "containers": container_refs},
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExportInput {
    pub doc: Value,
    #[serde(default)]
    pub profiles: Vec<CremaProfile>,
    #[serde(default)]
    pub grinders: Vec<ImportGrinder>,
    #[serde(default)]
    pub containers: Vec<ImportContainer>,
}

/// [`recipe_export_plan`] over JSON: `{ doc, profiles?, grinders?,
/// containers? }` in, an [`ExportPlan`] out.
///
/// # Errors
/// Malformed input, or what [`recipe_export_plan`] refuses.
pub fn recipe_export_plan_json(input: &str) -> Result<String, String> {
    let i: ExportInput = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let plan = recipe_export_plan(&i.doc, &i.profiles, &i.grinders, &i.containers)?;
    serde_json::to_string(&plan).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_is_a_safe_stem() {
        assert_eq!(stem("Flat white"), "Flat white");
        assert_eq!(stem("a/b\\c:d"), "a b c d");
        assert_eq!(stem("  ..  "), "recipe");
        assert_eq!(stem(""), "recipe");
        assert_eq!(stem(&"x".repeat(80)).len(), STEM_MAX);
    }

    #[test]
    fn local_fields_stay_home() {
        let doc = json!({"v": 1, "id": "recipe:a", "name": "Cup", "pinRank": 1, "lastUsedAt": 2,
            "deletedAt": null, "future": {"kept": true}, "steps": []});
        let plan = recipe_export_plan(&doc, &[], &[], &[]).unwrap();
        assert_eq!(plan.file_name, "Cup.crema-recipe.json");
        assert_eq!(plan.label, "Crema format");
        let file: Value = serde_json::from_str(&plan.text).unwrap();
        assert_eq!(file["format"], CREMA_RECIPE_FORMAT);
        assert_eq!(file["version"], 1);
        let r = file["recipe"].as_object().unwrap();
        assert!(
            !r.contains_key("pinRank")
                && !r.contains_key("lastUsedAt")
                && !r.contains_key("deletedAt")
        );
        assert_eq!(r["future"], json!({"kept": true}));
        assert_eq!(file["refs"], json!({"grinders": [], "containers": []}));
    }

    #[test]
    fn the_drinker_and_local_provenance_stay_home() {
        for (kind, key) in [
            ("fromShot", "shotId"),
            ("fromRun", "runId"),
            ("duplicate", "id"),
            ("newer", "x"),
        ] {
            let doc = json!({"v": 1, "id": "recipe:a", "name": "Cup", "drinker": "Example Person",
                "importSource": {"context": {"drinkerName": "Example Person"}},
                "credit": "Example Author", "sourceUrl": "https://example.com/cup",
                "provenance": {"type": kind, key: "shot:0001"}, "steps": []});
            let plan = recipe_export_plan(&doc, &[], &[], &[]).unwrap();
            assert!(!plan.text.contains("Example Person"), "{kind}");
            assert!(!plan.text.contains("shot:0001"), "{kind}");
            let file: Value = serde_json::from_str(&plan.text).unwrap();
            let r = &file["recipe"];
            assert!(
                r.get("drinker").is_none() && r["provenance"].is_null(),
                "{kind}"
            );
            assert_eq!(r["credit"], "Example Author");
            assert_eq!(r["sourceUrl"], "https://example.com/cup");
        }
    }

    #[test]
    fn a_template_or_import_provenance_travels() {
        for p in [
            json!({"type": "template", "slug": "flat-white"}),
            json!({"type": "imported", "format": "decenza"}),
        ] {
            let doc =
                json!({"v": 1, "id": "recipe:a", "name": "Cup", "provenance": p, "steps": []});
            let file: Value =
                serde_json::from_str(&recipe_export_plan(&doc, &[], &[], &[]).unwrap().text)
                    .unwrap();
            assert_eq!(file["recipe"]["provenance"], p);
        }
    }

    #[test]
    fn a_non_object_is_refused() {
        assert!(recipe_export_plan(&json!([]), &[], &[], &[]).is_err());
        assert!(recipe_export_plan_json(&json!({"doc": {}, "x": 1}).to_string()).is_err());
    }
}
