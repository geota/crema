//! # yield-target
//!
//! The yield target as a value plus a mode (#658, part of #638): in **grams**
//! mode (the default) the yield stays put when the dose moves, as it always
//! has; in **ratio** mode it is dose × ratio, so it follows a typed or weighed
//! dose. It resolves to grams ([`resolve_yield_g`]) before anything stops a
//! shot on it, so the stop-at-weight, the drip and the shot record only ever
//! see grams.
//!
//! **Never an early stop.** A resolved ratio target is rounded *up* to the
//! tenth of a gram, never down, so rounding can't stop a shot short of
//! dose × ratio, and nothing caps it (X15): a 15 g filter dose at 1:17 stops
//! at 255 g. The Quick Controls' 150 g top limits only what the grams stepper
//! offers; a grams target is bounded by the editor's 2,000 g top alone
//! ([`crate::cup_yield_max_g`]).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// How a level holds its yield.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum YieldMode {
    /// A fixed weight: the dose moving leaves it. An unknown mode (a later
    /// Crema's) reads as grams rather than failing the profile.
    #[default]
    Grams,
    /// Dose × ratio: it follows the dose.
    Ratio,
}

/// `"ratio"` is ratio; anything else (`"grams"`, or a mode a later Crema
/// adds) reads as grams, so an unknown mode never fails the profile's parse.
impl<'de> Deserialize<'de> for YieldMode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(if s == "ratio" {
            YieldMode::Ratio
        } else {
            YieldMode::Grams
        })
    }
}

impl YieldMode {
    /// `true` for grams, the default (a serde `skip_serializing_if`: a grams
    /// profile's JSON doesn't carry the field, so its bytes don't change).
    #[must_use]
    pub fn is_grams(&self) -> bool {
        *self == YieldMode::Grams
    }
}

/// The yield one level holds: grams, or a ratio (the `x` of 1:x).
///
/// Written `{"mode":"ratio","value":2}`. Read from that or from the Kotlin
/// shell's own spelling, `{"type":"ratio","value":2}` (kotlinx tags a sealed
/// class `type`): Android hands a resolved cup back to the core (a remote's
/// cup view), and that read failed whole.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    content = "value",
    rename_all = "lowercase",
    try_from = "YieldTargetWire"
)]
pub enum YieldTarget {
    Grams(f32),
    Ratio(f32),
}

/// [`YieldTarget`] as read: its tag as `mode` or `type`.
#[derive(Deserialize)]
struct YieldTargetWire {
    #[serde(alias = "type")]
    mode: String,
    value: f32,
}

impl TryFrom<YieldTargetWire> for YieldTarget {
    type Error = String;

    fn try_from(w: YieldTargetWire) -> Result<Self, Self::Error> {
        match w.mode.as_str() {
            "grams" => Ok(YieldTarget::Grams(w.value)),
            "ratio" => Ok(YieldTarget::Ratio(w.value)),
            other => Err(format!("unknown yield mode {other:?}")),
        }
    }
}

/// A dose the ratio can multiply: finite and positive.
fn usable(v: Option<f32>) -> Option<f32> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

/// `v` rounded up to the tenth, within float noise (a product that is
/// exactly 37.2 but reads 37.199997 stays 37.2). Never below `v` by more
/// than that noise.
fn ceil_tenth(v: f32) -> f32 {
    ((v * 10.0 - 1e-3).ceil()) / 10.0
}

/// The target in grams.
///
/// - **Grams** is returned as it is.
/// - **Ratio** is dose × ratio, rounded up to the tenth (never below the
///   product), with no cap (owner decision X15, #764): a 15 g dose at 1:17 is
///   255 g, and the volume backstop still bounds a runaway shot. Only the
///   Quick Controls range's bottom
///   ([`crate::QuickControlBounds::override_yield_g`]) holds, which only
///   ever raises the target. The range's 150 g top is for grams.
/// - **Ratio with no usable dose** (none, 0, non-finite) or no usable ratio
///   returns `fallback_g` (the profile's `yield_out`), never 0.
#[must_use]
pub fn resolve_yield_g(target: YieldTarget, dose_g: Option<f32>, fallback_g: f32) -> f32 {
    match target {
        YieldTarget::Grams(g) => g,
        YieldTarget::Ratio(ratio) => match (usable(dose_g), usable(Some(ratio))) {
            // A product that overflows (a corrupt 3e38 ratio) is no target:
            // the profile's grams stand, so an `inf` never reaches a stored
            // profile or shot (it serialises as null and breaks the parse).
            (Some(dose), Some(ratio)) if (dose * ratio).is_finite() => {
                let floor = crate::bounds::quick_control_bounds().override_yield_g.min;
                ceil_tenth(dose * ratio).max(floor)
            }
            _ => fallback_g,
        },
    }
}

