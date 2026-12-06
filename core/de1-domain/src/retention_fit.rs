//! The weight estimate's retention, learned from weighed shots (#675, spec
//! `auto-flow-calibration-v2.md` §7).
//!
//! The no-scale estimate ([`crate::flow_weight`]) takes the water the puck and
//! the group keep off the water that reached the puck:
//! `cup ≈ CUP_DENSITY × V × (C_now / C_shot) − (0.95 × dose + base_g)`. A
//! weighed shot in the flow-calibration ledger gives one residual
//! `V × (C_now / C_shot) × CUP_DENSITY − 0.95 × dose − settled`, the `base_g`
//! that shot implies. The fit takes the median of the last
//! [`RETENTION_SHOTS`] and keeps it only when it predicts this machine's shots
//! better than Decenza's default, prequentially (each shot predicted from a
//! fit on earlier shots only), by at least [`GATE_G`].
//!
//! **It can only make the estimate stop later.** `base_g` never goes below
//! Decenza's 6 g ([`DECENZA_RETENTION`]): a learned model keeps back at least
//! as much water as the default, so its estimate is never above the
//! default's, and a stop on the learned estimate never fires before the
//! default's would. A machine that keeps back less than 6 g keeps the
//! default. The cost of a base learned too high is a shot that runs on
//! longer, which the stop's other legs and the volume limit still end; the
//! spec's 0–15 g range is narrowed to 6–15 g for this (a safety deviation).
//!
//! Derived from the ledger on every use, never stored.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::flow_calibration::{CUP_DENSITY, FlowCalRejection, LedgerRow};
use crate::flow_weight::{DECENZA_RETENTION, RetentionModel};
use crate::profile::BeverageType;

/// The most recent qualifying shots a fit takes.
pub const RETENTION_SHOTS: usize = 20;
/// Fewer qualifying shots than this keep the default.
pub const MIN_RETENTION_SHOTS: usize = 8;
/// The prequential mean absolute error a fit must beat the default's by,
/// grams.
pub const GATE_G: f32 = 0.3;
/// The highest `base_g` a fit takes, grams.
pub const BASE_MAX_G: f32 = 15.0;
/// The lowest: Decenza's own, so a learned estimate never stops earlier.
pub const BASE_MIN_G: f32 = DECENZA_RETENTION.base_g;

/// One weighed shot, as the fit reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetentionSample {
    /// Water that reached the puck, ml, as the DE1 measured it then.
    pub v_ml: f32,
    /// `C_now / C_shot`: the same water read at today's multiplier.
    pub rescale: f32,
    /// The dose, grams.
    pub dose_g: f32,
    /// The settled cup weight, grams.
    pub settled_g: f32,
    /// The core saw the whole shot (no unseen start, mirror or estimated
    /// stop): its water isn't undercounted, so it may bound a blind shot.
    pub fully_recorded: bool,
}

impl RetentionSample {
    /// The water that reached the puck, grams, at today's multiplier.
    fn water_g(&self) -> f32 {
        self.v_ml * self.rescale * CUP_DENSITY
    }

    /// The `base_g` this shot implies.
    fn residual(&self) -> f32 {
        self.water_g() - DECENZA_RETENTION.per_dose * self.dose_g - self.settled_g
    }

    /// The cup weight `model` predicts for it.
    fn predict(&self, model: RetentionModel) -> f32 {
        model.cup_g(self.v_ml * self.rescale, self.dose_g)
    }
}

