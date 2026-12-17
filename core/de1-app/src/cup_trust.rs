//! Whether the cup's weight can stop the session, reading by reading
//! (`.scratch/machine-control/DESIGN.md` §3.4, §3.5): the gate that says flow
//! has reached the cup, the `last` trusted weight the estimate counts from, a
//! scale returning after a gap, and one disturbed mid-flow.
//!
//! The rules are the session's ([`de1_domain::session`]); this module feeds
//! them the core's readings.

use std::time::Duration;

use de1_domain::session::{
    ActiveMode, Baseline, Blocked, EMPTY_CUP_G, GATE_FLOW_G_S, GATE_HOLD, GATE_RISE_G,
    GATE_WEIGHT_G, LastTrusted, UNTARED_AT_OPEN_G,
};

use crate::{CremaCore, SettleEntry, UntaredSettle};

/// `last` pairs a reading only with a sample under this old, or a fresh
/// weight would pair with a stale volume that jumps when samples return.
pub(crate) const LAST_SAMPLE_FRESH: Duration = Duration::from_secs(1);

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

    /// The gate and `last`, on a reading the spike gate passed (`DESIGN.md`
    /// §3.4).
    ///
    /// - `Tared` becomes `Trusted` once weight is at least 5 g and scale flow
    ///   at least 0.5 g/s, held for 1 s, and the cup really gained 0.5 g
    ///   over it: a bump, or a hand held still on the cup, can't open it.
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
                    if now.saturating_sub(since) >= GATE_HOLD
                        && net_g - from_g >= GATE_RISE_G
                        && fresh_sample
                    {
                        session.trusted(last);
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
    /// - Before it, flowing (espresso or hot water): blind for the session
    ///   (#753 step 2), so the water leg and the backstop, or hot water's `V`
    ///   leg, take over.
    /// - In an espresso's preheat: the untared-cup settle tells a load at
    ///   rest from a hand. Returns `true`: the reading is held while it
    ///   settles.
    pub(crate) fn on_disturbed(
        &mut self,
        from_net: Option<f32>,
        raw_g: f32,
        since_ml: f32,
        now: Duration,
    ) -> bool {
        let mode = if self.watching_preheat() {
            Some(ActiveMode::Espresso)
        } else {
            self.weighing_mode()
        };
        let net_g = raw_g - self.saw_zero_offset_g;
        // A step in a flowing espresso or hot water before the gate: blind
        // for the session (#753 step 2). An espresso's settle used to guess
        // whether it was a load at rest or a hand; hot water was blind already.
        if self.weighing_mode().is_some()
            && self
                .session
                .is_some_and(|s| !matches!(s.baseline, Baseline::Trusted(_)))
        {
            self.blind_before_gate(Blocked::ScaleDisturbed);
            return false;
        }
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        match session.baseline {
            Baseline::Trusted(last) => {
                // A fall on a live reading that leaves weight on the cup is a
                // load coming off: one set down where no reading saw it land,
                // in a stall, so `last` carries it, and the estimate would
                // count it as coffee (#748). `last` drops by the fall. A fall
                // to a tare's landing is a re-zero or a tare, which `last`
                // outlives: 0.3 g, plus what the pour could add between the
                // readings, so a tare on a 5 Hz scale that reads 0.5 g by its
                // first reading still counts (Q6). After the gate the cup
                // holds 5 g or so, so a load coming off can't land that low.
                if let Some(from) = from_net
                    && net_g < from
                    && net_g > crate::TARE_SETTLE_G + RETURN_POUR_FACTOR * since_ml
                {
                    session.trusted(LastTrusted {
                        weight_g: (last.weight_g - (from - net_g)).max(0.0),
                        ..last
                    });
                }
                session.refuse(Blocked::ScaleDisturbed);
                false
            }
            // In preheat, with auto-tare on: Decenza's settled re-tare zeroes
            // a load once it holds still, and the anomaly waits for that
            // re-tare to land; unresolved at first flow, the shot is blind
            // (X30). No settle. A mirror's hub judges its own preheat.
            Baseline::Tared
                if mode == Some(ActiveMode::Espresso) && self.user_session.auto_tare =>
            {
                if !self.read_only {
                    self.preheat_anomaly_at = Some(now);
                }
                false
            }
            // In preheat, with auto-tare off: the user owns the zero, and the
            // untared-cup settle tells a load at rest from a hand (#389, X31).
            Baseline::Tared if mode == Some(ActiveMode::Espresso) => {
                let Some(from) = from_net else {
                    return false;
                };
                self.untared_settle = Some(UntaredSettle::start(
                    SettleEntry::Disturbance { from },
                    raw_g,
                    now,
                ));
                true
            }
            _ => false,
        }
    }
}

