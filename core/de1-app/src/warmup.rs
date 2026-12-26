//! Time to ready (#671): the warm-up session, the display hold and the
//! learning, around `de1_domain::warmup`'s pure maths.
//!
//! **Session.** Starts on entering Idle + Heating (or FinalHeating, which
//! Decenza also shows as Heating, `machinestate.cpp:515`) after a wake or the
//! link's first state: a wake from the group head is the same session. It
//! ends on leaving Heating: to Ready (or Stabilising, Decenza's other ready
//! substate) it's learned from; to sleep, a disconnect or any mode (steam,
//! hot water, flush, espresso) it's discarded. Ready is the firmware's word,
//! never this module's maths. Inactive during a firmware flash, and a
//! read-only core never feeds it.
//!
//! **Estimate.** The usual curve to the ready point times this machine's pace
//! (`de1_domain::warmup`). Until the head has risen [`MOVED_C`] the pace is
//! the learned one, so neither the still start nor the sensor's noise moves
//! it; from there it's refined by how long the curve so far really took.
//!
//! **Countdown.** A straight line from the seconds last sent, at a rate of 1.
//! An estimate that differs is worked in by a rate up to [`MAX_SLEW`] off,
//! never by a jump, and the rate is sent with the seconds, so a screen that
//! counts by itself shows what the core holds. It starts over (and may rise)
//! only on a new target or after a real stall: the head not rising
//! [`STALL_RISE_C`] in [`STALL_WINDOW_MS`]. While it's stalled there is no
//! estimate. A telemetry gap over [`GAP_MS`] leaves the countdown running and
//! restarts the stall's window.
//!
//! **After Ready.** "Warmed up in 0:33" shows for [`READY_SHOWN_MS`]. When the
//! group is still short of its target at Ready, "Group still warming" shows
//! instead (#1486), until it's warm, the machine does anything else (heating
//! again included) or [`WARMING_SHOWN_MS`] pass; once per warm-up.
//!
//! **Events.** [`Event::TimeToReady`] goes out when the coarse words, the
//! status or the source change, or when the rate should change noticeably
//! and the last one is [`REPLAN_MS`] old: about one every ten seconds, never
//! per sample. While the group is still warming, one per whole degree.

use std::collections::VecDeque;

use de1_domain::warmup::{
    self, ALMOST_READY_S, HeatSample, MAX_ETA_S, MIN_CURVE_S, MOVED_C, TimeToReadyView, TtrSource,
    TtrStatus, WarmupModel, WarmupRow,
};
use de1_protocol::{MachineState, StateInfo, SubState};

use crate::event::Event;

/// The countdown runs at most this much faster or slower than real time.
pub const MAX_SLEW: f64 = 0.5;
/// A difference from the estimate is worked in over this many seconds.
const GLIDE_S: f64 = 15.0;
/// A new rate alone is sent at most this often…
pub const REPLAN_MS: u64 = 10_000;
/// …and only when it's this far from the current one.
const REPLAN_RATE: f64 = 0.2;
/// The head is stalled when over this long…
pub const STALL_WINDOW_MS: u64 = 20_000;
/// …it rises less than this (°C, the mean of the last [`STALL_EDGE_MS`]
/// against the first). A DE1 at half speed still does 3 °C.
pub const STALL_RISE_C: f32 = 0.3;
/// It heats again once it rises this much.
const RESUME_RISE_C: f32 = 0.6;
/// The ends of the stall's window that are averaged.
const STALL_EDGE_MS: u64 = 5_000;
/// No stall this early: the head stands still at first.
const STALL_FROM_MS: u64 = 30_000;
/// A telemetry gap over this restarts the stall's window.
pub const GAP_MS: u64 = 5_000;
/// Ready ("Warmed up in 0:33") shows this long, then Inactive.
pub const READY_SHOWN_MS: u64 = 60_000;

/// "Group still warming" shows at most this long after Ready.
pub const WARMING_SHOWN_MS: u64 = 300_000;
/// Its temperature is sent again once it's this far from the last (°C), so a
/// reading on the edge of a degree doesn't flicker.
const WARMING_STEP_C: f32 = 1.0;

/// Idle (or the scheduler's idle) — Decenza `machinestate.cpp:513-514`.
fn idle(state: MachineState) -> bool {
    matches!(state, MachineState::Idle | MachineState::SchedIdle)
}

/// The firmware heating at rest.
fn heating(info: StateInfo) -> bool {
    idle(info.state) && matches!(info.substate, SubState::Heating | SubState::FinalHeating)
}

/// The firmware ready at rest.
fn ready(info: StateInfo) -> bool {
    idle(info.state) && matches!(info.substate, SubState::Ready | SubState::Stabilising)
}

/// Seconds from `from_ms` to `to_ms`.
fn secs_between(from_ms: u64, to_ms: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // a warm-up's ms
    let ms = to_ms.saturating_sub(from_ms) as f64;
    ms / 1000.0
}

/// The countdown as last sent.
#[derive(Debug, Clone, Copy)]
struct Countdown {
    /// When.
    at_ms: u64,
    /// The seconds to go then.
    secs: u32,
    /// Its seconds per real second.
    rate: f64,
}

impl Countdown {
    /// The seconds to go now, never under 0.
    fn left_s(&self, now_ms: u64) -> f64 {
        (f64::from(self.secs) - secs_between(self.at_ms, now_ms) * self.rate).max(0.0)
    }
}

/// One warm-up in progress.
#[derive(Debug, Clone, Default)]
struct Heat {
    /// Minutes since the machine last slept, at the start.
    slept_min: Option<u32>,
    /// The session's first sample: when, and the head temperature.
    first: Option<HeatSample>,
    /// Where the head stands still (the first sample, or the last one of a
    /// stall): its rise is measured from here.
    still: Option<HeatSample>,
    /// The head had risen [`MOVED_C`]: the pace is measured from here.
    moved: Option<HeatSample>,
    /// The last [`STALL_WINDOW_MS`] of samples.
    window: VecDeque<HeatSample>,
    /// The head stopped rising.
    stalled: bool,
    /// The head has been at the ready point.
    reached: bool,
    /// The countdown as last sent; `None` without one.
    countdown: Option<Countdown>,
    /// The target changed or the heating stalled: not a warm-up to learn from.
    odd: bool,
}

