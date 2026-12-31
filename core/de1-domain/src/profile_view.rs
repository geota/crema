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
        (ProfileStatus::Pinned, "pinned", "Favorites"),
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

/// A chooser row's second line: the author and the drink, e.g. "Decent ·
/// Espresso". A blank author is left out; no drink reads as espresso.
#[must_use]
pub fn profile_subline(author: &str, beverage_type: Option<&str>) -> String {
    let drink = match beverage_type
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .unwrap_or("espresso")
    {
        "espresso" => "Espresso".to_owned(),
        "pourover" => "Pour over".to_owned(),
        other => title_case(other),
    };
    let author = author.trim();
    if author.is_empty() {
        drink
    } else {
        format!("{author} · {drink}")
    }
}

/// How many profiles a chooser's "Used lately" holds.
pub const CHOOSER_RECENT_MAX: usize = 4;

/// A profile chooser's selections (the recipe editor's Shot step):
/// one chip at a time and the search.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileChooserQuery {
    /// `recent`, `pinned`, a facet id (as [`ProfileLibraryQuery::facet`]),
    /// or `None` for all.
    pub chip: Option<String>,
    /// The search text; blank is no search.
    pub text: String,
    /// The profile the step holds now: ticked, and first among the rest.
    pub selected_id: Option<String>,
}

/// A profile chooser as the shells draw it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileChooserView {
    /// "Used lately", most recent first: filled only with no chip and no
    /// search, and then left out of [`ids`](Self::ids).
    pub recent_ids: Vec<String>,
    /// The rows. With no chip and no search: the selected profile, pinned,
    /// then A to Z. Otherwise the matches: the selected one, pinned, then
    /// most recently used, never used last by name. The Used lately chip
    /// keeps recency order alone.
    pub ids: Vec<String>,
    /// All, Used lately, Pinned, then the library's facet chips that would
    /// show something (or are selected), each counting what tapping it shows
    /// given the search.
    pub chips: Vec<ProfileChip>,
}

/// [`profile_chooser_view`]'s input over JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileChooserInput {
    profiles: Vec<ProfileRow>,
    hidden_ids: Vec<String>,
    query: ProfileChooserQuery,
}

/// The ids last used, most recent first, at most [`CHOOSER_RECENT_MAX`],
/// of those [`profile_library_view`] shows for `text`.
fn chooser_recent(profiles: &[ProfileRow], hidden_ids: &[String], text: &str) -> Vec<String> {
    let view = profile_library_view(
        profiles,
        hidden_ids,
        &chooser_library_query(None, None, text, ProfileSort::Recent),
    );
    let by_id: HashMap<&str, &ProfileRow> = profiles.iter().map(|p| (p.id.as_str(), p)).collect();
    view.ids
        .into_iter()
        .filter(|id| {
            by_id
                .get(id.as_str())
                .is_some_and(|p| p.last_used_ms.is_some())
        })
        .take(CHOOSER_RECENT_MAX)
        .collect()
}

fn chooser_library_query(
    status: Option<ProfileStatus>,
    facet: Option<&str>,
    text: &str,
    sort: ProfileSort,
) -> ProfileLibraryQuery {
    ProfileLibraryQuery {
        status: status.unwrap_or(ProfileStatus::All),
        facet: facet.map(str::to_owned),
        text: text.to_owned(),
        sort,
        descending: sort == ProfileSort::Recent,
        active_id: None,
    }
}

