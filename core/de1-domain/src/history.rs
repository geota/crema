//! Persistable shot history.
//!
//! The core is sans-IO, so it does not write files — but the *format* of a
//! stored shot is domain knowledge, so it is defined and versioned here. A
//! [`StoredShot`] wraps a completed [`ShotRecord`] with the context needed to
//! make sense of it later: the profile pulled, why it stopped, a wall-clock
//! timestamp, and the barista's journal notes.
//!
//! [`StoredShot::to_json`] / [`StoredShot::from_json`] give a stable,
//! human-readable serialization; the shell decides where the bytes live — a
//! file per shot, a database, an upload.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bean::ShotBean;
use crate::error::DomainError;
use crate::ids::new_shot_id;
use crate::profile::Profile;
use crate::shot::ShotRecord;
use crate::stop::StopReason;

/// Schema version stamped into every [`StoredShot`]. Bump it when the stored
/// shape changes incompatibly; readers branch on [`StoredShot::format_version`].
///
/// `v2` dropped unit-suffixed field names from the persisted shape:
/// [`ShotMetadata::dose`] (was `dose_in_g`), [`ShotMetadata::yield_out`] (was
/// `yield_out_g`), [`StoredShot::recorded_at`] (was `recorded_at_unix_ms`),
/// [`ShotRecord::duration`] / [`TimedSample::elapsed`] (were `_ms` `u64`s,
/// now serde-default `Duration`s with `{secs, nanos}`).
pub const STORED_SHOT_FORMAT_VERSION: u32 = 3;

/// Barista-supplied journal metadata for a shot. Every field is optional — a
/// shot can be stored with none of it and annotated afterwards.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotMetadata {
    /// Dry coffee dose, grams.
    pub dose: Option<f32>,
    /// Weight in the cup, grams.
    pub yield_out: Option<f32>,
    /// Bean / roaster description.
    pub beans: Option<String>,
    /// Grinder setting used.
    pub grinder_setting: Option<String>,
    /// Free-form tasting notes.
    pub notes: Option<String>,
    /// Forward-looking dial-in plan — what to change on the *next* shot
    /// ("go finer, +2 drops"). Kept apart from `notes` (how this shot
    /// tasted) so the brew screen can surface it when the bag is next
    /// selected. Local workflow state: not exported to Visualizer.
    pub next_plan: Option<String>,
    /// Personal rating, 1–5.
    pub rating: Option<u8>,
    /// Total dissolved solids in the beverage, percent — typically from a
    /// refractometer reading.
    pub tds: Option<f32>,
    /// Extraction yield, percent — the fraction of the dry dose extracted into
    /// the cup.
    pub extraction_yield: Option<f32>,
    /// Water in, grams — the pour total for filter / immersion brews.
    /// Distinct from `yield_out` (beverage in the cup): a 15 g / 250 g
    /// V60 speaks its ratio in water-in (1:16.7), an espresso in
    /// beverage-out. `None` on espresso rows.
    pub water_g: Option<f32>,
    /// Who made the shot. Exported as de1app's `my_name` (which Visualizer
    /// reads as `barista`) and decaid's `workflow.context.baristaName`.
    /// Omitted from the JSON when unset, so older records and fixtures stay
    /// byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barista: Option<String>,
    /// Who drank it. Exported as de1app's `drinker_name` and decaid's
    /// `workflow.context.drinkerName`; Visualizer has no field for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drinker: Option<String>,
    /// How the shot's yield target was held (#658): stamped only for a ratio
    /// target (absent = grams), so a grams shot's JSON is unchanged. The
    /// target itself is always grams ([`StoredShot::yield_target`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_mode: Option<crate::yield_target::YieldMode>,
    /// The ratio (1:x) the yield target came from, in ratio mode only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ratio: Option<f32>,
    /// Where [`dose`](Self::dose) came from (#664): the dose scale, typed,
    /// or the profile. An edit in shot detail makes it `typed`. Omitted when
    /// absent (older shots, imports, a shot with no dose).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dose_source: Option<DoseSource>,
    /// The dose scale's capture this shot locked at its start (#664), kept
    /// through a later edit ("18.4 g · typed (weighed 18.1 g)"). Omitted
    /// when the shot used no capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dose_weighed: Option<DoseWeighed>,
}

/// Where a shot's dose came from (#664, `dual-scale.md`).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DoseSource {
    /// A dose-scale capture made after the previous shot started.
    Scale,
    /// Typed (this cup's dose, or a shot-detail edit).
    Typed,
    /// The profile's dose (or the app defaults' with no profile).
    Profile,
}

/// The dose-scale capture a shot locked at its start (#664).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoseWeighed {
    /// The steady weight, grams.
    pub grams: f32,
    /// When it was captured, Unix ms.
    #[typeshare(serialized_as = "U64")]
    pub at_ms: u64,
    /// The dose scale's model ("Lunar"), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<String>,
}

impl ShotMetadata {
    /// The brew ratio (yield ÷ dose), if both weights are recorded and the
    /// dose is positive. Delegates to the free [`brew_ratio`] helper so
    /// every consumer — Crema's history store, an Android shell, the
    /// web ratio label — produces an identical number from the same
    /// inputs.
    pub fn brew_ratio(&self) -> Option<f32> {
        brew_ratio(self.dose?, self.yield_out?)
    }
}

/// Compute the brew ratio (yield ÷ dose) for a pair of weights in grams.
///
/// Returns `None` for a non-positive dose, a non-finite operand, or a
/// non-finite quotient — never panics. The result is the `N` in `1:N`
/// style labels (the shell formats the string).
pub fn brew_ratio(dose: f32, yield_out: f32) -> Option<f32> {
    if !dose.is_finite() || !yield_out.is_finite() || dose <= 0.0 {
        return None;
    }
    let r = yield_out / dose;
    if r.is_finite() { Some(r) } else { None }
}

/// The `1:N` label for a ratio — the brew ratio (yield per gram of dose) or a
/// hot-water ratio (water per gram of shot): one decimal with a trailing
/// ".0" dropped, so `1:3`, `1:2.5`; `1:—` when the ratio is missing or not
/// finite. One formatter, so every ratio reads the same on both shells.
#[must_use]
pub fn ratio_label(ratio: Option<f32>) -> String {
    match ratio.filter(|r| r.is_finite()) {
        Some(r) => {
            let tenths = format!("{r:.1}");
            format!("1:{}", tenths.strip_suffix(".0").unwrap_or(&tenths))
        }
        None => "1:\u{2014}".to_owned(),
    }
}