impl Heat {
    /// Take a sample in.
    fn on_sample(&mut self, sample: HeatSample) {
        let now_ms = sample.at_ms;
        self.first.get_or_insert(sample);
        let still = *self.still.get_or_insert(sample);
        if self
            .window
            .back()
            .is_some_and(|last| now_ms.saturating_sub(last.at_ms) > GAP_MS)
        {
            self.window.clear();
        }
        self.window.push_back(sample);
        while self
            .window
            .front()
            .is_some_and(|s| now_ms.saturating_sub(s.at_ms) > STALL_WINDOW_MS)
        {
            self.window.pop_front();
        }
        if let Some(rise) = self.window_rise(now_ms) {
            if self.stalled && rise >= RESUME_RISE_C {
                // It heats again: the pace is measured afresh.
                self.stalled = false;
                self.still = Some(sample);
            } else if !self.stalled && !self.reached && rise < STALL_RISE_C {
                self.stalled = true;
                self.odd = true;
                self.moved = None;
                self.countdown = None;
            }
        }
        if !self.stalled && self.moved.is_none() && sample.head_c - still.head_c >= MOVED_C {
            self.moved = Some(sample);
        }
    }

    /// How far the head rose over the window; `None` until it's full, and in
    /// the first [`STALL_FROM_MS`].
    fn window_rise(&self, now_ms: u64) -> Option<f32> {
        let from = self.window.front()?.at_ms;
        let session = now_ms.saturating_sub(self.first?.at_ms);
        // Samples come a few times a second: nearly full is full.
        if now_ms.saturating_sub(from) + 1_000 < STALL_WINDOW_MS || session < STALL_FROM_MS {
            return None;
        }
        let mean = |keep: &dyn Fn(u64) -> bool| {
            let (sum, n) = self
                .window
                .iter()
                .filter(|s| keep(s.at_ms))
                .fold((0.0, 0.0), |(sum, n), s| (sum + s.head_c, n + 1.0));
            sum / n
        };
        let start = mean(&|at| at <= from + STALL_EDGE_MS);
        let end = mean(&|at| at + STALL_EDGE_MS >= now_ms);
        Some(end - start)
    }

    /// Seconds to the ready point, and whether this warm-up's own pace is in.
    fn eta_s(&self, learned: f64, head_c: f32, ready_c: f32, now_ms: u64) -> (f64, bool) {
        if let Some(moved) = self.moved {
            let to_go = warmup::curve_s(head_c, ready_c);
            let covered = warmup::curve_s(moved.head_c, ready_c) - to_go;
            let took = secs_between(moved.at_ms, now_ms);
            (to_go * warmup::live_pace(learned, took, covered), true)
        } else {
            let waited = self.still.map_or(0.0, |s| secs_between(s.at_ms, now_ms));
            (
                warmup::standing_eta_s(learned, head_c, ready_c, waited),
                false,
            )
        }
    }
}

/// Ready, as shown after a warm-up.
#[derive(Debug, Clone, Copy)]
struct ReadyShown {
    /// Since when.
    at_ms: u64,
    /// How long the warm-up took, seconds.
    secs: u32,
    /// The group was short of its target at Ready: the temperature shown.
    /// `None`: "Warmed up in" shows.
    warming_c: Option<f32>,
}

/// The warm-up tracker [`CremaCore`](crate::CremaCore) feeds.
#[derive(Debug, Clone, Default)]
pub struct WarmupTracker {
    /// The learned warm-ups (persisted by the shell).
    model: WarmupModel,
    /// The connected DE1's serial; until it's read, nothing is learned or
    /// used from the model.
    serial: Option<u32>,
    /// The group target from `ShotSettingsRead`.
    target_c: Option<f32>,
    /// The connected machine is a Bengle; a model not read yet is a DE1.
    bengle: bool,
    /// The latest group-head temperature.
    head_c: Option<f32>,
    /// When the machine last went to sleep.
    asleep_at_ms: Option<u64>,
    /// A wake (or the link's first state) since the last session or mode: the
    /// next Heating starts a session.
    armed: bool,
    /// The warm-up in progress.
    heat: Option<Heat>,
    /// Ready, while it shows.
    ready: Option<ReadyShown>,
    /// The view last emitted.
    shown: TimeToReadyView,
}

impl WarmupTracker {
    /// The learned model's blob.
    pub fn model_json(&self) -> String {
        self.model.to_json()
    }

    /// Seed the learned model (an unparsable blob loads empty).
    pub fn load_model_json(&mut self, json: Option<&str>) {
        self.model = WarmupModel::load_json(json);
    }

    /// The view last emitted.
    pub fn view(&self) -> &TimeToReadyView {
        &self.shown
    }

    /// The DE1 reported its serial.
    pub fn on_serial(&mut self, serial: u32) {
        self.serial = Some(serial);
    }

    /// The group target was read (`ShotSettingsRead.group_temp`).
    pub fn on_target(&mut self, target_c: f32, now_ms: u64, events: &mut Vec<Event>) {
        let changed = self
            .target_c
            .is_some_and(|old| (old - target_c).abs() > f32::EPSILON);
        self.target_c = Some(target_c);
        if changed {
            self.ready_point_moved();
            if let Some(heat) = self.heat.as_mut() {
                heat.odd = true;
            }
            self.end_ready(now_ms);
        }
        self.emit(now_ms, events);
    }

    /// The DE1 reported its model.
    pub fn on_model(&mut self, model: u32, now_ms: u64, events: &mut Vec<Event>) {
        let bengle = de1_protocol::is_bengle_model(model);
        if bengle != self.bengle {
            self.bengle = bengle;
            self.ready_point_moved();
            self.emit(now_ms, events);
        }
    }

    /// The countdown starts over at the next estimate.
    fn ready_point_moved(&mut self) {
        if let Some(heat) = self.heat.as_mut() {
            heat.countdown = None;
            heat.reached = false;
        }
    }

