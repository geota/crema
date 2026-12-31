//! Whether the steam boiler is cool enough to descale, and how long until it is.
//!
//! Decent asks for the boiler to be at or below 60 °C before every descale;
//! from hot that takes over an hour. Ported from Decenza `755c72da`
//! (`SteamBoilerCooldown`): the minutes come from how fast the boiler is
//! cooling now, so they hold for any model or mains voltage. Decenza advises
//! and lets the user go on ("Descale anyway"); so does Crema.
//!
//! Decenza also turns the steam heater off as its descale page opens. Crema
//! doesn't: with the heater on there is no estimate, and the user is told the
//! boiler won't cool until it is off ([`DescaleBoiler::HeaterOn`]).

use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Decent's limit for the steam boiler before a descale, °C.
pub const DESCALE_MAX_STEAM_C: f32 = 60.0;

/// What the boiler cools towards, °C (Decenza: a DE1 asleep went from 160 to
/// 61 °C in 87 min, its group then at 30 °C).
const RESTING_C: f64 = 30.0;

/// A rise this far above the lowest reading is heating, not noise.
const REHEATED_C: f32 = 2.0;

/// Lost degrees needed before there is an estimate.
const MIN_DROPS: usize = 4;

/// Lost degrees the estimate looks back over.
const MAX_DROPS: usize = 11;

/// With no reading for this long, the temperature is unknown again.
const STALE_AFTER: Duration = Duration::from_secs(30);

/// Where the steam boiler stands for a descale.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum DescaleBoiler {
    /// No temperature read on this link, or none lately.
    #[default]
    Unknown,
    /// Cool enough to descale.
    Cool,
    /// Too hot, and the steam heater keeps it so.
    HeaterOn,
    /// Too hot, with the heater off.
    #[serde(rename_all = "camelCase")]
    Cooling {
        /// Minutes until it is cool enough; `None` until it has cooled for
        /// long enough to say.
        minutes_left: Option<u32>,
    },
}

/// Follows the steam boiler's temperature. A DE1 reports whole degrees, so
/// only the moment it loses one says how fast it cools.
#[derive(Debug, Clone, Default)]
pub struct DescaleBoilerTracker {
    now: DescaleBoiler,
    read_at: Duration,
    /// The lowest reading since it last heated.
    lowest_c: Option<f32>,
    /// Each degree lost: the new reading, and when.
    drops: VecDeque<(f32, Duration)>,
}

impl DescaleBoilerTracker {
    /// Where the boiler stands.
    #[must_use]
    pub fn now(&self) -> DescaleBoiler {
        self.now
    }

    /// Fold one reading. `heater_on`: the machine is heating the boiler.
    pub fn on_sample(&mut self, steam_c: f32, heater_on: bool, now: Duration) {
        // 0 is a missing reading, not a temperature.
        if !steam_c.is_finite() || steam_c <= 0.0 {
            return;
        }
        self.expire(now);
        self.read_at = now;
        // Once cool, a degree of noise doesn't make it hot again.
        let limit = if self.now == DescaleBoiler::Cool {
            DESCALE_MAX_STEAM_C + REHEATED_C
        } else {
            DESCALE_MAX_STEAM_C
        };
        if steam_c <= limit {
            *self = Self {
                now: DescaleBoiler::Cool,
                read_at: now,
                ..Self::default()
            };
            return;
        }
        if heater_on {
            *self = Self {
                now: DescaleBoiler::HeaterOn,
                read_at: now,
                ..Self::default()
            };
            return;
        }
        let shown = match self.now {
            DescaleBoiler::Cooling { minutes_left } => minutes_left,
            _ => None,
        };
        let minutes_left = match self.lowest_c {
            Some(lowest) if steam_c <= lowest - 1.0 => {
                self.lowest_c = Some(steam_c);
                self.drops.push_back((steam_c, now));
                if self.drops.len() > MAX_DROPS {
                    self.drops.pop_front();
                }
                self.estimate().map(|minutes| steady(shown, minutes))
            }
            Some(lowest) if steam_c <= lowest + REHEATED_C => shown,
            // The first reading, or it heated again.
            _ => {
                self.drops.clear();
                self.lowest_c = Some(steam_c);
                None
            }
        };
        self.now = DescaleBoiler::Cooling { minutes_left };
    }

    /// Forget a temperature that has not been read for a while.
    pub fn expire(&mut self, now: Duration) {
        if now.saturating_sub(self.read_at) >= STALE_AFTER {
            *self = Self::default();
        }
    }

    /// Minutes from the last lost degree until the boiler is cool enough,
    /// cooling exponentially towards [`RESTING_C`].
    fn estimate(&self) -> Option<f64> {
        if self.drops.len() < MIN_DROPS {
            return None;
        }
        let (first, last) = (self.drops.front()?, self.drops.back()?);
        let above = |celsius: f32| f64::from(celsius) - RESTING_C;
        let minutes = last.1.saturating_sub(first.1).as_secs_f64() / 60.0;
        Some(
            minutes * (above(last.0) / above(DESCALE_MAX_STEAM_C)).ln()
                / (above(first.0) / above(last.0)).ln(),
        )
    }
}