/// The ratio a grams → ratio switch takes when there is no dose to divide
/// by: the Brew defaults' 1:2.
pub const FALLBACK_RATIO: f32 = 2.0;

/// The same yield in the other mode, so switching keeps the number:
/// grams → ratio stores yield ÷ dose (36.0 / 18.0 → 1:2.0), unrounded so the
/// ratio resolves back to the grams; ratio → grams stores the resolved grams
/// ([`resolve_yield_g`], `fallback_g` when there's no dose). A grams target
/// with no usable dose or weight takes [`FALLBACK_RATIO`].
#[must_use]
pub fn switch_yield_mode(target: YieldTarget, dose_g: Option<f32>, fallback_g: f32) -> YieldTarget {
    match target {
        YieldTarget::Grams(g) => match (usable(Some(g)), usable(dose_g)) {
            (Some(g), Some(dose)) => YieldTarget::Ratio(g / dose),
            _ => YieldTarget::Ratio(FALLBACK_RATIO),
        },
        YieldTarget::Ratio(_) => YieldTarget::Grams(resolve_yield_g(target, dose_g, fallback_g)),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolveYieldInput {
    target: YieldTarget,
    #[serde(default)]
    dose_g: Option<f32>,
    fallback_g: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolveYieldOutput {
    yield_g: f32,
}

/// [`resolve_yield_g`] over JSON: `{ target: { mode, value }, doseG?,
/// fallbackG }` in, `{ yieldG }` out.
///
/// # Errors
/// On malformed input.
pub fn resolve_yield_g_json(input_json: &str) -> Result<String, String> {
    let input: ResolveYieldInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let yield_g = resolve_yield_g(input.target, input.dose_g, input.fallback_g);
    serde_json::to_string(&ResolveYieldOutput { yield_g }).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchYieldInput {
    target: YieldTarget,
    #[serde(default)]
    dose_g: Option<f32>,
    fallback_g: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchYieldOutput {
    target: YieldTarget,
}

/// [`switch_yield_mode`] over JSON, for the profile editors' `g | 1:x`
/// toggle (#662): `{ target: { mode, value }, doseG?, fallbackG }` in,
/// `{ target }` (the same yield in the other mode) out.
///
/// # Errors
/// On malformed input.
pub fn switch_yield_mode_json(input_json: &str) -> Result<String, String> {
    let input: SwitchYieldInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let target = switch_yield_mode(input.target, input.dose_g, input.fallback_g);
    serde_json::to_string(&SwitchYieldOutput { target }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top() -> f32 {
        crate::bounds::quick_control_bounds().override_yield_g.max
    }

    /// The Kotlin shell writes the tag as `type`: a remote's cup view hands
    /// its resolved cup back to the core, and must parse.
    #[test]
    fn a_yield_target_reads_mode_or_type() {
        let mode: YieldTarget = serde_json::from_str(r#"{"mode":"ratio","value":2.0}"#).unwrap();
        let kotlin: YieldTarget = serde_json::from_str(r#"{"type":"ratio","value":2.0}"#).unwrap();
        assert_eq!(mode, YieldTarget::Ratio(2.0));
        assert_eq!(kotlin, mode);
        assert_eq!(
            serde_json::to_string(&YieldTarget::Grams(36.0)).unwrap(),
            r#"{"mode":"grams","value":36.0}"#
        );
        assert!(serde_json::from_str::<YieldTarget>(r#"{"mode":"cups","value":1}"#).is_err());
    }

    #[test]
    fn grams_yield_stays_when_dose_moves() {
        for dose in [None, Some(0.0), Some(18.0), Some(22.0), Some(f32::NAN)] {
            assert_eq!(resolve_yield_g(YieldTarget::Grams(36.0), dose, 40.0), 36.0);
        }
    }

    #[test]
    fn ratio_yield_follows_typed_dose() {
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(2.0), Some(18.0), 40.0),
            36.0
        );
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(2.0), Some(20.0), 40.0),
            40.0
        );
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(2.5), Some(16.0), 40.0),
            40.0
        );
    }

    #[test]
    fn ratio_yield_rounds_to_tenth() {
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(2.0), Some(18.6), 0.0),
            37.2
        );
        // 18.3 × 2.0 = 36.6 exactly, despite the float noise in both.
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(2.0), Some(18.3), 0.0),
            36.6
        );
    }

    /// Rounding never stops a shot early: the result is never below
    /// dose × ratio (within float noise), across a sweep of doses and ratios.
    #[test]
    fn ratio_yield_never_rounds_below_the_product() {
        let mut dose = 5.0_f32;
        while dose <= 30.0 {
            let mut ratio = 1.0_f32;
            while ratio <= 5.0 {
                let product = dose * ratio;
                let got = resolve_yield_g(YieldTarget::Ratio(ratio), Some(dose), 0.0);
                {
                    assert!(
                        got >= product - 1e-3,
                        "{dose} × {ratio} = {product}, resolved {got}"
                    );
                    assert!(
                        got - product < 0.1 + 1e-3,
                        "rounded up by more than a tenth: {got} for {product}"
                    );
                    let tenths = got * 10.0;
                    assert!(
                        (tenths - tenths.round()).abs() < 1e-3,
                        "{got} is not on a tenth"
                    );
                }
                ratio += 0.07;
            }
            dose += 0.13;
        }
        // A product just past a tenth goes up, never down.
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(2.0), Some(18.32), 0.0),
            36.7
        );
    }

    #[test]
    fn ratio_without_dose_falls_back_to_profile_grams() {
        for dose in [
            None,
            Some(0.0),
            Some(-1.0),
            Some(f32::NAN),
            Some(f32::INFINITY),
        ] {
            assert_eq!(
                resolve_yield_g(YieldTarget::Ratio(2.0), dose, 42.0),
                42.0,
                "{dose:?}"
            );
        }
        for ratio in [0.0, -2.0, f32::NAN] {
            assert_eq!(
                resolve_yield_g(YieldTarget::Ratio(ratio), Some(18.0), 42.0),
                42.0,
                "{ratio}"
            );
        }
    }

    #[test]
    fn an_overflowing_ratio_product_takes_the_fallback() {
        for ratio in [3e38_f32, f32::MAX] {
            let got = resolve_yield_g(YieldTarget::Ratio(ratio), Some(18.0), 36.0);
            assert_eq!(got, 36.0, "{ratio}");
        }
        assert!(resolve_yield_g(YieldTarget::Ratio(17.0), Some(15.0), 36.0).is_finite());
    }

    #[test]
    fn a_ratio_yield_has_no_cap() {
        // X15 (#764): 15 g at 1:17 is 255 g, past the grams top of 150 g.
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(17.0), Some(15.0), 36.0),
            255.0
        );
        assert!(top() < 255.0, "the grams top stays where it is");
        assert_eq!(
            resolve_yield_g(YieldTarget::Grams(36.0), Some(15.0), 36.0),
            36.0
        );
        // The bottom only ever raises the target.
        let bottom = crate::bounds::quick_control_bounds().override_yield_g.min;
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(0.5), Some(5.0), 36.0),
            bottom
        );
        assert!(bottom >= 2.5);
    }

    #[test]
    fn switching_grams_to_ratio_keeps_the_number() {
        assert_eq!(
            switch_yield_mode(YieldTarget::Grams(36.0), Some(18.0), 36.0),
            YieldTarget::Ratio(2.0)
        );
        // An uneven split resolves back to the grams, not below them.
        let YieldTarget::Ratio(r) = switch_yield_mode(YieldTarget::Grams(37.0), Some(18.0), 37.0)
        else {
            panic!("ratio");
        };
        assert_eq!(
            resolve_yield_g(YieldTarget::Ratio(r), Some(18.0), 0.0),
            37.0
        );
        // No dose to divide by: the default ratio.
        assert_eq!(
            switch_yield_mode(YieldTarget::Grams(36.0), None, 36.0),
            YieldTarget::Ratio(FALLBACK_RATIO)
        );
    }

    #[test]
    fn switching_ratio_to_grams_keeps_the_number() {
        assert_eq!(
            switch_yield_mode(YieldTarget::Ratio(2.0), Some(18.6), 36.0),
            YieldTarget::Grams(37.2)
        );
        // No dose: the fallback grams, never 0.
        assert_eq!(
            switch_yield_mode(YieldTarget::Ratio(2.0), None, 36.0),
            YieldTarget::Grams(36.0)
        );
    }

    #[test]
    fn an_unknown_mode_reads_as_grams() {
        assert_eq!(
            serde_json::from_str::<YieldMode>("\"cups\"").unwrap(),
            YieldMode::Grams
        );
        assert_eq!(
            serde_json::from_str::<YieldMode>("\"ratio\"").unwrap(),
            YieldMode::Ratio
        );
        let p: crate::CremaProfile = serde_json::from_value({
            let mut v = serde_json::to_value(crate::blank_profile(&crate::BrewDefaults::default()))
                .unwrap();
            v["yieldMode"] = serde_json::json!("cups");
            v
        })
        .unwrap();
        assert_eq!(p.yield_mode, YieldMode::Grams);
    }

    #[test]
    fn the_json_shape() {
        assert_eq!(
            serde_json::to_string(&YieldMode::Ratio).unwrap(),
            "\"ratio\""
        );
        assert_eq!(
            serde_json::to_string(&YieldTarget::Ratio(2.0)).unwrap(),
            r#"{"mode":"ratio","value":2.0}"#
        );
        assert_eq!(
            resolve_yield_g_json(
                r#"{"target":{"mode":"ratio","value":2.0},"doseG":18.6,"fallbackG":36.0}"#
            )
            .unwrap(),
            r#"{"yieldG":37.2}"#
        );
    }
}
