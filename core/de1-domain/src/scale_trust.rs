//! Whether a scale's weight can stop a session (`.scratch/machine-control/DESIGN.md`
//! §3.4).
//!
//! Trust has two dimensions. [`ScaleLink`] says whether the link is
//! delivering, and [`Baseline`] says whether the session's zero is known.
//! [`weight_authority`] combines them. [`ScaleWatch`] keeps the link's facts
//! and emits the stale and dead episodes once each.
//!
//! Sans-IO: nothing here holds a clock. The caller passes a monotonic `now`.

use std::time::Duration;

use crate::session::{Baseline, Blocked, LastTrusted};

/// A connected scale with no reading for this long is stale.
pub const STALE_AFTER: Duration = Duration::from_secs(1);

/// A gap in a scale's readings this long, in a flowing shot before the cup
/// is trusted, makes the shot blind (#753 step 2): a load set down in it can't
/// be told from coffee.
///
/// It is [`STALE_AFTER`]: every return before the gate is then blind, which
/// is why the unchecked return's band (G39) could go. 1.2 s would spare a
/// 2 Hz scale that drops one notification, but a 1.0 to 1.1 s stall with a
/// 5 to 12 g load set down in it then reads as coffee: 110 early stops on a
/// 1,152-case stall grid that 1.0 s ends late.
pub const PRE_GATE_GAP: Duration = STALE_AFTER;

/// Whether `link`, as it stands at `now` before a reading lands, shows a gap
/// of [`PRE_GATE_GAP`] or more: stale that long, or silent since it
/// connected, dead or gone. A scale asleep by design shows none.
#[must_use]
pub fn shows_pre_gate_gap(link: ScaleLink, now: Duration) -> bool {
    match link {
        // A scale too slow to stop on weight is refused for that, with the
        // backstop and the water leg, whatever its gaps.
        ScaleLink::Fresh { .. } | ScaleLink::Dormant | ScaleLink::TooSlow { .. } => false,
        ScaleLink::Stale { last_reading } => now.saturating_sub(last_reading) >= PRE_GATE_GAP,
        ScaleLink::Silent { .. } | ScaleLink::Dead { .. } | ScaleLink::Absent => true,
    }
}

/// With no sign of life for this long, a scale's link is presumed dead: the
/// 1 s stale timeout plus a 5 s grace, so a stream that only hiccuped resumes
/// before anything is torn down. From connect for a scale that never reported.
pub const DEAD_AFTER: Duration = Duration::from_secs(6);

/// Consecutive failed scale writes, with no reading in between, that presume
/// the link dead.
pub const MAX_WRITE_FAILURES: u32 = 3;

/// A scale whose median report interval is over this is too slow for a
/// weight stop (DECISIONS X13, stop-logic audit §3d): weight authority needs
/// about 2 Hz. Between 2 Hz (500 ms) and this, jitter is allowed for; at
/// 1 Hz or slower every reading is a return, and the stop's bands were
/// stretched to fit it, so such a scale is refused outright and the shot
/// ends late on purpose (the volume limit, or the backstop).
pub const SLOW_INTERVAL: Duration = Duration::from_millis(600);

/// How many report intervals the pace is judged on, newest last.
const PACE_WINDOW: usize = 8;

/// The fewest intervals a pace is judged on: before then, a scale is judged
/// by its link alone. Enough that a dropout or two right after a connect
/// can't make a live scale look slow.
const PACE_MIN_INTERVALS: usize = 5;

/// What the scale link is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleLink {
    /// No scale connected.
    Absent,
    /// Connected (or woken), no valid weight yet.
    Silent {
        /// Since when.
        since: Duration,
    },
    /// A valid weight within [`STALE_AFTER`].
    Fresh {
        /// The last valid weight.
        last_reading: Duration,
    },
    /// No valid weight for over [`STALE_AFTER`].
    Stale {
        /// The last valid weight.
        last_reading: Duration,
    },
    /// Reporting, but its median interval is over [`SLOW_INTERVAL`]: too
    /// slow to stop on weight.
    TooSlow {
        /// The last valid weight.
        last_reading: Duration,
    },
    /// No sign of life for [`DEAD_AFTER`], or [`MAX_WRITE_FAILURES`] failed
    /// writes.
    Dead {
        /// The last valid weight, if there was one.
        last_reading: Option<Duration>,
    },
    /// A Half Decent Scale in SoftSleep: silent by design.
    Dormant,
}

