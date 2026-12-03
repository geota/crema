//! The profile library and the Brew profile pickers as view models (#605 LV2,
//! #623): the one place their filter, sort, pinning and chip counts are
//! decided.
//!
//! The library used to open A to Z on Android and by last use on web, with
//! different sort keys, facets and searched fields. Now a shell hands its
//! profiles (as [`ProfileRow`]s), the hidden built-ins and its selections in,
//! and draws what comes back:
//!
//! - [`profile_library_view`]: the rows in display order and the chips.
//!   - **Status** (All / Pinned / Hidden): Hidden draws only the hidden
//!     built-ins, every other status leaves them out, and Hidden falls back
//!     to All once nothing is hidden (so the grid never strands empty). The
//!     Hidden chip is offered only while something is hidden.
//!   - **Facet**, one at a time: a roast (`light`, `medium`, `dark`), a
//!     beverage (`b:<type>`; a profile with none is an espresso) or a tag
//!     (`t:<tag>`). The roast chips are always offered; a beverage chip for
//!     each type the library holds (hidden ones included, so chips don't
//!     vanish while filtering), in [`BEVERAGE_ORDER`]; a tag chip for each
//!     tag, most used first.
//!   - **Search**: a substring of the name, notes, a tag or the author, case
//!     aside.
//!   - Each chip counts what tapping it would show, given the other axis and
//!     the search.
//!   - **Sort** ([`ProfileSort`], keys and default from
//!     [`crate::list_sort_keys`]: Recent, newest first). A profile without the
//!     value (never used, no dose, no roast, no author) sinks to the end in
//!     both directions; ties fall back to the name, then the id, as in the
//!     bag list ([`crate::library_view`]).
//!   - **Pinning**, on every sort: the loaded profile first (only when it
//!     passes the filter), then pinned profiles, each group in the chosen
//!     order.
//! - [`rank_for_picker`]: a Brew picker's order: the loaded profile, then
//!   pinned, then the rest, each group in the order given (store order, or
//!   recency for the phone strip). The library and every picker rank alike.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::library_view::{Key, cmp_keys, cmp_names};

/// The beverage types in chip and sort order.
pub const BEVERAGE_ORDER: [&str; 5] = ["espresso", "pourover", "manual", "cleaning", "calibrate"];

/// The roasts in chip and sort order, light to dark.
const ROAST_ORDER: [&str; 3] = ["light", "medium", "dark"];

/// A profile-library sort key. Ascending is "smallest first": least recently
/// used, A to Z, lightest dose, lightest roast, beverage order, author A to Z.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileSort {
    /// When the profile was last loaded. The default, descending: most
    /// recent first.
    #[default]
    Recent,
    Name,
    /// The dose target.
    Dose,
    /// The roast it's tuned for, light to dark.
    Roast,
    /// The beverage type, in [`BEVERAGE_ORDER`].
    Beverage,
    Author,
}

/// The status axis.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileStatus {
    #[default]
    All,
    Pinned,
    Hidden,
}

/// What the library view reads of a profile. The shells map their own
/// profile model to it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub author: String,
    /// `light`, `medium` or `dark`, or `None` when not known.
    #[serde(default)]
    pub roast: Option<String>,
    /// The beverage type; `None` reads as `espresso`.
    #[serde(default)]
    pub beverage_type: Option<String>,
    /// The dose target, grams; `0` when unset.
    #[serde(default)]
    pub dose_g: f32,
    /// When it was last loaded, Unix ms; `None` when never.
    #[serde(default)]
    #[typeshare(serialized_as = "Option<I64>")]
    pub last_used_ms: Option<i64>,
    #[serde(default)]
    pub pinned: bool,
}

/// The library's selections. Every field is required, so a shell can't get a
/// default it didn't choose.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLibraryQuery {
    pub status: ProfileStatus,
    /// `light` / `medium` / `dark`, `b:<beverage>`, `t:<tag>`, or `None`.
    pub facet: Option<String>,
    /// The search text; blank is no search.
    pub text: String,
    pub sort: ProfileSort,
    pub descending: bool,
    /// The loaded profile, pinned first when it passes the filter.
    pub active_id: Option<String>,
}

/// One filter chip.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileChip {
    /// The status (`all` / `pinned` / `hidden`) or the facet id.
    pub id: String,
    pub label: String,
    /// What tapping it would show.
    pub count: u32,
    pub selected: bool,
}