/// A profile chooser (the recipe editor's Shot step): the library's search
/// and facets over the visible profiles (hidden built-ins left out), with
/// "Used lately" ahead of the rest. See [`ProfileChooserView`].
#[must_use]
pub fn profile_chooser_view(
    profiles: &[ProfileRow],
    hidden_ids: &[String],
    query: &ProfileChooserQuery,
) -> ProfileChooserView {
    let text = query.text.trim();
    let chip = query
        .chip
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != "all");
    let selected = query.selected_id.as_deref();
    let recent_all = chooser_recent(profiles, hidden_ids, text);
    let pinned: HashSet<&str> = profiles
        .iter()
        .filter(|p| p.pinned)
        .map(|p| p.id.as_str())
        .collect();
    // The selected one first, then pinned, keeping the order within each.
    let float = |ids: Vec<String>| {
        let items: Vec<PickerItem> = ids
            .into_iter()
            .map(|id| PickerItem {
                pinned: pinned.contains(id.as_str()),
                id,
            })
            .collect();
        rank_for_picker(&PickerRankInput {
            items,
            active_id: selected.map(str::to_owned),
        })
    };

    let (recent_ids, ids) = match chip {
        None if text.is_empty() => {
            let all = profile_library_view(
                profiles,
                hidden_ids,
                &chooser_library_query(None, None, text, ProfileSort::Name),
            )
            .ids;
            let rest = all
                .into_iter()
                .filter(|id| !recent_all.contains(id))
                .collect();
            (recent_all.clone(), float(rest))
        }
        None => {
            let all = profile_library_view(
                profiles,
                hidden_ids,
                &chooser_library_query(None, None, text, ProfileSort::Recent),
            )
            .ids;
            (Vec::new(), float(all))
        }
        Some("recent") => (Vec::new(), recent_all.clone()),
        Some("pinned") => {
            let q =
                chooser_library_query(Some(ProfileStatus::Pinned), None, text, ProfileSort::Name);
            (
                Vec::new(),
                float(profile_library_view(profiles, hidden_ids, &q).ids),
            )
        }
        Some(facet) => {
            let q = chooser_library_query(None, Some(facet), text, ProfileSort::Recent);
            (
                Vec::new(),
                float(profile_library_view(profiles, hidden_ids, &q).ids),
            )
        }
    };

    // The chips, each counting what it would show given the search.
    let lib = profile_library_view(
        profiles,
        hidden_ids,
        &chooser_library_query(None, None, text, ProfileSort::Recent),
    );
    let status_count = |id: &str| {
        lib.status_chips
            .iter()
            .find(|c| c.id == id)
            .map_or(0, |c| c.count)
    };
    let mut chips = vec![
        ProfileChip {
            id: "all".to_owned(),
            label: "All".to_owned(),
            count: status_count("all"),
            selected: chip.is_none(),
        },
        ProfileChip {
            id: "recent".to_owned(),
            label: "Used lately".to_owned(),
            count: count(recent_all.len()),
            selected: chip == Some("recent"),
        },
        ProfileChip {
            id: "pinned".to_owned(),
            label: "Favorites".to_owned(),
            count: status_count("pinned"),
            selected: chip == Some("pinned"),
        },
    ];
    chips.extend(lib.facet_chips.into_iter().filter_map(|mut c| {
        c.selected = chip == Some(c.id.as_str());
        (c.count > 0 || c.selected).then_some(c)
    }));
    ProfileChooserView {
        recent_ids,
        ids,
        chips,
    }
}