impl ScaleLink {
    /// A valid weight arrived within [`STALE_AFTER`].
    #[must_use]
    pub const fn is_fresh(self) -> bool {
        matches!(self, ScaleLink::Fresh { .. })
    }

    /// The link is gone for good, not on a blip: dead, or no scale at all.
    #[must_use]
    pub const fn is_gone(self) -> bool {
        matches!(self, ScaleLink::Dead { .. } | ScaleLink::Absent)
    }
}

/// What the weight may do for the session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WeightAuthority {
    /// Weight can stop the session.
    Trusted,
    /// May yet become trusted: the tare is pending, or the first reading.
    Pending,
    /// Flow had reached the cup and the scale can't speak for it now: the
    /// estimate finishes from the last trusted weight.
    Lost(LastTrusted),
    /// The scale went quiet before flow reached the cup, or was disturbed
    /// then.
    Blind,
    /// Weight can't be used for this session.
    Refused(Blocked),
}

/// The authority for an open session (`DESIGN.md` §3.4's table). `flowing`:
/// the session's flow has started.
#[must_use]
pub fn weight_authority(baseline: Baseline, link: ScaleLink, flowing: bool) -> WeightAuthority {
    match baseline {
        Baseline::Refused {
            last: Some(last), ..
        } => WeightAuthority::Lost(last),
        // Disturbed, or quiet or gone, before the cup had weight (#753 step
        // 2 for the latter): blind for the session.
        Baseline::Refused {
            why: Blocked::ScaleDisturbed | Blocked::ScaleLost,
            last: None,
        } => WeightAuthority::Blind,
        Baseline::Refused { why, last: None } => WeightAuthority::Refused(why),
        Baseline::Trusted(last) => match link {
            ScaleLink::Fresh { .. } => WeightAuthority::Trusted,
            _ => WeightAuthority::Lost(last),
        },
        Baseline::Unknown => match link {
            ScaleLink::Fresh { .. } | ScaleLink::Silent { .. } | ScaleLink::Dormant => {
                WeightAuthority::Pending
            }
            ScaleLink::TooSlow { .. } => WeightAuthority::Refused(Blocked::ScaleTooSlow),
            ScaleLink::Absent => WeightAuthority::Refused(Blocked::NoScale),
            ScaleLink::Stale { .. } | ScaleLink::Dead { .. } => {
                WeightAuthority::Refused(Blocked::ScaleSilent)
            }
        },
        Baseline::Tared => match link {
            ScaleLink::Fresh { .. } => WeightAuthority::Trusted,
            ScaleLink::TooSlow { .. } => WeightAuthority::Refused(Blocked::ScaleTooSlow),
            ScaleLink::Silent { .. } | ScaleLink::Dormant if !flowing => WeightAuthority::Pending,
            _ => WeightAuthority::Blind,
        },
    }
}

/// The authority a session would start with now, for the projection between
/// sessions: what arms if a shot started.
#[must_use]
pub fn prospective_authority(link: ScaleLink) -> WeightAuthority {
    match link {
        ScaleLink::Fresh { .. } => WeightAuthority::Trusted,
        other => weight_authority(Baseline::Unknown, other, false),
    }
}

/// A scale watch's episode events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WatchEvents {
    /// A reading stopped arriving: once per stale episode.
    pub stale: bool,
    /// Still nothing at [`DEAD_AFTER`]: once until a reading arrives.
    pub dead: bool,
}

/// The facts behind [`ScaleLink`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ScaleWatch {
    /// The last [`PACE_WINDOW`] report intervals, ms, oldest first.
    intervals: [u32; PACE_WINDOW],
    /// How many of [`intervals`](Self::intervals) are filled.
    interval_count: usize,
    /// When the scale connected or woke, if it's connected.
    silent_since: Option<Duration>,
    /// The last valid weight since then.
    last_reading: Option<Duration>,
    /// The last frame of any kind, which proves the link is alive.
    last_alive: Option<Duration>,
    /// Failed writes since the last reading.
    write_failures: u32,
    /// [`MAX_WRITE_FAILURES`] reached since the last reading.
    writes_dead: bool,
    /// The stale episode was reported.
    stale_reported: bool,
    /// A dead link was reported, and no reading has come since. Kept across
    /// a reconnect, so a scale that never reports isn't torn down every 6 s.
    dead_reported: bool,
}

