//! Steam time from milk weight (SM1, #847; `steam-from-milk-weight.md`
//! "Behaviour rules" and "Where it lives"; A8–A13).
//!
//! The [`SteamFromMilk`] tracker reads the milk on the scales
//! ([`VesselSlot::milk_weigh`](crate::vessel::VesselSlot::milk_weigh)),
//! computes the steam time from this DE1's calibration
//! ([`de1_domain::steam_time`]), and sets the DE1's steam timeout itself:
//!
//! - **Bound to the connected DE1.** Nothing is set until this link's serial
//!   is read; a drop or a teardown forgets the time set, so one machine's
//!   time never reaches another. A DE1 whose serial reads 0 (unreadable)
//!   gets a calibration and stops for this link only, in memory, never
//!   shared. A stop before the serial is held and filed when it arrives.
//! - **Only while idle.** The computed time takes over the packet's steam
//!   timeout only on a call where the DE1 is `Idle` and the packet can go
//!   out now; the packet goes to the idle-only target, so the shell drops it
//!   if the DE1 started steaming while it waited in the queue
//!   ([`crate::packet_sync`]). Mid-steam a new weigh waits ("Set after this
//!   one"): −5 s and Stop are stop requests, never writes (A12). Turning the
//!   feature off restores the user's own time on the same rule.
//! - **Through the one packet path.** The time stands in for the user's
//!   steam timeout in [`CremaCore::drive_shot_settings`]'s packet and its
//!   read-back, so a remote sees it. The user's own time is kept. The
//!   user's edit comes through [`CremaCore::set_steam_time`] and always
//!   wins, an equal time too: the card is manual until the next weigh (a
//!   change of 1 g or more, or the jug lifted and set down again).
//! - **No time, no leftover.** A steady weigh that gives no time (too little,
//!   over capacity, not calibrated) lets go of the time set for the milk
//!   before it, and the user's own goes back on the idle rule; so does a
//!   change to a flow that isn't calibrated. Milk that is still settling, and
//!   a jug lifted, keep it.
//! - **Debounced** to the vessel's 1 s steady rule, and written only when the
//!   whole-second time changes.
//! - **Eco (A9).** A new steady weigh that gives a time from a real
//!   calibration lifts steam eco on an idle DE1 (the eco timer restarts
//!   from it, as for app activity). Never when steam is off (the packet's
//!   target, after the 1–134 °C snap to 0), and never on a weigh that went
//!   stale or gave no time.
//! - **A recipe's Steam step** (#855). While a recipe is armed or running no
//!   time is set from the jug on its own. A pending Steam step's time stands
//!   in instead ([`CremaCore::recipe_steam_time`]), through the same packet
//!   path: by milk, the milk weighed for that step (else its grams) at its
//!   finish; for a time, its seconds. Milk that gives no time (too little,
//!   more than its jug holds, not calibrated) is never steamed for other
//!   milk: the step's own seconds, else the user's time. A time the user
//!   types wins until the next weigh. The person can set the step's grams or
//!   seconds for this cup (#1207). All of that, in the order it came, is one
//!   record on the step of the run ([`de1_domain::SteamInput`]): it goes with
//!   them, and no dropped link touches it. [`SteamStepView`] tells the step's
//!   card which of these it is (#856).
//! - **A new weigh, for a step,** is one of a jug put on the scale, or of milk
//!   that moved by 1 g or more. That is the scale's to say ([`Jug`]): the
//!   same jug still standing there is no new one after the DE1's link, the
//!   scale's or the app was gone.
//! - **Every stop is recorded (A11)** on this DE1's document: how long steam
//!   flowed, the milk (a fresh weigh only), the flow, the timeout the DE1
//!   held and who stopped, from the stop itself: Crema's Stop, its milk
//!   probe, or the machine (its timer or its button; the DE1 reports no
//!   difference). The shells offer a learned point from it, and the points
//!   give the `a + b × grams` fit (#858).
//! - **Brew's note (X52).** [`SteamMilkNote`] says what became of the last
//!   weigh: the time set, once the DE1 holds it, or why none is.
//! - **The card's own timers** (#848): −5 s, Top up 5 s and the calibration
//!   sheet's 120 s are [`crate::steam_timers`]'s. The last two stand in for
//!   the time here, which is kept behind them. The sheet gets the milk on
//!   the scale with the feature off too, and no time from it.
//!
//! The calibration and the stops persist per DE1 (by serial) in one
//! device-local blob, as the warm-up model does:
//! [`steam_calibration_json`](CremaCore::steam_calibration_json),
//! [`load_steam_calibration_json`](CremaCore::load_steam_calibration_json)
//! and [`Event::SteamCalibrationChanged`]. The shells save it in SM2 (#848).

use std::collections::HashMap;
use std::time::Duration;

use de1_domain::session::ActiveMode;
use de1_domain::stop::{StopCause, StopState};
use de1_domain::{
    AddPointError, CalibrationPoint, DEFAULT_FINISH_C, MAX_STOPS, MachineSteam, MilkProbeRecord,
    NEW_WEIGH_G, PendingSteam, RecipeRun, RecipeStep, STEAM_STEP_MIN_S, STEAM_TIME_MAX_S,
    ScaleRole, SteamCalcError, SteamCalibration, SteamCalibrationDoc, SteamRan, SteamSetTo,
    SteamStep, SteamStopBy, SteamStopRecord, SteamTime, SteamTimeModel, SteamTimeSource,
    SteamWeigh, StepKind, StopReason, steam_time, steam_time_needed,
};
use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::milk_probe::TIMER_SLACK_S;
use crate::steam_learn::SteamLearn;
use crate::steam_timers::{SteamCalibrating, SteamRunView, SteamTimers, SteamTopUp};
use crate::vessel::MilkWeigh;
use crate::{CoreOutput, CremaCore, Event};

/// A weigh this old at a steam's start no longer tells its milk.
const WEIGH_FRESH: Duration = Duration::from_secs(300);
/// A jug with less in it than this, grams, is empty: the recipe's milk is
/// still to pour.
const EMPTY_JUG_G: f32 = 10.0;
/// The serial a DE1 reports when it can't read its own (older machines).
const UNREADABLE_SERIAL: u32 = 0;

/// Where steam from milk weight stands, for the Steam card.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamMilkStatus {
    /// "Steam from milk weight" is off.
    Off,
    /// A recipe is armed or running: its Steam step sets the time, and
    /// `seconds` is the one it sets from milk (#855).
    Recipe,
    /// The steam heater is off (0 °C, or 1–134 °C snapped to it): nothing
    /// is computed.
    SteamOff,
    /// No milk on a scale (or the jug is lifted: the last time stays).
    NoMilk,
    /// Milk is on, not steady yet.
    Weighing,
    /// Under [`MILK_MIN_G`](de1_domain::MILK_MIN_G): the user's own time.
    TooLittle,
    /// More milk than the jug holds: the user's own time.
    OverCapacity,
    /// No calibration on this DE1 (or its serial isn't known yet).
    NotCalibrated,
    /// The steam flow set is outside the calibrated ones (or not known).
    FlowNotCalibrated,
    /// Computed, not on the DE1 yet: it isn't idle (set after this one), or
    /// the write is on its way.
    Waiting,
    /// The DE1 holds the steam time set from the milk weight.
    Set,
    /// The steam time was typed over: manual until the next milk weigh.
    Manual,
}

/// Why no steam time is set from the milk on the scale.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamNotSet {
    /// The steam heater is off.
    SteamOff,
    /// Under [`MILK_MIN_G`](de1_domain::MILK_MIN_G).
    TooLittle,
    /// More milk than the jug holds.
    OverCapacity,
    /// No calibration on this DE1.
    NotCalibrated,
    /// The steam flow set is outside the calibrated ones (or not known).
    FlowNotCalibrated,
}

