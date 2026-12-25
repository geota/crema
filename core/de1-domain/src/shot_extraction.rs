//! A shot's TDS, typed on its detail, and the extraction it gives (#767,
//! `refractometer.md` "Rules for a reading").
//!
//! Extraction yield = yield × TDS ÷ dose, on the shot as its draft shows it.
//! It is worked out again when the TDS, the dose or the yield changes; an
//! imported one stays until then. An estimated yield doesn't count, nor does
//! a pour-over's water in: neither is what a scale weighed in the cup.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The highest TDS a person may type, percent.
pub const TDS_MAX_PCT: f64 = 35.0;
/// Under this extraction, percent, shot detail says to check the numbers.
pub const EXTRACTION_LOW_PCT: f64 = 10.0;
/// Over this extraction, percent, shot detail says to check the numbers.
pub const EXTRACTION_HIGH_PCT: f64 = 30.0;

/// What a shot has stored that its extraction depends on.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExtractionFacts {
    /// Total dissolved solids, percent.
    pub tds: Option<f64>,
    /// Extraction yield, percent.
    pub extraction_yield: Option<f64>,
    /// Dose, grams.
    pub dose: Option<f64>,
    /// The drink's weight, grams; never an estimate, never water in.
    pub yield_g: Option<f64>,
}

/// What [`shot_extraction`] reads: the shot as stored, and as its draft
/// shows it.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShotExtractionInput {
    /// The shot as stored.
    pub stored: ExtractionFacts,
    /// The dose the detail shows, grams (the stored one unless edited).
    pub dose: Option<f64>,
    /// The drink's weight the detail shows, grams.
    pub yield_g: Option<f64>,
    /// The TDS field as typed: blank clears it, absent is untouched.
    pub tds_text: Option<String>,
    /// The shot's `brewMethod`; absent on a machine shot.
    pub brew_method: Option<String>,
}

/// A shot's TDS and extraction, as Save would store them and as the detail
/// shows them.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShotExtraction {
    /// The TDS to store, percent. A refused one leaves the stored TDS.
    pub tds: Option<f64>,
    /// The extraction yield to store, percent.
    pub extraction_yield: Option<f64>,
    /// The TDS, the dose or the yield moved, so Save writes both values.
    /// `false` leaves the row's own values alone.
    pub changed: bool,
    /// The stored TDS as the field shows it before any typing ("9.35"); ""
    /// with none.
    pub tds_field: String,
    /// The extraction as shown beside the field ("19.8%").
    pub extracted: Option<String>,
    /// The typed TDS can't be right: what to say. Save is off meanwhile.
    pub refused: Option<String>,
    /// Why a TDS gives no extraction.
    pub note: Option<String>,
    /// The extraction looks unlikely. It never stops a Save.
    pub warning: Option<String>,
}

/// To the hundredth, a TDS field's step.
fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Two values the shells may have kept as `f32` are the same reading.
fn same(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 0.005,
        _ => false,
    }
}

fn finite(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite())
}

fn positive(v: Option<f64>) -> Option<f64> {
    finite(v).filter(|v| *v > 0.0)
}

/// `Ok(None)` is a blank field; `Err(())` isn't a TDS. A comma is a decimal
/// point, and a typed percent sign is fine.
fn typed_tds(text: &str) -> Result<Option<f64>, ()> {
    let text = text.trim();
    let text = text.strip_suffix('%').unwrap_or(text).trim_end();
    if text.is_empty() {
        return Ok(None);
    }
    if !text
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return Err(());
    }
    let tds: f64 = text.replace(',', ".").parse().map_err(|_| ())?;
    if (0.0..=TDS_MAX_PCT).contains(&tds) {
        Ok(Some(hundredths(tds)))
    } else {
        Err(())
    }
}

/// Why a shot with a TDS has no extraction. What the detail can't supply
/// later comes first.
fn missing(dose: Option<f64>, yield_g: Option<f64>, brew_method: Option<&str>) -> Option<String> {
    let why = match (yield_g, brew_method) {
        (None, None) => "No extraction: no scale weighed this shot.",
        (None, Some(m)) if crate::is_espresso_method(Some(m)) => "Set the yield to see extraction.",
        (None, Some(_)) => "No extraction: the drink wasn\u{2019}t weighed, only the water.",
        (Some(_), _) if dose.is_none() => "Set the dose to see extraction.",
        _ => return None,
    };
    Some(why.to_owned())
}