impl ScaleWatch {
    /// A new watch with no scale.
    #[must_use]
    pub fn new() -> ScaleWatch {
        ScaleWatch::default()
    }

    /// A scale connected at `now`. The dead timeout starts here.
    pub fn connect(&mut self, now: Duration) {
        *self = ScaleWatch {
            silent_since: Some(now),
            dead_reported: self.dead_reported,
            ..ScaleWatch::default()
        };
    }

    /// The scale went away.
    pub fn disconnect(&mut self) {
        *self = ScaleWatch {
            dead_reported: self.dead_reported,
            ..ScaleWatch::default()
        };
    }

    /// The scale was asked to wake from sleep at `now`, or the core was
    /// rebuilt around it: it's silent until it reports again, and the dead
    /// timeout restarts.
    pub fn woken(&mut self, now: Duration) {
        if self.silent_since.is_some() {
            self.silent_since = Some(now);
            self.last_reading = None;
            self.last_alive = None;
            self.stale_reported = false;
        }
    }

    /// A valid weight at `now`.
    pub fn reading(&mut self, now: Duration) {
        if self.silent_since.is_none() {
            return;
        }
        if let Some(prev) = self.last_reading {
            let ms = u32::try_from(now.saturating_sub(prev).as_millis()).unwrap_or(u32::MAX);
            if self.interval_count == PACE_WINDOW {
                self.intervals.copy_within(1.., 0);
                self.intervals[PACE_WINDOW - 1] = ms;
            } else {
                self.intervals[self.interval_count] = ms;
                self.interval_count += 1;
            }
        }
        self.last_reading = Some(now);
        self.last_alive = Some(now);
        self.write_failures = 0;
        self.writes_dead = false;
        self.stale_reported = false;
        self.dead_reported = false;
    }

    /// A frame with no valid weight (a unit-recovery frame): the link is
    /// alive, but the weight isn't fresh.
    pub fn alive(&mut self, now: Duration) {
        if self.silent_since.is_some() {
            self.last_alive = Some(now);
        }
    }

    /// A write the shell sent. Returns whether this failure made
    /// [`MAX_WRITE_FAILURES`] in a row, which marks the link dead and starts
    /// the count over.
    pub fn write_result(&mut self, ok: bool) -> bool {
        if self.silent_since.is_none() {
            return false;
        }
        if ok {
            self.write_failures = 0;
            return false;
        }
        self.write_failures += 1;
        if self.write_failures < MAX_WRITE_FAILURES {
            return false;
        }
        self.write_failures = 0;
        self.writes_dead = true;
        true
    }

    /// The scale's median report interval over its last few readings, once
    /// there are enough to judge.
    #[must_use]
    pub fn median_interval(&self) -> Option<Duration> {
        if self.interval_count < PACE_MIN_INTERVALS {
            return None;
        }
        let mut sorted = self.intervals;
        let filled = &mut sorted[..self.interval_count];
        filled.sort_unstable();
        // The lower middle: a gap can't tip an even count over.
        Some(Duration::from_millis(u64::from(
            filled[(filled.len() - 1) / 2],
        )))
    }

    /// The time between the last two readings, if there were two.
    #[must_use]
    pub fn last_interval(&self) -> Option<Duration> {
        let ms = *self.intervals[..self.interval_count].last()?;
        Some(Duration::from_millis(u64::from(ms)))
    }

    /// The scale reports too slowly for a weight stop.
    #[must_use]
    pub fn too_slow(&self) -> bool {
        self.median_interval().is_some_and(|i| i > SLOW_INTERVAL)
    }

