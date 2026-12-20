//! What the running Steam card and the calibration sheet do to the steam
//! timer (#848; milk design decisions 15–17, A12, A13).
//!
//! - **−5 s** is a stop request, never a write: Crema asks the DE1 to stop
//!   that much before its timer, counted in flowing steam. The DE1's timer
//!   stays the stop behind it: the request goes with the link, or when the
//!   steam is paused and resumed at the machine, and the steam then runs its
//!   full time. It is there only where an app stop is known to end steam (no
//!   Group Head Controller, and that has been read, P7) and with the DE1's
//!   timer known ([`CremaCore::known_steam_timeout`]). With a milk probe in
//!   charge its stop comes 5 s sooner too ([`crate::milk_probe`]).
//! - **Top up 5 s** stands in for the steam time once a steam has ended, for a
//!   minute. The user starts the steam as usual; after it, or when the minute
//!   is over, their own time (or the milk's) comes back.
//! - **The calibration timer** is the longest steam time, 120 s, while the
//!   calibration sheet is open, so the DE1 doesn't stop before the user does.
//!   It ends by itself if the sheet is forgotten, and with a disconnect: the
//!   next machine is asked again. A dropped link keeps it.
//!
//! Both times go out in the one packet path, on its idle rule (I31,
//! [`crate::packet_sync`]): never mid-steam. Neither is the user's steam time,
//! nor the one set from milk ([`crate::steam_milk`]); both are kept. A steam
//! that runs on one counts for no recipe step.

use std::time::Duration;

use de1_domain::session::ActiveMode;
use de1_domain::stop::StopState;
use de1_domain::{CalibrationPoint, DEFAULT_FINISH_C, STEAM_TIME_MAX_S, steam_time};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::{CoreOutput, CremaCore};

/// What one tap of −5 s takes off, seconds.
const SOONER_S: f32 = 5.0;
/// The top-up's steam time, seconds.
const TOP_UP_S: f32 = 5.0;
/// How long a top-up is offered after a steam, and how long one asked for
/// waits for its steam.
const TOP_UP_FOR: Duration = Duration::from_secs(60);
/// How long the calibration timer stays with no steam: the heater can take
/// 9 minutes to warm.
const CALIBRATING_FOR: Duration = Duration::from_secs(15 * 60);

/// Where "Top up 5 s" stands.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamTopUp {
    /// A steam has just ended: the button shows.
    Offered,
    /// Asked for; the DE1 doesn't hold the 5 s yet.
    Waiting,
    /// The DE1 holds the 5 s: "Set to 5 s".
    Set,
}

/// Where the calibration sheet's 120 s timer stands.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamCalibrating {
    /// The DE1 doesn't hold the 120 s yet.
    Waiting,
    /// The DE1 holds the 120 s.
    Set,
}

/// The steam running now.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamRunView {
    /// When it stops, seconds of flowing steam: the DE1's timer, or the
    /// earlier stop −5 s asked for. `None` with the timer not known.
    pub stops_at_s: Option<f32>,
    /// The milk it steams, grams, from a fresh weigh.
    pub milk_g: Option<f32>,
    /// An app stop ends steam on this DE1: −5 s, Stop and Purge may show.
    /// `false` on a group-head DE1, and until that is read (P7): "Stop at the
    /// group head".
    pub app_stop: bool,
    /// [`CremaCore::steam_stop_sooner`] would act now.
    pub can_stop_sooner: bool,
    /// The steam has ended and the wand puffs until it is purged.
    pub puffing: bool,
}

/// A top-up, with when it lapses.
#[derive(Debug, Clone, Copy, PartialEq)]
enum TopUp {
    Offered(Duration),
    Asked(Duration),
}

/// The steam card's own timers, kept by [`crate::steam_milk`]'s tracker.
#[derive(Debug, Default)]
pub(crate) struct SteamTimers {
    /// The calibration sheet is open: since when, or since the last steam.
    calibrating: Option<Duration>,
    top_up: Option<TopUp>,
    /// The stop −5 s asked for, seconds of flowing steam.
    sooner: Option<f32>,
}

impl SteamTimers {
    /// The link went. The sheet is the app's and stays open; a top-up was for
    /// the milk just steamed on that DE1, and −5 s for the steam it ran: what
    /// steams after a drop may be another one.
    pub(crate) fn new_link(&mut self) {
        self.top_up = None;
        self.sooner = None;
    }

