//! The espresso [`Profile`] model and its assembly into protocol packets.

use de1_protocol::{
    ExtensionFrame, FrameEncoding, FrameFlags, SHOT_FRAME_LEN, SHOT_HEADER_LEN, ShotFrame,
    ShotHeader, ShotTail,
};
use typeshare::typeshare;

use crate::error::DomainError;

/// The most steps a profile may have: 20, "the maximum number of steps that
/// the espresso machine can handle" (de1app `vars.tcl` refuses a 21st step;
/// pyDE1 `_MAX_SHOT_FRAMES = 20`). At 32 the tail's `FrameToWrite` (= the
/// step count) would also read as an extension frame (`>= 32`).
const MAX_STEPS: usize = crate::profile_bounds::MAX_PROFILE_STEPS as usize;

/// The flow limit (ml/s) every pressure step without one is uploaded with —
/// de1app `default_pressure_flow_limit 8` (`profile.tcl`
/// `apply_default_flow_limit_to_pressure_steps`, fdd091f), ported by Decenza
/// 0dbcc442 "so the same profile brews the same way" on a DE1 (7–8 ml/s) and
/// a Bengle (~20 ml/s). Applied at assembly only, so a stored profile reads
/// back exactly as authored.
pub const DEFAULT_PRESSURE_FLOW_LIMIT: f32 = 8.0;
/// The limiter range used with [`DEFAULT_PRESSURE_FLOW_LIMIT`] — de1app's
/// fallback `maximum_flow_range_default` (1.0).
pub const DEFAULT_PRESSURE_FLOW_LIMIT_RANGE: f32 = 1.0;

/// Header `MinimumPressure` sent on every upload — de1app `binary.tcl`
/// hard-codes 0 (reaprime too). Every frame sets `IgnoreLimit`, so the header
/// limits are inert; sending constants removes any dependency on imported
/// data.
const HEADER_MINIMUM_PRESSURE: f32 = 0.0;
/// Header `MaximumFlow` sent on a classic DE1 — de1app `binary.tcl` (6.0).
const HEADER_MAXIMUM_FLOW: f32 = 6.0;
/// Header `MaximumFlow` sent on a Bengle (BLE v2) — de1app and reaprime
/// both send 12.0; de1app notes that keeping 6.0 "left the Bengle refusing
/// to pour".
const HEADER_MAXIMUM_FLOW_V2: f32 = 12.0;

/// Which quantity a step holds at its target. Serializes as lowercase
/// (`"pressure"` / `"flow"`) to match the community v2 JSON contract.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pump {
    /// Pressure priority — the step targets a pressure in bar.
    Pressure,
    /// Flow priority — the step targets a flow rate in ml/s.
    Flow,
}

/// How a step moves to its target value. Serializes as lowercase
/// `"fast"` / `"smooth"` to match the community v2 profile JSON contract
/// shared with the legacy de1app TCL and reaprime.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transition {
    /// Jump straight to the target.
    Fast,
    /// Ramp smoothly to the target.
    Smooth,
}

/// Which temperature a step regulates. Variant names match the community
/// v2 JSON contract used by the legacy de1app TCL + reaprime. The enum
/// describes "what the step's temperature target represents," not which
/// sensor it reads:
/// - `Coffee` — regulate temperature of the coffee at the basket; the
///   firmware holds `head_temp` to the step's target.
/// - `Water` — regulate temperature of the water exiting the group; the
///   firmware holds `mix_temp` to the step's target. Flips the
///   wire-format `target_mix_temp` flag bit on each frame.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TempSensor {
    /// Regulate temperature of the coffee at the basket.
    Coffee,
    /// Regulate temperature of the water exiting the group.
    Water,
}

/// What kind of beverage a profile produces. Mirrors reaprime's
/// `BeverageType` enum and the community v2 JSON contract's
/// `beverage_type` field. Defaults to `Espresso` on import — both
/// reaprime and Crema fall back lenient here (not strict) because the
/// field is metadata, not execution.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BeverageType {
    /// Standard espresso shot. The default for absent / unknown values.
    #[default]
    Espresso,
    /// A calibration routine (flow / pressure cal profiles).
    Calibrate,
    /// A cleaning / backflush routine.
    Cleaning,
    /// Hand-controlled (manual) profile — the firmware honours user
    /// adjustments mid-shot.
    Manual,
    /// Pour-over style profile (long, low-pressure).
    Pourover,
}

impl BeverageType {
    /// Parse the lowercase wire spelling; unknown / foreign values fall
    /// back to [`Espresso`](Self::Espresso) — this field is metadata, and
    /// both reaprime and Crema stay lenient on it (matching the
    /// `#[serde(default)]` posture on import). Bridge-friendly entry point
    /// for the wasm / UniFFI shims, like [`WeightUnit::from_str_lower`]
    /// (crate::WeightUnit::from_str_lower) but total.
    #[must_use]
    pub fn from_str_lenient(s: &str) -> Self {
        match s {
            "calibrate" => Self::Calibrate,
            "cleaning" => Self::Cleaning,
            "manual" => Self::Manual,
            "pourover" => Self::Pourover,
            _ => Self::Espresso,
        }
    }

