//! The milk probe: one view over the Bengle's wired probe and a BLE milk
//! thermometer, and the steam stop it drives (milk-probes spec §3.1 to §3.6;
//! build-order row MP4, #852). Alpha.
//!
//! The rules of the stop live in [`de1_domain::milk_stop`]. This module feeds
//! them and carries out what they ask:
//!
//! - **One probe.** decaid's rule (`steam_sequencer.dart:139-152`): the Bengle
//!   wired probe when present, else the connected BLE thermometer. Each
//!   connection gets a new [`ProbeBinding`] generation, so nothing from an
//!   old link counts.
//! - **The app's stop is an Idle request** through the request gate, owed and
//!   retried by the stop supervisor ([`crate::stop_control`]) as any other
//!   leg's. It never writes the steam timer.
//! - **Off where it isn't proven.** On a DE1 with a Group Head Controller, or
//!   whose `GhcInfo` hasn't been read, the app shows "Stop now" and the timer
//!   stops (P7).
//! - **The Bengle's own target** (`TargetMilkTemp`) is written only on an idle
//!   Bengle, read back, and 0 whenever no wired-probe stop is wanted (de1app
//!   `de1_comms.tcl:1982-1986`), so an old target can't stop a later steam.
//! - **Only once the person says yes** (X57). The shell sends
//!   [`CremaCore::set_milk_stop_target`] its "Stop at" only then; with none, no
//!   probe stops a steam, and taking it back drops a stop already owed.
//! - **A recipe's step "for a time" keeps its time.** Only a step by milk is
//!   stopped by the probe, at its own finish; the finish a timed step happens
//!   to carry reaches neither the app's stop nor the Bengle's.
//! - **Never a calibration steam.** The person stops it, or the timer.
//! - **Nothing makes a running steam longer.** A higher "Stop at" is for the
//!   next one. −5 s takes 5 s off the probe's stop and off the timer's.
//! - **The timer is always the backstop.** With a probe that will stop the
//!   steam, the time from milk weight is stretched
//!   ([`de1_domain::probe_backstop_s`], P3) on the packet's idle-only rule.
//!   Where only a "Stop now" cue is possible it isn't: the timer is the stop.
//!
//! # One physical steam session
//!
//! The authority to stop belongs to the steam the core saw begin:
//!
//! - A steam first seen already flowing (the app started mid-steam, or a
//!   core reset) never gets an app stop, only the cue.
//! - A stop owed when the DE1 link drops is kept, and goes out after the
//!   reconnect only if this is still that steam: its machine timer can't have
//!   run out yet, and a probe reading taken after the reconnect still shows
//!   hot milk. Otherwise it is dropped and the DE1's timer stops, so a steam
//!   begun during the outage is never stopped by the last one's request.
//!
//! # What it leaves behind
//!
//! Ten seconds after steam stops (for the carryover peak), the session is
//! taken once: its [`MilkProbeRecord`] joins the steam stop already filed for
//! that DE1 ([`Event::MilkProbeRecorded`]), and its lead sample teaches the
//! thermometer that fired, by the id it had then
//! ([`Event::MilkLeadChanged`]).

use std::time::Duration;

use de1_domain::milk_stop::{
    BENGLE_WIRED_LEAD, HOT_PROBE_MARGIN_C, MilkReading, MilkStop, MilkStopConfig, MilkStopFire,
    MilkStopPath, MilkStopState, MilkStopWait, MilkTarget, PEAK_WINDOW, ProbeBinding, ProbeSource,
    SteamEnd, StopOutcome, choose_path,
};
use de1_domain::session::ActiveMode;
use de1_domain::start_policy::ghc_byte;
use de1_domain::stop::{StopCause, StopState};
use de1_domain::{
    MilkDisarmReason, MilkLeadModel, MilkProbeRecord, STEAM_TIME_MAX_S, StopReason,
    probe_backstop_s, steam_is_flowing,
};
use de1_protocol::{
    BengleShotSample, MachineState, MmrRegister, StateInfo, TARGET_MILK_TEMP_MAX_RAW,
    is_bengle_model, target_milk_temp_from_raw, target_milk_temp_raw,
};
use de1_thermometer::{ThermometerDriver, ThermometerEvent, ThermometerUuids};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::{
    Command, CoreOutput, CremaCore, Event, STEAM_TIMEOUT_MAX_S, duration_to_ms, mmr_write_command,
};

/// Samples in a row with no wired reading before the probe counts as
/// unplugged: one bad sample must not end a session's stop (Crema's own).
const WIRED_ABSENT_SAMPLES: u8 = 3;
/// The wired probe's stream silent this long: gone, as a BLE link
/// ([`de1_thermometer::LINK_SILENT_MS`]).
const WIRED_SILENT: Duration = Duration::from_millis(de1_thermometer::LINK_SILENT_MS);
/// How long a `TargetMilkTemp` read-back may take before the write counts as
/// lost.
const TARGET_REPLY_DEADLINE: Duration = Duration::from_secs(5);
/// Writes of one target before giving up on the link: the app stops instead.
const TARGET_MAX_WRITES: u8 = 3;
/// The DE1's timer counts as what stopped the steam from this much before
/// its time: steam's start and end each reach the app up to a state report
/// late.
pub(crate) const TIMER_SLACK_S: f32 = 1.0;
/// The lead model's key for the Bengle's wired probe.
const WIRED_DEVICE: &str = "bengle-wired";
/// The shown reading moves by this much before the view is sent again, °C.
const VIEW_STEP_C: f32 = 0.1;

