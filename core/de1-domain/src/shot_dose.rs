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

use crate::history::{DoseSource, StoredShot, brew_ratio, ratio_label};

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
}
