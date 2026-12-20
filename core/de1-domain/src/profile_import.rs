//! Import legacy DE1-app profile formats into Crema's [`Profile`].
//!
//! Crema's [`Profile`] is the *advanced* multi-step model with serde JSON. The
//! legacy DE1 tablet app ships three on-disk profile formats this module can
//! ingest:
//!
//! - **v2 JSON** ([`import_v2_json`]) — the modern format. A JSON object with a
//!   `steps` array; each step already carries pump/transition/exit/limiter
//!   fields. Maps step-for-step. This is the primary, highest-value path.
//!   [`export_v2_json`] is its inverse, emitting the same shape so a profile
//!   round-trips faithfully.
//! - **Legacy Tcl-dict** ([`import_legacy_tcl`]) — the original flat
//!   `key value` Tcl-dictionary format (the `*.tcl` files in the legacy
//!   `profiles/` directory). An *advanced* (`settings_2c`) Tcl profile carries
//!   a pre-expanded `advanced_shot` list; a *simple pressure* (`settings_2a`)
//!   or *simple flow* (`settings_2b`) one carries only a handful of scalar
//!   settings, which this module expands the same way the legacy app's
//!   `pressure_to_advanced_list` / `flow_to_advanced_list` do.
//!
//! All functions are sans-IO: they take the already-loaded profile text and
//! return a [`Profile`] or an [`ImportError`]. Reading the file from disk is
//! the shell's job.

use crate::error::ImportError;
use crate::profile::{
    BeverageType, Compare, ExitCondition, ExitMetric, Limiter, Profile, ProfileStep, Pump,
    TempSensor, Transition,
};

/// The DE1's frame limit (de1app, pyDE1): a profile may hold at most this
/// many steps. Longer imports are rejected, never truncated.
const MAX_STEPS: usize = crate::profile_bounds::MAX_PROFILE_STEPS as usize;

/// The step bound for a profile embedded in a shot record
/// ([`import_v2_json_embedded`]): 32, the cap Crema used before it adopted
/// the DE1's 20 (and the frame-index space a v1 upload can address at all).
/// A pulled shot's recipe stays readable even when it can no longer upload.
const MAX_EMBEDDED_STEPS: usize = 32;

// ---------------------------------------------------------------------------
// v2 JSON import
// ---------------------------------------------------------------------------

/// One step of a legacy v2 JSON profile, as it appears on disk.
///
/// The numeric fields are strings in some exported profiles and bare numbers
/// in others, so they are parsed leniently via [`Scalar`].
#[derive(serde::Deserialize)]
struct V2Step {
    #[serde(default)]
    name: String,
    #[serde(default)]
    temperature: Scalar,
    #[serde(default)]
    sensor: Option<String>,
    #[serde(default)]
    pump: Option<String>,
    #[serde(default)]
    transition: Option<String>,
    #[serde(default)]
    pressure: Scalar,
    #[serde(default)]
    flow: Scalar,
    #[serde(default)]
    seconds: Scalar,
    #[serde(default)]
    volume: Scalar,
    #[serde(default)]
    exit: Option<V2Exit>,
    #[serde(default)]
    limiter: Option<V2Limiter>,
    /// Per-step target weight (grams). Optional in v2 — null when the
    /// step does not watch weight. Reaprime emits `null` explicitly;
    /// Crema preserves the Option<f32>.
    #[serde(default)]
    weight: Option<Scalar>,
}

/// The early-exit object of a legacy v2 JSON step.
#[derive(serde::Deserialize)]
struct V2Exit {
    /// `"pressure"` or `"flow"`.
    #[serde(rename = "type")]
    kind: String,
    /// `"over"` or `"under"`.
    condition: String,
    /// The threshold (bar or ml/s).
    #[serde(default)]
    value: Scalar,
}

/// The advanced limiter object of a legacy v2 JSON step.
#[derive(serde::Deserialize)]
struct V2Limiter {
    #[serde(default)]
    value: Scalar,
    #[serde(default)]
    range: Scalar,
}

/// A whole legacy v2 JSON profile.
#[derive(serde::Deserialize)]
struct V2Profile {
    #[serde(default)]
    title: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    steps: Vec<V2Step>,
    #[serde(default)]
    target_weight: Scalar,
    #[serde(default)]
    target_volume: Scalar,
    /// Number of leading steps that count as preinfusion (volume-tracking
    /// starts after them).
    #[serde(default)]
    target_volume_count_start: Scalar,
    /// Recommended dry coffee dose, grams — the legacy `grinder_dose_weight`.
    #[serde(default)]
    grinder_dose_weight: Scalar,
    /// Profile author — free-text metadata.
    #[serde(default)]
    author: String,
    /// Beverage type as written, `None` when the key is missing or `null`.
    /// [`BeverageType::of_import`] reads it with the title: the shared alias
    /// map when given, title keywords when not (#660).
    #[serde(default)]
    beverage_type: Option<String>,
    /// Target tank temperature, °C.
    #[serde(default)]
    tank_temperature: Scalar,
    /// Community schema version — captured as the source string so an
    /// exotic version (e.g. `"2.1"`) round-trips. Default `"2"` if
    /// absent. Accepts string OR number in the source JSON: reaprime
    /// emits `"2"` (the contract), but many older community profiles
    /// emit a bare integer `2` (de1app TCL JSON dumper drops the
    /// quotes). Both deserialize to `"2"`.
    #[serde(
        default = "default_v2_version_string",
        deserialize_with = "deserialize_version_string"
    )]
    version: String,
}

fn default_v2_version_string() -> String {
    "2".to_string()
}

/// Deserialize the `version` field tolerantly — accepts JSON strings,
/// integers, floats, and null. Strings pass through verbatim; numbers
/// stringify; null → `"2"`. Mirrors the de-facto community profile
/// JSON corpus, which is split between `"version": "2"` (reaprime,
/// modern de1app) and `"version": 2` (older de1app TCL JSON dumper).
fn deserialize_version_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    use serde_json::Value;
    let v = Value::deserialize(deserializer)?;
    Ok(match v {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        // null, bools, arrays, objects all fall back to the canonical
        // schema version. Malformed input is logged elsewhere.
        _ => default_v2_version_string(),
    })
}

/// The drink type an imported JSON profile gets (settings-layering §2.10):
/// what [`import_v2_json`] applies to its `beverage_type` and title.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBeverageTypeInput {
    /// The profile's `beverage_type` as written; `null` or absent when the
    /// file gives none.
    #[serde(default)]
    pub beverage_type: Option<String>,
    /// The profile's title.
    #[serde(default)]
    pub title: String,
}

/// JSON-bridged [`BeverageType::of_import`]: an [`ImportBeverageTypeInput`]
/// JSON in, the type's wire spelling (`"pourover"`) out. The shared
/// conformance suite replays it on every shell.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn import_beverage_type_json(input_json: &str) -> Result<String, String> {
    let input: ImportBeverageTypeInput =
        serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let kind = BeverageType::of_import(input.beverage_type.as_deref(), &input.title);
    serde_json::to_string(&kind).map_err(|e| e.to_string())
}

/// Import a legacy **v2 JSON** profile into a Crema [`Profile`].
///
/// # Errors
///
/// - [`ImportError::Json`] if `json` is not valid v2 JSON.
/// - [`ImportError::NoSteps`] if the profile has no steps.
/// - [`ImportError::TooManySteps`] if it has more than 20 (the DE1's frame
///   limit; never truncated).
pub fn import_v2_json(json: &str) -> Result<Profile, ImportError> {
    import_v2_json_capped(json, MAX_STEPS)
}

/// Import the v2 JSON profile **embedded in a shot record** (a Visualizer
/// pull, a v2 `.json` shot): like [`import_v2_json`], but a profile of 21–32
/// steps is kept, not dropped. Such a profile was legal before Crema adopted
/// the DE1's 20-step cap (cohort review 2026-10-28, #6 #6); the shot's
/// recipe stays readable, and an upload of it is still refused
/// (`TooManySteps`).
///
/// # Errors
///
/// As [`import_v2_json`], with the step bound at 32.
pub fn import_v2_json_embedded(json: &str) -> Result<Profile, ImportError> {
    import_v2_json_capped(json, MAX_EMBEDDED_STEPS)
}

fn import_v2_json_capped(json: &str, max_steps: usize) -> Result<Profile, ImportError> {
    let raw: V2Profile =
        serde_json::from_str(json).map_err(|e| ImportError::Json(e.to_string()))?;

    let steps = raw
        .steps
        .iter()
        .map(v2_step_to_profile_step)
        .collect::<Result<Vec<_>, _>>()?;
    let beverage_type = BeverageType::of_import(raw.beverage_type.as_deref(), &raw.title);

    finish_profile(
        max_steps,
        raw.title,
        raw.notes,
        steps,
        raw.target_volume_count_start.as_u16(),
        raw.target_weight.as_f32(),
        raw.target_volume.as_f32(),
        raw.grinder_dose_weight.as_f32(),
        raw.author,
        beverage_type,
        raw.tank_temperature.as_f32(),
        raw.version,
    )
}

/// Convert one parsed v2 JSON step into a [`ProfileStep`].
fn v2_step_to_profile_step(step: &V2Step) -> Result<ProfileStep, ImportError> {
    let pump = parse_pump(step.pump.as_deref())?;
    let target = match pump {
        Pump::Pressure => step.pressure.as_f32(),
        Pump::Flow => step.flow.as_f32(),
    };

    let exit = match &step.exit {
        Some(e) => Some(parse_exit(&e.kind, &e.condition, e.value.as_f32())?),
        None => None,
    };

    let limiter = step.limiter.as_ref().and_then(|l| {
        // The legacy app emits a limiter only when its value is non-negative;
        // a zero/absent value means "no limiter".
        let value = l.value.as_f32();
        (value > 0.0).then_some(Limiter {
            value,
            range: l.range.as_f32(),
        })
    });

    // Per-step weight target — `null` or 0 means "no weight target",
    // any positive value becomes `Some(weight)`. Reaprime serializes
    // null explicitly for missing weights; Crema treats 0 the same.
    let weight = step
        .weight
        .as_ref()
        .map(Scalar::as_f32)
        .filter(|w| *w > 0.0);

    Ok(ProfileStep {
        name: step.name.clone(),
        pump,
        target,
        temperature_c: step.temperature.as_f32(),
        temp_sensor: parse_sensor(step.sensor.as_deref())?,
        transition: parse_transition(step.transition.as_deref())?,
        duration_seconds: step.seconds.as_f32(),
        exit,
        volume_limit_ml: clamp_volume(step.volume.as_f32()),
        limiter,
        weight,
    })
}

// ---------------------------------------------------------------------------
// v2 JSON export
// ---------------------------------------------------------------------------

/// One step of a v2 JSON profile, in the shape this module emits.
///
/// The inverse of [`V2Step`]: numeric fields are bare JSON numbers (which
/// [`import_v2_json`] accepts), and the field names and enum spellings match
/// what the importer reads, so the output is faithfully re-importable.
#[derive(serde::Serialize)]
struct V2StepOut {
    name: String,
    temperature: f32,
    /// `"coffee"` (basket) or `"water"` (mix).
    sensor: &'static str,
    /// `"pressure"` or `"flow"`.
    pump: &'static str,
    /// `"fast"` or `"smooth"`.
    transition: &'static str,
    pressure: f32,
    flow: f32,
    seconds: f32,
    volume: u16,
    /// Per-step target weight. Emitted as `null` when None (reaprime
    /// emits the slot explicitly for hash-stability); a non-zero
    /// positive number when set.
    weight: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit: Option<V2ExitOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limiter: Option<V2LimiterOut>,
}

/// The early-exit object of an emitted v2 JSON step.
#[derive(serde::Serialize)]
struct V2ExitOut {
    /// `"pressure"` or `"flow"`.
    #[serde(rename = "type")]
    kind: &'static str,
    /// `"over"` or `"under"`.
    condition: &'static str,
    value: f32,
}

/// The advanced limiter object of an emitted v2 JSON step.
#[derive(serde::Serialize)]
struct V2LimiterOut {
    value: f32,
    range: f32,
}

/// A whole v2 JSON profile, in the shape this module emits.
#[derive(serde::Serialize)]
struct V2ProfileOut {
    title: String,
    notes: String,
    /// Constant `"advanced"` — every Crema [`Profile`] is a multi-step profile.
    #[serde(rename = "type")]
    kind: &'static str,
    /// Schema version, emitted as the **string** `"2"` per the
    /// community v2 contract (reaprime: `'version': '2'`). The
    /// importer accepts both the string and a bare integer so older
    /// dumps still round-trip.
    version: String,
    /// Profile author (free text). Reaprime's `Profile.author`.
    author: String,
    /// `"espresso"` / `"calibrate"` / `"cleaning"` / `"manual"` /
    /// `"pourover"` per the v2 enum.
    beverage_type: &'static str,
    /// Target tank temperature, °C (0 for "no override").
    tank_temperature: f32,
    steps: Vec<V2StepOut>,
    target_weight: f32,
    target_volume: f32,
    target_volume_count_start: u8,
    /// The recommended dry coffee dose, grams — the legacy `grinder_dose_weight`.
    grinder_dose_weight: f32,
    /// de1app's profile type (`profiles_v2` metadata, `profile.tcl`
    /// `legacy_profile_to_v2`): every Crema profile is advanced, `settings_2c`.
    /// Decenza reads its type from this key first.
    legacy_profile_type: &'static str,
    /// de1app's `profile_language`; Crema profiles carry none.
    lang: &'static str,
    /// de1app's `profile_hide`: an exported profile is visible.
    hidden: u8,
    /// Crema's library metadata with no v2 field (see `crate::profile_file`);
    /// other apps ignore the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    crema: Option<serde_json::Value>,
}

