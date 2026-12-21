//! An import keeps a file's values inside the editors' own ranges (#1240):
//! the recipe's steps and hand brew ([`recipe_editor_bounds`]) and the
//! profiles it brings ([`profile_editor_bounds`], with steps up to 105 °C as
//! Decent's own profiles have). A value outside is moved
//! to the nearest end, and the preview says so with the old and the new
//! value, so an import never stores what the editor wouldn't let you type.
//!
//! An unset value stays unset: `0` where it means "none" (a profile's
//! ratio, tank temperature or volume limit), and a field the file leaves out.
//! A Steam step's heater is fitted to the stepper's range too. A step never
//! turns the heater off (the runner keeps the machine's own for `0`), so a
//! heater below the range is the least it takes, not off (#1274 review).

use serde_json::{Value, json};

use super::{Draft, ImportRow, ImportRowKind};
use crate::bounds::{profile_editor_bounds, recipe_editor_bounds};
use crate::crema_profile::CremaProfile;
use crate::cup_lines::{num, temp, weight};
use crate::effective_profile::brew_temp_range;
use crate::hot_water::{HOT_WATER_MAX_ML, StepRange, times_shot_max};
use crate::profile::{ExitMetric, Pump};
use crate::profile_bounds::MAX_TEMPERATURE_C;
use crate::recipe_view::ViewUnits;

/// The hottest profile step an import keeps, °C: Decent's own profiles'
/// (#1240).
const IMPORT_MAX_SEGMENT_TEMP_C: f32 = 105.0;

/// Said after a Steam step's fitted time when the step has milk.
const MILK_TIMES_IT: &str = "; used only when the milk\u{2019}s weight gives no time (a calibrated machine times it by the milk)";

/// How far outside a range a value may be and still be in it.
const NOISE: f32 = 0.001;

/// How a value is shown.
#[derive(Clone, Copy)]
enum Unit {
    Grams,
    Celsius,
    /// A difference of temperatures.
    Degrees,
    Seconds,
    Bar,
    MlPerS,
    Ml,
    /// The `x` of 1:x.
    Ratio,
    /// A multiple of the shot.
    Times,
}

fn show(v: f32, unit: Unit, units: &ViewUnits) -> String {
    match unit {
        Unit::Grams => weight(v, &units.weight),
        Unit::Celsius => temp(v, &units.temp),
        Unit::Degrees if units.temp == "F" => format!("{} \u{b0}F", num(v * 9.0 / 5.0, 1)),
        Unit::Degrees => format!("{} \u{b0}C", num(v, 1)),
        Unit::Seconds => format!("{} s", num(v, 1)),
        Unit::Bar => format!("{} bar", num(v, 1)),
        Unit::MlPerS => format!("{} ml/s", num(v, 1)),
        Unit::Ml => format!("{} ml", num(v, 0)),
        Unit::Ratio => format!("1:{}", num(v, 1)),
        Unit::Times => format!("{}\u{d7} the shot", num(v, 1)),
    }
}

/// What it changed, as preview rows.
struct Fitter<'a> {
    units: &'a ViewUnits,
    rows: Vec<ImportRow>,
}

impl Fitter<'_> {
    fn said(&mut self, what: &str, from: f32, to: f32, unit: Unit) {
        let to_shown = show(to, unit, self.units);
        let ours = if to > from {
            format!("{to_shown}: the least Crema takes")
        } else {
            format!("{to_shown}: the most Crema takes")
        };
        self.rows.push(ImportRow::new(
            ImportRowKind::Warn,
            what,
            show(from, unit, self.units),
            ours,
        ));
    }

    /// `v` within `r`; a change is said as `what`.
    fn fit(&mut self, what: &str, v: f32, r: &StepRange, unit: Unit) -> f32 {
        // Rounding noise in a file (-0.0000004 bar) is in range.
        if v >= r.min - NOISE && v <= r.max + NOISE {
            return v;
        }
        let to = v.clamp(r.min, r.max);
        self.said(what, v, to, unit);
        to
    }

    /// A JSON number at `obj[key]`, when there is one.
    fn fit_json(&mut self, what: &str, obj: &mut Value, key: &str, r: &StepRange, unit: Unit) {
        #[allow(clippy::cast_possible_truncation)]
        let Some(v) = obj.get(key).and_then(Value::as_f64).map(|v| v as f32) else {
            return;
        };
        let to = self.fit(what, v, r, unit);
        if to.to_bits() != v.to_bits() {
            obj[key] = json!(to);
        }
    }
}

