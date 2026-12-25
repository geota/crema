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
const SAME_READING_WITHIN_MS: i64 = 50;

/// A wait of more than this many of the scale's own intervals is a stall, and
/// the readings after it may be its backlog: weighed through the stall, then
/// sent faster than the scale weighs (15 to 30 ms apart over Android's
/// connection events). On a window the stall has just cleared, their arrival
/// times read as a burst of flow, so there they are spaced at the scale's own
/// interval, as de1app and Decenza space a batch (`device_scale.tcl`,
/// `weightprocessor.cpp`; #1111). The weight leg's windows do the same on a
/// window that keeps its history ([`FlowEstimator::with_kept_backlogs`],
/// #1166), for readings under half the scale's mean interval, moving only
/// the backlog's own readings: moving the ones from before the stall too
/// made other stops earlier.
const STALL_INTERVALS: i64 = 3;
/// Readings the window needs before its median gap says how often the scale
/// weighs: a connection's first few can come at any spacing.
const INTERVAL_FROM_SAMPLES: usize = 5;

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
    /// Newest at the back, capped at [`WINDOW`].
    ///
    /// Time is stored as raw `i64` ms — the cheapest representation for the
    /// inner numeric loops (`as f64` for slope/centre arithmetic). The public
    /// API uses [`Duration`] and converts at the boundary. The newest is at
    /// its arrival; a backlog can push the older ones back past zero.
    samples: VecDeque<Sample>,
    /// The backlog of a stall that cleared the window
    /// ([`Self::reset_after_stall`]), until a reading comes at the scale's
    /// own pace.
    backlog: Option<Backlog>,
    /// A stall that keeps the window opens a backlog too (#1166).
    kept_backlogs: bool,
    /// The backlog of a stall that kept the window, while it lasts.
    kept: Option<KeptBacklog>,
    /// Readings the window took since it was cleared or the scale relinked:
    /// only those tell how often this link's scale weighs.
    on_link: usize,
}

/// One reading in the window, or several merged into one
/// ([`SAME_READING_WITHIN_MS`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    at_ms: i64,
    grams: f32,
    /// It stands for more than one.
    merged: bool,
}

/// The readings a scale took during a stall that kept the window, and
/// sends after it (#1166). Its readings are the window's newest samples;
/// each new one rebuilds them ([`FlowEstimator::place_kept`]).
///
/// - It opens only on a stall: a wait of more than [`STALL_INTERVALS`] of
///   the scale's intervals.
/// - A reading is the backlog's only when it comes in under half the
///   interval after the one before, as Decenza counts fast arrivals. The
///   first one that doesn't ends it, and none opens again without a new
///   stall.
/// - It holds at most as many readings as the scale can have weighed since
///   the last one before the stall: that time over the interval, plus one.
///   (A backlog drains while the scale weighs on, so its count grows with
///   the time, not the stall's length alone.) One more, and they were live
///   readings at a new pace: they all go back to their arrival times, and
///   the backlog ends.
/// - Until two readings have come fast, the readings stand as they arrived
///   (merged as any others): a single fast reading is a notification that
///   carried two, not a backlog.
#[derive(Debug, Clone)]
struct KeptBacklog {
    /// The scale's interval on this link, ms.
    interval_ms: i64,
    /// When the last sample before the stall was placed, ms.
    since_ms: i64,
    /// Its readings, (arrival ms, grams), the one that ended the stall first.
    readings: Vec<(i64, f32)>,
    /// How many of the window's newest samples are its readings.
    in_window: usize,
}

/// The readings a scale took during a stall and sends after it.
#[derive(Debug, Clone, Copy)]
struct Backlog {
    /// The scale's own interval before the stall, ms.
    interval_ms: i64,
    /// A reading that comes sooner than this after the one before is the
    /// backlog's, ms.
    fast_ms: i64,
    /// When the last reading before the stall arrived, ms.
    since_ms: i64,
    /// Readings since then.
    sent: i64,
}

impl Backlog {
    /// Whether the reading at `now_ms`, `gap_ms` after the one before, is
    /// part of it: it comes sooner than [`fast_ms`](Self::fast_ms), and the
    /// scale can have weighed that many since the stall began. The second
    /// lets a scale that came back at a faster pace go.
    fn holds(&self, now_ms: i64, gap_ms: i64) -> bool {
        let weighed = now_ms.saturating_sub(self.since_ms) / self.interval_ms + 1;
        gap_ms < self.fast_ms && self.sent < weighed
    }
}