/// Where the milk probe stands, for the Steam card (spec §3.5).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MilkProbeStatus {
    /// No probe connected, or it hasn't read anything yet.
    NoProbe,
    /// A probe reads, and no steam session is running. One too hot for the
    /// next steam's stop is [`ProbeHot`](Self::ProbeHot).
    Ready,
    /// A steam session runs with no probe stop: no target, or a probe that
    /// came without one.
    Off,
    /// Steam isn't flowing yet, or paused.
    Waiting,
    /// No two fresh readings agree yet.
    NoReading,
    /// "Probe reading stale".
    Stale,
    /// "Probe already at 58 °C · stopping on the timer"; before a steam, "Put
    /// the probe in cold milk first".
    ProbeHot,
    /// Steam has just begun.
    Settling,
    /// The stop is armed.
    Armed,
    /// The probe reached the target and Crema asked the DE1 to stop.
    Stopping,
    /// The target is reached and Crema may not stop this machine: "Stop now".
    StopNow,
    /// "Probe lost · stopping on the timer".
    ProbeLost,
    /// "Probe reading dropped · check it's in the milk".
    ReadingDropped,
}

/// The milk probe as the Steam card shows it. A remote shows the hub's.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MilkProbeView {
    /// Where it stands.
    pub status: MilkProbeStatus,
    /// The selected probe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<ProbeSource>,
    /// Its battery, percent, when it reports one (MEATER).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_pct: Option<u8>,
    /// What it reads now, °C; absent once the reading is old.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milk_c: Option<f32>,
    /// Where steam stops, °C: the running session's, else the next one's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_c: Option<f32>,
    /// Who stops steam: the running session's path, else what the next one
    /// would take now.
    pub path: MilkStopPath,
    /// The Bengle doesn't hold the target yet: "Bengle stops at 60 °C from
    /// the next steam".
    pub firmware_pending: bool,
    /// The DE1's steam timer, whole seconds: the running steam's, else the
    /// next one's. With a probe in charge it is the backstop behind it.
    /// Absent with no probe, or while what the DE1 holds isn't known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_s: Option<f32>,
    /// That time was worked out from milk: else it is one somebody chose, and
    /// "may stop first".
    #[serde(default)]
    pub timer_from_milk: bool,
    /// The seconds −5 s took off the probe's stop: "5 s sooner than 60 °C,
    /// this steam only".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sooner_s: Option<f32>,
    /// What the target was before that, °C.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sooner_than_c: Option<f32>,
    /// The last steam with a probe, until the next one starts: "Stopped at
    /// 60 °C", with its peak some 10 s later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<MilkProbeRecord>,
}

impl MilkProbeView {
    fn none() -> Self {
        Self {
            status: MilkProbeStatus::NoProbe,
            source: None,
            battery_pct: None,
            milk_c: None,
            target_c: None,
            path: MilkStopPath::Off,
            firmware_pending: false,
            timer_s: None,
            timer_from_milk: false,
            sooner_s: None,
            sooner_than_c: None,
            done: None,
        }
    }
}

/// The connected BLE thermometer.
#[derive(Debug, Clone)]
struct BleProbe {
    driver: ThermometerDriver,
    /// The shell's id for it, the key its learned lead is kept under.
    device_id: String,
    generation: u32,
    /// It has read something on this link, and the link isn't dead.
    live: bool,
}

/// The Bengle's wired probe on this DE1 link.
#[derive(Debug, Clone, Copy)]
struct WiredProbe {
    generation: u32,
    /// Samples in a row without a reading.
    absent: u8,
    last_seen: Duration,
}

/// The selected probe's newest reading on its binding.
#[derive(Debug, Clone, Copy)]
struct LastReading {
    probe: ProbeBinding,
    celsius: f32,
    at: Duration,
}

/// The Bengle's `TargetMilkTemp` on this link: raw tenths of a degree.
#[derive(Debug, Clone, Copy, Default)]
struct FirmwareTarget {
    /// What the last read said, with no newer write since.
    held: Option<u32>,
    /// Written and not read back yet, and when.
    sent: Option<(u32, Duration)>,
    /// Read replies still to come: only the last one speaks for the last
    /// write.
    reads_out: u8,
    /// The value last wanted, and its writes so far.
    wanted: Option<u32>,
    writes: u8,
}

/// What a steam is for, as the probe's stop sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum MilkAsk {
    /// The Steam card's "Stop at".
    Card,
    /// A recipe's step by milk: its finish, °C.
    Finish(f32),
    /// A recipe's step "for a time": no probe stop.
    Timed,
    /// The calibration sheet's: the person stops it, so no probe stop.
    Calibration,
}

/// One steam session's probe stop.
#[derive(Debug, Clone)]
struct MilkSession {
    stop: MilkStop,
    ask: MilkAsk,
    /// Its timer was worked out from milk.
    timer_from_milk: bool,
    /// The probe it is bound to and the lead model's key for it. Both stay as
    /// they were when the stop fired.
    probe: Option<ProbeBinding>,
    device: Option<String>,
    battery_pct: Option<u8>,
    /// The core saw this steam begin. Without it nothing stops, nothing is
    /// recorded and nothing learned.
    seen: bool,
    /// The user's Stop.
    user_stopped: bool,
    /// The DE1 link dropped during it: when it really ended isn't known.
    link_dropped: bool,
    /// The probe was too hot to arm when it began, so its timer wasn't
    /// stretched.
    began_hot: bool,
}

/// A steam session that ended, until its carryover peak is in.
#[derive(Debug, Clone)]
struct FinishedMilk {
    session: MilkSession,
    outcome: StopOutcome,
    /// The stop record it belongs to, Unix ms.
    at_ms: i64,
    /// The DE1's firmware build then.
    firmware: Option<u32>,
    due: Duration,
}

