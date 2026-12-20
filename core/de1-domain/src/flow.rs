//! Flow estimation — turning a noisy scale-weight stream into a robust weight
//! and mass-flow estimate for SAW (stop-at-weight).
//!
//! [`FlowEstimator`] keeps a sliding window of recent `(time, weight)` readings
//! and, on each [`update`](FlowEstimator::update), reports an [`Estimate`].
//! Two algorithms are available, chosen by [`FlowAlgorithm`]:
//!
//! - [`FlowAlgorithm::OffsetMedian`] — the legacy de1app algorithm.
//! - [`FlowAlgorithm::TheilSen`] — robust regression; the default.
//!
//! Both reject vibration outliers; Theil–Sen has lower noise and lower lag.
//! The algorithm is a runtime choice, so the shell can expose it as an admin
//! option and the two can be compared on identical input.

// This module turns `u64` millisecond timestamps and `f32` weights into
// `f64`/`f32` rate arithmetic. Such time-to-float conversions inherently lose
// precision past the float mantissa — harmless for the millisecond spans a
// shot covers — so the truncation/precision lints are allowed module-wide.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use std::collections::VecDeque;
use std::time::Duration;

use crate::filter::median;

/// Weight-median window width and flow baseline span, in samples — the legacy
/// `samples_for_estimate`. At ~10 Hz this is ~1 s of context.
const SAMPLES_FOR_ESTIMATE: usize = 11;
/// Width of each end window in the offset-median flow estimate — the legacy
/// `samples_for_median_ends`.
const SAMPLES_FOR_MEDIAN_ENDS: usize = 5;
/// The sliding window both algorithms keep — the legacy shift-register size.
const WINDOW: usize = SAMPLES_FOR_ESTIMATE + SAMPLES_FOR_MEDIAN_ENDS - 1;

/// Readings that arrive closer together than this are one reading: the newer
/// weight at the earlier one's time. A scale's backlog after a stall, a
/// burst-delivery pace, or two readings in one notification land a few ms
/// apart though they were weighed up to seconds apart, and slopes over those
/// spans read as a flow far past the pour's (de1app and Decenza don't trust
/// such intervals either). A healthy 10 Hz scale never comes this close;
/// merging can only lose time resolution, never add flow.
const SAME_READING_WITHIN_MS: u64 = 50;

/// A wait of more than this many of the scale's own intervals is a stall, and
/// the readings after it may be its backlog: weighed through the stall, then
/// sent faster than the scale weighs (15 to 30 ms apart over Android's
/// connection events). Their arrival times say nothing about the pour, so only
/// the newest of them counts, at its own arrival: the flow reads as it does
/// after a stall without a backlog (#1111). de1app and Decenza give such
/// readings the scale's own interval instead (`device_scale.tcl`,
/// `weightprocessor.cpp`).
const STALL_INTERVALS: u64 = 3;

/// A robust weight and mass-flow estimate from the scale stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    /// Robust current weight, grams.
    pub weight: f32,
    /// Robust mass-flow rate, grams per second.
    pub flow: f32,
    /// When the reading behind it arrived (the caller's monotonic clock):
    /// how old the estimate is at a later instant.
    pub at: Duration,
}

/// Which algorithm a [`FlowEstimator`] uses.
///
/// Exposed so the shell can offer it as an admin option; the default is
/// [`FlowAlgorithm::TheilSen`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlowAlgorithm {
    /// The legacy de1app algorithm (`device_scale.tcl`'s `flow_median`): the
    /// difference of two windowed medians taken a fixed baseline apart.
    OffsetMedian,
    /// Theil–Sen robust regression — the median of every pairwise slope across
    /// the window, with the level extrapolated to the present. Lower noise and
    /// lower lag than [`Self::OffsetMedian`].
    #[default]
    TheilSen,
}

/// Estimates weight and mass-flow from a scale-weight stream, robust to
/// vibration. Feed every reading to [`update`](Self::update).
#[derive(Debug, Clone)]
pub struct FlowEstimator {
    algorithm: FlowAlgorithm,
    /// `(time_ms, weight_g)`, newest at the back, capped at [`WINDOW`].
    ///
    /// Time is stored as raw `u64` ms — the cheapest representation for the
    /// inner numeric loops (`as f64` for slope/centre arithmetic). The public
    /// API uses [`Duration`] and converts at the boundary.
    samples: VecDeque<(u64, f32)>,
    /// The last stall's backlog, while it may still be arriving.
    backlog: Option<Backlog>,
}

