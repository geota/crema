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
//! **Display.** The value only moves down: the shown ready time is held, and
//! a later one replaces it only once it has stayed at least
//! [`RAISE_MARGIN_MS`] later for [`RAISE_HOLD_MS`]. A target change lets it
//! move up once. A telemetry gap over [`GAP_MS`] holds the value and restarts
//! the live window. [`Event::TimeToReady`] goes out when the words or the
//! status change, never per sample.

use std::collections::VecDeque;

use de1_domain::warmup::{
    self, ALMOST_READY_C, ALMOST_READY_S, HeatSample, LIVE_WINDOW_MS, MAX_ETA_S, TimeToReadyView,
    TtrSource, TtrStatus, WarmupModel, WarmupRow,
};
use de1_protocol::{MachineState, StateInfo, SubState};

use crate::event::Event;

/// A later estimate replaces the shown one only when it's at least this much
/// later…
pub const RAISE_MARGIN_MS: u64 = 60_000;
/// …for this long.
pub const RAISE_HOLD_MS: u64 = 15_000;
/// A telemetry gap over this holds the value and restarts the live window.
pub const GAP_MS: u64 = 5_000;
/// Ready ("Warmed up in 0:33") shows this long, then Inactive.
pub const READY_SHOWN_MS: u64 = 60_000;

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

/// One warm-up in progress.
#[derive(Debug, Clone, Default)]
struct Heat {
    /// Minutes since the machine last slept, at the start.
    slept_min: Option<u32>,
    /// The session's first sample: when, and the head temperature.
    first: Option<HeatSample>,
    /// The live window (trimmed to [`LIVE_WINDOW_MS`]).
    window: VecDeque<HeatSample>,
    /// When the current live run began (its first sample since the start or
    /// the last gap).
    live_since_ms: Option<u64>,
    /// The latest sample's time.
    last_sample_ms: Option<u64>,
    /// The ready time shown, in the core's clock.
    held_ready_at: Option<u64>,
    /// Since when a later estimate has stayed [`RAISE_MARGIN_MS`] later.
    later_since_ms: Option<u64>,
    /// A target change lets the next estimate move the value up once.
    allow_raise: bool,
    /// A gap restarted the live window: hold the value until it's back.
    gap_hold: bool,
}

