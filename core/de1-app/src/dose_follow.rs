//! The dose scale (#664, `dual-scale.md`): a second scale that weighs the
//! beans and fills this cup's dose the way a connected grinder fills the
//! grind ([`crate::grinder`]'s follow mode). It has no say in the shot: SAW,
//! auto-tare, drip, the weight gate and the untared-cup checks read only the
//! cup scale ([`CremaCore`]'s `scale` slot), and nothing here touches them.
//!
//! - **Steady.** Every reading in the last [`DOSE_STEADY_MS`] lies within
//!   [`DOSE_STEADY_BAND_G`] of their mean, with at least
//!   [`DOSE_STEADY_MIN_READINGS`] covering the second. No flow estimator.
//! - **In range.** The steady value is inside the Quick Controls dose range
//!   (5–30 g). Below it (an empty tared cup, a lifted cup) is ignored and
//!   leaves a capture alone; above it (a cup not tared) is ignored and the
//!   view says so, for the "Tare with the cup on" hint.
//! - **More, for a hand brew** (#1216). While a recipe whose hand brew takes
//!   the dose is picked or armed, a weight over 30 g and within 25% of that
//!   recipe's dose is the brew's ([`de1_domain::dose_weigh`]). It goes to a
//!   slot of its own ([`de1_domain::CupState::brew_reading`]), so no shot,
//!   profile or typed dose ever sees it, and the smaller weigh of the same
//!   beans on the way there is taken back.
//! - **Capture.** Once per steady episode, and a capture that differs from
//!   the last unused one by under [`DOSE_CHANGE_G`] is ignored; during a
//!   shot only a held one counts, as the cup spends its reading (#1019). A
//!   capture becomes this cup's dose reading
//!   ([`CremaCore::set_cup_dose_reading`]):
//!   the newer of it and a typed dose wins, by the cup's sequence, never the
//!   wall clock. [`Event::FollowDose`] tells the shell to redraw.
//! - **Lock.** At `ShotEvent::Started`, from Crema or the group head, the
//!   shot's dose provenance is fixed and an unused capture is claimed: no
//!   later shot records it as weighed. A capture during a shot (until its
//!   `ShotCompleted`) is held and applies when the shot ends, so it never
//!   moves the running shot's dose or yield target.
//! - **Used / discard / window.** A kept shot spends the cup's reading
//!   (#659); a discarded one gives its claim back
//!   ([`CremaCore::release_shot_dose`]). A capture no shot used within
//!   [`DOSE_WINDOW_MS`] stays as a typed dose.
//! - **Drop.** The view goes `Stale`; the capture and the shot are left
//!   alone. The link watch reports [`Event::DoseScaleStale`] and
//!   [`Event::DoseScaleLinkDead`] by the cup scale's rules.
//! - **A recipe on this scale** (#877, DECISIONS X48). While a run that
//!   weighs on the dose scale is under way, the pours on it are its water,
//!   not beans: nothing is captured, the view doesn't ask for a tare, and
//!   [`Event::DoseScaleReading`] carries the flow. The runner tares nothing.
//!   A scale lost under such a run is the run view's note ([`RunScale`]):
//!   lost, then back, or back with another zero when it was switched off.
//! - **Writes.** Every dose-scale write is a [`Command::WriteDoseScale`],
//!   held on a read-only mirror and during a firmware flash. The dose scale
//!   gets no ratio write and is not in telemetry.

use std::time::Duration;

use de1_domain::{
    ButtonAction, ButtonContext, CupField, DeviceRole, DoseSource, DoseWeigh, LockedCapture,
    RunPhase, RunScaleState, ScaleRole, cup_dose, offered_on_dose, recipe_weighs_on,
    resolve_button_action,
};
use de1_scale::{ButtonPress, Scale, ScaleCapabilities, ScaleUuids};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::error::AppError;
use crate::scale_buttons::{ButtonOutcome, ButtonRefusal};
use crate::scale_trail::TareReason;
use crate::{Command, CoreOutput, CremaCore, Event, ScaleLinkDeadReason};

use de1_domain::{CupOfferContext, FlowAlgorithm, FlowEstimator, SteadyDetector};
pub use de1_domain::{DOSE_STEADY_BAND_G, DOSE_STEADY_MIN_READINGS, DOSE_STEADY_MS};
/// The smallest change that replaces an unused capture, grams (the display
/// resolution).
pub const DOSE_CHANGE_G: f32 = 0.1;
/// How long a capture no shot used counts as weighed, ms (30 min: people
/// weigh, then wait for warm-up).
pub const DOSE_WINDOW_MS: u64 = 30 * 60 * 1_000;
/// How long the runner says the dose scale is back.
const RUN_SCALE_BACK: Duration = Duration::from_secs(5);
/// A dose scale that read at least this before it dropped, grams, and under
/// half of it once back, was switched off: it has taken another zero with the
/// water on it. Below it the difference is too small to matter.
const REZEROED_MIN_G: f32 = 10.0;
/// The fastest [`Event::DoseScaleReading`] rate, as a period, ms (5 Hz).
pub const DOSE_READING_EVENT_MS: u64 = 200;

/// Where the dose follow is.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DoseFollowStatus {
    /// No dose scale.
    Off,
    /// Connected, nothing steady in range.
    Waiting,
    /// In range, not steady yet: the stepper shows the live weight greyed.
    Weighing,
    /// An unused capture is this cup's dose.
    Captured,
    /// The capture was used by a shot ("used by the 7:41 shot · weigh
    /// again"; [`DoseFollowView::used_at_ms`] says which).
    Used,
    /// A dose typed after the capture is this cup's dose: "the next steady
    /// weigh replaces it" (#665). The capture stays, unspent.
    Typed,
    /// Captured during a shot: for the next one, applied when it ends.
    Held,
    /// The user paused following for this session.
    Paused,
    /// The dose scale dropped or went quiet: the last capture stays.
    Stale,
}

impl DoseFollowStatus {
    /// A status from its name (`"Stale"`), as a remote reads it from the
    /// hub's relayed `DoseFollowView`; `None` for an unknown name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
    }

    /// Whether there is a dose scale, for Brew's weight tile: `Off` is none
    /// (or none connected yet this launch), `Stale` one that dropped.
    #[must_use]
    pub fn presence(self) -> de1_domain::DosePresence {
        match self {
            DoseFollowStatus::Off => de1_domain::DosePresence::None,
            DoseFollowStatus::Stale => de1_domain::DosePresence::Gone,
            _ => de1_domain::DosePresence::Connected,
        }
    }
}

