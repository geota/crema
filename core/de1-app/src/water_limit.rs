//! The lower water limit behind a water that may start by itself (#864,
//! `planning/specs/shot-water.md`), and the proof that the DE1 holds it.
//!
//! With a scale, the packet asks the DE1 for 250 ml and Crema stops the pour
//! by weight ([`de1_domain::hot_water`]). A water nobody taps Start for gets
//! less room: [`water_limit_ml`], half as much again as the amount. Nothing
//! claims the limit yet; without a claim every write is as it was.
//!
//! - **One step's.** A claim names the run and the Water step it is for. It
//!   holds while that step is the one a hot-water press would count for, and
//!   is gone for good once it isn't (done, skipped, ended, Back, Redo,
//!   detached) and on every new link. Then the packet is the user's again.
//! - **Only behind a weight stop.** With no operational scale the packet
//!   holds the amount itself, as ever, and the DE1 stops there.
//! - **A backstop is marked.** Crema's own volume stop stands in for a scale
//!   that can't stop the pour only behind a backstop
//!   ([`CremaCore::packet_is_backstop`]): it would race the DE1's own stop
//!   on a packet that holds the amount.
//! - **Proved.** An ordinary packet counts as landed once queued. While a
//!   claim holds, and until the user's packet is back after one, an idle DE1
//!   is sent the packet idle-only, whose outcome the shell reports.
//!   [`CremaCore::water_limit_held`] is true only once the exact packet
//!   wanted now is confirmed. A packet written, an outcome lost and a new
//!   link each end the proof.

use de1_domain::{HOT_WATER_STOP_ON_SCALE_ML, HotWaterTarget, water_limit_ml};

use crate::CremaCore;

/// The run and Water step the lower limit is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WaterLimitClaim {
    pub(crate) run_id: String,
    pub(crate) step_id: String,
}

/// The limit's claim, and what is known of the packet on the DE1.
#[derive(Debug, Default)]
pub(crate) struct WaterLimit {
    claim: Option<WaterLimitClaim>,
    /// The volume of the last packet written, if it is a backstop.
    backstop_ml: Option<f32>,
    /// The packet the DE1 is known to hold: confirmed by the shell or read
    /// back, with none written since.
    confirmed: Option<[u8; 9]>,
    /// The packet last sent for its confirmation, so that one another
    /// controller replaced isn't sent for ever.
    asked: Option<[u8; 9]>,
    /// A packet with the lower limit went out, and the user's isn't
    /// confirmed back yet.
    outstanding: bool,
    /// The last packet written was a claimed step's.
    wrote_claimed: bool,
}

impl WaterLimit {
    /// Whether an idle DE1's packets are sent for a confirmation.
    pub(crate) fn proves(&self) -> bool {
        self.claim.is_some() || self.outstanding
    }

    /// Whether `bytes` still have to be sent for one.
    pub(crate) fn unproved(&self, bytes: [u8; 9]) -> bool {
        self.proves() && self.confirmed != Some(bytes) && self.asked != Some(bytes)
    }

    /// A packet went out, `asking` for its confirmation.
    pub(crate) fn wrote(&mut self, bytes: [u8; 9], backstop_ml: Option<f32>, asking: bool) {
        self.backstop_ml = backstop_ml;
        self.confirmed = None;
        self.asked = asking.then_some(bytes);
        self.wrote_claimed = self.claim.is_some();
        self.outstanding |= self.wrote_claimed;
    }

    /// The DE1 holds `bytes`: the last packet `written`, or another. Only the
    /// user's own packet ends the restore, not a late word of the limited one.
    pub(crate) fn holds(&mut self, bytes: [u8; 9], written: Option<[u8; 9]>) {
        self.confirmed = Some(bytes);
        if !self.wrote_claimed && written == Some(bytes) {
            self.outstanding = false;
        }
    }

    /// A packet didn't land, or may not have: ask again.
    pub(crate) fn unsure(&mut self) {
        self.confirmed = None;
        self.asked = None;
    }

    /// A new link: the claim and the proof were the old one's. The mark goes
    /// with the packet it is about, which a running pour still stops by.
    pub(crate) fn new_link(&mut self) {
        *self = Self {
            backstop_ml: self.backstop_ml,
            ..Self::default()
        };
    }
}

impl CremaCore {
    /// Claim the lower limit for the run's pending Water step: the next drive
    /// writes it. A claim for any other step is dropped.
    #[cfg_attr(not(test), expect(dead_code, reason = "claimed by #864's PR 3"))]
    pub(crate) fn claim_water_limit(&mut self, claim: WaterLimitClaim) {
        self.water_limit.claim = Some(claim);
    }

    /// Give the claim up: the next drive writes the user's packet back.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by #864's PR 3"))]
    pub(crate) fn release_water_limit(&mut self) {
        self.water_limit.claim = None;
    }

    /// Whether the claimed step is still the one a hot-water press counts for.
    fn water_limit_claimed(&self) -> bool {
        self.water_limit
            .claim
            .as_ref()
            .is_some_and(|c| self.water_pending_for(&c.run_id, &c.step_id))
    }

    /// Drop a claim whose step is over, before a packet is built on it.
    pub(crate) fn expire_water_limit(&mut self) {
        if self.water_limit.claim.is_some() && !self.water_limit_claimed() {
            self.water_limit.claim = None;
        }
    }

    /// `target` with the claimed step's lower limit for its backstop.
    pub(crate) fn with_water_limit(&self, target: HotWaterTarget) -> HotWaterTarget {
        match (target.volume_ml, target.stop_weight_g) {
            (Some(ml), Some(_)) if self.water_limit_claimed() => HotWaterTarget {
                wire_volume_ml: water_limit_ml(ml),
                ..target
            },
            _ => target,
        }
    }

    /// The packet's volume is a backstop behind Crema's own stop, not the
    /// amount the DE1 is to stop at: the 250 ml one, or one written as such.
    pub(crate) fn packet_is_backstop(&self) -> bool {
        self.steam_hotwater_settings.as_ref().is_some_and(|p| {
            let ml = p.hot_water_volume_ml;
            ml >= HOT_WATER_STOP_ON_SCALE_ML - 0.5
                || self
                    .water_limit
                    .backstop_ml
                    .is_some_and(|mark| (mark - ml).abs() < 0.5)
        })
    }

    /// The DE1 is confirmed to hold the claimed step's exact packet, on this
    /// link, with nothing else on its way: a confirmation is taken only once
    /// no packet is unreported, and any write ends it.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by #864's PR 3"))]
    pub(crate) fn water_limit_held(&self) -> bool {
        self.water_limit_claimed()
            && self.link.settled
            && self.scale_operational()
            && self
                .desired_shot_settings()
                .is_some_and(|p| self.water_limit.confirmed == Some(p.encode()))
    }
}