/// The milk probe's state. Survives a DE1 reset but for what the DE1 link
/// owned ([`MilkProbe::link_lost`]) and the target.
#[derive(Debug, Default)]
pub(crate) struct MilkProbe {
    /// The Steam card's "Stop at", °C. `None`, as it starts: no stop.
    target_c: Option<f32>,
    ble: Option<BleProbe>,
    wired: Option<WiredProbe>,
    /// The last generation given out; never reused.
    generation: u32,
    /// The selection as last applied to the session.
    selected: Option<ProbeBinding>,
    last: Option<LastReading>,
    firmware: FirmwareTarget,
    session: Option<MilkSession>,
    /// A stop owed across a dropped link waits for proof that this is still
    /// its steam.
    return_check: bool,
    finished: Option<FinishedMilk>,
    /// The last steam's record, for the view.
    done: Option<MilkProbeRecord>,
    leads: MilkLeadModel,
    view: Option<MilkProbeView>,
}

impl MilkProbe {
    fn next_generation(&mut self) -> u32 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn wired_binding(&self) -> Option<ProbeBinding> {
        self.wired.map(|w| ProbeBinding {
            source: ProbeSource::BengleWired,
            generation: w.generation,
        })
    }

    fn ble_binding(&self) -> Option<ProbeBinding> {
        let ble = self.ble.as_ref().filter(|b| b.live)?;
        Some(ProbeBinding {
            source: ble_source(&ble.driver),
            generation: ble.generation,
        })
    }

    /// The probe to use: the wired one when present (see the module docs).
    fn choose(&self) -> Option<ProbeBinding> {
        self.wired_binding().or_else(|| self.ble_binding())
    }

    /// `probe` is still connected, selected or not.
    fn connected(&self, probe: ProbeBinding) -> bool {
        self.wired_binding() == Some(probe) || self.ble_binding() == Some(probe)
    }

    /// The lead model's key for `probe`, its lead and its battery.
    fn device(&self, probe: ProbeBinding) -> (Option<String>, Duration, Option<u8>) {
        if probe.source == ProbeSource::BengleWired {
            let lead = self.leads.lead(WIRED_DEVICE, BENGLE_WIRED_LEAD);
            return (Some(WIRED_DEVICE.to_owned()), lead, None);
        }
        let Some(ble) = &self.ble else {
            return (None, Duration::ZERO, None);
        };
        (
            Some(ble.device_id.clone()),
            self.leads.lead(&ble.device_id, ble.driver.stop_lead()),
            ble.driver.info().battery_pct,
        )
    }

    /// The DE1 link dropped: the wired probe and the Bengle's target went
    /// with it. The steam session, and a stop it owes, stay.
    fn link_lost(&mut self) {
        self.wired = None;
        self.firmware = FirmwareTarget::default();
        if let Some(session) = &mut self.session {
            session.link_dropped = true;
        }
    }

    /// [`CremaCore::reset`]: no steam session survives. A finished one waits
    /// on for its record. The stop is off again until a shell turns it on.
    pub(crate) fn reset(&mut self) {
        self.link_lost();
        self.target_c = None;
        self.session = None;
        self.done = None;
        self.return_check = false;
        self.selected = self.choose();
    }
}

/// A target both the app and the Bengle can stop at: the Bengle takes none
/// over 85 °C, and a higher one would end its steam before the app's (#1095).
fn stop_target(celsius: f32) -> Option<MilkTarget> {
    let most = target_milk_temp_from_raw(TARGET_MILK_TEMP_MAX_RAW)?;
    MilkTarget::new(MilkTarget::new(celsius)?.celsius().min(most))
}

/// The timer behind a probe that will stop the steam (P3): the 120 s cap holds
/// for one worked out from milk; a longer one the user chose is theirs to keep.
fn backstop_s(estimate_s: Option<f32>, user_s: f32) -> f32 {
    let bound = match estimate_s {
        Some(_) => STEAM_TIME_MAX_S,
        None => STEAM_TIME_MAX_S.max(user_s).min(STEAM_TIMEOUT_MAX_S),
    };
    probe_backstop_s(estimate_s, user_s, bound).round()
}

fn ble_source(driver: &ThermometerDriver) -> ProbeSource {
    if driver.model() == de1_thermometer::meater::MODEL {
        ProbeSource::Meater
    } else {
        ProbeSource::DecentTemp
    }
}

impl CremaCore {
    // ── What applies now ─────────────────────────────────────────────────

    /// What the next steam is for.
    fn milk_ask(&self) -> MilkAsk {
        if self.steam_milk.timers.is_calibrating() {
            return MilkAsk::Calibration;
        }
        match self.overlay_steam() {
            None => MilkAsk::Card,
            Some(step) if step.milk_g.is_some() => MilkAsk::Finish(step.finish_c),
            Some(_) => MilkAsk::Timed,
        }
    }

    /// Where a steam for `ask` stops, °C. With the Steam card's "Stop at" off
    /// no probe stops a steam, a step's included. It starts off, and is off
    /// again after a reset, until a shell turns it on (the opt-in, X57).
    fn milk_target_for(&self, ask: MilkAsk) -> Option<MilkTarget> {
        let card_c = self.milk_probe.target_c?;
        match ask {
            MilkAsk::Card => stop_target(card_c),
            MilkAsk::Finish(finish_c) => stop_target(finish_c),
            MilkAsk::Timed | MilkAsk::Calibration => None,
        }
    }

    /// Where the next steam stops, °C.
    fn milk_target(&self) -> Option<MilkTarget> {
        self.milk_target_for(self.milk_ask())
    }

    /// An app Idle request is known to stop steam on this DE1: no Group Head
    /// Controller, and that has been read (P7, decision 15).
    pub(crate) fn app_stops_steam(&self) -> bool {
        self.de1_ghc_info.is_some_and(|word| ghc_byte(word) == 0)
    }

    /// The Bengle holds `target` (its read-back says so).
    fn milk_firmware_confirmed(&self, target: Option<MilkTarget>) -> bool {
        let held = self
            .milk_probe
            .firmware
            .held
            .and_then(target_milk_temp_from_raw);
        target
            .zip(held)
            .is_some_and(|(t, held)| (t.celsius() - held).abs() < 0.05)
    }

