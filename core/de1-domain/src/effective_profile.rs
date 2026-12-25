//! The **effective** profile: a library [`CremaProfile`] with the user's
//! per-shot Quick Controls overrides ([`CupChanges`]) applied — the one
//! profile a shell may upload to the DE1, and the one its fingerprint hashes.
//!
//! The overrides never edit the saved profile (Decenza keeps its temperature
//! override beside the profile the same way); they live in the shell's Quick
//! Controls state and are applied here, at upload time, by one rule both shells
//! share:
//!
//! - **Brew temperature** is an *absolute* target `T`. The anchor `A` is the
//!   first step's temperature ([`brew_temp_anchor`]; de1app's
//!   `espresso_temperature` for an advanced profile), never the free-standing
//!   top-level `brew_temp`, which old saves let drift from the steps. Every
//!   step's temperature moves by `T − A`, so the profile's temperature shape
//!   is kept (de1app `change_espresso_temperature`, reaprime
//!   `Profile.adjustTemperature`, Decenza `framesShiftedToTemperature`). `T` is
//!   clamped into [`brew_temp_range`], so no step leaves the core's
//!   temperature bounds or drops below [`STEP_FLOOR_C`]; a `T` of 0 or outside
//!   the bounds is refused. The top-level `brew_temp` is derived from the
//!   first step ([`with_derived_brew_temp`]) so every surface shows the anchor.
//! - **Pre-infusion** is the total time, seconds, of the profile's leading
//!   pre-infusion segments (the first `preinfuse_step_count`). An override
//!   rescales those segments' times proportionally to reach the new total —
//!   see [`apply_preinfusion`]. A profile with no pre-infusion segments has
//!   nothing to rescale, so the override is dropped.
//! - **Dose / yield** replace the profile's own values.
//!
//! [`normalize_cup_changes`] is the override lifecycle: it clamps the brew
//! temperature and drops every value that equals the profile's own (an override
//! dialled back to the anchor is no override). Both shells store only the
//! normalized overrides, so "dialled back to the profile" and "never touched"
//! are the same state with the same fingerprint.

use crate::crema_profile::{CremaProfile, ProfileSegment};
use crate::profile_bounds::{
    MAX_FRAME_SECONDS, MAX_TEMPERATURE_C, MIN_BREW_TEMPERATURE_C, MIN_TEMPERATURE_C,
};
use crate::yield_target::{YieldMode, YieldTarget, resolve_yield_g};
use typeshare::typeshare;

/// Two override values closer than this are the same value (half the 0.1
/// resolution every Quick Controls stepper uses).
const SAME_VALUE_EPSILON: f32 = 0.05;

/// The lowest temperature a shift may move a heated step to, °C: a step's
/// 0 °C means "heater off", so a brew-temperature change never turns a heated
/// step off (a profile authored with a lower step is not shifted down at all).
pub const STEP_FLOOR_C: f32 = 1.0;

/// The pre-infusion dial's default top, seconds — both shells' stepper
/// maximum. A profile whose own pre-infusion is longer raises it
/// ([`preinfusion_dial`]).
pub const PREINFUSION_DIAL_MAX_S: f32 = 30.0;

/// This cup's one-off changes (settings-layering §2.3; `BrewOverrides` before
/// #659): absolute values, each optional (absent = the level below's own
/// value). They last until the cup ends (`de1-app`'s cup state) and never
/// edit the saved profile. The JSON shape the shells already pass to the
/// fingerprint (`{dose, yield, brewTemp, preinf, ratio}`).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupChanges {
    /// Dose, grams.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose: Option<f32>,
    /// Yield target, grams.
    #[serde(rename = "yield", skip_serializing_if = "Option::is_none")]
    pub yield_g: Option<f32>,
    /// Absolute brew temperature, °C — every step is shifted by the
    /// difference from the profile's anchor ([`brew_temp_anchor`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew_temp: Option<f32>,
    /// Total pre-infusion time, seconds, across the leading pre-infusion
    /// segments ([`preinfusion_seconds`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preinf: Option<f32>,
    /// Yield as a ratio, the `x` of 1:x (#658): the yield is dose × ratio,
    /// so it follows the dose. Never with [`yield_g`](Self::yield_g): setting
    /// one ([`set_yield_override`], [`set_ratio_override`]) clears the other,
    /// and a JSON with both keeps the yield ([`normalize_cup_changes`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f32>,
}

impl CupChanges {
    /// `true` when no field is set — the profile runs as saved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dose.is_none()
            && self.yield_g.is_none()
            && self.brew_temp.is_none()
            && self.preinf.is_none()
            && self.ratio.is_none()
    }

    /// These, and what they don't set from `under`. The yield and the ratio
    /// are one value.
    #[must_use]
    pub fn over(&self, under: &Self) -> Self {
        let (yield_g, ratio) = if self.yield_target().is_some() {
            (self.yield_g, self.ratio)
        } else {
            (under.yield_g, under.ratio)
        };
        Self {
            dose: self.dose.or(under.dose),
            yield_g,
            ratio,
            brew_temp: self.brew_temp.or(under.brew_temp),
            preinf: self.preinf.or(under.preinf),
        }
    }

    /// The yield target these overrides set, if any: the yield in grams, else
    /// the ratio (a JSON with both keeps the yield).
    #[must_use]
    pub fn yield_target(&self) -> Option<YieldTarget> {
        self.yield_g
            .map(YieldTarget::Grams)
            .or(self.ratio.map(YieldTarget::Ratio))
    }
}

/// `qc` with the yield override set to `g` grams (`None` clears it), and the
/// ratio override cleared: one yield target at a time.
#[must_use]
pub fn set_yield_override(qc: &CupChanges, g: Option<f32>) -> CupChanges {
    CupChanges {
        yield_g: g,
        ratio: None,
        ..*qc
    }
}

/// `qc` with the ratio override set to `x` (1:x; `None` clears it), and the
/// yield override cleared: one yield target at a time.
#[must_use]
pub fn set_ratio_override(qc: &CupChanges, x: Option<f32>) -> CupChanges {
    CupChanges {
        ratio: x,
        yield_g: None,
        ..*qc
    }
}

/// The yield a profile and its (normalized) overrides resolve to, grams: the
/// override's target, else the profile's own, at the override's dose, else
/// the profile's; the profile's `yield_out` when a ratio has no dose
/// ([`resolve_yield_g`]). `dose_lock` replaces the dose (a running shot's,
/// frozen at its start).
#[must_use]
pub fn resolved_yield_g(profile: &CremaProfile, qc: &CupChanges, dose_lock: Option<f32>) -> f32 {
    let target = qc
        .yield_target()
        .unwrap_or_else(|| profile.own_yield_target());
    let dose = dose_lock.or(qc.dose).unwrap_or(profile.dose);
    resolve_yield_g(target, Some(dose), profile.yield_out)
}