/// What became of the last milk weigh: Brew's "Steam set · 34 s", or "Steam
/// time not set" and why (X52). It stays when the jug is lifted and goes when
/// a steam or a shot starts, or a time is typed.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamMilkNote {
    /// The milk weighed, grams.
    pub milk_g: f32,
    /// The jug it was weighed in.
    pub container_id: String,
    /// The time set, seconds; `None` with `not_set`.
    pub seconds: Option<f32>,
    /// What the milk needs, seconds, when that is over the 120 s set.
    pub needed_s: Option<f32>,
    pub not_set: Option<SteamNotSet>,
}

/// A recipe's Steam step's time, and why its milk sets none.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamStepTime {
    /// What it steams for, whole seconds; `None` when that is the machine's
    /// and Crema has no steam time yet.
    pub seconds: Option<f32>,
    pub source: SteamTimeSource,
    /// Why the milk of a step by milk sets no time. `None` too while no DE1
    /// has said which one it is.
    pub not_set: Option<SteamNotSet>,
    /// What the milk needs, whole seconds, when that is over the 120 s set.
    pub needed_s: Option<f32>,
    /// The finish the milk is timed for, °C: the step's, else its milk's.
    pub finish_c: f32,
    /// In a recipe's editor: the connected milk probe would stop this step at
    /// `finish_c`, with the DE1's timer behind it at these whole seconds. A
    /// pending step's is [`MilkProbeView::timer_s`](crate::MilkProbeView).
    #[serde(default)]
    pub backstop_s: Option<f32>,
}

/// The run's pending Steam step, for its card: the first one still to do,
/// even before the shot.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamStepView {
    pub step_id: String,
    /// The milk weighed for it, grams. It stays when the jug is lifted.
    pub milk_g: Option<f32>,
    /// The jug it was weighed in.
    pub container_id: Option<String>,
    /// The grams the person set for this cup, in the step's place. They stay
    /// the target once milk is weighed.
    #[serde(default)]
    pub set_milk_g: Option<f32>,
    /// The seconds the person set for this cup, while they are the time.
    #[serde(default)]
    pub set_s: Option<f32>,
    pub time: SteamStepTime,
    /// The DE1 holds that time.
    pub on_de1: bool,
}

/// The Steam card's "from milk weight" state ([`Event::SteamFromMilk`]).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamMilkView {
    pub status: SteamMilkStatus,
    /// The milk weighed now, grams.
    pub milk_g: Option<f32>,
    /// The jug it is in.
    pub container_id: Option<String>,
    /// The steam time for it, whole seconds.
    pub seconds: Option<f32>,
    /// What the milk needs, whole seconds, when that is over the 120 s the
    /// time stops at: "520 g milk needs 125 s".
    pub needed_s: Option<f32>,
    /// What gave it, when there is one.
    #[serde(default)]
    pub model: Option<SteamTimeModel>,
    /// The steam flow set, ml/s, when known.
    pub flow_ml_s: Option<f32>,
    /// The time set from milk on the DE1, seconds.
    pub applied_s: Option<f32>,
    /// The milk it was set for, grams.
    pub applied_milk_g: Option<f32>,
    /// When it was set, core ms: "set for 142 g, 12 min ago".
    #[typeshare(serialized_as = "Option<I64>")]
    pub applied_at_ms: Option<u64>,
    /// Brew's note on the last milk weigh.
    pub note: Option<SteamMilkNote>,
    /// The steam running now.
    pub running: Option<SteamRunView>,
    /// "Top up 5 s".
    pub top_up: Option<SteamTopUp>,
    /// The calibration sheet's 120 s timer, while it is open.
    pub calibrating: Option<SteamCalibrating>,
    /// A recipe's pending Steam step (#856).
    pub step: Option<SteamStepView>,
}

impl SteamMilkView {
    /// Nothing on the scales and nothing set: what the card shows before any
    /// event.
    fn none() -> Self {
        Self {
            status: SteamMilkStatus::NoMilk,
            milk_g: None,
            container_id: None,
            seconds: None,
            needed_s: None,
            model: None,
            flow_ml_s: None,
            applied_s: None,
            applied_milk_g: None,
            applied_at_ms: None,
            note: None,
            running: None,
            top_up: None,
            calibrating: None,
            step: None,
        }
    }
}

/// The time set from milk.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Applied {
    seconds: f32,
    milk_g: f32,
    /// The steam flow it was worked out for, ml/s.
    flow_ml_s: f32,
    at: Duration,
    /// The DE1 took it. A change to the backstop behind it
    /// ([`crate::milk_probe`]) that the DE1 then refuses doesn't undo that.
    landed: bool,
}

/// The milk jug on the scales, as a recipe's steps see it. The DE1's link has
/// no part in it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Jug {
    /// No scale has told: since the start, or since the link of the scale it
    /// stood on went, with this much milk.
    Unknown(Option<(f32, ScaleRole)>),
    /// On `scale`, last steady at `milk_g`.
    Standing { milk_g: f32, scale: ScaleRole },
    /// Lifted off.
    Gone,
}

/// The time a recipe's pending Steam step asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct StepTime {
    /// `None` leaves the machine's.
    seconds: Option<f32>,
    /// What gave it when it's computed from milk (weighed or the step's
    /// grams); `None` for the step's own seconds.
    by_milk: Option<SteamTimeModel>,
    source: SteamTimeSource,
    not_set: Option<SteamNotSet>,
    needed_s: Option<f32>,
}

/// The milk a Steam step by milk steams.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AskMilk {
    grams: f32,
    /// More than its jug holds.
    over_capacity: bool,
    source: SteamTimeSource,
}

/// What a Steam step's time is worked out from.
#[derive(Debug, Clone, PartialEq)]
struct StepAsk {
    /// `None` for a step "for a time".
    milk: Option<AskMilk>,
    finish_c: f32,
    steam_s: Option<f32>,
}

/// A steam session's facts at its start, for its stop record.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct SteamStart {
    milk_g: Option<f32>,
    flow_ml_s: Option<f32>,
    /// The time set from milk then.
    applied_s: Option<f32>,
    /// It is "Top up 5 s".
    pub(crate) topped_up: bool,
    /// [`CremaCore::steam_may_teach`] then.
    pub(crate) may_teach: bool,
    /// The DE1 itself stops it by its milk probe.
    pub(crate) firmware_probe: bool,
}

/// A steam that ended on the link it started on, for [`crate::steam_learn`].
#[derive(Debug)]
pub(crate) struct EndedSteam {
    pub(crate) record: SteamStopRecord,
    /// The stop the supervisor held, `None` for an end at the machine.
    pub(crate) cause: Option<StopCause>,
    /// The steam timeout the DE1 is known to have held, seconds.
    pub(crate) timer_s: Option<f32>,
    pub(crate) start: SteamStart,
}

/// The link an open steam session lost: its DE1 gets the stop, whichever
/// DE1 is connected when the session closes (#848).
#[derive(Debug, Clone, PartialEq)]
struct LostLink {
    serial: Option<u32>,
    link_id: Option<String>,
    /// The steam timeout that DE1 held.
    timeout_s: Option<f32>,
    /// Crema knew it, and wasn't in doubt.
    timeout_known: bool,
}