/// `at` in whole ms.
fn whole_ms(at: Duration) -> i64 {
    i64::try_from(at.as_millis()).unwrap_or(i64::MAX)
}

impl FlowEstimator {
    /// Create an estimator using `algorithm`.
    pub fn new(algorithm: FlowAlgorithm) -> FlowEstimator {
        FlowEstimator {
            algorithm,
            samples: VecDeque::with_capacity(WINDOW),
            backlog: None,
            kept_backlogs: false,
            kept: None,
            on_link: 0,
        }
    }

    /// The same estimator, where a stall that keeps the window opens a
    /// backlog too, not only one that cleared it (#1166). Its queued
    /// readings are spaced at the scale's own interval back from the newest,
    /// as on a cleared window, and the readings before the stall stay where
    /// they arrived, so the slope across the stall never reads faster than
    /// the pour. Theil–Sen only: OffsetMedian's weight is the window's
    /// median, which the spacing doesn't move, so it keeps main's rule. The
    /// weight leg's windows only: the flow readout, the dose scale and the
    /// saved yield keep their readings as they arrive.
    #[must_use]
    pub(crate) fn with_kept_backlogs(mut self) -> FlowEstimator {
        self.kept_backlogs = true;
        self
    }

    /// The algorithm in use.
    pub fn algorithm(&self) -> FlowAlgorithm {
        self.algorithm
    }