/// The brew-temperature dial's range for one profile, °C (inclusive).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrewTempRange {
    /// Lowest absolute brew temperature the dial may reach.
    pub min: f32,
    /// Highest absolute brew temperature the dial may reach.
    pub max: f32,
    /// The profile's own brew temperature (the anchor the shift is
    /// measured from) — the dial's "from profile" reference.
    pub anchor: f32,
}

/// The temperature an absolute brew-temp override is measured from: the
/// first step's temperature (de1app `espresso_temperature` for an advanced
/// shot, Decenza `espressoTemperature`). Never the top-level `brew_temp`: old
/// blank profiles carry 93 over 92 °C steps, and older editors and Save preset
/// changed it without moving the steps. A profile without steps (or a
/// non-finite first temperature) falls back to 92 °C — there is nothing to
/// shift.
#[must_use]
pub fn brew_temp_anchor(profile: &CremaProfile) -> f32 {
    profile
        .segments
        .first()
        .map(|s| s.temp)
        .filter(|t| t.is_finite())
        .unwrap_or(92.0)
}

/// `profile` with its top-level `brew_temp` set to the anchor (the first
/// step's temperature), so the cards, the dial and the editors all show the
/// temperature the profile actually starts at. Shells apply it on load and
/// save; [`crate::from_wire`] and [`effective_crema_profile`] produce it.
#[must_use]
pub fn with_derived_brew_temp(mut profile: CremaProfile) -> CremaProfile {
    profile.brew_temp = brew_temp_anchor(&profile);
    profile
}

/// The brew-temperature dial's range for `profile`: every absolute target in
/// it shifts every step by `T − anchor` without any step leaving
/// [`STEP_FLOOR_C`]..=[`MAX_TEMPERATURE_C`], with the low end no lower than
/// [`MIN_BREW_TEMPERATURE_C`] (the dial's minimum brew temperature) and the
/// high end inside the core's bounds. The anchor is always in the range (no
/// shift is always allowed, even for a profile authored outside the bounds).
#[must_use]
pub fn brew_temp_range(profile: &CremaProfile) -> BrewTempRange {
    let anchor = brew_temp_anchor(profile);
    let temps = profile
        .segments
        .iter()
        .map(|s| s.temp)
        .filter(|t| t.is_finite());
    let (lo, hi) = temps.fold((None::<f32>, None::<f32>), |(lo, hi), t| {
        (
            Some(lo.map_or(t, |l: f32| l.min(t))),
            Some(hi.map_or(t, |h: f32| h.max(t))),
        )
    });
    // No steps: nothing to push out of bounds, so the bounds themselves.
    let min = lo
        .map_or(STEP_FLOOR_C, |lo| anchor + (STEP_FLOOR_C - lo))
        .max(MIN_BREW_TEMPERATURE_C);
    let max = hi
        .map_or(MAX_TEMPERATURE_C, |hi| anchor + (MAX_TEMPERATURE_C - hi))
        .min(MAX_TEMPERATURE_C);
    BrewTempRange {
        min: min.min(anchor),
        max: max.max(anchor),
        anchor,
    }
}

/// How many leading segments are pre-infusion: the profile's
/// `preinfuse_step_count`, capped at its segment count.
fn preinfusion_segment_count(profile: &CremaProfile) -> usize {
    usize::from(profile.preinfuse_step_count).min(profile.segments.len())
}

/// The profile's pre-infusion time, seconds: the total time of its leading
/// pre-infusion segments (0 when it has none), to 0.1 s. The Quick Controls
/// pre-infusion dial's seed on both shells.
#[must_use]
pub fn preinfusion_seconds(profile: &CremaProfile) -> f32 {
    let n = preinfusion_segment_count(profile);
    let total: f32 = profile.segments[..n]
        .iter()
        .map(|s| finite_non_negative(s.time))
        .sum();
    // `+ 0.0` turns the empty sum's -0.0 into 0.0 (a "-0 s" on screen).
    round_tenth(total) + 0.0
}

/// The pre-infusion dial for one profile: its range, the profile's own
/// seconds ([`preinfusion_seconds`]) and whether it can be dialled at all.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreinfusionDial {
    /// Lowest pre-infusion, seconds (0 = off).
    pub min: f32,
    /// Highest pre-infusion, seconds: the stepper's [`PREINFUSION_DIAL_MAX_S`],
    /// raised to the profile's own value when that is longer.
    pub max: f32,
    /// The profile's own pre-infusion seconds — the dial's seed.
    pub seconds: f32,
    /// `false` for a profile with no pre-infusion segment: there is nothing
    /// to rescale, so the shells disable the dial and say why.
    pub adjustable: bool,
}

/// The pre-infusion dial for `profile` — see [`PreinfusionDial`]. Its range
/// always contains the profile's own value.
#[must_use]
pub fn preinfusion_dial(profile: &CremaProfile) -> PreinfusionDial {
    let n = preinfusion_segment_count(profile);
    let seconds = preinfusion_seconds(profile);
    #[allow(clippy::cast_precision_loss)]
    let ceiling = MAX_FRAME_SECONDS * n as f32;
    PreinfusionDial {
        min: 0.0,
        max: PREINFUSION_DIAL_MAX_S.max(seconds.ceil()).min(ceiling),
        seconds,
        adjustable: n > 0,
    }
}