/// The tracker (see the module docs). The switch and the persisted
/// document are user data and survive [`CremaCore::reset`]; everything
/// bound to the connected DE1 goes with its link.
#[derive(Debug)]
pub(crate) struct SteamFromMilk {
    enabled: bool,
    doc: SteamCalibrationDoc,
    /// This link's DE1 serial, once read.
    serial: Option<u32>,
    /// The shell's id for this link's DE1 (its Bluetooth address), when it
    /// said ([`CremaCore::set_de1_link_id`]).
    link_id: Option<String>,
    /// The calibration and stops of a DE1 whose serial is unreadable, by its
    /// link id: kept for the app session, never persisted (#1095).
    unnamed_by_id: HashMap<String, MachineSteam>,
    /// The same with no link id: this link's only.
    unnamed: MachineSteam,
    /// Stops that ended before their link's serial arrived, with that
    /// link's id: one with an id waits across a drop for its DE1's serial
    /// (#1095); one without is this link's only.
    unfiled: Vec<(Option<String>, SteamStopRecord)>,
    /// The steam flow Crema last set or read, ml/s.
    flow_ml_s: Option<f32>,
    applied: Option<Applied>,
    jug: Jug,
    /// The run whose steps have had the milk that stood there as it was
    /// armed.
    milk_run: Option<String>,
    /// The run's Steam steps changed in a way its checkpoint must hold.
    pub(crate) save_owed: bool,
    /// Typed over: manual until the next weigh.
    manual: bool,
    /// The last steady milk weigh, grams, and when it was last seen.
    last_weigh: Option<(f32, Duration)>,
    /// The jug went since the last weigh: the next steady one is new.
    weigh_gone: bool,
    /// A new weigh's eco lift waits for an idle DE1.
    lift_owed: bool,
    /// When each scale's milk last went steady.
    steady_at: [Option<Duration>; 2],
    last_view: Option<SteamMilkView>,
    note: Option<SteamMilkNote>,
    /// The last weigh has no note yet.
    note_due: bool,
    /// The note for a time still on its way to the DE1, so a jug lifted
    /// before it lands gets one.
    note_next: Option<SteamMilkNote>,
    /// −5 s, Top up 5 s and the calibration timer (#848).
    pub(crate) timers: SteamTimers,
    /// "Learn from my stops" (#848).
    pub(crate) learn: SteamLearn,
    /// The open steam session's stop, as last seen before it closed.
    steam_stop: Option<StopCause>,
    steam_start: Option<SteamStart>,
    /// The open steam session's own link, once that dropped.
    steam_link: Option<LostLink>,
}

impl Default for SteamFromMilk {
    fn default() -> Self {
        Self {
            enabled: true,
            doc: SteamCalibrationDoc::default(),
            serial: None,
            link_id: None,
            unnamed_by_id: HashMap::new(),
            unnamed: MachineSteam::default(),
            unfiled: Vec::new(),
            flow_ml_s: None,
            applied: None,
            jug: Jug::Unknown(None),
            milk_run: None,
            save_owed: false,
            manual: false,
            last_weigh: None,
            weigh_gone: false,
            lift_owed: false,
            steady_at: [None, None],
            last_view: None,
            note: None,
            note_due: false,
            note_next: None,
            timers: SteamTimers::default(),
            learn: SteamLearn::default(),
            steam_stop: None,
            steam_start: None,
            steam_link: None,
        }
    }
}

impl SteamFromMilk {
    /// The time a top-up or the calibration sheet holds in place of every
    /// other, seconds (#848).
    pub(crate) fn stand_in_s(&self) -> Option<f32> {
        self.timers.stand_in_s()
    }

    /// The milk the open steam session steams, grams, from a fresh weigh.
    pub(crate) fn steam_milk_g(&self) -> Option<f32> {
        self.steam_start.and_then(|s| s.milk_g)
    }

    /// The steam flow Crema last set or read, ml/s.
    pub(crate) fn steam_flow(&self) -> Option<f32> {
        self.flow_ml_s
    }

    /// The steam timeout the packet carries in place of the user's, seconds.
    pub(crate) fn override_s(&self) -> Option<f32> {
        self.applied.map(|a| a.seconds)
    }

    /// A new link generation (a drop or a teardown): everything bound to the
    /// DE1 goes, so the next link, maybe another machine, starts clean. A
    /// steam session survives a drop, and its facts with it: whose it was,
    /// and the steam timeout that DE1 `held`, if Crema `known` it to.
    pub(crate) fn new_link(&mut self, held: Option<f32>, known: bool) {
        if self.steam_start.is_some() && self.steam_link.is_none() {
            self.steam_link = Some(LostLink {
                serial: self.serial,
                link_id: self.link_id.clone(),
                timeout_s: held,
                timeout_known: known,
            });
        }
        self.serial = None;
        self.link_id = None;
        self.unnamed = MachineSteam::default();
        // A stop with no link id can't be told from another DE1's.
        self.unfiled.retain(|(id, _)| id.is_some());
        self.applied = None;
        self.manual = false;
        self.last_weigh = None;
        self.weigh_gone = false;
        self.lift_owed = false;
        self.steady_at = [None, None];
        self.note = None;
        self.note_due = false;
        self.note_next = None;
        self.timers.new_link();
        self.learn.new_milk();
    }

    /// [`CremaCore::reset`]: a new link, and no steam session either.
    pub(crate) fn link_lost(&mut self) {
        self.new_link(None, false);
        self.timers.reset();
        self.steam_stop = None;
        self.steam_start = None;
        self.steam_link = None;
    }

    /// The stops kept for the DE1 with no readable serial at `id`.
    #[cfg(test)]
    pub(crate) fn stops_by_id(&self, id: &str) -> usize {
        self.unnamed_by_id.get(id).map_or(0, |m| m.stops.len())
    }

    /// The connected DE1's data: by serial, or this link's own for an
    /// unreadable one. `None` before the serial is read.
    pub(crate) fn machine(&self) -> Option<&MachineSteam> {
        match self.serial? {
            UNREADABLE_SERIAL => match &self.link_id {
                Some(id) => self.unnamed_by_id.get(id),
                None => Some(&self.unnamed),
            },
            serial => self.doc.machines.get(&serial.to_string()),
        }
    }

    /// With no steady milk to work it out again: the time set goes when the
    /// flow has moved to one that isn't calibrated, and its note with it.
    fn drop_at_uncalibrated_flow(&mut self) {
        if let Some(a) = self.applied
            && let Some(flow) = self.flow_ml_s.filter(|&f| f != a.flow_ml_s)
            && steam_time(a.milk_g, flow, DEFAULT_FINISH_C, &self.calibration()).is_err()
        {
            self.applied = None;
            self.note = None;
            self.note_next = None;
        }
    }

    /// `milk_g` weighed at `now`, with no scale.
    #[cfg(test)]
    pub(crate) fn weighed_for_test(&mut self, milk_g: f32, now: Duration) {
        let _ = self.note_weigh(milk_g, now);
    }

    /// A steady weigh of `milk_g`, and whether it is a new one: the jug came
    /// back, or the milk moved. A new one ends a typed-over time.
    fn note_weigh(&mut self, milk_g: f32, now: Duration) -> bool {
        let new = self.weigh_gone
            || self
                .last_weigh
                .is_none_or(|(g, _)| (milk_g - g).abs() >= NEW_WEIGH_G);
        self.weigh_gone = false;
        self.last_weigh = Some((milk_g, now));
        if new {
            self.manual = false;
            self.note_due = true;
            self.learn.new_milk();
        }
        new
    }

    /// `role`'s scale went, with whatever stands on it.
    pub(crate) fn scale_lost(&mut self, role: ScaleRole) {
        if let Jug::Standing { milk_g, scale } = self.jug
            && scale == role
        {
            self.jug = Jug::Unknown(Some((milk_g, scale)));
        }
    }

    /// The time a Steam step asks for: the calibrated one for the milk
    /// weighed for it, else for its grams. When that milk gives none (too
    /// little, more than its jug holds, not calibrated) it is never timed
    /// for other milk: the step's own seconds, else the machine's. Never
    /// shorter than a steam that counts for the step.
    fn step_time(&self, step: &StepAsk) -> StepTime {
        #[allow(clippy::cast_precision_loss)] // seconds
        let min_s = STEAM_STEP_MIN_S as f32;
        let held = |s: f32| whole(s.clamp(min_s, STEAM_TIME_MAX_S));
        let by_milk = step
            .milk
            .map(|milk| (milk.source, self.milk_needs(milk, step.finish_c)));
        if let Some((source, Ok(time))) = by_milk {
            return StepTime {
                seconds: Some(held(time.seconds)),
                by_milk: Some(time.model),
                source,
                not_set: None,
                needed_s: Some(whole(time.seconds)).filter(|&s| s > STEAM_TIME_MAX_S),
            };
        }
        let seconds = step.steam_s.filter(|s| s.is_finite() && *s > 0.0);
        StepTime {
            seconds: seconds.map(held),
            by_milk: None,
            source: match seconds {
                Some(_) => SteamTimeSource::Step,
                None => SteamTimeSource::Machine,
            },
            not_set: by_milk.and_then(|(_, time)| time.err().flatten()),
            needed_s: None,
        }
    }