impl CremaCore {
    /// A flowing espresso, or hot water, before its gate (#753 step 2): its
    /// zero known or not, or refused only for a tare not seen landing. Not
    /// while a tare's wait is open: a gap inside it that ends on the landing
    /// is the scale taring (some pause their notifications). Only for as long
    /// as the wait can last, its timeout and the fallback's window: the wait
    /// ends only on a reading, and a stall that keeps it open would hide what
    /// was set down meanwhile, which the stall's return could then land as a
    /// tare (review-750, #802).
    pub(crate) fn before_gate_flowing(&self) -> bool {
        if self
            .tare_gate
            .is_some_and(|sent| self.clock.saturating_sub(sent) < 2 * crate::TARE_SETTLE_TIMEOUT)
        {
            return false;
        }
        let Some(session) = self.session else {
            return false;
        };
        let flowing = match session.mode {
            ActiveMode::Espresso => self.flow_started.is_some() || self.sample_flow_at.is_some(),
            ActiveMode::HotWater => self.flow_running(),
            _ => false,
        };
        flowing
            && matches!(
                session.baseline,
                Baseline::Tared
                    | Baseline::Unknown
                    | Baseline::Refused {
                        why: Blocked::ScaleNotTared,
                        last: None,
                    }
            )
    }

    /// An anomaly before the gate (#753 step 2), for `why`
    /// ([`de1_domain::session::Session::blind`]). The session is blind for the
    /// rest of it, and the water leg and the backstop end it, late, never
    /// early. Anywhere else, nothing.
    pub(crate) fn blind_before_gate(&mut self, why: Blocked) {
        if !self.before_gate_flowing() {
            return;
        }
        if let Some(session) = self.session.as_mut() {
            session.blind(why);
        }
        // A late landing can't bring weight back now.
        self.tare_unlanded = false;
        self.refresh_auto_stop_targets();
    }

    /// First flow (#753 step 2): a scale that isn't fresh then (stale, or
    /// silent since it connected), a preheat settle still weighing a load, a
    /// preheat anomaly no re-tare resolved, or a preheat disconnect (X30)
    /// makes the shot blind. A scale asleep by design isn't an anomaly, and
    /// with no scale there's nothing to judge. A re-tare's wait still open
    /// defers to its end ([`blind_on_preheat_anomaly`](Self::blind_on_preheat_anomaly)).
    pub(crate) fn check_at_first_flow(&mut self, now: Duration) {
        if self.scale.codec.is_none() || !self.before_gate_flowing() {
            return;
        }
        if std::mem::take(&mut self.preheat_link_lost) {
            self.blind_before_gate(Blocked::ScaleLost);
            return;
        }
        if self.preheat_anomaly_at.take().is_some() {
            self.blind_before_gate(Blocked::ScaleDisturbed);
            return;
        }
        let link = self.scale.watch.link(now, self.scale_dormant());
        let quiet = de1_domain::scale_trust::shows_pre_gate_gap(link, now);
        let settling = self
            .untared_settle
            .is_some_and(|s| s.disturbed_from.is_some());
        if settling {
            // Its readings were held back from the step detector.
            self.untared_settle = None;
            self.weight_gate.reset();
        }
        if settling {
            self.blind_before_gate(Blocked::ScaleDisturbed);
        } else if quiet {
            self.blind_before_gate(Blocked::ScaleLost);
        }
    }
}

impl CremaCore {
    /// A preheat re-tare's wait ended (X30): in flow, an anomaly it didn't
    /// resolve (not seen landing, or sent before the anomaly) makes the shot
    /// blind. In preheat, first flow decides.
    pub(crate) fn blind_on_preheat_anomaly(&mut self) {
        let flowing = self.flow_started.is_some() || self.sample_flow_at.is_some();
        if flowing && self.preheat_anomaly_at.take().is_some() {
            self.blind_before_gate(Blocked::ScaleDisturbed);
        }
    }

    /// Auto-tare is off: the user's zero stands, so the session is `Tared`,
    /// unless the scale reads over 5 g as it opens. Then whatever is on it,
    /// last shot's cup or a spoon, can't be told from coffee, and the weight
    /// stop is refused for the session; the volume and time limits stay live
    /// (`DESIGN.md` §3.5). A scale that hasn't read yet has no zero to stand:
    /// the session stays `Unknown`, and its first reading, if it comes before
    /// flow, is checked the same way, or a load set down before it would read
    /// as coffee.
    ///
    /// With `vessel` (an espresso's open, never the pending first reading or
    /// hot water), a vessel on the cup scale whose contents are known and
    /// whose readings since it went on are steady at its expected gross
    /// gives the zero instead: the window's maximum, what is actually on the
    /// scale (review-750's design check for #669). A tare at the open, in
    /// software: anything set down later goes to the preheat settle, and
    /// anything lifted reads low, so it can only stop late.
    pub(crate) fn take_users_zero(&mut self, vessel: bool) {
        let reading = self.scale.codec.as_ref().map(|_| self.scale.last_reading_g);
        let vessel_zero = if vessel && reading.flatten().is_some() {
            self.vessel_zero_at_open()
        } else {
            None
        };
        if let Some(zero) = vessel_zero {
            self.saw_zero_offset_g = zero;
            self.users_zero_pending = false;
            // The net just stepped by the zero, which the flow trend would
            // read as a pour. The spike gate keeps the last reading, on the
            // new zero: a load set down before the next reading is a step in
            // preheat, not the shot's first baseline (review-943).
            self.flow.reset();
            self.weight_gate
                .rebase(reading.flatten().map_or(0.0, |g| g - zero));
            if let Some(session) = self.session.as_mut() {
                session.tared();
            }
            return;
        }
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
