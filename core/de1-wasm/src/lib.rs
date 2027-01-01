//! # de1-wasm
//!
//! The wasm-bindgen bridge: exposes [`de1_app::CremaCore`] to the web shell.
//! Like `de1-ffi`, it is a thin wrapper — it serializes the rich
//! [`CoreOutput`](de1_app::CoreOutput) to JSON ("Option S" encoding —
//! every CoreOutput crosses as one JSON string) and marshals simple
//! typed values for inputs.
//!
//! No mutex: wasm is single-threaded. Every bridge method takes `&self` and
//! reaches the core through a take/put slot, so a panic (a trap on wasm)
//! cannot wedge later calls — see "Surviving a panic" on [`CremaBridge`].
//! `unsafe` is unavoidable — wasm-bindgen generates the
//! binding glue — so this crate opts out of the workspace's
//! `unsafe_code = "forbid"` lint (see `Cargo.toml`).

use de1_app::shot_start::StartOrigin;
use de1_app::{CoreOutput, CremaCore, DeviceKind, Source};
use de1_domain::Profile;
use de1_protocol::{CalTarget, MachineState, MmrRegister};
use std::cell::Cell;

use wasm_bindgen::prelude::*;

// Relay v4 secure channel (its own module and exports; see relay.rs).
mod relay;

// ── Panic reporting ─────────────────────────────────────────────────
//
// A panic on wasm32-unknown-unknown is a trap whose only trace used to be
// `RuntimeError: unreachable` — the Rust message and location were lost
// (cohort review 2026-10-25, report 01 P2-3). The hook below runs before the
// trap, logs the message to `console.error` and keeps it for the shell.

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(message: &str);
}

/// Log `message` where a developer will see it: `console.error` on wasm,
/// stderr natively (tests).
fn report_error(message: &str) {
    #[cfg(target_arch = "wasm32")]
    console_error(message);
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{message}");
}

thread_local! {
    /// The most recent panic's message and location, for [`last_panic_message`].
    static LAST_PANIC: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// How many panics the hook has seen since the module loaded.
    static PANIC_COUNT: Cell<u64> = const { Cell::new(0) };
    /// Whether [`install_panic_hook`] has run, so [`PANIC_COUNT`] is live.
    static HOOK_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Install the panic hook. wasm-bindgen runs this once when the module is
/// instantiated (`#[wasm_bindgen(start)]`); calling it again just replaces
/// the hook. Each panic's message and location go to `console.error` and are
/// kept for [`last_panic_message`]; the hook also counts panics, so the
/// bridge can tell a trapped call from a bug (see [`CremaBridge::state`]).
#[wasm_bindgen(start)]
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        PANIC_COUNT.with(|count| count.set(count.get().wrapping_add(1)));
        let message = format!("crema core panicked: {info}");
        report_error(&message);
        LAST_PANIC.with(|last| *last.borrow_mut() = Some(message));
    }));
    HOOK_INSTALLED.with(|installed| installed.set(true));
}

/// Panics the hook has counted, or `None` when the hook is not installed.
fn panics_recorded() -> Option<u64> {
    HOOK_INSTALLED
        .with(Cell::get)
        .then(|| PANIC_COUNT.with(Cell::get))
}

/// How many panicked calls one [`CremaBridge`] survives by resetting its
/// core. The next one stops the bridge for good: every later call throws
/// [`CORE_STOPPED_MESSAGE`] until the page reloads.
///
/// Each reset leaks what the trap skipped (see "Surviving a panic" on
/// [`CremaBridge`]): the abandoned core, about 1.2 MB with a full capture
/// ring, and the shadow stack of the frames that were live, about 100 bytes
/// for the shallowest trap. Unbounded, a panic on a recurring input (a scale
/// notification at 10 Hz) reset the core on every packet and, after about
/// 10,900 traps, left an instance where every call failed with "memory
/// access out of bounds" (final cohort review 2026-10-28, 01 P3-1). A
/// lifetime cap, rather than a rate, bounds the total leak however the
/// panics are spread out. Five resets is enough for a rare panic to cost
/// only the call that hit it while the user finishes what they are doing;
/// the shell offers a reload on the first one.
pub const MAX_PANIC_RECOVERIES: u32 = 5;

/// What every call on a stopped bridge throws (see [`MAX_PANIC_RECOVERIES`]).
pub const CORE_STOPPED_MESSAGE: &str = "crema core stopped: it hit an internal error too many \
     times (the last panic message is in last_panic_message()); reload Crema to start a fresh core";

/// Fail a call on a stopped bridge. On wasm a JS `Error` is thrown, not a
/// trap: the shell can tell it from a panic, and [`CremaBridge::state`]
/// throws before it takes anything, so no frame of the core is live.
#[cold]
fn fail_stopped() -> ! {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen::throw_str(CORE_STOPPED_MESSAGE);
    #[cfg(not(target_arch = "wasm32"))]
    panic!("{CORE_STOPPED_MESSAGE}");
}

/// The most recent panic's message and location, or `undefined` if the core
/// has not panicked since the module loaded. The shell can attach it to a
/// bug report after [`CremaBridge::panic_recoveries`] grows.
#[wasm_bindgen]
pub fn last_panic_message() -> Option<String> {
    LAST_PANIC.with(|last| last.borrow().clone())
}

/// Which BLE characteristic an incoming notification came from — mirrors
/// [`de1_app::Source`] across the wasm boundary.
#[wasm_bindgen]
pub enum NotificationSource {
    /// The DE1 machine state / substate characteristic.
    De1State,
    /// The DE1 shot-telemetry characteristic.
    De1ShotSample,
    /// The connected scale's weight notification.
    ScaleWeight,
    /// The connected scale's command-characteristic notification (the Bookoo's
    /// `ff12` serial / settings responses).
    ScaleCommand,
    /// The DE1 water-tank level characteristic.
    De1WaterLevels,
    /// The DE1 version characteristic — BLE + firmware versions.
    De1Version,
    /// The DE1 `ReadFromMMR` characteristic — memory-mapped register replies.
    De1MmrRead,
    /// The DE1 `Calibration` characteristic — sensor-calibration replies.
    De1Calibration,
    /// The DE1 `ShotSettings` characteristic (`cuuid_0B`) — notifications
    /// when steam / hot-water / group-temp settings change, plus the reply
    /// to a connect-time Read. Mirrors `de1_app::Source::De1ShotSettings`.
    De1ShotSettings,
    /// **DORMANT** — mirrors `de1_app::Source::De1ProfileHeader`, which the
    /// BLE shell no longer dispatches. Kept in the mirror
    /// enum for forward-compat. See the core variant for the longer note.
    De1ProfileHeader,
    /// The DE1 `FrameWrite` characteristic — per-frame ack echoes during a
    /// profile upload.
    De1FrameAck,
    /// The shell's synthesised confirmation of a successful profile header
    /// write — mirrors `de1_app::Source::De1HeaderAck`.
    De1HeaderAck,
    /// The scale's on-scale button characteristic (Skale II `EF82`) —
    /// mirrors `de1_app::Source::ScaleButton`.
    ScaleButton,
    /// The connected grinder's notify characteristic — mirrors
    /// `de1_app::Source::GrinderNotify`.
    GrinderNotify,
    /// The dose scale's weight notification (#664).
    DoseScaleWeight,
    /// The dose scale's command notification.
    DoseScaleCommand,
    /// The dose scale's button characteristic.
    DoseScaleButton,
    /// The Bengle's `0xA013` sample, for its wired milk probe — mirrors
    /// `de1_app::Source::De1BengleSample` (#852).
    De1BengleSample,
    /// The milk thermometer's notify characteristic — mirrors
    /// `de1_app::Source::ThermometerNotify`.
    ThermometerNotify,
    /// The milk thermometer's battery characteristic — mirrors
    /// `de1_app::Source::ThermometerBattery`.
    ThermometerBattery,
    /// The scale's battery level, read — mirrors
    /// `de1_app::Source::ScaleBattery`.
    ScaleBattery,
    /// The dose scale's battery level, read — mirrors
    /// `de1_app::Source::DoseScaleBattery`.
    DoseScaleBattery,
}

impl From<NotificationSource> for Source {
    fn from(source: NotificationSource) -> Source {
        match source {
            NotificationSource::De1State => Source::De1State,
            NotificationSource::De1ShotSample => Source::De1ShotSample,
            NotificationSource::ScaleWeight => Source::ScaleWeight,
            NotificationSource::ScaleCommand => Source::ScaleCommand,
            NotificationSource::De1WaterLevels => Source::De1WaterLevels,
            NotificationSource::De1Version => Source::De1Version,
            NotificationSource::De1MmrRead => Source::De1MmrRead,
            NotificationSource::De1Calibration => Source::De1Calibration,
            NotificationSource::De1ShotSettings => Source::De1ShotSettings,
            NotificationSource::De1ProfileHeader => Source::De1ProfileHeader,
            NotificationSource::De1FrameAck => Source::De1FrameAck,
            NotificationSource::De1HeaderAck => Source::De1HeaderAck,
            NotificationSource::ScaleButton => Source::ScaleButton,
            NotificationSource::GrinderNotify => Source::GrinderNotify,
            NotificationSource::DoseScaleWeight => Source::DoseScaleWeight,
            NotificationSource::DoseScaleCommand => Source::DoseScaleCommand,
            NotificationSource::DoseScaleButton => Source::DoseScaleButton,
            NotificationSource::De1BengleSample => Source::De1BengleSample,
            NotificationSource::ThermometerNotify => Source::ThermometerNotify,
            NotificationSource::ThermometerBattery => Source::ThermometerBattery,
            NotificationSource::ScaleBattery => Source::ScaleBattery,
            NotificationSource::DoseScaleBattery => Source::DoseScaleBattery,
        }
    }
}

/// A DE1 memory-mapped register the shell can ask the core to read — mirrors
/// [`de1_protocol::MmrRegister`] across the wasm boundary.
#[wasm_bindgen]
pub enum MmrReg {
    /// CPU-board revision (raw value / 1000 → e.g. PCB v1.1).
    CpuBoardVersion,
    /// Machine model identifier (1=DE1, 2=DE1+, 3=DE1PRO, 4=DE1XL, …).
    MachineModel,
    /// Firmware build number.
    FirmwareVersion,
    /// Group Head Controller info bitmask.
    GhcInfo,
    /// Tank desired water-temperature threshold, °C.
    TankTempThreshold,
    /// Fan-on temperature threshold, °C.
    FanThreshold,
    /// Machine serial number.
    SerialNumber,
    /// Steam flow rate.
    SteamFlow,
    /// Refill-kit presence.
    RefillKit,
    /// Flush flow rate.
    FlushFlowRate,
    /// Flush water target temperature, °C × 10 (modelled by reaprime; the
    /// legacy TCL de1app doesn't reference this address).
    FlushTemp,
    /// Hot-water flow rate.
    HotWaterFlowRate,
    /// Hot-water dispense phase-1 flow rate.
    Phase1FlowRate,
    /// Hot-water dispense phase-2 flow rate.
    Phase2FlowRate,
    /// Hot-water idle temperature, °C.
    HotWaterIdleTemp,
    /// Group head control mode.
    GhcMode,
    /// Seconds of high-flow steam at the start of a steam cycle.
    SteamHighFlowStart,
    /// Mains heater voltage.
    HeaterVoltage,
    /// Espresso warmup timeout.
    HeaterUp2Timeout,
    /// Calibration flow multiplier.
    CalibrationFlowMultiplier,
    /// Flush timeout.
    FlushTimeout,
    /// USB charger on.
    UsbChargerOn,
    /// Feature-flag bitmask.
    FeatureFlags,
    /// Whether the user is currently present at the machine.
    UserPresent,
    /// Steam two-tap-stop register.
    SteamTwoTapStop,
    /// Cup-warmer temperature (Bengle models only).
    CupWarmerTemp,
    /// The Bengle firmware's own inactivity-sleep timeout, minutes.
    InactivitySleepTimeout,
    /// The Bengle's clock, seconds since Sunday 00:00 local.
    SetLocalTimeOfWeek,
    /// One Bengle firmware wake window.
    ScheduleEntry,
    /// The Bengle wake-window table's control (0 clear, 1 enable).
    ScheduleControl,
    /// The Bengle milk-probe steam stop target, °C × 10 (0 disables).
    TargetMilkTemp,
}

impl From<MmrReg> for MmrRegister {
    fn from(reg: MmrReg) -> MmrRegister {
        match reg {
            MmrReg::CpuBoardVersion => MmrRegister::CpuBoardVersion,
            MmrReg::MachineModel => MmrRegister::MachineModel,
            MmrReg::FirmwareVersion => MmrRegister::FirmwareVersion,
            MmrReg::GhcInfo => MmrRegister::GhcInfo,
            MmrReg::TankTempThreshold => MmrRegister::TankTempThreshold,
            MmrReg::FanThreshold => MmrRegister::FanThreshold,
            MmrReg::SerialNumber => MmrRegister::SerialNumber,
            MmrReg::SteamFlow => MmrRegister::SteamFlow,
            MmrReg::RefillKit => MmrRegister::RefillKit,
            MmrReg::FlushFlowRate => MmrRegister::FlushFlowRate,
            MmrReg::FlushTemp => MmrRegister::FlushTemp,
            MmrReg::HotWaterFlowRate => MmrRegister::HotWaterFlowRate,
            MmrReg::Phase1FlowRate => MmrRegister::Phase1FlowRate,
            MmrReg::Phase2FlowRate => MmrRegister::Phase2FlowRate,
            MmrReg::HotWaterIdleTemp => MmrRegister::HotWaterIdleTemp,
            MmrReg::GhcMode => MmrRegister::GhcMode,
            MmrReg::SteamHighFlowStart => MmrRegister::SteamHighFlowStart,
            MmrReg::HeaterVoltage => MmrRegister::HeaterVoltage,
            MmrReg::HeaterUp2Timeout => MmrRegister::HeaterUp2Timeout,
            MmrReg::CalibrationFlowMultiplier => MmrRegister::CalibrationFlowMultiplier,
            MmrReg::FlushTimeout => MmrRegister::FlushTimeout,
            MmrReg::UsbChargerOn => MmrRegister::UsbChargerOn,
            MmrReg::FeatureFlags => MmrRegister::FeatureFlags,
            MmrReg::UserPresent => MmrRegister::UserPresent,
            MmrReg::SteamTwoTapStop => MmrRegister::SteamTwoTapStop,
            MmrReg::CupWarmerTemp => MmrRegister::CupWarmerTemp,
            MmrReg::InactivitySleepTimeout => MmrRegister::InactivitySleepTimeout,
            MmrReg::SetLocalTimeOfWeek => MmrRegister::SetLocalTimeOfWeek,
            MmrReg::ScheduleEntry => MmrRegister::ScheduleEntry,
            MmrReg::ScheduleControl => MmrRegister::ScheduleControl,
            MmrReg::TargetMilkTemp => MmrRegister::TargetMilkTemp,
        }
    }
}

/// A DE1 sensor the shell can ask the core to read calibration for — mirrors
/// [`de1_protocol::CalTarget`] across the wasm boundary.
#[wasm_bindgen]
pub enum CalSensor {
    /// The flow-rate sensor.
    Flow,
    /// The pressure sensor.
    Pressure,
    /// The temperature sensor.
    Temperature,
}

impl From<CalSensor> for CalTarget {
    fn from(sensor: CalSensor) -> CalTarget {
        match sensor {
            CalSensor::Flow => CalTarget::Flow,
            CalSensor::Pressure => CalTarget::Pressure,
            CalSensor::Temperature => CalTarget::Temperature,
        }
    }
}

/// A machine state the shell can ask the DE1 to enter.
#[wasm_bindgen]
pub enum MachineRequest {
    /// Go to sleep.
    Sleep,
    /// Return to idle — also stops a running shot and wakes from sleep.
    Idle,
    /// Start an espresso shot.
    Espresso,
    /// Start steam.
    Steam,
    /// Start hot water.
    HotWater,
    /// Start a group-head flush / rinse.
    Flush,
    /// Start a descale cycle.
    Descale,
    /// Start a cleaning cycle.
    Clean,
    /// Advance to the next espresso frame.
    SkipToNext,
    /// Run the steam-wand purge cycle.
    SteamRinse,
    /// Run the group / steam air-purge cycle.
    AirPurge,
    /// Enter scheduled-wake idle (firmware v1293+) — the machine is ready and
    /// holding temperature for a scheduled session. Distinct from regular
    /// `Idle` so a scheduler-aware shell can request it explicitly.
    SchedIdle,
    /// Run the short calibration routine — the firmware's "ShortCal" state
    /// (reaprime calls it `calibration`). Diagnostic; the user should not
    /// be able to trigger this casually.
    ShortCal,
    /// Run the firmware self-test routine. Diagnostic.
    SelfTest,
}

impl From<MachineRequest> for MachineState {
    fn from(request: MachineRequest) -> MachineState {
        match request {
            MachineRequest::Sleep => MachineState::Sleep,
            MachineRequest::Idle => MachineState::Idle,
            MachineRequest::Espresso => MachineState::Espresso,
            MachineRequest::Steam => MachineState::Steam,
            MachineRequest::HotWater => MachineState::HotWater,
            MachineRequest::Flush => MachineState::HotWaterRinse,
            MachineRequest::Descale => MachineState::Descale,
            MachineRequest::Clean => MachineState::Clean,
            MachineRequest::SkipToNext => MachineState::SkipToNext,
            MachineRequest::SteamRinse => MachineState::SteamRinse,
            MachineRequest::AirPurge => MachineState::AirPurge,
            MachineRequest::SchedIdle => MachineState::SchedIdle,
            MachineRequest::ShortCal => MachineState::ShortCal,
            MachineRequest::SelfTest => MachineState::SelfTest,
        }
    }
}

/// Convert a water-tank DEPTH (mm — `Event::WaterLevel.level`, already
/// offset-corrected in core) to the tank's water volume in ml. Pure helper —
/// does no machine I/O. Exposed here so
/// every shell consumes the same tank-geometry calibration (see
/// `de1_domain::water_tank_ml` for the canonical implementation).
#[wasm_bindgen]
pub fn water_tank_ml(depth_mm: f32) -> u16 {
    de1_domain::water_tank_ml(depth_mm)
}

/// Convert a water-tank DEPTH (mm — `Event::WaterLevel.level`) to a whole
/// percentage of a typical full fill, clamped `0..=100`. Pure helper — see
/// `de1_domain::water_tank_percent`.
#[wasm_bindgen]
pub fn water_tank_percent(depth_mm: f32) -> u8 {
    de1_domain::water_tank_percent(depth_mm)
}

/// The true water depth (mm) for a RAW DE1 sensor value — the value plus
/// the 5 mm sensor offset every app in the ecosystem applies. For raw values
/// only (the refill threshold / refill point): `Event::WaterLevel.level` is
/// already a depth. Pure helper — see `de1_domain::water_tank_depth_mm`.
#[wasm_bindgen]
pub fn water_tank_depth_mm(sensor_mm: f32) -> f32 {
    de1_domain::water_tank_depth_mm(sensor_mm)
}

/// Whether the steam boiler is at its target (within 5 °C) — the Brew Steam
/// chip's lit/dimmed state. See `de1_domain::steam_at_temperature`.
#[wasm_bindgen]
pub fn steam_at_temperature(steam_temp_c: Option<f32>, target_c: f32) -> bool {
    de1_domain::steam_at_temperature(steam_temp_c, target_c)
}

/// Whether the GROUP is up to temperature, from the reported substate name —
/// the Coffee / Hot water / Flush chips' lit/dimmed state. See
/// `de1_domain::group_at_temperature`.
#[wasm_bindgen]
pub fn group_at_temperature(substate: Option<String>) -> bool {
    de1_domain::group_at_temperature(substate.as_deref())
}

/// What the ready line says instead of "Ready", or `undefined`. See
/// `de1_domain::machine_not_ready`.
#[wasm_bindgen]
pub fn machine_not_ready(substate: Option<String>) -> Option<String> {
    de1_domain::machine_not_ready(substate.as_deref()).map(str::to_owned)
}

/// How long a scale-button press's outcome pill shows, ms — longer with an
/// action button (Set up, Wake). See `de1_domain::button_pill_ms`.
#[wasm_bindgen]
#[must_use]
pub fn scale_button_pill_ms(with_action: bool) -> u32 {
    de1_domain::button_pill_ms(with_action)
}

/// The scale-button "During a recipe" choice that stores no manual entry
/// ("Same as above"). See `de1_domain::SAME_AS_ABOVE`.
#[wasm_bindgen]
#[must_use]
pub fn scale_button_same_as_above() -> String {
    de1_domain::SAME_AS_ABOVE.to_owned()
}

/// The refill threshold (raw sensor mm) to write to the machine when the
/// user hasn't dialled one — see `de1_domain::DEFAULT_REFILL_POINT_MM`.
#[wasm_bindgen]
pub fn default_refill_point_mm() -> f32 {
    de1_domain::DEFAULT_REFILL_POINT_MM
}

/// A stored capture inbox session entry's capture against the current
/// local cut. Needs no core: recovery delivers it before any resume.
#[wasm_bindgen(js_name = recipeEntrySessionCaptureJson)]
pub fn recipe_entry_session_capture_json(
    entry_json: &str,
    facts_json: &str,
) -> Result<String, String> {
    de1_app::recipe_entry_session_capture_json(entry_json, facts_json)
}

/// A change refused because what just finished is still being saved. From
/// the core, so both shells say it alike.
#[wasm_bindgen(js_name = recipeStillSaving)]
pub fn recipe_still_saving() -> String {
    de1_app::STILL_SAVING.to_owned()
}

/// A stored capture inbox unowned entry's ordinary `StoredShot` JSON.
#[wasm_bindgen(js_name = recipeEntryUnownedJson)]
pub fn recipe_entry_unowned_json(entry_json: &str) -> Result<String, String> {
    de1_app::recipe_entry_unowned_json(entry_json)
}

/// The idle minutes before steam eco mode lowers the steam heater, for the
/// setting's text. See `de1_domain::steam_eco_delay_minutes`.
#[wasm_bindgen(js_name = steamEcoDelayMinutes)]
pub fn steam_eco_delay_minutes() -> u32 {
    de1_domain::steam_eco_delay_minutes()
}

/// The steam heater's eco-mode idle temperature, °C, for the setting's text.
/// See `de1_domain::STEAM_ECO_TEMPERATURE_C`.
#[wasm_bindgen(js_name = steamEcoTemperatureC)]
pub fn steam_eco_temperature_c() -> f32 {
    de1_domain::STEAM_ECO_TEMPERATURE_C
}

/// The water constants the settings UI needs (`WaterConstants` JSON): the
/// tank-full ml, the low-water default, the refill-point default and range.
/// See `de1_domain::water_constants`.
#[wasm_bindgen(js_name = waterConstants)]
pub fn water_constants() -> String {
    serde_json::to_string(&de1_domain::water_constants()).unwrap_or_else(|_| "{}".into())
}

/// Whether the tank is low enough for the "refill soon" cue — the level
/// DEPTH vs the machine's RAW threshold. See `de1_domain::refill_soon`.
#[wasm_bindgen(js_name = refillSoon)]
pub fn refill_soon(level_depth_mm: Option<f32>, raw_threshold_mm: Option<f32>) -> bool {
    de1_domain::refill_soon(level_depth_mm, raw_threshold_mm)
}

/// A fresh install's `MaintenanceState` JSON at `now_ms` (the default
/// intervals and stamps). See `de1_domain::MaintenanceState::default_at`.
#[wasm_bindgen(js_name = defaultMaintenanceState)]
pub fn default_maintenance_state(now_ms: f64) -> String {
    de1_domain::default_maintenance_state_json(f64_to_ms(now_ms))
}

/// Compute the brew ratio (yield ÷ dose) for a pair of weights in grams.
/// Returns `undefined` (JS `null`/`undefined`) when the ratio is undefined
/// — non-positive dose, non-finite operand, or non-finite quotient.
/// The shell formats the `1:N` label; this is just the number.
#[wasm_bindgen]
pub fn brew_ratio(dose: f32, yield_out: f32) -> Option<f32> {
    de1_domain::brew_ratio(dose, yield_out)
}

/// The `1:N` label for a ratio (brew or hot-water): one decimal, a trailing
/// ".0" dropped (`1:3`, `1:2.5`), `1:—` when missing. See
/// `de1_domain::ratio_label`.
#[wasm_bindgen(js_name = ratioLabel)]
pub fn ratio_label(ratio: Option<f32>) -> String {
    de1_domain::ratio_label(ratio)
}

/// Derive the History stat strip over a JSON array of light per-shot
/// tuples (`ShotStatInput`); returns `HistoryStats` JSON. One
/// derivation for every shell (review #41). See
/// `de1_domain::history_stats`.
/// Restore a backup's Visualizer prefs over the current ones without silently
/// widening sharing; returns `GuardedVisualizerPrefs` JSON. See
/// `de1_domain::guard_restored_visualizer_prefs`.
#[wasm_bindgen(js_name = guardRestoredVisualizerPrefs)]
pub fn guard_restored_visualizer_prefs(
    current_json: &str,
    incoming_json: &str,
) -> Result<String, String> {
    de1_domain::guard_restored_visualizer_prefs_json(current_json, incoming_json)
        .map_err(|e| e.to_string())
}

#[wasm_bindgen(js_name = historyStats)]
pub fn history_stats(shots_json: &str) -> Result<String, String> {
    let shots: Vec<de1_domain::ShotStatInput> =
        serde_json::from_str(shots_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&de1_domain::history_stats(&shots)).map_err(|e| e.to_string())
}

/// Derive the method-aware History stat strip over a JSON array of
/// `BrewStatInput`; returns `BrewHistoryStats` JSON. The Brew Log
/// sibling of [`history_stats`] — see `de1_domain::brew_history_stats`
/// for the mixed-set scoping rules.
#[wasm_bindgen(js_name = brewHistoryStats)]
pub fn brew_history_stats(brews_json: &str) -> Result<String, String> {
    let brews: Vec<de1_domain::BrewStatInput> =
        serde_json::from_str(brews_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&de1_domain::brew_history_stats(&brews)).map_err(|e| e.to_string())
}

/// The method-aware brew ratio — espresso speaks yield-out, filter
/// methods water-in (yield fallback). `method` absent/empty = espresso.
/// See `de1_domain::ratio_for_method`.
#[wasm_bindgen(js_name = ratioForMethod)]
pub fn ratio_for_method(
    method: Option<String>,
    dose: Option<f32>,
    water_g: Option<f32>,
    yield_g: Option<f32>,
) -> Option<f32> {
    de1_domain::ratio_for_method(method.as_deref(), dose, water_g, yield_g)
}

/// Canonicalize a brew-method string for storage (trim / lowercase /
/// separators → `_`), or `undefined` for an effectively empty input.
#[wasm_bindgen(js_name = normalizeBrewMethod)]
pub fn normalize_brew_method(raw: &str) -> Option<String> {
    de1_domain::normalize_brew_method(raw)
}

/// The curated brew-method presets (`BrewMethodPreset[]` JSON — id + seed
/// dose / water / yield / temp), in display order. The shells key their
/// labels and icons by id. See `de1_domain::brew_method_presets_json`.
#[wasm_bindgen(js_name = brewMethodPresets)]
pub fn brew_method_presets() -> String {
    de1_domain::brew_method_presets_json()
}

/// Seed the Log-brew form: takes `BrewLogSeedInput` JSON, returns
/// `BrewLogSeeds` JSON (prefill → last brew of the method → bag grind →
/// preset, per field). See `de1_domain::brew_log_seeds`.
#[wasm_bindgen(js_name = brewLogSeedsJson)]
pub fn brew_log_seeds_json(input_json: &str) -> Result<String, String> {
    de1_domain::brew_log_seeds_json(input_json)
}

/// The grinder and grind a logged brew records: a `BrewLogGrindInput` JSON
/// in, a `BrewLogGrind` JSON out. See `de1_domain::brew_log_grind`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = brewLogGrindJson)]
pub fn brew_log_grind_json(input_json: &str) -> Result<String, String> {
    de1_domain::brew_log_grind_json(input_json)
}

/// Mint a `recipe:<uuid-v7>` id for a new brew recipe.
#[wasm_bindgen(js_name = newRecipeId)]
pub fn new_recipe_id() -> String {
    de1_domain::new_recipe_id()
}

/// The "+ New recipe" starting point for `method` (`BrewRecipe` JSON):
/// preset dose / water / temp and one pour, empty name, no credit. See
/// `de1_domain::blank_recipe`.
#[wasm_bindgen(js_name = blankRecipeJson)]
pub fn blank_recipe_json(method: &str, id: &str, now_ms: f64) -> String {
    de1_domain::blank_recipe_json(method, id, f64_to_ms(now_ms))
}

/// The curated presets followed by the user's live custom methods
/// (`CustomBrewMethod[]` JSON in, `BrewMethodPreset[]` JSON out) — what
/// every method picker lists. Tombstoned methods are left out. See
/// `de1_domain::brew_method_presets_with_custom`.
#[wasm_bindgen(js_name = brewMethodPresetsWithCustom)]
pub fn brew_method_presets_with_custom(custom_json: &str) -> Result<String, String> {
    de1_domain::brew_method_presets_with_custom_json(custom_json)
}

/// The seeds a custom method's style stands in with (`"percolation"` |
/// `"immersion"` | `"pressure"` | `"cold"` → `BrewMethodPreset` JSON). See
/// `de1_domain::brew_method_style_seeds`.
#[wasm_bindgen(js_name = brewMethodStyleSeedsJson)]
pub fn brew_method_style_seeds_json(style: &str) -> Result<String, String> {
    de1_domain::brew_method_style_seeds_json(style)
}

/// Mint a `custom:<uuid-v7>` id for a new user-defined brew method.
#[wasm_bindgen(js_name = newCustomMethodId)]
pub fn new_custom_method_id() -> String {
    de1_domain::new_custom_method_id()
}

/// Whether `method` is a user-defined method id (`custom:` namespace).
#[wasm_bindgen(js_name = isCustomMethodId)]
pub fn is_custom_method_id(method: &str) -> bool {
    de1_domain::is_custom_method_id(method)
}

/// A custom method's first recipe (`CustomBrewMethod` JSON in,
/// `BrewRecipe` JSON out), shaped by its style. See
/// `de1_domain::blank_recipe_for_style`.
#[wasm_bindgen(js_name = blankRecipeForStyleJson)]
pub fn blank_recipe_for_style_json(
    method_json: &str,
    id: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::blank_recipe_for_style_json(method_json, id, f64_to_ms(now_ms))
}

/// Validate a custom method's name (`CustomMethodLabelInput` JSON in,
/// `CustomMethodLabelCheck` JSON out). See
/// `de1_domain::validate_custom_method_label`.
#[wasm_bindgen(js_name = validateCustomMethodLabelJson)]
pub fn validate_custom_method_label_json(input_json: &str) -> Result<String, String> {
    de1_domain::validate_custom_method_label_json(input_json)
}

/// The idle-sleep ("Sleep after") choices, minutes; `0` is "Never". See
/// `de1_domain::idle_sleep::IDLE_SLEEP_CHOICES_MIN`.
#[wasm_bindgen(js_name = idleSleepChoices)]
pub fn idle_sleep_choices() -> Vec<u32> {
    de1_domain::idle_sleep::IDLE_SLEEP_CHOICES_MIN.to_vec()
}

/// The default idle-sleep timeout, minutes (30, as decaid).
#[wasm_bindgen(js_name = defaultIdleSleepMin)]
pub fn default_idle_sleep_min() -> u32 {
    de1_domain::idle_sleep::DEFAULT_IDLE_SLEEP_MIN
}

/// How often the shell ticks the idle-sleep timer, ms.
#[wasm_bindgen(js_name = idleSleepTickMs)]
pub fn idle_sleep_tick_ms() -> u32 {
    // 30 000 — well inside u32.
    u32::try_from(de1_domain::idle_sleep::IDLE_SLEEP_TICK_MS).unwrap_or(30_000)
}

/// Snap any minute count to the nearest idle-sleep choice (`0` stays Never).
#[wasm_bindgen(js_name = snapIdleSleepMinutes)]
pub fn snap_idle_sleep_minutes(minutes: u32) -> u32 {
    de1_domain::idle_sleep::snap_idle_sleep_minutes(minutes)
}

/// The built-in brew recipe catalogue (`BrewRecipe` JSON array) — real,
/// credited recipes, read-only. See `de1_domain::builtin_brew_recipes`.
#[wasm_bindgen(js_name = builtinBrewRecipesJson)]
pub fn builtin_brew_recipes_json() -> String {
    de1_domain::builtin_brew_recipes_json()
}

/// Whether `id` names a built-in (read-only) brew recipe. See
/// `de1_domain::is_builtin_recipe`.
#[wasm_bindgen(js_name = isBuiltinRecipe)]
pub fn is_builtin_recipe(id: &str) -> bool {
    de1_domain::is_builtin_recipe(id)
}

/// The id of `method`'s default built-in recipe, or `undefined` for a
/// method without one (espresso, drip, free text). See
/// `de1_domain::default_builtin_recipe_id`.
#[wasm_bindgen(js_name = defaultBuiltinRecipeId)]
pub fn default_builtin_recipe_id(method: &str) -> Option<String> {
    de1_domain::default_builtin_recipe_id(method).map(str::to_owned)
}

/// An editable copy of a recipe (`BrewRecipe` JSON in and out): `new_id`,
/// "<name> (copy)", credit "Adapted from …", same source URL. See
/// `de1_domain::duplicate_recipe`.
#[wasm_bindgen(js_name = duplicateRecipeJson)]
pub fn duplicate_recipe_json(
    recipe_json: &str,
    new_id: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::duplicate_recipe_json(recipe_json, new_id, f64_to_ms(now_ms))
}

/// The one bridge to the core's pure recipe functions (`recipes-unified.md`
/// §12): call `fn_name` with a JSON input, get its JSON output. See
/// `de1_domain::recipe_call`.
///
/// # Errors
/// Throws on an unknown `fn_name` or malformed input.
#[wasm_bindgen(js_name = recipeCall)]
pub fn recipe_call(fn_name: &str, input_json: &str) -> Result<String, String> {
    de1_domain::recipe_call(fn_name, input_json)
}

/// The functions [`recipe_call`] answers. The conformance runner sends a
/// vector file through `recipeCall` when its `fn` is listed here.
#[wasm_bindgen(js_name = recipeCallFns)]
#[must_use]
pub fn recipe_call_fns() -> Vec<String> {
    de1_domain::recipe_call_fns()
}

/// Clean a stored recipe library on load (`RecipeLibrary` JSON in,
/// `RecipeLibraryMigration` JSON out): drops untouched legacy "classic"
/// starters and stored built-ins, repointing defaults at the built-in.
/// See `de1_domain::migrate_recipe_library`.
#[wasm_bindgen(js_name = migrateRecipeLibraryJson)]
pub fn migrate_recipe_library_json(library_json: &str) -> Result<String, String> {
    de1_domain::migrate_recipe_library_json(library_json)
}

/// A recipe's estimated run time (`BrewRecipe` JSON in): a
/// `RecipeTimeEstimate` JSON (`totalMs`, `openEnded`), or `undefined` when
/// no step carries a duration — the shells then show no estimate. See
/// `de1_domain::BrewRecipe::estimated_duration`.
#[wasm_bindgen(js_name = recipeEstimatedDurationJson)]
pub fn recipe_estimated_duration_json(recipe_json: &str) -> Result<Option<String>, String> {
    de1_domain::recipe_estimated_duration_json(recipe_json)
}

/// Brew's selection and mode from what the shell stored (brew modes §2):
/// a `BrewSelectionInput` JSON (`activeProfileId`, `activeRecipeId`,
/// `recipeLive`) in, a `BrewSelectionView` JSON (`selection`, `mode`) out.
/// See `de1_domain::brew_selection`.
#[wasm_bindgen(js_name = brewSelectionViewJson)]
pub fn brew_selection_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::brew_selection_view_json(input_json)
}

/// What to store after a pick on this device: a `BrewPickInput` JSON
/// (`stored`, `pick`) in, a `StoredBrewSelection` JSON out. See
/// `de1_domain::pick_brew_selection`.
#[wasm_bindgen(js_name = pickBrewSelectionJson)]
pub fn pick_brew_selection_json(input_json: &str) -> Result<String, String> {
    de1_domain::pick_brew_selection_json(input_json)
}

/// The picker lock (brew modes §4): a `BrewPickLockInput` JSON
/// (`shotRunning`, `guidedBrewRunning`) in, a `BrewPickLock` JSON (`reason`,
/// `recipesLocked`, `note`) out, or `undefined` when the rows are enabled. A
/// lock always disables the profile rows; `recipesLocked` the recipe rows
/// too. See `de1_domain::brew_pick_lock`.
#[wasm_bindgen(js_name = brewPickLockJson)]
pub fn brew_pick_lock_json(input_json: &str) -> Result<Option<String>, String> {
    de1_domain::brew_pick_lock_json(input_json)
}

/// A recipe's header summary (`BrewRecipe` JSON in, `RecipeSummary` JSON
/// out). See `de1_domain::recipe_summary`.
#[wasm_bindgen(js_name = recipeSummaryJson)]
pub fn recipe_summary_json(recipe_json: &str) -> Result<String, String> {
    de1_domain::recipe_summary_json(recipe_json)
}

/// A recipe's planned cumulative pour total, grams (`BrewRecipe` JSON in),
/// or `undefined` when no step carries a finite target — the editor's
/// "250 g planned · matches water" check. See
/// `de1_domain::BrewRecipe::planned_pour_total_g`.
#[wasm_bindgen(js_name = recipePlannedPourTotalGJson)]
pub fn recipe_planned_pour_total_g_json(recipe_json: &str) -> Result<Option<f32>, String> {
    de1_domain::recipe_planned_pour_total_g_json(recipe_json)
}

/// The planned-vs-poured staircase (`StairSegment[]` JSON) from a
/// `StageMark[]` JSON, ending at `end_ms`. See
/// `de1_domain::planned_staircase`.
#[wasm_bindgen(js_name = plannedStaircaseJson)]
pub fn planned_staircase_json(marks_json: &str, end_ms: f64) -> Result<String, String> {
    de1_domain::planned_staircase_json(marks_json, f64_to_elapsed(end_ms))
}

/// The largest finite planned target in a `StageMark[]` JSON, or 0. See
/// `de1_domain::max_planned_target`.
#[wasm_bindgen(js_name = maxPlannedTargetJson)]
pub fn max_planned_target_json(marks_json: &str) -> Result<f32, String> {
    de1_domain::max_planned_target_json(marks_json)
}

/// Guided-brew cue sound when the user never chose — see
/// `de1_domain::app_settings::DEFAULT_BREW_CUE_SOUND`.
#[wasm_bindgen(js_name = defaultBrewCueSound)]
pub fn default_brew_cue_sound() -> bool {
    de1_domain::app_settings::DEFAULT_BREW_CUE_SOUND
}

/// Guided-brew cue haptics when the user never chose — see
/// `de1_domain::app_settings::DEFAULT_BREW_CUE_HAPTICS`.
#[wasm_bindgen(js_name = defaultBrewCueHaptics)]
pub fn default_brew_cue_haptics() -> bool {
    de1_domain::app_settings::DEFAULT_BREW_CUE_HAPTICS
}

/// The default settings bundle (`CommonSettings` JSON) both shells build
/// their defaults from. See `de1_domain::app_settings::default_common_settings`.
#[wasm_bindgen(js_name = defaultCommonSettingsJson)]
pub fn default_common_settings_json() -> String {
    de1_domain::app_settings::default_common_settings_json()
}

/// Read a stored or restored settings blob (any JSON) into a sanitized
/// `CommonSettings` JSON. See `de1_domain::app_settings::sanitize_common_settings`.
#[wasm_bindgen(js_name = sanitizeCommonSettingsJson)]
pub fn sanitize_common_settings_json(blob_json: &str) -> String {
    de1_domain::app_settings::sanitize_common_settings_json(blob_json)
}

/// The grinder catalogue (`CatalogueGrinderInfo[]` JSON, #488). See
/// `de1_domain::grinder_catalogue`.
#[wasm_bindgen(js_name = grinderCatalogueJson)]
pub fn grinder_catalogue_json() -> String {
    de1_domain::grinder_catalogue_json()
}

/// The type-or-pick box (#488): a `GrinderMatch[]` JSON. See
/// `de1_domain::match_grinders`.
///
/// # Errors
/// Throws when the grinders aren't a `Grinder[]` JSON.
#[wasm_bindgen(js_name = matchGrindersJson)]
pub fn match_grinders_json(
    query: &str,
    grinders_json: &str,
    exclude_ids_json: &str,
) -> Result<String, String> {
    de1_domain::match_grinders_json(query, grinders_json, exclude_ids_json)
}

/// Add a grinder (catalogue id, empty for none, or a typed name), reviving an
/// archived record (#488): a `GrinderAdd` JSON or `null`. See
/// `de1_domain::add_grinder`.
///
/// # Errors
/// Throws when the grinders aren't a `Grinder[]` JSON.
#[wasm_bindgen(js_name = addGrinderJson)]
pub fn add_grinder_json(
    grinders_json: &str,
    name: &str,
    catalogue_id: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::add_grinder_json(grinders_json, name, catalogue_id, f64_to_ms(now_ms))
}

/// Add **another** grinder of an owned model (#488 follow-up 18): a
/// `GrinderAdd` JSON or `null`. See `de1_domain::add_another_grinder`.
///
/// # Errors
/// Throws when the grinders aren't a `Grinder[]` JSON.
#[wasm_bindgen(js_name = addAnotherGrinderJson)]
pub fn add_another_grinder_json(
    grinders_json: &str,
    name: &str,
    catalogue_id: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::add_another_grinder_json(grinders_json, name, catalogue_id, f64_to_ms(now_ms))
}

/// A grinder name as stored (REVIEW-513 follow-up 1): control characters,
/// newlines included, become one space, and the ends are trimmed. See
/// `de1_domain::clean_grinder_name`.
#[wasm_bindgen(js_name = cleanGrinderName)]
#[must_use]
pub fn clean_grinder_name(name: &str) -> String {
    de1_domain::clean_grinder_name(name)
}

/// The newest shot grind for a grinder (REVIEW-CORE M1): a `LastGrind` JSON
/// or `null`. See `de1_domain::newest_shot_grind`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = newestShotGrindJson)]
pub fn newest_shot_grind_json(input_json: &str) -> Result<String, String> {
    de1_domain::newest_shot_grind_json(input_json)
}

/// A bag's shot rows grouped into the newest grind per grinder (REVIEW-CORE
/// M1). See `de1_domain::last_grinds_from_rows`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = lastGrindsFromRowsJson)]
pub fn last_grinds_from_rows_json(rows_json: &str) -> Result<String, String> {
    de1_domain::last_grinds_from_rows_json(rows_json)
}

/// Brew's grinder picker rows for the selected bag (REVIEW-CORE M1). See
/// `de1_domain::grinder_pick_rows`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = grinderPickRowsJson)]
pub fn grinder_pick_rows_json(input_json: &str) -> Result<String, String> {
    de1_domain::grinder_pick_rows_json(input_json)
}

/// The bag editor's new row for a grinder, seeded from the newest shot
/// (REVIEW-CORE M1). See `de1_domain::new_bag_grind_row`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = newBagGrindRowJson)]
pub fn new_bag_grind_row_json(input_json: &str) -> Result<String, String> {
    de1_domain::new_bag_grind_row_json(input_json)
}

/// The yield target in grams (#658): `{ target: { mode, value }, doseG?,
/// fallbackG }` in, `{ yieldG }` out. See `de1_domain::resolve_yield_g`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = resolveYieldGJson)]
pub fn resolve_yield_g_json(input_json: &str) -> Result<String, String> {
    de1_domain::resolve_yield_g_json(input_json)
}

/// Correct a stored shot's dose (#664): `{ shot, doseG }` in, an
/// `EditedShotDose` JSON out. See `de1_domain::edit_shot_dose`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = editShotDoseJson)]
pub fn edit_shot_dose_json(input_json: &str) -> Result<String, String> {
    de1_domain::edit_shot_dose_json(input_json)
}

/// A shot's TDS and extraction as its draft leaves them (#767): a
/// `ShotExtractionInput` JSON in, a `ShotExtraction` JSON out. See
/// `de1_domain::shot_extraction`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = shotExtractionJson)]
pub fn shot_extraction_json(input_json: &str) -> Result<String, String> {
    de1_domain::shot_extraction_json(input_json)
}

/// Shot detail's dose line with its source (#666, X43): `{ dose, doseSource,
/// doseWeighed, weightUnit }` in, `{ line }` out ("18.4 g · typed (weighed
/// 18.1 g)", or null with no dose). See `de1_domain::dose_provenance_line`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = doseProvenanceLineJson)]
pub fn dose_provenance_line_json(input_json: &str) -> Result<String, String> {
    de1_domain::dose_provenance_line_json(input_json)
}

/// Brew's weight tile replayed over JSON (#666, the conformance suite). See
/// `de1_domain::weight_chip_json`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = weightChipJson)]
pub fn weight_chip_json(input_json: &str) -> Result<String, String> {
    de1_domain::weight_chip_json(input_json)
}

/// What a tap on Brew's weight tile does, for a profile and a recipe. Sends
/// nothing. See `de1_domain::weight_tile_tap`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = weightTileTapJson)]
pub fn weight_tile_tap_json(input_json: &str) -> Result<String, String> {
    de1_domain::weight_tile_tap_json(input_json)
}

/// The one-scale dose offer replayed over JSON (#665, the conformance
/// suite). See `de1_domain::cup_dose_offer_json`.
#[wasm_bindgen(js_name = cupDoseOfferJson)]
pub fn cup_dose_offer_json(input_json: &str) -> Result<String, String> {
    de1_domain::cup_dose_offer_json(input_json)
}

/// The actions a scale role's buttons may be set to (#664): `{ role }` in,
/// the `ButtonAction` array out. See `de1_domain::button_actions_for`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = buttonActionsForJson)]
pub fn button_actions_for_json(input_json: &str) -> Result<String, String> {
    de1_domain::button_actions_for_json(input_json)
}

/// A `ScaleRole` from its JSON spelling (`"cup"`, `"dose"`).
fn scale_role(role: &str) -> Result<de1_domain::ScaleRole, String> {
    serde_json::from_value(serde_json::Value::String(role.to_owned()))
        .map_err(|e| format!("scale role {role:?}: {e}"))
}

/// Whether a save loads what it saved (#646, #611): a `SaveLoadInput` JSON
/// (`origin`, `lock`, both required) in, a `SaveLoadPlan` JSON out. See
/// `de1_domain::save_load_plan`.
///
/// # Errors
/// Throws on malformed input, or one without `origin` or `lock`.
#[wasm_bindgen(js_name = saveLoadPlanJson)]
pub fn save_load_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::save_load_plan_json(input_json)
}

/// Whether an explicit profile load goes ahead (#650): a `ProfileLoadInput`
/// JSON (`lock`, required) in, a `ProfileLoadVerdict` JSON out. See
/// `de1_domain::profile_load_verdict`.
///
/// # Errors
/// Throws on malformed input, or one without `lock`.
#[wasm_bindgen(js_name = profileLoadVerdictJson)]
pub fn profile_load_verdict_json(input_json: &str) -> Result<String, String> {
    de1_domain::profile_load_verdict_json(input_json)
}

/// Whether shots may go up to Visualizer now (#628): a `ShotPushInput` JSON
/// in, a JSON boolean out. See `de1_domain::can_push_shots`.
///
/// # Errors
/// Throws on malformed input, or one missing a field.
#[wasm_bindgen(js_name = canPushShotsJson)]
pub fn can_push_shots_json(input_json: &str) -> Result<String, String> {
    de1_domain::can_push_shots_json(input_json)
}

/// Whether "Delete on Visualizer too" is offered for a shot (#628): a
/// `RemoteDeleteInput` JSON in, a JSON boolean out. See
/// `de1_domain::can_delete_remote`.
///
/// # Errors
/// Throws on malformed input, or one missing a field.
#[wasm_bindgen(js_name = canDeleteRemoteJson)]
pub fn can_delete_remote_json(input_json: &str) -> Result<String, String> {
    de1_domain::can_delete_remote_json(input_json)
}

/// Whether a Visualizer sync direction pushes (`backup` / `two-way`, #628).
#[wasm_bindgen(js_name = directionPushes)]
#[must_use]
pub fn direction_pushes(direction: &str) -> bool {
    de1_domain::direction_pushes(direction)
}

/// Whether a Visualizer sync direction pulls (`pull` / `two-way`, #628).
#[wasm_bindgen(js_name = directionPulls)]
#[must_use]
pub fn direction_pulls(direction: &str) -> bool {
    de1_domain::direction_pulls(direction)
}

/// Whether Visualizer uploads wait for the account (#628): unconfirmed, or a
/// change unanswered.
#[wasm_bindgen(js_name = uploadsHeld)]
#[must_use]
pub fn uploads_held(account_unconfirmed: bool, account_change_ask: bool) -> bool {
    de1_domain::uploads_held(de1_domain::UploadHold {
        account_unconfirmed,
        account_change_ask,
    })
}

/// Whether the backup reminder shows (#619): a `BackupReminderInput` JSON in,
/// a JSON boolean out. See `de1_domain::backup_reminder_due`.
///
/// # Errors
/// Throws on malformed input, or one without `nowMs`.
#[wasm_bindgen(js_name = backupReminderDueJson)]
pub fn backup_reminder_due_json(input_json: &str) -> Result<String, String> {
    de1_domain::backup_reminder_due_json(input_json)
}

/// Whether the automatic Drive copy is due (#619): an `AutoBackupDueInput`
/// JSON in, a JSON boolean out. See `de1_domain::auto_backup_due`.
///
/// # Errors
/// Throws on malformed input, or one without `nowMs` or `weekly`.
#[wasm_bindgen(js_name = autoBackupDueJson)]
pub fn auto_backup_due_json(input_json: &str) -> Result<String, String> {
    de1_domain::auto_backup_due_json(input_json)
}

/// Whether to hold the screen awake (#615): a `ScreenHoldInput` JSON in, a
/// JSON boolean out. See `de1_domain::holds_screen`.
///
/// # Errors
/// Throws on malformed input, or one missing a flag.
#[wasm_bindgen(js_name = holdsScreenJson)]
pub fn holds_screen_json(input_json: &str) -> Result<String, String> {
    de1_domain::holds_screen_json(input_json)
}

/// Display-only idle deadlines (#961): `IdleDisplayInput` JSON in,
/// `IdleDisplayDecision` JSON out.
///
/// # Errors
/// On malformed input.
#[wasm_bindgen(js_name = idleDisplayJson)]
pub fn idle_display_json(input_json: &str) -> Result<String, String> {
    de1_domain::idle_display_json(input_json)
}

/// The timed "Keep screen awake" choices, minutes, ascending (X41). See
/// `de1_domain::keep_awake_minute_choices`.
#[wasm_bindgen(js_name = keepAwakeMinuteChoices)]
#[must_use]
pub fn keep_awake_minute_choices(saver_min: u32, chosen: Option<u32>) -> Vec<u32> {
    de1_domain::keep_awake_minute_choices(saver_min, chosen)
}

/// The minutes a timed "Keep screen awake" hold runs: at least one, and never
/// ending before the saver starts (X41). See
/// `de1_domain::keep_awake_effective_minutes`.
/// The newest photos a screensaver slideshow keeps (SS2, #841).
#[wasm_bindgen(js_name = saverPhotoCap)]
#[must_use]
pub fn saver_photo_cap() -> u32 {
    de1_domain::SAVER_PHOTO_CAP
}

/// The size cap, in bytes, of the screensaver's downscaled-photo cache.
#[wasm_bindgen(js_name = saverCacheBytes)]
#[must_use]
#[allow(clippy::cast_precision_loss)] // 150 MiB is exact in an f64
pub fn saver_cache_bytes() -> f64 {
    de1_domain::SAVER_CACHE_BYTES as f64
}

#[wasm_bindgen(js_name = keepAwakeEffectiveMinutes)]
#[must_use]
pub fn keep_awake_effective_minutes(minutes: u32, saver_min: u32) -> u32 {
    de1_domain::keep_awake_effective_minutes(minutes, saver_min)
}

/// A setting row's words (#782): a `SettingCopyInput` JSON in, a
/// `SettingCopy` JSON out. See `de1_domain::setting_copy`.
///
/// # Errors
/// Throws on malformed input, or a setting with no copy in the core.
#[wasm_bindgen(js_name = settingCopyJson)]
pub fn setting_copy_json(input_json: &str) -> Result<String, String> {
    de1_domain::setting_copy_json(input_json)
}

/// The finishes the steam calibration sheet offers, °C (#848). See
/// `de1_domain::STEAM_FINISHES_C`.
#[wasm_bindgen(js_name = steamFinishesC)]
#[must_use]
pub fn steam_finishes_c() -> Vec<f32> {
    de1_domain::STEAM_FINISHES_C.to_vec()
}

/// Whether the app may start a flow (#653): a `StartPolicyInput` JSON
/// (`{"ghcInfo": n | null}`) in, a JSON `StartPolicy` out. See
/// `de1_domain::start_policy`. The live policy is the core's
/// (`startPolicy()`, `Event::StartPolicyChanged`).
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = startPolicyJson)]
pub fn start_policy_json(input_json: &str) -> Result<String, String> {
    de1_domain::start_policy_json(input_json)
}

/// The quiet hint for a flow that hasn't begun on a machine that may be
/// waiting for its group-head press (#808, #811): a `StartHintInput` JSON
/// (`{"state": "Steam", "policy": "Unknown"}`) in, a JSON string (or `null`)
/// out. See `de1_domain::start_hint`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = startHintJson)]
pub fn start_hint_json(input_json: &str) -> Result<String, String> {
    de1_domain::start_hint_json(input_json)
}

/// The words for a time to ready (#671): a `TimeToReadyView` JSON in, a JSON
/// `TtrCopy` out. See `de1_domain::time_to_ready_copy`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = timeToReadyCopyJson)]
pub fn time_to_ready_copy_json(input_json: &str) -> Result<String, String> {
    de1_domain::time_to_ready_copy_json(input_json)
}

/// A time to ready `elapsed_ms` after it came (#1485), for a screen that
/// counts the seconds itself: a `TimeToReadyView` JSON in, a JSON `TtrTick`
/// out. See `de1_domain::time_to_ready_tick`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = timeToReadyTickJson)]
pub fn time_to_ready_tick_json(input_json: &str, elapsed_ms: u32) -> Result<String, String> {
    de1_domain::time_to_ready_tick_json(input_json, elapsed_ms)
}

/// Machine overlay lines for both savers (#829). `SaverSnapshot` and optional
/// `TimeToReadyView` in, `SaverLine` array out, encoded as JSON.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverStatusLinesJson)]
pub fn saver_status_lines_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_status_lines_json(input_json)
}

/// Bean overlay for both savers (#829), including the current dose's stock
/// estimate; `SaverBeanLine` JSON or `null`.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverBeanLineJson)]
pub fn saver_bean_line_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_bean_line_json(input_json)
}

/// The Open-Meteo search for a typed place (#830): a name in, a URL or `null`
/// out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverPlaceSearchUrlJson)]
pub fn saver_place_search_url_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_place_search_url_json(input_json)
}

/// The Open-Meteo forecast request for a `SaverPlace` (#830): a URL or `null`.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverWeatherUrlJson)]
pub fn saver_weather_url_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_weather_url_json(input_json)
}

/// The places in a search's reply (#830): its text in, `SaverPlace`s out, or
/// `null` when it can't be read.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverPlacesJson)]
pub fn saver_places_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_places_json(input_json)
}

/// The reading in a forecast's reply (#830): `{ reply, place, atUnixMs }` in, a
/// `SaverWeather` or `null` out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverWeatherJson)]
pub fn saver_weather_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_weather_json(input_json)
}

/// Milliseconds until the weather is fetched again (#830):
/// `{ weather, place, nowUnixMs }` in.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverWeatherDueMsJson)]
pub fn saver_weather_due_ms_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_weather_due_ms_json(input_json)
}

/// The screensaver's weather row (#830):
/// `{ weather, place, fahrenheit, readAt, nowUnixMs }` in, a `SaverWeatherLine`
/// or `null` out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverWeatherLineJson)]
pub fn saver_weather_line_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_weather_line_json(input_json)
}

/// A pasted feed link as the https address to read (#830): a `SaverFeedLink`.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFeedLinkJson)]
pub fn saver_feed_link_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_feed_link_json(input_json)
}

/// Reads an RSS, Atom or JSON Feed reply (#830): `{ reply, host }` in, a
/// `SaverFeedContent` out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFeedJson)]
pub fn saver_feed_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_feed_json(input_json)
}

/// Today's Wikipedia "In the news" page (#830): the time in ms in, a URL out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverWikipediaUrlJson)]
pub fn saver_wikipedia_url_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_wikipedia_url_json(input_json)
}

/// Reads Wikipedia's reply (#830): its text in, a `SaverFeedContent` out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverWikipediaJson)]
pub fn saver_wikipedia_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_wikipedia_json(input_json)
}

/// The headlines on the saver now (#830):
/// `{ readings, nowUnixMs, rotation, count }` in, `SaverHeadline`s out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverHeadlinesJson)]
pub fn saver_headlines_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_headlines_json(input_json)
}

/// Milliseconds until a feed is read again (#830):
/// `{ readAtUnixMs, nowUnixMs }` in.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFeedDueMsJson)]
pub fn saver_feed_due_ms_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_feed_due_ms_json(input_json)
}

/// The line under a feed's name in Settings (#830):
/// `{ items, readAt, problem, nowUnixMs }` in.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFeedRowJson)]
pub fn saver_feed_row_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_feed_row_json(input_json)
}

/// "20 items, newest 2 h ago" (#1379): `{ items, nowUnixMs }` in.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFeedCountJson)]
pub fn saver_feed_count_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_feed_count_json(input_json)
}

/// The headlines read last, for Settings (#1379): `{ readings, nowUnixMs }`
/// in, `SaverRecentHeadline`s out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverRecentHeadlinesJson)]
pub fn saver_recent_headlines_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_recent_headlines_json(input_json)
}

/// Why a feed wasn't added (#830): a `SaverFeedProblem` in, the line out.
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFeedRefusalJson)]
pub fn saver_feed_refusal_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_feed_refusal_json(input_json)
}

/// The largest feed reply a shell reads, in bytes after decompression (#830).
#[wasm_bindgen(js_name = saverFeedReplyMax)]
#[must_use]
pub fn saver_feed_reply_max() -> u32 {
    u32::try_from(de1_domain::SAVER_FEED_REPLY_MAX).unwrap_or(u32::MAX)
}

/// The feeds a person can add to the screensaver (#830).
#[wasm_bindgen(js_name = saverFeedsMax)]
#[must_use]
pub fn saver_feeds_max() -> u32 {
    u32::try_from(de1_domain::SAVER_FEEDS_MAX).unwrap_or(u32::MAX)
}

/// What Wikipedia's reading is filed under, beside the feeds' own keys (#830).
#[wasm_bindgen(js_name = saverWikipediaKey)]
#[must_use]
pub fn saver_wikipedia_key() -> String {
    de1_domain::SAVER_WIKIPEDIA_KEY.to_owned()
}

/// Whether the idle screensaver waits (SS3, #841): a `SaverBusyInput` JSON
/// in, a JSON boolean out. See `de1_domain::saver_busy`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverBusyJson)]
pub fn saver_busy_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_busy_json(input_json)
}

/// The saver's night fallback, corner swap, drift and row rotation (SS3,
/// #841): a `SaverFrameInput` JSON in, a `SaverFrame` JSON out.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = saverFrameJson)]
pub fn saver_frame_json(input_json: &str) -> Result<String, String> {
    de1_domain::saver_frame_json(input_json)
}

/// A machine state name (`"Sleep"`, `"Idle"`, …) as the core's enum; an
/// unknown or empty name is none.
fn machine_state_named(name: Option<String>) -> Option<de1_protocol::MachineState> {
    serde_json::from_value(serde_json::Value::String(name?)).ok()
}

/// When the screensaver shows, goes, and when a tap wakes the DE1 (SS3,
/// #841), one per display. See `de1_domain::SaverPresence`. Times are the
/// shell's monotonic clock (`performance.now()`), in ms.
#[wasm_bindgen]
#[derive(Default)]
pub struct SaverPresence {
    inner: de1_domain::SaverPresence,
}

#[wasm_bindgen]
impl SaverPresence {
    /// No marks.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The app asked the DE1 to sleep (power button, schedule).
    #[wasm_bindgen(js_name = appSleepRequested)]
    pub fn app_sleep_requested(&mut self, now_ms: f64) {
        self.inner.app_sleep_requested(monotonic_ms(now_ms));
    }

    /// The idle timer sent Sleep (`IdleSleepRequested`).
    #[wasm_bindgen(js_name = idleSleepSent)]
    pub fn idle_sleep_sent(&mut self, now_ms: f64) {
        self.inner.idle_sleep_sent(monotonic_ms(now_ms));
    }

    /// The schedule woke the DE1 (`ScheduleWoke`).
    #[wasm_bindgen(js_name = scheduleWoke)]
    pub fn schedule_woke(&mut self, now_ms: f64) {
        self.inner.schedule_woke(monotonic_ms(now_ms));
    }

    /// A machine state report: `"keep"`, `"raise"` or `"dismiss"` (a
    /// `SaverChange`). `prev` is the state shown until now, if any.
    #[wasm_bindgen(js_name = machineState)]
    pub fn machine_state(
        &mut self,
        prev: Option<String>,
        next: &str,
        now_ms: f64,
        flash_holds: bool,
        run_holds: bool,
        saver_showing: bool,
    ) -> String {
        let Some(next) = machine_state_named(Some(next.to_owned())) else {
            return "keep".to_owned();
        };
        let change = self.inner.machine_state(
            machine_state_named(prev),
            next,
            monotonic_ms(now_ms),
            flash_holds,
            run_holds,
            saver_showing,
        );
        serde_json::to_value(change)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "keep".to_owned())
    }

    /// Whether a tap on the saver also wakes the DE1.
    #[wasm_bindgen(js_name = tapWakes)]
    #[must_use]
    pub fn tap_wakes(&self, wake_with_saver: bool, de1_ready: bool, state: Option<String>) -> bool {
        self.inner
            .tap_wakes(wake_with_saver, de1_ready, machine_state_named(state))
    }
}

/// A `performance.now()` reading as whole ms; negative or NaN is 0.
fn monotonic_ms(now_ms: f64) -> u64 {
    if now_ms.is_finite() && now_ms > 0.0 {
        // Saturating float-to-int cast: no wrap, past u64::MAX is u64::MAX.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ms = now_ms as u64;
        ms
    } else {
        0
    }
}

/// Whether the pending empty-bag prompt shows now (#620): a `BagPromptInput`
/// JSON in, a JSON boolean out. See `de1_domain::bag_prompt_shows`.
///
/// # Errors
/// Throws on malformed input, or one missing a flag.
#[wasm_bindgen(js_name = bagPromptShowsJson)]
pub fn bag_prompt_shows_json(input_json: &str) -> Result<String, String> {
    de1_domain::bag_prompt_shows_json(input_json)
}

/// The longest a shot keeps the dose scale, grinder and milk thermometer from
/// connecting, ms (#884).
#[wasm_bindgen(js_name = accessoryShotHoldMaxMs)]
pub fn accessory_shot_hold_max_ms() -> u32 {
    de1_domain::accessory_links::SHOT_HOLD_MAX_MS
}

/// How long a new empty-bag prompt ignores taps, ms (#620).
#[wasm_bindgen(js_name = bagPromptArmMs)]
pub fn bag_prompt_arm_ms() -> u32 {
    de1_domain::PROMPT_ARM_MS
}

/// What a Brew Steam, Hot water or Flush tap does (X60): a `ModeTapInput`
/// JSON in, a `ModeTap` JSON out. See `de1_domain::mode_tap`.
///
/// # Errors
/// Throws on malformed input, or one missing a field.
#[wasm_bindgen(js_name = modeTapJson)]
pub fn mode_tap_json(input_json: &str) -> Result<String, String> {
    de1_domain::mode_tap_json(input_json)
}

/// What a tap on Brew's Coffee button does (#1299): a `CoffeeTapInput` JSON
/// in, a `CoffeeTap` JSON out. See `de1_domain::coffee_tap`.
///
/// # Errors
/// Throws on malformed input, or one missing a field.
#[wasm_bindgen(js_name = coffeeTapJson)]
pub fn coffee_tap_json(input_json: &str) -> Result<String, String> {
    de1_domain::coffee_tap_json(input_json)
}

/// The profile library as a view model (#623): `{ profiles, hiddenIds, query }`
/// JSON in, a `ProfileLibraryView` JSON out. See
/// `de1_domain::profile_library_view`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = profileLibraryViewJson)]
pub fn profile_library_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::profile_library_view_json(input_json)
}

/// A profile chooser row's second line ("Decent · Espresso"). See
/// `de1_domain::profile_subline`.
#[wasm_bindgen(js_name = profileSubline)]
#[must_use]
pub fn profile_subline(author: &str, beverage_type: Option<String>) -> String {
    de1_domain::profile_subline(author, beverage_type.as_deref())
}

/// A profile chooser (the recipe editor's Shot step): `{ profiles:
/// ProfileRow[], hiddenIds: string[], query: ProfileChooserQuery }` JSON in, a
/// `ProfileChooserView` JSON out. See `de1_domain::profile_chooser_view`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = profileChooserViewJson)]
pub fn profile_chooser_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::profile_chooser_view_json(input_json)
}

/// A Brew picker's order (#623): a `PickerRankInput` JSON in, the ids JSON
/// out. See `de1_domain::rank_for_picker`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = rankForPickerJson)]
pub fn rank_for_picker_json(input_json: &str) -> Result<String, String> {
    de1_domain::rank_for_picker_json(input_json)
}

/// The deleted-shots ledger after a delete (#723): a `RecordDeletedInput` JSON
/// in, the ledger JSON out. See `de1_domain::record_deleted_shots`.
///
/// # Errors
/// Throws on malformed input, or one missing a field.
#[wasm_bindgen(js_name = recordDeletedShotsJson)]
pub fn record_deleted_shots_json(input_json: &str) -> Result<String, String> {
    de1_domain::record_deleted_shots_json(input_json)
}

/// The History search over rows in memory (#644): `{ rows, text, live }` JSON
/// in, `{ searched, ids }` JSON out. The fallback while the index can't
/// answer, by the index's rule. See `de1_history::history_search`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = historySearchJson)]
pub fn history_search_json(input_json: &str) -> Result<String, String> {
    de1_history::history_search_json(input_json)
}

/// "Start from this shot" (#610): `{ shot: DialInShot, live: DialInContext }`
/// JSON in, a `DialInPlan` JSON out. See `de1_domain::dial_in_from_shot`.
///
/// # Errors
/// Throws on malformed input, or one without `live`, its lists, settings or
/// lock.
#[wasm_bindgen(js_name = dialInFromShotJson)]
pub fn dial_in_from_shot_json(input_json: &str) -> Result<String, String> {
    de1_domain::dial_in_from_shot_json(input_json)
}

/// Quick Controls' Save plan (REVIEW-CORE M2). See
/// `de1_domain::quick_save_plan`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = quickSavePlanJson)]
pub fn quick_save_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::quick_save_plan_json(input_json)
}

/// The guarded Undo of an in-place Quick Controls Save (REVIEW-CORE M2). See
/// `de1_domain::quick_save_undo`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = quickSaveUndoJson)]
pub fn quick_save_undo_json(input_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::quick_save_undo_json(input_json, f64_to_ms(now_ms))
}

/// Archive a grinder, clearing the active pointer when it was the active one
/// (#488): a `GrinderArchive` JSON. See `de1_domain::archive_grinder`.
///
/// # Errors
/// Throws when the grinder isn't a `Grinder` JSON.
#[wasm_bindgen(js_name = archiveGrinderJson)]
pub fn archive_grinder_json(
    grinder_json: &str,
    active_id: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::archive_grinder_json(grinder_json, active_id, f64_to_ms(now_ms))
}

/// An archived grinder brought back, same id (#488). See
/// `de1_domain::restore_grinder`.
///
/// # Errors
/// Throws when the grinder isn't a `Grinder` JSON.
#[wasm_bindgen(js_name = restoreGrinderJson)]
pub fn restore_grinder_json(grinder_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::restore_grinder_json(grinder_json, f64_to_ms(now_ms))
}

/// A grinder edit's Save onto the row as stored (#488). See
/// `de1_domain::merge_grinder_edit`.
///
/// # Errors
/// Throws when a row isn't a `Grinder` JSON.
#[wasm_bindgen(js_name = mergeGrinderEditJson)]
pub fn merge_grinder_edit_json(
    base_json: &str,
    edited_json: &str,
    current_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::merge_grinder_edit_json(base_json, edited_json, current_json, f64_to_ms(now_ms))
}

/// New grinder records for an import's grinder names (#488). See
/// `de1_domain::grinders_for_names`.
///
/// # Errors
/// Throws when the grinders aren't a `Grinder[]` JSON.
#[wasm_bindgen(js_name = grindersForNamesJson)]
pub fn grinders_for_names_json(
    grinders_json: &str,
    names_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::grinders_for_names_json(grinders_json, names_json, f64_to_ms(now_ms))
}

/// The active grinder (`Grinder` JSON or `null`) (#488). See
/// `de1_domain::active_grinder`.
#[wasm_bindgen(js_name = activeGrinderJson)]
pub fn active_grinder_json(grinders_json: &str, active_id: &str) -> String {
    de1_domain::active_grinder_json(grinders_json, active_id)
}

/// The grinder a typed name names (`Grinder` JSON or `null`): an exact name
/// first, then through the catalogue ("Niche" → an owned Niche Zero),
/// tombstones never. See `de1_domain::grinder_named`.
#[wasm_bindgen(js_name = grinderNamedJson)]
pub fn grinder_named_json(grinders_json: &str, name: &str) -> String {
    de1_domain::grinder_named_json(grinders_json, name)
}

/// The library migration (#488): `{grinders, beans, grinderModel, gate}` in,
/// a `GrinderLibraryMigration` JSON out; nothing runs unless `gate` (a
/// `MigrationGate`) says the library and settings read. See
/// `de1_domain::migrate_grinder_library`.
///
/// # Errors
/// Throws on malformed input: keep what you have.
#[wasm_bindgen(js_name = migrateGrinderLibraryJson)]
pub fn migrate_grinder_library_json(payload_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::migrate_grinder_library_json(payload_json, f64_to_ms(now_ms))
}

/// Brew's Save of the grind to the (bag, grinder) row (#488): a `GrindSave`
/// JSON. See `de1_domain::save_bag_grind`.
///
/// # Errors
/// Throws on a malformed bag or grinder.
#[wasm_bindgen(js_name = saveBagGrindJson)]
pub fn save_bag_grind_json(
    bean_json: &str,
    grinder_json: &str,
    grind: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::save_bag_grind_json(bean_json, grinder_json, grind, f64_to_ms(now_ms))
}

/// Brew's Save of the grind with the grinder's settings now (grind-by-weight
/// GW2): a `GrindSave` JSON. `settings_json` is a `GrinderSyncSettings` JSON
/// (`grinderLiveSettings`) or `null`. See
/// `de1_domain::save_bag_grind_with_settings`.
///
/// # Errors
/// Throws on a malformed bag, grinder or settings.
#[wasm_bindgen(js_name = saveBagGrindWithSettingsJson)]
pub fn save_bag_grind_with_settings_json(
    bean_json: &str,
    grinder_json: &str,
    grind: &str,
    settings_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::save_bag_grind_with_settings_json(
        bean_json,
        grinder_json,
        grind,
        settings_json,
        f64_to_ms(now_ms),
    )
}

/// The grind rows the bag editor's Save refuses, by slot key (#488, #936). See
/// `de1_domain::bag_grinds_to_fix`.
///
/// # Errors
/// Throws on a malformed bag.
#[wasm_bindgen(js_name = bagGrindsToFixJson)]
pub fn bag_grinds_to_fix_json(bean_json: &str) -> Result<String, String> {
    de1_domain::bag_grinds_to_fix_json(bean_json)
}

/// The bag editor's row keys, one per (grinder, family) (#936). See
/// `de1_domain::bag_grind_slots`.
///
/// # Errors
/// Throws on malformed rows.
#[wasm_bindgen(js_name = bagGrindSlotsJson)]
pub fn bag_grind_slots_json(rows_json: &str) -> Result<String, String> {
    de1_domain::bag_grind_slots_json(rows_json)
}

/// Selecting a bag as one change and its Undo (#488, review F6). See
/// `de1_domain::resolve_bag_selection`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = resolveBagSelectionJson)]
pub fn resolve_bag_selection_json(input_json: &str) -> Result<String, String> {
    de1_domain::resolve_bag_selection_json(input_json)
}

/// The grind Brew takes on switching grinder (#488). See
/// `de1_domain::resolve_grinder_switch`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = resolveGrinderSwitchJson)]
pub fn resolve_grinder_switch_json(input_json: &str) -> Result<String, String> {
    de1_domain::resolve_grinder_switch_json(input_json)
}

/// The Undo of a bag selection (REVIEW-CORE H4): `{selection, now}` in,
/// the `SelectionChange` to apply out. See `de1_domain::bag_selection_undo`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = bagSelectionUndoJson)]
pub fn bag_selection_undo_json(input_json: &str) -> Result<String, String> {
    de1_domain::bag_selection_undo_json(input_json)
}

/// The bag's remaining after a bag-editor edit (REVIEW-CORE H6): a
/// `RemainingEdit` JSON in, the grams out. See `de1_domain::edited_remaining`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = editedRemainingJson)]
pub fn edited_remaining_json(input_json: &str) -> Result<String, String> {
    de1_domain::edited_remaining_json(input_json)
}

/// The grinders as the bag editor sees them (FINAL S7). See
/// `de1_domain::bag_editor_grinders`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = bagEditorGrindersJson)]
pub fn bag_editor_grinders_json(stored_json: &str, staged_json: &str) -> Result<String, String> {
    de1_domain::bag_editor_grinders_json(stored_json, staged_json)
}

/// A grinder picked in the bag editor, staged in its draft (FINAL S7): a
/// `StagedGrinderPick` JSON or `null`. See `de1_domain::stage_grinder_pick`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = stageGrinderPickJson)]
pub fn stage_grinder_pick_json(input_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::stage_grinder_pick_json(input_json, f64_to_ms(now_ms))
}

/// What the bag editor's Save writes for its staged grinders (FINAL S7). See
/// `de1_domain::staged_grinders_on_save`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = stagedGrindersOnSaveJson)]
pub fn staged_grinders_on_save_json(input_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::staged_grinders_on_save_json(input_json, f64_to_ms(now_ms))
}

/// What a completed shot does (REVIEW-CORE M4): a `ShotEffectsInput` JSON
/// in, a `ShotEffects` JSON out. See `de1_domain::shot_effects`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = shotEffectsJson)]
pub fn shot_effects_json(input_json: &str) -> Result<String, String> {
    de1_domain::shot_effects_json(input_json)
}

/// A completed shot's bag change and its row's `bagDebit` (review MF1): a
/// `ShotDebitInput` JSON in, a `ShotDebit` JSON out. See
/// `de1_domain::shot_debit`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = shotDebitJson)]
pub fn shot_debit_json(input_json: &str) -> Result<String, String> {
    de1_domain::shot_debit_json(input_json)
}

/// A logged shot moved to another bag or to none (review MF1): a
/// `ShotBagMoveInput` JSON in, a `ShotBagMove` JSON out. See
/// `de1_domain::shot_bag_move`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = shotBagMoveJson)]
pub fn shot_bag_move_json(input_json: &str) -> Result<String, String> {
    de1_domain::shot_bag_move_json(input_json)
}

/// A bag's snapshot for a shot, a logged brew or a shot moved to another
/// bag: a `Bean` JSON and the roaster's name (blank = none) in, a `ShotBean`
/// JSON out, without the bag's legacy grind and grinder. See
/// `de1_domain::ShotBean::snapshot_of`.
///
/// # Errors
/// Throws on a malformed bag.
#[wasm_bindgen(js_name = shotBeanSnapshotJson)]
pub fn shot_bean_snapshot_json(bean_json: &str, roaster_name: &str) -> Result<String, String> {
    de1_domain::shot_bean_snapshot_json(bean_json, roaster_name)
}

/// Auto-save after a kept shot, on the recording device only (#488, review
/// F8). See `de1_domain::auto_save_shot_grind`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = autoSaveShotGrindJson)]
pub fn auto_save_shot_grind_json(input_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::auto_save_shot_grind_json(input_json, f64_to_ms(now_ms))
}

/// A grind dial number as stored text on a scale (round 2, H1). See
/// `de1_domain::grind_text`.
///
/// # Errors
/// Throws on a malformed scale.
#[wasm_bindgen(js_name = grindTextJson)]
pub fn grind_text_json(dial: f64, scale_json: &str) -> Result<String, String> {
    de1_domain::grind_text_json(dial, scale_json)
}

/// A typed or stored grind as a number, or `undefined` when it isn't a
/// plain one (thirds such as "4⅓" and "4 1/3" read; no exponent, at most
/// 1e6). See `de1_domain::grind_number`.
#[wasm_bindgen(js_name = grindNumber)]
#[must_use]
pub fn grind_number(grind: &str) -> Option<f64> {
    de1_domain::grind_number(grind)
}

/// Whether a scale counts in thirds (the Fellow Ode). See
/// `de1_domain::counts_in_thirds`.
///
/// # Errors
/// Throws on a malformed scale.
#[wasm_bindgen(js_name = countsInThirdsJson)]
pub fn counts_in_thirds_json(scale_json: &str) -> Result<bool, String> {
    de1_domain::counts_in_thirds_json(scale_json)
}

/// Whether two grinds are the same: numeric when both parse, else trimmed
/// text. See `de1_domain::same_grind`.
#[wasm_bindgen(js_name = sameGrind)]
#[must_use]
pub fn same_grind(a: &str, b: &str) -> bool {
    de1_domain::same_grind(a, b)
}

/// A grind with its scale's unit ("480 μm", "2.1.3", "—"). See
/// `de1_domain::format_grind`.
///
/// # Errors
/// Throws on a malformed scale.
#[wasm_bindgen(js_name = formatGrindJson)]
pub fn format_grind_json(grind: &str, scale_json: &str) -> Result<String, String> {
    de1_domain::format_grind_json(grind, scale_json)
}

/// Why a typed scale can't be stored: a `ScaleRefusal` JSON or `null`. See
/// `de1_domain::grind_scale_refusal`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = grindScaleRefusalJson)]
pub fn grind_scale_refusal_json(scale_json: &str) -> Result<String, String> {
    de1_domain::grind_scale_refusal_json(scale_json)
}

/// What Brew's grind is (round 2, H2): a `BrewGrindView` JSON. See
/// `de1_domain::brew_grind_view`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = brewGrindViewJson)]
pub fn brew_grind_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::brew_grind_view_json(input_json)
}

/// The Quick Controls grind chips around Brew's grind (round 2, L1): a
/// `GrindChip` array JSON. See `de1_domain::grind_chips`.
///
/// # Errors
/// Throws on a malformed scale.
#[wasm_bindgen(js_name = grindChipsJson)]
pub fn grind_chips_json(
    scale_json: &str,
    around: Option<String>,
    count: u32,
) -> Result<String, String> {
    de1_domain::grind_chips_json(scale_json, around.as_deref(), count)
}

/// "Restore defaults": the current `CommonSettings` JSON and line-frequency
/// override in, a `SettingsReset` JSON out. See
/// `de1_domain::app_settings::reset_settings`.
#[wasm_bindgen(js_name = resetSettingsJson)]
pub fn reset_settings_json(current_json: &str, line_frequency_hz: f32) -> String {
    de1_domain::app_settings::reset_settings_json(current_json, line_frequency_hz)
}

/// What importing a de1app `settings.tdb` would change (#656): the file's text
/// and the current `CommonSettings` JSON in, a `SettingsImportPlan` JSON out.
/// See `de1_domain::settings_import_plan`.
///
/// # Errors
/// Throws "This isn't a de1app settings.tdb file." when the file doesn't parse.
#[wasm_bindgen(js_name = planSettingsTdbImport)]
pub fn plan_settings_tdb_import(
    content: &str,
    current_common_json: &str,
) -> Result<String, String> {
    de1_domain::plan_settings_tdb_import(content, current_common_json)
}

/// Resolve the Brew screen's service-mode display targets (steam /
/// hot-water / flush) — machine value → Quick-Controls dial → legacy
/// default, per field. Takes `ModeTargetInputs` JSON, returns
/// `ModeTargets` JSON. See `de1_domain::resolve_mode_targets`
/// (review #41 — the two shells' derivations had drifted).
#[wasm_bindgen(js_name = resolveModeTargets)]
pub fn resolve_mode_targets(inputs_json: &str) -> Result<String, String> {
    let inputs: de1_domain::ModeTargetInputs =
        serde_json::from_str(inputs_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&de1_domain::resolve_mode_targets(&inputs)).map_err(|e| e.to_string())
}

/// The hot-water steppers' ranges, chips and default dose for the shipped
/// firmware, as `HotWaterBounds` JSON. See `de1_domain::hot_water_bounds`.
#[wasm_bindgen(js_name = hotWaterBoundsJson)]
pub fn hot_water_bounds_json() -> String {
    de1_domain::hot_water_bounds_json()
}

/// The hot-water dose to start from for stored settings that may predate the
/// modes: `StoredHotWater` JSON and an optional marker in, `HotWaterDose`
/// JSON out. See `de1_domain::initial_hot_water_dose`.
#[wasm_bindgen(js_name = initialHotWaterDose)]
pub fn initial_hot_water_dose(
    stored_json: &str,
    marker_json: Option<String>,
) -> Result<String, String> {
    de1_domain::initial_hot_water_dose_json(stored_json, marker_json.as_deref())
}

/// Resolve a hot-water dose for a shot context, for previews and tests:
/// `HotWaterDose` and `HotWaterContext` JSON in, `HotWaterTarget` JSON out.
/// See `de1_domain::resolve_hot_water`.
#[wasm_bindgen(js_name = resolveHotWaterJson)]
pub fn resolve_hot_water_json(dose_json: &str, ctx_json: &str) -> Result<String, String> {
    de1_domain::resolve_hot_water_json(dose_json, ctx_json)
}

/// Assemble the Visualizer `PATCH /shots/{id}` body from a
/// `ShotPatchInputs` JSON (rating→flavor rule, inline-bean block,
/// key naming — one builder for both shells; review #42), fitted to the
/// account tier: `premium` is the cached flag (`undefined`/`null` =
/// unknown → treated as free, premium-only fields dropped). Returns the
/// inner body JSON — the caller wraps it in the `{ "shot": … }` envelope —
/// or `undefined` when the PATCH must be skipped (nothing left to apply).
/// See `de1_domain::visualizer_shot_patch_json`.
#[wasm_bindgen(js_name = visualizerShotPatchJson)]
pub fn visualizer_shot_patch_json(
    inputs_json: &str,
    premium: Option<bool>,
) -> Result<Option<String>, String> {
    de1_domain::visualizer_shot_patch_json(inputs_json, premium)
}

/// The indices to KEEP when downsampling a shot's telemetry for storage
/// (every-Nth plus always the last) — one policy for every shell. See
/// `de1_domain::downsample_indices`.
#[wasm_bindgen(js_name = downsampleIndices)]
pub fn downsample_indices(len: u32, cap: u32) -> Vec<u32> {
    de1_domain::downsample_indices(len, cap)
}

/// The bag's remaining grams after a pulled shot debits `dose_g`, floored at 0
/// — shared `de1_domain::debit_remaining`. `undefined` means nothing to debit
/// (already empty / bad dose): don't persist or touch `updatedAt`. The shell
/// owns the empty-bag + rating prompts.
#[wasm_bindgen]
pub fn debit_remaining(remaining: f32, dose_g: f32) -> Option<f32> {
    de1_domain::debit_remaining(remaining, dose_g)
}

/// The grams a debit actually takes — shared `de1_domain::debit_taken`: what a
/// shot row records as its `bagDebit`.
#[wasm_bindgen]
pub fn debit_taken(remaining: f32, dose_g: f32) -> f32 {
    de1_domain::debit_taken(remaining, dose_g)
}

/// The bag's remaining grams after a shot moves off it — shared
/// `de1_domain::credit_shot_debit`: only the grams the row took go back, capped
/// at `bag_size`; an untracked bag gains nothing. `bag_debit` is `undefined` for
/// a row from before the field. `undefined` = nothing to persist.
#[wasm_bindgen]
pub fn credit_shot_debit(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    dose_g: f32,
) -> Option<f32> {
    de1_domain::credit_shot_debit(remaining, bag_size, bag_debit, dose_g)
}

/// Re-settle a bag after a logged brew's dose edit — shared
/// `de1_domain::resettle_remaining` (only the net change moves; `undefined` =
/// nothing to persist, including an unchanged dose).
#[wasm_bindgen]
pub fn resettle_remaining(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    old_dose: f32,
    new_dose: f32,
) -> Option<f32> {
    de1_domain::resettle_remaining(remaining, bag_size, bag_debit, old_dose, new_dose)
}

/// What the row records as taken from its bag after that dose edit — shared
/// `de1_domain::resettled_bag_debit`.
#[wasm_bindgen]
pub fn resettled_bag_debit(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    old_dose: f32,
    new_dose: f32,
) -> f32 {
    de1_domain::resettled_bag_debit(remaining, bag_size, bag_debit, old_dose, new_dose)
}

/// The row a bag deleted on this device leaves (`Bean` JSON in and out):
/// only what matching needs. See `de1_domain::bean_tombstone`.
#[wasm_bindgen(js_name = beanTombstoneJson)]
pub fn bean_tombstone_json(bean_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::bean_tombstone_json(bean_json, f64_to_ms(now_ms))
}

/// The row a roaster on Visualizer deleted on this device leaves (`Roaster`
/// JSON in and out): only what matching needs. See
/// `de1_domain::roaster_tombstone`.
#[wasm_bindgen(js_name = roasterTombstoneJson)]
pub fn roaster_tombstone_json(roaster_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::roaster_tombstone_json(roaster_json, f64_to_ms(now_ms))
}

/// The bag every new bag starts from (#621): a `BlankBeanInput` JSON (`id`,
/// `nowMs`) in, a `Bean` JSON out. See `de1_domain::blank_bean`.
///
/// # Errors
/// Throws on malformed input, or one without `id` or `nowMs`.
#[wasm_bindgen(js_name = blankBeanJson)]
pub fn blank_bean_json(input_json: &str) -> Result<String, String> {
    de1_domain::blank_bean_json(input_json)
}

/// A profile with `yieldOut` kept equal to dose × ratio in ratio mode (#662):
/// every profile is saved through it, so a ratio profile's grams never go
/// stale.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = withRatioYieldJson)]
pub fn with_ratio_yield_json(profile_json: &str) -> Result<String, String> {
    de1_domain::with_ratio_yield_json(profile_json)
}

/// The profile editors' `g | 1:x` toggle (#662, `switch_yield_mode`):
/// `{ target, doseG?, fallbackG }` in, `{ target }` out.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = switchYieldModeJson)]
pub fn switch_yield_mode_json(input_json: &str) -> Result<String, String> {
    de1_domain::switch_yield_mode_json(input_json)
}

/// The "This cup" chip, its list and the ready card's lines (#662,
/// `cup_view`): a `CupViewInput` JSON in, a `CupView` out.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = cupViewJson)]
pub fn cup_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::cup_view_json(input_json)
}

/// The line a profile pick shows when it cleared this cup's changes (#662,
/// `cup_cleared_line`): a `CupClearedInput` JSON in, `{ line }` out.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = cupClearedLineJson)]
pub fn cup_cleared_line_json(input_json: &str) -> Result<String, String> {
    de1_domain::cup_cleared_line_json(input_json)
}

/// The next cup's shot values with their sources (#659, `resolve_cup`): a
/// `CupInputs` JSON in, a `ResolvedCup` JSON out.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = resolveCupJson)]
pub fn resolve_cup_json(input_json: &str) -> Result<String, String> {
    de1_domain::resolve_cup_json(input_json)
}

/// This cup's state machine over a list of events (#659): a `CupEndInput`
/// JSON in, a `CupEndOutput` JSON out. The shared conformance suite replays
/// it; the core runs the same rule on its own events.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = cupEndJson)]
pub fn cup_end_json(input_json: &str) -> Result<String, String> {
    de1_domain::cup_end_json(input_json)
}

/// The drink type an imported JSON profile gets (#660): `{ beverageType,
/// title }` in, the type's wire spelling out. The shared conformance suite
/// replays it; the import itself applies the same rule in the core.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = importBeverageTypeJson)]
pub fn import_beverage_type_json(input_json: &str) -> Result<String, String> {
    de1_domain::import_beverage_type_json(input_json)
}

/// A new bag copied from a bean (`Bean` JSON in and out): `new_id`,
/// "<name> (copy)", `now_ms` stamps, and no Visualizer id, Beanconqueror
/// id, photo ref, tombstone, archive or pin. See
/// `de1_domain::duplicate_bean`.
#[wasm_bindgen(js_name = duplicateBeanJson)]
pub fn duplicate_bean_json(bean_json: &str, new_id: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::duplicate_bean_json(bean_json, new_id, f64_to_ms(now_ms))
}

/// Merge an imported bean library into the local one — the rule both shells
/// use. Input `{incomingBeans, incomingRoasters, libraryBeans,
/// libraryRoasters}`, output a `BeanImportMerge` JSON. See
/// `de1_domain::merge_bean_import`.
#[wasm_bindgen(js_name = mergeBeanImportJson)]
pub fn merge_bean_import_json(payload: &str) -> Result<String, String> {
    de1_domain::merge_bean_import_json(payload)
}

/// A bean with its Frozen switch set (`Bean` JSON in and out): freeze stamps
/// today, defrost stamps `defrostedOn` and keeps `frozenOn`, refreeze carries
/// the earlier frozen span; days off roast never moves. See
/// `de1_domain::set_bean_frozen`.
#[wasm_bindgen(js_name = setBeanFrozenJson)]
pub fn set_bean_frozen_json(bean_json: &str, frozen: bool, now_ms: f64) -> Result<String, String> {
    de1_domain::set_bean_frozen_json(bean_json, frozen, f64_to_ms(now_ms))
}

/// A bag editor's Save (`Bean` JSON in and out): the fields the user changed
/// (`editedJson` against `baseJson`, the bag the editor opened on) applied
/// onto `currentJson`, the bag as stored now, so a debit or a sync during the
/// edit stands. `updatedAt` is bumped when anything changed. See
/// `de1_domain::merge_bean_edit`.
#[wasm_bindgen(js_name = mergeBeanEditJson)]
pub fn merge_bean_edit_json(
    base_json: &str,
    edited_json: &str,
    current_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::merge_bean_edit_json(base_json, edited_json, current_json, f64_to_ms(now_ms))
}

/// A roaster editor's Save (`Roaster` JSON in and out) — the
/// `mergeBeanEditJson` rule for a roaster. See
/// `de1_domain::merge_roaster_edit`.
#[wasm_bindgen(js_name = mergeRoasterEditJson)]
pub fn merge_roaster_edit_json(
    base_json: &str,
    edited_json: &str,
    current_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::merge_roaster_edit_json(base_json, edited_json, current_json, f64_to_ms(now_ms))
}

/// A profile editor's Save (profile JSON in and out), field by field: the
/// fields the user changed onto the stored profile, the body (segments and
/// preinfusion count) whole. See `de1_domain::merge_profile_edit`.
#[wasm_bindgen(js_name = mergeProfileEditJson)]
pub fn merge_profile_edit_json(
    base_json: &str,
    edited_json: &str,
    current_json: &str,
) -> Result<String, String> {
    de1_domain::merge_profile_edit_json(base_json, edited_json, current_json)
}

/// The "≈N brews left" estimate — shared
/// `de1_domain::brews_remaining_estimate` (the bag's newest ≤10 doses,
/// newest first; 18 g fallback).
#[wasm_bindgen]
pub fn brews_remaining_estimate(remaining_g: f32, recent_doses: &[f32]) -> u32 {
    de1_domain::brews_remaining_estimate(remaining_g, recent_doses)
}

/// How much is left in a bag, as `BagStock` JSON — shared
/// `de1_domain::bag_stock`. Mirrors the FFI `bag_stock_json`.
#[wasm_bindgen(js_name = bagStockJson)]
pub fn bag_stock_json(remaining_g: f32, bag_size_g: f32, recent_doses: &[f32]) -> String {
    de1_domain::bag_stock_json(remaining_g, bag_size_g, recent_doses)
}

// ─── Unit conversions (audit #1) ────────────────────────────────────────
//
// Pure `f32 → f32` math, mirroring `de1_domain::units`. The shell's
// `$lib/settings/format` keeps the unit-label string, the `—` placeholder,
// and the per-dimension decimal precision; it reaches here only for the
// numeric conversion so every shell trusts the same constants.

/// Convert a weight in grams to ounces (`g × 0.035274`).
#[wasm_bindgen]
pub fn grams_to_oz(grams: f32) -> f32 {
    de1_domain::grams_to_oz(grams)
}

/// Convert a weight in ounces to grams (`oz × 28.3495`).
#[wasm_bindgen]
pub fn oz_to_grams(oz: f32) -> f32 {
    de1_domain::oz_to_grams(oz)
}

/// Convert a temperature in Celsius to Fahrenheit (`°C × 9/5 + 32`).
#[wasm_bindgen]
pub fn celsius_to_fahrenheit(celsius: f32) -> f32 {
    de1_domain::celsius_to_fahrenheit(celsius)
}

/// Convert a temperature in Fahrenheit to Celsius (`(°F − 32) × 5/9`).
#[wasm_bindgen]
pub fn fahrenheit_to_celsius(fahrenheit: f32) -> f32 {
    de1_domain::fahrenheit_to_celsius(fahrenheit)
}

/// Convert a pressure in bar to psi (`bar × 14.5038`).
#[wasm_bindgen]
pub fn bar_to_psi(bar: f32) -> f32 {
    de1_domain::bar_to_psi(bar)
}

/// Convert a pressure in psi to bar (`psi × 0.0689476`).
#[wasm_bindgen]
pub fn psi_to_bar(psi: f32) -> f32 {
    de1_domain::psi_to_bar(psi)
}

/// Convert a volume in ml to US fluid ounces (`ml × 0.033814`).
#[wasm_bindgen]
pub fn ml_to_fl_oz(ml: f32) -> f32 {
    de1_domain::ml_to_fl_oz(ml)
}

/// Convert a volume in US fluid ounces to ml (`fl oz × 29.5735`).
#[wasm_bindgen]
pub fn fl_oz_to_ml(fl_oz: f32) -> f32 {
    de1_domain::fl_oz_to_ml(fl_oz)
}

// ─── Visualizer-sync helpers (audit #4) ─────────────────────────────────
//
// Pure de-dup signatures + the reconcile action planner, ported from
// the web shell's `shot-sync-signatures.ts` into `de1_domain::visualizer_sync`
// so every shell (web today, Android tomorrow) shares one algorithm
// and one set of byte-identical hashes. The bridge marshals the
// `reconcile_shots` `(local, remote)` pair as JSON, matching the
// rest of the JSON-string FFI surface (`import_*_json_shot`, etc).

/// djb2 hex signature for a shot — `(completedAt, duration,
/// profileName, finalWeight)`. Pure helper; mirrors the TS
/// `signatureForShot` so a JS / Rust call on the same inputs emits
/// the same hex string. See `de1_domain::signature_for_shot`.
#[wasm_bindgen(js_name = signatureForShot)]
pub fn signature_for_shot(
    completed_at: f64,
    duration: f64,
    profile_name: Option<String>,
    final_weight: Option<f32>,
) -> String {
    // JS hands us integer-valued `f64`s for the unix-ms timestamps (a
    // plain `i64` doesn't cross the wasm-bindgen ABI cleanly); `f64_to_ms`
    // truncates defensively, non-finite → 0 rather than a panic.
    de1_domain::signature_for_shot(
        f64_to_ms(completed_at),
        f64_to_ms(duration),
        profile_name.as_deref(),
        final_weight,
    )
}

/// djb2 hex signature for a bean — `(name, roasterName, roastedOn)`.
/// See `de1_domain::signature_for_bean`.
#[wasm_bindgen(js_name = signatureForBean)]
pub fn signature_for_bean(
    name: String,
    roaster_name: Option<String>,
    roasted_on: Option<String>,
) -> String {
    de1_domain::signature_for_bean(&name, roaster_name.as_deref(), roasted_on.as_deref())
}

/// djb2 hex signature for a roaster — normalised name. See
/// `de1_domain::signature_for_roaster`.
#[wasm_bindgen(js_name = signatureForRoaster)]
pub fn signature_for_roaster(name: String) -> String {
    de1_domain::signature_for_roaster(&name)
}

/// djb2 base-36 fingerprint of the effective profile — the library
/// `CremaProfile` JSON with the optional Quick Controls overrides JSON applied
/// — i.e. the hash of exactly the bytes `an upload of `(profile, qc)` writes. See
/// `de1_domain::effective_profile_fingerprint`.
///
/// # Errors
///
/// Returns the JSON parse error string when either payload fails to
/// deserialise.
#[wasm_bindgen(js_name = effectiveProfileFingerprint)]
pub fn effective_profile_fingerprint(
    profile_json: &str,
    qc_json: Option<String>,
) -> Result<String, String> {
    de1_domain::effective_profile_fingerprint_json(profile_json, qc_json.as_deref())
}

/// The effective profile: the library `CremaProfile` JSON with the optional
/// Quick Controls overrides JSON applied by the core — the profile an upload
/// of `(profile, qc)` sends, and what "Save preset" saves. See
/// `de1_domain::effective_crema_profile`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = effectiveCremaProfile)]
pub fn effective_crema_profile(
    profile_json: &str,
    qc_json: Option<String>,
) -> Result<String, String> {
    de1_domain::effective_crema_profile_json(profile_json, qc_json.as_deref())
}

/// The Quick Controls overrides after the core's lifecycle rule: brew
/// temperature clamped into the profile's range, values equal to the
/// profile's own dropped. JSON `CupChanges` in and out. See
/// `de1_domain::normalize_cup_changes`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = normalizeCupChanges)]
pub fn normalize_cup_changes(
    profile_json: &str,
    qc_json: Option<String>,
) -> Result<String, String> {
    de1_domain::normalize_cup_changes_json(profile_json, qc_json.as_deref())
}

/// The brew-temperature dial's range for a `CremaProfile` JSON, as a JSON
/// `BrewTempRange` (`{min, max, anchor}`). See `de1_domain::brew_temp_range`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = brewTempRange)]
pub fn brew_temp_range(profile_json: &str) -> Result<String, String> {
    de1_domain::brew_temp_range_json(profile_json)
}

/// A `CremaProfile` JSON with its top-level `brewTemp` derived from the first
/// step's temperature (the brew-temp dial's anchor) — applied on load and save
/// so every surface shows the same number. See
/// `de1_domain::with_derived_brew_temp`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = withDerivedBrewTemp)]
pub fn with_derived_brew_temp(profile_json: &str) -> Result<String, String> {
    de1_domain::with_derived_brew_temp_json(profile_json)
}

/// The pre-infusion dial for a `CremaProfile` JSON, as a JSON
/// `PreinfusionDial` (`{min, max, seconds, adjustable}`). See
/// `de1_domain::preinfusion_dial`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = preinfusionDial)]
pub fn preinfusion_dial(profile_json: &str) -> Result<String, String> {
    de1_domain::preinfusion_dial_json(profile_json)
}

/// The profile's pre-infusion time, seconds — the total of its leading
/// pre-infusion segments. See `de1_domain::preinfusion_seconds`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = preinfusionSeconds)]
pub fn preinfusion_seconds(profile_json: &str) -> Result<f32, String> {
    de1_domain::preinfusion_seconds_json(profile_json)
}

/// Convert an editable `CremaProfile` JSON into the wire `Profile` JSON the DE1
/// upload / v2-export path speaks. The segment↔step adapter lives in the core
/// (`de1_domain::crema_profile`) so every shell shares one mapping — replacing
/// the web's former TypeScript `toCoreProfile`.
///
/// # Errors
///
/// Returns the JSON error string when `crema_json` is malformed.
#[wasm_bindgen(js_name = cremaProfileToWire)]
pub fn crema_profile_to_wire(crema_json: &str) -> Result<String, String> {
    de1_domain::crema_profile_to_wire_json(crema_json)
}

/// Convert a wire `Profile` JSON into an editable `CremaProfile` JSON (the
/// editor / library shape), synthesising roast / tags / defaults — replacing
/// the web's former TypeScript `fromCoreProfile`. See
/// `de1_domain::crema_profile_from_wire_json`.
///
/// # Errors
///
/// Returns the JSON error string when `wire_json` is malformed.
#[wasm_bindgen(js_name = cremaProfileFromWire)]
pub fn crema_profile_from_wire(wire_json: &str) -> Result<String, String> {
    de1_domain::crema_profile_from_wire_json(wire_json)
}

/// Parse a community-v2 `.json` profile into the wire `Profile` JSON — the
/// free-function form of the bridge's `import_v2_json_profile`, callable from
/// the sync layer (which holds no bridge instance) so a shot pulled from
/// Visualizer can have its recipe attached at pull time (#12).
///
/// # Errors
///
/// Returns the error string when `content` is not a valid v2 profile.
#[wasm_bindgen(js_name = parseV2Profile)]
pub fn parse_v2_profile(content: &str) -> Result<String, String> {
    // A shot's embedded recipe: up to 32 steps stay readable (#6 #6).
    de1_domain::import_v2_json_embedded(content)
        .map_err(|e| e.to_string())
        .and_then(|p| serde_json::to_string(&p).map_err(|e| e.to_string()))
}

/// Build a fresh, empty custom `CremaProfile` (JSON) seeded from the user's
/// brew defaults (`{doseG, ratio, brewTempC, preinfusionS}` JSON) — replacing
/// the web's former TypeScript `blankProfile`. See
/// `de1_domain::blank_crema_profile_json`.
///
/// # Errors
///
/// Returns the JSON error string when `defaults_json` is malformed.
#[wasm_bindgen(js_name = blankCremaProfile)]
pub fn blank_crema_profile(defaults_json: &str) -> Result<String, String> {
    de1_domain::blank_crema_profile_json(defaults_json)
}

/// The out-of-box brew defaults (`{doseG, ratio, brewTempC, preinfusionS}` JSON)
/// the settings store seeds from — so the web shell no longer hardcodes
/// `18` / `2.0` / `93` / `8`. See `de1_domain::default_brew_defaults_json`.
#[wasm_bindgen(js_name = defaultBrewDefaults)]
pub fn default_brew_defaults() -> String {
    de1_domain::default_brew_defaults_json()
}

/// The default segment list for a brand-new profile, as a JSON array of
/// `ProfileSegment` — replacing the web's former TypeScript `defaultSegments`.
/// See `de1_domain::default_segments_json`.
#[wasm_bindgen(js_name = defaultProfileSegments)]
pub fn default_profile_segments() -> String {
    de1_domain::default_segments_json()
}

/// Every built-in profile adapted into the editable `CremaProfile` shape, as a
/// JSON array — the library store's single read at startup. See
/// `de1_domain::builtin_crema_profiles_json`.
#[wasm_bindgen(js_name = builtinCremaProfiles)]
pub fn builtin_crema_profiles() -> String {
    de1_domain::builtin_crema_profiles_json()
}

/// The DE1's fixed GATT layout (UUIDs) as JSON — the shell scans + subscribes
/// using these instead of hardcoding the map. The core stays sans-IO; it only
/// describes the layout. See `de1_app::de1_uuids`.
#[wasm_bindgen(js_name = de1Uuids)]
pub fn de1_uuids() -> String {
    de1_app::de1_uuids_json()
}

/// The connect-time notify subscriptions (`De1Subscription[]` JSON), in
/// subscribe order, each marked required or best-effort. See
/// `de1_app::de1_subscriptions`.
#[wasm_bindgen(js_name = de1Subscriptions)]
pub fn de1_subscriptions() -> String {
    de1_app::de1_subscriptions_json()
}

/// What to subscribe to besides `de1_subscriptions` once the DE1's model is
/// known (`De1Subscription[]` JSON): a Bengle's own sample, else nothing. See
/// `de1_app::de1_model_subscriptions`.
#[wasm_bindgen(js_name = de1ModelSubscriptions)]
pub fn de1_model_subscriptions(model: u32) -> String {
    de1_app::de1_model_subscriptions_json(model)
}

/// The connect-time seed reads (`De1SeedRead[]` JSON), in read order. See
/// `de1_app::de1_seed_reads`.
#[wasm_bindgen(js_name = de1SeedReads)]
pub fn de1_seed_reads() -> String {
    de1_app::de1_seed_reads_json()
}

/// The MMR registers read for the machine's identity after a connect
/// (`MmrRegister[]` JSON), in read order. See
/// `de1_app::connect_identity_registers`.
#[wasm_bindgen(js_name = connectIdentityRegisters)]
pub fn connect_identity_registers() -> String {
    de1_app::connect_identity_registers_json()
}

/// The notification source (`"De1State"`, …) a DE1 characteristic feeds, or
/// `None` for one the shell doesn't dispatch. See
/// `de1_app::de1_notification_source`.
#[wasm_bindgen(js_name = de1NotificationSource)]
pub fn de1_notification_source(characteristic: &str) -> Option<String> {
    de1_app::de1_notification_source_name(characteristic).map(str::to_owned)
}

/// The DE1 characteristic UUID a `WriteTarget` (by its serde name) is written
/// to, or `None` for an unknown target. The one `WriteTarget` → UUID map. See
/// `de1_app::de1_write_target_uuid`.
#[wasm_bindgen(js_name = de1WriteTargetUuid)]
pub fn de1_write_target_uuid(target: &str) -> Option<String> {
    de1_app::de1_write_target_uuid_by_name(target)
}

/// Reconcile a remote Visualizer pull against the local history.
/// `payload` is the JSON of `{"local": StoredShot[], "remote":
/// WireShot[]}`; the planner only reads the slim subset of
/// `StoredShot` (id, completedAt, duration, profileName, finalWeight,
/// visualizerId, deletedAt) so extra fields are ignored. The result
/// is a JSON array of `ReconcileAction` objects (`{"kind":"add"|
/// "update"|"bind", ...}`), preserving remote order. See
/// `de1_domain::reconcile_shots` for the algorithm.
///
/// # Errors
///
/// Returns the JSON parse error string when `payload` cannot be
/// deserialised into the expected shape.
#[wasm_bindgen(js_name = reconcileShots)]
pub fn reconcile_shots(payload: &str) -> Result<String, String> {
    de1_domain::reconcile_shots_json(payload)
}

/// Reconcile a remote roaster pull against the local directory (CORE4).
/// `payload` is `{"local": Roaster[], "remote": RoasterWire[]}`; the result
/// is a JSON array of `RoasterReconcileAction` (`{"kind":"update"|"bind"|
/// "add", ...}`). See `de1_domain::reconcile_roasters`.
///
/// # Errors
/// The JSON error string when `payload` can't be deserialised.
#[wasm_bindgen(js_name = reconcileRoasters)]
pub fn reconcile_roasters(payload: &str) -> Result<String, String> {
    de1_domain::reconcile_roasters_json(payload)
}

/// Reconcile a remote bean pull against the local library (CORE4). `payload`
/// is `{"local": Bean[], "remote": PulledBag[] ({wire, localRoasterId?,
/// fallbackId}), "roasterNames": {id: name}, "lastSyncAt"?, "nowMs"}`; the
/// result is a JSON array of `BeanReconcileAction`. See
/// `de1_domain::reconcile_pulled_bags`.
///
/// # Errors
/// The JSON error string when `payload` can't be deserialised.
#[wasm_bindgen(js_name = reconcileBeans)]
pub fn reconcile_beans(payload: &str) -> Result<String, String> {
    de1_domain::reconcile_beans_json(payload)
}

// ─── Visualizer wire converters (CORE1) ─────────────────────────────────
//
// The bean / roaster ⇄ Visualizer-wire converters + the `ShotDetail`
// parsers, ported from the web shell into `de1_domain::visualizer_wire` so
// every shell shares one byte-identical mapping. JSON-in / JSON-out at the
// boundary; the shell hands `Date.now()` (`now_ms`) + a freshly-minted
// fallback id + the resolved local roaster id in. Siblings of the
// `reconcile_shots` planner above — wasm-only today, like that planner,
// because Android has no bean library / Visualizer sync surface yet (AND6,
// deferred). The pure fns + JSON facades live in `de1_domain`, so a future
// UniFFI mirror is a one-liner when the Android surface grows.

/// Encode a Crema `Bean` JSON → the Visualizer coffee-bag wire body JSON.
/// `roaster_remote_id` is the bag's roaster's Visualizer id. See
/// `de1_domain::bean_to_wire`.
///
/// # Errors
/// The JSON error string when `bean_json` can't be deserialised.
#[wasm_bindgen(js_name = beanToWire)]
pub fn bean_to_wire(bean_json: &str, roaster_remote_id: Option<String>) -> Result<String, String> {
    de1_domain::bean_to_wire_json(bean_json, roaster_remote_id.as_deref())
}

/// Decode a Visualizer coffee-bag wire body JSON → a Crema `Bean` JSON.
/// `local_roaster_id` is the shell-resolved local roaster id; `fallback_id`
/// a freshly-minted `bean:<uuid>` used only when no `crema_id` rides in the
/// metadata; `now_ms` seeds `createdAt` + the `updatedAt` fallback. See
/// `de1_domain::bean_from_wire`.
///
/// # Errors
/// The JSON error string when `wire_json` can't be deserialised.
#[wasm_bindgen(js_name = beanFromWire)]
pub fn bean_from_wire(
    wire_json: &str,
    local_roaster_id: Option<String>,
    fallback_id: String,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::bean_from_wire_json(
        wire_json,
        local_roaster_id.as_deref(),
        &fallback_id,
        f64_to_ms(now_ms),
    )
}

/// Encode a Crema `Roaster` JSON → the Visualizer roaster wire body JSON.
/// See `de1_domain::roaster_to_wire`.
///
/// # Errors
/// The JSON error string when `roaster_json` can't be deserialised.
#[wasm_bindgen(js_name = roasterToWire)]
pub fn roaster_to_wire(roaster_json: &str) -> Result<String, String> {
    de1_domain::roaster_to_wire_json(roaster_json)
}

/// Decode a Visualizer roaster wire body JSON → a Crema `Roaster` JSON. See
/// `de1_domain::roaster_from_wire`.
///
/// # Errors
/// The JSON error string when `wire_json` can't be deserialised.
#[wasm_bindgen(js_name = roasterFromWire)]
pub fn roaster_from_wire(
    wire_json: &str,
    fallback_id: String,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::roaster_from_wire_json(wire_json, &fallback_id, f64_to_ms(now_ms))
}

/// Parse a Visualizer `GET /canonical_coffee_bags` response body → a
/// `CataloguePage` JSON (normalised rows + paging). See
/// `de1_domain::parse_catalogue_coffee_bags`.
///
/// # Errors
/// The JSON error string when `body_json` isn't JSON.
#[wasm_bindgen(js_name = parseCatalogueCoffeeBags)]
pub fn parse_catalogue_coffee_bags(body_json: &str) -> Result<String, String> {
    de1_domain::parse_catalogue_coffee_bags_json(body_json)
}

/// Apply a picked catalogue row (`CatalogueCoffeeBag` JSON) onto a `Bean`
/// JSON → a `CatalogueAutofill` JSON. Fills only empty fields unless
/// `replace_all`; `roaster_set` says whether the form's roaster input already
/// holds a value. See `de1_domain::catalogue_autofill`.
///
/// # Errors
/// The JSON error string on a malformed input.
#[wasm_bindgen(js_name = catalogueAutofill)]
pub fn catalogue_autofill(
    bean_json: &str,
    entry_json: &str,
    roaster_set: bool,
    replace_all: bool,
) -> Result<String, String> {
    de1_domain::catalogue_autofill_json(bean_json, entry_json, roaster_set, replace_all)
}

/// Every clash a catalogue bag pick would raise → a `CatalogueField[]` JSON
/// (bag fields, the roaster input, the matched roaster's fields; form order).
/// `roasters_json` is the local `Roaster[]`; `fetched_json` the catalogue
/// roaster record (`CatalogueRoaster`) or `"null"`. See
/// `de1_domain::catalogue_clashes`.
///
/// # Errors
/// The JSON error string on a malformed input.
#[wasm_bindgen(js_name = catalogueClashes)]
pub fn catalogue_clashes(
    bean_json: &str,
    entry_json: &str,
    roaster_input: &str,
    roasters_json: &str,
    fetched_json: &str,
) -> Result<String, String> {
    de1_domain::catalogue_clashes_json(
        bean_json,
        entry_json,
        roaster_input,
        roasters_json,
        fetched_json,
    )
}

/// Apply a catalogue bag pick (bag fields + the roaster to file it under) →
/// a `CataloguePick` JSON. Inputs as `catalogueClashes` plus `replace_all`
/// (the clash dialog's "Use catalogue"). See `de1_domain::catalogue_pick`.
///
/// # Errors
/// The JSON error string on a malformed input.
#[wasm_bindgen(js_name = cataloguePick)]
pub fn catalogue_pick(
    bean_json: &str,
    entry_json: &str,
    roaster_input: &str,
    roasters_json: &str,
    fetched_json: &str,
    replace_all: bool,
) -> Result<String, String> {
    de1_domain::catalogue_pick_json(
        bean_json,
        entry_json,
        roaster_input,
        roasters_json,
        fetched_json,
        replace_all,
    )
}

/// Parse a Visualizer `GET /canonical_roasters` response body → a
/// `CatalogueRoasterPage` JSON. See `de1_domain::parse_catalogue_roasters`.
///
/// # Errors
/// The JSON error string when `body_json` isn't JSON.
#[wasm_bindgen(js_name = parseCatalogueRoasters)]
pub fn parse_catalogue_roasters(body_json: &str) -> Result<String, String> {
    de1_domain::parse_catalogue_roasters_json(body_json)
}

/// The roaster-form clashes for a picked catalogue roaster → a
/// `CatalogueField[]` JSON. See `de1_domain::catalogue_roaster_clashes`.
///
/// # Errors
/// The JSON error string on a malformed input.
#[wasm_bindgen(js_name = catalogueRoasterClashes)]
pub fn catalogue_roaster_clashes(roaster_json: &str, entry_json: &str) -> Result<String, String> {
    de1_domain::catalogue_roaster_clashes_json(roaster_json, entry_json)
}

/// Apply a picked catalogue roaster onto a `Roaster` JSON → a
/// `CatalogueRoasterAutofill` JSON (empty fields only unless `replace_all`;
/// the catalogue link always set). See `de1_domain::catalogue_roaster_autofill`.
///
/// # Errors
/// The JSON error string on a malformed input.
#[wasm_bindgen(js_name = catalogueRoasterAutofill)]
pub fn catalogue_roaster_autofill(
    roaster_json: &str,
    entry_json: &str,
    replace_all: bool,
) -> Result<String, String> {
    de1_domain::catalogue_roaster_autofill_json(roaster_json, entry_json, replace_all)
}

/// The `{"coffee_bag": {...}}` write body for a `Bean` JSON (catalogue link
/// omitted when empty). See `de1_domain::coffee_bag_write_request`.
///
/// # Errors
/// The JSON error string when `bean_json` can't be deserialised.
#[wasm_bindgen(js_name = coffeeBagWriteRequest)]
pub fn coffee_bag_write_request(
    bean_json: &str,
    roaster_remote_id: Option<String>,
) -> Result<String, String> {
    de1_domain::coffee_bag_write_request_json(bean_json, roaster_remote_id.as_deref())
}

/// The `{"roaster": {...}}` write body for a `Roaster` JSON (catalogue link
/// omitted when empty; the local duplicate pointer never sent). See
/// `de1_domain::roaster_write_request`.
///
/// # Errors
/// The JSON error string when `roaster_json` can't be deserialised.
#[wasm_bindgen(js_name = roasterWriteRequest)]
pub fn roaster_write_request(roaster_json: &str) -> Result<String, String> {
    de1_domain::roaster_write_request_json(roaster_json)
}

/// The Visualizer id to push as a bag's `roaster_id`. `payload` is
/// `{"bean": Bean, "roasters": Roaster[]}`, every roaster, tombstones
/// included. See `de1_domain::bag_roaster_remote_id`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = bagRoasterRemoteId)]
pub fn bag_roaster_remote_id(payload: &str) -> Result<Option<String>, String> {
    de1_domain::bag_roaster_remote_id_json(payload)
}

/// A roaster's catalogue link for a write. `payload` is
/// `{"roaster": Roaster, "beans": Bean[]}`. See
/// `de1_domain::resolve_roaster_catalogue_link`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = resolveRoasterCatalogueLink)]
pub fn resolve_roaster_catalogue_link(payload: &str) -> Result<Option<String>, String> {
    de1_domain::resolve_roaster_catalogue_link_json(payload)
}

/// Fold a reconciled remote roaster into the local row. See
/// `de1_domain::merge_pulled_roaster`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = mergePulledRoaster)]
pub fn merge_pulled_roaster(
    local_json: &str,
    remote_json: &str,
    refresh: bool,
    last_sync_at: Option<f64>,
) -> Result<String, String> {
    de1_domain::merge_pulled_roaster_json(
        local_json,
        remote_json,
        refresh,
        last_sync_at.map(f64_to_ms),
    )
}

/// The bean push leg's work list (`BeanPushItem[]` JSON) from
/// `{"beans", "lastSyncAt"?, "skipIds"?}`. See `de1_domain::plan_bean_push`.
///
/// # Errors
/// The JSON error string when `beans_json` can't be deserialised.
#[wasm_bindgen(js_name = planBeanPush)]
pub fn plan_bean_push(payload: &str) -> Result<String, String> {
    de1_domain::plan_bean_push_json(payload)
}

/// The roaster push leg's work list (`RoasterPushItem[]` JSON) from
/// `{"roasters", "lastSyncAt"?, "skipIds"?}`. See `de1_domain::plan_roaster_push`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = planRoasterPush)]
pub fn plan_roaster_push(payload: &str) -> Result<String, String> {
    de1_domain::plan_roaster_push_json(payload)
}

/// The pulled remote ids with no locally-bound row — the ones whose full
/// detail the shell fetches (`{"local", "remote"}` JSON → `string[]`). See
/// `de1_domain::remote_ids_needing_detail`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = remoteIdsNeedingDetail)]
pub fn remote_ids_needing_detail(payload: &str) -> Result<String, String> {
    de1_domain::remote_ids_needing_detail_json(payload)
}

/// Whether a pulled roaster row is KNOWN to have no catalogue link. See
/// `de1_domain::remote_roaster_unlinked`.
///
/// # Errors
/// The JSON error string when `remote_json` isn't JSON.
#[wasm_bindgen(js_name = remoteRoasterUnlinked)]
pub fn remote_roaster_unlinked(remote_json: &str) -> Result<bool, String> {
    de1_domain::remote_roaster_unlinked_json(remote_json)
}

/// Which bean-sync legs run for the beans / roasters directions
/// (`BeanSyncScope` JSON). See `de1_domain::bean_sync_scope`.
///
/// # Errors
/// Only if serialisation fails.
#[wasm_bindgen(js_name = beanSyncScope)]
pub fn bean_sync_scope(beans_direction: &str, roasters_direction: &str) -> Result<String, String> {
    de1_domain::bean_sync_scope_json(beans_direction, roasters_direction)
}

/// The catalogue link-PATCH leg's work list. `payload` is
/// `{"roasters", "beans", "unlinkedRemoteIds"}`. See
/// `de1_domain::plan_roaster_link_patches`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = planRoasterLinkPatches)]
pub fn plan_roaster_link_patches(payload: &str) -> Result<String, String> {
    de1_domain::plan_roaster_link_patches_json(payload)
}

/// Roaster merge suggestions (`RoasterDuplicate[]` JSON). See
/// `de1_domain::detect_roaster_duplicates`.
///
/// # Errors
/// The JSON error string when `roasters_json` can't be deserialised.
#[wasm_bindgen(js_name = detectRoasterDuplicates)]
pub fn detect_roaster_duplicates(roasters_json: &str) -> Result<String, String> {
    de1_domain::detect_roaster_duplicates_json(roasters_json)
}

/// Plan a roaster delete (`RoasterDeletePlan` JSON, or `null`). `payload` is
/// `{"roasters", "beans", "roasterId", "cascade", "activeBeanId"?}`; the plan
/// says what the active-bag pointer becomes. See
/// `de1_domain::plan_roaster_delete`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = planRoasterDelete)]
pub fn plan_roaster_delete(payload: &str) -> Result<String, String> {
    de1_domain::plan_roaster_delete_json(payload)
}

/// Plan a roaster merge (`RoasterMergePlan` JSON, or `null`). `payload` is
/// `{"roasters", "beans", "canonicalId", "dupeId"}`. See
/// `de1_domain::plan_roaster_merge`.
///
/// # Errors
/// The JSON error string on malformed input.
#[wasm_bindgen(js_name = planRoasterMerge)]
pub fn plan_roaster_merge(payload: &str) -> Result<String, String> {
    de1_domain::plan_roaster_merge_json(payload)
}

/// Crema's 1..10 roast level → Visualizer's free-text band, or `None`. See
/// `de1_domain::roast_level_to_wire`.
#[wasm_bindgen(js_name = roastLevelToWire)]
#[must_use]
pub fn roast_level_to_wire(level: Option<f64>) -> Option<String> {
    de1_domain::roast_level_to_wire(level)
}

/// Visualizer's free-text band → Crema's 1..10 level (in-band rep), or
/// `None`. See `de1_domain::roast_level_from_wire`.
#[wasm_bindgen(js_name = roastLevelFromWire)]
#[must_use]
pub fn roast_level_from_wire(label: Option<String>) -> Option<i32> {
    de1_domain::roast_level_from_wire(label.as_deref()).map(i32::from)
}

/// Convert a Visualizer `ShotSummary` + `ShotDetail` into Crema's `WireShot`
/// JSON. `payload` is `{"summary": {"id", "clock", "updated_at"}, "detail":
/// <ShotDetail>}` (`clock` / `updated_at` unix sec). See
/// `de1_domain::wire_shot_from_detail`.
///
/// # Errors
/// The JSON error string when `payload` can't be deserialised.
#[wasm_bindgen(js_name = wireShotFromDetail)]
pub fn wire_shot_from_detail(payload: &str) -> Result<String, String> {
    de1_domain::wire_shot_from_detail_json(payload)
}

/// Reconstruct Crema's per-sample telemetry (`TimedSample[]` JSON) from a
/// Visualizer `ShotDetail` JSON. See
/// `de1_domain::samples_from_visualizer_detail`.
///
/// # Errors
/// The JSON error string when `detail_json` can't be deserialised.
#[wasm_bindgen(js_name = samplesFromVisualizerDetail)]
pub fn samples_from_visualizer_detail(detail_json: &str) -> Result<String, String> {
    de1_domain::samples_from_visualizer_detail_json(detail_json)
}

/// The core crate version as a borrowed static; [`core_version`] owns a copy
/// only at the binding boundary (wasm-bindgen can't return a borrowed `&str`).
const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The Rust core's crate version (workspace-versioned) — the Settings →
/// About "Core" identity row. Mirrors the FFI `core_version`.
#[wasm_bindgen(js_name = coreVersion)]
#[must_use]
pub fn core_version() -> String {
    CORE_VERSION.to_owned()
}

/// JS hands integer-valued `f64`s for unix-ms timestamps (a plain `i64`
/// doesn't cross the wasm-bindgen ABI cleanly); truncate defensively,
/// non-finite → 0 rather than a panic. Mirrors the `signatureForShot` guard.
#[allow(clippy::cast_possible_truncation)]
fn f64_to_ms(now_ms: f64) -> i64 {
    if now_ms.is_finite() { now_ms as i64 } else { 0 }
}

/// A JS session-elapsed number → `u64` ms: non-finite or negative → 0.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn f64_to_elapsed(ms: f64) -> u64 {
    if ms.is_finite() && ms > 0.0 {
        ms as u64
    } else {
        0
    }
}

/// Coerce a stored bean row JSON → a normalised `Bean` JSON (CORE2), or
/// `null` when the row isn't an object or lacks a string `id` / `name`.
/// `now_ms` seeds the timestamp defaults. Tolerant: wrong-typed fields are
/// skipped, not rejected. See `de1_domain::coerce_bean`.
#[wasm_bindgen(js_name = coerceBean)]
#[must_use]
pub fn coerce_bean(raw_json: &str, now_ms: f64) -> Option<String> {
    de1_domain::coerce_bean_json(raw_json, f64_to_ms(now_ms))
}

/// Coerce a stored grinder row JSON (#488) → a normalised `Grinder` JSON, or
/// `null` without a string id. See `de1_domain::coerce_grinder`.
#[wasm_bindgen(js_name = coerceGrinder)]
#[must_use]
pub fn coerce_grinder(raw_json: &str) -> Option<String> {
    de1_domain::coerce_grinder_json(raw_json)
}

/// Coerce a stored container row JSON (#670) → a normalised `Container` JSON,
/// or `null` when it can't be one. See `de1_domain::coerce_container`.
#[wasm_bindgen(js_name = coerceContainer)]
#[must_use]
pub fn coerce_container(raw_json: &str) -> Option<String> {
    de1_domain::coerce_container_json(raw_json)
}

/// Coerce a stored roaster row JSON → a normalised `Roaster` JSON (CORE2), or
/// `null`. See `de1_domain::coerce_roaster`.
#[wasm_bindgen(js_name = coerceRoaster)]
#[must_use]
pub fn coerce_roaster(raw_json: &str, now_ms: f64) -> Option<String> {
    de1_domain::coerce_roaster_json(raw_json, f64_to_ms(now_ms))
}

/// Rank the bean library against a free-text query (issue 62) — typo-tolerant,
/// weighted across every recorded field, best match first.
///
/// `beans_json` / `roasters_json` are arrays of `Bean` / `Roaster`; the result
/// is a `SearchHit[]` carrying the score and the matched fields with their
/// snippets already split into highlight runs. A blank query yields `[]` —
/// "no query" is not "no results", and the caller keeps its own ordering.
/// See `de1_domain::search_beans`.
#[wasm_bindgen(js_name = searchBeans)]
pub fn search_beans(beans_json: &str, roasters_json: &str, query: &str) -> Result<String, String> {
    de1_domain::search_beans_json(beans_json, roasters_json, query)
}

/// The bag list (#622): `{ beans: Bean[], query: BeanListQuery }` in, a
/// `BeanFilterResult` out with `ids` in display order. See
/// `de1_domain::bean_list_view`.
///
/// # Errors
/// Throws on malformed input, or a query without `filter`, `sort`,
/// `descending` or `nowMs`.
#[wasm_bindgen(js_name = beanListViewJson)]
pub fn bean_list_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::bean_list_view_json(input_json)
}

/// The roaster directory (#633): `{ roasters, beans, query: RoasterListQuery }`
/// in, a `RoasterListView` out. See `de1_domain::roaster_list_view`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = roasterListViewJson)]
pub fn roaster_list_view_json(input_json: &str) -> Result<String, String> {
    de1_domain::roaster_list_view_json(input_json)
}

/// A list's sort keys, labels, icons and default: a `SortKeysInput` in, a
/// `SortKeyList` out. See `de1_domain::list_sort_keys`.
///
/// # Errors
/// Throws on an unknown list.
#[wasm_bindgen(js_name = listSortKeysJson)]
pub fn list_sort_keys_json(input_json: &str) -> Result<String, String> {
    de1_domain::list_sort_keys_json(input_json)
}

/// "Smooth pressure curve" (X8, #630): the core's trailing mean over the
/// live chart's pressure series. `NaN` marks a missing sample, in and out.
/// See `de1_domain::smooth_pressure`.
#[wasm_bindgen(js_name = smoothPressure)]
#[must_use]
pub fn smooth_pressure(values: &[f64]) -> Vec<f64> {
    let input: Vec<Option<f64>> = values.iter().map(|v| v.is_finite().then_some(*v)).collect();
    de1_domain::smooth_pressure(&input)
        .into_iter()
        .map(|v| v.unwrap_or(f64::NAN))
        .collect()
}

/// [`smooth_pressure`] over JSON, for the conformance runner.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = smoothPressureJson)]
pub fn smooth_pressure_json(input_json: &str) -> Result<String, String> {
    de1_domain::smooth_pressure_json(input_json)
}

/// About how long a profile's shot takes (#1132): the profile's JSON in, whole
/// seconds or `null` out. See `de1_domain::estimated_shot_seconds`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = estimatedShotSecondsJson)]
pub fn estimated_shot_seconds_json(profile_json: &str) -> Result<String, String> {
    de1_domain::estimated_shot_seconds_json(profile_json)
}

/// Which profiles "Export all profiles" writes, in order (#634): a
/// `ProfilesToExportInput` in, the ids out. See `de1_domain::profiles_to_export`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = profilesToExportJson)]
pub fn profiles_to_export_json(input_json: &str) -> Result<String, String> {
    de1_domain::profiles_to_export_json(input_json)
}

/// "Duplicate roaster" (#635): a `DuplicateRoasterInput` in, the copy's
/// `Roaster` out. See `de1_domain::duplicate_roaster`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = duplicateRoasterJson)]
pub fn duplicate_roaster_json(input_json: &str) -> Result<String, String> {
    de1_domain::duplicate_roaster_json(input_json)
}

/// A filter row's pills and its "More…" menu (X10, #643): a
/// `FilterPillsInput` in, a `FilterPills` out. See `de1_domain::filter_pills`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = filterPillsJson)]
pub fn filter_pills_json(input_json: &str) -> Result<String, String> {
    de1_domain::filter_pills_json(input_json)
}

/// A Replace restore's "Back up first" label (#680). See `de1_domain::back_up_first_label`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = backUpFirstLabelJson)]
pub fn back_up_first_label_json(input_json: &str) -> Result<String, String> {
    de1_domain::back_up_first_label_json(input_json)
}

/// The dirty-editor discard dialog's shared words (#602): null JSON in, copy out.
///
/// # Errors
/// On malformed input.
#[wasm_bindgen(js_name = discardChangesTextJson)]
pub fn discard_changes_text_json(input_json: &str) -> Result<String, String> {
    de1_domain::discard_changes_text_json(input_json)
}

/// The Forget dialog's words (#618). See `de1_domain::forget_device_text`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = forgetDeviceTextJson)]
pub fn forget_device_text_json(input_json: &str) -> Result<String, String> {
    de1_domain::forget_device_text_json(input_json)
}

/// The recovery and sentence for a "Require scale to start" refusal
/// (#637). See `de1_domain::scale_required_notice`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = scaleRequiredNoticeJson)]
pub fn scale_required_notice_json(input_json: &str) -> Result<String, String> {
    de1_domain::scale_required_notice_json(input_json)
}

/// A Bengle's wake windows and how many it can't hold (#678). See
/// `de1_domain::firmware_wake_window_plan`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = firmwareWakeWindowPlanJson)]
pub fn firmware_wake_window_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::firmware_wake_window_plan_json(input_json)
}

/// Next local wake occurrence, strictly after the query time.
///
/// # Errors
/// Throws on malformed query JSON.
#[wasm_bindgen(js_name = scheduleNextDueJson)]
pub fn schedule_next_due_json(input_json: &str) -> Result<String, String> {
    de1_domain::schedule_next_due_json(input_json)
}

/// A calibration refusal's sentence (#631). See `de1_domain::calibration_refusal_message`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = calibrationRefusalMessageJson)]
pub fn calibration_refusal_message_json(input_json: &str) -> Result<String, String> {
    de1_domain::calibration_refusal_message_json(input_json)
}

/// A calibration row's confirm word and reset flag (#631). See `de1_domain::calibration_confirm_word`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = calibrationRowTextJson)]
pub fn calibration_row_text_json(input_json: &str) -> Result<String, String> {
    de1_domain::calibration_row_text_json(input_json)
}

/// The webhook URL rule (#661). See `de1_domain::webhook_url_verdict`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = webhookUrlVerdictJson)]
pub fn webhook_url_verdict_json(input_json: &str) -> Result<String, String> {
    de1_domain::webhook_url_verdict_json(input_json)
}

/// Which containers a reading matches (#668). See `de1_domain::match_container`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = matchContainerJson)]
pub fn match_container_json(input_json: &str) -> Result<String, String> {
    de1_domain::match_container_json(input_json)
}

/// The live containers too close to tell apart from one (#668). See
/// `de1_domain::close_containers`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = closeContainersJson)]
pub fn close_containers_json(input_json: &str) -> Result<String, String> {
    de1_domain::close_containers_json(input_json)
}

/// The vessel on a scale as a readout draws it, or `null` (#670). See
/// `de1_app::vessel_readout`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = vesselReadoutJson)]
pub fn vessel_readout_json(input_json: &str) -> Result<String, String> {
    de1_app::vessel_readout::vessel_readout_json(input_json)
}

/// The picker's or the Containers list's rows (#670). See
/// `de1_app::vessel_readout::container_rows`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = containerRowsJson)]
pub fn container_rows_json(input_json: &str) -> Result<String, String> {
    de1_app::vessel_readout::container_rows_json(input_json)
}

/// The sheet's "Close to …" warning, or `undefined` (#670). See
/// `de1_app::vessel_readout::close_warning`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = closeWarningJson)]
pub fn close_warning_json(input_json: &str) -> Result<Option<String>, String> {
    de1_app::vessel_readout::close_warning_json(input_json)
}

/// A new container from the sheet, or why not (#668). See `de1_domain::add_container`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = addContainerJson)]
pub fn add_container_json(draft_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::add_container_json(draft_json, f64_to_ms(now_ms))
}

/// A container edited from the sheet, or why not (#668). See `de1_domain::edit_container`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = editContainerJson)]
pub fn edit_container_json(
    container_json: &str,
    draft_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::edit_container_json(container_json, draft_json, f64_to_ms(now_ms))
}

/// A container's tombstone (#668). See `de1_domain::delete_container`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = deleteContainerJson)]
pub fn delete_container_json(container_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::delete_container_json(container_json, f64_to_ms(now_ms))
}

/// Where an event's webhook goes, or null (#661). See `de1_domain::webhook_target`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = webhookTargetJson)]
pub fn webhook_target_json(input_json: &str) -> Result<String, String> {
    de1_domain::webhook_target_json(input_json)
}

/// A backup's shared settings with its webhook values held for the user's OK
/// (#661). See `de1_domain::webhook_restore_hold`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = webhookRestoreHoldJson)]
pub fn webhook_restore_hold_json(input_json: &str) -> Result<String, String> {
    de1_domain::webhook_restore_hold_json(input_json)
}

/// The rows of a bean picker (geota/crema#301): which bags it lists and in
/// what order. `beans_json` is a `Bean[]`, `roasters_json` a `Roaster[]`,
/// `query_json` a `BeanPickerQuery`; returns a `BeanPickerResult`. See
/// `de1_domain::bean_picker`.
#[wasm_bindgen(js_name = beanPicker)]
pub fn bean_picker(
    beans_json: &str,
    roasters_json: &str,
    query_json: &str,
) -> Result<String, String> {
    de1_domain::bean_picker_json(beans_json, roasters_json, query_json)
}

/// The roaster-directory half of [`search_beans`] — same contract, over
/// name / city / country / notes / website. See `de1_domain::search_roasters`.
#[wasm_bindgen(js_name = searchRoasters)]
pub fn search_roasters(roasters_json: &str, query: &str) -> Result<String, String> {
    de1_domain::search_roasters_json(roasters_json, query)
}

/// The Visualizer-call retry policy (CORE5): whether an error tagged `tag`
/// (with `status` for the HTTP case) is worth a time-based retry. The shell
/// marshals its tagged error into `(tag, status)`. See
/// `de1_domain::VisualizerCallError::is_recoverable`.
#[wasm_bindgen(js_name = isRecoverable)]
#[must_use]
pub fn is_recoverable(tag: &str, status: Option<u32>) -> bool {
    de1_domain::is_recoverable(tag, status.and_then(|s| u16::try_from(s).ok()))
}

/// Whether an upload must refuse a stored row for having no telemetry. See
/// `de1_domain::upload_refused_no_samples`.
#[wasm_bindgen(js_name = uploadRefusedNoSamples)]
#[must_use]
pub fn upload_refused_no_samples(is_brew_log: bool, sample_count: Option<u32>) -> bool {
    de1_domain::upload_refused_no_samples(is_brew_log, sample_count)
}

/// Whether an upload must refuse a stored row: no telemetry, or a replay
/// (#488 batch 6: a replay is never uploaded). See
/// `de1_domain::upload_refused_shot`.
#[wasm_bindgen(js_name = uploadRefusedShot)]
#[must_use]
pub fn upload_refused_shot(is_brew_log: bool, sample_count: Option<u32>, replay: bool) -> bool {
    de1_domain::upload_refused_shot(is_brew_log, sample_count, replay)
}

/// Visualizer's free-plan daily upload cap: the cap (e.g. `30`) when a reply
/// with HTTP `status` and `body` is the quota 422, else `undefined`. See
/// `de1_domain::visualizer_quota_limit`.
#[wasm_bindgen(js_name = visualizerQuotaLimit)]
#[must_use]
pub fn visualizer_quota_limit(status: u32, body: &str) -> Option<u32> {
    de1_domain::visualizer_quota_limit(u16::try_from(status).ok()?, body)
}

/// Delay (ms) before retry number `attempt` of a recoverable Visualizer
/// failure with HTTP `status` (`undefined` for a transport failure) — longer
/// for a 429. `jitterUnit` is a random number in `0..1`. See
/// `de1_domain::retry_backoff_ms`.
#[wasm_bindgen(js_name = retryBackoffMs)]
#[must_use]
pub fn retry_backoff_ms(status: Option<u32>, attempt: u32, jitter_unit: f64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let ms = de1_domain::retry_backoff_ms(
        status.and_then(|s| u16::try_from(s).ok()),
        attempt,
        jitter_unit,
    ) as f64;
    ms
}

/// What a failed cloud call means: a JSON `SyncFailure`. `service` is
/// `"visualizer"`, `"decent"` or `"drive"`, `operation` `"call"` or `"refresh"`,
/// `status` `undefined` when the request got no answer, `retryAfter` the raw
/// header. See `de1_domain::classify_sync_failure`.
#[wasm_bindgen(js_name = classifySyncFailure)]
#[must_use]
pub fn classify_sync_failure(
    service: &str,
    operation: &str,
    status: Option<u32>,
    body: &str,
    retry_after: Option<String>,
    now_ms: f64,
) -> String {
    de1_domain::classify_sync_failure_json(
        service,
        operation,
        status.and_then(|s| u16::try_from(s).ok()),
        body,
        retry_after.as_deref(),
        f64_to_ms(now_ms),
    )
}

/// What a failed Visualizer refresh-token grant means: `"Definitive"` (sign
/// out), `"Retryable"` or `"Transient"` (keep the session). `status` is
/// `undefined` when the request got no answer. See
/// `de1_domain::classify_token_refresh_failure`.
#[wasm_bindgen(js_name = classifyTokenRefreshFailure)]
#[must_use]
pub fn classify_token_refresh_failure(status: Option<u32>, body: Option<String>) -> String {
    format!(
        "{:?}",
        de1_domain::classify_token_refresh_failure(
            status.and_then(|s| u16::try_from(s).ok()),
            body.as_deref()
        )
    )
}

/// Whether a pull from `sinceMs` covered the window an upload attempted at
/// `attemptedAtMs` would have landed in. See `de1_domain::pull_covers_attempt`.
#[wasm_bindgen(js_name = pullCoversAttempt)]
#[must_use]
pub fn pull_covers_attempt(since_ms: f64, attempted_at_ms: Option<f64>) -> bool {
    de1_domain::pull_covers_attempt(f64_to_ms(since_ms), attempted_at_ms.map(f64_to_ms))
}

/// The captured shots whose raw captures go under a limit: JSON
/// `{shots, keep}` in, ids out. See `de1_domain::captures_to_drop`.
///
/// # Errors
/// When the input doesn't parse.
#[wasm_bindgen(js_name = capturesToDrop)]
pub fn captures_to_drop(payload: &str) -> Result<String, String> {
    de1_domain::captures_to_drop_json(payload)
}

/// The pull run's rules by name (`planPage`, `recordRow`, `finishRun`,
/// `pace`, …): JSON arguments in, JSON answer out. See
/// `de1_domain::pull_run_call`.
///
/// # Errors
/// An unknown op, or arguments that don't parse.
#[wasm_bindgen(js_name = pullRunCall)]
pub fn pull_run_call(op: &str, payload: &str) -> Result<String, String> {
    de1_domain::pull_run_call(op, payload)
}

/// What a pulled shot may change on its row: a JSON `ShotPatch`. See
/// `de1_domain::merge_remote_shot`.
///
/// # Errors
/// When the input doesn't parse.
#[wasm_bindgen(js_name = mergeRemoteShot)]
pub fn merge_remote_shot(payload: &str) -> Result<String, String> {
    de1_domain::merge_remote_shot_json(payload)
}

/// A JSON tag list as Visualizer stores it. See `de1_domain::normalize_tags`.
///
/// # Errors
/// When the input isn't a string array.
#[wasm_bindgen(js_name = normalizeTags)]
pub fn normalize_tags(list: &str) -> Result<String, String> {
    de1_domain::normalize_tags_json(list)
}

/// Record a tag edit onto JSON `TagMarks`. See `de1_domain::mark_tag_edit`.
///
/// # Errors
/// When an input doesn't parse.
#[wasm_bindgen(js_name = markTagEdit)]
pub fn mark_tag_edit(marks: &str, before: &str, after: &str) -> Result<String, String> {
    de1_domain::mark_tag_edit_json(marks, before, after)
}

/// The JSON `tag_list` a tag push sends. See `de1_domain::tag_push_list`.
///
/// # Errors
/// When an input doesn't parse.
#[wasm_bindgen(js_name = tagPushList)]
pub fn tag_push_list(remote: &str, marks: &str) -> Result<String, String> {
    de1_domain::tag_push_list_json(remote, marks)
}

/// JSON `TagMarks` after a tag push, or `null` on a tier signal. See
/// `de1_domain::settle_tag_push`.
///
/// # Errors
/// When an input doesn't parse.
#[wasm_bindgen(js_name = settleTagPush)]
pub fn settle_tag_push(
    current: &str,
    sent: &str,
    pushed: &str,
    reply: &str,
) -> Result<String, String> {
    de1_domain::settle_tag_push_json(current, sent, pushed, reply)
}

/// What a confirmed `/me` means: `"First"`, `"Same"` or `"Changed"`. See
/// `de1_domain::account_change_action`.
#[wasm_bindgen(js_name = accountChangeAction)]
#[must_use]
pub fn account_change_action(stored: Option<String>, me: &str) -> String {
    format!(
        "{:?}",
        de1_domain::account_change_action(stored.as_deref(), me)
    )
}

/// The Visualizer retry queue's rule for a failed operation: a JSON
/// `QueueDecision`. `op` is `"create"`, `"update"` or `"delete"`;
/// `attemptsMade` counts this attempt; `jitterUnit` is a random number in
/// `0..1`. See `de1_domain::visualizer_queue_decision`.
#[wasm_bindgen(js_name = visualizerQueueDecision)]
#[must_use]
pub fn visualizer_queue_decision(
    op: &str,
    tag: &str,
    status: Option<u32>,
    body: &str,
    attempts_made: u32,
    jitter_unit: f64,
) -> String {
    de1_domain::visualizer_queue_decision_json(
        op,
        tag,
        status.and_then(|s| u16::try_from(s).ok()),
        body,
        attempts_made,
        jitter_unit,
    )
}

/// Whether the DE1 with serial `serial` (MMR `SerialNumber`) is on Decent's
/// stolen-machine list `list_json` (the published `stolen_serials.json`).
/// `0` and a malformed list never match. See
/// [`de1_domain::serial_on_stolen_list`].
#[wasm_bindgen(js_name = serialOnStolenList)]
#[must_use]
pub fn serial_on_stolen_list(serial: u32, list_json: &str) -> bool {
    de1_domain::serial_on_stolen_list(serial, list_json)
}

/// Whether a fetched body is a usable stolen-serial list (worth caching).
#[wasm_bindgen(js_name = stolenSerialsListIsValid)]
#[must_use]
pub fn stolen_serials_list_is_valid(list_json: &str) -> bool {
    de1_domain::stolen_serials_list_is_valid(list_json)
}

/// Whether the cached stolen-serial list is due a refetch (at most daily).
/// `last_fetch_ms` is `undefined` when never fetched.
#[wasm_bindgen(js_name = stolenSerialsRefreshDue)]
#[must_use]
pub fn stolen_serials_refresh_due(last_fetch_ms: Option<f64>, now_ms: f64) -> bool {
    de1_domain::stolen_serials_refresh_due(
        last_fetch_ms.map(f64_to_elapsed),
        f64_to_elapsed(now_ms),
    )
}

/// Where Decent publishes the stolen-serial list.
#[wasm_bindgen(js_name = stolenSerialsUrl)]
#[must_use]
pub fn stolen_serials_url() -> String {
    de1_domain::STOLEN_SERIALS_URL.to_owned()
}

/// Human-readable name for a raw `MachineModel` MMR value (e.g. `1` →
/// `"DE1"`, `4` → `"DE1XL"`, `128+` → `"Bengle"`). Other values are
/// reported as `"model N"`. Mirrors [`de1_protocol::machine_model_name`].
#[wasm_bindgen(js_name = machineModelName)]
#[must_use]
pub fn machine_model_name(raw: u32) -> String {
    de1_protocol::machine_model_name(raw)
}

/// Whether the DE1 with raw `MachineModel` value `raw` has the Bengle
/// cup-warmer plate hardware. Mirrors [`de1_protocol::has_cup_warmer`].
#[wasm_bindgen(js_name = hasCupWarmer)]
#[must_use]
pub fn has_cup_warmer(raw: u32) -> bool {
    de1_protocol::has_cup_warmer(raw)
}

/// Decode a raw `HeaterVoltage` MMR word to 120 / 230 V, or `undefined` for 0
/// (not set) and any word outside both bands (e.g. a doubled +1000 marker).
/// Mirrors [`de1_protocol::heater_voltage_from_raw`].
#[wasm_bindgen(js_name = heaterVoltageFromRaw)]
#[must_use]
pub fn heater_voltage_from_raw(raw: u32) -> Option<u16> {
    de1_protocol::heater_voltage_from_raw(raw)
}

/// Human-readable English message for an error substate name (the
/// wire-side variant the FFI emits, e.g. `"ErrorTSensor"`). Returns
/// `null` for non-error substates and unknown names. Mirrors
/// [`de1_protocol::SubState::error_message_for_name`].
#[wasm_bindgen(js_name = subStateErrorMessage)]
#[must_use]
pub fn sub_state_error_message(name: &str) -> Option<String> {
    de1_protocol::SubState::error_message_for_name(name).map(str::to_owned)
}

/// The **generic** pre-connect BLE scan filter set across ALL supported scales
/// — the service-UUID union + the advertised-name-prefix union — as JSON
/// `{"service_uuids":[…],"name_prefixes":[…]}`. The core owns
/// `Scale::identify`, so it owns the scan filters; a shell lists
/// `name_prefixes` in its scan filter + `service_uuids` in a Web Bluetooth
/// `optionalServices`, then learns the connected scale's per-model
/// characteristics from `CremaBridge::scale_uuids()` post-connect. This keeps
/// the scan generic instead of each shell hardcoding one scale. A free fn (no
/// bridge instance) so the gesture-bound BLE-scan path reads it synchronously.
/// See `de1_scale::Scale::scan_uuids`.
#[wasm_bindgen(js_name = scaleScanUuids)]
#[must_use]
pub fn scale_scan_uuids() -> String {
    // `to_string` of two `Vec<&str>` is infallible; fall back rather than
    // panic at the boundary (RS1).
    serde_json::to_string(&de1_app::ScaleId::scan_uuids())
        .unwrap_or_else(|_| r#"{"service_uuids":[],"name_prefixes":[]}"#.to_owned())
}

/// How a stored shot's grind reads beside its grinder observation: a
/// `GrindProvenance` JSON for a `StoredShot` JSON. Throws on a malformed
/// shot. See `de1_domain::shot_grinder::grind_provenance`.
#[wasm_bindgen(js_name = grindProvenanceJson)]
pub fn grind_provenance_json(shot_json: &str) -> Result<String, String> {
    de1_domain::shot_grinder::grind_provenance_json(shot_json)
}

/// The grind text Visualizer gets: "480 700rpm" (owner decision 6). See
/// `de1_domain::shot_grinder::visualizer_grind_text`.
#[wasm_bindgen(js_name = visualizerGrindText)]
#[must_use]
pub fn visualizer_grind_text(setting: Option<String>, grind_rpm: Option<u32>) -> Option<String> {
    de1_domain::shot_grinder::visualizer_grind_text(setting.as_deref(), grind_rpm)
}

/// Split "480 700rpm" back into `{"setting":"480","grindRpm":700}`. See
/// `de1_domain::shot_grinder::split_visualizer_grind`.
#[wasm_bindgen(js_name = splitVisualizerGrindJson)]
#[must_use]
pub fn split_visualizer_grind_json(text: &str) -> String {
    de1_domain::shot_grinder::split_visualizer_grind_json(text)
}

/// A grind text with its trailing speed set to `rpm` ("15 1200rpm" with 1100
/// is "15 1100rpm"). See `de1_domain::shot_grinder::grind_with_rpm`.
#[wasm_bindgen(js_name = grindWithRpm)]
#[must_use]
pub fn grind_with_rpm(text: Option<String>, rpm: Option<u32>) -> Option<String> {
    de1_domain::shot_grinder::grind_with_rpm(text.as_deref(), rpm)
}

/// The grind a shot keeps when its speed is edited: an `RpmEditGrind` JSON.
/// See `de1_domain::shot_grinder::rpm_edit_grind`.
#[wasm_bindgen(js_name = rpmEditGrindJson)]
#[must_use]
pub fn rpm_edit_grind_json(
    own: Option<String>,
    bean_grind: Option<String>,
    rpm: Option<u32>,
) -> String {
    de1_domain::shot_grinder::rpm_edit_grind_json(own.as_deref(), bean_grind.as_deref(), rpm)
}

/// The speed a shot keeps when its grind is edited. See
/// `de1_domain::shot_grinder::grind_edit_rpm`.
#[wasm_bindgen(js_name = grindEditRpm)]
#[must_use]
pub fn grind_edit_rpm(grind: Option<String>, had: Option<u32>) -> Option<u32> {
    de1_domain::shot_grinder::grind_edit_rpm(grind.as_deref(), had)
}

/// Whether a grinder's catalogue entry has a variable speed (the shot
/// editor's RPM field). See `de1_domain::grinder_catalogue::has_variable_speed`.
#[wasm_bindgen(js_name = grinderHasVariableSpeed)]
#[must_use]
pub fn grinder_has_variable_speed(preset_id: Option<String>) -> bool {
    de1_domain::grinder_catalogue::has_variable_speed(preset_id.as_deref())
}

/// What a grinder record's model can be set to (the bag editor's grinder
/// settings fields): a `GrinderSettable` JSON, or `undefined` for a grinder
/// Crema can't set. See `de1_domain::grinder_settable_for`.
#[wasm_bindgen(js_name = grinderSettableJson)]
#[must_use]
pub fn grinder_settable_json(preset_id: Option<String>) -> Option<String> {
    de1_domain::grinder_settable_for(preset_id.as_deref())
        .and_then(|s| serde_json::to_string(&s).ok())
}

/// The bag editor's grinder settings fields for a row (grind-by-weight
/// GW3): a `BagGrindSettingsView` JSON. See
/// `de1_domain::bag_grind_settings_view`.
///
/// # Errors
/// The error string on malformed input.
#[wasm_bindgen(js_name = bagGrindSettingsViewJson)]
pub fn bag_grind_settings_view_json(
    settings_json: &str,
    presets_json: &str,
) -> Result<String, String> {
    de1_domain::bag_grind_settings_view_json(settings_json, presets_json)
}

/// An edit in the bag editor's grinder settings: a
/// `BagGrindSettingsEdited` JSON. See `de1_domain::edit_bag_grind_settings`.
///
/// # Errors
/// The error string on malformed input.
#[wasm_bindgen(js_name = editBagGrindSettingsJson)]
pub fn edit_bag_grind_settings_json(
    settings_json: &str,
    edit_json: &str,
    preset_id: Option<String>,
    presets_json: &str,
) -> Result<String, String> {
    de1_domain::edit_bag_grind_settings_json(
        settings_json,
        edit_json,
        preset_id.as_deref(),
        presets_json,
    )
}

/// What the person is told of a lost command, or `undefined` for nothing. See
/// `de1_app::lost_command_text`.
#[wasm_bindgen(js_name = lostCommandText)]
#[must_use]
pub fn lost_command_text(
    device: &str,
    what: &str,
    sent: u32,
    unsent: u32,
    unsure: u32,
    link_lost: bool,
    stop: bool,
) -> Option<String> {
    let writes = de1_app::LostWrites {
        sent,
        unsent,
        unsure,
        link_lost,
    };
    de1_app::lost_command_text(device, what, writes, stop)
}

/// What a lost machine-state request is called there, by its state byte, or
/// `undefined` if it isn't told of. See `de1_app::lost_request_name`.
#[wasm_bindgen(js_name = lostRequestName)]
#[must_use]
pub fn lost_request_name(state: u8, asked: bool) -> Option<String> {
    de1_app::lost_request_name(state, asked).map(str::to_owned)
}

/// A grinder's advertised name as a log or the screen may show it: the
/// model prefix only. See `de1_app::grinder_shown_name`.
#[wasm_bindgen(js_name = grinderShownName)]
#[must_use]
pub fn grinder_shown_name(advertised_name: &str) -> String {
    de1_app::grinder_shown_name(advertised_name)
}

/// The pre-connect scan filters for one device kind (`"Scale"`,
/// `"Grinder"`, `"Thermometer"`) or, for `undefined`, every kind — as JSON
/// `{"name_prefixes":[…],"service_uuids":[…]}`. Each Connect asks for its
/// own kind, so the Grinder chooser lists no scales. An unknown kind gets
/// empty filters. See `de1_app::device_scan_filters`.
#[wasm_bindgen(js_name = deviceScanFilters)]
#[must_use]
pub fn device_scan_filters(kind: Option<String>) -> String {
    let kind = match kind.as_deref() {
        None => None,
        Some("Scale") => Some(DeviceKind::Scale),
        Some("Grinder") => Some(DeviceKind::Grinder),
        Some("Thermometer") => Some(DeviceKind::Thermometer),
        Some(_) => return r#"{"name_prefixes":[],"service_uuids":[]}"#.to_owned(),
    };
    serde_json::to_string(&de1_app::device_scan_filters(kind))
        .unwrap_or_else(|_| r#"{"name_prefixes":[],"service_uuids":[]}"#.to_owned())
}

/// What a scanned device is: a `DeviceMatch` JSON (`{"kind":"Grinder",
/// "model":"bookoo-motto-80"}`), or `undefined` when no kind knows it.
/// Scales are tried first. See `de1_app::identify_device`.
#[wasm_bindgen(js_name = identifyDevice)]
#[must_use]
pub fn identify_device(advertised_name: &str, service_uuids: Vec<String>) -> Option<String> {
    de1_app::identify_device(advertised_name, &service_uuids)
        .and_then(|m| serde_json::to_string(&m).ok())
}

/// Sniff a first weight-notify packet for a known-scale signature.
/// Returns the BLE advertised-name prefix the connect path would
/// consume, or `None` when no signature matches. Today only the
/// Bookoo's `03 0b` header is recognised; see
/// `de1_scale::Scale::guess_from_first_weight_packet`. Used by the
/// shell's replay path for captures that pre-date the META prelude.
#[wasm_bindgen(js_name = guessScaleFromFirstWeightPacket)]
pub fn guess_scale_from_first_weight_packet(bytes: &[u8]) -> Option<String> {
    de1_app::ScaleId::guess_from_first_weight_packet(bytes).map(str::to_owned)
}

/// Fold a JSON array of `src:"META"` payload objects into a merged
/// `ReplayMeta` JSON. Later entries override earlier ones; each
/// payload is read field-by-field with type guards. See
/// `de1_domain::fold_meta_jsonl_json`.
///
/// # Errors
///
/// Returns the JSON parse error string when the outer payload isn't a
/// JSON array of objects or any inner payload is malformed.
#[wasm_bindgen(js_name = foldReplayMetaJsonl)]
pub fn fold_replay_meta_jsonl(payloads_json: &str) -> Result<String, String> {
    de1_domain::fold_meta_jsonl_json(payloads_json)
}

/// The shot-context `META` capture entry (#872): `{ shot, atStart, tMs }`
/// in, the entry or `null` out. See `de1_domain::shot_capture_context_json`.
///
/// # Errors
///
/// The parse error when the input isn't that shape.
#[wasm_bindgen(js_name = shotCaptureContextJson)]
pub fn shot_capture_context_json(input_json: &str) -> Result<String, String> {
    de1_domain::shot_capture_context_json(input_json)
}

/// Build a Beanconqueror main JSON from a Crema envelope. The shell
/// packages the result into a ZIP with sibling photo files. See
/// `de1_domain::crema_to_bc_main_json_from_envelope`.
///
/// # Errors
///
/// Returns the JSON parse error string when the envelope is malformed.
#[wasm_bindgen(js_name = exportBeanconquerorMainJson)]
pub fn export_beanconqueror_main_json(
    envelope_json: &str,
    now_unix_ms: f64,
) -> Result<String, String> {
    de1_domain::crema_to_bc_main_json_from_envelope(envelope_json, f64_to_ms(now_unix_ms))
}

// ── Bean-library archives (#612, #613) ─────────────────────────────────

/// Which entries a bean-library import reads (#612, #613): `{ entries }` in, an
/// `ArchiveRead` (a plan, or a refusal) out. See `de1_domain::archive_read_plan`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = archiveReadPlanJson)]
pub fn archive_read_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::archive_read_plan_json(input_json)
}

/// The Crema library archive (`.crema.zip`) to write: the library, the bags
/// whose photo bytes the shell holds, `nowMs` and `cremaVersion` in, a
/// `LibraryArchivePlan` out. See `de1_domain::library_archive_plan`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = libraryArchivePlanJson)]
pub fn library_archive_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::library_archive_plan_json(input_json)
}

/// The Beanconqueror archive to write: the library, every shot, the bags whose
/// photo bytes the shell holds and `nowMs` in, a `BcArchivePlan` out. See
/// `de1_domain::bc_archive_plan`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = bcArchivePlanJson)]
pub fn bc_archive_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::bc_archive_plan_json(input_json)
}

/// A Crema library's records, checked whole: `{ entry, jsonl, imageEntries }`
/// in, an `ArchiveImport` (plan and photos, or a refusal) out. See
/// `de1_domain::library_archive_import`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = libraryArchiveImportJson)]
pub fn library_archive_import_json(input_json: &str) -> Result<String, String> {
    de1_domain::library_archive_import_json(input_json)
}

/// A Beanconqueror archive's records: `{ texts, photoFiles, nowMs }` in, an
/// `ArchiveImport` out. See `de1_domain::bc_archive_import`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = bcArchiveImportJson)]
pub fn bc_archive_import_json(input_json: &str) -> Result<String, String> {
    de1_domain::bc_archive_import_json(input_json)
}

/// Which imported shots land: `{ incoming, existing }` in, an
/// `ImportedShotPlan` out. See `de1_domain::imported_shot_plan`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = importedShotPlanJson)]
pub fn imported_shot_plan_json(input_json: &str) -> Result<String, String> {
    de1_domain::imported_shot_plan_json(input_json)
}

/// Which archive photo lands on which bag after the merge: an
/// `ArchivePhotoBindInput` in, `ArchivePhotoBinds` out. See
/// `de1_domain::archive_photo_binds`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = archivePhotoBindsJson)]
pub fn archive_photo_binds_json(input_json: &str) -> Result<String, String> {
    de1_domain::archive_photo_binds_json(input_json)
}

/// The two bean-library export formats as an `ArchiveFormatInfo[]` JSON. See
/// `de1_domain::archive_export_formats`.
#[wasm_bindgen(js_name = archiveExportFormatsJson)]
#[must_use]
pub fn archive_export_formats_json() -> String {
    de1_domain::archive_export_formats_json()
}

/// The `.crema.zip` member names as an `ArchiveLayout` JSON (#704). See
/// `de1_domain::archive_layout`.
#[wasm_bindgen(js_name = archiveLayoutJson)]
#[must_use]
pub fn archive_layout_json() -> String {
    de1_domain::archive_layout_json()
}

/// Build a Crema JSONL export from an envelope JSON
/// `{ "beans": [...], "roasters": [...], "shots": [...] }`. Returns
/// the multi-line JSONL text — one record per line, header first.
/// See `de1_domain::export_jsonl`.
///
/// # Errors
///
/// Returns the JSON parse error string when the envelope is
/// malformed.
#[wasm_bindgen(js_name = exportCremaJsonl)]
pub fn export_crema_jsonl(
    envelope_json: &str,
    exported_at_unix_ms: f64,
    crema_version: &str,
) -> Result<String, String> {
    let exported_at = f64_to_ms(exported_at_unix_ms);
    de1_domain::export_jsonl_from_json(envelope_json, exported_at, crema_version)
}

/// Parse a Crema JSONL export into an ImportPlan JSON (same shape
/// the BC importer returns; the shell's apply path is shared). See
/// `de1_domain::import_jsonl_to_plan_json`.
///
/// # Errors
///
/// Currently always Ok — even an empty string parses cleanly to an
/// empty plan. Reserved for future schema-version errors.
#[wasm_bindgen(js_name = importCremaJsonl)]
pub fn import_crema_jsonl(text: &str) -> Result<String, String> {
    de1_domain::import_jsonl_to_plan_json(text)
}

/// "Water in 4 s" at `now_ms`, for the countdown to the water after a shot
/// (#864). See `de1_domain::water_countdown_text`.
#[wasm_bindgen(js_name = waterCountdownText)]
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn water_countdown_text(ends_at_ms: Option<f64>, now_ms: f64) -> String {
    de1_domain::water_countdown_text(ends_at_ms.map(|at| at as i64), now_ms as i64)
}

/// Whether the app may request a maintenance cycle (descale, clean, air
/// purge, steam rinse) with the machine in `state` (its name, e.g. `"Idle"`;
/// `None` = unknown): Idle or Sleep only — the rule `request_machine_state`
/// enforces. The Settings "Run now" buttons use it.
#[wasm_bindgen(js_name = maintenanceRequestAllowed)]
#[must_use]
pub fn maintenance_request_allowed(state: Option<String>) -> bool {
    de1_domain::maintenance_request_allowed_by_name(state.as_deref())
}

/// Read a profile file (community v2 `.json`, a `.jsonl` bundle, a de1app
/// `.tcl`, a Crema backup, or an old Android Crema export): a
/// `ProfileFileImport` JSON of fresh custom profiles plus per-item errors.
/// `library_json` (a JSON array of every library `CremaProfile`, built-ins
/// and hidden ones included) makes it skip, and count, the profiles already
/// there. See `de1_domain::import_profile_file_into`.
///
/// # Errors
///
/// A message when `library_json` is not a JSON array (an element that is not
/// a profile is left out).
#[wasm_bindgen(js_name = importProfileFile)]
pub fn import_profile_file(text: &str, library_json: Option<String>) -> Result<String, String> {
    de1_domain::import_profile_file_json(text, library_json.as_deref())
}

/// Write library profiles (a JSON array of `CremaProfile`) as the profile file
/// both shells export: one profile as pretty community v2, several as JSON
/// lines. See `de1_domain::export_profile_file`.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[wasm_bindgen(js_name = exportProfileFile)]
pub fn export_profile_file(profiles_json: &str) -> Result<String, String> {
    de1_domain::export_profile_file_json(profiles_json)
}

/// Build a Crema **backup bundle** (`crema-backup/v1`) from an envelope
/// JSON `{ "profiles": [...], "beans": [...], "roasters": [...],
/// "shots": [...], "settings": {...} }`. A superset of `exportCremaJsonl`:
/// adds custom-profile lines + a portable settings line, and a richer
/// header (`deviceLabel`, profile count). One record per line, header
/// first. The shell strips OAuth tokens + per-device/BLE state before
/// building the envelope. Returns the `BackupExport` as JSON: `{ jsonl,
/// degraded, omitted }`. See `de1_domain::export_backup_jsonl_from_json`.
///
/// # Errors
///
/// Returns the JSON parse error string when the envelope is malformed.
#[wasm_bindgen(js_name = exportBackupBundle)]
pub fn export_backup_bundle(
    envelope_json: &str,
    created_at_unix_ms: f64,
    app_version: &str,
    device_label: &str,
) -> Result<String, String> {
    let created_at = f64_to_ms(created_at_unix_ms);
    let built = de1_domain::export_backup_jsonl_from_json(
        envelope_json,
        created_at,
        app_version,
        device_label,
    )?;
    serde_json::to_string(&built).map_err(|e| e.to_string())
}

/// The lines of a backup before its shots, as a `BackupPrelude` JSON
/// (`{ jsonl, omitted }`). With [`backup_shot_line`] and [`backup_tail`],
/// joined, the bytes of [`export_backup_bundle`] (#310). See
/// `de1_domain::backup_prelude_jsonl`.
///
/// # Errors
///
/// Returns the error string when the envelope is malformed.
#[wasm_bindgen(js_name = backupPrelude)]
pub fn backup_prelude(
    envelope_json: &str,
    shot_count: u32,
    shots_omitted: u32,
    created_at_unix_ms: f64,
    app_version: &str,
    device_label: &str,
) -> Result<String, String> {
    let built = de1_domain::backup_prelude_jsonl(
        envelope_json,
        shot_count as usize,
        shots_omitted as usize,
        f64_to_ms(created_at_unix_ms),
        app_version,
        device_label,
    )?;
    serde_json::to_string(&built).map_err(|e| e.to_string())
}

/// One shot's backup line, as a `BackupShotLine` JSON (`{ line,
/// withoutProfile, hasCurve }`). See `de1_domain::backup_shot_line`.
///
/// # Errors
///
/// Returns the error string when the shot doesn't read: leave it out and
/// count it in the prelude's `shotsOmitted`.
#[wasm_bindgen(js_name = backupShotLine)]
pub fn backup_shot_line(shot_json: &str) -> Result<String, String> {
    let line = de1_domain::backup_shot_line(shot_json)?;
    serde_json::to_string(&line).map_err(|e| e.to_string())
}

/// One raw run backup line, with opaque contents preserved.
/// # Errors
/// Invalid run identity or an oversized line.
#[wasm_bindgen(js_name = backupRunLine)]
pub fn backup_run_line(row_json: &str) -> Result<String, String> {
    de1_domain::backup_run_line(row_json)
}

/// The lines of a backup after its shots. See `de1_domain::backup_tail_jsonl`.
///
/// # Errors
///
/// Returns the error string when the envelope is malformed.
#[wasm_bindgen(js_name = backupTail)]
pub fn backup_tail(envelope_json: &str, match_marks: Vec<String>) -> Result<String, String> {
    de1_domain::backup_tail_jsonl(envelope_json, match_marks)
}

/// One backup line, read strictly, as a `ParsedBackupLine` JSON. See
/// `de1_domain::parse_backup_line`.
#[wasm_bindgen(js_name = parseBackupLine)]
#[must_use]
pub fn parse_backup_line(line: &[u8]) -> String {
    de1_domain::parse_backup_line_json(line)
}

/// A History row's summary of a `StoredShot`, as a `ShotSummary` JSON (#310).
/// See `de1_domain::shot_summary`.
///
/// # Errors
///
/// Returns the parse error string when the shot is malformed.
#[wasm_bindgen(js_name = shotSummary)]
pub fn shot_summary(stored_shot_json: &str) -> Result<String, String> {
    de1_domain::shot_summary_json(stored_shot_json)
}

/// The curve to draw behind the graph, a `BehindPoint[]` JSON, from a shot's
/// `record.samples` JSON: for a `BehindShot` whose `points` are empty because
/// its row keeps its samples elsewhere. See `de1_domain::behind_curve`.
///
/// # Errors
///
/// Returns the parse error string when the samples are malformed.
#[wasm_bindgen(js_name = behindCurve)]
pub fn behind_curve(samples_json: &str) -> Result<String, String> {
    de1_domain::behind_curve_json(samples_json)
}

/// What the label on the graph says of the shot behind it, a `BehindLabel`
/// JSON, from its `BehindShot` and a `BehindLabelInput`. See
/// `de1_domain::BehindShot::label`.
///
/// # Errors
///
/// Returns the parse error string when either is malformed.
#[wasm_bindgen(js_name = behindLabel)]
pub fn behind_label(shot_json: &str, input_json: &str) -> Result<String, String> {
    de1_domain::behind_label_json(shot_json, input_json)
}

/// Whether "Use this" can mark the shot in this history row (its JSON) as
/// the shot to match. See `de1_domain::can_match`.
#[wasm_bindgen(js_name = canMatch)]
#[must_use]
pub fn can_match(row_json: &str) -> bool {
    de1_domain::can_match(row_json)
}

/// How faint the shot behind the graph is drawn, as an opacity.
#[wasm_bindgen(js_name = behindAlpha)]
#[must_use]
pub fn behind_alpha() -> f32 {
    de1_domain::BEHIND_ALPHA
}

/// `CommonSettings.graphBehind` after "Use this" marked a shot, or took its
/// mark off. See `de1_domain::GraphBehind::after_use`.
#[wasm_bindgen(js_name = graphBehindAfterUse)]
#[must_use]
pub fn graph_behind_after_use(setting: &str, marked: bool) -> String {
    de1_domain::graph_behind_after_use(setting, marked)
}

/// Scan a backup's bytes into a `BackupManifest` JSON, with the bean ids its
/// zip holds photos for (a JSON string array). See
/// `de1_domain::scan_backup_bytes`.
#[wasm_bindgen(js_name = scanBackupBytes)]
#[must_use]
pub fn scan_backup_bytes(bytes: &[u8], photos_json: &str) -> String {
    let photos: Vec<String> = serde_json::from_str(photos_json).unwrap_or_default();
    de1_domain::scan_backup_bytes_json(bytes, &photos)
}

/// A backup's records, under the scan's line rules, as a `BackupImportPlan`
/// JSON. See `de1_domain::import_backup_bytes`.
#[wasm_bindgen(js_name = importBackupBytes)]
#[must_use]
pub fn import_backup_bytes(bytes: &[u8]) -> String {
    de1_domain::import_backup_bytes_json(bytes)
}

/// The longest line a backup may hold, in bytes. See
/// `de1_domain::MAX_BACKUP_LINE_BYTES`.
#[wasm_bindgen(js_name = backupMaxLineBytes)]
#[must_use]
pub fn backup_max_line_bytes() -> u32 {
    u32::try_from(de1_domain::MAX_BACKUP_LINE_BYTES).unwrap_or(u32::MAX)
}

/// [`scan_backup_bytes`], a line at a time, for a backup read in pieces (#310
/// P2w). See `de1_domain::BackupScan`.
#[wasm_bindgen]
#[derive(Default)]
pub struct BackupScanner {
    scan: de1_domain::BackupScan,
}

#[wasm_bindgen]
impl BackupScanner {
    /// A new scan.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Read the next line, without its `0x0A`.
    #[wasm_bindgen(js_name = pushLine)]
    pub fn push_line(&mut self, line: &[u8]) {
        self.scan.push_line(line);
    }

    /// The next line was too long to read, and its bytes were skipped.
    #[wasm_bindgen(js_name = pushOversizedLine)]
    pub fn push_oversized_line(&mut self) {
        self.scan.push_oversized_line();
    }

    /// The `BackupManifest` JSON, with the bean ids the zip holds photos for
    /// (a JSON string array). The scanner is used up.
    ///
    /// # Errors
    ///
    /// When `photos_json` isn't a string array, or the manifest won't serialise.
    pub fn finish(self, photos_json: &str) -> Result<String, String> {
        let mut manifest = self.scan.finish();
        manifest.photos = serde_json::from_str(photos_json).map_err(|e| format!("photos: {e}"))?;
        serde_json::to_string(&manifest).map_err(|e| e.to_string())
    }
}

/// [`import_backup_bytes`], a line at a time: each line's record, so the
/// shell holds one line, not the whole file (#310 P2w). See
/// `de1_domain::BackupImport`.
#[wasm_bindgen]
#[derive(Default)]
pub struct BackupImporter {
    import: de1_domain::BackupImport,
}

#[wasm_bindgen]
impl BackupImporter {
    /// A new import.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Read the next line, without its `0x0A`: the `BackupRecord` JSON the
    /// restore takes from it, or `undefined`.
    ///
    /// # Errors
    ///
    /// When the record won't serialise, rather than dropping it unseen.
    #[wasm_bindgen(js_name = pushLine)]
    pub fn push_line(&mut self, line: &[u8]) -> Result<Option<String>, String> {
        self.import
            .push_line(line)
            .map(|record| serde_json::to_string(&record).map_err(|e| e.to_string()))
            .transpose()
    }

    /// The next line was too long to read, and its bytes were skipped.
    #[wasm_bindgen(js_name = pushOversizedLine)]
    pub fn push_oversized_line(&mut self) {
        self.import.push_oversized_line();
    }

    /// Whether the first line that wasn't blank was a header.
    #[wasm_bindgen(js_name = hasHeader)]
    #[must_use]
    pub fn has_header(&self) -> bool {
        self.import.has_header()
    }
}

/// One restore, planned. See `de1_domain::plan_restore`.
///
/// # Errors
///
/// Returns the parse error when an input is malformed.
#[wasm_bindgen(js_name = planRestore)]
pub fn plan_restore(
    manifest_json: &str,
    local_json: &str,
    mode: &str,
    opts_json: &str,
) -> Result<String, String> {
    let mode: de1_domain::RestoreMode =
        serde_json::from_value(serde_json::Value::String(mode.to_owned()))
            .map_err(|e| e.to_string())?;
    de1_domain::plan_restore_json(manifest_json, local_json, mode, opts_json)
}

/// Whether a `CommonSettings` JSON is as a fresh install leaves it. See
/// `de1_domain::common_is_pristine`.
#[wasm_bindgen(js_name = commonIsPristine)]
#[must_use]
pub fn common_is_pristine(common_json: &str) -> bool {
    de1_domain::common_is_pristine_json(common_json)
}

/// What a backup's name says about it, as a `BackupFileInfo` JSON. See
/// `de1_domain::describe_backup_file`.
#[wasm_bindgen(js_name = describeBackupFile)]
#[must_use]
pub fn describe_backup_file(name: &str) -> String {
    de1_domain::describe_backup_file_json(name)
}

/// Parse a Crema backup bundle into a `BackupImportPlan` JSON — the
/// library `ImportPlan` (beans / roasters / shots) plus `profiles` and
/// `settings` sections, so the shell's reconcile + apply path is reused.
/// See `de1_domain::import_backup_jsonl_to_plan_json`.
///
/// # Errors
///
/// Currently always Ok — an empty string parses cleanly to an empty
/// plan. Reserved for future schema-version errors.
#[wasm_bindgen(js_name = importBackupJsonl)]
pub fn import_backup_jsonl(text: &str) -> Result<String, String> {
    de1_domain::import_backup_jsonl_to_plan_json(text)
}

/// Import a Beanconqueror main export JSON, mapping the high-value
/// subset into Crema's `Bean` / `Roaster` / `StoredShot` types. The
/// shell unzips the BC archive (which packs `Beanconqueror.json` plus
/// chunk files for BREWS/BEANS over 500 items) and concatenates them
/// into one merged JSON before calling here. Returns the import plan
/// serialised as JSON (camelCase field names): `{beans, roasters,
/// shots, diagnostics}`. See `de1_domain::import_beanconqueror_json`
/// for the canonical mapping rules.
///
/// # Errors
///
/// Returns the JSON parse error string when the payload isn't a
/// well-formed object.
#[wasm_bindgen(js_name = importBeanconquerorJson)]
pub fn import_beanconqueror_json(
    merged_main_json: &str,
    now_unix_ms: f64,
) -> Result<String, String> {
    de1_domain::import_beanconqueror_json(merged_main_json, f64_to_ms(now_unix_ms))
}

/// Derive the maintenance readout (filter capacity %, litres since
/// descale, hours since clean) from the persisted state. `state_json`
/// is the shell-side `MaintenanceState` serialised to JSON; `now_ms`
/// is the wall-clock unix-epoch ms. See
/// `de1_domain::maintenance_readout_json`.
///
/// # Errors
///
/// Returns the JSON parse error string when `state_json` doesn't
/// deserialise into a `MaintenanceState`.
#[wasm_bindgen(js_name = maintenanceReadout)]
pub fn maintenance_readout(state_json: &str, now_ms: f64) -> Result<String, String> {
    de1_domain::maintenance_readout_json(state_json, f64_to_ms(now_ms))
}

/// Apply a `MaintenanceAction` (a recorded shot, a shower-screen clean, a
/// burr change or interval) to the persisted state. See
/// `de1_domain::maintenance_apply_json`.
///
/// # Errors
///
/// The JSON error string when either input doesn't parse.
#[wasm_bindgen(js_name = maintenanceApply)]
pub fn maintenance_apply(
    state_json: &str,
    action_json: &str,
    now_ms: f64,
) -> Result<String, String> {
    de1_domain::maintenance_apply_json(state_json, action_json, f64_to_ms(now_ms))
}

/// Classify a DE1 firmware build (MMR `0x800010`; `undefined` = not read
/// yet) against crema's known-builds table, as a JSON-encoded
/// `FirmwareBuildReport`. See `de1_domain::classify_firmware_build_json`.
#[wasm_bindgen(js_name = classifyFirmwareBuild)]
#[must_use]
pub fn classify_firmware_build(installed: Option<u32>) -> String {
    de1_domain::classify_firmware_build_json(installed)
}

/// Whether hot water asked for right after a shot starts at once on this DE1,
/// from its raw `GhcInfo`, firmware build and model (`undefined` = not read). For
/// the words on a DE1 that starts its flows at the group head. See
/// `de1_domain::water_follow::water_starts_after_shot`.
#[wasm_bindgen(js_name = waterStartsAfterShot)]
#[must_use]
pub fn water_starts_after_shot(
    ghc_info: Option<u32>,
    firmware: Option<u32>,
    model: Option<u32>,
) -> bool {
    de1_domain::water_follow::water_starts_after_shot(&de1_domain::water_follow::MachineFacts {
        ghc_info,
        firmware,
        model,
    })
}

/// The DE1 firmware images the updater lists, as a JSON array of
/// `FirmwareArtifact`; the shells filter nothing themselves. See `de1_domain::offered_firmware`.
#[wasm_bindgen(js_name = offeredFirmware)]
#[must_use]
pub fn offered_firmware() -> String {
    de1_domain::offered_firmware_json()
}

/// The id of the manifest image the updater selects when it opens, for an
/// installed build (`undefined` = not read yet). See `de1_domain::preselected_firmware`.
#[wasm_bindgen(js_name = preselectedFirmware)]
#[must_use]
pub fn preselected_firmware(installed: Option<u32>) -> Option<String> {
    de1_domain::preselected_firmware(installed).map(|a| a.id)
}

/// Validate a downloaded / chosen firmware file against the pinned manifest,
/// as a JSON `FirmwareImageCheck`. See `de1_domain::validate_firmware_image`.
#[wasm_bindgen(js_name = validateFirmwareImage)]
#[must_use]
pub fn validate_firmware_image(image: &[u8]) -> String {
    de1_domain::validate_firmware_image_json(image)
}

/// Parse a `FlashShellConditions` JSON; anything unparsable is the most
/// restrictive reading (not connected, not ready, power not ok).
fn parse_flash_conditions(json: &str) -> de1_app::FlashShellConditions {
    serde_json::from_str(json).unwrap_or(de1_app::FlashShellConditions {
        connected: false,
        ready: false,
        guided_brew_active: false,
        power_ok: false,
    })
}

/// Classify a 1..10 roast level into a named band — returns the lowercase
/// wire string (`"light"` / `"medium"` / `"dark"`), or `undefined` for a
/// missing (`None`) level. Values outside 1..10 are clamped first. See
/// `de1_domain::roast_band` for the canonical implementation.
#[wasm_bindgen]
pub fn roast_band(level: Option<i32>) -> Option<String> {
    level.map(|n| de1_domain::roast_band(n).as_str().to_owned())
}

/// Finer 5-bucket **display** label for a 1..10 roast level (`"Light"` /
/// `"Med-light"` / `"Medium"` / `"Med-dark"` / `"Dark"`), or `undefined` for a
/// missing (`None`) level. Display-only — comparisons ride on the 3-band
/// `roast_band`. See `de1_domain::roast_band5` for the canonical mapping.
#[wasm_bindgen]
pub fn roast_band5(level: Option<i32>) -> Option<String> {
    level.map(|n| de1_domain::roast_band5(n).to_owned())
}

/// Whole calendar days (UTC) between an ISO `yyyy-mm-dd` roast date and
/// `now_unix_ms` — the bean's "days off roast". Returns `undefined` when
/// the date string is malformed or empty. See `de1_domain::days_off_roast`
/// for the canonical implementation.
///
/// Days spent frozen don't age the bag: pass the bean's `frozen_on` /
/// `defrosted_on` for the freeze-pause, or `null`s for a plain diff.
///
/// `now_unix_ms` is an `f64` because the wasm-bindgen ABI cannot cross
/// `i64` cleanly; the caller passes `Date.now()` (an integer-valued
/// `f64`). Internally truncated to `i64` for the calendar math.
#[wasm_bindgen]
pub fn days_off_roast(
    roasted_on: Option<String>,
    frozen_on: Option<String>,
    defrosted_on: Option<String>,
    now_unix_ms: f64,
) -> Option<f64> {
    let date = roasted_on?;
    // `Date.now()` is always integer-valued in JS; truncate defensively
    // so a non-finite caller value yields `None` rather than a panic.
    if !now_unix_ms.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let now_ms = now_unix_ms as i64;
    #[allow(clippy::cast_precision_loss)]
    de1_domain::days_off_roast(&date, frozen_on.as_deref(), defrosted_on.as_deref(), now_ms)
        .map(|d| d as f64)
}

/// Rate how a bean's `days` off roast sits against the ideal rest window
/// for its `band` — the bean card's status verdict. `band` is the
/// lowercase wire string (`"light"` / `"medium"` / `"dark"`); `days` is
/// the integer day count. Returns the lowercase wire verdict
/// (`"best"` / `"ok"` / `"bad"`), or `undefined` when either input is
/// missing or `band` is not a recognised band. See
/// `de1_domain::roast_freshness` for the canonical implementation.
#[wasm_bindgen]
pub fn roast_freshness(band: Option<String>, days: Option<f64>) -> Option<String> {
    let band = band?;
    let days = days?;
    if !days.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let days_i = days as i64;
    let band = de1_domain::RoastBand::from_wire_str(&band)?;
    Some(
        de1_domain::roast_freshness(band, days_i)
            .as_str()
            .to_owned(),
    )
}

/// Export a Rust-shape `StoredShot` (the same shape `import_v2_json_shot`
/// returns) as a pretty-printed community-v2 `.shot.json` document.
/// `shot_json` is the JSON of a `de1_domain::StoredShot` — the shell
/// stringifies its `RustStoredShot`-mapped record and passes it
/// straight through.
///
/// Symmetric with `import_v2_json_shot`; round-trip parity is tested
/// in `de1-domain::history_export`. Exposed as a top-level function
/// (not a `CremaBridge` method) because it is pure — no core state —
/// so a shell can call it synchronously from a `Blob` download path.
#[wasm_bindgen]
pub fn export_v2_json_shot(shot_json: &str) -> Result<String, String> {
    let shot: de1_domain::StoredShot =
        serde_json::from_str(shot_json).map_err(|e| e.to_string())?;
    de1_domain::export_v2_json_shot(&shot).map_err(|e| e.to_string())
}

/// [`export_v2_json_shot`] with the post-flow tail kept — the RE-upload
/// variant. Visualizer de-dupes by a SHA over the telemetry columns, so a
/// bound shot's re-upload must reproduce its original (untruncated) series
/// to update the same remote row instead of minting a duplicate.
///
/// # Errors
///
/// Returns the JSON parse error when `shot_json` is not a valid
/// `de1_domain::StoredShot`.
#[wasm_bindgen]
pub fn export_v2_json_shot_full(shot_json: &str) -> Result<String, String> {
    let shot: de1_domain::StoredShot =
        serde_json::from_str(shot_json).map_err(|e| e.to_string())?;
    de1_domain::export_v2_json_shot_full(&shot).map_err(|e| e.to_string())
}

/// Build the decaid `ShotRecord` (the decentespresso.com shot-upload body)
/// for a Rust-shape `StoredShot` JSON — one converter for both shells
/// (#84). `machine_json` is a `ShotMachine` (`{serialNumber,
/// firmwareVersion?, model?}`); put full-resolution telemetry into the
/// shot's `record.samples` first when the shell still has it. Returns the
/// compact ShotRecord JSON, ready to POST. See
/// `de1_domain::decent_shot_record`.
///
/// # Errors
///
/// The JSON parse error when `shot_json` / `machine_json` do not
/// deserialise.
#[wasm_bindgen(js_name = decentShotRecordJson)]
pub fn decent_shot_record_json(
    shot_json: &str,
    machine_json: &str,
    app_version: &str,
) -> Result<String, String> {
    de1_domain::decent_shot_record_json(shot_json, machine_json, app_version)
}

/// Classify a Decent `login_test` reply (`status`, raw body text) as a
/// `DecentLoginReply` JSON (`{type:"Token",content:{token}}` /
/// `{type:"Rejected"}` / `{type:"Retry",content:{status,detail}}`). See
/// `de1_domain::decent_login_token`.
///
/// # Errors
///
/// The serialise error string (effectively never).
#[wasm_bindgen(js_name = decentLoginTokenJson)]
pub fn decent_login_token_json(status: u16, body: &str) -> Result<String, String> {
    de1_domain::decent_login_token_json(status, body)
}

/// Classify a Decent `sn` (registered machines) reply as a
/// `DecentMachinesReply` JSON. See `de1_domain::decent_machines`.
///
/// # Errors
///
/// The serialise error string (effectively never).
#[wasm_bindgen(js_name = decentMachinesJson)]
pub fn decent_machines_json(status: u16, body: &str) -> Result<String, String> {
    de1_domain::decent_machines_json(status, body)
}

/// Classify a Decent `shot_upload` reply as a `DecentUploadReply` JSON
/// (a 2xx `0` is `Auth`, not an upload; a 403 is `NotOnAccount`; a 2xx that
/// is not the API's JSON answer is `Retry`). `replace` = the caller asked
/// for `?replace=1`, so a `"duplicate":true` answer is `NotReplaced`. See
/// `de1_domain::decent_upload_reply`.
///
/// # Errors
///
/// The serialise error string (effectively never).
#[wasm_bindgen(js_name = decentUploadReplyJson)]
pub fn decent_upload_reply_json(status: u16, body: &str, replace: bool) -> Result<String, String> {
    de1_domain::decent_upload_reply_json(status, body, replace)
}

/// The "Send logs to Decent support" body (a `DecentAppLogInput` JSON in, a
/// `DecentAppLogBody` JSON out) — de1app's `applog_upload` shape. See
/// `de1_domain::decent_applog_body`.
///
/// # Errors
///
/// The JSON error string when the input doesn't parse.
#[wasm_bindgen(js_name = decentAppLogBodyJson)]
pub fn decent_applog_body_json(input_json: &str) -> Result<String, String> {
    de1_domain::decent_applog_body_json(input_json)
}

/// Classify an `applog_upload` reply as a `DecentAppLogReply` JSON. See
/// `de1_domain::decent_applog_reply`.
///
/// # Errors
///
/// The serialise error string (effectively never).
#[wasm_bindgen(js_name = decentAppLogReplyJson)]
pub fn decent_applog_reply_json(status: u16, body: &str) -> Result<String, String> {
    de1_domain::decent_applog_reply_json(status, body)
}

/// A machine serial worth sending to Decent, or `undefined` when it is
/// unknown — blank, or the `0` some older DE1s answer the serial read with
/// (Decenza `6c83ca06`). See `de1_domain::decent_known_serial`.
#[wasm_bindgen(js_name = decentKnownSerial)]
pub fn decent_known_serial(serial: Option<String>) -> Option<String> {
    de1_domain::decent_known_serial(serial.as_deref())
}

/// The uploaded shot's public decentespresso.com page
/// (`https://decentespresso.com/shot/<serial>/<id>`), or `undefined`
/// unless both are present and the id is a real server id (not a legacy
/// `uploaded:` placeholder). No account-page fallback. See
/// `de1_domain::decent_shot_view_url`.
#[wasm_bindgen(js_name = decentShotViewUrl)]
pub fn decent_shot_view_url(serial: Option<String>, decent_id: Option<String>) -> Option<String> {
    de1_domain::decent_shot_view_url(serial.as_deref(), decent_id.as_deref())
}

/// Mint a fresh profile ID — a standard UUID v7 (RFC 9562, 2024) in
/// the 36-character dashed form, e.g. `01910f80-7a3b-7c54-b2d1-23a4f8e9cd00`.
/// The 48-bit timestamp prefix makes IDs lexicographically sortable by
/// creation time; the 74 random bits keep collisions astronomical.
///
/// Used by the web shell when creating, duplicating, or importing a
/// **custom** profile. Built-in IDs are pre-generated and live in
/// `core/de1-domain/profiles/builtin.json`, not minted at runtime.
///
/// Exposed under the camelCase JS name `newProfileId` so the TS shell
/// can call it as `bridge.newProfileId()`. See
/// [`de1_domain::new_profile_id`] for the canonical implementation.
#[wasm_bindgen(js_name = newProfileId)]
pub fn new_profile_id() -> String {
    de1_domain::new_profile_id()
}

/// Mint a fresh stored-shot ID — `shot:<uuid-v7>`. Same UUID v7
/// minter as [`new_profile_id`], with the `shot:` prefix the shell's
/// history store expects. Exposed under the JS name `newShotId`.
#[wasm_bindgen(js_name = newShotId)]
pub fn new_shot_id() -> String {
    de1_domain::new_shot_id()
}

/// Derive [`de1_domain::ShotPeaks`] from a [`de1_domain::StoredShot`]
/// JSON. Returns the peaks as a JSON object so the shell consumes the
/// identical numbers each time (`peakWeight`, `finalWeight`,
/// `peakPressure`, `peakTemp`). Used by the History list + detail
/// readouts — peaks are not stored on `StoredShot`, they are derived
/// on read.
///
/// # Errors
///
/// Returns the JSON parse error string when `stored_shot_json` is
/// not a valid `StoredShot`.
#[wasm_bindgen(js_name = peaksForShot)]
pub fn peaks_for_shot(stored_shot_json: &str) -> Result<String, String> {
    let shot: de1_domain::StoredShot =
        serde_json::from_str(stored_shot_json).map_err(|e| e.to_string())?;
    let peaks = shot.peaks();
    serde_json::to_string(&peaks).map_err(|e| e.to_string())
}

/// The pour's averages (pressure, flow, head temperature) over a
/// [`de1_domain::StoredShot`] JSON, as a `PourAverages` JSON, or `null` when
/// its samples hold no pour (#299). Derived on read, like
/// [`peaks_for_shot`]. See `de1_domain::pour_averages`.
///
/// # Errors
///
/// The JSON parse error string when `stored_shot_json` is not a
/// `StoredShot`.
#[wasm_bindgen(js_name = pourAveragesForShot)]
pub fn pour_averages_for_shot(stored_shot_json: &str) -> Result<String, String> {
    de1_domain::pour_averages::pour_averages_json(stored_shot_json)
}

/// Hard wire-protocol bounds for DE1 profile fields, exposed to shells as
/// a single JSON snapshot so steppers / validators / form widgets reach
/// for the same numbers. The shell parses the result once at module load
/// — these are constants, not live values. See
/// `de1_domain::profile_bounds` for the canonical declarations.
#[wasm_bindgen]
pub fn profile_bounds_json() -> String {
    de1_domain::profile_bounds::profile_bounds_json()
}

/// The Quick Controls steppers' ranges with the grind range and unit of the
/// active grinder (`Grinder` JSON, or `null` for the default) (#488). See
/// `de1_domain::quick_control_bounds_for_grinder_json`.
#[wasm_bindgen(js_name = quickControlBoundsForGrinderJson)]
pub fn quick_control_bounds_for_grinder_json(grinder_json: &str) -> String {
    de1_domain::quick_control_bounds_for_grinder_json(grinder_json)
}

/// The Quick Controls steppers' ranges (`QuickControlBounds` JSON; hot water
/// is `hotWaterBoundsJson`). See `de1_domain::bounds`.
#[wasm_bindgen(js_name = quickControlBoundsJson)]
pub fn quick_control_bounds_json() -> String {
    de1_domain::quick_control_bounds_json()
}

/// Settings → Brew defaults' ranges (`BrewDefaultsBounds` JSON).
#[wasm_bindgen(js_name = brewDefaultsBoundsJson)]
pub fn brew_defaults_bounds_json() -> String {
    de1_domain::brew_defaults_bounds_json()
}

/// The profile editor's ranges (`ProfileEditorBounds` JSON), applied when the
/// user edits a field, never to rewrite a stored profile.
#[wasm_bindgen(js_name = profileEditorBoundsJson)]
pub fn profile_editor_bounds_json() -> String {
    de1_domain::profile_editor_bounds_json()
}

/// The recipe editor's ranges (`RecipeEditorBounds` JSON, #1240): both
/// editors' steppers, and what an import fits a file to. Applied when the
/// user edits a field, never to rewrite a saved recipe.
#[wasm_bindgen(js_name = recipeEditorBoundsJson)]
pub fn recipe_editor_bounds_json() -> String {
    de1_domain::recipe_editor_bounds_json()
}

/// The settings registry (`SettingSpec` rows as JSON), for the web's
/// registry test (#663).
#[wasm_bindgen(js_name = settingsRegistryJson)]
pub fn settings_registry_json() -> String {
    de1_domain::settings_registry::settings_registry_json()
}

/// The Crema core, exposed to the web shell.
///
/// Methods that produce a [`CoreOutput`] return it as a JSON string; the shell
/// parses it into types generated by `typeshare`. Timestamps are `f64`
/// milliseconds — the natural type for the browser's `performance.now()`.
/// The Crema core, exposed to the web shell.
///
/// Methods that produce a [`CoreOutput`] return it as a JSON string; the shell
/// parses it into types generated by `typeshare`. Timestamps are `f64`
/// milliseconds — the natural type for the browser's `performance.now()`.
///
/// # Surviving a panic
///
/// On `wasm32-unknown-unknown` a Rust panic is a trap: nothing unwinds, no
/// destructor runs, and wasm-bindgen never releases the borrow it took on
/// this object for the call. With `&mut self` methods that left the object
/// mutably borrowed forever, so every later call — `on_notification`
/// included — threw "recursive use of an object detected" until the page
/// reloaded (cohort review 2026-10-25, report 01 P2-3). So:
///
/// - Every method takes `&self`. wasm-bindgen's stuck *shared* borrow does
///   not block later shared borrows.
/// - The core lives out of line in a take/put slot ([`BridgeState`] via
///   [`state`](Self::state)). A call takes it out and its guard puts it
///   back on return. A trapped call never puts it back, so the next call
///   finds the slot empty and installs a fresh state. The old state is
///   abandoned, never read or dropped again: a trap can leave it
///   half-updated, past any drop guard, so touching it would not be sound.
/// - A panic hook ([`install_panic_hook`]) sends the message to
///   `console.error` and keeps it for [`last_panic_message`];
///   [`panic_recoveries`](Self::panic_recoveries) counts resets so the shell
///   can re-push its settings.
///
/// A reset drops the live session (connected scale, shot in progress); the
/// shell's reconnect and connect sweep rebuild it. That is the price of a
/// panic; before, it cost the whole session.
///
/// Recovery is best-effort and bounded. A trap also skips every function
/// epilogue, so state outside the slot is not reset: the shadow stack
/// pointer is never restored, the abandoned core's memory is never freed,
/// std's panic count stays raised (`std::thread::panicking()` is true from
/// then on), and a `OnceLock` caught mid-initialisation stays poisoned, so
/// every later use of it panics again. Only re-instantiating the module
/// resets all of that, and every JS handle into the old memory would then
/// dangle, so the shell reloads the page instead. To keep a panic loop from
/// leaking until the instance breaks, the bridge resets at most
/// [`MAX_PANIC_RECOVERIES`] times; after that it is stopped
/// ([`core_stopped`](Self::core_stopped)) and every call throws
/// [`CORE_STOPPED_MESSAGE`], which the shell turns into a reload notice.
#[wasm_bindgen]
pub struct CremaBridge {
    slot: Cell<Option<Box<BridgeState>>>,
    recoveries: Cell<u32>,
    /// Set once a panicked call finds [`MAX_PANIC_RECOVERIES`] used up.
    stopped: Cell<bool>,
    /// [`panics_recorded`] when the state was last taken: an empty slot with
    /// no panic since then was not left by a panic.
    panics_at_take: Cell<Option<u64>>,
    /// Test-only: the next empty-slot recovery is an expected simulated trap.
    #[cfg(test)]
    trap_simulated: Cell<bool>,
}

/// Opaque actual physical handoff, with the same Rust draft and Undo
/// provenance as the native bridge. Free it after commit or Undo expiry.
#[wasm_bindgen]
pub struct RecipeShotHandoff {
    inner: de1_app::RecipeShotHandoff,
}
#[wasm_bindgen]
impl RecipeShotHandoff {
    /// The handle a durable capture inbox entry delivers through.
    pub fn from_entry_json(entry_json: &str) -> Result<RecipeShotHandoff, String> {
        de1_app::RecipeShotHandoff::from_entry_json(entry_json).map(|inner| Self { inner })
    }
    pub fn snapshot_json(&self) -> Result<String, String> {
        self.inner.snapshot_json()
    }
    pub fn prepare_capture_json(&mut self, facts_json: &str) -> Result<String, String> {
        self.inner.prepare_capture_json(facts_json)
    }
}

/// Everything a [`CremaBridge`] call may touch — see "Surviving a panic".
struct BridgeState {
    core: CremaCore,
    /// Stashed live core during replay. `None` outside replay mode;
    /// `Some(prev)` after `begin_replay()` until `end_replay()` swaps
    /// it back. See docs/48-replay-architecture-problem-statement.md
    /// §4 for the design.
    stashed: Option<CremaCore>,
}

impl BridgeState {
    fn local_recipe_core(&mut self) -> Result<&mut CremaCore, String> {
        if self.stashed.is_some() {
            return Err("Replay cannot capture a local recipe".into());
        }
        Ok(&mut self.core)
    }
    fn new() -> Self {
        let mut core = CremaCore::new();
        // The page's GATT queue: every prepared request is checked as it
        // leaves it ([`CremaBridge::accept_request`]).
        core.set_transport_admission(true);
        Self {
            core,
            stashed: None,
        }
    }

    /// The live core: the stashed one during a replay — a flash talks to the
    /// real machine, never to a replayed one.
    fn live_core(&mut self) -> &mut CremaCore {
        self.stashed.as_mut().unwrap_or(&mut self.core)
    }
}

/// Exclusive access to a [`CremaBridge`]'s state for one call; puts the state
/// back into the slot when dropped. A trap skips the drop, which is the point.
struct StateGuard<'a> {
    bridge: &'a CremaBridge,
    state: Option<Box<BridgeState>>,
}

impl std::ops::Deref for StateGuard<'_> {
    type Target = BridgeState;
    fn deref(&self) -> &BridgeState {
        self.state
            .as_deref()
            .unwrap_or_else(|| unreachable!("state taken"))
    }
}

impl std::ops::DerefMut for StateGuard<'_> {
    fn deref_mut(&mut self) -> &mut BridgeState {
        self.state
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("state taken"))
    }
}

impl Drop for StateGuard<'_> {
    fn drop(&mut self) {
        self.bridge.slot.set(self.state.take());
    }
}

impl CremaBridge {
    /// Take the state for this call. An empty slot means the previous call
    /// trapped while holding it: install a fresh state and count the reset.
    ///
    /// Each bridge method takes the guard once, for one statement at a time
    /// (a temporary), never two at once: off wasm a panic unwinds and the
    /// guard puts the state back, so there an empty slot can only mean a
    /// nested borrow — a bug, which panics loudly in the native tests.
    fn state(&self) -> StateGuard<'_> {
        let state = self.slot.take().unwrap_or_else(|| self.recover());
        self.panics_at_take.set(panics_recorded());
        StateGuard {
            bridge: self,
            state: Some(state),
        }
    }

    /// The empty-slot path of [`state`](Self::state): reset the core, or,
    /// with [`MAX_PANIC_RECOVERIES`] used up, stop the bridge.
    #[cold]
    fn recover(&self) -> Box<BridgeState> {
        if self.stopped.get() {
            fail_stopped();
        }
        if self.recoveries.get() >= MAX_PANIC_RECOVERIES {
            self.stopped.set(true);
            report_error(&format!(
                "crema core: another call panicked after {MAX_PANIC_RECOVERIES} resets; \
                 the core is stopped and every call now fails until Crema reloads"
            ));
            fail_stopped();
        }
        if cfg!(not(target_arch = "wasm32")) {
            #[cfg(test)]
            let expected = self.trap_simulated.replace(false);
            #[cfg(not(test))]
            let expected = false;
            assert!(expected, "nested CremaBridge state borrow");
        } else if let (Some(now), Some(then)) = (panics_recorded(), self.panics_at_take.get())
            && now == then
        {
            // On wasm a nested borrow cannot panic here (that would trap with
            // the slot empty and be taken for a recovery), so say it loudly.
            report_error(
                "crema core: the core state was missing but no panic was recorded since \
                 the last call: a nested CremaBridge state borrow (a bridge bug) or a trap \
                 that was not a panic (out of memory, stack overflow)",
            );
        }
        self.recoveries.set(self.recoveries.get().saturating_add(1));
        report_error(
            "crema core: a previous call panicked; the core was reset to a fresh state \
             (the last panic message is in last_panic_message())",
        );
        Box::new(BridgeState::new())
    }
}

impl Default for CremaBridge {
    fn default() -> CremaBridge {
        CremaBridge::new()
    }
}

#[wasm_bindgen]
impl CremaBridge {
    /// Create a core in the idle state.
    #[wasm_bindgen(constructor)]
    pub fn new() -> CremaBridge {
        CremaBridge {
            slot: Cell::new(Some(Box::new(BridgeState::new()))),
            recoveries: Cell::new(0),
            stopped: Cell::new(false),
            panics_at_take: Cell::new(None),
            #[cfg(test)]
            trap_simulated: Cell::new(false),
        }
    }

    /// How many times this bridge has reset its core after a panicked call
    /// (see "Surviving a panic" on [`CremaBridge`]). The shell can compare it
    /// with the value it last saw and, when it grew, re-push its settings and
    /// reconnect.
    pub fn panic_recoveries(&self) -> u32 {
        self.recoveries.get()
    }

    /// Whether the bridge is stopped: a call panicked after
    /// [`MAX_PANIC_RECOVERIES`] resets, and every call that needs the core
    /// now throws [`CORE_STOPPED_MESSAGE`] until the page reloads.
    /// [`panic_recoveries`](Self::panic_recoveries) stays at the cap. Safe to
    /// call at any time: it never touches the core.
    pub fn core_stopped(&self) -> bool {
        self.stopped.get()
    }

    /// Test hook: panic while holding the bridge state, exactly as a bug in a
    /// bridge method would. On wasm this traps (`RuntimeError: unreachable`)
    /// and the next call recovers; the web shell's test suite drives it to
    /// prove that. Not for production use.
    #[doc(hidden)]
    pub fn debug_trap(&self) {
        let _state = self.state();
        panic!("CremaBridge::debug_trap");
    }

    /// Begin replay mode: stash the live core into a hidden slot, install
    /// a fresh [`CremaCore`] for the replay to run against. Returns an
    /// `Err` if a replay is already in progress (double-begin is a
    /// programming error and would lose the original live core).
    ///
    /// The shadow core is `CremaCore::new()` — no user preferences, no
    /// identity-keeper state, no connected scale. The shell calls
    /// `connect_scale(...)` against the shadow core to install the
    /// scale decoder for replay events, then feeds the recorded BLE
    /// bytes via `on_notification(...)`.
    ///
    /// `end_replay()` discards the replay core and restores the live one.
    pub fn begin_replay(&self) -> Result<(), String> {
        let mut state = self.state();
        if state.stashed.is_some() {
            return Err("already in replay mode".to_owned());
        }
        let mut live = std::mem::replace(&mut state.core, CremaCore::new());
        live.drop_prepared_request();
        state.stashed = Some(live);
        Ok(())
    }

    /// End replay mode: discard the replay-driven core, restore the
    /// previously-stashed live core. Idempotent: a no-op outside replay
    /// mode, so exception-path callers can call it unconditionally in
    /// their `finally` blocks.
    pub fn end_replay(&self) {
        let mut state = self.state();
        if let Some(prev) = state.stashed.take() {
            state.core = prev;
        }
    }

    /// True while the replay shadow core is installed (i.e. between
    /// `begin_replay()` and `end_replay()`).
    pub fn in_replay(&self) -> bool {
        self.state().stashed.is_some()
    }

    /// The synthesised ack for a profile write of upload `upload_id` (its
    /// `ProfileUploadStarted` number). Ignored unless that upload is still
    /// running. See
    /// [`CremaCore::on_profile_write_ack`](de1_app::CremaCore::on_profile_write_ack).
    pub fn on_profile_write_ack(
        &self,
        source: NotificationSource,
        data: Vec<u8>,
        now_ms: f64,
        upload_id: u32,
    ) -> String {
        json(
            self.state()
                .core
                .on_profile_write_ack(source.into(), &data, now_ms as u64, upload_id),
        )
    }

    /// Feed a raw GATT notification. Returns a JSON-encoded [`CoreOutput`].
    pub fn on_notification(
        &self,
        source: NotificationSource,
        data: Vec<u8>,
        now_ms: f64,
    ) -> String {
        json(
            self.state()
                .core
                .on_notification(source.into(), &data, now_ms as u64),
        )
    }

    /// Feed a periodic clock tick. Returns a JSON-encoded [`CoreOutput`].
    pub fn on_tick(&self, now_ms: f64) -> String {
        json(self.state().core.on_tick(now_ms as u64))
    }

    /// The DE1 acknowledged a `Command::Stop` write at `at_ms`, on the link it
    /// has now. Only for one that was written: not cancelled, failed or timed
    /// out. `at_ms` is taken where the platform reports the write, on the
    /// clock of the notifications' stamps. See `CremaCore::stop_written`.
    pub fn stop_written(&self, at_ms: f64) -> String {
        json(
            self.state()
                .core
                .stop_written(std::time::Duration::from_millis(monotonic_ms(at_ms))),
        )
    }

    /// Report how one scale write the shell sent went (`ok` = it landed).
    /// Returns a JSON-encoded [`CoreOutput`] that may carry
    /// `Event::ScaleLinkDead`. See `CremaCore::on_scale_write_result`.
    pub fn on_scale_write_result(&self, ok: bool) -> String {
        json(self.state().core.on_scale_write_result(ok))
    }

    /// What Brew has selected for the next shot, a `ShotSelections` JSON:
    /// call it whenever a part changes; the core freezes a copy when a shot
    /// starts, whoever started it (REVIEW-CORE H3). See
    /// `CremaCore::set_shot_selections`.
    pub fn set_shot_selections(&self, selections_json: &str) -> Result<(), String> {
        self.state().core.set_shot_selections_json(selections_json)
    }

    /// The coffee and profile of the next shot, a `ShotPair` JSON or `null`.
    /// When it changes, look its shots up (the history's `shotsBehind`) and
    /// hand them in. See `CremaCore::next_shot_pair`.
    pub fn next_shot_pair(&self) -> String {
        serde_json::to_string(&self.state().core.next_shot_pair()).unwrap_or_else(|_| "null".into())
    }

    /// The shots the history has for that pair (`BehindShots` JSON). See
    /// `CremaCore::set_shots_behind`.
    pub fn set_shots_behind(&self, pair_json: &str, shots_json: &str) -> Result<(), String> {
        self.state()
            .core
            .set_shots_behind_json(pair_json, shots_json)
    }

    /// The history changed, its `ChangeSet` JSON (none, or one that doesn't
    /// parse: anything may have): the next shot's ones it may have made wrong
    /// go at once. `true` when one went. See `CremaCore::shots_behind_changed`.
    pub fn shots_behind_changed(&self, change_json: Option<String>) -> bool {
        let change = change_json.and_then(|c| serde_json::from_str(&c).ok());
        self.state().core.shots_behind_changed(change.as_ref())
    }

    /// The shot to draw behind the graph, a `BehindShot` JSON or `null`:
    /// `setting` is `CommonSettings.graphBehind` (`off` when unset), and
    /// `shot_shown` says the graph still shows the last shot, not the ready
    /// state. See `CremaCore::graph_behind`.
    pub fn graph_behind(&self, setting: &str, shot_shown: bool) -> String {
        let state = self.state();
        let shot = state
            .core
            .graph_behind(de1_domain::GraphBehind::parse(setting), shot_shown);
        serde_json::to_string(&shot).unwrap_or_else(|_| "null".into())
    }

    /// Brew's selected recipe (`undefined` in Espresso) and the active grinder's
    /// catalogue id: call it whenever either changes. A recipe pick's grinder
    /// settings go out only while both are the pick's. See
    /// `CremaCore::set_brew_recipe`.
    pub fn set_brew_recipe(&self, recipe_id: Option<String>, grinder_model: Option<String>) {
        self.state().core.set_brew_recipe(recipe_id, grinder_model);
    }

    /// The last finished shot as a `StoredShot` JSON (or `null`), assembled by
    /// the core from its own record, the selections it froze at the shot's
    /// start and the shell's `ShotCaptureContext` JSON. Call it on
    /// `ShotCompleted`; one-shot. See `CremaCore::take_stored_shot`.
    pub fn take_stored_shot(&self, ctx_json: &str) -> Result<String, String> {
        self.state().core.take_stored_shot_json(ctx_json)
    }

    // ── Ordered local recipe capture (schema-3 authority only) ──

    pub fn recipe_attributed_active(&self) -> bool {
        let s = self.state();
        s.stashed.is_none() && s.core.recipe_attributed_active()
    }
    pub fn recipe_pending_kind(&self) -> Option<String> {
        let s = self.state();
        if s.stashed.is_some() {
            None
        } else {
            s.core.recipe_pending_kind()
        }
    }
    /// The native identity of the FIFO's head: an inbox entry with it is
    /// stored but not yet released, so it is never delivered.
    pub fn recipe_pending_head_id(&self) -> Option<String> {
        let s = self.state();
        if s.stashed.is_some() {
            None
        } else {
            s.core.recipe_pending_head_id()
        }
    }
    pub fn recipe_run_view_json(&self) -> Result<String, String> {
        self.state().core.recipe_run_view_json()
    }
    /// The recipe picked on Brew, a `RecipeDoc` JSON, or none for a profile
    /// (#1216): its hand brew sets how much the dose scale takes. Call it when
    /// the pick or the recipe changes, and once both are known at start.
    /// `shot_profiles` is `{ stepId: CremaProfile }`, what an arm would take
    /// now, sent again when one changes: a run not started follows, and this
    /// cup's dose and yield can be set before Start (#1494). A JSON
    /// [`CoreOutput`].
    pub fn set_picked_recipe(
        &self,
        doc_json: Option<String>,
        shot_profiles: Option<String>,
        now_ms: f64,
    ) -> Result<String, String> {
        self.state()
            .core
            .set_picked_recipe_json(doc_json.as_deref(), shot_profiles.as_deref(), now_ms as u64)
            .map(json)
    }
    /// What the run says to Home Assistant: a `RecipeStatus` JSON.
    pub fn recipe_status_json(&self) -> Result<String, String> {
        self.state().core.recipe_status_json()
    }
    /// The hot-water pour now running: a `WaterPourView` JSON, `null` for
    /// none. A pure read; ask after each output and on the UI's own clock.
    pub fn water_pour_view_json(&self) -> Result<String, String> {
        self.state().core.water_pour_view_json()
    }
    /// What the next Shot step of a recipe would start with now, its own
    /// profile and this cup, armed or only picked: `{ doc, shotProfiles?,
    /// defaults }` JSON in, a `RecipeShotPreview` JSON or `null` out.
    pub fn recipe_shot_preview_json(&self, request: &str) -> Result<String, String> {
        self.state().core.recipe_shot_preview_json(request)
    }
    /// The recipe picked on Brew before Start arms it, with this cup's dose:
    /// `{ doc, units?, shotProfiles? }` JSON in, a `RecipeRunView` JSON out.
    pub fn recipe_ready_view_json(&self, request: &str) -> Result<String, String> {
        self.state().core.recipe_ready_view_json(request)
    }
    /// The pick gate (recipes-unified §3.4): a `PickRequest` JSON in, a
    /// `PickVerdict` JSON out, from the core's own lock and run.
    pub fn pick_json(&self, request: &str) -> Result<String, String> {
        self.state().core.pick_json(request)
    }
    /// What selecting a bag changes, with the run this core holds (#1307): a
    /// `BagSelectInput` JSON in, a `BagSelection` JSON out.
    pub fn resolve_bag_selection_json(&self, input: &str) -> Result<String, String> {
        self.state().core.resolve_bag_selection_json(input)
    }
    /// Make a pick (X69): `{ request: PickRequest, at }` JSON in; the gate's
    /// answer and what to send out, `{ verdict, output }`. An allowed pick
    /// has ended the run it leaves; the shell makes the selection next.
    /// `{"refused": message}` when the run's End was refused: nothing changed.
    pub fn commit_pick_json(&self, request: &str) -> Result<String, String> {
        self.state().local_recipe_core()?.commit_pick_json(request)
    }
    pub fn recipe_arm_local_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_arm_local_json(request)
    }
    /// [`Self::recipe_arm_local_json`] with an expected refusal (a flow on
    /// the DE1 or a shot still settling, a recipe already running) as an
    /// ordinary result, `{"refused": message}`: it changed nothing.
    pub fn recipe_arm_local_outcome_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_arm_local_outcome_json(request)
    }
    /// Arm from MQTT or Home Assistant: arm-only (§3.8). An expected refusal
    /// is an ordinary result, `{"refused": message}`.
    pub fn recipe_arm_headless_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_arm_headless_json(request)
    }
    pub fn recipe_checkpoint_local_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_checkpoint_local_json(request)
    }
    pub fn recipe_resume_local_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_resume_local_json(request)
    }
    pub fn recipe_pending_capture(&self) -> Option<u32> {
        let s = self.state();
        if s.stashed.is_some() {
            None
        } else {
            s.core.recipe_pending_capture()
        }
    }
    pub fn recipe_take_shot_json(
        &self,
        capture_id: u32,
        ctx: &str,
    ) -> Result<Option<RecipeShotHandoff>, String> {
        Ok(self
            .state()
            .local_recipe_core()?
            .recipe_take_shot_json(capture_id, ctx)?
            .map(|inner| RecipeShotHandoff { inner }))
    }
    /// The sealed head as its durable inbox entry (`null` while none
    /// matches), without taking it.
    pub fn recipe_head_entry_json(
        &self,
        capture_id: Option<u32>,
        ctx: Option<String>,
    ) -> Result<String, String> {
        Ok(self
            .state()
            .local_recipe_core()?
            .recipe_head_entry_json(capture_id, ctx.as_deref())?
            .unwrap_or_else(|| "null".into()))
    }
    /// Release the head once its entry is stored durably.
    pub fn recipe_ack_entry_json(&self, entry_json: &str) -> Result<(), String> {
        self.state()
            .local_recipe_core()?
            .recipe_ack_entry_json(entry_json)
    }
    /// The checkpoint queued with the unowned head (`null` when none), stored
    /// with it in one write.
    pub fn recipe_head_companion_json(&self) -> Result<String, String> {
        Ok(self
            .state()
            .local_recipe_core()?
            .recipe_head_companion_json()?
            .unwrap_or_else(|| "null".into()))
    }
    /// Release the head and its companion once both are stored durably.
    pub fn recipe_ack_pair_json(
        &self,
        entry_json: &str,
        companion_json: &str,
    ) -> Result<(), String> {
        self.state()
            .local_recipe_core()?
            .recipe_ack_pair_json(entry_json, companion_json)
    }
    /// The unowned head of completion `capture_id`, as `StoredShot` JSON
    /// (`null` when it has no telemetry).
    pub fn recipe_take_unowned_json(&self, capture_id: u32, ctx: &str) -> Result<String, String> {
        Ok(self
            .state()
            .local_recipe_core()?
            .recipe_take_unowned_json(capture_id, ctx)?
            .unwrap_or_else(|| "null".into()))
    }
    /// Retire the local route (attribution with it); the count of queued
    /// completions it never took in, now dropped.
    pub fn recipe_retire_route(&self) -> Result<u32, String> {
        Ok(self.state().local_recipe_core()?.recipe_retire_route())
    }
    /// Open the write-behind route (X66), `{authority, checkpoint, at}`, once
    /// the inbox is fully written: from here taps take no history facts and
    /// every change is queued as a numbered entry.
    pub fn recipe_open_route_json(&self, request: &str) -> Result<(), String> {
        self.state()
            .local_recipe_core()?
            .recipe_open_route_json(request)
    }
    /// What to tell the person when the store has set a recipe's change aside
    /// for good (#1323), or none. `request`: `{commit, plain}`.
    pub fn recipe_refused_line(&self, request: &str) -> Result<Option<String>, String> {
        self.state()
            .local_recipe_core()?
            .recipe_refused_line(request)
    }
    /// Reopen the write-behind route after a verdict (X66 item 6), in one
    /// step and only while nothing waits in the core; false while something
    /// does.
    pub fn recipe_reopen_route_json(&self, request: &str) -> Result<bool, String> {
        self.state()
            .local_recipe_core()?
            .recipe_reopen_route_json(request)
    }
    /// Recipe changes queued in the core, not yet taken into the inbox.
    pub fn recipe_waiting(&self) -> u32 {
        let s = self.state();
        if s.stashed.is_some() {
            0
        } else {
            s.core.recipe_waiting()
        }
    }
    /// After each consumer round: whether saves keep failing, and how many
    /// changes wait (the core's and the inbox's). While failing, no recipe
    /// arms and no recipe Start goes to the machine.
    pub fn recipe_set_saves_failing(&self, failing: bool, waiting: u32) -> Result<(), String> {
        self.state()
            .local_recipe_core()?
            .recipe_set_saves_failing(failing, waiting);
        Ok(())
    }
    /// The local capture route takes ownership of every recordable completion.
    pub fn recipe_set_local_capture(&self, enabled: bool) -> Result<(), String> {
        self.state()
            .local_recipe_core()?
            .recipe_set_local_capture(enabled);
        Ok(())
    }
    pub fn recipe_take_session_json(&self, facts: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_take_session_json(facts)
    }
    /// Hand input to the run. An expected refusal is an ordinary result,
    /// `{"refused": message}`, which changed nothing; a thrown error is a
    /// failure the shell halts on.
    pub fn recipe_hand_input_outcome_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_hand_input_outcome_json(request)
    }
    pub fn recipe_runner_action_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_runner_action_json(request)
    }
    /// A run action from this app's UI, Start on a machine step included
    /// (`startMachine`, recipes-unified §3.7, #808). An expected refusal is
    /// an ordinary result, `{"refused": message}`: it changed nothing and
    /// sent nothing. A thrown error is a failure the shell halts on.
    pub fn recipe_action_outcome_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_action_outcome_json(request)
    }
    /// Set a Steam step's grams or seconds for this cup, `{facts?, at, runId,
    /// stepId, set: {"milkG": 150} | {"steamS": 25} | null}` (#1207); the
    /// answer is [`Self::recipe_action_outcome_json`]'s. An empty `runId` is
    /// the picked recipe before Start (#1494): the value waits for the arm.
    pub fn recipe_set_steam_step_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_set_steam_step_json(request)
    }
    /// The armed recipe with this cup's values in it (#1390), `{recipe}` as
    /// stored: a `QuickSaveRecipe` or `null`, the Save plan's `recipe`.
    pub fn recipe_quick_save_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_quick_save_json(request)
    }
    /// The Done card's Save (#1494), `{recipe}` as stored: a
    /// `QuickSaveRecipe` with what the cup that is Done was made with, stored
    /// and told as any (`recipe_saved_json`); or `null` for nothing to save.
    pub fn recipe_done_save_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_done_save_json(request)
    }
    /// That recipe is stored, or with `undo` the one before it is again:
    /// `{facts?, at, recipe, validation, shotProfiles, cup, undo?}`; the
    /// answer is [`Self::recipe_action_outcome_json`]'s.
    pub fn recipe_saved_json(&self, request: &str) -> Result<String, String> {
        self.state().local_recipe_core()?.recipe_saved_json(request)
    }
    /// Start on a machine step with no history facts (X62, `{at, action}`):
    /// the same answer as [`Self::recipe_action_outcome_json`]'s, so the
    /// shell needn't take its history cut for it.
    pub fn recipe_start_machine_outcome_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_start_machine_outcome_json(request)
    }
    /// Take a shot out of the live run. An expected refusal is an ordinary
    /// result, `{"refused": message}`: it changed nothing.
    pub fn recipe_detach_local_outcome_json(&self, request: &str) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_detach_local_outcome_json(request)
    }
    pub fn recipe_keep_discard_json(
        &self,
        handle: &mut RecipeShotHandoff,
        request: &str,
    ) -> Result<String, String> {
        self.state()
            .local_recipe_core()?
            .recipe_keep_discard_json(&mut handle.inner, request)
    }

    /// Discard all session state — e.g. on disconnect. Returns the teardown's
    /// `CoreOutput` JSON: a scale-timer stop when the DE1 went away mid-shot.
    pub fn reset(&self) -> String {
        json(self.state().core.reset())
    }

    /// The DE1 link dropped unexpectedly (auto-reconnect starting). Keeps the
    /// session, stops the scale's timer if a shot had it running. See
    /// [`CremaCore::de1_link_lost`].
    pub fn de1_link_lost(&self) -> String {
        json(self.state().core.de1_link_lost())
    }

    /// Slice the rolling BLE-capture buffer to JSONL covering
    /// `[from_ms, to_ms]`, with connect-phase identity entries + META
    /// prelude prepended. The shell parses the result back into its
    /// `CaptureEntry[]` for IndexedDB persistence. See
    /// [`CremaCore::capture_slice_jsonl`].
    pub fn capture_slice_jsonl(&self, from_ms: f64, to_ms: f64) -> String {
        self.state()
            .core
            .capture_slice_jsonl(from_ms as u64, to_ms as u64)
    }

    /// Drop every recorded entry — called by the shell on BLE disconnect.
    /// Distinct from [`reset`](Self::reset), which wipes the whole core.
    pub fn capture_clear(&self) {
        self.state().core.capture_clear();
    }

    /// Identify and connect a scale from its discovered GATT `service_uuids`
    /// and BLE `advertised_name`. Returns the connected scale's display label,
    /// or `undefined` if nothing matched. A distinctive discovered service wins
    /// over the name (Acaia generation, rebrand, mixed-case); pass an empty
    /// array for name-only identification.
    pub fn connect_scale(
        &self,
        advertised_name: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.state()
            .core
            .connect_scale(&advertised_name, &service_uuids)
    }

    /// Disconnect the scale: reset the core's scale slice (the identified
    /// codec + every scale-derived reading) without touching user prefs or the
    /// shot / profile config. The web shell calls this when the scale's BLE
    /// link drops (the wasm twin of the ffi `disconnect_scale`, AND4 follow-up).
    /// See `de1_app::CremaCore::disconnect_scale`.
    pub fn disconnect_scale(&self) {
        self.state().core.disconnect_scale();
    }

    /// The cup scale's link dropped and is being recovered with the same
    /// scale identified: call it before the next link's readings. See
    /// `de1_app::CremaCore::scale_link_lost`.
    pub fn scale_link_lost(&self) {
        self.state().core.scale_link_lost();
    }

    /// The cup scale can be written to again after
    /// [`scale_link_lost`](Self::scale_link_lost).
    pub fn scale_link_ready(&self) {
        self.state().core.scale_link_ready();
    }

    /// [`scale_link_lost`](Self::scale_link_lost) for the dose scale.
    pub fn dose_scale_link_lost(&self) {
        self.state().core.dose_scale_link_lost();
    }

    /// The dose scale can be written to (again) after
    /// [`dose_scale_link_lost`](Self::dose_scale_link_lost).
    pub fn dose_scale_link_ready(&self) {
        self.state().core.dose_scale_link_ready();
    }

    /// Identify and connect a grinder from its BLE `advertised_name` and
    /// discovered GATT `service_uuids`. Returns its model id, or `undefined`
    /// if nothing matched. A second connect replaces the first. See
    /// `de1_app::CremaCore::connect_grinder`.
    pub fn connect_grinder(
        &self,
        advertised_name: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.state()
            .core
            .connect_grinder(&advertised_name, &service_uuids)
    }

    /// The shell subscribed to the grinder's notify characteristic: returns a
    /// `CoreOutput` JSON whose `WriteGrinder` commands (the handshake) go out
    /// in order. `max_packet` is `min(MTU - 3, 512)`, or 20 when unknown (Web
    /// Bluetooth can't tell). See `CremaCore::grinder_subscribed`.
    pub fn grinder_subscribed(&self, max_packet: u32, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .grinder_subscribed(max_packet, now_ms as u64),
        )
    }

    /// The grinder link dropped or the user disconnected: drop its driver.
    /// Returns a `CoreOutput` JSON that may carry a `GrindCompleted` for a
    /// grind the drop cut off. See `CremaCore::disconnect_grinder`.
    pub fn disconnect_grinder(&self) -> String {
        json(self.state().core.disconnect_grinder())
    }

    /// The connected grinder's GATT UUIDs, a `GrinderUuids` JSON, or
    /// `undefined` with no grinder.
    pub fn grinder_uuids(&self) -> Option<String> {
        self.state()
            .core
            .grinder_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// What the connected grinder reports and accepts, a
    /// `GrinderCapabilities` JSON, or `undefined` with no grinder.
    pub fn grinder_capabilities(&self) -> Option<String> {
        self.state()
            .core
            .grinder_capabilities()
            .and_then(|caps| serde_json::to_string(&caps).ok())
    }

    /// The grinder record the connected grinder is linked to (the shell's
    /// per-device link; `None` unlinks). Returns a `CoreOutput` JSON (follow
    /// mode may change). See `CremaCore::set_grinder_link`.
    pub fn set_grinder_link(&self, grinder_id: Option<String>) -> String {
        json(self.state().core.set_grinder_link(grinder_id))
    }

    /// "Pause following" for this session, or resume. Returns a `CoreOutput`
    /// JSON. See `CremaCore::set_grinder_follow_paused`.
    pub fn set_grinder_follow_paused(&self, paused: bool) -> String {
        json(self.state().core.set_grinder_follow_paused(paused))
    }

    /// Follow mode now, a `GrinderFollowView` JSON. See
    /// `CremaCore::grinder_follow`.
    pub fn grinder_follow(&self) -> String {
        serde_json::to_string(&self.state().core.grinder_follow()).unwrap_or_default()
    }

    /// The grinder record whose grind the collar sets now (a bag pick's and a
    /// grinder switch's `followedGrinderId`), or `None`. See
    /// `CremaCore::followed_grinder_id`.
    pub fn followed_grinder_id(&self) -> Option<String> {
        self.state().core.followed_grinder_id()
    }

    /// The shell wrote one `WriteGrinder` frame at `now_ms`: a request's
    /// reply deadline runs from its last frame written. See
    /// `CremaCore::grinder_frame_written`.
    pub fn grinder_frame_written(&self, now_ms: f64) {
        self.state().core.grinder_frame_written(now_ms as u64);
    }

    /// The Devices › Grinder Off switch for automatic grinder settings
    /// (grind-by-weight GW2, A16). The core starts off: pass the stored
    /// setting (on by default) at start. Returns a `CoreOutput` JSON. See
    /// `CremaCore::set_grinder_apply_enabled`.
    pub fn set_grinder_apply_enabled(&self, enabled: bool) -> String {
        json(self.state().core.set_grinder_apply_enabled(enabled))
    }

    /// A bag pick's grinder settings (`BagSelection.grinderApply`, a
    /// `GrinderApplyTarget` JSON), sent automatically once every hold has
    /// cleared. Returns a `CoreOutput` JSON. See `CremaCore::grinder_apply`.
    ///
    /// # Errors
    /// Throws on a malformed target.
    pub fn grinder_apply(&self, target_json: &str, now_ms: f64) -> Result<String, String> {
        let out = self
            .state()
            .core
            .grinder_apply_json(target_json, now_ms as u64)?;
        Ok(json(out))
    }

    /// A recipe pick's one submission for the grinder: the
    /// `recipe_grinder_apply` call's answer (a `RecipeGrinderPick` JSON), for
    /// every recipe pick. Returns a `CoreOutput` JSON. See
    /// `CremaCore::grinder_pick_recipe`.
    ///
    /// # Errors
    /// Throws on a malformed pick.
    pub fn grinder_pick_recipe(&self, pick_json: &str, now_ms: f64) -> Result<String, String> {
        let out = self
            .state()
            .core
            .grinder_pick_recipe_json(pick_json, now_ms as u64)?;
        Ok(json(out))
    }

    /// The grind chip's Undo of the last grinder apply. Returns a
    /// `CoreOutput` JSON. See `CremaCore::grinder_apply_undo`.
    pub fn grinder_apply_undo(&self, now_ms: f64) -> String {
        json(self.state().core.grinder_apply_undo(now_ms as u64))
    }

    /// The shell held back a grinder setting write whole. Returns a
    /// `CoreOutput` JSON. See `CremaCore::grinder_write_withheld`.
    pub fn grinder_write_withheld(&self) -> String {
        json(self.state().core.grinder_write_withheld())
    }

    /// What the connected grinder is set to now, for Brew's Save: a
    /// `GrinderSyncSettings` JSON, or `undefined`. See
    /// `CremaCore::grinder_live_settings`.
    pub fn grinder_live_settings(&self) -> Option<String> {
        self.state()
            .core
            .grinder_live_settings()
            .and_then(|s| serde_json::to_string(&s).ok())
    }

    /// The shell discarded shot `shot_id` (an aborted pull, a cleaning run):
    /// the grind it claimed goes back for the next shot. See
    /// `CremaCore::release_shot_grind`.
    pub fn release_shot_grind(&self, shot_id: String) {
        self.state().core.release_shot_grind(&shot_id);
    }

    /// The shell kept shot `shot_id` after all (a discard's Undo): it claims
    /// its grind again. See `CremaCore::claim_shot_grind`.
    pub fn claim_shot_grind(&self, shot_id: String) {
        self.state().core.claim_shot_grind(&shot_id);
    }

    // ── The dose scale (#664) ───────────────────────────────────────────

    /// Connect the dose scale: identify it into the dose slot. Its label,
    /// or `None` for an unknown scale. See
    /// [`CremaCore::connect_dose_scale`].
    pub fn connect_dose_scale(
        &self,
        advertised_name: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.state()
            .core
            .connect_dose_scale(&advertised_name, &service_uuids)
    }

    /// The dose scale's link dropped: the follow goes `Stale`, the capture
    /// stays. A JSON [`CoreOutput`]. See
    /// [`CremaCore::disconnect_dose_scale`].
    pub fn disconnect_dose_scale(&self) -> String {
        json(self.state().core.disconnect_dose_scale())
    }

    /// Tare the dose scale. A JSON [`CoreOutput`].
    pub fn tare_dose_scale(&self) -> String {
        json(self.state().core.tare_dose_scale())
    }

    /// The container library (#669), a `Container[]` JSON: recognition
    /// matches against it. Call it whenever the library changes. A JSON
    /// [`CoreOutput`].
    ///
    /// # Errors
    /// Throws on a malformed library.
    pub fn set_containers(&self, containers_json: &str) -> Result<String, String> {
        Ok(json(
            self.state().core.set_containers_json(containers_json)?,
        ))
    }

    /// Pick the vessel on `role`'s scale (`"cup"` / `"dose"`) by hand, or
    /// none with `undefined` (#669). A JSON [`CoreOutput`].
    ///
    /// # Errors
    /// Throws on an unknown role.
    pub fn pick_container(
        &self,
        role: &str,
        container_id: Option<String>,
    ) -> Result<String, String> {
        let role = scale_role(role)?;
        Ok(json(
            self.state()
                .core
                .pick_container(role, container_id.as_deref()),
        ))
    }

    /// Connect a BLE milk thermometer (#852) from its discovered GATT
    /// `service_uuids`. Returns its model id, or `undefined` when none is known.
    /// `device_id` is the shell's stable id for it: its learned lead is kept
    /// under it. A second connect replaces the first. See
    /// `CremaCore::connect_thermometer`.
    pub fn connect_thermometer(
        &self,
        device_id: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.state()
            .core
            .connect_thermometer(&device_id, &service_uuids)
    }

    /// The shell subscribed to the thermometer's notify characteristic: its
    /// first-reading deadline runs from here. Feed each notification as
    /// `NotificationSource::ThermometerNotify`.
    pub fn thermometer_subscribed(&self, now_ms: f64) {
        self.state().core.thermometer_subscribed(now_ms as u64);
    }

    /// The thermometer link dropped or the user disconnected it. A running
    /// probe stop disarms; steam stops on its timer. A JSON [`CoreOutput`].
    pub fn disconnect_thermometer(&self) -> String {
        json(self.state().core.disconnect_thermometer())
    }

    /// The connected thermometer's GATT UUIDs, a `ThermometerUuids` JSON, or
    /// `undefined` with none.
    pub fn thermometer_uuids(&self) -> Option<String> {
        self.state()
            .core
            .thermometer_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// Set the Steam card's "Stop at", °C; `undefined` turns the probe stop off. A
    /// JSON [`CoreOutput`]. See `CremaCore::set_milk_stop_target`.
    pub fn set_milk_stop_target(&self, target_c: Option<f32>) -> String {
        json(self.state().core.set_milk_stop_target(target_c))
    }

    /// The milk probe now, a `MilkProbeView` JSON; changes arrive as
    /// `MilkProbe` events. A hub relays it to its remotes.
    pub fn milk_probe_view_json(&self) -> String {
        self.state().core.milk_probe_view_json()
    }

    /// Every thermometer's learned lead, one document to save whole on each
    /// `MilkLeadChanged` (device-local).
    pub fn milk_lead_json(&self) -> String {
        self.state().core.milk_lead_json()
    }

    /// Load the saved `milk_lead_json` document at start-up.
    pub fn load_milk_lead_json(&self, json: Option<String>) {
        self.state().core.load_milk_lead_json(json.as_deref());
    }

    /// The user typed a steam time (#847): it wins over a time set from
    /// milk weight, on the idle rule. A JSON [`CoreOutput`]. See
    /// `CremaCore::set_steam_time`.
    pub fn set_steam_time(&self, seconds: f32) -> String {
        json(self.state().core.set_steam_time(seconds))
    }

    /// The shell's outcome for one `De1ShotSettingsWhenIdle` write (`data`
    /// as the core emitted it, `delivered` = it reached the DE1; false when
    /// its idle guard held it), #847. A JSON [`CoreOutput`].
    /// See `CremaCore::shot_settings_write_result`.
    pub fn shot_settings_write_result(&self, token: &str, delivered: bool) -> String {
        json(
            self.state()
                .core
                .shot_settings_write_result(token, delivered),
        )
    }

    /// The same for a write that failed or timed out: the DE1 may hold it
    /// (#1095). A JSON [`CoreOutput`].
    /// See `CremaCore::shot_settings_write_unknown`.
    pub fn shot_settings_write_unknown(&self, token: &str) -> String {
        json(self.state().core.shot_settings_write_unknown(token))
    }

    /// The DE1 this link is to: the shell's own id for it, the same on every
    /// connect to that machine. Call it on each connect, before the sweep. A
    /// DE1 with no readable serial keeps its steam calibration and stops
    /// under it (#1095).
    /// See `CremaCore::set_de1_link_id`.
    pub fn set_de1_link_id(&self, id: &str) {
        self.state().core.set_de1_link_id(id);
    }

    /// Turn "Steam from milk weight" on or off (#847; on by default, inert
    /// without a calibration). A JSON [`CoreOutput`].
    pub fn set_steam_from_milk(&self, enabled: bool) -> String {
        json(self.state().core.set_steam_from_milk(enabled))
    }

    /// Turn "Learn from my stops" on or off (#848, A10; off by default).
    /// See `CremaCore::set_steam_learn_from_stops`.
    pub fn set_steam_learn_from_stops(&self, enabled: bool) {
        self.state().core.set_steam_learn_from_stops(enabled);
    }

    /// The Steam card's "from milk weight" state now, a `SteamMilkView` JSON
    /// (#847); changes arrive as `SteamFromMilk` events.
    pub fn steam_from_milk_view_json(&self) -> String {
        self.state().core.steam_from_milk_view_json()
    }

    /// −5 s on the running Steam card (#848): a stop request, never a timer
    /// write. Does nothing unless `running.canStopSooner`. A JSON
    /// [`CoreOutput`]. See `CremaCore::steam_stop_sooner`.
    pub fn steam_stop_sooner(&self) -> String {
        json(self.state().core.steam_stop_sooner())
    }

    /// "Top up 5 s" (#848): the next steam runs 5 s, then the user's time is
    /// back. Does nothing unless `topUp` is `offered`. A JSON [`CoreOutput`].
    /// See `CremaCore::steam_top_up`.
    pub fn steam_top_up(&self) -> String {
        json(self.state().core.steam_top_up())
    }

    /// The steam calibration sheet opened (`true`) or closed, whichever way
    /// (#848): the DE1's timer is at 120 s while it is open. A JSON
    /// [`CoreOutput`]. See `CremaCore::set_steam_calibrating`.
    pub fn set_steam_calibrating(&self, open: bool) -> String {
        json(self.state().core.set_steam_calibrating(open))
    }

    /// The seconds `milk_g` grams would steam for with this `CalibrationPoint`
    /// JSON saved (#848), or none when it gives no time.
    /// See `CremaCore::steam_calibration_preview`.
    pub fn steam_calibration_preview(&self, point_json: &str, milk_g: f32) -> Option<f32> {
        self.state()
            .live_core()
            .steam_calibration_preview_json(point_json, milk_g)
    }

    /// What a recipe's Steam step (as stored, JSON) would steam for on this
    /// DE1 with no milk weighed yet (#856): a `SteamStepTime` as JSON, or
    /// none for another kind of step. See `CremaCore::steam_step_preview`.
    pub fn steam_step_preview(&self, step_json: &str) -> Option<String> {
        self.state().live_core().steam_step_preview_json(step_json)
    }

    /// Every DE1's steam calibration and stop records (#847) as a JSON
    /// blob: the shell saves it on each `SteamCalibrationChanged`
    /// (device-local, never in a backup) and re-seeds it at startup via
    /// [`load_steam_calibration_json`](Self::load_steam_calibration_json).
    /// Always the live core's: a replay's shadow core holds none.
    pub fn steam_calibration_json(&self) -> String {
        self.state().live_core().steam_calibration_json()
    }

    /// Seed the steam calibration from its persisted blob (`undefined` when
    /// nothing is stored); an unparsable blob loads empty. A JSON
    /// [`CoreOutput`].
    pub fn load_steam_calibration_json(&self, json_blob: Option<String>) -> String {
        json(
            self.state()
                .live_core()
                .load_steam_calibration_json(json_blob.as_deref()),
        )
    }

    /// The connected DE1's steam calibration, a `SteamCalibration` JSON
    /// (empty before its serial is read).
    pub fn steam_calibration_points_json(&self) -> String {
        self.state().live_core().steam_calibration_points_json()
    }

    /// The connected DE1's calibrated flows, each with its points and the time
    /// `milk_g` grams steam for there, and how many stops are recorded
    /// (#848): a `SteamCalibrationSummary` JSON for Settings. Read it again
    /// after a point is added or removed, and on `SteamCalibrationChanged`
    /// and `SteamStopRecorded`.
    pub fn steam_calibration_summary_json(&self, milk_g: Option<f32>) -> String {
        self.state()
            .live_core()
            .steam_calibration_summary_json(milk_g)
    }

    /// Add a `CalibrationPoint` JSON to the connected DE1's steam
    /// calibration (#847). A JSON [`CoreOutput`].
    ///
    /// # Errors
    /// Throws on a malformed or refused point.
    pub fn add_steam_calibration_point(&self, point_json: &str) -> Result<String, String> {
        Ok(json(
            self.state()
                .live_core()
                .add_steam_calibration_point_json(point_json)?,
        ))
    }

    /// Remove the connected DE1's steam calibration points made at `at_ms`
    /// (#847). A JSON [`CoreOutput`].
    pub fn remove_steam_calibration_point(&self, at_ms: i64) -> String {
        json(
            self.state()
                .live_core()
                .remove_steam_calibration_point(at_ms),
        )
    }

    /// The container active on `role`'s scale (`"cup"` / `"dose"`), or
    /// `undefined` (#925): read it after `disconnect_scale` or
    /// `swap_scale_roles`, which return no events.
    ///
    /// # Errors
    /// Throws on an unknown role.
    pub fn active_vessel(&self, role: &str) -> Result<Option<String>, String> {
        let role = scale_role(role)?;
        Ok(self.state().core.active_vessel(role))
    }

    /// The steady weight on `role`'s scale (`"cup"` / `"dose"`), raw grams, or
    /// `undefined` while it moves (#670): the Containers sheet's empty weight.
    ///
    /// # Errors
    /// Throws on an unknown role.
    pub fn steady_weight_g(&self, role: &str) -> Result<Option<f32>, String> {
        let role = scale_role(role)?;
        Ok(self.state().core.steady_weight_g(role))
    }

    /// Take the cup scale's steady weight as this cup's dose (#665's
    /// one-scale offer); a no-op when the offer no longer holds. A JSON
    /// [`CoreOutput`].
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn use_cup_weight_as_dose(&self, now_ms: f64, wall_ms: f64) -> String {
        json(
            self.state()
                .core
                .use_cup_weight_as_dose_json(now_ms as u64, wall_ms as u64),
        )
    }

    /// The dose scale's UUIDs (a `ScaleUuids` JSON), or `None`.
    pub fn dose_scale_uuids(&self) -> Option<String> {
        self.state()
            .core
            .dose_scale_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// The dose scale's capabilities (a `ScaleCapabilities` JSON), or `None`.
    pub fn dose_scale_capabilities(&self) -> Option<String> {
        self.state()
            .core
            .dose_scale_capabilities()
            .and_then(|caps| serde_json::to_string(&caps).ok())
    }

    /// Beep the dose scale. A JSON [`CoreOutput`].
    pub fn dose_scale_beep(&self) -> Result<String, String> {
        self.state()
            .core
            .dose_scale_beep()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Power the dose scale off. A JSON [`CoreOutput`].
    pub fn power_off_dose_scale(&self) -> Result<String, String> {
        self.state()
            .core
            .power_off_dose_scale()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Keep the dose scale awake. A JSON [`CoreOutput`].
    pub fn dose_scale_heartbeat(&self) -> Result<String, String> {
        self.state()
            .core
            .dose_scale_heartbeat()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// How a dose-scale write went. A JSON [`CoreOutput`] that may carry
    /// `DoseScaleLinkDead`.
    pub fn on_dose_scale_write_result(&self, ok: bool) -> String {
        json(self.state().core.on_dose_scale_write_result(ok))
    }

    /// Pause (or resume) the dose follow for this session. A JSON
    /// [`CoreOutput`].
    pub fn set_dose_follow_paused(&self, paused: bool) -> String {
        json(self.state().core.set_dose_follow_paused(paused))
    }

    /// "Fill Brew's dose" on or off. A JSON [`CoreOutput`].
    pub fn set_dose_fill_enabled(&self, enabled: bool) -> String {
        json(self.state().core.set_dose_fill_enabled(enabled))
    }

    /// "Avoid Auto when dosing" on or off. A JSON [`CoreOutput`].
    pub fn set_dose_avoid_auto_enabled(&self, enabled: bool) -> String {
        json(self.state().core.set_dose_avoid_auto_enabled(enabled))
    }

    /// "Tare a dosing cup" on or off.
    pub fn set_dose_cup_tare_enabled(&self, enabled: bool) {
        self.state().core.set_dose_cup_tare_enabled(enabled);
    }

    /// The dose follow now, a `DoseFollowView` JSON.
    pub fn dose_follow(&self) -> String {
        serde_json::to_string(&self.state().core.dose_follow()).unwrap_or_default()
    }

    /// Brew's one weight tile with two scales at `now_ms` (#666, display
    /// only), a `WeightChipView` JSON. `asks_tare`: Brew says "Lift the cup
    /// or tare to start on the pour". `relayed_dose_status`: on a remote,
    /// the hub's relayed follow status (`"Stale"`); `None` reads this core's
    /// own. See `CremaCore::weight_chip`.
    ///
    /// # Errors
    /// Throws on an unknown status name.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn weight_chip(
        &self,
        now_ms: f64,
        recipe_run: bool,
        asks_tare: bool,
        relayed_dose_status: Option<String>,
    ) -> Result<String, String> {
        let relayed = match relayed_dose_status {
            Some(name) => Some(
                de1_app::DoseFollowStatus::from_name(&name)
                    .ok_or_else(|| format!("unknown dose follow status '{name}'"))?,
            ),
            None => None,
        };
        serde_json::to_string(&self.state().core.weight_chip(
            now_ms.max(0.0) as u64,
            recipe_run,
            asks_tare,
            relayed,
        ))
        .map_err(|e| e.to_string())
    }

    /// Swap the cup and dose roles: `false` while a shot runs; otherwise
    /// both slots disconnect for the shell to reconnect.
    pub fn swap_scale_roles(&self) -> bool {
        self.state().core.swap_scale_roles()
    }

    /// The shell discarded shot `shot_id` (with `release_shot_grind`): the
    /// dose capture it claimed is unused again. A JSON [`CoreOutput`].
    pub fn release_shot_dose(&self, shot_id: String, now_ms: u64) -> String {
        json(self.state().core.release_shot_dose(&shot_id, now_ms))
    }

    /// The shell's wall clock (`wall_ms`, Unix ms) at core time `now_ms`,
    /// for a capture's time. Call it with each tick.
    pub fn set_wall_clock(&self, now_ms: u64, wall_ms: u64) {
        self.state().core.set_wall_clock(now_ms, wall_ms);
    }

    /// A scale's beeper volume for `role` (`"cup"` / `"dose"`). A JSON
    /// [`CoreOutput`].
    pub fn set_scale_volume_for(&self, role: String, level: u8) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(self.state().core.set_scale_volume_for(role, level)))
    }

    /// A scale's auto-standby for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_standby_for(&self, role: String, minutes: u8) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(self.state().core.set_scale_standby_for(role, minutes)))
    }

    /// A scale's flow smoothing for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_flow_smoothing_for(
        &self,
        role: String,
        enabled: bool,
    ) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(
            self.state()
                .core
                .set_scale_flow_smoothing_for(role, enabled),
        ))
    }

    /// A scale's display mode for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_mode_for(&self, role: String, mode_id: u8) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(self.state().core.set_scale_mode_for(role, mode_id)))
    }

    /// A scale's anti-mistouch for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_anti_mistouch_for(
        &self,
        role: String,
        enabled: bool,
    ) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(
            self.state().core.set_scale_anti_mistouch_for(role, enabled),
        ))
    }

    /// A scale's power-on press for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_power_on_for(&self, role: String, id: u8) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(self.state().core.set_scale_power_on_for(role, id)))
    }

    /// A scale's offered mode `id`, on or off, for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_mode_offered_for(
        &self,
        role: String,
        id: u8,
        offered: bool,
    ) -> Result<String, String> {
        let role = scale_role(&role)?;
        Ok(json(
            self.state()
                .core
                .set_scale_mode_offered_for(role, id, offered),
        ))
    }

    /// The last 20 completed grinds and purges, oldest first, as a
    /// `GrindSession[]` JSON. In memory only.
    pub fn recent_grinds(&self) -> String {
        serde_json::to_string(self.state().core.recent_grinds()).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Whether a user Disconnect should ask first: the machine is pouring and
    /// Crema's stops need this link (#320). See
    /// `CremaCore::disconnect_needs_confirm`.
    pub fn disconnect_needs_confirm(&self) -> bool {
        self.state().core.disconnect_needs_confirm()
    }

    /// Set the low-water warning threshold, ml (`undefined` = the 110 ml
    /// default, `0` = off); re-arms the warning. See
    /// `CremaCore::set_water_warn_ml`.
    pub fn set_water_warn_ml(&self, warn_ml: Option<f32>) {
        self.state().core.set_water_warn_ml(warn_ml);
    }

    /// Latch every settings-driven core input from a `CommonSettings` JSON
    /// (read through `sanitize_common_settings`, so a partial or bad blob
    /// still applies). See `CremaCore::apply_common_settings`.
    #[wasm_bindgen(js_name = applyCommonSettings)]
    pub fn apply_common_settings(&self, settings_json: &str) {
        let blob = serde_json::from_str(settings_json).unwrap_or(serde_json::Value::Null);
        let settings = de1_domain::app_settings::sanitize_common_settings(&blob);
        self.state().core.apply_common_settings(&settings);
    }

    /// Enable or disable auto-tare on shot start.
    pub fn set_auto_tare(&self, enabled: bool) {
        self.state().core.set_auto_tare(enabled);
    }

    /// Say whether the shots to come ran behind the first-step guard: a
    /// replay's capture's `firstStepGuard`, false when it has none. Call it
    /// after `begin_replay`, before the samples. See
    /// [`CremaCore::set_first_step_guard`](de1_app::CremaCore::set_first_step_guard).
    pub fn set_first_step_guard(&self, on: bool) {
        self.state().core.set_first_step_guard(Some(on));
    }

    /// Enable or disable stop-at-weight (SAW).
    pub fn set_stop_on_weight(&self, enabled: bool) {
        self.state().core.set_stop_on_weight(enabled);
    }

    /// Per-shot kill switch for the weight target. Independent of
    /// `set_stop_on_weight`; either flag suppresses arming.
    /// What will end the shot — the live armed targets while one is running,
    /// otherwise what WOULD arm if a shot started now. JSON:
    /// `{"armed":bool,"weight":g,"volume":ml,"maxTime":s}`. See
    /// `CremaCore::stop_targets_projection` (geota/crema#56).
    #[wasm_bindgen]
    pub fn stop_targets_projection(&self) -> String {
        self.state().core.stop_targets_projection_json()
    }

    pub fn set_weight_target_disabled(&self, disabled: bool) {
        self.state().core.set_weight_target_disabled(disabled);
    }

    /// Opt-in: arm the profile's volume limit (stop-at-volume) even while a
    /// scale is registered. Default off — volume is a no-scale fallback,
    /// never a competitor to stop-at-weight.
    pub fn set_volume_stop_with_scale(&self, enabled: bool) {
        self.state().core.set_volume_stop_with_scale(enabled);
    }

    /// Opt-in: with no scale connected, stop at the weight target on the cup
    /// weight estimated from the DE1's flow. Default off.
    pub fn set_flow_estimate_stop(&self, enabled: bool) {
        self.state().core.set_flow_estimate_stop(enabled);
    }

    /// "Hot water after the shot" (#864): a recipe's hot water right after its
    /// shot starts by itself. Default off. The core decides which
    /// machines and builds may have it.
    pub fn set_water_follow(&self, on: bool) {
        self.state().core.set_water_follow(on);
    }

    /// The setting's row for the DE1 connected now: a JSON
    /// `WaterFollowSetting`. Read it again on `WaterFollowChanged`.
    pub fn water_follow_setting_json(&self) -> Result<String, String> {
        self.state().core.water_follow_setting_json()
    }

    /// The learned SAW drip model as a JSON blob — the shell persists it
    /// in localStorage and re-seeds it at startup via
    /// [`load_saw_model_json`](Self::load_saw_model_json). Always the live
    /// core's: during a replay the shadow core's model is empty, and saving
    /// it would erase the stored one (#697).
    pub fn saw_model_json(&self) -> String {
        self.state().live_core().saw_model_json()
    }

    /// Seed the learned SAW drip model from its persisted blob (`None` when
    /// nothing is stored) and return a JSON `SawModelLoad` —
    /// `{"type":"Absent"}`, `{"type":"Loaded"}` or
    /// `{"type":"Corrupt","content":{"raw":…,"error":…}}`. On `Corrupt`
    /// the model starts fresh and the shell must quarantine `raw` before its
    /// next save (Decenza 95146a0c). See `de1_domain::saw_learning`.
    pub fn load_saw_model_json(&self, json: Option<String>) -> String {
        let outcome = self
            .state()
            .live_core()
            .load_saw_model_json(json.as_deref());
        serde_json::to_string(&outcome).unwrap_or_else(|_| r#"{"type":"Absent"}"#.to_owned())
    }

    /// The learned warm-ups (#671) as a JSON blob, per machine — the shell
    /// saves it on each `WarmupModelChanged` (device-local, never in a
    /// backup) and re-seeds it at startup via
    /// [`load_warmup_model_json`](Self::load_warmup_model_json). Always the
    /// live core's: a replay's shadow core holds none.
    pub fn warmup_model_json(&self) -> String {
        self.state().live_core().warmup_model_json()
    }

    /// Seed the learned warm-ups from their persisted blob (`None` when
    /// nothing is stored); an unparsable blob loads empty.
    pub fn load_warmup_model_json(&self, json: Option<String>) {
        self.state()
            .live_core()
            .load_warmup_model_json(json.as_deref());
    }

    /// Set (`Some`) or clear (`undefined`, ↺) one of this cup's values
    /// (#659): `field` is `"dose"`, `"yield"`, `"ratio"`, `"brewTemp"` or
    /// `"preinf"`. One value at a time, normalised against the desired
    /// profile; the desired profile and the stop targets follow. Returns a
    /// `CoreOutput` JSON string.
    /// `wall_ms` is the wall clock (Unix ms), persisted with the cup.
    pub fn set_cup_value(
        &self,
        field: String,
        value: Option<f32>,
        now_ms: f64,
        wall_ms: f64,
    ) -> String {
        json(
            self.state()
                .core
                .set_cup_value_json(&field, value, now_ms as u64, wall_ms as u64),
        )
    }

    /// The `g | 1:x` toggle (#662): this cup's yield in `mode` (`"grams"`
    /// or `"ratio"`), keeping the number. `defaults_json` is a
    /// `BrewDefaults`. Returns a `CoreOutput` JSON string.
    pub fn set_cup_yield_mode(
        &self,
        mode: String,
        defaults_json: String,
        now_ms: f64,
        wall_ms: f64,
    ) -> String {
        json(self.state().core.set_cup_yield_mode_json(
            &mode,
            &defaults_json,
            now_ms as u64,
            wall_ms as u64,
        ))
    }

    /// Type this cup's dose for the picked recipe's hand brew (#1215):
    /// `{ recipeId, g?, keepWater? }` JSON in; no `g` ends it. Returns a
    /// `CoreOutput` JSON string, or the words why it can't.
    pub fn set_brew_dose(
        &self,
        request: &str,
        now_ms: f64,
        wall_ms: f64,
    ) -> Result<String, String> {
        self.state()
            .core
            .set_brew_dose_json(request, now_ms as u64, wall_ms as u64)
            .map(json)
    }

    /// Set the dose or yield of the one Shot step of the recipe on Brew for
    /// this cup (#1494), armed or only picked: `{ recipeId, stepId, field,
    /// value }` JSON (no `value`: ↺), or `{ recipeId, stepId, keepYield }`.
    /// Returns a `CoreOutput` JSON string, or the words why it can't.
    pub fn set_recipe_shot(
        &self,
        request: &str,
        now_ms: f64,
        wall_ms: f64,
    ) -> Result<String, String> {
        self.state()
            .core
            .set_recipe_shot_json(request, now_ms as u64, wall_ms as u64)
            .map(json)
    }

    /// Why `set_cup_value`, `adjust_cup` and `reset_cup` leave this cup's shot
    /// as it is now (a recipe's shot was started), in words; none when they
    /// change it.
    pub fn cup_change_refusal(&self) -> Option<String> {
        self.state().core.cup_change_refusal()
    }

    /// This cup's values are a recipe's one shot's, not a profile's: its Undo
    /// is `undo_cup_end` alone, never a value set back.
    pub fn cup_is_recipes(&self) -> bool {
        self.state().core.cup_is_recipes()
    }

    /// Why `undo_cup_end` would bring nothing back now: a `CupUndoRefusal`
    /// JSON, or `null` when it would bring back all of it.
    pub fn cup_undo_refusal_json(&self, now_ms: f64) -> String {
        self.state().core.cup_undo_refusal_json(now_ms as u64)
    }

    /// An editor of the recipe's values was opened (#1494): hot water that
    /// would start by itself now waits for a Start. A `CoreOutput` JSON.
    pub fn recipe_editor_opened(&self, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .recipe_editor_opened(std::time::Duration::from_millis(now_ms as u64)),
        )
    }

    /// The dose scale weighed `g` grams for this cup (#664 calls it).
    /// Returns a `CoreOutput` JSON string.
    /// `wall_ms` is the wall clock (Unix ms), persisted with the reading.
    pub fn set_cup_dose_reading(&self, g: f32, now_ms: f64, wall_ms: f64) -> String {
        json(self.state().core.set_cup_dose_reading(
            g,
            std::time::Duration::from_millis(now_ms as u64),
            wall_ms as u64,
        ))
    }

    /// Reset all of this cup's changes (`CupEnded`, reason `reset`).
    /// Returns a `CoreOutput` JSON string.
    pub fn reset_cup(&self, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .reset_cup(std::time::Duration::from_millis(now_ms as u64)),
        )
    }

    /// Save wrote this cup's changes: end the cup (`CupEnded`, reason
    /// `saved`) and make `saved_profile_json` (the profile as written;
    /// `undefined` = the desired one) the desired profile, in one step. Call
    /// after the write, instead of re-sending the profile. Returns a
    /// `CoreOutput` JSON string.
    pub fn cup_saved(&self, saved_profile_json: Option<String>, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .cup_saved_json(saved_profile_json.as_deref(), now_ms as u64),
        )
    }

    /// Restore the set the last `CupEnded` cleared. Returns a `CoreOutput`
    /// JSON string.
    pub fn undo_cup_end(&self, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .undo_cup_end(std::time::Duration::from_millis(now_ms as u64)),
        )
    }

    /// This cup as a JSON `CupState`, saved on each `CupChanged` (persisted
    /// until the cup ends).
    pub fn cup_json(&self) -> String {
        self.state().core.cup_json()
    }

    /// The next cup's values with their sources (#662), as a JSON
    /// `ResolvedCup`, over the desired profile, this cup and the app
    /// defaults in `defaults_json` (a `BrewDefaults`). What the shell shows.
    ///
    /// # Errors
    /// Throws on malformed defaults.
    pub fn resolved_cup_json(&self, defaults_json: &str) -> Result<String, String> {
        self.state().core.resolved_cup_json(defaults_json)
    }

    /// The "This cup" chip, its list and Brew's ready-card lines for the
    /// next cup (#662): a `CupViewRequest` JSON in, a `CupView` out.
    ///
    /// # Errors
    /// Throws on a malformed request.
    pub fn cup_view(&self, request_json: &str) -> Result<String, String> {
        self.state().core.cup_view_json(request_json)
    }

    /// Seed this cup from its persisted blob (`undefined` when nothing is
    /// stored); an unparsable blob starts an empty cup. Returns a
    /// `CoreOutput` JSON string (the desired profile follows).
    pub fn load_cup_json(&self, json_blob: Option<String>, now_ms: f64) -> String {
        json(self.state().core.load_cup_json(
            json_blob.as_deref(),
            std::time::Duration::from_millis(now_ms as u64),
        ))
    }

    /// The time to ready last emitted, as a JSON `TimeToReadyView`.
    pub fn time_to_ready_json(&self) -> String {
        serde_json::to_string(&self.state().core.time_to_ready())
            .unwrap_or_else(|_| "{}".to_owned())
    }

    /// The flow-calibration ledger (#673) as a JSON blob — the shell
    /// persists it after each `ShotCompleted`, carries it in backups and
    /// re-seeds it at startup via
    /// [`load_flow_calibration_json`](Self::load_flow_calibration_json).
    /// See `de1_domain::flow_calibration`. Always the live core's: during a
    /// replay the shadow core's ledger is empty, and saving it would erase
    /// the stored one.
    pub fn flow_calibration_json(&self) -> String {
        self.state().live_core().flow_calibration_json()
    }

    /// Seed the flow-calibration ledger from its persisted blob (`None` when
    /// nothing is stored) and return a JSON `SawModelLoad`, as
    /// [`load_saw_model_json`](Self::load_saw_model_json) does.
    pub fn load_flow_calibration_json(&self, json: Option<String>) -> String {
        let outcome = self
            .state()
            .live_core()
            .load_flow_calibration_json(json.as_deref());
        serde_json::to_string(&outcome).unwrap_or_else(|_| r#"{"type":"Absent"}"#.to_owned())
    }

    /// Merge a restored backup's flow-calibration ledger into the live one
    /// (a restore's merge, #697); save
    /// [`flow_calibration_json`](Self::flow_calibration_json) after. `false`
    /// changes nothing. See `CremaCore::merge_flow_calibration_json`.
    pub fn merge_flow_calibration_json(&self, json: String) -> bool {
        self.state().live_core().merge_flow_calibration_json(&json)
    }

    /// The flow-calibration view of the connected DE1, as a JSON
    /// `FlowCalView` (#674). Always the live core's.
    pub fn flow_cal_view_json(&self) -> String {
        self.state().live_core().flow_cal_view_json()
    }

    /// Turn Auto flow calibration on or off (`now_ms`: unix ms). Returns a
    /// JSON-encoded [`CoreOutput`]. See `CremaCore::flow_cal_set_switch`.
    pub fn flow_cal_set_switch(&self, on: bool, now_ms: f64) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_set_switch(on, now_ms as u64),
        )
    }

    /// Set a profile's Fixed multiplier, or turn it off (`undefined`).
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn flow_cal_set_fixed(
        &self,
        profile_id: String,
        multiplier: Option<f32>,
        now_ms: f64,
    ) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_set_fixed(&profile_id, multiplier, now_ms as u64),
        )
    }

    /// Set the machine default multiplier. Returns a JSON-encoded
    /// [`CoreOutput`].
    pub fn flow_cal_set_machine_default(&self, multiplier: f32, now_ms: f64) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_set_machine_default(multiplier, now_ms as u64),
        )
    }

    /// Relearn a profile's Auto value. Returns a JSON-encoded
    /// [`CoreOutput`].
    pub fn flow_cal_relearn(&self, profile_id: String, now_ms: f64) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_relearn(&profile_id, now_ms as u64),
        )
    }

    /// Undo a profile's newest change (`undefined`: the machine default's).
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn flow_cal_undo(&self, profile_id: Option<String>, now_ms: f64) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_undo(profile_id.as_deref(), now_ms as u64),
        )
    }

    /// Keep the DE1's changed value (`keep`) or put Crema's back. Returns a
    /// JSON-encoded [`CoreOutput`].
    pub fn flow_cal_resolve_attention(&self, keep: bool, now_ms: f64) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_resolve_attention(keep, now_ms as u64),
        )
    }

    /// What the shot line adds for a stored shot of a profile, as a JSON
    /// `FlowCalShotLine`. Read-only; always the live core's.
    pub fn flow_cal_shot_line_json(&self, shot_id: String, profile_id: Option<String>) -> String {
        self.state()
            .live_core()
            .flow_cal_shot_line_json(&shot_id, profile_id.as_deref())
    }

    /// Try again after a write and its retry didn't land. Returns a
    /// JSON-encoded [`CoreOutput`].
    pub fn flow_cal_try_again(&self) -> String {
        json(self.state().live_core().flow_cal_try_again())
    }

    /// The "Weight estimate model" row of the connected DE1, as a JSON
    /// `RetentionView` (#675). Refresh it on each `FlowCalibrationChanged`.
    pub fn retention_view_json(&self) -> String {
        self.state().live_core().retention_view_json()
    }

    /// On a remote, the hub's "Weight estimate model" view (a JSON
    /// `RetentionView`, from the hub's relay snapshot; `None` when it sends
    /// none): the remote's estimate and row show the hub's (#747). See
    /// `CremaCore::set_hub_retention_json`.
    pub fn set_hub_retention_json(&self, json: Option<String>) {
        self.state()
            .live_core()
            .set_hub_retention_json(json.as_deref());
    }

    /// What a stored shot's estimate line adds for the model that made it
    /// (#675): " · learned from 12 weighed shots", or empty.
    pub fn retention_shot_suffix(&self, estimate_model_shots: Option<u32>) -> String {
        de1_app::retention_shot_suffix(estimate_model_shots)
    }

    /// "Use defaults" on the weight estimate's learned retention (#675).
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn retention_use_defaults(&self) -> String {
        json(self.state().live_core().retention_use_defaults())
    }

    /// "Learn again", and Undo of "Use defaults" (#675). Returns a
    /// JSON-encoded [`CoreOutput`].
    pub fn retention_learn_again(&self) -> String {
        json(self.state().live_core().retention_learn_again())
    }

    /// Hide a profile's suggestion card ("Not now"). Returns a JSON-encoded
    /// [`CoreOutput`].
    pub fn flow_cal_dismiss_suggestion(&self, profile_id: String) -> String {
        json(
            self.state()
                .live_core()
                .flow_cal_dismiss_suggestion(&profile_id),
        )
    }

    /// Run the pure shot-quality analysis (Decenza port — see
    /// `de1_domain::shot_quality`) over a stored shot's series. Takes a
    /// JSON `ShotQualityInput`, returns a JSON `ShotQualityReport`.
    pub fn analyze_shot_quality(&self, input_json: String) -> Result<String, String> {
        let input: de1_domain::shot_quality::ShotQualityInput =
            serde_json::from_str(&input_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&de1_domain::shot_quality::analyze_shot(&input))
            .map_err(|e| e.to_string())
    }

    /// Analyze a persisted shot end-to-end (review #39): parse the
    /// core-shape `StoredShot` JSON, build the input (real per-sample
    /// frame markers), run the detector cascade. `"null"` when the shot
    /// has too few samples (the shell hides the quality card).
    #[wasm_bindgen(js_name = analyzeStoredShotQuality)]
    pub fn analyze_stored_shot_quality(&self, shot_json: String) -> Result<String, String> {
        let shot: de1_domain::StoredShot =
            serde_json::from_str(&shot_json).map_err(|e| e.to_string())?;
        match de1_domain::shot_quality::analyze_stored_shot(&shot) {
            Some(report) => serde_json::to_string(&report).map_err(|e| e.to_string()),
            None => Ok("null".to_string()),
        }
    }

    /// What ended each step of a persisted shot: a core-shape `StoredShot`
    /// JSON and a `StepUnits` JSON in, a `ShotStep` array JSON out, empty
    /// when it can't be told. See `de1_domain::step_endings`.
    #[wasm_bindgen(js_name = storedShotSteps)]
    pub fn stored_shot_steps(&self, shot_json: &str, units_json: &str) -> Result<String, String> {
        de1_domain::step_endings::stored_shot_steps_json(shot_json, units_json)
    }

    /// The running shot's steps so far, as a `ShotStep` array JSON. See
    /// `CremaCore::running_shot_steps`.
    #[wasm_bindgen(js_name = runningShotSteps)]
    pub fn running_shot_steps(&self, units_json: &str) -> Result<String, String> {
        self.state().core.running_shot_steps_json(units_json)
    }

    /// Clear the running scale-derived peaks (peak weight + final
    /// weight). The Scale page's "Reset peak" button.
    pub fn reset_scale_peaks(&self) {
        self.state().core.reset_scale_peaks();
    }

    /// Set the global maximum shot duration, in seconds. `None` means
    /// "no max." Legacy default is 60 s.
    pub fn set_max_shot_duration(&self, seconds: Option<f32>) {
        self.state().core.set_max_shot_duration(seconds);
    }

    /// Build a [`CoreOutput`] (JSON) whose command asks the DE1 to enter
    /// `state`.
    pub fn request_machine_state(&self, state: MachineRequest) -> String {
        json(self.state().core.request_machine_state(state.into()))
    }

    /// A user's Wake, from any button or screen: written only to a DE1 still
    /// asleep at the write, never a Stop. JSON as [`Self::headless_wake`].
    /// See `CremaCore::request_wake`.
    pub fn request_wake(&self) -> String {
        headless_json(self.state().core.request_wake())
    }

    /// The final admission, as a request the core prepared (a wake, a sleep,
    /// the water after a shot) leaves the GATT queue (its write's
    /// `token`): false, and it isn't written.
    /// `latest_state`: the state byte the link last reported, which can be
    /// ahead of the core's. `behind`: a state report or a cup-scale reading
    /// was received and hasn't reached the core. See
    /// `CremaCore::accept_request`.
    pub fn accept_request(
        &self,
        token: &str,
        now_ms: f64,
        latest_state: Option<u8>,
        behind: bool,
    ) -> bool {
        self.state().core.accept_request(
            token,
            std::time::Duration::from_millis(monotonic_ms(now_ms)),
            latest_state,
            behind,
        )
    }

    /// The one-way wake at the core's `now_ms` (`performance.now()`): a write
    /// only to a DE1 still asleep, so it never stops a shot the way Stop's
    /// Idle would. For a hub's MQTT `WakeIfAsleep` (#828). JSON
    /// `{"outcome": HeadlessOutcome, "intent": number | null, "output":
    /// CoreOutput}`; the intent is for [`Self::cancel_power`]. See
    /// `CremaCore::headless_wake`.
    pub fn headless_wake(&self, now_ms: f64, unattended: bool) -> String {
        headless_json(self.state().core.headless_wake_until(
            std::time::Duration::from_millis(monotonic_ms(now_ms)),
            unattended,
            None,
        ))
    }

    /// The one-way sleep at the core's `now_ms`: a write only to a DE1 still
    /// resting, with nothing in progress. For a hub's MQTT `SleepIfIdle`
    /// (#828). JSON as [`Self::headless_wake`]. See
    /// `CremaCore::headless_sleep`.
    pub fn headless_sleep(&self, now_ms: f64) -> String {
        headless_json(
            self.state()
                .core
                .headless_sleep_until(std::time::Duration::from_millis(monotonic_ms(now_ms)), None),
        )
    }

    /// The asker withdraws power intent `intent`: nothing of it goes out
    /// after. Another intent is left alone. See `CremaCore::cancel_power`.
    pub fn cancel_power(&self, intent: u32) {
        self.state().core.cancel_power(intent);
    }

    /// Cancel the maintenance cycle the core is following (a Descale / Clean
    /// / AirPurge held for preheat on old firmware, or one running) — see
    /// `CremaCore::cancel_maintenance`. Returns a `CoreOutput` JSON string.
    pub fn cancel_maintenance(&self) -> String {
        json(self.state().core.cancel_maintenance())
    }

    /// Run the DE1 connect sweep — every machine setting Crema owns a
    /// preference for, re-asserted once the link is ready. `settings_json` is
    /// a camelCase `ConnectSweepSettings`. Returns a `CoreOutput` JSON string.
    pub fn connect_sweep(&self, settings_json: &str, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .connect_sweep_json(settings_json, now_ms as u64),
        )
    }

    /// Feed the idle-sleep timer ("Sleep after") one input — a JSON
    /// `IdleSleepInput` (`{"type":"Tick"}`, `{"type":"Configure","content":
    /// {"minutes":60}}`, `{"type":"Activity","content":{"kind":"Touch"}}`,
    /// `{"type":"Link","content":{"ready":true}}`) at the shell's wall-clock
    /// `now_ms` (`Date.now()`). Returns a `CoreOutput` JSON string: the Sleep
    /// write when the timer fires, a throttled presence poke on activity.
    /// See `CremaCore::idle_sleep`.
    pub fn idle_sleep(&self, input_json: &str, now_ms: f64) -> String {
        json(self.state().core.idle_sleep_json(input_json, now_ms as u64))
    }

    /// Set the wake / sleep schedule (a `MachineSchedule` JSON) at local
    /// wall-clock `local_ms` (`Date.now()` minus `getTimezoneOffset()`
    /// minutes). A Bengle gets its firmware windows now. See
    /// `CremaCore::set_machine_schedule`.
    pub fn set_machine_schedule(&self, schedule_json: &str, local_ms: f64) -> String {
        json(
            self.state()
                .core
                .set_machine_schedule_json(schedule_json, f64_to_ms(local_ms)),
        )
    }

    /// The shell's answer for one DE1 MMR write it sent (`data` as the core
    /// emitted it, `ok` = delivered). See `CremaCore::on_mmr_write_result`.
    pub fn on_mmr_write_result(&self, data: &[u8], ok: bool) -> String {
        json(self.state().core.on_mmr_write_result(data, ok))
    }

    /// The shell's one periodic tick: the schedule at local wall-clock
    /// `local_ms`, Unix `utc_ms` (`Date.now()`, the same instant) and the
    /// core clock `now_ms` (the one `on_tick` takes), then the idle-sleep
    /// timer at its own clock `idle_now_ms` (`Date.now()`, as `idle_sleep`
    /// takes), always in that order. See `CremaCore::presence_tick`.
    pub fn presence_tick(
        &self,
        local_ms: f64,
        utc_ms: f64,
        now_ms: f64,
        idle_now_ms: f64,
    ) -> String {
        json(self.state().core.presence_tick(
            f64_to_ms(local_ms),
            f64_to_ms(utc_ms),
            std::time::Duration::from_millis(now_ms.max(0.0) as u64),
            idle_now_ms.max(0.0) as u64,
        ))
    }

    /// The once-a-minute USB-charger check (Decenza `BatteryManager`):
    /// `mode` is the persisted `UsbChargingMode` spelling (`"alwaysOn"` /
    /// `"smart"` / `"smartHigh"`; anything else is `"alwaysOn"`); `battery_percent` is the tablet battery,
    /// `undefined` when unreadable. Returns a `CoreOutput` JSON string.
    pub fn usb_charger_tick(&self, mode: &str, battery_percent: Option<u8>) -> String {
        json(self.state().core.usb_charger_tick(
            de1_domain::UsbChargingMode::from_str_lenient(mode),
            battery_percent,
        ))
    }

    /// Build a [`CoreOutput`] (JSON) whose command reads one DE1 memory-mapped
    /// register. The DE1 answers with a notification on the `De1MmrRead`
    /// characteristic, which decodes to an `MmrValue` event.
    pub fn read_mmr(&self, register: MmrReg) -> String {
        json(self.state().core.read_mmr(register.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command reads `sensor`'s current
    /// (in-use) calibration. The DE1 answers on the `De1Calibration`
    /// characteristic, which decodes to a `Calibration` event.
    pub fn read_calibration(&self, sensor: CalSensor) -> String {
        json(self.state().core.read_calibration(sensor.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command reads `sensor`'s factory
    /// calibration — the calibration the machine shipped with.
    pub fn read_factory_calibration(&self, sensor: CalSensor) -> String {
        json(self.state().core.read_factory_calibration(sensor.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command writes a new calibration
    /// for `sensor`: the DE1 reported `reported` while the externally-measured
    /// true value was `measured`. Both arguments are in the sensor's canonical
    /// units (°C / bar / ml·s⁻¹) — the shell converts at the I/O boundary
    /// before calling. From then on the DE1 applies `measured / reported` as
    /// a multiplier on that sensor.
    pub fn write_calibration(&self, sensor: CalSensor, reported: f32, measured: f32) -> String {
        json(
            self.state()
                .core
                .write_calibration(sensor.into(), reported, measured),
        )
    }

    /// Build a [`CoreOutput`] (JSON) whose command resets `sensor` to its
    /// factory calibration. The DE1 starts using the factory values immediately;
    /// the shell should follow up with a `read_calibration` to surface the new
    /// in-use value.
    pub fn reset_calibration_to_factory(&self, sensor: CalSensor) -> String {
        json(
            self.state()
                .core
                .reset_calibration_to_factory(sensor.into()),
        )
    }

    /// Build a [`CoreOutput`] (JSON) whose command tares the connected scale.
    ///
    /// Taring bumps the Decent scale's command sequence counter via
    /// `Scale::tare`, so this mutates the connected-scale state — through
    /// the state slot, like every bridge method (see [`CremaBridge`]).
    pub fn tare_scale(&self) -> String {
        json(self.state().core.tare_scale())
    }

    /// Build a [`CoreOutput`] (JSON) whose command starts the connected
    /// scale's built-in timer. Capability-gated to scales that support
    /// software timer commands (the Bookoo today); empty otherwise.
    pub fn start_timer(&self) -> String {
        json(self.state().core.start_timer())
    }

    /// Build a [`CoreOutput`] (JSON) whose command stops the connected
    /// scale's built-in timer. Capability-gated like
    /// [`start_timer`](Self::start_timer).
    pub fn stop_timer(&self) -> String {
        json(self.state().core.stop_timer())
    }

    /// Build a [`CoreOutput`] (JSON) whose command resets the connected
    /// scale's built-in timer to zero. Capability-gated like
    /// [`start_timer`](Self::start_timer).
    pub fn reset_timer(&self) -> String {
        json(self.state().core.reset_timer())
    }

    /// Build a [`CoreOutput`] (JSON) whose command enables a connected
    /// Decent Scale's on-scale LCD in the unit the shell passes
    /// (`"grams"` / `"ounces"`, matching the [`WeightUnit`] serde
    /// representation). Decent-Scale-only: empty for every other scale,
    /// and for an unconnected core.
    ///
    /// Setting the LCD enable also arms the heartbeat requirement on the
    /// scale — the shell must follow up with periodic
    /// [`decent_scale_heartbeat`](Self::decent_scale_heartbeat) writes to keep
    /// the display awake.
    ///
    /// `unit` is the same lowercase string the web settings store keeps
    /// (`"grams"` / `"ounces"`); a malformed string returns an empty
    /// `CoreOutput` and an error to the JS side via the wasm-bindgen
    /// return type.
    pub fn enable_scale_lcd(&self, unit: &str) -> Result<String, String> {
        let unit = de1_domain::WeightUnit::from_str_lower(unit)
            .ok_or_else(|| format!("unknown weight unit: {unit}"))?;
        self.state()
            .core
            .enable_scale_lcd(unit)
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Build a [`CoreOutput`] (JSON) whose commands disable the connected
    /// scale's on-scale LCD. Capability-driven — see
    /// `Scale::lcd_disable_command`. Returns an error when no scale or
    /// the scale has no LCD-disable command.
    pub fn disable_scale_lcd(&self) -> Result<String, String> {
        self.state()
            .core
            .disable_scale_lcd()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Build a [`CoreOutput`] (JSON) whose command emits one keep-alive
    /// heartbeat to the connected scale. The shell schedules the clock
    /// (Decent Scale's interval is ~`HEARTBEAT_INTERVAL_MS` ms).
    /// Capability-driven — returns an error when the scale doesn't need
    /// a heartbeat (`ScaleCapabilities::heartbeat_interval_ms == None`).
    pub fn scale_heartbeat(&self) -> Result<String, String> {
        self.state()
            .core
            .scale_heartbeat()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Build a [`CoreOutput`] (JSON) whose commands power off the
    /// connected scale. Capability-driven — see
    /// `Scale::power_off_command`. Returns an error when no scale or
    /// the scale lacks a host-driven power-off (Decent / Eureka / Solo
    /// support it).
    pub fn power_off_scale(&self) -> Result<String, String> {
        self.state()
            .core
            .power_off_scale()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Cache the user's chosen weight unit on the core so the LCD-enable
    /// auto-policy (triggered on the DE1's Idle entry) picks the right
    /// wire packet. `unit` is the same lowercase string the web settings
    /// store keeps (`"grams"` / `"ounces"`).
    pub fn set_weight_unit_pref(&self, unit: &str) -> Result<(), String> {
        let unit = de1_domain::WeightUnit::from_str_lower(unit)
            .ok_or_else(|| format!("unknown weight unit: {unit}"))?;
        self.state().core.set_weight_unit_pref(unit);
        Ok(())
    }

    /// Tell the core which profile is active (`profile_json` = the wire
    /// `Profile` JSON, the same shape `upload_profile` takes; `undefined` =
    /// no active profile). Latches the beverage type (the `SkipCleaning`
    /// disposition) and the per-step weight exits, so they follow the
    /// active profile even when the upload is skipped (restore at startup,
    /// fingerprint-cache hit). Call on every activation and on an edit of
    /// the active profile. Also latched by every completed upload. Errors
    /// (and changes nothing) on a JSON parse failure.
    #[wasm_bindgen(js_name = setActiveProfile)]
    pub fn set_active_profile(&self, profile_json: Option<String>) -> Result<(), String> {
        let profile: Option<Profile> = profile_json
            .map(|j| serde_json::from_str(&j))
            .transpose()
            .map_err(|e| format!("profile JSON parse failed: {e}"))?;
        self.state().core.set_active_profile(profile.as_ref());
        Ok(())
    }

    /// Build a [`CoreOutput`] (JSON) whose command fires a beep on the
    /// connected scale. Capability-driven — Eureka / Solo support it.
    pub fn scale_beep(&self) -> Result<String, String> {
        self.state()
            .core
            .scale_beep()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the connected
    /// scale's display unit to grams. Capability-driven — Eureka / Solo
    /// / Difluid expose this. Scales whose unit lives in the LCD-enable
    /// bytes (Decent / Skale) return an error; scales with only a
    /// toggle (Hiroia) want `toggle_scale_unit` instead.
    pub fn set_scale_unit_grams(&self) -> Result<String, String> {
        self.state()
            .core
            .set_scale_unit_grams()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Build a [`CoreOutput`] (JSON) whose command toggles the connected
    /// scale's display unit. Capability-driven — Hiroia is the only
    /// scale that exposes a toggle today.
    pub fn toggle_scale_unit(&self) -> Result<String, String> {
        self.state()
            .core
            .toggle_scale_unit()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// "Turn the scale off when the DE1 sleeps" for `role` (`"cup"` /
    /// `"dose"`), on an edit; `apply_common_settings` carries it with the
    /// shared settings.
    pub fn set_scale_off_on_sleep(&self, role: String, enabled: bool) -> Result<(), String> {
        let role = scale_role(&role)?;
        self.state().core.set_scale_off_on_sleep(role, enabled);
        Ok(())
    }

    /// What the currently-connected scale can do beyond reporting a bare
    /// weight, as a JSON-encoded `ScaleCapabilities` object — or `undefined`
    /// when no scale is connected.
    ///
    /// The shell parses the JSON into the `typeshare`-generated
    /// `ScaleCapabilities` type and drives capability-gated configuration UI
    /// off it: Crema is capability-driven, never device-driven. Returned as a
    /// JSON string, consistent with the rest of the bridge's JSON surface.
    pub fn scale_capabilities(&self) -> Option<String> {
        // RS1: never panic at the boundary (a panic aborts the whole wasm
        // module). Plain data always serializes, but on the unreachable error
        // degrade to `None` (no caps) rather than crashing.
        self.state()
            .core
            .scale_capabilities()
            .and_then(|caps| serde_json::to_string(&caps).ok())
    }

    /// The connected scale's BLE service and characteristic UUIDs, as a
    /// JSON-encoded `ScaleUuids` object — or `undefined` when no scale is
    /// connected.
    ///
    /// The shell parses the JSON into the `typeshare`-generated `ScaleUuids`
    /// type to know which Web Bluetooth characteristics to subscribe to for
    /// weight notifications and command writes. Returned as a JSON string,
    /// consistent with the rest of the bridge's JSON surface.
    pub fn scale_uuids(&self) -> Option<String> {
        // RS1: degrade to `None` on the (unreachable) serialize error, never panic.
        self.state()
            .core
            .scale_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// What the connected DE1's firmware build means, as a JSON-encoded
    /// [`FirmwareBuildReport`](de1_domain::FirmwareBuildReport): the build
    /// classified against crema's known-builds table. Pure read — no BLE
    /// traffic. The status is `Unknown` until the DE1's FirmwareVersion MMR
    /// reply (`0x800010`) has been routed through `on_notification`.
    pub fn firmware_build_report(&self) -> String {
        serde_json::to_string(&self.state().core.firmware_build_report())
            .unwrap_or_else(|_| r#"{"status":"Unknown"}"#.to_string())
    }

    // ── Firmware flash ───────────────────────────────────────────
    //
    // Every call returns a JSON-encoded `FlashStep` (`actions` to perform one
    // at a time, the `status` snapshot, an optional start `error`). During a
    // replay the calls go to the stashed live core — a flash talks to the
    // real machine, never to a replayed one. See `de1_app::firmware_flash`.

    /// Every precondition blocking a flash now, as a JSON array of
    /// `FlashBlocker`. `conditions_json` is a `FlashShellConditions`; an
    /// unparsable one is treated as "not connected, power unknown".
    pub fn firmware_flash_blockers(&self, conditions_json: &str) -> String {
        let conditions = parse_flash_conditions(conditions_json);
        serde_json::to_string(&self.state().live_core().firmware_flash_blockers(conditions))
            .unwrap_or_else(|_| "[]".to_string())
    }

    /// Validate `image` against the pinned manifest, the id the user confirmed
    /// and the preconditions, then start the flash.
    pub fn firmware_flash_start(
        &self,
        image: Vec<u8>,
        confirmed_id: &str,
        conditions_json: &str,
        now_ms: f64,
    ) -> String {
        let conditions = parse_flash_conditions(conditions_json);
        self.state()
            .live_core()
            .firmware_flash_start(image, confirmed_id, conditions, now_ms as u64)
            .to_json()
    }

    /// The flash's pending write was acknowledged.
    pub fn firmware_flash_on_write_ack(&self, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_on_write_ack(now_ms as u64)
            .to_json()
    }

    /// The flash's pending write failed.
    pub fn firmware_flash_on_write_failed(&self, message: &str, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_on_write_failed(message, now_ms as u64)
            .to_json()
    }

    /// An `FWMapRequest` (A009) frame arrived.
    pub fn firmware_flash_on_fw_map(&self, data: Vec<u8>, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_on_fw_map(&data, now_ms as u64)
            .to_json()
    }

    /// A `ReadFwMap` poll read failed.
    pub fn firmware_flash_on_read_failed(&self, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_on_read_failed(now_ms as u64)
            .to_json()
    }

    /// The flash clock (~250 ms while a flash exists).
    pub fn firmware_flash_tick(&self, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_tick(now_ms as u64)
            .to_json()
    }

    /// The DE1 link came back.
    pub fn firmware_flash_link_restored(&self, now_ms: f64, machine: String) -> String {
        self.state()
            .live_core()
            .firmware_flash_link_restored(now_ms as u64, &machine)
            .to_json()
    }

    /// Tie the current flash to the DE1 it is for: serial (0 = unknown) and
    /// Web Bluetooth id ("" = unknown; never one from an earlier session).
    pub fn firmware_flash_bind_machine(&self, serial: u32, link_id: String) {
        self.state()
            .live_core()
            .firmware_flash_bind_machine(serial, &link_id);
    }

    /// Cancel while still harmless.
    pub fn firmware_flash_cancel(&self, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_cancel(now_ms as u64)
            .to_json()
    }

    /// Forget a finished flash; `false` while one still holds the link.
    pub fn firmware_flash_dismiss(&self) -> bool {
        self.state().live_core().firmware_flash_dismiss()
    }

    /// The user's explicit exit from the power-cycle step; `false` while a
    /// transfer or an interrupted erase holds the link.
    pub fn firmware_flash_exit(&self) -> bool {
        self.state().live_core().firmware_flash_exit()
    }

    /// Bring back a flash that was waiting for the power-cycle before a page
    /// reload (from what the shell persisted).
    pub fn firmware_flash_restore_awaiting(
        &self,
        build: u32,
        unconfirmed: bool,
        now_ms: f64,
    ) -> String {
        self.state()
            .live_core()
            .firmware_flash_restore_awaiting(build, unconfirmed, now_ms as u64)
            .to_json()
    }

    /// Bring back a flash whose verify window was still open when the tab
    /// reloaded (from the deadline the shell persisted).
    pub fn firmware_flash_restore_verifying(
        &self,
        build: u32,
        hold_ms_left: f64,
        now_ms: f64,
    ) -> String {
        self.state()
            .live_core()
            .firmware_flash_restore_verifying(build, hold_ms_left as u64, now_ms as u64)
            .to_json()
    }

    /// Bring back the lock of an erase that may still be running when the
    /// tab closed (from the deadline the shell persisted).
    pub fn firmware_flash_restore_erase_hold(
        &self,
        build: u32,
        hold_ms_left: f64,
        now_ms: f64,
    ) -> String {
        self.state()
            .live_core()
            .firmware_flash_restore_erase_hold(build, hold_ms_left as u64, now_ms as u64)
            .to_json()
    }

    /// Whether a firmware flash (or its erase / reboot window) holds the DE1
    /// link. The shells refuse takeover, handoff and proxy-mode switches
    /// while it does.
    pub fn firmware_locks_writes(&self) -> bool {
        self.state().live_core().firmware_locks_writes()
    }

    /// The current snapshot.
    pub fn firmware_flash_status(&self, now_ms: f64) -> String {
        self.state()
            .live_core()
            .firmware_flash_status(now_ms as u64)
            .to_json()
    }

    /// Build a [`CoreOutput`] (JSON) whose command queries the connected
    /// scale's settings (the scale answers with a `03 0e …` notification).
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// exposes a configurable setting. Empty otherwise. Wired exactly like
    /// [`tare_scale`](Self::tare_scale).
    pub fn query_scale_settings(&self) -> String {
        json(self.state().core.query_scale_settings())
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the connected scale's
    /// beep volume to `level`.
    ///
    /// `level` is clamped to the connected scale's `ScaleCapabilities::volume`
    /// `[min, max]` bounds. Capability-gated: the command is present only when
    /// the connected scale exposes a settable volume. Empty otherwise. Wired
    /// exactly like [`tare_scale`](Self::tare_scale).
    pub fn set_scale_volume(&self, level: u8) -> String {
        json(self.state().core.set_scale_volume(level))
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the connected scale's
    /// auto-standby timeout to `minutes`.
    ///
    /// `minutes` is clamped to the connected scale's
    /// `ScaleCapabilities::standby` `[min, max]` bounds. Capability-
    /// gated: the command is present only when the connected scale exposes a
    /// configurable auto-standby. Empty otherwise. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_standby(&self, minutes: u8) -> String {
        json(self.state().core.set_scale_standby(minutes))
    }

    /// Build a [`CoreOutput`] (JSON) whose command enables or disables the
    /// connected scale's flow smoothing.
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// supports flow smoothing. Empty otherwise. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_flow_smoothing(&self, enabled: bool) -> String {
        json(self.state().core.set_scale_flow_smoothing(enabled))
    }

    /// Build a [`CoreOutput`] (JSON) whose command enables or disables the
    /// connected scale's anti-mistouch.
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// supports anti-mistouch. Empty otherwise. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_anti_mistouch(&self, enabled: bool) -> String {
        json(self.state().core.set_scale_anti_mistouch(enabled))
    }

    /// Build a [`CoreOutput`] (JSON) whose commands switch the connected scale
    /// to display mode `mode_id`.
    ///
    /// Capability-gated: the commands are present only when the connected
    /// scale exposes switchable modes and `mode_id` is one of the listed
    /// modes. Switching a mode is **three** `WriteScale` commands, emitted in
    /// order — the shell must perform them in that order. Empty otherwise.
    /// Wired exactly like [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_mode(&self, mode_id: u8) -> String {
        json(self.state().core.set_scale_mode(mode_id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command selects the connected
    /// scale's auto-stop mode (`0` = flow-stop, `1` = cup-removal).
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// supports an auto-stop-mode setting and `mode_id` is in range. An
    /// out-of-range `mode_id` yields an empty `CoreOutput`. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_auto_stop(&self, mode_id: u8) -> String {
        json(self.state().core.set_scale_auto_stop(mode_id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the auto-stop mode
    /// (`0` = flow-stop, `1` = cup-removal) for one of the scale's
    /// `ScaleCapabilities::auto_stop_targets` (`target_id`; a Bookoo Ultra on
    /// firmware 4+ has timing `1` and ratio `2`). Empty when the scale has no
    /// such target or either id is unknown.
    pub fn set_scale_auto_stop_for(&self, target_id: u8, mode_id: u8) -> String {
        json(
            self.state()
                .core
                .set_scale_auto_stop_for(target_id, mode_id),
        )
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets how the scale powers
    /// on: an id of `ScaleCapabilities::power_on`. Empty when the scale has no
    /// such setting or the id is unknown.
    pub fn set_scale_power_on(&self, id: u8) -> String {
        json(self.state().core.set_scale_power_on(id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command has the scale offer one of
    /// its `ScaleCapabilities::offered_modes` or not. It selects no mode.
    /// Empty when the scale has no such setting, hasn't said which modes it
    /// offers, or would be left with none.
    pub fn set_scale_mode_offered(&self, id: u8, offered: bool) -> String {
        json(self.state().core.set_scale_mode_offered(id, offered))
    }

    /// Set the steam / hot-water targets and the hot-water dose from a
    /// camelCase `SteamHotWaterTargets` JSON. The core keeps the packet in
    /// step with them and its other inputs (see
    /// [`de1_app::CremaCore::set_steam_hotwater_targets`]). Returns a
    /// JSON-encoded [`CoreOutput`].
    pub fn set_steam_hotwater_targets(&self, targets_json: &str) -> String {
        json(
            self.state()
                .core
                .set_steam_hotwater_targets_json(targets_json),
        )
    }

    /// The resolved hot-water target as JSON (`null` until a dose is set).
    /// Read it at start-up and after an input change of the shell's own; see
    /// [`de1_app::CremaCore::hot_water_target_json`].
    pub fn hot_water_target_json(&self) -> String {
        self.state().core.hot_water_target_json()
    }

    /// How long steam has flowed in the open steam session at `now_ms`
    /// (`performance.now()`), ms — the live steam clock; `undefined` with no
    /// session. See [`de1_app::CremaCore::steam_steaming_elapsed_ms`].
    pub fn steam_steaming_elapsed_ms(&self, now_ms: f64) -> Option<u32> {
        self.state()
            .core
            .steam_steaming_elapsed_ms(f64_to_elapsed(now_ms))
    }

    /// Enable or disable steam eco mode (the legacy `eco_steam` setting).
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn enable_steam_eco_mode(&self, enabled: bool, now_ms: f64) -> String {
        json(
            self.state()
                .core
                .enable_steam_eco_mode(enabled, now_ms as u64),
        )
    }

    /// Write the DE1's water-tank refill threshold (`cuuid_11`). `threshold_mm`
    /// is the level at or below which the DE1 should ask for a refill.
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn set_refill_threshold(&self, threshold_mm: f32) -> String {
        json(self.state().core.set_refill_threshold(threshold_mm))
    }

    /// Write one DE1 memory-mapped register. `value` is the raw little-endian
    /// word the register expects, already scaled. `byte_len` is 1, 2, or 4 —
    /// the wire `Len` byte of the resulting `WriteToMMR` packet.
    pub fn write_mmr(&self, register: MmrReg, value: u32, byte_len: u8) -> String {
        json(
            self.state()
                .core
                .write_mmr(register.into(), value, byte_len),
        )
    }

    /// Set the fan-on temperature threshold, °C. Legacy
    /// `set_fan_temperature_threshold`; MMR `0x803808`, 1-byte.
    pub fn set_fan_threshold(&self, temp_c: u8) -> String {
        json(self.state().core.set_fan_threshold(temp_c))
    }

    /// Set the tank desired water-temperature threshold, °C. Legacy
    /// `set_tank_temperature_threshold` (immediate value only); MMR
    /// `0x80380C`, 1-byte.
    pub fn set_tank_threshold(&self, temp_c: u8) -> String {
        json(self.state().core.set_tank_threshold(temp_c))
    }

    /// Set the steam flow rate, ml/s. Scaled `int(10 × rate)`; MMR
    /// `0x803828`, 1-byte.
    pub fn set_steam_flow(&self, ml_per_s: f32) -> String {
        json(self.state().core.set_steam_flow(ml_per_s))
    }

    /// Set the seconds of high-flow steam at the start of a steam cycle.
    /// MMR `0x80382C`, 4-byte. The wire value is `seconds × 100` —
    /// `seconds` is `f32` so sub-second precision survives (legacy
    /// default 0.7s = wire 70).
    pub fn set_steam_highflow_start(&self, seconds: f32) -> String {
        json(self.state().core.set_steam_highflow_start(seconds))
    }

    /// Set the group-head-control mode. MMR `0x803820`, 1-byte.
    pub fn set_ghc_mode(&self, mode: u8) -> String {
        json(self.state().core.set_ghc_mode(mode))
    }

    /// Set the hot-water flow rate, ml/s. Scaled `int(10 × rate)`; MMR
    /// `0x80384C`, 2-byte.
    pub fn set_hot_water_flow_rate(&self, ml_per_s: f32) -> String {
        json(self.state().core.set_hot_water_flow_rate(ml_per_s))
    }

    /// Set the flush flow rate, ml/s. Scaled `int(10 × rate)`; MMR
    /// `0x803840`, 2-byte.
    pub fn set_flush_flow_rate(&self, ml_per_s: f32) -> String {
        json(self.state().core.set_flush_flow_rate(ml_per_s))
    }

    /// Set the flush water target temperature, °C — the temperature the
    /// DE1 holds during a group-flush cycle. Wire value is `°C × 10`;
    /// MMR `0x803844`, 4-byte.
    pub fn set_flush_temp(&self, temp_c: f32) -> String {
        json(self.state().core.set_flush_temp(temp_c))
    }

    /// Set the flush timeout. `ms` is milliseconds; the wire scale is
    /// `int(10 × seconds)`. MMR `0x803848`, 2-byte.
    pub fn set_flush_timeout(&self, ms: u32) -> String {
        json(
            self.state()
                .core
                .set_flush_timeout(std::time::Duration::from_millis(u64::from(ms))),
        )
    }

    /// Enable / disable the tablet's USB charging output. MMR `0x803854`,
    /// 1-byte.
    pub fn set_usb_charger_on(&self, enabled: bool) -> String {
        json(self.state().core.set_usb_charger_on(enabled))
    }

    /// Tell the firmware whether the user is currently present at the
    /// machine. **Distinct register** from `set_feature_flags`. MMR
    /// `0x803860`, 1-byte.
    pub fn set_user_present(&self, present: bool) -> String {
        json(self.state().core.set_user_present(present))
    }

    /// Set the firmware feature-flag bitmask. **Distinct register** from
    /// `set_user_present`. MMR `0x803858`, 2-byte.
    pub fn set_feature_flags(&self, flags: u16) -> String {
        json(self.state().core.set_feature_flags(flags))
    }

    /// Override the refill-kit presence flag (`0`/`1`/`2`). MMR `0x80385C`,
    /// 4-byte.
    pub fn set_refill_kit_present(&self, state: u8) -> String {
        json(self.state().core.set_refill_kit_present(state))
    }

    /// Set the mains heater voltage. **Damaging if mis-set** — the shell
    /// must wrap this in a typed-to-confirm modal (`MainsConfirmModal`).
    /// MMR `0x803834`, 4-byte. Wire value is `volts + 1000` (user-committed
    /// marker).
    ///
    /// `volts` must be `120` or `230`; anything else is rejected. Returns
    /// `Result<String, String>` so the bridge throws on a bad value — the
    /// shell pre-validates via the modal, this is the last-line guard.
    ///
    /// # Errors
    ///
    /// Returns the [`AppError`](de1_app::AppError) display string when the
    /// core rejects `volts` for being out of `{120, 230}`.
    pub fn set_heater_voltage(&self, volts: u8) -> Result<String, String> {
        self.state()
            .core
            .set_heater_voltage(volts)
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Reset 7 machine settings to factory baseline — mirrors reaprime's
    /// `DELETE /api/v1/machine/settings/reset`. Returns a JSON-encoded
    /// [`CoreOutput`] with 7 sequential MMR writes (fan threshold,
    /// hot-water idle temp, heater phase 1/2 flows, espresso warmup
    /// timeout, refill kit auto, steam purge mode). The flow
    /// calibration, profiles, history, and app preferences are
    /// untouched.
    ///
    /// Errors are surfaced as a thrown `Error` — today the core's
    /// implementation is infallible, but the `Result` shape mirrors
    /// [`set_heater_voltage`](Self::set_heater_voltage) for forward
    /// symmetry.
    ///
    /// # Errors
    ///
    /// Returns the [`AppError`](de1_app::AppError) display string when
    /// the core rejects the request (none today).
    pub fn reset_machine_defaults(&self) -> Result<String, String> {
        self.state()
            .core
            .reset_machine_defaults()
            .map(json)
            .map_err(|e| e.to_string())
    }

    /// Set the cup-warmer temperature, °C (Bengle models only). MMR
    /// `0x803874`, 2-byte.
    pub fn set_cup_warmer_temperature(&self, temp_c: u8) -> String {
        json(self.state().core.set_cup_warmer_temperature(temp_c))
    }

    /// Set the flow-calibration multiplier. Scaled `int(1000 × multiplier)`;
    /// MMR `0x80383C`, 2-byte.
    pub fn set_calibration_flow_multiplier(&self, multiplier: f32) -> String {
        json(
            self.state()
                .core
                .set_calibration_flow_multiplier(multiplier),
        )
    }

    /// Set the hot-water phase-1 flow rate (legacy `heater_tweaks`
    /// `phase_1_flow_rate`). Scaled `int(10 × rate)`; MMR `0x803810`,
    /// 4-byte LE.
    pub fn set_phase_1_flow_rate(&self, rate_ml_per_s: f32) -> String {
        json(self.state().core.set_phase_1_flow_rate(rate_ml_per_s))
    }

    /// Set the hot-water phase-2 flow rate (legacy `heater_tweaks`
    /// `phase_2_flow_rate`). Scaled `int(10 × rate)`; MMR `0x803814`,
    /// 4-byte LE.
    pub fn set_phase_2_flow_rate(&self, rate_ml_per_s: f32) -> String {
        json(self.state().core.set_phase_2_flow_rate(rate_ml_per_s))
    }

    /// Set the hot-water boiler idle target temperature, °C (legacy
    /// `heater_tweaks` `hot_water_idle_temp`). MMR `0x803818`, 4-byte LE.
    /// Wire value is `°C × 10` (per reaprime `writeScale: 10.0`).
    pub fn set_hot_water_idle_temp(&self, temp_c: f32) -> String {
        json(self.state().core.set_hot_water_idle_temp(temp_c))
    }

    /// Set the espresso group warmup timeout (legacy `heater_tweaks`
    /// `espresso_warmup_timeout`). MMR `0x803838`, 4-byte LE. `seconds`
    /// is scaled to deciseconds on the wire (`int(10 × seconds)`).
    pub fn set_espresso_warmup_timeout(&self, seconds: f32) -> String {
        // Whole ms, clamped to the 1-hour machine-timeout ceiling the connect
        // sweep shares (one helper, so the two paths cannot disagree).
        let dur = de1_domain::duration::secs_clamped_whole_ms(
            seconds,
            de1_domain::duration::MAX_MACHINE_TIMEOUT_S,
        );
        json(self.state().core.set_espresso_warmup_timeout(dur))
    }

    /// Set the steam two-tap-stop (legacy `heater_tweaks`
    /// `steam_two_tap_stop`; reaprime `steamPurgeMode`). MMR `0x803850`,
    /// 4-byte LE int. `0` disables, `1` enables.
    pub fn set_steam_two_tap_stop(&self, value: u8) -> String {
        json(self.state().core.set_steam_two_tap_stop(value))
    }

    /// The standard DE1 profiles Crema ships built in, as a JSON array string.
    ///
    /// Each element is a `Profile`; the shell parses the array into its own
    /// profile type, consistent with the rest of the JSON-string surface.
    pub fn builtin_profiles_json(&self) -> String {
        self.state().core.builtin_profiles_json()
    }

    /// Start an espresso shot with the library `CremaProfile` JSON, run
    /// with this cup's changes (the core's own cup, #662) — the core runs the
    /// whole start (sync, guard, pre-flush, Espresso). See
    /// `CremaCore::start_shot`. Returns a JSON `StartShotResult`.
    /// `tapped_here`: false for a remote's start, which never leads to the
    /// water after a shot (#864). `picked_json`: what an armed run that
    /// follows Brew takes first, `{recipeId, shotProfiles}` (#1488).
    pub fn start_shot(
        &self,
        profile_json: &str,
        now_ms: f64,
        tapped_here: bool,
        picked_json: Option<String>,
    ) -> String {
        let origin = StartOrigin::tapped_here(tapped_here);
        let result = self.state().core.start_shot_json(
            profile_json,
            None,
            picked_json.as_deref(),
            now_ms as u64,
            origin,
        );
        serde_json::to_string(&result).unwrap_or_else(|_| {
            r#"{"accepted":false,"refusal":null,"message":null,"output":{"events":[],"commands":[]}}"#.to_string()
        })
    }

    /// A shot start is pending. See `CremaCore::shot_starting`.
    #[must_use]
    pub fn shot_starting(&self) -> bool {
        self.state().core.shot_starting()
    }

    /// Whether the app may start a flow now, as a JSON `StartPolicy`
    /// (`"AppStart"`, `"GroupHeadOnly"`, `"Unknown"`; #653). See
    /// `CremaCore::start_policy`; `Event::StartPolicyChanged` reports changes.
    #[must_use]
    pub fn start_policy(&self) -> String {
        serde_json::to_string(&self.state().core.start_policy())
            .unwrap_or_else(|_| r#""Unknown""#.to_owned())
    }

    /// Latch the start settings: the pre-shot flush, require-scale and the
    /// post-steam auto-purge. See `CremaCore::set_start_settings`.
    pub fn set_start_settings(&self, pre_flush: bool, require_scale: bool, steam_purge: bool) {
        self.state()
            .core
            .set_start_settings(pre_flush, require_scale, steam_purge);
    }

    /// What the scale's own buttons do: a JSON array of `ButtonMapEntry`
    /// (`CommonSettings.scaleButtons`). Call at startup, on every edit and
    /// after a restore; kept across a reset. A malformed array is an error
    /// and leaves the map as it was. See `CremaCore::set_scale_buttons`.
    pub fn set_scale_buttons(&self, entries_json: &str) -> Result<(), String> {
        self.state().core.set_scale_buttons_json(entries_json)
    }

    /// The mode with a timer a shot switches each kind of scale to: a JSON
    /// array of `ScaleTimerMode` (`CommonSettings.scaleTimerModes`). Call on
    /// every edit; `apply_common_settings` sets it too. A malformed array is
    /// an error and leaves it as it was. See
    /// `CremaCore::set_scale_timer_modes`.
    pub fn set_scale_timer_modes(&self, modes_json: &str) -> Result<(), String> {
        self.state().core.set_scale_timer_modes_json(modes_json)
    }

    /// Tell the core which profile the DE1 should hold: the library
    /// `CremaProfile` in `profile_json` (`undefined` = no active profile)
    /// with the Quick Controls overrides in `qc_json` (`{dose, yield,
    /// brewTemp, preinf}`; `undefined` = none). Call on every activation,
    /// edit, override change and restore. The core's profile sync uploads it
    /// — the only way a profile reaches the DE1 (AC-F6.6) — on every connect,
    /// on a change, with retries, never while the machine is busy and never
    /// on a read-only mirror.
    ///
    /// Returns a JSON `ProfileSyncOutput`: `output` (an upload this started,
    /// or one `DecodeError` on malformed JSON) and `status`.
    pub fn set_desired_profile(&self, profile_json: Option<String>, now_ms: f64) -> String {
        let sync = self.state().core.set_desired_profile_json(
            profile_json.as_deref(),
            None,
            now_ms as u64,
        );
        serde_json::to_string(&sync).unwrap_or_else(|_| {
            r#"{"output":{"events":[],"commands":[]},"status":{"desired":null,"lastPushed":null,"uploading":false,"retrying":false}}"#.to_string()
        })
    }

    /// The profile sync's state as JSON `ProfileSyncStatus` (`desired`,
    /// `lastPushed`, `uploading`, `retrying`).
    pub fn profile_sync_status(&self) -> String {
        serde_json::to_string(&self.state().core.profile_sync_status()).unwrap_or_default()
    }

    /// Cancel an in-progress profile upload. Returns the
    /// `ProfileUploadFailed { Aborted }` `CoreOutput`, or an empty one if
    /// no upload is in flight.
    pub fn cancel_profile_upload(&self) -> String {
        json(self.state().core.cancel_profile_upload())
    }

    /// A profile write of upload `upload_id` (its `ProfileUploadStarted`
    /// number) did not reach the DE1: fail that upload now
    /// (`ProfileUploadFailure::WriteFailed`) if it is still the running one.
    /// See [`CremaCore::profile_write_failed`](de1_app::CremaCore::profile_write_failed).
    pub fn profile_write_failed(&self, now_ms: f64, upload_id: u32) -> String {
        json(
            self.state()
                .core
                .profile_write_failed(now_ms as u64, upload_id),
        )
    }

    /// `true` from `upload_profile` until the tail-ack / a failure /
    /// `cancel_profile_upload`.
    pub fn profile_upload_in_progress(&self) -> bool {
        self.state().core.profile_upload_in_progress()
    }

    /// Title of the profile most recently uploaded successfully — the
    /// "active profile on the DE1" identity the brew page surfaces.
    /// `null` until the first successful upload; cleared by a reset.
    pub fn active_profile_title(&self) -> Option<String> {
        self.state().core.active_profile_title().map(str::to_owned)
    }

    /// The effective AC mains frequency the volume integrator uses, Hz.
    /// `None` until either the user pins it via
    /// [`set_line_frequency_override`](Self::set_line_frequency_override)
    /// or the auto-detector locks (1+ second of telemetry into a shot).
    pub fn line_frequency_hz(&self) -> Option<f32> {
        self.state().core.line_frequency_hz()
    }

    /// Pin the AC mains frequency the volume integrator uses. Accepts
    /// only `0.0` (auto), `50.0`, or `60.0`; any other value is rejected.
    /// (The wasm ABI can't express `Option<f32>` cleanly, so `0.0` is the
    /// "auto" sentinel.)
    ///
    /// Hz mis-calibration only mis-times the AC-period integrator (no
    /// hardware damage, unlike heater voltage), but the shell still gates
    /// 50/60 selections behind `MainsConfirmModal` for symmetric UX; this
    /// clamp is the last-line guard.
    ///
    /// # Errors
    ///
    /// Returns an error string when `hz` is not `0.0`, `50.0`, or `60.0`.
    pub fn set_line_frequency_override(&self, hz: f32) -> Result<(), String> {
        // Round, don't truncate: a stray `50.9` must reject (rounds to 51), not
        // silently pass as 50 the way a bare `hz as i32` truncation would.
        let override_hz = match hz.round() as i32 {
            0 => None,
            50 => Some(50.0),
            60 => Some(60.0),
            _ => {
                return Err(format!(
                    "invalid argument for hz: {hz} (must be 0, 50, or 60)"
                ));
            }
        };
        self.state().core.set_line_frequency_override(override_hz);
        Ok(())
    }

    /// Parse a legacy de1app `.shot` (Tcl-dict) history file. Returns
    /// the resulting `StoredShot` as a JSON string the shell can
    /// deserialize into its IndexedDB history store. Returns the
    /// `Err.message` on failure (the bridge serializes Option<Err> via
    /// the `BridgeResult` shape consumers already use elsewhere).
    /// Stateless — takes `&self` for the wasm-bindgen instance-method
    /// ABI but does not touch the core.
    pub fn import_legacy_tcl_shot(&self, content: &str) -> Result<String, String> {
        de1_domain::import_legacy_tcl_shot(content)
            .map_err(|e| e.to_string())
            .and_then(|shot| shot.to_json().map_err(|e| e.to_string()))
    }

    /// Parse a modern de1app v2 `.shot.json` history file. Same return
    /// convention as `import_legacy_tcl_shot`.
    pub fn import_v2_json_shot(&self, content: &str) -> Result<String, String> {
        de1_domain::import_v2_json_shot(content)
            .map_err(|e| e.to_string())
            .and_then(|shot| shot.to_json().map_err(|e| e.to_string()))
    }

    /// Parse a community-v2 `.json` profile file. Returns the parsed
    /// `Profile` as JSON the shell can deserialize into the existing
    /// TS `Profile` shape and feed to `fromCoreProfile`.
    pub fn import_v2_json_profile(&self, content: &str) -> Result<String, String> {
        de1_domain::import_v2_json(content)
            .map_err(|e| e.to_string())
            .and_then(|p| serde_json::to_string(&p).map_err(|e| e.to_string()))
    }

    /// Parse a legacy de1app `.tcl` profile file. Same return convention
    /// as `import_v2_json_profile`.
    pub fn import_legacy_tcl_profile(&self, content: &str) -> Result<String, String> {
        de1_domain::import_legacy_tcl(content)
            .map_err(|e| e.to_string())
            .and_then(|p| serde_json::to_string(&p).map_err(|e| e.to_string()))
    }

    /// Export a Crema `Profile` (as JSON the shell already has) as a
    /// community-v2 `.json` document. Pure encoder — never fails.
    pub fn export_v2_json_profile(&self, profile_json: &str) -> Result<String, String> {
        let profile: de1_domain::Profile =
            serde_json::from_str(profile_json).map_err(|e| e.to_string())?;
        de1_domain::export_v2_json(&profile).map_err(|e| e.to_string())
    }

    /// Parse a legacy de1app `settings.tdb` file. Returns the
    /// `ImportedDe1AppSettings` struct as a JSON string the shell
    /// can deserialize + selectively apply to Crema's settings store
    /// + queued DE1-side writes.
    pub fn import_settings_tdb(&self, content: &str) -> Result<String, String> {
        de1_domain::import_settings_tdb(content)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::to_string(&s).map_err(|e| e.to_string()))
    }
}

/// A headless ask's answer: `{"outcome": …, "intent": …, "output": <CoreOutput>}`.
fn headless_json(answer: de1_app::HeadlessAnswer) -> String {
    let outcome =
        serde_json::to_string(&answer.outcome).unwrap_or_else(|_| r#""Gone""#.to_string());
    let intent = answer
        .intent
        .map_or_else(|| "null".to_string(), |i| i.to_string());
    format!(
        r#"{{"outcome":{outcome},"intent":{intent},"output":{}}}"#,
        json(answer.out)
    )
}

/// Serialize a [`CoreOutput`] to JSON for the shell. `CoreOutput` is flat plain
/// data, so serialization is infallible in practice.
///
/// RS1: a panic here would abort the entire wasm module (and poison the ffi
/// mutex in the sibling crate). The only realistic failure is a non-finite
/// `f32` in a telemetry event — which today's parsers never emit, but the
/// boundary must not crash on. So fall back to an empty `CoreOutput`
/// (`{"events":[],"commands":[]}`): the shell sees no events/commands for that
/// tick — degraded, not dead.
fn json(output: CoreOutput) -> String {
    output
        .to_json()
        .unwrap_or_else(|_| r#"{"events":[],"commands":[]}"#.to_string())
}

// ----- MQTT (de1-mqtt, #826): JSON bridges; the shell owns the connection and the credentials -----

/// An `MqttSettings` JSON in; `null`, or the reason they aren't valid as the error.
#[wasm_bindgen(js_name = mqttSettingsCheck)]
pub fn mqtt_settings_check_json(settings_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_settings_check_json(settings_json)
}

/// An `MqttBrokerChange` in; an `MqttBrokerCarry` out: what another broker keeps.
#[wasm_bindgen(js_name = mqttBrokerCarry)]
pub fn mqtt_broker_carry_json(request_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_broker_carry_json(request_json)
}

/// An `MqttMachineIdRequest` in; the machine id as a JSON string, or `null`.
#[wasm_bindgen(js_name = mqttMachineId)]
pub fn mqtt_machine_id_json(request_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_machine_id_json(request_json)
}

/// An `MqttPublicationsRequest` in; an `MqttPublished` out: the messages to publish now, the memory for the next call, and when to call again.
#[wasm_bindgen(js_name = mqttPublications)]
pub fn mqtt_publications_json(request_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_publications_json(request_json)
}

/// An `MqttTarget` in; the retained `online` `Publication` for each connect.
#[wasm_bindgen(js_name = mqttOnline)]
pub fn mqtt_online_json(target_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_online_json(target_json)
}

/// An `MqttTarget` in; the last will `Publication` to connect with.
#[wasm_bindgen(js_name = mqttWill)]
pub fn mqtt_will_json(target_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_will_json(target_json)
}

/// An `MqttDiscoveryRequest` in; Home Assistant's discovery `Publication`s.
#[wasm_bindgen(js_name = haDiscovery)]
pub fn ha_discovery_json(request_json: &str) -> Result<String, String> {
    de1_mqtt::ha_discovery_json(request_json)
}

/// An `MqttTarget` in; the `Publication`s that remove this machine from Home Assistant.
#[wasm_bindgen(js_name = haDiscoveryRemoval)]
pub fn ha_discovery_removal_json(target_json: &str) -> Result<String, String> {
    de1_mqtt::ha_discovery_removal_json(target_json)
}

/// An `MqttTarget` in; the topics to subscribe to.
#[wasm_bindgen(js_name = mqttSubscriptions)]
pub fn mqtt_subscriptions_json(target_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_subscriptions_json(target_json)
}

/// An `MqttCommandRequest` in; an `MqttInbound`: what the message asks.
#[wasm_bindgen(js_name = parseMqttCommand)]
pub fn parse_mqtt_command_json(request_json: &str) -> Result<String, String> {
    de1_mqtt::parse_mqtt_command_json(request_json)
}

/// An `MqttRefusalRequest` in; the `command_refused` publication for a
/// command the shell's own gates refused, or `null` for a topic that isn't a
/// command topic.
#[wasm_bindgen(js_name = mqttCommandRefused)]
pub fn mqtt_command_refused_json(request_json: &str) -> Result<String, String> {
    de1_mqtt::mqtt_command_refused_json(request_json)
}

/// The broker password Crema makes, from 20 bytes of
/// `crypto.getRandomValues`, as `xxxx-xxxx-xxxx-xxxx-xxxx`.
#[wasm_bindgen(js_name = formatBrokerPassword)]
pub fn format_broker_password(bytes: &[u8]) -> Result<String, String> {
    de1_mqtt::format_broker_password(bytes)
}

/// The limits, timings and refusals both shells' MQTT links keep to (an
/// `MqttLinkConstants` JSON).
#[wasm_bindgen(js_name = mqttLinkConstants)]
#[must_use]
pub fn mqtt_link_constants_json() -> String {
    de1_mqtt::mqtt_link_constants_json()
}

/// Seconds before the next MQTT connect after `attempt` failed tries in a row.
#[wasm_bindgen(js_name = mqttRetryDelayS)]
#[must_use]
pub fn mqtt_retry_delay_s(attempt: u32) -> u32 {
    de1_mqtt::mqtt_retry_delay_s(attempt)
}

/// The client id every Crema connects to the broker with for this DE1.
///
/// # Errors
///
/// When the machine id isn't valid.
#[wasm_bindgen(js_name = mqttClientId)]
pub fn mqtt_client_id(machine_id: &str) -> Result<String, String> {
    de1_mqtt::mqtt_client_id(machine_id)
}

/// Seconds before the next MQTT connect after a session dropped (`reason`: the
/// broker's DISCONNECT code, if any), or `undefined` to wait for the DE1:
/// another Crema publishes it.
#[wasm_bindgen(js_name = mqttAfterDrop)]
#[must_use]
pub fn mqtt_after_drop(reason: Option<u8>, has_de1: bool, attempt: u32) -> Option<u32> {
    de1_mqtt::mqtt_after_drop(reason, has_de1, attempt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_flash_facades_speak_json() {
        let offered = offered_firmware();
        assert!(offered.contains(r#""build":1333"#) && offered.contains(r#""build":1358"#));
        assert!(offered.contains("fast.decentespresso.com/download/sync/de1nightly"));
        assert_eq!(
            preselected_firmware(Some(1358)).as_deref(),
            Some("de1-1358")
        );
        assert_eq!(preselected_firmware(None), None);
        let check = validate_firmware_image(&[0u8; 8]);
        assert!(check.contains(r#""ok":false"#) && check.contains("TooShort"));
        let bridge = CremaBridge::new();
        let blockers = bridge.firmware_flash_blockers("not json");
        assert!(blockers.contains("NotConnected") && blockers.contains("LowPower"));
        let step = bridge.firmware_flash_start(
            vec![0x42; 4096],
            "de1-1358",
            r#"{"connected":false,"ready":false,"guidedBrewActive":false,"powerOk":true}"#,
            1.0,
        );
        assert!(step.contains(r#""type":"Blocked""#), "{step}");
        assert!(
            bridge
                .firmware_flash_status(1.0)
                .contains(r#""status":null"#)
        );
        assert!(bridge.firmware_flash_tick(2.0).contains(r#""actions":[]"#));
        assert!(!bridge.firmware_flash_dismiss());
    }

    #[test]
    fn firmware_build_facades_classify_through_the_table() {
        assert!(classify_firmware_build(Some(1363)).contains(r#""status":"RolledBack""#));
        assert!(classify_firmware_build(Some(1333)).contains(r#""status":"OlderThanStable""#));
        assert!(classify_firmware_build(None).contains(r#""status":"Unknown""#));
        assert!(
            CremaBridge::new()
                .firmware_build_report()
                .contains(r#""status":"Unknown""#)
        );
    }

    #[test]
    fn on_notification_returns_core_output_json() {
        let bridge = CremaBridge::new();
        let json = bridge.on_notification(NotificationSource::De1State, vec![4, 5], 1_000.0);
        assert!(json.contains("\"events\""));
        assert!(json.contains("\"ShotStarted\""));
    }

    #[test]
    fn request_machine_state_produces_a_write_command() {
        let bridge = CremaBridge::new();
        let json = bridge.request_machine_state(MachineRequest::Steam);
        assert!(json.contains("\"commands\""));
        assert!(json.contains("WriteCharacteristic"));
        // The user's Stop is the urgent-lane Stop command (X60).
        let json = bridge.request_machine_state(MachineRequest::Idle);
        assert!(json.contains("\"Stop\""), "{json}");
    }

    #[test]
    fn a_headless_wake_writes_nothing_to_a_de1_not_known_asleep() {
        // Unlike the power button's Idle (Stop's write), the one-way asks
        // wait for a state report: nothing goes out on an unknown DE1.
        let bridge = CremaBridge::new();
        for answer in [
            bridge.headless_wake(1_000.0, false),
            bridge.headless_sleep(1_000.0),
        ] {
            let v: serde_json::Value = serde_json::from_str(&answer).unwrap();
            assert_eq!(v["outcome"], "NotReady", "{answer}");
            assert!(v["output"]["commands"].is_array(), "{answer}");
            assert!(!answer.contains("WriteCharacteristic"), "{answer}");
            // It waits as an intent its asker can withdraw.
            let intent = v["intent"].as_u64().expect("an intent id");
            bridge.cancel_power(u32::try_from(intent).unwrap());
        }
    }

    #[test]
    fn read_mmr_produces_a_write_command() {
        let bridge = CremaBridge::new();
        let json = bridge.read_mmr(MmrReg::SerialNumber);
        assert!(json.contains("\"commands\""));
        assert!(json.contains("WriteCharacteristic"));
        assert!(json.contains("De1MmrRequest"));
    }

    #[test]
    fn read_calibration_produces_a_write_command() {
        let bridge = CremaBridge::new();
        for json in [
            bridge.read_calibration(CalSensor::Pressure),
            bridge.read_factory_calibration(CalSensor::Flow),
        ] {
            assert!(json.contains("WriteCharacteristic"));
            assert!(json.contains("De1Calibration"));
        }
    }

    #[test]
    fn write_and_reset_calibration_produce_write_commands() {
        let bridge = CremaBridge::new();
        // Calibration writes need a Sleep / Idle machine (calibration_guard).
        bridge.on_notification(NotificationSource::De1State, vec![2, 0], 0.0);
        for json in [
            bridge.write_calibration(CalSensor::Temperature, 92.5, 93.0),
            bridge.reset_calibration_to_factory(CalSensor::Pressure),
        ] {
            assert!(json.contains("WriteCharacteristic"));
            assert!(json.contains("De1Calibration"));
        }
    }

    #[test]
    fn set_line_frequency_override_rounds_rather_than_truncates() {
        let bridge = CremaBridge::new();
        // The three valid mains settings pass and actually pin the value.
        assert!(bridge.set_line_frequency_override(50.0).is_ok());
        assert_eq!(bridge.line_frequency_hz(), Some(50.0));
        assert!(bridge.set_line_frequency_override(60.0).is_ok());
        assert!(bridge.set_line_frequency_override(0.0).is_ok());
        // A stray fractional value rejects — it must NOT silently truncate
        // `50.9` down to `50` the way the old bare `hz as i32` cast did.
        assert!(bridge.set_line_frequency_override(50.9).is_err());
        assert!(bridge.set_line_frequency_override(49.0).is_err());
    }

    #[test]
    fn set_espresso_warmup_timeout_rounds_and_clamps_to_an_hour() {
        // Decode the wire deciseconds: a single MMR write whose `data` is
        // [len, addr×3, value×4 LE]; `int(10 × seconds)` lives at data[4..8].
        fn deciseconds(json: &str) -> u64 {
            let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
            let data = parsed["commands"][0]["content"]["data"].as_array().unwrap();
            let mut v = 0u64;
            for (i, b) in data[4..8].iter().enumerate() {
                v |= b.as_u64().unwrap() << (8 * i);
            }
            v
        }
        let bridge = CremaBridge::new();
        let ds = |s: f32| deciseconds(&bridge.set_espresso_warmup_timeout(s));
        // Whole/half seconds are exact; 5.1 s must round to 5100 ms = 51 ds —
        // the f32-error compensation a bare `from_secs_f32` would drop (→ 50).
        assert_eq!(ds(3.0), 30);
        assert_eq!(ds(5.1), 51);
        // Absurd input clamps to the 1-hour ceiling (3600 s = 36000 ds), not the
        // old `u64::MAX`-derived multi-year duration.
        assert_eq!(ds(7200.0), 36000);
    }

    #[test]
    fn reset_machine_defaults_returns_seven_write_characteristic_commands() {
        // The bridge's `reset_machine_defaults` mirrors reaprime's
        // settings-reset endpoint — the JSON should carry exactly 7
        // `WriteCharacteristic` commands targeting `De1MmrWrite`.
        let bridge = CremaBridge::new();
        let json = bridge
            .reset_machine_defaults()
            .expect("infallible without a firmware lockout");
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let commands = parsed["commands"].as_array().unwrap();
        assert_eq!(commands.len(), 7);
        for cmd in commands {
            assert_eq!(cmd["type"], "WriteCharacteristic");
            assert_eq!(cmd["content"]["target"], "De1MmrWrite");
        }
    }

    #[test]
    fn connect_scale_identifies_a_known_scale() {
        let bridge = CremaBridge::new();
        assert_eq!(
            bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]),
            Some("Bookoo".to_owned())
        );
        assert_eq!(bridge.connect_scale("Not A Scale".to_owned(), vec![]), None);
    }

    /// Replay swap: live core's identity (scale name, weight unit pref)
    /// must be untouched by the begin/end-replay round-trip.
    #[test]
    fn replay_swap_preserves_live_core_state() {
        let bridge = CremaBridge::new();
        // Establish some live-core state.
        let scale = bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        assert_eq!(scale, Some("Bookoo".to_owned()));
        // Enter replay. The shadow core has no scale; calling
        // scale_capabilities should return None.
        assert!(!bridge.in_replay());
        bridge.begin_replay().expect("fresh begin");
        assert!(bridge.in_replay());
        assert!(
            bridge.scale_capabilities().is_none(),
            "shadow core has no scale"
        );
        // Pretend a replay connected a scale to the shadow core.
        bridge.connect_scale("ACAIA_LUNAR_001".to_owned(), vec![]);
        // End replay. Live core must be restored intact.
        bridge.end_replay();
        assert!(!bridge.in_replay());
        // Scale capabilities should be available again — the live Bookoo's
        // decoder is restored across the swap. Presence is enough to prove
        // the live core's connection state survived; the exact caps JSON
        // shape is covered by the scale module's own tests.
        assert!(bridge.scale_capabilities().is_some(), "live scale restored");
    }

    /// The flow-calibration ledger is always the live core's: a replay's
    /// fresh shadow core must neither hand out its empty ledger for a save nor
    /// take a seed meant for the live one (#673).
    #[test]
    fn the_flow_calibration_ledger_stays_the_live_cores_through_a_replay() {
        let bridge = CremaBridge::new();
        let ledger = r#"{"machines":{"1790":{"rows":[],"nextSeq":4,"checks":{}}}}"#;
        assert!(
            bridge
                .load_flow_calibration_json(Some(ledger.to_owned()))
                .contains("Loaded")
        );
        bridge.begin_replay().unwrap();
        assert_eq!(
            bridge.flow_calibration_json(),
            ledger,
            "the live ledger, not the shadow's"
        );
        bridge.end_replay();
        assert_eq!(bridge.flow_calibration_json(), ledger);
    }

    /// #697: the SAW model a save reads during a replay is the live core's,
    /// not the shadow's empty one, and a seed goes to the live core.
    #[test]
    fn the_saw_model_stays_the_live_cores_through_a_replay() {
        let bridge = CremaBridge::new();
        let empty = bridge.saw_model_json();
        let model = empty.replace(r#""bootstrapLag":{}"#, r#""bootstrapLag":{"Bookoo":0.42}"#);
        assert_ne!(model, empty, "{empty}");
        assert!(
            bridge
                .load_saw_model_json(Some(model.clone()))
                .contains("Loaded")
        );
        assert_eq!(bridge.saw_model_json(), model);
        bridge.begin_replay().unwrap();
        assert_eq!(
            bridge.saw_model_json(),
            model,
            "the live model, not the shadow's"
        );
        bridge.end_replay();
        assert_eq!(bridge.saw_model_json(), model);
    }

    // ── Panic recovery (cohort review 2026-10-25, report 01 P2-3) ─────

    /// What a wasm trap does to the bridge: the call's guard is never
    /// dropped, so the state never goes back into the slot.
    fn simulate_trap(bridge: &CremaBridge) {
        bridge.trap_simulated.set(true);
        std::mem::forget(bridge.state());
    }

    /// A DE1 `StateInfo` notification for Idle.
    fn idle_state_events(bridge: &CremaBridge) -> String {
        bridge.on_notification(NotificationSource::De1State, vec![2, 0], 1_000.0)
    }

    #[test]
    fn a_trapped_call_does_not_wedge_the_bridge() {
        let bridge = CremaBridge::new();
        bridge.begin_replay().unwrap();
        assert!(bridge.in_replay());
        assert_eq!(bridge.panic_recoveries(), 0);

        simulate_trap(&bridge);

        // The next call works on a fresh state instead of throwing — the old,
        // possibly half-updated state (here: mid-replay) is abandoned.
        let out = idle_state_events(&bridge);
        assert!(out.contains("events"), "{out}");
        assert_eq!(bridge.panic_recoveries(), 1);
        assert!(!bridge.in_replay(), "fresh state, not the trapped one");
        // And every call after that is ordinary.
        assert!(idle_state_events(&bridge).contains("events"));
        assert_eq!(bridge.panic_recoveries(), 1);
    }

    /// The panic message of a call that must fail, as a string.
    fn panic_message(call: impl FnOnce()) -> String {
        let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
            .expect_err("the call must fail");
        err.downcast_ref::<String>()
            .cloned()
            .or_else(|| err.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    }

    /// Final cohort review 2026-10-28, 01 P3-1: every reset leaks what the
    /// trap skipped, so a panic loop used to reset forever and end in an
    /// instance where every call failed with "memory access out of bounds".
    /// The bridge now resets at most MAX_PANIC_RECOVERIES times, then stops:
    /// every call fails fast with one clear error.
    #[test]
    fn the_bridge_stops_after_the_recovery_cap() {
        let bridge = CremaBridge::new();
        for i in 1..=MAX_PANIC_RECOVERIES {
            simulate_trap(&bridge);
            assert!(idle_state_events(&bridge).contains("events"), "reset {i}");
            assert_eq!(bridge.panic_recoveries(), i);
            assert!(!bridge.core_stopped());
        }
        // One panic too many: the next call stops the bridge instead of
        // resetting it.
        simulate_trap(&bridge);
        let message = panic_message(|| {
            idle_state_events(&bridge);
        });
        assert_eq!(message, CORE_STOPPED_MESSAGE);
        assert!(bridge.core_stopped());
        assert_eq!(
            bridge.panic_recoveries(),
            MAX_PANIC_RECOVERIES,
            "no reset past the cap"
        );
        // Every later call fails the same way, and the counters hold still.
        for _ in 0..3 {
            let message = panic_message(|| {
                bridge.in_replay();
            });
            assert_eq!(message, CORE_STOPPED_MESSAGE);
        }
        assert!(bridge.core_stopped());
        assert_eq!(bridge.panic_recoveries(), MAX_PANIC_RECOVERIES);
        // A new bridge (what a reload builds) starts afresh.
        let fresh = CremaBridge::new();
        assert!(!fresh.core_stopped());
        assert!(idle_state_events(&fresh).contains("events"));
    }

    #[test]
    fn a_native_panic_unwinds_and_keeps_the_state() {
        // Off wasm a panic unwinds, so the guard puts the state back and no
        // recovery is needed (the FFI-like path the native tests exercise).
        let bridge = CremaBridge::new();
        bridge.begin_replay().unwrap();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bridge.debug_trap()));
        assert!(caught.is_err());
        assert!(bridge.in_replay(), "state survived the unwind");
        assert_eq!(bridge.panic_recoveries(), 0);
    }

    #[test]
    #[should_panic(expected = "nested CremaBridge state borrow")]
    fn a_nested_state_borrow_is_a_loud_bug() {
        let bridge = CremaBridge::new();
        let _outer = bridge.state();
        let _inner = bridge.state();
    }

    #[test]
    fn the_panic_hook_keeps_the_message() {
        install_panic_hook();
        let bridge = CremaBridge::new();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bridge.debug_trap()));
        // Back to the default hook so other tests' panics print normally.
        drop(std::panic::take_hook());
        assert!(caught.is_err());
        let message = last_panic_message().expect("hook recorded the panic");
        assert!(message.contains("CremaBridge::debug_trap"), "{message}");
        assert!(message.contains("lib.rs"), "location kept: {message}");
    }

    /// The reviewer's two web triggers (01 P1-1, P1-2) no longer panic at all.
    #[test]
    fn the_reviewers_triggers_no_longer_panic() {
        let bridge = CremaBridge::new();
        let _ = bridge.connect_sweep(r#"{"flushTimeoutS":1e30}"#, 1_000.0);
        let _ = bridge.import_v2_json_shot(r#"{"clock":1700000000,"meta":{"time":1e30}}"#);
        assert_eq!(bridge.panic_recoveries(), 0);
        assert!(idle_state_events(&bridge).contains("events"));
    }

    #[test]
    fn replay_swap_double_begin_errors() {
        let bridge = CremaBridge::new();
        bridge.begin_replay().expect("first begin");
        let err = bridge.begin_replay().expect_err("second begin must error");
        assert!(err.contains("already in replay"));
        // Cleanup: caller would still need end_replay to leave bridge sane.
        bridge.end_replay();
        assert!(!bridge.in_replay());
    }

    #[test]
    fn replay_swap_end_is_idempotent() {
        let bridge = CremaBridge::new();
        // End without a prior begin: must not panic and must leave state sane.
        bridge.end_replay();
        assert!(!bridge.in_replay());
        // After a real begin+end, a second end is also a no-op.
        bridge.begin_replay().unwrap();
        bridge.end_replay();
        bridge.end_replay();
        assert!(!bridge.in_replay());
    }

    /// Apply representative steam / hot-water targets to `bridge`.
    fn set_steam_settings(bridge: &CremaBridge) -> String {
        bridge.set_steam_hotwater_targets(
            r#"{"steamTempC":150,"steamTimeoutS":120,"hotWaterTempC":85,
                "hotWater":{"mode":"volume","timeS":30,"timeNoLimit":false,"volumeMl":50,"ratio":3}}"#,
        )
    }

    /// AC-HW19: the JSON faces round-trip AC-HW1's case.
    #[test]
    fn hot_water_json_round_trip() {
        let out = resolve_hot_water_json(
            r#"{"mode":"ratio","timeS":30,"timeNoLimit":false,"volumeMl":150,"ratio":3}"#,
            r#"{"targetYieldG":50,"scaleOperational":false}"#,
        )
        .unwrap();
        let t: de1_domain::HotWaterTarget = serde_json::from_str(&out).unwrap();
        assert_eq!(t.volume_ml, Some(150.0));
        let bridge = CremaBridge::new();
        assert_eq!(bridge.hot_water_target_json(), "null");
        set_steam_settings(&bridge);
        let t: de1_domain::HotWaterTarget =
            serde_json::from_str(&bridge.hot_water_target_json()).unwrap();
        assert_eq!(t.volume_ml, Some(50.0));
        let b: de1_domain::HotWaterBounds = serde_json::from_str(&hot_water_bounds_json()).unwrap();
        assert_eq!(b.ratio.max, 6.0);
        let d: de1_domain::HotWaterDose =
            serde_json::from_str(&initial_hot_water_dose(r#"{"volumeMl":200}"#, None).unwrap())
                .unwrap();
        assert_eq!(d.mode, de1_domain::HotWaterMode::Volume);
    }

    #[test]
    fn set_steam_hotwater_targets_produces_a_write_command() {
        let bridge = CremaBridge::new();
        // A connected, idle DE1 after its on-ready sweep.
        bridge.on_notification(NotificationSource::De1State, vec![2, 0], 0.0);
        bridge.connect_sweep("{}", 0.0);
        let json = set_steam_settings(&bridge);
        assert!(json.contains("\"commands\""));
        assert!(json.contains("WriteCharacteristic"));
        assert!(json.contains("De1ShotSettings"));
    }

    #[test]
    fn enable_steam_eco_mode_returns_core_output_json() {
        let bridge = CremaBridge::new();
        set_steam_settings(&bridge);
        bridge.enable_steam_eco_mode(true, 0.0);
        // After the idle delay a tick engages eco mode and rewrites the target.
        let json = bridge.on_tick(600_000.0);
        assert!(json.contains("SteamEcoModeChanged"));
    }

    #[test]
    fn roast_band_classifies_or_returns_none() {
        assert_eq!(roast_band(Some(1)), Some("light".to_owned()));
        assert_eq!(roast_band(Some(5)), Some("medium".to_owned()));
        assert_eq!(roast_band(Some(10)), Some("dark".to_owned()));
        // Clamped: 999 reads as dark.
        assert_eq!(roast_band(Some(999)), Some("dark".to_owned()));
        // None in, None out — the bean has no logged level.
        assert_eq!(roast_band(None), None);
    }

    #[test]
    fn days_off_roast_handles_missing_date_and_now() {
        // 2026-05-22T12:00:00Z — same reference as the de1-domain tests.
        let now_ms = 1_779_451_200_000.0;
        assert_eq!(
            days_off_roast(Some("2026-05-15".to_owned()), None, None, now_ms),
            Some(7.0)
        );
        // Missing date → None.
        assert_eq!(days_off_roast(None, None, None, now_ms), None);
        // Malformed date → None.
        assert_eq!(
            days_off_roast(Some("not-a-date".to_owned()), None, None, now_ms),
            None
        );
        // Non-finite now → None (defensive).
        assert_eq!(
            days_off_roast(Some("2026-05-22".to_owned()), None, None, f64::NAN),
            None
        );
        // Freeze-pause crosses the wasm seam: frozen a week after roast,
        // never thawed → the counter stopped at 7.
        assert_eq!(
            days_off_roast(
                Some("2026-05-01".to_owned()),
                Some("2026-05-08".to_owned()),
                None,
                now_ms
            ),
            Some(7.0)
        );
    }

    #[test]
    fn roast_freshness_returns_lowercase_verdict_or_none() {
        // Dark roast, 7 days off → inside green [4, 10] → best.
        assert_eq!(
            roast_freshness(Some("dark".to_owned()), Some(7.0)),
            Some("best".to_owned())
        );
        // Light roast, 50 days off → past ok_high (35) → bad.
        assert_eq!(
            roast_freshness(Some("light".to_owned()), Some(50.0)),
            Some("bad".to_owned())
        );
        // Missing band or days → None.
        assert_eq!(roast_freshness(None, Some(7.0)), None);
        assert_eq!(roast_freshness(Some("dark".to_owned()), None), None);
        // Unrecognised band → None (graceful — not a panic).
        assert_eq!(
            roast_freshness(Some("ultraviolet".to_owned()), Some(7.0)),
            None
        );
    }

    #[test]
    fn builtin_profiles_json_returns_a_profile_array() {
        let bridge = CremaBridge::new();
        let json = bridge.builtin_profiles_json();
        assert!(json.starts_with('['));
        assert!(json.contains("\"steps\""));
    }

    #[test]
    fn a_grinder_connects_handshakes_and_reports_over_the_bridge() {
        let filters: serde_json::Value =
            serde_json::from_str(&device_scan_filters(Some("Grinder".to_owned()))).unwrap();
        assert_eq!(
            filters["name_prefixes"],
            serde_json::json!(["BOOKOO MT80 "])
        );
        let all: serde_json::Value = serde_json::from_str(&device_scan_filters(None)).unwrap();
        assert!(all["name_prefixes"].as_array().unwrap().len() > 1);
        let none: serde_json::Value =
            serde_json::from_str(&device_scan_filters(Some("Toaster".to_owned()))).unwrap();
        assert_eq!(none["name_prefixes"], serde_json::json!([]));
        let m: serde_json::Value = serde_json::from_str(
            &identify_device("BOOKOO MT80 0011aabb", vec![]).expect("a grinder"),
        )
        .unwrap();
        assert_eq!(
            m,
            serde_json::json!({"kind": "Grinder", "model": "bookoo-motto-80"})
        );
        let bridge = CremaBridge::new();
        assert!(bridge.grinder_uuids().is_none());
        assert_eq!(
            bridge
                .connect_grinder("BOOKOO MT80 0011aabb".to_owned(), vec![])
                .as_deref(),
            Some("bookoo-motto-80")
        );
        let uuids: serde_json::Value =
            serde_json::from_str(&bridge.grinder_uuids().unwrap()).unwrap();
        assert_eq!(uuids["write_with_response"], true);
        let caps: serde_json::Value =
            serde_json::from_str(&bridge.grinder_capabilities().unwrap()).unwrap();
        assert_eq!(caps["setting"]["unit"], "μm");
        let out: serde_json::Value =
            serde_json::from_str(&bridge.grinder_subscribed(20, 0.0)).unwrap();
        let writes = out["commands"].as_array().unwrap();
        assert_eq!(writes.len(), 4);
        assert_eq!(writes[0]["type"], "WriteGrinder");
        let period =
            br#"{"broadcast":{"periodInfo":{"bladeGap":480,"grindRpm":900,"devState":"IDLE"}}}"#;
        let mut frame = vec![0xA5, 0x01, 0x01, 0x00];
        frame.extend_from_slice(&u16::try_from(period.len()).unwrap().to_le_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(period);
        let out: serde_json::Value = serde_json::from_str(&bridge.on_notification(
            NotificationSource::GrinderNotify,
            frame,
            100.0,
        ))
        .unwrap();
        assert_eq!(out["events"][0]["type"], "GrinderReady");
        assert_eq!(out["events"][1]["type"], "GrinderReading");
        assert_eq!(
            out["events"][1]["content"]["reading"]["setting"]["value"],
            "480"
        );
        assert_eq!(bridge.recent_grinds(), "[]");
        let out: serde_json::Value = serde_json::from_str(&bridge.disconnect_grinder()).unwrap();
        assert_eq!(out["events"], serde_json::json!([]));
        assert!(bridge.grinder_uuids().is_none());
    }

    #[test]
    fn scale_capabilities_is_none_without_a_connected_scale() {
        let bridge = CremaBridge::new();
        assert!(bridge.scale_capabilities().is_none());
    }

    #[test]
    fn scale_capabilities_reports_a_bookoo_as_first_class() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.scale_capabilities().expect("a connected scale");
        let caps: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(caps["volume"]["min"], 0);
        assert_eq!(caps["volume"]["max"], 3);
        assert_eq!(caps["reports_flow"], true);
        assert_eq!(caps["reports_timer"], true);
    }

    #[test]
    fn scale_uuids_is_none_without_a_connected_scale() {
        let bridge = CremaBridge::new();
        assert!(bridge.scale_uuids().is_none());
    }

    #[test]
    fn scale_uuids_reports_the_connected_scales_gatt_uuids() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.scale_uuids().expect("a connected scale");
        let uuids: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(uuids["service"].is_string());
        assert!(uuids["weight_notify"].is_string());
        assert!(uuids["command_write"].is_string());
    }

    #[test]
    fn set_scale_volume_produces_a_write_scale_command_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.set_scale_volume(3);
        assert!(json.contains("\"commands\""));
        assert!(json.contains("WriteScale"));
    }

    #[test]
    fn set_scale_mode_produces_three_write_scale_commands_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        // The mode selector is a Mini's: its serial reply (firmware 1.4.1) first.
        let serial = vec![
            0x03, 0x0c, 0x00, 0x8d, 0x53, 0x4e, 0x32, 0x34, 0x30, 0x30, 0x64, 0x36, 0x36, 0x61,
            0x38, 0x39, 0x65, 0x37, 0x01, 0xce,
        ];
        bridge.on_notification(NotificationSource::ScaleCommand, serial, 1_000.0);
        let json = bridge.set_scale_mode(1);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        // Three mode writes plus the appended 0x0f settings query.
        assert_eq!(parsed["commands"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn query_scale_settings_produces_a_write_scale_command_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.query_scale_settings();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let commands = parsed["commands"].as_array().unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0]["type"], "WriteScale");
    }

    #[test]
    fn scale_config_methods_produce_no_command_for_a_weight_only_scale() {
        // Felicita: no config surface at all. (A Decent Scale is no longer
        // silent on query_scale_settings — the connect hook lights its LCD;
        // see the de1-app scale_connect_* tests.)
        let bridge = CremaBridge::new();
        bridge.connect_scale("FELICITA".to_owned(), vec![]);
        for json in [
            bridge.set_scale_volume(3),
            bridge.set_scale_standby(15),
            bridge.set_scale_flow_smoothing(true),
            bridge.set_scale_anti_mistouch(true),
            bridge.set_scale_mode(0),
            bridge.set_scale_auto_stop(0),
            bridge.query_scale_settings(),
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(parsed["commands"].as_array().unwrap().is_empty());
        }
    }

    #[test]
    fn scale_lcd_and_heartbeat_bridge_methods_produce_a_write_for_a_decent_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        for json in [
            bridge.enable_scale_lcd("grams").unwrap(),
            bridge.disable_scale_lcd().unwrap(),
            bridge.scale_heartbeat().unwrap(),
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
            let commands = parsed["commands"].as_array().unwrap();
            assert_eq!(commands.len(), 1, "expected one WriteScale command: {json}");
            assert_eq!(commands[0]["type"], "WriteScale");
        }
    }

    #[test]
    fn scale_lcd_and_heartbeat_bridge_methods_error_for_a_scale_without_those_capabilities() {
        // Bookoo has no settable LCD and doesn't need a heartbeat — every
        // capability call surfaces an UnsupportedOnHardware error string.
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        for err in [
            bridge.enable_scale_lcd("grams").unwrap_err(),
            bridge.disable_scale_lcd().unwrap_err(),
            bridge.scale_heartbeat().unwrap_err(),
        ] {
            assert!(
                err.contains("scale_") || err.contains("connected scale"),
                "expected capability-named error: {err}"
            );
        }
    }

    #[test]
    fn enable_scale_lcd_on_decent_in_ounces_emits_the_ounces_packet() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        let json = bridge.enable_scale_lcd("ounces").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let commands = parsed["commands"].as_array().unwrap();
        assert_eq!(commands.len(), 1);
        // The wire bytes are the LCD_ENABLE_OUNCES constant; the JSON
        // encodes them as a u8 array under the serde-adjacent `content`
        // wrapper (`tag = "type", content = "content"`).
        let data: Vec<u8> = commands[0]["content"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
            .collect();
        assert_eq!(
            data,
            [0x03, 0x0A, 0x01, 0x01, 0x01, 0x01, 0x09],
            "expected LCD_ENABLE_OUNCES bytes"
        );
    }

    #[test]
    fn enable_scale_lcd_with_unknown_unit_errors() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        assert!(bridge.enable_scale_lcd("kilograms").is_err());
    }

    #[test]
    fn power_off_scale_on_decent_emits_the_power_off_packet() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        // Power-off is sent unconditionally on a Decent Scale; older
        // firmware silently no-ops on the byte sequence.
        let json = bridge.power_off_scale().expect("decent scale connected");
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let commands = parsed["commands"].as_array().unwrap();
        assert_eq!(commands.len(), 1);
        let data: Vec<u8> = commands[0]["content"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
            .collect();
        assert_eq!(
            data,
            [0x03, 0x0A, 0x02, 0x00, 0x00, 0x00, 0x0B],
            "expected POWER_OFF bytes"
        );
    }

    #[test]
    fn power_off_scale_errors_for_a_scale_without_power_off() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let err = bridge.power_off_scale().unwrap_err();
        assert!(
            err.contains("scale_power_off"),
            "error should name the feature: {err}"
        );
    }

    #[test]
    fn set_weight_unit_pref_validates_and_caches() {
        let bridge = CremaBridge::new();
        assert!(bridge.set_weight_unit_pref("ounces").is_ok());
        assert!(bridge.set_weight_unit_pref("grams").is_ok());
        assert!(bridge.set_weight_unit_pref("kilograms").is_err());
    }

    #[test]
    fn mmr_reg_mirror_covers_every_mmr_register() {
        // `MmrReg` is a hand-maintained mirror of `MmrRegister`. This builds
        // one `MmrReg` per `MmrRegister` variant — the match is exhaustive, so
        // adding a core register without a mirror variant fails to compile —
        // then asserts the mirror maps back to the same register, name and
        // count, catching any drift at `cargo test`.
        let mirror: Vec<(MmrReg, MmrRegister)> = MmrRegister::ALL
            .into_iter()
            .map(|core_reg| {
                let mirror = match core_reg {
                    MmrRegister::CpuBoardVersion => MmrReg::CpuBoardVersion,
                    MmrRegister::MachineModel => MmrReg::MachineModel,
                    MmrRegister::FirmwareVersion => MmrReg::FirmwareVersion,
                    MmrRegister::GhcInfo => MmrReg::GhcInfo,
                    MmrRegister::TankTempThreshold => MmrReg::TankTempThreshold,
                    MmrRegister::FanThreshold => MmrReg::FanThreshold,
                    MmrRegister::SerialNumber => MmrReg::SerialNumber,
                    MmrRegister::SteamFlow => MmrReg::SteamFlow,
                    MmrRegister::RefillKit => MmrReg::RefillKit,
                    MmrRegister::FlushFlowRate => MmrReg::FlushFlowRate,
                    MmrRegister::FlushTemp => MmrReg::FlushTemp,
                    MmrRegister::HotWaterFlowRate => MmrReg::HotWaterFlowRate,
                    MmrRegister::Phase1FlowRate => MmrReg::Phase1FlowRate,
                    MmrRegister::Phase2FlowRate => MmrReg::Phase2FlowRate,
                    MmrRegister::HotWaterIdleTemp => MmrReg::HotWaterIdleTemp,
                    MmrRegister::GhcMode => MmrReg::GhcMode,
                    MmrRegister::SteamHighFlowStart => MmrReg::SteamHighFlowStart,
                    MmrRegister::HeaterVoltage => MmrReg::HeaterVoltage,
                    MmrRegister::HeaterUp2Timeout => MmrReg::HeaterUp2Timeout,
                    MmrRegister::CalibrationFlowMultiplier => MmrReg::CalibrationFlowMultiplier,
                    MmrRegister::FlushTimeout => MmrReg::FlushTimeout,
                    MmrRegister::UsbChargerOn => MmrReg::UsbChargerOn,
                    MmrRegister::FeatureFlags => MmrReg::FeatureFlags,
                    MmrRegister::UserPresent => MmrReg::UserPresent,
                    MmrRegister::SteamTwoTapStop => MmrReg::SteamTwoTapStop,
                    MmrRegister::CupWarmerTemp => MmrReg::CupWarmerTemp,
                    MmrRegister::InactivitySleepTimeout => MmrReg::InactivitySleepTimeout,
                    MmrRegister::SetLocalTimeOfWeek => MmrReg::SetLocalTimeOfWeek,
                    MmrRegister::ScheduleEntry => MmrReg::ScheduleEntry,
                    MmrRegister::ScheduleControl => MmrReg::ScheduleControl,
                    MmrRegister::TargetMilkTemp => MmrReg::TargetMilkTemp,
                };
                (mirror, core_reg)
            })
            .collect();
        // One mirror variant per core register — no extras, none missing.
        assert_eq!(mirror.len(), MmrRegister::ALL.len());
        // Each mirror round-trips back to the register it was built from.
        for (mirror_reg, core_reg) in mirror {
            assert_eq!(MmrRegister::from(mirror_reg), core_reg);
        }
    }

    #[test]
    fn cal_sensor_mirror_covers_every_cal_target() {
        // As `mmr_reg_mirror_covers_every_mmr_register`, for `CalSensor` /
        // `CalTarget`: the exhaustive match fails to compile on drift.
        for target in [CalTarget::Flow, CalTarget::Pressure, CalTarget::Temperature] {
            let mirror = match target {
                CalTarget::Flow => CalSensor::Flow,
                CalTarget::Pressure => CalSensor::Pressure,
                CalTarget::Temperature => CalSensor::Temperature,
            };
            assert_eq!(CalTarget::from(mirror), target);
        }
    }

    #[test]
    fn machine_request_maps_to_the_expected_states() {
        assert_eq!(
            MachineState::from(MachineRequest::Flush),
            MachineState::HotWaterRinse
        );
        assert_eq!(
            MachineState::from(MachineRequest::Descale),
            MachineState::Descale
        );
        assert_eq!(
            MachineState::from(MachineRequest::Clean),
            MachineState::Clean
        );
    }

    /// Every `NotificationSource` the wasm enum can name — used to fuzz the
    /// bridge against malformed input on every characteristic.
    fn every_source() -> [NotificationSource; 12] {
        [
            NotificationSource::De1State,
            NotificationSource::De1ShotSample,
            NotificationSource::ScaleWeight,
            NotificationSource::ScaleCommand,
            NotificationSource::De1WaterLevels,
            NotificationSource::De1Version,
            NotificationSource::De1MmrRead,
            NotificationSource::De1Calibration,
            NotificationSource::De1ShotSettings,
            NotificationSource::De1ProfileHeader,
            NotificationSource::De1FrameAck,
            NotificationSource::De1HeaderAck,
        ]
    }

    #[test]
    fn on_notification_does_not_panic_on_an_empty_slice() {
        for source in every_source() {
            let bridge = CremaBridge::new();
            // A scale is connected so the ScaleWeight decode path is exercised
            // rather than being skipped for want of a scale.
            bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
            let out = bridge.on_notification(source, Vec::new(), 1_000.0);
            let parsed: serde_json::Value =
                serde_json::from_str(&out).expect("bridge returned malformed JSON");
            assert!(parsed.get("events").is_some());
            assert!(parsed.get("commands").is_some());
        }
    }

    #[test]
    fn on_notification_does_not_panic_on_garbage_bytes() {
        let garbage = vec![0xFF, 0x00, 0xAB, 0xCD, 0xEF, 0x13, 0x37];
        for source in every_source() {
            let bridge = CremaBridge::new();
            bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
            let out = bridge.on_notification(source, garbage.clone(), 2_000.0);
            let parsed: serde_json::Value =
                serde_json::from_str(&out).expect("bridge returned malformed JSON");
            assert!(parsed["events"].is_array());
        }
    }

    #[test]
    fn on_notification_reports_a_decode_error_for_a_truncated_state_packet() {
        let bridge = CremaBridge::new();
        // A one-byte StateInfo packet cannot be decoded — the bridge must
        // surface a DecodeError event, not panic or drop the input silently.
        let out = bridge.on_notification(NotificationSource::De1State, vec![0x01], 1_000.0);
        assert!(out.contains("DecodeError"));
    }

    #[test]
    fn signature_for_shot_matches_the_pinned_djb2_hex_digest() {
        // The TS `signatureForShot({completedAt:1.7e12, duration:30000,
        // profileName:'best of decent', finalWeight:36})` emits this
        // exact hex string. The Rust impl in `de1_domain` must agree
        // byte-for-byte; that's the contract callers depend on.
        let sig = signature_for_shot(
            1_700_000_000_000.0,
            30_000.0,
            Some("best of decent".to_owned()),
            Some(36.0),
        );
        assert_eq!(sig, "65946a11");
    }

    #[test]
    fn signature_for_shot_handles_a_null_profile_distinctly() {
        let named = signature_for_shot(
            1_700_000_000_000.0,
            30_000.0,
            Some("named".to_owned()),
            Some(36.0),
        );
        let unnamed = signature_for_shot(1_700_000_000_000.0, 30_000.0, None, Some(36.0));
        assert_ne!(named, unnamed);
    }

    #[test]
    fn signature_for_bean_is_case_insensitive_on_name_and_roaster() {
        let a = signature_for_bean(
            "Yirgacheffe".to_owned(),
            Some("Counter Culture".to_owned()),
            Some("2026-05-08".to_owned()),
        );
        let b = signature_for_bean(
            "yirgacheffe".to_owned(),
            Some("COUNTER CULTURE".to_owned()),
            Some("2026-05-08".to_owned()),
        );
        assert_eq!(a, b);
        // And matches the pinned TS digest.
        assert_eq!(a, "481def0f");
    }

    #[test]
    fn signature_for_roaster_collapses_separators_and_strips_punctuation() {
        let a = signature_for_roaster("Onyx Coffee Lab".to_owned());
        let b = signature_for_roaster("onyx-coffee_lab".to_owned());
        let c = signature_for_roaster("  ONYX   COFFEE.LAB ".to_owned());
        assert_eq!(a, b);
        assert_eq!(a, c);
        // Pinned TS digest.
        assert_eq!(a, "cf16b46a");
    }

    #[test]
    fn reconcile_shots_bridges_a_minimum_viable_payload() {
        // The shell hands its own `StoredShot[]` through as JSON.
        // Extra fields on `StoredShot` (`series`, `bean`, …) are
        // ignored by serde, so the minimum viable input only carries
        // the slim subset the planner reads.
        let payload = r#"{
            "local": [
                {"id": "shot:l-1", "completedAt": 1700000000000, "duration": 30000,
                 "profileName": "best of decent", "finalWeight": 36}
            ],
            "remote": [
                {"id": "r-1", "clock": 1700000000000, "duration_ms": 30000,
                 "profile_title": "best of decent", "final_weight_g": 36}
            ]
        }"#;
        let out = reconcile_shots(payload).expect("plan");
        let actions: serde_json::Value = serde_json::from_str(&out).unwrap();
        let arr = actions.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        // Unbound local + signature match → bind.
        assert_eq!(arr[0]["kind"], "bind");
        assert_eq!(arr[0]["localId"], "shot:l-1");
        assert_eq!(arr[0]["visualizerId"], "r-1");
    }

    #[test]
    fn reconcile_shots_surfaces_a_parse_error_for_malformed_input() {
        let err = reconcile_shots("not json").unwrap_err();
        assert!(!err.is_empty(), "the bridge should surface a parse reason");
    }

    #[test]
    fn on_notification_reports_a_decode_error_for_a_truncated_water_levels_packet() {
        let bridge = CremaBridge::new();
        let out = bridge.on_notification(NotificationSource::De1WaterLevels, vec![0x00], 1_000.0);
        assert!(out.contains("DecodeError"));
    }
}

// The SQLite history's dev oracle (#310 N7): dev and test builds only. Declared
// last, so the production bundle stays byte-identical: its panic locations
// carry this file's line numbers.
#[cfg(feature = "dev-oracle")]
mod history_oracle;

/// An action's confirm gate, the core's table (#602). See `de1_domain::confirm_gate`.
///
/// # Errors
/// Throws on malformed input.
#[wasm_bindgen(js_name = confirmGateJson)]
pub fn confirm_gate_json(input_json: &str) -> Result<String, String> {
    de1_domain::confirm_gate_json(input_json)
}

/// The words of a confirm (#602, X44): a `ConfirmQuestion` in, its
/// `ConfirmText` out.
///
/// # Errors
/// A malformed `input_json`.
#[wasm_bindgen(js_name = confirmTextJson)]
pub fn confirm_text_json(input_json: &str) -> Result<String, String> {
    de1_domain::confirm_text_json(input_json)
}