fn finite_non_negative(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn round_tenth(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < SAME_VALUE_EPSILON
}

/// The highest grams yield a cup may hold: the profile editor's top, a
/// sanity bound only. A grams target is the grams the user has, whatever
/// the dose (X15); the Quick Controls' 150 g limits only what its stepper
/// offers, never an existing target.
#[must_use]
pub fn cup_yield_max_g() -> f32 {
    crate::bounds::profile_editor_bounds().yield_g.max
}

/// The override lifecycle rule (Decenza `applyTemperatureOverride`): clamp the
/// brew temperature into [`brew_temp_range`] and pre-infusion into what the
/// leading segments can hold, drop non-finite or non-positive values, and drop
/// every value equal to the profile's own (an override dialled back to the
/// anchor is cleared). The result is what a shell stores and passes on.
#[must_use]
pub fn normalize_cup_changes(profile: &CremaProfile, qc: &CupChanges) -> CupChanges {
    let range = brew_temp_range(profile);
    // A target of 0 or outside the core's bounds is refused (it is no brew
    // temperature: a model default, a corrupt value), never clamped into a
    // shift.
    let brew_temp = qc
        .brew_temp
        .filter(|t| t.is_finite() && *t > MIN_TEMPERATURE_C && *t <= MAX_TEMPERATURE_C)
        .map(|t| t.clamp(range.min, range.max))
        .filter(|t| !same(*t, range.anchor));

    let n = preinfusion_segment_count(profile);
    #[allow(clippy::cast_precision_loss)]
    let preinf_max = MAX_FRAME_SECONDS * n as f32;
    let preinf = qc
        .preinf
        .filter(|p| n > 0 && p.is_finite())
        .map(|p| round_tenth(p.clamp(0.0, preinf_max)))
        .filter(|p| !same(*p, preinfusion_seconds(profile)));

    // Dose and yield land inside the Quick-Controls ranges (F8): the dose
    // stepper's, and for the yield what the yield or ratio stepper reaches;
    // a yield of 0 keeps its meaning (no weight target).
    let q = crate::bounds::quick_control_bounds();
    let dose = qc
        .dose
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| q.dose_g.clamp_or(d, d));
    // A grams yield is the user's grams, whatever the dose (X15): only a
    // sanity bound above, never the stepper's 150 g.
    let top = cup_yield_max_g();
    let yield_g = qc
        .yield_g
        .filter(|y| y.is_finite() && *y >= 0.0)
        .map(|y| {
            if y == 0.0 {
                y
            } else {
                y.clamp(q.override_yield_g.min, top)
            }
        })
        // Equal to a grams profile's own yield: no change. A ratio profile's
        // yield follows the dose, so a fixed yield there is a change.
        .filter(|y| !(profile.yield_mode.is_grams() && same(*y, profile.yield_out)));
    // A ratio: finite and positive. Never with a yield: a JSON with both
    // keeps the yield (dual-scale.md), even one dropped as the profile's own
    // (then the profile's grams apply). Only a yield that is no yield at all
    // (negative, non-finite) leaves the ratio.
    let ratio = qc
        .ratio
        .filter(|_| qc.yield_g.filter(|y| y.is_finite() && *y >= 0.0).is_none())
        .filter(|r| r.is_finite() && *r > 0.0);

    // "The profile's own" for the dose and a ratio is judged in grams, to the
    // 0.1 g step, at the effective dose (#658 review): a ratio within a
    // grams-sized tolerance of the profile's is still a different stop once
    // multiplied by the dose (1:2.049 at 30 g is 61.5 g, not 60.0 g), and so
    // is a dose a hair off the profile's under a ratio (18.04 g at 1:5 is
    // 90.2 g, not 90.0 g).
    let target = yield_g
        .map(YieldTarget::Grams)
        .or(ratio.map(YieldTarget::Ratio))
        .unwrap_or_else(|| profile.own_yield_target());
    let grams = |t: YieldTarget, d: f32| resolve_yield_g(t, Some(d), profile.yield_out);
    let dose = dose.filter(|d| {
        !(same(*d, profile.dose) && same(grams(target, *d), grams(target, profile.dose)))
    });
    let at = dose.unwrap_or(profile.dose);
    let ratio = ratio.filter(|r| {
        !(profile.yield_mode == YieldMode::Ratio
            && same(
                grams(YieldTarget::Ratio(*r), at),
                grams(profile.own_yield_target(), at),
            ))
    });

    CupChanges {
        dose,
        yield_g,
        brew_temp,
        preinf,
        ratio,
    }
}

/// Rescale the leading `n` segments' times so they total `target` seconds:
/// proportionally to their current times (the shape of the pre-infusion is
/// kept), or split equally when they currently total 0. Times go to 0.1 s and
/// the rounding remainder lands on the last leading segment, so the total is
/// exact.
fn apply_preinfusion(segments: &mut [ProfileSegment], n: usize, target: f32) {
    let leading = &mut segments[..n];
    let Some(last) = leading.len().checked_sub(1) else {
        return;
    };
    let current: f32 = leading.iter().map(|s| finite_non_negative(s.time)).sum();
    let mut assigned = 0.0;
    for (i, seg) in leading.iter_mut().enumerate() {
        if i == last {
            seg.time = round_tenth((target - assigned).max(0.0));
        } else {
            #[allow(clippy::cast_precision_loss)]
            let share = if current > 0.0 {
                finite_non_negative(seg.time) / current
            } else {
                1.0 / n as f32
            };
            seg.time = round_tenth(target * share);
            assigned += seg.time;
        }
    }
}

/// The profile to upload: `profile` with the normalized `qc` applied (see the
/// module docs) and its `brew_temp` derived from the first step. With no
/// overrides it is `profile` with only that derivation, so its bytes match the
/// saved profile's. The editors' "Brew temp" field uses it too
/// (`{brewTemp}` only) — Decenza's `applyTemperatureToProfile`.
#[must_use]
pub fn effective_crema_profile(profile: &CremaProfile, qc: &CupChanges) -> CremaProfile {
    let qc = normalize_cup_changes(profile, qc);
    let mut effective = profile.clone();
    if let Some(target) = qc.brew_temp {
        let delta = target - brew_temp_anchor(profile);
        for seg in &mut effective.segments {
            // Clamped after the shift: the range keeps every step inside the
            // bounds, and this removes the float noise at its ends.
            seg.temp = (seg.temp + delta).clamp(MIN_TEMPERATURE_C, MAX_TEMPERATURE_C);
        }
    }
    let mut effective = with_derived_brew_temp(effective);
    if let Some(preinf) = qc.preinf {
        let n = preinfusion_segment_count(profile);
        apply_preinfusion(&mut effective.segments, n, preinf);
    }
    if let Some(dose) = qc.dose {
        effective.dose = dose;
    }
    // The yield in grams (#658): the override's, else the profile's own,
    // resolved at the effective dose; the mode that set it rides along for
    // the shot record. A grams profile with no yield override is untouched,
    // so its bytes match the saved profile's.
    let target = qc
        .yield_target()
        .unwrap_or_else(|| profile.own_yield_target());
    effective.yield_out = resolved_yield_g(profile, &qc, None);
    match target {
        YieldTarget::Grams(_) => {
            effective.yield_mode = YieldMode::Grams;
            effective.target_ratio = 0.0;
        }
        YieldTarget::Ratio(r) => {
            effective.yield_mode = YieldMode::Ratio;
            effective.target_ratio = r;
        }
    }
    effective
}

/// The fingerprint of the effective profile — the hash of what
/// [`effective_crema_profile`] uploads, so it matches the bytes by
/// construction. The one fingerprint both shells compare against what the
/// DE1 holds.
///
/// # Errors
///
/// The serialisation error string (unreachable for a well-formed profile).
pub fn effective_profile_fingerprint(
    profile: &CremaProfile,
    qc: &CupChanges,
) -> Result<String, String> {
    let effective = effective_crema_profile(profile, qc);
    let json = serde_json::to_string(&effective).map_err(|e| e.to_string())?;
    crate::profile_fingerprint(&json, None)
}

