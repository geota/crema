//! The bag list and the roaster directory as view models (#605 LV1, #622,
//! #633): the one place their filter, sort, pinning and counts are decided.
//!
//! Each shell (web wide and phone, Android tablet and phone) used to sort
//! these lists itself, so the Beans library opened in a different order on
//! web and Android, "Roast" meant roast date on one and roast level on the
//! other, and the roaster directory had a sort control on web only. Now a
//! shell hands the records and its selections in and draws what comes back:
//!
//! - [`bean_list_view`]: the facets of [`filter_beans`], then the chosen sort
//!   ([`BeanSort`]), the loaded bag and favourites pinned on top, and
//!   relevance first while a search runs.
//! - [`roaster_list_view`]: duplicates, region and search, the chosen sort
//!   ([`RoasterSort`]), each roaster's live and archived bag counts, and the
//!   region options.
//! - [`list_sort_keys`]: each list's sort keys with their labels and icons,
//!   and the default key and direction, so every sort control draws the same
//!   pills.
//!
//! The rules both lists share:
//!
//! - Every key sorts ascending as "smallest first" and descending flips it,
//!   except that a record without the value (no roast date, unrated, no bag
//!   size) sinks to the end in both directions.
//! - Ties fall back to the name (A to Z, case aside), then the id, in both
//!   directions.
//! - While a search runs ([`ScoredId`] hits), the hits decide which rows show
//!   and the best match comes first; the chosen sort orders equal scores, and
//!   nothing is pinned (a search is a question, the answer is the best
//!   match). Otherwise the loaded bag comes first, then favourites, each
//!   group in the chosen order.
//!
//! The search itself stays in [`crate::bean_search`]: the shell already holds
//! the hits for highlighting, so a keystroke never searches twice.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bean::{Bean, Roaster, days_off_roast};
use crate::bean_filter::{BeanFilterQuery, BeanFilterResult, filter_beans};

/// A bag-list sort key. Ascending is "smallest first": freshest, oldest
/// added, oldest roast, lightest, A to Z, lowest rating, least left, least
/// used.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BeanSort {
    /// Days off roast (frozen days don't count). The default, ascending:
    /// freshest first.
    #[default]
    Freshest,
    /// When the bag was added (`createdAt`).
    Added,
    /// The roast date.
    RoastDate,
    /// The roast level, light to dark.
    RoastLevel,
    /// The bag's name.
    Name,
    /// The star rating; unrated bags sink.
    Rating,
    /// Grams left in the bag.
    Remaining,
    /// How much of the bag is used (1 − remaining / bag size); bags without
    /// a size sink.
    BurnRate,
}

/// A roaster-directory sort key.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoasterSort {
    /// Live (unarchived) bags from the roaster. The default, descending:
    /// most first.
    #[default]
    BagCount,
    /// The roaster's name.
    Name,
    /// When the roaster was last edited (`updatedAt`).
    Recent,
}

/// One search hit: the record and its relevance (higher is better).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoredId {
    pub id: String,
    pub score: f32,
}

/// The bag list's selections.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeanListQuery {
    /// The facets. Leave `matchIds` out: the search is `hits`.
    pub filter: BeanFilterQuery,
    /// The search's hits, or `None` when no search runs. An empty list is a
    /// search that matched nothing.
    #[serde(default)]
    pub hits: Option<Vec<ScoredId>>,
    pub sort: BeanSort,
    pub descending: bool,
    /// The loaded bag, pinned first outside a search.
    #[serde(default)]
    pub active_id: Option<String>,
    /// Now, in Unix ms: the reference for days off roast. Required (as are
    /// the facets and the sort), so a missing clock can't sort every bag as
    /// roasted today.
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
}

/// [`bean_list_view`]'s input over JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeanListInput {
    beans: Vec<Bean>,
    query: BeanListQuery,
}