    /// The machine's state or substate changed (`prev` is `None` on the
    /// link's first state). `flashing`: a firmware flash is running.
    pub fn on_state(
        &mut self,
        prev: Option<StateInfo>,
        info: StateInfo,
        flashing: bool,
        now_ms: u64,
        events: &mut Vec<Event>,
    ) {
        if flashing {
            self.heat = None;
            self.ready = None;
            self.armed = false;
            self.emit(now_ms, events);
            return;
        }
        let asleep = matches!(info.state, MachineState::Sleep | MachineState::GoingToSleep);
        if asleep {
            let was_asleep = prev.is_some_and(|p| {
                matches!(p.state, MachineState::Sleep | MachineState::GoingToSleep)
            });
            if !was_asleep {
                self.asleep_at_ms = Some(now_ms);
            }
            self.armed = true;
            self.heat = None;
            self.ready = None;
        } else if prev.is_none() {
            self.armed = true;
        }
        if heating(info) {
            // Heating again isn't Ready any more.
            if self.ready.is_some_and(|r| r.warming_c.is_some()) {
                self.ready = None;
            }
            if self.heat.is_none() && self.armed {
                self.armed = false;
                self.ready = None;
                self.heat = Some(Heat {
                    slept_min: self.asleep_at_ms.map(|at| {
                        u32::try_from(now_ms.saturating_sub(at) / 60_000).unwrap_or(u32::MAX)
                    }),
                    ..Heat::default()
                });
            }
        } else if let Some(heat) = self.heat.take()
            && ready(info)
        {
            self.complete(&heat, now_ms, events);
        }
        if !asleep && !idle(info.state) {
            // A mode (or any other state) ends the wake's warm-up and Ready.
            self.armed = false;
            self.ready = None;
        }
        self.emit(now_ms, events);
    }

    /// A telemetry sample arrived.
    pub fn on_sample(&mut self, head_c: f32, now_ms: u64, events: &mut Vec<Event>) {
        if !head_c.is_finite() {
            return;
        }
        self.head_c = Some(head_c);
        if let Some(heat) = self.heat.as_mut() {
            heat.on_sample(HeatSample {
                at_ms: now_ms,
                head_c,
            });
        }
        if let Some(shown) = self.ready.as_mut().and_then(|r| r.warming_c.as_mut())
            && (head_c - *shown).abs() >= WARMING_STEP_C
        {
            *shown = head_c;
        }
        self.end_ready(now_ms);
        self.emit(now_ms, events);
    }

    /// Ready stops showing once its time is over, or the group it says is
    /// still warming is warm.
    fn end_ready(&mut self, now_ms: u64) {
        let over = self.ready.is_some_and(|r| {
            let shown_ms = now_ms.saturating_sub(r.at_ms);
            match r.warming_c {
                None => shown_ms >= READY_SHOWN_MS,
                Some(_) => shown_ms >= WARMING_SHOWN_MS || self.warming_c().is_none(),
            }
        });
        if over {
            self.ready = None;
        }
    }

    /// The group's temperature while it's short of its target; `None` when
    /// it's warm, or either isn't known.
    fn warming_c(&self) -> Option<f32> {
        let target_c = self.target_c?;
        self.head_c
            .filter(|&head_c| warmup::still_warming(head_c, target_c))
    }

    /// The DE1 link dropped: the warm-up is discarded; the model and the
    /// last sleep stay.
    pub fn link_lost(&mut self, now_ms: u64, events: &mut Vec<Event>) {
        self.heat = None;
        self.ready = None;
        self.armed = false;
        self.serial = None;
        self.target_c = None;
        self.bengle = false;
        self.head_c = None;
        self.emit(now_ms, events);
    }

    /// The warm-up reached Ready: show how long it took, and learn from it
    /// unless it says nothing about this machine's pace (a target changed
    /// under way, a stall, a head warm from the start).
    fn complete(&mut self, heat: &Heat, now_ms: u64, events: &mut Vec<Event>) {
        let Some(first) = heat.first else {
            return;
        };
        let elapsed_ms = now_ms.saturating_sub(first.at_ms);
        let secs = u32::try_from(elapsed_ms.div_ceil(1000)).unwrap_or(u32::MAX);
        self.ready = Some(ReadyShown {
            at_ms: now_ms,
            secs,
            warming_c: self.warming_c(),
        });
        if let (Some(serial), Some(target_c)) = (self.serial, self.target_c)
            && !heat.odd
            && warmup::curve_s(first.head_c, warmup::ready_c(target_c, self.bengle)) >= MIN_CURVE_S
        {
            #[allow(clippy::cast_precision_loss)] // a warm-up's ms fit an f32
            let secs_to_ready = elapsed_ms as f32 / 1000.0;
            self.model.learn(
                serial,
                WarmupRow {
                    start_head_c: first.head_c,
                    target_c,
                    secs_to_ready,
                    slept_min: heat.slept_min,
                    at_ms: now_ms,
                },
            );
            events.push(Event::WarmupModelChanged);
        }
    }

    /// Recompute the view and push it when a surface would show something
    /// else.
    fn emit(&mut self, now_ms: u64, events: &mut Vec<Event>) {
        let (mut view, want) = self.compute(now_ms);
        let sent = self.heat.as_ref().and_then(|h| h.countdown);
        let new_rate = matches!((want, sent), (Some(want), Some(sent))
            if view.status == TtrStatus::Estimating
                && now_ms.saturating_sub(sent.at_ms) >= REPLAN_MS
                && (want - sent.rate).abs() >= REPLAN_RATE);
        let started = want.is_some() && sent.is_none();
        if started || new_rate || display_key(&view) != display_key(&self.shown) {
            if let (Some(heat), Some(secs), Some(rate)) = (self.heat.as_mut(), view.secs, want) {
                // The line goes on from the whole seconds a screen shows.
                heat.countdown = Some(Countdown {
                    at_ms: now_ms,
                    secs,
                    rate,
                });
                #[allow(clippy::cast_possible_truncation)] // 0.5..=1.5
                let sent_rate = rate as f32;
                view.countdown_rate = Some(sent_rate);
            }
            events.push(Event::TimeToReady { view: view.clone() });
        }
        self.shown = view;
    }