#[cfg(test)]
mod ratio_tests {
    use super::brew_ratio;

    #[test]
    fn standard_shot() {
        assert_eq!(brew_ratio(18.0, 36.0), Some(2.0));
    }

    #[test]
    fn ristretto() {
        let r = brew_ratio(20.0, 30.0).expect("finite quotient");
        assert!((r - 1.5).abs() < f32::EPSILON);
    }

    #[test]
    fn missing_or_invalid() {
        assert_eq!(brew_ratio(0.0, 36.0), None);
        assert_eq!(brew_ratio(-1.0, 36.0), None);
        assert_eq!(brew_ratio(18.0, f32::NAN), None);
        assert_eq!(brew_ratio(f32::INFINITY, 36.0), None);
    }
}

/// One shot's inputs to the History summary strip — a light projection
/// so the FFI ships five numbers per row, not whole telemetry records.
/// The shells build it from what they hold: web derives the weights via
/// `ShotRecord::peaks`; Android reads its denormalized row fields.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShotStatInput {
    /// Total shot duration, milliseconds.
    #[typeshare(serialized_as = "I64")]
    pub duration_ms: u64,
    /// Final settled scale weight (the yield), grams, or `None` without
    /// a scale.
    pub final_weight_g: Option<f32>,
    /// Peak scale weight, grams — the yield fallback when the final
    /// weight is missing (a cup lifted before settle still counts).
    pub peak_weight_g: Option<f32>,
    /// Dose, grams (from the profile at capture), or `None`.
    pub dose_g: Option<f32>,
    /// Star rating 1..=5; `None` / 0 = unrated.
    pub rating: Option<u8>,
}

/// Summary metrics over a (filter/range-scoped) set of shots — the
/// History page's stat strip. `None` means "no data" (render as "—").
/// One derivation for every shell (review #41: Android ignored the
/// peak-weight fallback, so a lifted-cup shot dropped out of its
/// averages while the web counted it).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStats {
    /// Number of shots in the set (all of them, not just weighed ones).
    pub count: u32,
    /// Total weight dispensed, grams, over shots with a usable yield.
    pub total_weight_g: Option<f32>,
    /// Mean yield weight, grams ("Avg weight").
    pub avg_weight_g: Option<f32>,
    /// Mean brew ratio (yield ÷ dose) over shots that recorded both.
    pub avg_ratio: Option<f32>,
    /// Mean shot duration, seconds (unrounded — the shell formats).
    pub avg_time_s: Option<f32>,
    /// Mean star rating over rated (1..=5) shots.
    pub avg_rating: Option<f32>,
}

/// Derive the History stat strip over `shots`.
///
/// Per-shot yield = `final_weight_g ?? peak_weight_g`, kept only when
/// positive; the ratio additionally needs a positive dose; the rating
/// average skips unrated (`None` / 0) rows; the time average runs over
/// every shot. Mirrors the web history page's derivations, which were
/// the verified reference.
// Sums run in f64 (#310): at 20,000 rows the duration total passes 8e8 ms,
// where an f32 step is 64 ms, so an f32 total drifts. Results are display
// values and stay f32.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
#[must_use]
pub fn history_stats(shots: &[ShotStatInput]) -> HistoryStats {
    let yield_of = |s: &ShotStatInput| {
        s.final_weight_g
            .or(s.peak_weight_g)
            .filter(|y| y.is_finite() && *y > 0.0)
    };
    let yields: Vec<f32> = shots.iter().filter_map(&yield_of).collect();
    let ratios: Vec<f32> = shots
        .iter()
        .filter_map(|s| {
            let y = yield_of(s)?;
            let d = s.dose_g.filter(|d| d.is_finite() && *d > 0.0)?;
            Some(y / d)
        })
        .collect();
    let ratings: Vec<f32> = shots
        .iter()
        .filter_map(|s| s.rating.filter(|r| *r > 0).map(f32::from))
        .collect();
    HistoryStats {
        count: u32::try_from(shots.len()).unwrap_or(u32::MAX),
        total_weight_g: if yields.is_empty() {
            None
        } else {
            Some(sum_f64(&yields) as f32)
        },
        avg_weight_g: mean_f64(&yields),
        avg_ratio: mean_f64(&ratios),
        avg_time_s: if shots.is_empty() {
            None
        } else {
            Some(
                (shots.iter().map(|s| s.duration_ms as f64).sum::<f64>()
                    / shots.len() as f64
                    / 1000.0) as f32,
            )
        },
        avg_rating: mean_f64(&ratings),
    }
}

/// `v`'s sum, in f64.
pub(crate) fn sum_f64(v: &[f32]) -> f64 {
    v.iter().map(|x| f64::from(*x)).sum()
}

/// `v`'s mean, summed in f64, or `None` for no values.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub(crate) fn mean_f64(v: &[f32]) -> Option<f32> {
    if v.is_empty() {
        None
    } else {
        Some((sum_f64(v) / v.len() as f64) as f32)
    }
}

#[cfg(test)]
mod stats_tests {
    use super::*;

    fn shot(
        duration_ms: u64,
        final_g: Option<f32>,
        peak_g: Option<f32>,
        dose_g: Option<f32>,
        rating: Option<u8>,
    ) -> ShotStatInput {
        ShotStatInput {
            duration_ms,
            final_weight_g: final_g,
            peak_weight_g: peak_g,
            dose_g,
            rating,
        }
    }