    /// The link at `now`. `dormant`: the scale sleeps by design.
    #[must_use]
    pub fn link(&self, now: Duration, dormant: bool) -> ScaleLink {
        let Some(since) = self.silent_since else {
            return ScaleLink::Absent;
        };
        if dormant {
            return ScaleLink::Dormant;
        }
        if self.writes_dead {
            return ScaleLink::Dead {
                last_reading: self.last_reading,
            };
        }
        // The last frame proves the link alive; before any, the connect.
        let alive = self.last_alive.unwrap_or(since);
        let dead = now.saturating_sub(alive) >= DEAD_AFTER;
        match self.last_reading {
            // Alive, and too slow for a weight stop whatever the gap now.
            Some(at) if !dead && self.too_slow() => ScaleLink::TooSlow { last_reading: at },
            Some(at) if now.saturating_sub(at) < STALE_AFTER => {
                ScaleLink::Fresh { last_reading: at }
            }
            Some(at) if dead => ScaleLink::Dead {
                last_reading: Some(at),
            },
            Some(at) => ScaleLink::Stale { last_reading: at },
            None if dead => ScaleLink::Dead { last_reading: None },
            None => ScaleLink::Silent { since },
        }
    }

    /// When the link turns dead by silence, if nothing arrives first:
    /// [`DEAD_AFTER`] past its last sign of life, or past the connect before
    /// any. `None` with no scale, a dormant one, or a link already dead on
    /// failed writes.
    #[must_use]
    pub fn dead_at(&self, dormant: bool) -> Option<Duration> {
        let since = self.silent_since?;
        if dormant || self.writes_dead {
            return None;
        }
        Some(self.last_alive.unwrap_or(since) + DEAD_AFTER)
    }

