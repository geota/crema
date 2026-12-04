//! The History search over rows in memory (#644): what both shells' list does
//! while the index can't answer (it hasn't loaded, or it failed mid-read), so
//! the results don't change when the index catches up.
//!
//! The rule is the index's (SPEC §5), the one [`crate::sql`]'s FTS query and
//! the reference rules use:
//! - the search is [`search_needle`]: folded (case and accents), and none at
//!   all under [`crate::MIN_SEARCH_CHARS`] characters;
//! - it matches one field at a time ([`Derived::search_text`]: profile,
//!   method, recipe, notes, next-time plan, the bag's name, roaster and
//!   grinder, the grinder model, barista, drinker and the row's own tags),
//!   so no match spans two fields;
//! - and the row's live custom-method label, and its live bag's tags when it
//!   has none of its own (the effective tags).
//!
//! The shells keep their other filters and their sort; this says which rows
//! the text matches.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::derive::{Derived, LiveRows, derive_live, derive_value, row_id};
use crate::fold::search_needle;
use crate::query::Live;

/// Whether the folded `needle` is in one of the row's fields: its search
/// text, its live custom-method label, or, with no tags of its own, one of its
/// live bag's tags.
#[must_use]
pub fn row_matches(d: &Derived, needle: &str, live: &LiveRows) -> bool {
    d.search_text.contains(needle)
        || live
            .methods
            .iter()
            .any(|m| m.method == d.method && m.label_folded.contains(needle))
        || (!d.has_tags
            && d.bean_id.as_deref().is_some_and(|id| {
                live.bean_tags
                    .iter()
                    .any(|bt| bt.bean_id == id && bt.tag_folded.contains(needle))
            }))
}

/// [`history_search`]'s input.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistorySearchInput {
    /// The rows in memory, in either shell's `row_json` shape.
    pub rows: Vec<Value>,
    /// The search box as typed.
    pub text: String,
    /// The live libraries, as the index's queries take them.
    pub live: Live,
}

/// Which rows the search matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistorySearchMatches {
    /// Whether this is a search at all: false for blank or too short text,
    /// and then every row is in (the list shows what the other filters
    /// leave), and `ids` is empty.
    pub searched: bool,
    /// The ids of the rows the search matches, in row order.
    pub ids: Vec<String>,
}

/// Which of `rows` the typed `text` matches: see the module docs. A row that
/// has no id, or doesn't read as a row, matches nothing.
#[must_use]
pub fn history_search(rows: &[Value], text: &str, live: &Live) -> HistorySearchMatches {
    let Some(needle) = search_needle(text) else {
        return HistorySearchMatches {
            searched: false,
            ids: Vec::new(),
        };
    };
    let live = derive_live(live);
    let ids = rows
        .iter()
        .filter_map(|row| {
            let id = row_id(row)?;
            let d = derive_value(row).ok()?;
            row_matches(&d, &needle, &live).then(|| id.to_owned())
        })
        .collect();
    HistorySearchMatches {
        searched: true,
        ids,
    }
}

/// [`history_search`] over JSON: a [`HistorySearchInput`] in, a
/// [`HistorySearchMatches`] out.
///
/// # Errors
/// When the input doesn't parse.
pub fn history_search_json(input_json: &str) -> Result<String, String> {
    let input: HistorySearchInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&history_search(&input.rows, &input.text, &input.live))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn live() -> Live {
        serde_json::from_value(json!({
            "beans": [{ "beanId": "b1", "name": "Kenya", "roaster": "Sey", "tags": ["Floral"] }],
            "methods": []
        }))
        .unwrap()
    }

    fn ids(text: &str, rows: &[Value]) -> Option<Vec<String>> {
        let m = history_search(rows, text, &live());
        m.searched.then_some(m.ids)
    }

    #[test]
    fn under_three_characters_is_no_search() {
        let rows = [json!({ "id": "a", "completedAt": 1, "profileName": "Café" })];
        assert_eq!(ids("ca", &rows), None);
        assert_eq!(ids("  ", &rows), None);
        assert_eq!(ids("caf", &rows), Some(vec!["a".to_owned()]));
    }

    #[test]
    fn accents_and_case_fold_and_both_row_shapes_read() {
        let rows = [
            json!({ "id": "web", "completedAt": 1, "bean": { "name": "Café Kenya" } }),
            json!({ "id": "android", "completedAtMs": 2, "notes": "CAFÉ notes" }),
        ];
        assert_eq!(
            ids("cafe", &rows),
            Some(vec!["web".to_owned(), "android".to_owned()])
        );
    }

    #[test]
    fn the_effective_tags_match_and_no_match_spans_two_fields() {
        let rows = [
            json!({ "id": "own", "completedAt": 1, "tags": ["Dial-in"] }),
            json!({ "id": "bag", "completedAt": 2, "bean": { "beanId": "b1", "name": "Kenya" } }),
            json!({ "id": "span", "completedAt": 3, "bean": { "name": "Sey", "roasterName": "Kenya" } }),
        ];
        assert_eq!(ids("dial", &rows), Some(vec!["own".to_owned()]));
        assert_eq!(ids("floral", &rows), Some(vec!["bag".to_owned()]));
        assert_eq!(ids("sey kenya", &rows), Some(vec![]));
    }

    #[test]
    fn the_input_is_checked() {
        assert!(history_search_json("{}").is_err());
        assert_eq!(
            history_search_json(r#"{"rows":[],"text":"x","live":{"beans":[],"methods":[]}}"#)
                .unwrap(),
            r#"{"searched":false,"ids":[]}"#
        );
    }
}