/// The TDS and extraction of a shot under edit. See the module docs.
#[must_use]
pub fn shot_extraction(input: &ShotExtractionInput) -> ShotExtraction {
    let stored_tds = finite(input.stored.tds);
    let stored_ey = finite(input.stored.extraction_yield);
    let tds_field = stored_tds
        .map(|t| hundredths(t).to_string())
        .unwrap_or_default();

    let typed = match input.tds_text.as_deref().map(typed_tds) {
        None => stored_tds,
        Some(Ok(tds)) => tds,
        Some(Err(())) => {
            return ShotExtraction {
                tds: input.stored.tds,
                extraction_yield: input.stored.extraction_yield,
                tds_field,
                refused: Some(format!("TDS goes from 0 to {TDS_MAX_PCT}%.")),
                ..ShotExtraction::default()
            };
        }
    };
    let (dose, yield_g) = (positive(input.dose), positive(input.yield_g));
    // Typed back to what the field showed is the stored value, however long.
    let tds_same = same(typed, stored_tds.map(hundredths)) || same(typed, stored_tds);
    let tds = if tds_same { stored_tds } else { typed };
    let changed = !tds_same
        || !same(dose, positive(input.stored.dose))
        || !same(yield_g, positive(input.stored.yield_g));

    let computed = match (tds, dose, yield_g) {
        (Some(t), Some(d), Some(y)) => finite(Some(hundredths(y * t / d))),
        _ => None,
    };
    let ey = if changed {
        computed
    } else {
        stored_ey.or(computed)
    };
    // Judged as shown, so "10.0%" never reads as under 10.
    let shown = ey.map(|e| (e * 10.0).round() / 10.0);
    ShotExtraction {
        tds,
        extraction_yield: ey,
        changed,
        tds_field,
        extracted: shown.map(|e| format!("{e:.1}%")),
        refused: None,
        note: if tds.is_some() && ey.is_none() {
            missing(dose, yield_g, input.brew_method.as_deref())
        } else {
            None
        },
        warning: shown.and_then(|e| {
            if e < EXTRACTION_LOW_PCT {
                Some("Very little for a shot. Check the TDS, dose and yield.".to_owned())
            } else if e > EXTRACTION_HIGH_PCT {
                Some("More than coffee can give. Check the TDS, dose and yield.".to_owned())
            } else {
                None
            }
        }),
    }
}

/// [`shot_extraction`] over JSON (the bridges and the conformance suite):
/// [`ShotExtractionInput`] in, [`ShotExtraction`] out.
///
/// # Errors
///
/// A message when the input doesn't parse.
pub fn shot_extraction_json(input_json: &str) -> Result<String, String> {
    let input: ShotExtractionInput =
        serde_json::from_str(input_json).map_err(|e| format!("shot extraction: {e}"))?;
    serde_json::to_string(&shot_extraction(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 18 g in, 38.2 g out, `tds` typed.
    fn typed(tds: &str) -> ShotExtraction {
        shot_extraction(&ShotExtractionInput {
            stored: ExtractionFacts {
                dose: Some(18.0),
                yield_g: Some(38.2),
                ..ExtractionFacts::default()
            },
            dose: Some(18.0),
            yield_g: Some(38.2),
            tds_text: Some(tds.to_owned()),
            brew_method: None,
        })
    }

    #[test]
    fn only_a_number_from_0_to_35_is_a_tds() {
        for ok in ["0", "35", "35.0", " 9.35 ", "9,35", "9.35 %", "9.", ".9"] {
            assert_eq!(typed(ok).refused, None, "{ok}");
        }
        for bad in [
            "35.01", "93.5", "-1", "nan", "inf", "1e1", "9,3.5", ".", "abc",
        ] {
            let out = typed(bad);
            assert!(out.refused.is_some(), "{bad}");
            assert!(!out.changed, "{bad}");
            assert_eq!((out.tds, out.extracted), (None, None), "{bad}");
        }
    }

    #[test]
    fn the_warning_follows_the_shown_number() {
        // 18 g and 36 g: the extraction is twice the TDS.
        let at = |tds: f64| {
            shot_extraction(&ShotExtractionInput {
                dose: Some(18.0),
                yield_g: Some(36.0),
                tds_text: Some(tds.to_string()),
                ..ShotExtractionInput::default()
            })
        };
        for (tds, shown, warns) in [
            (4.97, "9.9%", true),
            (4.98, "10.0%", false),
            (15.0, "30.0%", false),
            (15.02, "30.0%", false),
            (15.03, "30.1%", true),
        ] {
            let out = at(tds);
            assert_eq!(out.extracted.as_deref(), Some(shown), "{tds}");
            assert_eq!(out.warning.is_some(), warns, "{tds}");
            assert!(out.changed, "a warned value still saves");
        }
    }

    #[test]
    fn f32_noise_is_no_change() {
        let stored = ExtractionFacts {
            tds: Some(f64::from(9.35_f32)),
            extraction_yield: Some(f64::from(20.5_f32)),
            dose: Some(f64::from(18.1_f32)),
            yield_g: Some(f64::from(38.2_f32)),
        };
        let out = shot_extraction(&ShotExtractionInput {
            stored: stored.clone(),
            dose: Some(18.1),
            yield_g: Some(38.2),
            tds_text: Some("9.35".to_owned()),
            brew_method: None,
        });
        assert!(!out.changed);
        assert_eq!(
            (out.tds, out.extraction_yield),
            (stored.tds, stored.extraction_yield)
        );
        assert_eq!(out.tds_field, "9.35");
    }
}