    /// What `milk` needs, before the bounds, or why that isn't known:
    /// `Err(None)` until the DE1 has said which one it is.
    fn milk_needs(&self, milk: AskMilk, finish_c: f32) -> Result<SteamTime, Option<SteamNotSet>> {
        if milk.over_capacity {
            return Err(Some(SteamNotSet::OverCapacity));
        }
        // No flow known is a flow that isn't calibrated.
        let flow = self.flow_ml_s.unwrap_or(f32::NAN);
        steam_time_needed(milk.grams, flow, finish_c, &self.calibration()).map_err(|e| match e {
            SteamCalcError::TooLittle => Some(SteamNotSet::TooLittle),
            _ if self.serial.is_none() => None,
            SteamCalcError::NotCalibrated => Some(SteamNotSet::NotCalibrated),
            SteamCalcError::OutOfRange => Some(SteamNotSet::FlowNotCalibrated),
        })
    }

    fn calibration(&self) -> SteamCalibration {
        self.machine()
            .map(|m| m.calibration.clone())
            .unwrap_or_default()
    }

    /// The connected DE1's data to change, and whether it persists.
    pub(crate) fn machine_mut(&mut self) -> Option<(&mut MachineSteam, bool)> {
        match self.serial? {
            UNREADABLE_SERIAL => Some((
                match &self.link_id {
                    Some(id) => self.unnamed_by_id.entry(id.clone()).or_default(),
                    None => &mut self.unnamed,
                },
                false,
            )),
            serial => Some((self.doc.machine_mut(serial), true)),
        }
    }

    /// File `record` on the connected DE1, or hold it until its serial is
    /// read. Returns whether the persisted document changed.
    fn file_stop(&mut self, record: SteamStopRecord) -> bool {
        match self.machine_mut() {
            Some((machine, persisted)) => {
                machine.record_stop(record);
                persisted
            }
            None => {
                self.hold_stop(self.link_id.clone(), record);
                false
            }
        }
    }

    /// Keep `record` until the serial of the DE1 at `link_id` is read.
    fn hold_stop(&mut self, link_id: Option<String>, record: SteamStopRecord) {
        self.unfiled.push((link_id, record));
        if self.unfiled.len() > MAX_STOPS {
            self.unfiled.remove(0);
        }
    }

    /// File `record` of a steam session whose link dropped on that link's
    /// DE1: by its serial, else its link id. With neither it can't be told
    /// from the connected DE1's, and it goes. Returns as
    /// [`file_stop`](Self::file_stop).
    fn file_stop_of(&mut self, link: LostLink, record: SteamStopRecord) -> bool {
        match (link.serial, link.link_id) {
            (Some(serial), _) if serial != UNREADABLE_SERIAL => {
                self.doc.machine_mut(serial).record_stop(record);
                true
            }
            // That DE1 is back.
            (_, Some(id)) if self.link_id.as_ref() == Some(&id) => self.file_stop(record),
            (Some(_), Some(id)) => {
                self.unnamed_by_id
                    .entry(id)
                    .or_default()
                    .record_stop(record);
                false
            }
            (None, Some(id)) => {
                self.hold_stop(Some(id), record);
                false
            }
            (_, None) => false,
        }
    }

    /// The stop the supervisor held for the steam now ending.
    pub(crate) fn stop_cause(&self) -> Option<StopCause> {
        self.steam_stop
    }

    /// Join what the milk probe measured to the stop that ended at `at_ms`,
    /// on whichever DE1 it was filed: another may be connected by now.
    /// Returns whether the persisted document changed.
    pub(crate) fn attach_probe(&mut self, at_ms: i64, probe: &MilkProbeRecord) -> bool {
        let persisted = self.doc.machines.values_mut().map(|m| (&mut m.stops, true));
        let unnamed = self
            .unnamed_by_id
            .values_mut()
            .chain(std::iter::once(&mut self.unnamed))
            .map(|m| (&mut m.stops, false));
        for (stops, persisted) in persisted.chain(unnamed) {
            if let Some(stop) = newest_bare_stop(stops.iter_mut(), at_ms) {
                stop.milk_probe = Some(probe.clone());
                return persisted;
            }
        }
        if let Some(stop) = newest_bare_stop(self.unfiled.iter_mut().map(|(_, s)| s), at_ms) {
            stop.milk_probe = Some(probe.clone());
        }
        false
    }
}

/// The newest of `stops` that ended at `at_ms` with no probe record yet.
fn newest_bare_stop<'a>(
    stops: impl DoubleEndedIterator<Item = &'a mut SteamStopRecord>,
    at_ms: i64,
) -> Option<&'a mut SteamStopRecord> {
    stops
        .rev()
        .find(|s| s.at_ms == at_ms && s.milk_probe.is_none())
}

/// Seconds the way the DE1 holds them: whole.
fn whole(seconds: f32) -> f32 {
    seconds.round()
}

impl CremaCore {
    /// The steam timeout the packet carries: a top-up's or the calibration
    /// sheet's (#848), else [`own_steam_timeout`](Self::own_steam_timeout).
    pub(crate) fn effective_steam_timeout(&self, user_s: f32) -> f32 {
        self.steam_milk
            .stand_in_s()
            .unwrap_or_else(|| self.own_steam_timeout(user_s))
    }

    /// The steam timeout with no top-up and no calibration sheet: a pending
    /// Steam step's, the time set from milk, else the user's. With a milk
    /// probe that will stop the steam it is the backstop behind it
    /// ([`crate::milk_probe`]): only a time worked out from milk is
    /// stretched, never one somebody chose.
    pub(crate) fn own_steam_timeout(&self, user_s: f32) -> f32 {
        match self.recipe_steam_time() {
            Some(step) if step.by_milk.is_some() => self.milk_backstop(step.seconds, user_s),
            // Never a time set from milk weighed before the recipe.
            Some(step) => self.milk_backstop(None, step.seconds.unwrap_or(user_s)),
            None => self.milk_backstop(self.steam_milk.override_s(), user_s),
        }
    }

    /// The steam time the DE1 gets next was worked out from milk.
    pub(crate) fn steam_time_from_milk(&self) -> bool {
        self.steam_milk.stand_in_s().is_none()
            && match self.recipe_steam_time() {
                Some(step) => step.by_milk.is_some(),
                None => self.steam_milk.override_s().is_some(),
            }
    }

    /// The steam time standing in for the user's, if any.
    pub(crate) fn steam_time_override(&self) -> Option<f32> {
        self.steam_milk
            .stand_in_s()
            .or_else(|| match self.recipe_steam_time() {
                Some(step) => step.seconds,
                None => self.steam_milk.override_s(),
            })
    }

    /// The time a recipe's pending Steam step asks for.
    fn recipe_steam_time(&self) -> Option<StepTime> {
        Some(self.pending_step_time(&self.overlay_steam()?))
    }

    /// [`SteamFromMilk::step_time`], with the machine's time held to the
    /// 120 s cap (A13) where a step's milk gives none: a 0 there, which is
    /// the machine's longest, is the cap too. The user's own time, for a
    /// steam outside the recipe, stays as it is.
    fn step_time(&self, step: &StepAsk) -> StepTime {
        let mut time = self.steam_milk.step_time(step);
        let targets = self.user_session.steam_hotwater_targets.as_ref();
        if let Some(user_s) = targets.map(|t| t.steam_timeout_s)
            && step.milk.is_some()
            && time.seconds.is_none()
            && !(user_s.round() >= 1.0 && user_s <= STEAM_TIME_MAX_S)
        {
            time.seconds = Some(STEAM_TIME_MAX_S);
        }
        time
    }