    /// The view now, and the rate its countdown should run at from here
    /// (`None` without one).
    fn compute(&mut self, now_ms: u64) -> (TimeToReadyView, Option<f64>) {
        let ready_c = self.target_c.map(|t| warmup::ready_c(t, self.bengle));
        let base = TimeToReadyView {
            head_c: self.head_c,
            target_c: self.target_c,
            ready_c,
            ..TimeToReadyView::default()
        };
        if let Some(ready) = self.ready {
            let view = TimeToReadyView {
                status: TtrStatus::Ready,
                warmed_up_in_s: Some(ready.secs),
                still_warming: ready.warming_c.map(|_| true),
                head_c: ready.warming_c.or(base.head_c),
                ..base
            };
            return (view, None);
        }
        let Some(heat) = self.heat.as_mut() else {
            return (base, None);
        };
        let (Some(head_c), Some(ready_c), Some(first)) = (self.head_c, ready_c, heat.first) else {
            // No target yet (syncing) is no estimate.
            let status = if self.target_c.is_none() {
                TtrStatus::NoEstimate
            } else {
                TtrStatus::Learning
            };
            return (TimeToReadyView { status, ..base }, None);
        };
        let rise = ready_c - first.head_c;
        let base = TimeToReadyView {
            progress: (rise > 0.0).then(|| ((head_c - first.head_c) / rise).clamp(0.0, 1.0)),
            ..base
        };
        let learned = self
            .serial
            .and_then(|serial| warmup::learned_pace(self.model.rows(serial), self.bengle))
            // A usual pace changes nothing: the estimate doesn't rest on it.
            .filter(|&(pace, _)| (pace - 1.0).abs() > f64::EPSILON);
        let prior_rows = learned.map_or(0, |(_, n)| u32::try_from(n).unwrap_or(u32::MAX));
        heat.reached |= head_c >= ready_c;
        if heat.reached {
            // Only the firmware knows how much longer it takes.
            heat.countdown = None;
            let view = TimeToReadyView {
                status: TtrStatus::AlmostReady,
                ..base
            };
            return (view, None);
        }
        let (eta, moved) = heat.eta_s(learned.map_or(1.0, |(p, _)| p), head_c, ready_c, now_ms);
        if heat.stalled || eta > MAX_ETA_S {
            heat.countdown = None;
            let view = TimeToReadyView {
                status: TtrStatus::NoEstimate,
                ..base
            };
            return (view, None);
        }
        let (left, rate) = match heat.countdown {
            None => (eta, 1.0),
            Some(line) => {
                let left = line.left_s(now_ms);
                let rate = 1.0 - (eta - left) / GLIDE_S;
                (left, rate.clamp(1.0 - MAX_SLEW, 1.0 + MAX_SLEW))
            }
        };
        // A hair of slack, so 45 s less 1 at an inexact rate isn't 45 again.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=1200
        let secs = (left - 1e-3).ceil().max(0.0) as u32;
        #[allow(clippy::cast_possible_truncation)] // 0.5..=1.5
        let running = heat.countdown.map(|line| line.rate as f32);
        let view = TimeToReadyView {
            status: if secs < ALMOST_READY_S {
                TtrStatus::AlmostReady
            } else {
                TtrStatus::Estimating
            },
            // Time's up and still heating: how much longer isn't known.
            secs: (secs > 0).then_some(secs),
            countdown_rate: running,
            ready_at_ms: (secs > 0).then(|| now_ms + u64::from(secs) * 1000),
            source: match (learned.is_some(), moved) {
                (true, false) => Some(TtrSource::Learned),
                (true, true) => Some(TtrSource::Blend),
                (false, true) => Some(TtrSource::Live),
                (false, false) => None,
            },
            prior_rows,
            ..base
        };
        (view, Some(rate))
    }
}