    /// The one drink-type alias map for every imported profile, `.tcl` and
    /// JSON alike (settings-layering §2.10, #660), the way reaprime's
    /// `TclProfileParser._beverageTypeAliases` reads de1app's spellings:
    /// `cleaning` and `descale` are Cleaning, `calibrate` is Calibrate,
    /// `manual` is Manual, and `pourover`, `filter`, `tea` and
    /// `tea_portafilter` are Pourover. Trimmed and case-insensitive. Anything
    /// else, `espresso` and empty included, is Espresso: the field is
    /// metadata, so an unknown value is not an error.
    #[must_use]
    pub fn from_alias(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cleaning" | "descale" => Self::Cleaning,
            "calibrate" => Self::Calibrate,
            "manual" => Self::Manual,
            "pourover" | "filter" | "tea" | "tea_portafilter" => Self::Pourover,
            _ => Self::Espresso,
        }
    }

    /// The drink type a profile's title suggests, for an imported JSON
    /// profile that gives none (settings-layering §2.10, Decenza's import
    /// inference without its shape rule). Case-insensitive, checked in this
    /// order, so "Tea cleaning" is Cleaning:
    ///
    /// 1. a word starting `clean`, `flush` or `descal` (cleaning, flushing,
    ///    descaling) is Cleaning;
    /// 2. a word starting `calibrat` is Calibrate;
    /// 3. the word `tea`, `filter`, `pourover` or `v60`, or `pour over` or
    ///    `pour-over`, is Pourover;
    /// 4. anything else is Espresso.
    ///
    /// Words are runs of letters and digits, so "Steam" and "Instead" are not
    /// `tea`.
    #[must_use]
    pub fn from_title(title: &str) -> Self {
        let lower = title.to_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let starts = |stems: &[&str]| {
            words
                .iter()
                .any(|w| stems.iter().any(|stem| w.starts_with(stem)))
        };
        if starts(&["clean", "flush", "descal"]) {
            return Self::Cleaning;
        }
        if starts(&["calibrat"]) {
            return Self::Calibrate;
        }
        let pourover_word = words
            .iter()
            .any(|w| matches!(*w, "tea" | "filter" | "pourover" | "v60"));
        let pour_over = words.windows(2).any(|pair| pair == ["pour", "over"]);
        if pourover_word || pour_over {
            return Self::Pourover;
        }
        Self::Espresso
    }

    /// The drink type of an imported JSON profile: its `beverage_type`
    /// through [`from_alias`](Self::from_alias) when it gives one, else
    /// inferred [`from_title`](Self::from_title). A missing, `null` or blank
    /// type counts as none. A given type always wins over the title.
    #[must_use]
    pub fn of_import(beverage_type: Option<&str>, title: &str) -> Self {
        match beverage_type.map(str::trim) {
            Some(given) if !given.is_empty() => Self::from_alias(given),
            _ => Self::from_title(title),
        }
    }
}

/// The metric an exit condition watches. Lowercase wire spelling
/// (`"pressure"` / `"flow"`) per the v2 contract.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExitMetric {
    /// Watch pressure (bar).
    Pressure,
    /// Watch flow (ml/s).
    Flow,
}

/// The direction of an exit comparison. Lowercase wire spelling
/// (`"over"` / `"under"`) per the v2 contract.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Compare {
    /// Exit when the metric rises above the threshold.
    Over,
    /// Exit when the metric falls below the threshold.
    Under,
}

/// An early-exit condition: leave the step before its duration elapses.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExitCondition {
    /// Which metric to watch.
    pub metric: ExitMetric,
    /// Whether to exit above or below the threshold.
    pub compare: Compare,
    /// The threshold value (bar or ml/s, per `metric`).
    pub threshold: f32,
}

/// An advanced limiter capping the step's non-priority quantity.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Limiter {
    /// The limit — flow if the step is pressure-priority, or vice versa.
    pub value: f32,
    /// Tolerance band around the limit.
    pub range: f32,
}

/// One step of an espresso [`Profile`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProfileStep {
    /// Human-readable step name (e.g. "preinfusion").
    pub name: String,
    /// Whether the step holds pressure or flow.
    pub pump: Pump,
    /// Target value — bar (pressure) or ml/s (flow), per `pump`.
    pub target: f32,
    /// Target temperature, °C.
    pub temperature_c: f32,
    /// Which temperature sensor the step regulates.
    pub temp_sensor: TempSensor,
    /// How the step transitions to its target.
    pub transition: Transition,
    /// Maximum step duration, seconds.
    pub duration_seconds: f32,
    /// Optional early-exit condition.
    pub exit: Option<ExitCondition>,
    /// Per-step dispensed-volume limit, ml, range 0–1023 (0 = no limit).
    pub volume_limit_ml: u16,
    /// Optional advanced max-flow-or-pressure limiter.
    pub limiter: Option<Limiter>,
    /// Per-step exit weight in grams (None = no per-step weight
    /// exit): leave the step once the cup holds this much. The DE1
    /// protocol has no per-step weight field, so this never reaches
    /// `assemble`; the app enforces it by sending `SkipToNext`
    /// ([`StepWeightExit`](crate::StepWeightExit)). Mirrors reaprime's
    /// `ProfileStep.weight` (nullable in v2) and de1app's step `weight`.
    ///
    /// `#[serde(default)]` so profiles serialized before this field
    /// existed still deserialize.
    #[serde(default)]
    pub weight: Option<f32>,
}