    /// The time `pending` asks for: the newest of what sets it wins. Seconds
    /// set for this cup hold until milk is weighed that gives a time.
    fn pending_step_time(&self, pending: &PendingSteam) -> StepTime {
        let input = &pending.input;
        if input.typed_over() {
            return StepTime {
                seconds: None,
                by_milk: None,
                source: SteamTimeSource::Machine,
                not_set: None,
                needed_s: None,
            };
        }
        let weigh = input.weigh().filter(|_| self.steam_milk.enabled);
        let mut time = self.step_time(&StepAsk {
            milk: pending.milk_g.map(|planned_g| match weigh {
                Some(w) => AskMilk {
                    grams: w.milk_g,
                    over_capacity: w.capacity_g.is_some_and(|c| w.milk_g > c),
                    source: SteamTimeSource::Weighed,
                },
                None => self.planned_milk(planned_g, pending.vessel_id.as_deref()),
            }),
            finish_c: pending.finish_c,
            steam_s: pending.steam_s,
        });
        if let Some(SteamSetTo::SteamS(set_s)) = pending.input.set_to()
            && time.source != SteamTimeSource::Weighed
        {
            #[allow(clippy::cast_precision_loss)] // seconds
            let min_s = STEAM_STEP_MIN_S as f32;
            time = StepTime {
                seconds: Some(whole(set_s.clamp(min_s, STEAM_TIME_MAX_S))),
                by_milk: None,
                source: SteamTimeSource::Typed,
                not_set: None,
                needed_s: None,
            };
        }
        time
    }

    /// The grams a step names, in the jug it names.
    fn planned_milk(&self, grams: f32, vessel_id: Option<&str>) -> AskMilk {
        let jug = self
            .containers
            .iter()
            .find(|c| Some(c.id.as_str()) == vessel_id);
        AskMilk {
            grams,
            over_capacity: jug
                .and_then(|c| c.capacity_g)
                .is_some_and(|holds| grams > holds),
            source: SteamTimeSource::Planned,
        }
    }

    /// `time` as the shells show it: the machine's own seconds where it
    /// leaves them.
    fn step_time_shown(&self, time: StepTime, finish_c: f32) -> SteamStepTime {
        let machine = self.user_session.steam_hotwater_targets.as_ref();
        SteamStepTime {
            seconds: time.seconds.or(machine.map(|t| whole(t.steam_timeout_s))),
            source: time.source,
            not_set: time.not_set,
            needed_s: time.needed_s,
            finish_c,
            backstop_s: None,
        }
    }

    /// The pending Steam step, for its card.
    fn steam_step_view(&self) -> Option<SteamStepView> {
        let pending = self.overlay_steam()?;
        let weigh = pending.input.weigh().filter(|_| self.steam_milk.enabled);
        let time = self.pending_step_time(&pending);
        let set = pending.input.set_to();
        Some(SteamStepView {
            milk_g: weigh.map(|w| w.milk_g),
            container_id: weigh.map(|w| w.container_id.clone()),
            set_milk_g: match set {
                Some(SteamSetTo::MilkG(g)) => Some(g),
                _ => None,
            },
            set_s: match set {
                Some(SteamSetTo::SteamS(s)) if time.source == SteamTimeSource::Typed => Some(s),
                _ => None,
            },
            time: self.step_time_shown(time, pending.finish_c),
            on_de1: self.steam_milk.stand_in_s().is_none()
                && self
                    .desired_shot_settings()
                    .is_some_and(|p| self.steam_timeout_held(whole(p.steam_timeout_s))),
            step_id: pending.step_id,
        })
    }

    /// The time a recipe's Steam step would steam for on this DE1 with no
    /// milk weighed yet: the recipe editor's line under the step.
    #[must_use]
    pub fn steam_step_preview(&self, step: &SteamStep) -> SteamStepTime {
        let finish_c = step.finish_or_default_c();
        let time = self.step_time(&StepAsk {
            milk: step
                .milk_g
                .map(|g| self.planned_milk(g, step.vessel_id.as_deref())),
            finish_c,
            steam_s: step.steam_s,
        });
        let estimate_s = time.seconds.filter(|_| time.by_milk.is_some());
        let backstop_s = step
            .milk_g
            .and(time.seconds.or(self.user_steam_s()))
            .and_then(|chosen_s| self.milk_backstop_preview(estimate_s, chosen_s));
        SteamStepTime {
            backstop_s,
            ..self.step_time_shown(time, finish_c)
        }
    }

    /// The user's own steam time, seconds.
    fn user_steam_s(&self) -> Option<f32> {
        let targets = self.user_session.steam_hotwater_targets.as_ref();
        targets.map(|t| t.steam_timeout_s)
    }

    /// [`steam_step_preview`](Self::steam_step_preview) of a step as a recipe
    /// stores it, as JSON; `None` for one that isn't a Steam step.
    #[must_use]
    pub fn steam_step_preview_json(&self, step_json: &str) -> Option<String> {
        let step = RecipeStep::from_value(serde_json::from_str(step_json).ok()?, "");
        let StepKind::Steam(steam) = &step.kind else {
            return None;
        };
        serde_json::to_string(&self.steam_step_preview(steam)).ok()
    }

    /// The pending Steam step's time is from the milk weighed for it.
    pub(crate) fn recipe_time_is_weighed(&self) -> bool {
        self.recipe_steam_time()
            .is_some_and(|t| t.source == SteamTimeSource::Weighed)
    }

    /// The user typed a steam time ([`set_steam_time`](Self::set_steam_time)):
    /// it replaces a time set from milk or by a pending Steam step, and the
    /// card is manual until the next weigh.
    pub(crate) fn steam_milk_typed_over(&mut self) {
        self.steam_milk.applied = None;
        self.steam_milk.manual = true;
        self.steam_milk.note = None;
        self.steam_milk.note_next = None;
        self.steam_milk.timers.drop_top_up();
        if let Some(pending) = self.overlay_steam() {
            // The jug standing there is older than this.
            self.steam_milk.milk_run = Some(pending.run_id);
            self.change_steam_steps(RecipeRun::steam_machine_typed);
        }
    }

    /// Change the run's record of what sets its Steam steps; one that says
    /// its saved part changed owes a checkpoint
    /// ([`save_steam_steps`](Self::save_steam_steps)).
    fn change_steam_steps(&mut self, change: impl FnOnce(&mut RecipeRun) -> bool) {
        if self.change_recipe_run(change) == Some(true) {
            self.steam_milk.save_owed = true;
        }
    }

    /// The milk standing on the scale as it was last weighed, grams.
    pub(crate) fn standing_milk_g(&self) -> Option<f32> {
        match self.steam_milk.jug {
            Jug::Standing { milk_g, .. } => Some(milk_g),
            Jug::Unknown(was) => was.map(|(milk_g, _)| milk_g),
            Jug::Gone => None,
        }
    }

    /// Follow the milk jug on the scales. Whether `weigh` is steady milk that
    /// wasn't there, or not known to be.
    fn follow_jug(&mut self, weigh: Option<&MilkWeigh>) -> bool {
        let was = self.steam_milk.jug;
        let Some(w) = weigh else {
            let slot = |scale| match scale {
                ScaleRole::Dose => &self.vessel_dose,
                _ => &self.vessel_cup,
            };
            let gone = match was {
                // Under a step's own measure it stands there all the same.
                Jug::Standing { scale, .. } => !slot(scale).milk_stands(),
                Jug::Unknown(Some((_, scale))) => slot(scale).stands_empty(self.clock),
                Jug::Unknown(None) => [ScaleRole::Cup, ScaleRole::Dose]
                    .into_iter()
                    .any(|scale| slot(scale).stands_empty(self.clock)),
                Jug::Gone => true,
            };
            if gone {
                self.steam_milk.jug = Jug::Gone;
                // Each time: a run may have been taken up again since.
                self.change_steam_steps(|run| run.steam_scale_holds(None));
            }
            return false;
        };
        if !w.steady {
            return false;
        }
        self.steam_milk.jug = Jug::Standing {
            milk_g: w.milk_g,
            scale: w.scale,
        };
        let same = matches!(was, Jug::Standing { milk_g, .. }
            if (w.milk_g - milk_g).abs() < NEW_WEIGH_G);
        if !same {
            self.change_steam_steps(|run| run.steam_scale_holds(Some(w.milk_g)));
        }
        !same
    }