/// The roaster directory's selections.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoasterListQuery {
    pub sort: RoasterSort,
    pub descending: bool,
    /// Only roasters in this country (case and spaces aside), or `None` for
    /// every region.
    pub region: Option<String>,
    /// Also list roasters merged into another (`canonicalRoasterId` set).
    pub show_duplicates: bool,
    /// The search's hits, or `None` when no search runs.
    pub hits: Option<Vec<ScoredId>>,
}

/// [`roaster_list_view`]'s input over JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoasterListInput {
    roasters: Vec<Roaster>,
    beans: Vec<Bean>,
    query: RoasterListQuery,
}

/// One roaster-directory row.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoasterListRow {
    pub id: String,
    /// Live bags: not archived, not deleted. The Bag count key sorts by it.
    pub bag_count: u32,
    /// Archived bags (not deleted), shown as a hint next to the count.
    pub archived_count: u32,
}

/// The roaster directory: rows in display order, and the region options.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoasterListView {
    pub rows: Vec<RoasterListRow>,
    /// Every country a live roaster names, once (case aside), A to Z. The
    /// region filter's options; "every region" is the shell's own pill.
    pub regions: Vec<String>,
}

/// Which list's sort keys [`list_sort_keys`] returns.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListKind {
    Beans,
    Roasters,
    /// The profile library ([`crate::profile_view::profile_library_view`]).
    Profiles,
    /// History's shot log (#641): the six keys of `de1_history::SortKey`,
    /// in its `ALL` order, so both shells offer the same ones.
    Shots,
}

/// [`list_sort_keys`]'s input.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SortKeysInput {
    pub list: ListKind,
}

/// One pill in a sort control.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SortKeyOption {
    /// The wire key ([`BeanSort`] / [`RoasterSort`]).
    pub key: String,
    pub label: String,
    /// A Phosphor icon name both shells draw.
    pub icon: String,
}

/// A sort control's keys, in display order, and its default.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SortKeyList {
    pub keys: Vec<SortKeyOption>,
    pub default_key: String,
    pub default_descending: bool,
}

fn option(key: &str, label: &str, icon: &str) -> SortKeyOption {
    SortKeyOption {
        key: key.to_owned(),
        label: label.to_owned(),
        icon: icon.to_owned(),
    }
}

/// The sort keys of `list`, with labels, icons and the default.
pub fn list_sort_keys(input: SortKeysInput) -> SortKeyList {
    match input.list {
        ListKind::Beans => SortKeyList {
            keys: vec![
                option("freshest", "Freshest", "clock"),
                option("added", "Recently added", "plus-circle"),
                option("roastDate", "Roast date", "calendar"),
                option("roastLevel", "Roast level", "fire"),
                option("name", "Name", "sort-ascending"),
                option("rating", "Rating", "star"),
                option("remaining", "Remaining", "gauge"),
                option("burnRate", "Burn rate", "flame"),
            ],
            default_key: "freshest".to_owned(),
            default_descending: false,
        },
        ListKind::Roasters => SortKeyList {
            keys: vec![
                option("bagCount", "Bag count", "coffee-bean"),
                option("name", "Name", "sort-ascending"),
                option("recent", "Recent", "clock"),
            ],
            default_key: "bagCount".to_owned(),
            default_descending: true,
        },
        ListKind::Profiles => SortKeyList {
            keys: vec![
                option("recent", "Recent", "clock"),
                option("name", "Name", "sort-ascending"),
                option("dose", "Dose", "scales"),
                option("roast", "Roast", "fire"),
                option("beverage", "Beverage", "coffee"),
                option("author", "Author", "pencil-simple"),
            ],
            default_key: "recent".to_owned(),
            default_descending: true,
        },
        ListKind::Shots => SortKeyList {
            keys: vec![
                option("date", "Date", "calendar"),
                option("rating", "Rating", "star"),
                option("profile", "Profile", "list-bullets"),
                option("bean", "Bean", "coffee-bean"),
                option("yield", "Yield", "scales"),
                option("time", "Time", "timer"),
            ],
            default_key: "date".to_owned(),
            default_descending: true,
        },
    }
}

/// How many options a filter row shows as pills before the rest go in a
/// "More…" menu (X10, #643). Both shells' History profile pills use it.
pub const FILTER_PILL_CAP: usize = 6;

