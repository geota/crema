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

/// A scale whose readings come this far apart or more is slow for the gate:
/// a bump spans one to a few readings, and every reading is a return, which
/// the step detector doesn't judge.
pub(crate) const SLOW_SCALE_INTERVAL: Duration = Duration::from_millis(500);

/// A rise between two readings past the water dispensed between them by more
/// than this, or a fall by more, moves the weight no pour explains, grams.
pub(crate) const UNEXPLAINED_SLACK_G: f32 = 1.0;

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
    pub(crate) fn check_returning_scale(&mut self, net_g: f32) {
        let pour_ml = self.volume_integrator.pour_ml();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Baseline::Trusted(last) = session.baseline else {
            return;
        };
        let poured = (pour_ml - last.pour_ml).max(0.0);
        let low = last.weight_g - RETURN_BELOW_G;
        let high = last.weight_g + RETURN_POUR_FACTOR * poured + RETURN_ABOVE_G;
        if !(low..=high).contains(&net_g) {
            session.refuse(Blocked::ScaleRezeroed);
        }
    }

    /// A reading's move from `from_g` to `net_g` on a flowing session with no
    /// `last`, with `since_ml` dispensed between them (#711 (a)). The cup
    /// gains at most a gram a ml, less behind headspace, so a rise past that
    /// water by over [`UNEXPLAINED_SLACK_G`] is a load landing. A fall back
    /// within the pour's reach of the level before the load took it off
    /// entirely. Any other fall takes off what it dropped plus the water
    /// dispensed meanwhile, the way a rise counts it, so a load lifted while
    /// coffee lands leaves nothing behind.
    pub(crate) fn track_unexplained(&mut self, net_g: f32, from_g: f32, since_ml: f32) {
        let step = net_g - from_g;
        let dispensed = self.volume_integrator.dispensed_ml();
        if step > since_ml + UNEXPLAINED_SLACK_G {
            if self.unexplained_g == 0.0 {
                self.unexplained_from = Some((from_g, dispensed - since_ml));
            }
            self.unexplained_g += step - since_ml;
        } else if step < -UNEXPLAINED_SLACK_G && self.unexplained_g > 0.0 {
            // Back within the pour's reach of the level before the load: it's
            // off. Otherwise the fall takes off what it dropped, plus the
            // coffee that landed meanwhile, counted as a rise counts it.
            let back = self.unexplained_from.is_some_and(|(level, at)| {
                net_g <= level + RETURN_POUR_FACTOR * (dispensed - at) + RETURN_BELOW_G
            });
            self.unexplained_g = if back {
                0.0
            } else {
                (self.unexplained_g + step - since_ml).max(0.0)
            };
            if self.unexplained_g == 0.0 {
                self.unexplained_from = None;
            }
        }
    }

    /// Nothing unexplained on the cup: a zero was just set.
    pub(crate) fn clear_unexplained(&mut self) {
        self.unexplained_g = 0.0;
        self.unexplained_from = None;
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
    ///   at least 0.5 g/s, held for 1 s: a bump can't open it.
    /// - On a slow scale ([`SLOW_SCALE_INTERVAL`]) the flow estimate's window
    ///   spans too long to say the cup is filling (§3.5's F1), and a bump held
    ///   a reading or two looks like flow, so the hold says it instead: the
    ///   cup at 5 g or more, rising at 0.5 g/s over 1 s, weighed without the
    ///   weight no pour explains ([`track_unexplained`](Self::track_unexplained)).
    ///   It opens only while no such load is on, and `last` is the cup alone
    ///   (#711 (a)). Faster scales are as before: the step detector judges
    ///   their bumps.
    /// - `Trusted` refreshes `last` on each reading, but only beside a sample
    ///   under 1 s old, and falls back to `Tared` under 3 g.
    pub(crate) fn update_trust(&mut self, net_g: f32, flow_g_s: f32, now: Duration) {
        if self.weighing_mode().is_none() {
            self.gate_since = None;
            self.gate_from_g = None;
            return;
        }
        let slow = self
            .flow
            .median_interval()
            .is_some_and(|gap| gap >= SLOW_SCALE_INTERVAL);
        let fresh_sample = self
            .last_sample_at
            .is_some_and(|at| now.saturating_sub(at) < LAST_SAMPLE_FRESH);
        // On a slow scale the gate weighs the cup without weight the pour
        // can't explain, and `last` holds the cup alone.
        let cup_g = if slow {
            net_g - self.unexplained_g
        } else {
            net_g
        };
        let last = LastTrusted {
            weight_g: cup_g,
            pour_ml: self.volume_integrator.pour_ml(),
            at: now,
        };
        let loaded = self.unexplained_g >= RETURN_BELOW_G;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.baseline {
            Baseline::Tared if slow => {
                // A slow scale's flow estimate spans too long to say the cup
                // is filling (§3.5's F1), so the hold does: the cup at 5 g or
                // more, rising at 0.5 g/s over 1 s. It runs through a load
                // set down meanwhile, on the cup alone, but opens only once
                // the load is off: while it's on, every reading carries it.
                if cup_g >= GATE_WEIGHT_G {
                    // A fall under where the hold began: that level wasn't
                    // the cup's, so the hold starts again here.
                    if self.gate_from_g.is_some_and(|from| cup_g < from) {
                        self.gate_since = None;
                        self.gate_from_g = None;
                    }
                    let since = *self.gate_since.get_or_insert(now);
                    let from_g = *self.gate_from_g.get_or_insert(cup_g);
                    let held = now.saturating_sub(since);
                    let rose = cup_g - from_g >= GATE_FLOW_G_S * held.as_secs_f32();
                    if held >= GATE_HOLD && rose && !loaded && fresh_sample {
                        session.trusted(last);
                    }
                } else {
                    self.gate_since = None;
                    self.gate_from_g = None;
                }
            }
            Baseline::Tared => {
                if net_g >= GATE_WEIGHT_G && flow_g_s >= GATE_FLOW_G_S {
                    let since = *self.gate_since.get_or_insert(now);
                    if now.saturating_sub(since) >= GATE_HOLD && fresh_sample {
                        session.trusted(last);
                    }
                } else {
                    self.gate_since = None;
                    self.gate_from_g = None;
                }
            }
            Baseline::Trusted(_) if net_g < EMPTY_CUP_G => {
                session.emptied();
                self.gate_since = None;
                self.gate_from_g = None;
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
