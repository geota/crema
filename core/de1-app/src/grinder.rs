//! The connected grinder: the core owns its driver, its grind detection and
//! the last completed grinds, like it owns the scale's codec. The shell owns
//! the radio and feeds bytes in.
//!
//! Lifecycle, from the shell's side:
//! 1. [`identify_device`] on a scan result (or [`connect_grinder`](CremaCore::connect_grinder)
//!    directly) once the link is up and the services are discovered;
//! 2. subscribe to [`GrinderUuids::notify`], then
//!    [`grinder_subscribed`](CremaCore::grinder_subscribed) and write its
//!    `Command::WriteGrinder` bytes in order (during a DE1 firmware flash
//!    there are none: the handshake comes on a tick once the flash ends);
//! 3. feed every notification as `Source::GrinderNotify`, and write any
//!    `Command::WriteGrinder` it returns (the preset export, once the grinder
//!    is idle); the core's tick drives the first-reading, silence and reply
//!    deadlines;
//! 4. on `Event::GrinderLinkDead`, drop the link and reconnect (a fresh
//!    driver); on `Event::GrinderUnsupported`, drop it and don't retry;
//! 5. on any drop, [`disconnect_grinder`](CremaCore::disconnect_grinder).
//!
//! The grinder is a device link, not DE1 session state: a DE1 reset keeps it.

use std::collections::VecDeque;
use std::time::Duration;

use de1_device::{DeviceKind, DeviceMatch, RegistryRow, ScanFilters};
use de1_domain::shot_grinder::{
    GRIND_ATTRIBUTION_WINDOW_MS, ObservationSource, ShotGrinderObservation,
};
use de1_grinder::{
    GRINDERS, GrindSession, GrindTracker, GrinderCapabilities, GrinderCommands, GrinderDriver,
    GrinderEvent, GrinderInfo, GrinderReading, GrinderUuids, GrinderWriteRefused, PresetSlot,
    RunKind, UnsupportedReason,
};
use de1_scale::Scale;
use de1_thermometer::{THERMOMETERS, ThermometerDriver};

use crate::CremaCore;
use crate::event::{Command, CoreOutput, Event, Source};

mod apply;
mod follow;
pub use apply::{GrinderApplyFailure, GrinderApplyStatus, GrinderApplyView};
use follow::{FollowInputs, Steadier, follow_status};
pub use follow::{FollowStatus, GrinderFollowView, STABLE_READINGS};

/// How many completed grinds and purges the core keeps.
pub const RECENT_GRINDS: usize = 20;

/// How often a handshake held by a firmware flash asks for a tick: the flash
/// can end with the DE1 gone, when the shells' regular tick has stopped.
const HELD_HANDSHAKE_RETRY: Duration = Duration::from_secs(5);

/// A handshake waiting for a DE1 firmware flash to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeldHandshake {
    max_packet: u32,
    /// When to look again.
    retry_at: Duration,
    /// A flash has held it once, so it is still owed on a read-only mirror:
    /// the gate would drop the writes, and they are sent only once.
    waited: bool,
}

