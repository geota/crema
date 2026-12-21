//! What the import preview says (designs/recipes/model.html, screen 3): one
//! row per thing the file names, with what becomes of it here. Both shells
//! show these rows as they are, so they can't word them differently.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use super::{Draft, ImportLibraryFacts, ImportMatch, profile_key, same, unique_name};
use crate::cup_lines::{num, temp, weight};
use crate::recipe::RECIPE_DOC_V;
use crate::recipe_view::ViewUnits;

/// How a row turned out, for its icon and colour.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportRowKind {
    /// Found here, or carried as it is.
    Ok,
    /// Added to the library.
    New,
    /// Needs a look.
    Warn,
    /// Left out.
    Drop,
    /// Kept or moved.
    Info,
}

/// One row of "How it matched".
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRow {
    pub kind: ImportRowKind,
    /// "Profile", "Step 4".
    pub what: String,
    /// What the file has.
    pub theirs: String,
    /// What becomes of it.
    pub ours: String,
    /// What the person has to choose before the import, with `ours` as the
    /// question; `None` = there is nothing to choose.
    pub choice: Option<ImportChoice>,
}

/// A reference the file leaves open: nothing is picked for the person.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportChoice {
    /// The [`ImportMatch::key`] the choice is sent back under.
    pub key: String,
    pub options: Vec<ImportOption>,
    /// What choosing none of them does: the choice `null`.
    pub none: String,
}

/// One of this library's that may be meant.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOption {
    pub id: String,
    pub name: String,
}

impl ImportRow {
    pub(super) fn new(
        kind: ImportRowKind,
        what: &str,
        theirs: impl Into<String>,
        ours: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            what: what.into(),
            theirs: theirs.into(),
            ours: ours.into(),
            choice: None,
        }
    }
}

use ImportRowKind::{Drop, Info, New, Ok as Same, Warn};

/// What to call a file of `format`.
pub(super) fn format_label(format: &str) -> &'static str {
    match format {
        "crema" => "Crema recipe",
        "decaid" => "decaid workflow",
        "decenza" => "Decenza recipe",
        "dsx2" => "DSx2 favourite",
        "xbloom" => "xBloom recipe",
        _ => "Recipe",
    }
}

/// `parts` with a middle dot between.
pub(super) fn dots(parts: impl IntoIterator<Item = String>) -> String {
    parts.into_iter().collect::<Vec<_>>().join(" \u{b7} ")
}