/// Fits `d` (see the module docs), and adds what it changed to its rows.
pub(super) fn fit_draft(d: &mut Draft, units: &ViewUnits) {
    let mut f = Fitter {
        units,
        rows: Vec::new(),
    };
    let b = recipe_editor_bounds();
    if d.brew.is_object() {
        let brew = &mut d.brew;
        f.fit_json("Coffee", brew, "doseG", &b.brew_dose_g, Unit::Grams);
        f.fit_json("Temperature", brew, "tempC", &b.brew_temp_c, Unit::Celsius);
        let water = &mut brew["water"];
        match water["mode"].as_str() {
            Some("grams") => f.fit_json("Water", water, "value", &b.brew_water_g, Unit::Grams),
            Some("ratio") => f.fit_json("Water", water, "value", &b.brew_ratio, Unit::Ratio),
            _ => {}
        }
    }
    // The yield the last Shot sets, for × the shot (X68).
    let mut shot_out_g: Option<f32> = None;
    for (i, step) in d.steps.iter_mut().enumerate() {
        let n = i + 1;
        let what = |field: &str| format!("Step {n} {field}");
        match step["kind"].as_str() {
            Some("shot") => {
                f.fit_json(&what("dose"), step, "doseG", &b.shot_dose_g, Unit::Grams);
                f.fit_json(
                    &what("temperature offset"),
                    step,
                    "tempOffsetC",
                    &b.shot_temp_offset_c,
                    Unit::Degrees,
                );
                f.fit_json(
                    &what("pre-infusion"),
                    step,
                    "preinfS",
                    &b.shot_preinf_s,
                    Unit::Seconds,
                );
                let y = &mut step["yieldTarget"];
                match y["mode"].as_str() {
                    Some("grams") => {
                        f.fit_json(&what("yield"), y, "value", &b.shot_yield_g, Unit::Grams);
                    }
                    Some("ratio") => {
                        f.fit_json(&what("yield"), y, "value", &b.shot_yield_ratio, Unit::Ratio);
                    }
                    _ => {}
                }
                #[allow(clippy::cast_possible_truncation)]
                let number = |v: &Value| v.as_f64().map(|v| v as f32).filter(|v| *v > 0.0);
                shot_out_g = match step["yieldTarget"]["mode"].as_str() {
                    Some("grams") => number(&step["yieldTarget"]["value"]),
                    Some("ratio") => number(&step["yieldTarget"]["value"])
                        .zip(number(&step["doseG"]))
                        .map(|(r, d)| r * d),
                    _ => None,
                };
            }
            Some("water") => {
                f.fit_json(
                    &what("temperature"),
                    step,
                    "tempC",
                    &b.water_temp_c,
                    Unit::Celsius,
                );
                let a = &mut step["amount"];
                match a["mode"].as_str() {
                    Some("grams") => {
                        f.fit_json(&what("water"), a, "value", &b.water_g, Unit::Grams)
                    }
                    Some("timesShot") => {
                        let before = f.rows.len();
                        f.fit_json(&what("water"), a, "value", &b.water_times_shot, Unit::Times);
                        #[allow(clippy::cast_possible_truncation)]
                        if let Some(x) = a["value"].as_f64().map(|x| x as f32)
                            && let Some(max) = shot_out_g.and_then(times_shot_max)
                            && x > max + NOISE
                        {
                            // One row for the step's water: the file's value
                            // and what Crema keeps.
                            let theirs = f.rows.get(before).map_or_else(
                                || show(x, Unit::Times, f.units),
                                |r| r.theirs.clone(),
                            );
                            f.rows.truncate(before);
                            f.rows.push(ImportRow::new(
                                ImportRowKind::Warn,
                                &what("water"),
                                theirs,
                                format!(
                                    "{}: {}, the most Crema pours",
                                    show(max, Unit::Times, f.units),
                                    show(HOT_WATER_MAX_ML, Unit::Grams, f.units)
                                ),
                            ));
                            a["value"] = json!(max);
                        }
                    }
                    _ => {}
                }
            }
            Some("steam") => {
                f.fit_json(&what("milk"), step, "milkG", &b.milk_g, Unit::Grams);
                f.fit_json(&what("finish"), step, "finishC", &b.finish_c, Unit::Celsius);
                let before = f.rows.len();
                f.fit_json(
                    &what("steam time"),
                    step,
                    "steamS",
                    &b.steam_s,
                    Unit::Seconds,
                );
                // With milk, a calibrated machine times the step by the milk's
                // weight: the file's time is only the fallback (#1274 review).
                if step["milkG"].as_f64().is_some_and(|g| g > 0.0)
                    && let Some(row) = f.rows.get_mut(before)
                {
                    row.ours.push_str(MILK_TIMES_IT);
                }
                #[allow(clippy::cast_possible_truncation)]
                if let Some(c) = step["steamTempC"].as_f64().map(|c| c as f32) {
                    // 0 is "the machine's own"; anything below it is too.
                    if c > 0.0 {
                        let to = f.fit(&what("steam heater"), c, &b.steam_temp_c, Unit::Celsius);
                        if to != c {
                            step["steamTempC"] = json!(to);
                        }
                    } else if c < 0.0 {
                        f.rows.push(ImportRow::new(
                            ImportRowKind::Warn,
                            &what("steam heater"),
                            show(c, Unit::Celsius, f.units),
                            "the machine\u{2019}s own".to_owned(),
                        ));
                        step["steamTempC"] = json!(0.0);
                    }
                }
            }
            Some(_) => {
                if step["target"]["g"].is_number() {
                    f.fit_json(
                        &what("target"),
                        &mut step["target"],
                        "g",
                        &b.pour_g,
                        Unit::Grams,
                    );
                }
                #[allow(clippy::cast_possible_truncation)]
                if let Some(v) = step["durationS"].as_f64().map(|v| v as f32) {
                    let to = f.fit(&what("time"), v, &b.wait_s, Unit::Seconds);
                    if to != v {
                        // Whole seconds, as the step stores them.
                        #[allow(clippy::cast_sign_loss)]
                        let whole = to.round() as u32;
                        step["durationS"] = json!(whole);
                    }
                }
            }
            None => {}
        }
    }
    d.changed = std::mem::take(&mut f.rows);
    for p in &mut d.profiles {
        if let Some(profile) = &mut p.embedded {
            fit_profile(&mut f, profile);
            p.changed = std::mem::take(&mut f.rows);
        }
    }
    fit_temp_offsets(d, units);
}