/// The connected grinder's state in the core.
#[derive(Debug, Clone, Default)]
pub(crate) struct GrinderSlot {
    driver: Option<GrinderDriver>,
    /// Subscribed during a DE1 firmware flash: the handshake is still owed.
    held_handshake: Option<HeldHandshake>,
    tracker: GrindTracker,
    recent: VecDeque<GrindSession>,
    /// A reading arrived on this connection.
    live: bool,
    /// The driver trusts its reading as the grind (`physical`), fixed per
    /// connection from its capabilities.
    trusted: bool,
    /// What the grinder said about itself, kept across a drop for the shot
    /// observation.
    info: Option<GrinderInfo>,
    /// The latest reading on this connection.
    last_reading: Option<GrinderReading>,
    /// The grinder record the connected grinder is linked to (the shell's,
    /// per device; owner decision 7).
    linked: Option<String>,
    /// "Pause following" for this session (owner decision 3).
    paused: bool,
    /// A grinder was live this session.
    seen: bool,
    steadier: Steadier,
    /// The follow view last reported to the shells.
    view: GrinderFollowView,
    /// The (grind, Brew's grind then) a `FollowGrind` last asked for, so it
    /// isn't repeated at 5 Hz while the shell applies it.
    asked: Option<(String, Option<String>)>,
    /// The next follow value is a reconnect's: announce it if it changes
    /// Brew's grind (§5.2).
    announce: bool,
    /// The end time of the grind the last kept shot used: no second shot
    /// gets it.
    used_grind_ended_at: Option<u64>,
    /// The last shot taken with a grind, so a shell that discards it can
    /// give the grind back (review #554 S2).
    taken: Option<TakenGrind>,
    /// The capabilities last given to the shells (at identify, then by
    /// `GrinderCapabilitiesChanged`).
    capabilities: Option<GrinderCapabilities>,
    /// Grinder settings sync (GW2): the apply queue.
    apply: apply::ApplyQueue,
}

/// A grind a taken shot claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TakenGrind {
    shot_id: String,
    ended_at: u64,
    /// What was used before this shot claimed it.
    before: Option<u64>,
}

/// What a scanned or connected device is, across every kind: scales first
/// (their registry order is load-bearing), then grinders, then milk
/// thermometers.
#[must_use]
pub fn identify_device(
    advertised_name: &str,
    discovered_services: &[String],
) -> Option<DeviceMatch> {
    if let Some(scale) = Scale::identify(advertised_name, discovered_services) {
        return Some(DeviceMatch {
            kind: DeviceKind::Scale,
            model: scale.label().to_owned(),
        });
    }
    if let Some(grinder) = GrinderDriver::identify(advertised_name, discovered_services) {
        return Some(DeviceMatch {
            kind: DeviceKind::Grinder,
            model: grinder.model().to_owned(),
        });
    }
    // By name before the connect, by service after it.
    RegistryRow::find(THERMOMETERS, advertised_name)
        .map(|row| row.model)
        .or_else(|| ThermometerDriver::identify(discovered_services).map(|t| t.model()))
        .map(|model| DeviceMatch {
            kind: DeviceKind::Thermometer,
            model: model.to_owned(),
        })
}

/// A grinder's advertised name as a log, a status line or the screen may
/// show it: its model prefix only (`"BOOKOO MT80"`), never the suffix after
/// it, which may derive from the serial (REVIEW-565). `"grinder"` for a name
/// no grinder prefix matches. The full name stays where a reconnect needs it.
#[must_use]
pub fn grinder_shown_name(advertised_name: &str) -> String {
    ScanFilters::of(GRINDERS)
        .name_prefixes
        .iter()
        .find(|p| {
            advertised_name
                .get(..p.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(p))
        })
        .map_or_else(|| "grinder".to_owned(), |p| p.trim_end().to_owned())
}

/// The pre-connect scan filters for one kind (`Some`) or for every kind
/// (`None`, Android's one scanner). Web asks per kind, so the Grinder tab's
/// chooser lists no scales.
#[must_use]
pub fn device_scan_filters(kind: Option<DeviceKind>) -> ScanFilters {
    let mut filters = ScanFilters::default();
    if matches!(kind, None | Some(DeviceKind::Scale)) {
        let scales = Scale::scan_uuids();
        filters.extend(&scales.name_prefixes, &scales.service_uuids);
    }
    if matches!(kind, None | Some(DeviceKind::Grinder)) {
        let grinders = ScanFilters::of(GRINDERS);
        filters.extend(&grinders.name_prefixes, &grinders.service_uuids);
    }
    if matches!(kind, None | Some(DeviceKind::Thermometer)) {
        let thermometers = ScanFilters::of(THERMOMETERS);
        filters.extend(&thermometers.name_prefixes, &thermometers.service_uuids);
    }
    filters
}

