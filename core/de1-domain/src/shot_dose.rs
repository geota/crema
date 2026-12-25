//! A shot's dose, corrected after the fact (#664, `dual-scale.md` "Shot
//! detail: the dose is editable").
//!
//! An edit sets [`ShotMetadata::dose`](crate::ShotMetadata::dose) and makes
//! its source `typed`; the dose-scale capture the shot locked
//! ([`ShotMetadata::dose_weighed`](crate::ShotMetadata::dose_weighed)) stays,
//! so the detail reads "18.4 g · typed (weighed 18.1 g)". The measured yield
//! and the shot's yield target never change; the ratio shown follows from
//! the new dose and the measured yield.

use serde::{Deserialize, Serialize};

use crate::history::{DoseSource, DoseWeighed, StoredShot, brew_ratio, ratio_label};

/// [`edit_shot_dose`]'s result: the edited shot and its ratio, as shot
/// detail shows it. Not a typeshare type: the shells keep their own
/// `StoredShot` model and read `shot` with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedShotDose {
    /// The shot with its new dose.
    pub shot: StoredShot,
    /// Yield ÷ dose, when both are known.
    pub ratio: Option<f32>,
    /// The ratio as shot detail prints it ("1:2.0", or "1:—").
    pub ratio_label: String,
}

/// Correct `shot`'s dose to `dose_g` grams. A dose that isn't a positive,
/// finite number clears it. The source becomes `typed`; the weighed capture,
/// the measured yield and the yield target stay as they were.
#[must_use]
pub fn edit_shot_dose(mut shot: StoredShot, dose_g: f32) -> EditedShotDose {
    let dose = Some(dose_g).filter(|d| d.is_finite() && *d > 0.0);
    shot.metadata.dose = dose;
    shot.metadata.dose_source = dose.map(|_| DoseSource::Typed);
    let ratio = match (dose, shot.metadata.yield_out) {
        (Some(d), Some(y)) => brew_ratio(d, y),
        _ => None,
    };
    EditedShotDose {
        ratio_label: ratio_label(ratio),
        ratio,
        shot,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditShotDoseInput {
    shot: StoredShot,
    dose_g: f32,
}

/// [`edit_shot_dose`] over JSON (the bridges and the conformance suite):
/// `{ "shot": StoredShot, "doseG": 18.4 }` in, [`EditedShotDose`] out.
///
/// # Errors
///
/// A message when the input doesn't parse.
pub fn edit_shot_dose_json(input_json: &str) -> Result<String, String> {
    let input: EditShotDoseInput =
        serde_json::from_str(input_json).map_err(|e| format!("edit shot dose: {e}"))?;
    serde_json::to_string(&edit_shot_dose(input.shot, input.dose_g)).map_err(|e| e.to_string())
}

/// A weight as shot detail prints it: one decimal in grams ("18.0 g"), two
/// in ounces ("0.64 oz"), a tie rounded up as the shells' `toFixed` and
/// `"%.1f"` do (18.25 g reads "18.3 g").
fn fixed_weight(grams: f32, weight_unit: &str) -> String {
    let (value, decimals, unit) = if weight_unit == "oz" {
        (crate::grams_to_oz(grams), 2, "oz")
    } else {
        (grams, 1, "g")
    };
    let scale = if decimals == 2 { 100.0 } else { 10.0 };
    let rounded = (f64::from(value) * scale).round() / scale;
    format!("{rounded:.decimals$} {unit}")
}

/// What [`dose_provenance_line`] reads: a shot's dose and where it came
/// from (its [`ShotMetadata`](crate::ShotMetadata) fields), and the weight
/// unit to print it in.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoseProvenanceInput {
    /// The shot's dose, grams.
    #[serde(default)]
    pub dose: Option<f32>,
    /// Where it came from. An unknown source (a newer build's) reads as none.
    #[serde(default, deserialize_with = "lenient_source")]
    pub dose_source: Option<DoseSource>,
    /// The dose-scale capture the shot locked, kept through an edit. A
    /// malformed one (an import, a hand edit) reads as none.
    #[serde(default, deserialize_with = "lenient_weighed")]
    pub dose_weighed: Option<DoseWeighed>,
    /// `"g"` or `"oz"` (anything else reads as `"g"`).
    #[serde(default)]
    pub weight_unit: String,
}

fn lenient_source<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<DoseSource>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

fn lenient_weighed<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<DoseWeighed>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

/// [`dose_provenance_line`]'s answer over JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoseProvenanceLine {
    /// "18.4 g · typed (weighed 18.1 g)"; `None` with no dose.
    pub line: Option<String>,
    /// Just where the dose came from, for the line under shot detail's dose
    /// stepper (X43): "typed (weighed 18.1 g)", "weighed on Lunar", "from
    /// profile"; `None` with no dose or no source.
    pub source: Option<String>,
}

