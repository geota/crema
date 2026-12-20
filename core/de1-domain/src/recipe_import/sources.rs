//! Foreign recipe readers. No local library decisions or machine effects here.
//!
//! Source serializers pinned for the fixtures (all fixture values invented):
//! - DSx2 c66ea05, `code/save_and_load.tcl` and `code/procs_vars.tcl`.
//! - Decenza f85c5921, `src/history/recipestorage.cpp`,
//!   `src/network/shotserver_recipes.cpp`, `src/mcp/mcptools_recipes.cpp`.
//! - decaid d86e830d, `lib/src/models/data/workflow.dart`,
//!   `workflow_context.dart`, `profile.dart` and `controllers/shot_sequencer.dart`.
//! - xBloom API recipe dictionary, xbloom-py b18e909f `recipe_build.py`.
//!
//! DSx2 is a Tcl list of two dictionaries, not executable Tcl source. Decenza
//! native/HTTP water flow is tenths of mL/s; MCP is mL/s. DSx2 and Decenza
//! steam flow is hundredths of mL/s. Required foreign capabilities are
//! retained in step fields and recipe-level `requires`, so a reader that
//! cannot run them keeps the entire drink instead of dropping an ingredient.
//! Steam is not one of them (#1241): it becomes a plain Steam step, and its
//! flow, jug and heater-off choice are named in the preview as left out.
//! In particular `volumeMl` is not grams. The full foreign document rides
//! `importSource` (inactive settings and other foreign metadata included).

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::profile_import::TclDict;

use super::{Draft, ImportRow, ImportRowKind, ProfileRef, Reference, rows};
use crate::recipe::RecipeStep;
use crate::recipe_view::ViewUnits;

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.trim().is_empty())
}

// Recipe quantities are f32; reject nonfinite values after narrowing.
#[expect(clippy::cast_possible_truncation)]
fn number(v: &Value) -> Option<f32> {
    let n = v
        .as_f64()
        .map(|n| n as f32)
        .or_else(|| v.as_str()?.parse().ok())?;
    n.is_finite().then_some(n)
}

fn optional_number(v: &Value, key: &str) -> Result<Option<f32>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => number(raw)
            .map(Some)
            .ok_or_else(|| format!("{key}: expected finite number")),
    }
}

fn positive(v: &Value) -> Option<f32> {
    number(v).filter(|n| *n > 0.0)
}

fn shot(profile: &str, dose: Option<f32>, yield_target: Value, temp: Option<f32>) -> Value {
    json!({"kind":"shot", "profile":{"type":"profile", "id":super::UNRESOLVED_PROFILE_ID, "name":profile},
        "doseG": dose, "yieldTarget":yield_target, "tempOffsetC":temp})
}