/// The library as the shells draw it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLibraryView {
    /// The profiles to show, in display order.
    pub ids: Vec<String>,
    /// The status in effect (Hidden falls back to All once nothing is hidden).
    pub status: ProfileStatus,
    pub status_chips: Vec<ProfileChip>,
    pub facet_chips: Vec<ProfileChip>,
}

/// [`profile_library_view`]'s input over JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileLibraryInput {
    profiles: Vec<ProfileRow>,
    hidden_ids: Vec<String>,
    query: ProfileLibraryQuery,
}

fn beverage(p: &ProfileRow) -> &str {
    p.beverage_type
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .unwrap_or("espresso")
}

fn matches_status(p: &ProfileRow, status: ProfileStatus, hidden: &HashSet<&str>) -> bool {
    let is_hidden = hidden.contains(p.id.as_str());
    match status {
        ProfileStatus::Hidden => is_hidden,
        ProfileStatus::Pinned => !is_hidden && p.pinned,
        ProfileStatus::All => !is_hidden,
    }
}

fn matches_facet(p: &ProfileRow, facet: Option<&str>) -> bool {
    match facet {
        None => true,
        Some(f) => {
            if let Some(tag) = f.strip_prefix("t:") {
                p.tags.iter().any(|t| t == tag)
            } else if let Some(b) = f.strip_prefix("b:") {
                beverage(p) == b
            } else {
                p.roast
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(f))
            }
        }
    }
}

fn matches_text(p: &ProfileRow, folded: &str) -> bool {
    folded.is_empty()
        || p.name.to_lowercase().contains(folded)
        || p.notes.to_lowercase().contains(folded)
        || p.tags.iter().any(|t| t.to_lowercase().contains(folded))
        || p.author.to_lowercase().contains(folded)
}

fn rank_in(order: &[&str], value: &str) -> usize {
    order
        .iter()
        .position(|v| *v == value)
        .unwrap_or(order.len())
}

fn sort_key(p: &ProfileRow, sort: ProfileSort) -> Option<Key<'_>> {
    match sort {
        ProfileSort::Recent => p.last_used_ms.map(Key::Int),
        ProfileSort::Name => None, // the tiebreak is the order
        ProfileSort::Dose => (p.dose_g > 0.0).then(|| Key::Num(f64::from(p.dose_g))),
        ProfileSort::Roast => p
            .roast
            .as_deref()
            .map(|r| Key::Int(rank_in(&ROAST_ORDER, &r.to_lowercase()) as i64)),
        ProfileSort::Beverage => Some(Key::Int(rank_in(&BEVERAGE_ORDER, beverage(p)) as i64)),
        ProfileSort::Author => {
            let a = p.author.trim();
            (!a.is_empty()).then_some(Key::Text(a))
        }
    }
}

