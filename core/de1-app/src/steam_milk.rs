//! Steam time from milk weight (SM1, #847; `steam-from-milk-weight.md`
//! "Behaviour rules" and "Where it lives"; A8–A13).
//!
//! The [`SteamFromMilk`] tracker reads the milk on the scales
//! ([`VesselSlot::milk_weigh`](crate::vessel::VesselSlot::milk_weigh)),
//! computes the steam time from this DE1's calibration
//! ([`de1_domain::steam_seconds`]), and sets the DE1's steam timeout itself:
//!
//! - **Only while idle.** The computed time takes over the packet's steam
//!   timeout only on a call where the DE1 is `Idle` and the packet can go
//!   out now (a settled link, no firmware flash, not a read-only mirror);
//!   the write then goes out on the same call. Mid-steam a new weigh waits
//!   ("Set after this one"): −5 s and Stop are stop requests, never writes
//!   (A12). Turning the feature off restores the user's own time on the
//!   same rule.
//! - **Through the one packet path.** The time stands in for the user's
//!   steam timeout in [`CremaCore::drive_shot_settings`]'s packet and its
//!   read-back, so a remote sees it. The user's own time is kept: a shell
//!   that echoes the computed time back is not an edit; a different time is
//!   ("typed over"), and the card is manual until the next milk weigh.
//! - **Debounced** to the vessel's 1 s steady rule, and written only when the
//!   whole-second time changes.
//! - **Eco (A9).** A new steady weigh of at least
//!   [`MILK_MIN_G`](de1_domain::MILK_MIN_G) lifts steam eco, as an idle write
//!   (the eco timer restarts from it, as for app activity). Never when steam
//!   is off: a 0 °C target computes nothing and lifts nothing.
//! - **Every stop is recorded (A11)** on this DE1's document: how long steam
//!   flowed, the milk, the flow, the timeout and who stopped. The shells
//!   offer a learned point from it; the `a + b × grams` model is fitted from
//!   them later.
//!
//! The calibration and the stops persist per DE1 (by serial) in one
//! device-local blob, as the warm-up model does:
//! [`steam_calibration_json`](CremaCore::steam_calibration_json),
//! [`load_steam_calibration_json`](CremaCore::load_steam_calibration_json)
//! and [`Event::SteamCalibrationChanged`].

use std::time::Duration;

use de1_domain::session::ActiveMode;
use de1_domain::stop::{StopCause, StopState};
use de1_domain::{
    AddPointError, CalibrationPoint, DEFAULT_FINISH_C, MILK_MIN_G, SteamCalcError,
    SteamCalibration, SteamCalibrationDoc, SteamStopBy, SteamStopRecord, StopReason, steam_seconds,
};
use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::vessel::MilkWeigh;
use crate::{CoreOutput, CremaCore, Event};

/// A weigh this old at a steam's start no longer tells its milk.
const WEIGH_FRESH: Duration = Duration::from_secs(300);
/// A steady milk weight that moved this much, grams, is a new weigh.
const NEW_WEIGH_G: f32 = 1.0;
/// Steam that flowed to within this of the timeout, seconds, was stopped by
/// the DE1's timer.
const TIMER_SLACK_S: f32 = 1.0;

/// Where steam from milk weight stands, for the Steam card.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamMilkStatus {
    /// "Steam from milk weight" is off.
    Off,
    /// The steam heater is off (0 °C): nothing is computed.
    SteamOff,
    /// No milk on a scale (or the jug is lifted: the last time stays).
    NoMilk,
    /// Milk is on, not steady yet.
    Weighing,
    /// Under [`MILK_MIN_G`]: the timer is left alone.
    TooLittle,
    /// More milk than the jug holds: no write.
    OverCapacity,
    /// No calibration on this DE1 (or its serial isn't known yet).
    NotCalibrated,
    /// The steam flow set is outside the calibrated ones (or not known).
    FlowNotCalibrated,
    /// Computed while the DE1 isn't idle: set after this one.
    Waiting,
    /// The steam time is set from the milk weight.
    Set,
    /// The steam time was typed over: manual until the next milk weigh.
    Manual,
}

/// The Steam card's "from milk weight" state ([`Event::SteamFromMilk`]).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamMilkView {
    pub status: SteamMilkStatus,
    /// The milk weighed now, grams.
    pub milk_g: Option<f32>,
    /// The steam time for it, whole seconds.
    pub seconds: Option<f32>,
    /// The steam flow set, ml/s, when known.
    pub flow_ml_s: Option<f32>,
    /// The time set from milk on the DE1, seconds.
    pub applied_s: Option<f32>,
    /// The milk it was set for, grams.
    pub applied_milk_g: Option<f32>,
    /// When it was set, core ms: "set for 142 g, 12 min ago".
    #[typeshare(serialized_as = "Option<I64>")]
    pub applied_at_ms: Option<u64>,
}