    /// #310: at 20,000 rows an f32 sum drifts. The totals stay within 0.1%
    /// of an exact sum.
    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn a_20000_row_history_sums_within_a_tenth_of_a_percent() {
        let rows: Vec<ShotStatInput> = (0..20_000_u64)
            .map(|i| {
                let yield_g = 30.0 + (i % 97) as f32 * 0.137;
                shot(
                    25_000 + (i % 41) * 997,
                    Some(yield_g),
                    None,
                    Some(18.0),
                    None,
                )
            })
            .collect();
        let exact_weight: f64 = rows
            .iter()
            .map(|r| f64::from(r.final_weight_g.unwrap()))
            .sum();
        let exact_time: f64 =
            rows.iter().map(|r| r.duration_ms as f64).sum::<f64>() / 20_000.0 / 1000.0;
        let s = history_stats(&rows);
        let off = |got: f32, want: f64| (f64::from(got) - want).abs() / want;
        assert!(
            off(s.total_weight_g.unwrap(), exact_weight) < 0.001,
            "{s:?} vs {exact_weight}"
        );
        assert!(
            off(s.avg_time_s.unwrap(), exact_time) < 0.001,
            "{s:?} vs {exact_time}"
        );
        assert!(off(s.avg_weight_g.unwrap(), exact_weight / 20_000.0) < 0.001);
        // And no drift at all: summed in f64, each is the exact value rounded
        // once. Summed in f32 they're off by more than one rounding.
        #[allow(clippy::cast_possible_truncation)]
        {
            assert_eq!(s.total_weight_g, Some(exact_weight as f32));
            assert_eq!(s.avg_time_s, Some(exact_time as f32));
        }
    }

    #[test]
    fn empty_set_is_all_none() {
        let s = history_stats(&[]);
        assert_eq!(s.count, 0);
        assert_eq!(s.total_weight_g, None);
        assert_eq!(s.avg_weight_g, None);
        assert_eq!(s.avg_ratio, None);
        assert_eq!(s.avg_time_s, None);
        assert_eq!(s.avg_rating, None);
    }

    #[test]
    fn final_weight_wins_and_peak_backfills() {
        let s = history_stats(&[
            shot(30_000, Some(36.0), Some(38.0), Some(18.0), Some(4)),
            // No settled final weight (cup lifted early) — the peak counts.
            shot(20_000, None, Some(30.0), Some(15.0), None),
        ]);
        assert_eq!(s.count, 2);
        assert_eq!(s.total_weight_g, Some(66.0));
        assert_eq!(s.avg_weight_g, Some(33.0));
        // Ratios: 36/18 = 2.0, 30/15 = 2.0.
        assert_eq!(s.avg_ratio, Some(2.0));
        assert_eq!(s.avg_time_s, Some(25.0));
        // Only the rated shot counts.
        assert_eq!(s.avg_rating, Some(4.0));
    }

    #[test]
    fn scale_less_shots_still_count_and_still_time() {
        // No weights at all: time averages over everything, the weight
        // aggregates stay None rather than reading 0.
        let s = history_stats(&[shot(30_000, None, None, Some(18.0), Some(0))]);
        assert_eq!(s.count, 1);
        assert_eq!(s.total_weight_g, None);
        assert_eq!(s.avg_ratio, None);
        assert_eq!(s.avg_time_s, Some(30.0));
        // An explicit 0 rating is unrated.
        assert_eq!(s.avg_rating, None);
    }

    #[test]
    fn zero_or_negative_weights_and_doses_are_excluded() {
        let s = history_stats(&[
            shot(30_000, Some(0.0), Some(-2.0), Some(18.0), None),
            shot(30_000, Some(40.0), None, Some(0.0), None),
        ]);
        // Only the 40 g shot has a usable yield; no shot has yield AND dose.
        assert_eq!(s.total_weight_g, Some(40.0));
        assert_eq!(s.avg_ratio, None);
    }
}