/// The ledger rows of one machine that can teach the fit, oldest first: a
/// trusted scale for the whole shot, a known `C_shot`, a dose, a settled
/// weight, water that reached the puck, an espresso or manual profile, and a
/// cup that stayed put (a [`FlowCalRejection::CupMoved`] row's settled weight
/// isn't the cup's). `c_now` gives a profile's multiplier today; with none,
/// the shot reads as poured.
#[must_use]
pub fn retention_samples(
    rows: &[LedgerRow],
    c_now: impl Fn(&str) -> Option<f32>,
) -> Vec<RetentionSample> {
    rows.iter()
        .filter(|r| r.scale_trusted_whole_shot)
        .filter(|r| {
            matches!(
                r.beverage_type,
                BeverageType::Espresso | BeverageType::Manual
            )
        })
        .filter(|r| r.rejection() != Some(FlowCalRejection::CupMoved))
        .filter_map(|r| {
            let c_shot = r.c_shot.filter(|c| c.is_finite() && *c > 0.0)?;
            let dose_g = r.dose_g.filter(|d| d.is_finite() && *d > 0.0)?;
            let settled_g = r.settled_g.filter(|s| s.is_finite() && *s > 0.0)?;
            let v_ml = Some(r.v_cup_ml).filter(|v| v.is_finite() && *v > 0.0)?;
            let now = r
                .profile_id
                .as_deref()
                .and_then(&c_now)
                .filter(|c| c.is_finite() && *c > 0.0)
                .unwrap_or(c_shot);
            // A multiplier is 0.5–2 (the DE1's register range): a ratio
            // outside 0.25–4 is a corrupt row.
            let rescale = Some(now / c_shot).filter(|r| (0.25..=4.0).contains(r))?;
            Some(RetentionSample {
                v_ml,
                rescale,
                dose_g,
                settled_g,
                fully_recorded: r.rejection() != Some(FlowCalRejection::NotFullyRecorded),
            })
        })
        .collect()
}

/// What the fit found for one machine.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionFit {
    /// The fitted `base_g`, grams, 6 to 15 (the default's 6 g with too few
    /// shots).
    pub base_g: f32,
    /// Qualifying shots the fit took (at most [`RETENTION_SHOTS`]).
    pub shots: u32,
    /// The fit's prequential mean absolute error, grams.
    pub mae_fit: Option<f32>,
    /// The default's, over the same shots.
    pub mae_default: Option<f32>,
    /// The fit predicts better than the default by [`GATE_G`]: the estimate
    /// uses it.
    pub adopted: bool,
}

impl RetentionFit {
    /// The model the estimate uses: the fit when adopted, else the default.
    #[must_use]
    pub fn model(&self) -> RetentionModel {
        if self.adopted {
            RetentionModel {
                per_dose: DECENZA_RETENTION.per_dose,
                base_g: self.base_g.clamp(BASE_MIN_G, BASE_MAX_G),
            }
        } else {
            DECENZA_RETENTION
        }
    }
}

/// The median of `values` (empty: `None`).
fn median(values: &mut [f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f32::total_cmp);
    let n = values.len();
    Some(if n.is_multiple_of(2) {
        f32::midpoint(values[n / 2 - 1], values[n / 2])
    } else {
        values[n / 2]
    })
}

/// The `base_g` the last [`RETENTION_SHOTS`] of `samples` imply, clamped to
/// [`BASE_MIN_G`]..=[`BASE_MAX_G`], or the default's with too few.
fn base_of(samples: &[RetentionSample]) -> f32 {
    if samples.len() < MIN_RETENTION_SHOTS {
        return DECENZA_RETENTION.base_g;
    }
    let from = samples.len().saturating_sub(RETENTION_SHOTS);
    let mut residuals: Vec<f32> = samples[from..]
        .iter()
        .map(RetentionSample::residual)
        .filter(|r| r.is_finite())
        .collect();
    median(&mut residuals).map_or(DECENZA_RETENTION.base_g, |b| {
        b.clamp(BASE_MIN_G, BASE_MAX_G)
    })
}