impl SteamMilkView {
    /// Nothing on the scales and nothing set: what the card shows before any
    /// event.
    fn none() -> Self {
        Self {
            status: SteamMilkStatus::NoMilk,
            milk_g: None,
            seconds: None,
            flow_ml_s: None,
            applied_s: None,
            applied_milk_g: None,
            applied_at_ms: None,
        }
    }
}

/// The time set from milk.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Applied {
    seconds: f32,
    milk_g: f32,
    at: Duration,
    serial: Option<u32>,
}

/// A steam session's facts at its start, for its stop record.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SteamStart {
    milk_g: Option<f32>,
    flow_ml_s: Option<f32>,
    timeout_s: Option<f32>,
    from_milk: bool,
}

/// The tracker (see the module docs). User data: it survives
/// [`CremaCore::reset`] except for the DE1's serial.
#[derive(Debug)]
pub(crate) struct SteamFromMilk {
    enabled: bool,
    doc: SteamCalibrationDoc,
    serial: Option<u32>,
    /// The steam flow Crema last set or read, ml/s.
    flow_ml_s: Option<f32>,
    applied: Option<Applied>,
    /// Typed over: manual until the next weigh.
    manual: bool,
    /// The last steady milk weigh, grams, and when.
    last_weigh: Option<(f32, Duration)>,
    /// A new weigh's eco lift waits for an idle DE1.
    lift_owed: bool,
    /// When each scale's milk last went steady.
    steady_at: [Option<Duration>; 2],
    last_view: Option<SteamMilkView>,
    /// The open steam session's stop, as last seen before it closed.
    steam_stop: Option<StopCause>,
    steam_start: Option<SteamStart>,
}

impl Default for SteamFromMilk {
    fn default() -> Self {
        Self {
            enabled: true,
            doc: SteamCalibrationDoc::default(),
            serial: None,
            flow_ml_s: None,
            applied: None,
            manual: false,
            last_weigh: None,
            lift_owed: false,
            steady_at: [None, None],
            last_view: None,
            steam_stop: None,
            steam_start: None,
        }
    }
}

impl SteamFromMilk {
    /// The steam timeout the packet carries in place of the user's, seconds.
    pub(crate) fn override_s(&self) -> Option<f32> {
        self.applied.map(|a| a.seconds)
    }

    /// The link went: its serial (and so its calibration) with it, and a
    /// steam session's stop with its session.
    pub(crate) fn link_lost(&mut self) {
        self.serial = None;
        self.steam_stop = None;
        self.steam_start = None;
        self.last_view = None;
    }

    fn calibration(&self) -> SteamCalibration {
        self.serial
            .map(|s| self.doc.calibration(s))
            .unwrap_or_default()
    }
}

/// Seconds the way the DE1 holds them: whole.
fn whole(seconds: f32) -> f32 {
    seconds.round()
}

impl CremaCore {
    /// The steam timeout the packet carries: the time set from milk, else the
    /// user's.
    pub(crate) fn effective_steam_timeout(&self, user_s: f32) -> f32 {
        self.steam_milk.override_s().unwrap_or(user_s)
    }

    /// The shell set its steam / hot-water targets: is the steam time typed
    /// over? Returns the user's time to keep. An echo of the time set from
    /// milk keeps the user's own; another time is an edit, and the card is
    /// manual until the next weigh.
    pub(crate) fn steam_milk_user_timeout(&mut self, incoming_s: f32) -> f32 {
        let prev = self
            .user_session
            .steam_hotwater_targets
            .as_ref()
            .map(|t| t.steam_timeout_s);
        let Some(applied) = self.steam_milk.applied else {
            return incoming_s;
        };
        let differs = |a: f32, b: f32| (a - b).abs() >= 0.5;
        if !differs(incoming_s, applied.seconds) {
            return prev.unwrap_or(incoming_s);
        }
        if prev.is_some_and(|p| differs(incoming_s, p)) {
            self.steam_milk.applied = None;
            self.steam_milk.manual = true;
        }
        incoming_s
    }

    /// The steam flow Crema set or read, ml/s.
    pub(crate) fn steam_milk_flow(&mut self, flow_ml_s: f32) {
        if flow_ml_s.is_finite() && flow_ml_s > 0.0 {
            self.steam_milk.flow_ml_s = Some(flow_ml_s);
        }
    }