/// The readings a scale took during a stall and sends after it.
#[derive(Debug, Clone, Copy)]
struct Backlog {
    /// The scale's own interval before the stall, ms.
    interval_ms: u64,
    /// When the last reading before the stall arrived, ms.
    since_ms: u64,
    /// Readings since then.
    sent: u64,
}

impl Backlog {
    /// Whether the reading at `now_ms`, `gap_ms` after the one before, is
    /// part of it: it comes sooner than 3/4 of the scale's own interval, and
    /// the scale can have weighed that many since the stall began. The second
    /// keeps a scale that came back at a faster pace out.
    fn holds(&self, now_ms: u64, gap_ms: u64) -> bool {
        let weighed = now_ms.saturating_sub(self.since_ms) / self.interval_ms + 1;
        gap_ms * 4 < self.interval_ms * 3 && self.sent < weighed
    }
}

impl FlowEstimator {
    /// Create an estimator using `algorithm`.
    pub fn new(algorithm: FlowAlgorithm) -> FlowEstimator {
        FlowEstimator {
            algorithm,
            samples: VecDeque::with_capacity(WINDOW),
            backlog: None,
        }
    }

    /// The algorithm in use.
    pub fn algorithm(&self) -> FlowAlgorithm {
        self.algorithm
    }

    /// Discard accumulated history — e.g. when re-arming for a new shot.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.backlog = None;
    }

    /// [`reset`](Self::reset) for a stall that ends at `now`: the history
    /// goes, but the next readings may still be the stall's backlog.
    pub(crate) fn reset_after_stall(&mut self, now: Duration) {
        let now_ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
        let backlog = self.backlog_at(now_ms);
        self.reset();
        self.backlog = backlog;
    }

    /// The backlog the reading at `now_ms` may open, if a stall ends with it.
    fn backlog_at(&self, now_ms: u64) -> Option<Backlog> {
        let &(since_ms, _) = self.samples.back()?;
        let interval_ms = self.interval_ms().filter(|i| *i > 0)?;
        (now_ms.saturating_sub(since_ms) > interval_ms * STALL_INTERVALS).then_some(Backlog {
            interval_ms,
            since_ms,
            sent: 1,
        })
    }

    /// Feed a scale-weight reading and return the current [`Estimate`].
    ///
    /// `weight` is grams; `now` is a monotonic timestamp from the shell. The
    /// pairwise-slope and centre arithmetic the algorithms run is cheaper on
    /// raw `u64` ms — the boundary converts once and the loops stay tight.
    pub fn update(&mut self, weight: f32, now: Duration) -> Estimate {
        let now_ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
        let backlog = self.is_backlog(now_ms);
        match self.samples.back_mut() {
            Some(newest) if backlog => {
                *newest = (now_ms, weight);
            }
            Some(newest) if now_ms.saturating_sub(newest.0) < SAME_READING_WITHIN_MS => {
                newest.1 = weight;
            }
            _ => self.samples.push_back((now_ms, weight)),
        }
        while self.samples.len() > WINDOW {
            self.samples.pop_front();
        }
        match self.algorithm {
            FlowAlgorithm::OffsetMedian => self.offset_median_estimate(weight),
            FlowAlgorithm::TheilSen => self.theil_sen_estimate(weight),
        }
    }

    /// Whether the reading arriving at `now_ms` is more of a stall's backlog.
    fn is_backlog(&mut self, now_ms: u64) -> bool {
        let Some(&(newest, _)) = self.samples.back() else {
            return false;
        };
        let gap_ms = now_ms.saturating_sub(newest);
        if let Some(backlog) = self.backlog.as_mut()
            && backlog.holds(now_ms, gap_ms)
        {
            backlog.sent += 1;
            return true;
        }
        self.backlog = self.backlog_at(now_ms);
        false
    }

    /// The newest reading in the window, and when it arrived.
    #[must_use]
    pub fn newest(&self) -> Option<(Duration, f32)> {
        self.samples
            .back()
            .map(|&(t, w)| (Duration::from_millis(t), w))
    }

    /// The median time between consecutive readings in the window: the
    /// scale's own report interval. `None` under two readings.
    #[must_use]
    pub fn median_interval(&self) -> Option<Duration> {
        self.interval_ms().map(Duration::from_millis)
    }

    /// [`Self::median_interval`], ms.
    fn interval_ms(&self) -> Option<u64> {
        let mut gaps: Vec<u64> = self
            .samples
            .iter()
            .zip(self.samples.iter().skip(1))
            .map(|(a, b)| b.0.saturating_sub(a.0))
            .collect();
        if gaps.is_empty() {
            return None;
        }
        gaps.sort_unstable();
        Some(gaps[gaps.len() / 2])
    }

    /// The sample `back` positions before the newest (`back == 0` is newest).
    ///
    /// Callers must ensure `back` is within the current sample count.
    fn at(&self, back: usize) -> (u64, f32) {
        debug_assert!(back < self.samples.len());
        self.samples[self.samples.len() - 1 - back]
    }

    /// When the newest reading arrived; zero with none.
    fn newest_at(&self) -> Duration {
        self.newest().map_or(Duration::ZERO, |(at, _)| at)
    }

    /// Legacy algorithm: median weight, offset-median flow.
    fn offset_median_estimate(&self, latest: f32) -> Estimate {
        let recent = SAMPLES_FOR_ESTIMATE.min(self.samples.len());
        let weights: Vec<f32> = self
            .samples
            .iter()
            .rev()
            .take(recent)
            .map(|&(_, w)| w)
            .collect();
        Estimate {
            weight: median(&weights).unwrap_or(latest),
            flow: self.offset_median_flow().unwrap_or(0.0),
            at: self.newest_at(),
        }
    }

    /// `(new_median - old_median) / dt`, where the two `SAMPLES_FOR_MEDIAN_ENDS`
    /// windows sit at the ends of a `SAMPLES_FOR_ESTIMATE`-sample baseline.
    /// `None` until the window has filled.
    fn offset_median_flow(&self) -> Option<f32> {
        if self.samples.len() < WINDOW {
            return None;
        }
        let new_end = SAMPLES_FOR_MEDIAN_ENDS - 1;
        let old_start = SAMPLES_FOR_ESTIMATE - 1;
        let old_end = old_start + SAMPLES_FOR_MEDIAN_ENDS - 1;

        let new_weights: Vec<f32> = (0..=new_end).map(|b| self.at(b).1).collect();
        let old_weights: Vec<f32> = (old_start..=old_end).map(|b| self.at(b).1).collect();
        let new_median = median(&new_weights)?;
        let old_median = median(&old_weights)?;

        let new_centre = (self.at(0).0 as f64 + self.at(new_end).0 as f64) / 2.0;
        let old_centre = (self.at(old_start).0 as f64 + self.at(old_end).0 as f64) / 2.0;
        let dt_s = (new_centre - old_centre) / 1000.0;
        if dt_s <= 0.0 {
            return None;
        }
        Some((f64::from(new_median - old_median) / dt_s) as f32)
    }

    /// Theil–Sen: the median of every pairwise slope; the level is each sample
    /// projected to the present along that slope, then taken as a median.
    fn theil_sen_estimate(&self, latest: f32) -> Estimate {
        let n = self.samples.len();
        if n < 2 {
            return Estimate {
                weight: latest,
                flow: 0.0,
                at: self.newest_at(),
            };
        }
        let points: Vec<(f64, f32)> = self.samples.iter().map(|&(t, w)| (t as f64, w)).collect();

        let mut slopes: Vec<f32> = Vec::with_capacity(n * (n - 1) / 2);
        for i in 0..n {
            for j in (i + 1)..n {
                let dt_s = (points[j].0 - points[i].0) / 1000.0;
                if dt_s > 0.0 {
                    slopes.push((f64::from(points[j].1 - points[i].1) / dt_s) as f32);
                }
            }
        }
        let flow = median(&slopes).unwrap_or(0.0);

        // Project every sample forward to "now" along the slope, then median.
        let now = points[n - 1].0;
        let projected: Vec<f32> = points
            .iter()
            .map(|&(t, w)| w + flow * ((now - t) / 1000.0) as f32)
            .collect();
        Estimate {
            weight: median(&projected).unwrap_or(latest),
            flow,
            at: self.newest_at(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: a `Duration` of `ms` milliseconds.
    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The median report interval ignores one long gap: 100 ms readings with
    /// a 2 s gap read as 100 ms.
    #[test]
    fn median_interval_is_the_scales_own_pace() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        assert_eq!(estimator.median_interval(), None);
        for t in [0, 100, 200, 300, 2_300, 2_400] {
            estimator.update(0.0, ms(t));
        }
        assert_eq!(estimator.median_interval(), Some(ms(100)));
        assert_eq!(estimator.newest(), Some((ms(2_400), 0.0)));
    }

    /// A 2 g/s pour on a 10 Hz scale up to 4.6 s, a stall of `stall_ms`
    /// whose readings were queued, delivered `spacing` ms apart when it ends,
    /// then live readings. Returns the highest flow the estimator reported
    /// from the backlog on.
    fn worst_flow_after_backlog(algorithm: FlowAlgorithm, stall_ms: u64, spacing: u64) -> f32 {
        let mut estimator = FlowEstimator::new(algorithm);
        let grams = |t: u64| 2.0 * t as f32 / 1000.0;
        for t in (0..=4_600).step_by(100) {
            estimator.update(grams(t), ms(t));
        }
        let end = 4_600 + stall_ms;
        let mut worst = 0.0_f32;
        // Each reading at its turn in the backlog, until they come live.
        for k in 1..=(stall_ms + 2_000) / 100 {
            let weighed = 4_600 + k * 100;
            let sent = weighed.max(end + k * spacing);
            worst = worst.max(estimator.update(grams(weighed), ms(sent)).flow);
        }
        worst
    }

    /// A stall's backlog, delivered in a few ms, reads as the pour's flow,
    /// not a burst of it (#763: it stopped shots at a true 2.6–10 g of 36).
    #[test]
    fn a_stalls_backlog_reads_as_the_pours_flow() {
        // The legacy offset-median's two windows straddle the backlog for a
        // reading or two: a little over the pour, nowhere near a burst.
        for (algorithm, bound) in [
            (FlowAlgorithm::TheilSen, 2.3),
            (FlowAlgorithm::OffsetMedian, 3.5),
        ] {
            for stall_ms in [400, 800, 1_400, 3_000] {
                for spacing in [2, 15, 30, 60] {
                    let worst = worst_flow_after_backlog(algorithm, stall_ms, spacing);
                    assert!(
                        worst < bound,
                        "{algorithm:?}, a {stall_ms} ms stall, {spacing} ms apart: {worst} g/s"
                    );
                }
            }
        }
    }

    /// #1111: a scale that comes back from a stall at a faster pace is no
    /// backlog for long: its readings count again, and the flow follows them.
    #[test]
    fn a_faster_pace_after_a_stall_is_no_backlog() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        for t in (0..=4_000).step_by(500) {
            estimator.update(2.0 * t as f32 / 1000.0, ms(t));
        }
        // 2 s of silence, then 10 Hz, and the pour at 4 g/s.
        let mut flow = 0.0;
        for t in (6_000..=8_000).step_by(100) {
            flow = estimator
                .update(12.0 + 4.0 * (t - 6_000) as f32 / 1000.0, ms(t))
                .flow;
        }
        assert!((flow - 4.0).abs() < 0.2, "{flow} g/s");
        assert_eq!(estimator.median_interval(), Some(ms(100)));
    }

    /// A burst-delivery pace (a 10 Hz feed delivered 5 readings at a time,
    /// every 500 ms) reads as its pour, one current reading per burst.
    #[test]
    fn a_burst_pace_reads_as_its_pour() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        let mut flow = 0.0;
        for burst in 0..20_u64 {
            for k in 0..5_u64 {
                let weighed = burst * 500 + k * 100;
                let arrives = burst * 500 + 400 + k * 2;
                flow = estimator
                    .update(2.0 * weighed as f32 / 1000.0, ms(arrives))
                    .flow;
                assert!(flow < 2.3, "{flow} g/s at {arrives} ms");
            }
        }
        assert!((flow - 2.0).abs() < 0.05, "{flow}");
        assert_eq!(
            estimator.median_interval(),
            Some(ms(500)),
            "one reading per burst"
        );
    }

    /// A healthy 10 Hz scale that sends two readings per notification (pairs
    /// ~5 ms apart, every 200 ms) keeps its flow right.
    #[test]
    fn two_readings_per_notification_keep_the_flow() {
        for algorithm in [FlowAlgorithm::TheilSen, FlowAlgorithm::OffsetMedian] {
            let mut estimator = FlowEstimator::new(algorithm);
            let mut flow = 0.0;
            for pair in 0..30_u64 {
                for k in 0..2_u64 {
                    let weighed = pair * 200 + k * 100;
                    let arrives = pair * 200 + 100 + k * 5;
                    flow = estimator
                        .update(3.0 * weighed as f32 / 1000.0, ms(arrives))
                        .flow;
                }
            }
            assert!((flow - 3.0).abs() < 0.05, "{algorithm:?}: {flow} g/s");
        }
    }

    /// Readings closer than 50 ms are one: the newer weight, the earlier time.
    #[test]
    fn readings_closer_than_50_ms_are_one() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        estimator.update(1.0, ms(1_000));
        estimator.update(1.4, ms(1_049));
        assert_eq!(estimator.newest(), Some((ms(1_000), 1.4)));
        estimator.update(1.6, ms(1_050));
        assert_eq!(estimator.newest(), Some((ms(1_050), 1.6)));
        assert_eq!(estimator.median_interval(), Some(ms(50)));
    }

    /// Feed `count` samples of a clean ramp — `k` grams at `t = k·100 ms`, a
    /// 10 g/s line — and return the final estimate.
    fn feed_clean_ramp(estimator: &mut FlowEstimator, count: u64) -> Estimate {
        let mut estimate = Estimate {
            weight: 0.0,
            flow: 0.0,
            at: Duration::ZERO,
        };
        for k in 0..count {
            estimate = estimator.update(k as f32, ms(k * 100));
        }
        estimate
    }

    /// Feed a 15-sample 10 g/s ramp with a 1000 g spike at sample 12.
    fn feed_ramp_with_spike(estimator: &mut FlowEstimator) -> Estimate {
        let mut estimate = Estimate {
            weight: 0.0,
            flow: 0.0,
            at: Duration::ZERO,
        };
        for k in 0..15u64 {
            let weight = if k == 12 { 1000.0 } else { k as f32 };
            estimate = estimator.update(weight, ms(k * 100));
        }
        estimate
    }

    #[test]
    fn flow_algorithm_defaults_to_theil_sen() {
        assert_eq!(FlowAlgorithm::default(), FlowAlgorithm::TheilSen);
    }

    #[test]
    fn theil_sen_recovers_flow_from_a_clean_ramp() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        let estimate = feed_clean_ramp(&mut estimator, 15);
        assert!((estimate.flow - 10.0).abs() < 0.01);
    }

    #[test]
    fn offset_median_recovers_flow_from_a_clean_ramp() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::OffsetMedian);
        let estimate = feed_clean_ramp(&mut estimator, 15);
        assert!((estimate.flow - 10.0).abs() < 0.01);
    }

    #[test]
    fn the_two_algorithms_agree_on_a_clean_ramp() {
        let mut theil_sen = FlowEstimator::new(FlowAlgorithm::TheilSen);
        let mut offset_median = FlowEstimator::new(FlowAlgorithm::OffsetMedian);
        let a = feed_clean_ramp(&mut theil_sen, 15);
        let b = feed_clean_ramp(&mut offset_median, 15);
        assert!((a.flow - b.flow).abs() < 0.01);
    }

    #[test]
    fn offset_median_reports_no_flow_until_the_window_fills() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::OffsetMedian);
        assert_eq!(feed_clean_ramp(&mut estimator, 14).flow, 0.0);
        // The 15th sample completes the shift register.
        assert!(estimator.update(14.0, ms(1400)).flow > 0.0);
    }

    #[test]
    fn theil_sen_reports_flow_before_the_window_fills() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        // Just three samples — Theil–Sen needs only two.
        let estimate = feed_clean_ramp(&mut estimator, 3);
        assert!((estimate.flow - 10.0).abs() < 0.01);
    }

    #[test]
    fn theil_sen_is_steadier_than_offset_median_under_a_spike() {
        let theil_sen = feed_ramp_with_spike(&mut FlowEstimator::new(FlowAlgorithm::TheilSen)).flow;
        let offset_median =
            feed_ramp_with_spike(&mut FlowEstimator::new(FlowAlgorithm::OffsetMedian)).flow;
        // Theil–Sen holds the true 10 g/s; the spike sits in the offset-median
        // recent window and shifts its result.
        assert!((theil_sen - 10.0).abs() < 1.0, "theil-sen flow {theil_sen}");
        assert!(
            (offset_median - theil_sen).abs() > 0.5,
            "offset-median flow {offset_median} should be more disturbed"
        );
    }

    #[test]
    fn reset_discards_history() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::OffsetMedian);
        feed_clean_ramp(&mut estimator, 15);
        estimator.reset();
        // Fresh again: the first reading after reset yields no flow.
        assert_eq!(estimator.update(5.0, ms(0)).flow, 0.0);
    }
}