/// Fit `base_g` to one machine's weighed shots, oldest first (#675):
///
/// - fewer than [`MIN_RETENTION_SHOTS`]: the default;
/// - else the median residual of the last [`RETENTION_SHOTS`], clamped to
///   6–15 g;
/// - adopted only when, predicting each of the last [`RETENTION_SHOTS`]
///   from a fit on earlier shots only (the default while fewer than
///   [`MIN_RETENTION_SHOTS`] came before), its mean absolute error beats the
///   default's by [`GATE_G`].
#[must_use]
pub fn fit_retention(samples: &[RetentionSample]) -> RetentionFit {
    let n = samples.len();
    let shots = u32::try_from(n.min(RETENTION_SHOTS)).unwrap_or(u32::MAX);
    if n < MIN_RETENTION_SHOTS {
        return RetentionFit {
            base_g: DECENZA_RETENTION.base_g,
            shots,
            mae_fit: None,
            mae_default: None,
            adopted: false,
        };
    }
    let base_g = base_of(samples);
    let (mut err_fit, mut err_default) = (0.0_f64, 0.0_f64);
    let checked = n.min(RETENTION_SHOTS);
    for j in n - checked..n {
        let earlier = &samples[j.saturating_sub(RETENTION_SHOTS)..j];
        let model = RetentionModel {
            per_dose: DECENZA_RETENTION.per_dose,
            base_g: base_of(earlier),
        };
        let s = samples[j];
        err_fit += f64::from((s.predict(model) - s.settled_g).abs());
        err_default += f64::from((s.predict(DECENZA_RETENTION) - s.settled_g).abs());
    }
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let (mae_fit, mae_default) = (
        (err_fit / checked as f64) as f32,
        (err_default / checked as f64) as f32,
    );
    RetentionFit {
        base_g,
        shots,
        mae_fit: Some(mae_fit),
        mae_default: Some(mae_default),
        adopted: base_g > DECENZA_RETENTION.base_g
            && mae_fit.is_finite()
            && mae_default.is_finite()
            && mae_fit + GATE_G <= mae_default,
    }
}

/// The quantile of the residuals the blind bound takes (#753).
pub const BLIND_QUANTILE: f32 = 0.9;
/// What the blind bound adds on top, grams: the flow meter reading high,
/// and a shot keeping back more than the ledger's highest.
pub const BLIND_MARGIN_G: f32 = 5.0;
/// The widest spread (90th less 10th percentile of the residuals) a ledger
/// may show and still bound a blind shot, grams: wider, its shots don't
/// agree (a basket changed, a scale read wrong), and it bounds nothing.
pub const BLIND_SPREAD_MAX_G: f32 = 10.0;
/// The least the bound keeps out of the cup, past `0.95 × dose`: Decenza's
/// 6 g, the no-scale estimate's own.
pub const BLIND_FLOOR_G: f32 = DECENZA_RETENTION.base_g;

/// The share of the leg's water the margin grows to past [`BLIND_MARGIN_G`]:
/// the DE1's flow meter reads within a few percent, and its error grows
/// with the water.
pub const BLIND_MARGIN_SHARE: f32 = 0.05;
/// How far this shot's dose may sit from the median dose of the bound's
/// shots, grams: a basket change usually comes with a new dose, and the
/// ledger knows nothing of the new basket.
pub const BLIND_DOSE_MAX_DIFF_G: f32 = 1.5;

/// What this machine keeps out of the cup on a shot, from its weighed shots
/// (#753): a blind espresso stops once the water that reached the puck
/// reaches [`BlindBound::leg_g`]. From the last [`RETENTION_SHOTS`] whole
/// samples, each grams of water past the cup: `0.95 × dose` plus their
/// residuals' [`BLIND_QUANTILE`]; plus the residual of the shot that kept
/// the most; and Decenza's `0.95 × dose + `[`BLIND_FLOOR_G`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlindBound {
    /// `0.95 × dose + p90`, before the margin.
    pub high_g: f32,
    /// `0.95 × dose +` the highest residual.
    pub most_g: f32,
    /// `0.95 × dose + 6`.
    pub floor_g: f32,
    /// The margin goes on top of `high_g`: a ledger's bound. The no-scale
    /// default is already the top of the range and takes none.
    pub margin: bool,
}

impl BlindBound {
    /// The water that reached the puck, grams, at which a blind shot with a
    /// `target_g` target stops: past the 90th percentile by the margin,
    /// `max(5 g, 5 % of that water)`, and never under the highest row or
    /// the floor.
    #[must_use]
    pub fn leg_g(&self, target_g: f32) -> f32 {
        let high = target_g + self.high_g;
        let with_margin = if self.margin {
            (high + BLIND_MARGIN_G).max(high / (1.0 - BLIND_MARGIN_SHARE))
        } else {
            high
        };
        with_margin
            .max(target_g + self.most_g)
            .max(target_g + self.floor_g)
    }
}

