//! The web shell's bridge between the unified library and the screens that
//! still read and write `BrewRecipe` (recipes-unified §8, R10).
//!
//! From R10 the web stores the unified library (`crema.recipes.v1`), but the
//! editor stays on `BrewRecipe` until R11 moves it to [`recipe_edit`]. These
//! functions keep that editor working on the new store without losing
//! anything: a recipe is offered to it only when [`legacy_brew_recipe`] can
//! express all of it, and a save from it is migrated back with what the
//! projection can't carry (its pin rank and `lastUsedAt`). Deleted with the
//! `BrewRecipe` editor (R11).
//!
//! [`recipe_edit`]: crate::recipe_edit
//! [`legacy_brew_recipe`]: crate::legacy_brew_recipe

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::brew::BrewRecipe;
use crate::brew_builtin::{copy_credit, copy_name};
use crate::recipe::{RecipeDoc, RecipeEntry};
use crate::recipe_store::{MigrateCtx, legacy_brew_recipe, migrate_recipe};
use crate::recipe_view::icon_name;

/// `recipe_legacy_views`' input: the library's rows.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewsInput {
    rows: Vec<Value>,
}

/// One stored row as today's screens read it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LegacyRow {
    id: Option<String>,
    name: Option<String>,
    /// The hand brew's method, when it has one.
    method: Option<String>,
    /// The icon it was given, as [`crate::RecipeSummary::icon`].
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// The row as a `BrewRecipe`, or `None` when it can't be shown whole.
    recipe: Option<BrewRecipe>,
    pin_rank: Option<u32>,
    last_used_at: Option<i64>,
    updated_at: Option<i64>,
    deleted_at: Option<i64>,
    /// A row this build keeps opaque.
    opaque: bool,
    /// What its card says: "Needs a newer Crema". Only for an opaque row.
    #[serde(skip_serializing_if = "Option::is_none")]
    unusable: Option<&'static str>,
}

/// Each row as today's screens read it, in order. `recipe` is `null` for a
/// row they can't show whole (an opaque row, or a recipe with anything
/// `BrewRecipe` can't hold). Such a row stays stored and is never offered to
/// the old editor, so it can't be saved back without its fields.
///
/// # Errors
/// Malformed input.
pub fn recipe_legacy_views_json(input_json: &str) -> Result<String, String> {
    let input: ViewsInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let out: Vec<LegacyRow> = input
        .rows
        .into_iter()
        .map(|row| match RecipeEntry::from_value(row) {
            RecipeEntry::Doc(doc) => LegacyRow {
                id: Some(doc.id.clone()),
                name: Some(doc.name.clone()),
                method: doc.brew.as_ref().map(|b| b.method.clone()),
                icon: icon_name(&doc),
                recipe: legacy_brew_recipe(&doc),
                pin_rank: doc.pin_rank,
                last_used_at: doc.last_used_at,
                updated_at: Some(doc.updated_at),
                deleted_at: doc.deleted_at,
                opaque: false,
                unusable: None,
            },
            RecipeEntry::Opaque(v) => {
                let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
                let n = |k: &str| v.get(k).and_then(Value::as_i64);
                LegacyRow {
                    id: s("id"),
                    name: s("name"),
                    method: None,
                    icon: None,
                    recipe: None,
                    pin_rank: None,
                    last_used_at: None,
                    updated_at: n("updatedAt"),
                    deleted_at: n("deletedAt"),
                    opaque: true,
                    unusable: Some(crate::recipe_import::unusable_line(&v)),
                }
            }
        })
        .collect();
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// `recipe_from_legacy`'s input.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FromLegacyInput {
    /// The `BrewRecipe` the old editor saved.
    recipe: Value,
    /// The stored row it edits; `None` for a new recipe.
    #[serde(default)]
    base: Option<Value>,
    /// The rank a recipe newly marked favourite takes: one after the
    /// library's last pin.
    #[serde(default)]
    next_pin_rank: u32,
}