    /// What a recipe's steam runs to, as it begins.
    pub(crate) fn recipe_steam_begins(&self) -> Option<SteamRan> {
        let enabled = self.steam_milk.enabled;
        let weighed_g = self
            .overlay_steam()?
            .input
            .weigh()
            .filter(|_| enabled)
            .map(|w| w.milk_g);
        let source = self
            .recipe_steam_time()
            .filter(|_| self.steam_milk.stand_in_s().is_none() && self.wanted_steam_time_held())
            .map(|t| t.source);
        self.user_session.recipe_run.as_ref()?.steam_begins(
            self.known_steam_timeout(),
            source,
            weighed_g,
        )
    }

    /// The milk on the scales under a recipe: a new steady weigh is the
    /// pending Steam step's, by milk or for a time (it ends a typed-over
    /// one). So is milk already standing there when the run is armed, but not
    /// the jug an earlier step of the run steamed, nor an empty jug, nor the
    /// jug that stood there when the person set the step for this cup. Too
    /// little milk, or more than the jug holds, is a weigh that gives no time;
    /// one that gives a time ends the seconds the person set before it.
    /// `moved` is [`follow_jug`](Self::follow_jug)'s. Returns the milk and its
    /// time, for the card.
    fn steam_milk_for_step(
        &mut self,
        weigh: Option<MilkWeigh>,
        moved: bool,
    ) -> (Option<f32>, Option<SteamTime>) {
        if let Some(w) = weigh.as_ref().filter(|w| w.steady) {
            let _ = self.steam_milk.note_weigh(w.milk_g, self.clock);
            if let Some(pending) = self.overlay_steam()
                && w.milk_g >= EMPTY_JUG_G
                && (moved || self.steam_milk.milk_run.as_ref() != Some(&pending.run_id))
                && !pending.input.stands(w.milk_g)
            {
                self.steam_milk.milk_run = Some(pending.run_id);
                let weigh = SteamWeigh {
                    milk_g: w.milk_g,
                    container_id: w.container_id.clone(),
                    capacity_g: w.capacity_g,
                };
                self.change_steam_steps(|run| run.steam_weighed(weigh));
            }
        }
        // Also with the jug at the wand: the DE1's calibration may only now
        // be known.
        let typed_s = self
            .overlay_steam()
            .is_some_and(|p| matches!(p.input.set_to(), Some(SteamSetTo::SteamS(_))));
        if typed_s && self.recipe_time_is_weighed() {
            self.change_steam_steps(RecipeRun::steam_weigh_timed);
        }
        let Some(w) = weigh else {
            self.steam_milk.weigh_gone = true;
            return (None, None);
        };
        let time = self.recipe_steam_time().and_then(|t| {
            Some(SteamTime {
                seconds: t.seconds?,
                model: t.by_milk?,
            })
        });
        (Some(w.milk_g), time)
    }

    /// The shell's guard held an idle-only packet: a time from milk the DE1
    /// doesn't hold was never set (#1095). Behind a top-up or the calibration
    /// sheet the packet wasn't that time's.
    pub(crate) fn steam_milk_write_refused(&mut self) {
        if let Some(a) = self.steam_milk.applied
            && self.steam_milk.stand_in_s().is_none()
            && !a.landed
            && !self.steam_timeout_held(self.own_steam_timeout(a.seconds))
        {
            self.steam_milk.applied = None;
        }
    }

    /// The steam flow Crema set or read, ml/s.
    pub(crate) fn steam_milk_flow(&mut self, flow_ml_s: f32) {
        if flow_ml_s.is_finite() && flow_ml_s > 0.0 {
            self.steam_milk.flow_ml_s = Some(flow_ml_s);
        }
    }

    /// The shell named this link's DE1
    /// ([`set_de1_link_id`](Self::set_de1_link_id), on every connect). A DE1
    /// with no readable serial keeps its calibration and stops under the id
    /// for the app session, and stops that end before the serial arrives
    /// wait under it across a drop (#1095).
    pub(crate) fn steam_milk_link_id(&mut self) {
        let id = self.de1_link_id.clone();
        let t = &mut self.steam_milk;
        if t.link_id == id {
            return;
        }
        t.link_id = id;
        // This link's stops so far are its DE1's.
        for (owner, _) in &mut t.unfiled {
            if owner.is_none() {
                owner.clone_from(&t.link_id);
            }
        }
        if t.serial == Some(UNREADABLE_SERIAL)
            && let Some(id) = &t.link_id
        {
            // What this link gathered before its id joins the DE1's.
            let this_link = std::mem::take(&mut t.unnamed);
            let kept = t.unnamed_by_id.entry(id.clone()).or_default();
            for point in this_link.calibration.points {
                let _ = kept.calibration.add(point);
            }
            for stop in this_link.stops {
                kept.record_stop(stop);
            }
        }
    }

