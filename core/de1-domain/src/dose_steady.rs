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
/// A weight that was steady still stands within this of it, grams: a scale's
/// last digit flickers with nothing added. A tenth, the smallest change that
/// is a new dose, and half a hundredth for rounding.
const DOSE_STANDS_BAND_G: f32 = 0.105;

/// The steadiness detector: the readings of the last second, and the one
/// before them, so that uneven arrival leaves no part of it uncovered.
#[derive(Debug, Default, Clone)]
pub struct SteadyDetector {
    readings: VecDeque<(u64, f32)>,
    /// The last steady value, until a reading leaves it.
    stands_at: Option<f32>,
}

impl SteadyDetector {
    /// Add a reading at `at_ms`; the steady value (the readings' mean) when
    /// the last second holds still.
    pub fn push(&mut self, at_ms: u64, g: f32) -> Option<f32> {
        // A clock that steps back starts over.
        if !g.is_finite() || self.readings.back().is_some_and(|(t, _)| *t > at_ms) {
            self.clear();
        }
        if !g.is_finite() {
            return None;
        }
        self.readings.push_back((at_ms, g));
        let from = at_ms.saturating_sub(DOSE_STEADY_MS);
        while self.readings.get(1).is_some_and(|(t, _)| *t <= from) {
            self.readings.pop_front();
        }
        let steady = self.steady();
        self.stands_at = steady.or(self
            .stands_at
            .filter(|at| (g - at).abs() <= DOSE_STANDS_BAND_G));
        steady
    }

    /// The weight was steady and hasn't left that value since, though its
    /// last digit may flicker: what a screen calls steady.
    #[must_use]
    pub fn stands(&self) -> bool {
        self.stands_at.is_some()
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
        self.stands_at = None;
    }
}

/// How far a weigh over the Quick Controls range may be from the hand brew
/// recipe's dose, as a part of it (#1216, owner). A weight alone can't tell
/// beans from a cup that wasn't tared: this is the guard.
pub const BREW_WEIGH_BAND: f32 = 0.25;

/// What a steady weight on the dose scale is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoseWeigh {
    /// Under the range: an empty tared cup, a stray bean.
    Under,
    /// In the Quick Controls range (5–30 g): this cup's dose, whatever it is
    /// for.
    Cup,
    /// Over that range and near the hand brew's own dose: the brew's only.
    Brew,
    /// Over that range, on the way to a bigger hand brew's dose.
    Short,
    /// More than anything wants: a cup that wasn't tared.
    Over,
}

/// What `g` grams on the dose scale is, with a hand brew of `brew_dose_g`
/// (its recipe's) to weigh for, if any.
#[must_use]
pub fn dose_weigh(g: f32, brew_dose_g: Option<f32>) -> DoseWeigh {
    let range = quick_control_bounds().dose_g;
    let (low, high) = brew_dose_g
        .filter(|d| d.is_finite())
        .map_or((range.max, range.max), |d| {
            (
                tenth(d * (1.0 - BREW_WEIGH_BAND)),
                tenth(d * (1.0 + BREW_WEIGH_BAND)),
            )
        });
    if range.contains(g) {
        DoseWeigh::Cup
    } else if g < range.min {
        DoseWeigh::Under
    } else if g > high {
        DoseWeigh::Over
    } else if g < low {
        DoseWeigh::Short
    } else {
        DoseWeigh::Brew
    }
}

/// `g` rounded to the display's tenth.
fn tenth(g: f32) -> f32 {
    (g * 10.0).round() / 10.0
}

/// "At zero", grams: the core's one meaning of it, the band a landed tare
/// sits in (de1-app's tare watch reads the same number).
pub const AT_ZERO_G: f32 = 0.3;

/// The cup scale's steady weight as a dose offer, with no dose scale (#665).
///
/// What's on the scale after a session is the drink, so a weight is offered
/// only after the scale *returned to zero by a removal*: a reading at zero
/// reached by lifting something off, or a tare after the session's container
/// came off. A tared cup lifted reads below zero, which counts as that
/// container coming off, never as a zero; a tare with the drink still on
/// reads zero but proves nothing.
#[derive(Debug, Clone)]
pub struct CupDoseOffer {
    detector: SteadyDetector,
    /// Something came off the scale since the last session: a reading below
    /// zero (a tared container lifted) or a drop to zero from a load.
    lifted: bool,
    /// The scale returned to zero after that removal: what's on it now was
    /// put there afterwards.
    zeroed: bool,
    /// A tare was sent and hasn't landed: its zero is the tare's, not a removal.
    tare_pending: bool,
    /// The last reading, grams.
    last_g: Option<f32>,
    /// The last reading came in a session.
    in_session: bool,
    /// The last steady load, grams: what a removal took off.
    last_load_g: Option<f32>,
    /// What came off at the last removal: the same weight steady again is
    /// it put back (the drink, after a look), not something new.
    removed_g: Option<f32>,
    /// The steady weight, grams (tenths).
    steady_g: Option<f32>,
}