    /// Discard accumulated history — e.g. when re-arming for a new shot.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.backlog = None;
        self.kept = None;
        self.on_link = 0;
    }

    /// The scale's link dropped: the window stays, but a stall that keeps
    /// it opens no backlog until the new link's own readings tell how often
    /// the scale weighs ([`INTERVAL_FROM_SAMPLES`]).
    pub(crate) fn relinked(&mut self) {
        self.backlog = None;
        self.kept = None;
        self.on_link = 0;
    }

    /// [`reset`](Self::reset) for a stall that ends at `now`: the history
    /// goes, but the next readings may still be the stall's backlog. The only
    /// place one opens.
    pub(crate) fn reset_after_stall(&mut self, now: Duration) {
        let backlog = self
            .backlog_at(whole_ms(now))
            .map(|(interval_ms, since_ms)| Backlog {
                interval_ms,
                fast_ms: interval_ms.saturating_sub(interval_ms / 4),
                since_ms,
                sent: 1,
            });
        self.reset();
        self.backlog = backlog;
    }

    /// The scale's interval and when the stall began, if the reading at
    /// `now_ms` ends one on a cleared window ([`Self::reset_after_stall`]).
    /// None when the window is too short to tell the scale's interval
    /// ([`INTERVAL_FROM_SAMPLES`]), and none for a scale that sends its
    /// readings in bursts: they merge into one sample each, its window doesn't
    /// tell how often it weighs, and merging its backlog the same way is
    /// enough.
    fn backlog_at(&self, now_ms: i64) -> Option<(i64, i64)> {
        if self.samples.len() < INTERVAL_FROM_SAMPLES {
            return None;
        }
        let since_ms = self.samples.back()?.at_ms;
        let interval_ms = self.interval_ms().filter(|i| *i > 0)?;
        let bursts = self.samples.iter().filter(|s| s.merged).count() * 2 > self.samples.len();
        let stall = now_ms.saturating_sub(since_ms) > interval_ms.saturating_mul(STALL_INTERVALS);
        (stall && !bursts).then_some((interval_ms, since_ms))
    }

    /// The backlog of a stall that keeps the window, if the reading at
    /// `now_ms` ends one (#1166): see [`KeptBacklog`]. Stricter than on a
    /// cleared window, where the history is gone either way.
    fn kept_backlog_at(&self, now_ms: i64) -> Option<KeptBacklog> {
        let interval_ms = self.link_interval_ms()?;
        let since_ms = self.samples.back()?.at_ms;
        let bursts = self.samples.iter().filter(|s| s.merged).count() * 2 > self.samples.len();
        let stall_ms = now_ms.saturating_sub(since_ms);
        let stall = stall_ms > interval_ms.saturating_mul(STALL_INTERVALS)
            && stall_ms >= SAME_READING_WITHIN_MS;
        (stall && !bursts).then(|| KeptBacklog {
            interval_ms,
            since_ms,
            readings: Vec::new(),
            in_window: 0,
        })
    }

    /// How often the scale weighs, ms, from this link's readings in the
    /// window: their mean gap, leaving out gaps of 1.5 times the median or
    /// more (a stall, or notifications missed at the link's start). A mean
    /// of the rest, so a scale whose readings alternate late and on time
    /// (140 and 60 ms) weighs every 100 ms, where a median takes one of the
    /// two. None under [`INTERVAL_FROM_SAMPLES`] of them.
    fn link_interval_ms(&self) -> Option<i64> {
        let n = self.on_link.min(self.samples.len());
        if n < INTERVAL_FROM_SAMPLES {
            return None;
        }
        let link = self.samples.iter().skip(self.samples.len() - n);
        let mut gaps: Vec<i64> = link
            .clone()
            .zip(link.skip(1))
            .map(|(a, b)| b.at_ms.saturating_sub(a.at_ms))
            .collect();
        gaps.sort_unstable();
        let median = gaps[gaps.len() / 2];
        let paced: Vec<i64> = gaps
            .into_iter()
            .filter(|g| g.saturating_mul(2) < median.saturating_mul(3))
            .collect();
        let count = i64::try_from(paced.len()).ok()?;
        Some(paced.iter().sum::<i64>() / count).filter(|i| *i > 0)
    }

    /// Feed a scale-weight reading and return the current [`Estimate`].
    ///
    /// `weight` is grams; `now` is a monotonic timestamp from the shell. The
    /// pairwise-slope and centre arithmetic the algorithms run is cheaper on
    /// raw `i64` ms — the boundary converts once and the loops stay tight.
    pub fn update(&mut self, weight: f32, now: Duration) -> Estimate {
        let now_ms = whole_ms(now);
        let sample = Sample {
            at_ms: now_ms,
            grams: weight,
            merged: false,
        };
        if self.kept_reading(weight, now_ms) {
            return self.estimate(weight);
        }
        let backlog = self.backlog_gap(now_ms);
        // A stall that keeps the window: the readings after this one may be
        // its backlog. OffsetMedian keeps main's rule: its weight is the
        // window's median, which spacing the backlog doesn't move.
        let opens =
            if self.kept_backlogs && self.algorithm == FlowAlgorithm::TheilSen && backlog.is_none()
            {
                self.kept_backlog_at(now_ms)
            } else {
                None
            };
        if let Some((push_back, since_ms)) = backlog {
            // The backlog's older samples move back, so that this one stays
            // at its arrival and none is in the future. The readings from
            // before the stall stay where they arrived.
            for older in self.samples.iter_mut().filter(|s| s.at_ms > since_ms) {
                older.at_ms = older.at_ms.saturating_sub(push_back);
            }
            self.samples.push_back(sample);
            self.on_link += 1;
        } else if let Some(newest) = self
            .samples
            .back_mut()
            .filter(|s| now_ms.saturating_sub(s.at_ms) < SAME_READING_WITHIN_MS)
        {
            newest.grams = weight;
            newest.merged = true;
        } else {
            self.samples.push_back(sample);
            self.on_link += 1;
        }
        while self.samples.len() > WINDOW {
            self.samples.pop_front();
        }
        if let Some(mut kept) = opens {
            // This reading ended the stall: the backlog's first.
            kept.readings.push((now_ms, weight));
            kept.in_window = 1;
            self.kept = Some(kept);
        }
        self.estimate(weight)
    }

    fn estimate(&self, weight: f32) -> Estimate {
        match self.algorithm {
            FlowAlgorithm::OffsetMedian => self.offset_median_estimate(weight),
            FlowAlgorithm::TheilSen => self.theil_sen_estimate(weight),
        }
    }

    /// The reading at `now_ms`, if it is more of a kept backlog: it joins
    /// it and the backlog's samples are placed again. A reading at the
    /// scale's pace ends the backlog instead, and comes in as any other.
    fn kept_reading(&mut self, weight: f32, now_ms: i64) -> bool {
        let Some(mut kept) = self.kept.take() else {
            return false;
        };
        let last = kept.readings.last().map_or(kept.since_ms, |r| r.0);
        if now_ms.saturating_sub(last) >= kept.interval_ms / 2 {
            return false;
        }
        kept.readings.push((now_ms, weight));
        self.on_link += 1;
        let weighed = now_ms.saturating_sub(kept.since_ms) / kept.interval_ms + 1;
        let live = i64::try_from(kept.readings.len()).unwrap_or(i64::MAX) > weighed;
        // Two fast readings make it a backlog; more than the stall could
        // have weighed make them live, at their arrival times.
        let spaced = kept.readings.len() >= 3 && !live;
        self.place_kept(&mut kept, spaced);
        if !live {
            self.kept = Some(kept);
        }
        true
    }

    /// The backlog's readings in the window again: `spaced` at the scale's
    /// interval back from the newest, which stays at its arrival, else as
    /// they arrived, merged as any others. A spaced reading is never later
    /// than its arrival, nor sooner than one interval after the sample
    /// before it, so never before it was weighed.
    fn place_kept(&mut self, kept: &mut KeptBacklog, spaced: bool) {
        let keep = self.samples.len().saturating_sub(kept.in_window);
        self.samples.truncate(keep);
        let newest = kept.readings.last().map_or(0, |r| r.0);
        let n = kept.readings.len();
        let mut before = kept.since_ms;
        let mut placed: Vec<Sample> = Vec::with_capacity(n);
        for (i, &(arrived, grams)) in kept.readings.iter().enumerate() {
            if spaced {
                let back = i64::try_from(n - 1 - i).unwrap_or(i64::MAX);
                let at = newest
                    .saturating_sub(back.saturating_mul(kept.interval_ms))
                    .max(before.saturating_add(kept.interval_ms))
                    .min(arrived);
                before = at;
                placed.push(Sample {
                    at_ms: at,
                    grams,
                    merged: false,
                });
            } else if let Some(last) = placed
                .last_mut()
                .filter(|s| arrived.saturating_sub(s.at_ms) < SAME_READING_WITHIN_MS)
            {
                last.grams = grams;
                last.merged = true;
            } else {
                placed.push(Sample {
                    at_ms: arrived,
                    grams,
                    merged: false,
                });
            }
        }
        kept.in_window = placed.len();
        self.samples.extend(placed);
        while self.samples.len() > WINDOW {
            self.samples.pop_front();
        }
        kept.in_window = kept.in_window.min(self.samples.len());
    }

    /// How much sooner than the scale's own interval the reading at `now_ms`
    /// arrived, when it is more of a stall's backlog, and when the stall
    /// began. The first one that isn't ends the backlog.
    fn backlog_gap(&mut self, now_ms: i64) -> Option<(i64, i64)> {
        let gap_ms = now_ms.saturating_sub(self.samples.back()?.at_ms);
        if let Some(backlog) = self.backlog.as_mut()
            && backlog.holds(now_ms, gap_ms)
        {
            backlog.sent += 1;
            return Some((backlog.interval_ms - gap_ms, backlog.since_ms));
        }
        self.backlog = None;
        None
    }

    /// The newest reading in the window, and when it arrived.
    #[must_use]
    pub fn newest(&self) -> Option<(Duration, f32)> {
        self.samples
            .back()
            .map(|s| (Duration::from_millis(s.at_ms.unsigned_abs()), s.grams))
    }

    /// The median time between consecutive readings in the window: the
    /// scale's own report interval. `None` under two readings.
    #[must_use]
    pub fn median_interval(&self) -> Option<Duration> {
        self.interval_ms()
            .map(|i| Duration::from_millis(i.unsigned_abs()))
    }

    /// [`Self::median_interval`], ms.
    fn interval_ms(&self) -> Option<i64> {
        let mut gaps: Vec<i64> = self
            .samples
            .iter()
            .zip(self.samples.iter().skip(1))
            .map(|(a, b)| b.at_ms.saturating_sub(a.at_ms))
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
    fn at(&self, back: usize) -> (i64, f32) {
        debug_assert!(back < self.samples.len());
        let sample = self.samples[self.samples.len() - 1 - back];
        (sample.at_ms, sample.grams)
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
            .map(|s| s.grams)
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
        let points: Vec<(f64, f32)> = self
            .samples
            .iter()
            .map(|s| (s.at_ms as f64, s.grams))
            .collect();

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

    /// #1166 review round 2: no reading is placed before it was weighed. A
    /// new link that missed two notifications (0, 100, 200, 300, 600 ms)
    /// read every 150 ms, and a reading weighed at 1,100 ms that came 40 ms
    /// late, before one on time, was placed at 1,050 ms. Also a burst of
    /// three after the stall, which spacing at 150 ms placed 100 ms before
    /// it was weighed.
    #[test]
    fn a_kept_backlog_never_places_a_reading_before_it_was_weighed() {
        for late in [10, 40, 45, 49, 100] {
            for missed in [0, 1, 2] {
                let mut estimator =
                    FlowEstimator::new(FlowAlgorithm::TheilSen).with_kept_backlogs();
                let start: Vec<i64> = (0..5 - missed).map(|n| n * 100).collect();
                let mut weighed: Vec<i64> = start.clone();
                weighed.push(600);
                weighed.extend([1_100, 1_200, 1_300, 1_400]);
                for &w in &weighed {
                    // `late` past 50 ms: a burst, the three after the
                    // stall arriving together at 1,300 ms.
                    let arrives = match (w, late > 50) {
                        (1_100, false) => w + late,
                        (1_100 | 1_200, true) => 1_300 - (1_300 - w) / 20,
                        _ => w,
                    };
                    estimator.update(w as f32 / 100.0, ms(arrives.unsigned_abs()));
                    // A merged sample is main's rule: the newer weight at the
                    // earlier reading's time.
                    for s in estimator.samples.iter().filter(|s| !s.merged) {
                        let was = (s.grams * 100.0).round() as i64;
                        assert!(
                            s.at_ms >= was,
                            "{late} ms late, {missed} missed: weighed {was}, placed {}",
                            s.at_ms
                        );
                    }
                }
            }
        }
    }

    /// #1166 review round 2: a backlog reading is never placed sooner than
    /// one interval after the sample before it. Four readings 350 to 380 ms
    /// after a 10 Hz scale's last fit its count, but spaced back from the
    /// newest the first would sit 80 ms after the last before the stall.
    #[test]
    fn a_kept_backlog_keeps_an_interval_after_the_sample_before() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen).with_kept_backlogs();
        for t in (8_000..=10_000).step_by(100) {
            estimator.update(t as f32 / 1000.0, ms(t));
        }
        for t in [10_350, 10_360, 10_370, 10_380] {
            estimator.update(t as f32 / 1000.0, ms(t));
        }
        let times: Vec<i64> = estimator.samples.iter().map(|s| s.at_ms).collect();
        assert!(
            times.ends_with(&[10_000, 10_100, 10_200, 10_300, 10_380]),
            "{times:?}"
        );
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
    /// whose readings were queued, delivered 2 ms apart when it ends, then
    /// 1 s of live readings. Returns the highest flow the estimator reported
    /// from the backlog on.
    fn worst_flow_after_backlog(algorithm: FlowAlgorithm, stall_ms: u64) -> f32 {
        let mut estimator = FlowEstimator::new(algorithm);
        let grams = |t: u64| 2.0 * t as f32 / 1000.0;
        for t in (0..=4_600).step_by(100) {
            estimator.update(grams(t), ms(t));
        }
        let end = 4_600 + stall_ms;
        let mut worst = 0.0_f32;
        for k in 1..=stall_ms / 100 {
            worst = worst.max(
                estimator
                    .update(grams(4_600 + k * 100), ms(end + k * 2))
                    .flow,
            );
        }
        for t in (end + 100..=end + 1_000).step_by(100) {
            worst = worst.max(estimator.update(grams(t), ms(t)).flow);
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
            (FlowAlgorithm::OffsetMedian, 3.0),
        ] {
            for stall_ms in [400, 800, 1_400] {
                let worst = worst_flow_after_backlog(algorithm, stall_ms);
                assert!(
                    worst < bound,
                    "{algorithm:?}, a {stall_ms} ms stall: {worst} g/s"
                );
            }
        }
    }

    /// #1111: 2 g/s on a 10 Hz scale, then a stall that clears the window
    /// with its backlog behind it. The queued readings read as the pour, not
    /// as a burst: 20 g/s and more before.
    #[test]
    fn a_backlog_on_a_cleared_window_reads_as_the_pours_flow() {
        for algorithm in [FlowAlgorithm::TheilSen, FlowAlgorithm::OffsetMedian] {
            for stall_ms in [1_100, 1_500, 3_000] {
                for spacing in [2, 15, 30, 60] {
                    let mut estimator = FlowEstimator::new(algorithm);
                    for n in 0..20_u64 {
                        estimator.update(0.2 * n as f32, ms(n * 100));
                    }
                    let end = 1_900 + stall_ms;
                    estimator.reset_after_stall(ms(end));
                    for n in 20..80_u64 {
                        // At its turn in the backlog, until they come live.
                        let sent = (n * 100).max(end + (n - 20) * spacing);
                        let flow = estimator.update(0.2 * n as f32, ms(sent)).flow;
                        assert!(
                            flow < 2.1,
                            "{algorithm:?}, a {stall_ms} ms stall, {spacing} ms apart: {flow} g/s"
                        );
                    }
                }
            }
        }
    }

    /// #1111: a 5 Hz scale that comes back at 145 ms: each live reading is a
    /// sample at once. They read low, never high, while they could still be
    /// the stall's backlog, and right a window later.
    #[test]
    fn a_faster_pace_on_a_cleared_window_counts_from_its_first_reading() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        for t in (0..=4_000).step_by(200) {
            estimator.update(20.0, ms(t));
        }
        estimator.reset_after_stall(ms(6_000));
        let mut flow = 0.0;
        for (n, t) in (6_000..=14_000).step_by(145).enumerate() {
            let grams = 28.0 + 4.0 * (t - 6_000) as f32 / 1000.0;
            flow = estimator.update(grams, ms(t)).flow;
            assert_eq!(estimator.newest(), Some((ms(t), grams)));
            assert_eq!(estimator.samples.len(), (n + 1).min(WINDOW));
            assert!(
                n == 0 || (2.8..4.1).contains(&flow),
                "{flow} g/s at reading {n}"
            );
        }
        assert!((flow - 4.0).abs() < 0.1, "{flow} g/s");
        assert_eq!(estimator.median_interval(), Some(ms(145)));
    }

    /// #1111: the first reading at the scale's own pace ends the backlog, and
    /// nothing opens it again: readings that bunch up later keep their times.
    #[test]
    fn a_live_reading_ends_the_backlog() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        for t in (0..=1_000).step_by(100) {
            estimator.update(20.0, ms(t));
        }
        estimator.reset_after_stall(ms(3_000));
        for t in [3_000, 3_010, 3_085, 3_145, 5_000, 5_060] {
            estimator.update(20.0, ms(t));
        }
        // 3,010 was queued; 3,085 came 75 ms after it, 3/4 of the interval.
        let times: Vec<_> = estimator.samples.iter().map(|s| s.at_ms).collect();
        assert_eq!(times, [2_910, 3_010, 3_085, 3_145, 5_000, 5_060]);
    }

    /// #1111: a window of under five readings doesn't tell the scale's
    /// interval: the review's jittered start had one 30 ms gap to go by.
    #[test]
    fn a_short_window_opens_no_backlog() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        for t in [1_000, 1_050, 1_210, 1_290] {
            estimator.update(20.0, ms(t));
        }
        let mut longer = estimator.clone();
        estimator.reset_after_stall(ms(4_000));
        assert!(estimator.backlog.is_none());
        longer.update(20.0, ms(1_390));
        longer.reset_after_stall(ms(4_000));
        assert_eq!(longer.backlog.map(|b| b.interval_ms), Some(100));
    }

    /// The window's rule as it was before #1111, and its estimate.
    fn plain_update(plain: &mut FlowEstimator, grams: f32, t: u64) -> Estimate {
        let at_ms = t as i64;
        match plain.samples.back_mut() {
            Some(newest) if at_ms - newest.at_ms < SAME_READING_WITHIN_MS => {
                newest.grams = grams;
                newest.merged = true;
            }
            _ => plain.samples.push_back(Sample {
                at_ms,
                grams,
                merged: false,
            }),
        }
        if plain.samples.len() > WINDOW {
            plain.samples.pop_front();
        }
        match plain.algorithm {
            FlowAlgorithm::OffsetMedian => plain.offset_median_estimate(grams),
            FlowAlgorithm::TheilSen => plain.theil_sen_estimate(grams),
        }
    }

    /// #1111: a stream that keeps its history reads as it always did, bit for
    /// bit, whatever its pace, jitter, bursts, stalls and backlogs: only
    /// [`FlowEstimator::reset_after_stall`] opens a backlog. Passes on the
    /// version before #1111 by construction; it pins that `update` never
    /// changes on its own.
    #[test]
    fn a_stream_that_keeps_its_history_reads_as_it_always_did() {
        let mut seed = 0x1111_u64;
        let mut random = |below: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        // The review's: a jittered start, and a 250 ms scale's 800 ms stall
        // with its backlog.
        let mut streams = vec![vec![1_000, 1_050, 1_210, 1_240, 1_340, 1_440]];
        let stalled = (0..20).map(|n| n * 250).chain([5_550, 5_551, 5_552]);
        streams.push(stalled.chain((23..40).map(|n| n * 250)).collect());
        for stream in 0..400 {
            let own = [60, 100, 145, 200, 250, 500][stream % 6];
            let mut t = 1_000;
            let mut times = Vec::new();
            while times.len() < 120 {
                t += match random(16) {
                    0 => random(own),
                    1 => own + random(own),
                    2 => random(5),
                    3 => {
                        // A stall, and a backlog behind it.
                        let spacing = 1 + random(60);
                        t += own * random(30);
                        for _ in 0..random(12) {
                            times.push(t);
                            t += spacing;
                        }
                        0
                    }
                    _ => own - own / 10 + random(own / 5),
                };
                times.push(t);
            }
            streams.push(times);
        }
        for algorithm in [FlowAlgorithm::TheilSen, FlowAlgorithm::OffsetMedian] {
            for times in &streams {
                let mut estimator = FlowEstimator::new(algorithm);
                let mut plain = FlowEstimator::new(algorithm);
                for (n, &t) in times.iter().enumerate() {
                    let grams = n as f32 * 0.2 + random(100) as f32 / 100.0;
                    let expected = plain_update(&mut plain, grams, t);
                    let estimate = estimator.update(grams, ms(t));
                    assert_eq!(estimator.samples, plain.samples);
                    assert_eq!(estimate.flow.to_bits(), expected.flow.to_bits());
                    assert_eq!(estimate.weight.to_bits(), expected.weight.to_bits());
                    assert_eq!(estimate.at, expected.at);
                }
            }
        }
    }

    /// The largest times there are don't overflow.
    #[test]
    fn a_stall_of_any_length_is_safe() {
        let last = i64::MAX as u64;
        for own in [100, last / 8] {
            let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
            for n in 0..6 {
                estimator.update(30.0, ms(n * own));
            }
            estimator.reset_after_stall(Duration::MAX);
            for t in [last, u64::MAX, u64::MAX] {
                let estimate = estimator.update(30.0, ms(t));
                assert!(estimate.flow.abs() < 1e-6, "{}", estimate.flow);
            }
        }
    }

    /// #1111: a 10 Hz scale that delivers 5 readings every 500 ms, quiet for
    /// 2 s, then sends the 20 it queued on a cleared window, 400 ms before its
    /// next burst. Its bursts still merge, backlog or not, so the flow is at
    /// most that 1 g in 400 ms. This is the version before #1111's result too:
    /// it pins that such a scale opens no backlog, which would read low for
    /// good.
    #[test]
    fn a_burst_paced_scale_opens_no_backlog() {
        let mut estimator = FlowEstimator::new(FlowAlgorithm::TheilSen);
        let mut flow = 0.0;
        for n in 0..200_u64 {
            let (burst, k) = (n / 5, n % 5);
            let arrives = match n {
                100..120 => 12_000 + (n - 100) * 2,
                _ => burst * 500 + 400 + k * 2,
            };
            if n == 100 {
                estimator.reset_after_stall(ms(arrives));
                assert!(estimator.backlog.is_none());
            }
            flow = estimator.update(0.2 * n as f32, ms(arrives)).flow;
            assert!(flow < 2.6, "{flow} g/s at {n}");
        }
        assert!((flow - 2.0).abs() < 0.05, "{flow} g/s");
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