impl CremaCore {
    /// Identify and connect a grinder from its advertised name and the GATT
    /// services the shell discovered. Returns its model id, or `None` when
    /// nothing matched. A second connect replaces the first (one grinder at a
    /// time); a grind it had running is dropped, unreported.
    pub fn connect_grinder(
        &mut self,
        advertised_name: &str,
        discovered_services: &[String],
    ) -> Option<String> {
        let driver = GrinderDriver::identify(advertised_name, discovered_services);
        let model = driver.as_ref().map(|d| d.model().to_owned());
        // A connect without a disconnect first: the old link ended. Its
        // outcome can't be said here; the next output clears the chip.
        let mut ended = CoreOutput::default();
        self.grinder_apply_link_ended(None, &mut ended);
        self.grinder.apply.note_unsaid(!ended.events.is_empty());
        self.grinder.held_handshake = None;
        self.grinder.capabilities = driver.as_ref().map(|d| self.shown_capabilities(d));
        self.grinder.trusted = self
            .grinder
            .capabilities
            .as_ref()
            .and_then(|c| c.setting.as_ref())
            .is_some_and(|s| s.physical);
        self.grinder.driver = driver;
        self.grinder.tracker = GrindTracker::new();
        self.grinder.live = false;
        self.grinder.last_reading = None;
        self.grinder.steadier.relink();
        model
    }

    /// The shell subscribed to the grinder's notify characteristic: the
    /// connect writes (the Motto's handshake) as `Command::WriteGrinder`, to
    /// write with response in order. `max_packet` is `min(MTU - 3, 512)`, or
    /// 20 when the MTU is unknown (web). Starts the first-reading deadline.
    ///
    /// A DE1 firmware flash holds the radio (the same hold as
    /// [`grinder_writes_allowed`](Self::grinder_writes_allowed)'s): the
    /// handshake and its deadline then wait, and go out on the first tick
    /// after the flash.
    pub fn grinder_subscribed(&mut self, max_packet: u32, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.grinder.held_handshake = self.grinder.driver.as_ref().map(|_| HeldHandshake {
            max_packet,
            retry_at: crate::ms_to_duration(now_ms),
            waited: false,
        });
        self.send_handshake(now_ms, &mut out);
        self.emit_wake(&mut out);
        self.gate_read_only(out)
    }

    /// Send the handshake owed, or keep it while a firmware flash holds the
    /// radio, or, once one has, while this core is a read-only mirror
    /// ([`held_handshake_deadline`](Self::held_handshake_deadline) asks for
    /// the tick to look again).
    fn send_handshake(&mut self, now_ms: u64, out: &mut CoreOutput) {
        let Some(held) = self.grinder.held_handshake else {
            return;
        };
        if self.firmware_locks_writes() || (held.waited && self.is_read_only()) {
            let now = crate::ms_to_duration(now_ms);
            if now >= held.retry_at {
                self.grinder.held_handshake = Some(HeldHandshake {
                    retry_at: now + HELD_HANDSHAKE_RETRY,
                    waited: true,
                    ..held
                });
            }
            return;
        }
        self.grinder.held_handshake = None;
        if let Some(driver) = &mut self.grinder.driver {
            let max_packet = usize::try_from(held.max_packet).unwrap_or(usize::MAX);
            for data in driver.connect_writes(max_packet, now_ms) {
                out.commands
                    .push(Command::WriteGrinder { data, apply: false });
            }
        }
    }

    /// When a held handshake next needs a tick.
    pub(crate) fn held_handshake_deadline(&self) -> Option<Duration> {
        self.grinder.held_handshake.map(|h| h.retry_at)
    }