/// Export a Crema [`Profile`] as a legacy **v2 JSON** profile string.
///
/// The inverse of [`import_v2_json`]: the emitted JSON uses the v2 schema's
/// field names and enum spellings, so feeding the result back through
/// [`import_v2_json`] reconstructs an equal [`Profile`].
///
/// The per-step `target` is written into both the `pressure` and `flow`
/// fields' slot — only the field matching the step's `pump` carries the
/// value, the other is `0.0` — exactly as [`v2_step_to_profile_step`] reads
/// them back.
///
/// # Errors
///
/// [`serde_json::Error`] if the document fails to serialize. In practice
/// unreachable (a `Profile` is plain scalars + strings with bounded floats),
/// but RS5: surfaced rather than silently yielding an empty string.
pub fn export_v2_json(profile: &Profile) -> Result<String, serde_json::Error> {
    // The legacy app pretty-prints its profiles, so do the same for
    // human-readable output. RS5: surface a serialize error rather than emit "".
    serde_json::to_string_pretty(&v2_out(profile, None))
}

/// [`export_v2_json`]'s document with Crema's `crema` extension object, pretty
/// (`pretty`) or on one line — the profile-file exporter's encoder.
pub(crate) fn export_v2_json_with(
    profile: &Profile,
    crema: Option<serde_json::Value>,
    pretty: bool,
) -> Result<String, serde_json::Error> {
    let out = v2_out(profile, crema);
    if pretty {
        serde_json::to_string_pretty(&out)
    } else {
        serde_json::to_string(&out)
    }
}

/// The v2 document [`export_v2_json`] writes for `profile`.
fn v2_out(profile: &Profile, crema: Option<serde_json::Value>) -> V2ProfileOut {
    let steps = profile.steps.iter().map(step_to_v2).collect();

    V2ProfileOut {
        title: profile.title.clone(),
        notes: profile.notes.clone(),
        kind: "advanced",
        version: profile.version.clone(),
        author: profile.author.clone(),
        beverage_type: match profile.beverage_type {
            BeverageType::Espresso => "espresso",
            BeverageType::Calibrate => "calibrate",
            BeverageType::Cleaning => "cleaning",
            BeverageType::Manual => "manual",
            BeverageType::Pourover => "pourover",
        },
        tank_temperature: profile.tank_temperature,
        steps,
        target_weight: profile.target_weight,
        // Crema's whole-shot volume limit is the legacy `target_volume`.
        target_volume: f32::from(profile.max_total_volume_ml),
        target_volume_count_start: profile.preinfuse_step_count,
        grinder_dose_weight: profile.dose,
        legacy_profile_type: "settings_2c",
        lang: "",
        hidden: 0,
        crema,
    }
}

/// Serialize a profile's steps into the community-v2 step shape (the same shape
/// [`export_v2_json`] emits) as generic JSON values. Used by the shot exporter
/// (`crate::history_export::profile_out`) to embed the *recipe* — not just the
/// title — in an uploaded shot, so a profile downloaded back from Visualizer
/// imports as a real profile instead of an empty stub (#12).
pub(crate) fn steps_to_v2_values(steps: &[ProfileStep]) -> Vec<serde_json::Value> {
    steps
        .iter()
        .map(|s| serde_json::to_value(step_to_v2(s)).unwrap_or(serde_json::Value::Null))
        .collect()
}

/// Convert one [`ProfileStep`] into its emitted v2 JSON step.
fn step_to_v2(step: &ProfileStep) -> V2StepOut {
    // Only the field matching the pump priority carries the target value.
    let (pressure, flow) = match step.pump {
        Pump::Pressure => (step.target, 0.0),
        Pump::Flow => (0.0, step.target),
    };

    V2StepOut {
        name: step.name.clone(),
        temperature: step.temperature_c,
        sensor: match step.temp_sensor {
            TempSensor::Coffee => "coffee",
            TempSensor::Water => "water",
        },
        pump: match step.pump {
            Pump::Pressure => "pressure",
            Pump::Flow => "flow",
        },
        transition: match step.transition {
            Transition::Fast => "fast",
            Transition::Smooth => "smooth",
        },
        pressure,
        flow,
        seconds: step.duration_seconds,
        volume: step.volume_limit_ml,
        weight: step.weight,
        exit: step.exit.map(|exit| V2ExitOut {
            kind: match exit.metric {
                ExitMetric::Pressure => "pressure",
                ExitMetric::Flow => "flow",
            },
            condition: match exit.compare {
                Compare::Over => "over",
                Compare::Under => "under",
            },
            value: exit.threshold,
        }),
        limiter: step.limiter.map(|limiter| V2LimiterOut {
            value: limiter.value,
            range: limiter.range,
        }),
    }
}

// ---------------------------------------------------------------------------
// Legacy Tcl-dict import
// ---------------------------------------------------------------------------

/// Import a legacy **Tcl-dict** profile (a `*.tcl` profile file) into a Crema
/// [`Profile`].
///
/// Handles all three legacy profile types: a simple pressure profile
/// (`settings_2a`), a simple flow profile (`settings_2b`), and an advanced
/// profile (`settings_2c`). Simple profiles are expanded into a step list
/// using the same algorithm as the legacy app.
///
/// # Errors
///
/// - [`ImportError::Tcl`] if `tcl` is not a well-formed Tcl dictionary.
/// - [`ImportError::NoSteps`] if the resulting profile has no steps.
/// - [`ImportError::TooManySteps`] if it has more than 20 (the DE1's frame
///   limit; never truncated).
pub fn import_legacy_tcl(tcl: &str) -> Result<Profile, ImportError> {
    let dict = TclDict::parse_profile(tcl)?;

    // A Visualizer export of a shot that was uploaded *without* its profile is a
    // dict of blank fields (`advanced_shot {}`, `espresso_pressure {}`, …) — only
    // `profile_notes` carries "Downloaded from Visualizer". The simple builders
    // below would otherwise fabricate a placeholder `empty_frame` step, so a
    // profile-less source imports as a junk 1-step profile instead of failing.
    // Guard here so the Tcl path rejects it exactly like the v2-JSON path rejects
    // `"steps": []` (both -> `NoSteps`).
    let has_profile_data = !dict.get("advanced_shot").unwrap_or("").trim().is_empty()
        || [
            "espresso_pressure",
            "espresso_temperature",
            "flow_profile_preinfusion",
            "espresso_hold_time",
            "espresso_decline_time",
        ]
        .iter()
        .any(|k| dict.get(k).is_some_and(|v| !v.trim().is_empty()));
    if !has_profile_data {
        return Err(ImportError::NoSteps);
    }

    let profile_type = dict.get("settings_profile_type").unwrap_or("settings_2a");
    let profile_type = fix_profile_type(profile_type);

    let title = dict.get("profile_title").unwrap_or("").to_string();
    let notes = dict.get("profile_notes").unwrap_or("").to_string();

    // A simple profile (`settings_2a` / `settings_2b`) is expanded into steps
    // here, and the expansion also yields its preinfusion step count — the
    // number of leading generated steps that are preinfusion (including the
    // pressure profile's forced-rise steps), exactly as de1app's
    // `pressure_to_advanced_list` / `flow_to_advanced_list` count them
    // (`incr …_count_start` per preinfusion and forced-rise frame;
    // de1app 13a30463). An advanced profile (`settings_2c`) carries its count
    // explicitly in `final_desired_shot_volume_advanced_count_start`.
    let advanced = profile_type == "settings_2c";
    let (steps, count_start) = match profile_type {
        "settings_2b" => flow_to_advanced_list(&dict),
        "settings_2c" => (advanced_shot_to_steps(&dict)?, explicit_count_start(&dict)),
        // `settings_2a` and anything unrecognised: treat as simple pressure.
        _ => pressure_to_advanced_list(&dict),
    };

    // Legacy TCL profiles carry an `author` field and, in most of de1app's
    // own files, a `beverage_type` (70 of its 86 profiles, including the
    // three `Cleaning/…` ones) — read it rather than assume Espresso, or a
    // built-in forward flush is recorded as a shot (cohort review
    // 2026-10-25, report 08 M1), through the alias map JSON shares (#660).
    // A `.tcl` with no type stays Espresso: no title inference here.
    // `tank_temperature` is absent in TCL profiles; default to 0. Version is
    // always the string "2".
    let author = dict.get("author").unwrap_or("").to_string();
    let beverage_type = BeverageType::from_alias(dict.get("beverage_type").unwrap_or(""));
    let tank_temperature = dict.get_f32("tank_temperature").unwrap_or(0.0);

    let (target_weight, target_volume) = stop_targets(&dict, advanced);

    // de1app's per-profile dose is `profile_grinder_dose_weight` (a
    // `profile_vars` key, written by the Streamline skin); a few files carry
    // the older `grinder_dose_weight`. The first positive one wins; 0 means
    // "not set".
    let dose = ["profile_grinder_dose_weight", "grinder_dose_weight"]
        .iter()
        .filter_map(|k| dict.get_f32(k))
        .find(|d| *d > 0.0)
        .unwrap_or(0.0);

    finish_profile(
        MAX_STEPS,
        title,
        notes,
        steps,
        count_start,
        target_weight,
        target_volume,
        dose,
        author,
        beverage_type,
        tank_temperature,
        "2".to_string(),
    )
}

/// An advanced profile's explicit preinfusion count
/// (`final_desired_shot_volume_advanced_count_start`), 0 when absent — de1app
/// resets it to 0 on every profile load (`vars.tcl` `select_profile`), so a
/// file that omits the key has no preinfusion steps. The value is a small step
/// count; clamp before the cast so it fits a u16.
fn explicit_count_start(dict: &TclDict) -> u16 {
    #[allow(clippy::cast_possible_truncation)]
    dict.get("final_desired_shot_volume_advanced_count_start")
        .and_then(|s| s.trim().parse::<f32>().ok())
        .map_or(0, |v| v.clamp(0.0, f32::from(u16::MAX)).round() as u16)
}

/// The profile's stop-at-weight and stop-at-volume targets, picked the way
/// de1app picks them at shot start: an advanced profile uses the `_advanced`
/// keys, a simple profile the plain ones (`de1_de1.tcl` `sav::on_espresso_start`,
/// `device_scale.tcl` SAW target; `pressure_to_advanced_list` copies the plain
/// values over the `_advanced` ones for a simple profile).
///
/// Load-time fallbacks, also de1app's (`profile.tcl` `read_profile`): an
/// advanced profile with no `_advanced` weight uses the plain weight, and a
/// profile with no plain volume uses its plain weight. An advanced profile
/// with no `_advanced` volume falls back to the plain volume (de1app would
/// keep whatever the previous profile left in its settings).
fn stop_targets(dict: &TclDict, advanced: bool) -> (f32, f32) {
    let weight_plain = dict.get_f32("final_desired_shot_weight");
    let volume_plain = dict.get_f32("final_desired_shot_volume").or(weight_plain);
    if advanced {
        let weight = dict
            .get_f32("final_desired_shot_weight_advanced")
            .or(weight_plain);
        let volume = dict
            .get_f32("final_desired_shot_volume_advanced")
            .or(volume_plain);
        (weight.unwrap_or(0.0), volume.unwrap_or(0.0))
    } else {
        (weight_plain.unwrap_or(0.0), volume_plain.unwrap_or(0.0))
    }
}

/// Parse a Tcl-dict advanced profile's pre-expanded `advanced_shot` list.
fn advanced_shot_to_steps(dict: &TclDict) -> Result<Vec<ProfileStep>, ImportError> {
    let list = dict.get("advanced_shot").unwrap_or("");
    let step_dicts = TclDict::parse_list_of_dicts(list)?;
    step_dicts.iter().map(tcl_step_to_profile_step).collect()
}

