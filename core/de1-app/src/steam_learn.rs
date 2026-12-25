//! "Learn from my stops" (#848; A10, off by default): a steam the user ends
//! before its timer adds its time to the calibration, as a
//! [learned](CalibrationSource::Learned) point that counts a quarter.
//!
//! Only their own early end teaches: Stop, −5 s, or the group head. The
//! DE1's timer, the milk probe, a top-up, a calibration steam, a recipe step
//! whose time isn't from its weighed milk, and a steam across a dropped link
//! don't.
//!
//! A quarter needs something to weigh against: only a flow with a guided or
//! typed point learns. At any other, one early stop would be its whole
//! calibration, or replace the estimate between its neighbours.
//!
//! One milk weigh gives one point at most. Milk steamed again wasn't done at
//! the first stop, so that takes the point back; a purge of the wand counts
//! for nothing. The user deletes one in the flow's list of points.

use de1_domain::stop::StopCause;
use de1_domain::{
    CalibrationPoint, CalibrationSource, DEFAULT_FINISH_C, MILK_MIN_G, STEAM_STEP_MIN_S, ghc_byte,
    steam_time,
};
use de1_protocol::MachineState;

use crate::CremaCore;
use crate::milk_probe::TIMER_SLACK_S;
use crate::steam_milk::EndedSteam;

/// An end at the machine this close to its timer, seconds, may be the timer:
/// the DE1 doesn't say which it was.
const MACHINE_SLACK_S: f32 = 3.0;
/// A stop under this share of the time the calibration gives the milk isn't
/// milk that was done: a false start, or more steam for a jug weighed again.
const MIN_SHARE: f32 = 0.5;

/// What became of the last milk weighed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Milk {
    #[default]
    Fresh,
    Steamed,
    /// Steamed, and the stop gave the point made at this time.
    Learned(i64),
}

/// The switch, which is the user's, and the milk, which is the link's.
#[derive(Debug, Default)]
pub(crate) struct SteamLearn {
    enabled: bool,
    milk: Milk,
}

impl SteamLearn {
    /// A new weigh, or a new link.
    pub(crate) fn new_milk(&mut self) {
        self.milk = Milk::Fresh;
    }
}

impl CremaCore {
    /// Turn "Learn from my stops" on or off (off by default). Off keeps the
    /// points learned so far.
    pub fn set_steam_learn_from_stops(&mut self, enabled: bool) {
        self.steam_milk.learn.enabled = enabled;
    }

    /// A steam starting now may teach: its time is the user's or comes from
    /// milk weighed for it, to the finish a learned point is for.
    pub(crate) fn steam_may_teach(&self) -> bool {
        self.steam_milk.stand_in_s().is_none()
            && self.overlay_steam().is_none_or(|step| {
                step.finish_c == DEFAULT_FINISH_C && self.recipe_time_is_weighed()
            })
    }

    /// Learn from the steam that just ended, or take back what its milk
    /// taught before. Returns whether the saved calibration changed.
    pub(crate) fn steam_learn(&mut self, ended: &EndedSteam) -> bool {
        #[allow(clippy::cast_precision_loss)] // seconds
        let purge = ended.record.steaming_s < STEAM_STEP_MIN_S as f32;
        if purge && !ended.start.topped_up {
            return false;
        }
        let before = std::mem::replace(&mut self.steam_milk.learn.milk, Milk::Steamed);
        let point = match before {
            Milk::Fresh => self.learned_point(ended),
            Milk::Steamed | Milk::Learned(_) => None,
        };
        let Some((machine, persisted)) = self.steam_milk.machine_mut() else {
            return false;
        };
        let changed = match (before, point) {
            (Milk::Learned(at_ms), _) => machine.calibration.remove(at_ms),
            (_, Some(point)) => {
                let at_ms = point.at_ms;
                // Full, with no learned point to make room, it is refused.
                let added = machine.calibration.add(point).is_ok();
                if added {
                    self.steam_milk.learn.milk = Milk::Learned(at_ms);
                }
                added
            }
            _ => false,
        };
        changed && persisted
    }

    /// The point `ended` teaches, if any.
    fn learned_point(&self, ended: &EndedSteam) -> Option<CalibrationPoint> {
        let t = &self.steam_milk;
        let record = &ended.record;
        let milk_g = record.milk_g.filter(|&g| g >= MILK_MIN_G)?;
        let flow_ml_s = record.flow_ml_s?;
        // The sheet opened, or the flow changed, while it steamed.
        let steady = t.stand_in_s().is_none() && t.steam_flow() == Some(flow_ml_s);
        if !t.learn.enabled || !ended.start.may_teach || !steady || !self.ended_early(ended) {
            return None;
        }
        // Its time names the point for removal.
        if record.at_ms <= 0 {
            return None;
        }
        let set = &t.machine()?.calibration;
        if !set.has_own_point_at(flow_ml_s) {
            return None;
        }
        let usual = steam_time(milk_g, flow_ml_s, DEFAULT_FINISH_C, set).ok()?;
        if record.steaming_s < usual.seconds * MIN_SHARE {
            return None;
        }
        Some(CalibrationPoint {
            flow_ml_s,
            milk_g,
            seconds: record.steaming_s,
            finish_c: DEFAULT_FINISH_C,
            at_ms: record.at_ms,
            source: CalibrationSource::Learned,
        })
    }

    /// The user ended it before the timer its DE1 is known to have held. An
    /// end at the machine is theirs only where there's a group head to tap
    /// and no probe of its own stopping it, and the DE1 went Idle from it:
    /// not out of water, asleep or in error.
    fn ended_early(&self, ended: &EndedSteam) -> bool {
        let Some(timer_s) = ended.timer_s else {
            return false;
        };
        let slack_s = match ended.cause {
            Some(StopCause::User) => TIMER_SLACK_S,
            Some(StopCause::Auto(_)) => return false,
            None => {
                let group_head = self.de1_ghc_info.is_some_and(|word| ghc_byte(word) != 0);
                let idle = self
                    .last_state
                    .is_some_and(|s| s.state == MachineState::Idle);
                if !group_head || !idle || ended.start.firmware_probe {
                    return false;
                }
                MACHINE_SLACK_S
            }
        };
        ended.record.steaming_s < timer_s - slack_s
    }
}