/// The minutes to show: in fives above ten, and not back up for a small
/// correction, so the number counts down instead of jumping about.
fn steady(shown: Option<u32>, minutes: f64) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let exact = minutes.ceil().max(1.0) as u32;
    let rounded = if exact > 10 {
        exact.next_multiple_of(5)
    } else {
        exact
    };
    match shown {
        Some(shown) if rounded > shown && rounded - shown <= 5.max(shown / 10) => shown,
        _ => rounded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u32) -> Duration {
        Duration::from_secs(u64::from(s))
    }

    fn minutes(tracker: &DescaleBoilerTracker) -> Option<u32> {
        match tracker.now() {
            DescaleBoiler::Cooling { minutes_left } => minutes_left,
            other => panic!("{other:?}"),
        }
    }

    /// Whole degrees, as a DE1 reports them, towards a resting temperature
    /// the estimate does not know (Decenza's own test curve).
    #[allow(clippy::cast_possible_truncation)]
    fn steam_c(second: u32) -> f32 {
        (35.0 + 125.0 * (-f64::from(second) / 3300.0).exp()).floor() as f32
    }

    #[test]
    fn the_estimate_follows_the_fall_without_jumping() {
        let cool_at = (0..).find(|&s| steam_c(s) <= DESCALE_MAX_STEAM_C).unwrap();
        let mut tracker = DescaleBoilerTracker::default();
        let mut shown: Option<u32> = None;
        for second in 0..cool_at {
            tracker.on_sample(steam_c(second), false, secs(second));
            let now = minutes(&tracker);
            if second == 30 {
                assert_eq!(now, None, "too soon to say");
            }
            if let (Some(before), Some(now)) = (shown, now) {
                assert!(now <= before, "{before} rose to {now} at {second} s");
            }
            if second >= 300 {
                let left = f64::from(cool_at - second) / 60.0;
                let now = f64::from(now.expect("settled"));
                assert!(
                    (now - left).abs() <= 7.0 + left * 0.1,
                    "{left} min left, shown {now}"
                );
            }
            shown = now;
        }
        tracker.on_sample(steam_c(cool_at), false, secs(cool_at));
        assert_eq!(tracker.now(), DescaleBoiler::Cool);
    }

    #[test]
    fn nothing_read_is_unknown_and_an_old_reading_becomes_unknown() {
        let mut tracker = DescaleBoilerTracker::default();
        assert_eq!(tracker.now(), DescaleBoiler::Unknown);
        tracker.on_sample(0.0, false, secs(1));
        assert_eq!(tracker.now(), DescaleBoiler::Unknown);
        tracker.on_sample(45.0, false, secs(2));
        tracker.expire(secs(31));
        assert_eq!(tracker.now(), DescaleBoiler::Cool);
        tracker.expire(secs(32));
        assert_eq!(tracker.now(), DescaleBoiler::Unknown);
    }

    #[test]
    fn the_limit_is_60_and_noise_there_does_not_flicker() {
        let mut tracker = DescaleBoilerTracker::default();
        tracker.on_sample(61.0, false, secs(1));
        assert_eq!(minutes(&tracker), None);
        tracker.on_sample(60.0, false, secs(2));
        assert_eq!(tracker.now(), DescaleBoiler::Cool);
        tracker.on_sample(61.0, false, secs(3));
        assert_eq!(tracker.now(), DescaleBoiler::Cool);
        tracker.on_sample(63.0, true, secs(4));
        assert_eq!(tracker.now(), DescaleBoiler::HeaterOn);
    }

    #[test]
    fn a_heated_boiler_has_no_estimate_and_starts_a_new_one_after() {
        let mut tracker = DescaleBoilerTracker::default();
        for i in 0..6_u8 {
            tracker.on_sample(150.0 - f32::from(i), false, secs(25 * u32::from(i)));
        }
        assert!(minutes(&tracker).is_some());
        // Steam eco lowers the target: it falls, but only to the new target.
        for i in 0..6_u8 {
            tracker.on_sample(145.0 - f32::from(i), true, secs(150 + 25 * u32::from(i)));
            assert_eq!(tracker.now(), DescaleBoiler::HeaterOn);
        }
        tracker.on_sample(139.0, false, secs(300));
        assert_eq!(minutes(&tracker), None);
        // Heated without the core knowing: the old fall no longer counts.
        for i in 0..5_u8 {
            tracker.on_sample(138.0 - f32::from(i), false, secs(301 + 25 * u32::from(i)));
        }
        assert!(minutes(&tracker).is_some());
        tracker.on_sample(150.0, false, secs(420));
        assert_eq!(minutes(&tracker), None);
    }

    #[test]
    fn a_small_correction_upwards_is_not_shown_a_large_one_is() {
        assert_eq!(steady(None, 41.2), 45);
        assert_eq!(steady(Some(45), 47.0), 45);
        assert_eq!(steady(Some(45), 39.0), 40);
        assert_eq!(steady(Some(45), 58.0), 60);
        assert_eq!(steady(Some(10), 8.1), 9);
        assert_eq!(steady(Some(9), 0.2), 1);
    }
}
