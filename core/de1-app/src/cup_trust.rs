//! Whether the cup's weight can stop the session, reading by reading
//! (`.scratch/machine-control/DESIGN.md` §3.4, §3.5): the gate that says flow
//! has reached the cup, the `last` trusted weight the estimate counts from, a
//! scale returning after a gap, and one disturbed mid-flow.
//!
//! The rules are the session's ([`de1_domain::session`]); this module feeds
//! them the core's readings.

use std::time::Duration;

use de1_domain::session::{
    ActiveMode, Baseline, Blocked, EMPTY_CUP_G, GATE_FLOW_G_S, GATE_HOLD, GATE_WEIGHT_G,
    LastTrusted, UNTARED_AT_OPEN_G,
};

use crate::{CremaCore, UntaredSettle};

/// `last` pairs a reading only with a sample under this old, or a fresh
/// weight would pair with a stale volume that jumps when samples return.
pub(crate) const LAST_SAMPLE_FRESH: Duration = Duration::from_secs(1);

/// The span the gate's scale flow is measured over. The flow estimate's
/// window is 15 readings, which on a 1.2 s scale spans 18 s: the zeros before
/// the pour held its median slope at 0 until about 16 g, so the gate opened
/// late and a load that landed in a gap before then read as coffee
/// (REVIEW-553 F1, #711). At 5 Hz and faster the window is shorter than this,
/// so the gate reads the same flow as before.
pub(crate) const GATE_FLOW_SPAN: Duration = Duration::from_secs(3);

/// A return that falls under `last` this soon after the gate opened sends the
/// session back to `Tared` instead of keeping `last`: on a slow scale a load
/// set down as coffee starts to land can open the gate, and when it lifts,
/// an estimate counting from a `last` that holds it stops early (#721's
/// review). Long enough for a 2.5 s bump on a 1.4 s scale.
pub(crate) const GATE_SETTLING: Duration = Duration::from_secs(3);

/// A returning scale may read this far under `last`, grams.
pub(crate) const RETURN_BELOW_G: f32 = 3.0;

/// And this far over `last` plus [`RETURN_POUR_FACTOR`] × the water poured
/// since, grams. Provisional: tuned on H7, H19 and H20 (REVIEW-387).
pub(crate) const RETURN_ABOVE_G: f32 = 5.0;

/// Weight gained over water poured that a returning scale may show. The
/// capture's weight-to-pour ratio after saturation is 1.13. Provisional.
pub(crate) const RETURN_POUR_FACTOR: f32 = 1.5;

impl CremaCore {
    /// The mode whose cup the scale weighs now: an espresso past first flow,
    /// or hot water past its pre-flow substates.
    pub(crate) fn weighing_mode(&self) -> Option<ActiveMode> {
        match self.session?.mode {
            ActiveMode::Espresso if self.flow_started.is_some() => Some(ActiveMode::Espresso),
            ActiveMode::HotWater if self.flow_running() => Some(ActiveMode::HotWater),
            _ => None,
        }
    }

    /// An espresso whose zero is known and that hasn't flowed yet, by its
    /// state or its samples. The step detector watches it from the tare
    /// onward, so a load set down during preheat settles and moves the zero
    /// instead of reading as coffee (`DESIGN.md` §3.5, #389).
    pub(crate) fn watching_preheat(&self) -> bool {
        self.shot_started.is_some()
            && self.flow_started.is_none()
            && self.sample_flow_at.is_none()
            && self
                .session
                .is_some_and(|s| s.mode == ActiveMode::Espresso && s.baseline == Baseline::Tared)
    }

    /// The first reading after a gap decides, once, on the raw net reading:
    /// within `last.weight − 3 g` and `last.weight + 1.5 × poured since + 5 g`
    /// it's adopted and weight is trusted again. Outside, the scale re-zeroed
    /// or something landed on it: weight is off for the session and the
    /// estimate continues.
    ///
    /// A return under the range within [`GATE_SETTLING`] of the gate opening
    /// may be a load lifting that the gate opened on, so `last` holds it: the
    /// session goes back to `Tared`, and the gate opens again on the cup. If
    /// the scale re-zeroed instead, the shot runs late by what the cup held
    /// then, a few grams.
    pub(crate) fn check_returning_scale(&mut self, net_g: f32, now: Duration) {
        let pour_ml = self.volume_integrator.pour_ml();
        let settling = self
            .gate_opened_at
            .is_some_and(|at| now.saturating_sub(at) <= GATE_SETTLING);
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Baseline::Trusted(last) = session.baseline else {
            return;
        };
        let poured = (pour_ml - last.pour_ml).max(0.0);
        let low = last.weight_g - RETURN_BELOW_G;
        let high = last.weight_g + RETURN_POUR_FACTOR * poured + RETURN_ABOVE_G;
        if net_g < low && settling {
            session.emptied();
            self.gate_since = None;
            self.gate_opened_at = None;
        } else if !(low..=high).contains(&net_g) {
            session.refuse(Blocked::ScaleRezeroed);
        }
    }