/// The stored row for a `BrewRecipe` saved by the old editor: migrated as
/// the store migration would, keeping the base row's pin rank (while it is
/// still a favourite) and `lastUsedAt`.
///
/// # Errors
/// Malformed input; a base that isn't a recipe this build reads, or that
/// the old editor couldn't have shown whole (saving over it would drop
/// fields); a recipe the migration can't read.
pub fn recipe_from_legacy_json(input_json: &str) -> Result<String, String> {
    let input: FromLegacyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let base = match input.base {
        None => None,
        Some(row) => {
            let doc = RecipeDoc::from_value(row).map_err(|e| format!("base: {e:?}"))?;
            if legacy_brew_recipe(&doc).is_none() {
                return Err("base: not editable as a BrewRecipe".to_owned());
            }
            Some(doc)
        }
    };
    if let Some(b) = &base {
        let id = input.recipe.get("id").and_then(Value::as_str);
        if id != Some(b.id.as_str()) {
            return Err("recipe: id differs from its base".to_owned());
        }
    }
    let favourite = input.recipe.get("favourite").and_then(Value::as_bool) == Some(true);
    let ctx = MigrateCtx {
        pin_rank: favourite.then(|| {
            base.as_ref()
                .and_then(|b| b.pin_rank)
                .unwrap_or(input.next_pin_rank)
        }),
        last_used_at: base.as_ref().and_then(|b| b.last_used_at),
    };
    let doc = migrate_recipe(&input.recipe, ctx).map_err(|e| format!("recipe: {e:?}"))?;
    serde_json::to_string(&RecipeEntry::Doc(Box::new(doc))).map_err(|e| e.to_string())
}

/// `recipe_row_set`'s input: top-level times to set on one stored row.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RowSetInput {
    row: Value,
    #[serde(default)]
    last_used_at: Option<i64>,
    #[serde(default)]
    deleted_at: Option<i64>,
    /// `null` takes the pin off; absent leaves it.
    #[serde(default, deserialize_with = "given")]
    pin_rank: Option<Option<u32>>,
}

/// A key that is there, `null` included.
fn given<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<u32>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// A stored row with `lastUsedAt` (a run, or "Make default"), `pinRank` (its
/// card's star) or `deletedAt` (a tombstone) set, and nothing else changed. A row this build keeps
/// opaque can only be tombstoned: `deletedAt` means the same in every
/// version, and its other keys are written back as they were.
///
/// # Errors
/// Malformed input, or `lastUsedAt` or `pinRank` on an opaque row.
pub fn recipe_row_set_json(input_json: &str) -> Result<String, String> {
    let input: RowSetInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let out = match RecipeEntry::from_value(input.row) {
        RecipeEntry::Doc(mut doc) => {
            if let Some(t) = input.last_used_at {
                doc.last_used_at = Some(t);
            }
            if let Some(t) = input.deleted_at {
                doc.deleted_at = Some(t);
            }
            if let Some(rank) = input.pin_rank {
                doc.pin_rank = rank;
            }
            RecipeEntry::Doc(doc)
        }
        RecipeEntry::Opaque(mut v) => {
            if input.last_used_at.is_some() || input.pin_rank.is_some() {
                return Err("row: opaque, only a tombstone can be set".to_owned());
            }
            if let Some(t) = input.deleted_at {
                let Some(map) = v.as_object_mut() else {
                    return Err("row: not an object".to_owned());
                };
                map.insert("deletedAt".to_owned(), Value::from(t));
            }
            RecipeEntry::Opaque(v)
        }
    };
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// `recipe_row_copy`'s input.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RowCopyInput {
    row: Value,
    id: String,
    now: i64,
}

