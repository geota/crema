//! What the diagnostics say of the cup scale's tares and of a reading that
//! stopped moving ([`Event::ScaleTrail`]).
//!
//! It only watches: nothing here is read by the tares, the stops or the
//! display. It judges the scale's raw readings, before the tare gate reports
//! them as zero, and waits longer than the gate does, so a tare a scale put
//! off (a Bookoo does while its load is unsteady) is still seen landing.
//!
//! Every tare sent ends once: landed, not seen landing, or replaced by a
//! newer one, which the newer one's line says.
//!
//! A frozen reading is told of only where a live scale would move: with water
//! flowing in a shot or a hot-water pour, or while a tare waits on a reading
//! that isn't zero. It gets one line, and one when it moves again.
//!
//! A tare that landed on exactly 0 gets one more line if the reading then
//! stays there and leaves in one jump: a Bookoo Ultra on V4 says 0 while it
//! puts a tare off. A cup lifted off looks the same, so the line says only
//! what the scale did.

use std::collections::VecDeque;
use std::time::Duration;

use de1_domain::scale_trust::STALE_AFTER;

use crate::{CremaCore, Event, TARE_SETTLE_G};

/// How long a tare may take before it counts as not seen landing: past the
/// gate's two waits, and the longest a Bookoo was seen to put one off (4.8 s).
const TARE_GIVE_UP: Duration = Duration::from_secs(10);
/// How long a reading must repeat exactly to count as frozen.
const FROZEN_AFTER: Duration = Duration::from_secs(2);
/// And how much water must have flowed meanwhile, ml: at a slow pour, a scale
/// of coarse steps shows the same number for a while.
const FROZEN_ML: f32 = 2.0;
/// Until the cup gained this much, g, a still reading can be a dry puck, or a
/// bloom that takes up the water again.
const COFFEE_ARRIVED_G: f32 = 5.0;
/// Under this, g, the cup may be off the scale.
const CUP_OFF_G: f32 = -1.0;

/// How long after a landing a jump off zero is told of.
const LEFT_ZERO_WITHIN: Duration = Duration::from_secs(10);
/// And how far from zero it must go at once, g: more than coffee does.
const LEFT_ZERO_G: f32 = 5.0;

/// How many of the last readings say how steady the scale was at a tare: as
/// many as the shot-start tare waits for.
const STEADY_READINGS: usize = 4;

/// Why a tare went out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TareReason {
    ShotStart,
    /// The shot-start tare, still waiting for a steady reading at first flow.
    FirstFlow,
    /// Something was put down in preheat, or the last tare didn't land.
    Preheat,
    HotWater,
    /// Asked for in the app, on a remote or with the scale's mapped button.
    ByHand,
    /// "Tare a dosing cup" on the dose scale.
    DosingCup,
    /// The scale's other tare command, after one that didn't land.
    Fallback,
}

impl TareReason {
    fn text(self) -> &'static str {
        match self {
            Self::ShotStart => "shot start",
            Self::FirstFlow => "shot start, at first flow",
            Self::Preheat => "again in preheat",
            Self::HotWater => "hot water",
            Self::ByHand => "by hand",
            Self::DosingCup => "a dosing cup",
            Self::Fallback => "fallback command",
        }
    }
}

/// A tare whose end isn't known yet.
#[derive(Debug, Clone, Copy)]
struct OpenTare {
    sent: Duration,
    /// When the first of the tares that replaced each other up to this one
    /// went out.
    waiting_since: Duration,
    /// The last raw reading, from before it or since.
    last_g: Option<f32>,
    /// A reading came since.
    heard: bool,
    /// The scale's connection went.
    link_lost: bool,
}

/// A moment of the pour, and the water dispensed by then.
#[derive(Debug, Clone, Copy)]
struct FlowMark {
    at: Duration,
    ml: f32,
}

/// The same raw reading, again and again.
#[derive(Debug, Clone, Copy)]
struct Still {
    g: f32,
    since: Duration,
    last_at: Duration,
    /// From when it is frozen, once told of.
    frozen: Option<Duration>,
}

/// A tare landed on exactly 0, and every reading since was exactly 0.
#[derive(Debug, Clone, Copy)]
struct ExactZero {
    landed: Duration,
    last_at: Duration,
}