/// [`filter_pills`]'s input: a filter's options in display order (most used
/// first, as the facets give them) and the one selected, if any.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterPillsInput {
    pub options: Vec<String>,
    #[serde(default)]
    pub selected: Option<String>,
}

/// Which options show as pills and which go in "More…".
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterPills {
    pub pills: Vec<String>,
    /// The rest, in the given order; empty means no "More…" menu.
    pub more: Vec<String>,
}

/// Split a filter's options into pills and a "More…" menu (X10, #643): the
/// first [`FILTER_PILL_CAP`] are pills. A selected option outside them is
/// shown as one more pill, even when no shot has it any more, so what
/// filters the list is always on screen and can be cleared.
#[must_use]
pub fn filter_pills(input: &FilterPillsInput) -> FilterPills {
    let mut seen = std::collections::HashSet::new();
    let options: Vec<&String> = input.options.iter().filter(|o| seen.insert(*o)).collect();
    let mut pills: Vec<String> = options
        .iter()
        .take(FILTER_PILL_CAP)
        .map(|o| (*o).clone())
        .collect();
    let mut more: Vec<String> = options
        .iter()
        .skip(FILTER_PILL_CAP)
        .map(|o| (*o).clone())
        .collect();
    if let Some(sel) = &input.selected
        && !pills.contains(sel)
    {
        more.retain(|o| o != sel);
        pills.push(sel.clone());
    }
    FilterPills { pills, more }
}

/// [`filter_pills`] over JSON: a [`FilterPillsInput`] in, a [`FilterPills`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn filter_pills_json(input_json: &str) -> Result<String, String> {
    let input: FilterPillsInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&filter_pills(&input)).map_err(|e| e.to_string())
}

/// [`list_sort_keys`] over JSON: a [`SortKeysInput`] in, a [`SortKeyList`] out.
pub fn list_sort_keys_json(input_json: &str) -> Result<String, String> {
    let input: SortKeysInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&list_sort_keys(input)).map_err(|e| e.to_string())
}

/// A sort value: totally ordered, `None` sinks.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub(crate) enum Key<'a> {
    Int(i64),
    Num(f64),
    Text(&'a str),
}

/// Compare two optional keys: present ones in `descending` order, a missing
/// one after every present one in both directions.
pub(crate) fn cmp_keys(a: Option<&Key>, b: Option<&Key>, descending: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let asc = a.partial_cmp(b).unwrap_or(Ordering::Equal);
            if descending { asc.reverse() } else { asc }
        }
    }
}

/// The name tiebreak: A to Z with case aside, then exact, then the id.
pub(crate) fn cmp_names(a: (&str, &str), b: (&str, &str)) -> Ordering {
    a.0.to_lowercase()
        .cmp(&b.0.to_lowercase())
        .then_with(|| a.0.cmp(b.0))
        .then_with(|| a.1.cmp(b.1))
}

fn present(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|v| !v.is_empty())
}

fn bean_key(b: &Bean, sort: BeanSort, now_ms: i64) -> Option<Key<'_>> {
    match sort {
        BeanSort::Freshest => present(b.roasted_on.as_deref())
            .and_then(|d| {
                days_off_roast(d, b.frozen_on.as_deref(), b.defrosted_on.as_deref(), now_ms)
            })
            .map(Key::Int),
        BeanSort::Added => Some(Key::Int(b.created_at)),
        BeanSort::RoastDate => present(b.roasted_on.as_deref()).map(Key::Text),
        BeanSort::RoastLevel => b.roast_level.map(|l| Key::Int(i64::from(l))),
        BeanSort::Name => None, // the tiebreak is the order
        BeanSort::Rating => (b.rating > 0).then(|| Key::Int(i64::from(b.rating))),
        BeanSort::Remaining => Some(Key::Num(f64::from(b.remaining))),
        BeanSort::BurnRate => (b.bag_size > 0.0)
            .then(|| Key::Num(1.0 - f64::from(b.remaining) / f64::from(b.bag_size))),
    }
}