    /// The DE1 reported its serial: its calibration applies. Another
    /// machine's time set from milk isn't this one's.
    pub(crate) fn steam_milk_serial(&mut self, serial: u32) {
        self.steam_milk.serial = Some(serial);
        if self
            .steam_milk
            .applied
            .is_some_and(|a| a.serial.is_some_and(|s| s != serial))
        {
            self.steam_milk.applied = None;
        }
    }

    /// The packet can take a steam-timeout change now: the DE1 is `Idle`,
    /// and a write goes out on this call.
    fn steam_milk_can_write(&self) -> bool {
        !self.read_only
            && self.link.settled
            && !self.firmware_locks_writes()
            && self.user_session.steam_hotwater_targets.is_some()
            && self
                .last_state
                .is_some_and(|s| s.state == MachineState::Idle)
    }

    /// The milk to steam: a step's measure first, then the scale whose milk
    /// went steady last.
    fn steam_milk_weigh(&mut self) -> Option<MilkWeigh> {
        let now = self.clock;
        let weighs = [
            self.vessel_cup.milk_weigh(now, &self.containers),
            self.vessel_dose.milk_weigh(now, &self.containers),
        ];
        for (i, w) in weighs.iter().enumerate() {
            let steady = w.is_some_and(|w| w.steady);
            match (steady, self.steam_milk.steady_at[i]) {
                (true, None) => self.steam_milk.steady_at[i] = Some(now),
                (false, Some(_)) => self.steam_milk.steady_at[i] = None,
                _ => {}
            }
        }
        if let Some(w) = weighs.iter().flatten().find(|w| w.step) {
            return Some(*w);
        }
        let [cup, dose] = weighs;
        match (cup, dose) {
            (Some(c), Some(d)) => {
                let [c_at, d_at] = self.steam_milk.steady_at;
                Some(if d_at > c_at { d } else { c })
            }
            (c, d) => c.or(d),
        }
    }

    /// Run the tracker (see the module docs) after anything it reads changed:
    /// a scale reading, a state report, the targets, the flow, the
    /// calibration, the serial or the switch.
    pub(crate) fn steam_milk_update(&mut self, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        let now = self.clock;
        let can_write = self.steam_milk_can_write();
        let steam_off = self
            .user_session
            .steam_hotwater_targets
            .as_ref()
            .is_some_and(|t| t.steam_temp_c <= 0.0);
        let weigh = self.steam_milk_weigh();
        let flow = self.steam_milk.flow_ml_s;
        let mut milk_g = None;
        let mut seconds = None;
        let before = self.steam_milk.override_s();
        let status = if !self.steam_milk.enabled {
            if can_write {
                // The user's own time goes back on.
                self.steam_milk.applied = None;
            }
            SteamMilkStatus::Off
        } else if steam_off {
            self.steam_milk.lift_owed = false;
            SteamMilkStatus::SteamOff
        } else if let Some(w) = weigh {
            milk_g = Some(w.milk_g);
            self.steam_milk_on_weigh(w, flow, can_write, &mut seconds)
        } else {
            // The jug went before the DE1 was idle: no lift owed for it.
            self.steam_milk.lift_owed = false;
            SteamMilkStatus::NoMilk
        };
        // The eco lift: a new weigh's, on an idle DE1 with steam on (A9).
        if self.steam_milk.lift_owed && can_write && !steam_off && self.steam_milk.enabled {
            self.steam_milk.lift_owed = false;
            for event in self.steam.on_activity(now) {
                self.map_steam_event(event, out);
            }
        }
        // A new time (or the user's back) goes out now, on the idle DE1: the
        // tracker changes it only when it can write.
        if self.steam_milk.override_s() != before {
            debug_assert!(can_write, "a steam-timeout change only while idle");
            self.drive_shot_settings(out, false);
        }
        let applied = self.steam_milk.applied;
        let view = SteamMilkView {
            status,
            milk_g,
            seconds,
            flow_ml_s: flow,
            applied_s: applied.map(|a| a.seconds),
            applied_milk_g: applied.map(|a| a.milk_g),
            applied_at_ms: applied.map(|a| crate::duration_to_ms(a.at)),
        };
        let v = self
            .steam_milk
            .last_view
            .clone()
            .unwrap_or_else(SteamMilkView::none);
        let milk_moved = match (v.milk_g, view.milk_g) {
            (Some(a), Some(b)) => (a - b).abs() >= 1.0,
            (a, b) => a.is_some() != b.is_some(),
        };
        let moved = milk_moved
            || v.status != view.status
            || v.seconds != view.seconds
            || v.flow_ml_s != view.flow_ml_s
            || v.applied_s != view.applied_s
            || v.applied_at_ms != view.applied_at_ms;
        if moved {
            self.steam_milk.last_view = Some(view.clone());
            out.events.push(Event::SteamFromMilk { view });
        }
    }