    /// The grinder link dropped (or the user disconnected): drop the driver.
    /// A grind still running ends as `LinkLost` and is reported.
    pub fn disconnect_grinder(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.grinder.driver = None;
        self.grinder.held_handshake = None;
        self.grinder.capabilities = None;
        self.grinder.live = false;
        self.grinder.last_reading = None;
        self.grinder.steadier.relink();
        self.grinder_apply_link_ended(None, &mut out);
        if let Some(session) = self.grinder.tracker.link_lost() {
            self.complete_grind(session, &mut out);
        }
        self.drive_follow(&mut out);
        out
    }

    /// The grinder record the connected grinder is linked to (the shell's
    /// per-device link, §6.1; `None` = not linked). Follow mode needs it to
    /// match Brew's active grinder, and a shot's observation is stamped only
    /// on a shot of that grinder.
    pub fn set_grinder_link(&mut self, grinder_id: Option<String>) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.grinder.linked = grinder_id.filter(|id| !id.trim().is_empty());
        self.grinder.asked = None;
        // An apply trusts the link only on the connection it was set on
        // (any connect or drop clears it): shells set it again after each
        // connect. A waiting apply for the linked grinder goes at its next
        // reading (five a second).
        self.grinder.apply.linked(self.grinder.linked.is_some());
        self.drive_follow(&mut out);
        out
    }

    /// "Pause following for this session" (owner decision 3), or resume.
    /// Resuming takes the grinder's value again.
    pub fn set_grinder_follow_paused(&mut self, paused: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.grinder.paused = paused;
        self.grinder.asked = None;
        self.drive_follow(&mut out);
        out
    }

    /// Follow mode now (§5): what Brew's Grind cell shows.
    #[must_use]
    pub fn grinder_follow(&self) -> GrinderFollowView {
        self.follow_view()
    }

    /// The grinder record whose grind the collar sets: the linked one, while
    /// its grinder is live, trusted and not paused, whether or not it is the
    /// active grinder yet. A bag pick or grinder switch onto it leaves Brew's
    /// grind alone (`BagSelectInput::followed_grinder_id`, §5.3).
    #[must_use]
    pub fn followed_grinder_id(&self) -> Option<String> {
        let g = &self.grinder;
        (g.live && g.trusted && !g.paused)
            .then(|| g.linked.clone())
            .flatten()
    }

    fn follow_view(&self) -> GrinderFollowView {
        let g = &self.grinder;
        let status = follow_status(FollowInputs {
            linked: g.linked.as_deref(),
            active: self
                .user_session
                .shot_selections
                .grinder_id
                .as_deref()
                .filter(|a| !a.trim().is_empty()),
            live: g.live,
            seen: g.seen,
            trusted: g.trusted,
            paused: g.paused,
            steady: g.steadier.steady_this_link,
        });
        let off = status == FollowStatus::Off;
        GrinderFollowView {
            status,
            grinder_id: if off { None } else { g.linked.clone() },
            grind: if off { None } else { g.steadier.steady.clone() },
            moving: (g.live && !off).then(|| g.steadier.moving()),
            grind_rpm: g
                .last_reading
                .as_ref()
                .and_then(|r| r.grind_rpm)
                .filter(|_| !off),
        }
    }

    /// Report a changed follow view, and ask the shell to set Brew's grind
    /// when following and it differs (§5.2, §5.4).
    pub(crate) fn drive_follow(&mut self, out: &mut CoreOutput) {
        let view = self.follow_view();
        if view.status == FollowStatus::Following
            && let Some(grind) = view.grind.clone()
        {
            let brew = self.user_session.shot_selections.grind.clone();
            let same = brew
                .as_deref()
                .is_some_and(|b| de1_domain::same_grind(b, &grind));
            if !same {
                let ask = (grind.clone(), brew.clone());
                if self.grinder.asked.as_ref() != Some(&ask) {
                    out.events.push(Event::FollowGrind {
                        grind,
                        announce: self.grinder.announce && brew.is_some(),
                    });
                    self.grinder.asked = Some(ask);
                }
            }
            self.grinder.announce = false;
        }
        if view != self.grinder.view {
            self.grinder.view = view.clone();
            out.events
                .push(Event::GrinderFollowChanged { follow: view });
        }
    }

    /// What the connected grinder reported for a shot starting at
    /// `start_ms` (§4.2), for the shot of grinder record `shot_grinder`:
    /// 1. the newest completed grind (never a purge, decision 9) that ended
    ///    within 10 minutes before the start (decision 8) and that no earlier
    ///    shot used; else
    /// 2. the reading now, when the grinder is live; else nothing.
    ///
    /// Only for a shot of the grinder record the grinder is linked to: a
    /// shot on another grinder gets nothing (it wasn't ground on this one).
    ///
    /// Choosing doesn't use the grind up: the shot claims it when it is taken
    /// ([`Self::claim_taken_grind`]), and a shell that discards the shot gives
    /// it back ([`Self::release_shot_grind`]). The second value is the grind's
    /// end time, to claim with.
    pub(crate) fn grinder_observation_for_shot(
        &mut self,
        start_ms: u64,
        shot_grinder: Option<&str>,
    ) -> (Option<ShotGrinderObservation>, Option<u64>) {
        let observed = self.grinder_observation_inner(start_ms, shot_grinder);
        let ended_at = observed.as_ref().and_then(|(_, at)| *at);
        (observed.map(|(o, _)| o), ended_at)
    }

    fn grinder_observation_inner(
        &self,
        start_ms: u64,
        shot_grinder: Option<&str>,
    ) -> Option<(ShotGrinderObservation, Option<u64>)> {
        let g = &self.grinder;
        let linked = g.linked.as_deref()?;
        if shot_grinder != Some(linked) {
            return None;
        }
        let model = g.info.as_ref().map(|i| i.model.clone());
        let firmware = g.info.as_ref().and_then(|i| i.firmware.clone());
        let grind = g
            .recent
            .iter()
            .rev()
            .find(|s| s.kind == RunKind::Grind)
            .filter(|s| {
                s.ended_at <= start_ms
                    && start_ms - s.ended_at <= GRIND_ATTRIBUTION_WINDOW_MS
                    && g.used_grind_ended_at != Some(s.ended_at)
            });
        if let Some(s) = grind {
            return Some((
                ShotGrinderObservation {
                    source: ObservationSource::LastGrind,
                    model,
                    firmware,
                    setting: s.setting.as_ref().map(|v| v.value.clone()),
                    grind_rpm: s.grind_rpm,
                    feed_rpm: s.feed_rpm,
                    grind_ms: Some(s.duration_ms),
                    ended_before_shot_ms: u32::try_from(start_ms - s.ended_at).ok(),
                    preset: s.preset.map(preset_number),
                    humidity_pct: s.humidity_pct,
                },
                Some(s.ended_at),
            ));
        }
        if !g.live {
            return None;
        }
        let r = g.last_reading.as_ref()?;
        Some((
            ShotGrinderObservation {
                source: ObservationSource::AtShotStart,
                model,
                firmware,
                setting: r.setting.as_ref().map(|v| v.value.clone()),
                grind_rpm: r.grind_rpm,
                feed_rpm: r.feed_rpm,
                grind_ms: None,
                ended_before_shot_ms: None,
                preset: r.preset.map(preset_number),
                humidity_pct: r.humidity_pct,
            },
            None,
        ))
    }

    /// A taken shot (`shot_id`) claims the grind it was stamped with
    /// (`ended_at`): no later shot gets it.
    pub(crate) fn claim_taken_grind(&mut self, shot_id: &str, ended_at: u64) {
        let g = &mut self.grinder;
        g.taken = Some(TakenGrind {
            shot_id: shot_id.to_owned(),
            ended_at,
            before: g.used_grind_ended_at,
        });
        g.used_grind_ended_at = Some(ended_at);
    }

    /// The shell discarded shot `shot_id` (an aborted pull, a cleaning run):
    /// the grind it claimed goes back, so the next shot within the window
    /// gets it (review #554 S2). A no-op for any other shot.
    pub fn release_shot_grind(&mut self, shot_id: &str) {
        let g = &mut self.grinder;
        if let Some(t) = &g.taken
            && t.shot_id == shot_id
            && g.used_grind_ended_at == Some(t.ended_at)
        {
            g.used_grind_ended_at = t.before;
        }
    }

    /// The shell kept shot `shot_id` after all (the discard's Undo): it
    /// claims its grind again. A no-op for any other shot.
    pub fn claim_shot_grind(&mut self, shot_id: &str) {
        let g = &mut self.grinder;
        if let Some(t) = &g.taken
            && t.shot_id == shot_id
        {
            g.used_grind_ended_at = Some(t.ended_at);
        }
    }

    /// The connected grinder's GATT UUIDs. `None` with no grinder.
    #[must_use]
    pub fn grinder_uuids(&self) -> Option<GrinderUuids> {
        self.grinder.driver.as_ref().map(GrinderDriver::uuids)
    }

    /// What the connected grinder reports and accepts. `None` with no
    /// grinder. It accepts no command on a read-only mirror, nor once its
    /// session has stopped (unsupported firmware, a dead link): the gate
    /// refuses every one there.
    #[must_use]
    pub fn grinder_capabilities(&self) -> Option<GrinderCapabilities> {
        self.grinder
            .driver
            .as_ref()
            .map(|d| self.shown_capabilities(d))
    }

    fn shown_capabilities(&self, driver: &GrinderDriver) -> GrinderCapabilities {
        let mut capabilities = driver.capabilities();
        if self.is_read_only() || driver.may_write() == Err(GrinderWriteRefused::SessionEnded) {
            capabilities.commands = GrinderCommands::default();
        }
        capabilities
    }

    /// The last [`RECENT_GRINDS`] completed grinds and purges, oldest first.
    /// In memory only: a grind reaches storage through a shot.
    #[must_use]
    pub fn recent_grinds(&self) -> &VecDeque<GrindSession> {
        &self.grinder.recent
    }

    fn complete_grind(&mut self, session: GrindSession, out: &mut CoreOutput) {
        if self.grinder.recent.len() == RECENT_GRINDS {
            self.grinder.recent.pop_front();
        }
        self.grinder.recent.push_back(session.clone());
        out.events.push(Event::GrindCompleted { session });
    }

    /// Record a grinder notification in the capture, redacted by its driver,
    /// and return the frames recorded. With no driver there is nothing to
    /// redact with, so nothing is kept.
    pub(crate) fn capture_grinder(&mut self, data: &[u8], now_ms: u64) -> Vec<Vec<u8>> {
        let Some(driver) = &mut self.grinder.driver else {
            return Vec::new();
        };
        let frames = driver.redact_for_capture(data, now_ms);
        for frame in &frames {
            self.capture.record(Source::GrinderNotify, frame, now_ms);
        }
        frames
    }

    pub(crate) fn handle_grinder_notify(&mut self, data: &[u8], now_ms: u64, out: &mut CoreOutput) {
        let events = match &mut self.grinder.driver {
            Some(driver) => driver.on_notification(data, now_ms),
            None => return,
        };
        self.map_grinder_events(events, now_ms, out);
        self.request_preset_export(now_ms, out);
        // After the export, which goes first once per connection.
        self.pump_grinder_apply(now_ms, out);
    }

    /// The preset export, once per connection, at `Ready` if the grinder is
    /// idle, else at its first idle reading. Through the write gate like
    /// every grinder request.
    fn request_preset_export(&mut self, now_ms: u64, out: &mut CoreOutput) {
        if self.grinder_writes_allowed().is_err() {
            return;
        }
        let Some(driver) = &mut self.grinder.driver else {
            return;
        };
        let Some(frames) = driver.preset_export_writes(now_ms) else {
            return;
        };
        out.commands.extend(
            frames
                .into_iter()
                .map(|data| Command::WriteGrinder { data, apply: false }),
        );
        self.grinder_apply_export_asked();
    }

    /// The one gate every grinder request passes (#687): a grinder is
    /// connected; this core isn't a read-only mirror (another device drives
    /// it); no DE1 firmware update holds the radio; and the driver's own
    /// checks (confirmed firmware, a live session, nothing in flight, the
    /// grinder idle). Held-back frames would never go out, and the unanswered
    /// request would end the link 6.5 s later, so nothing is built.
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] naming the first hold.
    pub fn grinder_writes_allowed(&self) -> Result<(), GrinderWriteRefused> {
        let Some(driver) = &self.grinder.driver else {
            return Err(GrinderWriteRefused::SessionEnded);
        };
        if self.is_read_only() {
            return Err(GrinderWriteRefused::ReadOnly);
        }
        if self.firmware_locks_writes() {
            return Err(GrinderWriteRefused::FirmwareUpdating);
        }
        driver.may_write()
    }

    /// Set the grinder's grinding speed: its frames as `WriteGrinder`
    /// commands, to write with response in order, or why nothing was sent.
    /// The reply arrives as `GrinderWriteDone` or `GrinderWriteFailed`; none
    /// within 6.5 s of the last frame written ends the link. Report each
    /// frame written with [`grinder_frame_written`](Self::grinder_frame_written).
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] when nothing was sent (see
    /// [`grinder_writes_allowed`](Self::grinder_writes_allowed)).
    pub fn set_grinder_grind_rpm(
        &mut self,
        rpm: u32,
        now_ms: u64,
    ) -> Result<CoreOutput, GrinderWriteRefused> {
        self.grinder_write(|d| d.set_grind_rpm(rpm, now_ms))
    }

    /// Set the grinder's feeder speed, as
    /// [`set_grinder_grind_rpm`](Self::set_grinder_grind_rpm).
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] when nothing was sent.
    pub fn set_grinder_feed_rpm(
        &mut self,
        rpm: u32,
        now_ms: u64,
    ) -> Result<CoreOutput, GrinderWriteRefused> {
        self.grinder_write(|d| d.set_feed_rpm(rpm, now_ms))
    }

    /// Select a grinder preset or manual mode, as
    /// [`set_grinder_grind_rpm`](Self::set_grinder_grind_rpm).
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] when nothing was sent.
    pub fn select_grinder_preset(
        &mut self,
        slot: PresetSlot,
        now_ms: u64,
    ) -> Result<CoreOutput, GrinderWriteRefused> {
        self.grinder_write(|d| d.select_preset(slot, now_ms))
    }

    /// Every setter's path: the gate, then the driver's frames.
    fn grinder_write(
        &mut self,
        build: impl FnOnce(&mut GrinderDriver) -> Result<Vec<Vec<u8>>, GrinderWriteRefused>,
    ) -> Result<CoreOutput, GrinderWriteRefused> {
        self.grinder_writes_allowed()?;
        let driver = self
            .grinder
            .driver
            .as_mut()
            .ok_or(GrinderWriteRefused::SessionEnded)?;
        let mut out = CoreOutput::default();
        for data in build(driver)? {
            out.commands
                .push(Command::WriteGrinder { data, apply: false });
        }
        Ok(out)
    }

    /// The shell wrote one `WriteGrinder` frame at `now_ms`. A request's
    /// reply deadline runs from its last frame written, so frames held
    /// behind the machine's urgent writes don't eat into the wait. A no-op
    /// for the handshake and with no grinder.
    pub fn grinder_frame_written(&mut self, now_ms: u64) {
        if let Some(driver) = &mut self.grinder.driver {
            driver.frame_written(now_ms);
        }
    }

    /// Push the capabilities to the shells when they changed: the firmware
    /// was confirmed, filling `commands` (#687), the session stopped, or this
    /// core became or stopped being a read-only mirror (#969).
    fn refresh_grinder_capabilities(&mut self, out: &mut CoreOutput) {
        let now = self.grinder_capabilities();
        if now != self.grinder.capabilities
            && let Some(capabilities) = now.clone()
        {
            out.events
                .push(Event::GrinderCapabilitiesChanged { capabilities });
        }
        self.grinder.capabilities = now;
    }

    pub(crate) fn tick_grinder(&mut self, now_ms: u64, out: &mut CoreOutput) {
        let events = match &mut self.grinder.driver {
            Some(driver) => driver.tick(now_ms),
            None => return,
        };
        self.map_grinder_events(events, now_ms, out);
        self.send_handshake(now_ms, out);
        self.refresh_grinder_capabilities(out);
    }

    fn map_grinder_events(&mut self, events: Vec<GrinderEvent>, now_ms: u64, out: &mut CoreOutput) {
        for event in events {
            match event {
                GrinderEvent::Ready { info } => {
                    // A grinder seen before this session reconnected: its
                    // value replaces Brew's, announced if it changed (§5.2).
                    self.grinder.announce = self.grinder.seen;
                    self.grinder.live = true;
                    self.grinder.seen = true;
                    self.grinder.asked = None;
                    self.grinder.apply.device_reported(info.serial.as_deref());
                    self.grinder.info = Some(info.clone());
                    out.events.push(Event::GrinderReady { info });
                    self.refresh_grinder_capabilities(out);
                }
                GrinderEvent::Reading(reading) => {
                    let completed = self.grinder.tracker.on_reading(&reading);
                    if let Some(setting) = &reading.setting {
                        self.grinder.steadier.feed(&setting.value);
                    }
                    self.grinder.last_reading = Some(reading.clone());
                    out.events.push(Event::GrinderReading { reading });
                    if let Some(session) = completed {
                        self.complete_grind(session, out);
                    }
                    self.drive_follow(out);
                }
                GrinderEvent::Info(info) => {
                    self.grinder.apply.device_reported(info.serial.as_deref());
                    self.grinder.info = Some(info.clone());
                    out.events.push(Event::GrinderInfoChanged { info });
                    self.refresh_grinder_capabilities(out);
                }
                GrinderEvent::Unsupported {
                    reason: UnsupportedReason::FirmwareTooOld { found, min },
                } => {
                    out.events.push(Event::GrinderUnsupported {
                        firmware: found,
                        minimum: min,
                    });
                    self.refresh_grinder_capabilities(out);
                }
                GrinderEvent::LinkDead { reason } => {
                    self.grinder.live = false;
                    out.events.push(Event::GrinderLinkDead { reason });
                    self.refresh_grinder_capabilities(out);
                    self.grinder_apply_link_ended(Some(reason), out);
                    self.drive_follow(out);
                }
                GrinderEvent::WriteDone { write } => {
                    out.events.push(Event::GrinderWriteDone { write });
                    self.grinder_apply_reply(&write, None, now_ms, out);
                }
                GrinderEvent::WriteFailed { write, error } => {
                    let message = format!("The grinder refused {write}: {error}");
                    out.events.push(Event::GrinderWriteFailed {
                        write,
                        error: error.clone(),
                        message,
                    });
                    self.grinder_apply_reply(&write, Some(&error), now_ms, out);
                }
                GrinderEvent::Presets(presets) => {
                    self.grinder_apply_presets(presets.clone());
                    out.events.push(Event::GrinderPresets { presets });
                }
                // A driver event this core doesn't surface yet.
                _ => {}
            }
        }
    }
}

/// A preset slot as the shot stores it: `-1` = manual mode.
fn preset_number(slot: PresetSlot) -> i8 {
    match slot {
        PresetSlot::Manual => -1,
        PresetSlot::Slot { index } => i8::try_from(index).unwrap_or(i8::MAX),
    }
}

#[cfg(test)]
mod tests;