/// A completed shot persisted to history: the telemetry plus everything
/// needed to interpret it.
///
/// **Storage shape, not view shape.** Peaks (`peak_weight`,
/// `peak_pressure`, …) are NOT stored — call [`ShotRecord::peaks`] to
/// derive them. The shell's denormalized History rows / detail panel
/// pull peaks from that helper on demand instead of caching them on
/// the record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredShot {
    /// Schema version — see [`STORED_SHOT_FORMAT_VERSION`].
    pub format_version: u32,
    /// Stable id — `shot:<uuid-v7>`. Minted via [`new_shot_id`] for
    /// fresh records; legacy records that pre-date this field get one
    /// stamped in by the serde default so cross-device sync (Visualizer
    /// / future Crema cloud) has a stable handle.
    #[serde(default = "new_shot_id")]
    pub id: String,
    /// When the shot was pulled, Unix epoch milliseconds. The core has no
    /// clock; the shell supplies this.
    pub completed_at: u64,
    /// The active profile's display name at completion time, or `None`
    /// when no active profile was set. Stored separately from the
    /// full `profile` so the History UI can read the name without
    /// paying the JSON cost of the full profile body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_name: Option<String>,
    /// The library id of the profile pulled (custom or built-in), next to
    /// the `profile_name` snapshot: lookups ("Start from last shot") use the
    /// id, display uses the name, so a rename doesn't break the link.
    /// `None` on rows from before the field, and when the profile isn't a
    /// known library profile (one another app loaded). Omitted when absent,
    /// so existing bytes don't change; never sent to Visualizer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// The profile pulled, if known. `serde(default)` — web-persisted
    /// rows may omit optional fields entirely (review #39: the core now
    /// parses shell-persisted rows for the quality analysis, so absence
    /// tolerance is load-bearing, not just defensive).
    #[serde(default)]
    pub profile: Option<Profile>,
    /// Why the shot stopped, if an [`AutoStop`](crate::AutoStop) drove it.
    /// `serde(default)` — same tolerance rationale as `profile`.
    #[serde(default)]
    pub stop_reason: Option<StopReason>,
    /// The weight stop was an estimate: the scale lost
    /// (`StopReason::EstimatedWeight`), or no scale and the flow estimate
    /// (`StopReason::FlowEstimate`). `stop_reason` stays `Weight`, which older
    /// builds parse. Additive; absent means `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop_estimated: bool,
    /// A press of the scale's own button stopped the shot
    /// (`StopReason::ScaleButton`, `scale-buttons.md`). Stored as a manual
    /// stop (`stop_reason` absent), which older builds parse, plus this flag.
    /// Additive; absent means `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop_by_scale_button: bool,
    /// The user stopped the shot from Crema. Additive; absent means `false`,
    /// which on an older shot says nothing (`step_skips` tells them apart).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop_by_user: bool,
    /// The weight target that stopped the shot, grams: the one in force when
    /// the stop fired, which a change during the shot can move away from
    /// `yield_target`. Additive; omitted when no weight stop fired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_target_g: Option<f32>,
    /// The step skips Crema sent during the shot. `None` on a shot from
    /// before they were recorded, empty when it sent none
    /// ([`crate::step_endings`]). Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_skips: Option<Vec<crate::step_endings::StepSkip>>,
    /// The shot ran behind the first-step guard, whose seconds are in the
    /// first step's time and not in the profile. Additive; absent means
    /// `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_step_guard: bool,
    /// The cup weight estimated from the DE1's flow at the shot's end, grams
    /// ([`crate::flow_weight`]), for a shot no scale weighed. **Never a
    /// measured yield**: `metadata.yield_out` stays `None`, and no upload
    /// (Visualizer, Decent) or export sends it as the shot's weight. Shells
    /// show it marked as an estimate. Omitted when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_yield: Option<f32>,
    /// The DE1's flow-calibration multiplier the shot ran with (`C_shot`,
    /// [`crate::flow_calibration`]): the last verified read-back before the
    /// shot started. `None` when unknown (no read-back on the link, or a
    /// multiplier write since). Additive; omitted when unknown. Never sent to
    /// Visualizer or Decent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_multiplier: Option<f32>,
    /// The weighed shots behind the learned retention that made
    /// [`estimated_yield`](Self::estimated_yield) (#675): "learned from 12
    /// weighed shots". `None` with Decenza's default, and omitted then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_model_shots: Option<u32>,
    /// Barista journal metadata. `#[serde(default)]` so a legacy shot that
    /// predates this field (or a foreign import that omits it) still loads
    /// rather than failing the whole history read; `ShotMetadata` is all-Option
    /// behind a `Default`.
    #[serde(default)]
    pub metadata: ShotMetadata,
    /// The recorded telemetry.
    pub record: ShotRecord,
    /// Frozen-at-completion snapshot of the bean / roaster that drove
    /// the shot. `None` when no bean was logged. The History UI reads
    /// from this so a later bean rename / archive does not retroactively
    /// rewrite history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bean: Option<ShotBean>,
    /// The grinder's name snapshot (e.g. `"Niche Zero"`): since #488 the
    /// active grinder record's name at shot start
    /// ([`crate::ShotSelections::grinder_name`]); on older rows the settings
    /// `grinderModel` at completion. Distinct from `metadata.grinder_setting`
    /// (the *dial*) and `bean.grinder_setting` (the bag's old recorded dial,
    /// on old rows only). `None` = no grinder: uploads and exports send none
    /// and never fall back to the settings `grinder_model` (REVIEW-FINAL S3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinder_model: Option<String>,
    /// The id of the active grinder record at shot start (#488;
    /// [`crate::grinder::Grinder::id`]), next to the `grinder_model` name
    /// snapshot: lookups ("the newest shot on this bag with this grinder")
    /// use the id, display uses the name (review F4). `None` on rows from
    /// before grinder ids, which are matched by name, read-only; old rows are
    /// never rewritten. Omitted when absent; never sent to Visualizer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinder_id: Option<String>,
    /// Shot-level free-form tags. Independent from `bean.tags` — the
    /// shell unions them at upload time. Mutable post-completion via
    /// the shot-detail panel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Yield target the user dialed in for this shot, grams — the
    /// stop-on-weight target. Distinct from the *measured* yield (which
    /// lives on `metadata.yield_out` and as the final scale weight on
    /// the telemetry samples).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_target: Option<f32>,
    /// Brew water temperature the user dialed in, °C.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_temp_target: Option<f32>,
    /// Pre-infuse duration the user dialed in, seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preinfuse_target: Option<f32>,
    /// Whether stop-on-weight was armed for this shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_on_weight: Option<bool>,
    /// Whether auto-tare was armed for this shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_tare: Option<bool>,
    /// Per-shot Visualizer privacy override, or `None` to inherit the
    /// settings default at upload / patch time. Editable from the shot detail.
    /// Omitted when absent (the web shell always carried it; the core type
    /// didn't, so every backup dropped it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privacy: Option<ShotPrivacy>,
    /// Visualizer `shot.id` once pushed. `None` until the shot has been
    /// uploaded; the upload round-trip writes it back so subsequent syncs
    /// PATCH the same row instead of POSTing a duplicate.
    #[serde(default)]
    pub visualizer_id: Option<String>,
    /// Unix epoch milliseconds when this shot was soft-deleted, or `None`
    /// when active. The shell filters tombstones out of the History UI;
    /// the next sync DELETEs the remote row, then garbage-collects the
    /// tombstone.
    #[serde(default)]
    pub deleted_at: Option<i64>,
    /// decentespresso.com shot id once uploaded to the user's Decent
    /// account (#84) — what [`crate::decent_shot_view_url`] links to.
    /// `None` until uploaded. Omitted when absent so pre-#84 rows and
    /// fixtures serialise byte-identically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decent_id: Option<String>,
    /// The Visualizer row's `updated_at` (unix s) when a pull last merged it,
    /// written last, once the merge landed: a pull skips a row whose remote
    /// version is this. Never uploaded. Omitted when absent, so existing bytes
    /// don't change; a downgrade drops it, which costs a refetch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visualizer_updated_at: Option<i64>,
    /// The user pinned this shot: its raw capture ignores the capture limit,
    /// and it is exempt from any cleanup (#311). It moves with backups and
    /// between the apps. Omitted when false, so existing bytes don't change;
    /// an old backup reads as not pinned.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The shot to match: the person's pick to draw behind the graph for its
    /// coffee and profile. At most one shot of a coffee and profile has it,
    /// and only a pinned one; the history store keeps both rules
    /// (`de1_history::store::Store::mark_to_match`). It moves with backups,
    /// and no upload carries it. Omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub match_mark: bool,
    /// The DE1 this shot was pulled on, stamped by the shell at record
    /// time (#84) — the provenance the Decent upload sends. `None` for
    /// shots recorded before the field existed (the shell then falls back
    /// to the connected machine at upload time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<ShotMachine>,
    /// How this was brewed — a normalized method string
    /// ([`normalize_brew_method`](crate::normalize_brew_method)):
    /// `"pourover"`, `"aeropress"`, `"espresso"` (a manually logged
    /// machine-free shot), … `None` = machine espresso, so every
    /// pre-existing record is already a valid brew row (issue #10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_method: Option<String>,
    /// The method's display label, snapshotted when the brew was saved
    /// with a user-defined method (`brew_method` = `custom:<uuid>`), so
    /// the row keeps its name after the method is deleted or its list is
    /// lost (a restore elsewhere). Shells show it only when the id no
    /// longer resolves to a known method. `None` for curated presets and
    /// free text (their label derives from the id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_method_label: Option<String>,
    /// The recipe a guided session followed, denormalized by name at
    /// completion — snapshot-wins, like `profile_name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_name: Option<String>,
    /// The explicitly chosen icon at the time this run closed. Unknown icon
    /// shapes pass through; absent icons use the frozen recipe defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_icon: Option<serde_json::Value>,
    /// The recipe run this row was part of (recipes-unified §4.1): stamped by
    /// the core when the row is written, and never rewritten. `None` outside
    /// a run and on every row from before runs. Omitted when `None`, so
    /// existing bytes don't change. Read leniently
    /// ([`crate::RunRef::from_value`]): a damaged ref reads as `None` or with
    /// its step fields zeroed, and the row still reads.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::RunRef::deserialize_lenient"
    )]
    pub run: Option<crate::RunRef>,
    /// The one light row of a run with neither a shot nor a hand brew (a hot
    /// chocolate, a tea): the run's name, rating and notes, no samples and
    /// no `brew_method` (§4.1). The run's detail is in the history's `run`
    /// table. Omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub run_only: bool,
    /// Weight-only telemetry from a guided brew session. `None` for
    /// machine shots (their telemetry is `record.samples`) and for
    /// manual logs (no telemetry at all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_series: Option<crate::brew::BrewSeries>,
    /// Grams this row actually took from its bag, which is less than the dose
    /// when the bag ran out and 0 when the bag was empty, untracked, or never
    /// debited (a replay, an import). What moving the shot off the bag credits
    /// back ([`credit_shot_debit`](crate::credit_shot_debit)). `None` on a row
    /// from before the field, and on a row with no bag. The shells write what
    /// [`shot_debit`](crate::shot_debit) and
    /// [`shot_bag_move`](crate::shot_bag_move) return (review MF1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bag_debit: Option<f32>,
    /// A replay of a capture, not a live pull (owner decision, #488 batch
    /// 6): kept in History with a replay mark, and never uploaded
    /// ([`upload_refused_shot`](crate::upload_refused_shot)) or debited
    /// ([`shot_effects`](crate::shot_effects)). Omitted when false, so
    /// existing bytes don't change.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replay: bool,
    /// A mirror copy: a remote wrote this row for the shot another device
    /// (the hub) recorded (#488 follow-up 51). It is history only, never
    /// debited here, so moving it to another bag in History credits and
    /// debits nothing ([`shot_bag_move`](crate::shot_bag_move)). Set from
    /// [`ShotCaptureContext::mirror_copy`](crate::ShotCaptureContext::mirror_copy);
    /// kept by backups, restore and import. Omitted when false, so existing
    /// bytes don't change; a row from before the mark reads as `false`, and
    /// the move falls back to its legacy rule for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror_copy: bool,
    /// What the connected grinder reported for this shot (#488 phase 2,
    /// [`crate::shot_grinder`]): the grind before it, or its reading at the
    /// start. `None` = no connected grinder. Recorded once; a later edit of
    /// the grind leaves it as it was (that's how "Edited" is told,
    /// [`crate::shot_grinder::grind_provenance`]). Omitted when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinder_observed: Option<crate::shot_grinder::ShotGrinderObservation>,
    /// Grinding speed, rpm: the grinder's, from [`Self::grinder_observed`],
    /// or typed in the shot editor. Sent to Visualizer appended to the
    /// grind ("480 700rpm", owner decision 6). Omitted when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grind_rpm: Option<u32>,
}

