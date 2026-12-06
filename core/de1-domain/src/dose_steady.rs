//! A dose scale's steadiness, and the one-scale dose offer (#664, #665).
//!
//! [`SteadyDetector`] calls a weight steady when the last second's readings
//! hold within a band. The dose follow captures on it, and with no dose
//! scale, [`CupDoseOffer`] offers the cup scale's steady weight as the dose
//! ("Use 18.3 g as dose"), but only a realistic dose (inside the Quick
//! Controls dose range), only with no session open, and only after the scale
//! read below that range since the last session, so a drink left on the
//! scale is never offered.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::bounds::quick_control_bounds;

/// How long the readings must hold still, ms.
pub const DOSE_STEADY_MS: u64 = 1_000;
/// How far from their mean the readings may stray, grams.
pub const DOSE_STEADY_BAND_G: f32 = 0.05;
/// The fewest readings that make a steady second.
pub const DOSE_STEADY_MIN_READINGS: usize = 5;
/// The readings must cover this much of the steady second, ms: a fast scale
/// can't call five readings in a tenth of a second steady.
const DOSE_STEADY_SPAN_MS: u64 = DOSE_STEADY_MS * 9 / 10;

/// The steadiness detector: the readings of the last second.
#[derive(Debug, Default, Clone)]
pub struct SteadyDetector {
    readings: VecDeque<(u64, f32)>,
}

impl SteadyDetector {
    /// Add a reading at `at_ms`; the steady value (the readings' mean) when
    /// the last second holds still.
    pub fn push(&mut self, at_ms: u64, g: f32) -> Option<f32> {
        if !g.is_finite() {
            self.readings.clear();
            return None;
        }
        // A clock that steps back starts over.
        if self.readings.back().is_some_and(|(t, _)| *t > at_ms) {
            self.readings.clear();
        }
        self.readings.push_back((at_ms, g));
        let from = at_ms.saturating_sub(DOSE_STEADY_MS);
        while self.readings.front().is_some_and(|(t, _)| *t < from) {
            self.readings.pop_front();
        }
        self.steady()
    }

    fn steady(&self) -> Option<f32> {
        let n = self.readings.len();
        let (first, last) = (self.readings.front()?.0, self.readings.back()?.0);
        if n < DOSE_STEADY_MIN_READINGS || last - first < DOSE_STEADY_SPAN_MS {
            return None;
        }
        #[allow(clippy::cast_precision_loss)]
        let mean = self.readings.iter().map(|(_, g)| *g).sum::<f32>() / n as f32;
        self.readings
            .iter()
            .all(|(_, g)| (g - mean).abs() <= DOSE_STEADY_BAND_G)
            .then_some(mean)
    }

    /// Forget every reading.
    pub fn clear(&mut self) {
        self.readings.clear();
    }
}

/// `g` rounded to the display's tenth.
fn tenth(g: f32) -> f32 {
    (g * 10.0).round() / 10.0
}

/// The cup scale's steady weight as a dose offer, with no dose scale (#665).
#[derive(Debug, Clone, Default)]
pub struct CupDoseOffer {
    detector: SteadyDetector,
    /// The cup scale read below the dose range (lifted, or tared) since the
    /// last session: what's on it now was put there afterwards.
    zeroed: bool,
    /// The steady weight, grams (tenths).
    steady_g: Option<f32>,
}

/// What a cup-scale reading arrives with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupOfferContext {
    /// A session is open (any mode): a drink being poured is no dose.
    pub session_open: bool,
    /// A dose scale is connected: its own follow fills the dose.
    pub dose_scale: bool,
    /// The reading came on a fresh link, with no gap before it.
    pub trusted: bool,
}

impl CupDoseOffer {
    /// Start over (a tare, the scale going): the next offer needs a fresh zero.
    pub fn clear(&mut self) {
        self.detector.clear();
        self.zeroed = false;
        self.steady_g = None;
    }

    /// One cup-scale reading of `g` grams at `at_ms`.
    pub fn reading(&mut self, g: f32, at_ms: u64, ctx: CupOfferContext) {
        if ctx.session_open || ctx.dose_scale || !ctx.trusted {
            // A drink poured in a session, or a load moved in a gap, is no
            // dose: the next offer needs a fresh zero.
            self.clear();
            return;
        }
        if g < quick_control_bounds().dose_g.min {
            self.zeroed = true;
        }
        self.steady_g = self.detector.push(at_ms, g).map(tenth);
    }

    /// The weight on offer as the dose, when the rules hold for what this
    /// offer has seen: a zero since the last session, and a steady weight
    /// inside the Quick Controls dose range. The caller adds what holds
    /// *now* (no session, no dose scale, a fresh link).
    #[must_use]
    pub fn offered(&self) -> Option<f32> {
        let range = quick_control_bounds().dose_g;
        self.steady_g
            .filter(|g| range.contains(*g))
            .filter(|_| self.zeroed)
    }
}

/// One step of a [`cup_dose_offer_json`] replay.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
enum OfferStep {
    /// A cup-scale reading.
    Reading {
        g: f32,
        at_ms: u64,
        #[serde(default)]
        ctx: CupOfferContext,
    },
    /// A tare, or the scale going.
    Clear,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OfferReplay {
    steps: Vec<OfferStep>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OfferOut {
    offer_g: Option<f32>,
}

/// [`CupDoseOffer`] over JSON, for the conformance suite: `{ steps: [ {kind:
/// "reading", g, atMs, ctx?} | {kind: "clear"} ] }` in, `{ offerG }` (the
/// offer after the last step) out.
///
/// # Errors
/// On malformed input.
pub fn cup_dose_offer_json(input_json: &str) -> Result<String, String> {
    let replay: OfferReplay = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let mut offer = CupDoseOffer::default();
    for step in replay.steps {
        match step {
            OfferStep::Reading { g, at_ms, ctx } => offer.reading(g, at_ms, ctx),
            OfferStep::Clear => offer.clear(),
        }
    }
    serde_json::to_string(&OfferOut {
        offer_g: offer.offered(),
    })
    .map_err(|e| e.to_string())
}