/// What the cup did since water began to flow.
#[derive(Debug, Clone, Copy)]
struct Pour {
    /// The still reading's start, or the flow's if that is later;
    /// `Duration::MAX` until the next reading sets it.
    mark: FlowMark,
    lowest_g: f32,
    coffee_arrived: bool,
}

/// What the core knows as a reading comes in.
#[derive(Debug, Clone, Copy)]
struct Now {
    at: Duration,
    /// The water dispensed, ml, while water flows in a shot or a pour.
    flowed_ml: Option<f32>,
    /// A shot's last drops may still land.
    settling: bool,
}

/// See the module docs.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScaleTrail {
    tare: Option<OpenTare>,
    zero: Option<ExactZero>,
    still: Option<Still>,
    pour: Option<Pour>,
    /// The last raw readings, with no gap between them.
    recent: VecDeque<(Duration, f32)>,
}

impl ScaleTrail {
    pub(crate) fn sent(
        &mut self,
        why: TareReason,
        last_g: Option<f32>,
        scale: Option<String>,
        at: Duration,
    ) -> String {
        self.zero = None;
        let replaced = self.tare.replace(OpenTare {
            sent: at,
            waiting_since: self.tare.map_or(at, |t| t.waiting_since),
            last_g,
            heard: false,
            link_lost: false,
        });
        let state: Vec<String> = [Some(shown(last_g)), self.steadiness(at), scale]
            .into_iter()
            .flatten()
            .collect();
        let mut line = format!("Tare sent: {} ({})", why.text(), state.join(", "));
        if let Some(old) = replaced {
            let ms = at.saturating_sub(old.sent).as_millis();
            line += &format!(", replaces the one sent {ms} ms before, not seen landing");
        }
        line
    }

    /// How far the last readings before a tare at `at` lie apart. `None` with
    /// under two of them, or none lately.
    fn steadiness(&self, at: Duration) -> Option<String> {
        let (first, _) = *self.recent.front()?;
        let (last, _) = *self.recent.back()?;
        let count = self.recent.len();
        if count < 2 || at.saturating_sub(last) > STALE_AFTER {
            return None;
        }
        let of = |pick: fn(f32, f32) -> f32| self.recent.iter().map(|r| r.1).reduce(pick);
        let spread = of(f32::max)? - of(f32::min)?;
        let secs = last.saturating_sub(first).as_secs_f32();
        Some(format!(
            "moved {} over the last {count} readings, {secs:.1} s",
            grams(spread)
        ))
    }

    /// A tare went out and its end isn't known.
    pub(crate) fn tare_open(&self) -> bool {
        self.tare.is_some()
    }

    /// The last readings, when they are as many as a steady load needs and
    /// within `band` of each other: when the last came, and what it said.
    pub(crate) fn stood(&self, band: f32) -> Option<(Duration, f32)> {
        let of = |pick: fn(f32, f32) -> f32| self.recent.iter().map(|r| r.1).reduce(pick);
        (self.recent.len() == STEADY_READINGS && of(f32::max)? - of(f32::min)? <= band)
            .then(|| self.recent.back().copied())
            .flatten()
    }

    /// A raw reading of a scale no water flows on.
    pub(crate) fn reading_at_rest(&mut self, g: f32, at: Duration, lines: &mut Vec<String>) {
        let now = Now {
            at,
            flowed_ml: None,
            settling: false,
        };
        self.reading(g, now, lines);
    }

    fn note_recent(&mut self, g: f32, at: Duration) {
        let last = self.recent.back().map(|r| r.0);
        if last.is_some_and(|last| at.saturating_sub(last) > STALE_AFTER) {
            self.recent.clear();
        }
        if self.recent.len() == STEADY_READINGS {
            self.recent.pop_front();
        }
        self.recent.push_back((at, g));
    }

    fn landed(&mut self, g: f32, at: Duration) -> Option<String> {
        let tare = self.tare.take_if(|t| t.heard)?;
        self.zero = (g == 0.0).then_some(ExactZero {
            landed: at,
            last_at: at,
        });
        let ms = at.saturating_sub(tare.sent).as_millis();
        Some(format!("Tare landed after {ms} ms ({})", shown(Some(g))))
    }