/// What a surface that doesn't count shows of `view`: a change here is a new
/// event.
fn display_key(view: &TimeToReadyView) -> impl PartialEq + use<> {
    (
        view.status,
        view.secs.is_some(),
        warmup::time_to_ready_copy(view).foot,
        view.source,
        view.ready_c,
        // The temperatures show beside "Group still warming".
        view.still_warming.map(|_| (view.head_c, view.target_c)),
    )
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    const SERIAL: u32 = 4_242;

    fn info(state: MachineState, substate: SubState) -> StateInfo {
        StateInfo { state, substate }
    }

    fn asleep() -> StateInfo {
        info(MachineState::Sleep, SubState::Ready)
    }

    fn heat_state() -> StateInfo {
        info(MachineState::Idle, SubState::Heating)
    }

    fn ready_state() -> StateInfo {
        info(MachineState::Idle, SubState::Ready)
    }

    /// A tracker on a known machine at `target_c` that learned `rows` (start,
    /// target, seconds), asleep, then woken into Heating at `t = 0`.
    fn woken_at(target_c: f32, rows: &[(f32, f32, f32)]) -> (WarmupTracker, Vec<Event>) {
        let mut t = WarmupTracker::default();
        let mut ev = Vec::new();
        t.on_serial(SERIAL);
        for &(start_head_c, target_c, secs_to_ready) in rows {
            t.model.learn(
                SERIAL,
                WarmupRow {
                    start_head_c,
                    target_c,
                    secs_to_ready,
                    slept_min: None,
                    at_ms: 0,
                },
            );
        }
        t.on_state(None, asleep(), false, 0, &mut ev);
        t.on_target(target_c, 0, &mut ev);
        t.on_state(Some(asleep()), heat_state(), false, 0, &mut ev);
        (t, ev)
    }

    fn woken() -> (WarmupTracker, Vec<Event>) {
        woken_at(88.0, &[])
    }

    /// Feed samples every 500 ms from `from_ms` to `to_ms`.
    fn feed(
        t: &mut WarmupTracker,
        ev: &mut Vec<Event>,
        from_ms: u64,
        to_ms: u64,
        head: impl Fn(u64) -> f32,
    ) {
        for at in (from_ms..=to_ms).step_by(500) {
            t.on_sample(head(at), at, ev);
        }
    }

    fn views(ev: &[Event]) -> Vec<TimeToReadyView> {
        ev.iter()
            .filter_map(|e| match e {
                Event::TimeToReady { view } => Some(view.clone()),
                _ => None,
            })
            .collect()
    }

    /// A group head that stands still, eases in and heats at two rates; not
    /// the module's own curve, and with the sensor's noise and 0.1 °C steps.
    struct Heater {
        head_c: f64,
        at_ms: u64,
        /// 1 for the usual speed, 1.5 for a machine that takes half as long
        /// again.
        slow: f64,
    }

    impl Heater {
        const STEP_MS: u64 = 250;

        fn new(head_c: f64, slow: f64) -> Self {
            Self {
                head_c,
                at_ms: 0,
                slow,
            }
        }

        /// The next sample: when, and the reading.
        fn next(&mut self) -> (u64, f32) {
            let noise = [0.1, -0.2, 0.0, 0.2, -0.1, 0.1, -0.1][(self.at_ms / 250 % 7) as usize];
            #[allow(clippy::cast_possible_truncation)]
            let read = (((self.head_c + noise) * 10.0).round() / 10.0) as f32;
            let sample = (self.at_ms, read);
            // Still for half the delay, at full speed after one and a half.
            let ease = (self.at_ms as f64 / 1000.0 / (10.0 * self.slow) - 0.5).clamp(0.0, 1.0);
            let rate = if self.head_c < 62.0 { 0.75 } else { 0.31 };
            self.head_c += rate / self.slow * ease * Self::STEP_MS as f64 / 1000.0;
            self.at_ms += Self::STEP_MS;
            sample
        }
    }

    /// What a screen shows through a warm-up, looked at every 100 ms.
    struct Run {
        /// When it was ready.
        ready_ms: u64,
        /// The seconds shown (`None`: words), by time.
        shown: Vec<(u64, Option<u32>)>,
        events: usize,
    }

    impl Run {
        /// The most any shown value was off the real time left, seconds.
        fn worst_s(&self) -> f64 {
            self.shown
                .iter()
                .filter_map(|&(at, secs)| {
                    Some((f64::from(secs?) - secs_between(at, self.ready_ms)).abs())
                })
                .fold(0.0, f64::max)
        }

        /// Every value is the last or one less, and stands for at least the
        /// 0.66 s a second takes at the fastest rate.
        fn assert_smooth(&self) {
            let mut since = None;
            for pair in self.shown.windows(2) {
                let ((_, was), (at, is)) = (pair[0], pair[1]);
                if was == is {
                    continue;
                }
                if let (Some(was), Some(is)) = (was, is) {
                    assert_eq!(is + 1, was, "{was} → {is} at {at}");
                    if let Some(since) = since {
                        assert!(at - since >= 500, "{was} for {} ms at {at}", at - since);
                    }
                }
                since = Some(at);
            }
        }
    }

    /// Heat `heater` to `ready_c` on a woken tracker and watch the screen.
    fn watch(t: &mut WarmupTracker, mut heater: Heater, ready_c: f64) -> Run {
        let mut latest = (0, t.view().clone());
        let mut shown = Vec::new();
        let mut events = 0;
        while heater.head_c < ready_c {
            let (at, head) = heater.next();
            let mut ev = Vec::new();
            t.on_sample(head, at, &mut ev);
            for view in views(&ev) {
                events += 1;
                latest = (at, view);
            }
            for now in (at..at + Heater::STEP_MS).step_by(50) {
                let age = u32::try_from(now - latest.0).unwrap();
                shown.push((now, warmup::time_to_ready_tick(&latest.1, age).view.secs));
            }
        }
        Run {
            ready_ms: heater.at_ms,
            shown,
            events,
        }
    }

    #[test]
    fn cold_and_warm_starts_count_down_close_and_smooth() {
        for (start, target) in [
            (19.0, 94.0),
            (19.0, 88.0),
            (45.0, 92.0),
            (60.0, 94.0),
            (75.0, 94.0),
        ] {
            let (mut t, _) = woken_at(target, &[]);
            let run = watch(&mut t, Heater::new(start, 1.0), f64::from(target) - 10.0);
            run.assert_smooth();
            let worst = run.worst_s();
            assert!(worst <= 10.0, "{start} → {target} °C: {worst} s off");
            assert!(run.shown[0].1.is_some(), "a number from the first sample");
        }
    }

    /// The rows three warm-ups on a machine of this speed leave, two of them
    /// from other starts and to other targets.
    fn three_rows(slow: f64) -> [(f32, f32, f32); 3] {
        [(19.0, 94.0), (50.0, 88.0), (30.0, 92.0)].map(|(start, target): (f64, f64)| {
            let (mut t, _) = woken_at(target as f32, &[]);
            let run = watch(&mut t, Heater::new(start, slow), target - 10.0);
            (start as f32, target as f32, run.ready_ms as f32 / 1000.0)
        })
    }

    /// How far off the first number of a warm-up is, seconds.
    fn first_off_s(run: &Run) -> f64 {
        let (at, secs) = run.shown[0];
        (f64::from(secs.unwrap()) - secs_between(at, run.ready_ms)).abs()
    }

    #[test]
    fn a_slow_or_fast_machine_is_smooth_at_first_and_close_once_learned() {
        for slow in [0.65, 1.5, 1.8] {
            let watch_with = |rows: &[_]| {
                let (mut t, _) = woken_at(94.0, rows);
                let run = watch(&mut t, Heater::new(19.0, slow), 84.0);
                run.assert_smooth();
                run
            };
            // Nothing learned: off, but never a jump or a rise.
            let new = watch_with(&[]);
            let learned = watch_with(&three_rows(slow));
            assert!(learned.worst_s() <= 12.0 && learned.worst_s() < new.worst_s() / 2.0);
            assert!(first_off_s(&learned) < first_off_s(&new) / 2.0);
        }
    }

    #[test]
    fn a_usual_machine_learns_nothing_that_moves_the_countdown() {
        for slow in [0.9, 1.0, 1.1] {
            let watch_with = |rows: &[_]| {
                let (mut t, _) = woken_at(94.0, rows);
                let run = watch(&mut t, Heater::new(19.0, slow), 84.0);
                // Nor does it say it rests on them.
                assert_eq!(t.view().prior_rows, 0);
                assert_ne!(t.view().source, Some(TtrSource::Blend));
                run.shown
            };
            assert_eq!(watch_with(&three_rows(slow)), watch_with(&[]), "{slow}");
        }
    }

    #[test]
    fn a_bengle_counts_to_its_full_target() {
        let (mut t, mut ev) = woken_at(90.0, &[]);
        t.on_model(128, 0, &mut ev);
        let run = watch(&mut t, Heater::new(30.0, 1.0), 90.0);
        run.assert_smooth();
        assert!(run.worst_s() <= 10.0, "{} s off", run.worst_s());
        // The model comes after the first samples: up once, to the new end.
        let (mut t, mut ev) = woken_at(90.0, &[]);
        t.on_sample(70.0, 0, &mut ev);
        let de1 = t.view().clone();
        assert_eq!((de1.secs, de1.ready_c), (Some(44), Some(80.0)));
        t.on_model(128, 500, &mut ev);
        let bengle = t.view().clone();
        assert_eq!((bengle.secs, bengle.ready_c), (Some(77), Some(90.0)));
        // A classic model changes nothing.
        ev.clear();
        t.on_model(130, 1_000, &mut ev);
        assert_eq!(views(&ev), []);
    }

    #[test]
    fn events_stay_few() {
        // Nothing learned and half as slow again: corrections all the way.
        for slow in [1.0, 1.5] {
            let (mut t, _) = woken_at(94.0, &[]);
            let run = watch(&mut t, Heater::new(19.0, slow), 84.0);
            let secs = run.ready_ms / 1000;
            assert!(run.events as u64 <= secs / 8, "{} in {secs} s", run.events);
        }
    }

    #[test]
    fn noise_on_a_still_head_moves_nothing() {
        let (mut t, mut ev) = woken();
        for i in 0..40_u64 {
            // ±0.3 °C around 72.5, every 250 ms for 10 s.
            let head = 72.5 + 0.3 * [1.0, -1.0, 0.0][(i % 3) as usize];
            t.on_sample(head, i * 250, &mut ev);
            assert_eq!(t.view().source, None);
            let rate = t.view().countdown_rate.unwrap();
            assert!((0.8..=1.2).contains(&rate), "{rate} at {i}");
        }
    }

    #[test]
    fn a_wake_into_heating_estimates_then_learns_on_ready() {
        let (mut t, mut ev) = woken();
        assert_eq!(t.view().status, TtrStatus::Learning);
        // 60 → 78 °C: 3 / 0.72 + 15 / 0.3 = 54.2 s, and 10 s of delay.
        t.on_sample(60.0, 0, &mut ev);
        let v = t.view().clone();
        assert_eq!(v.status, TtrStatus::Estimating);
        assert_eq!((v.secs, v.source), (Some(65), None));
        assert_eq!((v.ready_at_ms, v.countdown_rate), (Some(65_000), Some(1.0)));
        t.on_sample(69.0, 12_000, &mut ev);
        assert_eq!(t.view().source, Some(TtrSource::Live));
        // The bar's end is the ready point: 9 of 18 °C.
        assert!((t.view().progress.unwrap() - 0.5).abs() < 1e-6);
        t.on_state(Some(heat_state()), ready_state(), false, 40_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Ready);
        assert_eq!(t.view().warmed_up_in_s, Some(40));
        assert!(ev.contains(&Event::WarmupModelChanged));
        let rows = t.model.rows(SERIAL);
        assert_eq!(rows.len(), 1);
        assert!((rows[0].start_head_c - 60.0).abs() < 1e-3);
        assert!((rows[0].secs_to_ready - 40.0).abs() < 1e-3);
        assert_eq!(rows[0].slept_min, Some(0));
    }

    /// Woken at an 88 °C target, heated from 60 °C, and Ready at 40 s with
    /// the head at `head_c`.
    fn ready_at(head_c: f32) -> (WarmupTracker, Vec<Event>) {
        let (mut t, mut ev) = woken();
        t.on_sample(60.0, 0, &mut ev);
        t.on_sample(head_c, 39_500, &mut ev);
        t.on_state(Some(heat_state()), ready_state(), false, 40_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Ready);
        ev.clear();
        (t, ev)
    }

    fn warmed(t: &WarmupTracker) -> String {
        warmup::time_to_ready_copy(t.view()).warmed
    }

    #[test]
    fn a_group_short_of_its_target_at_ready_is_still_warming_until_it_is_warm() {
        let (mut t, mut ev) = ready_at(77.7);
        assert_eq!(warmed(&t), "Group still warming");
        let v = t.view().clone();
        assert_eq!((v.head_c, v.target_c), (Some(77.7), Some(88.0)));
        // 0.1 °C/s with the sensor's noise: past the minute, a degree at a time.
        let head = |at: u64| {
            77.7 + (at - 40_000) as f32 / 10_000.0 + [0.2, -0.2, 0.0][(at / 500 % 3) as usize]
        };
        feed(&mut t, &mut ev, 40_500, 125_000, head);
        assert_eq!(warmed(&t), "Group still warming");
        feed(&mut t, &mut ev, 125_500, 150_000, head);
        assert_eq!(t.view().status, TtrStatus::Inactive);
        let sent = views(&ev);
        assert!((9..=11).contains(&sent.len()), "{} events", sent.len());
        // Ready all along, then nothing: no "Warmed up in" after it.
        let (last, line) = sent.split_last().unwrap();
        assert_eq!(last.status, TtrStatus::Inactive);
        assert!(line.iter().all(|v| v.still_warming == Some(true)));
        for pair in line.windows(2) {
            assert!(pair[1].head_c.unwrap() - pair[0].head_c.unwrap() >= 1.0);
        }
        // It cools again: the line stays away.
        ev.clear();
        feed(&mut t, &mut ev, 150_500, 160_000, |_| 80.0);
        assert_eq!(ev, []);
    }

    #[test]
    fn a_group_near_its_target_at_ready_is_warmed_up_for_its_minute() {
        for head in [87.0, 88.0, 90.0] {
            let (mut t, mut ev) = ready_at(head);
            assert_eq!(warmed(&t), "Warmed up in 0:40");
            assert_eq!(t.view().still_warming, None);
            // Falling back doesn't bring the line.
            t.on_sample(80.0, 99_500, &mut ev);
            assert_eq!(warmed(&t), "Warmed up in 0:40");
            t.on_sample(80.0, 100_000, &mut ev);
            assert_eq!(t.view().status, TtrStatus::Inactive);
        }
    }

    #[test]
    fn still_warming_ends_after_5_minutes() {
        let (mut t, mut ev) = ready_at(77.7);
        feed(&mut t, &mut ev, 40_500, 339_500, |_| 84.0);
        assert_eq!(warmed(&t), "Group still warming");
        t.on_sample(84.0, 340_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Inactive);
    }

    #[test]
    fn a_new_target_moves_still_warming_or_ends_it() {
        let (mut t, mut ev) = ready_at(77.7);
        t.on_target(92.0, 45_000, &mut ev);
        assert_eq!(views(&ev).len(), 1);
        assert_eq!(t.view().target_c, Some(92.0));
        assert_eq!(warmed(&t), "Group still warming");
        // Under where the group is: warm enough, and for good.
        t.on_target(78.0, 46_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Inactive);
        t.on_target(92.0, 47_000, &mut ev);
        t.on_sample(78.0, 47_500, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Inactive);
    }

    #[test]
    fn anything_else_the_machine_does_ends_still_warming_for_good() {
        let states = [
            info(MachineState::Espresso, SubState::Heating),
            info(MachineState::Steam, SubState::Steaming),
            info(MachineState::HotWater, SubState::Pouring),
            info(MachineState::HotWaterRinse, SubState::Pouring),
            heat_state(),
            asleep(),
        ];
        for state in states {
            let (mut t, mut ev) = ready_at(77.7);
            t.on_state(Some(ready_state()), state, false, 45_000, &mut ev);
            assert_eq!(t.view().status, TtrStatus::Inactive, "{state:?}");
            assert_eq!(views(&ev).len(), 1);
            // Back to Ready, still short of the target, and a profile change.
            t.on_state(Some(state), ready_state(), false, 80_000, &mut ev);
            t.on_target(94.0, 80_500, &mut ev);
            t.on_sample(80.0, 81_000, &mut ev);
            assert_eq!(t.view().status, TtrStatus::Inactive, "{state:?}");
        }
        // Stabilising is Ready too.
        let (mut t, mut ev) = ready_at(77.7);
        let stabilising = info(MachineState::Idle, SubState::Stabilising);
        t.on_state(Some(ready_state()), stabilising, false, 45_000, &mut ev);
        assert_eq!(warmed(&t), "Group still warming");
        assert_eq!(ev, []);
    }

    #[test]
    fn link_loss_and_a_firmware_flash_end_still_warming() {
        let (mut t, mut ev) = ready_at(77.7);
        t.link_lost(45_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Inactive);
        let (mut t, mut ev) = ready_at(77.7);
        t.on_state(Some(ready_state()), asleep(), true, 45_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Inactive);
    }

    #[test]
    fn a_target_change_starts_the_countdown_over() {
        // Learned at twice the usual time: 63 → 78 °C is 50 + 10 s of it.
        let (mut t, mut ev) = woken_at(88.0, &[(63.0, 88.0, 120.0); 3]);
        t.on_sample(63.0, 0, &mut ev);
        let v = t.view().clone();
        assert_eq!((v.source, v.prior_rows), (Some(TtrSource::Learned), 3));
        assert_eq!(v.secs, Some(120));
        // 3 °C lower: 20 s less, at once.
        t.on_target(85.0, 0, &mut ev);
        assert_eq!(t.view().secs, Some(100));
        // Back up.
        t.on_target(88.0, 0, &mut ev);
        assert_eq!(t.view().secs, Some(120));
        // The same target again changes nothing.
        ev.clear();
        t.on_target(88.0, 0, &mut ev);
        assert_eq!(ev, []);
        // Not a warm-up to learn from, but it still says how long it took.
        t.on_state(Some(heat_state()), ready_state(), false, 90_000, &mut ev);
        assert_eq!(t.view().warmed_up_in_s, Some(90));
        assert!(!ev.contains(&Event::WarmupModelChanged));
    }

    #[test]
    fn a_telemetry_gap_leaves_the_countdown_running() {
        let (mut t, mut ev) = woken_at(94.0, &[]);
        let head = |at: u64| 63.0 + 0.3 * at as f32 / 1000.0;
        feed(&mut t, &mut ev, 0, 20_000, head);
        let before = t.view().secs.unwrap();
        // 25 s of silence with the head still rising, then samples again.
        ev.clear();
        t.on_sample(head(45_000), 45_000, &mut ev);
        let after = t.view().secs.unwrap();
        assert!((22..=38).contains(&(before - after)), "{before} → {after}");
        assert_eq!(t.heat.as_ref().unwrap().window.len(), 1);
        // A head that seems not to have moved over the gap is no stall yet.
        t.on_sample(head(45_000), 80_000, &mut ev);
        assert!(!t.heat.as_ref().unwrap().stalled);
        assert_ne!(t.view().status, TtrStatus::NoEstimate);
    }

    #[test]
    fn a_stall_drops_the_number_and_starts_over() {
        let (mut t, mut ev) = woken_at(94.0, &[]);
        let rising = |at: u64| 63.0 + 0.3 * at as f32 / 1000.0;
        feed(&mut t, &mut ev, 0, 30_000, rising);
        let before = t.view().secs.unwrap();
        // The head stands at 72 °C for a minute.
        feed(&mut t, &mut ev, 30_500, 90_000, |_| 72.0);
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
        assert_eq!((t.view().secs, t.view().ready_at_ms), (None, None));
        // It heats again: 12 °C to go at 0.3 °C/s, more than it said before.
        let again = |at: u64| 72.0 + 0.3 * (at - 90_000) as f32 / 1000.0;
        feed(&mut t, &mut ev, 90_500, 100_000, again);
        let v = t.view().clone();
        assert_eq!(v.status, TtrStatus::Estimating);
        let left = 130 - 100;
        assert!(v.secs.unwrap().abs_diff(left) <= 5, "{v:?} after {before}");
        // How long it took says nothing about the machine.
        t.on_state(Some(heat_state()), ready_state(), false, 130_000, &mut ev);
        assert_eq!(t.view().warmed_up_in_s, Some(130));
        assert!(!ev.contains(&Event::WarmupModelChanged));
    }

    #[test]
    fn a_flat_head_is_no_estimate_after_half_a_minute() {
        let (mut t, mut ev) = woken();
        feed(&mut t, &mut ev, 0, 29_500, |_| 60.0);
        assert_eq!(t.view().status, TtrStatus::Estimating);
        feed(&mut t, &mut ev, 30_000, 31_000, |_| 60.0);
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
        assert_eq!(t.view().secs, None);
    }

    #[test]
    fn over_20_min_is_no_estimate() {
        // A Bengle heating to a target no DE1 has.
        let (mut t, mut ev) = woken_at(500.0, &[]);
        t.on_sample(60.0, 0, &mut ev);
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
    }

    #[test]
    fn at_the_ready_point_it_is_almost_ready_without_a_number() {
        let almost = |t: &WarmupTracker| {
            let v = t.view();
            assert_eq!(v.status, TtrStatus::AlmostReady);
            assert_eq!((v.secs, v.ready_at_ms), (None, None));
        };
        // Warm from the start, 9 °C under the target.
        let (mut t, mut ev) = woken();
        ev.clear();
        t.on_sample(79.0, 0, &mut ev);
        almost(&t);
        // The reading dips under it, and stands for a minute: no number back.
        feed(&mut t, &mut ev, 500, 60_000, |_| 77.9);
        almost(&t);
        assert_eq!(views(&ev).len(), 1);
        // Nothing to learn from it.
        t.on_state(Some(heat_state()), ready_state(), false, 61_000, &mut ev);
        assert_eq!(t.view().warmed_up_in_s, Some(61));
        assert!(!ev.contains(&Event::WarmupModelChanged));
    }

    #[test]
    fn time_up_and_still_heating_is_almost_ready_without_a_number() {
        let (mut t, mut ev) = woken();
        // 2 °C to go, and it takes far longer than it should.
        let head = |at: u64| 76.0 + 0.04 * at as f32 / 1000.0;
        feed(&mut t, &mut ev, 0, 45_000, head);
        assert_eq!(t.view().status, TtrStatus::AlmostReady);
        assert_eq!(t.view().secs, None);
        assert_eq!(views(&ev).last().unwrap().secs, None);
    }

    #[test]
    fn no_serial_learns_nothing_and_uses_nothing_learned() {
        let (known, _) = woken_at(88.0, &[(63.0, 88.0, 120.0); 3]);
        let mut t = WarmupTracker::default();
        let mut ev = Vec::new();
        t.load_model_json(Some(&known.model_json()));
        t.on_state(None, asleep(), false, 0, &mut ev);
        t.on_target(88.0, 0, &mut ev);
        t.on_state(Some(asleep()), heat_state(), false, 0, &mut ev);
        t.on_sample(63.0, 0, &mut ev);
        assert_eq!((t.view().secs, t.view().source), (Some(60), None));
        t.on_state(Some(heat_state()), ready_state(), false, 60_000, &mut ev);
        assert!(!ev.contains(&Event::WarmupModelChanged));
    }

    #[test]
    fn no_target_is_no_estimate() {
        let mut t = WarmupTracker::default();
        let mut ev = Vec::new();
        t.on_state(None, heat_state(), false, 0, &mut ev);
        t.on_sample(60.0, 0, &mut ev);
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
    }

    /// Start a session with some data, run `end`, and check it was
    /// discarded: nothing learned, the view Inactive.
    fn discarded_by(end: impl FnOnce(&mut WarmupTracker, &mut Vec<Event>)) {
        let (mut t, mut ev) = woken();
        t.on_sample(60.0, 0, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Estimating);
        end(&mut t, &mut ev);
        assert!(!ev.contains(&Event::WarmupModelChanged));
        assert!(t.model.rows(SERIAL).is_empty());
        assert_eq!(t.view().status, TtrStatus::Inactive);
        assert_eq!(
            views(&ev).last().map(|v| v.status),
            Some(TtrStatus::Inactive)
        );
        // Ready afterwards learns nothing either.
        t.on_state(Some(heat_state()), ready_state(), false, 20_000, &mut ev);
        assert!(t.model.rows(SERIAL).is_empty());
    }

    fn mode(state: MachineState) -> impl FnOnce(&mut WarmupTracker, &mut Vec<Event>) {
        move |t, ev| {
            t.on_state(
                Some(heat_state()),
                info(state, SubState::Heating),
                false,
                11_000,
                ev,
            )
        }
    }

    #[test]
    fn sleep_discards() {
        discarded_by(|t, ev| t.on_state(Some(heat_state()), asleep(), false, 11_000, ev));
    }

    #[test]
    fn disconnect_discards() {
        discarded_by(|t, ev| t.link_lost(11_000, ev));
    }

    #[test]
    fn steam_discards() {
        discarded_by(mode(MachineState::Steam));
    }

    #[test]
    fn hot_water_discards() {
        discarded_by(mode(MachineState::HotWater));
    }

    #[test]
    fn flush_discards() {
        discarded_by(mode(MachineState::HotWaterRinse));
    }

    #[test]
    fn espresso_discards() {
        discarded_by(mode(MachineState::Espresso));
    }

    #[test]
    fn a_firmware_flash_is_inactive() {
        discarded_by(|t, ev| t.on_state(Some(heat_state()), heat_state(), true, 11_000, ev));
    }

    #[test]
    fn heating_after_a_shot_is_not_a_session() {
        let (mut t, mut ev) = woken();
        t.on_state(Some(heat_state()), ready_state(), false, 1_000, &mut ev);
        t.on_state(
            Some(ready_state()),
            info(MachineState::Espresso, SubState::Pouring),
            false,
            2_000,
            &mut ev,
        );
        t.on_state(
            Some(info(MachineState::Espresso, SubState::Pouring)),
            heat_state(),
            false,
            3_000,
            &mut ev,
        );
        assert_eq!(t.view().status, TtrStatus::Inactive);
    }
}
