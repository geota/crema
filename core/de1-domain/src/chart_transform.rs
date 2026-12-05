//! Live-chart transforms both shells draw with (X8, #630).
//!
//! "Smooth pressure curve" ([`crate::CommonSettings::smooth_pressure`]) is a
//! trailing rolling mean over the last [`PRESSURE_SMOOTH_WINDOW`] pressure
//! samples: calmer than the raw ~5 Hz-per-phase trace, with no lookahead, so
//! the newest point never moves once drawn. Web drew this in its chart; it is
//! the core's now so Android's chart draws the same line. ("Telemetry rate",
//! a display decimation web had, was removed from both shells by X8.)

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The rolling-mean window, in samples.
pub const PRESSURE_SMOOTH_WINDOW: usize = 5;

/// `values` smoothed: each present value becomes the mean of the present
/// values among it and the [`PRESSURE_SMOOTH_WINDOW`] − 1 before it. A
/// missing (`None`) or non-finite value stays missing and is left out of its
/// neighbours' means.
#[must_use]
pub fn smooth_pressure(values: &[Option<f64>]) -> Vec<Option<f64>> {
    let present = |v: Option<f64>| v.filter(|x| x.is_finite());
    (0..values.len())
        .map(|i| {
            present(values[i])?;
            let from = (i + 1).saturating_sub(PRESSURE_SMOOTH_WINDOW);
            let (sum, n) = values[from..=i]
                .iter()
                .filter_map(|v| present(*v))
                .fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
            Some(sum / f64::from(n))
        })
        .collect()
}

/// [`smooth_pressure`]'s input over JSON.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmoothPressureInput {
    pub values: Vec<Option<f64>>,
}

/// [`smooth_pressure`] over JSON: a [`SmoothPressureInput`] in, the smoothed
/// values out (`null` where missing).
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn smooth_pressure_json(input_json: &str) -> Result<String, String> {
    let input: SmoothPressureInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&smooth_pressure(&input.values)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trailing_mean_over_five_samples() {
        let v: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 12.0]
            .iter()
            .map(|x| Some(*x))
            .collect();
        assert_eq!(
            smooth_pressure(&v),
            [
                Some(1.0),
                Some(1.5),
                Some(2.0),
                Some(2.5),
                Some(3.0),
                Some(4.0),
                Some(6.0)
            ]
        );
    }

    #[test]
    fn a_missing_sample_stays_missing_and_is_left_out() {
        let v = [Some(2.0), None, Some(4.0), Some(f64::NAN), Some(6.0)];
        assert_eq!(
            smooth_pressure(&v),
            [Some(2.0), None, Some(3.0), None, Some(4.0)]
        );
        assert!(smooth_pressure(&[]).is_empty());
    }

    #[test]
    fn the_newest_point_never_moves_once_drawn() {
        let v: Vec<Option<f64>> = (0..20).map(|i| Some(f64::from(i % 7))).collect();
        let all = smooth_pressure(&v);
        for n in 1..v.len() {
            assert_eq!(smooth_pressure(&v[..n]), all[..n]);
        }
    }
}