/// DSx2 `code/save_and_load.tcl` at c66ea05. The workflow orders in
/// `code/procs_vars.tcl` arrange the visible buttons; flush is maintenance,
/// not a drink ingredient. The favourite has no embedded profile or grinder
/// model, so neither may be silently substituted with a local one.
pub(super) fn dsx2(source: &str) -> Result<Draft, String> {
    let dict = TclDict::parse(source).map_err(|e| e.to_string())?;
    let app =
        TclDict::parse(dict.get("app").ok_or("DSx2: missing app")?).map_err(|e| e.to_string())?;
    let skin =
        TclDict::parse(dict.get("skin").ok_or("DSx2: missing skin")?).map_err(|e| e.to_string())?;
    let title = app
        .get("profile_title")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| app.get("profile").filter(|s| !s.trim().is_empty()))
        .ok_or("DSx2: missing profile")?;
    let workflow = skin.get("workflow").ok_or("DSx2: missing workflow")?;
    let mut d = Draft::new("dsx2", title, json!(source));
    d.profiles.push(ProfileRef {
        name: title.to_owned(),
        embedded: None,
        source_id: None,
    });
    let dose = match app.get("grinder_dose_weight") {
        None => None,
        Some(raw) => Some(
            raw.parse::<f32>()
                .ok()
                .filter(|g| g.is_finite() && *g >= 0.0)
                .ok_or("DSx2: invalid grinder_dose_weight")?,
        ),
    }
    .filter(|g| *g > 0.0);
    let shot = shot(title, dose, Value::Null, None);
    let water = || -> Result<Value, String> {
        let amount = app
            .get_f32("water_volume")
            .filter(|g| g.is_finite() && *g > 0.0)
            .ok_or("DSx2: missing or invalid water_volume")?;
        Ok(
            json!({"kind":"water", "amount":{"mode":"volumeMl", "value":amount},
            "tempC":app.get_f32("water_temperature").filter(|n| n.is_finite()),
            "flowMlPerSec":app.get_f32("hotwater_flow").filter(|n| n.is_finite())}),
        )
    };
    match workflow {
        "espresso" | "none" => {
            d.steps.push(shot);
            if workflow == "none" {
                let row = ("no workflow picked", "the shot only");
                d.facts.push(ImportRow::new(
                    ImportRowKind::Info,
                    "Workflow",
                    row.0,
                    row.1,
                ));
            }
        }
        "americano" | "long" => {
            let water = water()?;
            d.steps = if workflow == "long" {
                vec![water, shot]
            } else {
                vec![shot, water]
            };
            d.require("water-volume");
            if app.get_f32("hotwater_flow").is_some() {
                d.require("water-flow");
            }
        }
        "latte" => {
            let disabled = match app.get("steam_disabled") {
                None => None,
                Some("0") => Some(false),
                Some("1") => Some(true),
                _ => return Err("DSx2: invalid steam_disabled flag".into()),
            };
            d.steps.push(shot);
            if disabled == Some(true) {
                d.left_out.push(steam_off("steam off"));
            } else {
                d.steps.push(json!({"kind":"steam",
                    "steamS":app.get_f32("steam_timeout").filter(|n| n.is_finite()),
                    "steamTempC":app.get_f32("steam_temperature").filter(|n| n.is_finite())}));
                d.left_out.extend(steam_flow(
                    app.get_f32("steam_flow")
                        .filter(|n| n.is_finite())
                        .map(|n| n / 100.0),
                ));
                let jug = [
                    skin.get("jug_size")
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| format!("size {s}")),
                    (skin.get("jug_auto") == Some("1")).then(|| "auto".to_owned()),
                ];
                if jug.iter().any(Option::is_some) {
                    d.left_out.push(ImportRow::new(
                        ImportRowKind::Drop,
                        "Jug",
                        rows::dots(jug.into_iter().flatten()),
                        "not carried: a Crema recipe has no jug setting",
                    ));
                }
            }
        }
        _ => return Err(format!("DSx2: unsupported workflow {workflow:?}")),
    }
    if app.get_f32("flush_seconds").is_some_and(|n| n > 0.0) {
        let time = app.get("flush_seconds").unwrap_or_default();
        d.left_out.push(ImportRow::new(
            ImportRowKind::Drop,
            "Flush",
            format!("{time} s"),
            "not carried: it cleans the group",
        ));
    }
    if let Some(grind) = app.get("grinder_setting").filter(|s| !s.trim().is_empty()) {
        d.grind = Some(grind.to_owned());
        d.grinder = Some(Reference::grinder(None, None, json!({})));
    }
    Ok(d)
}

/// Native stringified blocks are used by `Recipe::toVariantMap`; HTTP and
/// MCP serialize the same blocks as objects. A malformed block is an error,
/// not a silently disabled ingredient.
fn block(v: &Value, object: &str, native: &str) -> Result<Value, String> {
    if let Some(b) = v.get(object) {
        if v.get(native).is_some() {
            return Err(format!("{object}: mixed block encodings"));
        }
        return if b.is_object() {
            Ok(b.clone())
        } else {
            Err(format!("{object}: expected object"))
        };
    }
    match v.get(native) {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(s)) if s.is_empty() => Ok(Value::Null),
        Some(Value::String(s)) => {
            let b: Value = serde_json::from_str(s).map_err(|e| format!("{native}: {e}"))?;
            if b.is_object() {
                Ok(b)
            } else {
                Err(format!("{native}: expected object"))
            }
        }
        _ => Err(format!("{native}: expected JSON string")),
    }
}

