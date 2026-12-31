//! The recipe list views (recipes-unified §5, Core A.13): the order and
//! grouping both shells draw, so they show the same rows.
//!
//! - [`recipe_library_view`]: Library › Recipes. One mixed list, pinned
//!   first in the user's order, then by last made; method chips and a
//!   Built-in chip, with counts; hidden built-ins only when asked.
//! - [`recipe_picker_view`]: the picker's Recipes section. Pinned, then
//!   recent; three rows on the phone with "All recipes ›"; collapsed to
//!   "+ New recipe" with neither. A paired remote lists the hub's menu.
//! - [`recipe_menu`]: the hub's menu for Home Assistant: the pinned recipes
//!   that need the DE1, in pin order, at most 20. [`recipe_hub_menu`] is a
//!   paired remote's: those, then the recent ones.
//!
//! Every view takes the stored rows as they are (opaque JSON, §2.1). A
//! tombstoned row is never listed; an opaque row is listed by the library
//! (it shows "Needs a newer Crema" and can be deleted) and never by the
//! picker or the menu, since it can't run.
//!
//! A built-in is never stored: the shell passes it as a record with the
//! `pinRank` and `lastUsedAt` this device keeps for it, and leaves a hidden
//! one out of the menus' records.
use std::cmp::{Ordering, Reverse};
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::brew_builtin::is_builtin_recipe;
use crate::brew_selection::RecipeSummary;
use crate::container::DeviceRole;
use crate::recipe::{RecipeDoc, RecipeEntry};
use crate::recipe_view::{ViewUnits, recipe_doc_summary};

/// At most this many recipes in the hub's menu.
pub const RECIPE_MENU_MAX: usize = 20;
/// The phone picker's Recipes rows.
pub const PHONE_PICKER_ROWS: usize = 3;

/// One listed row, decoded once.
struct Row {
    entry: RecipeEntry,
    id: String,
    name: String,
}

impl Row {
    fn doc(&self) -> Option<&RecipeDoc> {
        match &self.entry {
            RecipeEntry::Doc(d) => Some(d),
            RecipeEntry::Opaque(_) => None,
        }
    }
    fn builtin(&self) -> bool {
        is_builtin_recipe(&self.id)
    }
    fn method(&self) -> Option<&str> {
        self.doc()?.brew.as_ref().map(|b| b.method.as_str())
    }
    fn pin(&self) -> Option<u32> {
        self.doc()?.pin_rank
    }
    fn last_used(&self) -> Option<i64> {
        self.doc()?.last_used_at
    }
    fn haystack(&self) -> String {
        let mut s = self.name.to_lowercase();
        if let Some(d) = self.doc() {
            for part in [
                self.method(),
                d.notes.as_deref(),
                d.drinker.as_deref(),
                d.credit.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                s.push(' ');
                s.push_str(&part.to_lowercase());
            }
        }
        s
    }
}

/// The live rows (no tombstone, a readable id), decoded.
fn live_rows(records: &[Value]) -> Vec<Row> {
    records
        .iter()
        .filter(|v| v.get("deletedAt").is_none_or(Value::is_null))
        .filter_map(|v| {
            let entry = RecipeEntry::from_value(v.clone());
            if let RecipeEntry::Doc(d) = &entry
                && d.deleted_at.is_some()
            {
                return None;
            }
            let id = entry.id()?.to_owned();
            let name = entry.name().unwrap_or_default().to_owned();
            Some(Row { entry, id, name })
        })
        .collect()
}

/// The one order: pinned by rank, then by last made (newest first), then the
/// never-made by name, the person's own before the built-ins; opaque rows
/// last, by name. Ties fall back to the id.
fn library_order(a: &Row, b: &Row) -> Ordering {
    let class = |r: &Row| match (r.doc().is_some(), r.pin(), r.last_used()) {
        (false, ..) => 3,
        (true, Some(_), _) => 0,
        (true, None, Some(_)) => 1,
        (true, None, None) => 2,
    };
    let unmade_builtin = |r: &Row| class(r) == 2 && r.builtin();
    class(a)
        .cmp(&class(b))
        .then_with(|| a.pin().cmp(&b.pin()))
        .then_with(|| Reverse(a.last_used()).cmp(&Reverse(b.last_used())))
        .then_with(|| unmade_builtin(a).cmp(&unmade_builtin(b)))
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.id.cmp(&b.id))
}