/// The warm-up tracker [`CremaCore`](crate::CremaCore) feeds.
#[derive(Debug, Clone, Default)]
pub struct WarmupTracker {
    /// The learned warm-ups (persisted by the shell).
    model: WarmupModel,
    /// The connected DE1's serial; until it's read, nothing is learned or
    /// used from the model (live only).
    serial: Option<u32>,
    /// The group target from `ShotSettingsRead`.
    target_c: Option<f32>,
    /// The latest group-head temperature.
    head_c: Option<f32>,
    /// When the machine last went to sleep.
    asleep_at_ms: Option<u64>,
    /// A wake (or the link's first state) since the last session or mode: the
    /// next Heating starts a session.
    armed: bool,
    /// The warm-up in progress.
    heat: Option<Heat>,
    /// Ready shown: since when, and how long the warm-up took (s).
    ready: Option<(u64, u32)>,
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
        if changed && let Some(heat) = self.heat.as_mut() {
            heat.allow_raise = true;
            heat.later_since_ms = None;
        }
        self.emit(now_ms, events);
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
            let sample = HeatSample {
                at_ms: now_ms,
                head_c,
            };
            heat.first.get_or_insert(sample);
            if heat
                .last_sample_ms
                .is_some_and(|last| now_ms.saturating_sub(last) > GAP_MS)
            {
                heat.window.clear();
                heat.live_since_ms = None;
                heat.gap_hold = true;
            }
            heat.last_sample_ms = Some(now_ms);
            heat.live_since_ms.get_or_insert(now_ms);
            heat.window.push_back(sample);
            while heat
                .window
                .front()
                .is_some_and(|s| now_ms.saturating_sub(s.at_ms) > LIVE_WINDOW_MS)
            {
                heat.window.pop_front();
            }
        }
        if self
            .ready
            .is_some_and(|(at, _)| now_ms.saturating_sub(at) >= READY_SHOWN_MS)
        {
            self.ready = None;
        }
        self.emit(now_ms, events);
    }

    /// The DE1 link dropped: the warm-up is discarded; the model and the
    /// last sleep stay.
    pub fn link_lost(&mut self, now_ms: u64, events: &mut Vec<Event>) {
        self.heat = None;
        self.ready = None;
        self.armed = false;
        self.serial = None;
        self.target_c = None;
        self.head_c = None;
        self.emit(now_ms, events);
    }

    /// The warm-up reached Ready: learn from it and show how long it took.
    fn complete(&mut self, heat: &Heat, now_ms: u64, events: &mut Vec<Event>) {
        let Some(first) = heat.first else {
            return;
        };
        let elapsed_ms = now_ms.saturating_sub(first.at_ms);
        let secs = u32::try_from(elapsed_ms.div_ceil(1000)).unwrap_or(u32::MAX);
        self.ready = Some((now_ms, secs));
        if let (Some(serial), Some(target_c)) = (self.serial, self.target_c) {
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

    /// Recompute the view and push it when its words or status changed.
    fn emit(&mut self, now_ms: u64, events: &mut Vec<Event>) {
        let view = self.compute(now_ms);
        if display_key(&view) != display_key(&self.shown) {
            events.push(Event::TimeToReady { view: view.clone() });
        }
        self.shown = view;
    }

    /// The view now, advancing the display hold.
    fn compute(&mut self, now_ms: u64) -> TimeToReadyView {
        let base = TimeToReadyView {
            head_c: self.head_c,
            target_c: self.target_c,
            ..TimeToReadyView::default()
        };
        if let Some((_, secs)) = self.ready {
            return TimeToReadyView {
                status: TtrStatus::Ready,
                warmed_up_in_s: Some(secs),
                ..base
            };
        }
        let Some(heat) = self.heat.as_mut() else {
            return base;
        };
        let (Some(head_c), Some(target_c), Some(first)) = (self.head_c, self.target_c, heat.first)
        else {
            // No target yet (syncing) is no estimate; no sample yet is the
            // live window filling.
            let status = if self.target_c.is_none() {
                TtrStatus::NoEstimate
            } else {
                TtrStatus::Learning
            };
            return TimeToReadyView { status, ..base };
        };
        let rise = target_c - first.head_c;
        let progress =
            (rise > ALMOST_READY_C).then(|| ((head_c - first.head_c) / rise).clamp(0.0, 1.0));
        let base = TimeToReadyView { progress, ..base };
        let window: Vec<HeatSample> = heat.window.iter().copied().collect();
        let fit = warmup::slope_fit(&window);
        let live = fit
            .and_then(|f| warmup::live_eta_s(&f, head_c, target_c))
            .map(|eta| {
                #[allow(clippy::cast_precision_loss)]
                let live_for_s =
                    heat.live_since_ms
                        .map_or(0, |since| now_ms.saturating_sub(since)) as f64
                        / 1000.0;
                (eta, live_for_s)
            });
        let prior = self
            .serial
            .and_then(|serial| warmup::prior_eta_s(self.model.rows(serial), head_c, target_c));
        let prior_rows = prior.map_or(0, |(_, n)| u32::try_from(n).unwrap_or(u32::MAX));
        let candidate =
            warmup::blend(live, prior.map(|(eta, _)| eta)).filter(|(eta, _)| *eta <= MAX_ETA_S);
        let source = match candidate {
            Some((eta, from)) => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let at = now_ms + (eta * 1000.0).round() as u64;
                heat.gap_hold = false;
                // A target change lets the first estimate after it move up.
                let raise = std::mem::take(&mut heat.allow_raise);
                heat.held_ready_at = Some(match heat.held_ready_at {
                    None => at,
                    Some(held) if at <= held => {
                        heat.later_since_ms = None;
                        at
                    }
                    Some(_) if raise => {
                        heat.later_since_ms = None;
                        at
                    }
                    Some(held) if at >= held + RAISE_MARGIN_MS => {
                        let since = *heat.later_since_ms.get_or_insert(now_ms);
                        if now_ms.saturating_sub(since) >= RAISE_HOLD_MS {
                            heat.later_since_ms = None;
                            at
                        } else {
                            held
                        }
                    }
                    Some(held) => {
                        heat.later_since_ms = None;
                        held
                    }
                });
                Some(from)
            }
            None if heat.gap_hold && heat.held_ready_at.is_some() => self.shown.source,
            None => {
                heat.held_ready_at = None;
                heat.later_since_ms = None;
                // A fit with a flat slope (or an estimate past 20 min) is no
                // estimate; a window still filling is learning.
                let status = if fit.is_some() || live.is_some() {
                    TtrStatus::NoEstimate
                } else {
                    TtrStatus::Learning
                };
                return TimeToReadyView { status, ..base };
            }
        };
        let held = heat.held_ready_at.unwrap_or(now_ms);
        let secs = u32::try_from(held.saturating_sub(now_ms).div_ceil(1000)).unwrap_or(u32::MAX);
        let status = if secs < ALMOST_READY_S || target_c - head_c <= ALMOST_READY_C {
            TtrStatus::AlmostReady
        } else {
            TtrStatus::Estimating
        };
        TimeToReadyView {
            status,
            secs: Some(secs),
            ready_at_ms: Some(held),
            source,
            prior_rows: if matches!(source, Some(TtrSource::Live) | None) {
                0
            } else {
                prior_rows
            },
            ..base
        }
    }
}