impl ProfileStep {
    /// Map this step to a protocol [`ShotFrame`] at the given frame index.
    fn to_shot_frame(&self, index: u8) -> ShotFrame {
        ShotFrame {
            index,
            flags: FrameFlags {
                flow_priority: matches!(self.pump, Pump::Flow),
                do_compare: self.exit.is_some(),
                compare_greater: matches!(
                    self.exit,
                    Some(ExitCondition {
                        compare: Compare::Over,
                        ..
                    })
                ),
                compare_flow: matches!(
                    self.exit,
                    Some(ExitCondition {
                        metric: ExitMetric::Flow,
                        ..
                    })
                ),
                target_mix_temp: matches!(self.temp_sensor, TempSensor::Water),
                interpolate: matches!(self.transition, Transition::Smooth),
                // The legacy app always sets IgnoreLimit: the header limits are
                // advisory, and the per-step limiter is the real control.
                ignore_limit: true,
                // BLE protocol v2 only (de1app refuses it on v1).
                compare_power: false,
            },
            set_value: self.target,
            temperature: self.temperature_c,
            duration_seconds: self.duration_seconds,
            trigger_value: self.exit.map_or(0.0, |exit| exit.threshold),
            max_volume_ml: self.volume_limit_ml,
        }
    }
}

/// An espresso profile — an ordered recipe of [`ProfileStep`]s plus the
/// machine-level parameters needed to run it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Profile {
    /// Stable profile ID — a UUID v7 string. Built-in profiles carry
    /// pre-generated IDs in `profiles/builtin.json` (filled by the
    /// `gen-builtin-ids` binary). Custom profiles get a fresh ID from
    /// [`new_profile_id`](crate::new_profile_id) via the shell.
    ///
    /// `#[serde(default)]` so profiles imported from the community v2
    /// `.json` format (which has no `id` field) still deserialize —
    /// the shell mints a fresh ID for an imported profile before
    /// persisting it.
    #[serde(default)]
    pub id: String,
    /// Profile title.
    pub title: String,
    /// Free-text notes.
    pub notes: String,
    /// The ordered steps. Must number 1–32 to [`assemble`](Profile::assemble).
    pub steps: Vec<ProfileStep>,
    /// How many leading steps count as preinfusion.
    pub preinfuse_step_count: u8,
    /// Minimum pressure for flow-priority steps, bar.
    pub minimum_pressure: f32,
    /// Maximum flow for pressure-priority steps, ml/s.
    pub maximum_flow: f32,
    /// Whole-shot dispensed-volume limit, ml, range 0–1023 (0 = no limit).
    pub max_total_volume_ml: u16,
    /// Desired final shot weight in grams (0.0 = no target).
    ///
    /// App-side metadata only — the DE1 protocol has no target-weight frame
    /// field, so this never reaches [`assemble`](Profile::assemble); it exists
    /// purely so a profile round-trips faithfully through JSON. Mirrors the
    /// legacy DE1-app `final_desired_shot_weight`.
    ///
    /// `#[serde(default)]` so profiles serialized before this field existed
    /// (e.g. the embedded `builtin.json`) still deserialize.
    #[serde(default)]
    pub target_weight: f32,
    /// Recommended dry coffee dose in grams (0.0 = unspecified).
    ///
    /// App-side metadata only — like [`target_weight`](Self::target_weight) the
    /// DE1 protocol has no dose field, so this never reaches
    /// [`assemble`](Profile::assemble). It exists so a profile round-trips
    /// faithfully through JSON and a profile card can show its real dose
    /// instead of a hardcoded default. Mirrors the legacy DE1-app
    /// `profile_grinder_dose_weight`.
    ///
    /// `#[serde(default)]` so profiles serialized before this field existed
    /// (e.g. the embedded `builtin.json`) still deserialize.
    #[serde(default)]
    pub dose: f32,
    /// How the yield is held (#658): grams (the default) or
    /// `dose × target_ratio`. Crema-only: left out of a grams profile's JSON,
    /// and other apps read [`target_weight`](Self::target_weight), which is
    /// kept at the resolved grams.
    #[serde(
        default,
        skip_serializing_if = "crate::yield_target::YieldMode::is_grams"
    )]
    pub yield_mode: crate::yield_target::YieldMode,
    /// The ratio (the `x` of 1:x) in ratio mode; 0 = none, and left out.
    #[serde(default, skip_serializing_if = "crate::crema_profile::is_zero_f32")]
    pub target_ratio: f32,
    /// Profile author / creator. Free text, optional.
    ///
    /// Matches reaprime's `Profile.author` + the community v2 JSON
    /// `author` field. App-side metadata only — has no protocol effect.
    /// `#[serde(default)]` so older serialized profiles still load.
    #[serde(default)]
    pub author: String,
    /// What kind of beverage this profile produces. See [`BeverageType`].
    /// `#[serde(default)]` → `Espresso` for older serialized profiles.
    #[serde(default)]
    pub beverage_type: BeverageType,
    /// Target tank temperature, °C; 0.0 = no override (most profiles).
    ///
    /// Matches reaprime's `Profile.tankTemperature` + the community v2
    /// `tank_temperature` field. Not a frame field: the core writes it to
    /// the tank-threshold MMR (`0x80380C`) once the upload's tail is acked,
    /// as de1app and reaprime do after every upload (see
    /// `CremaCore::upload_profile`).
    #[serde(default)]
    pub tank_temperature: f32,
    /// Community v2 profile schema version. Reaprime serializes this as
    /// the **string** `"2"` (not a number) per the v2 spec; Crema
    /// matches. Default `"2"` for profiles serialized before this field
    /// existed.
    #[serde(default = "default_profile_version")]
    pub version: String,
}