/// A Shot step's temperature offset within what the runner takes on the
/// profile the file brings for it: no step past the DE1's 100 °C, as the
/// profile's own range has it ([`brew_temp_range`]). The runner refuses a
/// brew temperature past that whole, and runs the profile's own (#1274
/// review), so the offset stops where it would run. One row per step: a
/// change the editor's range already made is said once, with the file's
/// value.
fn fit_temp_offsets(d: &mut Draft, units: &ViewUnits) {
    for (i, step) in d.steps.iter_mut().enumerate() {
        #[allow(clippy::cast_possible_truncation)]
        let Some(offset) = step["tempOffsetC"].as_f64().map(|v| v as f32) else {
            continue;
        };
        let from = super::sources::crema_profile_id(step);
        let Some(profile) = d
            .profiles
            .iter()
            .find(|p| p.source_id.is_none() || p.source_id.as_deref() == from)
            .and_then(|p| p.embedded.as_ref())
        else {
            continue;
        };
        let range = brew_temp_range(profile);
        let hi = (range.max.min(MAX_TEMPERATURE_C) - range.anchor).max(0.0);
        let lo = (range.min - range.anchor).min(0.0);
        let to = offset.clamp(lo, hi);
        if (to - offset).abs() <= NOISE {
            continue;
        }
        step["tempOffsetC"] = json!(to);
        let what = format!("Step {} temperature offset", i + 1);
        let ours = format!(
            "{}: the {} \u{201c}{}\u{201d} takes",
            show(to, Unit::Degrees, units),
            if to < offset { "most" } else { "least" },
            profile.name
        );
        if let Some(row) = d.changed.iter_mut().find(|r| r.what == what) {
            row.ours = ours;
        } else {
            d.changed.push(ImportRow::new(
                ImportRowKind::Warn,
                &what,
                show(offset, Unit::Degrees, units),
                ours,
            ));
        }
    }
}