fn optional_bool(b: &Value, key: &str) -> Result<Option<bool>, String> {
    match b.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(active)) => Ok(Some(*active)),
        _ => Err(format!("{key}: expected bool")),
    }
}
fn active(b: &Value, key: &str) -> Result<bool, String> {
    match b.get(key) {
        None => Ok(false),
        Some(Value::Bool(active)) => Ok(*active),
        _ => Err(format!("{key}: expected bool")),
    }
}

fn vessel_snapshot(name: Option<&str>, empty_g: Option<f32>) -> Value {
    name.map_or(Value::Null, |name| json!({"name": name, "emptyG": empty_g}))
}

/// The documented xBloom flag convention is 1 = on, 2 = off.
fn xbloom_flag(v: &Value, key: &str) -> Result<Option<bool>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(n) if n.as_u64() == Some(1) => Ok(Some(true)),
        Some(n) if n.as_u64() == Some(2) => Ok(Some(false)),
        _ => Err(format!("xBloom: invalid {key}")),
    }
}

/// Decenza's exporters write JSON numbers, not coercible strings. Missing is
/// sparse; an explicitly malformed value is not permission to use defaults.
fn decenza_number(v: &Value, key: &str) -> Result<Option<f32>, String> {
    match v.get(key) {
        None => Ok(None),
        Some(raw) if raw.is_number() => number(raw)
            .map(Some)
            .ok_or_else(|| format!("Decenza: invalid {key}")),
        _ => Err(format!("Decenza: invalid {key}")),
    }
}

/// Native storage emits mode + value; HTTP/MCP emits exactly one sparse
/// anchor, or neither. Their documented write-side 0/negative clears an
/// anchor. Do not turn invalid or contradictory values into a default.
fn decenza_yield(v: &Value) -> Result<Value, String> {
    let sparse = match (
        decenza_number(v, "yieldG")?,
        decenza_number(v, "yieldRatio")?,
    ) {
        (Some(_), Some(_)) => return Err("Decenza: both grams and ratio yield".into()),
        (Some(g), None) => Some(("grams", g)),
        (None, Some(r)) => Some(("ratio", r)),
        (None, None) => None,
    };
    let native = decenza_number(v, "yieldValue")?;
    if let Some((mode, value)) = sparse {
        if v.get("yieldMode").is_some() || native.is_some() {
            return Err("Decenza: mixed yield encodings".into());
        }
        return Ok(if value > 0.0 {
            json!({"mode":mode,"value":value})
        } else {
            Value::Null
        });
    }
    let y = match (v.get("yieldMode"), native) {
        (None, None) => Value::Null,
        (Some(Value::String(mode)), value) if mode == "none" && value.is_none_or(|n| n == 0.0) => {
            Value::Null
        }
        (Some(Value::String(mode)), Some(value)) if mode == "absolute" && value > 0.0 => {
            json!({"mode":"grams","value":value})
        }
        (Some(Value::String(mode)), Some(value)) if mode == "ratio" && value > 0.0 => {
            json!({"mode":"ratio","value":value})
        }
        _ => return Err("Decenza: invalid or incomplete yieldMode/yieldValue".into()),
    };
    Ok(y)
}

/// A file's steam that is turned off: no Steam step.
fn steam_off(theirs: &str) -> ImportRow {
    ImportRow::new(
        ImportRowKind::Drop,
        "Steam",
        theirs,
        "not carried: no Steam step, the heater stays as it is",
    )
}

/// A file's steam flow, ml/s: a Crema Steam step has none.
fn steam_flow(flow: Option<f32>) -> Option<ImportRow> {
    let flow = flow?;
    Some(ImportRow::new(
        ImportRowKind::Drop,
        "Steam flow",
        format!("{} ml/s", crate::cup_lines::num(flow, 1)),
        "not carried: the machine\u{2019}s is used",
    ))
}