    /// A milk weigh: compute, and set the time while idle.
    fn steam_milk_on_weigh(
        &mut self,
        w: MilkWeigh,
        flow: Option<f32>,
        can_write: bool,
        seconds: &mut Option<f32>,
    ) -> SteamMilkStatus {
        if !w.steady {
            return SteamMilkStatus::Weighing;
        }
        let now = self.clock;
        let t = &mut self.steam_milk;
        let new_weigh = t
            .last_weigh
            .is_none_or(|(g, _)| (w.milk_g - g).abs() >= NEW_WEIGH_G);
        t.last_weigh = Some((w.milk_g, now));
        if new_weigh {
            // The next milk weigh ends a typed-over time.
            t.manual = false;
            if w.milk_g >= MILK_MIN_G {
                t.lift_owed = true;
            }
        }
        if w.capacity_g.is_some_and(|c| w.milk_g > c) {
            return SteamMilkStatus::OverCapacity;
        }
        let Some(flow) = flow else {
            return SteamMilkStatus::FlowNotCalibrated;
        };
        let computed = steam_seconds(w.milk_g, flow, DEFAULT_FINISH_C, &t.calibration());
        let s = match computed {
            Ok(s) => whole(s),
            Err(SteamCalcError::TooLittle) => return SteamMilkStatus::TooLittle,
            Err(SteamCalcError::NotCalibrated) => return SteamMilkStatus::NotCalibrated,
            Err(SteamCalcError::OutOfRange) => return SteamMilkStatus::FlowNotCalibrated,
        };
        *seconds = Some(s);
        if t.manual {
            return SteamMilkStatus::Manual;
        }
        if t.applied.is_some_and(|a| a.seconds == s) {
            return SteamMilkStatus::Set;
        }
        if !can_write {
            return SteamMilkStatus::Waiting;
        }
        t.applied = Some(Applied {
            seconds: s,
            milk_g: w.milk_g,
            at: now,
            serial: t.serial,
        });
        SteamMilkStatus::Set
    }

    /// Before a state report moves the session: an open steam session's
    /// stop, for its record.
    pub(crate) fn steam_milk_note_stop(&mut self) {
        if let Some(session) = self.session.filter(|s| s.mode == ActiveMode::Steam) {
            self.steam_milk.steam_stop = match session.stop {
                StopState::Owed { cause, .. }
                | StopState::Honoured {
                    cause: Some(cause), ..
                } => Some(cause),
                StopState::Armed | StopState::Honoured { cause: None } => None,
            };
        }
    }

    /// A steam session started: what its stop record needs.
    pub(crate) fn steam_milk_started(&mut self) {
        let now = self.clock;
        let t = &self.steam_milk;
        let milk_g = t
            .last_weigh
            .filter(|&(_, at)| now.saturating_sub(at) <= WEIGH_FRESH)
            .map(|(g, _)| g);
        let timeout_s = self
            .steam_hotwater_settings
            .as_ref()
            .map(|p| p.steam_timeout_s);
        let start = SteamStart {
            milk_g: t.applied.map(|a| a.milk_g).or(milk_g),
            flow_ml_s: t.flow_ml_s,
            timeout_s,
            from_milk: t.applied.is_some(),
        };
        self.steam_milk.steam_stop = None;
        self.steam_milk.steam_start = Some(start);
    }

    /// A steam session ended after `steaming` of flowing steam: record the
    /// stop (A11).
    pub(crate) fn steam_milk_completed(&mut self, steaming: Duration, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        let start = self.steam_milk.steam_start.take();
        let cause = self.steam_milk.steam_stop.take();
        let steaming_s = steaming.as_secs_f32();
        let timeout_s = start.and_then(|s| s.timeout_s);
        let by = if timeout_s.is_some_and(|t| t > 0.0 && steaming_s >= t - TIMER_SLACK_S) {
            SteamStopBy::Timer
        } else {
            match cause {
                Some(StopCause::Auto(StopReason::MilkTemperature)) => SteamStopBy::Probe,
                Some(_) => SteamStopBy::App,
                None => SteamStopBy::Machine,
            }
        };
        let record = SteamStopRecord {
            at_ms: i64::try_from(self.wall_ms_at(self.clock)).unwrap_or(0),
            steaming_s,
            milk_g: start.and_then(|s| s.milk_g),
            flow_ml_s: start.and_then(|s| s.flow_ml_s),
            timeout_s,
            from_milk: start.is_some_and(|s| s.from_milk),
            by,
        };
        if let Some(serial) = self.steam_milk.serial {
            self.steam_milk.doc.record_stop(serial, record.clone());
            out.events.push(Event::SteamCalibrationChanged);
        }
        out.events.push(Event::SteamStopRecorded { record });
    }