    /// Whether a return in a flowing session that the returning check can't
    /// judge, with no `last`, could still be coffee (#711). It's a load only
    /// when neither of two bounds lets it through: the step band across the
    /// gap (no pour makes a step over `3 g + 12 g/s × gap` at any pace, which
    /// the caller has checked) and what the water poured since the zero can
    /// put in the cup, `1.5 × dispensed + 5 g`. Either alone can be fooled:
    /// the pour by samples missing in the gap, the step by a scale that read
    /// low before it (#412). All the water dispensed counts, preinfusion's
    /// included: it reaches the cup as the pour's does.
    pub(crate) fn cup_could_hold(&self, net_g: f32) -> bool {
        net_g <= RETURN_POUR_FACTOR * self.volume_integrator.dispensed_ml() + RETURN_ABOVE_G
    }

    /// The gate and `last`, on a reading the spike gate passed (`DESIGN.md`
    /// §3.4).
    ///
    /// - `Tared` becomes `Trusted` once weight is at least 5 g and scale flow
    ///   at least 0.5 g/s, held for 1 s, and the weight rose at that rate
    ///   over the hold: a bump can't open it. On a scale reading every 1 to
    ///   1.4 s, the flow over [`GATE_FLOW_SPAN`] has the bump's step in it for
    ///   two or three readings, and a bump held that long would open the gate
    ///   on its own; the rise over the hold says the cup is filling (#721's
    ///   review).
    /// - `Trusted` refreshes `last` on each reading, but only beside a sample
    ///   under 1 s old, and falls back to `Tared` under 3 g.
    pub(crate) fn update_trust(&mut self, net_g: f32, flow_g_s: f32, now: Duration) {
        if self.weighing_mode().is_none() {
            self.gate_since = None;
            return;
        }
        let fresh_sample = self
            .last_sample_at
            .is_some_and(|at| now.saturating_sub(at) < LAST_SAMPLE_FRESH);
        let last = LastTrusted {
            weight_g: net_g,
            pour_ml: self.volume_integrator.pour_ml(),
            at: now,
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.baseline {
            Baseline::Tared => {
                if net_g >= GATE_WEIGHT_G && flow_g_s >= GATE_FLOW_G_S {
                    let (since, from_g) = *self.gate_since.get_or_insert((now, net_g));
                    let held = now.saturating_sub(since);
                    let rose = net_g - from_g >= GATE_FLOW_G_S * held.as_secs_f32();
                    if held >= GATE_HOLD && rose && fresh_sample {
                        session.trusted(last);
                        self.gate_opened_at = Some(now);
                    }
                } else {
                    self.gate_since = None;
                }
            }
            Baseline::Trusted(_) if net_g < EMPTY_CUP_G => {
                session.emptied();
                self.gate_since = None;
            }
            Baseline::Trusted(_) if fresh_sample => session.trusted(last),
            _ => {}
        }
    }

    /// The step detector fired on a flowing session, or on an espresso's
    /// preheat after its tare (`DESIGN.md` §3.5).
    ///
    /// - After the gate: weight is refused for the session and the estimate
    ///   finishes from `last`.
    /// - Before it, in espresso, preheat included: the untared-cup settle
    ///   tells a load at rest from a hand. Returns `true`: the reading is held
    ///   while it settles.
    /// - Before it, in hot water: `Blind`, so the `V` leg takes over.
    pub(crate) fn on_disturbed(
        &mut self,
        from_net: Option<f32>,
        raw_g: f32,
        now: Duration,
    ) -> bool {
        let mode = if self.watching_preheat() {
            Some(ActiveMode::Espresso)
        } else {
            self.weighing_mode()
        };
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        match session.baseline {
            Baseline::Trusted(_) => {
                session.refuse(Blocked::ScaleDisturbed);
                false
            }
            Baseline::Tared if mode == Some(ActiveMode::Espresso) => {
                let Some(from) = from_net else {
                    return false;
                };
                self.untared_settle = Some(UntaredSettle {
                    started: now,
                    band_started: now,
                    band_min: raw_g,
                    band_max: raw_g,
                    band_count: 1,
                    disturbed_from: Some(from),
                });
                true
            }
            Baseline::Tared => {
                session.refuse(Blocked::ScaleDisturbed);
                false
            }
            _ => false,
        }
    }
}

impl CremaCore {
    /// Auto-tare is off: the user's zero stands, so the session is `Tared`,
    /// unless the scale reads over 5 g as it opens. Then whatever is on it,
    /// last shot's cup or a spoon, can't be told from coffee, and the weight
    /// stop is refused for the session; the volume and time limits stay live
    /// (`DESIGN.md` §3.5). A scale that hasn't read yet has no zero to stand:
    /// the session stays `Unknown`, and its first reading, if it comes before
    /// flow, is checked the same way, or a load set down before it would read
    /// as coffee.
    pub(crate) fn take_users_zero(&mut self) {
        let reading = self.scale.as_ref().map(|_| self.last_reading_g);
        let Some(session) = self.session.as_mut() else {
            return;
        };
        // No reading yet, from this scale or from one that connects after the
        // open: the first is checked the same way (#711). With no scale at
        // all the zero stands until then, so a scale lost before the open is
        // `Blind` and gets the backstop.
        self.users_zero_pending = reading.flatten().is_none();
        if reading == Some(None) {
            return;
        }
        if reading.flatten().is_some_and(|g| g > UNTARED_AT_OPEN_G) {
            session.refuse(Blocked::ScaleNotTared);
        } else {
            session.tared();
        }
    }
}