    /// The open tare won't be seen landing any more.
    fn not_landed(&mut self, why: &str) -> Option<String> {
        let last_g = self.tare.take()?.last_g;
        Some(format!("Tare not seen landing {why} ({})", shown(last_g)))
    }

    /// The open tare's wait is over at `at`, with no landing.
    pub(crate) fn give_up(&mut self, at: Duration) -> Option<String> {
        let tare = self.tare?;
        if tare.link_lost {
            self.not_landed("before the scale's connection was lost")
        } else if at.saturating_sub(tare.sent) >= TARE_GIVE_UP {
            self.not_landed(&format!("within {} s", TARE_GIVE_UP.as_secs()))
        } else {
            None
        }
    }

    pub(crate) fn link_lost(&mut self) {
        if let Some(tare) = self.tare.as_mut() {
            tare.link_lost = true;
        }
        self.zero = None;
        self.still = None;
        self.recent.clear();
        self.count_anew();
    }

    /// The pour's wait for the reading to move starts at the next reading.
    fn count_anew(&mut self) {
        if let Some(pour) = self.pour.as_mut() {
            pour.mark.at = Duration::MAX;
        }
    }

    /// A raw reading, before the core acts on it.
    fn reading(&mut self, g: f32, now: Now, lines: &mut Vec<String>) {
        self.note_recent(g, now.at);
        let left_zero = self.left_zero(g, now.at);
        // A frozen reading's own line says it already.
        lines.extend(self.moved(g, now.at).or(left_zero));
        self.follow_pour(g, now);
        // A tare from before the connection went can't land on the next.
        if self.tare.is_some_and(|t| t.link_lost) {
            lines.extend(self.give_up(now.at));
        }
        if let Some(tare) = self.tare.as_mut() {
            tare.heard = true;
            tare.last_g = Some(g);
        }
        if g.abs() <= TARE_SETTLE_G {
            lines.extend(self.landed(g, now.at));
        }
        lines.extend(self.give_up(now.at));
        lines.extend(self.froze(now));
    }

    /// The line of a reading that leaves the exact zero of a landing at once.
    fn left_zero(&mut self, g: f32, at: Duration) -> Option<String> {
        let zero = self.zero.as_mut()?;
        let gap = at.saturating_sub(zero.last_at) > STALE_AFTER;
        if g == 0.0 && !gap {
            zero.last_at = at;
            return None;
        }
        let after = at.saturating_sub(self.zero.take()?.landed);
        (!gap && after <= LEFT_ZERO_WITHIN && g.abs() >= LEFT_ZERO_G).then(|| {
            format!(
                "Scale left exactly 0.0 g {:.1} s after the tare landed: now {}",
                after.as_secs_f32(),
                grams(g)
            )
        })
    }

    /// Follow the still reading; the line of a frozen one that moved.
    fn moved(&mut self, g: f32, at: Duration) -> Option<String> {
        let fresh = Still {
            g,
            since: at,
            last_at: at,
            frozen: None,
        };
        let still = self.still.get_or_insert(fresh);
        let gap = at.saturating_sub(still.last_at) > STALE_AFTER;
        still.last_at = at;
        // Exactly the same number, which is the point.
        #[allow(clippy::float_cmp)]
        let same = still.g == g;
        // Nothing is known of the scale across a gap.
        if same && (still.frozen.is_some() || !gap) {
            return None;
        }
        let old = std::mem::replace(still, fresh);
        self.count_anew();
        let secs = at.saturating_sub(old.frozen?).as_secs_f32();
        Some(format!(
            "Scale reading moved after {secs:.1} s at {}: now {}",
            grams(old.g),
            grams(g)
        ))
    }

    fn follow_pour(&mut self, g: f32, now: Now) {
        let Some(ml) = now.flowed_ml else {
            self.pour = None;
            return;
        };
        let mark = FlowMark { at: now.at, ml };
        let pour = self.pour.get_or_insert(Pour {
            mark,
            lowest_g: g,
            coffee_arrived: false,
        });
        // The reading just moved, or another pour's count began.
        if pour.mark.at > now.at || ml < pour.mark.ml {
            pour.mark = mark;
        }
        pour.lowest_g = pour.lowest_g.min(g);
        pour.coffee_arrived |= g - pour.lowest_g >= COFFEE_ARRIVED_G;
    }