// Recipe quantities are f32.
#[expect(clippy::cast_possible_truncation)]
fn float(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

/// "18 g → 1:2.2", of a Shot step an outside file made.
pub(super) fn shot(step: &Value, units: &ViewUnits) -> ImportRow {
    let y = &step["yieldTarget"];
    let out = float(&y["value"]).map(|n| {
        if y["mode"] == "ratio" {
            format!("1:{}", num(n, 2))
        } else {
            weight(n, &units.weight)
        }
    });
    let dose = float(&step["doseG"]).map(|g| weight(g, &units.weight));
    let (theirs, ours) = match (dose, out) {
        (Some(d), Some(out)) => (format!("{d} \u{2192} {out}"), "in the Shot step"),
        (Some(d), None) => (
            format!("{d} in"),
            "in the Shot step; the yield follows the profile",
        ),
        (None, Some(out)) => (
            format!("{out} out"),
            "in the Shot step; the dose follows the profile",
        ),
        (None, None) => ("not in the file".into(), "both follow the profile"),
    };
    ImportRow::new(Same, "Dose, yield", theirs, ours)
}

/// "100 g · 90 °C · order: before", of a Decenza Water step.
pub(super) fn water(step: &Value, before: bool, units: &ViewUnits) -> ImportRow {
    let amount = float(&step["amount"]["value"]).map(|n| {
        if step["amount"]["mode"] == "volumeMl" {
            format!("{} ml", num(n, 0))
        } else {
            weight(n, &units.weight)
        }
    });
    let heat = float(&step["tempC"]).map(|c| temp(c, &units.temp));
    let order = format!("order: {}", if before { "before" } else { "after" });
    ImportRow::new(
        Same,
        "Water",
        dots(amount.into_iter().chain(heat).chain([order])),
        if before {
            "Hot water step first"
        } else {
            "Hot water step last"
        },
    )
}

/// decaid's steam, hot water and rinse settings. It keeps them with every
/// workflow, used or not, so they say nothing of the drink.
pub(super) fn decaid_settings(v: &Value, units: &ViewUnits) -> Vec<ImportRow> {
    [
        ("Steam", "steamSettings"),
        ("Hot water", "hotWaterData"),
        ("Rinse", "rinseData"),
    ]
    .into_iter()
    .filter(|(_, key)| v[key].is_object())
    .map(|(what, key)| {
        let b = &v[key];
        let amount = if key == "hotWaterData" {
            float(&b["volume"]).map(|n| format!("{} ml", num(n, 0)))
        } else {
            float(&b["duration"]).map(|n| format!("{} s", num(n, 0)))
        };
        let heat = float(&b["targetTemperature"]).map(|c| temp(c, &units.temp));
        ImportRow::new(
            Drop,
            what,
            dots(amount.into_iter().chain(heat)),
            "not carried: decaid keeps this with every workflow",
        )
    })
    .collect()
}

/// The file's grinder settings for a model Crema sets, when one of their
/// values can't be read: picking the recipe sends none of them
/// ([`crate::recipe_grinder_apply`]).
fn unreadable_grinder_settings(d: &Draft) -> Vec<ImportRow> {
    d.grinder_settings
        .iter()
        .filter(|g| !crate::grinder_settings::grinder_settings_well_formed(&g["settings"]))
        .filter_map(|g| {
            let model = g["grinderModel"].as_str()?;
            crate::grinder_settings::grinder_settable_for(Some(model))?;
            let name = crate::grinder_catalogue::catalogue_entry(model)?.name();
            Some(ImportRow::new(
                Warn,
                "Grinder settings",
                name,
                "a value Crema can\u{2019}t read: none of them is sent",
            ))
        })
        .collect()
}

/// What a tag in `requires` stands for, in words.
fn required(tag: &str) -> &str {
    match tag {
        "steam" => "steam",
        "water-volume" => "water by volume",
        "water-flow" => "its own water flow",
        "shot-volume" => "a shot stopped by volume",
        "direct-control-profile" => "a direct-control profile",
        other => other,
    }
}

/// Why a stored recipe this build can't read can't be made, for its card in
/// the library.
pub(crate) fn unusable_line(row: &Value) -> &'static str {
    let ours = row["v"].as_u64() == Some(u64::from(RECIPE_DOC_V));
    if ours && row["provenance"]["format"] == "xbloom" {
        NO_XBLOOM
    } else {
        "Needs a newer Crema"
    }
}

const NO_XBLOOM: &str = "Crema can\u{2019}t guide xBloom recipes yet";

/// The closing row of a recipe this build keeps but can't make.
fn gate(d: &Draft) -> Option<ImportRow> {
    if d.requires.is_empty() {
        return None;
    }
    let (theirs, ours) = if d.format == "xbloom" {
        ("xBloom\u{2019}s own pours".to_owned(), NO_XBLOOM)
    } else {
        // A file can list very many.
        let mut words: Vec<&str> = d.requires.iter().take(5).map(|t| required(t)).collect();
        if d.requires.len() > words.len() {
            words.push("more");
        }
        (words.join(", "), "needs a newer Crema")
    };
    Some(ImportRow::new(
        Warn,
        "To make it",
        theirs,
        format!("{ours}: kept, but it can\u{2019}t be made here"),
    ))
}

fn found<'a>(matches: &'a [ImportMatch], key: &str) -> (Option<&'a str>, &'a [String]) {
    matches
        .iter()
        .find(|m| m.key == key)
        .map_or((None, &[]), |m| (m.suggested_id.as_deref(), &m.candidates))
}

const CHOOSE: &str = "more than one fits: choose";
const WITHOUT: &str = "Import without it";