impl Default for CupDoseOffer {
    /// No session yet: nothing on the scale is known to be a drink.
    fn default() -> Self {
        CupDoseOffer {
            detector: SteadyDetector::default(),
            lifted: true,
            zeroed: false,
            tare_pending: false,
            last_g: None,
            in_session: false,
            last_load_g: None,
            removed_g: None,
            steady_g: None,
        }
    }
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
    /// A session started: what goes on the scale now is a drink. The next
    /// offer needs a removal and a zero. A tare in flight stays in flight:
    /// sent as the session opened, its zero is still no removal (review-735).
    pub fn reset(&mut self) {
        self.detector.clear();
        self.lifted = false;
        self.zeroed = false;
        self.last_g = None;
        self.last_load_g = None;
        self.removed_g = None;
        self.steady_g = None;
    }

    /// A new link (a connect, or a gap in the readings): as at launch, no
    /// session's drink is known to be on the scale, but no zero either.
    pub fn relinked(&mut self) {
        *self = CupDoseOffer::default();
    }

    /// A tare was sent, the user's or a session's auto-tare: the steady
    /// weight goes, and the zero it lands on counts only after a removal.
    pub fn tared(&mut self) {
        self.detector.clear();
        self.zeroed = false;
        self.tare_pending = true;
        self.steady_g = None;
    }

    /// Taken as the dose: not offered again until something comes off.
    pub fn taken(&mut self) {
        self.detector.clear();
        self.lifted = false;
        self.zeroed = false;
        self.steady_g = None;
    }

    /// One cup-scale reading of `g` grams at `at_ms`.
    pub fn reading(&mut self, g: f32, at_ms: u64, ctx: CupOfferContext) {
        if ctx.dose_scale || !ctx.trusted || !g.is_finite() {
            // A gap or a dose scale: start over as on a fresh link.
            self.relinked();
            self.in_session = ctx.session_open;
            return;
        }
        // A session starts: what goes on the scale now is a drink. Its
        // readings still count removals (a drink lifted off mid-session
        // empties the scale), never a steady weight.
        if ctx.session_open && !self.in_session {
            self.reset();
        }
        self.in_session = ctx.session_open;
        if g < -AT_ZERO_G {
            // A tared container came off.
            if !self.lifted || self.removed_g.is_none() {
                self.removed_g = self.last_load_g;
            }
            self.lifted = true;
            self.zeroed = false;
            self.tare_pending = false;
        } else if g.abs() <= AT_ZERO_G {
            if std::mem::take(&mut self.tare_pending) {
                // The tare landed: a zero only after a removal.
                self.zeroed = self.lifted;
            } else if self.lifted || self.last_g.is_some_and(|l| l > AT_ZERO_G) {
                // Emptied by lifting the load off.
                if !self.lifted {
                    self.removed_g = self.last_load_g;
                }
                self.lifted = true;
                self.zeroed = true;
            }
        }
        self.last_g = Some(g);
        let steady = if ctx.session_open {
            self.detector.clear();
            None
        } else {
            self.detector.push(at_ms, g)
        };
        if let Some(load) = steady.filter(|s| *s > AT_ZERO_G) {
            // The same weight back is what came off, put back: no removal,
            // no zero (the drink after a look at it).
            if self
                .removed_g
                .is_some_and(|r| (load - r).abs() <= crate::AUTO_TARE_SETTLE_BAND_G)
            {
                self.lifted = false;
                self.zeroed = false;
            }
            self.removed_g = None;
            self.last_load_g = Some(load);
        }
        self.steady_g = steady.map(tenth);
    }

    /// The weight on offer as the dose, when the rules hold for what this
    /// offer has seen: a zero after a removal since the last session, and a
    /// steady weight inside the Quick Controls dose range. The caller adds
    /// what holds *now* (no session, no dose scale, a fresh link).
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
    /// A tare.
    Tare,
    /// A session opened (what's on the scale becomes a drink).
    Session,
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
/// "reading", g, atMs, ctx?} | {kind: "tare"} | {kind: "session"} ] }` in,
/// `{ offerG }` (the offer after the last step) out. A replay starts with no
/// session seen, as the app does at launch.
///
/// # Errors
/// On malformed input.
pub fn cup_dose_offer_json(input_json: &str) -> Result<String, String> {
    let replay: OfferReplay = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let mut offer = CupDoseOffer::default();
    for step in replay.steps {
        match step {
            OfferStep::Reading { g, at_ms, ctx } => offer.reading(g, at_ms, ctx),
            OfferStep::Tare => offer.tared(),
            OfferStep::Session => {
                offer.reset();
                offer.in_session = true;
            }
        }
    }
    serde_json::to_string(&OfferOut {
        offer_g: offer.offered(),
    })
    .map_err(|e| e.to_string())
}