/// [`profile_chooser_view`] over JSON: `{ profiles: ProfileRow[], hiddenIds:
/// string[], query: ProfileChooserQuery }` in, a [`ProfileChooserView`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn profile_chooser_view_json(input_json: &str) -> Result<String, String> {
    let input: ProfileChooserInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&profile_chooser_view(
        &input.profiles,
        &input.hidden_ids,
        &input.query,
    ))
    .map_err(|e| e.to_string())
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

    // ── The profile chooser ─────────────────────────────────────────────

    fn chooser_rows() -> Vec<ProfileRow> {
        let mut rows = vec![
            row("a", "Adaptive v2"),
            row("b", "Blooming Espresso"),
            row("c", "Cremina lever machine"),
            row("d", "Default"),
            row("f", "Filter 2.1"),
            row("h", "House lever"),
            row("l", "Londonium"),
            row("t", "Traditional lever machine"),
        ];
        let used = [("h", 900), ("b", 800), ("a", 700), ("d", 600), ("l", 500)];
        for (id, ms) in used {
            rows.iter_mut().find(|r| r.id == id).unwrap().last_used_ms = Some(ms);
        }
        rows.iter_mut().find(|r| r.id == "f").unwrap().beverage_type = Some("pourover".to_owned());
        rows.iter_mut().find(|r| r.id == "t").unwrap().pinned = true;
        rows
    }

    fn chooser(chip: Option<&str>, text: &str, selected: Option<&str>) -> ProfileChooserView {
        profile_chooser_view(
            &chooser_rows(),
            &["c".to_owned()],
            &ProfileChooserQuery {
                chip: chip.map(str::to_owned),
                text: text.to_owned(),
                selected_id: selected.map(str::to_owned),
            },
        )
    }

    fn chip_of<'a>(v: &'a ProfileChooserView, id: &str) -> Option<&'a ProfileChip> {
        v.chips.iter().find(|c| c.id == id)
    }

    #[test]
    fn the_chooser_opens_on_used_lately_then_the_selected_pinned_and_a_to_z() {
        let v = chooser(None, "", Some("f"));
        assert_eq!(
            v.recent_ids,
            ["h", "b", "a", "d"],
            "the four last used, newest first"
        );
        // The rest: the selected one, pinned, then A to Z; the hidden built-in
        // (c) is left out.
        assert_eq!(v.ids, ["f", "t", "l"]);
        assert!(chip_of(&v, "all").unwrap().selected);
        assert_eq!(chip_of(&v, "all").unwrap().count, 7);
        assert_eq!(chip_of(&v, "recent").unwrap().count, 4);
        assert_eq!(chip_of(&v, "pinned").unwrap().count, 1);
    }

    #[test]
    fn a_search_narrows_to_the_matches_used_lately_first() {
        let v = chooser(None, "LEVER", None);
        assert!(
            v.recent_ids.is_empty(),
            "no Used lately section while searching"
        );
        // Pinned first, then by last use; the hidden Cremina stays out.
        assert_eq!(v.ids, ["t", "h"]);
        assert_eq!(
            chip_of(&v, "all").unwrap().count,
            2,
            "chips count given the search"
        );
        assert_eq!(chip_of(&v, "recent").unwrap().count, 1);
        assert!(
            chip_of(&v, "b:pourover").is_none(),
            "a chip that would show nothing is left out"
        );
    }

    #[test]
    fn a_chip_filters_and_used_lately_keeps_recency_order() {
        let pour = chooser(Some("b:pourover"), "", None);
        assert_eq!(pour.ids, ["f"]);
        assert!(chip_of(&pour, "b:pourover").unwrap().selected);
        assert!(!chip_of(&pour, "all").unwrap().selected);
        assert_eq!(chooser(Some("pinned"), "", None).ids, ["t"]);
        assert_eq!(
            chooser(Some("recent"), "", Some("d")).ids,
            ["h", "b", "a", "d"],
            "recency, no floating"
        );
        assert_eq!(
            chooser(Some("all"), "", None),
            chooser(None, "", None),
            "all is no chip"
        );
    }

    #[test]
    fn the_chooser_over_json_round_trips() {
        let input = serde_json::json!({
            "profiles": chooser_rows(),
            "hiddenIds": [],
            "query": { "chip": null, "text": "lever", "selectedId": "h" },
        });
        let out: ProfileChooserView =
            serde_json::from_str(&profile_chooser_view_json(&input.to_string()).unwrap()).unwrap();
        assert_eq!(out.ids, ["h", "t", "c"]);
        assert!(profile_chooser_view_json("{").is_err());
    }

    #[test]
    fn a_profile_subline_names_the_author_and_the_drink() {
        assert_eq!(
            profile_subline("Decent", Some("espresso")),
            "Decent · Espresso"
        );
        assert_eq!(profile_subline(" ", Some("pourover")), "Pour over");
        assert_eq!(
            profile_subline("Example Roaster", None),
            "Example Roaster · Espresso"
        );
        assert_eq!(profile_subline("", Some("cleaning")), "Cleaning");
    }
}