    // ── The shells' API ──────────────────────────────────────────────────

    /// Turn "Steam from milk weight" on or off (on by default; inert without
    /// a calibration). Off restores the user's own steam time, on the idle
    /// rule.
    pub fn set_steam_from_milk(&mut self, enabled: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.steam_milk.enabled = enabled;
        self.steam_milk_update(&mut out);
        out
    }

    /// The Steam card's "from milk weight" state now (the last
    /// [`Event::SteamFromMilk`]; no milk and nothing set before the first).
    #[must_use]
    pub fn steam_from_milk_view(&self) -> SteamMilkView {
        self.steam_milk
            .last_view
            .clone()
            .unwrap_or_else(SteamMilkView::none)
    }

    /// [`steam_from_milk_view`](Self::steam_from_milk_view) as JSON.
    #[must_use]
    pub fn steam_from_milk_view_json(&self) -> String {
        serde_json::to_string(&self.steam_from_milk_view()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Every DE1's steam calibration and stops, the device-local blob the
    /// shell saves on each [`Event::SteamCalibrationChanged`] and loads at
    /// start-up with
    /// [`load_steam_calibration_json`](Self::load_steam_calibration_json).
    #[must_use]
    pub fn steam_calibration_json(&self) -> String {
        self.steam_milk.doc.to_json()
    }

    /// Load the blob (`None` when nothing is stored); an unparsable one loads
    /// empty.
    pub fn load_steam_calibration_json(&mut self, json: Option<&str>) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.steam_milk.doc = SteamCalibrationDoc::load_json(json);
        self.steam_milk_update(&mut out);
        out
    }

    /// The connected DE1's calibration (empty before its serial is read).
    #[must_use]
    pub fn steam_calibration(&self) -> SteamCalibration {
        self.steam_milk.calibration()
    }

    /// [`steam_calibration`](Self::steam_calibration) as JSON.
    #[must_use]
    pub fn steam_calibration_points_json(&self) -> String {
        serde_json::to_string(&self.steam_calibration()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Add a point to the connected DE1's calibration: a guided one, a typed
    /// one, or a learned one the user accepted from a stop.
    ///
    /// # Errors
    /// "No DE1" before its serial is read, "Not a usable point" when its
    /// numbers can't make an estimate, and "Calibrated at four flows
    /// already" at a fifth flow.
    pub fn add_steam_calibration_point(
        &mut self,
        point: CalibrationPoint,
    ) -> Result<CoreOutput, String> {
        let serial = self.steam_milk.serial.ok_or("No DE1")?;
        self.steam_milk
            .doc
            .machine_mut(serial)
            .calibration
            .add(point)
            .map_err(|e| match e {
                AddPointError::Invalid => "Not a usable point".to_owned(),
                AddPointError::TooManyFlows => "Calibrated at four flows already".to_owned(),
            })?;
        let mut out = CoreOutput::default();
        out.events.push(Event::SteamCalibrationChanged);
        self.steam_milk_update(&mut out);
        Ok(out)
    }

    /// [`add_steam_calibration_point`](Self::add_steam_calibration_point)
    /// from a `CalibrationPoint` JSON.
    ///
    /// # Errors
    /// The parse error, or the point's refusal.
    pub fn add_steam_calibration_point_json(&mut self, json: &str) -> Result<CoreOutput, String> {
        let point: CalibrationPoint = serde_json::from_str(json).map_err(|e| e.to_string())?;
        self.add_steam_calibration_point(point)
    }

    /// Remove the connected DE1's points made at `at_ms`.
    pub fn remove_steam_calibration_point(&mut self, at_ms: i64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.steam_milk.serial else {
            return out;
        };
        if self
            .steam_milk
            .doc
            .machine_mut(serial)
            .calibration
            .remove(at_ms)
        {
            out.events.push(Event::SteamCalibrationChanged);
            self.steam_milk_update(&mut out);
        }
        out
    }
}