/// Reorder `rows` (already in the chosen sort) by relevance, best first,
/// keeping the chosen order between equal scores.
fn by_relevance<T>(rows: &mut [T], score: impl Fn(&T) -> f32) {
    rows.sort_by(|a, b| score(b).total_cmp(&score(a)));
}

fn scores(hits: &[ScoredId]) -> HashMap<&str, f32> {
    hits.iter().map(|h| (h.id.as_str(), h.score)).collect()
}

/// The bag list: [`filter_beans`]'s facets and counts, with `ids` in display
/// order (see the module docs for the order).
pub fn bean_list_view(beans: &[Bean], query: &BeanListQuery) -> BeanFilterResult {
    let filter = BeanFilterQuery {
        match_ids: query
            .hits
            .as_ref()
            .map(|h| h.iter().map(|s| s.id.clone()).collect()),
        ..query.filter.clone()
    };
    let mut result = filter_beans(beans, &filter);
    let by_id: HashMap<&str, &Bean> = beans.iter().map(|b| (b.id.as_str(), b)).collect();
    let mut rows: Vec<(&Bean, Option<Key>)> = result
        .ids
        .iter()
        .filter_map(|id| by_id.get(id.as_str()).copied())
        .map(|b| (b, bean_key(b, query.sort, query.now_ms)))
        .collect();
    rows.sort_by(|(a, ka), (b, kb)| {
        cmp_keys(ka.as_ref(), kb.as_ref(), query.descending).then_with(|| {
            let names = cmp_names((&a.name, &a.id), (&b.name, &b.id));
            // Name is the key itself, so its direction applies to it.
            if query.sort == BeanSort::Name && query.descending {
                names.reverse()
            } else {
                names
            }
        })
    });
    if let Some(hits) = &query.hits {
        let s = scores(hits);
        by_relevance(&mut rows, |(b, _)| {
            s.get(b.id.as_str()).copied().unwrap_or(f32::MIN)
        });
    } else {
        let active = query.active_id.as_deref();
        let rank = |b: &Bean| u8::from(Some(b.id.as_str()) == active) * 2 + u8::from(b.favourite);
        rows.sort_by_key(|(b, _)| std::cmp::Reverse(rank(b)));
    }
    result.ids = rows.into_iter().map(|(b, _)| b.id.clone()).collect();
    result
}

/// [`bean_list_view`] over JSON: `{ beans: Bean[], query: BeanListQuery }`
/// in, a [`BeanFilterResult`] out.
pub fn bean_list_view_json(input_json: &str) -> Result<String, String> {
    let input: BeanListInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&bean_list_view(&input.beans, &input.query)).map_err(|e| e.to_string())
}

fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