    /// The line of a reading that counts as frozen from now on.
    fn froze(&mut self, now: Now) -> Option<String> {
        let still = self.still.as_mut()?;
        if still.frozen.is_some() {
            // Past the shot or the tare it was seen in, a still scale is only
            // a scale at rest.
            if now.flowed_ml.is_none() && !now.settling && self.tare.is_none() {
                still.frozen = None;
            }
            return None;
        }
        let long = |from: Duration| now.at.saturating_sub(from) >= FROZEN_AFTER;
        let at = grams(still.g);
        // A tare not landed yet, so the reading isn't zero.
        if let Some(tare) = self.tare {
            let from = still.since.max(tare.waiting_since);
            if long(from) {
                still.frozen = Some(from);
                return Some(format!("Scale reading frozen at {at} while a tare waits"));
            }
        }
        let pour = self.pour?;
        if !long(pour.mark.at) || now.flowed_ml? - pour.mark.ml < FROZEN_ML {
            return None;
        }
        still.frozen = Some(pour.mark.at);
        Some(if still.g < CUP_OFF_G {
            format!(
                "Scale reading not moving from {at} with water flowing: the cup may be off the scale"
            )
        } else if pour.coffee_arrived {
            format!("Scale reading frozen at {at} with water flowing")
        } else {
            format!("Scale reading not moving from {at} yet: nothing may have reached the cup")
        })
    }
}

/// `g` with one decimal, or the two some scales have.
pub(crate) fn grams(g: f32) -> String {
    let hundredths = (g * 100.0).round() + 0.0;
    if hundredths % 10.0 == 0.0 {
        format!("{:.1} g", hundredths / 100.0)
    } else {
        format!("{:.2} g", hundredths / 100.0)
    }
}

fn shown(g: Option<f32>) -> String {
    g.map_or_else(
        || "no scale reading".to_owned(),
        |g| format!("scale {}", grams(g)),
    )
}

fn push(lines: impl IntoIterator<Item = String>, events: &mut Vec<Event>) {
    events.extend(lines.into_iter().map(|line| Event::ScaleTrail { line }));
}

impl CremaCore {
    /// A tare went out to the cup scale. A mirror's go nowhere.
    pub(crate) fn trail_tare_sent(&mut self, why: TareReason, events: &mut Vec<Event>) {
        if !self.read_only {
            let scale = self.scale.codec.as_ref().map(de1_scale::Scale::log_label);
            let last_g = self.scale.last_reading_g;
            let line = self.scale_trail.sent(why, last_g, scale, self.clock);
            push([line], events);
        }
    }

    /// The cup scale read `raw_g`; call it before the core acts on it.
    pub(crate) fn trail_reading(&mut self, raw_g: f32, events: &mut Vec<Event>) {
        if self.read_only {
            return;
        }
        // Preheat isn't flow, whatever the pump does.
        let shot_flows = self.shot_started.is_some()
            && (self.flow_started.is_some() || self.sample_flow_at.is_some());
        let now = Now {
            at: self.clock,
            flowed_ml: (shot_flows || self.hot_water_pouring())
                .then(|| self.volume_integrator.dispensed_ml()),
            settling: self.post_shot_settle.is_some(),
        };
        let mut lines = Vec::new();
        self.scale_trail.reading(raw_g, now, &mut lines);
        push(lines, events);
    }

    /// The core itself saw a tare land on the reading `raw_g`: it allows for
    /// what the pour added meanwhile.
    pub(crate) fn trail_tare_landed(&mut self, raw_g: f32, events: &mut Vec<Event>) {
        push(self.scale_trail.landed(raw_g, self.clock), events);
    }

    /// The `session` ("shot") ended, and the wait for its tare with it.
    pub(crate) fn trail_session_ended(&mut self, session: &str, events: &mut Vec<Event>) {
        let why = format!("before the {session} ended");
        push(self.scale_trail.not_landed(&why), events);
    }

    /// The clock moved on, with or without readings.
    pub(crate) fn trail_tick(&mut self, events: &mut Vec<Event>) {
        push(self.scale_trail.give_up(self.clock), events);
    }

    /// The scale's connection went: the tare's end is told on the next tick.
    pub(crate) fn trail_link_lost(&mut self) {
        self.scale_trail.link_lost();
    }
}

#[cfg(test)]
#[path = "scale_trail_tests.rs"]
mod tests;