/// The profile editor's ranges on `p`.
fn fit_profile(f: &mut Fitter<'_>, p: &mut CremaProfile) {
    let b = profile_editor_bounds();
    // Decent's own tea and cleaning profiles step at 105 °C, which the DE1
    // takes: a profile keeps it, though the editor types up to 100.
    let segment_temp = StepRange {
        max: IMPORT_MAX_SEGMENT_TEMP_C,
        ..b.segment_temp_c.clone()
    };
    let said = f.rows.len();
    let name = p.name.clone();
    let what = |field: &str| format!("\u{201c}{name}\u{201d} {field}");
    p.dose = f.fit(&what("dose"), p.dose, &b.dose_g, Unit::Grams);
    p.yield_out = f.fit(&what("yield"), p.yield_out, &b.yield_g, Unit::Grams);
    if p.target_ratio > 0.0 {
        p.target_ratio = f.fit(&what("ratio"), p.target_ratio, &b.ratio, Unit::Ratio);
    }
    p.tank_temperature_c = f.fit(
        &what("tank temperature"),
        p.tank_temperature_c,
        &b.tank_temp_c,
        Unit::Celsius,
    );
    let volume = f32::from(p.max_total_volume_ml);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        p.max_total_volume_ml =
            f.fit(&what("volume"), volume, &b.max_total_volume_ml, Unit::Ml) as u16;
    }
    for (i, s) in p.segments.iter_mut().enumerate() {
        let n = i + 1;
        let what = |field: &str| format!("\u{201c}{name}\u{201d} step {n} {field}");
        let (target, unit) = match s.mode {
            Pump::Pressure => (&b.pressure_bar, Unit::Bar),
            Pump::Flow => (&b.flow_ml_s, Unit::MlPerS),
        };
        s.target = f.fit(&what("target"), s.target, target, unit);
        s.time = f.fit(&what("time"), s.time, &b.segment_time_s, Unit::Seconds);
        s.temp = f.fit(&what("temperature"), s.temp, &segment_temp, Unit::Celsius);
        let volume = f32::from(s.volume_limit_ml);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            s.volume_limit_ml =
                f.fit(&what("volume"), volume, &b.segment_volume_ml, Unit::Ml) as u16;
        }
        if let Some(l) = &mut s.limiter {
            // A limiter holds the other quantity.
            let (value, unit) = match s.mode {
                Pump::Pressure => (&b.flow_ml_s, Unit::MlPerS),
                Pump::Flow => (&b.pressure_bar, Unit::Bar),
            };
            l.value = f.fit(&what("limiter"), l.value, value, unit);
            l.range = f.fit(&what("limiter range"), l.range, &b.limiter_range, unit);
        }
        if let Some(e) = &mut s.exit {
            let (r, unit) = match e.metric {
                ExitMetric::Pressure => (&b.pressure_bar, Unit::Bar),
                ExitMetric::Flow => (&b.flow_ml_s, Unit::MlPerS),
            };
            e.threshold = f.fit(&what("exit"), e.threshold, r, unit);
        }
    }
    if f.rows.len() > said {
        // Its brew temperature is its first step's.
        *p = crate::effective_profile::with_derived_brew_temp(p.clone());
    }
}