/// A shot's Visualizer privacy override — the `privacy` the upload sends.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShotPrivacy {
    /// Listed publicly.
    Public,
    /// Reachable by link only.
    Unlisted,
    /// Visible to the owner only.
    Private,
}

/// Machine identity frozen onto a [`StoredShot`] at completion — the exact
/// shape the web shell's `model.ts` persists. Decent's upload endpoint checks
/// `serial_number` against the account's registered machines.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotMachine {
    /// The DE1's serial number (MMR `SerialNumber`), as text.
    pub serial_number: String,
    /// The DE1 CPU firmware build number (MMR `0x800010`) as text, e.g.
    /// `"1352"` — what decaid stores and uploads. Older rows may carry a
    /// longer label (`"v1.43 build 1352"`, or the BLE `"v1.0.142 (API 4)"`);
    /// the Decent upload normalises via
    /// [`firmware_build_number`](crate::firmware_build_number).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware_version: Option<String>,
    /// Human model name (e.g. `"DE1PRO"`, see `machine_model_name`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl StoredShot {
    /// Wrap a freshly completed `record` for storage, stamped with the current
    /// [`STORED_SHOT_FORMAT_VERSION`] and `completed_at` (Unix epoch ms; the
    /// core has no clock, the shell supplies this). Mints a fresh
    /// [`new_shot_id`]. Profile, stop reason, and metadata start empty —
    /// attach them with the `with_*` setters.
    pub fn new(completed_at: u64, record: ShotRecord) -> StoredShot {
        Self::with_capture_id(completed_at, record, new_shot_id())
    }

    // Construct a row under its already allocated identity, without minting
    // a provisional second id that is immediately overwritten.
    pub(crate) fn with_capture_id(completed_at: u64, record: ShotRecord, id: String) -> Self {
        StoredShot {
            format_version: STORED_SHOT_FORMAT_VERSION,
            id,
            completed_at,
            profile_name: None,
            profile_id: None,
            profile: None,
            stop_reason: None,
            stop_estimated: false,
            stop_by_scale_button: false,
            stop_by_user: false,
            stop_target_g: None,
            step_skips: None,
            first_step_guard: false,
            estimated_yield: None,
            flow_multiplier: None,
            estimate_model_shots: None,
            metadata: ShotMetadata::default(),
            record,
            bean: None,
            grinder_model: None,
            grinder_id: None,
            tags: Vec::new(),
            yield_target: None,
            brew_temp_target: None,
            preinfuse_target: None,
            stop_on_weight: None,
            auto_tare: None,
            privacy: None,
            visualizer_id: None,
            deleted_at: None,
            decent_id: None,
            visualizer_updated_at: None,
            pinned: false,
            match_mark: false,
            machine: None,
            brew_method: None,
            brew_method_label: None,
            recipe_name: None,
            recipe_icon: None,
            run: None,
            run_only: false,
            brew_series: None,
            bag_debit: None,
            replay: false,
            mirror_copy: false,
            grinder_observed: None,
            grind_rpm: None,
        }
    }

    /// Whether this row is a Brew Log entry of any kind — a declared
    /// `brew_method`, manual or guided (issue #10). Brew rows are
    /// local-only: they never reach an upload path (Visualizer or the
    /// Decent account), carry no DE1 machine stamp, and never feed a
    /// machine converter. Each shell mirrors this as `isBrewLog`.
    ///
    /// **The rule is presence**: any `Some(_)` is a brew log — including
    /// `Some("")`, which no shell writes (both normalize an empty method to
    /// `None` on save) but which an old or foreign record may carry. Such a
    /// row stays a local-only brew log (never uploaded), classified as
    /// espresso-family by [`is_espresso_method`](crate::is_espresso_method).
    #[must_use]
    pub fn is_brew_log(&self) -> bool {
        self.brew_method.is_some()
    }

    /// Whether this row is a *manually logged* brew: a method was
    /// declared but no telemetry of any kind was captured. Manual rows
    /// keep their dose / water / time / temp editable in the detail
    /// pane (they are user-entered facts, not measurements) and never
    /// enter a Visualizer upload queue.
    #[must_use]
    pub fn is_manual_log(&self) -> bool {
        self.brew_method.is_some() && self.record.samples.is_empty() && self.brew_series.is_none()
    }

    /// Attach the profile that was pulled.
    #[must_use]
    pub fn with_profile(mut self, profile: Profile) -> StoredShot {
        self.profile = Some(profile);
        self
    }

    /// Attach the reason the shot stopped.
    #[must_use]
    pub fn with_stop_reason(mut self, reason: StopReason) -> StoredShot {
        self.stop_reason = Some(reason);
        self
    }

    /// Attach barista journal metadata.
    #[must_use]
    pub fn with_metadata(mut self, metadata: ShotMetadata) -> StoredShot {
        self.metadata = metadata;
        self
    }

    /// Derive the chart-friendly summary peaks for this shot — sugar
    /// for `self.record.peaks()`. Peaks are not stored on `StoredShot`;
    /// they are derived on read so the storage shape stays minimal.
    #[must_use]
    pub fn peaks(&self) -> crate::shot::ShotPeaks {
        self.record.peaks()
    }

    /// The pour's averages, derived on read like [`peaks`](Self::peaks) —
    /// see [`crate::pour_averages`].
    #[must_use]
    pub fn pour_averages(&self) -> Option<crate::pour_averages::PourAverages> {
        crate::pour_averages::pour_averages(&self.record)
    }

    /// Serialize to pretty JSON — a stable, human-readable format the shell
    /// can persist wherever it likes.
    ///
    /// # Errors
    ///
    /// [`DomainError::Serialization`] if serialization fails (it should not
    /// for a well-formed `StoredShot`).
    pub fn to_json(&self) -> Result<String, DomainError> {
        serde_json::to_string_pretty(self).map_err(|e| DomainError::Serialization(e.to_string()))
    }

    /// Parse a [`StoredShot`] from JSON produced by [`to_json`](Self::to_json).
    ///
    /// # Errors
    ///
    /// [`DomainError::Serialization`] if `json` is malformed or does not match
    /// the schema.
    pub fn from_json(json: &str) -> Result<StoredShot, DomainError> {
        serde_json::from_str(json).map_err(|e| DomainError::Serialization(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::shot::TimedSample;
    use de1_protocol::ShotSample;

    /// A one-sample shot record for round-trip tests.
    fn sample_record() -> ShotRecord {
        ShotRecord {
            duration: Duration::from_secs(27),
            samples: vec![TimedSample {
                elapsed: Duration::from_secs(1),
                sample: ShotSample {
                    sample_time: 100,
                    group_pressure: 6.0,
                    group_flow: 2.1,
                    head_temp: 92.3,
                    mix_temp: 88.0,
                    set_mix_temp: 92.0,
                    set_head_temp: 92.0,
                    set_group_pressure: 6.0,
                    set_group_flow: 0.0,
                    frame_number: 2,
                    steam_temp: 0.0,
                },
                scale_weight: None,
                scale_flow_weight: None,
                dispensed_volume: None,
                resistance: None,
                resistance_weight: None,
            }],
        }
    }

    #[test]
    fn new_stamps_the_current_format_version() {
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        assert_eq!(shot.format_version, STORED_SHOT_FORMAT_VERSION);
        assert!(shot.profile.is_none());
        assert!(shot.stop_reason.is_none());
    }

    #[test]
    fn stored_shot_round_trips_through_json() {
        let shot = StoredShot::new(1_700_000_000_000, sample_record())
            .with_stop_reason(StopReason::Weight)
            .with_metadata(ShotMetadata {
                yield_mode: None,
                target_ratio: None,
                dose_source: None,
                dose_weighed: None,
                dose: Some(18.0),
                yield_out: Some(40.5),
                beans: Some("washed Ethiopia".to_owned()),
                grinder_setting: Some("3.2".to_owned()),
                notes: None,
                next_plan: Some("go finer, +2 drops".to_owned()),
                rating: Some(4),
                tds: Some(9.1),
                extraction_yield: Some(20.5),
                water_g: None,
                barista: Some("Ana".to_owned()),
                drinker: None,
            });
        let json = shot.to_json().unwrap();
        assert_eq!(StoredShot::from_json(&json), Ok(shot));
    }

    #[test]
    fn legacy_shot_without_metadata_still_loads() {
        // A shot persisted before the `metadata` field existed (or a foreign
        // import that omits it) must still load — `#[serde(default)]` gives it an
        // empty ShotMetadata rather than failing the whole history read.
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        let mut value = serde_json::to_value(&shot).unwrap();
        assert!(
            value.as_object_mut().unwrap().remove("metadata").is_some(),
            "expected `metadata` in the serialized shape"
        );
        let json = serde_json::to_string(&value).unwrap();
        let parsed = StoredShot::from_json(&json).expect("a shot missing metadata must still load");
        assert_eq!(parsed.metadata, ShotMetadata::default());
    }

    #[test]
    fn metadata_carries_tds_and_extraction_yield() {
        let meta = ShotMetadata {
            tds: Some(8.7),
            extraction_yield: Some(21.3),
            ..ShotMetadata::default()
        };
        assert_eq!(meta.tds, Some(8.7));
        assert_eq!(meta.extraction_yield, Some(21.3));
        // Defaults leave the new fields unset.
        assert_eq!(ShotMetadata::default().tds, None);
        assert_eq!(ShotMetadata::default().extraction_yield, None);
    }

    #[test]
    fn ratio_label_drops_a_trailing_zero() {
        assert_eq!(ratio_label(Some(3.0)), "1:3");
        assert_eq!(ratio_label(Some(2.5)), "1:2.5");
        assert_eq!(ratio_label(Some(2.04)), "1:2");
        assert_eq!(ratio_label(Some(2.46)), "1:2.5");
        assert_eq!(ratio_label(None), "1:\u{2014}");
        assert_eq!(ratio_label(Some(f32::NAN)), "1:\u{2014}");
    }

    #[test]
    fn brew_ratio_divides_yield_by_dose() {
        let meta = ShotMetadata {
            dose: Some(18.0),
            yield_out: Some(45.0),
            ..ShotMetadata::default()
        };
        assert_eq!(meta.brew_ratio(), Some(2.5));
    }

    #[test]
    fn brew_ratio_is_none_without_both_weights() {
        assert_eq!(ShotMetadata::default().brew_ratio(), None);
        let dose_only = ShotMetadata {
            dose: Some(18.0),
            ..ShotMetadata::default()
        };
        assert_eq!(dose_only.brew_ratio(), None);
    }

    #[test]
    fn a_run_ref_and_the_run_only_mark_round_trip_and_are_omitted_when_absent() {
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        let json = shot.to_json().unwrap();
        assert!(!json.contains("\"run\"") && !json.contains("runOnly"));
        let mut in_run = shot.clone();
        in_run.run = Some(crate::RunRef {
            run_id: "run:1".into(),
            step_id: "s_shot0001".into(),
            step_no: 1,
            step_count: 2,
        });
        let v: serde_json::Value = serde_json::from_str(&in_run.to_json().unwrap()).unwrap();
        assert_eq!(
            v["run"],
            serde_json::json!({"runId": "run:1", "stepId": "s_shot0001", "stepNo": 1, "stepCount": 2})
        );
        assert_eq!(
            StoredShot::from_json(&in_run.to_json().unwrap()).unwrap(),
            in_run
        );
        let mut only = shot;
        only.run_only = true;
        let json = only.to_json().unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["runOnly"], true);
        assert!(StoredShot::from_json(&json).unwrap().run_only);
    }

    #[test]
    fn a_damaged_run_ref_never_makes_the_row_unreadable() {
        let base: serde_json::Value = serde_json::from_str(
            &StoredShot::new(1_700_000_000_000, sample_record())
                .to_json()
                .unwrap(),
        )
        .unwrap();
        let read = |run: serde_json::Value| {
            let mut v = base.clone();
            v["run"] = run;
            StoredShot::from_json(&v.to_string())
                .expect("the row still reads")
                .run
        };
        let r = |id: &str, step: &str, no: u32, count: u32| {
            Some(crate::RunRef {
                run_id: id.into(),
                step_id: step.into(),
                step_no: no,
                step_count: count,
            })
        };
        assert_eq!(
            read(serde_json::json!({"runId": "run:1"})),
            r("run:1", "", 0, 0)
        );
        assert_eq!(
            read(
                serde_json::json!({"runId": "run:1", "stepId": 7, "stepNo": "2", "stepCount": -1})
            ),
            r("run:1", "", 0, 0)
        );
        assert_eq!(
            read(
                serde_json::json!({"runId": "run:1", "stepId": "s_a", "stepNo": 2.0, "stepCount": 3, "later": true})
            ),
            r("run:1", "s_a", 2, 3)
        );
        assert_eq!(
            read(serde_json::json!({"runId": "run:1", "stepNo": 1.5, "stepCount": 5e9})),
            r("run:1", "", 0, 0)
        );
        for none in [
            serde_json::json!(null),
            serde_json::json!(5),
            serde_json::json!("run:1"),
            serde_json::json!([]),
            serde_json::json!({}),
            serde_json::json!({"runId": ""}),
            serde_json::json!({"runId": 3, "stepNo": 1}),
        ] {
            assert_eq!(read(none.clone()), None, "{none}");
        }
        let mut absent = base;
        absent.as_object_mut().unwrap().remove("run");
        assert_eq!(
            StoredShot::from_json(&absent.to_string()).unwrap().run,
            None
        );
    }

    #[test]
    fn from_json_rejects_malformed_input() {
        assert!(StoredShot::from_json("not json").is_err());
    }

    #[test]
    fn brew_fields_round_trip_and_default_absent() {
        // A manual V60 log: method + water, no telemetry.
        let mut brew = StoredShot::new(
            1_700_000_000_000,
            ShotRecord {
                duration: Duration::from_secs(185),
                samples: Vec::new(),
            },
        );
        brew.brew_method = Some("pourover".to_owned());
        brew.recipe_name = Some("Morning V60".to_owned());
        brew.metadata.water_g = Some(250.0);
        let json = brew.to_json().unwrap();
        let parsed = StoredShot::from_json(&json).unwrap();
        assert_eq!(parsed, brew);
        assert!(parsed.is_manual_log());

        // A machine shot serializes without the brew keys at all —
        // pre-Brew-Log records and readers are unaffected.
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        let json = shot.to_json().unwrap();
        assert!(!json.contains("brewMethod"));
        assert!(!json.contains("brewSeries"));
        assert!(!shot.is_manual_log());
        // And a pre-Brew-Log document (no brew keys) parses to None.
        let parsed = StoredShot::from_json(&json).unwrap();
        assert_eq!(parsed.brew_method, None);
        assert_eq!(parsed.brew_series, None);
    }

    #[test]
    fn an_empty_brew_method_is_still_a_brew_log() {
        // Drift bug 8 (#99): presence decides, not content — the web used to
        // treat `brewMethod: ""` as a machine shot.
        let mut shot = StoredShot::new(1_700_000_000_000, sample_record());
        assert!(!shot.is_brew_log());
        shot.brew_method = Some(String::new());
        assert!(shot.is_brew_log());
        shot.brew_method = Some("  ".to_owned());
        assert!(shot.is_brew_log());
        // …and it reads as espresso-family for ratio / stat scoping.
        assert!(crate::is_espresso_method(shot.brew_method.as_deref()));
    }

    #[test]
    fn a_guided_brew_with_a_series_is_not_a_manual_log() {
        let mut brew = StoredShot::new(
            1_700_000_000_000,
            ShotRecord {
                duration: Duration::from_secs(185),
                samples: Vec::new(),
            },
        );
        brew.brew_method = Some("pourover".to_owned());
        brew.brew_series = Some(crate::brew::BrewSeries {
            samples: vec![crate::brew::BrewSample {
                elapsed_ms: 250,
                weight_g: 1.5,
                flow_g_s: None,
            }],
            stage_marks: Vec::new(),
        });
        assert!(!brew.is_manual_log());
        let json = brew.to_json().unwrap();
        assert_eq!(StoredShot::from_json(&json), Ok(brew));
    }

    #[test]
    fn from_json_preserves_the_format_version() {
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        let json = shot.to_json().unwrap();
        let parsed = StoredShot::from_json(&json).unwrap();
        assert_eq!(parsed.format_version, STORED_SHOT_FORMAT_VERSION);
    }

    /// Policy: `format_version` is a plain field with no custom validation, so
    /// a stored shot stamped with a *different* version still deserializes —
    /// this is deliberate, so a future reader can branch on the version rather
    /// than failing outright on data it could otherwise migrate.
    #[test]
    fn from_json_accepts_an_unknown_future_format_version() {
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        let json = shot.to_json().unwrap();
        // Re-stamp the version field to one this build does not know.
        let future = json.replace(
            &format!("\"formatVersion\": {STORED_SHOT_FORMAT_VERSION}"),
            "\"formatVersion\": 9999",
        );
        assert_ne!(future, json, "the version field must have been rewritten");
        let parsed = StoredShot::from_json(&future).unwrap();
        // The reader gets the raw version and can branch on it.
        assert_eq!(parsed.format_version, 9999);
        // Every other field survives intact.
        assert_eq!(parsed.record, shot.record);
        assert_eq!(parsed.completed_at, shot.completed_at);
    }

    #[test]
    fn from_json_accepts_an_older_format_version() {
        let shot = StoredShot::new(1_700_000_000_000, sample_record());
        let json = shot.to_json().unwrap();
        let older = json.replace(
            &format!("\"formatVersion\": {STORED_SHOT_FORMAT_VERSION}"),
            "\"formatVersion\": 0",
        );
        let parsed = StoredShot::from_json(&older).unwrap();
        assert_eq!(parsed.format_version, 0);
    }

    #[test]
    fn from_json_still_rejects_a_structurally_invalid_shot() {
        // A future version does not excuse a missing required field: dropping
        // `record` must still fail, so a stale reader cannot silently accept
        // garbage just because the version is unfamiliar.
        let bad = r#"{"formatVersion": 9999, "completedAt": 0,
            "profile": null, "stopReason": null, "metadata": {}}"#;
        assert!(StoredShot::from_json(bad).is_err());
    }

    #[test]
    fn a_collection_of_shots_round_trips_through_json() {
        let shots = vec![
            StoredShot::new(1_700_000_000_000, sample_record())
                .with_stop_reason(StopReason::Weight),
            StoredShot::new(1_700_000_060_000, sample_record())
                .with_stop_reason(StopReason::MaxTime)
                .with_metadata(ShotMetadata {
                    rating: Some(5),
                    ..ShotMetadata::default()
                }),
            StoredShot::new(1_700_000_120_000, sample_record()),
        ];
        let json = serde_json::to_string(&shots).unwrap();
        let parsed: Vec<StoredShot> = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, shots);
        assert_eq!(parsed.len(), 3);
    }

    #[test]
    fn a_pin_round_trips_and_an_old_row_reads_as_not_pinned() {
        let mut shot = StoredShot::new(1, sample_record());
        let unpinned = serde_json::to_string(&shot).unwrap();
        assert!(!unpinned.contains("pinned"), "existing bytes don't change");
        assert!(
            !serde_json::from_str::<StoredShot>(&unpinned)
                .unwrap()
                .pinned
        );
        shot.pinned = true;
        let json = serde_json::to_string(&shot).unwrap();
        assert!(json.contains(r#""pinned":true"#));
        assert!(serde_json::from_str::<StoredShot>(&json).unwrap().pinned);
    }

    #[test]
    fn a_match_mark_round_trips_and_an_old_row_has_none() {
        let mut shot = StoredShot::new(1, sample_record());
        let old = serde_json::to_string(&shot).unwrap();
        assert!(!old.contains("matchMark"), "existing bytes don't change");
        assert!(!StoredShot::from_json(&old).unwrap().match_mark);
        shot.match_mark = true;
        let json = serde_json::to_string(&shot).unwrap();
        assert!(json.contains(r#""matchMark":true"#));
        assert_eq!(StoredShot::from_json(&json), Ok(shot));
    }

    #[test]
    fn the_profile_id_round_trips_and_an_old_row_reads_as_none() {
        let mut shot = StoredShot::new(1, sample_record());
        shot.profile_name = Some("Blooming".to_owned());
        let old = serde_json::to_string(&shot).unwrap();
        assert!(!old.contains("profileId"), "existing bytes don't change");
        assert_eq!(StoredShot::from_json(&old).unwrap().profile_id, None);
        shot.profile_id = Some("0190a0b2-0000-7000-8000-000000000001".to_owned());
        let json = serde_json::to_string(&shot).unwrap();
        assert!(json.contains(r#""profileId":"0190a0b2-0000-7000-8000-000000000001""#));
        assert_eq!(StoredShot::from_json(&json), Ok(shot));
    }

    #[test]
    fn the_remote_version_round_trips_and_is_omitted_when_absent() {
        let mut shot = StoredShot::new(1, sample_record());
        assert!(
            !serde_json::to_string(&shot)
                .unwrap()
                .contains("visualizerUpdatedAt")
        );
        shot.visualizer_updated_at = Some(1_700_000_000);
        let json = serde_json::to_string(&shot).unwrap();
        assert!(json.contains(r#""visualizerUpdatedAt":1700000000"#));
        assert_eq!(
            serde_json::from_str::<StoredShot>(&json)
                .unwrap()
                .visualizer_updated_at,
            Some(1_700_000_000)
        );
    }
}