/// The library's selections. Every field is required.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeLibraryQuery {
    /// The search text; blank is no search.
    pub text: String,
    /// A method chip's id, narrowing the list to that method's hand brews.
    pub method: Option<String>,
    /// The Built-in chip: list the built-ins.
    pub show_builtins: bool,
    /// List hidden built-ins too ("Show hidden").
    pub show_hidden: bool,
}

/// One chip.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeChip {
    /// The method id, or `builtin`.
    pub id: String,
    /// What tapping it would show, under the other selections.
    pub count: u32,
    pub selected: bool,
}

/// Library › Recipes as the shells draw it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeLibraryView {
    /// The rows to show, in order.
    pub ids: Vec<String>,
    /// One chip per method with recipes, in list order. The shells label
    /// each method as they do elsewhere.
    pub method_chips: Vec<RecipeChip>,
    /// The Built-in chip.
    pub builtin_chip: RecipeChip,
    /// Hidden built-ins ("Show hidden (n)").
    pub hidden_count: u32,
}

/// Library › Recipes: see the module docs.
#[must_use]
pub fn recipe_library_view(
    records: &[Value],
    hidden: &[String],
    query: &RecipeLibraryQuery,
) -> RecipeLibraryView {
    let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let mut rows = live_rows(records);
    rows.sort_by(library_order);
    let text = query.text.trim().to_lowercase();
    let is_hidden = |r: &Row| r.builtin() && hidden.contains(r.id.as_str());
    let shown_hidden = |r: &Row| !is_hidden(r) || query.show_hidden;
    let matches_text = |r: &Row| text.is_empty() || r.haystack().contains(&text);
    let matches_builtins = |r: &Row| !r.builtin() || query.show_builtins;
    let matches_method = |r: &Row| {
        query
            .method
            .as_deref()
            .is_none_or(|m| r.method() == Some(m))
    };
    let base = |r: &Row| shown_hidden(r) && matches_text(r);

    let ids = rows
        .iter()
        .filter(|r| base(r) && matches_builtins(r) && matches_method(r))
        .map(|r| r.id.clone())
        .collect();
    let mut method_chips: Vec<RecipeChip> = Vec::new();
    for r in rows.iter().filter(|r| base(r) && matches_builtins(r)) {
        let Some(m) = r.method() else { continue };
        match method_chips.iter_mut().find(|c| c.id == m) {
            Some(c) => c.count += 1,
            None => method_chips.push(RecipeChip {
                id: m.to_owned(),
                count: 1,
                selected: query.method.as_deref() == Some(m),
            }),
        }
    }
    let builtin_count = rows
        .iter()
        .filter(|r| r.builtin() && base(r) && matches_method(r))
        .count();
    RecipeLibraryView {
        ids,
        method_chips,
        builtin_chip: RecipeChip {
            id: "builtin".to_owned(),
            count: u32::try_from(builtin_count).unwrap_or(u32::MAX),
            selected: query.show_builtins,
        },
        hidden_count: u32::try_from(rows.iter().filter(|r| is_hidden(r)).count())
            .unwrap_or(u32::MAX),
    }
}

/// Which picker draws the section.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickerLayout {
    Phone,
    Wide,
}

/// Whose recipes the picker lists.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickerRole {
    /// This device's own library.
    Local,
    /// A remote paired to a hub: the hub's menu only (§3.15).
    PairedRemote,
}

/// The picker's Recipes section.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipePickerView {
    /// The rows, in order: library ids, or the hub menu's on a paired remote.
    pub ids: Vec<String>,
    /// "All recipes ›": the library holds more than the rows show.
    pub more: bool,
    /// No pinned or recent recipe: one "+ New recipe" line instead of rows.
    pub collapsed: bool,
    /// The rows are the hub's menu.
    pub from_hub: bool,
}