    /// Check for a new episode at `now`: stale once per episode, dead once
    /// until a reading arrives. A link dead on failed writes is reported by
    /// [`write_result`](Self::write_result), not here.
    pub fn poll(&mut self, now: Duration, dormant: bool) -> WatchEvents {
        let mut events = WatchEvents::default();
        if self.writes_dead {
            return events;
        }
        match self.link(now, dormant) {
            ScaleLink::Stale { .. } if !self.stale_reported => {
                self.stale_reported = true;
                events.stale = true;
            }
            ScaleLink::Dead { last_reading } => {
                if last_reading.is_some() && !self.stale_reported {
                    self.stale_reported = true;
                    events.stale = true;
                }
                if !self.dead_reported {
                    self.dead_reported = true;
                    events.dead = true;
                }
            }
            _ => {}
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_reading_is_fresh_for_a_second_then_stale_then_dead() {
        let mut watch = ScaleWatch::new();
        watch.connect(ms(0));
        watch.reading(ms(1_000));
        assert!(watch.link(ms(1_999), false).is_fresh());
        assert_eq!(
            watch.link(ms(2_000), false),
            ScaleLink::Stale {
                last_reading: ms(1_000)
            }
        );
        assert_eq!(
            watch.link(ms(7_000), false),
            ScaleLink::Dead {
                last_reading: Some(ms(1_000))
            }
        );
    }

    #[test]
    fn the_link_turns_dead_six_seconds_past_its_last_sign_of_life() {
        let mut watch = ScaleWatch::new();
        assert_eq!(watch.dead_at(false), None, "no scale");
        watch.connect(ms(1_000));
        assert_eq!(watch.dead_at(false), Some(ms(7_000)), "from the connect");
        assert_eq!(
            watch.dead_at(true),
            None,
            "a dormant scale sleeps by design"
        );
        watch.reading(ms(2_000));
        watch.alive(ms(3_000));
        assert_eq!(watch.dead_at(false), Some(ms(9_000)));
        for _ in 0..MAX_WRITE_FAILURES {
            watch.write_result(false);
        }
        assert_eq!(watch.dead_at(false), None, "already dead on writes");
        watch.disconnect();
        assert_eq!(watch.dead_at(false), None);
    }

    #[test]
    fn a_scale_that_never_reports_is_silent_then_dead_from_connect() {
        let mut watch = ScaleWatch::new();
        assert_eq!(watch.link(ms(0), false), ScaleLink::Absent);
        watch.connect(ms(1_000));
        assert_eq!(
            watch.link(ms(6_999), false),
            ScaleLink::Silent { since: ms(1_000) }
        );
        assert_eq!(
            watch.link(ms(7_000), false),
            ScaleLink::Dead { last_reading: None }
        );
    }

    #[test]
    fn a_frame_with_no_weight_keeps_the_link_alive_but_not_fresh() {
        let mut watch = ScaleWatch::new();
        watch.connect(ms(0));
        watch.reading(ms(0));
        watch.alive(ms(5_000));
        assert_eq!(
            watch.link(ms(9_000), false),
            ScaleLink::Stale {
                last_reading: ms(0)
            }
        );
        assert!(matches!(
            watch.link(ms(11_000), false),
            ScaleLink::Dead { .. }
        ));
    }

    #[test]
    fn stale_and_dead_fire_once_each_and_dead_survives_a_reconnect() {
        let mut watch = ScaleWatch::new();
        watch.connect(ms(0));
        watch.reading(ms(0));
        assert_eq!(
            watch.poll(ms(1_000), false),
            WatchEvents {
                stale: true,
                dead: false
            }
        );
        assert_eq!(watch.poll(ms(2_000), false), WatchEvents::default());
        assert_eq!(
            watch.poll(ms(6_000), false),
            WatchEvents {
                stale: false,
                dead: true
            }
        );
        assert_eq!(watch.poll(ms(7_000), false), WatchEvents::default());
        // The shell reconnects; the scale still says nothing.
        watch.connect(ms(8_000));
        assert_eq!(watch.poll(ms(20_000), false), WatchEvents::default());
        // A reading re-arms both.
        watch.reading(ms(21_000));
        assert!(watch.poll(ms(22_000), false).stale);
        assert!(watch.poll(ms(27_000), false).dead);
    }

    #[test]
    fn three_failed_writes_are_dead_until_a_reading() {
        let mut watch = ScaleWatch::new();
        watch.connect(ms(0));
        watch.reading(ms(0));
        assert!(!watch.write_result(false));
        assert!(!watch.write_result(true), "a success starts the count over");
        assert!(!watch.write_result(false));
        assert!(!watch.write_result(false));
        assert!(watch.write_result(false));
        assert!(matches!(watch.link(ms(100), false), ScaleLink::Dead { .. }));
        watch.reading(ms(200));
        assert!(watch.link(ms(300), false).is_fresh());
    }

    #[test]
    fn a_sleeping_scale_is_dormant_and_waking_restarts_the_clock() {
        let mut watch = ScaleWatch::new();
        watch.connect(ms(0));
        watch.reading(ms(0));
        assert_eq!(watch.link(ms(60_000), true), ScaleLink::Dormant);
        assert_eq!(watch.poll(ms(60_000), true), WatchEvents::default());
        watch.woken(ms(60_000));
        assert_eq!(
            watch.link(ms(65_999), false),
            ScaleLink::Silent { since: ms(60_000) }
        );
    }

    #[test]
    fn the_authority_table() {
        use Baseline::{Tared, Unknown};
        use WeightAuthority::{Blind, Lost, Pending, Refused, Trusted};
        let last = LastTrusted {
            weight_g: 20.0,
            pour_ml: 30.0,
            at: ms(0),
        };
        let fresh = ScaleLink::Fresh {
            last_reading: ms(0),
        };
        let silent = ScaleLink::Silent { since: ms(0) };
        let stale = ScaleLink::Stale {
            last_reading: ms(0),
        };
        let dead = ScaleLink::Dead { last_reading: None };
        let cases = [
            (Unknown, fresh, true, Pending),
            (Unknown, silent, true, Pending),
            (Unknown, ScaleLink::Dormant, true, Pending),
            (Unknown, stale, true, Refused(Blocked::ScaleSilent)),
            (Unknown, dead, true, Refused(Blocked::ScaleSilent)),
            (Unknown, ScaleLink::Absent, true, Refused(Blocked::NoScale)),
            (Tared, fresh, true, Trusted),
            (Tared, silent, false, Pending),
            (Tared, silent, true, Blind),
            (Tared, ScaleLink::Dormant, true, Blind),
            (Tared, stale, false, Blind),
            (Tared, dead, true, Blind),
            (Tared, ScaleLink::Absent, true, Blind),
            (Baseline::Trusted(last), fresh, true, Trusted),
            (Baseline::Trusted(last), silent, true, Lost(last)),
            (
                Baseline::Trusted(last),
                ScaleLink::Dormant,
                true,
                Lost(last),
            ),
            (Baseline::Trusted(last), stale, true, Lost(last)),
            (Baseline::Trusted(last), dead, true, Lost(last)),
            (Baseline::Trusted(last), ScaleLink::Absent, true, Lost(last)),
        ];
        for (baseline, link, flowing, authority) in cases {
            assert_eq!(
                weight_authority(baseline, link, flowing),
                authority,
                "{baseline:?} {link:?} flowing {flowing}"
            );
        }
        let refused = Baseline::Refused {
            why: Blocked::BeganUnseen,
            last: None,
        };
        let rezeroed = Baseline::Refused {
            why: Blocked::ScaleRezeroed,
            last: Some(last),
        };
        let disturbed_early = Baseline::Refused {
            why: Blocked::ScaleDisturbed,
            last: None,
        };
        // A gap or a scale leaving before the gate (#753 step 2).
        let lost_early = Baseline::Refused {
            why: Blocked::ScaleLost,
            last: None,
        };
        for link in [fresh, silent, stale, dead, ScaleLink::Absent] {
            assert_eq!(
                weight_authority(refused, link, true),
                Refused(Blocked::BeganUnseen)
            );
            assert_eq!(weight_authority(rezeroed, link, true), Lost(last));
            assert_eq!(weight_authority(disturbed_early, link, true), Blind);
            assert_eq!(weight_authority(lost_early, link, true), Blind);
        }
    }

    #[test]
    fn between_sessions_a_fresh_scale_would_arm_weight() {
        assert_eq!(
            prospective_authority(ScaleLink::Fresh {
                last_reading: ms(0)
            }),
            WeightAuthority::Trusted
        );
        assert_eq!(
            prospective_authority(ScaleLink::Silent { since: ms(0) }),
            WeightAuthority::Pending
        );
        assert_eq!(
            prospective_authority(ScaleLink::Absent),
            WeightAuthority::Refused(Blocked::NoScale)
        );
    }

    /// DECISIONS X13: a scale whose median interval is over 600 ms is too
    /// slow for a weight stop; about 2 Hz is enough, and a live scale's
    /// dropouts don't tip it.
    #[test]
    fn a_scale_slower_than_about_2_hz_is_too_slow() {
        let paced = |interval: u64, n: u64| {
            let mut watch = ScaleWatch::new();
            watch.connect(ms(0));
            for k in 0..n {
                watch.reading(ms(k * interval));
            }
            watch
        };
        // Judged on five intervals or more.
        assert!(!paced(1_000, 5).too_slow());
        let slow = paced(1_000, 6);
        assert!(slow.too_slow());
        assert_eq!(
            slow.link(ms(5_000), false),
            ScaleLink::TooSlow {
                last_reading: ms(5_000)
            }
        );
        assert_eq!(
            weight_authority(Baseline::Unknown, slow.link(ms(5_000), false), false),
            WeightAuthority::Refused(Blocked::ScaleTooSlow)
        );
        assert_eq!(
            weight_authority(Baseline::Tared, slow.link(ms(5_000), false), true),
            WeightAuthority::Refused(Blocked::ScaleTooSlow)
        );
        assert!(paced(700, 8).too_slow());
        assert!(!paced(500, 8).too_slow(), "2 Hz keeps its authority");
        // A live scale with a dropout or two isn't slow.
        let mut watch = ScaleWatch::new();
        watch.connect(ms(0));
        for t in [0, 100, 200, 1_400, 1_500, 1_600, 2_900, 3_000, 3_100] {
            watch.reading(ms(t));
        }
        assert!(!watch.too_slow());
        // Silent long enough, a slow scale's link is dead, not slow.
        assert!(matches!(
            slow.link(ms(5_000) + DEAD_AFTER, false),
            ScaleLink::Dead { .. }
        ));
        // A reconnect judges the pace afresh.
        let mut again = slow;
        again.connect(ms(9_000));
        assert!(!again.too_slow());
    }
}