/// The roaster directory: rows in display order with their bag counts, and
/// the region options (see the module docs for the order).
pub fn roaster_list_view(
    roasters: &[Roaster],
    beans: &[Bean],
    query: &RoasterListQuery,
) -> RoasterListView {
    let live_roasters: Vec<&Roaster> = roasters.iter().filter(|r| r.deleted_at.is_none()).collect();

    let mut regions: Vec<&str> = live_roasters
        .iter()
        .filter_map(|r| present(r.country.as_deref()))
        .collect();
    regions.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
    regions.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());

    let mut live: HashMap<&str, u32> = HashMap::new();
    let mut archived: HashMap<&str, u32> = HashMap::new();
    for b in beans.iter().filter(|b| b.deleted_at.is_none()) {
        if let Some(id) = b.roaster_id.as_deref() {
            let counts = if b.archived_at.is_some() {
                &mut archived
            } else {
                &mut live
            };
            *counts.entry(id).or_default() += 1;
        }
    }

    let region = query.region.as_deref().map(fold);
    let matched: Option<HashSet<&str>> = query
        .hits
        .as_ref()
        .map(|h| h.iter().map(|s| s.id.as_str()).collect());
    let mut rows: Vec<(&Roaster, RoasterListRow)> = live_roasters
        .into_iter()
        .filter(|r| query.show_duplicates || r.canonical_roaster_id.is_none())
        .filter(|r| {
            region
                .as_ref()
                .is_none_or(|want| r.country.as_deref().map(fold).as_ref() == Some(want))
        })
        .filter(|r| matched.as_ref().is_none_or(|m| m.contains(r.id.as_str())))
        .map(|r| {
            let row = RoasterListRow {
                id: r.id.clone(),
                bag_count: live.get(r.id.as_str()).copied().unwrap_or(0),
                archived_count: archived.get(r.id.as_str()).copied().unwrap_or(0),
            };
            (r, row)
        })
        .collect();
    let key = |r: &Roaster, row: &RoasterListRow| match query.sort {
        RoasterSort::BagCount => Some(Key::Int(i64::from(row.bag_count))),
        RoasterSort::Name => None,
        RoasterSort::Recent => Some(Key::Int(r.updated_at)),
    };
    rows.sort_by(|(a, ra), (b, rb)| {
        cmp_keys(key(a, ra).as_ref(), key(b, rb).as_ref(), query.descending).then_with(|| {
            let names = cmp_names((&a.name, &a.id), (&b.name, &b.id));
            if query.sort == RoasterSort::Name && query.descending {
                names.reverse()
            } else {
                names
            }
        })
    });
    if let Some(hits) = &query.hits {
        let s = scores(hits);
        by_relevance(&mut rows, |(r, _)| {
            s.get(r.id.as_str()).copied().unwrap_or(f32::MIN)
        });
    }
    RoasterListView {
        rows: rows.into_iter().map(|(_, row)| row).collect(),
        regions: regions.into_iter().map(str::to_owned).collect(),
    }
}