/// What a surface shows of `view`: a change here is a new event.
fn display_key(view: &TimeToReadyView) -> (TtrStatus, String, Option<TtrSource>, u32, String) {
    let copy = warmup::time_to_ready_copy(view);
    (
        view.status,
        copy.value,
        view.source,
        view.prior_rows,
        format!("{:?}", view.target_c),
    )
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss)]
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

    /// A tracker on a known machine at an 88 °C target, asleep, then woken
    /// into Heating at `t = 0`.
    fn woken(rows: &[(f32, f32)]) -> (WarmupTracker, Vec<Event>) {
        let mut t = WarmupTracker::default();
        let mut ev = Vec::new();
        t.on_serial(SERIAL);
        for &(start, secs) in rows {
            t.model.learn(
                SERIAL,
                WarmupRow {
                    start_head_c: start,
                    target_c: 88.0,
                    secs_to_ready: secs,
                    slept_min: None,
                    at_ms: 0,
                },
            );
        }
        t.on_state(None, asleep(), false, 0, &mut ev);
        t.on_target(88.0, 0, &mut ev);
        t.on_state(Some(asleep()), heat_state(), false, 0, &mut ev);
        (t, ev)
    }

    /// Feed samples every 500 ms from `from_ms` to `to_ms` on a ramp.
    fn feed(
        t: &mut WarmupTracker,
        ev: &mut Vec<Event>,
        from_ms: u64,
        to_ms: u64,
        head: impl Fn(u64) -> f32,
    ) {
        let mut at = from_ms;
        while at <= to_ms {
            t.on_sample(head(at), at, ev);
            at += 500;
        }
    }

    fn ramp(slope_c_per_s: f32) -> impl Fn(u64) -> f32 {
        #[allow(clippy::cast_precision_loss)]
        move |at| 60.0 + slope_c_per_s * at as f32 / 1000.0
    }

    fn views(ev: &[Event]) -> Vec<TimeToReadyView> {
        ev.iter()
            .filter_map(|e| match e {
                Event::TimeToReady { view } => Some(view.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_wake_into_heating_estimates_then_learns_on_ready() {
        let (mut t, mut ev) = woken(&[]);
        assert_eq!(t.view().status, TtrStatus::Learning);
        // 0.1 °C/s from 60 °C: 280 s to 88 °C.
        feed(&mut t, &mut ev, 0, 10_000, ramp(0.1));
        let v = t.view().clone();
        assert_eq!(v.status, TtrStatus::Estimating);
        assert_eq!(v.source, Some(TtrSource::Live));
        assert!((265..=275).contains(&v.secs.unwrap()), "{v:?}");
        t.on_state(Some(heat_state()), ready_state(), false, 12_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Ready);
        assert_eq!(t.view().warmed_up_in_s, Some(12));
        assert!(ev.contains(&Event::WarmupModelChanged));
        let rows = t.model.rows(SERIAL);
        assert_eq!(rows.len(), 1);
        assert!((rows[0].start_head_c - 60.0).abs() < 1e-3);
        assert!((rows[0].secs_to_ready - 12.0).abs() < 1e-3);
        assert_eq!(rows[0].slept_min, Some(0));
        // Ready shows a minute, then Inactive.
        t.on_sample(88.0, 71_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Ready);
        t.on_sample(88.0, 72_000, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Inactive);
    }

    #[test]
    fn events_follow_the_words_not_the_samples() {
        let (mut t, mut ev) = woken(&[]);
        ev.clear();
        feed(&mut t, &mut ev, 0, 60_000, ramp(0.1));
        // 121 samples, and a handful of views: the minute readout changes
        // a few times, never per sample.
        let n = views(&ev).len();
        assert!((1..=6).contains(&n), "{n} views");
    }

    #[test]
    fn display_only_moves_down() {
        let (mut t, mut ev) = woken(&[]);
        // 0.2 °C/s from 60 °C: ready at 140 s.
        feed(&mut t, &mut ev, 0, 20_000, ramp(0.2));
        let held = t.view().ready_at_ms.unwrap();
        assert_eq!(held, 140_000);
        // It slows to 0.15 °C/s: 40 s later at worst, under the margin: held.
        let slower = |at: u64| 64.0 + 0.15 * (at as f32 / 1000.0 - 20.0);
        feed(&mut t, &mut ev, 20_500, 40_000, slower);
        assert_eq!(t.view().ready_at_ms.unwrap(), held);
        // It speeds up to 0.4 °C/s: the value comes down at once.
        let faster = |at: u64| 67.0 + 0.4 * (at as f32 / 1000.0 - 40.0);
        feed(&mut t, &mut ev, 40_500, 60_000, faster);
        assert!(t.view().ready_at_ms.unwrap() < held);
    }

    #[test]
    fn higher_estimate_needs_15_s_at_60_s_over() {
        let (mut t, mut ev) = woken(&[]);
        feed(&mut t, &mut ev, 0, 20_000, ramp(0.2));
        let held = t.view().ready_at_ms.unwrap();
        // The heating slows to a crawl: the estimate goes minutes later.
        let slow = |at: u64| 64.0 + 0.03 * (at as f32 / 1000.0 - 20.0);
        let mut at = 20_500;
        let since = loop {
            t.on_sample(slow(at), at, &mut ev);
            if let Some(since) = t.heat.as_ref().unwrap().later_since_ms {
                break since;
            }
            assert_eq!(t.view().ready_at_ms.unwrap(), held);
            at += 500;
            assert!(at < 60_000, "never later");
        };
        // Held for 15 s of it…
        while at < since + RAISE_HOLD_MS - 500 {
            at += 500;
            t.on_sample(slow(at), at, &mut ev);
            assert_eq!(t.view().ready_at_ms.unwrap(), held, "at {at}");
        }
        // …then replaced.
        at += 1_000;
        t.on_sample(slow(at), at, &mut ev);
        assert!(t.view().ready_at_ms.unwrap() >= held + RAISE_MARGIN_MS);
    }

    #[test]
    fn target_change_rescales_prior() {
        let rows = [(60.0, 280.0), (60.0, 280.0), (60.0, 280.0)];
        let (mut t, mut ev) = woken(&rows);
        t.on_sample(60.0, 0, &mut ev);
        let v = t.view().clone();
        assert_eq!(v.source, Some(TtrSource::Learned));
        assert_eq!(v.prior_rows, 3);
        assert_eq!(v.secs, Some(280));
        // Same head, a target 4 °C lower: the prior scales down.
        t.on_target(84.0, 1_000, &mut ev);
        t.on_sample(60.0, 1_000, &mut ev);
        assert_eq!(t.view().secs, Some(240));
        // Back up to 88: allowed up once.
        t.on_target(88.0, 2_000, &mut ev);
        t.on_sample(60.0, 2_000, &mut ev);
        assert_eq!(t.view().secs, Some(280));
    }

    #[test]
    fn no_serial_learns_nothing_and_uses_no_prior() {
        let mut t = WarmupTracker::default();
        let mut ev = Vec::new();
        let mut model = WarmupModel::default();
        for _ in 0..3 {
            model.learn(
                SERIAL,
                WarmupRow {
                    start_head_c: 60.0,
                    target_c: 88.0,
                    secs_to_ready: 280.0,
                    slept_min: None,
                    at_ms: 0,
                },
            );
        }
        t.load_model_json(Some(&model.to_json()));
        t.on_state(None, asleep(), false, 0, &mut ev);
        t.on_target(88.0, 0, &mut ev);
        t.on_state(Some(asleep()), heat_state(), false, 0, &mut ev);
        t.on_sample(60.0, 0, &mut ev);
        assert_eq!(t.view().status, TtrStatus::Learning);
        t.on_state(Some(heat_state()), ready_state(), false, 10_000, &mut ev);
        assert!(!ev.contains(&Event::WarmupModelChanged));
    }

    #[test]
    fn telemetry_gap_holds_then_resets() {
        let (mut t, mut ev) = woken(&[]);
        feed(&mut t, &mut ev, 0, 10_000, ramp(0.1));
        let held = t.view().clone();
        assert_eq!(held.status, TtrStatus::Estimating);
        // 8 s of silence, then samples again: the value holds while the
        // live window refills…
        feed(&mut t, &mut ev, 18_000, 20_000, ramp(0.1));
        assert_eq!(t.view().ready_at_ms, held.ready_at_ms);
        assert_eq!(t.view().status, TtrStatus::Estimating);
        let heat = t.heat.as_ref().unwrap();
        assert_eq!(heat.window.len(), 5);
        assert_eq!(heat.live_since_ms, Some(18_000));
        // …and the refilled window carries on.
        feed(&mut t, &mut ev, 20_500, 30_000, ramp(0.1));
        assert_eq!(t.view().status, TtrStatus::Estimating);
        assert!(!t.heat.as_ref().unwrap().gap_hold);
    }

    #[test]
    fn a_flat_slope_with_nothing_learned_is_no_estimate() {
        let (mut t, mut ev) = woken(&[]);
        feed(&mut t, &mut ev, 0, 10_000, |_| 70.0);
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
        assert_eq!(t.view().secs, None);
    }

    #[test]
    fn over_20_min_is_no_estimate() {
        let (mut t, mut ev) = woken(&[]);
        // 0.015 °C/s from 60 °C: over half an hour.
        feed(&mut t, &mut ev, 0, 10_000, ramp(0.015));
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
    }

    #[test]
    fn within_0_3_c_is_almost_ready() {
        let (mut t, mut ev) = woken(&[]);
        feed(&mut t, &mut ev, 0, 10_000, |at| {
            87.0 + 0.08 * at as f32 / 1000.0
        });
        assert_eq!(t.view().status, TtrStatus::AlmostReady);
    }

    #[test]
    fn no_target_is_no_estimate() {
        let mut t = WarmupTracker::default();
        let mut ev = Vec::new();
        t.on_state(None, heat_state(), false, 0, &mut ev);
        feed(&mut t, &mut ev, 0, 10_000, ramp(0.1));
        assert_eq!(t.view().status, TtrStatus::NoEstimate);
    }

    /// Start a session with some data, run `end`, and check it was
    /// discarded: nothing learned, the view Inactive.
    fn discarded_by(end: impl FnOnce(&mut WarmupTracker, &mut Vec<Event>)) {
        let (mut t, mut ev) = woken(&[]);
        feed(&mut t, &mut ev, 0, 10_000, ramp(0.1));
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
        let (mut t, mut ev) = woken(&[]);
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
