//! Save as recipe (recipes-unified §6.1, Core A.14): what a shot, a hand
//! brew or a run offers to save, and the recipe made from the parts ticked.
//!
//! A plan saves targets, not actuals:
//! - **a shot** gives one Shot step (its profile, dose and yield target),
//!   plus hot water from the capture ring: a session that started within
//!   [`TICK_WINDOW_MS`] after the shot ended is ticked, an earlier or a later
//!   one is offered unticked. Only the [`RECENT_SESSIONS`] latest count.
//!   Steam waits for release 2 and is not offered;
//! - **a hand brew** gives its method, dose and water, and one step per
//!   stage mark: a Pour to the mark's planned total (else the scale's weight
//!   when the next mark began), or a Wait when the scale barely moved;
//! - **a run** gives its recipe's steps, all ticked, with the rest of the
//!   recipe (brew, usually, grinder settings, notes) carried over.
//!
//! The shell draws the rows and the ticks; [`recipe_from_plan`] builds the
//! stored document. Nothing here reads a clock or mints an id.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::recipe::{RecipeDoc, migrated_step_id};
use crate::recipe_validate::{SuggestedName, suggested_name};

/// A session that started this long after the shot ended is ticked.
pub const TICK_WINDOW_MS: i64 = 3 * 60 * 1000;

/// The capture ring's length: the sessions a plan looks at.
pub const RECENT_SESSIONS: usize = 10;

/// A scale gain below this (grams) makes a stage a Wait, not a Pour.
const POUR_MIN_G: f32 = 1.0;

/// Top-level keys a saved copy never takes from its source.
const LOCAL_KEYS: &[&str] = &[
    "v",
    "id",
    "name",
    "steps",
    "brew",
    "createdAt",
    "updatedAt",
    "lastUsedAt",
    "deletedAt",
    "pinRank",
    "provenance",
];

/// What the Includes sheet saves from.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SaveSource {
    /// A DE1 shot row, as stored.
    Shot { shot: Value },
    /// A hand-brew log row, as stored.
    HandBrew { shot: Value },
    /// A run record, as stored.
    Run { run: Value },
}

/// One machine session from the capture ring. A kind other than `water` is
/// skipped.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedSession {
    pub kind: String,
    /// Epoch ms.
    pub started_at: i64,
    /// What the scale saw, when it saw it.
    #[serde(default)]
    pub grams: Option<f32>,
    /// What the machine was asked for.
    #[serde(default)]
    pub volume_ml: Option<f32>,
    #[serde(default)]
    pub temp_c: Option<f32>,
}

/// One row of the Includes sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePlanRow {
    /// The step as it will be stored (its id is minted on save).
    pub step: Value,
    pub default_ticked: bool,
    /// A capture-ring session: seconds from the shot's end (negative before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_s: Option<i64>,
}

/// What [`save_as_recipe_plan`] offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePlan {
    pub rows: Vec<SavePlanRow>,
    /// The name with the default ticks; the shell shows it grey.
    pub suggested_name: SuggestedName,
    /// The name the copy starts with: a run's recipe name, else empty.
    pub name: String,
    /// The hand brew, saved whatever is ticked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew: Option<Value>,
    /// The other top-level fields a run's recipe carries over.
    #[serde(default)]
    pub base: Map<String, Value>,
}

// Recipe quantities are f32; a value past f32's range is not finite.
#[expect(clippy::cast_possible_truncation)]
fn narrow(n: f64) -> f32 {
    n as f32
}

fn num(v: &Value) -> Option<f32> {
    v.as_f64().map(narrow).filter(|n| n.is_finite() && *n > 0.0)
}

fn grams(g: f32) -> f32 {
    g.round()
}