/// [`roaster_list_view`] over JSON: `{ roasters: Roaster[], beans: Bean[],
/// query: RoasterListQuery }` in, a [`RoasterListView`] out.
pub fn roaster_list_view_json(input_json: &str) -> Result<String, String> {
    let input: RoasterListInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&roaster_list_view(
        &input.roasters,
        &input.beans,
        &input.query,
    ))
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;
    /// 2026-03-01 at noon UTC.
    const NOW: i64 = 1_772_366_400_000;

    fn bag(id: &str, name: &str) -> Bean {
        Bean::new(id.into(), name.into(), 0)
    }

    fn query(sort: BeanSort, descending: bool) -> BeanListQuery {
        BeanListQuery {
            filter: BeanFilterQuery::default(),
            hits: None,
            sort,
            descending,
            active_id: None,
            now_ms: NOW,
        }
    }

    fn ids(r: &BeanFilterResult) -> Vec<&str> {
        r.ids.iter().map(String::as_str).collect()
    }

    fn roasted(mut b: Bean, date: &str) -> Bean {
        b.roasted_on = Some(date.into());
        b
    }

    #[test]
    fn freshest_is_the_default_and_a_missing_roast_date_sinks_both_ways() {
        let beans = vec![
            roasted(bag("old", "Old"), "2026-02-01"),
            bag("none", "Undated"),
            roasted(bag("new", "New"), "2026-02-25"),
        ];
        let q = BeanListQuery {
            sort: BeanSort::default(),
            ..query(BeanSort::Freshest, false)
        };
        assert_eq!(ids(&bean_list_view(&beans, &q)), ["new", "old", "none"]);
        let desc = query(BeanSort::Freshest, true);
        assert_eq!(ids(&bean_list_view(&beans, &desc)), ["old", "new", "none"]);
    }

    #[test]
    fn frozen_days_do_not_age_a_bag() {
        // Roasted earlier, but frozen for most of the time since.
        let mut frozen = roasted(bag("frozen", "Frozen"), "2026-01-01");
        frozen.frozen_on = Some("2026-01-03".into());
        let beans = vec![roasted(bag("fresh", "Fresh"), "2026-02-20"), frozen];
        let r = bean_list_view(&beans, &query(BeanSort::Freshest, false));
        assert_eq!(ids(&r), ["frozen", "fresh"]);
    }

    #[test]
    fn roast_date_and_roast_level_are_different_keys() {
        let mut light_old = roasted(bag("a", "A"), "2026-01-01");
        light_old.roast_level = Some(2);
        let mut dark_new = roasted(bag("b", "B"), "2026-02-01");
        dark_new.roast_level = Some(8);
        let beans = vec![dark_new, light_old];
        let date = bean_list_view(&beans, &query(BeanSort::RoastDate, true));
        assert_eq!(ids(&date), ["b", "a"]);
        let level = bean_list_view(&beans, &query(BeanSort::RoastLevel, true));
        assert_eq!(ids(&level), ["b", "a"]);
        let level_asc = bean_list_view(&beans, &query(BeanSort::RoastLevel, false));
        assert_eq!(ids(&level_asc), ["a", "b"]);
    }

    #[test]
    fn added_sorts_by_creation_not_by_edit() {
        let mut first = bag("first", "First");
        first.created_at = 1;
        first.updated_at = 100; // edited last
        let mut second = bag("second", "Second");
        second.created_at = 2;
        second.updated_at = 2;
        let r = bean_list_view(&[first, second], &query(BeanSort::Added, true));
        assert_eq!(ids(&r), ["second", "first"]);
    }

    #[test]
    fn ties_fall_back_to_name_in_both_directions() {
        let beans = vec![bag("c", "cherry"), bag("a", "Apple"), bag("b", "banana")];
        for desc in [false, true] {
            let r = bean_list_view(&beans, &query(BeanSort::Added, desc));
            assert_eq!(ids(&r), ["a", "b", "c"], "descending {desc}");
        }
        let by_name = bean_list_view(&beans, &query(BeanSort::Name, true));
        assert_eq!(ids(&by_name), ["c", "b", "a"]);
    }

    #[test]
    fn unrated_and_sizeless_bags_sink() {
        let mut rated = bag("rated", "Z rated");
        rated.rating = 2;
        let unrated = bag("unrated", "A unrated");
        let r = bean_list_view(
            &[unrated.clone(), rated.clone()],
            &query(BeanSort::Rating, false),
        );
        assert_eq!(ids(&r), ["rated", "unrated"]);
        let mut half = bag("half", "Z half");
        half.bag_size = 250.0;
        half.remaining = 125.0;
        let r = bean_list_view(&[unrated, half], &query(BeanSort::BurnRate, false));
        assert_eq!(ids(&r), ["half", "unrated"]);
    }

    #[test]
    fn loaded_then_favourites_are_pinned_outside_a_search() {
        let mut fav = bag("fav", "Fav");
        fav.favourite = true;
        let beans = vec![bag("a", "A"), fav, bag("loaded", "Loaded")];
        let q = BeanListQuery {
            active_id: Some("loaded".into()),
            ..query(BeanSort::Name, false)
        };
        assert_eq!(ids(&bean_list_view(&beans, &q)), ["loaded", "fav", "a"]);
    }

    #[test]
    fn relevance_wins_while_searching_and_the_sort_breaks_ties() {
        let mut fav = bag("fav", "Fav");
        fav.favourite = true;
        let beans = vec![bag("a", "A"), fav, bag("b", "B"), bag("miss", "Miss")];
        let q = BeanListQuery {
            active_id: Some("a".into()),
            hits: Some(vec![
                ScoredId {
                    id: "b".into(),
                    score: 2.0,
                },
                ScoredId {
                    id: "a".into(),
                    score: 1.0,
                },
                ScoredId {
                    id: "fav".into(),
                    score: 2.0,
                },
            ]),
            ..query(BeanSort::Name, true)
        };
        let r = bean_list_view(&beans, &q);
        assert_eq!(ids(&r), ["fav", "b", "a"]);
        assert_eq!(r.status_counts.all, 3);
    }

    #[test]
    fn facets_still_apply() {
        let mut archived = bag("x", "X");
        archived.archived_at = Some(1);
        let r = bean_list_view(&[archived, bag("a", "A")], &query(BeanSort::Name, false));
        assert_eq!(ids(&r), ["a"]);
        assert_eq!(r.archived_hidden, 1);
    }

    #[test]
    fn bean_json_requires_the_clock_and_a_known_key() {
        let q = r#""filter":{},"sort":"freshest","descending":false"#;
        let out =
            bean_list_view_json(&format!(r#"{{"beans":[],"query":{{{q},"nowMs":0}}}}"#)).unwrap();
        assert!(out.contains(r#""ids":[]"#), "{out}");
        assert!(bean_list_view_json(&format!(r#"{{"beans":[],"query":{{{q}}}}}"#)).is_err());
        let old_key =
            r#"{"beans":[],"query":{"filter":{},"sort":"roast","descending":false,"nowMs":0}}"#;
        assert!(bean_list_view_json(old_key).is_err());
    }

    fn roaster(id: &str, name: &str, country: Option<&str>) -> Roaster {
        let mut r = Roaster::new(id.into(), name.into(), 0);
        r.country = country.map(Into::into);
        r
    }

    fn from(mut b: Bean, roaster: &str) -> Bean {
        b.roaster_id = Some(roaster.into());
        b
    }

    fn row_ids(v: &RoasterListView) -> Vec<&str> {
        v.rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn roasters_sort_by_live_bag_count_first() {
        let roasters = vec![
            roaster("one", "One", None),
            roaster("two", "Two", None),
            roaster("old", "Old", None),
        ];
        let mut archived = from(bag("x1", "x"), "old");
        archived.archived_at = Some(1);
        let mut archived2 = from(bag("x2", "x"), "old");
        archived2.archived_at = Some(1);
        let mut gone = from(bag("g", "g"), "one");
        gone.deleted_at = Some(1);
        let beans = vec![
            from(bag("a", "a"), "one"),
            from(bag("b", "b"), "two"),
            from(bag("c", "c"), "two"),
            from(bag("d", "d"), "old"),
            archived,
            archived2,
            gone,
        ];
        let q = RoasterListQuery {
            descending: true,
            ..RoasterListQuery::default()
        };
        let v = roaster_list_view(&roasters, &beans, &q);
        // Old has 3 bags but only 1 live: it ties with One, then by name.
        assert_eq!(row_ids(&v), ["two", "old", "one"]);
        assert_eq!(
            v.rows[1],
            RoasterListRow {
                id: "old".into(),
                bag_count: 1,
                archived_count: 2
            }
        );
        assert_eq!(v.rows[2].bag_count, 1);
    }

    #[test]
    fn region_duplicates_and_search_filter_the_directory() {
        let mut dupe = roaster("dupe", "Dupe", Some("Japan"));
        dupe.canonical_roaster_id = Some("tokyo".into());
        let mut gone = roaster("gone", "Gone", Some("Peru"));
        gone.deleted_at = Some(1);
        let roasters = vec![
            roaster("tokyo", "Tokyo", Some("Japan")),
            roaster("kyoto", "Kyoto", Some(" japan ")),
            roaster("oslo", "Oslo", Some("Norway")),
            roaster("none", "Nowhere", None),
            dupe,
            gone,
        ];
        let q = RoasterListQuery {
            sort: RoasterSort::Name,
            region: Some("JAPAN".into()),
            ..RoasterListQuery::default()
        };
        let v = roaster_list_view(&roasters, &[], &q);
        assert_eq!(row_ids(&v), ["kyoto", "tokyo"]);
        assert_eq!(v.regions, ["Japan", "Norway"]);
        let dupes = RoasterListQuery {
            show_duplicates: true,
            ..q.clone()
        };
        assert_eq!(
            row_ids(&roaster_list_view(&roasters, &[], &dupes)),
            ["dupe", "kyoto", "tokyo"]
        );
        let search = RoasterListQuery {
            region: None,
            hits: Some(vec![
                ScoredId {
                    id: "oslo".into(),
                    score: 1.0,
                },
                ScoredId {
                    id: "tokyo".into(),
                    score: 3.0,
                },
            ]),
            ..q
        };
        assert_eq!(
            row_ids(&roaster_list_view(&roasters, &[], &search)),
            ["tokyo", "oslo"]
        );
    }

    #[test]
    fn recent_sorts_by_last_edit() {
        let mut a = roaster("a", "A", None);
        a.updated_at = 5 * DAY;
        let mut b = roaster("b", "B", None);
        b.updated_at = DAY;
        let q = RoasterListQuery {
            sort: RoasterSort::Recent,
            descending: true,
            ..RoasterListQuery::default()
        };
        assert_eq!(row_ids(&roaster_list_view(&[b, a], &[], &q)), ["a", "b"]);
    }

    #[test]
    fn sort_keys_name_each_list_and_its_default() {
        let beans = list_sort_keys(SortKeysInput {
            list: ListKind::Beans,
        });
        assert_eq!(beans.default_key, "freshest");
        assert!(!beans.default_descending);
        // Every key parses as a BeanSort.
        for k in &beans.keys {
            let parsed: BeanSort = serde_json::from_str(&format!("\"{}\"", k.key)).unwrap();
            assert_eq!(
                serde_json::to_string(&parsed).unwrap(),
                format!("\"{}\"", k.key)
            );
        }
        let roasters = list_sort_keys(SortKeysInput {
            list: ListKind::Roasters,
        });
        assert_eq!(roasters.default_key, "bagCount");
        assert!(roasters.default_descending);
        for k in &roasters.keys {
            let _: RoasterSort = serde_json::from_str(&format!("\"{}\"", k.key)).unwrap();
        }
        let profiles = list_sort_keys(SortKeysInput {
            list: ListKind::Profiles,
        });
        assert_eq!(profiles.default_key, "recent");
        assert!(profiles.default_descending);
        for k in &profiles.keys {
            let parsed: crate::profile_view::ProfileSort =
                serde_json::from_str(&format!("\"{}\"", k.key)).unwrap();
            assert_eq!(
                serde_json::to_string(&parsed).unwrap(),
                format!("\"{}\"", k.key)
            );
        }
        assert!(list_sort_keys_json(r#"{"list":"grinders"}"#).is_err());
        let shots = list_sort_keys(SortKeysInput {
            list: ListKind::Shots,
        });
        assert_eq!(shots.default_key, "date");
        assert!(shots.default_descending);
        assert_eq!(shots.keys.len(), 6);
    }

    fn pills(options: &[&str], selected: Option<&str>) -> FilterPills {
        filter_pills(&FilterPillsInput {
            options: options.iter().map(|s| (*s).to_owned()).collect(),
            selected: selected.map(str::to_owned),
        })
    }

    #[test]
    fn six_or_fewer_options_are_all_pills() {
        let p = pills(&["a", "b", "c", "d", "e", "f"], None);
        assert_eq!(p.pills, ["a", "b", "c", "d", "e", "f"]);
        assert!(p.more.is_empty());
        assert_eq!(pills(&[], None), FilterPills::default());
    }

    #[test]
    fn options_past_the_cap_go_in_more_in_order() {
        let p = pills(&["a", "b", "c", "d", "e", "f", "g", "h"], Some("b"));
        assert_eq!(p.pills, ["a", "b", "c", "d", "e", "f"]);
        assert_eq!(p.more, ["g", "h"]);
    }

    #[test]
    fn a_selected_option_past_the_cap_stays_a_pill() {
        let p = pills(&["a", "b", "c", "d", "e", "f", "g", "h"], Some("h"));
        assert_eq!(p.pills, ["a", "b", "c", "d", "e", "f", "h"]);
        assert_eq!(p.more, ["g"]);
        // Selected but no longer among the options (its shots were deleted).
        let p = pills(&["a"], Some("gone"));
        assert_eq!(p.pills, ["a", "gone"]);
        assert!(p.more.is_empty());
    }

    #[test]
    fn duplicate_options_count_once() {
        let p = pills(&["a", "a", "b", "c", "d", "e", "f", "g"], None);
        assert_eq!(p.pills, ["a", "b", "c", "d", "e", "f"]);
        assert_eq!(p.more, ["g"]);
    }
}