/// The dose follow as Brew's dose card shows it. Crosses the FFI as JSON.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoseFollowView {
    /// Where it is.
    pub status: DoseFollowStatus,
    /// The last capture (the held one while [`DoseFollowStatus::Held`]),
    /// grams.
    #[serde(default)]
    pub dose_g: Option<f32>,
    /// The dose scale's live weight, grams.
    #[serde(default)]
    pub live_g: Option<f32>,
    /// The dose scale's model ("Lunar").
    #[serde(default)]
    pub scale_name: Option<String>,
    /// When the capture was made, Unix ms (the shell's wall clock, from
    /// [`CremaCore::set_wall_clock`]); `None` for a capture made before the
    /// shell told the core its wall clock.
    #[serde(default)]
    #[typeshare(serialized_as = "Option<U64>")]
    pub captured_at_ms: Option<u64>,
    /// The live weight is above the dose range: a cup on the scale that
    /// wasn't tared ("Tare with the cup on").
    #[serde(default)]
    pub above_range: bool,
    /// While [`DoseFollowStatus::Used`]: when the shot that used the capture
    /// started, Unix ms (the shell's wall clock), for "used by the 7:41
    /// shot". `None` once the core restarted, or before the shell said its
    /// wall clock. (While [`DoseFollowStatus::Held`], [`Self::dose_g`] is
    /// already the next shot's weigh.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<U64>")]
    pub used_at_ms: Option<u64>,
    /// With no dose scale (#665, owner): the cup scale's steady weight
    /// offered as this cup's dose ("Use 18.3 g as dose"), grams. Only a
    /// realistic dose (inside the Quick Controls dose range), only with no
    /// session open, and only after the scale read below that range since
    /// the last session, so a drink left on the scale is never offered.
    /// [`CremaCore::use_cup_weight_as_dose`] takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cup_offer_g: Option<f32>,
}

impl Default for DoseFollowView {
    fn default() -> Self {
        DoseFollowView {
            status: DoseFollowStatus::Off,
            dose_g: None,
            live_g: None,
            scale_name: None,
            captured_at_ms: None,
            above_range: false,
            used_at_ms: None,
            cup_offer_g: None,
        }
    }
}

/// One capture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Capture {
    /// Grams, rounded to the display's tenth.
    pub(crate) g: f32,
    /// When, on the core's clock.
    pub(crate) at: Duration,
    /// When, on the shell's wall clock (Unix ms) when known.
    pub(crate) wall_ms: u64,
    /// Its place in the cup's dose order, once it is the cup's reading.
    pub(crate) seq: Option<u64>,
    /// For a hand brew only (#1216).
    pub(crate) brew: bool,
}

/// A shot's claim on a capture, until the shell keeps or discards it.
#[derive(Debug, Clone, PartialEq)]
struct Claim {
    /// The cup reading it claimed.
    seq: u64,
    /// The claim before it, restored by a discard.
    before: Option<u64>,
    /// The claim before it's shot start (wall ms), restored with it.
    before_wall_ms: Option<u64>,
    /// The stored shot, once taken.
    shot_id: Option<String>,
}

/// The dose follow's state on the core.
#[derive(Debug, Clone)]
pub(crate) struct DoseFollow {
    detector: SteadyDetector,
    /// What the diagnostics say of the dose scale.
    pub(crate) trail: crate::dose_trail::DoseTrail,
    /// The flow a recipe run weighing here shows (#877).
    flow: FlowEstimator,
    /// Paused for this session.
    paused: bool,
    /// "Fill Brew's dose" (default on): off, the weight shows and nothing
    /// is captured.
    pub(crate) fill: bool,
    /// "Tare a dosing cup" (default off): a recognised one is tared.
    pub(crate) tare_cup: bool,
    /// "Avoid Auto when dosing" (default off).
    pub(crate) avoid_auto: crate::dose_avoid_auto::AvoidAuto,
    /// The last capture that became the cup's reading.
    capture: Option<Capture>,
    /// The core time of the weigh the cup holds for the next shot
    /// ([`de1_domain::CupState::held_reading`], which is the truth).
    held: Option<Capture>,
    /// The cup reading the last shot start claimed.
    claimed_seq: Option<u64>,
    /// When that shot started, on the shell's wall clock (Unix ms).
    claimed_wall_ms: Option<u64>,
    claim: Option<Claim>,
    /// A capture the window turned into a typed dose.
    expired_seq: Option<u64>,
    /// The dose reading taken since the scale was last empty or tared: more
    /// beans on top of it make it a step on the way, not a dose.
    load_seq: Option<u64>,
    /// A capture was made in this steady episode: no second until the
    /// weight moves.
    episode_captured: bool,
    /// The live weight and whether it is steady.
    live: Option<(f32, bool)>,
    /// The dose scale dropped (until it reconnects).
    dropped: bool,
    /// The dose scale's watch says it went quiet.
    quiet: bool,
    last_reading_event: Option<Duration>,
    /// The last view sent, live weight aside.
    sent: Option<DoseFollowView>,
    /// The scale under a recipe run that weighs on it (#877).
    run_scale: RunScale,
}

/// The dose scale's link under one recipe run (#877), for the runner's note.
#[derive(Debug, Clone, Default)]
struct RunScale {
    run_id: String,
    /// Its last reading in the run, grams.
    last_g: Option<f32>,
    /// It is gone.
    lost: bool,
    /// It reads on since then.
    back_at: Option<Duration>,
    /// It came back reading this, when it had read that: for the rest of the
    /// run.
    rezeroed: Option<(f32, f32)>,
}

impl Default for DoseFollow {
    fn default() -> Self {
        DoseFollow {
            detector: SteadyDetector::default(),
            trail: crate::dose_trail::DoseTrail::default(),
            flow: FlowEstimator::new(FlowAlgorithm::default()),
            paused: false,
            fill: true,
            tare_cup: false,
            avoid_auto: crate::dose_avoid_auto::AvoidAuto::default(),
            capture: None,
            held: None,
            claimed_seq: None,
            claimed_wall_ms: None,
            claim: None,
            expired_seq: None,
            load_seq: None,
            episode_captured: false,
            live: None,
            dropped: false,
            quiet: false,
            last_reading_event: None,
            // No dose scale has been seen: nothing to announce, so a
            // one-scale session's events are as before.
            sent: Some(DoseFollowView::default()),
            run_scale: RunScale::default(),
        }
    }
}

/// A shot's dose provenance, locked at its start.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShotDoseLock {
    pub(crate) source: DoseSource,
    /// The capture the shot claimed, with its core time.
    pub(crate) weighed: Option<(f32, Duration, Option<String>)>,
}

impl ShotDoseLock {
    /// The provenance a [`de1_domain::CompletedShot`] carries, its capture
    /// timed against the completion at `now`.
    pub(crate) fn provenance(&self, now: Duration) -> de1_domain::DoseProvenance {
        de1_domain::DoseProvenance {
            source: self.source,
            weighed: self.weighed.as_ref().map(|(g, at, scale)| LockedCapture {
                grams: *g,
                before_completion_ms: u64::try_from(now.saturating_sub(*at).as_millis())
                    .unwrap_or(u64::MAX),
                scale: scale.clone(),
            }),
        }
    }
}

/// `g` rounded to the display's tenth.
fn tenth(g: f32) -> f32 {
    (g * 10.0).round() / 10.0
}

/// `out` with each cup-scale write retargeted at the dose scale.
fn to_dose(mut out: CoreOutput) -> CoreOutput {
    for command in &mut out.commands {
        if let Command::WriteScale { data } = command {
            *command = Command::WriteDoseScale {
                data: std::mem::take(data),
            };
        }
    }
    out
}

pub(crate) fn push_dose_writes(out: &mut CoreOutput, writes: impl IntoIterator<Item = Vec<u8>>) {
    for data in writes {
        out.commands.push(Command::WriteDoseScale { data });
    }
}

impl CremaCore {
    // ── Connection ──────────────────────────────────────────────────────