/// The picker's Recipes section: see the module docs.
#[must_use]
pub fn recipe_picker_view(
    records: &[Value],
    hidden: &[String],
    layout: PickerLayout,
    role: PickerRole,
    hub_menu: &[RecipeSummary],
) -> RecipePickerView {
    if role == PickerRole::PairedRemote {
        return RecipePickerView {
            ids: hub_menu.iter().map(|s| s.id.clone()).collect(),
            more: false,
            collapsed: hub_menu.is_empty(),
            from_hub: true,
        };
    }
    let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let mut rows: Vec<Row> = live_rows(records)
        .into_iter()
        .filter(|r| r.doc().is_some() && !(r.builtin() && hidden.contains(r.id.as_str())))
        .collect();
    rows.sort_by(library_order);
    let mut ids: Vec<String> = rows
        .iter()
        .filter(|r| r.pin().is_some() || r.last_used().is_some())
        .map(|r| r.id.clone())
        .collect();
    let collapsed = ids.is_empty();
    if layout == PickerLayout::Phone {
        ids.truncate(PHONE_PICKER_ROWS);
    }
    RecipePickerView {
        more: rows.len() > ids.len(),
        collapsed,
        ids,
        from_hub: false,
    }
}

/// The hub's menu: see the module docs.
#[must_use]
pub fn recipe_menu(records: &[Value]) -> Vec<RecipeSummary> {
    machine_rows(records, |r| r.pin().is_some())
}

/// The hub's menu on a paired remote (§7.1): its pinned and recent recipes
/// that need the DE1, in the picker's order, at most [`RECIPE_MENU_MAX`].
#[must_use]
pub fn recipe_hub_menu(records: &[Value]) -> Vec<RecipeSummary> {
    machine_rows(records, |r| r.pin().is_some() || r.last_used().is_some())
}

/// The summaries of the rows `listed` that need the DE1, in the one order,
/// at most [`RECIPE_MENU_MAX`].
fn machine_rows(records: &[Value], listed: impl Fn(&Row) -> bool) -> Vec<RecipeSummary> {
    let mut rows: Vec<Row> = live_rows(records).into_iter().filter(listed).collect();
    rows.sort_by(library_order);
    rows.iter()
        .filter_map(Row::doc)
        .map(|d| recipe_doc_summary(d, &ViewUnits::default()))
        .filter(|s| s.needs.contains(&DeviceRole::De1))
        .take(RECIPE_MENU_MAX)
        .collect()
}

/// The rank a new favorite takes: after every pinned recipe in `records`, the
/// built-ins included (X108).
#[must_use]
pub fn recipe_next_pin_rank(records: &[Value]) -> u32 {
    live_rows(records)
        .iter()
        .filter_map(Row::pin)
        .max()
        .map_or(0, |last| last.saturating_add(1))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LibraryInput {
    records: Vec<Value>,
    hidden: Vec<String>,
    query: RecipeLibraryQuery,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PickerInput {
    records: Vec<Value>,
    hidden: Vec<String>,
    layout: PickerLayout,
    role: PickerRole,
    #[serde(default)]
    hub_menu: Vec<RecipeSummary>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MenuInput {
    records: Vec<Value>,
}

/// [`recipe_library_view`] over JSON: `{ records, hidden, query }`.
///
/// # Errors
/// The JSON parse error string on a malformed input.
pub fn recipe_library_view_json(input_json: &str) -> Result<String, String> {
    let i: LibraryInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_library_view(&i.records, &i.hidden, &i.query))
        .map_err(|e| e.to_string())
}

/// [`recipe_picker_view`] over JSON: `{ records, hidden, layout, role, hubMenu? }`.
///
/// # Errors
/// The JSON parse error string on a malformed input.
pub fn recipe_picker_view_json(input_json: &str) -> Result<String, String> {
    let i: PickerInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_picker_view(
        &i.records,
        &i.hidden,
        i.layout,
        i.role,
        &i.hub_menu,
    ))
    .map_err(|e| e.to_string())
}

/// [`recipe_menu`] over JSON: `{ records }`.
///
/// # Errors
/// The JSON parse error string on a malformed input.
pub fn recipe_menu_json(input_json: &str) -> Result<String, String> {
    let i: MenuInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_menu(&i.records)).map_err(|e| e.to_string())
}