/// `row` as a question: which of `options` is meant, or `none` of them.
fn choose(
    mut row: ImportRow,
    key: &str,
    ours: &str,
    options: impl Iterator<Item = (String, String)>,
    none: &str,
) -> ImportRow {
    row.kind = Warn;
    row.ours = ours.into();
    row.choice = Some(ImportChoice {
        key: key.into(),
        options: options
            .map(|(id, name)| ImportOption { id, name })
            .collect(),
        none: none.into(),
    });
    row
}

fn profile_rows(d: &Draft, l: &ImportLibraryFacts, matches: &[ImportMatch]) -> Vec<ImportRow> {
    let mut rows = Vec::new();
    let what = "Profile";
    // A Crema file names the others by id: built-ins, or one it lacks.
    let mut seen: Vec<&str> = d
        .profiles
        .iter()
        .filter_map(|p| p.source_id.as_deref())
        .collect();
    if d.profiles.iter().all(|p| p.source_id.is_some()) {
        for step in d.steps.iter().filter(|s| s["kind"] == "shot") {
            let Some(id) = super::crema_profile_id(step).filter(|id| !seen.contains(id)) else {
                continue;
            };
            seen.push(id);
            let builtin = crate::builtin_profiles().iter().find(|p| p.id == id);
            rows.push(match builtin {
                Some(p) => ImportRow::new(
                    Same,
                    what,
                    format!("{} \u{b7} built-in", p.title),
                    "yours, by id",
                ),
                None => {
                    let p = &step["profile"];
                    let name = p["name"].as_str().or(p["fallbackName"].as_str());
                    ImportRow::new(
                        Warn,
                        what,
                        name.unwrap_or("Untitled profile"),
                        "not in the file: choose one in the editor",
                    )
                }
            });
        }
    }
    let mut names: Vec<String> = l.profiles.iter().map(|p| p.name.clone()).collect();
    for (i, p) in d.profiles.iter().enumerate() {
        let key = profile_key(i);
        let (yours, candidates) = found(matches, &key);
        let Some(embedded) = &p.embedded else {
            let row = ImportRow::new(
                Warn,
                what,
                format!("\u{201c}{}\u{201d} by title", p.name),
                "",
            );
            rows.push(if candidates.is_empty() {
                ImportRow {
                    ours: "not in the file: choose one in the editor".into(),
                    ..row
                }
            } else {
                // The ones of that title lead: likely, but never certain.
                let (same_title, others): (Vec<_>, Vec<_>) =
                    l.profiles.iter().partition(|own| same(&own.name, &p.name));
                let options = same_title.into_iter().chain(others);
                choose(
                    row,
                    &key,
                    "not in the file: choose one",
                    options.map(|p| (p.id.clone(), p.name.clone())),
                    WITHOUT,
                )
            });
            continue;
        };
        let row = ImportRow::new(New, what, format!("{} \u{b7} in the file", p.name), "");
        rows.push(match yours {
            Some(id) => {
                let own = l.profiles.iter().find(|p| p.id == id);
                ImportRow {
                    kind: Same,
                    ours: match own.filter(|own| !same(&own.name, &p.name)) {
                        Some(own) => format!("your {}, by fingerprint", own.name),
                        None => "yours, by fingerprint".into(),
                    },
                    ..row
                }
            }
            None if !candidates.is_empty() => {
                let options = l.profiles.iter().filter(|p| candidates.contains(&p.id));
                let options = options.map(|p| (p.id.clone(), p.name.clone()));
                choose(row, &key, CHOOSE, options, "Add the one in the file")
            }
            None => {
                let name = unique_name(&embedded.name, &names);
                let ours = if name == embedded.name {
                    "new: added to Profiles".into()
                } else {
                    format!("new: added to Profiles as \u{201c}{name}\u{201d}")
                };
                names.push(name);
                ImportRow { ours, ..row }
            }
        });
        // What fitting it changed matters only when the file's copy is
        // added: one of yours is used as it is.
        if yours.is_none() {
            rows.extend(p.changed.iter().cloned());
        }
    }
    rows
}