/// The blind bound for a `dose_g` shot on this machine ([`BlindBound`]).
///
/// `None`, and the backstop alone ends a blind shot: with no dose; under
/// [`MIN_RETENTION_SHOTS`] whole samples (a shot the core didn't see whole
/// undercounts its water); a spread (90th less 10th percentile) over
/// [`BLIND_SPREAD_MAX_G`]; or a dose more than [`BLIND_DOSE_MAX_DIFF_G`]
/// from the samples' median. The window is the ledger's recency: a machine
/// whose shots changed shows it as spread until the old ones leave it.
///
/// **Known limit: a change no weighed shot shows yet.** The bound is what
/// this machine's past weighed shots kept out of the cup. A shot that keeps
/// more than any of them did stops early by the difference past the margin:
/// the same dose in a basket with more headspace, a flow meter reading high
/// in a regime never weighed, or a dose typed under the real one. No ledger
/// can see it, since every row it holds predates the change, and the rows
/// agree with each other, so the spread check passes. The margin (5 g, or
/// 5 % of the water) and the 6 g a stop may land short of the target absorb
/// about 10 ml of extra
/// headspace, which the model draws; more needs a same-dose basket change
/// and a blind shot before any weighed shot on the new basket. The first
/// weighed shots after the change close it: they widen the spread past
/// [`BLIND_SPREAD_MAX_G`], which turns the bound off, and once they fill
/// the window the bound is the new basket's.
#[must_use]
pub fn blind_bound(samples: &[RetentionSample], dose_g: f32) -> Option<BlindBound> {
    if !(dose_g.is_finite() && dose_g > 0.0) {
        return None;
    }
    let whole: Vec<&RetentionSample> = samples.iter().filter(|s| s.fully_recorded).collect();
    let recent = &whole[whole.len().saturating_sub(RETENTION_SHOTS)..];
    if recent.len() < MIN_RETENTION_SHOTS {
        return None;
    }
    let mut doses: Vec<f32> = recent.iter().map(|s| s.dose_g).collect();
    doses.sort_by(f32::total_cmp);
    let median_dose = doses[doses.len() / 2];
    if (dose_g - median_dose).abs() > BLIND_DOSE_MAX_DIFF_G {
        return None;
    }
    let mut residuals: Vec<f32> = recent.iter().map(|s| s.residual()).collect();
    if residuals.iter().any(|r| !r.is_finite()) {
        return None;
    }
    residuals.sort_by(f32::total_cmp);
    let last = residuals.len() - 1;
    // The 90th percentile rounds up and the 10th down: the spread and the
    // bound both read the wider side.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let at = |q: f32, up: bool| {
        let i = q * last as f32;
        (if up { i.ceil() } else { i.floor() } as usize).min(last)
    };
    let high = residuals[at(BLIND_QUANTILE, true)];
    let low = residuals[at(1.0 - BLIND_QUANTILE, false)];
    if high - low > BLIND_SPREAD_MAX_G {
        return None;
    }
    let kept = DECENZA_RETENTION.per_dose * dose_g;
    Some(BlindBound {
        high_g: kept + high,
        most_g: kept + residuals[last],
        floor_g: kept + BLIND_FLOOR_G,
        margin: true,
    })
}