    /// The Bengle itself would stop a steam starting now, by its own probe.
    pub(crate) fn firmware_stops_milk(&self) -> bool {
        choose_path(&self.milk_config()) == MilkStopPath::Firmware
    }

    /// What a steam starting now would be given.
    fn milk_config(&self) -> MilkStopConfig {
        let target = self.milk_target();
        let probe = self.milk_probe.selected;
        MilkStopConfig {
            target,
            probe,
            firmware_confirmed: self.milk_firmware_confirmed(target),
            lead: probe.map_or(Duration::ZERO, |p| self.milk_probe.device(p).1),
            app_stop_verified: self.app_stops_steam(),
        }
    }

    /// The steam timeout to hold while idle (P3). `estimate_s` is the time
    /// from milk weight, if any, and `user_s` the user's own. Stretched only
    /// when the probe will stop the steam; where Crema can only show "Stop
    /// now", or the probe is too hot to arm, the timer stays the stop.
    pub(crate) fn milk_backstop(&self, estimate_s: Option<f32>, user_s: f32) -> f32 {
        let stops = matches!(
            choose_path(&self.milk_config()),
            MilkStopPath::Firmware | MilkStopPath::App
        );
        // The packet is fixed while steam runs, so its first judgement holds.
        let hot = self
            .milk_probe
            .session
            .as_ref()
            .map_or_else(|| self.milk_probe_hot(), |s| s.began_hot);
        if self.read_only || !stops || hot {
            return estimate_s.unwrap_or(user_s);
        }
        backstop_s(estimate_s, user_s)
    }

    /// The timer behind the probe for a recipe's step by milk, for its editor:
    /// `None` when no probe would stop it. The step isn't the pending one, so
    /// a Bengle counts by its wired probe, not by the target it holds now.
    pub(crate) fn milk_backstop_preview(
        &self,
        estimate_s: Option<f32>,
        user_s: f32,
    ) -> Option<f32> {
        let probe = self.milk_probe.selected?;
        (self.milk_probe.target_c.is_some()
            && (self.app_stops_steam() || probe.source == ProbeSource::BengleWired))
            .then(|| backstop_s(estimate_s, user_s))
    }

    /// The selected probe last read within [`HOT_PROBE_MARGIN_C`] of the next
    /// steam's target: not cold milk, so the stop won't arm on it.
    fn milk_probe_hot(&self) -> bool {
        self.milk_target()
            .zip(self.milk_probe.last)
            .is_some_and(|(target, last)| {
                self.milk_probe.selected == Some(last.probe)
                    && last.celsius >= target.celsius() - HOT_PROBE_MARGIN_C
            })
    }

    // ── The probe ────────────────────────────────────────────────────────

    /// Connect a BLE milk thermometer from the services the shell discovered
    /// on it. Returns its model id, or `None` when none of them is one
    /// Crema knows. `device_id` is the shell's stable id for it (its address
    /// or Web Bluetooth id): its learned lead is kept under it. A second
    /// connect replaces the first.
    pub fn connect_thermometer(
        &mut self,
        device_id: &str,
        discovered_services: &[String],
    ) -> Option<String> {
        let driver = ThermometerDriver::identify(discovered_services);
        let model = driver.as_ref().map(|d| d.model().to_owned());
        let generation = self.milk_probe.next_generation();
        self.milk_probe.ble = driver.map(|driver| BleProbe {
            driver,
            device_id: device_id.to_owned(),
            generation,
            live: false,
        });
        model
    }

    /// The shell subscribed to the thermometer's notify characteristic: the
    /// first-reading deadline runs from here.
    pub fn thermometer_subscribed(&mut self, now_ms: u64) {
        if let Some(ble) = &mut self.milk_probe.ble {
            ble.driver.start(now_ms);
        }
    }

    /// The thermometer link dropped, or the user disconnected it. A running
    /// probe stop on it disarms and the timer stops the steam (P4).
    pub fn disconnect_thermometer(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.milk_probe.ble = None;
        self.milk_update(&mut out);
        self.steam_milk_update(&mut out);
        self.drive_shot_settings(&mut out, false);
        self.gate_read_only(out)
    }

    /// The connected thermometer's GATT UUIDs. `None` with none.
    #[must_use]
    pub fn thermometer_uuids(&self) -> Option<ThermometerUuids> {
        self.milk_probe.ble.as_ref().map(|b| b.driver.uuids())
    }

    /// Set the Steam card's "Stop at", °C, once the person has said that the
    /// probe may stop steam (X57); `None` until then, and when they take it
    /// back: no probe stops a steam, a recipe step's included. It is off until
    /// a shell sets one, and again after [`reset`](Self::reset), so set it on
    /// every connect.
    ///
    /// A running steam takes `None` at once, with a stop it still owes, and a
    /// lower target; a higher one is for the next steam. The Bengle and the
    /// timer get theirs on the next Idle: a Bengle already told a target stops
    /// this steam at it.
    pub fn set_milk_stop_target(&mut self, target_c: Option<f32>) -> CoreOutput {
        let mut out = CoreOutput::default();
        let target = target_c.and_then(stop_target);
        self.milk_probe.target_c = target.map(MilkTarget::celsius);
        if target.is_none() {
            let withdrawn = self.milk_withdraw(&mut out);
            if let Some(session) = &mut self.milk_probe.session {
                session.stop.turn_off(withdrawn);
            }
        } else if let Some(ask) = self.milk_probe.session.as_ref().map(|s| s.ask) {
            let target = self.milk_target_for(ask);
            if let Some(session) = &mut self.milk_probe.session {
                session.stop.set_target(target);
            }
        }
        self.milk_update(&mut out);
        self.steam_milk_update(&mut out);
        self.drive_shot_settings(&mut out, false);
        self.gate_read_only(out)
    }

    /// The milk probe now (the last [`Event::MilkProbe`]).
    #[must_use]
    pub fn milk_probe_view(&self) -> MilkProbeView {
        self.milk_probe
            .view
            .clone()
            .unwrap_or_else(MilkProbeView::none)
    }