/// Decenza's actual recipe JSON, not a drink type guessed from its name.
/// See `src/network/shotserver_recipes.cpp`, `src/mcp/mcptools_recipes.cpp`,
/// and `src/history/recipestorage.cpp`.
pub(super) fn decenza(v: &Value, units: &ViewUnits) -> Result<Draft, String> {
    let name = text(&v["name"]).ok_or("Decenza: missing name")?;
    let title = match v.get("profileTitle") {
        None => None,
        Some(Value::String(s)) => Some(s.as_str()).filter(|s| !s.trim().is_empty()),
        _ => return Err("Decenza: invalid profileTitle".into()),
    };
    if v.get("temperatureOverrideC").is_some() {
        return Err(
            "Decenza: absolute temperatureOverrideC cannot be interpreted as tempOffsetC".into(),
        );
    }
    let dose = decenza_number(v, "doseG")?;
    if dose.is_some_and(|g| g < 0.0) {
        return Err("Decenza: invalid doseG".into());
    }
    let dose = dose.filter(|g| *g > 0.0); // documented 0 = unset
    let y = decenza_yield(v)?;
    let offset = decenza_number(v, "tempOffsetC")?;
    if title.is_none() && (dose.is_some() || !y.is_null() || offset.is_some_and(|n| n != 0.0)) {
        return Err("Decenza: shot facts without a profile".into());
    }
    let steam = block(v, "steam", "steamJson")?;
    let water = block(v, "hotWater", "hotWaterJson")?;
    let mut d = Draft::new("decenza", name, v.clone());
    if let Some(title) = title {
        let embedded = match v.get("profileJson") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) => {
                let mut embedded: Value =
                    serde_json::from_str(s).map_err(|e| format!("Decenza profileJson: {e}"))?;
                if !embedded.is_object() {
                    return Err("Decenza profileJson: expected object".into());
                }
                if embedded["mode"] == "direct" {
                    // The source's direct-control semantics cannot be made a
                    // runnable standalone local frame profile by importing it.
                    d.require("direct-control-profile");
                    None
                } else {
                    // Decenza's own recommendation is present only when its flag
                    // is set; the shared v2 importer consumes grinder_dose_weight.
                    if embedded["has_recommended_dose"] == true
                        && let Some(dose) = positive(&embedded["recommended_dose"])
                    {
                        embedded["grinder_dose_weight"] = json!(dose);
                    }
                    Some(super::read_profile(&embedded.to_string())?)
                }
            }
            _ => return Err("Decenza: profileJson is not a string".into()),
        };
        d.profiles.push(ProfileRef {
            name: title.to_owned(),
            embedded,
            source_id: None,
        });
        let step = shot(title, dose, y, offset);
        d.facts.push(rows::shot(&step, units));
        d.steps.push(step);
    }
    if active(&water, "hasWater")? {
        let amount = match (
            decenza_number(&water, "volume")?,
            decenza_number(&water, "volumeMl")?,
        ) {
            (Some(n), None) | (None, Some(n)) if n > 0.0 => n,
            _ => return Err("Decenza: missing, ambiguous or invalid water amount".into()),
        };
        let mode = match text(&water["mode"]) {
            Some("weight") => "grams",
            Some("volume") => {
                d.require("water-volume");
                "volumeMl"
            }
            _ => return Err("Decenza: unsupported water mode".into()),
        };
        let flow = match (
            decenza_number(&water, "flowMlPerSec")?,
            decenza_number(&water, "flowRate")?,
        ) {
            (None, native) => native.map(|f| f / 10.0),
            (mcp @ Some(_), None) => mcp,
            (Some(_), Some(_)) => return Err("Decenza: mixed water flow encodings".into()),
        };
        if flow.is_some() {
            d.require("water-flow");
        }
        let vessel_name = match water.get("vesselName") {
            None => None,
            Some(Value::String(s)) => Some(s.as_str()).filter(|s| !s.trim().is_empty()),
            _ => return Err("Decenza: invalid vesselName".into()),
        };
        let empty_g = decenza_number(&water, "emptyWeightG")?.filter(|g| *g > 0.0);
        let w = json!({"kind":"water", "amount":{"mode":mode, "value":amount},
            "tempC":decenza_number(&water,"temperatureC")?, "flowMlPerSec":flow,
            "vesselSnapshot":vessel_snapshot(vessel_name, empty_g), "sourceVessel":water});
        let index = match water.get("order") {
            None => d.steps.len(), // documented default
            Some(Value::String(s)) if s == "after" => d.steps.len(),
            Some(Value::String(s)) if s == "before" => 0,
            _ => return Err("Decenza: unsupported water order".into()),
        };
        d.facts.push(rows::water(&w, index < d.steps.len(), units));
        d.steps.insert(index, w);
        if let Some(n) = vessel_name {
            d.containers.push(Reference::container(index, n, empty_g));
        }
    }
    // Decenza's "Heater off" is a steam choice of its own: the drink keeps
    // the heater cold, and it wins over a pitcher named beside it.
    let heater_off = optional_bool(&steam, "heaterOff")?;
    let flow = optional_number(&steam, "flow")?.map(|n| n / 100.0);
    if heater_off == Some(true) {
        d.left_out.push(steam_off("Heater off"));
    } else if active(&steam, "hasMilk")? {
        let name = text(&steam["pitcherName"]);
        let empty_g =
            positive(&steam["pitcherWeightG"]).or_else(|| positive(&steam["emptyWeightG"]));
        let index = d.steps.len();
        d.steps.push(
            json!({"kind":"steam", "milkG":positive(&steam["milkWeightG"]),
            "steamS":positive(&steam["durationSec"]), "steamTempC":number(&steam["temperatureC"]),
            "vesselSnapshot":vessel_snapshot(name, empty_g), "sourceVessel":steam}),
        );
        if let Some(n) = name {
            d.containers.push(Reference::container(index, n, empty_g));
        }
        d.left_out.extend(steam_flow(flow.filter(|n| *n > 0.0)));
    }
    if d.steps.is_empty() {
        return Err("Decenza: no active steps".into());
    }
    if let Some(coffee) = text(&v["coffeeName"]).or_else(|| text(&v["bean"]["coffeeName"])) {
        let roaster = text(&v["roasterName"]).or_else(|| text(&v["bean"]["roasterName"]));
        d.coffee = Some(Reference::coffee(coffee, roaster));
    }
    if let Some(grind) = text(&v["grindPinned"]).or_else(|| text(&v["grind"]["value"])) {
        let rpm = positive(&v["rpmPinned"]).or_else(|| positive(&v["grind"]["rpm"]));
        d.grind = Some(grind.to_owned());
        d.grinder = Some(Reference::grinder(
            None,
            None,
            rpm.map_or(json!({}), |rpm| json!({"rpm":rpm})),
        ));
    }
    Ok(d)
}