/// The default `Profile::version` — always the string `"2"` matching the
/// community v2 contract. Free function (not `Default::default`) so the
/// `#[serde(default = …)]` attribute can reference it.
fn default_profile_version() -> String {
    "2".to_string()
}

impl Profile {
    /// The profile's recipe target weight as an `Option<f32>` — `None` when
    /// the wire-encoded `target_weight` is 0 (the legacy "no target" sentinel),
    /// else `Some(grams)`.
    ///
    /// Prefer this over reading `target_weight` directly when the consumer
    /// cares about the disabled state. The struct field stays an `f32` for
    /// wire compatibility; this accessor models the optionality.
    #[must_use]
    pub fn target_weight_opt(&self) -> Option<f32> {
        (self.target_weight.is_finite() && self.target_weight > 0.0).then_some(self.target_weight)
    }

    /// The profile's whole-shot volume limit as an `Option<u16>` — `None`
    /// when [`max_total_volume_ml`](Self::max_total_volume_ml) is 0 (the
    /// legacy "no limit" sentinel), else `Some(milliliters)`.
    #[must_use]
    pub fn max_total_volume_ml_opt(&self) -> Option<u16> {
        (self.max_total_volume_ml > 0).then_some(self.max_total_volume_ml)
    }

    /// The profile's preinfuse step count as an `Option<u8>` — `None` when
    /// 0 (no preinfusion phase), else `Some(count)`. Matches the de1app /
    /// reaprime convention of treating "no preinfuse" as the disabled state.
    #[must_use]
    pub fn preinfuse_step_count_opt(&self) -> Option<u8> {
        (self.preinfuse_step_count > 0).then_some(self.preinfuse_step_count)
    }

    /// The profile's tank-temperature override as an `Option<f32>` — `None`
    /// when 0 (no override; the firmware keeps its current setpoint), else
    /// `Some(°C)`. Matches the de1app `tank_temperature` convention.
    #[must_use]
    pub fn tank_temperature_opt(&self) -> Option<f32> {
        (self.tank_temperature.is_finite() && self.tank_temperature > 0.0)
            .then_some(self.tank_temperature)
    }

    /// The profile's recommended dose as an `Option<f32>` — `None` when
    /// 0 (unspecified), else `Some(grams)`.
    #[must_use]
    pub fn dose_opt(&self) -> Option<f32> {
        (self.dose.is_finite() && self.dose > 0.0).then_some(self.dose)
    }

    /// The profile's flow ceiling on pressure-priority steps as an
    /// `Option<f32>` — `None` when 0 (the legacy `maximum_flow 0` "no
    /// ceiling" sentinel), else `Some(ml_per_s)`. Not currently surfaced
    /// in the editor; kept for consistency with the other 0-sentinel
    /// accessors so future UI can pick it up without re-modelling.
    #[must_use]
    pub fn maximum_flow_opt(&self) -> Option<f32> {
        (self.maximum_flow.is_finite() && self.maximum_flow > 0.0).then_some(self.maximum_flow)
    }

    /// The profile's pressure floor on flow-priority steps as an
    /// `Option<f32>` — `None` when 0 ("no floor"), else `Some(bar)`.
    /// Same UI-not-surfaced status as
    /// [`maximum_flow_opt`](Self::maximum_flow_opt).
    #[must_use]
    pub fn minimum_pressure_opt(&self) -> Option<f32> {
        (self.minimum_pressure.is_finite() && self.minimum_pressure > 0.0)
            .then_some(self.minimum_pressure)
    }
}

impl Profile {
    /// Assemble this profile into the protocol packets the DE1 expects.
    ///
    /// # Errors
    ///
    /// - [`DomainError::NoSteps`] if the profile has no steps.
    /// - [`DomainError::TooManySteps`] if it has more than 20 (the DE1's
    ///   frame limit, de1app / pyDE1).
    pub fn assemble(&self) -> Result<AssembledProfile, DomainError> {
        self.assemble_for(FrameEncoding::V1)
    }

    /// Check the step count the DE1 accepts (1 to 20) — the only way
    /// [`assemble_for`](Self::assemble_for) can fail, for either encoding,
    /// without assembling anything.
    ///
    /// # Errors
    ///
    /// [`DomainError::NoSteps`] or [`DomainError::TooManySteps`].
    pub fn check_step_count(&self) -> Result<(), DomainError> {
        let count = self.steps.len();
        if count == 0 {
            return Err(DomainError::NoSteps);
        }
        if count > MAX_STEPS {
            return Err(DomainError::TooManySteps { count });
        }
        Ok(())
    }