fn shot_step(shot: &Value) -> Result<Value, String> {
    let id = shot["profileId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("The shot has no profile")?;
    let name = shot["profileName"].as_str().unwrap_or("");
    let yield_target = num(&shot["yieldTarget"]).map(|g| json!({"mode": "grams", "value": g}));
    Ok(json!({
        "kind": "shot",
        "profile": {"type": "profile", "id": id, "name": name},
        "doseG": num(&shot["metadata"]["dose"]),
        "yieldTarget": yield_target,
    }))
}

fn water_step(s: &CapturedSession) -> Option<Value> {
    let amount = match (
        s.grams.filter(|g| *g > 0.0),
        s.volume_ml.filter(|v| *v > 0.0),
    ) {
        (Some(g), _) => json!({"mode": "grams", "value": grams(g)}),
        (None, Some(ml)) => json!({"mode": "volumeMl", "value": ml}),
        (None, None) => return None,
    };
    Some(json!({"kind": "water", "amount": amount, "tempC": s.temp_c}))
}

fn shot_rows(shot: &Value, sessions: &[CapturedSession]) -> Result<Vec<SavePlanRow>, String> {
    let ended = shot["completedAt"]
        .as_i64()
        .ok_or("The shot has no end time")?;
    let mut recent: Vec<&CapturedSession> = sessions.iter().filter(|s| s.kind == "water").collect();
    recent.sort_by_key(|s| std::cmp::Reverse(s.started_at));
    recent.truncate(RECENT_SESSIONS);
    recent.sort_by_key(|s| s.started_at);
    let mut rows = Vec::new();
    let mut shot_row = Some(SavePlanRow {
        step: shot_step(shot)?,
        default_ticked: true,
        offset_s: None,
    });
    for s in recent {
        let Some(step) = water_step(s) else { continue };
        let after = s.started_at - ended;
        if after >= 0
            && let Some(r) = shot_row.take()
        {
            rows.push(r);
        }
        rows.push(SavePlanRow {
            step,
            default_ticked: (0..=TICK_WINDOW_MS).contains(&after),
            offset_s: Some(after.div_euclid(1000)),
        });
    }
    rows.extend(shot_row);
    Ok(rows)
}

/// The scale's weight at `ms`: the last sample at or before it.
fn weight_at(samples: &[Value], ms: u64) -> Option<f32> {
    samples
        .iter()
        .rev()
        .filter(|s| s["elapsedMs"].as_u64().is_some_and(|t| t <= ms))
        .find_map(|s| s["weightG"].as_f64())
        .map(narrow)
}

fn hand_brew(shot: &Value) -> Result<(Value, Vec<SavePlanRow>), String> {
    let method = shot["brewMethod"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Not a hand brew")?;
    let dose = num(&shot["metadata"]["dose"]).ok_or("Add the brew's dose first")?;
    let series = &shot["brewSeries"];
    let samples = series["samples"].as_array().map_or(&[][..], Vec::as_slice);
    let end_ms = samples
        .iter()
        .filter_map(|s| s["elapsedMs"].as_u64())
        .max()
        .unwrap_or(0);
    let water = num(&shot["metadata"]["waterG"])
        .or_else(|| weight_at(samples, end_ms).filter(|g| *g > 0.0))
        .ok_or("Add the brew's water first")?;
    let brew = json!({
        "method": method,
        "doseG": dose,
        "water": {"mode": "grams", "value": grams(water)},
        "tempC": num(&shot["brewTempTarget"]),
    });
    let mut marks: Vec<(u64, Option<f32>)> = series["stageMarks"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|m| Some((m["elapsedMs"].as_u64()?, num(&m["targetWaterG"]))))
        .collect();
    marks.sort_by_key(|m| m.0);
    let pour = |g: f32| json!({"kind": "pour", "target": {"mode": "total", "g": grams(g), "on": "cupScale"}, "advance": "auto"});
    let mut steps = Vec::new();
    let mut so_far = 0.0_f32;
    for (i, (at, planned)) in marks.iter().enumerate() {
        let until = marks.get(i + 1).map_or(end_ms, |m| m.0);
        let reached = planned.or_else(|| weight_at(samples, until));
        match reached {
            Some(g) if g - so_far >= POUR_MIN_G => {
                so_far = g;
                steps.push(pour(g));
            }
            _ => {
                let s = until.saturating_sub(*at).div_ceil(1000);
                steps.push(json!({"kind": "wait", "durationS": s.max(1), "advance": "auto"}));
            }
        }
    }
    if steps.is_empty() {
        steps.push(pour(water));
    }
    let rows = steps
        .into_iter()
        .map(|step| SavePlanRow {
            step,
            default_ticked: true,
            offset_s: None,
        })
        .collect();
    Ok((brew, rows))
}

fn doc_of(plan: &SavePlan, ticked: &[bool], id: &str, now: i64) -> Result<RecipeDoc, String> {
    let mut raw = plan.base.clone();
    let steps: Vec<Value> = plan
        .rows
        .iter()
        .zip(ticked)
        .filter(|(_, t)| **t)
        .enumerate()
        .map(|(i, (r, _))| {
            let mut step = r.step.clone();
            step["id"] = json!(migrated_step_id(id, i));
            step
        })
        .collect();
    if steps.is_empty() && plan.brew.is_none() {
        return Err("Tick at least one part".into());
    }
    raw.insert("v".into(), json!(1));
    raw.insert("id".into(), json!(id));
    raw.insert("name".into(), json!(plan.name));
    raw.insert("steps".into(), json!(steps));
    if let Some(b) = &plan.brew {
        raw.insert("brew".into(), b.clone());
    }
    raw.insert("createdAt".into(), json!(now));
    raw.insert("updatedAt".into(), json!(now));
    RecipeDoc::from_value(Value::Object(raw)).map_err(|e| e.to_string())
}

/// What `source` offers to save, with `sessions` from the capture ring.
///
/// # Errors
/// The source is missing what a recipe needs (a shot's profile, a hand
/// brew's dose), or a run's recipe needs a newer Crema.
pub fn save_as_recipe_plan(
    source: &SaveSource,
    sessions: &[CapturedSession],
) -> Result<SavePlan, String> {
    let mut plan = SavePlan {
        rows: Vec::new(),
        suggested_name: SuggestedName::Text {
            name: String::new(),
        },
        name: String::new(),
        brew: None,
        base: Map::new(),
    };
    match source {
        SaveSource::Shot { shot } => plan.rows = shot_rows(shot, sessions)?,
        SaveSource::HandBrew { shot } => {
            let (brew, rows) = hand_brew(shot)?;
            plan.brew = Some(brew);
            plan.rows = rows;
        }
        SaveSource::Run { run } => {
            let recipe = run["recipe"].clone();
            let doc = RecipeDoc::from_value(recipe.clone())
                .map_err(|_| "This recipe needs a newer Crema".to_owned())?;
            let Value::Object(mut base) = recipe else {
                unreachable!("a decoded recipe is an object")
            };
            plan.name = doc.name.clone();
            plan.brew = base.remove("brew").filter(|b| !b.is_null());
            for k in LOCAL_KEYS {
                base.remove(*k);
            }
            plan.base = base;
            plan.rows = doc
                .steps
                .iter()
                .map(|s| {
                    let mut step = serde_json::to_value(s).unwrap_or(Value::Null);
                    if let Some(o) = step.as_object_mut() {
                        o.remove("id");
                    }
                    SavePlanRow {
                        step,
                        default_ticked: true,
                        offset_s: None,
                    }
                })
                .collect();
        }
    }
    let ticks: Vec<bool> = plan.rows.iter().map(|r| r.default_ticked).collect();
    plan.suggested_name = match doc_of(&plan, &ticks, "recipe:plan", 0) {
        Ok(doc) => suggested_name(&doc),
        Err(_) => plan.suggested_name,
    };
    Ok(plan)
}

/// The recipe `plan` makes with `ticked` (one per row), as stored.
///
/// # Errors
/// `ticked` doesn't match the rows, nothing is ticked, or the id isn't a
/// fresh `recipe:` UUID v7.
pub fn recipe_from_plan(
    plan: &SavePlan,
    ticked: &[bool],
    id: &str,
    now: i64,
) -> Result<Value, String> {
    if ticked.len() != plan.rows.len() {
        return Err("One tick per row".into());
    }
    if !id
        .strip_prefix("recipe:")
        .is_some_and(|u| uuid::Uuid::parse_str(u).is_ok_and(|u| u.get_version_num() == 7))
    {
        return Err("A fresh recipe UUID v7 is needed".into());
    }
    let doc = doc_of(plan, ticked, id, now)?;
    serde_json::to_value(&doc).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanInput {
    source: SaveSource,
    #[serde(default)]
    sessions: Vec<CapturedSession>,
}

/// [`save_as_recipe_plan`] over JSON: `{ source, sessions? }` in.
///
/// # Errors
/// Malformed input, or what [`save_as_recipe_plan`] refuses.
pub fn save_as_recipe_plan_json(input: &str) -> Result<String, String> {
    let i: PlanInput = serde_json::from_str(input).map_err(|e| e.to_string())?;
    serde_json::to_string(&save_as_recipe_plan(&i.source, &i.sessions)?).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FromPlanInput {
    plan: SavePlan,
    ticked: Vec<bool>,
    id: String,
    now: i64,
}

/// [`recipe_from_plan`] over JSON: `{ plan, ticked, id, now }` in, the
/// stored recipe out.
///
/// # Errors
/// Malformed input, or what [`recipe_from_plan`] refuses.
pub fn recipe_from_plan_json(input: &str) -> Result<String, String> {
    let i: FromPlanInput = serde_json::from_str(input).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_from_plan(&i.plan, &i.ticked, &i.id, i.now)?)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "recipe:01936b2e-0000-7000-8000-000000000001";
    const END: i64 = 1_700_000_000_000;

    fn shot() -> Value {
        json!({"id": "shot:1", "completedAt": END, "profileId": "p-1", "profileName": "Example profile",
            "metadata": {"dose": 18.0}, "yieldTarget": 36.0})
    }

    fn water(after_ms: i64, g: f32) -> CapturedSession {
        CapturedSession {
            kind: "water".into(),
            started_at: END + after_ms,
            grams: Some(g),
            volume_ml: None,
            temp_c: None,
        }
    }

    fn plan(source: SaveSource, sessions: &[CapturedSession]) -> SavePlan {
        save_as_recipe_plan(&source, sessions).unwrap()
    }

    #[test]
    fn a_shot_saves_its_targets() {
        let p = plan(SaveSource::Shot { shot: shot() }, &[]);
        assert_eq!(p.rows.len(), 1);
        let s = &p.rows[0].step;
        assert_eq!(s["profile"]["id"], "p-1");
        assert_eq!(s["doseG"], 18.0);
        assert_eq!(s["yieldTarget"], json!({"mode": "grams", "value": 36.0}));
        assert!(p.rows[0].default_ticked);
        let doc = recipe_from_plan(&p, &[true], ID, 5).unwrap();
        assert_eq!(doc["steps"][0]["id"], migrated_step_id(ID, 0));
        assert_eq!(doc["createdAt"], 5);
        assert_eq!(doc["name"], "");
    }

    #[test]
    fn water_within_three_minutes_after_is_ticked() {
        let sessions = [
            water(-30_000, 100.0),
            water(179_000, 120.0),
            water(TICK_WINDOW_MS, 130.0),
            water(181_000, 140.0),
        ];
        let p = plan(SaveSource::Shot { shot: shot() }, &sessions);
        let ticks: Vec<_> = p
            .rows
            .iter()
            .map(|r| (r.step["kind"].clone(), r.default_ticked))
            .collect();
        assert_eq!(
            ticks,
            vec![
                (json!("water"), false),
                (json!("shot"), true),
                (json!("water"), true),
                (json!("water"), true),
                (json!("water"), false),
            ]
        );
        assert_eq!(p.rows[0].offset_s, Some(-30));
        assert_eq!(p.rows[2].offset_s, Some(179));
        assert_eq!(
            p.suggested_name,
            SuggestedName::Text {
                name: "New recipe".into()
            }
        );
        let one = plan(SaveSource::Shot { shot: shot() }, &[water(60_000, 120.0)]);
        assert_eq!(
            one.suggested_name,
            SuggestedName::Text {
                name: "Americano".into()
            }
        );
        let at_end = plan(SaveSource::Shot { shot: shot() }, &[water(0, 120.0)]);
        assert_eq!(at_end.rows[1].step["kind"], "water");
        assert!(at_end.rows[1].default_ticked);
        let before = plan(SaveSource::Shot { shot: shot() }, &[water(-60_000, 120.0)]);
        assert_eq!(
            before.suggested_name,
            SuggestedName::Text {
                name: "Espresso".into()
            }
        );
    }

    #[test]
    fn only_the_latest_ten_water_sessions_count() {
        let mut sessions: Vec<_> = (0..12).map(|i| water(i * 1000, 100.0)).collect();
        sessions.push(CapturedSession {
            kind: "steam".into(),
            ..water(20_000, 1.0)
        });
        let p = plan(SaveSource::Shot { shot: shot() }, &sessions);
        assert_eq!(p.rows.len(), 11);
        assert_eq!(p.rows[1].offset_s, Some(2));
    }

    #[test]
    fn a_session_with_no_amount_is_not_offered() {
        let mut s = water(1000, 0.0);
        s.grams = None;
        assert_eq!(plan(SaveSource::Shot { shot: shot() }, &[s]).rows.len(), 1);
        let mut ml = water(1000, 0.0);
        ml.grams = None;
        ml.volume_ml = Some(80.0);
        let p = plan(SaveSource::Shot { shot: shot() }, &[ml]);
        assert_eq!(
            p.rows[1].step["amount"],
            json!({"mode": "volumeMl", "value": 80.0})
        );
    }

    #[test]
    fn a_shot_without_a_profile_is_refused() {
        let mut s = shot();
        s["profileId"] = Value::Null;
        assert!(save_as_recipe_plan(&SaveSource::Shot { shot: s }, &[]).is_err());
    }

    fn hand(marks: Value, samples: Value) -> Value {
        json!({"id": "shot:h", "completedAt": END, "brewMethod": "v60", "brewTempTarget": 94.0,
            "metadata": {"dose": 15.0, "waterG": 250.0},
            "brewSeries": {"samples": samples, "stageMarks": marks}})
    }

    #[test]
    fn a_guided_hand_brew_saves_its_planned_pours() {
        let marks = json!([
            {"elapsedMs": 0, "stepIndex": 0, "targetWaterG": 50.0},
            {"elapsedMs": 30_000, "stepIndex": 1},
            {"elapsedMs": 45_000, "stepIndex": 2, "targetWaterG": 250.0}
        ]);
        let samples = json!([
            {"elapsedMs": 0, "weightG": 0.0}, {"elapsedMs": 30_000, "weightG": 50.4},
            {"elapsedMs": 45_000, "weightG": 50.6}, {"elapsedMs": 90_000, "weightG": 251.0}
        ]);
        let p = plan(
            SaveSource::HandBrew {
                shot: hand(marks, samples),
            },
            &[],
        );
        let b = p.brew.as_ref().unwrap();
        assert_eq!(b["method"], "v60");
        assert_eq!(b["water"], json!({"mode": "grams", "value": 250.0}));
        assert_eq!(b["tempC"], 94.0);
        let kinds: Vec<_> = p
            .rows
            .iter()
            .map(|r| r.step["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["pour", "wait", "pour"]);
        assert_eq!(p.rows[0].step["target"]["g"], 50.0);
        assert_eq!(p.rows[1].step["durationS"], 15);
        assert_eq!(p.rows[2].step["target"]["g"], 250.0);
        assert_eq!(
            p.suggested_name,
            SuggestedName::Method {
                method: "v60".into()
            }
        );
        let doc = recipe_from_plan(&p, &[true, true, true], ID, 1).unwrap();
        assert_eq!(doc["brew"]["doseG"], 15.0);
        assert_eq!(doc["steps"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn an_unguided_log_pours_to_the_scale_at_each_next_mark() {
        let marks =
            json!([{"elapsedMs": 0, "stepIndex": 0}, {"elapsedMs": 40_000, "stepIndex": 1}]);
        let samples = json!([
            {"elapsedMs": 0, "weightG": 0.0}, {"elapsedMs": 40_000, "weightG": 60.2},
            {"elapsedMs": 120_000, "weightG": 240.7}
        ]);
        let p = plan(
            SaveSource::HandBrew {
                shot: hand(marks, samples),
            },
            &[],
        );
        let targets: Vec<_> = p
            .rows
            .iter()
            .map(|r| r.step["target"]["g"].clone())
            .collect();
        assert_eq!(targets, [json!(60.0), json!(241.0)]);
    }

    #[test]
    fn a_log_with_no_marks_is_one_pour_of_its_water() {
        let p = plan(
            SaveSource::HandBrew {
                shot: hand(json!([]), json!([])),
            },
            &[],
        );
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].step["target"]["g"], 250.0);
    }

    #[test]
    fn a_hand_brew_needs_its_dose() {
        let mut h = hand(json!([]), json!([]));
        h["metadata"]["dose"] = Value::Null;
        assert!(save_as_recipe_plan(&SaveSource::HandBrew { shot: h }, &[]).is_err());
    }

    fn run() -> Value {
        json!({"id": "run:1", "recipe": {"v": 1, "id": "recipe:old", "name": "Morning cup",
        "pinRank": 2, "lastUsedAt": 9, "notes": "Example note",
        "brew": {"method": "v60", "doseG": 15.0, "water": {"mode": "ratio", "value": 16.0}},
        "steps": [
            {"id": "s_a", "kind": "bloom", "target": {"mode": "total", "g": 45, "on": "cupScale"}, "advance": "auto"},
            {"id": "s_b", "kind": "pour", "target": {"mode": "total", "g": 240, "on": "cupScale"}, "advance": "auto"}
        ]}})
    }

    #[test]
    fn a_run_saves_its_recipe_as_a_new_copy() {
        let p = plan(SaveSource::Run { run: run() }, &[]);
        assert_eq!(p.name, "Morning cup");
        assert_eq!(p.rows.len(), 2);
        assert!(
            p.rows
                .iter()
                .all(|r| r.default_ticked && r.step.get("id").is_none())
        );
        assert!(!p.base.contains_key("pinRank") && !p.base.contains_key("lastUsedAt"));
        let doc = recipe_from_plan(&p, &[false, true], ID, 7).unwrap();
        assert_eq!(doc["id"], ID);
        assert_eq!(doc["notes"], "Example note");
        assert_eq!(doc["brew"]["water"]["mode"], "ratio");
        assert_eq!(doc["steps"].as_array().unwrap().len(), 1);
        assert_eq!(doc["steps"][0]["kind"], "pour");
        assert!(doc.get("pinRank").is_none_or(Value::is_null));
    }

    #[test]
    fn a_run_of_a_newer_recipe_is_refused() {
        let mut r = run();
        r["recipe"]["v"] = json!(99);
        assert!(save_as_recipe_plan(&SaveSource::Run { run: r }, &[]).is_err());
    }

    #[test]
    fn from_plan_checks_ticks_and_id() {
        let p = plan(SaveSource::Shot { shot: shot() }, &[]);
        assert!(recipe_from_plan(&p, &[], ID, 1).is_err());
        assert!(recipe_from_plan(&p, &[true, true], ID, 1).is_err());
        assert!(recipe_from_plan(&p, &[false], ID, 1).is_err());
        assert!(recipe_from_plan(&p, &[true], "recipe:not-a-uuid", 1).is_err());
        assert!(
            recipe_from_plan(
                &p,
                &[true],
                "recipe:01936b2e-0000-4000-8000-000000000001",
                1
            )
            .is_err()
        );
    }

    #[test]
    fn the_json_bridges_round_trip() {
        let out = save_as_recipe_plan_json(
            &json!({"source": {"kind": "shot", "shot": shot()}, "sessions": [{"kind": "water", "startedAt": END + 1000, "grams": 90.0}]})
                .to_string(),
        )
        .unwrap();
        let plan: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(plan["rows"][1]["defaultTicked"], true);
        assert_eq!(plan["rows"][1]["offsetS"], 1);
        let doc = recipe_from_plan_json(
            &json!({"plan": plan, "ticked": [true, false], "id": ID, "now": 3}).to_string(),
        )
        .unwrap();
        let doc: Value = serde_json::from_str(&doc).unwrap();
        assert_eq!(doc["steps"].as_array().unwrap().len(), 1);
        assert!(
            save_as_recipe_plan_json(
                &json!({"source": {"kind": "shot", "shot": shot()}, "x": 1}).to_string()
            )
            .is_err()
        );
    }
}