/// What a no-scale shot's water leg takes with no ledger that can say
/// (#753, #778): `0.95 × dose + `[`BASE_MAX_G`], the top of the range a
/// machine keeps out of the cup, with no margin past it. Decenza's 6 g
/// base, which the estimate shows, stopped a puck that keeps more early.
///
/// **Known limit of the opt-in.** With no ledger that can say, a machine
/// that keeps less than this runs long by the difference (about 9 g on
/// Decenza's 6 g base), and one that keeps more than this, past the range
/// the refit takes, still stops early by the excess. Weighed shots close
/// both: once the ledger can say, the leg is this machine's
/// ([`blind_bound`]).
#[must_use]
pub fn no_scale_default_bound(dose_g: f32) -> Option<BlindBound> {
    if !(dose_g.is_finite() && dose_g > 0.0) {
        return None;
    }
    let kept = DECENZA_RETENTION.per_dose * dose_g;
    Some(BlindBound {
        high_g: kept + BASE_MAX_G,
        most_g: kept + BASE_MAX_G,
        floor_g: kept + BLIND_FLOOR_G,
        margin: false,
    })
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;
    use crate::flow_calibration::{RULE_VERSION, RowOutcome};

    /// A shot on a machine keeping `base` g, with a little noise.
    fn shot(base: f32, dose: f32, settled: f32, noise: f32) -> RetentionSample {
        let v = settled + 0.95 * dose + base + noise;
        RetentionSample {
            v_ml: v,
            rescale: 1.0,
            dose_g: dose,
            settled_g: settled,
            fully_recorded: true,
        }
    }

    fn machine(base: f32, n: usize) -> Vec<RetentionSample> {
        (0..n)
            .map(|i| {
                let noise = [0.2, -0.3, 0.1, -0.1, 0.25, -0.2][i % 6];
                shot(base, 18.0 + (i % 3) as f32, 36.0 + (i % 5) as f32, noise)
            })
            .collect()
    }

    #[test]
    fn retention_recovers_a_known_base_within_0_3_g() {
        let fit = fit_retention(&machine(9.0, 20));
        assert!((fit.base_g - 9.0).abs() <= 0.3, "{fit:?}");
        assert!(fit.adopted, "{fit:?}");
        assert_eq!(fit.shots, 20);
        assert!((fit.model().base_g - 9.0).abs() <= 0.3);
    }

    #[test]
    fn one_cup_removed_shot_does_not_move_base() {
        let mut shots = machine(9.0, 20);
        let before = fit_retention(&shots).base_g;
        // The cup lifted early: settled far under what poured.
        shots[12].settled_g = 5.0;
        let after = fit_retention(&shots).base_g;
        assert!((after - before).abs() <= 0.3, "{before} → {after}");
    }

    /// A shot whose residual (the base it implies) is exactly `base`.
    fn exact(base: f32) -> RetentionSample {
        shot(base, 18.0, 36.0, 0.0)
    }

    #[test]
    fn prequential_gate_rejects_an_in_sample_only_win() {
        // 9 shots at the default's 6 g, then 11 at 9.5 g. In sample the
        // median (9.5 g) beats the default by 0.35 g, but predicting each
        // shot from the earlier ones only wins 0.26 g: under the 0.3 g gate.
        let mut shots: Vec<RetentionSample> = (0..9).map(|_| exact(6.0)).collect();
        shots.extend((0..11).map(|_| exact(9.5)));
        let in_sample = |b: f32| shots.iter().map(|s| (s.residual() - b).abs()).sum::<f32>() / 20.0;
        assert!(
            in_sample(6.0) - in_sample(9.5) >= GATE_G,
            "an in-sample win"
        );
        let fit = fit_retention(&shots);
        assert!((fit.base_g - 9.5).abs() < 1e-3, "{fit:?}");
        assert!(!fit.adopted, "{fit:?}");
        assert_eq!(fit.model(), DECENZA_RETENTION);
        // The same machine a few shots on, its fit now proven: adopted.
        shots.extend((0..6).map(|_| exact(9.5)));
        assert!(fit_retention(&shots).adopted);
        // And a machine the default already fits keeps it.
        assert!(!fit_retention(&machine(6.0, 20)).adopted);
    }

    #[test]
    fn base_is_clamped_to_6_15_g() {
        // Never under Decenza's 6 g: a learned estimate is never above the
        // default's, so it can't stop a shot earlier.
        let low = fit_retention(&machine(1.0, 20));
        assert!((low.base_g - BASE_MIN_G).abs() < 1e-6, "{low:?}");
        assert!(!low.adopted);
        assert_eq!(low.model(), DECENZA_RETENTION);
        let high = fit_retention(&machine(25.0, 20));
        assert!((high.base_g - BASE_MAX_G).abs() < 1e-6, "{high:?}");
        assert!(high.model().base_g <= BASE_MAX_G);
    }

    #[test]
    fn fewer_than_8_shots_keep_the_default() {
        let fit = fit_retention(&machine(9.0, 7));
        assert!(!fit.adopted);
        assert_eq!(fit.shots, 7);
        assert_eq!(fit.model(), DECENZA_RETENTION);
        assert!(fit.mae_fit.is_none());
        assert!(fit_retention(&machine(9.0, 8)).mae_fit.is_some());
    }

    #[test]
    fn only_the_last_20_shots_count() {
        let mut shots = machine(14.0, 30);
        shots.splice(30..30, machine(9.0, 20));
        let fit = fit_retention(&shots);
        assert!((fit.base_g - 9.0).abs() <= 0.3, "{fit:?}");
    }

    fn row(c_shot: Option<f32>, profile: &str) -> LedgerRow {
        LedgerRow {
            shot_id: "s".into(),
            seq: 0,
            profile_id: Some(profile.into()),
            profile_fingerprint: Some("fp".into()),
            beverage_type: BeverageType::Espresso,
            fw_build: Some(1352),
            scale_model: Some("Bookoo".into()),
            c_shot,
            rule_version: RULE_VERSION,
            outcome: RowOutcome::Ideal(1.0),
            window: None,
            v_cup_ml: 70.0,
            settled_g: Some(36.0),
            dose_g: Some(18.0),
            scale_trusted_whole_shot: true,
        }
    }

    #[test]
    fn c_now_rescales_shots_poured_at_an_older_multiplier() {
        // Poured at ×1.00, the profile now at ×1.10: the same water reads 10 %
        // more today.
        let samples = retention_samples(&[row(Some(1.0), "a")], |_| Some(1.1));
        assert!((samples[0].rescale - 1.1).abs() < 1e-6);
        assert!((samples[0].water_g() - 77.0).abs() < 1e-3);
        // A profile Crema has no value for reads as poured.
        let as_poured = retention_samples(&[row(Some(1.2), "b")], |_| None);
        assert!((as_poured[0].rescale - 1.0).abs() < 1e-6);
    }

    #[test]
    fn only_trusted_weighed_espresso_shots_qualify() {
        let ok = row(Some(1.0), "a");
        let mut untrusted = ok.clone();
        untrusted.scale_trusted_whole_shot = false;
        let mut unknown_c = ok.clone();
        unknown_c.c_shot = None;
        let mut no_dose = ok.clone();
        no_dose.dose_g = None;
        let mut no_settle = ok.clone();
        no_settle.settled_g = None;
        let mut filter = ok.clone();
        filter.beverage_type = BeverageType::Pourover;
        let mut moved = ok.clone();
        moved.reject(FlowCalRejection::CupMoved);
        let mut rejected = ok.clone();
        rejected.reject(FlowCalRejection::OffTarget);
        let mut manual = ok.clone();
        manual.beverage_type = BeverageType::Manual;
        let rows = [
            ok, untrusted, unknown_c, no_dose, no_settle, filter, moved, rejected, manual,
        ];
        assert_eq!(
            retention_samples(&rows, |_| None).len(),
            3,
            "ok, a rejected row, manual"
        );
    }

    /// Whatever the shots, a learned estimate is never above the default's:
    /// a stop on it can't fire earlier.
    #[test]
    fn a_learned_estimate_is_never_above_the_default() {
        let mut seed = 7_u64;
        let mut next = |n: u32| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) % u64::from(n)) as f32
        };
        for _ in 0..500 {
            let n = 1 + next(40) as usize;
            let shots: Vec<RetentionSample> = (0..n)
                .map(|_| RetentionSample {
                    v_ml: next(120),
                    rescale: 0.5 + next(100) / 100.0,
                    dose_g: next(25),
                    settled_g: next(80),
                    fully_recorded: true,
                })
                .collect();
            let fit = fit_retention(&shots);
            let model = fit.model();
            assert!(model.base_g >= DECENZA_RETENTION.base_g, "{fit:?}");
            assert!(model.base_g <= BASE_MAX_G, "{fit:?}");
            for v in [0.0, 10.0, 40.0, 80.0] {
                for d in [7.0, 18.0, 22.0] {
                    assert!(model.cup_g(v, d) <= DECENZA_RETENTION.cup_g(v, d) + 1e-4);
                }
            }
        }
    }

    #[test]
    fn the_median_of_odd_and_even_counts() {
        assert_eq!(median(&mut [5.0, 1.0, 4.0, 2.0, 3.0]), Some(3.0));
        assert_eq!(median(&mut [4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&mut []), None);
    }

    #[test]
    fn a_fit_needs_8_earlier_shots() {
        let at = |n| base_of(&(0..n).map(|_| exact(9.0)).collect::<Vec<_>>());
        assert!((at(3) - 6.0).abs() < 1e-6);
        assert!((at(7) - 6.0).abs() < 1e-6);
        assert!((at(8) - 9.0).abs() < 1e-3);
    }

    #[test]
    fn the_gate_checks_exactly_the_last_20_shots() {
        // 30 shots each implying 9 g: every shot from the 11th on is
        // predicted from 8 or more earlier ones, so the fit is exact on the
        // last 20 and the default is 3 g out on each.
        let fit = fit_retention(&(0..30).map(|_| exact(9.0)).collect::<Vec<_>>());
        assert!(fit.mae_fit.is_some_and(|e| e.abs() < 1e-3), "{fit:?}");
        assert!(
            fit.mae_default.is_some_and(|e| (e - 3.0).abs() < 1e-3),
            "{fit:?}"
        );
        // With 10, the first 8 have fewer than 8 before them: the default
        // predicts them.
        let fit = fit_retention(&(0..10).map(|_| exact(9.0)).collect::<Vec<_>>());
        assert!(
            fit.mae_fit.is_some_and(|e| (e - 2.4).abs() < 1e-3),
            "{fit:?}"
        );
        assert!(
            fit.mae_default.is_some_and(|e| (e - 3.0).abs() < 1e-3),
            "{fit:?}"
        );
    }

    #[test]
    fn the_fit_reads_old_shots_at_todays_multiplier() {
        // Poured at ×0.80 of today: each shot's water reads 25 % more now.
        let shots: Vec<RetentionSample> = machine(9.0, 20)
            .into_iter()
            .map(|mut s| {
                s.v_ml /= 1.25;
                s.rescale = 1.25;
                s
            })
            .collect();
        let fit = fit_retention(&shots);
        assert!((fit.base_g - 9.0).abs() <= 0.3, "{fit:?}");
        // The first 8 are predicted from the default (3 g out), the rest
        // from the fit (the noise).
        assert!(fit.mae_fit.is_some_and(|e| e < 1.5), "{fit:?}");
        assert!(
            fit.mae_default.is_some_and(|e| (e - 3.0).abs() < 0.3),
            "{fit:?}"
        );
        assert!(fit.adopted);
    }

    #[test]
    fn a_row_with_a_zero_negative_or_non_finite_field_is_dropped() {
        for bad in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            let mut c = row(Some(1.0), "a");
            c.c_shot = Some(bad);
            let mut d = row(Some(1.0), "a");
            d.dose_g = Some(bad);
            let mut w = row(Some(1.0), "a");
            w.settled_g = Some(bad);
            let mut v = row(Some(1.0), "a");
            v.v_cup_ml = bad;
            for r in [c, d, w, v] {
                assert!(retention_samples(&[r], |_| None).is_empty(), "{bad}");
            }
        }
    }

    #[test]
    fn a_bad_current_multiplier_reads_as_poured() {
        for bad in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            let s = retention_samples(&[row(Some(1.1), "a")], |_| Some(bad));
            assert_eq!(s.len(), 1, "{bad}");
            assert!((s[0].rescale - 1.0).abs() < 1e-6, "{bad}");
        }
    }

    #[test]
    fn a_ratio_outside_a_quarter_to_four_is_a_corrupt_row() {
        let kept = |now: f32| retention_samples(&[row(Some(1.0), "a")], |_| Some(now)).len();
        assert_eq!(kept(4.0), 1);
        assert_eq!(kept(0.25), 1);
        assert_eq!(kept(4.01), 0);
        assert_eq!(kept(0.24), 0);
    }

    fn sample(residual: f32) -> RetentionSample {
        // 18 g dose, 36 g in the cup: water = 36 + 17.1 + residual.
        RetentionSample {
            v_ml: 36.0 + 0.95 * 18.0 + residual,
            rescale: 1.0,
            dose_g: 18.0,
            settled_g: 36.0,
            fully_recorded: true,
        }
    }

    #[test]
    fn the_blind_bound_takes_the_ledgers_high_residual_and_a_margin() {
        let samples: Vec<RetentionSample> =
            (0..20).map(|i| sample(10.0 + 0.2 * i as f32)).collect();
        // Residuals 10.0 to 13.8: the 90th percentile, rounded up, is the
        // second highest (13.6).
        let bound = blind_bound(&samples, 18.0).expect("a bound");
        let leg = bound.leg_g(36.0);
        assert!(
            (leg - (36.0 + 17.1 + 13.6 + BLIND_MARGIN_G)).abs() < 1e-3,
            "{leg}"
        );
        // Only the last 20 count: older shots that kept back more don't.
        let mut older: Vec<RetentionSample> = (0..5).map(|_| sample(40.0)).collect();
        older.extend(samples.iter().copied());
        assert_eq!(blind_bound(&older, 18.0), Some(bound));
    }

    #[test]
    fn the_blind_bound_needs_enough_shots_a_dose_and_agreement() {
        let few: Vec<RetentionSample> = (0..7).map(|_| sample(10.0)).collect();
        assert_eq!(blind_bound(&few, 18.0), None, "under 8 shots");
        let eight: Vec<RetentionSample> = (0..8).map(|_| sample(10.0)).collect();
        assert!(blind_bound(&eight, 18.0).is_some());
        assert_eq!(blind_bound(&eight, 0.0), None, "no dose");
        // Shots that disagree by more than 10 g bound nothing: a basket change,
        // a scale reading high on some.
        let mut split: Vec<RetentionSample> = (0..10).map(|_| sample(10.0)).collect();
        split.extend((0..10).map(|_| sample(25.0)));
        assert_eq!(blind_bound(&split, 18.0), None);
    }

    #[test]
    fn the_blind_bound_never_keeps_less_than_decenzas_retention() {
        // A machine whose shots say it keeps back almost nothing.
        let samples: Vec<RetentionSample> = (0..10).map(|_| sample(-10.0)).collect();
        let leg = blind_bound(&samples, 18.0).expect("a bound").leg_g(36.0);
        assert!((leg - (36.0 + 17.1 + BLIND_FLOOR_G)).abs() < 1e-3, "{leg}");
    }

    #[test]
    fn the_blind_bound_covers_the_shot_that_kept_the_most() {
        // 19 shots at 10 g and one at 14.9 g: the 90th percentile is 10 g,
        // and the margin alone (15 g) would sit just over the top row; at
        // 16 g, the top row is the bound.
        let mut samples: Vec<RetentionSample> = (0..19).map(|_| sample(10.0)).collect();
        samples.push(sample(16.0));
        let leg = blind_bound(&samples, 18.0).expect("a bound").leg_g(36.0);
        assert!((leg - (36.0 + 17.1 + 16.0)).abs() < 1e-3, "{leg}");
    }

    #[test]
    fn a_shot_seen_in_part_bounds_nothing() {
        let mut samples: Vec<RetentionSample> = (0..8).map(|_| sample(10.0)).collect();
        assert!(blind_bound(&samples, 18.0).is_some());
        samples[3].fully_recorded = false;
        assert_eq!(blind_bound(&samples, 18.0), None, "7 whole shots");
    }

    #[test]
    fn a_dose_far_from_the_ledgers_bounds_nothing() {
        let samples: Vec<RetentionSample> = (0..10).map(|_| sample(10.0)).collect();
        assert!(blind_bound(&samples, 19.5).is_some(), "1.5 g off");
        assert_eq!(blind_bound(&samples, 19.6), None, "a new basket, likely");
        assert_eq!(blind_bound(&samples, 16.4), None);
    }

    #[test]
    fn the_margin_grows_with_the_water() {
        let samples: Vec<RetentionSample> = (0..10).map(|_| sample(10.0)).collect();
        let bound = blind_bound(&samples, 18.0).expect("a bound");
        // 36 g: 63.1 g of water past the cup, 5 % of it under 5 g.
        assert!((bound.leg_g(36.0) - (36.0 + 27.1 + 5.0)).abs() < 1e-3);
        // 100 g: 127.1 g, the margin 5 % of the leg (6.7 g).
        let leg = bound.leg_g(100.0);
        assert!((leg - 127.1 / 0.95).abs() < 1e-2, "{leg}");
        assert!((leg - 127.1 - 0.05 * leg).abs() < 1e-2);
    }

    #[test]
    fn the_no_scale_default_keeps_the_top_of_the_range_out() {
        let bound = no_scale_default_bound(18.0).expect("a default");
        assert!((bound.leg_g(36.0) - (36.0 + 17.1 + BASE_MAX_G)).abs() < 1e-3);
        assert_eq!(no_scale_default_bound(0.0), None);
    }
}