/// Convert one parsed Tcl-dict step into a [`ProfileStep`].
fn tcl_step_to_profile_step(step: &TclDict) -> Result<ProfileStep, ImportError> {
    let pump = parse_pump(step.get("pump"))?;
    let target = match pump {
        Pump::Pressure => step.get_f32("pressure").unwrap_or(0.0),
        Pump::Flow => step.get_f32("flow").unwrap_or(0.0),
    };

    // The legacy step carries an exit only when `exit_if` is truthy. The
    // active condition is named by `exit_type`, with the threshold stored in
    // the matching `exit_<metric>_<dir>` field.
    let exit = if step.get("exit_if").map(is_tcl_true).unwrap_or(false) {
        match step.get("exit_type") {
            Some(kind) => Some(parse_tcl_exit(kind, step)?),
            None => None,
        }
    } else {
        None
    };

    // The limiter is present only when `max_flow_or_pressure` is set and
    // positive.
    let limiter = match (
        step.get_f32("max_flow_or_pressure"),
        step.get_f32("max_flow_or_pressure_range"),
    ) {
        (Some(value), Some(range)) if value > 0.0 => Some(Limiter { value, range }),
        _ => None,
    };

    // Per-step exit weight (grams). de1app writes `weight 0` on every step;
    // 0 or absent means "no weight exit", so only a positive value is kept
    // (e.g. A-Flow's `weight 3.6 name Infuse`). Enforced app-side by
    // `StepWeightExit` — the DE1 frame has no weight field.
    let weight = step.get_f32("weight").filter(|w| *w > 0.0);

    Ok(ProfileStep {
        name: step.get("name").unwrap_or("").to_string(),
        pump,
        target,
        temperature_c: step.get_f32("temperature").unwrap_or(0.0),
        temp_sensor: parse_sensor(step.get("sensor"))?,
        transition: parse_transition(step.get("transition"))?,
        duration_seconds: step.get_f32("seconds").unwrap_or(0.0),
        exit,
        volume_limit_ml: clamp_volume(step.get_f32("volume").unwrap_or(0.0)),
        limiter,
        weight,
    })
}

/// Map a legacy Tcl-dict `exit_type` plus its threshold field to an
/// [`ExitCondition`].
fn parse_tcl_exit(kind: &str, step: &TclDict) -> Result<ExitCondition, ImportError> {
    let (metric, compare, field) = match kind {
        "pressure_over" => (ExitMetric::Pressure, Compare::Over, "exit_pressure_over"),
        "pressure_under" => (ExitMetric::Pressure, Compare::Under, "exit_pressure_under"),
        "flow_over" => (ExitMetric::Flow, Compare::Over, "exit_flow_over"),
        "flow_under" => (ExitMetric::Flow, Compare::Under, "exit_flow_under"),
        other => return Err(ImportError::UnknownValue("exit_type", other.to_string())),
    };
    Ok(ExitCondition {
        metric,
        compare,
        threshold: step.get_f32(field).unwrap_or(0.0),
    })
}

// ---------------------------------------------------------------------------
// Simple -> advanced conversion
//
// Ports of the legacy `pressure_to_advanced_list` / `flow_to_advanced_list`
// procedures (`de1plus/profile.tcl`). A simple profile is a handful of scalar
// settings; the legacy app expands it into a multi-step frame list.
// ---------------------------------------------------------------------------

/// The temperatures of the four legacy conversion frames (boost, preinfusion,
/// hold, decline), honouring per-step temperatures when enabled.
struct StepTemps {
    boost: f32,
    preinfusion: f32,
    hold: f32,
    decline: f32,
}

/// Resolve the per-frame temperatures and the lengths of the two preinfusion
/// frames. Shared by both simple-conversion algorithms.
fn resolve_conversion(dict: &TclDict) -> (StepTemps, f32, f32) {
    let preinfusion_time = dict.get_f32("preinfusion_time").unwrap_or(0.0);
    let steps_enabled = dict
        .get("espresso_temperature_steps_enabled")
        .map(is_tcl_true)
        .unwrap_or(false);

    let (first_len, second_len, temps) = if steps_enabled {
        let bump = dict.get_f32("temp_bump_time_seconds").unwrap_or(2.0);
        let second = (preinfusion_time - bump).max(0.0);
        let temps = StepTemps {
            boost: dict.get_f32("espresso_temperature_0").unwrap_or(0.0),
            preinfusion: dict.get_f32("espresso_temperature_1").unwrap_or(0.0),
            hold: dict.get_f32("espresso_temperature_2").unwrap_or(0.0),
            decline: dict.get_f32("espresso_temperature_3").unwrap_or(0.0),
        };
        (bump, second, temps)
    } else {
        // No per-step temperatures: every frame uses the single temperature.
        let t = dict.get_f32("espresso_temperature").unwrap_or(0.0);
        let temps = StepTemps {
            boost: t,
            preinfusion: t,
            hold: t,
            decline: t,
        };
        (0.0, preinfusion_time, temps)
    };

    (temps, first_len, second_len)
}

/// Build a flow-priority preinfusion frame that exits when pressure rises past
/// `stop_pressure`.
fn preinfusion_frame(
    name: &str,
    temperature_c: f32,
    flow_rate: f32,
    seconds: f32,
    stop_pressure: f32,
) -> ProfileStep {
    ProfileStep {
        name: name.to_string(),
        pump: Pump::Flow,
        target: flow_rate,
        temperature_c,
        temp_sensor: TempSensor::Coffee,
        transition: Transition::Fast,
        duration_seconds: seconds,
        exit: Some(ExitCondition {
            metric: ExitMetric::Pressure,
            compare: Compare::Over,
            threshold: stop_pressure,
        }),
        volume_limit_ml: 0,
        limiter: None,
        weight: None,
    }
}

/// Port of the legacy `pressure_to_advanced_list`: expand a simple **pressure**
/// profile into an advanced step list.
///
/// Also returns the preinfusion step count, counted as de1app counts it
/// (`profile.tcl` `pressure_to_advanced_list`): one per preinfusion frame and
/// one per "forced rise" frame (de1app 13a30463 — the rise fills headspace
/// rather than pouring, so stop-at-volume must not count it). The hold and
/// decline frames are pour.
fn pressure_to_advanced_list(dict: &TclDict) -> (Vec<ProfileStep>, u16) {
    let (temps, first_len, second_len) = resolve_conversion(dict);
    let flow_rate = dict.get_f32("preinfusion_flow_rate").unwrap_or(4.0);
    let stop_pressure = dict.get_f32("preinfusion_stop_pressure").unwrap_or(0.0);
    let pressure = dict.get_f32("espresso_pressure").unwrap_or(0.0);
    let pressure_end = dict.get_f32("pressure_end").unwrap_or(0.0);
    let max_flow = max_value(dict, "maximum_flow", "maximum_flow_range_default");

    let mut steps = Vec::new();
    let mut count: u16 = 0;

    if first_len > 0.0 {
        steps.push(preinfusion_frame(
            "preinfusion temp boost",
            temps.boost,
            flow_rate,
            first_len,
            stop_pressure,
        ));
        count += 1;
    }
    if second_len > 0.0 {
        steps.push(preinfusion_frame(
            "preinfusion",
            temps.preinfusion,
            flow_rate,
            second_len,
            stop_pressure,
        ));
        count += 1;
    }

    // The hold (rise-and-hold) stage. A hold longer than 3 s is preceded by a
    // 3-second forced rise; that 3 s is then subtracted. The rise carries the
    // profile's flow limit like the hold and decline (de1app fdd091f, Decenza
    // 0dbcc442): it was "forced rise", which let a high-flow
    // machine push unlimited flow during the rise.
    let mut hold_time = dict.get_f32("espresso_hold_time").unwrap_or(0.0);
    if hold_time > 0.0 {
        if hold_time > 3.0 {
            steps.push(pressure_frame(
                "forced rise",
                temps.hold,
                pressure,
                3.0,
                Transition::Fast,
                max_flow,
            ));
            count += 1;
            hold_time -= 3.0;
        }
        steps.push(pressure_frame(
            "rise and hold",
            temps.hold,
            pressure,
            hold_time,
            Transition::Fast,
            max_flow,
        ));
    }

    // The decline stage. If the hold stage did not already force the pressure
    // up, the decline is preceded by its own 3-second forced rise.
    let mut decline_time = dict.get_f32("espresso_decline_time").unwrap_or(0.0);
    if decline_time > 0.0 {
        if hold_time < 3.0 && decline_time > 3.0 {
            steps.push(pressure_frame(
                "forced rise",
                temps.decline,
                pressure,
                3.0,
                Transition::Fast,
                max_flow,
            ));
            count += 1;
            decline_time -= 3.0;
        }
        steps.push(pressure_frame(
            "decline",
            temps.decline,
            pressure_end,
            decline_time,
            Transition::Smooth,
            max_flow,
        ));
    }

    if steps.is_empty() {
        steps.push(empty_frame());
    }
    (steps, count)
}

/// Port of the legacy `flow_to_advanced_list`: expand a simple **flow** profile
/// into an advanced step list.
///
/// Also returns the preinfusion step count: one per preinfusion frame, as
/// de1app's `flow_to_advanced_list` counts it (a flow profile has no
/// forced-rise frame).
fn flow_to_advanced_list(dict: &TclDict) -> (Vec<ProfileStep>, u16) {
    let (temps, first_len, second_len) = resolve_conversion(dict);
    let flow_rate = dict.get_f32("preinfusion_flow_rate").unwrap_or(4.0);
    let stop_pressure = dict.get_f32("preinfusion_stop_pressure").unwrap_or(0.0);
    let hold_flow = dict.get_f32("flow_profile_hold").unwrap_or(0.0);
    let decline_flow = dict.get_f32("flow_profile_decline").unwrap_or(0.0);
    let hold_time = dict.get_f32("espresso_hold_time").unwrap_or(0.0);
    let decline_time = dict.get_f32("espresso_decline_time").unwrap_or(0.0);
    let max_pressure = max_value(dict, "maximum_pressure", "maximum_pressure_range_default");

    let mut steps = Vec::new();
    let mut count: u16 = 0;

    if first_len > 0.0 {
        steps.push(preinfusion_frame(
            "preinfusion boost",
            temps.boost,
            flow_rate,
            first_len,
            stop_pressure,
        ));
        count += 1;
    }
    if second_len > 0.0 {
        steps.push(preinfusion_frame(
            "preinfusion",
            temps.preinfusion,
            flow_rate,
            second_len,
            stop_pressure,
        ));
        count += 1;
    }

    // The legacy procedure gates *both* the hold and decline frames on
    // `espresso_hold_time > 0` — the decline frame's own time is its
    // `seconds`, but the frame itself only appears when the hold time is set.
    if hold_time > 0.0 {
        steps.push(flow_frame(
            "hold",
            temps.hold,
            hold_flow,
            hold_time,
            Transition::Fast,
            max_pressure,
        ));
        steps.push(flow_frame(
            "decline",
            temps.decline,
            decline_flow,
            decline_time,
            Transition::Smooth,
            max_pressure,
        ));
    }

    if steps.is_empty() {
        steps.push(empty_frame());
    }
    (steps, count)
}

/// Build a pressure-priority frame, optionally limited.
fn pressure_frame(
    name: &str,
    temperature_c: f32,
    pressure: f32,
    seconds: f32,
    transition: Transition,
    limiter: Option<Limiter>,
) -> ProfileStep {
    ProfileStep {
        name: name.to_string(),
        pump: Pump::Pressure,
        target: pressure,
        temperature_c,
        temp_sensor: TempSensor::Coffee,
        transition,
        duration_seconds: seconds,
        exit: None,
        volume_limit_ml: 0,
        limiter,
        weight: None,
    }
}

/// Build a flow-priority frame, optionally limited.
fn flow_frame(
    name: &str,
    temperature_c: f32,
    flow: f32,
    seconds: f32,
    transition: Transition,
    limiter: Option<Limiter>,
) -> ProfileStep {
    ProfileStep {
        name: name.to_string(),
        pump: Pump::Flow,
        target: flow,
        temperature_c,
        temp_sensor: TempSensor::Coffee,
        transition,
        duration_seconds: seconds,
        exit: None,
        volume_limit_ml: 0,
        limiter,
        weight: None,
    }
}

/// The placeholder frame both legacy conversions emit for a profile with no
/// active stages.
fn empty_frame() -> ProfileStep {
    ProfileStep {
        name: "empty".to_string(),
        pump: Pump::Flow,
        target: 0.0,
        temperature_c: 90.0,
        temp_sensor: TempSensor::Coffee,
        transition: Transition::Smooth,
        duration_seconds: 0.0,
        exit: None,
        volume_limit_ml: 0,
        limiter: None,
        weight: None,
    }
}