/// [`recipe_next_pin_rank`] over JSON: `{ records }`.
///
/// # Errors
/// The JSON parse error string on a malformed input.
pub fn recipe_next_pin_rank_json(input_json: &str) -> Result<String, String> {
    let i: MenuInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    Ok(recipe_next_pin_rank(&i.records).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A hand brew with invented values.
    fn brew(id: &str, name: &str, method: &str, pin: Option<u32>, last: Option<i64>) -> Value {
        let mut v = json!({
            "v": 1, "id": id, "name": name, "createdAt": 1, "updatedAt": 1,
            "brew": {"method": method, "doseG": 15, "water": {"mode": "ratio", "value": 16}},
            "steps": [{"id": "s_pour0001", "kind": "pour", "target": {"mode": "total", "g": 240, "on": "cupScale"}, "advance": "manual"}]
        });
        if let Some(p) = pin {
            v["pinRank"] = json!(p);
        }
        if let Some(t) = last {
            v["lastUsedAt"] = json!(t);
        }
        v
    }
    /// A drink that needs the DE1.
    fn drink(id: &str, pin: Option<u32>) -> Value {
        let mut v = json!({
            "v": 1, "id": id, "name": format!("Drink {id}"), "createdAt": 1, "updatedAt": 1,
            "steps": [{"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Sample"}, "doseG": 18}]
        });
        if let Some(p) = pin {
            v["pinRank"] = json!(p);
        }
        v
    }
    fn opaque(id: &str) -> Value {
        json!({"v": 99, "id": id, "name": "From a newer Crema"})
    }
    fn query() -> RecipeLibraryQuery {
        RecipeLibraryQuery {
            text: String::new(),
            method: None,
            show_builtins: true,
            show_hidden: false,
        }
    }

    #[test]
    fn the_library_is_pinned_by_rank_then_last_made_then_by_name_with_opaque_last() {
        let records = vec![
            opaque("recipe:z"),
            brew("recipe:never-b", "beta", "pourover", None, None),
            brew("recipe:recent-old", "Old", "pourover", None, Some(10)),
            brew("recipe:pin-2", "Second pin", "aeropress", Some(2), Some(99)),
            brew("recipe:never-a", "Alpha", "pourover", None, None),
            brew("recipe:recent-new", "New", "aeropress", None, Some(20)),
            brew("recipe:pin-0", "First pin", "pourover", Some(0), None),
            json!({"id": "recipe:gone", "deletedAt": 5, "name": "Gone"}),
        ];
        let v = recipe_library_view(&records, &[], &query());
        assert_eq!(
            v.ids,
            [
                "recipe:pin-0",
                "recipe:pin-2",
                "recipe:recent-new",
                "recipe:recent-old",
                "recipe:never-a",
                "recipe:never-b",
                "recipe:z"
            ]
        );
    }

    /// X108: a built-in is a favorite with the rank kept for it, in the one
    /// order, the picker and the hub's menus, and the next one goes after it.
    #[test]
    fn a_pinned_builtin_takes_its_place_by_rank_everywhere() {
        let latte = crate::builtin_drinks(&crate::DrinkProfiles::default())
            .into_iter()
            .next()
            .expect("a built-in drink");
        let mut latte = serde_json::to_value(latte).unwrap();
        let builtin = latte["id"].as_str().unwrap().to_owned();
        let own = [
            drink("recipe:first", Some(0)),
            drink("recipe:third", Some(2)),
            drink("recipe:plain", None),
        ];
        let with = |b: &Value| own.iter().chain([b]).cloned().collect::<Vec<_>>();
        assert_eq!(recipe_next_pin_rank(&[]), 0);
        assert!(recipe_menu(&with(&latte)).iter().all(|r| r.id != builtin));

        latte["pinRank"] = json!(1);
        let records = with(&latte);
        let want = ["recipe:first", builtin.as_str(), "recipe:third"];
        assert_eq!(
            recipe_library_view(&records, &[], &query()).ids[..3],
            want,
            "library"
        );
        let picker = recipe_picker_view(&records, &[], PickerLayout::Phone, PickerRole::Local, &[]);
        assert_eq!(picker.ids, want, "picker");
        let ids = |menu: Vec<RecipeSummary>| menu.into_iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(recipe_menu(&records)), want, "Home Assistant");
        assert_eq!(ids(recipe_hub_menu(&records)), want, "a remote");
        assert_eq!(recipe_next_pin_rank(&records), 3);
        latte["pinRank"] = json!(7);
        assert_eq!(recipe_next_pin_rank(&with(&latte)), 8);
    }

    #[test]
    fn method_chips_count_under_the_search_and_narrow_the_list() {
        let records = vec![
            brew("recipe:a", "Morning", "pourover", None, Some(3)),
            brew("recipe:b", "Evening", "aeropress", None, Some(2)),
            brew("recipe:c", "Morning press", "aeropress", None, Some(1)),
            drink("recipe:d", None),
        ];
        let mut q = query();
        let v = recipe_library_view(&records, &[], &q);
        let chips: Vec<(&str, u32)> = v
            .method_chips
            .iter()
            .map(|c| (c.id.as_str(), c.count))
            .collect();
        assert_eq!(chips, [("pourover", 1), ("aeropress", 2)]);
        q.method = Some("aeropress".into());
        let v = recipe_library_view(&records, &[], &q);
        assert_eq!(v.ids, ["recipe:b", "recipe:c"]);
        assert!(
            v.method_chips
                .iter()
                .find(|c| c.id == "aeropress")
                .unwrap()
                .selected
        );
        q.method = None;
        q.text = "morning".into();
        let v = recipe_library_view(&records, &[], &q);
        assert_eq!(v.ids, ["recipe:a", "recipe:c"]);
        let chips: Vec<(&str, u32)> = v
            .method_chips
            .iter()
            .map(|c| (c.id.as_str(), c.count))
            .collect();
        assert_eq!(chips, [("pourover", 1), ("aeropress", 1)]);
    }

    #[test]
    fn built_ins_follow_their_chip_and_hidden_ones_wait_for_show_hidden() {
        let records = vec![
            brew("builtin:kasuya-4-6", "Built one", "pourover", None, None),
            brew(
                "builtin:aeropress-official",
                "Built two",
                "pourover",
                None,
                None,
            ),
            brew("recipe:mine", "Mine", "pourover", None, None),
        ];
        let hidden = vec![
            "builtin:aeropress-official".to_owned(),
            "recipe:mine".to_owned(),
        ];
        let mut q = query();
        let v = recipe_library_view(&records, &hidden, &q);
        // Only built-ins hide.
        assert_eq!(v.ids, ["recipe:mine", "builtin:kasuya-4-6"]);
        assert_eq!(v.hidden_count, 1);
        assert_eq!((v.builtin_chip.count, v.builtin_chip.selected), (1, true));
        q.show_hidden = true;
        assert_eq!(
            recipe_library_view(&records, &hidden, &q).ids,
            [
                "recipe:mine",
                "builtin:kasuya-4-6",
                "builtin:aeropress-official"
            ]
        );
        q.show_builtins = false;
        let v = recipe_library_view(&records, &hidden, &q);
        assert_eq!(v.ids, ["recipe:mine"]);
        assert_eq!((v.builtin_chip.count, v.builtin_chip.selected), (2, false));
    }

    /// The built-in drinks hide and come back like the hand brews, and never
    /// push the person's own recipes down (#1488).
    #[test]
    fn built_in_drinks_come_after_the_persons_own_recipes_and_hide() {
        let mut records: Vec<Value> = crate::builtin_drinks(&crate::DrinkProfiles::default())
            .iter()
            .map(|d| serde_json::to_value(d).unwrap())
            .collect();
        records.push(
            json!({"v": 1, "id": "recipe:own", "name": "Zed's Americano", "steps": [],
            "createdAt": 1, "updatedAt": 1}),
        );
        let q = query();
        let v = recipe_library_view(&records, &[], &q);
        assert_eq!((v.ids.len(), v.builtin_chip.count), (18, 17));
        assert_eq!(v.ids[0], "recipe:own");
        let hidden = vec!["builtin:drink-latte".to_owned()];
        let v = recipe_library_view(&records, &hidden, &q);
        assert_eq!((v.ids.len(), v.hidden_count), (17, 1));
        // One made lately is as recent as any other.
        records[0]["lastUsedAt"] = json!(9);
        let v = recipe_picker_view(
            &records,
            &hidden,
            PickerLayout::Phone,
            PickerRole::Local,
            &[],
        );
        assert_eq!(v.ids, ["builtin:drink-espresso"]);
        assert!(v.more && !v.collapsed);
        let text = |t: &str| RecipeLibraryQuery {
            text: t.into(),
            ..query()
        };
        let found = recipe_library_view(&records, &[], &text("tonic")).ids;
        assert_eq!(found, ["builtin:drink-espresso-tonic"]);
    }

    #[test]
    fn the_phone_picker_shows_three_pinned_or_recent_rows_and_collapses_with_none() {
        let records = vec![
            brew("recipe:a", "A", "pourover", Some(0), None),
            brew("recipe:b", "B", "pourover", None, Some(5)),
            brew("recipe:c", "C", "pourover", None, Some(4)),
            brew("recipe:d", "D", "pourover", None, Some(3)),
            brew("recipe:e", "E", "pourover", None, None),
            opaque("recipe:z"),
        ];
        let phone = recipe_picker_view(&records, &[], PickerLayout::Phone, PickerRole::Local, &[]);
        assert_eq!(phone.ids, ["recipe:a", "recipe:b", "recipe:c"]);
        assert!(phone.more && !phone.collapsed && !phone.from_hub);
        let wide = recipe_picker_view(&records, &[], PickerLayout::Wide, PickerRole::Local, &[]);
        assert_eq!(wide.ids, ["recipe:a", "recipe:b", "recipe:c", "recipe:d"]);
        assert!(wide.more, "recipe:e is in the library");
        let only_new = vec![brew("recipe:e", "E", "pourover", None, None)];
        let v = recipe_picker_view(&only_new, &[], PickerLayout::Phone, PickerRole::Local, &[]);
        assert!(v.collapsed && v.ids.is_empty() && v.more);
        let empty = recipe_picker_view(&[], &[], PickerLayout::Wide, PickerRole::Local, &[]);
        assert!(empty.collapsed && !empty.more);
        // A hidden built-in isn't offered, even when recent.
        let recent_builtin = vec![brew("builtin:kasuya-4-6", "X", "pourover", None, Some(9))];
        let v = recipe_picker_view(
            &recent_builtin,
            &["builtin:kasuya-4-6".into()],
            PickerLayout::Wide,
            PickerRole::Local,
            &[],
        );
        assert!(v.ids.is_empty() && v.collapsed && !v.more);
    }

    #[test]
    fn the_picker_hides_only_hidden_built_ins() {
        let records = vec![
            brew(
                "builtin:kasuya-4-6",
                "Shown built-in",
                "pourover",
                None,
                Some(3),
            ),
            brew(
                "builtin:aeropress-official",
                "Hidden built-in",
                "aeropress",
                None,
                Some(2),
            ),
            brew("recipe:mine", "Mine", "pourover", None, Some(1)),
        ];
        // Only a built-in hides; an own recipe's id in the list is ignored.
        let hidden = vec![
            "builtin:aeropress-official".to_owned(),
            "recipe:mine".to_owned(),
        ];
        let v = recipe_picker_view(
            &records,
            &hidden,
            PickerLayout::Wide,
            PickerRole::Local,
            &[],
        );
        assert_eq!(v.ids, ["builtin:kasuya-4-6", "recipe:mine"]);
        assert!(!v.more);
    }

    #[test]
    fn a_paired_remote_lists_the_hub_menu_only() {
        let menu = recipe_menu(&[drink("recipe:d", Some(0))]);
        let records = vec![brew("recipe:mine", "Mine", "pourover", Some(0), None)];
        let v = recipe_picker_view(
            &records,
            &[],
            PickerLayout::Phone,
            PickerRole::PairedRemote,
            &menu,
        );
        assert_eq!(v.ids, ["recipe:d"]);
        assert!(v.from_hub && !v.more && !v.collapsed);
        let none = recipe_picker_view(
            &records,
            &[],
            PickerLayout::Phone,
            PickerRole::PairedRemote,
            &[],
        );
        assert!(none.collapsed && none.ids.is_empty());
    }

    #[test]
    fn the_menu_is_pinned_recipes_that_need_the_de1_in_pin_order_at_most_twenty() {
        let mut records = vec![
            drink("recipe:unpinned", None),
            brew("recipe:hand", "Hand", "pourover", Some(0), None),
            json!({"v": 1, "id": "recipe:gone", "name": "Gone", "createdAt": 1, "updatedAt": 1, "deletedAt": 4, "pinRank": 0,
                   "steps": [{"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "S"}}]}),
        ];
        for i in 0..25 {
            records.push(drink(&format!("recipe:d{i:02}"), Some(25 - i)));
        }
        let menu = recipe_menu(&records);
        assert_eq!(menu.len(), RECIPE_MENU_MAX);
        assert_eq!(menu[0].id, "recipe:d24");
        assert_eq!(menu[19].id, "recipe:d05");
        assert!(menu.iter().all(|s| s.needs.contains(&DeviceRole::De1)));
    }

    #[test]
    fn a_remotes_menu_adds_the_recent_recipes_that_need_the_de1_after_the_pinned() {
        let recent = |id: &str, at: i64| {
            let mut v = drink(id, None);
            v["lastUsedAt"] = json!(at);
            v
        };
        let mut records = vec![
            drink("recipe:never", None),
            recent("recipe:older", 10),
            recent("recipe:newer", 20),
            brew("recipe:hand", "Hand", "pourover", Some(0), Some(30)),
            drink("recipe:pinned", Some(1)),
            opaque("recipe:new"),
        ];
        let ids = |m: Vec<RecipeSummary>| m.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(
            ids(recipe_hub_menu(&records)),
            ["recipe:pinned", "recipe:newer", "recipe:older"]
        );
        records.extend((0..25).map(|i| recent(&format!("recipe:r{i}"), 100 + i)));
        assert_eq!(recipe_hub_menu(&records).len(), RECIPE_MENU_MAX);
        assert_eq!(recipe_hub_menu(&records)[0].id, "recipe:pinned");
    }

    #[test]
    fn the_json_entries_take_their_inputs_and_refuse_unknown_fields() {
        let records = json!([brew("recipe:a", "A", "pourover", Some(0), None)]);
        let lib = recipe_library_view_json(
            &json!({"records": records, "hidden": [], "query": {"text": "", "method": null, "showBuiltins": true, "showHidden": false}})
                .to_string(),
        )
        .unwrap();
        assert!(lib.contains("\"ids\":[\"recipe:a\"]"));
        let picker = recipe_picker_view_json(
            &json!({"records": records, "hidden": [], "layout": "phone", "role": "local"})
                .to_string(),
        )
        .unwrap();
        assert!(picker.contains("\"collapsed\":false"));
        assert_eq!(
            recipe_menu_json(&json!({"records": records}).to_string()).unwrap(),
            "[]"
        );
        assert!(recipe_menu_json(&json!({"records": [], "extra": 1}).to_string()).is_err());
    }
}