// ── JSON facades (the FFI / wasm boundary) ──────────────────────────────────

fn parse_profile(profile_json: &str) -> Result<CremaProfile, String> {
    serde_json::from_str(profile_json).map_err(|e| e.to_string())
}

/// Parse a [`CupChanges`] JSON; empty / `null` = no overrides.
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn parse_cup_changes(qc_json: Option<&str>) -> Result<CupChanges, String> {
    match qc_json.map(str::trim) {
        None | Some("" | "null") => Ok(CupChanges::default()),
        Some(s) => serde_json::from_str(s).map_err(|e| e.to_string()),
    }
}

/// JSON facade for [`effective_crema_profile`]: a [`CremaProfile`] JSON and an
/// optional [`CupChanges`] JSON in, the effective [`CremaProfile`] JSON out.
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn effective_crema_profile_json(
    profile_json: &str,
    qc_json: Option<&str>,
) -> Result<String, String> {
    let p = parse_profile(profile_json)?;
    let qc = parse_cup_changes(qc_json)?;
    serde_json::to_string(&effective_crema_profile(&p, &qc)).map_err(|e| e.to_string())
}

/// JSON facade for [`effective_profile_fingerprint`].
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn effective_profile_fingerprint_json(
    profile_json: &str,
    qc_json: Option<&str>,
) -> Result<String, String> {
    let p = parse_profile(profile_json)?;
    let qc = parse_cup_changes(qc_json)?;
    effective_profile_fingerprint(&p, &qc)
}

/// JSON facade for [`normalize_cup_changes`].
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn normalize_cup_changes_json(
    profile_json: &str,
    qc_json: Option<&str>,
) -> Result<String, String> {
    let p = parse_profile(profile_json)?;
    let qc = parse_cup_changes(qc_json)?;
    serde_json::to_string(&normalize_cup_changes(&p, &qc)).map_err(|e| e.to_string())
}

/// JSON facade for [`brew_temp_range`]: a [`BrewTempRange`] JSON.
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn brew_temp_range_json(profile_json: &str) -> Result<String, String> {
    let p = parse_profile(profile_json)?;
    serde_json::to_string(&brew_temp_range(&p)).map_err(|e| e.to_string())
}

/// JSON facade for [`with_derived_brew_temp`]: a [`CremaProfile`] JSON in, the
/// same profile with its `brewTemp` set to the first step's temperature out.
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn with_derived_brew_temp_json(profile_json: &str) -> Result<String, String> {
    let p = parse_profile(profile_json)?;
    serde_json::to_string(&with_derived_brew_temp(p)).map_err(|e| e.to_string())
}

/// JSON facade for [`preinfusion_dial`]: a [`PreinfusionDial`] JSON.
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn preinfusion_dial_json(profile_json: &str) -> Result<String, String> {
    let p = parse_profile(profile_json)?;
    serde_json::to_string(&preinfusion_dial(&p)).map_err(|e| e.to_string())
}