/// Resolve a legacy `maximum_flow` / `maximum_pressure` limiter: it applies
/// only when set and non-zero. `range_key` names the matching tolerance field.
fn max_value(dict: &TclDict, value_key: &str, range_key: &str) -> Option<Limiter> {
    match dict.get_f32(value_key) {
        Some(value) if value != 0.0 => Some(Limiter {
            value,
            range: dict.get_f32(range_key).unwrap_or(0.6),
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Assemble the parsed pieces into a validated [`Profile`].
#[allow(clippy::too_many_arguments)]
fn finish_profile(
    max_steps: usize,
    title: String,
    notes: String,
    steps: Vec<ProfileStep>,
    preinfuse_step_count: u16,
    target_weight: f32,
    target_volume: f32,
    dose: f32,
    author: String,
    beverage_type: BeverageType,
    tank_temperature: f32,
    version: String,
) -> Result<Profile, ImportError> {
    if steps.is_empty() {
        return Err(ImportError::NoSteps);
    }
    if steps.len() > max_steps {
        return Err(ImportError::TooManySteps { count: steps.len() });
    }

    // `preinfuse_step_count` can never exceed the step count, which is
    // <= max_steps (at most 32, checked above) so it fits a u16 and a u8.
    let step_count = u16::try_from(steps.len()).unwrap_or(u16::MAX);
    let preinfuse = preinfuse_step_count.min(step_count);
    let preinfuse_step_count = u8::try_from(preinfuse).unwrap_or(u8::MAX);

    // Crema's whole-shot volume limit comes from the legacy target volume.
    let max_total_volume_ml = clamp_volume(target_volume);

    // A negative target weight is meaningless; clamp it to "no target" so the
    // field is always a sane non-negative gram value.
    let target_weight = target_weight.max(0.0);
    // Likewise a negative dose is meaningless; clamp it to "unspecified".
    let dose = dose.max(0.0);

    Ok(Profile {
        yield_mode: crate::yield_target::YieldMode::Grams,
        target_ratio: 0.0,
        // Imported profiles carry no ID — the v2 community contract has no
        // `id` field. The shell mints a fresh ID via the wasm/UniFFI
        // `new_profile_id` bridge before persisting an imported profile.
        id: String::new(),
        title,
        notes,
        steps,
        preinfuse_step_count,
        // Crema's header limits are advisory (the per-step limiter is the real
        // control); the legacy app uploads neutral values here.
        minimum_pressure: 0.0,
        maximum_flow: 0.0,
        max_total_volume_ml,
        // App-side metadata: the legacy `final_desired_shot_weight`. It has no
        // protocol field, so it only needs to survive serde round-trips.
        target_weight,
        // App-side metadata: the legacy `grinder_dose_weight`. Like
        // `target_weight` it has no protocol field.
        dose,
        author,
        beverage_type,
        tank_temperature,
        version,
    })
}

/// Parse a legacy pump field (`"pressure"` / `"flow"`).
fn parse_pump(pump: Option<&str>) -> Result<Pump, ImportError> {
    match pump.map(str::trim) {
        Some("pressure") => Ok(Pump::Pressure),
        Some("flow") => Ok(Pump::Flow),
        Some(other) => Err(ImportError::UnknownValue("pump", other.to_string())),
        None => Err(ImportError::MissingField("pump")),
    }
}

/// Parse a legacy transition field. Strict on known values
/// (`"fast"`/`"smooth"`); a missing field defaults to `Transition::Fast`
/// per the legacy TCL's behaviour; anything else is an
/// [`ImportError::UnknownValue`] — surfaces typos at import time rather
/// than silently degrading mid-shot. Pre-2026-05-22 builds silently fell
/// back to `Fast` on any unknown value.
fn parse_transition(transition: Option<&str>) -> Result<Transition, ImportError> {
    match transition.map(str::trim) {
        Some("fast") | None => Ok(Transition::Fast),
        Some("smooth") => Ok(Transition::Smooth),
        Some(other) => Err(ImportError::UnknownValue("transition", other.to_string())),
    }
}

/// Parse a legacy temperature-sensor field. The wire spelling
/// `"coffee"` maps to Crema's [`TempSensor::Coffee`] (the basket
/// thermocouple); `"water"` maps to [`TempSensor::Water`] (the mix-out
/// thermocouple). Strict on unknown values; an absent
/// field defaults to `Coffee` (legacy TCL default).
fn parse_sensor(sensor: Option<&str>) -> Result<TempSensor, ImportError> {
    match sensor.map(str::trim) {
        Some("coffee") | None => Ok(TempSensor::Coffee),
        Some("water") => Ok(TempSensor::Water),
        Some(other) => Err(ImportError::UnknownValue("sensor", other.to_string())),
    }
}

/// Parse a v2 JSON exit object's `type`/`condition` into an [`ExitCondition`].
fn parse_exit(kind: &str, condition: &str, threshold: f32) -> Result<ExitCondition, ImportError> {
    let metric = match kind.trim() {
        "pressure" => ExitMetric::Pressure,
        "flow" => ExitMetric::Flow,
        other => return Err(ImportError::UnknownValue("exit.type", other.to_string())),
    };
    let compare = match condition.trim() {
        "over" => Compare::Over,
        "under" => Compare::Under,
        other => {
            return Err(ImportError::UnknownValue(
                "exit.condition",
                other.to_string(),
            ));
        }
    };
    Ok(ExitCondition {
        metric,
        compare,
        threshold,
    })
}

/// Clamp a legacy volume value into Crema's `0..=1023` ml field.
fn clamp_volume(volume: f32) -> u16 {
    // Clamped to `0.0..=1023.0` before the cast, so the rounded value always
    // fits a u16 — the truncation lint is allowed for this provably-safe cast.
    #[allow(clippy::cast_possible_truncation)]
    {
        volume.clamp(0.0, 1023.0).round() as u16
    }
}

/// Whether a Tcl boolean-ish value is truthy. The legacy app stores `0`/`1`.
fn is_tcl_true(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "yes" | "on")
}

/// Normalise an old `settings_profile_type` to the current naming, mirroring
/// the legacy `fix_profile_type`.
fn fix_profile_type(profile_type: &str) -> &str {
    match profile_type.trim() {
        "settings_2" | "settings_profile_pressure" => "settings_2a",
        "settings_profile_flow" => "settings_2b",
        "settings_profile_advanced" | "settings_2c2" => "settings_2c",
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Lenient numeric scalar
// ---------------------------------------------------------------------------

/// A numeric value that legacy v2 JSON may encode as either a JSON number or a
/// JSON string. Defaults to zero when absent.
#[derive(Default)]
struct Scalar(f32);

impl Scalar {
    /// The value as `f32`.
    fn as_f32(&self) -> f32 {
        self.0
    }

    /// The value rounded to a non-negative `u16` (for count-like fields).
    fn as_u16(&self) -> u16 {
        // Clamped to `0.0..=u16::MAX` before the cast, so the rounded value
        // always fits a u16 — the truncation lint is allowed for this
        // provably-safe cast.
        #[allow(clippy::cast_possible_truncation)]
        {
            self.0.clamp(0.0, f32::from(u16::MAX)).round() as u16
        }
    }
}

impl<'de> serde::Deserialize<'de> for Scalar {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        /// A JSON value that is either a number or a string.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Num(f64),
            Str(String),
        }

        let n = match Raw::deserialize(deserializer)? {
            // The profile model is `f32` throughout; narrowing a JSON `f64`
            // to it at the deserialization boundary is intentional.
            #[allow(clippy::cast_possible_truncation)]
            Raw::Num(n) => n as f32,
            Raw::Str(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    0.0
                } else {
                    trimmed
                        .parse::<f32>()
                        .map_err(|_| D::Error::custom(format!("not a number: {s:?}")))?
                }
            }
        };
        // "inf", or past what an `f32` holds: no machine value, and it would
        // be stored and exported as `null`.
        if n.is_finite() {
            Ok(Scalar(n))
        } else {
            Err(D::Error::custom("number out of range"))
        }
    }
}

// ---------------------------------------------------------------------------
// Minimal Tcl dictionary / list parser
//
// A legacy `.tcl` profile is a flat Tcl dictionary: a flat sequence of
// whitespace-separated words, where a `{...}`-braced run is one word with the
// braces stripped. The `advanced_shot` value is itself a Tcl list of braced
// step dictionaries. This parser handles exactly that subset — enough for the
// profile files, no `$`/`[]` substitution (profiles contain none).
// ---------------------------------------------------------------------------

/// A parsed Tcl dictionary: an ordered list of `(key, value)` word pairs.
/// `pub(crate)` so the sibling `history_import` module can reuse it for
/// legacy `.shot` files (same minimal-Tcl grammar).
pub(crate) struct TclDict {
    pairs: Vec<(String, String)>,
}

impl TclDict {
    /// Parse a Tcl dictionary from its textual form.
    pub(crate) fn parse(text: &str) -> Result<Self, ImportError> {
        Self::from_words(tcl_words(text, &[])?)
    }

    /// Parse a top-level `.tcl` **profile** file. The same as [`parse`](Self::parse),
    /// except that an unbraced, unquoted value of a prose key ([`PROSE_KEYS`]:
    /// title, author, notes) runs to the end of its line.
    ///
    /// Visualizer's `.tcl` export braces a multi-word value only when it
    /// matches `/\w\s\w/`, so a title like `D-Flow / Q` is written bare and a
    /// plain word split misreads it (`D-Flow` plus a stray `/` → `Q` pair, or
    /// an odd word count). de1app itself braces every multi-word value. Port of
    /// Decenza e56d371a (`De1AppTcl::isFreeTextKey`): only the prose keys
    /// read the whole line; every other bare value stays one word.
    pub(crate) fn parse_profile(text: &str) -> Result<Self, ImportError> {
        Self::from_words(tcl_words(text, PROSE_KEYS)?)
    }

    fn from_words(words: Vec<String>) -> Result<Self, ImportError> {
        if !words.len().is_multiple_of(2) {
            return Err(ImportError::Tcl(
                "dictionary has an odd number of words".to_string(),
            ));
        }
        let mut pairs = Vec::with_capacity(words.len() / 2);
        let mut iter = words.into_iter();
        while let (Some(key), Some(value)) = (iter.next(), iter.next()) {
            pairs.push((key, value));
        }
        Ok(TclDict { pairs })
    }

    /// Parse a Tcl list whose every element is itself a dictionary.
    pub(crate) fn parse_list_of_dicts(text: &str) -> Result<Vec<TclDict>, ImportError> {
        tcl_words(text, &[])?
            .iter()
            .map(|w| TclDict::parse(w))
            .collect()
    }

    /// The value for `key`, or `None` if absent. The last write wins, matching
    /// Tcl's `dict` semantics.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The value for `key` parsed as `f32`, or `None` if absent or unparsable.
    pub(crate) fn get_f32(&self, key: &str) -> Option<f32> {
        self.get(key).and_then(|v| {
            let t = v.trim();
            if t.is_empty() {
                None
            } else {
                t.parse::<f32>().ok()
            }
        })
    }
}

/// The free-text keys of a `.tcl` profile whose bare value runs to the end of
/// the line — see [`TclDict::parse_profile`]. Enum-like keys
/// (`beverage_type`, …) are deliberately absent: for those, one word is the
/// right recovery.
const PROSE_KEYS: &[&str] = &["profile_title", "author", "profile_notes"];

/// Split Tcl text into words: whitespace-separated, with `{...}` runs treated
/// as a single word with the outermost braces removed. Nested braces are
/// tracked so a step dictionary stays intact.
///
/// When the word just read sits in key position (an even word index) and is
/// one of `prose_keys`, and its value starts on the same line and is neither
/// braced nor quoted, the value is the rest of that line (trimmed).
fn tcl_words(text: &str, prose_keys: &[&str]) -> Result<Vec<String>, ImportError> {
    let mut words: Vec<String> = Vec::new();
    let mut chars = text.chars().peekable();

    loop {
        // A prose key's bare value: the rest of the line.
        if words.len() % 2 == 1
            && words
                .last()
                .is_some_and(|k| prose_keys.contains(&k.as_str()))
        {
            while chars.peek().is_some_and(|c| *c == ' ' || *c == '\t') {
                chars.next();
            }
            // Braced / quoted values, and a value that starts on a later line,
            // take the normal word path below.
            if !matches!(chars.peek(), None | Some('{' | '"' | '\n' | '\r')) {
                let mut line = String::new();
                while let Some(&c) = chars.peek() {
                    if c == '\n' {
                        break;
                    }
                    line.push(c);
                    chars.next();
                }
                words.push(line.trim_end().to_string());
                continue;
            }
        }

        // Skip inter-word whitespace.
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let Some(&first) = chars.peek() else {
            break;
        };

        if first == '{' {
            // A braced word: consume until the matching close brace.
            chars.next();
            let mut depth = 1usize;
            let mut word = String::new();
            for c in chars.by_ref() {
                match c {
                    '{' => {
                        depth += 1;
                        word.push(c);
                    }
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        word.push(c);
                    }
                    _ => word.push(c),
                }
            }
            if depth != 0 {
                return Err(ImportError::Tcl("unbalanced braces".to_string()));
            }
            words.push(word);
        } else if first == '"' {
            // A quoted word: consume until the closing quote.
            chars.next();
            let mut word = String::new();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '"' {
                    closed = true;
                    break;
                }
                word.push(c);
            }
            if !closed {
                return Err(ImportError::Tcl("unbalanced quote".to_string()));
            }
            words.push(word);
        } else {
            // A bare word: consume until whitespace.
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
            words.push(word);
        }
    }

    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Report 08 M1: de1app's `beverage_type` maps the way reaprime does;
    /// empty and unknown values stay Espresso.
    #[test]
    fn alias_map_follows_de1app() {
        use crate::profile::BeverageType as B;
        for (raw, want) in [
            ("cleaning", B::Cleaning),
            ("descale", B::Cleaning),
            ("calibrate", B::Calibrate),
            ("manual", B::Manual),
            ("pourover", B::Pourover),
            ("filter", B::Pourover),
            ("tea", B::Pourover),
            ("tea_portafilter", B::Pourover),
            (" Cleaning ", B::Cleaning),
            ("espresso", B::Espresso),
            ("", B::Espresso),
            ("kombucha", B::Espresso),
        ] {
            assert_eq!(BeverageType::from_alias(raw), want, "{raw:?}");
        }
    }

    // -- v2 JSON ----------------------------------------------------------

    /// A small hand-written v2 JSON advanced profile exercising pump, exit and
    /// limiter mapping.
    const V2_ADVANCED: &str = r#"{
        "title": "Test Advanced",
        "author": "tester",
        "notes": "a note",
        "beverage_type": "espresso",
        "type": "advanced",
        "version": 2,
        "target_weight": "36",
        "target_volume": "0",
        "target_volume_count_start": 1,
        "steps": [
            {
                "name": "preinfusion",
                "temperature": "92.0",
                "sensor": "coffee",
                "pump": "flow",
                "transition": "fast",
                "pressure": "1.0",
                "flow": "4.0",
                "seconds": "10.0",
                "volume": "100",
                "exit": { "type": "pressure", "condition": "over", "value": "4.0" }
            },
            {
                "name": "pour",
                "temperature": 88.5,
                "sensor": "coffee",
                "pump": "pressure",
                "transition": "smooth",
                "pressure": 9.0,
                "flow": 6.0,
                "seconds": 30,
                "volume": 0,
                "limiter": { "value": "3.5", "range": "0.6" }
            }
        ]
    }"#;

    /// `V2_ADVANCED` with its "pour" step repeated so it has `count` steps.
    fn v2_with_steps(count: usize) -> String {
        let mut v: serde_json::Value = serde_json::from_str(V2_ADVANCED).unwrap();
        let pour = v["steps"][1].clone();
        let steps = v["steps"].as_array_mut().unwrap();
        steps.truncate(1);
        while steps.len() < count {
            steps.push(pour.clone());
        }
        v.to_string()
    }

    #[test]
    fn v2_json_accepts_20_steps_and_rejects_21() {
        // The DE1 runs at most 20 frames (de1app, pyDE1); a longer import is
        // rejected, never truncated (cohort review 02 P1-1).
        assert_eq!(import_v2_json(&v2_with_steps(20)).unwrap().steps.len(), 20);
        assert!(matches!(
            import_v2_json(&v2_with_steps(21)),
            Err(ImportError::TooManySteps { count: 21 })
        ));
    }

    #[test]
    fn an_embedded_profile_of_up_to_32_steps_stays_readable() {
        // Cohort review 2026-10-28 #6 #6: a pulled shot whose recipe has
        // 21–32 steps (legal before the 20-step cap) lost it silently.
        assert_eq!(
            import_v2_json_embedded(&v2_with_steps(24))
                .unwrap()
                .steps
                .len(),
            24
        );
        assert_eq!(
            import_v2_json_embedded(&v2_with_steps(32))
                .unwrap()
                .steps
                .len(),
            32
        );
        assert!(matches!(
            import_v2_json_embedded(&v2_with_steps(33)),
            Err(ImportError::TooManySteps { count: 33 })
        ));
        // A library import keeps the DE1's bound.
        assert!(matches!(
            import_v2_json(&v2_with_steps(24)),
            Err(ImportError::TooManySteps { count: 24 })
        ));
    }

    #[test]
    fn v2_json_maps_title_and_notes() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.title, "Test Advanced");
        assert_eq!(p.notes, "a note");
    }

    #[test]
    fn v2_json_maps_steps_step_for_step() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.steps.len(), 2);
        assert_eq!(p.steps[0].name, "preinfusion");
        assert_eq!(p.steps[1].name, "pour");
    }

    #[test]
    fn v2_json_picks_the_target_for_the_pump_priority() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        // Flow step: target is the flow value.
        assert_eq!(p.steps[0].pump, Pump::Flow);
        assert_eq!(p.steps[0].target, 4.0);
        // Pressure step: target is the pressure value.
        assert_eq!(p.steps[1].pump, Pump::Pressure);
        assert_eq!(p.steps[1].target, 9.0);
    }

    #[test]
    fn v2_json_maps_the_exit_condition() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        let exit = p.steps[0].exit.unwrap();
        assert_eq!(exit.metric, ExitMetric::Pressure);
        assert_eq!(exit.compare, Compare::Over);
        assert_eq!(exit.threshold, 4.0);
        // The second step has no exit object.
        assert!(p.steps[1].exit.is_none());
    }

    #[test]
    fn v2_json_maps_the_limiter() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert!(p.steps[0].limiter.is_none());
        let limiter = p.steps[1].limiter.unwrap();
        assert_eq!(limiter.value, 3.5);
        assert_eq!(limiter.range, 0.6);
    }

    #[test]
    fn v2_json_maps_transition_and_sensor_and_temperature() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.steps[0].transition, Transition::Fast);
        assert_eq!(p.steps[1].transition, Transition::Smooth);
        assert_eq!(p.steps[0].temp_sensor, TempSensor::Coffee);
        assert_eq!(p.steps[1].temperature_c, 88.5);
    }

    #[test]
    fn v2_json_maps_per_step_volume_limit() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.steps[0].volume_limit_ml, 100);
        assert_eq!(p.steps[1].volume_limit_ml, 0);
    }

    #[test]
    fn v2_json_carries_the_preinfusion_count() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.preinfuse_step_count, 1);
    }

    #[test]
    fn v2_json_a_zero_limiter_is_dropped() {
        let json = r#"{
            "title": "z", "notes": "", "steps": [
                { "name": "s", "temperature": 90, "pump": "pressure",
                  "pressure": 9, "seconds": 10,
                  "limiter": { "value": "0", "range": "0.6" } }
            ]
        }"#;
        assert!(import_v2_json(json).unwrap().steps[0].limiter.is_none());
    }

    #[test]
    fn v2_json_rejects_an_empty_step_list() {
        let json = r#"{ "title": "x", "notes": "", "steps": [] }"#;
        assert_eq!(import_v2_json(json), Err(ImportError::NoSteps));
    }

    #[test]
    fn legacy_tcl_rejects_a_profileless_visualizer_export() {
        // Visualizer emits this when a shot was uploaded without its profile:
        // every field blank, only the notes marker set. It must not import as a
        // fabricated 1-step profile — reject it like the empty v2-JSON case.
        let tcl = "advanced_shot {}\nauthor {}\nbeverage_type {}\nespresso_pressure {}\n\
                   espresso_temperature {}\nflow_profile_preinfusion {}\nespresso_hold_time {}\n\
                   espresso_decline_time {}\nprofile_notes {\n\nDownloaded from Visualizer}\n\
                   profile_title {}\nsettings_profile_type {}";
        assert_eq!(import_legacy_tcl(tcl), Err(ImportError::NoSteps));
    }

    #[test]
    fn v2_json_rejects_malformed_json() {
        assert!(matches!(
            import_v2_json("{ not json"),
            Err(ImportError::Json(_))
        ));
    }

    #[test]
    fn v2_json_rejects_an_unknown_pump() {
        let json = r#"{
            "title": "x", "notes": "", "steps": [
                { "name": "s", "temperature": 90, "pump": "wishful",
                  "pressure": 9, "seconds": 10 }
            ]
        }"#;
        assert_eq!(
            import_v2_json(json),
            Err(ImportError::UnknownValue("pump", "wishful".to_string()))
        );
    }

    #[test]
    fn v2_json_carries_the_target_weight() {
        // `V2_ADVANCED` declares `"target_weight": "36"`.
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.target_weight, 36.0);
    }

    #[test]
    fn v2_json_carries_the_grinder_dose_weight() {
        let json = r#"{
            "title": "Dosed", "notes": "", "grinder_dose_weight": "18.5",
            "steps": [
                { "name": "pour", "temperature": 92, "sensor": "coffee",
                  "pump": "pressure", "transition": "fast",
                  "pressure": 9, "seconds": 25, "volume": 0 }
            ]
        }"#;
        let p = import_v2_json(json).unwrap();
        assert_eq!(p.dose, 18.5);
    }

    #[test]
    fn v2_json_defaults_dose_to_zero_when_absent() {
        let p = import_v2_json(V2_ADVANCED).unwrap();
        assert_eq!(p.dose, 0.0);
    }

    #[test]
    fn a_number_no_f32_holds_is_refused() {
        for n in ["1e60", "\"inf\"", "\"nan\""] {
            let json = format!(
                r#"{{"title": "T", "steps": [{{"name": "p", "temperature": {n}, "sensor": "coffee",
                "pump": "pressure", "transition": "fast", "pressure": 9, "seconds": 25, "volume": 0}}]}}"#
            );
            assert!(import_v2_json(&json).is_err(), "{n}");
        }
    }

    #[test]
    fn export_v2_json_round_trips_a_non_zero_dose() {
        let json = r#"{
            "title": "Dosed", "notes": "", "grinder_dose_weight": 20,
            "steps": [
                { "name": "pour", "temperature": 92, "sensor": "coffee",
                  "pump": "pressure", "transition": "fast",
                  "pressure": 9, "seconds": 25, "volume": 0 }
            ]
        }"#;
        let original = import_v2_json(json).unwrap();
        assert_eq!(original.dose, 20.0);
        let reimported = import_v2_json(&export_v2_json(&original).unwrap()).unwrap();
        assert_eq!(reimported, original);
        assert_eq!(reimported.dose, 20.0);
    }

    // -- v2 JSON export / round-trip --------------------------------------

    #[test]
    fn export_v2_json_round_trips_an_advanced_profile() {
        // import -> export -> import must reconstruct an equal `Profile`,
        // exercising exit, limiter, per-step volume and a non-zero
        // target_weight in one go.
        let original = import_v2_json(V2_ADVANCED).unwrap();
        let exported = export_v2_json(&original).unwrap();
        let reimported = import_v2_json(&exported).unwrap();
        assert_eq!(reimported, original);
    }

    #[test]
    fn export_v2_json_round_trips_the_mix_sensor() {
        // A step on the Mix temperature sensor must survive the round trip
        // (it is emitted as `"sensor": "water"`).
        let json = r#"{
            "title": "Mix", "notes": "", "target_weight": 40,
            "steps": [
                { "name": "mix step", "temperature": 90, "sensor": "water",
                  "pump": "pressure", "transition": "smooth",
                  "pressure": 6, "seconds": 25, "volume": 250,
                  "exit": { "type": "flow", "condition": "under", "value": 1.5 } }
            ]
        }"#;
        let original = import_v2_json(json).unwrap();
        assert_eq!(original.steps[0].temp_sensor, TempSensor::Water);
        assert_eq!(original.steps[0].volume_limit_ml, 250);
        let reimported = import_v2_json(&export_v2_json(&original).unwrap()).unwrap();
        assert_eq!(reimported, original);
        assert_eq!(reimported.steps[0].temp_sensor, TempSensor::Water);
    }

    #[test]
    fn export_v2_json_round_trips_notes_with_embedded_newlines() {
        // Reaprime's profile_test fixture catches that line-ending
        // normalisation (LF↔CRLF, trim) on notes breaks profile-equality
        // checks, which in turn triggers redundant DE1 re-uploads in
        // the shell. Verify Crema preserves notes byte-for-byte across
        // import → export → import.
        let notes_with_newlines = "First line.\nSecond line.\n\nBlank between.\n";
        let original = Profile {
            yield_mode: crate::yield_target::YieldMode::Grams,
            target_ratio: 0.0,
            id: String::new(),
            title: "Newline test".into(),
            notes: notes_with_newlines.into(),
            steps: vec![ProfileStep {
                name: "single".into(),
                pump: Pump::Pressure,
                target: 9.0,
                temperature_c: 92.0,
                temp_sensor: TempSensor::Coffee,
                transition: Transition::Fast,
                duration_seconds: 20.0,
                exit: None,
                volume_limit_ml: 0,
                limiter: None,
                weight: None,
            }],
            preinfuse_step_count: 0,
            minimum_pressure: 0.0,
            maximum_flow: 0.0,
            max_total_volume_ml: 0,
            target_weight: 0.0,
            dose: 0.0,
            author: "".into(),
            beverage_type: BeverageType::Espresso,
            tank_temperature: 0.0,
            version: "2".into(),
        };
        let exported = export_v2_json(&original).unwrap();
        let reimported = import_v2_json(&exported).unwrap();
        assert_eq!(reimported.notes, notes_with_newlines);
        assert_eq!(reimported, original);
    }

    #[test]
    fn export_v2_json_emits_the_new_v2_top_level_fields() {
        // The four new top-level fields (author, beverage_type,
        // tank_temperature, version) must reach the JSON; absence on the
        // wire would break community-app interop.
        let original = Profile {
            yield_mode: crate::yield_target::YieldMode::Grams,
            target_ratio: 0.0,
            id: String::new(),
            title: "v2 fields".into(),
            notes: "".into(),
            steps: vec![ProfileStep {
                name: "single".into(),
                pump: Pump::Flow,
                target: 4.0,
                temperature_c: 90.0,
                temp_sensor: TempSensor::Water,
                transition: Transition::Smooth,
                duration_seconds: 10.0,
                exit: None,
                volume_limit_ml: 0,
                limiter: None,
                weight: Some(20.0),
            }],
            preinfuse_step_count: 0,
            minimum_pressure: 0.0,
            maximum_flow: 0.0,
            max_total_volume_ml: 0,
            target_weight: 0.0,
            dose: 0.0,
            author: "Sam".into(),
            beverage_type: BeverageType::Pourover,
            tank_temperature: 60.0,
            version: "2".into(),
        };
        let exported = export_v2_json(&original).unwrap();
        // Each new key must appear in the emitted JSON.
        assert!(exported.contains("\"author\": \"Sam\""));
        assert!(exported.contains("\"beverage_type\": \"pourover\""));
        assert!(exported.contains("\"tank_temperature\": 60"));
        assert!(exported.contains("\"version\": \"2\""));
        // Per-step weight emits explicitly (with a positive value here).
        assert!(exported.contains("\"weight\": 20"));
        // Re-importing reconstructs all fields including the new ones.
        let reimported = import_v2_json(&exported).unwrap();
        assert_eq!(reimported, original);
    }

    #[test]
    fn import_v2_json_accepts_integer_version_field() {
        // The de-facto community corpus is split between `"version":
        // "2"` (reaprime, modern de1app) and `"version": 2` (older TCL
        // JSON dumper). Both must deserialize.
        let json_with_int = r#"{
            "title": "x", "notes": "", "version": 2,
            "steps": [{"name":"a","temperature":92,"sensor":"coffee",
                       "pump":"pressure","transition":"fast","pressure":9,
                       "seconds":10}]
        }"#;
        let p = import_v2_json(json_with_int).unwrap();
        assert_eq!(p.version, "2");
    }

    #[test]
    fn import_v2_json_falls_back_to_espresso_for_unknown_beverage_type() {
        // Reaprime is lenient on beverage_type — unknown values default
        // to Espresso instead of throwing. Crema matches because the
        // field is metadata, not execution.
        let json = r#"{
            "title": "x", "notes": "", "beverage_type": "rocket_fuel",
            "steps": [{"name":"a","temperature":92,"sensor":"coffee",
                       "pump":"pressure","transition":"fast","pressure":9,
                       "seconds":10}]
        }"#;
        let p = import_v2_json(json).unwrap();
        assert_eq!(p.beverage_type, BeverageType::Espresso);
    }

    // -- drink type: one alias map, title keywords (#660) -----------------

    /// A one-step v2 JSON titled `title`, with `beverage_type` as the raw
    /// JSON value given (`None` leaves the key out).
    fn typed_json(beverage_type: Option<&str>, title: &str) -> String {
        let kind = beverage_type.map_or(String::new(), |v| format!(r#""beverage_type": {v},"#));
        format!(
            r#"{{ "title": {}, {kind} "steps": [{{"name":"a","temperature":92,
               "sensor":"coffee","pump":"pressure","transition":"fast",
               "pressure":9,"seconds":10}}] }}"#,
            serde_json::to_string(title).unwrap()
        )
    }

    fn json_type(beverage_type: Option<&str>, title: &str) -> BeverageType {
        import_v2_json(&typed_json(beverage_type, title))
            .unwrap()
            .beverage_type
    }

    /// A one-step `.tcl` with `beverage_type` set to `raw`.
    fn tcl_type(raw: &str) -> BeverageType {
        let tcl = format!(
            "advanced_shot {{{{name a temperature 92.0 sensor coffee pump pressure \
             transition fast pressure 9.0 flow 0 seconds 10.0 volume 0 exit_if 0}}}}\n\
             beverage_type {{{raw}}}\nprofile_title Plain\nsettings_profile_type settings_2c\n"
        );
        import_legacy_tcl(&tcl).unwrap().beverage_type
    }

    #[test]
    fn json_import_maps_filter_and_tea_to_pourover() {
        for raw in ["filter", "tea", "tea_portafilter", " Tea "] {
            let given = serde_json::to_string(raw).unwrap();
            assert_eq!(
                json_type(Some(&given), "Plain"),
                BeverageType::Pourover,
                "{raw}"
            );
        }
    }

    #[test]
    fn json_import_maps_descale_to_cleaning() {
        assert_eq!(
            json_type(Some(r#""descale""#), "Plain"),
            BeverageType::Cleaning
        );
    }

    #[test]
    fn json_without_type_infers_cleaning_from_title() {
        for title in [
            "Forward flush",
            "Descale",
            "Cleaning: backflush",
            "Tea cleaning",
        ] {
            assert_eq!(json_type(None, title), BeverageType::Cleaning, "{title}");
        }
    }

    #[test]
    fn json_without_type_infers_calibrate_from_title() {
        for title in ["Flow calibration", "Calibrate pressure"] {
            assert_eq!(json_type(None, title), BeverageType::Calibrate, "{title}");
        }
    }

    #[test]
    fn json_without_type_infers_pourover_from_title() {
        for title in [
            "V60 tea",
            "Pour over 1:16",
            "Pourover",
            "Pour-over",
            "Filter 3",
        ] {
            assert_eq!(json_type(None, title), BeverageType::Pourover, "{title}");
        }
    }

    #[test]
    fn json_title_inference_matches_whole_words() {
        for title in [
            "Steam ready",
            "Instead",
            "Team blend",
            "Filtered",
            "Overpour",
            "Default",
        ] {
            assert_eq!(json_type(None, title), BeverageType::Espresso, "{title}");
        }
    }

    #[test]
    fn json_given_type_beats_title() {
        assert_eq!(
            json_type(Some(r#""espresso""#), "Filter"),
            BeverageType::Espresso
        );
        assert_eq!(
            json_type(Some(r#""manual""#), "Descale"),
            BeverageType::Manual
        );
        // An unknown, non-empty type is still a given type.
        assert_eq!(
            json_type(Some(r#""rocket_fuel""#), "Tea"),
            BeverageType::Espresso
        );
    }

    #[test]
    fn json_blank_type_infers_from_title() {
        for given in [r#""""#, r#""   ""#, "null"] {
            assert_eq!(
                json_type(Some(given), "Tea"),
                BeverageType::Pourover,
                "{given}"
            );
        }
        assert_eq!(json_type(None, "Tea"), BeverageType::Pourover);
    }

    #[test]
    fn tcl_without_type_stays_espresso_whatever_the_title() {
        let tcl = "advanced_shot {{name a temperature 92.0 sensor coffee pump pressure \
                   transition fast pressure 9.0 flow 0 seconds 10.0 volume 0 exit_if 0}}\n\
                   profile_title {Forward flush}\nsettings_profile_type settings_2c\n";
        assert_eq!(
            import_legacy_tcl(tcl).unwrap().beverage_type,
            BeverageType::Espresso
        );
    }

    #[test]
    fn tcl_and_json_agree_on_every_alias() {
        use crate::profile::BeverageType as B;
        for (raw, want) in [
            ("cleaning", B::Cleaning),
            ("descale", B::Cleaning),
            ("calibrate", B::Calibrate),
            ("manual", B::Manual),
            ("pourover", B::Pourover),
            ("filter", B::Pourover),
            ("tea", B::Pourover),
            ("tea_portafilter", B::Pourover),
            ("espresso", B::Espresso),
            ("Descale", B::Cleaning),
            ("kombucha", B::Espresso),
        ] {
            let given = serde_json::to_string(raw).unwrap();
            assert_eq!(tcl_type(raw), want, "tcl {raw}");
            assert_eq!(json_type(Some(&given), "Plain"), want, "json {raw}");
        }
    }

    #[test]
    fn the_bridge_reads_camel_case_and_writes_the_wire_spelling() {
        let out = import_beverage_type_json(r#"{"beverageType":null,"title":"V60"}"#).unwrap();
        assert_eq!(out, r#""pourover""#);
        let out = import_beverage_type_json(r#"{"title":"Plain"}"#).unwrap();
        assert_eq!(out, r#""espresso""#);
        assert!(import_beverage_type_json("7").is_err());
    }

    #[test]
    fn export_v2_json_preserves_a_non_zero_target_weight() {
        // A profile whose only distinguishing feature is its target weight
        // must keep it across the round trip.
        let original = import_v2_json(V2_ADVANCED).unwrap();
        assert!(original.target_weight > 0.0);
        let reimported = import_v2_json(&export_v2_json(&original).unwrap()).unwrap();
        assert_eq!(reimported.target_weight, original.target_weight);
    }

    #[test]
    fn export_v2_json_round_trips_a_builtin_profile() {
        // A representative built-in profile (which uses exits, limiters and
        // volume limits) round-trips through the exporter unchanged.
        //
        // The v2 community JSON contract has no `id` field (the shared
        // wire format is defined by reaprime/de1app); a built-in's id
        // is therefore dropped on export and reconstituted as "" by
        // import. Compare the profile minus its id.
        let builtin = crate::builtin_profiles()
            .iter()
            .find(|p| p.title == "Best practice")
            .or_else(|| crate::builtin_profiles().first())
            .expect("at least one built-in profile");
        let mut expected = builtin.clone();
        expected.id = String::new();
        let reimported = import_v2_json(&export_v2_json(builtin).unwrap()).unwrap();
        assert_eq!(reimported, expected);
    }

    #[test]
    fn export_v2_json_round_trips_every_builtin_profile() {
        // The whole vendored corpus survives import_v2_json(export_v2_json(p)).
        // As above, the v2 JSON contract has no `id` field, so compare
        // each profile minus its id.
        for builtin in crate::builtin_profiles() {
            let reimported = import_v2_json(&export_v2_json(builtin).unwrap())
                .unwrap_or_else(|e| panic!("re-import of {:?} failed: {e}", builtin.title));
            let mut expected = builtin.clone();
            expected.id = String::new();
            assert_eq!(
                reimported, expected,
                "round trip changed profile {:?}",
                builtin.title,
            );
        }
    }

    #[test]
    fn v2_json_assembles_into_protocol_packets() {
        // A fully imported profile must be a valid Crema profile.
        let assembled = import_v2_json(V2_ADVANCED).unwrap().assemble().unwrap();
        assert_eq!(assembled.header.frame_count, 2);
        assert_eq!(assembled.extension_frames.len(), 1);
    }

    // -- Tcl word parser --------------------------------------------------

    #[test]
    fn tcl_words_splits_bare_words() {
        assert_eq!(tcl_words("a b c", &[]).unwrap(), ["a", "b", "c"]);
    }

    #[test]
    fn tcl_words_keeps_a_braced_run_as_one_word() {
        assert_eq!(
            tcl_words("name {rise and hold} pump pressure", &[]).unwrap(),
            ["name", "rise and hold", "pump", "pressure"]
        );
    }

    #[test]
    fn tcl_words_handles_nested_braces() {
        let words = tcl_words("list {{a 1} {b 2}}", &[]).unwrap();
        assert_eq!(words, ["list", "{a 1} {b 2}"]);
    }

    #[test]
    fn tcl_words_handles_quoted_runs() {
        assert_eq!(
            tcl_words(r#"popup "" name x"#, &[]).unwrap(),
            ["popup", "", "name", "x"]
        );
    }

    #[test]
    fn tcl_words_rejects_unbalanced_braces() {
        assert!(matches!(tcl_words("a {b c", &[]), Err(ImportError::Tcl(_))));
    }

    #[test]
    fn tcl_dict_get_returns_the_last_write() {
        let d = TclDict::parse("k 1 k 2").unwrap();
        assert_eq!(d.get("k"), Some("2"));
    }

    // -- Tcl advanced profile import --------------------------------------

    #[test]
    fn tcl_advanced_profile_imports_its_steps() {
        // A trimmed two-step advanced (settings_2c) Tcl profile.
        let tcl = r#"
advanced_shot {{exit_if 1 flow 8.0 volume 100 transition fast exit_flow_under 0 temperature 93.0 weight 0.0 name Fill pressure 3.0 pump flow sensor coffee exit_type pressure_over exit_pressure_over 3.0 max_flow_or_pressure 0 seconds 12.0 exit_pressure_under 0} {exit_if 0 flow 3.5 volume 0 transition smooth temperature 88.0 weight 0.0 name Extraction pressure 3.0 sensor coffee pump flow max_flow_or_pressure 9.5 max_flow_or_pressure_range 0.6 seconds 60.0}}
settings_profile_type settings_2c
profile_title {Trimmed Advanced}
profile_notes {a note}
final_desired_shot_volume_advanced_count_start 1
final_desired_shot_weight_advanced 36
final_desired_shot_volume_advanced 0
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        assert_eq!(p.title, "Trimmed Advanced");
        assert_eq!(p.notes, "a note");
        assert_eq!(p.steps.len(), 2);
        assert_eq!(p.steps[0].name, "Fill");
        assert_eq!(p.steps[0].pump, Pump::Flow);
        assert_eq!(p.steps[0].target, 8.0);
        assert_eq!(p.preinfuse_step_count, 1);
    }

    #[test]
    fn tcl_advanced_profile_maps_exit_and_limiter() {
        let tcl = r#"
advanced_shot {{exit_if 1 flow 8.0 volume 100 transition fast exit_flow_under 0 temperature 93.0 name Fill pressure 3.0 pump flow sensor coffee exit_type pressure_over exit_pressure_over 3.0 seconds 12.0 exit_pressure_under 0} {exit_if 0 flow 3.5 volume 0 transition smooth temperature 88.0 name Extraction pressure 3.0 sensor coffee pump flow max_flow_or_pressure 9.5 max_flow_or_pressure_range 0.6 seconds 60.0}}
settings_profile_type settings_2c
profile_title x
profile_notes {}
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        let exit = p.steps[0].exit.unwrap();
        assert_eq!(exit.metric, ExitMetric::Pressure);
        assert_eq!(exit.compare, Compare::Over);
        assert_eq!(exit.threshold, 3.0);
        let limiter = p.steps[1].limiter.unwrap();
        assert_eq!(limiter.value, 9.5);
        assert_eq!(limiter.range, 0.6);
    }

    // -- simple pressure -> advanced conversion ---------------------------

    #[test]
    fn simple_pressure_profile_expands_to_steps() {
        // A simple pressure profile with no per-step temperatures: one
        // preinfusion frame, one forced rise, hold and decline.
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_2a
profile_title {Simple Pressure}
profile_notes {}
espresso_temperature_steps_enabled 0
espresso_temperature 92.0
espresso_pressure 9.0
pressure_end 6.0
preinfusion_time 20
preinfusion_flow_rate 4.0
preinfusion_stop_pressure 4.0
espresso_hold_time 10
espresso_decline_time 30
final_desired_shot_weight 36
final_desired_shot_volume 0
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        // preinfusion, forced rise, rise-and-hold, decline.
        assert_eq!(p.steps.len(), 4);
        assert_eq!(p.steps[0].name, "preinfusion");
        assert_eq!(p.steps[0].pump, Pump::Flow);
        assert_eq!(p.steps[0].duration_seconds, 20.0);
        assert_eq!(p.steps[1].name, "forced rise");
        assert_eq!(p.steps[2].name, "rise and hold");
        // 10 s hold minus the 3 s forced-rise prelude.
        assert_eq!(p.steps[2].duration_seconds, 7.0);
        assert_eq!(p.steps[3].name, "decline");
        assert_eq!(p.steps[3].pump, Pump::Pressure);
        assert_eq!(p.steps[3].target, 6.0);
        assert_eq!(p.steps[3].transition, Transition::Smooth);
    }

    #[test]
    fn simple_pressure_profile_adds_a_temp_boost_frame() {
        // With per-step temperatures the preinfusion splits into a 2-second
        // boost frame plus the remainder.
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_2a
profile_title x
profile_notes {}
espresso_temperature_steps_enabled 1
espresso_temperature_0 90.0
espresso_temperature_1 88.0
espresso_temperature_2 88.0
espresso_temperature_3 88.0
espresso_pressure 9.0
pressure_end 6.0
preinfusion_time 20
preinfusion_flow_rate 4.0
preinfusion_stop_pressure 4.0
espresso_hold_time 0
espresso_decline_time 30
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        assert_eq!(p.steps[0].name, "preinfusion temp boost");
        assert_eq!(p.steps[0].duration_seconds, 2.0);
        assert_eq!(p.steps[0].temperature_c, 90.0);
        assert_eq!(p.steps[1].name, "preinfusion");
        assert_eq!(p.steps[1].duration_seconds, 18.0);
    }

    #[test]
    fn simple_pressure_profile_emits_an_empty_frame_when_blank() {
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_2a
profile_title x
profile_notes {}
espresso_temperature_steps_enabled 0
espresso_temperature 92.0
preinfusion_time 0
espresso_hold_time 0
espresso_decline_time 0
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        assert_eq!(p.steps.len(), 1);
        assert_eq!(p.steps[0].name, "empty");
    }

    #[test]
    fn simple_pressure_profile_carries_the_maximum_flow_limiter() {
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_2a
profile_title x
profile_notes {}
espresso_temperature_steps_enabled 0
espresso_temperature 92.0
espresso_pressure 9.0
pressure_end 6.0
preinfusion_time 0
preinfusion_flow_rate 4.0
preinfusion_stop_pressure 4.0
espresso_hold_time 10
espresso_decline_time 0
maximum_flow 2.5
maximum_flow_range_default 1.0
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        // The "rise and hold" frame and, since de1app fdd091f, the forced rise
        // carry the limiter (report 08 S1).
        let hold = p.steps.iter().find(|s| s.name == "rise and hold").unwrap();
        let limiter = hold.limiter.unwrap();
        assert_eq!(limiter.value, 2.5);
        assert_eq!(limiter.range, 1.0);
        let forced = p.steps.iter().find(|s| s.name == "forced rise").unwrap();
        assert_eq!(forced.limiter, Some(limiter));
    }

    // -- simple flow -> advanced conversion -------------------------------

    #[test]
    fn simple_flow_profile_expands_to_steps() {
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_2b
profile_title {Simple Flow}
profile_notes {}
espresso_temperature_steps_enabled 0
espresso_temperature 88.0
preinfusion_time 15
preinfusion_flow_rate 4.0
preinfusion_stop_pressure 4.0
flow_profile_hold 2.0
flow_profile_decline 1.2
espresso_hold_time 8
espresso_decline_time 20
final_desired_shot_weight 36
final_desired_shot_volume 0
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        // preinfusion, hold, decline.
        assert_eq!(p.steps.len(), 3);
        assert_eq!(p.steps[0].name, "preinfusion");
        assert_eq!(p.steps[1].name, "hold");
        assert_eq!(p.steps[1].pump, Pump::Flow);
        assert_eq!(p.steps[1].target, 2.0);
        assert_eq!(p.steps[1].duration_seconds, 8.0);
        assert_eq!(p.steps[2].name, "decline");
        assert_eq!(p.steps[2].pump, Pump::Flow);
        assert_eq!(p.steps[2].target, 1.2);
        assert_eq!(p.steps[2].duration_seconds, 20.0);
        assert_eq!(p.steps[2].transition, Transition::Smooth);
    }

    #[test]
    fn simple_flow_profile_carries_the_maximum_pressure_limiter() {
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_2b
profile_title x
profile_notes {}
espresso_temperature_steps_enabled 0
espresso_temperature 88.0
preinfusion_time 0
flow_profile_hold 2.0
flow_profile_decline 1.2
espresso_hold_time 8
espresso_decline_time 20
maximum_pressure 8.6
maximum_pressure_range_default 0.9
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        let hold_limiter = p.steps[0].limiter.unwrap();
        assert_eq!(hold_limiter.value, 8.6);
        assert_eq!(hold_limiter.range, 0.9);
        assert!(p.steps[1].limiter.is_some());
    }

    #[test]
    fn old_profile_type_names_are_normalised() {
        // `settings_profile_flow` is the old alias for `settings_2b`.
        let tcl = r#"
advanced_shot {}
settings_profile_type settings_profile_flow
profile_title x
profile_notes {}
espresso_temperature_steps_enabled 0
espresso_temperature 88.0
preinfusion_time 0
flow_profile_hold 2.0
flow_profile_decline 1.2
espresso_hold_time 8
espresso_decline_time 20
"#;
        let p = import_legacy_tcl(tcl).unwrap();
        assert_eq!(p.steps[0].name, "hold");
    }

    // -- real-file fixtures ----------------------------------------------

    /// `best_practice.tcl`, copied verbatim from the legacy `profiles/`
    /// directory: a seven-step advanced (`settings_2c`) profile.
    const FIXTURE_BEST_PRACTICE: &str = include_str!("../tests/fixtures/best_practice.tcl");

    /// `default.tcl`, copied verbatim from the legacy `profiles/` directory:
    /// the stock simple pressure (`settings_2a`) profile.
    const FIXTURE_DEFAULT: &str = include_str!("../tests/fixtures/default.tcl");

    #[test]
    fn real_advanced_fixture_imports_all_seven_steps() {
        let p = import_legacy_tcl(FIXTURE_BEST_PRACTICE).unwrap();
        assert_eq!(p.title, "Adaptive v2");
        assert_eq!(p.steps.len(), 7);
        // Step order and names as written in the file.
        let names: Vec<&str> = p.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Prefill",
                "Fill",
                "Compressing",
                "Dripping",
                "Pressurize",
                "Extraction start",
                "Extraction",
            ]
        );
        // The "Pressurize" step is a smooth pressure step with a 3.5 limiter.
        let pressurize = &p.steps[4];
        assert_eq!(pressurize.pump, Pump::Pressure);
        assert_eq!(pressurize.target, 11.0);
        assert_eq!(pressurize.transition, Transition::Smooth);
        assert_eq!(pressurize.limiter.unwrap().value, 3.5);
        // It exits when pressure rises over 8.8 bar.
        let exit = pressurize.exit.unwrap();
        assert_eq!(exit.metric, ExitMetric::Pressure);
        assert_eq!(exit.compare, Compare::Over);
        assert_eq!(exit.threshold, 8.8);
        // The whole profile assembles into valid protocol packets.
        assert_eq!(p.assemble().unwrap().header.frame_count, 7);
        assert_eq!(p.preinfuse_step_count, 3);
    }

    #[test]
    fn real_simple_pressure_fixture_converts() {
        // `default.tcl` is a settings_2a profile with per-step temperatures,
        // 20 s preinfusion, 4 s hold, 35 s decline.
        let p = import_legacy_tcl(FIXTURE_DEFAULT).unwrap();
        assert_eq!(p.title, "Default");
        // With hold_time 4 (> 3) the hold gets its own 3 s forced rise, which
        // drops the remaining hold to 1 s; that 1 s is then < 3, so the
        // decline also gets a forced rise — matching the legacy procedure.
        let names: Vec<&str> = p.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "preinfusion temp boost",
                "preinfusion",
                "forced rise",
                "rise and hold",
                "forced rise",
                "decline",
            ]
        );
        // The boost frame is 2 s at espresso_temperature_0 (90.0).
        assert_eq!(p.steps[0].duration_seconds, 2.0);
        assert_eq!(p.steps[0].temperature_c, 90.0);
        // The preinfusion remainder is 20 - 2 = 18 s.
        assert_eq!(p.steps[1].duration_seconds, 18.0);
        // The hold remainder is 4 - 3 = 1 s.
        assert_eq!(p.steps[3].duration_seconds, 1.0);
        // The decline targets pressure_end (6.0) over 35 - 3 = 32 s, smoothly.
        let decline = p.steps.last().unwrap();
        assert_eq!(decline.target, 6.0);
        assert_eq!(decline.duration_seconds, 32.0);
        assert_eq!(decline.transition, Transition::Smooth);
        // It assembles cleanly.
        assert!(p.assemble().is_ok());
        // de1app counts boost + preinfusion + BOTH forced rises (13a30463):
        // 4. The count is a prefix length on the wire, so the DE1 also
        // reports "rise and hold" (frame 3) as preinfusion — the same as
        // de1app uploads for this profile.
        assert_eq!(p.preinfuse_step_count, 4);
        assert_eq!(p.assemble().unwrap().header.preinfuse_frame_count, 4);
    }

    // -- preinfusion count and stop targets (issue 10, de1app parity) ----

    /// A minimal simple-profile body; `extra` appends/overrides keys.
    fn simple_tcl(kind: &str, extra: &str) -> String {
        format!(
            "advanced_shot {{}}\nsettings_profile_type {kind}\nprofile_title x\nprofile_notes {{}}\n\
             espresso_temperature_steps_enabled 0\nespresso_temperature 92.0\n\
             espresso_pressure 9.0\npressure_end 6.0\npreinfusion_flow_rate 4.0\n\
             preinfusion_stop_pressure 4.0\nflow_profile_hold 2.0\nflow_profile_decline 1.2\n{extra}"
        )
    }

    #[test]
    fn settings_2a_counts_preinfusion_and_the_forced_rise() {
        // preinfusion + forced rise (hold > 3) are preinfusion; hold and
        // decline are pour. de1app: count_start 1 -> 2 (13a30463).
        let tcl = simple_tcl(
            "settings_2a",
            "preinfusion_time 20\nespresso_hold_time 10\nespresso_decline_time 30\n",
        );
        let p = import_legacy_tcl(&tcl).unwrap();
        let names: Vec<&str> = p.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["preinfusion", "forced rise", "rise and hold", "decline"]
        );
        assert_eq!(p.preinfuse_step_count, 2);
    }

    #[test]
    fn settings_2a_counts_the_decline_forced_rise_when_there_is_no_hold() {
        // No hold: the decline gets its own forced rise, which counts too.
        let tcl = simple_tcl(
            "settings_2a",
            "preinfusion_time 0\nespresso_hold_time 0\nespresso_decline_time 30\n",
        );
        let p = import_legacy_tcl(&tcl).unwrap();
        let names: Vec<&str> = p.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["forced rise", "decline"]);
        assert_eq!(p.preinfuse_step_count, 1);
    }

    #[test]
    fn settings_2a_short_hold_has_no_forced_rise_to_count() {
        // A hold of 3 s or less gets no forced rise; nor does a decline of
        // 3 s or less. Only the preinfusion counts.
        let tcl = simple_tcl(
            "settings_2a",
            "preinfusion_time 8\nespresso_hold_time 3\nespresso_decline_time 3\n",
        );
        let p = import_legacy_tcl(&tcl).unwrap();
        let names: Vec<&str> = p.steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["preinfusion", "rise and hold", "decline"]);
        assert_eq!(p.preinfuse_step_count, 1);
    }

    #[test]
    fn settings_2a_temp_boost_counts_both_preinfusion_frames() {
        let tcl = simple_tcl(
            "settings_2a",
            "espresso_temperature_steps_enabled 1\nespresso_temperature_0 94\n\
             espresso_temperature_1 92\nespresso_temperature_2 92\nespresso_temperature_3 92\n\
             preinfusion_time 20\nespresso_hold_time 0\nespresso_decline_time 30\n",
        );
        let p = import_legacy_tcl(&tcl).unwrap();
        // boost, preinfusion, forced rise (decline-first), decline.
        assert_eq!(p.steps.len(), 4);
        assert_eq!(p.preinfuse_step_count, 3);
    }

    #[test]
    fn settings_2a_blank_profile_counts_nothing() {
        let tcl = simple_tcl(
            "settings_2a",
            "preinfusion_time 0\nespresso_hold_time 0\nespresso_decline_time 0\n",
        );
        let p = import_legacy_tcl(&tcl).unwrap();
        assert_eq!(p.steps[0].name, "empty");
        assert_eq!(p.preinfuse_step_count, 0);
    }

    #[test]
    fn settings_2a_ignores_a_stale_count_in_the_file() {
        // de1app recomputes a basic profile's count on load; a value left in
        // the file (Steam only ships 1) does not survive.
        let tcl = simple_tcl(
            "settings_2a",
            "preinfusion_time 20\nespresso_hold_time 10\nespresso_decline_time 30\n\
             final_desired_shot_volume_advanced_count_start 1\n",
        );
        assert_eq!(import_legacy_tcl(&tcl).unwrap().preinfuse_step_count, 2);
    }

    #[test]
    fn settings_2b_counts_its_preinfusion_frames() {
        // A flow profile has no forced rise: only the preinfusion counts.
        let tcl = simple_tcl(
            "settings_2b",
            "preinfusion_time 15\nespresso_hold_time 8\nespresso_decline_time 20\n",
        );
        let p = import_legacy_tcl(&tcl).unwrap();
        assert_eq!(p.steps.len(), 3);
        assert_eq!(p.preinfuse_step_count, 1);

        let boosted = simple_tcl(
            "settings_2b",
            "espresso_temperature_steps_enabled 1\nespresso_temperature_0 94\n\
             espresso_temperature_1 92\nespresso_temperature_2 92\nespresso_temperature_3 92\n\
             preinfusion_time 15\nespresso_hold_time 8\nespresso_decline_time 20\n",
        );
        let p = import_legacy_tcl(&boosted).unwrap();
        assert_eq!(p.steps.len(), 4);
        assert_eq!(p.preinfuse_step_count, 2);
    }

    #[test]
    fn settings_2b_without_preinfusion_counts_zero() {
        let tcl = simple_tcl(
            "settings_2b",
            "preinfusion_time 0\nespresso_hold_time 8\nespresso_decline_time 20\n",
        );
        assert_eq!(import_legacy_tcl(&tcl).unwrap().preinfuse_step_count, 0);
    }

    /// A two-step advanced profile; `extra` appends keys.
    fn advanced_tcl(extra: &str) -> String {
        format!(
            "advanced_shot {{{{name a pump flow flow 4 temperature 92 seconds 10}} \
             {{name b pump pressure pressure 9 temperature 92 seconds 30}}}}\n\
             settings_profile_type settings_2c\nprofile_title x\nprofile_notes {{}}\n{extra}"
        )
    }

    #[test]
    fn settings_2c_keeps_its_explicit_count() {
        let p = import_legacy_tcl(&advanced_tcl(
            "final_desired_shot_volume_advanced_count_start 1\n",
        ))
        .unwrap();
        assert_eq!(p.preinfuse_step_count, 1);
        // An explicit 0 stays 0 — not derived from the steps.
        let p = import_legacy_tcl(&advanced_tcl(
            "final_desired_shot_volume_advanced_count_start 0\n",
        ))
        .unwrap();
        assert_eq!(p.preinfuse_step_count, 0);
        // A missing key is 0 (de1app resets it on every load).
        assert_eq!(
            import_legacy_tcl(&advanced_tcl(""))
                .unwrap()
                .preinfuse_step_count,
            0
        );
    }

    // -- Visualizer-style .tcl (issue 12, Decenza e56d371a) ----------------

    /// A `.tcl` as Visualizer's renderer writes it: multi-word values whose
    /// spaces sit beside non-word characters are NOT braced (`D-Flow / Q`).
    const VISUALIZER_TCL: &str = "advanced_shot {{name Filling temperature 84.00 sensor coffee pump pressure transition fast pressure 6.00 flow 8.00 seconds 25.00 volume 60.0 exit_if 1 exit_type pressure_over exit_pressure_over 3.00 exit_pressure_under 0.00 exit_flow_over 0.00 exit_flow_under 0.00 max_flow_or_pressure 0.00 max_flow_or_pressure_range 0.6 weight 0.00} {name Pouring temperature 94.00 sensor coffee pump flow transition fast pressure 4.80 flow 2.00 seconds 127.00 volume 0.0 exit_if 0 exit_type pressure_over exit_pressure_over 11.00 exit_pressure_under 0.00 exit_flow_over 6.00 exit_flow_under 0.00 max_flow_or_pressure 0.00 max_flow_or_pressure_range 0.6 weight 0.00}}
author Damian Brakel - Decent
beverage_type espresso
final_desired_shot_volume_advanced_count_start 1
final_desired_shot_weight_advanced 36.0
profile_grinder_dose_weight 18.5
profile_notes Grind finer for more body. Downloaded from Visualizer
profile_title D-Flow / Q
settings_profile_type settings_2c
";

    #[test]
    fn visualizer_tcl_with_an_unbraced_title_imports_whole() {
        let p = import_legacy_tcl(VISUALIZER_TCL).unwrap();
        assert_eq!(p.title, "D-Flow / Q");
        assert_eq!(p.author, "Damian Brakel - Decent");
        assert_eq!(
            p.notes,
            "Grind finer for more body. Downloaded from Visualizer"
        );
        // Nothing else is thrown off by the prose lines.
        assert_eq!(p.steps.len(), 2);
        assert_eq!(p.steps[1].name, "Pouring");
        assert_eq!(p.preinfuse_step_count, 1);
        assert_eq!(p.target_weight, 36.0);
        assert_eq!(p.beverage_type, BeverageType::Espresso);
        // `profile_grinder_dose_weight` is de1app's dose key.
        assert_eq!(p.dose, 18.5);
    }

    #[test]
    fn a_plain_word_split_misreads_the_visualizer_tcl() {
        // What the unbraced title used to do: the plain dictionary parse
        // either errors (odd word count) or shifts every pair after it.
        let plain = TclDict::parse(VISUALIZER_TCL);
        assert!(plain.map_or(true, |d| d.get("profile_title") != Some("D-Flow / Q")));
    }

    #[test]
    fn a_hash_in_an_unbraced_title_is_not_a_comment() {
        // Decenza e56d371a's review: `#` has no comment meaning in a profile.
        let tcl = "profile_title Blend #3\nadvanced_shot {{name a pump flow flow 2 seconds 30}}\n\
                   settings_profile_type settings_2c\n";
        assert_eq!(import_legacy_tcl(tcl).unwrap().title, "Blend #3");
    }

    #[test]
    fn braced_and_quoted_prose_values_are_unchanged() {
        let tcl = "profile_title {Adaptive v3}\nauthor \"Decent Espresso\"\n\
                   profile_notes {line one\nline two}\n\
                   advanced_shot {{name a pump flow flow 2 seconds 30}}\n\
                   settings_profile_type settings_2c\n";
        let p = import_legacy_tcl(tcl).unwrap();
        assert_eq!(p.title, "Adaptive v3");
        assert_eq!(p.author, "Decent Espresso");
        assert_eq!(p.notes, "line one\nline two");
    }

    #[test]
    fn enum_keys_still_take_one_word() {
        // Only title/author/notes read the whole line: an enum written bare
        // keeps first-word semantics (the rest of its line is more words).
        let words = tcl_words("beverage_type espresso\nprofile_title A B\n", PROSE_KEYS).unwrap();
        assert_eq!(words, ["beverage_type", "espresso", "profile_title", "A B"]);
    }

    #[test]
    fn grinder_dose_weight_still_reads_and_zero_means_unset() {
        let base = "advanced_shot {{name a pump flow flow 2 seconds 30}}\n\
                    settings_profile_type settings_2c\nprofile_title x\n";
        let old = format!("{base}grinder_dose_weight 17\n");
        assert_eq!(import_legacy_tcl(&old).unwrap().dose, 17.0);
        // Streamline writes profile_grinder_dose_weight 0 when unset: the
        // older key still wins then.
        let both = format!("{base}profile_grinder_dose_weight 0\ngrinder_dose_weight 17\n");
        assert_eq!(import_legacy_tcl(&both).unwrap().dose, 17.0);
        let new = format!("{base}profile_grinder_dose_weight 19\ngrinder_dose_weight 0\n");
        assert_eq!(import_legacy_tcl(&new).unwrap().dose, 19.0);
    }

    #[test]
    fn tcl_step_weight_is_kept() {
        // de1app writes `weight` on every step; a positive one is a step exit
        // (A-Flow: `weight 3.6 name Infuse`), 0 is "none" (issue 11).
        let tcl = "advanced_shot {{name Fill pump flow flow 8 seconds 25 weight 0.0} \
                   {name Infuse pump pressure pressure 3 seconds 60 weight 3.6} \
                   {name Pour pump flow flow 2 seconds 60}}\n\
                   settings_profile_type settings_2c\nprofile_title x\nprofile_notes {}\n";
        let p = import_legacy_tcl(tcl).unwrap();
        let weights: Vec<Option<f32>> = p.steps.iter().map(|s| s.weight).collect();
        assert_eq!(weights, [None, Some(3.6), None]);
        // And it survives the v2 JSON round trip.
        let back = import_v2_json(&export_v2_json(&p).unwrap()).unwrap();
        assert_eq!(back.steps[1].weight, Some(3.6));
    }

    #[test]
    fn basic_profiles_take_the_plain_volume_and_weight() {
        // de1app's SAV/SAW use final_desired_shot_volume / _weight for a basic
        // profile; the `_advanced` values are leftovers (Gentle and sweet
        // ships volume 36 / volume_advanced 135).
        let keys = "preinfusion_time 20\nespresso_hold_time 10\nespresso_decline_time 30\n\
                    final_desired_shot_volume 36\nfinal_desired_shot_volume_advanced 135\n\
                    final_desired_shot_weight 38\nfinal_desired_shot_weight_advanced 135\n";
        for kind in ["settings_2a", "settings_2b"] {
            let p = import_legacy_tcl(&simple_tcl(kind, keys)).unwrap();
            assert_eq!(p.max_total_volume_ml, 36, "{kind}");
            assert_eq!(p.target_weight, 38.0, "{kind}");
        }
    }

    #[test]
    fn basic_profile_volume_zero_stays_zero() {
        // Hybrid pour over espresso: volume 0, volume_advanced 74 -> no SAV.
        let keys = "preinfusion_time 20\nespresso_hold_time 10\nespresso_decline_time 30\n\
                    final_desired_shot_volume 0\nfinal_desired_shot_volume_advanced 74\n";
        let p = import_legacy_tcl(&simple_tcl("settings_2b", keys)).unwrap();
        assert_eq!(p.max_total_volume_ml, 0);
    }

    #[test]
    fn a_missing_volume_falls_back_to_the_weight() {
        // de1app read_profile: an old profile with no end volume gets its
        // shot weight as the volume.
        let keys = "preinfusion_time 20\nespresso_hold_time 10\nespresso_decline_time 30\n\
                    final_desired_shot_weight 40\n";
        let p = import_legacy_tcl(&simple_tcl("settings_2a", keys)).unwrap();
        assert_eq!(p.max_total_volume_ml, 40);
    }

    #[test]
    fn advanced_profiles_take_the_advanced_volume_and_weight() {
        let p = import_legacy_tcl(&advanced_tcl(
            "final_desired_shot_volume 42\nfinal_desired_shot_volume_advanced 100\n\
             final_desired_shot_weight 42\nfinal_desired_shot_weight_advanced 100\n",
        ))
        .unwrap();
        assert_eq!(p.max_total_volume_ml, 100);
        assert_eq!(p.target_weight, 100.0);
        // No `_advanced` weight: the plain weight (de1app read_profile).
        let p = import_legacy_tcl(&advanced_tcl("final_desired_shot_weight 38\n")).unwrap();
        assert_eq!(p.target_weight, 38.0);
    }
}