    /// [`CremaCore::reset`]: the next DE1 gets no calibration timer it wasn't
    /// asked for. A shell with the sheet still open asks again.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// A steam stopped at the machine flows again: to the DE1's own timer.
    pub(crate) fn resumed(&mut self) {
        self.sooner = None;
    }

    /// The time standing in for the user's or the milk's, seconds.
    pub(crate) fn stand_in_s(&self) -> Option<f32> {
        match self.top_up {
            _ if self.calibrating.is_some() => Some(STEAM_TIME_MAX_S),
            Some(TopUp::Asked(_)) => Some(TOP_UP_S),
            _ => None,
        }
    }

    /// The calibration sheet is open.
    pub(crate) fn is_calibrating(&self) -> bool {
        self.calibrating.is_some()
    }

    /// The next steam is a top-up.
    pub(crate) fn topping_up(&self) -> bool {
        matches!(self.top_up, Some(TopUp::Asked(_)))
    }

    /// The user typed a steam time, or turned steam off: no top-up.
    pub(crate) fn drop_top_up(&mut self) {
        self.top_up = None;
    }

    /// A steam started.
    pub(crate) fn started(&mut self) {
        self.sooner = None;
        // The offer was for the steam before this one.
        if matches!(self.top_up, Some(TopUp::Offered(_))) {
            self.top_up = None;
        }
    }

    /// A steam ended at `now`; `flowed` when any steam came.
    pub(crate) fn ended(&mut self, flowed: bool, now: Duration) {
        self.sooner = None;
        if self.calibrating.is_some() {
            self.calibrating = Some(now);
        } else if flowed {
            self.top_up = Some(TopUp::Offered(now + TOP_UP_FOR));
        }
    }

    /// Let go of what has lapsed by `now`; whether anything did.
    fn expire(&mut self, now: Duration) -> bool {
        let sheet = self
            .calibrating
            .is_some_and(|since| now.saturating_sub(since) >= CALIBRATING_FOR);
        let top_up = matches!(
            self.top_up,
            Some(TopUp::Offered(until) | TopUp::Asked(until)) if now >= until
        );
        if sheet {
            self.calibrating = None;
        }
        if top_up {
            self.top_up = None;
        }
        sheet || top_up
    }
}