/// Every row of `d`, in the sheet's order. `name` is the one it gets here.
pub(super) fn import_rows(
    d: &Draft,
    name: &str,
    l: &ImportLibraryFacts,
    matches: &[ImportMatch],
    units: &ViewUnits,
) -> Vec<ImportRow> {
    let mut rows = Vec::new();
    if name != d.name {
        rows.push(ImportRow::new(
            Warn,
            "Name",
            &d.name,
            format!("you have one: imports as \u{201c}{name}\u{201d}"),
        ));
    }
    rows.extend(profile_rows(d, l, matches));
    rows.extend(d.facts.iter().cloned());
    if let Some(c) = &d.coffee {
        let theirs = dots(c.name.iter().chain(&c.qualifier).cloned());
        rows.push(if found(matches, "coffee").0.is_some() {
            ImportRow::new(Same, "Coffee", theirs, "yours, by name and roaster")
        } else {
            let ours = "no open bag: kept as Usually with";
            ImportRow::new(Info, "Coffee", theirs, ours)
        });
    }
    if let Some(g) = &d.grinder
        && let Some(theirs) = g.name.clone().or_else(|| g.qualifier.clone())
    {
        let row = ImportRow::new(Drop, "Grinder", theirs, "not in your Devices: none");
        let (yours, candidates) = found(matches, "grinder");
        rows.push(
            match yours.and_then(|id| l.grinders.iter().find(|g| g.id == id)) {
                Some(own) => ImportRow {
                    kind: Same,
                    ours: format!("your {}", own.name),
                    ..row
                },
                None if !candidates.is_empty() => {
                    let options = l.grinders.iter().filter(|g| candidates.contains(&g.id));
                    let options = options.map(|g| (g.id.clone(), g.name.clone()));
                    choose(row, "grinder", CHOOSE, options, WITHOUT)
                }
                None => row,
            },
        );
    }
    rows.extend(unreadable_grinder_settings(d));
    if let Some(grind) = &d.grind {
        let on = d.grinder.as_ref().and_then(|g| g.name.as_ref());
        rows.push(ImportRow::new(
            Info,
            "Grind",
            match on {
                Some(on) => format!("\u{201c}{grind}\u{201d} on {on}"),
                None => format!("\u{201c}{grind}\u{201d}"),
            },
            "moved to Notes: grind lives on the bag",
        ));
    }
    for c in &d.containers {
        let key = format!("container:{}", c.step.unwrap_or_default());
        let empty = |g: f32| weight(g, &units.weight);
        let theirs = dots(c.name.iter().cloned().chain(c.weight_g.map(empty)));
        let row = ImportRow::new(Drop, "Container", theirs, "not in your containers: none");
        let (yours, candidates) = found(matches, &key);
        rows.push(
            match yours.and_then(|id| l.containers.iter().find(|c| c.id == id)) {
                Some(own) => ImportRow {
                    kind: Same,
                    ours: format!("your {} \u{b7} {}", own.name, empty(own.empty_weight_g)),
                    ..row
                },
                None if !candidates.is_empty() => {
                    let options = l.containers.iter().filter(|c| candidates.contains(&c.id));
                    let options = options.map(|c| {
                        let name = format!("{} \u{b7} {}", c.name, empty(c.empty_weight_g));
                        (c.id.clone(), name)
                    });
                    let ask = if candidates.len() > 1 {
                        CHOOSE
                    } else {
                        "the same one? choose"
                    };
                    choose(row, &key, ask, options, WITHOUT)
                }
                None => row,
            },
        );
    }
    for (step, what) in &d.newer_steps {
        rows.push(ImportRow::new(
            Info,
            &format!("Step {step}"),
            dots(what.iter().cloned().chain(["from a newer Crema".into()])),
            "kept as it is, skipped when run here",
        ));
    }
    rows.extend(d.changed.iter().cloned());
    rows.extend(d.left_out.iter().cloned());
    rows.extend(gate(d));
    rows
}