/// decaid `Workflow.toJson()` has a required embedded community-v2 profile.
/// The water, rinse and steam objects represent saved settings, not a step
/// sequence. Only the shot is guaranteed; retain the other settings as-is.
pub(super) fn decaid(v: &Value, units: &ViewUnits) -> Result<Draft, String> {
    let name = text(&v["name"]).ok_or("decaid: missing name")?;
    let profile = super::read_profile(&v["profile"].to_string())?;
    let title = profile.name.clone();
    let c = &v["context"];
    if !c.is_null() && !c.is_object() {
        return Err("decaid: invalid context".into());
    }
    // A workflow Crema wrote holds the whole recipe. If its shot was changed
    // in decaid since, what decaid shows is what the person means.
    let own = &c["extras"][crate::recipe_outside::DECAID_EXTRAS_KEY];
    let seal = own["shotSeal"].as_str();
    if seal.is_some()
        && seal == crate::recipe_outside::decaid_shot_seal(v).as_deref()
        && let Ok(mut whole) = crema(own)
        && super::fits(&whole)
    {
        whole.format = "decaid".into();
        whole.name = name.trim().into();
        // Notes are edited there too; the other settings are only named.
        if v["description"].is_string() {
            whole.notes = text(&v["description"]).map(str::to_owned);
        }
        for (block, what) in [("steamSettings", "Steam"), ("hotWaterData", "Hot water")] {
            let changed = own["sent"][block]
                .as_object()
                .is_some_and(|sent| sent.iter().any(|(k, n)| v[block][k].as_f64() != n.as_f64()));
            if changed {
                whole.left_out.push(ImportRow::new(
                    ImportRowKind::Warn,
                    what,
                    "changed in decaid",
                    "not carried: the recipe keeps Crema\u{2019}s",
                ));
            }
        }
        whole.source = v.clone();
        return Ok(whole);
    }
    let mut d = Draft::new("decaid", name, v.clone());
    if own["recipe"]["steps"]
        .as_array()
        .is_some_and(|s| s.len() > 1)
    {
        d.left_out.push(ImportRow::new(
            ImportRowKind::Warn,
            "Other steps",
            "in the Crema recipe this came from",
            "not carried: the shot was changed in decaid",
        ));
    }
    d.left_out.extend(rows::decaid_settings(v, units));
    d.profiles.push(ProfileRef {
        name: title.clone(),
        embedded: Some(profile),
        source_id: None,
    });
    let dose = optional_number(c, "targetDoseWeight")?;
    if dose.is_some_and(|g| g < 0.0) {
        return Err("decaid: invalid targetDoseWeight".into());
    }
    let dose = dose
        .filter(|g| *g > 0.0)
        .or(optional_number(&v["doseData"], "doseIn")?.filter(|g| *g > 0.0));
    let target_yield = optional_number(c, "targetYield")?;
    if target_yield.is_some_and(|g| g <= 0.0) {
        // The sequencer's explicit nonpositive target disables its weight
        // stop; substituting a profile/observed yield would change intent.
        return Err("decaid: explicit disabled shot yield is unsupported".into());
    }
    let y = target_yield.or(optional_number(&v["doseData"], "doseOut")?.filter(|g| *g > 0.0));
    let mut step = shot(
        &title,
        dose,
        y.map_or(Value::Null, |g| json!({"mode":"grams","value":g})),
        None,
    );
    // decaid's ShotSequencer uses a context volume override before the
    // profile's targetVolume, independently of targetYield.
    // Explicit zero disables the sequencer's volume stop, while absence
    // inherits the profile. Keep the exact override and gate the cup.
    if let Some(volume) = optional_number(c, "targetWaterVolume")? {
        step["targetVolumeMl"] = json!(volume);
        d.require("shot-volume");
    }
    d.facts.push(rows::shot(&step, units));
    d.steps.push(step);
    d.notes = text(&v["description"]).map(str::to_owned);
    d.drinker = text(&c["drinkerName"]).map(str::to_owned);
    if let Some(name) = text(&c["coffeeName"]).or_else(|| text(&v["coffeeData"]["name"])) {
        d.coffee = Some(Reference::coffee(
            name,
            text(&c["coffeeRoaster"]).or_else(|| text(&v["coffeeData"]["roaster"])),
        ));
    }
    let grinder_model = text(&c["grinderModel"]).or_else(|| text(&v["grinderData"]["model"]));
    let grind = text(&c["grinderSetting"]).or_else(|| text(&v["grinderData"]["setting"]));
    if grinder_model.is_some() || grind.is_some() {
        d.grind = grind.map(str::to_owned);
        // Foreign grinderId is a row id, not a Crema preset id. The model
        // string may name an exact preset; otherwise match the display name.
        d.grinder = Some(Reference::grinder(grinder_model, grinder_model, json!({})));
    }
    Ok(d)
}