impl CremaCore {
    /// −5 s on the running Steam card: Crema asks the DE1 to stop 5 s sooner,
    /// each tap another 5 s; with less than that left, now. Never a write to
    /// the timer. Nothing happens unless
    /// [`SteamRunView::can_stop_sooner`].
    pub fn steam_stop_sooner(&mut self) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("steam_stop_sooner") {
            return out;
        }
        let mut out = CoreOutput::default();
        let Some(stops_at) = self.steam_sooner_from() else {
            return out;
        };
        self.idle_sleep.note_activity();
        self.power_attended();
        self.steam_milk.timers.sooner = Some((stops_at - SOONER_S).max(0.0));
        self.steam_stop_when_due(self.clock, &mut out);
        self.milk_stop_sooner(Duration::from_secs_f32(SOONER_S), self.clock, &mut out);
        self.steam_milk_update(&mut out);
        out
    }

    /// "Top up 5 s", while it is [offered](SteamTopUp::Offered): the next
    /// steam runs 5 s. It is set once the DE1 is idle.
    pub fn steam_top_up(&mut self) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("steam_top_up") {
            return out;
        }
        let mut out = CoreOutput::default();
        let timers = &mut self.steam_milk.timers;
        if self.read_only || !matches!(timers.top_up, Some(TopUp::Offered(_))) {
            return out;
        }
        timers.top_up = Some(TopUp::Asked(self.clock + TOP_UP_FOR));
        self.idle_sleep.note_activity();
        self.power_attended();
        self.drive_shot_settings(&mut out, false);
        self.steam_milk_update(&mut out);
        out
    }

    /// The steam calibration sheet opened or closed. While it is open the
    /// DE1's timer is at 120 s, so it doesn't stop before the user does;
    /// closed, their own time comes back. Both go out once the DE1 is idle.
    /// Forgotten, it ends 15 minutes after it opened or its last steam ended.
    pub fn set_steam_calibrating(&mut self, open: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.read_only {
            return out;
        }
        let timers = &mut self.steam_milk.timers;
        timers.calibrating = open.then_some(self.clock);
        if open {
            timers.top_up = None;
        }
        // No probe stops a calibration steam.
        self.milk_update(&mut out);
        self.drive_shot_settings(&mut out, false);
        self.steam_milk_update(&mut out);
        out
    }

    /// The seconds `milk_g` grams would steam for with `point` added to the
    /// connected DE1's calibration, at that point's flow: the calibration
    /// sheet's "so 142 g would steam for 34 s". `None` when the point, or the
    /// milk, gives no time.
    #[must_use]
    pub fn steam_calibration_preview(&self, point: CalibrationPoint, milk_g: f32) -> Option<f32> {
        let flow_ml_s = point.flow_ml_s;
        let mut set = self.steam_calibration();
        set.add(point).ok()?;
        steam_time(milk_g, flow_ml_s, DEFAULT_FINISH_C, &set)
            .ok()
            .map(|t| t.seconds.round())
    }

    /// [`steam_calibration_preview`](Self::steam_calibration_preview) from a
    /// `CalibrationPoint` JSON; `None` for one that doesn't parse.
    #[must_use]
    pub fn steam_calibration_preview_json(&self, point_json: &str, milk_g: f32) -> Option<f32> {
        self.steam_calibration_preview(serde_json::from_str(point_json).ok()?, milk_g)
    }

    /// When the steam running now stops, seconds of flowing steam.
    fn steam_stops_at_s(&self) -> Option<f32> {
        self.steam_milk
            .timers
            .sooner
            .or_else(|| self.known_steam_timeout())
    }

    /// What −5 s takes 5 s off now; `None` while it isn't there. With the
    /// DE1's timer in doubt it isn't: 5 s off a wrong one could stop at once.
    fn steam_sooner_from(&self) -> Option<f32> {
        self.can_stop_steam_sooner()
            .then(|| self.steam_stops_at_s())?
    }

    /// A steam runs that Crema may stop and hasn't: not a mirror's, not on a
    /// DE1 whose steam an app stop isn't known to end (P7), and on a link that
    /// has said what the DE1 does.
    fn can_stop_steam_sooner(&self) -> bool {
        !self.read_only
            && self.link.state_seen
            && self.app_stops_steam()
            && self
                .session
                .is_some_and(|s| s.mode == ActiveMode::Steam && s.stop == StopState::Armed)
            && self.steam.steaming_elapsed(self.clock).is_some()
    }

    /// Send the stop −5 s asked for once that much steam has flowed. The
    /// supervisor owns it from there ([`crate::stop_control`]).
    pub(crate) fn steam_stop_when_due(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(at_s) = self.steam_milk.timers.sooner else {
            return;
        };
        if self.can_stop_steam_sooner()
            && self
                .steam
                .steaming_elapsed(now)
                .is_some_and(|flowed| flowed.as_secs_f32() >= at_s)
        {
            self.user_stop(now, out);
            self.steam_milk_update(out);
        }
    }

    /// Let a forgotten calibration sheet or top-up go, never mid-steam. The
    /// tick's own drive writes the user's time back.
    pub(crate) fn expire_steam_timers(&mut self, out: &mut CoreOutput) {
        if !self.steam.is_session_in_progress() && self.steam_milk.timers.expire(self.clock) {
            self.steam_milk_update(out);
        }
    }

    /// The steam running now, for the view.
    pub(crate) fn steam_run_view(&self) -> Option<SteamRunView> {
        self.steam.is_session_in_progress().then(|| SteamRunView {
            stops_at_s: self.steam_stops_at_s(),
            milk_g: self.steam_milk.steam_milk_g(),
            app_stop: self.app_stops_steam(),
            can_stop_sooner: self.steam_sooner_from().is_some(),
            puffing: self.steam.is_puffing(),
        })
    }

    /// The top-up and the calibration timer, for the view.
    pub(crate) fn steam_timers_view(&self) -> (Option<SteamTopUp>, Option<SteamCalibrating>) {
        let timers = &self.steam_milk.timers;
        let held = timers
            .stand_in_s()
            .is_some_and(|s| self.steam_timeout_held(s));
        let top_up = timers.top_up.map(|t| match t {
            TopUp::Offered(_) => SteamTopUp::Offered,
            TopUp::Asked(_) if held => SteamTopUp::Set,
            TopUp::Asked(_) => SteamTopUp::Waiting,
        });
        let calibrating = timers.calibrating.map(|_| match held {
            true => SteamCalibrating::Set,
            false => SteamCalibrating::Waiting,
        });
        (top_up, calibrating)
    }
}