/// JSON facade for [`preinfusion_seconds`].
///
/// # Errors
///
/// The JSON error string on malformed input.
pub fn preinfusion_seconds_json(profile_json: &str) -> Result<f32, String> {
    parse_profile(profile_json).map(|p| preinfusion_seconds(&p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crema_profile::{BrewDefaults, blank_profile, default_segments, to_wire};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// A three-step declining-temperature profile: 94 / 90 / 88 °C (anchored
    /// on its first step, 94), one 6 s pre-infusion segment.
    fn declining() -> CremaProfile {
        let mut p = blank_profile(&BrewDefaults::default());
        p.segments.truncate(3);
        for (seg, t) in p.segments.iter_mut().zip([94.0, 90.0, 88.0]) {
            seg.temp = t;
        }
        p.segments[0].time = 6.0;
        p.brew_temp = 94.0;
        p.preinfuse_step_count = 1;
        p
    }

    fn temps(p: &CremaProfile) -> Vec<f32> {
        p.segments.iter().map(|s| s.temp).collect()
    }

    /// AC-F6.1: the absolute target shifts every step by `T − A` — 94/90/88
    /// shown as 91, dialled to 93 (+2) → 96/92/90.
    #[test]
    fn f6_1_brew_temp_shifts_every_step_by_the_delta() {
        let p = declining();
        // 94/90/88, anchored on 94: dialled to 96 (+2) → 96/92/90.
        let qc = CupChanges {
            brew_temp: Some(96.0),
            ..CupChanges::default()
        };
        let e = effective_crema_profile(&p, &qc);
        assert_eq!(temps(&e), vec![96.0, 92.0, 90.0]);
        assert!(close(e.brew_temp, 96.0));
        // The wire steps carry the shift (the bytes the DE1 runs).
        let wire: Vec<f32> = to_wire(&e).steps.iter().map(|s| s.temperature_c).collect();
        assert_eq!(wire, vec![96.0, 92.0, 90.0]);
        // A downward dial moves them down by the same delta.
        let down = effective_crema_profile(
            &p,
            &CupChanges {
                brew_temp: Some(92.5),
                ..CupChanges::default()
            },
        );
        assert_eq!(temps(&down), vec![92.5, 88.5, 86.5]);
    }

    /// AC-F6.2: the range keeps every step inside the core bounds, and the
    /// core clamps a value outside it at both ends.
    #[test]
    fn f6_2_brew_temp_range_is_enforced_at_both_ends() {
        let p = declining();
        let r = brew_temp_range(&p);
        // Highest step 94 may rise 6 to 100 → 94 + 6; the low end stops at the
        // dial's minimum brew temperature, 80.
        assert!(close(r.max, 100.0), "max {}", r.max);
        assert!(close(r.min, MIN_BREW_TEMPERATURE_C), "min {}", r.min);
        assert!(close(r.anchor, 94.0));

        let high = effective_crema_profile(
            &p,
            &CupChanges {
                brew_temp: Some(100.0),
                ..CupChanges::default()
            },
        );
        assert_eq!(temps(&high), vec![100.0, 96.0, 94.0]);
        assert!(temps(&high).iter().all(|t| *t <= MAX_TEMPERATURE_C));

        // Inside the core's bounds but below the range: clamped.
        let low = effective_crema_profile(
            &p,
            &CupChanges {
                brew_temp: Some(3.0),
                ..CupChanges::default()
            },
        );
        assert_eq!(temps(&low), vec![80.0, 76.0, 74.0]);
        assert!(temps(&low).iter().all(|t| *t >= STEP_FLOOR_C));
        let n = normalize_cup_changes(
            &p,
            &CupChanges {
                brew_temp: Some(3.0),
                ..CupChanges::default()
            },
        );
        assert_eq!(n.brew_temp, Some(80.0));
    }

    /// A brew temperature of 0 or outside the core's bounds is refused, never
    /// clamped into a shift: no step is ever moved to 0 °C.
    #[test]
    fn a_brew_temp_of_zero_or_out_of_bounds_is_refused() {
        let p = declining();
        for bad in [0.0, -20.0, 100.5, 150.0, f32::NAN, f32::INFINITY] {
            let qc = CupChanges {
                brew_temp: Some(bad),
                ..CupChanges::default()
            };
            assert_eq!(normalize_cup_changes(&p, &qc).brew_temp, None, "{bad}");
            assert_eq!(
                temps(&effective_crema_profile(&p, &qc)),
                vec![94.0, 90.0, 88.0]
            );
        }
    }

    /// The range's ends stay inside the core's bounds: a profile with a 0 °C
    /// step (heater off, like "Steam only") does not offer 192 °C.
    #[test]
    fn the_range_ends_stay_inside_the_core_bounds() {
        let mut p = declining();
        for seg in &mut p.segments {
            seg.temp = 0.0;
        }
        p.segments[0].temp = 92.0;
        let r = brew_temp_range(&p);
        assert!(r.max <= MAX_TEMPERATURE_C, "{r:?}");
        assert!(r.min >= MIN_TEMPERATURE_C, "{r:?}");
        // The 0 °C steps can't go lower: the dial can't go down at all.
        assert!(close(r.min, 92.0), "{r:?}");
        // Every builtin's range is inside the bounds (or just the anchor).
        for wire in crate::builtin_profiles() {
            let p = crate::from_wire(wire);
            let r = brew_temp_range(&p);
            assert!(r.min <= r.anchor && r.anchor <= r.max, "{}: {r:?}", p.name);
            assert!(
                r.max <= MAX_TEMPERATURE_C.max(r.anchor),
                "{}: {r:?}",
                p.name
            );
            assert!(r.min >= MIN_TEMPERATURE_C, "{}: {r:?}", p.name);
            // Shifting to either end keeps every step in bounds, exactly (an
            // end at the anchor is no shift: the profile as authored).
            for t in [r.min, r.max].into_iter().filter(|t| !same(*t, r.anchor)) {
                let e = effective_crema_profile(
                    &p,
                    &CupChanges {
                        brew_temp: Some(t),
                        ..CupChanges::default()
                    },
                );
                assert!(
                    e.segments
                        .iter()
                        .all(|s| (MIN_TEMPERATURE_C..=MAX_TEMPERATURE_C).contains(&s.temp)),
                    "{}: {t}",
                    p.name
                );
            }
        }
    }

    #[test]
    fn the_range_always_contains_the_anchor() {
        // A profile authored above the bound: no upward room, the anchor stays
        // legal.
        let mut p = declining();
        p.segments[0].temp = 101.0;
        let r = brew_temp_range(&p);
        assert!(close(r.anchor, 101.0));
        assert!(close(r.max, 101.0));
        assert!(r.min <= 101.0);
    }

    /// P1: the anchor is the first step, never the free-standing top-level
    /// `brew_temp` (old blank profiles carry 93 over 92 °C steps).
    #[test]
    fn a_stale_top_level_brew_temp_is_ignored() {
        let mut p = declining();
        for seg in &mut p.segments {
            seg.temp = 92.0;
        }
        p.brew_temp = 93.0;
        assert!(close(brew_temp_anchor(&p), 92.0));
        assert!(close(brew_temp_range(&p).max, 100.0));
        assert!(close(with_derived_brew_temp(p.clone()).brew_temp, 92.0));
        // Dialling 95 brews at 95, not 94.
        let e = effective_crema_profile(
            &p,
            &CupChanges {
                brew_temp: Some(95.0),
                ..CupChanges::default()
            },
        );
        assert_eq!(temps(&e), vec![95.0, 95.0, 95.0]);
        // And no override still derives the display value from the steps.
        assert!(close(
            effective_crema_profile(&p, &CupChanges::default()).brew_temp,
            92.0
        ));
    }

    /// The editors' "Brew temp" field shifts every step through the core
    /// (Decenza `applyTemperatureToProfile`), keeping the shape.
    #[test]
    fn an_editor_brew_temp_change_shifts_every_step() {
        let p = declining();
        let edited = effective_crema_profile(
            &p,
            &CupChanges {
                brew_temp: Some(91.0),
                ..CupChanges::default()
            },
        );
        assert_eq!(temps(&edited), vec![91.0, 87.0, 85.0]);
        assert!(close(edited.brew_temp, 91.0));
        assert!(close(brew_temp_anchor(&edited), 91.0));
    }

    /// AC-F6.3 (core half): a pre-infusion override changes the uploaded
    /// frames, rescaling every leading pre-infusion segment.
    #[test]
    fn f6_3_preinfusion_rescales_the_leading_segments() {
        let mut p = declining();
        p.segments[0].time = 2.0;
        p.segments[1].time = 6.0;
        p.preinfuse_step_count = 2;
        assert!(close(preinfusion_seconds(&p), 8.0));
        let e = effective_crema_profile(
            &p,
            &CupChanges {
                preinf: Some(12.0),
                ..CupChanges::default()
            },
        );
        // 2:6 kept → 3 + 9; the third (pour) segment untouched.
        assert!(close(e.segments[0].time, 3.0));
        assert!(close(e.segments[1].time, 9.0));
        assert!(close(e.segments[2].time, p.segments[2].time));
        let wire = to_wire(&e);
        assert!(close(wire.steps[0].duration_seconds, 3.0));
        assert!(close(wire.steps[1].duration_seconds, 9.0));
        // Off: every leading segment to 0 s.
        let off = effective_crema_profile(
            &p,
            &CupChanges {
                preinf: Some(0.0),
                ..CupChanges::default()
            },
        );
        assert!(close(off.segments[0].time, 0.0) && close(off.segments[1].time, 0.0));
    }

    #[test]
    fn preinfusion_rounding_keeps_the_total_exact() {
        let mut p = declining();
        p.segments[0].time = 1.0;
        p.segments[1].time = 1.0;
        p.segments[2].time = 1.0;
        p.preinfuse_step_count = 3;
        let e = effective_crema_profile(
            &p,
            &CupChanges {
                preinf: Some(10.0),
                ..CupChanges::default()
            },
        );
        assert!(close(preinfusion_seconds(&e), 10.0));
        // Zero-length leading segments split the target equally.
        for s in &mut p.segments {
            s.time = 0.0;
        }
        let e = effective_crema_profile(
            &p,
            &CupChanges {
                preinf: Some(9.0),
                ..CupChanges::default()
            },
        );
        assert!(e.segments.iter().all(|s| close(s.time, 3.0)));
    }

    /// The pre-infusion dial's range always holds the profile's own value
    /// (37 / 45 / 80 s builtins), and a profile with no pre-infusion segment
    /// gets a disabled dial at 0 (not "-0").
    #[test]
    fn the_preinfusion_dial_holds_the_profiles_own_value() {
        for wire in crate::builtin_profiles() {
            let p = crate::from_wire(wire);
            let d = preinfusion_dial(&p);
            assert!(
                d.min <= d.seconds && d.seconds <= d.max,
                "{}: {d:?}",
                p.name
            );
            if d.adjustable {
                assert!(
                    d.max >= PREINFUSION_DIAL_MAX_S.min(d.max),
                    "{}: {d:?}",
                    p.name
                );
            } else {
                assert!(
                    d.seconds.to_bits() == 0.0_f32.to_bits(),
                    "{}: {d:?} is not +0",
                    p.name
                );
            }
        }
        let mut long = declining();
        long.segments[0].time = 45.0;
        let d = preinfusion_dial(&long);
        assert!(d.adjustable && close(d.max, 45.0) && close(d.seconds, 45.0));
        let mut none = declining();
        none.preinfuse_step_count = 0;
        let d = preinfusion_dial(&none);
        assert!(!d.adjustable);
        assert_eq!(d.seconds.to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_profile_without_preinfusion_ignores_the_override() {
        let mut p = declining();
        p.preinfuse_step_count = 0;
        assert!(close(preinfusion_seconds(&p), 0.0));
        let qc = CupChanges {
            preinf: Some(10.0),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &qc).preinf, None);
        assert_eq!(
            effective_crema_profile(&p, &qc),
            with_derived_brew_temp(p.clone())
        );
    }

    #[test]
    fn step_weights_survive_the_overrides() {
        let mut p = declining();
        p.segments[1].weight = Some(3.6);
        let e = effective_crema_profile(
            &p,
            &CupChanges {
                dose: Some(20.0),
                brew_temp: Some(93.0),
                preinf: Some(4.0),
                ..CupChanges::default()
            },
        );
        let weights: Vec<Option<f32>> = to_wire(&e).steps.iter().map(|s| s.weight).collect();
        assert_eq!(weights, vec![None, Some(3.6), None]);
    }

    #[test]
    fn dose_and_yield_replace_the_profile_values() {
        let p = declining();
        let e = effective_crema_profile(
            &p,
            &CupChanges {
                dose: Some(20.0),
                yield_g: Some(44.0),
                ..CupChanges::default()
            },
        );
        assert!(close(e.dose, 20.0) && close(e.yield_out, 44.0));
        assert_eq!(e.segments, p.segments);
    }

    /// AC-F6.5 (core half): an override equal to the profile's own value is
    /// cleared, so dialling back to the anchor is the same as never dialling.
    #[test]
    fn f6_5_overrides_at_the_anchor_are_cleared() {
        let p = declining();
        let at_anchor = CupChanges {
            ratio: None,
            dose: Some(p.dose),
            yield_g: Some(p.yield_out + 0.01),
            brew_temp: Some(94.0),
            preinf: Some(6.0),
        };
        let n = normalize_cup_changes(&p, &at_anchor);
        assert!(n.is_empty(), "{n:?}");
        assert_eq!(
            effective_crema_profile(&p, &at_anchor),
            with_derived_brew_temp(p.clone())
        );
        assert_eq!(
            effective_profile_fingerprint(&p, &at_anchor).unwrap(),
            effective_profile_fingerprint(&p, &CupChanges::default()).unwrap()
        );
        // Non-finite values are no override either.
        let junk = CupChanges {
            ratio: None,
            dose: Some(f32::NAN),
            yield_g: Some(-1.0),
            brew_temp: Some(f32::INFINITY),
            preinf: Some(f32::NAN),
        };
        assert!(normalize_cup_changes(&p, &junk).is_empty());
    }

    #[test]
    fn no_overrides_leave_the_profile_and_its_fingerprint_untouched() {
        let p = declining();
        assert_eq!(effective_crema_profile(&p, &CupChanges::default()), p);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(
            effective_profile_fingerprint(&p, &CupChanges::default()).unwrap(),
            crate::profile_fingerprint(&json, None).unwrap()
        );
    }

    /// AC-F6.3 (fingerprint half): the fingerprint is the hash of the bytes
    /// uploaded — each override that changes the frames changes it, and two
    /// override sets producing the same profile share it.
    #[test]
    fn the_fingerprint_follows_the_effective_bytes() {
        let p = declining();
        let base = effective_profile_fingerprint(&p, &CupChanges::default()).unwrap();
        for qc in [
            CupChanges {
                brew_temp: Some(96.0),
                ..CupChanges::default()
            },
            CupChanges {
                preinf: Some(9.0),
                ..CupChanges::default()
            },
            CupChanges {
                dose: Some(19.0),
                ..CupChanges::default()
            },
        ] {
            let fp = effective_profile_fingerprint(&p, &qc).unwrap();
            assert_ne!(fp, base, "{qc:?}");
            let effective = effective_crema_profile(&p, &qc);
            let json = serde_json::to_string(&effective).unwrap();
            assert_eq!(fp, crate::profile_fingerprint(&json, None).unwrap());
        }
        // 3 °C (below the range, inside the bounds) and the range's 80 °C min
        // upload the same bytes.
        let over = CupChanges {
            brew_temp: Some(3.0),
            ..CupChanges::default()
        };
        let at_max = CupChanges {
            brew_temp: Some(80.0),
            ..CupChanges::default()
        };
        assert_eq!(
            effective_profile_fingerprint(&p, &over).unwrap(),
            effective_profile_fingerprint(&p, &at_max).unwrap()
        );
    }

    #[test]
    fn overrides_clamp_dose_and_yield() {
        let p = crate::blank_profile(&crate::BrewDefaults::default());
        let qc = CupChanges {
            dose: Some(45.0),
            yield_g: Some(4_000.0),
            ..CupChanges::default()
        };
        let n = normalize_cup_changes(&p, &qc);
        // Yield: the user's grams, bounded only by the editor's top (X15; the
        // Quick Controls' 150 g limits what its stepper offers, #806 review).
        assert_eq!((n.dose, n.yield_g), (Some(30.0), Some(2_000.0)));
        let filter = CupChanges {
            yield_g: Some(400.0),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &filter).yield_g, Some(400.0));
        let ratio = CupChanges {
            yield_g: Some(100.0),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &ratio).yield_g, Some(100.0));
        let low = CupChanges {
            dose: Some(2.0),
            yield_g: Some(0.0),
            ..CupChanges::default()
        };
        let n = normalize_cup_changes(&p, &low);
        assert_eq!(n.dose, Some(5.0));
        assert_eq!(
            n.yield_g,
            Some(0.0),
            "a yield of 0 (no weight target) is kept"
        );
    }

    #[test]
    fn overrides_json_uses_the_shell_keys() {
        let qc = parse_cup_changes(Some(r#"{"dose":19,"yield":40,"brewTemp":93.5,"preinf":5}"#))
            .unwrap();
        assert_eq!(qc.dose, Some(19.0));
        assert_eq!(qc.yield_g, Some(40.0));
        assert_eq!(qc.brew_temp, Some(93.5));
        assert_eq!(qc.preinf, Some(5.0));
        assert!(parse_cup_changes(None).unwrap().is_empty());
        assert!(parse_cup_changes(Some("{}")).unwrap().is_empty());
        assert!(parse_cup_changes(Some("null")).unwrap().is_empty());
        // Absent fields stay absent on the way out.
        let out = serde_json::to_string(&CupChanges {
            brew_temp: Some(93.0),
            ..CupChanges::default()
        })
        .unwrap();
        assert_eq!(out, r#"{"brewTemp":93.0}"#);
    }

    #[test]
    fn json_facades_round_trip() {
        let p = declining();
        let pj = serde_json::to_string(&p).unwrap();
        let ej = effective_crema_profile_json(&pj, Some(r#"{"brewTemp":96}"#)).unwrap();
        let e: CremaProfile = serde_json::from_str(&ej).unwrap();
        assert_eq!(temps(&e), vec![96.0, 92.0, 90.0]);
        let r: BrewTempRange = serde_json::from_str(&brew_temp_range_json(&pj).unwrap()).unwrap();
        assert!(close(r.max, 100.0));
        let mut stale = p.clone();
        stale.brew_temp = 80.0;
        let derived: CremaProfile = serde_json::from_str(
            &with_derived_brew_temp_json(&serde_json::to_string(&stale).unwrap()).unwrap(),
        )
        .unwrap();
        assert!(close(derived.brew_temp, 94.0));
        let dial: PreinfusionDial =
            serde_json::from_str(&preinfusion_dial_json(&pj).unwrap()).unwrap();
        assert!(dial.adjustable && close(dial.seconds, 6.0));
        assert!(close(preinfusion_seconds_json(&pj).unwrap(), 6.0));
        let n: CupChanges = serde_json::from_str(
            &normalize_cup_changes_json(&pj, Some(r#"{"brewTemp":94}"#)).unwrap(),
        )
        .unwrap();
        assert!(n.is_empty());
        assert_eq!(
            effective_profile_fingerprint_json(&pj, None).unwrap(),
            effective_profile_fingerprint(&p, &CupChanges::default()).unwrap()
        );
        assert!(effective_crema_profile_json("{", None).is_err());
    }

    #[test]
    fn the_default_segments_have_one_preinfusion_segment() {
        let p = blank_profile(&BrewDefaults::default());
        assert_eq!(p.preinfuse_step_count, 1);
        // The default 8 s pre-infusion lives on the first segment only.
        assert!(close(preinfusion_seconds(&p), 8.0));
        assert!(close(default_segments()[0].time, 8.0));
    }

    // ── The yield in grams or as a ratio (#658) ──────────────────────────────

    fn ratio_profile(dose: f32, ratio: f32) -> CremaProfile {
        CremaProfile {
            dose,
            yield_mode: YieldMode::Ratio,
            target_ratio: ratio,
            ..blank_profile(&BrewDefaults::default())
        }
        .with_ratio_yield()
    }

    #[test]
    fn overrides_with_yield_and_ratio_keep_yield() {
        let p = blank_profile(&BrewDefaults::default());
        let qc: CupChanges = serde_json::from_str(r#"{"yield":40,"ratio":2.5}"#).unwrap();
        let n = normalize_cup_changes(&p, &qc);
        assert_eq!((n.yield_g, n.ratio), (Some(40.0), None));
        assert!(close(effective_crema_profile(&p, &qc).yield_out, 40.0));
    }

    #[test]
    fn set_ratio_override_clears_yield() {
        let qc = CupChanges {
            dose: Some(19.0),
            yield_g: Some(40.0),
            ..CupChanges::default()
        };
        let r = set_ratio_override(&qc, Some(2.2));
        assert_eq!((r.yield_g, r.ratio, r.dose), (None, Some(2.2), Some(19.0)));
        let y = set_yield_override(&r, Some(41.0));
        assert_eq!((y.yield_g, y.ratio, y.dose), (Some(41.0), None, Some(19.0)));
        assert!(!set_ratio_override(&r, None).is_empty(), "the dose stays");
    }

    #[test]
    fn a_ratio_override_resolves_at_the_override_dose() {
        let p = blank_profile(&BrewDefaults::default());
        let qc = CupChanges {
            dose: Some(18.6),
            ratio: Some(2.0),
            ..CupChanges::default()
        };
        let e = effective_crema_profile(&p, &qc);
        assert!(close(e.yield_out, 37.2));
        assert_eq!((e.yield_mode, e.target_ratio), (YieldMode::Ratio, 2.0));
        // Without a dose override, the profile's dose.
        let e = effective_crema_profile(&p, &set_ratio_override(&CupChanges::default(), Some(2.5)));
        assert!(close(e.yield_out, p.dose * 2.5));
    }

    #[test]
    fn a_ratio_profile_follows_the_dose_and_a_grams_override_fixes_it() {
        let p = ratio_profile(18.0, 2.0);
        assert!(close(
            effective_crema_profile(&p, &CupChanges::default()).yield_out,
            36.0
        ));
        let dose = CupChanges {
            dose: Some(20.0),
            ..CupChanges::default()
        };
        assert!(close(effective_crema_profile(&p, &dose).yield_out, 40.0));
        // A grams override equal to the ratio profile's yield is still a change:
        // it stops the yield following the dose.
        let fixed = CupChanges {
            dose: Some(20.0),
            yield_g: Some(36.0),
            ..CupChanges::default()
        };
        let e = effective_crema_profile(&p, &fixed);
        assert!(close(e.yield_out, 36.0));
        assert_eq!(e.yield_mode, YieldMode::Grams);
    }

    #[test]
    fn a_bad_or_unchanged_ratio_is_dropped() {
        let p = ratio_profile(18.0, 2.0);
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let qc = set_ratio_override(&CupChanges::default(), Some(bad));
            assert_eq!(normalize_cup_changes(&p, &qc).ratio, None, "{bad}");
        }
        let same = set_ratio_override(&CupChanges::default(), Some(2.0));
        assert_eq!(
            normalize_cup_changes(&p, &same).ratio,
            None,
            "the profile's own ratio"
        );
        // On a grams profile, any ratio is a change.
        let g = blank_profile(&BrewDefaults::default());
        assert_eq!(normalize_cup_changes(&g, &same).ratio, Some(2.0));
    }

    /// #735 review probe: a ratio a grams-sized step from the profile's own is
    /// still another stop (37.0 g → 37.8 g); it must not be dropped.
    #[test]
    fn a_ratio_near_the_profiles_own_is_kept_when_its_grams_differ() {
        let YieldTarget::Ratio(own) =
            crate::switch_yield_mode(YieldTarget::Grams(37.0), Some(18.0), 37.0)
        else {
            panic!("ratio");
        };
        let p = ratio_profile(18.0, own);
        assert!(close(p.yield_out, 37.0));
        let qc = set_ratio_override(&CupChanges::default(), Some(2.1));
        assert_eq!(normalize_cup_changes(&p, &qc).ratio, Some(2.1));
        assert!(close(effective_crema_profile(&p, &qc).yield_out, 37.8));
    }

    /// #735 review probe: at 30 g a 0.049 ratio step is 1.5 g of stop.
    #[test]
    fn a_ratio_near_the_profiles_own_is_judged_at_the_effective_dose() {
        let p = ratio_profile(18.0, 2.0);
        let qc = CupChanges {
            dose: Some(30.0),
            ratio: Some(2.049),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &qc).ratio, Some(2.049));
        assert!(close(effective_crema_profile(&p, &qc).yield_out, 61.5));
        // The same ratio exactly is no change.
        let own = CupChanges {
            dose: Some(30.0),
            ratio: Some(2.0),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &own).ratio, None);
        assert!(close(effective_crema_profile(&p, &own).yield_out, 60.0));
    }

    /// The ratio is judged at the effective dose, not the profile's: 1:1.996
    /// is 36.0 g at the profile's 18 g, but 59.9 g against 60.0 g at a dialled
    /// 30 g, so it is kept.
    #[test]
    fn a_ratio_is_judged_at_the_dialled_dose_not_the_profiles() {
        let p = ratio_profile(18.0, 2.0);
        let qc = CupChanges {
            dose: Some(30.0),
            ratio: Some(1.996),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &qc).ratio, Some(1.996));
        assert!(close(effective_crema_profile(&p, &qc).yield_out, 59.9));
    }

    /// #735 review nit 3: a dose a hair off the profile's is kept under a
    /// ratio (18.04 g at 1:5 is 90.2 g), dropped under grams (no stop moves).
    #[test]
    fn a_dose_near_the_profiles_own_is_kept_when_the_ratio_stop_differs() {
        let p = ratio_profile(18.0, 5.0);
        let qc = CupChanges {
            dose: Some(18.04),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&p, &qc).dose, Some(18.04));
        assert!(close(effective_crema_profile(&p, &qc).yield_out, 90.2));
        let g = blank_profile(&BrewDefaults::default());
        let qc = CupChanges {
            dose: Some(g.dose + 0.04),
            ..CupChanges::default()
        };
        assert_eq!(
            normalize_cup_changes(&g, &qc).dose,
            None,
            "a grams stop doesn't move"
        );
    }

    /// A yield equal to the profile's own beside a ratio still wins over the
    /// ratio (a JSON with both keeps the yield): no override, so the profile's
    /// grams apply.
    #[test]
    fn a_ratio_beside_a_yield_equal_to_the_profiles_is_dropped() {
        let g = blank_profile(&BrewDefaults::default());
        let qc = CupChanges {
            yield_g: Some(g.yield_out),
            ratio: Some(2.5),
            ..CupChanges::default()
        };
        let n = normalize_cup_changes(&g, &qc);
        assert_eq!((n.yield_g, n.ratio), (None, None));
        assert!(close(
            effective_crema_profile(&g, &qc).yield_out,
            g.yield_out
        ));
    }

    /// #735 re-review: `{dose: 6.15, yield: 149.69, ratio: 1.3}` on a 149.7 g
    /// grams profile stopped at 8 g (6.15 × 1.3) once the yield was dropped as
    /// the profile's own; the yield keeps the ratio out.
    #[test]
    fn a_dropped_yield_never_lets_its_ratio_stop_the_shot_early() {
        let mut g = blank_profile(&BrewDefaults::default());
        g.yield_out = 149.7;
        let qc = CupChanges {
            dose: Some(6.15),
            yield_g: Some(149.69),
            ratio: Some(1.3),
            ..CupChanges::default()
        };
        let n = normalize_cup_changes(&g, &qc);
        assert_eq!(n.ratio, None);
        assert!(
            close(effective_crema_profile(&g, &qc).yield_out, 149.7),
            "not 8 g"
        );
    }

    /// A yield that is no yield (negative) leaves the ratio: 18 g × 2.5.
    #[test]
    fn a_ratio_beside_a_negative_yield_is_kept() {
        let g = blank_profile(&BrewDefaults::default());
        let qc = CupChanges {
            yield_g: Some(-1.0),
            ratio: Some(2.5),
            ..CupChanges::default()
        };
        assert_eq!(normalize_cup_changes(&g, &qc).ratio, Some(2.5));
        assert!(close(
            effective_crema_profile(&g, &qc).yield_out,
            g.dose * 2.5
        ));
        assert!(close(g.dose * 2.5, 45.0));
    }

    #[test]
    fn a_grams_profile_effective_bytes_are_unchanged() {
        let p = blank_profile(&BrewDefaults::default());
        let e = effective_crema_profile(&p, &CupChanges::default());
        let json = serde_json::to_string(&e).unwrap();
        assert!(
            !json.contains("yieldMode") && !json.contains("targetRatio"),
            "{json}"
        );
        assert_eq!(e, with_derived_brew_temp(p));
    }

    #[test]
    fn a_ratio_target_never_resolves_below_dose_times_ratio() {
        // The stop target the shot gets is never short of the dose × ratio the
        // user set, across the Quick Controls ranges, with no cap (X15).
        let p = blank_profile(&BrewDefaults::default());
        let mut dose = 5.0_f32;
        while dose <= 30.0 {
            let mut ratio = 1.0_f32;
            while ratio <= 5.0 {
                let qc = CupChanges {
                    dose: Some(dose),
                    ratio: Some(ratio),
                    ..CupChanges::default()
                };
                let got = resolved_yield_g(&p, &normalize_cup_changes(&p, &qc), None);
                let want = dose * ratio;
                assert!(
                    got >= want - 1e-3,
                    "{dose} g × {ratio} = {want}, resolved {got}"
                );
                ratio += 0.1;
            }
            dose += 0.1;
        }
    }
}