/// xBloom's published API recipe dictionary (`xbloom-py` `recipe_build.py`):
/// the ratio is `1:x`, each pour has its own volume/temperature/pattern/flow
/// and trailing pause. Model a hand-followed pour and a separate wait so the
/// timer starts *after* the pour, preserving the pattern and other settings.
pub(super) fn xbloom(v: &Value) -> Result<Draft, String> {
    let name = text(&v["name"]).ok_or("xBloom: missing name")?;
    let dose = positive(&v["dose_g"]).ok_or("xBloom: invalid dose")?;
    let ratio: f32 = text(&v["ratio"])
        .and_then(|s| s.strip_prefix("1:"))
        .and_then(|s| s.parse().ok())
        .filter(|r: &f32| r.is_finite() && *r > 0.0)
        .ok_or("xBloom: invalid ratio")?;
    let pours = v["pours"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("xBloom: missing pours")?;
    // Each pour is a step, and so are its pause and the bypass water.
    let pauses = pours.iter().filter(|p| p["pause_s"] != 0).count();
    let bypass = xbloom_flag(v, "bypass_water_enabled")? == Some(true);
    if pours.len() + pauses + usize::from(bypass) > super::IMPORT_MAX_STEPS {
        return Err(super::TOO_MANY_STEPS.into());
    }
    let mut d = Draft::new("xbloom", name, v.clone());
    let volume = positive(&v["water_ratio"]).ok_or("xBloom: invalid total water volume")?;
    // Source API reports absolute mL rounded to a tenth alongside ratio mL/g.
    // Validate their consistency without substituting a calculated volume.
    if (volume - dose * ratio).abs() > 0.051 {
        return Err("xBloom: inconsistent water volume and ratio".into());
    }
    d.brew = json!({"method":"pourover", "doseG":dose,
        "water":{"mode":"volumeMl","value":volume,"ratioMlPerG":ratio}});
    for p in pours {
        let volume = positive(&p["volume_ml"]).ok_or("xBloom: invalid pour volume")?;
        let pattern = match p["pattern"].as_u64() {
            Some(1) => "centered",
            Some(2) => "spiral",
            Some(3) => "circular",
            _ => return Err("xBloom: invalid pour pattern".into()),
        };
        d.steps.push(json!({"kind":"pour", "advance":"auto", "pourSettings": {
            "volumeMl":volume, "tempC":optional_number(p,"temperature_c")?, "pattern":pattern,
            "flowMlPerSec":optional_number(p,"flow_rate")?, "agitateBefore":xbloom_flag(p,"agitate_before")?,
            "agitateAfter":xbloom_flag(p,"agitate_after")?}, "sourcePour":p}));
        let pause = p["pause_s"]
            .as_u64()
            .filter(|n| *n <= u64::from(u32::MAX))
            .ok_or("xBloom: invalid pause")?;
        if pause > 0 {
            d.steps
                .push(json!({"kind":"wait", "durationS":pause,"advance":"auto"}));
        }
    }
    if bypass {
        let volume = positive(&v["bypass_volume_ml"]).ok_or("xBloom: invalid bypass volume")?;
        d.steps.push(
            json!({"kind":"pour", "pourSettings":{"volumeMl":volume,"bypass":true,
            "tempC":optional_number(v,"bypass_temp_c")?}}),
        );
    }
    if let Some(grind) = positive(&v["grind_size"]) {
        d.grind = Some(grind.to_string());
        d.grinder = Some(Reference::grinder(
            None,
            Some("xBloom"),
            number(&v["grinder_speed_rpm"]).map_or(json!({}), |rpm| json!({"rpm":rpm})),
        ));
    }
    // A bypass block and per-pour temperature/flow/pattern are real semantics,
    // not mere presentation; until the runner supports them, keep it whole.
    d.require("xbloom-pour-settings");
    Ok(d)
}

/// The profile a Crema Shot step names: its id, or a bean choice's fallback.
pub(crate) fn crema_profile_id(step: &Value) -> Option<&str> {
    let p = &step["profile"];
    if p["type"] == "beanProfile" {
        p["fallbackId"].as_str()
    } else {
        p["id"].as_str()
    }
}

/// The objects of the list `v` by their `id`, the first of each.
fn by_id(v: &Value) -> HashMap<&str, &Value> {
    let mut out = HashMap::new();
    for entry in v.as_array().into_iter().flatten() {
        if let Some(id) = entry["id"].as_str() {
            out.entry(id).or_insert(entry);
        }
    }
    out
}

/// Top-level recipe keys a Crema share file's reader sets itself or drops.
const CREMA_OWN_KEYS: &[&str] = &[
    "v",
    "id",
    "name",
    "steps",
    "brew",
    "usually",
    "grinderSettings",
    "requires",
    "notes",
    "drinker",
    "createdAt",
    "updatedAt",
    "lastUsedAt",
    "deletedAt",
    "pinRank",
    "provenance",
    "importSource",
];

/// A Crema share file (`recipe_share`). The recipe passes through whole;
/// custom profiles come embedded, built-ins by id; the grinder and the
/// vessels are matched again by name, as for the outside formats.
pub(super) fn crema(v: &Value) -> Result<Draft, String> {
    let newer = || crate::recipe_share::NEEDS_NEWER_CREMA.to_owned();
    match v["version"].as_u64() {
        Some(n) if n == u64::from(crate::recipe_share::CREMA_RECIPE_VERSION) => {}
        Some(n) if n > u64::from(crate::recipe_share::CREMA_RECIPE_VERSION) => return Err(newer()),
        _ => return Err("Crema: invalid version".into()),
    }
    let recipe = v["recipe"].as_object().ok_or("Crema: missing recipe")?;
    if recipe
        .get("v")
        .and_then(Value::as_u64)
        .is_none_or(|n| n > u64::from(crate::recipe::RECIPE_DOC_V))
    {
        return Err(newer());
    }
    let name = recipe.get("name").and_then(text).unwrap_or("");
    let mut steps = match recipe.get("steps") {
        None => Vec::new(),
        Some(Value::Array(s)) if s.len() > super::IMPORT_MAX_STEPS => {
            return Err(super::TOO_MANY_STEPS.into());
        }
        Some(Value::Array(s)) => s.clone(),
        Some(_) => return Err("Crema: steps is not a list".into()),
    };
    let mut d = Draft::new("crema", name, v.clone());
    d.steps_may_be_newer = true;
    let refs = &v["refs"];
    let containers = by_id(&refs["containers"]);
    for (i, step) in steps.iter_mut().enumerate() {
        if RecipeStep::from_value(step.clone(), "s_00000000").is_newer() {
            let what = text(&step["label"]).or_else(|| text(&step["kind"]));
            d.newer_steps.push((i + 1, what.map(str::to_owned)));
        }
        let Some(o) = step.as_object_mut() else {
            return Err(format!("Crema: step {} is not a step", i + 1));
        };
        if let Some(Value::String(vessel)) = o.remove("vesselId")
            && let Some(c) = containers.get(vessel.as_str())
            && let Some(cname) = text(&c["name"])
        {
            d.containers
                .push(Reference::container(i, cname, number(&c["emptyWeightG"])));
        }
    }
    let mut embedded = by_id(&v["profiles"]);
    for id in steps
        .iter()
        .filter(|s| s["kind"] == "shot")
        .filter_map(crema_profile_id)
    {
        // Taken out, so shots that share a profile bring it once.
        let Some(entry) = embedded.remove(id) else {
            continue;
        };
        let profile = super::read_profile(&entry["profile"].to_string())?;
        d.profiles.push(ProfileRef {
            name: profile.name.clone(),
            embedded: Some(profile),
            source_id: Some(id.to_owned()),
        });
    }
    d.steps = steps;
    d.brew = recipe.get("brew").cloned().unwrap_or(Value::Null);
    d.notes = recipe.get("notes").and_then(text).map(str::to_owned);
    d.drinker = recipe.get("drinker").and_then(text).map(str::to_owned);
    if let Some(Value::Array(tags)) = recipe.get("requires") {
        for tag in tags.iter().filter_map(Value::as_str) {
            d.require(tag);
        }
    }
    let usually = recipe.get("usually").cloned().unwrap_or_default();
    if let Some(cname) = text(&usually["coffee"]["name"]) {
        d.coffee = Some(Reference::coffee(
            cname,
            text(&usually["coffee"]["roaster"]),
        ));
    }
    if let Some(gid) = usually["grinderId"].as_str()
        && let Some(g) = refs["grinders"]
            .as_array()
            .and_then(|gs| gs.iter().find(|g| g["id"] == gid))
    {
        d.grinder = Some(Reference::grinder(
            text(&g["presetId"]),
            text(&g["name"]),
            Value::Null,
        ));
    }
    if let Some(Value::Array(gs)) = recipe.get("grinderSettings") {
        d.grinder_settings.clone_from(gs);
    }
    d.extra = recipe
        .iter()
        .filter(|(k, _)| !CREMA_OWN_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Ok(d)
}