fn title_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The profile library: see the module docs.
#[must_use]
pub fn profile_library_view(
    profiles: &[ProfileRow],
    hidden_ids: &[String],
    query: &ProfileLibraryQuery,
) -> ProfileLibraryView {
    let hidden: HashSet<&str> = hidden_ids.iter().map(String::as_str).collect();
    let any_hidden = profiles.iter().any(|p| hidden.contains(p.id.as_str()));
    let status = if query.status == ProfileStatus::Hidden && !any_hidden {
        ProfileStatus::All
    } else {
        query.status
    };
    let folded = query.text.trim().to_lowercase();
    let facet = query
        .facet
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty());
    let searched: Vec<&ProfileRow> = profiles
        .iter()
        .filter(|p| matches_text(p, &folded))
        .collect();

    // The rows: status, facet and search, then the sort, then the pins.
    let mut rows: Vec<(&ProfileRow, Option<Key>)> = searched
        .iter()
        .copied()
        .filter(|p| matches_status(p, status, &hidden) && matches_facet(p, facet))
        .map(|p| (p, sort_key(p, query.sort)))
        .collect();
    rows.sort_by(|(a, ka), (b, kb)| {
        cmp_keys(ka.as_ref(), kb.as_ref(), query.descending).then_with(|| {
            let names = cmp_names((&a.name, &a.id), (&b.name, &b.id));
            if query.sort == ProfileSort::Name && query.descending {
                names.reverse()
            } else {
                names
            }
        })
    });
    let active = query.active_id.as_deref();
    let pin = |p: &ProfileRow| u8::from(Some(p.id.as_str()) == active) * 2 + u8::from(p.pinned);
    rows.sort_by_key(|(p, _)| std::cmp::Reverse(pin(p)));

    // The status chips, each given the facet and the search.
    let in_facet: Vec<&ProfileRow> = searched
        .iter()
        .copied()
        .filter(|p| matches_facet(p, facet))
        .collect();
    let mut statuses = vec![
        (ProfileStatus::All, "all", "All"),
        (ProfileStatus::Pinned, "pinned", "Pinned"),
    ];
    if any_hidden {
        statuses.push((ProfileStatus::Hidden, "hidden", "Hidden"));
    }
    let status_chips = statuses
        .into_iter()
        .map(|(s, id, label)| ProfileChip {
            id: id.to_owned(),
            label: label.to_owned(),
            count: count(
                in_facet
                    .iter()
                    .filter(|p| matches_status(p, s, &hidden))
                    .count(),
            ),
            selected: s == status,
        })
        .collect();

    // The facet chips, each given the status and the search.
    let in_status: Vec<&ProfileRow> = searched
        .iter()
        .copied()
        .filter(|p| matches_status(p, status, &hidden))
        .collect();
    let facet_chip = |id: String, label: String| ProfileChip {
        count: count(
            in_status
                .iter()
                .filter(|p| matches_facet(p, Some(&id)))
                .count(),
        ),
        selected: facet == Some(id.as_str()),
        id,
        label,
    };
    let mut facet_chips: Vec<ProfileChip> = ROAST_ORDER
        .iter()
        .map(|r| facet_chip((*r).to_owned(), title_case(r)))
        .collect();
    let held: HashSet<&str> = profiles.iter().map(beverage).collect();
    facet_chips.extend(
        BEVERAGE_ORDER
            .iter()
            .filter(|b| held.contains(*b))
            .map(|b| facet_chip(format!("b:{b}"), title_case(b))),
    );
    let mut freq: HashMap<&str, usize> = HashMap::new();
    for t in profiles.iter().flat_map(|p| p.tags.iter()) {
        *freq.entry(t.as_str()).or_default() += 1;
    }
    let mut tags: Vec<(&str, usize)> = freq.into_iter().collect();
    tags.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    facet_chips.extend(
        tags.into_iter()
            .map(|(t, _)| facet_chip(format!("t:{t}"), title_case(t))),
    );

    ProfileLibraryView {
        ids: rows.into_iter().map(|(p, _)| p.id.clone()).collect(),
        status,
        status_chips,
        facet_chips,
    }
}

/// [`profile_library_view`] over JSON: `{ profiles: ProfileRow[], hiddenIds:
/// string[], query: ProfileLibraryQuery }` in, a [`ProfileLibraryView`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn profile_library_view_json(input_json: &str) -> Result<String, String> {
    let input: ProfileLibraryInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&profile_library_view(
        &input.profiles,
        &input.hidden_ids,
        &input.query,
    ))
    .map_err(|e| e.to_string())
}

/// One row of a picker, as [`rank_for_picker`] reads it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickerItem {
    pub id: String,
    pub pinned: bool,
}

/// [`rank_for_picker`]'s input.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickerRankInput {
    /// The rows, in the order each group keeps.
    pub items: Vec<PickerItem>,
    /// The loaded one.
    pub active_id: Option<String>,
}

/// A picker's order: the loaded row, then pinned, then the rest, each group
/// in the order given.
#[must_use]
pub fn rank_for_picker(input: &PickerRankInput) -> Vec<String> {
    let active = input.active_id.as_deref();
    let rank = |it: &PickerItem| u8::from(Some(it.id.as_str()) == active) * 2 + u8::from(it.pinned);
    let mut items: Vec<&PickerItem> = input.items.iter().collect();
    items.sort_by_key(|it| std::cmp::Reverse(rank(it)));
    items.into_iter().map(|it| it.id.clone()).collect()
}