/// "Duplicate" on a stored row, whatever its steps: [`crate::duplicate_recipe`]'s
/// rule on the whole document. The copy is unpinned and never made.
///
/// # Errors
/// Malformed input, or a row this build can't read.
pub fn recipe_row_copy_json(input_json: &str) -> Result<String, String> {
    let input: RowCopyInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let source = RecipeDoc::from_value(input.row).map_err(|e| format!("row: {e:?}"))?;
    let copy = RecipeDoc {
        id: input.id,
        name: copy_name(&source.name),
        credit: copy_credit(source.credit.as_deref()),
        pin_rank: None,
        created_at: input.now,
        updated_at: input.now,
        last_used_at: None,
        deleted_at: None,
        ..source
    };
    serde_json::to_string(&RecipeEntry::Doc(Box::new(copy))).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn old() -> Value {
        json!({
            "id": "recipe:a", "name": "Sample", "method": "pourover", "doseG": 15.0, "waterG": 250.0,
            "tempC": 94.0, "favourite": false, "createdAt": 1, "updatedAt": 2, "deletedAt": null,
            "steps": [{"kind": "bloom", "targetWaterG": 40.0, "durationS": 30, "advance": "auto"}]
        })
    }

    fn row(old: &Value, pin: Option<u32>, last: Option<i64>) -> Value {
        let doc = migrate_recipe(
            old,
            MigrateCtx {
                pin_rank: pin,
                last_used_at: last,
            },
        )
        .unwrap();
        serde_json::to_value(RecipeEntry::Doc(Box::new(doc))).unwrap()
    }

    fn call(f: fn(&str) -> Result<String, String>, input: Value) -> Result<Value, String> {
        f(&input.to_string()).map(|s| serde_json::from_str(&s).unwrap())
    }

    #[test]
    fn views_show_only_what_brew_recipe_holds_whole() {
        let plain = row(&old(), None, None);
        let mut rich = plain.clone();
        rich["icon"] = json!({"type": "glyph", "name": "flatwhite"});
        let opaque = json!({"id": "recipe:z", "v": 99});
        let out = call(
            recipe_legacy_views_json,
            json!({"rows": [plain, rich, opaque]}),
        )
        .unwrap();
        assert_eq!(out[0]["recipe"]["id"], "recipe:a");
        assert_eq!(out[0]["recipe"]["steps"][0]["targetWaterG"], 40.0);
        assert_eq!(out[0]["method"], "pourover");
        assert_eq!(out[0]["opaque"], false);
        assert!(out[1]["recipe"].is_null());
        assert_eq!(out[1]["id"], "recipe:a");
        assert_eq!(out[1]["icon"], "flatwhite");
        assert!(out[0].get("icon").is_none());
        assert!(out[2]["recipe"].is_null());
        assert_eq!(out[2]["opaque"], true);
        assert_eq!(out[2]["id"], "recipe:z");
    }

    #[test]
    fn a_save_keeps_the_pin_and_last_used() {
        let base = row(&old(), Some(3), Some(77));
        let mut edited = old();
        edited["favourite"] = json!(true);
        edited["name"] = json!("Renamed");
        let out = call(
            recipe_from_legacy_json,
            json!({"recipe": edited, "base": base, "nextPinRank": 9}),
        )
        .unwrap();
        assert_eq!(out["name"], "Renamed");
        assert_eq!(out["pinRank"], 3);
        assert_eq!(out["lastUsedAt"], 77);
        assert_eq!(out["v"], 1);
    }

    #[test]
    fn a_new_favourite_pins_last_and_an_unfavourite_unpins() {
        let mut fav = old();
        fav["favourite"] = json!(true);
        let out = call(
            recipe_from_legacy_json,
            json!({"recipe": fav, "nextPinRank": 4}),
        )
        .unwrap();
        assert_eq!(out["pinRank"], 4);
        let base = row(&old(), Some(1), None);
        let out = call(
            recipe_from_legacy_json,
            json!({"recipe": old(), "base": base, "nextPinRank": 4}),
        )
        .unwrap();
        assert!(out["pinRank"].is_null());
    }

    #[test]
    fn a_save_never_writes_over_what_the_old_editor_could_not_show() {
        let mut rich = row(&old(), None, None);
        rich["drinker"] = json!("Sample Person");
        let err = call(
            recipe_from_legacy_json,
            json!({"recipe": old(), "base": rich}),
        )
        .unwrap_err();
        assert!(err.contains("not editable"), "{err}");
        let err = call(
            recipe_from_legacy_json,
            json!({"recipe": old(), "base": {"id": "recipe:a", "v": 99}}),
        )
        .unwrap_err();
        assert!(err.starts_with("base"), "{err}");
        let mut other = old();
        other["id"] = json!("recipe:b");
        let base = row(&old(), None, None);
        let err = call(
            recipe_from_legacy_json,
            json!({"recipe": other, "base": base}),
        )
        .unwrap_err();
        assert!(err.contains("id differs"), "{err}");
    }

    #[test]
    fn row_set_touches_and_tombstones_and_keeps_the_rest() {
        let mut base = row(&old(), None, None);
        base["colour"] = json!("teal");
        let out = call(recipe_row_set_json, json!({"row": base, "lastUsedAt": 5})).unwrap();
        assert_eq!(out["lastUsedAt"], 5);
        assert_eq!(out["colour"], "teal");
        assert!(out["deletedAt"].is_null());
        let out = call(recipe_row_set_json, json!({"row": out, "deletedAt": 6})).unwrap();
        assert_eq!(out["deletedAt"], 6);
        assert_eq!(out["lastUsedAt"], 5);
    }

    /// X108: a card's star sets the rank, and takes it off again.
    #[test]
    fn row_set_pins_and_unpins_and_keeps_the_rest() {
        let set = |row: &Value, rank: Value| {
            call(recipe_row_set_json, json!({"row": row, "pinRank": rank}))
        };
        let base = row(&old(), None, Some(5));
        let on = set(&base, json!(2)).unwrap();
        assert_eq!(on["pinRank"], 2);
        assert_eq!(on["updatedAt"], base["updatedAt"]);
        let touched = call(recipe_row_set_json, json!({"row": on, "lastUsedAt": 6})).unwrap();
        assert_eq!(touched["pinRank"], 2, "absent leaves it");
        assert_eq!(set(&on, Value::Null).unwrap(), base);
        assert!(set(&json!({"id": "recipe:z", "v": 99}), json!(0)).is_err());
    }

    #[test]
    fn a_row_copy_is_a_new_recipe_with_the_same_steps() {
        let mut source = row(&old(), Some(3), Some(77));
        source["credit"] = json!("Example Author");
        source["colour"] = json!("teal");
        source["deletedAt"] = json!(8);
        let copy = |row: &Value| {
            call(
                recipe_row_copy_json,
                json!({"row": row, "id": "recipe:b", "now": 9}),
            )
        };
        let out = copy(&source).unwrap();
        let mut expected = source.clone();
        expected["id"] = json!("recipe:b");
        expected["name"] = json!("Sample (copy)");
        expected["credit"] = json!("Adapted from Example Author");
        expected["createdAt"] = json!(9);
        expected["updatedAt"] = json!(9);
        for key in ["pinRank", "lastUsedAt", "deletedAt"] {
            assert!(out[key].is_null(), "{key}");
            expected[key] = out[key].clone();
        }
        expected
            .as_object_mut()
            .unwrap()
            .retain(|_, v| !v.is_null());
        let mut whole = out.clone();
        whole.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        assert_eq!(whole, expected);
        // A copy of the copy keeps one "Adapted from".
        assert_eq!(copy(&out).unwrap()["credit"], "Adapted from Example Author");
        assert!(copy(&json!({"id": "recipe:z", "v": 99})).is_err());
    }

    #[test]
    fn an_opaque_row_can_only_be_tombstoned() {
        let opaque = json!({"id": "recipe:z", "v": 99, "future": [1, 2]});
        let out = call(recipe_row_set_json, json!({"row": opaque, "deletedAt": 6})).unwrap();
        assert_eq!(
            out,
            json!({"id": "recipe:z", "v": 99, "future": [1, 2], "deletedAt": 6})
        );
        let err = call(recipe_row_set_json, json!({"row": opaque, "lastUsedAt": 6})).unwrap_err();
        assert!(err.contains("opaque"), "{err}");
        assert!(call(recipe_row_set_json, json!({"row": "text", "deletedAt": 6})).is_err());
    }

    /// The card names the reason; a newer Crema's own row never blames xBloom.
    #[test]
    fn an_opaque_row_says_why_it_cant_be_made() {
        let of = |provenance: Value, v: u32| json!({"id": "recipe:z", "v": v, "requires": ["future"], "provenance": provenance});
        let xbloom = json!({"type": "imported", "format": "xbloom"});
        let rows = [
            of(xbloom.clone(), 1),
            of(json!({"type": "imported", "format": "dsx2"}), 1),
            of(xbloom, 99),
            json!({"id": "recipe:a", "v": 1, "name": "Example", "steps": [], "createdAt": 1, "updatedAt": 1}),
        ];
        let out = call(recipe_legacy_views_json, json!({"rows": rows})).unwrap();
        assert_eq!(
            out[0]["unusable"],
            "Crema can\u{2019}t guide xBloom recipes yet"
        );
        assert_eq!(out[1]["unusable"], "Needs a newer Crema");
        assert_eq!(out[2]["unusable"], "Needs a newer Crema");
        assert_eq!(out[3].get("unusable"), None);
    }
}