    /// Connect the dose scale: identify it as
    /// [`connect_scale`](Self::connect_scale) does the cup scale, into the
    /// dose slot. Its label, or `None` for a scale Crema doesn't know. The
    /// cup scale and the shot are untouched.
    pub fn connect_dose_scale(
        &mut self,
        advertised_name: &str,
        discovered_services: &[String],
    ) -> Option<String> {
        self.dose_scale
            .connect(advertised_name, discovered_services, self.clock);
        if let Some(scale) = &mut self.dose_scale.codec {
            scale.for_dose();
        }
        let follow = &mut self.dose_follow;
        follow.detector.clear();
        follow.flow.reset();
        follow.live = None;
        follow.episode_captured = false;
        follow.load_seq = None;
        follow.avoid_auto.new_link();
        if self.dose_scale.codec.is_some() {
            follow.dropped = false;
            follow.quiet = false;
        }
        self.dose_scale
            .codec
            .as_ref()
            .map(|scale| scale.label().to_owned())
    }

    /// The dose scale's link dropped (or the user disconnected it): the
    /// view goes `Stale` and the capture stays. Nothing about the shot
    /// changes.
    pub fn disconnect_dose_scale(&mut self) -> CoreOutput {
        let was = self.dose_scale.codec.is_some();
        self.run_scale_lost();
        self.dose_scale.disconnect();
        self.dose_follow.trail.link_lost();
        let follow = &mut self.dose_follow;
        follow.detector.clear();
        follow.flow.reset();
        follow.live = None;
        follow.dropped |= was;
        let mut out = CoreOutput::default();
        // No readings, no vessel (#925 item b).
        out.events.extend(self.vessel_dose_link_lost());
        self.emit_dose_follow(&mut out);
        out
    }

    /// The dose scale's capabilities, as
    /// [`scale_capabilities`](Self::scale_capabilities), less the settings
    /// that are about a shot ([`ScaleCapabilities::on_dose_scale`]).
    #[must_use]
    pub fn dose_scale_capabilities(&self) -> Option<ScaleCapabilities> {
        self.dose_scale
            .codec
            .as_ref()
            .map(|scale| scale.capabilities().on_dose_scale())
    }

    /// The dose scale's GATT UUIDs, as [`scale_uuids`](Self::scale_uuids).
    #[must_use]
    pub fn dose_scale_uuids(&self) -> Option<ScaleUuids> {
        self.dose_scale.codec.as_ref().map(Scale::uuids)
    }

    /// Swap the cup and dose roles. Refused (`false`) while a shot runs, so
    /// a shot never changes cup scale. Otherwise both slots disconnect and
    /// the shell reconnects each device into its new slot, so a swap can't
    /// half-apply.
    pub fn swap_scale_roles(&mut self) -> bool {
        // A start on its way is a shot too: its cup scale is the one asked.
        if self.shot_running_for_dose() || self.shot_starting() {
            return false;
        }
        self.disconnect_scale();
        self.run_scale_lost();
        self.dose_scale.disconnect();
        self.dose_follow.trail.link_lost();
        // Each device comes back in the other slot: neither keeps its vessel
        // (#925 item b; the shell reads `active_vessel`).
        let _ = self.vessel_dose_link_lost();
        let follow = &mut self.dose_follow;
        follow.detector.clear();
        follow.flow.reset();
        follow.live = None;
        follow.dropped = false;
        true
    }

    // ── Writes ──────────────────────────────────────────────────────────

    /// Tare the dose scale (a weigh in a cup is tared with the cup on).
    /// Never refused mid-shot: the dose scale isn't under the cup.
    pub fn tare_dose_scale(&mut self) -> CoreOutput {
        self.send_dose_tare(TareReason::ByHand)
    }

