//! The hot-water pour as the shells show it ([`WaterPourView`],
//! `planning/specs/water-pour-display.md`).
//!
//! A pure read of what the core already holds: it never ticks, sends nothing
//! and changes no stop. The only state kept for it is [`WaterPour`]: the
//! target the pour began with, and whether the tare sent for *this* water was
//! seen landing in time to weigh all of it. The core's own "tare observed" flag can still be an earlier
//! shot's, so it is not asked.
use std::time::Duration;

use de1_domain::scale_trust::WeightAuthority;
use de1_domain::session::{ActiveMode, Observed};
use de1_domain::{HotWaterTarget, WaterPourSource, WaterPourStatus, WaterPourView};

use crate::CremaCore;
use crate::stop_control::{NO_LEGS, StopLegs};

/// A remote's copy moves on this often while only the amount changes.
const RELAY_EVERY: Duration = Duration::from_secs(1);

/// A tare that lands with more than this already poured, ml, came too late: the
/// scale's zero took that water off. In time, it lands within half a second of
/// the start, before the water or with its first drops.
const LATE_TARE_ML: f32 = 3.0;

/// The tare sent for this water.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaterTare {
    /// None: auto-tare off, time mode, no scale, or a pour first seen midway.
    None,
    Sent,
    Landed,
    /// It landed over [`LATE_TARE_ML`]: the scale never weighs the whole pour.
    Late,
}

/// What the display keeps of the pour that runs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WaterPour {
    target_g: Option<f32>,
    target_s: Option<f32>,
    tare: WaterTare,
    /// The copy last given to the remotes, and when.
    relayed: Option<(Duration, WaterPourView)>,
}

impl WaterPour {
    /// The pour begins, asked for `target`.
    pub(crate) fn begin(target: Option<HotWaterTarget>) -> Self {
        Self {
            target_g: target.and_then(|t| t.volume_ml),
            target_s: target.and_then(|t| t.time_s),
            tare: WaterTare::None,
            relayed: None,
        }
    }

    /// The pour's own tare went out.
    pub(crate) fn tare_sent(&mut self) {
        self.tare = WaterTare::Sent;
    }

    /// A tare was seen landing with `poured_ml` in the cup: this water's, if
    /// it sent one.
    pub(crate) fn tare_landed(&mut self, poured_ml: f32) {
        if self.tare == WaterTare::Sent {
            self.tare = if poured_ml > LATE_TARE_ML {
                WaterTare::Late
            } else {
                WaterTare::Landed
            };
        }
    }
}

impl CremaCore {
    /// The hot-water pour now running, or `None`. A mirror has none of its
    /// own: the hub's comes with the recipe fields.
    #[must_use]
    pub fn water_pour_view(&self) -> Option<WaterPourView> {
        let pour = self
            .water_pour
            .as_ref()
            .filter(|_| !self.read_only && self.hot_water_pouring())?;
        let (added_g, source) = self.water_added(pour).unzip();
        Some(WaterPourView {
            target_g: pour.target_g,
            target_s: pour.target_s,
            added_g,
            source,
            status: pour.target_g.and_then(|_| self.water_pour_status()),
        })
    }

    /// [`Self::water_pour_view`] as JSON, `null` for none.
    ///
    /// # Errors
    /// The JSON error string.
    pub fn water_pour_view_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.water_pour_view()).map_err(|e| e.to_string())
    }

    /// The water this pour added, and what says so.
    fn water_added(&self, pour: &WaterPour) -> Option<(f32, WaterPourSource)> {
        let session = self.session.filter(|s| s.mode == ActiveMode::HotWater)?;
        if session.observed == Observed::Unseen {
            return None;
        }
        let poured = self.volume_integrator.pour_ml();
        let zeroed = pour.tare == WaterTare::Landed;
        let (g, source) = match self.hot_water_authority() {
            WeightAuthority::Trusted if zeroed => (
                self.last_scale_estimate.as_ref()?.weight,
                WaterPourSource::Scale,
            ),
            WeightAuthority::Lost(last) if zeroed => (
                last.weight_g + (poured - last.pour_ml).max(0.0),
                WaterPourSource::Estimate,
            ),
            // Nothing has flowed yet: nothing is known.
            _ if poured <= 0.0 => return None,
            _ => (poured, WaterPourSource::Estimate),
        };
        g.is_finite().then(|| (g.max(0.0), source))
    }

    /// What stops a pour with an amount asked for, when its weight can't.
    fn water_pour_status(&self) -> Option<WaterPourStatus> {
        let legs = self
            .auto_stop
            .as_ref()
            .map(|f| f.legs)
            .filter(|legs| matches!(legs, StopLegs::HotWater { .. }));
        let on_weight = matches!(
            legs,
            Some(StopLegs::HotWater {
                weight_g: Some(_),
                ..
            })
        );
        if !on_weight && self.scale.codec.is_none() {
            // No scale to miss.
            return None;
        }
        if self.began_unseen() {
            // Its volume counts from when Crema joined, not from the start.
            return Some(WaterPourStatus::CheckCup);
        }
        if on_weight && self.hot_water_authority() == WeightAuthority::Pending {
            // The tare's landing is still awaited, as in every pour.
            return None;
        }
        let (live, estimate) = legs.map_or((NO_LEGS, None), |legs| self.leg_targets(legs));
        if live.weight.is_some() {
            None
        } else if estimate.is_some() || live.volume.is_some() {
            Some(WaterPourStatus::EstimatedStop)
        } else {
            Some(WaterPourStatus::CheckCup)
        }
    }

    /// The pour for the remotes: at once when anything but the amount
    /// changes, else a new amount every [`RELAY_EVERY`]. Two calls inside it
    /// are equal, so a pour doesn't re-send the snapshot on every reading.
    pub(crate) fn relayed_water_pour(&mut self) -> Option<WaterPourView> {
        let mut view = self.water_pour_view()?;
        view.added_g = view.added_g.map(|g| (g * 10.0).round() / 10.0);
        let now = self.clock;
        let pour = self.water_pour.as_mut()?;
        let same = |last: &WaterPourView| {
            view.added_g.is_some() == last.added_g.is_some()
                && WaterPourView {
                    added_g: last.added_g,
                    ..view
                } == *last
        };
        if let Some((_, last)) = pour
            .relayed
            .filter(|(at, last)| now.saturating_sub(*at) < RELAY_EVERY && same(last))
        {
            return Some(last);
        }
        pour.relayed = Some((now, view));
        Some(view)
    }
}

#[cfg(test)]
#[path = "water_pour_tests.rs"]
mod tests;