/// The dose with its source, as shot detail shows it on both shells (#666,
/// X43): "18.1 g · weighed on Lunar", "18.0 g · typed", "18.0 g · from
/// profile", "18.4 g · typed (weighed 18.1 g)". Just the dose with no
/// source; `None` with no dose (absent, zero, negative or not finite).
#[must_use]
pub fn dose_provenance_line(input: &DoseProvenanceInput) -> Option<String> {
    let dose = input.dose.filter(|d| d.is_finite() && *d > 0.0)?;
    let shown = fixed_weight(dose, input.weight_unit.as_str());
    Some(match dose_provenance_source(input) {
        Some(source) => format!("{shown} · {source}"),
        None => shown,
    })
}

/// Where the dose came from, without the dose (the part of
/// [`dose_provenance_line`] after " · "): "weighed on Lunar", "weighed",
/// "typed (weighed 18.1 g)", "typed", "from profile". `None` with no dose or
/// no source.
#[must_use]
pub fn dose_provenance_source(input: &DoseProvenanceInput) -> Option<String> {
    input.dose.filter(|d| d.is_finite() && *d > 0.0)?;
    let unit = input.weight_unit.as_str();
    let weighed = input.dose_weighed.as_ref();
    match input.dose_source? {
        DoseSource::Scale => Some(match weighed.and_then(|w| w.scale.as_deref()) {
            Some(scale) if !scale.trim().is_empty() => format!("weighed on {}", scale.trim()),
            _ => "weighed".to_owned(),
        }),
        DoseSource::Typed => Some(
            match weighed.filter(|w| w.grams.is_finite() && w.grams > 0.0) {
                Some(w) => format!("typed (weighed {})", fixed_weight(w.grams, unit)),
                None => "typed".to_owned(),
            },
        ),
        DoseSource::Profile => Some("from profile".to_owned()),
    }
}