    /// The DE1 reported its serial: its calibration applies, and the stops
    /// that ended before it are filed on it.
    pub(crate) fn steam_milk_serial(&mut self, serial: u32, out: &mut CoreOutput) {
        let t = &mut self.steam_milk;
        t.serial = Some(serial);
        let mut changed = false;
        let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut t.unfiled)
            .into_iter()
            .partition(|(id, _)| id.is_none() || *id == t.link_id);
        t.unfiled = others;
        for (_, record) in mine {
            changed |= t.file_stop(record);
        }
        if changed {
            out.events.push(Event::SteamCalibrationChanged);
        }
    }

    /// The DE1 holds `seconds` as its steam timeout, as far as Crema knows.
    pub(crate) fn steam_timeout_held(&self, seconds: f32) -> bool {
        !self.timeout_in_doubt
            && self
                .steam_timeout_on_de1
                .is_some_and(|held| f32::from(held) == seconds)
    }

    /// The packet can take a steam-timeout change now: this link's DE1 is
    /// known and `Idle`, and a write goes out on this call.
    fn steam_milk_can_write(&self) -> bool {
        !self.read_only
            && self.link.settled
            && self.steam_milk.serial.is_some()
            && !self.firmware_locks_writes()
            && self.user_session.steam_hotwater_targets.is_some()
            && self
                .last_state
                .is_some_and(|s| s.state == MachineState::Idle)
    }

    /// The milk to steam: the scale whose milk went steady last.
    fn steam_milk_weigh(&mut self) -> Option<MilkWeigh> {
        let now = self.clock;
        let weighs = [
            self.vessel_cup.milk_weigh(now, &self.containers),
            self.vessel_dose.milk_weigh(now, &self.containers),
        ];
        for (i, w) in weighs.iter().enumerate() {
            let steady = w.as_ref().is_some_and(|w| w.steady);
            match (steady, self.steam_milk.steady_at[i]) {
                (true, None) => self.steam_milk.steady_at[i] = Some(now),
                (false, Some(_)) => self.steam_milk.steady_at[i] = None,
                _ => {}
            }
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
    /// calibration, the serial, a write's outcome or the switch.
    pub(crate) fn steam_milk_update(&mut self, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        let now = self.clock;
        let can_write = self.steam_milk_can_write();
        // The packet's steam target, after the 1–134 °C snap to off.
        let steam_on = self
            .shot_settings_intent()
            .map(|(packet, _)| packet.steam_temp_c > 0.0);
        let recipe = self.user_session.recipe_run.is_some();
        let weigh = self.steam_milk_weigh();
        let moved = self.steam_milk.enabled && self.follow_jug(weigh.as_ref());
        let flow = self.steam_milk.flow_ml_s;
        let steady = weigh.clone().filter(|w| w.steady);
        let container_id = weigh.as_ref().map(|w| w.container_id.clone());
        let mut milk_g = None;
        let mut time = None;
        let mut needed_s = None;
        let before = self.steam_milk.override_s();
        let before_any = self.steam_time_override();
        if steam_on == Some(false) {
            self.steam_milk.timers.drop_top_up();
        }
        let status = if !self.steam_milk.enabled {
            if can_write {
                // The user's own time goes back on.
                self.steam_milk.applied = None;
            }
            // The calibration sheet asks for the jug on the scale all the
            // same: its milk, and no time from it.
            if let Some(w) = steady
                .as_ref()
                .filter(|_| self.steam_milk.timers.is_calibrating())
            {
                milk_g = Some(w.milk_g);
                self.steam_milk.note_weigh(w.milk_g, now);
            }
            SteamMilkStatus::Off
        } else if recipe {
            (milk_g, time) = self.steam_milk_for_step(weigh, moved);
            // The step lifts eco itself, once its run has started.
            self.steam_milk.lift_owed = false;
            SteamMilkStatus::Recipe
        } else if steam_on == Some(false) {
            match &weigh {
                Some(w) if w.steady => {
                    self.steam_milk.note_weigh(w.milk_g, now);
                }
                Some(_) => {}
                None => self.steam_milk.weigh_gone = true,
            }
            SteamMilkStatus::SteamOff
        } else if let Some(w) = weigh {
            milk_g = Some(w.milk_g);
            needed_s = self.steam_seconds_over(&w, flow);
            self.steam_milk_on_weigh(&w, flow, can_write, &mut time)
        } else {
            self.steam_milk.weigh_gone = true;
            self.steam_milk.drop_at_uncalibrated_flow();
            SteamMilkStatus::NoMilk
        };
        let seconds = time.map(|t| t.seconds);
        // The eco lift (A9): a new weigh that gave a time, on an idle DE1
        // with steam on. A weigh that gave none (stale, too little, too
        // much, uncalibrated) owes nothing.
        if seconds.is_none() {
            self.steam_milk.lift_owed = false;
        }
        if self.steam_milk.lift_owed && can_write && steam_on == Some(true) {
            self.steam_milk.lift_owed = false;
            for event in self.steam.on_activity(now) {
                self.map_steam_event(event, out);
            }
        }
        // A new time goes out now, on the idle DE1: the tracker sets one only
        // when it can write. The user's back, and a Steam step's, may come any
        // time; the packet keeps the DE1's until it is idle.
        if let Some(set) = self.steam_milk.override_s() {
            debug_assert!(
                can_write || before == Some(set),
                "a time from milk is set only while idle"
            );
        }
        if self.steam_time_override() != before_any {
            self.drive_shot_settings(out, false);
        }
        if let Some(a) = self.steam_milk.applied
            && self.steam_timeout_held(self.own_steam_timeout(a.seconds))
        {
            self.steam_milk.applied = Some(Applied { landed: true, ..a });
        }
        // Set or not is the DE1's: after this call's write.
        let status = match status {
            SteamMilkStatus::Set | SteamMilkStatus::Waiting => match self.steam_milk.applied {
                Some(a)
                    if seconds == Some(a.seconds)
                        && self.steam_timeout_held(self.own_steam_timeout(a.seconds)) =>
                {
                    SteamMilkStatus::Set
                }
                _ => SteamMilkStatus::Waiting,
            },
            other => other,
        };
        self.steam_milk_note(status, steady, seconds, needed_s);
        let applied = self.steam_milk.applied;
        let (top_up, calibrating) = self.steam_timers_view();
        let view = SteamMilkView {
            status,
            milk_g,
            container_id: container_id.filter(|_| milk_g.is_some()),
            seconds,
            needed_s,
            model: time.map(|t| t.model),
            flow_ml_s: flow,
            applied_s: applied.map(|a| a.seconds),
            applied_milk_g: applied.map(|a| a.milk_g),
            applied_at_ms: applied.map(|a| crate::duration_to_ms(a.at)),
            note: self.steam_milk.note.clone(),
            running: self.steam_run_view(),
            top_up,
            calibrating,
            step: self.steam_step_view(),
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
            || v.model != view.model
            || v.flow_ml_s != view.flow_ml_s
            || v.applied_s != view.applied_s
            || v.applied_at_ms != view.applied_at_ms
            || v.container_id != view.container_id
            || v.needed_s != view.needed_s
            || v.note != view.note
            || v.running != view.running
            || v.top_up != view.top_up
            || v.calibrating != view.calibrating
            || v.step != view.step;
        if moved {
            self.steam_milk.last_view = Some(view.clone());
            out.events.push(Event::SteamFromMilk { view });
        }
    }

    /// What a steady weigh's milk needs, whole seconds, when that is over the
    /// longest steam time.
    fn steam_seconds_over(&self, w: &MilkWeigh, flow: Option<f32>) -> Option<f32> {
        let calibration = self.steam_milk.calibration();
        steam_time_needed(w.milk_g, flow?, DEFAULT_FINISH_C, &calibration)
            .ok()
            .map(|t| whole(t.seconds))
            .filter(|&s| {
                w.steady && s > STEAM_TIME_MAX_S && w.capacity_g.is_none_or(|c| w.milk_g <= c)
            })
    }

    /// Brew's note on the last weigh, from where it ended up: the DE1 holds
    /// its time, or there is none and why. While that is still open (moving
    /// milk, a write on its way, a DE1 that isn't idle) the note waits.
    fn steam_milk_note(
        &mut self,
        status: SteamMilkStatus,
        steady: Option<MilkWeigh>,
        seconds: Option<f32>,
        needed_s: Option<f32>,
    ) {
        // The time set from milk is on the DE1.
        let landed = self
            .steam_milk
            .applied
            .map(|a| a.seconds)
            .filter(|&s| self.steam_timeout_held(self.own_steam_timeout(s)));
        let t = &mut self.steam_milk;
        let not_set = match status {
            SteamMilkStatus::Off | SteamMilkStatus::Recipe | SteamMilkStatus::Manual => {
                t.note = None;
                t.note_next = None;
                t.note_due = false;
                return;
            }
            // The weigh's note is still to come: the last one's is over.
            SteamMilkStatus::Waiting if t.note_due => {
                t.note = None;
                t.note_next = steady.map(|w| SteamMilkNote {
                    milk_g: w.milk_g,
                    container_id: w.container_id,
                    seconds,
                    needed_s,
                    not_set: None,
                });
                return;
            }
            SteamMilkStatus::NoMilk | SteamMilkStatus::Weighing | SteamMilkStatus::Waiting => {
                // The jug went before its time landed.
                if landed.is_some()
                    && let Some(next) = t.note_next.take_if(|n| n.seconds == landed)
                {
                    t.note = Some(next);
                    t.note_due = false;
                }
                return;
            }
            // Until the DE1 says which one it is, nothing is known.
            SteamMilkStatus::NotCalibrated if t.serial.is_none() => return,
            SteamMilkStatus::Set => None,
            SteamMilkStatus::SteamOff => Some(SteamNotSet::SteamOff),
            SteamMilkStatus::TooLittle => Some(SteamNotSet::TooLittle),
            SteamMilkStatus::OverCapacity => Some(SteamNotSet::OverCapacity),
            SteamMilkStatus::NotCalibrated => Some(SteamNotSet::NotCalibrated),
            SteamMilkStatus::FlowNotCalibrated => Some(SteamNotSet::FlowNotCalibrated),
        };
        let seconds = seconds.filter(|_| not_set.is_none());
        let Some(w) = steady else {
            // Steam went off under a time that was set.
            if t.note.as_ref().is_some_and(|n| n.not_set != not_set) {
                t.note = None;
            }
            return;
        };
        let moved = t
            .note
            .as_ref()
            .is_some_and(|n| n.seconds != seconds || n.not_set != not_set);
        t.note_next = None;
        if std::mem::take(&mut t.note_due) || moved {
            t.note = Some(SteamMilkNote {
                milk_g: w.milk_g,
                container_id: w.container_id,
                seconds,
                needed_s,
                not_set,
            });
        }
    }

    /// A session opened, closed or was replaced: Brew's note is over once a
    /// steam or a shot runs.
    pub(crate) fn steam_milk_session_changed(&mut self) {
        if self
            .session
            .is_some_and(|s| matches!(s.mode, ActiveMode::Steam | ActiveMode::Espresso))
        {
            self.steam_milk.note = None;
            self.steam_milk.note_next = None;
        }
    }

    /// A milk weigh: compute, and set the time while idle.
    fn steam_milk_on_weigh(
        &mut self,
        w: &MilkWeigh,
        flow: Option<f32>,
        can_write: bool,
        time: &mut Option<SteamTime>,
    ) -> SteamMilkStatus {
        if !w.steady {
            self.steam_milk.drop_at_uncalibrated_flow();
            return SteamMilkStatus::Weighing;
        }
        let now = self.clock;
        let calibration = self.steam_milk.calibration();
        let t = &mut self.steam_milk;
        let new = t.note_weigh(w.milk_g, now);
        if new {
            // It owes an eco lift if it gives a time.
            t.lift_owed = true;
        }
        let found = if w.capacity_g.is_some_and(|c| w.milk_g > c) {
            Err(SteamMilkStatus::OverCapacity)
        } else if let Some(flow) = flow {
            steam_time(w.milk_g, flow, DEFAULT_FINISH_C, &calibration)
                .map(|found| (flow, found))
                .map_err(|e| match e {
                    SteamCalcError::TooLittle => SteamMilkStatus::TooLittle,
                    SteamCalcError::NotCalibrated => SteamMilkStatus::NotCalibrated,
                    SteamCalcError::OutOfRange => SteamMilkStatus::FlowNotCalibrated,
                })
        } else {
            Err(SteamMilkStatus::FlowNotCalibrated)
        };
        let (flow_ml_s, found) = match found {
            Ok(found) => found,
            Err(status) => {
                // The time set was for other milk: the user's own goes back.
                t.applied = None;
                return status;
            }
        };
        let s = whole(found.seconds);
        *time = Some(SteamTime {
            seconds: s,
            ..found
        });
        if t.manual {
            return SteamMilkStatus::Manual;
        }
        if let Some(a) = t.applied.as_mut().filter(|a| a.seconds == s) {
            a.flow_ml_s = flow_ml_s;
            if new {
                // The same time, for this milk now.
                (a.milk_g, a.at) = (w.milk_g, now);
            }
            return SteamMilkStatus::Set;
        }
        if !can_write {
            return SteamMilkStatus::Waiting;
        }
        t.applied = Some(Applied {
            seconds: s,
            milk_g: w.milk_g,
            flow_ml_s,
            at: now,
            landed: false,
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
        // Only a fresh weigh tells this steam's milk, and a top-up's was
        // steamed already: its 5 s say nothing about that weigh. With the
        // feature off only the calibration sheet follows the scale.
        let followed = t.enabled || t.timers.is_calibrating();
        let milk_g = t
            .last_weigh
            .filter(|&(_, at)| {
                followed && now.saturating_sub(at) <= WEIGH_FRESH && !t.timers.topping_up()
            })
            .map(|(g, _)| g);
        let start = SteamStart {
            milk_g,
            flow_ml_s: t.flow_ml_s,
            applied_s: match self.recipe_steam_time() {
                _ if t.stand_in_s().is_some() => None,
                Some(step) => step
                    .seconds
                    .filter(|_| step.source == SteamTimeSource::Weighed)
                    .map(|s| self.own_steam_timeout(s)),
                None => t.override_s().map(|s| self.own_steam_timeout(s)),
            },
            topped_up: t.timers.topping_up(),
            may_teach: self.steam_may_teach(),
            firmware_probe: self.firmware_stops_milk(),
        };
        self.steam_milk.steam_stop = None;
        self.steam_milk.steam_link = None;
        self.steam_milk.steam_start = Some(start);
        self.steam_milk.timers.started();
    }

    /// A steam session ended after `steaming` of flowing steam: record the
    /// stop (A11), on the DE1 it ran on or held until its serial is read.
    pub(crate) fn steam_milk_completed(&mut self, steaming: Duration, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        let start = self.steam_milk.steam_start.take();
        self.steam_milk
            .timers
            .ended(!steaming.is_zero(), self.clock);
        let lost = self.steam_milk.steam_link.take();
        // The timeout the DE1 held: it never changes mid-steam.
        let timeout_s = match &lost {
            Some(link) => link.timeout_s,
            None => self.steam_timeout_on_de1.map(f32::from).or_else(|| {
                self.steam_hotwater_settings
                    .as_ref()
                    .map(|p| p.steam_timeout_s)
            }),
        };
        // Who stopped it, from the stop itself. A probe's the DE1 ignored until
        // its own timer ended the steam is the machine's (#1095), by a time
        // the DE1 is known to have held.
        let steaming_s = steaming.as_secs_f32();
        let known_s = match &lost {
            Some(link) => link.timeout_s.filter(|_| link.timeout_known),
            None => self.known_steam_timeout(),
        };
        let timed_out = known_s.is_some_and(|t| steaming_s >= t - TIMER_SLACK_S);
        let cause = self.steam_milk.steam_stop.take();
        let by = match cause {
            Some(StopCause::Auto(StopReason::MilkTemperature)) if timed_out => SteamStopBy::Machine,
            Some(StopCause::Auto(StopReason::MilkTemperature)) => SteamStopBy::Probe,
            Some(_) => SteamStopBy::App,
            None => SteamStopBy::Machine,
        };
        let record = SteamStopRecord {
            at_ms: i64::try_from(self.wall_ms_at(self.clock)).unwrap_or(0),
            steaming_s,
            milk_g: start.and_then(|s| s.milk_g),
            flow_ml_s: start.and_then(|s| s.flow_ml_s),
            timeout_s,
            from_milk: start
                .and_then(|s| s.applied_s)
                .is_some_and(|a| timeout_s == Some(a)),
            by,
            milk_probe: None,
        };
        let persisted = match lost {
            Some(link) => self.steam_milk.file_stop_of(link, record.clone()),
            None => {
                let filed = self.steam_milk.file_stop(record.clone());
                let learned = self.steam_learn(&EndedSteam {
                    record: record.clone(),
                    cause,
                    timer_s: known_s,
                    start: start.unwrap_or_default(),
                });
                filed || learned
            }
        };
        if persisted {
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
        // A recipe step's weigh counts only with the feature on.
        self.drive_shot_settings(&mut out, false);
        out
    }

    /// The Steam card's "from milk weight" state now (the last
    /// [`Event::SteamFromMilk`]; no milk and nothing set before the first),
    /// with the run's Steam step as it is now: a tap that changes the run
    /// sends no event, so the shells read this after one.
    #[must_use]
    pub fn steam_from_milk_view(&self) -> SteamMilkView {
        SteamMilkView {
            step: self.steam_step_view(),
            ..self
                .steam_milk
                .last_view
                .clone()
                .unwrap_or_else(SteamMilkView::none)
        }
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
    /// A DE1 with an unreadable serial isn't in it.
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
    /// numbers can't make an estimate, "Calibrated at four flows already" at
    /// a fifth flow, and "Too many points" when none of them is a learned one
    /// to make room.
    pub fn add_steam_calibration_point(
        &mut self,
        point: CalibrationPoint,
    ) -> Result<CoreOutput, String> {
        let (machine, persisted) = self.steam_milk.machine_mut().ok_or("No DE1")?;
        machine.calibration.add(point).map_err(|e| match e {
            AddPointError::Invalid => "Not a usable point".to_owned(),
            AddPointError::TooManyFlows => "Calibrated at four flows already".to_owned(),
            AddPointError::Full => "Too many points".to_owned(),
        })?;
        let mut out = CoreOutput::default();
        if persisted {
            out.events.push(Event::SteamCalibrationChanged);
        }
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
        let Some((machine, persisted)) = self.steam_milk.machine_mut() else {
            return out;
        };
        if machine.calibration.remove(at_ms) {
            if persisted {
                out.events.push(Event::SteamCalibrationChanged);
            }
            self.steam_milk_update(&mut out);
        }
        out
    }
}