    /// Assemble this profile for a machine that takes `encoding` — V1 for a
    /// classic DE1, V2 for a Bengle (pressure / flow bytes in tenths,
    /// `HeaderV` 2, header `MaximumFlow` 12; de1app `de1_packed_shot`,
    /// reaprime `_writeHeader` / `_writeSteps`).
    ///
    /// # Errors
    ///
    /// As [`assemble`](Self::assemble).
    ///
    /// Every unlimited pressure step goes out with [`DEFAULT_PRESSURE_FLOW_LIMIT`],
    /// whatever the beverage type, cleaning and calibration profiles included:
    /// de1app caps every profile it selects or restores at launch
    /// (`profile.tcl` `apply_default_flow_limit_to_pressure_steps`, called from
    /// `vars.tcl` `select_profile` and `gui.tcl` at startup, no type filter),
    /// and Decenza caps every profile that becomes current (0dbcc442,
    /// `ProfileManager::setCurrentProfile`). Only reaprime adds none. The
    /// code-built cold-maintenance profile is the one exception: see
    /// [`assemble_without_default_flow_limit`](Self::assemble_without_default_flow_limit).
    pub fn assemble_for(&self, encoding: FrameEncoding) -> Result<AssembledProfile, DomainError> {
        self.assemble_with(encoding, true)
    }

    /// [`assemble_for`](Self::assemble_for) without the default flow limit —
    /// for the code-built cold-maintenance profile only, which de1app
    /// (`onestep_cold`, built in `binary.tcl`) and Decenza (built in
    /// `de1device.cpp`, bypassing `setCurrentProfile`) send with no limiter.
    ///
    /// # Errors
    ///
    /// As [`assemble`](Self::assemble).
    pub fn assemble_without_default_flow_limit(
        &self,
        encoding: FrameEncoding,
    ) -> Result<AssembledProfile, DomainError> {
        self.assemble_with(encoding, false)
    }

    fn assemble_with(
        &self,
        encoding: FrameEncoding,
        default_limit: bool,
    ) -> Result<AssembledProfile, DomainError> {
        self.check_step_count()?;
        let count = self.steps.len();
        // `count` is 1..=MAX_STEPS (20), checked above, so this fits a u8.
        let frame_count = u8::try_from(count).unwrap_or(u8::MAX);

        // The profile's own `minimum_pressure` / `maximum_flow` stay on the
        // profile for export; the wire header carries de1app's constants.
        let header = ShotHeader {
            frame_count,
            preinfuse_frame_count: self.preinfuse_step_count,
            minimum_pressure: HEADER_MINIMUM_PRESSURE,
            maximum_flow: match encoding {
                FrameEncoding::V1 => HEADER_MAXIMUM_FLOW,
                FrameEncoding::V2 => HEADER_MAXIMUM_FLOW_V2,
            },
        };

        let mut frames = Vec::with_capacity(count);
        let mut extension_frames = Vec::new();
        // `0u8..` zipped with at most 20 steps never overflows the index.
        for (index, step) in (0u8..).zip(&self.steps) {
            frames.push(step.to_shot_frame(index));
            // An unlimited pressure step gets de1app's default flow limit; a
            // flow step's limiter is a pressure limit, where "off" stays legal.
            let limiter = step.limiter.or_else(|| {
                (default_limit && step.pump == Pump::Pressure).then_some(Limiter {
                    value: DEFAULT_PRESSURE_FLOW_LIMIT,
                    range: DEFAULT_PRESSURE_FLOW_LIMIT_RANGE,
                })
            });
            if let Some(limiter) = limiter {
                extension_frames.push(ExtensionFrame {
                    index,
                    max_flow_or_pressure: limiter.value,
                    max_fop_range: limiter.range,
                });
            }
        }

        Ok(AssembledProfile {
            encoding,
            header,
            frames,
            extension_frames,
            tail: ShotTail {
                frame_count,
                max_total_volume_ml: self.max_total_volume_ml,
            },
        })
    }
}

/// A [`Profile`] assembled into protocol packets, ready to upload.
#[derive(Debug, Clone, PartialEq)]
pub struct AssembledProfile {
    /// How the packets encode pressure / flow (classic DE1 or Bengle).
    pub encoding: FrameEncoding,
    /// The profile header.
    pub header: ShotHeader,
    /// The normal frames, one per step, in order.
    pub frames: Vec<ShotFrame>,
    /// Extension frames, one per step that has a limiter.
    pub extension_frames: Vec<ExtensionFrame>,
    /// The closing tail frame.
    pub tail: ShotTail,
}

impl AssembledProfile {
    /// The encoded `HeaderWrite` packet.
    pub fn header_packet(&self) -> [u8; SHOT_HEADER_LEN] {
        self.header.encode_with(self.encoding)
    }