    /// [`tare_dose_scale`](Self::tare_dose_scale), and what asked for it.
    pub(crate) fn send_dose_tare(&mut self, why: TareReason) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.dose_trail_tare_sent(why, &mut out.events);
        if let Some(scale) = &mut self.dose_scale.codec {
            push_dose_writes(&mut out, scale.tare_writes());
            if let Some(counter) = scale.decent_tare_counter() {
                self.dose_scale.decent_tare_counter = counter;
            }
        }
        // The tare starts a new weigh, and a vessel on the scale carries what
        // was in it once it lands (#669).
        self.dose_tare_sent_at = Some(self.clock);
        self.dose_follow.detector.clear();
        self.dose_follow.flow.reset();
        self.dose_follow.episode_captured = false;
        self.dose_follow.load_seq = None;
        self.gate_read_only(out)
    }

    /// Beep the dose scale.
    ///
    /// # Errors
    ///
    /// [`AppError::UnsupportedOnHardware`] with no dose scale or no beep.
    pub fn dose_scale_beep(&self) -> Result<CoreOutput, AppError> {
        let scale = self.dose_scale_for("dose_scale_beep")?;
        let writes = scale
            .beep_command()
            .ok_or_else(|| AppError::UnsupportedOnHardware {
                feature: "dose_scale_beep".to_owned(),
                reason: format!("dose scale ({}) has no beep command", scale.label()),
            })?;
        let mut out = CoreOutput::default();
        push_dose_writes(&mut out, writes.into_iter().map(<[u8]>::to_vec));
        Ok(self.gate_read_only(out))
    }

    /// Power the dose scale off.
    ///
    /// # Errors
    ///
    /// [`AppError::UnsupportedOnHardware`] with no dose scale or no
    /// power-off command.
    pub fn power_off_dose_scale(&self) -> Result<CoreOutput, AppError> {
        let scale = self.dose_scale_for("dose_scale_power_off")?;
        let writes = scale
            .power_off_command()
            .ok_or_else(|| AppError::UnsupportedOnHardware {
                feature: "dose_scale_power_off".to_owned(),
                reason: format!("dose scale ({}) has no power-off command", scale.label()),
            })?;
        let mut out = CoreOutput::default();
        push_dose_writes(&mut out, writes.into_iter().map(<[u8]>::to_vec));
        Ok(self.gate_read_only(out))
    }

    /// Keep the dose scale awake, as [`scale_heartbeat`](Self::scale_heartbeat)
    /// does the cup scale.
    ///
    /// # Errors
    ///
    /// [`AppError::UnsupportedOnHardware`] with no dose scale or no
    /// heartbeat.
    pub fn dose_scale_heartbeat(&mut self) -> Result<CoreOutput, AppError> {
        let scale = self.dose_scale_for("dose_scale_heartbeat")?;
        if self.dose_scale.dormant() {
            return Ok(CoreOutput::default());
        }
        if scale.heartbeat_command().is_none() {
            return Err(AppError::UnsupportedOnHardware {
                feature: "dose_scale_heartbeat".to_owned(),
                reason: format!("dose scale ({}) has no heartbeat command", scale.label()),
            });
        }
        if scale.heartbeat_only_keeps_awake() && !self.machine_awake_for_dose() {
            return Ok(CoreOutput::default());
        }
        let writes = self
            .dose_scale
            .codec
            .as_mut()
            .and_then(Scale::heartbeat_writes)
            .unwrap_or_default();
        let mut out = CoreOutput::default();
        push_dose_writes(&mut out, writes.into_iter().map(<[u8]>::to_vec));
        Ok(self.gate_read_only(out))
    }

    /// How a dose-scale write went, as
    /// [`on_scale_write_result`](Self::on_scale_write_result): three
    /// failures in a row with no reading are [`Event::DoseScaleLinkDead`].
    pub fn on_dose_scale_write_result(&mut self, ok: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.dose_scale.codec.is_some() && self.dose_scale.watch.write_result(ok) {
            out.events.push(Event::DoseScaleLinkDead {
                reason: ScaleLinkDeadReason::WritesFailing,
            });
        }
        out
    }

    /// A configuration write for `role`'s scale: the cup scale's as before,
    /// the dose scale's as [`Command::WriteDoseScale`].
    pub(crate) fn for_role(&self, role: ScaleRole, cup: CoreOutput) -> CoreOutput {
        match role {
            ScaleRole::Dose => self.gate_read_only(to_dose(cup)),
            _ => cup,
        }
    }

    /// `role`'s slot.
    pub(crate) fn scale_slot_for(&self, role: ScaleRole) -> &crate::scale_slot::ScaleSlot {
        match role {
            ScaleRole::Dose => &self.dose_scale,
            _ => &self.scale,
        }
    }

    fn dose_scale_for(&self, feature: &str) -> Result<&Scale, AppError> {
        self.dose_scale
            .codec
            .as_ref()
            .ok_or_else(|| AppError::UnsupportedOnHardware {
                feature: feature.to_owned(),
                reason: "no dose scale is connected".to_owned(),
            })
    }

    /// The machine is connected and awake (the heartbeat's rule).
    fn machine_awake_for_dose(&self) -> bool {
        self.last_state.is_some_and(|info| {
            !matches!(
                info.state,
                de1_protocol::MachineState::Sleep | de1_protocol::MachineState::GoingToSleep
            )
        })
    }

    /// The DE1 went to sleep: the dose scale powers off too with
    /// "Turn the scale off when the DE1 sleeps".
    pub(crate) fn dose_scale_sleep(&self, out: &mut CoreOutput) {
        if self.auto_off_scale_on_sleep
            && let Some(writes) = self
                .dose_scale
                .codec
                .as_ref()
                .and_then(Scale::power_off_command)
        {
            push_dose_writes(out, writes.into_iter().map(<[u8]>::to_vec));
        }
    }

    // ── Follow settings ─────────────────────────────────────────────────

    /// Pause (or resume) following for this session: paused, nothing is
    /// captured. A weigh already held for the next shot stays.
    pub fn set_dose_follow_paused(&mut self, paused: bool) -> CoreOutput {
        self.dose_follow.paused = paused;
        self.dose_follow.detector.clear();
        self.dose_follow.flow.reset();
        self.dose_follow.episode_captured = false;
        let mut out = CoreOutput::default();
        self.emit_dose_follow(&mut out);
        out
    }

    /// "Fill Brew's dose" (default on). Off, the dose scale only shows a
    /// weight: nothing is captured and [`Event::FollowDose`] never comes.
    pub fn set_dose_fill_enabled(&mut self, enabled: bool) -> CoreOutput {
        self.dose_follow.fill = enabled;
        let mut out = CoreOutput::default();
        if !enabled {
            // A held weigh would fill the dose when the shot ends: let it go.
            self.dose_follow.held = None;
            let now = self.clock;
            let o = self.cup_drop_held(now);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
        }
        self.emit_dose_follow(&mut out);
        out
    }

    /// "Tare a dosing cup" (default off): on, a dosing cup recognised on the
    /// dose scale is tared once, so the scale's own screen shows the beans.
    pub fn set_dose_cup_tare_enabled(&mut self, enabled: bool) {
        self.dose_follow.tare_cup = enabled;
    }

    /// Tell the core the shell's wall clock (`wall_ms`, Unix ms) at core
    /// time `now_ms`, for the times a capture shows and persists. Shells
    /// call it with each tick; the cup's own calls carry it too.
    pub fn set_wall_clock(&mut self, now_ms: u64, wall_ms: u64) {
        self.note_wall_clock(crate::ms_to_duration(now_ms), wall_ms);
    }

    pub(crate) fn note_wall_clock(&mut self, now: Duration, wall_ms: u64) {
        // 0 is "unknown" (a capture before the shell said, `wall_ms_at`):
        // taken as a time, it set an offset of minus the core time, so every
        // later capture got a made-up wall time that a relaunch, once the
        // real clock was known, read as half a century old and turned typed.
        if wall_ms == 0 {
            return;
        }
        let now_ms = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        self.wall_offset_ms = Some(i64::try_from(wall_ms).unwrap_or(i64::MAX) - now_ms);
    }

    /// The wall clock at core time `now`, or 0 ("unknown") before the shell
    /// said: a capture's time then can't later be read as wall time.
    pub(crate) fn wall_ms_at(&self, now: Duration) -> u64 {
        let Some(offset) = self.wall_offset_ms else {
            return 0;
        };
        let now_ms = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        u64::try_from(now_ms.saturating_add(offset)).unwrap_or(0)
    }

    /// Brew's one weight tile with two scales at `now_ms` (#666; display
    /// only): the dose scale before a shot, the cup scale during it, the
    /// cup's result after it until the cup comes off or 30 s pass
    /// ([`de1_domain::WeightChip`]). `recipe_run`: a recipe run is active
    /// (its runner shows its own tiles). `relayed`: on a remote, the hub's
    /// relayed dose follow status, which says whether there is a dose scale;
    /// `None` reads this core's own.
    #[must_use]
    pub fn weight_chip(
        &self,
        now_ms: u64,
        recipe_run: bool,
        relayed: Option<DoseFollowStatus>,
    ) -> de1_domain::WeightChipView {
        let status = relayed.unwrap_or_else(|| self.dose_follow().status);
        let ctx = de1_domain::WeightChipContext {
            dose: status.presence(),
            recipe_run,
        };
        de1_domain::WeightChipView {
            shows: self.weight_chip.shows(now_ms, ctx),
        }
    }

    /// The dose follow as Brew shows it.
    #[must_use]
    pub fn dose_follow(&self) -> DoseFollowView {
        let f = &self.dose_follow;
        let connected = self.dose_scale.codec.is_some();
        let live = f.live.filter(|_| connected);
        // In range and moving: a steady in-range weight is captured (or
        // within a tenth of the capture) as soon as it settles.
        let weighing = live.is_some_and(|(g, _)| match self.dose_weigh_now(g) {
            DoseWeigh::Cup | DoseWeigh::Brew => !f.detector.stands(),
            // Still pouring, for a bigger brew.
            DoseWeigh::Short => true,
            DoseWeigh::Under | DoseWeigh::Over => false,
        });
        let status = if !connected {
            if f.dropped {
                DoseFollowStatus::Stale
            } else {
                DoseFollowStatus::Off
            }
        } else if f.paused {
            DoseFollowStatus::Paused
        } else if f.quiet {
            DoseFollowStatus::Stale
        } else if self.user_session.cup.held_reading.is_some() {
            DoseFollowStatus::Held
        } else if weighing && f.fill {
            DoseFollowStatus::Weighing
        } else {
            match f.capture {
                Some(c) if self.capture_used(&c) => DoseFollowStatus::Used,
                Some(c) if self.typed_over(&c) => DoseFollowStatus::Typed,
                Some(_) => DoseFollowStatus::Captured,
                None => DoseFollowStatus::Waiting,
            }
        };
        let held = self.user_session.cup.held_reading;
        let shown_at = held
            .map(|h| {
                f.held
                    .filter(|c| c.seq == Some(h.seq))
                    .map_or(h.at_ms, |c| c.wall_ms)
            })
            .or(f.capture.map(|c| c.wall_ms));
        DoseFollowView {
            status,
            dose_g: held.map(|h| h.g).or(f.capture.map(|c| c.g)),
            live_g: live.map(|(g, _)| g),
            scale_name: self.dose_scale.codec.as_ref().map(|s| s.label().to_owned()),
            captured_at_ms: shown_at.filter(|ms| *ms > 0),
            above_range: live.is_some_and(|(g, _)| self.dose_weigh_now(g) == DoseWeigh::Over)
                && !self.run_on_dose_scale(),
            used_at_ms: f
                .capture
                .and_then(|c| c.seq)
                .filter(|seq| status == DoseFollowStatus::Used && f.claimed_seq == Some(*seq))
                .and(f.claimed_wall_ms),
            cup_offer_g: self.cup_offer_now(),
        }
    }

    /// The cup scale's steady weight on offer as the dose, when every rule
    /// holds now (#665): no dose scale, a cup scale whose link is fresh, no
    /// session open, a zero since the last session, and a steady weight
    /// inside the dose range.
    fn cup_offer_now(&self) -> Option<f32> {
        self.cup_offer
            .offered()
            .filter(|_| self.dose_scale.codec.is_none() && self.scale.codec.is_some())
            .filter(|_| self.session.is_none())
            .filter(|_| {
                self.scale
                    .watch
                    .link(self.clock, self.scale_dormant())
                    .is_fresh()
            })
    }

    /// A cup-scale reading of `g` grams at `now`, `trusted` when it came on
    /// a fresh link (no gap before it): the one-scale dose offer's
    /// steadiness and zero (#665). Any session, a gap, or a dose scale
    /// starts it over.
    pub(crate) fn cup_offer_reading(
        &mut self,
        g: f32,
        trusted: bool,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let at_ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
        self.cup_offer.reading(
            g,
            at_ms,
            CupOfferContext {
                session_open: self.session.is_some(),
                dose_scale: self.dose_scale.codec.is_some(),
                trusted,
            },
        );
        self.emit_dose_follow(out);
    }

    /// Take the cup scale's steady weight as this cup's dose (#665's
    /// one-scale offer), as a dose-scale capture is taken: through
    /// [`set_cup_dose_reading`](Self::set_cup_dose_reading), so it moves
    /// only the next shot's dose under the same lock, window and spend
    /// rules. Every rule of [`DoseFollowView::cup_offer_g`] is checked again
    /// at `now`; a no-op when one no longer holds.
    pub fn use_cup_weight_as_dose(&mut self, now: Duration, wall_ms: u64) -> CoreOutput {
        self.clock = self.clock.max(now);
        let Some(g) = self.cup_offer_now() else {
            return CoreOutput::default();
        };
        let mut out = if self.recipe_shot_starting() {
            // That shot has its dose: this is the next cup's.
            self.set_cup_held_reading(g, now, wall_ms)
        } else {
            self.set_cup_dose_reading(g, now, wall_ms)
        };
        // Taken: not offered again until something comes off.
        self.cup_offer.taken();
        self.emit_dose_follow(&mut out);
        out
    }

    /// The JSON face of [`use_cup_weight_as_dose`](Self::use_cup_weight_as_dose).
    pub fn use_cup_weight_as_dose_json(&mut self, now_ms: u64, wall_ms: u64) -> CoreOutput {
        self.use_cup_weight_as_dose(crate::ms_to_duration(now_ms), wall_ms)
    }

    /// Send [`Event::DoseFollowChanged`] when the view moved (the live
    /// weight aside: [`Event::DoseScaleReading`] carries it).
    fn emit_dose_follow(&mut self, out: &mut CoreOutput) {
        let view = self.dose_follow();
        let key = DoseFollowView {
            live_g: None,
            ..view.clone()
        };
        if self.dose_follow.sent.as_ref() != Some(&key) {
            self.dose_follow.sent = Some(key);
            out.events.push(Event::DoseFollowChanged { follow: view });
        }
    }

    // ── Readings ────────────────────────────────────────────────────────

    /// A dose-scale weight notification ([`crate::Source::DoseScaleWeight`]).
    pub(crate) fn handle_dose_scale_weight(
        &mut self,
        data: &[u8],
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let Some(scale) = &mut self.dose_scale.codec else {
            return;
        };
        if scale.is_button_frame(data) {
            if let Some(press) = scale.parse_button(data) {
                self.on_dose_scale_button(press, now, out);
            }
            return;
        }
        if let Some(recovery) = scale.unit_recovery(data) {
            self.dose_scale.watch.alive(now);
            let (de1_scale::UnitRecovery::Drop { bytes }
            | de1_scale::UnitRecovery::Continue { bytes }) = recovery;
            let throttled = self
                .dose_scale
                .last_unit_recovery_write
                .is_some_and(|at| now.saturating_sub(at) < crate::UNIT_RECOVERY_THROTTLE);
            if !throttled {
                self.dose_scale.last_unit_recovery_write = Some(now);
                out.commands.push(Command::WriteDoseScale {
                    data: bytes.to_vec(),
                });
            }
            if matches!(recovery, de1_scale::UnitRecovery::Drop { .. }) {
                return;
            }
        }
        let Some(scale) = &mut self.dose_scale.codec else {
            return;
        };
        let Some(reading) = scale.parse_reading(data) else {
            scale.absorb_unmatched_frame(data);
            if let Some(hds) = self.dose_scale.hds.as_mut() {
                push_dose_writes(out, hds.on_frame(data).into_iter().map(|w| w.to_vec()));
            }
            return;
        };
        self.dose_scale.watch.reading(now);
        self.dose_scale.last_reading_g = Some(reading.weight_g);
        self.dose_trail_reading(reading.weight_g, &mut out.events);
        if reading.battery_percent.is_some() {
            self.dose_scale.battery_percent = reading.battery_percent;
        }
        self.dose_follow.quiet = false;
        self.push_dose_connect_queries(out);
        self.avoid_auto_step(out);
        // The vessel on the dose scale first (#669): dose follow reads its net.
        let raw = reading.weight_g;
        self.run_scale_reading(raw, now);
        let g = self.vessel_on_dose_reading(raw, now, out);
        let first = out.events.len();
        self.on_dose_reading(g, now, out);
        let net = self.dose_vessel_net(raw);
        for e in &mut out.events[first..] {
            if let Event::DoseScaleReading {
                weight,
                net: n,
                device_volume,
                device_standby,
                ..
            } = e
            {
                *weight = raw;
                *n = net;
                *device_volume = reading.volume;
                *device_standby = reading.standby_minutes;
            }
        }
        // A milk jug on the dose scale sets the steam time too (#847).
        self.steam_milk_update(out);
    }

    /// Ask the dose scale for its settings, once a link, as the cup scale is
    /// asked. Not while the shell can't write to it, or writes are held (a
    /// mirror, a firmware flash): they would count as asked.
    fn push_dose_connect_queries(&mut self, out: &mut CoreOutput) {
        if !self.dose_scale_takes_writes() {
            return;
        }
        let busy = self.scale_busy_brewing();
        push_dose_writes(out, self.dose_scale.connect_queries(busy));
    }

    /// A dose-scale command notification: what the scale says of its settings
    /// (the Bookoo's serial and settings replies).
    pub(crate) fn handle_dose_scale_command(&mut self, data: &[u8], out: &mut CoreOutput) {
        let Some(scale) = &mut self.dose_scale.codec else {
            return;
        };
        scale.absorb_command_notification(data);
        if let Some(response) = scale.parse_command_response(data) {
            self.avoid_auto_reported(&response, out);
            out.events
                .push(crate::scale_config_event(ScaleRole::Dose, response));
        }
        self.dose_trail_command(data, &mut out.events);
    }

    /// Whether a recipe run under way weighs on the dose scale (#877).
    pub(crate) fn run_on_dose_scale(&self) -> bool {
        self.user_session.recipe_run.as_ref().is_some_and(|run| {
            matches!(run.phase(), RunPhase::Running | RunPhase::Paused)
                && recipe_weighs_on(run.doc()) == DeviceRole::DoseScale
        })
    }

    /// The [`RunScale`] of the run under way on this scale, cleared for a new
    /// run; `None` with no such run.
    fn run_scale(&mut self) -> Option<&mut RunScale> {
        if !self.run_on_dose_scale() {
            return None;
        }
        let run_id = self.user_session.recipe_run.as_ref()?.run_id();
        let scale = &mut self.dose_follow.run_scale;
        if scale.run_id != run_id {
            *scale = RunScale {
                run_id: run_id.to_owned(),
                ..RunScale::default()
            };
        }
        Some(scale)
    }

    /// The dose scale is going, if it was there.
    fn run_scale_lost(&mut self) {
        if self.dose_scale.codec.is_some()
            && let Some(scale) = self.run_scale()
        {
            scale.lost = true;
        }
    }

    /// The dose scale read `g` grams.
    fn run_scale_reading(&mut self, g: f32, now: Duration) {
        let Some(scale) = self.run_scale() else {
            return;
        };
        if std::mem::take(&mut scale.lost) {
            scale.back_at = Some(now);
            if let Some(was) = scale
                .last_g
                .filter(|was| *was >= REZEROED_MIN_G && g < was / 2.0)
            {
                scale.rezeroed = Some((g, was));
            }
        }
        scale.last_g = Some(g);
    }

    /// What the runner says of the dose scale now (#877).
    pub(crate) fn run_scale_state(&self) -> Option<RunScaleState> {
        let scale = &self.dose_follow.run_scale;
        let run = self.user_session.recipe_run.as_ref()?;
        if !self.run_on_dose_scale() || scale.run_id != run.run_id() {
            return None;
        }
        if scale.lost {
            return Some(RunScaleState::Lost {
                last_g: scale.last_g,
            });
        }
        if let Some((at_g, was_g)) = scale.rezeroed {
            return Some(RunScaleState::Rezeroed { at_g, was_g });
        }
        scale
            .back_at
            .filter(|at| self.clock.saturating_sub(*at) < RUN_SCALE_BACK)
            .map(|_| RunScaleState::Back)
    }

    /// One dose reading of `g` grams at `now`.
    fn on_dose_reading(&mut self, g: f32, now: Duration, out: &mut CoreOutput) {
        let at_ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
        let steady = self.dose_follow.detector.push(at_ms, g);
        let was_steady = self.dose_follow.live.is_some_and(|(_, s)| s);
        self.dose_follow.live = Some((g, steady.is_some()));
        let estimate = self.dose_follow.flow.update(g, now);
        let flow = self.run_on_dose_scale().then_some(estimate.flow);
        // 5 Hz for the UI, and every change of steadiness.
        let due = self.dose_follow.last_reading_event.is_none_or(|at| {
            now.saturating_sub(at) >= Duration::from_millis(DOSE_READING_EVENT_MS)
        });
        if due || was_steady != steady.is_some() {
            self.dose_follow.last_reading_event = Some(now);
            out.events.push(Event::DoseScaleReading {
                weight: g,
                steady: steady.is_some(),
                battery: self.dose_scale.battery_percent,
                net: None,
                flow,
                device_volume: None,
                device_standby: None,
            });
        }
        if self.dose_weigh_now(g) == DoseWeigh::Under {
            self.dose_follow.load_seq = None;
        }
        match steady {
            Some(mean) => self.on_dose_steady(tenth(mean), now, out),
            // Moving: a new steady episode may capture again.
            None => self.dose_follow.episode_captured = false,
        }
        self.emit_dose_follow(out);
    }

    /// The weight held still at `g` grams.
    fn on_dose_steady(&mut self, g: f32, now: Duration, out: &mut CoreOutput) {
        let weigh = self.dose_weigh_now(g);
        let f = &self.dose_follow;
        // Out of range: ignored, and a capture stays (a lifted cup, a cup
        // not tared).
        if !matches!(weigh, DoseWeigh::Cup | DoseWeigh::Brew) {
            self.dose_follow.episode_captured = false;
            return;
        }
        if f.paused
            || !f.fill
            || f.episode_captured
            || self.dose_follow_paused_by_vessel()
            || self.run_on_dose_scale()
        {
            return;
        }
        // Under a tenth from the last unused capture (or the held one): noise.
        // While a shot runs a weigh is the next cup's, so only the held one
        // counts: this cup's reading, claimed or not, is spent with the cup
        // when the shot is kept (#1019).
        let running = self.shot_running_for_dose();
        let last = self.user_session.cup.held_reading.map(|h| h.g).or(f
            .capture
            .filter(|c| !running && !self.capture_used(c))
            .map(|c| c.g));
        if last.is_some_and(|l| (l - g).abs() < DOSE_CHANGE_G) {
            self.dose_follow.episode_captured = true;
            return;
        }
        self.dose_follow.episode_captured = true;
        let capture = Capture {
            g,
            at: now,
            wall_ms: self.wall_ms_at(now),
            seq: None,
            brew: weigh == DoseWeigh::Brew,
        };
        if weigh == DoseWeigh::Brew {
            self.apply_brew_capture(capture, now, out);
            return;
        }
        if self.shot_running_for_dose() {
            // For the next shot: never this one's dose or target. The cup
            // holds it, its place in the dose order taken now, so a dose
            // typed after it still wins.
            let o = self.set_cup_held_reading(g, now, capture.wall_ms);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
            self.dose_follow.held = Some(Capture {
                seq: self.user_session.cup.held_reading.map(|h| h.seq),
                ..capture
            });
            self.dose_follow.load_seq = self.user_session.cup.held_reading.map(|h| h.seq);
            return;
        }
        self.apply_dose_capture(capture, now, out);
    }

    /// Make `capture` this cup's dose reading.
    fn apply_dose_capture(&mut self, mut capture: Capture, now: Duration, out: &mut CoreOutput) {
        let o = self.set_cup_dose_reading(capture.g, now, capture.wall_ms);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
        capture.seq = self.user_session.cup.dose_reading.map(|r| r.seq);
        self.dose_follow.capture = Some(capture);
        self.dose_follow.load_seq = capture.seq;
        out.events.push(Event::FollowDose { dose_g: capture.g });
    }

    /// Make `capture` the hand brew's dose, and no shot's (#1216).
    fn apply_brew_capture(&mut self, mut capture: Capture, now: Duration, out: &mut CoreOutput) {
        let f = &mut self.dose_follow;
        // The running shot keeps the weigh it began with.
        let replaces = f.load_seq.take().filter(|seq| f.claimed_seq != Some(*seq));
        let o = self.set_cup_brew_reading(capture.g, replaces, now);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
        if self.user_session.cup.held_reading.is_none() {
            self.dose_follow.held = None;
        }
        capture.seq = self.user_session.cup.brew_reading.as_ref().map(|r| r.seq);
        self.dose_follow.capture = Some(capture);
    }

    /// The hand brew the scale weighs for changed: its weigh, if gone, isn't
    /// a used one.
    pub(crate) fn dose_brew_changed(&mut self, out: &mut CoreOutput) {
        let cup = &self.user_session.cup;
        let known = [
            cup.dose_reading.map(|r| r.seq),
            cup.brew_reading.as_ref().map(|r| r.seq),
        ];
        self.dose_follow
            .capture
            .take_if(|c| c.brew && !known.contains(&c.seq));
        self.emit_dose_follow(out);
    }

    /// The capture was used: claimed by a shot, spent by a kept one, turned
    /// typed by the window, or no longer the cup's reading.
    /// A dose typed after `c` is this cup's dose: read from the same
    /// resolver the shot's dose lock and the stop target use
    /// ([`de1_domain::cup_dose`] over [`Self::cup_dose_inputs`]), so the
    /// badge never disagrees with the dose the shot runs.
    fn typed_over(&self, c: &Capture) -> bool {
        if c.brew {
            let (typed, typed_seq) = self.typed_over_brew();
            return typed.is_some() && typed_seq > c.seq;
        }
        let (typed, typed_seq, reading) = self.cup_dose_inputs();
        reading.is_some_and(|r| !r.spent && c.seq == Some(r.seq))
            && matches!(
                cup_dose(typed, typed_seq, reading.as_ref()),
                Some((_, false))
            )
    }

    /// The typed dose, its order and the reading, as the shot's dose lock
    /// reads them (a maintenance profile holds neither).
    fn cup_dose_inputs(&self) -> (Option<f32>, Option<u64>, Option<de1_domain::DoseReading>) {
        let profile = self.target_source().map(|(p, _)| p);
        let maintenance = profile.is_some_and(|p| {
            matches!(
                p.beverage_type,
                de1_domain::BeverageType::Cleaning | de1_domain::BeverageType::Calibrate
            )
        });
        let (typed, typed_seq) = self.cup_typed_dose(profile.map(|p| p.id.as_str()));
        let reading = self.user_session.cup.dose_reading.filter(|_| !maintenance);
        (typed, typed_seq, reading)
    }

    fn capture_used(&self, c: &Capture) -> bool {
        let f = &self.dose_follow;
        let reading = self.user_session.cup.dose_reading;
        if c.brew {
            let brew = self.user_session.cup.brew_reading.as_ref();
            return c.seq.is_none() || brew.map(|r| r.seq) != c.seq;
        }
        c.seq.is_none_or(|seq| {
            f.claimed_seq == Some(seq)
                || f.expired_seq == Some(seq)
                || reading.is_none_or(|r| r.seq != seq || r.spent)
        })
    }

    /// A shot is open from its start to its `ShotCompleted` (the drip settle
    /// included): a capture then is held for the next one. The cup's record
    /// of the running shot spans exactly that ([`cup_shot_started`] at
    /// `ShotEvent::Started`, taken by [`cup_shot_completed`]). A recipe's
    /// shot has its dose from the moment its Start is accepted (#1494).
    ///
    /// [`cup_shot_started`]: CremaCore::cup_shot_started
    /// [`cup_shot_completed`]: CremaCore::cup_shot_completed
    fn shot_running_for_dose(&self) -> bool {
        self.shot_cup.is_some() || self.recipe_shot_starting()
    }

    /// The dose scale's watch at `now` (from the tick).
    pub(crate) fn poll_dose_scale_watch(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.dose_scale.codec.is_none() {
            return;
        }
        let events = self.dose_scale.watch.poll(now, self.dose_scale.dormant());
        if events.stale {
            self.dose_follow.quiet = true;
            out.events.push(Event::DoseScaleStale);
        }
        if events.dead {
            out.events.push(Event::DoseScaleLinkDead {
                reason: ScaleLinkDeadReason::Silent,
            });
        }
        self.emit_dose_follow(out);
    }

    /// A capture no shot used within [`DOSE_WINDOW_MS`] stops counting as
    /// weighed: its value stays as a typed dose.
    ///
    /// Whether or not the dose scale is connected: after a drop, or a
    /// relaunch (when the age comes from the reading's wall time). A dose
    /// typed after the weigh already beats it, so then nothing is written:
    /// the capture just stops counting as weighed.
    pub(crate) fn expire_dose_capture(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(r) = self.user_session.cup.dose_reading.filter(|r| !r.spent) else {
            return;
        };
        let f = &self.dose_follow;
        if self.shot_running_for_dose()
            || f.claimed_seq == Some(r.seq)
            || f.expired_seq == Some(r.seq)
            || self.recipe_run_holds_reading(r.seq)
        {
            return;
        }
        let age_ms = match f.capture.filter(|c| c.seq == Some(r.seq)) {
            Some(c) => u64::try_from(now.saturating_sub(c.at).as_millis()).unwrap_or(u64::MAX),
            // No capture this run (a relaunch): by the wall clock, once known.
            // A reading weighed before the wall clock was known has no age.
            None if self.wall_offset_ms.is_some() && r.at_ms > 0 => {
                self.wall_ms_at(now).saturating_sub(r.at_ms)
            }
            None => return,
        };
        if age_ms < DOSE_WINDOW_MS {
            return;
        }
        self.dose_follow.expired_seq = Some(r.seq);
        let (_, typed_seq) = self.cup_typed_dose_now();
        let typed_newer = typed_seq.is_some_and(|seq| seq > r.seq);
        // Beans for the hand brew stay the scale's: the shot has its own dose.
        let brews = (self.recipe_shot_scope()).is_some_and(|s| !self.recipe_shot_weighs(&s));
        if typed_newer || brews {
            return;
        }
        let wall = self.wall_ms_at(now);
        let o = match self.recipe_shot_scope() {
            Some(shot) => self.recipe_shot_weigh_kept(shot, r.g, now, wall),
            None => self.set_cup_value(CupField::Dose, Some(r.g), now, wall),
        };
        out.events.extend(o.events);
        out.commands.extend(o.commands);
        self.emit_dose_follow(out);
    }

    // ── The shot ────────────────────────────────────────────────────────

    /// `ShotEvent::Started` (from Crema or the group head): lock the shot's
    /// dose provenance and claim the capture it uses.
    pub(crate) fn dose_shot_started(&mut self) {
        let lock = self.dose_lock_now();
        if lock.source == DoseSource::Scale
            && let Some(seq) = self.user_session.cup.dose_reading.map(|r| r.seq)
        {
            let wall = self.wall_ms_at(self.clock);
            self.dose_follow.claim = Some(Claim {
                seq,
                before: self.dose_follow.claimed_seq,
                before_wall_ms: self.dose_follow.claimed_wall_ms,
                shot_id: None,
            });
            self.dose_follow.claimed_seq = Some(seq);
            self.dose_follow.claimed_wall_ms = Some(wall).filter(|ms| *ms > 0);
        }
        self.shot_dose = Some(lock);
    }

    /// Where a shot starting now takes its dose from (`dual-scale.md`):
    /// an unused capture that is this cup's dose → `scale`; a typed dose
    /// (or a capture a shot already used) → `typed`; else `profile`.
    fn dose_lock_now(&self) -> ShotDoseLock {
        let profile = self.target_source().map(|(p, _)| p);
        // A maintenance profile never holds this cup (setting a value on one
        // is refused), so the cup's typed dose doesn't apply to it.
        let (typed, typed_seq, reading) = self.cup_dose_inputs();
        let typed_lock = ShotDoseLock {
            source: DoseSource::Typed,
            weighed: None,
        };
        match cup_dose(typed, typed_seq, reading.as_ref()) {
            Some((_, true)) => {
                let Some(r) = reading else {
                    return typed_lock;
                };
                let f = &self.dose_follow;
                if f.claimed_seq == Some(r.seq) || f.expired_seq == Some(r.seq) {
                    return typed_lock;
                }
                let at = f
                    .capture
                    .filter(|c| c.seq == Some(r.seq))
                    .map_or(self.clock, |c| c.at);
                ShotDoseLock {
                    source: DoseSource::Scale,
                    weighed: Some((
                        r.g,
                        at,
                        self.dose_scale.codec.as_ref().map(|s| s.label().to_owned()),
                    )),
                }
            }
            Some((_, false)) => typed_lock,
            None => {
                let shell = self
                    .user_session
                    .shell_qc
                    .dose
                    .filter(|d| d.is_finite() && *d > 0.0);
                let own = profile.map(|p| p.dose);
                match shell {
                    Some(d) if own.is_none_or(|o| (o - d).abs() >= 0.05) => typed_lock,
                    _ => ShotDoseLock {
                        source: DoseSource::Profile,
                        weighed: None,
                    },
                }
            }
        }
    }

    /// Where the pending completed shot's dose came from, as its start
    /// locked it, until the shell takes that shot (`None` before then, or
    /// for a shot the core never saw start). Attributed captures are taken
    /// in completion order; the legacy path keeps the most recent one.
    /// A shot with no dose stamps none, but its lock is here.
    #[must_use]
    pub fn completed_dose_source(&self) -> Option<DoseSource> {
        self.pending_recipe_handoffs
            .iter()
            .find_map(|pending| pending.completed())
            .or(self.pending_shot.as_ref())?
            .dose
            .as_ref()
            .map(|d| d.source)
    }

    /// The shot completed: a capture held during it applies now, after the
    /// cup spent what the shot used.
    pub(crate) fn dose_shot_completed(&mut self, now: Duration, out: &mut CoreOutput) {
        if let Some(h) = self.user_session.cup.held_reading {
            let o = self.cup_release_held(now);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
            let held = self.dose_follow.held.take();
            // Dropped for a newer weigh since: that one stays the capture.
            if self
                .user_session
                .cup
                .dose_reading
                .is_some_and(|r| r.seq == h.seq)
            {
                let capture = held.filter(|c| c.seq == Some(h.seq)).unwrap_or(Capture {
                    g: h.g,
                    at: now,
                    wall_ms: h.at_ms,
                    seq: Some(h.seq),
                    brew: false,
                });
                self.dose_follow.capture = Some(capture);
                out.events.push(Event::FollowDose { dose_g: h.g });
            }
        }
        self.emit_dose_follow(out);
    }

    /// The stored shot `shot_id` was taken: it owns the claim its start made.
    pub(crate) fn dose_shot_taken(&mut self, shot_id: &str) {
        if let Some(claim) = &mut self.dose_follow.claim
            && claim.shot_id.is_none()
        {
            claim.shot_id = Some(shot_id.to_owned());
        }
    }

    /// The shell discarded shot `shot_id` (an aborted pull, a cleaning run),
    /// where it calls [`release_shot_grind`](Self::release_shot_grind): the
    /// capture it claimed is unused again, so the next shot records it as
    /// weighed. A no-op for any other shot.
    pub fn release_shot_dose(&mut self, shot_id: &str, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(claim) = self
            .dose_follow
            .claim
            .take_if(|c| c.shot_id.as_deref() == Some(shot_id))
        else {
            return out;
        };
        if self.dose_follow.claimed_seq == Some(claim.seq) {
            self.dose_follow.claimed_seq = claim.before;
            self.dose_follow.claimed_wall_ms = claim.before_wall_ms;
        }
        let o = self.cup_unspend_reading(claim.seq, crate::ms_to_duration(now_ms));
        out.events.extend(o.events);
        out.commands.extend(o.commands);
        self.emit_dose_follow(&mut out);
        out
    }

    // ── Buttons ─────────────────────────────────────────────────────────

    /// A press of a button on the dose scale: mapped with role `Dose`. Tare
    /// tares the dose scale; the shot's start and stop (Start / stop shot,
    /// Stop running), Next step and the shot timer are never the dose
    /// scale's.
    pub(crate) fn on_dose_scale_button(
        &mut self,
        press: ButtonPress,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        if self.read_only {
            return;
        }
        let Some(scale) = self.dose_scale.codec.as_ref() else {
            return;
        };
        let layout = scale.capabilities().buttons;
        let long = press.long && layout.is_some_and(|l| l.long_press);
        if self.dose_buttons.debounced(press.button, long, now) {
            return;
        }
        out.events.push(Event::DoseScaleButtonPressed {
            button: press.button,
        });
        let resolved = resolve_button_action(
            &self.scale_buttons.map,
            scale.label(),
            ScaleRole::Dose,
            press.button,
            long,
            ButtonContext::Any,
        );
        let asleep = self.de1_asleep();
        let (outcome, message) = match resolved.action {
            ButtonAction::Nothing if resolved.stored => (ButtonOutcome::Done, None),
            // Start / stop shot, Next step and the shot timer are the cup
            // scale's: never the dose scale's, even from a stored entry.
            action if action == ButtonAction::Nothing || !offered_on_dose(action) => {
                (ButtonOutcome::Unmapped, None)
            }
            ButtonAction::WakeSleep => self.button_wake_sleep(asleep, out),
            _ if asleep => (
                ButtonOutcome::Refused {
                    reason: ButtonRefusal::Asleep,
                },
                Some(ButtonRefusal::Asleep.message()),
            ),
            ButtonAction::Tare => {
                let tare = self.tare_dose_scale();
                out.events.extend(tare.events);
                out.commands.extend(tare.commands);
                (ButtonOutcome::Done, Some("Tared".to_owned()))
            }
            _ => (ButtonOutcome::Unmapped, None),
        };
        out.events.push(Event::ScaleButtonAction {
            role: ScaleRole::Dose,
            button: press.button,
            long,
            action: resolved.action,
            outcome,
            message,
        });
    }
}