/// [`dose_provenance_line`] over JSON (the bridges and the conformance
/// suite): [`DoseProvenanceInput`] in, [`DoseProvenanceLine`] out.
///
/// # Errors
///
/// A message when the input doesn't parse.
pub fn dose_provenance_line_json(input_json: &str) -> Result<String, String> {
    let input: DoseProvenanceInput =
        serde_json::from_str(input_json).map_err(|e| format!("dose provenance line: {e}"))?;
    serde_json::to_string(&DoseProvenanceLine {
        line: dose_provenance_line(&input),
        source: dose_provenance_source(&input),
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DoseWeighed;
    use crate::shot::ShotRecord;

    fn shot(source: Option<DoseSource>, weighed: Option<f32>) -> StoredShot {
        let record = ShotRecord {
            duration: std::time::Duration::from_secs(30),
            samples: Vec::new(),
        };
        let mut s = StoredShot::new(1_790_000_000_000, record);
        s.metadata.dose = Some(18.1);
        s.metadata.yield_out = Some(36.2);
        s.yield_target = Some(36.0);
        s.metadata.dose_source = source;
        s.metadata.dose_weighed = weighed.map(|grams| DoseWeighed {
            grams,
            at_ms: 1_789_999_000_000,
            scale: Some("Lunar".into()),
        });
        s
    }

    #[test]
    fn edit_shot_dose_flips_source_and_keeps_weighed() {
        let before = shot(Some(DoseSource::Scale), Some(18.1));
        let edited = edit_shot_dose(before.clone(), 18.4);
        assert_eq!(edited.shot.metadata.dose, Some(18.4));
        assert_eq!(edited.shot.metadata.dose_source, Some(DoseSource::Typed));
        assert_eq!(
            edited.shot.metadata.dose_weighed,
            before.metadata.dose_weighed
        );
        // The measured yield and the target never change.
        assert_eq!(edited.shot.metadata.yield_out, Some(36.2));
        assert_eq!(edited.shot.yield_target, Some(36.0));
        assert!(edited.ratio.is_some_and(|r| (r - 36.2 / 18.4).abs() < 1e-4));
        assert_eq!(edited.ratio_label, ratio_label(Some(36.2 / 18.4)));
    }

    #[test]
    fn a_profile_dose_edited_is_typed() {
        let edited = edit_shot_dose(shot(Some(DoseSource::Profile), None), 17.0);
        assert_eq!(edited.shot.metadata.dose_source, Some(DoseSource::Typed));
        assert_eq!(edited.shot.metadata.dose_weighed, None);
    }

    #[test]
    fn a_dose_that_isnt_a_number_clears_it() {
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let edited = edit_shot_dose(shot(Some(DoseSource::Scale), Some(18.1)), bad);
            assert_eq!(edited.shot.metadata.dose, None);
            assert_eq!(edited.shot.metadata.dose_source, None);
            assert_eq!(edited.ratio, None);
            assert!(
                edited.shot.metadata.dose_weighed.is_some(),
                "the capture stays"
            );
        }
    }

    #[test]
    fn the_json_face_round_trips() {
        let input = serde_json::json!({ "shot": shot(None, None), "doseG": 20.0 });
        let out: EditedShotDose =
            serde_json::from_str(&edit_shot_dose_json(&input.to_string()).unwrap()).unwrap();
        assert_eq!(out.shot.metadata.dose, Some(20.0));
        assert!(edit_shot_dose_json("{}").is_err());
    }
    fn line(
        dose: Option<f32>,
        source: Option<DoseSource>,
        weighed: Option<DoseWeighed>,
        unit: &str,
    ) -> Option<String> {
        dose_provenance_line(&DoseProvenanceInput {
            dose,
            dose_source: source,
            dose_weighed: weighed,
            weight_unit: unit.to_owned(),
        })
    }

    fn weighed(grams: f32, scale: Option<&str>) -> Option<DoseWeighed> {
        Some(DoseWeighed {
            grams,
            at_ms: 1,
            scale: scale.map(str::to_owned),
        })
    }

    #[test]
    fn the_dose_line_names_its_source() {
        use DoseSource::{Profile, Scale, Typed};
        assert_eq!(
            line(Some(18.1), Some(Scale), weighed(18.1, Some("Lunar")), "g").as_deref(),
            Some("18.1 g · weighed on Lunar")
        );
        assert_eq!(
            line(Some(18.1), Some(Scale), weighed(18.1, None), "g").as_deref(),
            Some("18.1 g · weighed")
        );
        assert_eq!(
            line(Some(18.1), Some(Scale), weighed(18.1, Some("  ")), "g").as_deref(),
            Some("18.1 g · weighed")
        );
        assert_eq!(
            line(Some(18.0), Some(Typed), None, "g").as_deref(),
            Some("18.0 g · typed")
        );
        assert_eq!(
            line(Some(18.4), Some(Typed), weighed(18.1, Some("Lunar")), "g").as_deref(),
            Some("18.4 g · typed (weighed 18.1 g)")
        );
        assert_eq!(
            line(Some(18.0), Some(Profile), None, "g").as_deref(),
            Some("18.0 g · from profile")
        );
        assert_eq!(line(Some(18.0), None, None, "g").as_deref(), Some("18.0 g"));
    }

    #[test]
    fn no_dose_no_line() {
        for bad in [
            None,
            Some(0.0),
            Some(-1.0),
            Some(f32::NAN),
            Some(f32::INFINITY),
        ] {
            assert_eq!(line(bad, Some(DoseSource::Typed), None, "g"), None);
        }
    }

    #[test]
    fn a_malformed_capture_is_no_weighed_nan() {
        for bad in [f32::NAN, 0.0, -2.0] {
            assert_eq!(
                line(Some(18.4), Some(DoseSource::Typed), weighed(bad, None), "g").as_deref(),
                Some("18.4 g · typed")
            );
        }
        let out = dose_provenance_line_json(
            r#"{"dose":18.4,"doseSource":"typed","doseWeighed":{"grams":"x"},"weightUnit":"g"}"#,
        )
        .unwrap();
        assert_eq!(out, r#"{"line":"18.4 g · typed","source":"typed"}"#);
        let newer =
            dose_provenance_line_json(r#"{"dose":18.4,"doseSource":"guessed","weightUnit":"g"}"#)
                .unwrap();
        assert_eq!(newer, r#"{"line":"18.4 g","source":null}"#);
    }

    #[test]
    fn ounces_and_ties() {
        assert_eq!(
            line(
                Some(18.4),
                Some(DoseSource::Typed),
                weighed(18.1, None),
                "oz"
            )
            .as_deref(),
            Some("0.65 oz · typed (weighed 0.64 oz)")
        );
        // A tie rounds up, as the shells' formatting does.
        assert_eq!(
            line(Some(18.25), None, None, "g").as_deref(),
            Some("18.3 g")
        );
        assert_eq!(
            line(Some(18.0), None, None, "kg").as_deref(),
            Some("18.0 g")
        );
        assert_eq!(
            dose_provenance_line_json("{}").unwrap(),
            r#"{"line":null,"source":null}"#
        );
        assert!(dose_provenance_line_json("[").is_err());
    }
}