    /// The encoded `FrameWrite` packets in upload order: normal frames, then
    /// extension frames, then the tail (protocol §5.6).
    pub fn frame_packets(&self) -> Vec<[u8; SHOT_FRAME_LEN]> {
        let mut packets = Vec::with_capacity(self.frames.len() + self.extension_frames.len() + 1);
        packets.extend(self.frames.iter().map(|f| f.encode_with(self.encoding)));
        packets.extend(
            self.extension_frames
                .iter()
                .map(|e| e.encode_with(self.encoding)),
        );
        packets.push(self.tail.encode());
        packets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal pressure step, for tests to tweak.
    fn step(name: &str, pump: Pump) -> ProfileStep {
        ProfileStep {
            name: name.to_string(),
            pump,
            target: 9.0,
            temperature_c: 92.0,
            temp_sensor: TempSensor::Coffee,
            transition: Transition::Fast,
            duration_seconds: 20.0,
            exit: None,
            volume_limit_ml: 0,
            limiter: None,
            weight: None,
        }
    }

    /// A profile wrapping the given steps.
    fn profile(steps: Vec<ProfileStep>) -> Profile {
        Profile {
            yield_mode: crate::yield_target::YieldMode::Grams,
            target_ratio: 0.0,
            id: String::new(),
            title: "Test".to_string(),
            notes: String::new(),
            steps,
            preinfuse_step_count: 1,
            minimum_pressure: 1.0,
            maximum_flow: 6.0,
            max_total_volume_ml: 0,
            target_weight: 0.0,
            dose: 0.0,
            author: String::new(),
            beverage_type: BeverageType::Espresso,
            tank_temperature: 0.0,
            version: "2".to_string(),
        }
    }

    #[test]
    fn assembles_header_and_tail_with_the_step_count() {
        let assembled = profile(vec![step("a", Pump::Pressure), step("b", Pump::Pressure)])
            .assemble()
            .unwrap();
        assert_eq!(assembled.header.frame_count, 2);
        assert_eq!(assembled.tail.frame_count, 2);
        assert_eq!(assembled.frames.len(), 2);
    }

    #[test]
    fn a_flow_step_sets_flow_priority() {
        let assembled = profile(vec![step("flow", Pump::Flow)]).assemble().unwrap();
        assert!(assembled.frames[0].flags.flow_priority);
        assert_eq!(assembled.frames[0].set_value, 9.0);
    }

    #[test]
    fn a_pressure_step_does_not_set_flow_priority() {
        let assembled = profile(vec![step("pressure", Pump::Pressure)])
            .assemble()
            .unwrap();
        assert!(!assembled.frames[0].flags.flow_priority);
    }

    #[test]
    fn an_exit_condition_maps_to_compare_flags_and_trigger() {
        let mut s = step("pour", Pump::Pressure);
        s.exit = Some(ExitCondition {
            metric: ExitMetric::Flow,
            compare: Compare::Over,
            threshold: 2.5,
        });
        let frame = profile(vec![s]).assemble().unwrap().frames.remove(0);
        assert!(frame.flags.do_compare);
        assert!(frame.flags.compare_greater);
        assert!(frame.flags.compare_flow);
        assert_eq!(frame.trigger_value, 2.5);
    }

    #[test]
    fn a_step_without_an_exit_has_no_compare_flag() {
        let frame = profile(vec![step("a", Pump::Pressure)])
            .assemble()
            .unwrap()
            .frames
            .remove(0);
        assert!(!frame.flags.do_compare);
        assert_eq!(frame.trigger_value, 0.0);
    }

    #[test]
    fn the_mix_sensor_sets_target_mix_temp() {
        let mut s = step("a", Pump::Pressure);
        s.temp_sensor = TempSensor::Water;
        assert!(
            profile(vec![s]).assemble().unwrap().frames[0]
                .flags
                .target_mix_temp
        );
    }

    #[test]
    fn a_limiter_produces_an_extension_frame() {
        let mut s = step("limited", Pump::Pressure);
        s.limiter = Some(Limiter {
            value: 8.0,
            range: 0.5,
        });
        let assembled = profile(vec![s]).assemble().unwrap();
        assert_eq!(assembled.extension_frames.len(), 1);
        assert_eq!(assembled.extension_frames[0].index, 0);
        assert_eq!(assembled.extension_frames[0].max_flow_or_pressure, 8.0);
    }

    #[test]
    fn a_bengle_profile_encodes_pressure_and_flow_in_tenths() {
        // Report 02 P1-3. Expected bytes from de1app `de1_packed_shot` /
        // `convert_float_to_U8D1` (round(v × 10)) and reaprime `_writeHeader`
        // / `_writeSteps` (scale 10): HeaderV 2, MaximumFlow 12 → 120,
        // SetVal 9.0 → 90, TriggerVal 4.0 → 40, limiter 3.5 / 0.5 → 35 / 5.
        let mut s = step("pour", Pump::Pressure);
        s.exit = Some(ExitCondition {
            metric: ExitMetric::Flow,
            compare: Compare::Over,
            threshold: 4.0,
        });
        s.limiter = Some(Limiter {
            value: 3.5,
            range: 0.5,
        });
        let v2 = profile(vec![s.clone()])
            .assemble_for(FrameEncoding::V2)
            .unwrap();
        assert_eq!(v2.header_packet(), [2, 1, 1, 0, 120]);
        let packets = v2.frame_packets();
        // flags: DoCompare 0x02 | DC_GT 0x04 | DC_CompF 0x08 | IgnoreLimit
        // 0x40 = 0x4E; 92 °C → 184; 20 s → 20 | 0x80; MaxVol 0 | 0x400.
        assert_eq!(packets[0], [0, 0x4E, 90, 184, 0x94, 40, 0x04, 0x00]);
        assert_eq!(packets[1], [32, 35, 5, 0, 0, 0, 0, 0]);
        assert_eq!(packets[2], [1, 0, 0, 0, 0, 0, 0, 0]);
        // The same profile on a classic DE1: U8P4, HeaderV 1, MaximumFlow 6.
        let v1 = profile(vec![s]).assemble().unwrap();
        assert_eq!(v1.header_packet(), [1, 1, 1, 0, 96]);
        assert_eq!(v1.frame_packets()[0][2], 144, "9.0 × 16");
        assert_eq!(v1.frame_packets()[1][1], 56, "3.5 × 16");
    }

    #[test]
    fn unlimited_pressure_steps_get_the_default_flow_limit_at_assembly() {
        // de1app fdd091f / Decenza 0dbcc442 (report 08 S1): every pressure
        // step without a limiter goes out capped at 8 ml/s (range 1.0); an
        // authored limiter and a flow step are left alone.
        let mut limited = step("limited", Pump::Pressure);
        limited.limiter = Some(Limiter {
            value: 3.0,
            range: 0.6,
        });
        let assembled = profile(vec![
            step("open", Pump::Pressure),
            limited,
            step("flow", Pump::Flow),
        ])
        .assemble()
        .unwrap();
        let ext: Vec<(u8, f32, f32)> = assembled
            .extension_frames
            .iter()
            .map(|e| (e.index, e.max_flow_or_pressure, e.max_fop_range))
            .collect();
        assert_eq!(ext, vec![(0, 8.0, 1.0), (1, 3.0, 0.6)]);
    }

    #[test]
    fn every_beverage_type_gets_the_default_flow_limit() {
        // Round-2 verification V1, decision 2: de1app caps every profile it
        // selects (`select_profile` → `apply_default_flow_limit_to_pressure_steps`,
        // no beverage-type filter; its forward-flush and flow-calibration
        // profiles have unlimited pressure steps) and so does Decenza
        // (0dbcc442, `setCurrentProfile`). Round 2 had exempted Cleaning and
        // Calibrate on the wrong premise that Decenza adds none.
        for beverage_type in [
            BeverageType::Cleaning,
            BeverageType::Calibrate,
            BeverageType::Espresso,
            BeverageType::Manual,
            BeverageType::Pourover,
        ] {
            let mut p = profile(vec![step("open", Pump::Pressure)]);
            p.beverage_type = beverage_type;
            let ext: Vec<(u8, f32, f32)> = p
                .assemble()
                .unwrap()
                .extension_frames
                .iter()
                .map(|e| (e.index, e.max_flow_or_pressure, e.max_fop_range))
                .collect();
            assert_eq!(ext, vec![(0, 8.0, 1.0)], "{beverage_type:?}");
        }
    }

    #[test]
    fn the_unlimited_assembly_keeps_authored_limiters_only() {
        // The cold-maintenance profile's path (de1app `onestep_cold`).
        let mut limited = step("limited", Pump::Pressure);
        limited.limiter = Some(Limiter {
            value: 3.0,
            range: 0.6,
        });
        let p = profile(vec![step("open", Pump::Pressure), limited]);
        let ext: Vec<(u8, f32, f32)> = p
            .assemble_without_default_flow_limit(FrameEncoding::V1)
            .unwrap()
            .extension_frames
            .iter()
            .map(|e| (e.index, e.max_flow_or_pressure, e.max_fop_range))
            .collect();
        assert_eq!(ext, vec![(1, 3.0, 0.6)]);
    }

    #[test]
    fn frame_packets_are_ordered_frames_then_extensions_then_tail() {
        let mut s = step("a", Pump::Pressure);
        s.limiter = Some(Limiter {
            value: 8.0,
            range: 0.5,
        });
        let assembled = profile(vec![s, step("b", Pump::Flow)]).assemble().unwrap();
        // 2 normal frames + 1 extension frame + 1 tail
        assert_eq!(assembled.frame_packets().len(), 4);
        assert_eq!(assembled.header_packet().len(), SHOT_HEADER_LEN);
    }

    #[test]
    fn an_empty_profile_is_rejected() {
        assert_eq!(profile(vec![]).assemble(), Err(DomainError::NoSteps));
    }

    #[test]
    fn a_profile_with_too_many_steps_is_rejected() {
        let steps = (0..33).map(|_| step("x", Pump::Pressure)).collect();
        assert_eq!(
            profile(steps).assemble(),
            Err(DomainError::TooManySteps { count: 33 })
        );
    }

    // ── Profile gaps ─────────────────────────────────────────────────────

    #[test]
    fn every_exit_metric_compare_pair_maps_to_the_right_flag_bits() {
        // `metric` decides `DC_CompF` (true = flow); `compare` decides `DC_GT`
        // (true = `>`). `DoCompare` is always set when an exit is present.
        for (metric, expect_compare_flow) in
            [(ExitMetric::Flow, true), (ExitMetric::Pressure, false)]
        {
            for (compare, expect_greater) in [(Compare::Over, true), (Compare::Under, false)] {
                let mut s = step("pour", Pump::Pressure);
                s.exit = Some(ExitCondition {
                    metric,
                    compare,
                    threshold: 1.0,
                });
                let frame = profile(vec![s]).assemble().unwrap().frames.remove(0);
                assert!(
                    frame.flags.do_compare,
                    "DoCompare must be set whenever an exit is present"
                );
                assert_eq!(
                    frame.flags.compare_flow, expect_compare_flow,
                    "{metric:?} should yield compare_flow={expect_compare_flow}"
                );
                assert_eq!(
                    frame.flags.compare_greater, expect_greater,
                    "{compare:?} should yield compare_greater={expect_greater}"
                );
            }
        }
    }

    #[test]
    fn a_pressure_step_with_a_limiter_carries_a_flow_limit() {
        // Per the legacy semantic: a profile step's limiter caps the *other*
        // quantity from `pump`. A pressure-priority step is limited by flow.
        let mut s = step("pressurized", Pump::Pressure);
        s.limiter = Some(Limiter {
            value: 3.5,
            range: 0.2,
        });
        let assembled = profile(vec![s]).assemble().unwrap();
        assert_eq!(assembled.extension_frames.len(), 1);
        assert_eq!(assembled.extension_frames[0].max_flow_or_pressure, 3.5);
        assert!(
            !assembled.frames[0].flags.flow_priority,
            "the step itself stays pressure-priority"
        );
    }

    #[test]
    fn a_flow_step_with_a_limiter_carries_a_pressure_limit() {
        // Symmetric to the pressure case: a flow-priority step's limiter is
        // a pressure ceiling.
        let mut s = step("flowing", Pump::Flow);
        s.limiter = Some(Limiter {
            value: 9.5,
            range: 0.3,
        });
        let assembled = profile(vec![s]).assemble().unwrap();
        assert_eq!(assembled.extension_frames.len(), 1);
        assert_eq!(assembled.extension_frames[0].max_flow_or_pressure, 9.5);
        assert!(assembled.frames[0].flags.flow_priority);
    }

    #[test]
    fn every_normal_frame_has_ignore_limit_set() {
        // Mirrors the legacy `de1_packed_shot` which sets `IgnoreLimit`
        // unconditionally (`binary.tcl:914`). Pinning this prevents a future
        // refactor from accidentally dropping the bit.
        let assembled = profile(vec![
            step("a", Pump::Pressure),
            step("b", Pump::Flow),
            step("c", Pump::Pressure),
        ])
        .assemble()
        .unwrap();
        for frame in &assembled.frames {
            assert!(
                frame.flags.ignore_limit,
                "IgnoreLimit must be set on every normal frame"
            );
        }
    }

    #[test]
    fn a_twenty_step_profile_assembles_and_a_21st_step_is_rejected() {
        // de1app vars.tcl / pyDE1 `_MAX_SHOT_FRAMES = 20`. The tail's
        // FrameToWrite (= the step count) stays below the extension marker 32.
        let steps = (0..20).map(|_| step("x", Pump::Pressure)).collect();
        let assembled = profile(steps).assemble().unwrap();
        assert_eq!(assembled.header.frame_count, 20);
        assert_eq!(assembled.tail.frame_count, 20);
        assert_eq!(assembled.frames.len(), 20);
        for (i, frame) in assembled.frames.iter().enumerate() {
            assert_eq!(frame.index as usize, i);
        }
        let steps = (0..21).map(|_| step("x", Pump::Pressure)).collect();
        assert_eq!(
            profile(steps).assemble(),
            Err(DomainError::TooManySteps { count: 21 })
        );
    }

    #[test]
    fn frame_packets_byte_order_is_frames_then_extensions_then_tail() {
        // Two steps, both with limiters → 2 frames + 2 extensions + 1 tail.
        // Assert the first byte of each packet to pin the order:
        // bytes 0,1 are the two frame indices (0, 1); bytes 2,3 are the
        // extension indices on the wire (32, 33); byte 4 is the tail's
        // FrameToWrite (== frame_count == 2).
        let mut a = step("a", Pump::Pressure);
        a.limiter = Some(Limiter {
            value: 8.0,
            range: 0.5,
        });
        let mut b = step("b", Pump::Flow);
        b.limiter = Some(Limiter {
            value: 9.0,
            range: 0.5,
        });
        let assembled = profile(vec![a, b]).assemble().unwrap();
        let packets = assembled.frame_packets();
        assert_eq!(packets.len(), 5);
        assert_eq!(packets[0][0], 0, "normal frame 0 first");
        assert_eq!(packets[1][0], 1, "normal frame 1 second");
        assert_eq!(packets[2][0], 32, "extension index 0 (= +32) third");
        assert_eq!(packets[3][0], 33, "extension index 1 (= +32) fourth");
        assert_eq!(packets[4][0], 2, "tail's FrameToWrite == frame_count last");
    }

    #[test]
    fn a_profile_round_trips_through_json_and_assembles() {
        // The bridge serializes a profile to JSON and deserializes it back;
        // pin that round-trip and then confirm the result still assembles
        // identically.
        let original = profile(vec![step("a", Pump::Pressure), step("b", Pump::Flow)]);
        let json = serde_json::to_string(&original).unwrap();
        let restored: Profile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.assemble(), original.assemble());
    }
}