    /// [`milk_probe_view`](Self::milk_probe_view) as JSON, for the relay's
    /// snapshot and its `milkProbe` frame.
    #[must_use]
    pub fn milk_probe_view_json(&self) -> String {
        serde_json::to_string(&self.milk_probe_view()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Every thermometer's learned lead, one device-local document: the shell
    /// replaces its saved copy on each [`Event::MilkLeadChanged`] and loads
    /// it at start-up.
    #[must_use]
    pub fn milk_lead_json(&self) -> String {
        serde_json::to_string(&self.milk_probe.leads).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Load [`milk_lead_json`](Self::milk_lead_json)'s document; one that
    /// doesn't parse loads empty.
    pub fn load_milk_lead_json(&mut self, json: Option<&str>) {
        self.milk_probe.leads = json
            .and_then(|j| serde_json::from_str(j).ok())
            .unwrap_or_default();
    }

    /// A thermometer notification.
    pub(crate) fn handle_thermometer_notify(
        &mut self,
        data: &[u8],
        now: Duration,
        out: &mut CoreOutput,
    ) {
        if self.read_only {
            return;
        }
        let Some(ble) = &mut self.milk_probe.ble else {
            return;
        };
        let events = ble.driver.on_notify(data, duration_to_ms(now));
        self.map_thermometer_events(events, now, out);
    }

    /// A thermometer battery read or notification.
    pub(crate) fn handle_thermometer_battery(&mut self, data: &[u8]) {
        if let Some(ble) = &mut self.milk_probe.ble {
            // The view shows it.
            let _ = ble.driver.on_battery(data);
        }
    }

    fn map_thermometer_events(
        &mut self,
        events: Vec<ThermometerEvent>,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        for event in events {
            match event {
                ThermometerEvent::Ready { info } => {
                    out.events.push(Event::ThermometerReady { info })
                }
                ThermometerEvent::Reading(reading) => {
                    if let Some(ble) = &mut self.milk_probe.ble {
                        ble.live = true;
                    }
                    self.milk_select(now);
                    if let Some(probe) = self.milk_probe.ble_binding() {
                        self.milk_reading(probe, reading.celsius, now, out);
                    }
                }
                ThermometerEvent::LinkDead { reason } => {
                    let Some(ble) = &mut self.milk_probe.ble else {
                        continue;
                    };
                    ble.live = false;
                    let device_id = ble.device_id.clone();
                    self.milk_select(now);
                    out.events
                        .push(Event::ThermometerLinkDead { device_id, reason });
                }
                _ => {}
            }
        }
    }

    /// A Bengle `0xA013` sample. Only its milk probe is used: shot telemetry
    /// stays on the classic sample.
    pub(crate) fn handle_bengle_sample(
        &mut self,
        data: &[u8],
        now: Duration,
        out: &mut CoreOutput,
    ) {
        if self.read_only {
            return;
        }
        let sample = match BengleShotSample::decode(data) {
            Ok(sample) => sample,
            Err(e) => {
                out.events.push(Event::DecodeError {
                    message: e.to_string(),
                });
                return;
            }
        };
        let Some(celsius) = sample.milk_c() else {
            if let Some(wired) = &mut self.milk_probe.wired {
                wired.absent = wired.absent.saturating_add(1);
                wired.last_seen = now;
                if wired.absent >= WIRED_ABSENT_SAMPLES {
                    self.milk_probe.wired = None;
                    self.milk_select(now);
                }
            }
            return;
        };
        if let Some(wired) = &mut self.milk_probe.wired {
            wired.absent = 0;
            wired.last_seen = now;
        } else {
            let generation = self.milk_probe.next_generation();
            self.milk_probe.wired = Some(WiredProbe {
                generation,
                absent: 0,
                last_seen: now,
            });
            self.milk_select(now);
        }
        if let Some(probe) = self.milk_probe.wired_binding() {
            self.milk_reading(probe, celsius, now, out);
        }
    }

    /// Apply the selection rule; a running session follows it. The session's
    /// own probe going disarms it for good; another one appearing only
    /// rebinds it.
    fn milk_select(&mut self, now: Duration) {
        let chosen = self.milk_probe.choose();
        if chosen == self.milk_probe.selected {
            return;
        }
        self.milk_probe.selected = chosen;
        let bound = self.milk_probe.session.as_ref().and_then(|s| s.probe);
        let lost = bound.is_some_and(|b| !self.milk_probe.connected(b));
        let next = chosen.map(|p| (p, self.milk_probe.device(p)));
        let Some(session) = &mut self.milk_probe.session else {
            return;
        };
        if lost {
            session.stop.on_probe_lost(duration_to_ms(now));
        }
        // Once fired, the record and the lead stay the probe's that fired.
        if let Some((probe, (device, lead, battery_pct))) = next
            && !matches!(
                session.stop.state(duration_to_ms(now)),
                MilkStopState::Fired(_)
            )
        {
            session.stop.on_probe_attached(probe, lead);
            session.probe = Some(probe);
            session.device = device;
            session.battery_pct = battery_pct;
        }
    }

    /// A reading from `probe`: the running session's stop, a finished one's
    /// peak, and the proof a returned link waits for.
    fn milk_reading(
        &mut self,
        probe: ProbeBinding,
        celsius: f32,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        // The Bengle's raw U16 can decode to 655.35 °C.
        let Some(reading) = MilkReading::new(celsius) else {
            return;
        };
        let at_ms = duration_to_ms(now);
        if self.milk_probe.selected == Some(probe) {
            self.milk_probe.last = Some(LastReading {
                probe,
                celsius,
                at: now,
            });
        }
        if let Some(finished) = &mut self.milk_probe.finished {
            // Its stop is settled: only the readings count.
            let _ = finished.session.stop.on_reading(probe, reading, at_ms);
        }
        self.milk_withdraw_unverified(out);
        self.milk_prove_return(probe, celsius, now, out);
        let fired = self
            .milk_probe
            .session
            .as_mut()
            .and_then(|s| s.stop.on_reading(probe, reading, at_ms));
        self.milk_carry_out(fired, now, out);
    }

    /// −5 s: the probe's stop comes that much sooner too.
    pub(crate) fn milk_stop_sooner(&mut self, by: Duration, now: Duration, out: &mut CoreOutput) {
        let fired = self
            .milk_probe
            .session
            .as_mut()
            .and_then(|s| s.stop.stop_sooner(by, duration_to_ms(now)));
        self.milk_carry_out(fired, now, out);
        self.milk_show(out);
    }

    fn milk_carry_out(&mut self, fired: Option<MilkStopFire>, now: Duration, out: &mut CoreOutput) {
        if matches!(fired, Some(MilkStopFire::Probe | MilkStopFire::ProbeBackup))
            && self.steam_session_open()
        {
            self.push_stop(Some(StopReason::MilkTemperature), now, out);
        }
    }

    fn steam_session_open(&self) -> bool {
        self.session.is_some_and(|s| s.mode == ActiveMode::Steam)
    }

    // ── The steam session ────────────────────────────────────────────────

    /// A steam session started: its path is chosen now (spec §3.2).
    pub(crate) fn milk_steam_started(&mut self, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        // The last one's peak window is cut short.
        self.milk_finalize(out);
        let seen = !self.began_unseen();
        let config = self.milk_config();
        let (device, _, battery_pct) = config
            .probe
            .map_or((None, Duration::ZERO, None), |p| self.milk_probe.device(p));
        let began_hot = self.milk_probe_hot();
        let ask = self.milk_ask();
        let timer_from_milk = self.steam_time_from_milk();
        self.milk_probe.return_check = false;
        self.milk_probe.done = None;
        self.milk_probe.session = Some(MilkSession {
            stop: MilkStop::new(MilkStopConfig {
                app_stop_verified: config.app_stop_verified && seen,
                ..config
            }),
            ask,
            timer_from_milk,
            probe: config.probe,
            device,
            battery_pct,
            seen,
            user_stopped: false,
            link_dropped: false,
            began_hot,
        });
    }

    /// A state report, after the steam monitor has had it: whether steam
    /// flows.
    pub(crate) fn milk_steam_state(&mut self, info: StateInfo, now: Duration) {
        if let Some(session) = &mut self.milk_probe.session {
            let flowing = info.state == MachineState::Steam && steam_is_flowing(info.substate);
            session.stop.set_flowing(flowing, duration_to_ms(now));
        }
    }

    /// The user's Stop, from the app. Not a second tap on a steam the probe's
    /// stop already paused: that one only purges the wand.
    pub(crate) fn milk_user_stopped(&mut self) {
        let honoured = self
            .session
            .is_some_and(|s| matches!(s.stop, StopState::Honoured { cause: Some(_) }));
        if !honoured && let Some(session) = &mut self.milk_probe.session {
            session.user_stopped = true;
        }
    }

    /// The steam session ended after `steaming` of flow. `cause` is the stop
    /// the supervisor held for it. Returns the milk's finish: what the probe
    /// read when steam stopped (P6).
    pub(crate) fn milk_steam_completed(
        &mut self,
        steaming: Duration,
        cause: Option<StopCause>,
    ) -> Option<f32> {
        self.milk_probe.return_check = false;
        let mut session = self.milk_probe.session.take().filter(|s| s.seen)?;
        let now = self.clock;
        session.stop.set_flowing(false, duration_to_ms(now));
        let timeout_s = self.machine_timeout(ActiveMode::Steam).as_secs_f32();
        let by_probe = cause == Some(StopCause::Auto(StopReason::MilkTemperature));
        let before_backstop = steaming.as_secs_f32() < timeout_s - TIMER_SLACK_S;
        // Only a time the DE1 is known to hold can have ended it.
        let timed_out = self
            .known_steam_timeout()
            .is_some_and(|t| steaming.as_secs_f32() >= t - TIMER_SLACK_S);
        let outcome = StopOutcome {
            end: if session.user_stopped || (cause.is_some() && !by_probe) {
                SteamEnd::User
            } else {
                SteamEnd::Machine { before_backstop }
            },
            // A dropped link hides whether the request arrived, and a steam
            // that ran to its timer ignored it (#1095).
            stop_acknowledged: by_probe && !session.link_dropped && !timed_out,
        };
        let record = session.stop.record(outcome);
        // The peak is still to come.
        self.milk_probe.done = record.clone().map(|r| MilkProbeRecord {
            peak_after_stop_c: None,
            ..r
        });
        let finish_c = record
            .filter(|_| !session.link_dropped)
            .and_then(|r| r.reading_at_stop_c);
        self.milk_probe.finished = Some(FinishedMilk {
            session,
            outcome,
            at_ms: i64::try_from(self.wall_ms_at(now)).unwrap_or(0),
            firmware: self.de1_firmware_build,
            due: now + PEAK_WINDOW,
        });
        finish_c
    }

    /// The peak window is over, or a new steam cuts it short: file the record
    /// and teach the lead, once (the session is taken).
    fn milk_finalize(&mut self, out: &mut CoreOutput) {
        let Some(finished) = self.milk_probe.finished.take() else {
            return;
        };
        let FinishedMilk {
            session,
            outcome,
            at_ms,
            firmware,
            ..
        } = finished;
        let Some(mut record) = session.stop.record(outcome) else {
            return;
        };
        record.battery_pct = session.battery_pct;
        record.firmware_version = firmware
            .filter(|_| record.source == ProbeSource::BengleWired)
            .map(|build| build.to_string());
        // A new steam that cut the window short shows its own.
        if self.milk_probe.done.is_some() {
            self.milk_probe.done = Some(record.clone());
        }
        if self.steam_milk.attach_probe(at_ms, &record) {
            out.events.push(Event::SteamCalibrationChanged);
        }
        out.events.push(Event::MilkProbeRecorded { at_ms, record });
        if let Some((device, sample)) = session.device.zip(session.stop.lead_sample_s(outcome)) {
            self.milk_probe.leads.add_sample(&device, sample);
            out.events.push(Event::MilkLeadChanged);
        }
    }

    // ── A dropped DE1 link ───────────────────────────────────────────────

    /// The DE1 link dropped.
    pub(crate) fn milk_link_lost(&mut self, out: &mut CoreOutput) {
        self.milk_probe.link_lost();
        self.milk_select(self.clock);
        self.milk_show(out);
    }

    /// The probe's stop is owed on the running steam.
    fn milk_stop_owed(&self) -> bool {
        self.session.is_some_and(|s| {
            s.mode == ActiveMode::Steam
                && matches!(
                    s.stop,
                    StopState::Owed {
                        cause: StopCause::Auto(StopReason::MilkTemperature),
                        ..
                    }
                )
        })
    }

    /// P7 on every send, not only when steam began: `GhcInfo` may have been
    /// read, or changed, since. On a DE1 not known to take the app's stop the
    /// session only cues from here, and a stop it owes is withdrawn, the write
    /// a shell may still hold included. Returns whether one was.
    pub(crate) fn milk_withdraw_unverified(&mut self, out: &mut CoreOutput) -> bool {
        if self.app_stops_steam() {
            return false;
        }
        if let Some(session) = &mut self.milk_probe.session {
            session.stop.observe_only();
        }
        self.milk_withdraw(out)
    }

    /// Take back the probe's stop if it is still owed. Returns whether it was.
    fn milk_withdraw(&mut self, out: &mut CoreOutput) -> bool {
        if !self.milk_stop_owed() {
            return false;
        }
        self.milk_probe.return_check = false;
        if let Some(session) = &mut self.session {
            session.stop = StopState::Armed;
        }
        out.commands.push(Command::CancelStop);
        true
    }

    /// The DE1's own timer would have ended this steam by now: what flows is
    /// another one.
    fn milk_steam_outlived(&self, now: Duration) -> bool {
        let limit = duration_to_ms(self.machine_timeout(ActiveMode::Steam));
        self.milk_probe
            .session
            .as_ref()
            .is_none_or(|s| s.stop.flowed_ms(duration_to_ms(now)) > limit)
    }

    /// The link is back with steam flowing. Returns whether the stop owed is
    /// the probe's, which this module then settles: never sent on the
    /// outage alone, as another leg's is ([`crate::stop_control`]).
    pub(crate) fn milk_on_return(&mut self, now: Duration) -> bool {
        let owed = self.milk_stop_owed();
        if self.milk_steam_outlived(now) {
            // A new steam: nothing of the old session's applies to it.
            self.milk_drop_session();
        } else if owed {
            self.milk_probe.return_check = true;
        }
        owed
    }

    /// The probe's owed stop waits for proof.
    pub(crate) fn milk_return_unproven(&self) -> bool {
        self.milk_probe.return_check
    }

    fn milk_drop_session(&mut self) {
        self.milk_probe.return_check = false;
        self.milk_probe.session = None;
        if self.milk_stop_owed()
            && let Some(session) = &mut self.session
        {
            session.stop = StopState::Armed;
        }
    }

    /// A reading after the link came back. Milk still as hot as the stop left
    /// it is the steam that stop was for, and it goes out now; colder milk is
    /// another jug.
    fn milk_prove_return(
        &mut self,
        probe: ProbeBinding,
        celsius: f32,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        if !self.milk_probe.return_check || !self.link.state_seen {
            return;
        }
        let Some((bound, target)) = self
            .milk_probe
            .session
            .as_ref()
            .and_then(|s| s.probe.zip(s.stop.target_c()))
        else {
            return;
        };
        // The wired probe comes back on a new generation.
        if bound.source != probe.source {
            return;
        }
        if celsius < target - HOT_PROBE_MARGIN_C || self.milk_steam_outlived(now) {
            self.milk_drop_session();
            return;
        }
        self.milk_probe.return_check = false;
        self.resume_owed_stop(now, out);
    }

    // ── The Bengle's own target ──────────────────────────────────────────

    /// A `TargetMilkTemp` read-back.
    pub(crate) fn milk_firmware_read(&mut self, raw: u32) {
        let firmware = &mut self.milk_probe.firmware;
        firmware.reads_out = firmware.reads_out.saturating_sub(1);
        if firmware.reads_out > 0 {
            // An older write's reply.
            return;
        }
        firmware.sent = None;
        firmware.held = Some(raw);
    }

    /// Bring the Bengle's target to what is wanted: only on an idle Bengle
    /// with nothing on its way to it. A change at any other time waits, the
    /// latest one wins.
    fn milk_drive_firmware(&mut self, out: &mut CoreOutput) {
        let now = self.clock;
        let wanted = match self.milk_probe.wired {
            Some(_) => self
                .milk_target()
                .map_or(0, |t| target_milk_temp_raw(t.celsius())),
            None => 0,
        };
        debug_assert!(wanted <= TARGET_MILK_TEMP_MAX_RAW);
        let idle = self
            .last_state
            .is_some_and(|s| s.state == MachineState::Idle);
        let may_write = !self.read_only
            && self.link.state_seen
            && idle
            && self.de1_machine_model.is_some_and(is_bengle_model)
            && !self.state_write_contended()
            && !self.firmware_locks_writes();
        let firmware = &mut self.milk_probe.firmware;
        if firmware.wanted != Some(wanted) {
            firmware.wanted = Some(wanted);
            firmware.writes = 0;
        }
        if let Some((_, at)) = firmware.sent
            && now.saturating_sub(at) >= TARGET_REPLY_DEADLINE
        {
            firmware.sent = None;
            firmware.reads_out = 0;
        }
        let settled = match firmware.sent {
            Some((raw, _)) => raw == wanted,
            None => firmware.held == Some(wanted),
        };
        if settled || !may_write || firmware.writes >= TARGET_MAX_WRITES {
            return;
        }
        firmware.writes += 1;
        firmware.held = None;
        firmware.sent = Some((wanted, now));
        firmware.reads_out = firmware.reads_out.saturating_add(1);
        let read = self.read_mmr(MmrRegister::TargetMilkTemp);
        out.commands
            .extend(mmr_write_command(MmrRegister::TargetMilkTemp, wanted, 4).commands);
        out.commands.extend(read.commands);
    }

    // ── After every input ────────────────────────────────────────────────

    /// The thermometer's own deadlines.
    pub(crate) fn tick_thermometer(&mut self, now: Duration, out: &mut CoreOutput) {
        if let Some(ble) = &mut self.milk_probe.ble {
            let events = ble.driver.on_tick(duration_to_ms(now));
            self.map_thermometer_events(events, now, out);
        }
    }

    /// Run after every notification and tick, before the steam packet is
    /// driven: the selection, the Bengle's target, a finished session's
    /// record, and the view.
    pub(crate) fn milk_update(&mut self, out: &mut CoreOutput) {
        if self.read_only {
            return;
        }
        let now = self.clock;
        if self
            .milk_probe
            .wired
            .is_some_and(|w| now.saturating_sub(w.last_seen) >= WIRED_SILENT)
        {
            self.milk_probe.wired = None;
        }
        self.milk_select(now);
        if self.milk_probe.return_check && self.milk_steam_outlived(now) {
            self.milk_drop_session();
        }
        if self
            .milk_probe
            .finished
            .as_ref()
            .is_some_and(|f| now >= f.due)
        {
            self.milk_finalize(out);
        }
        self.milk_drive_firmware(out);
        self.milk_show(out);
    }

    /// The selected probe's reading, while it is fresh.
    pub(crate) fn milk_now_c(&self) -> Option<f32> {
        self.milk_probe
            .last
            .filter(|r| {
                self.milk_probe.selected == Some(r.probe)
                    && self.clock.saturating_sub(r.at) < WIRED_SILENT
            })
            .map(|r| r.celsius)
    }

    /// Emit [`Event::MilkProbe`] when the view changed.
    pub(crate) fn milk_show(&mut self, out: &mut CoreOutput) {
        let now_ms = duration_to_ms(self.clock);
        let config = self.milk_config();
        let probe = self.milk_probe.selected;
        let session = self.milk_probe.session.as_ref();
        let status = match session {
            None if probe.is_none() => MilkProbeStatus::NoProbe,
            None if self.milk_probe_hot() => MilkProbeStatus::ProbeHot,
            None => MilkProbeStatus::Ready,
            Some(s) => match s.stop.state(now_ms) {
                MilkStopState::Off if probe.is_none() => MilkProbeStatus::NoProbe,
                MilkStopState::Off => MilkProbeStatus::Off,
                MilkStopState::Waiting(MilkStopWait::NotFlowing) => MilkProbeStatus::Waiting,
                MilkStopState::Waiting(MilkStopWait::NoReading) => MilkProbeStatus::NoReading,
                MilkStopState::Waiting(MilkStopWait::Stale) => MilkProbeStatus::Stale,
                MilkStopState::Waiting(MilkStopWait::ProbeHot) => MilkProbeStatus::ProbeHot,
                MilkStopState::Waiting(MilkStopWait::Settling) => MilkProbeStatus::Settling,
                MilkStopState::Armed => MilkProbeStatus::Armed,
                MilkStopState::Fired(MilkStopFire::Cue) => MilkProbeStatus::StopNow,
                MilkStopState::Fired(_) => MilkProbeStatus::Stopping,
                MilkStopState::Disarmed(MilkDisarmReason::ProbeLost) => MilkProbeStatus::ProbeLost,
                MilkStopState::Disarmed(MilkDisarmReason::ReadingDropped) => {
                    MilkProbeStatus::ReadingDropped
                }
            },
        };
        let sooner = session.and_then(|s| s.stop.sooner());
        let view = MilkProbeView {
            status,
            source: probe.map(|p| p.source),
            battery_pct: probe.and_then(|p| self.milk_probe.device(p).2),
            milk_c: self.milk_now_c(),
            target_c: session.map_or(config.target.map(MilkTarget::celsius), |s| {
                s.stop.target_c()
            }),
            path: session.map_or_else(|| choose_path(&config), |s| s.stop.path()),
            firmware_pending: self.milk_probe.wired.is_some()
                && config.target.is_some()
                && !config.firmware_confirmed,
            timer_s: probe.and_then(|_| match session {
                Some(_) => self.known_steam_timeout(),
                None => self
                    .desired_shot_settings()
                    .map(|p| p.steam_timeout_s.round()),
            }),
            timer_from_milk: session
                .map_or_else(|| self.steam_time_from_milk(), |s| s.timer_from_milk),
            sooner_s: sooner.map(|s| s.seconds),
            sooner_than_c: sooner.map(|s| s.than_c),
            done: self.milk_probe.done.clone(),
        };
        // Nothing to say before the first probe.
        if self.milk_probe.view.is_none() && status == MilkProbeStatus::NoProbe {
            return;
        }
        let shown = self.milk_probe_view();
        let reading_moved = match (shown.milk_c, view.milk_c) {
            (Some(a), Some(b)) => (a - b).abs() >= VIEW_STEP_C,
            (a, b) => a.is_some() != b.is_some(),
        };
        let rest = MilkProbeView {
            milk_c: shown.milk_c,
            ..view.clone()
        };
        if reading_moved || rest != shown {
            self.milk_probe.view = Some(view.clone());
            out.events.push(Event::MilkProbe { view });
        }
    }
}