/// [`rank_for_picker`] over JSON: a [`PickerRankInput`] in, the ids out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn rank_for_picker_json(input_json: &str) -> Result<String, String> {
    let input: PickerRankInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&rank_for_picker(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str) -> ProfileRow {
        ProfileRow {
            id: id.to_owned(),
            name: name.to_owned(),
            notes: String::new(),
            tags: Vec::new(),
            author: String::new(),
            roast: None,
            beverage_type: None,
            dose_g: 18.0,
            last_used_ms: None,
            pinned: false,
        }
    }

    fn query() -> ProfileLibraryQuery {
        ProfileLibraryQuery {
            status: ProfileStatus::All,
            facet: None,
            text: String::new(),
            sort: ProfileSort::Recent,
            descending: true,
            active_id: None,
        }
    }

    fn ids(v: &ProfileLibraryView) -> Vec<&str> {
        v.ids.iter().map(String::as_str).collect()
    }

    #[test]
    fn recent_first_and_never_used_sinks_in_both_directions() {
        let p = vec![
            ProfileRow {
                last_used_ms: Some(10),
                ..row("a", "Alpha")
            },
            ProfileRow {
                last_used_ms: Some(30),
                ..row("b", "Bravo")
            },
            row("c", "Charlie"),
            ProfileRow {
                last_used_ms: Some(20),
                ..row("d", "Delta")
            },
        ];
        assert_eq!(
            ids(&profile_library_view(&p, &[], &query())),
            ["b", "d", "a", "c"]
        );
        let asc = ProfileLibraryQuery {
            descending: false,
            ..query()
        };
        assert_eq!(
            ids(&profile_library_view(&p, &[], &asc)),
            ["a", "d", "b", "c"]
        );
    }

    #[test]
    fn the_loaded_profile_then_pinned_float_only_when_they_pass() {
        let p = vec![
            row("a", "Alpha"),
            ProfileRow {
                pinned: true,
                ..row("b", "Bravo")
            },
            ProfileRow {
                roast: Some("dark".into()),
                ..row("c", "Charlie")
            },
        ];
        let q = ProfileLibraryQuery {
            sort: ProfileSort::Name,
            descending: false,
            active_id: Some("c".into()),
            ..query()
        };
        assert_eq!(ids(&profile_library_view(&p, &[], &q)), ["c", "b", "a"]);
        let light = ProfileLibraryQuery {
            facet: Some("light".into()),
            ..q
        };
        assert!(profile_library_view(&p, &[], &light).ids.is_empty());
    }

    #[test]
    fn hidden_falls_back_to_all_and_its_chip_shows_only_when_something_is_hidden() {
        let p = vec![row("a", "Alpha"), row("b", "Bravo")];
        let q = ProfileLibraryQuery {
            status: ProfileStatus::Hidden,
            ..query()
        };
        let v = profile_library_view(&p, &[], &q);
        assert_eq!(v.status, ProfileStatus::All);
        assert_eq!(v.status_chips.len(), 2);
        let v = profile_library_view(&p, &["b".to_owned()], &q);
        assert_eq!(v.status, ProfileStatus::Hidden);
        assert_eq!(ids(&v), ["b"]);
        assert_eq!(v.status_chips[2].count, 1);
    }

    #[test]
    fn search_covers_name_notes_tags_and_author_not_roast() {
        let p = vec![
            ProfileRow {
                roast: Some("light".into()),
                ..row("a", "Alpha")
            },
            ProfileRow {
                author: "Lightfoot".into(),
                ..row("b", "Bravo")
            },
        ];
        let q = ProfileLibraryQuery {
            text: " LIGHT ".into(),
            ..query()
        };
        assert_eq!(ids(&profile_library_view(&p, &[], &q)), ["b"]);
    }

    #[test]
    fn a_chip_counts_what_tapping_it_shows() {
        let p = vec![
            ProfileRow {
                roast: Some("light".into()),
                tags: vec!["tea".into()],
                ..row("a", "Alpha")
            },
            ProfileRow {
                roast: Some("light".into()),
                beverage_type: Some("pourover".into()),
                ..row("b", "Bravo")
            },
            ProfileRow {
                pinned: true,
                ..row("c", "Charlie")
            },
        ];
        let v = profile_library_view(&p, &[], &query());
        for chip in &v.facet_chips {
            let tapped = ProfileLibraryQuery {
                facet: Some(chip.id.clone()),
                ..query()
            };
            assert_eq!(
                chip.count as usize,
                profile_library_view(&p, &[], &tapped).ids.len(),
                "{}",
                chip.id
            );
        }
        let ids: Vec<&str> = v.facet_chips.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "light",
                "medium",
                "dark",
                "b:espresso",
                "b:pourover",
                "t:tea"
            ]
        );
    }

    #[test]
    fn the_picker_ranks_loaded_then_pinned_keeping_the_order_given() {
        let items = ["a", "b", "c", "d"]
            .iter()
            .map(|id| PickerItem {
                id: (*id).to_owned(),
                pinned: *id == "c" || *id == "a",
            })
            .collect();
        let out = rank_for_picker(&PickerRankInput {
            items,
            active_id: Some("d".into()),
        });
        assert_eq!(out, ["d", "a", "c", "b"]);
    }
}
