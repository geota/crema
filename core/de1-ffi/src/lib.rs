//! # de1-ffi
//!
//! The UniFFI bridge: exposes [`de1_app::CremaCore`] to the Android (Kotlin)
//! shell. The bridge is deliberately thin — it wraps the core behind a mutex
//! and serializes the rich [`CoreOutput`](de1_app::CoreOutput) to JSON
//! ("Option S" encoding — every CoreOutput crosses as one JSON string).
//! Inputs are simple typed values UniFFI marshals natively.
//!
//! `unsafe` is unavoidable here — UniFFI generates the `extern "C"` FFI
//! scaffolding — which is why this crate opts out of the workspace's
//! `unsafe_code = "forbid"` lint (see `Cargo.toml`).
//!
//! ## Intentional parity gaps vs `de1-wasm` (RS3)
//!
//! `MachineRequest` IS mirrored here and functional — Android drives machine-state
//! transitions through `request_machine_state` (`MachineRequest::Idle` / `Sleep` /
//! `Espresso` / …). The one remaining export gap is the two diagnostic request
//! variants the web bridge carries but this one withholds: `ShortCal` / `SelfTest`
//! (`de1-wasm`'s `MachineRequest`). They are factory / diagnostic surfaces with no
//! Android UX; add them when one appears.
//!
//! Otherwise the shared `de1-app` / `de1-domain` logic is identical across shells —
//! only the thin per-shell *exports* differ, scoped to what each shell uses today.
//! Keep this list in sync as the Android surface grows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use de1_app::shot_start::StartOrigin;
use de1_app::{CoreOutput, CremaCore, DeviceKind, Source};
use de1_domain::Profile;
use de1_protocol::{CalTarget, MachineState, MmrRegister};

uniffi::setup_scaffolding!();

// Relay v4 secure channel (its own module and exports; see relay.rs).
mod relay;
mod relay_command;
mod relay_frame;

/// The error every fallible FFI export throws.
///
/// UniFFI's bindgen cannot lower a bare `String` throw type — it panics with
/// "unknown throw type: Some(String)" — so each fallible export returns this
/// instead. `#[uniffi(flat_error)]` keeps the wire shape minimal: only the
/// `Display` message crosses to Kotlin, surfaced as a thrown `CremaException`
/// carrying that text (the same message the old `String` error held).
#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum CremaError {
    /// A human-readable failure message from the core, serde, or argument
    /// validation.
    Failed(String),
}

impl std::fmt::Display for CremaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CremaError::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CremaError {}

impl From<String> for CremaError {
    fn from(message: String) -> Self {
        CremaError::Failed(message)
    }
}

/// Convert any `Display` error into a [`CremaError`] — the FFI-safe replacement
/// for the old `.map_err(crema_err)`.
fn crema_err<E: std::fmt::Display>(e: E) -> CremaError {
    CremaError::Failed(e.to_string())
}

/// How a remote's container pick ended (#677).
#[derive(uniffi::Enum)]
pub enum RelayedPick {
    /// Picked: a JSON [`CoreOutput`].
    Picked {
        /// The output to apply.
        output: String,
    },
    /// Nothing changed.
    Refused {
        /// Why, for the remote's user.
        reason: String,
    },
}

/// Which BLE characteristic an incoming notification came from — mirrors
/// [`de1_app::Source`] across the FFI boundary.
#[derive(uniffi::Enum)]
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
    /// The DE1 `ShotSettings` characteristic (`cuuid_0B`) — steam /
    /// hot-water / group-temp settings, notify + read.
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
    /// The dose scale's weight notification — mirrors
    /// `de1_app::Source::DoseScaleWeight` (#664).
    DoseScaleWeight,
    /// The dose scale's command notification — mirrors
    /// `de1_app::Source::DoseScaleCommand`.
    DoseScaleCommand,
    /// The dose scale's button characteristic — mirrors
    /// `de1_app::Source::DoseScaleButton`.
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
/// [`de1_protocol::MmrRegister`] across the FFI boundary.
#[derive(uniffi::Enum)]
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

/// One grinder notification's result ([`CremaBridge::on_grinder_notification`]).
#[derive(uniffi::Record)]
pub struct GrinderNotified {
    /// The JSON-encoded [`CoreOutput`], as `on_notification` returns it.
    pub output: String,
    /// The frames the core recorded in its capture for it, for the shell's
    /// own capture file: redacted and re-serialized by the grinder's driver,
    /// so they never hold its serial or Wi-Fi name. Never the raw bytes.
    /// Empty on a read-only mirror, or while a message is still arriving.
    pub capture: Vec<Vec<u8>>,
}

/// What a headless wake or sleep did — mirrors [`de1_app::HeadlessOutcome`]
/// across the FFI boundary.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlessOutcome {
    /// The write went out.
    Sent,
    /// Already awake (a wake) or asleep (a sleep): no write.
    AlreadyThere,
    /// Recorded, waiting: no ready link or state on it yet, an earlier
    /// write's report due, or a profile upload's guard.
    NotReady,
    /// A firmware flash holds the DE1.
    FirmwareUpdate,
    /// Recorded, waiting: a sleep would interrupt something, or a shot or a
    /// state request is on its way.
    Busy,
    /// A read-only mirror never writes to the machine.
    ReadOnly,
    /// The ask is no longer current: see [`CremaBridge::power_status`].
    Gone,
}

/// How a power intent ended — mirrors [`de1_app::PowerEnd`].
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEnd {
    /// The machine showed it; `sent`: its command went out.
    Answered { sent: bool },
    /// The machine went the other way by another hand.
    Overruled,
    /// A newer ask the other way replaced it.
    Superseded,
    /// Its link dropped before the machine showed it (a sleep, or a wake
    /// not sent).
    LinkLost,
    /// Someone at Crema's screen (a sleep only).
    Attended,
    /// Its deadline passed.
    Expired,
    /// Its asker withdrew it.
    Cancelled,
}

/// What became of a power intent — mirrors [`de1_app::PowerStatus`].
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerStatus {
    /// It stands, its command not out yet.
    Waiting,
    /// It stands, its command out.
    Sent,
    /// It ended.
    Ended { end: PowerEnd },
    /// Not known.
    Unknown,
}

impl From<de1_app::PowerStatus> for PowerStatus {
    fn from(status: de1_app::PowerStatus) -> Self {
        match status {
            de1_app::PowerStatus::Waiting => Self::Waiting,
            de1_app::PowerStatus::Sent => Self::Sent,
            de1_app::PowerStatus::Unknown => Self::Unknown,
            de1_app::PowerStatus::Ended(end) => Self::Ended {
                end: match end {
                    de1_app::PowerEnd::Answered { sent } => PowerEnd::Answered { sent },
                    de1_app::PowerEnd::Overruled => PowerEnd::Overruled,
                    de1_app::PowerEnd::Superseded => PowerEnd::Superseded,
                    de1_app::PowerEnd::LinkLost => PowerEnd::LinkLost,
                    de1_app::PowerEnd::Attended => PowerEnd::Attended,
                    de1_app::PowerEnd::Expired => PowerEnd::Expired,
                    de1_app::PowerEnd::Cancelled => PowerEnd::Cancelled,
                },
            },
        }
    }
}

impl From<de1_app::HeadlessOutcome> for HeadlessOutcome {
    fn from(outcome: de1_app::HeadlessOutcome) -> Self {
        match outcome {
            de1_app::HeadlessOutcome::Sent => Self::Sent,
            de1_app::HeadlessOutcome::AlreadyThere => Self::AlreadyThere,
            de1_app::HeadlessOutcome::NotReady => Self::NotReady,
            de1_app::HeadlessOutcome::FirmwareUpdate => Self::FirmwareUpdate,
            de1_app::HeadlessOutcome::Busy => Self::Busy,
            de1_app::HeadlessOutcome::ReadOnly => Self::ReadOnly,
            de1_app::HeadlessOutcome::Gone => Self::Gone,
        }
    }
}

/// The schedule's alarm as the shell armed it (B1-4): see
/// `de1_app::ScheduleTicket`.
#[derive(uniffi::Record)]
pub struct ScheduleTicket {
    /// The wake occurrence, local ms.
    pub occurrence_ms: i64,
    /// Its instant in the shell's zone, UTC ms.
    pub due_utc_ms: i64,
    /// The schedule revision it was armed under.
    pub revision: u64,
    /// The DE1 it was armed for (its Bluetooth address).
    pub machine: String,
}

/// The schedule's occurrence latch, local ms (B1-4): see
/// `CremaCore::schedule_latch`.
#[derive(uniffi::Record)]
pub struct ScheduleLatch {
    /// The latest wake occurrence fired.
    pub wake: Option<i64>,
    /// The latest sleep occurrence fired.
    pub sleep: Option<i64>,
}

/// A headless wake's or sleep's result ([`CremaBridge::headless_wake`],
/// [`CremaBridge::ask_headless_sleep`]).
#[derive(uniffi::Record)]
pub struct HeadlessResult {
    /// What it did.
    pub outcome: HeadlessOutcome,
    /// The intent it became, for [`CremaBridge::power_status`]; `None` when
    /// nothing stands for it (answered at once, read-only).
    pub intent: Option<u32>,
    /// The JSON-encoded [`CoreOutput`]: the one state write when `outcome`
    /// is `Sent`, else nothing.
    pub output: String,
}

/// A DE1 sensor the shell can ask the core to read calibration for — mirrors
/// [`de1_protocol::CalTarget`] across the FFI boundary.
#[derive(uniffi::Enum)]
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
#[derive(uniffi::Enum)]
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
        }
    }
}

/// Mint a fresh profile ID — a standard UUID v7 (RFC 9562, 2024) in
/// the 36-character dashed form, e.g.
/// `01910f80-7a3b-7c54-b2d1-23a4f8e9cd00`. The 48-bit timestamp prefix
/// makes IDs lexicographically sortable by creation time; the 74 random
/// bits keep collisions astronomical.
///
/// Used by the Android shell when creating, duplicating, or importing a
/// **custom** profile. Built-in IDs are pre-generated and live in
/// `core/de1-domain/profiles/builtin.json`, not minted at runtime.
/// Exposed at the top level rather than on [`CremaBridge`] so the shell
/// can call it without needing a core instance.
///
/// See [`de1_domain::new_profile_id`] for the canonical implementation.
#[uniffi::export]
pub fn new_profile_id() -> String {
    de1_domain::new_profile_id()
}

/// A stored capture inbox session entry's capture against the current
/// local cut. Needs no core: recovery delivers it before any resume.
#[uniffi::export]
pub fn recipe_entry_session_capture_json(
    entry_json: String,
    facts_json: String,
) -> Result<String, CremaError> {
    de1_app::recipe_entry_session_capture_json(&entry_json, &facts_json).map_err(crema_err)
}

/// A stored capture inbox unowned entry's ordinary `StoredShot` JSON.
#[uniffi::export]
pub fn recipe_entry_unowned_json(entry_json: String) -> Result<String, CremaError> {
    de1_app::recipe_entry_unowned_json(&entry_json).map_err(crema_err)
}

/// The refusal a recipe input gets when its close needs the cut's linked
/// group evidence (`de1_app::GROUP_EVIDENCE_REQUIRED`): the shell sends the
/// same input again with it. From the core, so no shell copies the text.
#[uniffi::export]
pub fn recipe_group_evidence_required() -> String {
    de1_app::GROUP_EVIDENCE_REQUIRED.to_owned()
}

/// The one line for `n` recipe changes waiting to be saved (X66): "N
/// waiting to be saved", or none at 0. From the core, so both shells say it
/// alike.
#[uniffi::export]
pub fn recipe_waiting_line(n: u32) -> Option<String> {
    de1_app::recipe_waiting_line(n)
}

/// A change refused because what just finished is still being saved.
#[uniffi::export]
pub fn recipe_still_saving() -> String {
    de1_app::STILL_SAVING.to_owned()
}

/// Mint a fresh stored-shot id — a UUID v7 carrying the `shot:` prefix, the
/// same minter the web wasm bridge uses. Exposed so Android stops producing
/// zero-entropy `shot:<epoch-ms>` ids (two shots finishing in the same
/// millisecond collide, and the format diverges from web's UUID-v7 ids in a
/// mixed history). See [`de1_domain::new_shot_id`] for the canonical
/// implementation.
#[uniffi::export]
pub fn new_shot_id() -> String {
    de1_domain::new_shot_id()
}

/// Compute the brew ratio (yield ÷ dose) for a pair of weights in grams.
/// Returns `None` when the ratio is undefined — non-positive dose,
/// non-finite operand, or non-finite quotient. The shell formats the
/// `1:N` label; this is just the number. Mirrors the wasm `brew_ratio`
/// so the web and Android shells share one implementation
/// (`de1_domain::brew_ratio`) — no drift in the ratio math.
#[uniffi::export]
pub fn brew_ratio(dose: f32, yield_out: f32) -> Option<f32> {
    de1_domain::brew_ratio(dose, yield_out)
}

/// The `1:N` label for a ratio (brew or hot-water): one decimal, a trailing
/// ".0" dropped (`1:3`, `1:2.5`), `1:—` when missing. See
/// [`de1_domain::ratio_label`].
#[uniffi::export]
pub fn ratio_label(ratio: Option<f32>) -> String {
    de1_domain::ratio_label(ratio)
}

/// The bag's remaining grams after a pulled shot debits `dose_g`, floored at 0
/// — `de1_domain::debit_remaining` so web + Android share one burn-down +
/// run-out rule. `None` means nothing to debit (already empty / bad dose): the
/// caller must not persist or touch `updated_at`. The shell owns the empty-bag
/// + rating prompts.
#[uniffi::export]
pub fn debit_remaining(remaining: f32, dose_g: f32) -> Option<f32> {
    de1_domain::debit_remaining(remaining, dose_g)
}

/// The grams a debit actually takes — [`de1_domain::debit_taken`]: what a shot
/// row records as its `bagDebit`.
#[uniffi::export]
pub fn debit_taken(remaining: f32, dose_g: f32) -> f32 {
    de1_domain::debit_taken(remaining, dose_g)
}

/// The bag's remaining grams after a shot moves off it —
/// [`de1_domain::credit_shot_debit`]: only the grams the row took go back,
/// capped at `bag_size`; an untracked bag gains nothing. `bag_debit` is `None`
/// for a row from before the field. `None` = no change to persist.
#[uniffi::export]
pub fn credit_shot_debit(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    dose_g: f32,
) -> Option<f32> {
    de1_domain::credit_shot_debit(remaining, bag_size, bag_debit, dose_g)
}

/// Re-settle a bag after a logged brew's dose edit —
/// [`de1_domain::resettle_remaining`] (only the net change moves; `None` =
/// nothing to persist, including an unchanged dose).
#[uniffi::export]
pub fn resettle_remaining(
    remaining: f32,
    bag_size: f32,
    bag_debit: Option<f32>,
    old_dose: f32,
    new_dose: f32,
) -> Option<f32> {
    de1_domain::resettle_remaining(remaining, bag_size, bag_debit, old_dose, new_dose)
}

/// What the row records as taken from its bag after that dose edit —
/// [`de1_domain::resettled_bag_debit`].
#[uniffi::export]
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
/// only what matching needs. See [`de1_domain::bean_tombstone`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the bean JSON is malformed.
#[uniffi::export]
pub fn bean_tombstone_json(bean_json: String, now_unix_ms: i64) -> Result<String, CremaError> {
    de1_domain::bean_tombstone_json(&bean_json, now_unix_ms).map_err(CremaError::from)
}

/// The row a roaster on Visualizer deleted on this device leaves (`Roaster`
/// JSON in and out): only what matching needs. See
/// [`de1_domain::roaster_tombstone`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the roaster JSON is malformed.
#[uniffi::export]
pub fn roaster_tombstone_json(
    roaster_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::roaster_tombstone_json(&roaster_json, now_unix_ms).map_err(CremaError::from)
}

/// The bag every new bag starts from (#621): a `BlankBeanInput` JSON (`id`,
/// `nowMs`) in, a `Bean` JSON out; 250 g, tracked, no roast date, not a
/// favourite. See [`de1_domain::blank_bean`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input, or one without `id` or `nowMs`.
#[uniffi::export]
pub fn blank_bean_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::blank_bean_json(&input_json).map_err(CremaError::from)
}

/// A profile with `yieldOut` kept equal to dose × ratio in ratio mode (#662):
/// every profile is saved through it, so a ratio profile's grams never go
/// stale.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn with_ratio_yield_json(profile_json: String) -> Result<String, CremaError> {
    de1_domain::with_ratio_yield_json(&profile_json).map_err(CremaError::from)
}

/// The profile editors' `g | 1:x` toggle (#662, `switch_yield_mode`):
/// `{ target, doseG?, fallbackG }` in, `{ target }` out.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn switch_yield_mode_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::switch_yield_mode_json(&input_json).map_err(CremaError::from)
}

/// The "This cup" chip, its list and the ready card's lines (#662,
/// `cup_view`): a `CupViewInput` JSON in, a `CupView` out.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn cup_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::cup_view_json(&input_json).map_err(CremaError::from)
}

/// The line a profile pick shows when it cleared this cup's changes (#662,
/// `cup_cleared_line`): a `CupClearedInput` JSON in, `{ line }` out.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn cup_cleared_line_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::cup_cleared_line_json(&input_json).map_err(CremaError::from)
}

/// The next cup's shot values with their sources (#659, `resolve_cup`): a
/// `CupInputs` JSON in, a `ResolvedCup` JSON out.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn resolve_cup_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::resolve_cup_json(&input_json).map_err(CremaError::from)
}

/// This cup's state machine over a list of events (#659): a `CupEndInput`
/// JSON in, a `CupEndOutput` JSON out. The shared conformance suite replays
/// it; the core runs the same rule on its own events.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn cup_end_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::cup_end_json(&input_json).map_err(CremaError::from)
}

/// The drink type an imported JSON profile gets (#660): `{ beverageType,
/// title }` in, the type's wire spelling out. The shared conformance suite
/// replays it; the import itself applies the same rule in the core.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn import_beverage_type_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::import_beverage_type_json(&input_json).map_err(CremaError::from)
}

/// A new bag copied from a bean (`Bean` JSON in and out): `new_id`,
/// "<name> (copy)", `now_unix_ms` stamps, and no Visualizer id,
/// Beanconqueror id, photo ref, tombstone, archive or pin. See
/// [`de1_domain::duplicate_bean`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the bean JSON is malformed.
#[uniffi::export]
pub fn duplicate_bean_json(
    bean_json: String,
    new_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::duplicate_bean_json(&bean_json, &new_id, now_unix_ms).map_err(CremaError::from)
}

/// Merge an imported bean library into the local one — the rule both shells
/// use (newer `updated_at` wins for a shared id, a tie keeps local, an older
/// row never resurrects a local tombstone; Beanconqueror re-import, roaster
/// repoint and (roaster, name, roast date) dedupe). Input
/// `{incomingBeans, incomingRoasters, libraryBeans, libraryRoasters}`, output
/// a `BeanImportMerge` JSON. See [`de1_domain::merge_bean_import`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the payload JSON is malformed.
#[uniffi::export]
pub fn merge_bean_import_json(payload: String) -> Result<String, CremaError> {
    de1_domain::merge_bean_import_json(&payload).map_err(CremaError::from)
}

/// A bean with its Frozen switch set (`Bean` JSON in and out): freeze stamps
/// today, defrost stamps `defrosted_on` and keeps `frozen_on`, refreeze
/// carries the earlier frozen span; days off roast never moves. See
/// [`de1_domain::set_bean_frozen`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the bean JSON is malformed.
#[uniffi::export]
pub fn set_bean_frozen_json(
    bean_json: String,
    frozen: bool,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::set_bean_frozen_json(&bean_json, frozen, now_unix_ms).map_err(CremaError::from)
}

/// A bag editor's Save (`Bean` JSON in and out): the fields the user changed
/// (`edited_json` against `base_json`, the bag the editor opened on) applied
/// onto `current_json`, the bag as stored now, so a debit or a sync during
/// the edit stands. `updated_at` is bumped when anything changed. See
/// [`de1_domain::merge_bean_edit`].
///
/// # Errors
///
/// Returns a [`CremaError`] when a bean JSON is malformed.
#[uniffi::export]
pub fn merge_bean_edit_json(
    base_json: String,
    edited_json: String,
    current_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::merge_bean_edit_json(&base_json, &edited_json, &current_json, now_unix_ms)
        .map_err(CremaError::from)
}

/// A roaster editor's Save (`Roaster` JSON in and out) — the
/// [`merge_bean_edit_json`] rule for a roaster. See
/// [`de1_domain::merge_roaster_edit`].
///
/// # Errors
///
/// Returns a [`CremaError`] when a roaster JSON is malformed.
#[uniffi::export]
pub fn merge_roaster_edit_json(
    base_json: String,
    edited_json: String,
    current_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::merge_roaster_edit_json(&base_json, &edited_json, &current_json, now_unix_ms)
        .map_err(CremaError::from)
}

/// A profile editor's Save (profile JSON in and out), field by field: the
/// fields the user changed onto the stored profile, the body (segments and
/// preinfusion count) whole. See [`de1_domain::merge_profile_edit`].
///
/// # Errors
///
/// Returns a [`CremaError`] when a profile JSON is malformed.
#[uniffi::export]
pub fn merge_profile_edit_json(
    base_json: String,
    edited_json: String,
    current_json: String,
) -> Result<String, CremaError> {
    de1_domain::merge_profile_edit_json(&base_json, &edited_json, &current_json)
        .map_err(CremaError::from)
}

/// The "≈N brews left" estimate — [`de1_domain::brews_remaining_estimate`]
/// (the bag's newest ≤10 doses, newest first; 18 g fallback).
#[uniffi::export]
pub fn brews_remaining_estimate(remaining_g: f32, recent_doses: Vec<f32>) -> u32 {
    de1_domain::brews_remaining_estimate(remaining_g, &recent_doses)
}

/// How much is left in a bag, as `BagStock` JSON — [`de1_domain::bag_stock`].
/// Mirrors the wasm `bagStockJson`.
#[uniffi::export]
pub fn bag_stock_json(remaining_g: f32, bag_size_g: f32, recent_doses: Vec<f32>) -> String {
    de1_domain::bag_stock_json(remaining_g, bag_size_g, &recent_doses)
}

/// Restore a backup's Visualizer prefs over the current ones without silently
/// widening sharing; returns `GuardedVisualizerPrefs` JSON. Mirrors the wasm
/// `guardRestoredVisualizerPrefs`; see [`de1_domain::guard_restored_visualizer_prefs`].
#[uniffi::export]
pub fn guard_restored_visualizer_prefs(
    current_json: String,
    incoming_json: String,
) -> Result<String, CremaError> {
    de1_domain::guard_restored_visualizer_prefs_json(&current_json, &incoming_json)
        .map_err(crema_err)
}

/// Derive the History stat strip over a JSON array of light per-shot
/// tuples (`ShotStatInput`); returns `HistoryStats` JSON. One
/// derivation for every shell (review #41: Android ignored the
/// peak-weight yield fallback the web applied). See
/// [`de1_domain::history_stats`].
#[uniffi::export]
pub fn history_stats(shots_json: String) -> Result<String, CremaError> {
    let shots: Vec<de1_domain::ShotStatInput> =
        serde_json::from_str(&shots_json).map_err(crema_err)?;
    serde_json::to_string(&de1_domain::history_stats(&shots)).map_err(crema_err)
}

/// Derive the method-aware History stat strip over a JSON array of
/// `BrewStatInput`; returns `BrewHistoryStats` JSON. The Brew Log
/// sibling of [`history_stats`] — see [`de1_domain::brew_history_stats`]
/// for the mixed-set scoping rules.
#[uniffi::export]
pub fn brew_history_stats(brews_json: String) -> Result<String, CremaError> {
    let brews: Vec<de1_domain::BrewStatInput> =
        serde_json::from_str(&brews_json).map_err(crema_err)?;
    serde_json::to_string(&de1_domain::brew_history_stats(&brews)).map_err(crema_err)
}

/// The method-aware brew ratio — espresso speaks yield-out, filter
/// methods water-in (yield fallback). `method` absent/empty = espresso.
/// See [`de1_domain::ratio_for_method`].
#[uniffi::export]
pub fn ratio_for_method(
    method: Option<String>,
    dose: Option<f32>,
    water_g: Option<f32>,
    yield_g: Option<f32>,
) -> Option<f32> {
    de1_domain::ratio_for_method(method.as_deref(), dose, water_g, yield_g)
}

/// Canonicalize a brew-method string for storage (trim / lowercase /
/// separators → `_`), or `None` for an effectively empty input.
#[uniffi::export]
pub fn normalize_brew_method(raw: String) -> Option<String> {
    de1_domain::normalize_brew_method(&raw)
}

/// The curated brew-method presets (`BrewMethodPreset` JSON array — id +
/// seed dose / water / yield / temp), in display order. Mirrors the wasm
/// `brewMethodPresets`; see [`de1_domain::brew_method_presets_json`].
#[uniffi::export]
pub fn brew_method_presets_json() -> String {
    de1_domain::brew_method_presets_json()
}

/// Seed the Log-brew form: takes `BrewLogSeedInput` JSON, returns
/// `BrewLogSeeds` JSON. See [`de1_domain::brew_log_seeds`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn brew_log_seeds_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::brew_log_seeds_json(&input_json).map_err(CremaError::from)
}

/// The grinder and grind a logged brew records: a `BrewLogGrindInput` JSON
/// in, a `BrewLogGrind` JSON out. See [`de1_domain::brew_log_grind`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn brew_log_grind_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::brew_log_grind_json(&input_json).map_err(CremaError::from)
}

/// Mint a `recipe:<uuid-v7>` id for a new brew recipe.
#[uniffi::export]
pub fn new_recipe_id() -> String {
    de1_domain::new_recipe_id()
}

/// The curated presets followed by the user's live custom methods
/// (`CustomBrewMethod` JSON array in, `BrewMethodPreset` JSON array out).
/// Mirrors the wasm `brewMethodPresetsWithCustom`; see
/// [`de1_domain::brew_method_presets_with_custom`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn brew_method_presets_with_custom_json(custom_json: String) -> Result<String, CremaError> {
    de1_domain::brew_method_presets_with_custom_json(&custom_json).map_err(CremaError::from)
}

/// The seeds a custom method's style stands in with (`"percolation"` |
/// `"immersion"` | `"pressure"` | `"cold"` → `BrewMethodPreset` JSON). See
/// [`de1_domain::brew_method_style_seeds`].
///
/// # Errors
///
/// Returns a [`CremaError`] for an unknown style.
#[uniffi::export]
pub fn brew_method_style_seeds_json(style: String) -> Result<String, CremaError> {
    de1_domain::brew_method_style_seeds_json(&style).map_err(CremaError::from)
}

/// Mint a `custom:<uuid-v7>` id for a new user-defined brew method.
#[uniffi::export]
#[must_use]
pub fn new_custom_method_id() -> String {
    de1_domain::new_custom_method_id()
}

/// Whether `method` is a user-defined method id (`custom:` namespace).
#[uniffi::export]
#[must_use]
pub fn is_custom_method_id(method: String) -> bool {
    de1_domain::is_custom_method_id(&method)
}

/// Validate a custom method's name (`CustomMethodLabelInput` JSON in,
/// `CustomMethodLabelCheck` JSON out). See
/// [`de1_domain::validate_custom_method_label`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn validate_custom_method_label_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::validate_custom_method_label_json(&input_json).map_err(CremaError::from)
}

/// The built-in brew recipe catalogue (`BrewRecipe` JSON array) — real,
/// credited recipes, read-only. Mirrors the wasm `builtinBrewRecipesJson`;
/// see [`de1_domain::builtin_brew_recipes`].
#[uniffi::export]
#[must_use]
pub fn builtin_brew_recipes_json() -> String {
    de1_domain::builtin_brew_recipes_json()
}

/// Whether `id` names a built-in (read-only) brew recipe. See
/// [`de1_domain::is_builtin_recipe`].
#[uniffi::export]
#[must_use]
pub fn is_builtin_recipe(id: String) -> bool {
    de1_domain::is_builtin_recipe(&id)
}

/// The id of `method`'s default built-in recipe, or `None` for a method
/// without one (espresso, drip, free text). See
/// [`de1_domain::default_builtin_recipe_id`].
#[uniffi::export]
#[must_use]
pub fn default_builtin_recipe_id(method: String) -> Option<String> {
    de1_domain::default_builtin_recipe_id(&method).map(str::to_owned)
}

/// An editable copy of a recipe (`BrewRecipe` JSON in and out): `new_id`,
/// "<name> (copy)", credit "Adapted from …", same source URL. See
/// [`de1_domain::duplicate_recipe`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the recipe JSON is malformed.
#[uniffi::export]
pub fn duplicate_recipe_json(
    recipe_json: String,
    new_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::duplicate_recipe_json(&recipe_json, &new_id, now_unix_ms).map_err(CremaError::from)
}

/// The one bridge to the core's pure recipe functions (`recipes-unified.md`
/// §12): call `fn_name` with a JSON input, get its JSON output. See
/// [`de1_domain::recipe_call`].
///
/// # Errors
/// Returns a [`CremaError`] on an unknown `fn_name` or malformed input.
#[uniffi::export]
pub fn recipe_call(fn_name: String, input_json: String) -> Result<String, CremaError> {
    de1_domain::recipe_call(&fn_name, &input_json).map_err(crema_err)
}

/// The functions [`recipe_call`] answers. The conformance runner sends a
/// vector file through `recipeCall` when its `fn` is listed here.
#[uniffi::export]
#[must_use]
pub fn recipe_call_fns() -> Vec<String> {
    de1_domain::recipe_call_fns()
}

/// Clean a stored recipe library on load (`RecipeLibrary` JSON in,
/// `RecipeLibraryMigration` JSON out). See
/// [`de1_domain::migrate_recipe_library`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the library JSON is malformed.
#[uniffi::export]
pub fn migrate_recipe_library_json(library_json: String) -> Result<String, CremaError> {
    de1_domain::migrate_recipe_library_json(&library_json).map_err(CremaError::from)
}

/// A recipe's estimated run time (`BrewRecipe` JSON in): a
/// `RecipeTimeEstimate` JSON (`totalMs`, `openEnded` — render "~m:ss", with
/// a trailing "+" when open-ended), or `null` when no step carries a
/// duration (show no estimate). See
/// [`de1_domain::BrewRecipe::estimated_duration`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the recipe JSON is malformed.
#[uniffi::export]
pub fn recipe_estimated_duration_json(recipe_json: String) -> Result<Option<String>, CremaError> {
    de1_domain::recipe_estimated_duration_json(&recipe_json).map_err(CremaError::from)
}

/// Brew's selection and mode from what the shell stored (brew modes §2):
/// a `BrewSelectionInput` JSON (`activeProfileId`, `activeRecipeId`,
/// `recipeLive`) in, a `BrewSelectionView` JSON (`selection`, `mode`) out.
/// A stored profile with no recipe (every install from before brew modes)
/// reads as a profile selection. See [`de1_domain::brew_selection`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn brew_selection_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::brew_selection_view_json(&input_json).map_err(CremaError::from)
}

/// What to store after a pick on this device: a `BrewPickInput` JSON
/// (`stored`, `pick`) in, a `StoredBrewSelection` JSON out. A profile clears
/// the recipe; a recipe keeps the profile. See
/// [`de1_domain::pick_brew_selection`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn pick_brew_selection_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::pick_brew_selection_json(&input_json).map_err(CremaError::from)
}

/// What a remote stores when the hub's active profile reaches it: a
/// `HubProfileInput` JSON (`stored`, `hubProfileId`) in, a
/// `StoredBrewSelection` JSON out. The profile follows the hub; the recipe,
/// and so Manual, stays. See [`de1_domain::follow_hub_profile`]. Android
/// only: the web has no remote.
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn follow_hub_profile_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::follow_hub_profile_json(&input_json).map_err(CremaError::from)
}

/// The picker lock (brew modes §4): a `BrewPickLockInput` JSON
/// (`shotRunning`, `guidedBrewRunning`) in, a `BrewPickLock` JSON (`reason`,
/// `recipesLocked`, `note`) out, or `null` when the rows are enabled. A lock
/// always disables the profile rows; a shot leaves the recipe rows open, a
/// guided brew here closes them too. The hub refuses a remote's
/// `setActiveProfile` with the note. See [`de1_domain::brew_pick_lock`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the input JSON is malformed.
#[uniffi::export]
pub fn brew_pick_lock_json(input_json: String) -> Result<Option<String>, CremaError> {
    de1_domain::brew_pick_lock_json(&input_json).map_err(CremaError::from)
}

/// A recipe's header summary (`BrewRecipe` JSON in, `RecipeSummary` JSON
/// out): name, method, dose, water, temperature, estimated time and step
/// count. See [`de1_domain::recipe_summary`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the recipe JSON is malformed.
#[uniffi::export]
pub fn recipe_summary_json(recipe_json: String) -> Result<String, CremaError> {
    de1_domain::recipe_summary_json(&recipe_json).map_err(CremaError::from)
}

/// The planned-vs-poured staircase (`StairSegment` JSON array) from a
/// `StageMark` JSON array, ending at `end_ms`. See
/// [`de1_domain::planned_staircase`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the marks JSON is malformed.
#[uniffi::export]
pub fn planned_staircase_json(marks_json: String, end_ms: i64) -> Result<String, CremaError> {
    de1_domain::planned_staircase_json(&marks_json, u64::try_from(end_ms).unwrap_or(0))
        .map_err(CremaError::from)
}

/// The largest finite planned target in a `StageMark` JSON array, or 0.
/// See [`de1_domain::max_planned_target`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the marks JSON is malformed.
#[uniffi::export]
pub fn max_planned_target_json(marks_json: String) -> Result<f32, CremaError> {
    de1_domain::max_planned_target_json(&marks_json).map_err(CremaError::from)
}

/// Guided-brew cue sound when the user never chose — see
/// [`de1_domain::app_settings::DEFAULT_BREW_CUE_SOUND`].
#[uniffi::export]
#[must_use]
pub fn default_brew_cue_sound() -> bool {
    de1_domain::app_settings::DEFAULT_BREW_CUE_SOUND
}

/// Guided-brew cue haptics when the user never chose — see
/// [`de1_domain::app_settings::DEFAULT_BREW_CUE_HAPTICS`].
#[uniffi::export]
#[must_use]
pub fn default_brew_cue_haptics() -> bool {
    de1_domain::app_settings::DEFAULT_BREW_CUE_HAPTICS
}

/// The default settings bundle (`CommonSettings` JSON) both shells build
/// their defaults from. See [`de1_domain::app_settings::default_common_settings`].
#[uniffi::export]
#[must_use]
pub fn default_common_settings_json() -> String {
    de1_domain::app_settings::default_common_settings_json()
}

/// Read a stored or restored settings blob (any JSON) into a sanitized
/// `CommonSettings` JSON: a wrong-typed field falls back to its default, bad
/// values are repaired. See [`de1_domain::app_settings::sanitize_common_settings`].
#[uniffi::export]
#[must_use]
pub fn sanitize_common_settings_json(blob_json: String) -> String {
    de1_domain::app_settings::sanitize_common_settings_json(&blob_json)
}

/// The grinder catalogue (`CatalogueGrinderInfo[]` JSON, #488): maker,
/// model, aliases, kind, and a scale only where verified, with its source.
/// See [`de1_domain::grinder_catalogue`].
#[uniffi::export]
#[must_use]
pub fn grinder_catalogue_json() -> String {
    de1_domain::grinder_catalogue_json()
}

/// The type-or-pick box (#488): owned grinders not in `exclude_ids_json`,
/// then catalogue entries, then archived grinders (`GrinderMatch[]` JSON).
/// See [`de1_domain::match_grinders`].
///
/// # Errors
/// When the grinders aren't a `Grinder[]` JSON.
#[uniffi::export]
pub fn match_grinders_json(
    query: String,
    grinders_json: String,
    exclude_ids_json: String,
) -> Result<String, CremaError> {
    de1_domain::match_grinders_json(&query, &grinders_json, &exclude_ids_json).map_err(crema_err)
}

/// Add a grinder from the catalogue (`catalogue_id`, empty for none) or a
/// typed name, reviving an archived record (#488): a `GrinderAdd` JSON or
/// `null`. See [`de1_domain::add_grinder`].
///
/// # Errors
/// When the grinders aren't a `Grinder[]` JSON.
#[uniffi::export]
pub fn add_grinder_json(
    grinders_json: String,
    name: String,
    catalogue_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::add_grinder_json(&grinders_json, &name, &catalogue_id, now_unix_ms)
        .map_err(crema_err)
}

/// Add **another** grinder of an owned model (#488 follow-up 18: two Niche
/// Zeros): an archived one of that model comes back, else a new record
/// "‹name› 2" with its own id. A `GrinderAdd` JSON or `null`. See
/// [`de1_domain::add_another_grinder`].
///
/// # Errors
/// When the grinders aren't a `Grinder[]` JSON.
#[uniffi::export]
pub fn add_another_grinder_json(
    grinders_json: String,
    name: String,
    catalogue_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::add_another_grinder_json(&grinders_json, &name, &catalogue_id, now_unix_ms)
        .map_err(crema_err)
}

/// A grinder name as stored (REVIEW-513 follow-up 1): control characters,
/// newlines included, become one space, and the ends are trimmed. See
/// [`de1_domain::clean_grinder_name`].
#[uniffi::export]
#[must_use]
pub fn clean_grinder_name(name: String) -> String {
    de1_domain::clean_grinder_name(&name)
}

/// The newest shot grind for a grinder among a bag's last grinds, by id or
/// by its own name or a catalogue alias of that model, never a numbered
/// second unit's (REVIEW-CORE M1, #488 follow-up 43): `{lastGrinds,
/// grinder}` in, a `LastGrind` JSON or `null` out. See
/// [`de1_domain::newest_shot_grind`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn newest_shot_grind_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::newest_shot_grind_json(&input_json).map_err(crema_err)
}

/// A bag's shot rows grouped into the newest grind per grinder, as the
/// history does (REVIEW-CORE M1): a `LastGrindRow[]` JSON in, a
/// `LastGrind[]` JSON out. See [`de1_domain::last_grinds_from_rows`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn last_grinds_from_rows_json(rows_json: String) -> Result<String, CremaError> {
    de1_domain::last_grinds_from_rows_json(&rows_json).map_err(crema_err)
}

/// Brew's grinder picker rows for the selected bag (REVIEW-CORE M1):
/// `{grinders, bag, lastGrinds}` in, a `GrinderPickRow[]` JSON out. See
/// [`de1_domain::grinder_pick_rows`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn grinder_pick_rows_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::grinder_pick_rows_json(&input_json).map_err(crema_err)
}

/// The bag editor's new row for a grinder, seeded from the newest shot
/// (REVIEW-CORE M1): `{grinder, lastGrinds}` in, a `BagGrind` JSON out. See
/// [`de1_domain::new_bag_grind_row`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn new_bag_grind_row_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::new_bag_grind_row_json(&input_json).map_err(crema_err)
}

/// The yield target in grams (#658): `{ target: { mode, value }, doseG?,
/// fallbackG }` in, `{ yieldG }` out. A ratio is dose × ratio, rounded up to
/// the tenth and held in the Quick Controls yield range; no usable dose gives
/// the fallback. See [`de1_domain::resolve_yield_g`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn resolve_yield_g_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::resolve_yield_g_json(&input_json).map_err(crema_err)
}

/// Correct a stored shot's dose (#664): `{ shot, doseG }` in, an
/// `EditedShotDose` JSON (`shot`, `ratio`, `ratioLabel`) out. The source
/// becomes typed; the weighed capture, the yield and its target stay. See
/// [`de1_domain::edit_shot_dose`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn edit_shot_dose_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::edit_shot_dose_json(&input_json).map_err(crema_err)
}

/// A shot's TDS and extraction as its draft leaves them (#767): a
/// `ShotExtractionInput` JSON in, a `ShotExtraction` JSON out. See
/// [`de1_domain::shot_extraction`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn shot_extraction_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::shot_extraction_json(&input_json).map_err(crema_err)
}

/// Shot detail's dose line with its source (#666, X43): `{ dose,
/// doseSource, doseWeighed, weightUnit }` in, `{ line }` out ("18.4 g ·
/// typed (weighed 18.1 g)", or null with no dose). See
/// [`de1_domain::dose_provenance_line`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn dose_provenance_line_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::dose_provenance_line_json(&input_json).map_err(crema_err)
}

/// Brew's weight tile replayed over JSON (#666, the conformance suite): see
/// [`de1_domain::weight_chip_json`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn weight_chip_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::weight_chip_json(&input_json).map_err(crema_err)
}

/// What a tap on Brew's weight tile does, for a profile and a recipe: see
/// [`de1_domain::weight_tile_tap`]. Sends nothing.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn weight_tile_tap_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::weight_tile_tap_json(&input_json).map_err(crema_err)
}

/// The one-scale dose offer replayed over JSON (#665, the conformance
/// suite): see [`de1_domain::cup_dose_offer_json`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn cup_dose_offer_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::cup_dose_offer_json(&input_json).map_err(crema_err)
}

/// The actions a scale role's buttons may be set to (#664): `{ role }` in,
/// the `ButtonAction` array out. See [`de1_domain::button_actions_for`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn button_actions_for_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::button_actions_for_json(&input_json).map_err(crema_err)
}

/// A `ScaleRole` from its JSON spelling (`"cup"`, `"dose"`).
fn scale_role(role: &str) -> Result<de1_domain::ScaleRole, CremaError> {
    serde_json::from_value(serde_json::Value::String(role.to_owned()))
        .map_err(|e| crema_err(format!("scale role {role:?}: {e}")))
}

/// Whether a save loads what it saved (#646, #611): a `SaveLoadInput` JSON
/// (`origin`, `lock`, both required) in, a `SaveLoadPlan` JSON (`load`,
/// `offerLoadNow`, `note`) out. See [`de1_domain::save_load_plan`].
///
/// # Errors
/// On malformed input, or one without `origin` or `lock`.
#[uniffi::export]
pub fn save_load_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::save_load_plan_json(&input_json).map_err(crema_err)
}

/// Whether an explicit profile load goes ahead (#650): a `ProfileLoadInput`
/// JSON (`lock`, required) in, a `ProfileLoadVerdict` JSON (`load`,
/// `message`) out; refused with the pick lock's note while a shot or a
/// guided brew runs. See [`de1_domain::profile_load_verdict`].
///
/// # Errors
/// On malformed input, or one without `lock`.
#[uniffi::export]
pub fn profile_load_verdict_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::profile_load_verdict_json(&input_json).map_err(crema_err)
}

/// Whether shots may go up to Visualizer now (#628): a `ShotPushInput` JSON
/// in, a JSON boolean out (signed in, the shots direction pushes, uploads not
/// held). See [`de1_domain::can_push_shots`].
///
/// # Errors
/// On malformed input, or one missing a field.
#[uniffi::export]
pub fn can_push_shots_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::can_push_shots_json(&input_json).map_err(crema_err)
}

/// Whether "Delete on Visualizer too" is offered for a shot (#628): a
/// `RemoteDeleteInput` JSON in, a JSON boolean out. See
/// [`de1_domain::can_delete_remote`].
///
/// # Errors
/// On malformed input, or one missing a field.
#[uniffi::export]
pub fn can_delete_remote_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::can_delete_remote_json(&input_json).map_err(crema_err)
}

/// Whether a Visualizer sync direction pushes (`backup` / `two-way`, #628).
#[uniffi::export]
pub fn direction_pushes(direction: String) -> bool {
    de1_domain::direction_pushes(&direction)
}

/// Whether a Visualizer sync direction pulls (`pull` / `two-way`, #628).
#[uniffi::export]
pub fn direction_pulls(direction: String) -> bool {
    de1_domain::direction_pulls(&direction)
}

/// Whether Visualizer uploads wait for the account (#628): unconfirmed, or a
/// change unanswered.
#[uniffi::export]
pub fn uploads_held(account_unconfirmed: bool, account_change_ask: bool) -> bool {
    de1_domain::uploads_held(de1_domain::UploadHold {
        account_unconfirmed,
        account_change_ask,
    })
}

/// Whether the backup reminder shows (#619): a `BackupReminderInput` JSON in,
/// a JSON boolean out. See [`de1_domain::backup_reminder_due`].
///
/// # Errors
/// On malformed input, or one without `nowMs`.
#[uniffi::export]
pub fn backup_reminder_due_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::backup_reminder_due_json(&input_json).map_err(crema_err)
}

/// Whether the automatic Drive copy is due (#619): an `AutoBackupDueInput`
/// JSON in, a JSON boolean out. See [`de1_domain::auto_backup_due`].
///
/// # Errors
/// On malformed input, or one without `nowMs` or `weekly`.
#[uniffi::export]
pub fn auto_backup_due_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::auto_backup_due_json(&input_json).map_err(crema_err)
}

/// Whether to hold the screen awake (#615): a `ScreenHoldInput` JSON in, a
/// JSON boolean out. See [`de1_domain::holds_screen`].
///
/// # Errors
/// On malformed input, or one missing a flag.
#[uniffi::export]
pub fn holds_screen_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::holds_screen_json(&input_json).map_err(crema_err)
}

/// Display-only idle deadlines (#961): `IdleDisplayInput` JSON in,
/// `IdleDisplayDecision` JSON out.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn idle_display_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::idle_display_json(&input_json).map_err(crema_err)
}

/// The timed "Keep screen awake" choices, minutes, ascending (X41). See
/// [`de1_domain::keep_awake_minute_choices`].
#[uniffi::export]
pub fn keep_awake_minute_choices(saver_min: u32, chosen: Option<u32>) -> Vec<u32> {
    de1_domain::keep_awake_minute_choices(saver_min, chosen)
}

/// The minutes a timed "Keep screen awake" hold runs (X41). See
/// [`de1_domain::keep_awake_effective_minutes`].
#[uniffi::export]
pub fn keep_awake_effective_minutes(minutes: u32, saver_min: u32) -> u32 {
    de1_domain::keep_awake_effective_minutes(minutes, saver_min)
}

/// A setting row's words (#782): a `SettingCopyInput` JSON in, a
/// `SettingCopy` JSON out. See [`de1_domain::setting_copy`].
///
/// # Errors
/// On malformed input, or a setting with no copy in the core.
#[uniffi::export]
pub fn setting_copy_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::setting_copy_json(&input_json).map_err(crema_err)
}

/// The finishes the steam calibration sheet offers, °C (#848). See
/// [`de1_domain::STEAM_FINISHES_C`].
#[uniffi::export]
pub fn steam_finishes_c() -> Vec<f32> {
    de1_domain::STEAM_FINISHES_C.to_vec()
}

/// Whether the app may start a flow (#653): a `StartPolicyInput` JSON
/// (`{"ghcInfo": n | null}`) in, a JSON `StartPolicy` out. See
/// [`de1_domain::start_policy`]. The live policy is the core's
/// (`CremaBridge::start_policy`, `Event::StartPolicyChanged`).
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn start_policy_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::start_policy_json(&input_json).map_err(crema_err)
}

/// The quiet hint for a flow that hasn't begun on a machine that may be
/// waiting for its group-head press (#808, #811): a `StartHintInput` JSON
/// (`{"state": "Steam", "policy": "Unknown"}`) in, a JSON string (or `null`)
/// out. See [`de1_domain::start_hint`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn start_hint_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::start_hint_json(&input_json).map_err(crema_err)
}

/// The words for a time to ready (#671): a `TimeToReadyView` JSON in, a JSON
/// `TtrCopy` out. See [`de1_domain::time_to_ready_copy`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn time_to_ready_copy_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::time_to_ready_copy_json(&input_json).map_err(crema_err)
}

/// A time to ready `elapsed_ms` after it came (#1485), for a screen that
/// counts the seconds itself: a `TimeToReadyView` JSON in, a JSON `TtrTick`
/// out. See [`de1_domain::time_to_ready_tick`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn time_to_ready_tick_json(input_json: String, elapsed_ms: u32) -> Result<String, CremaError> {
    de1_domain::time_to_ready_tick_json(&input_json, elapsed_ms).map_err(crema_err)
}

/// The usual warm-up of machine `serial` (its `MachineModel` in `model`, when
/// read) from `head_c` to Ready at `target_c`, seconds. See [`de1_domain::typical_warmup_s`].
#[uniffi::export]
pub fn typical_warmup_s(
    model_json: String,
    serial: u32,
    model: Option<u32>,
    head_c: f32,
    target_c: f32,
) -> Option<u32> {
    de1_domain::typical_warmup_s(&model_json, serial, model, head_c, target_c)
}

/// The home-screen widget's snapshot to store (#824), or `null` when
/// nothing worth storing changed. See [`de1_domain::widget_record_json`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn widget_record_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::widget_record_json(&input_json).map_err(crema_err)
}

/// What the home-screen widget shows at `now_ms` (#824), as a JSON
/// `WidgetView`. See [`de1_domain::widget_view_json`].
///
/// # Errors
/// On malformed `clock_json`; a bad snapshot reads as Not connected.
#[uniffi::export]
pub fn widget_view_json(
    snapshot_json: Option<String>,
    clock_json: String,
    now_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::widget_view_json(snapshot_json.as_deref(), &clock_json, now_ms).map_err(crema_err)
}

/// Machine overlay lines for both savers (#829), from `SaverSnapshot` and
/// optional `TimeToReadyView`, encoded as JSON.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_status_lines_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_status_lines_json(&input_json).map_err(crema_err)
}

/// Bean overlay for both savers (#829): `SaverBeanLine` JSON or `null`.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_bean_line_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_bean_line_json(&input_json).map_err(crema_err)
}

/// The Open-Meteo search for a typed place (#830): a name in, a URL or `null`
/// out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_place_search_url_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_place_search_url_json(&input_json).map_err(crema_err)
}

/// The Open-Meteo forecast request for a `SaverPlace` (#830): a URL or `null`.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_weather_url_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_weather_url_json(&input_json).map_err(crema_err)
}

/// The places in a search's reply (#830): its text in, `SaverPlace`s out, or
/// `null` when it can't be read.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_places_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_places_json(&input_json).map_err(crema_err)
}

/// The reading in a forecast's reply (#830): `{ reply, place, atUnixMs }` in, a
/// `SaverWeather` or `null` out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_weather_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_weather_json(&input_json).map_err(crema_err)
}

/// Milliseconds until the weather is fetched again (#830):
/// `{ weather, place, nowUnixMs }` in.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_weather_due_ms_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_weather_due_ms_json(&input_json).map_err(crema_err)
}

/// The screensaver's weather row (#830):
/// `{ weather, place, fahrenheit, readAt, nowUnixMs }` in, a `SaverWeatherLine`
/// or `null` out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_weather_line_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_weather_line_json(&input_json).map_err(crema_err)
}

/// The largest weather or place-search reply a shell reads, in bytes (#830).
#[uniffi::export]
#[must_use]
pub fn saver_weather_reply_max() -> u64 {
    de1_domain::SAVER_WEATHER_REPLY_MAX as u64
}

/// A pasted feed link as the https address to read (#830): a `SaverFeedLink`.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_feed_link_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_feed_link_json(&input_json).map_err(crema_err)
}

/// Reads an RSS, Atom or JSON Feed reply (#830): `{ reply, host }` in, a
/// `SaverFeedContent` out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_feed_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_feed_json(&input_json).map_err(crema_err)
}

/// Today's Wikipedia "In the news" page (#830): the time in ms in, a URL out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_wikipedia_url_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_wikipedia_url_json(&input_json).map_err(crema_err)
}

/// Reads Wikipedia's reply (#830): its text in, a `SaverFeedContent` out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_wikipedia_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_wikipedia_json(&input_json).map_err(crema_err)
}

/// The headlines on the saver now (#830):
/// `{ readings, nowUnixMs, rotation, count }` in, `SaverHeadline`s out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_headlines_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_headlines_json(&input_json).map_err(crema_err)
}

/// Milliseconds until a feed is read again (#830):
/// `{ readAtUnixMs, nowUnixMs }` in.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_feed_due_ms_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_feed_due_ms_json(&input_json).map_err(crema_err)
}

/// The line under a feed's name in Settings (#830):
/// `{ items, readAt, problem, nowUnixMs }` in.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_feed_row_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_feed_row_json(&input_json).map_err(crema_err)
}

/// "20 items, newest 2 h ago" (#1379): `{ items, nowUnixMs }` in.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_feed_count_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_feed_count_json(&input_json).map_err(crema_err)
}

/// The headlines read last, for Settings (#1379): `{ readings, nowUnixMs }`
/// in, `SaverRecentHeadline`s out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_recent_headlines_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_recent_headlines_json(&input_json).map_err(crema_err)
}

/// Why a feed wasn't added (#830): a `SaverFeedProblem` in, the line out.
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_feed_refusal_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_feed_refusal_json(&input_json).map_err(crema_err)
}

/// The largest feed reply a shell reads, in bytes after decompression (#830).
#[uniffi::export]
#[must_use]
pub fn saver_feed_reply_max() -> u64 {
    de1_domain::SAVER_FEED_REPLY_MAX as u64
}

/// The feeds a person can add to the screensaver (#830).
#[uniffi::export]
#[must_use]
pub fn saver_feeds_max() -> u32 {
    u32::try_from(de1_domain::SAVER_FEEDS_MAX).unwrap_or(u32::MAX)
}

/// What Wikipedia's reading is filed under, beside the feeds' own keys (#830).
#[uniffi::export]
#[must_use]
pub fn saver_wikipedia_key() -> String {
    de1_domain::SAVER_WIKIPEDIA_KEY.to_owned()
}

/// The newest photos a screensaver slideshow keeps from a folder (SS2, #841).
#[uniffi::export]
#[must_use]
pub fn saver_photo_cap() -> u32 {
    de1_domain::SAVER_PHOTO_CAP
}

/// The size cap, in bytes, of the screensaver's downscaled-photo cache.
#[uniffi::export]
#[must_use]
pub fn saver_cache_bytes() -> u64 {
    de1_domain::SAVER_CACHE_BYTES
}

/// Whether the idle screensaver waits (SS3, #841): a `SaverBusyInput` JSON
/// in, a JSON boolean out. See [`de1_domain::saver_busy`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_busy_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_busy_json(&input_json).map_err(crema_err)
}

/// The saver's night fallback, corner swap, drift and row rotation (SS3,
/// #841): a `SaverFrameInput` JSON in, a `SaverFrame` JSON out. See
/// [`de1_domain::saver_frame`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn saver_frame_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::saver_frame_json(&input_json).map_err(crema_err)
}

/// A machine state name (`"Sleep"`, `"Idle"`, …) as the core's enum; an
/// unknown name is none.
fn machine_state_named(name: Option<String>) -> Option<MachineState> {
    serde_json::from_value(serde_json::Value::String(name?)).ok()
}

/// When the screensaver shows, goes, and when a tap wakes the DE1 (SS3,
/// #841, #1077), one per display. See [`de1_domain::SaverPresence`]. Times
/// are the shell's monotonic clock (`SystemClock.elapsedRealtime`), in ms;
/// machine states cross as their names (`"Sleep"`, `"Idle"`, …).
#[derive(uniffi::Object, Default)]
pub struct SaverPresence {
    inner: Mutex<de1_domain::SaverPresence>,
}

impl SaverPresence {
    /// The marks. A poisoned lock still holds plain marks, so keep using them.
    fn lock(&self) -> MutexGuard<'_, de1_domain::SaverPresence> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[uniffi::export]
impl SaverPresence {
    /// A new display: no marks.
    #[uniffi::constructor]
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The app asked the DE1 to sleep (the power button, a mirrored peer,
    /// the schedule, sleep-on-quit).
    pub fn app_sleep_requested(&self, now_ms: u64) {
        self.lock().app_sleep_requested(now_ms);
    }

    /// The idle timer sent Sleep (`IdleSleepRequested`).
    pub fn idle_sleep_sent(&self, now_ms: u64) {
        self.lock().idle_sleep_sent(now_ms);
    }

    /// The schedule woke the DE1 (`ScheduleWoke`).
    pub fn schedule_woke(&self, now_ms: u64) {
        self.lock().schedule_woke(now_ms);
    }

    /// The sleep the machine is in now is the idle timer's.
    #[must_use]
    pub fn sleep_is_idle_timers(&self) -> bool {
        self.lock().sleep_is_idle_timers()
    }

    /// A machine state report: `"keep"`, `"raise"` or `"dismiss"` (a
    /// `SaverChange`). `prev` is the state shown until now, if any; an
    /// unknown `next` keeps.
    #[must_use]
    pub fn machine_state(
        &self,
        prev: Option<String>,
        next: String,
        now_ms: u64,
        flash_holds: bool,
        run_holds: bool,
        saver_showing: bool,
    ) -> String {
        let Some(next) = machine_state_named(Some(next)) else {
            return "keep".to_owned();
        };
        let change = self.lock().machine_state(
            machine_state_named(prev),
            next,
            now_ms,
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
    #[must_use]
    pub fn tap_wakes(&self, wake_with_saver: bool, de1_ready: bool, state: Option<String>) -> bool {
        self.lock()
            .tap_wakes(wake_with_saver, de1_ready, machine_state_named(state))
    }
}

/// Whether the pending empty-bag prompt shows now (#620): a `BagPromptInput`
/// JSON in, a JSON boolean out; it waits while a shot, steam, hot water or a
/// flush runs. See [`de1_domain::bag_prompt_shows`].
///
/// # Errors
/// On malformed input, or one missing a flag.
#[uniffi::export]
pub fn bag_prompt_shows_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::bag_prompt_shows_json(&input_json).map_err(crema_err)
}

/// The longest a shot keeps the dose scale, grinder and milk thermometer from
/// connecting, ms (#884).
#[uniffi::export]
pub fn accessory_shot_hold_max_ms() -> u32 {
    de1_domain::accessory_links::SHOT_HOLD_MAX_MS
}

/// How long a new empty-bag prompt ignores taps, ms (#620).
#[uniffi::export]
pub fn bag_prompt_arm_ms() -> u32 {
    de1_domain::PROMPT_ARM_MS
}

/// What a Brew Steam, Hot water or Flush tap does (X60): a `ModeTapInput`
/// JSON in, a `ModeTap` JSON out. A Stop always goes; a start does nothing
/// for a second after a run ends. See [`de1_domain::mode_tap`].
///
/// # Errors
/// On malformed input, or one missing a field.
#[uniffi::export]
pub fn mode_tap_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::mode_tap_json(&input_json).map_err(crema_err)
}

/// What a tap on Brew's Coffee button does (#1299): a `CoffeeTapInput` JSON
/// in, a `CoffeeTap` JSON out. A sleeping DE1 is only woken. See
/// [`de1_domain::coffee_tap`].
///
/// # Errors
/// On malformed input, or one missing a field.
#[uniffi::export]
pub fn coffee_tap_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::coffee_tap_json(&input_json).map_err(crema_err)
}

/// The profile library as a view model (#623): `{ profiles: ProfileRow[],
/// hiddenIds: string[], query: ProfileLibraryQuery }` JSON in, a
/// `ProfileLibraryView` JSON (ids in display order, status and facet chips)
/// out. See [`de1_domain::profile_library_view`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn profile_library_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::profile_library_view_json(&input_json).map_err(crema_err)
}

/// A profile chooser row's second line ("Decent · Espresso"): the author
/// and the drink. See [`de1_domain::profile_subline`].
#[uniffi::export]
#[must_use]
pub fn profile_subline(author: String, beverage_type: Option<String>) -> String {
    de1_domain::profile_subline(&author, beverage_type.as_deref())
}

/// A profile chooser (the recipe editor's Shot step): `{ profiles:
/// ProfileRow[], hiddenIds: string[], query: ProfileChooserQuery }` JSON in, a
/// `ProfileChooserView` JSON (Used lately, the rows, the chips) out. See
/// [`de1_domain::profile_chooser_view`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn profile_chooser_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::profile_chooser_view_json(&input_json).map_err(crema_err)
}

/// A Brew picker's order (#623): a `PickerRankInput` JSON in, the ids JSON
/// out: the loaded row, then pinned, then the rest, each group in the order
/// given. See [`de1_domain::rank_for_picker`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn rank_for_picker_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::rank_for_picker_json(&input_json).map_err(crema_err)
}

/// The deleted-shots ledger after a delete (#723): a `RecordDeletedInput` JSON
/// (`ledger`, `deleted`, `nowMs`) in, the ledger JSON out, newest first and
/// capped. Its entries pass to `imported_shot_plan_json` as `existing`, so a
/// re-import can't bring a deleted shot back. See
/// [`de1_domain::record_deleted_shots`].
///
/// # Errors
/// On malformed input, or one missing a field.
#[uniffi::export]
pub fn record_deleted_shots_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::record_deleted_shots_json(&input_json).map_err(crema_err)
}

/// The History search over rows in memory (#644): `{ rows, text, live }` JSON
/// in (the rows in `row_json` shape, the live libraries as the index takes
/// them), `{ searched, ids }` JSON out. The fallback while the index can't
/// answer, by the index's rule. See [`de1_history::history_search`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn history_search_json(input_json: String) -> Result<String, CremaError> {
    de1_history::history_search_json(&input_json).map_err(crema_err)
}

/// "Start from this shot" (#610): `{ shot: DialInShot, live: DialInContext }`
/// JSON in, a `DialInPlan` JSON out: the bag, grinder and profile to pick,
/// the grind, the next-shot overrides and the message. Never a global
/// setting. See [`de1_domain::dial_in_from_shot`].
///
/// # Errors
/// On malformed input, or one without `live`, its lists, settings or lock.
#[uniffi::export]
pub fn dial_in_from_shot_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::dial_in_from_shot_json(&input_json).map_err(crema_err)
}

/// Quick Controls' Save plan (REVIEW-CORE M2): a `QuickSaveInput` JSON in,
/// a `QuickSavePlan` JSON out. See [`de1_domain::quick_save_plan`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn quick_save_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::quick_save_plan_json(&input_json).map_err(crema_err)
}

/// The guarded Undo of an in-place Quick Controls Save (REVIEW-CORE M2): a
/// `QuickSaveUndoInput` JSON in, a `QuickSaveUndoPlan` JSON out. See
/// [`de1_domain::quick_save_undo`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn quick_save_undo_json(input_json: String, now_unix_ms: i64) -> Result<String, CremaError> {
    de1_domain::quick_save_undo_json(&input_json, now_unix_ms).map_err(crema_err)
}

/// Remove a grinder from Devices: archive it, clearing the active pointer
/// when it was the active one (`active_id`, empty for none) (#488): a
/// `GrinderArchive` JSON. See [`de1_domain::archive_grinder`].
///
/// # Errors
/// When the grinder isn't a `Grinder` JSON.
#[uniffi::export]
pub fn archive_grinder_json(
    grinder_json: String,
    active_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::archive_grinder_json(&grinder_json, &active_id, now_unix_ms).map_err(crema_err)
}

/// An archived grinder brought back, same id (#488). See
/// [`de1_domain::restore_grinder`].
///
/// # Errors
/// When the grinder isn't a `Grinder` JSON.
#[uniffi::export]
pub fn restore_grinder_json(grinder_json: String, now_unix_ms: i64) -> Result<String, CremaError> {
    de1_domain::restore_grinder_json(&grinder_json, now_unix_ms).map_err(crema_err)
}

/// A grinder edit's Save onto the row as stored (#488). See
/// [`de1_domain::merge_grinder_edit`].
///
/// # Errors
/// When a row isn't a `Grinder` JSON.
#[uniffi::export]
pub fn merge_grinder_edit_json(
    base_json: String,
    edited_json: String,
    current_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::merge_grinder_edit_json(&base_json, &edited_json, &current_json, now_unix_ms)
        .map_err(crema_err)
}

/// New grinder records for an import's grinder names (#488): the new
/// `Grinder[]` JSON. See [`de1_domain::grinders_for_names`].
///
/// # Errors
/// When the grinders aren't a `Grinder[]` JSON.
#[uniffi::export]
pub fn grinders_for_names_json(
    grinders_json: String,
    names_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::grinders_for_names_json(&grinders_json, &names_json, now_unix_ms).map_err(crema_err)
}

/// The active grinder (a `Grinder` JSON, or `null` when the pointer names
/// no live grinder) (#488). See [`de1_domain::active_grinder`].
#[uniffi::export]
#[must_use]
pub fn active_grinder_json(grinders_json: String, active_id: String) -> String {
    de1_domain::active_grinder_json(&grinders_json, &active_id)
}

/// The grinder a typed name names (a `Grinder` JSON, or `null`): an exact
/// name first, then through the catalogue ("Niche" names an owned Niche
/// Zero), tombstones never (REVIEW-FINAL-2 N6). Malformed grinders name
/// nothing. See [`de1_domain::grinder_named_json`].
#[uniffi::export]
#[must_use]
pub fn grinder_named_json(grinders_json: String, name: String) -> String {
    de1_domain::grinder_named_json(&grinders_json, &name)
}

/// The library migration (#488), on every load and after every import:
/// `{grinders, beans, grinderModel, gate}` in, a `GrinderLibraryMigration`
/// JSON out. Runs nothing unless `gate` (a `MigrationGate`) says the library
/// and settings read (REVIEW-CORE H5). Idempotent; the old grinder fields are never changed. See
/// [`de1_domain::migrate_grinder_library`].
///
/// # Errors
/// On malformed input: keep what you have; it runs on a later load.
#[uniffi::export]
pub fn migrate_grinder_library_json(
    payload_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::migrate_grinder_library_json(&payload_json, now_unix_ms).map_err(crema_err)
}

/// Brew's Save of the grind to the (bag, grinder) row (#488): a `GrindSave`
/// JSON. `grinder_json` is a `Grinder` JSON or `null` (no grinder). See
/// [`de1_domain::save_bag_grind`].
///
/// # Errors
/// On a malformed bag or grinder.
#[uniffi::export]
pub fn save_bag_grind_json(
    bean_json: String,
    grinder_json: String,
    grind: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::save_bag_grind_json(&bean_json, &grinder_json, &grind, now_unix_ms)
        .map_err(crema_err)
}

/// Brew's Save of the grind with the grinder's settings now (grind-by-weight
/// GW2): as [`save_bag_grind_json`], plus `settings_json`, a
/// `GrinderSyncSettings` JSON (`CremaBridge::grinder_live_settings`) or `null`.
/// See [`de1_domain::save_bag_grind_with_settings`].
///
/// # Errors
/// On a malformed bag, grinder or settings.
#[uniffi::export]
pub fn save_bag_grind_with_settings_json(
    bean_json: String,
    grinder_json: String,
    grind: String,
    settings_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::save_bag_grind_with_settings_json(
        &bean_json,
        &grinder_json,
        &grind,
        &settings_json,
        now_unix_ms,
    )
    .map_err(crema_err)
}

/// The grind rows the bag editor's Save refuses (blank grind), by slot key
/// (#488, #936). See [`de1_domain::bag_grinds_to_fix`].
///
/// # Errors
/// On a malformed bag.
#[uniffi::export]
pub fn bag_grinds_to_fix_json(bean_json: String) -> Result<String, CremaError> {
    de1_domain::bag_grinds_to_fix_json(&bean_json).map_err(crema_err)
}

/// The bag editor's row keys, one per (grinder, family): a `BagGrind[]` JSON
/// in, a `BagGrindSlot[]` JSON out (#936). See [`de1_domain::bag_grind_slots`].
///
/// # Errors
/// On malformed rows.
#[uniffi::export]
pub fn bag_grind_slots_json(rows_json: String) -> Result<String, CremaError> {
    de1_domain::bag_grind_slots_json(&rows_json).map_err(crema_err)
}

/// Selecting a bag, resolved into one change and its Undo (#488, review
/// F6): a `BagSelectInput` JSON in, a `BagSelection` JSON out. See
/// [`de1_domain::resolve_bag_selection`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn resolve_bag_selection_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::resolve_bag_selection_json(&input_json).map_err(crema_err)
}

/// The grind Brew takes on switching grinder (#488): a `GrinderSwitchInput`
/// JSON in, a JSON string or `null` out. See
/// [`de1_domain::resolve_grinder_switch`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn resolve_grinder_switch_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::resolve_grinder_switch_json(&input_json).map_err(crema_err)
}

/// The Undo of a bag selection (REVIEW-CORE H4): `{"selection":
/// BagSelection, "now": SelectionState}` in, the `SelectionChange` to apply
/// out (only the parts that still hold what the selection set). See
/// [`de1_domain::bag_selection_undo`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn bag_selection_undo_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::bag_selection_undo_json(&input_json).map_err(crema_err)
}

/// The bag's remaining after a bag-editor edit (REVIEW-CORE H6): a
/// `RemainingEdit` JSON in, the grams (a JSON number) out. See
/// [`de1_domain::edited_remaining`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn edited_remaining_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::edited_remaining_json(&input_json).map_err(crema_err)
}

/// The grinders as the bag editor sees them, stored with its staged ones
/// over them (FINAL S7): two `Grinder[]` JSON in, a `Grinder[]` JSON out.
/// See [`de1_domain::bag_editor_grinders`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn bag_editor_grinders_json(
    stored_json: String,
    staged_json: String,
) -> Result<String, CremaError> {
    de1_domain::bag_editor_grinders_json(&stored_json, &staged_json).map_err(crema_err)
}

/// A grinder picked in the bag editor, staged in its draft (FINAL S7): a
/// `GrinderPickInput` JSON in, a `StagedGrinderPick` JSON or `null` out.
/// Nothing is stored. See [`de1_domain::stage_grinder_pick`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn stage_grinder_pick_json(input_json: String, now_unix_ms: i64) -> Result<String, CremaError> {
    de1_domain::stage_grinder_pick_json(&input_json, now_unix_ms).map_err(crema_err)
}

/// What the bag editor's Save writes for its staged grinders (FINAL S7): a
/// `StagedGrindersInput` JSON in, a `StagedGrindersSave` JSON out. See
/// [`de1_domain::staged_grinders_on_save`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn staged_grinders_on_save_json(
    input_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::staged_grinders_on_save_json(&input_json, now_unix_ms).map_err(crema_err)
}

/// What a completed shot does (REVIEW-CORE M4): a `ShotEffectsInput` JSON
/// in, a `ShotEffects` JSON out. See [`de1_domain::shot_effects`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn shot_effects_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::shot_effects_json(&input_json).map_err(crema_err)
}

/// A completed shot's bag change and its row's `bagDebit` (review MF1): a
/// `ShotDebitInput` JSON in, a `ShotDebit` JSON out. See
/// [`de1_domain::shot_debit`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn shot_debit_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::shot_debit_json(&input_json).map_err(crema_err)
}

/// A logged shot moved to another bag or to none (review MF1): a
/// `ShotBagMoveInput` JSON in, a `ShotBagMove` JSON out. See
/// [`de1_domain::shot_bag_move`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn shot_bag_move_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::shot_bag_move_json(&input_json).map_err(crema_err)
}

/// A bag's snapshot for a shot, a logged brew or a shot moved to another
/// bag: a `Bean` JSON and the roaster's name (blank = none) in, a `ShotBean`
/// JSON out, without the bag's legacy grind and grinder. See
/// [`de1_domain::ShotBean::snapshot_of`].
///
/// # Errors
/// On a malformed bag.
#[uniffi::export]
pub fn shot_bean_snapshot_json(
    bean_json: String,
    roaster_name: String,
) -> Result<String, CremaError> {
    de1_domain::shot_bean_snapshot_json(&bean_json, &roaster_name).map_err(crema_err)
}

/// Auto-save after a kept shot, on the recording device only (#488, review
/// F8): an `AutoSaveInput` JSON in, a `GrindSave` JSON or `null` out. See
/// [`de1_domain::auto_save_shot_grind`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn auto_save_shot_grind_json(
    input_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::auto_save_shot_grind_json(&input_json, now_unix_ms).map_err(crema_err)
}

/// A grind dial number as stored text on a scale (round 2, H1): a
/// `GrindScale` JSON in. See [`de1_domain::grind_text`].
///
/// # Errors
/// On a malformed scale.
#[uniffi::export]
pub fn grind_text_json(dial: f64, scale_json: String) -> Result<String, CremaError> {
    de1_domain::grind_text_json(dial, &scale_json).map_err(crema_err)
}

/// A typed or stored grind as a number, or `None` when it isn't a plain
/// one (thirds such as "4⅓" and "4 1/3" read; no exponent, at most 1e6).
/// See [`de1_domain::grind_number`].
#[uniffi::export]
#[must_use]
pub fn grind_number(grind: String) -> Option<f64> {
    de1_domain::grind_number(&grind)
}

/// Whether a scale counts in thirds (the Fellow Ode): a `GrindScale` JSON
/// in. See [`de1_domain::counts_in_thirds`].
///
/// # Errors
/// On a malformed scale.
#[uniffi::export]
pub fn counts_in_thirds_json(scale_json: String) -> Result<bool, CremaError> {
    de1_domain::counts_in_thirds_json(&scale_json).map_err(crema_err)
}

/// Whether two grinds are the same: numeric when both parse, else trimmed
/// text. See [`de1_domain::same_grind`].
#[uniffi::export]
#[must_use]
pub fn same_grind(a: String, b: String) -> bool {
    de1_domain::same_grind(&a, &b)
}

/// A grind with its scale's unit ("480 μm", "2.1.3", "—"): a `GrindScale`
/// JSON in. See [`de1_domain::format_grind`].
///
/// # Errors
/// On a malformed scale.
#[uniffi::export]
pub fn format_grind_json(grind: String, scale_json: String) -> Result<String, CremaError> {
    de1_domain::format_grind_json(&grind, &scale_json).map_err(crema_err)
}

/// Why a typed scale can't be stored: a `GrindScale` JSON in (a number that
/// didn't parse is `null`), a `ScaleRefusal` JSON or `null` out. See
/// [`de1_domain::grind_scale_refusal`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn grind_scale_refusal_json(scale_json: String) -> Result<String, CremaError> {
    de1_domain::grind_scale_refusal_json(&scale_json).map_err(crema_err)
}

/// What Brew's grind is (round 2, H2): a `BrewGrindInput` JSON in, a
/// `BrewGrindView` JSON out. See [`de1_domain::brew_grind_view`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn brew_grind_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::brew_grind_view_json(&input_json).map_err(crema_err)
}

/// The Quick Controls grind chips around Brew's grind (round 2, L1): a
/// `GrindScale` JSON in, a `GrindChip` array JSON out (empty when `around`
/// is unset or not a plain number). See [`de1_domain::grind_chips`].
///
/// # Errors
/// On a malformed scale.
#[uniffi::export]
pub fn grind_chips_json(
    scale_json: String,
    around: Option<String>,
    count: u32,
) -> Result<String, CremaError> {
    de1_domain::grind_chips_json(&scale_json, around.as_deref(), count).map_err(crema_err)
}

/// "Restore defaults": the current `CommonSettings` JSON and line-frequency
/// override in, a `SettingsReset` JSON out (defaults, keeping the weight unit
/// and the line frequency). See [`de1_domain::app_settings::reset_settings`].
#[uniffi::export]
#[must_use]
pub fn reset_settings_json(current_json: String, line_frequency_hz: f32) -> String {
    de1_domain::app_settings::reset_settings_json(&current_json, line_frequency_hz)
}

/// What importing a de1app `settings.tdb` would change (#656): the file's text
/// and the current `CommonSettings` JSON in, a `SettingsImportPlan` JSON out.
/// See [`de1_domain::settings_import_plan`].
///
/// # Errors
/// When the file doesn't parse ("This isn't a de1app settings.tdb file.").
#[uniffi::export]
pub fn plan_settings_tdb_import(
    content: String,
    current_common_json: String,
) -> Result<String, CremaError> {
    de1_domain::plan_settings_tdb_import(&content, &current_common_json).map_err(crema_err)
}

/// Resolve the Brew screen's service-mode display targets (steam /
/// hot-water / flush) — machine value → Quick-Controls dial → legacy
/// default, per field. Takes `ModeTargetInputs` JSON, returns
/// `ModeTargets` JSON. See [`de1_domain::resolve_mode_targets`]
/// (review #41 — the two shells' derivations had drifted).
#[uniffi::export]
pub fn resolve_mode_targets(inputs_json: String) -> Result<String, CremaError> {
    let inputs: de1_domain::ModeTargetInputs =
        serde_json::from_str(&inputs_json).map_err(crema_err)?;
    serde_json::to_string(&de1_domain::resolve_mode_targets(&inputs)).map_err(crema_err)
}

/// The hot-water steppers' ranges, chips and default dose for the shipped
/// firmware, as `HotWaterBounds` JSON. See [`de1_domain::hot_water_bounds`].
#[uniffi::export]
pub fn hot_water_bounds_json() -> String {
    de1_domain::hot_water_bounds_json()
}

/// The hot-water dose to start from for stored settings that may predate the
/// modes: `StoredHotWater` JSON and an optional marker `StoredHotWater` JSON
/// in, `HotWaterDose` JSON out. See [`de1_domain::initial_hot_water_dose`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn initial_hot_water_dose(
    stored_json: String,
    marker_json: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::initial_hot_water_dose_json(&stored_json, marker_json.as_deref()).map_err(crema_err)
}

/// Resolve a hot-water dose for a shot context, for previews and tests:
/// `HotWaterDose` and `HotWaterContext` JSON in, `HotWaterTarget` JSON out.
/// The shells show the core's own target
/// (`CremaBridge::hot_water_target_json`). See
/// [`de1_domain::resolve_hot_water`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn resolve_hot_water_json(dose_json: String, ctx_json: String) -> Result<String, CremaError> {
    de1_domain::resolve_hot_water_json(&dose_json, &ctx_json).map_err(crema_err)
}

/// Assemble the Visualizer `PATCH /shots/{id}` body from a
/// `ShotPatchInputs` JSON (rating→flavor rule, inline-bean block,
/// key naming — one builder for both shells; review #42), fitted to the
/// account tier: `premium` is the cached flag (null = unknown → treated as
/// free, premium-only fields dropped). Returns the inner body JSON — the
/// caller wraps it in the `{ "shot": … }` envelope — or null when the
/// PATCH must be skipped (nothing left to apply).
/// See [`de1_domain::visualizer_shot_patch_json`].
#[uniffi::export]
pub fn visualizer_shot_patch_json(
    inputs_json: String,
    premium: Option<bool>,
) -> Result<Option<String>, CremaError> {
    de1_domain::visualizer_shot_patch_json(&inputs_json, premium).map_err(CremaError::from)
}

/// The indices to KEEP when downsampling a shot's telemetry for storage
/// (every-Nth plus always the last) — one policy for every shell. See
/// [`de1_domain::downsample_indices`].
#[uniffi::export]
pub fn downsample_indices(len: u32, cap: u32) -> Vec<u32> {
    de1_domain::downsample_indices(len, cap)
}

/// Install a process-wide Rust panic hook that appends each panic — message,
/// `file:line:col`, thread, and a backtrace — to `log_path`.
///
/// The Android shell calls this once at startup (`CremaApplication.onCreate`),
/// so a panic in the core leaves a Rust-level breadcrumb the crash report can
/// bundle — including the file/line/backtrace that UniFFI's `catch_unwind`
/// strips when it converts the panic into a Kotlin exception. Idempotent (a
/// second call is a no-op). Best-effort: IO errors are swallowed and the hook
/// never re-panics. Also echoes a one-line summary to logcat via `eprintln!`.
#[uniffi::export]
pub fn install_panic_logger(log_path: String) {
    static INSTALLED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if INSTALLED.set(()).is_err() {
        return;
    }
    std::panic::set_hook(Box::new(move |info| {
        eprintln!("[crema] rust panic: {info}");
        let _ = write_panic_record(&log_path, info);
    }));
}

/// Append one panic record to `log_path` (best-effort). Separated out so the
/// hook closure stays small and the `?` early-returns are contained.
fn write_panic_record(path: &str, info: &std::panic::PanicHookInfo<'_>) -> std::io::Result<()> {
    use std::io::Write;
    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let loc = info.location().map_or_else(
        || "<unknown>".to_owned(),
        |l| format!("{}:{}:{}", l.file(), l.line(), l.column()),
    );
    // The payload is a `&str` for `panic!("literal")` and a `String` for
    // `panic!("{}", x)` / formatted messages; fall back for anything else.
    let payload = info.payload();
    let msg = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<non-string panic payload>".to_owned());
    let thread = std::thread::current()
        .name()
        .unwrap_or("<unnamed>")
        .to_owned();
    let backtrace = std::backtrace::Backtrace::force_capture();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(
        f,
        "[unix_ms={ts_ms}] thread={thread} at {loc}\n{msg}\n{backtrace}\n---"
    )
}

/// Classify a 1..10 roast level into a named band — the lowercase wire
/// string (`"light"` / `"medium"` / `"dark"`), or `None` for a missing
/// level. Values outside 1..10 are clamped first. Mirrors the wasm
/// `roast_band`; see [`de1_domain::roast_band`] for the canonical impl.
#[uniffi::export]
pub fn roast_band(level: Option<i32>) -> Option<String> {
    level.map(|n| de1_domain::roast_band(n).as_str().to_owned())
}

/// Finer 5-bucket **display** label for a 1..10 roast level — `"Light"` /
/// `"Med-light"` / `"Medium"` / `"Med-dark"` / `"Dark"`, or `None` for a
/// missing level. Display-only (the slider caption / tile pill); every
/// comparison and filter rides on the 3-band [`roast_band`]. Mirrors the wasm
/// `roast_band5`; see [`de1_domain::roast_band5`] for the canonical mapping.
#[uniffi::export]
pub fn roast_band5(level: Option<i32>) -> Option<String> {
    level.map(|n| de1_domain::roast_band5(n).to_owned())
}

/// Whole calendar days (UTC) between an ISO `yyyy-mm-dd` roast date and
/// `now_unix_ms` — the bean's "days off roast". `None` when the date is
/// malformed or empty. Days spent frozen don't age the bag: pass the
/// bean's `frozen_on` / `defrosted_on` for the freeze-pause, or nulls
/// for a plain diff. Mirrors the wasm `days_off_roast`; see
/// [`de1_domain::days_off_roast`].
#[uniffi::export]
pub fn days_off_roast(
    roasted_on: Option<String>,
    frozen_on: Option<String>,
    defrosted_on: Option<String>,
    now_unix_ms: i64,
) -> Option<i64> {
    de1_domain::days_off_roast(
        roasted_on.as_deref()?,
        frozen_on.as_deref(),
        defrosted_on.as_deref(),
        now_unix_ms,
    )
}

/// Rate how a bean's `days` off roast sits against the ideal rest window
/// for its `band` (the lowercase wire string). The window is **band-aware**
/// — dark roasts degas fastest, light slowest — so this is the canonical
/// freshness verdict shared with the web shell. Returns the lowercase
/// verdict (`"best"` / `"ok"` / `"bad"`), or `None` when an input is missing
/// or `band` is not recognised. Mirrors the wasm `roast_freshness`; see
/// [`de1_domain::roast_freshness`].
#[uniffi::export]
pub fn roast_freshness(band: Option<String>, days: Option<i64>) -> Option<String> {
    let band = de1_domain::RoastBand::from_wire_str(band.as_deref()?)?;
    Some(de1_domain::roast_freshness(band, days?).as_str().to_owned())
}

// ── Unit conversions ──────────────────────────────────────────────────────
//
// The eight canonical-unit conversions, mirroring the wasm free fns of the same
// names (issue 44). Crema's canonical units are grams / °C / bar / ml; these let
// Android route every display readout through the same `de1_domain::units` math
// the web shell already uses, so the °C/°F & g/oz toggles work without any
// duplicated conversion constants drifting on the Kotlin side.

/// Convert a weight in grams to ounces. See [`de1_domain::grams_to_oz`].
#[uniffi::export]
pub fn grams_to_oz(grams: f32) -> f32 {
    de1_domain::grams_to_oz(grams)
}

/// Convert a weight in ounces to grams. See [`de1_domain::oz_to_grams`].
#[uniffi::export]
pub fn oz_to_grams(oz: f32) -> f32 {
    de1_domain::oz_to_grams(oz)
}

/// Convert a temperature in Celsius to Fahrenheit. See [`de1_domain::celsius_to_fahrenheit`].
#[uniffi::export]
pub fn celsius_to_fahrenheit(celsius: f32) -> f32 {
    de1_domain::celsius_to_fahrenheit(celsius)
}

/// Convert a temperature in Fahrenheit to Celsius. See [`de1_domain::fahrenheit_to_celsius`].
#[uniffi::export]
pub fn fahrenheit_to_celsius(fahrenheit: f32) -> f32 {
    de1_domain::fahrenheit_to_celsius(fahrenheit)
}

/// Convert a pressure in bar to psi. See [`de1_domain::bar_to_psi`].
#[uniffi::export]
pub fn bar_to_psi(bar: f32) -> f32 {
    de1_domain::bar_to_psi(bar)
}

/// Convert a pressure in psi to bar. See [`de1_domain::psi_to_bar`].
#[uniffi::export]
pub fn psi_to_bar(psi: f32) -> f32 {
    de1_domain::psi_to_bar(psi)
}

/// Convert a volume in ml to US fluid ounces. See [`de1_domain::ml_to_fl_oz`].
#[uniffi::export]
pub fn ml_to_fl_oz(ml: f32) -> f32 {
    de1_domain::ml_to_fl_oz(ml)
}

/// Convert a volume in US fluid ounces to ml. See [`de1_domain::fl_oz_to_ml`].
#[uniffi::export]
pub fn fl_oz_to_ml(fl_oz: f32) -> f32 {
    de1_domain::fl_oz_to_ml(fl_oz)
}

// ── Bean / roaster sync surface ──────────────────────────────────────────
//
// The six fns the Visualizer bean-sync flow needs (reconcile + de-dup
// signatures + row coercion). Exported here proactively: Android bean sync is
// still web-only (`visualizer/VisualizerSync.kt`), but exporting now means the
// future Android path routes through the same core logic from day one — no
// re-port. Each mirrors the wasm export of the same name.

/// Reconcile a remote bean pull against the local library → a JSON array of
/// `BeanReconcileAction`. `payload` is the sync-input JSON (raw pulled bags).
/// Mirrors the wasm `reconcileBeans`; see [`de1_domain::reconcile_beans_json`]
/// and [`de1_domain::reconcile_pulled_bags`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `payload` can't be deserialised.
#[uniffi::export]
pub fn reconcile_beans(payload: String) -> Result<String, CremaError> {
    de1_domain::reconcile_beans_json(&payload).map_err(crema_err)
}

/// Reconcile a remote roaster pull against the local library → a JSON array of
/// `RoasterReconcileAction`. Mirrors the wasm `reconcileRoasters`; see
/// [`de1_domain::reconcile_roasters_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `payload` can't be deserialised.
#[uniffi::export]
pub fn reconcile_roasters(payload: String) -> Result<String, CremaError> {
    de1_domain::reconcile_roasters_json(&payload).map_err(crema_err)
}

/// djb2 hex de-dup signature for a bean — `(name, roasterName, roastedOn)`.
/// Mirrors the wasm `signatureForBean`; see [`de1_domain::signature_for_bean`].
#[uniffi::export]
pub fn signature_for_bean(
    name: String,
    roaster_name: Option<String>,
    roasted_on: Option<String>,
) -> String {
    de1_domain::signature_for_bean(&name, roaster_name.as_deref(), roasted_on.as_deref())
}

/// djb2 hex de-dup signature for a roaster — its normalised name. Mirrors the
/// wasm `signatureForRoaster`; see [`de1_domain::signature_for_roaster`].
#[uniffi::export]
pub fn signature_for_roaster(name: String) -> String {
    de1_domain::signature_for_roaster(&name)
}

/// Coerce a stored bean row JSON → a normalised `Bean` JSON, or `None` when the
/// row isn't an object or lacks a string `id` / `name`. `now_unix_ms` seeds the
/// timestamp defaults. Tolerant: wrong-typed fields are skipped, not rejected.
/// Mirrors the wasm `coerceBean`; see [`de1_domain::coerce_bean_json`].
#[uniffi::export]
pub fn coerce_bean(raw_json: String, now_unix_ms: i64) -> Option<String> {
    de1_domain::coerce_bean_json(&raw_json, now_unix_ms)
}

/// Coerce a stored roaster row JSON → a normalised `Roaster` JSON, or `None`.
/// A stored grinder row (#488) read leniently; `None` without a string id.
/// Mirrors the wasm `coerceGrinder`; see [`de1_domain::coerce_grinder_json`].
#[uniffi::export]
#[must_use]
pub fn coerce_grinder(raw_json: String) -> Option<String> {
    de1_domain::coerce_grinder_json(&raw_json)
}

/// A stored container row (#670) read leniently; `None` when it can't be one.
/// Mirrors the wasm `coerceContainer`; see
/// [`de1_domain::coerce_container_json`].
#[uniffi::export]
#[must_use]
pub fn coerce_container(raw_json: String) -> Option<String> {
    de1_domain::coerce_container_json(&raw_json)
}

/// Mirrors the wasm `coerceRoaster`; see [`de1_domain::coerce_roaster_json`].
#[uniffi::export]
pub fn coerce_roaster(raw_json: String, now_unix_ms: i64) -> Option<String> {
    de1_domain::coerce_roaster_json(&raw_json, now_unix_ms)
}

/// Rank the bean library against a free-text query (issue 62) — typo-tolerant,
/// weighted across every recorded field, best match first.
///
/// `beans_json` / `roasters_json` are arrays of `Bean` / `Roaster`; the result
/// is a `SearchHit[]` JSON array carrying the score and the matched fields
/// with their snippets already split into highlight runs. A blank query yields
/// `[]` — "no query" is not "no results", and the caller keeps its own
/// ordering. Mirrors the wasm `searchBeans`; see [`de1_domain::search_beans`].
///
/// # Errors
///
/// Returns a [`CremaError`] when either array can't be deserialised.
#[uniffi::export]
pub fn search_beans(
    beans_json: String,
    roasters_json: String,
    query: String,
) -> Result<String, CremaError> {
    de1_domain::search_beans_json(&beans_json, &roasters_json, &query).map_err(crema_err)
}

/// The bag list (#622): the facets of `filter_beans`, then the sort, the
/// loaded bag and favourites pinned, relevance first while searching. A
/// `{ beans: Bean[], query: BeanListQuery }` JSON in, a `BeanFilterResult`
/// JSON out with `ids` in display order. Mirrors the wasm `beanListViewJson`;
/// see [`de1_domain::bean_list_view`].
///
/// # Errors
/// On malformed input, or a query without `filter`, `sort`, `descending`
/// or `nowMs`.
#[uniffi::export]
pub fn bean_list_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::bean_list_view_json(&input_json).map_err(crema_err)
}

/// The roaster directory (#633): duplicates, region and search, the sort,
/// live and archived bag counts, and the region options. A `{ roasters,
/// beans, query: RoasterListQuery }` JSON in, a `RoasterListView` JSON out.
/// Mirrors the wasm `roasterListViewJson`; see
/// [`de1_domain::roaster_list_view`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn roaster_list_view_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::roaster_list_view_json(&input_json).map_err(crema_err)
}

/// A list's sort keys, labels, icons and default: a `SortKeysInput` JSON
/// (`list`: `beans` / `roasters`) in, a `SortKeyList` JSON out. Mirrors the
/// wasm `listSortKeysJson`; see [`de1_domain::list_sort_keys`].
///
/// # Errors
/// On an unknown list.
#[uniffi::export]
pub fn list_sort_keys_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::list_sort_keys_json(&input_json).map_err(crema_err)
}

/// "Smooth pressure curve" (X8, #630): the core's trailing mean over the
/// live chart's pressure series; `None` stays missing. See
/// [`de1_domain::smooth_pressure`].
#[uniffi::export]
pub fn smooth_pressure(values: Vec<Option<f64>>) -> Vec<Option<f64>> {
    de1_domain::smooth_pressure(&values)
}

/// [`smooth_pressure`] over JSON, for the conformance runner: a
/// `SmoothPressureInput` JSON in, the values out.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn smooth_pressure_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::smooth_pressure_json(&input_json).map_err(crema_err)
}

/// About how long a profile's shot takes (#1132): the profile's JSON in, whole
/// seconds or `null` out. Mirrors the wasm `estimatedShotSecondsJson`; see
/// [`de1_domain::estimated_shot_seconds`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn estimated_shot_seconds_json(profile_json: String) -> Result<String, CremaError> {
    de1_domain::estimated_shot_seconds_json(&profile_json).map_err(crema_err)
}

/// Which profiles "Export all profiles" writes, in order (#634): a
/// `ProfilesToExportInput` JSON in, the ids JSON out. Mirrors the wasm
/// `profilesToExportJson`; see [`de1_domain::profiles_to_export`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn profiles_to_export_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::profiles_to_export_json(&input_json).map_err(crema_err)
}

/// "Duplicate roaster" (#635): a `DuplicateRoasterInput` JSON in, the copy's
/// `Roaster` JSON out. Mirrors the wasm `duplicateRoasterJson`; see
/// [`de1_domain::duplicate_roaster`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn duplicate_roaster_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::duplicate_roaster_json(&input_json).map_err(crema_err)
}

/// A filter row's pills and its "More…" menu (X10, #643): a
/// `FilterPillsInput` JSON in, a `FilterPills` JSON out. Mirrors the wasm
/// `filterPillsJson`; see [`de1_domain::filter_pills`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn filter_pills_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::filter_pills_json(&input_json).map_err(crema_err)
}

/// A Bengle's wake windows and how many it can't hold (#678): a
/// `MachineSchedule` JSON in, a `FirmwareWakeWindowPlan` JSON out. See
/// [`de1_domain::firmware_wake_window_plan`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn firmware_wake_window_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::firmware_wake_window_plan_json(&input_json).map_err(crema_err)
}

/// Next local wake occurrence, strictly after the query time.
///
/// # Errors
/// On malformed query JSON.
#[uniffi::export]
pub fn schedule_next_due_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::schedule_next_due_json(&input_json).map_err(crema_err)
}

/// A calibration refusal's sentence (#631). See `de1_domain::calibration_refusal_message`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn calibration_refusal_message_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::calibration_refusal_message_json(&input_json).map_err(crema_err)
}

/// A calibration row's confirm word and reset flag (#631). See `de1_domain::calibration_confirm_word`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn calibration_row_text_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::calibration_row_text_json(&input_json).map_err(crema_err)
}

/// A Replace restore's "Back up first" label (#680): a `BackupDestination`
/// JSON in (`"drive"` or `"file"`), the label as a JSON string out. See
/// [`de1_domain::back_up_first_label`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn back_up_first_label_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::back_up_first_label_json(&input_json).map_err(crema_err)
}

/// The dirty-editor discard dialog's shared words (#602): null JSON in, copy out.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn discard_changes_text_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::discard_changes_text_json(&input_json).map_err(crema_err)
}

/// The Forget dialog's words (#618): a `ForgetDeviceInput` JSON in, a
/// `ForgetDeviceText` JSON out. See [`de1_domain::forget_device_text`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn forget_device_text_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::forget_device_text_json(&input_json).map_err(crema_err)
}

/// The recovery and sentence for a "Require scale to start" refusal
/// (#637): a `ScaleRequiredInput` JSON in, a `ScaleRequiredNotice` JSON
/// out. See [`de1_domain::scale_required_notice`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn scale_required_notice_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::scale_required_notice_json(&input_json).map_err(crema_err)
}

/// The webhook URL rule (#661). See `de1_domain::webhook_url_verdict`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn webhook_url_verdict_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::webhook_url_verdict_json(&input_json).map_err(crema_err)
}

/// Which containers a reading matches (#668). See `de1_domain::match_container`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn match_container_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::match_container_json(&input_json).map_err(crema_err)
}

/// The live containers too close to tell apart from one (#668). See
/// `de1_domain::close_containers`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn close_containers_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::close_containers_json(&input_json).map_err(crema_err)
}

/// The vessel on a scale as a readout draws it, or null (#670). See
/// `de1_app::vessel_readout`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn vessel_readout_json(input_json: String) -> Result<String, CremaError> {
    de1_app::vessel_readout::vessel_readout_json(&input_json).map_err(crema_err)
}

/// What a hub sends its remotes of the vessel on a scale, or null (#677). See
/// `de1_app::relayed_vessel`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn relayed_vessel_json(input_json: String) -> Result<String, CremaError> {
    de1_app::relayed_vessel::relayed_vessel_json(&input_json).map_err(crema_err)
}

/// The hub's vessel as a remote draws it, or null (#677). See
/// `de1_app::relayed_vessel`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn relayed_vessel_readout_json(input_json: String) -> Result<String, CremaError> {
    de1_app::relayed_vessel::relayed_vessel_readout_json(&input_json).map_err(crema_err)
}

/// The picker's or the Containers list's rows (#670). See
/// `de1_app::vessel_readout::container_rows`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn container_rows_json(input_json: String) -> Result<String, CremaError> {
    de1_app::vessel_readout::container_rows_json(&input_json).map_err(crema_err)
}

/// The sheet's "Close to …" warning, or `None` (#670). See
/// `de1_app::vessel_readout::close_warning`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn close_warning_json(input_json: String) -> Result<Option<String>, CremaError> {
    de1_app::vessel_readout::close_warning_json(&input_json).map_err(crema_err)
}

/// A new container from the sheet, or why not (#668). See `de1_domain::add_container`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn add_container_json(draft_json: String, now_ms: i64) -> Result<String, CremaError> {
    de1_domain::add_container_json(&draft_json, now_ms).map_err(crema_err)
}

/// A container edited from the sheet, or why not (#668). See `de1_domain::edit_container`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn edit_container_json(
    container_json: String,
    draft_json: String,
    now_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::edit_container_json(&container_json, &draft_json, now_ms).map_err(crema_err)
}

/// A container's tombstone (#668). See `de1_domain::delete_container`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn delete_container_json(container_json: String, now_ms: i64) -> Result<String, CremaError> {
    de1_domain::delete_container_json(&container_json, now_ms).map_err(crema_err)
}

/// Where an event's webhook goes, or null (#661). See `de1_domain::webhook_target`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn webhook_target_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::webhook_target_json(&input_json).map_err(crema_err)
}

/// A backup's shared settings with its webhook values held for the user's OK
/// (#661). See `de1_domain::webhook_restore_hold`.
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn webhook_restore_hold_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::webhook_restore_hold_json(&input_json).map_err(crema_err)
}

/// The shot captures past the "Captures kept" limit (#645), newest kept and
/// pinned shots spared: `{"shots": [CapturedShot], "keep": CaptureKeep}` in,
/// the ids to drop out. See [`de1_domain::captures_to_drop`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn captures_to_drop_json(payload_json: String) -> Result<String, CremaError> {
    de1_domain::captures_to_drop_json(&payload_json).map_err(crema_err)
}

/// The rows of a bean picker (geota/crema#301): which bags it lists and in
/// what order. `beans_json` is a `Bean[]`, `roasters_json` a `Roaster[]`,
/// `query_json` a `BeanPickerQuery`; returns a `BeanPickerResult` JSON object.
/// Mirrors the wasm `beanPicker`; see [`de1_domain::bean_picker`].
///
/// # Errors
///
/// Returns a [`CremaError`] when any argument can't be deserialised.
#[uniffi::export]
pub fn bean_picker(
    beans_json: String,
    roasters_json: String,
    query_json: String,
) -> Result<String, CremaError> {
    de1_domain::bean_picker_json(&beans_json, &roasters_json, &query_json).map_err(crema_err)
}

/// The roaster-directory half of [`search_beans`] — same contract, over
/// name / city / country / notes / website. Mirrors the wasm `searchRoasters`;
/// see [`de1_domain::search_roasters`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `roasters_json` can't be deserialised.
#[uniffi::export]
pub fn search_roasters(roasters_json: String, query: String) -> Result<String, CremaError> {
    de1_domain::search_roasters_json(&roasters_json, &query).map_err(crema_err)
}

// ── Machine error / model strings ────────────────────────────────────────
//
// Human-readable machine text the shells show instead of raw enum / register
// values. The web shell reaches these through the wasm exports of the same
// name; exported here so Android renders the same strings.

/// Human-readable English message for an error substate **name** (the variant
/// name as it crosses the wire, e.g. `"NoWater"`), or `None` when the substate
/// isn't an error (or isn't recognised). Mirrors the wasm `subStateErrorMessage`;
/// see [`de1_protocol::SubState::error_message_for_name`].
#[uniffi::export]
pub fn sub_state_error_message(name: String) -> Option<String> {
    de1_protocol::SubState::error_message_for_name(&name).map(str::to_owned)
}

/// How long a scale-button press's outcome pill shows, ms — longer with an
/// action button (Set up, Wake). See [`de1_domain::button_pill_ms`].
#[uniffi::export]
#[must_use]
pub fn scale_button_pill_ms(with_action: bool) -> u32 {
    de1_domain::button_pill_ms(with_action)
}

/// The scale-button "During a recipe" choice that stores no manual entry
/// ("Same as above"). See [`de1_domain::SAME_AS_ABOVE`].
#[uniffi::export]
#[must_use]
pub fn scale_button_same_as_above() -> String {
    de1_domain::SAME_AS_ABOVE.to_owned()
}

/// Whether an automatic sleep request (screensaver / sleep-on-quit) sent now
/// would be latched by the firmware and fire after the next refill instead —
/// the machine is in Refill on firmware < 1357 (or unknown), or is a Bengle.
/// `state` / `substate` are the variant names as they cross the wire
/// (`"Refill"`, `"Idle"`, …); an unrecognised name counts as "not in Refill".
/// See [`de1_protocol::sleep_request_latches_in_refill`].
#[uniffi::export]
pub fn sleep_request_latches_in_refill(
    state: String,
    substate: String,
    firmware_build: Option<u32>,
    machine_model: Option<u32>,
) -> bool {
    let state = serde_json::from_value(serde_json::Value::String(state))
        .unwrap_or(de1_protocol::MachineState::Idle);
    let substate = serde_json::from_value(serde_json::Value::String(substate))
        .unwrap_or(de1_protocol::SubState::Ready);
    de1_protocol::sleep_request_latches_in_refill(state, substate, firmware_build, machine_model)
}

/// The idle-sleep ("Sleep after") choices, minutes; `0` is "Never". See
/// [`de1_domain::idle_sleep::IDLE_SLEEP_CHOICES_MIN`].
#[uniffi::export]
pub fn idle_sleep_choices() -> Vec<u32> {
    de1_domain::idle_sleep::IDLE_SLEEP_CHOICES_MIN.to_vec()
}

/// The default idle-sleep timeout, minutes (30, as decaid).
#[uniffi::export]
pub fn default_idle_sleep_min() -> u32 {
    de1_domain::idle_sleep::DEFAULT_IDLE_SLEEP_MIN
}

/// How often the shell ticks the idle-sleep timer, ms.
#[uniffi::export]
pub fn idle_sleep_tick_ms() -> u64 {
    de1_domain::idle_sleep::IDLE_SLEEP_TICK_MS
}

/// Snap any minute count to the nearest idle-sleep choice (`0` stays Never).
#[uniffi::export]
pub fn snap_idle_sleep_minutes(minutes: u32) -> u32 {
    de1_domain::idle_sleep::snap_idle_sleep_minutes(minutes)
}

/// The idle-sleep timeout for a user upgrading from the screensaver-coupled
/// sleep: the saver's minutes (snapped) when it slept the machine, else the
/// default. See [`de1_domain::idle_sleep::idle_sleep_minutes_from_saver`].
#[uniffi::export]
pub fn idle_sleep_minutes_from_saver(saver_min: i32, sleep_with_saver: bool) -> u32 {
    de1_domain::idle_sleep::idle_sleep_minutes_from_saver(saver_min, sleep_with_saver)
}

/// Whether a Visualizer call error (`tag` + optional HTTP `status`) is worth
/// retrying. Mirrors the wasm `isRecoverable`; see [`de1_domain::is_recoverable`].
#[uniffi::export]
pub fn is_recoverable(tag: String, status: Option<u16>) -> bool {
    de1_domain::is_recoverable(&tag, status)
}

/// Visualizer's free-plan daily upload cap: the cap when a reply with HTTP
/// `status` and `body` is the quota 422, else `None`. Mirrors the wasm
/// `visualizerQuotaLimit`; see [`de1_domain::visualizer_quota_limit`].
#[uniffi::export]
pub fn visualizer_quota_limit(status: u16, body: String) -> Option<u32> {
    de1_domain::visualizer_quota_limit(status, &body)
}

/// Delay (ms) before retry number `attempt` of a recoverable Visualizer
/// failure with HTTP `status` (`None` for a transport failure). `jitter_unit`
/// is a random number in `0..1`. Mirrors the wasm `retryBackoffMs`; see
/// [`de1_domain::retry_backoff_ms`].
#[uniffi::export]
pub fn retry_backoff_ms(status: Option<u16>, attempt: u32, jitter_unit: f64) -> u64 {
    de1_domain::retry_backoff_ms(status, attempt, jitter_unit)
}

/// What a failed cloud call means: a JSON `SyncFailure`. `service` is
/// `"visualizer"`, `"decent"` or `"drive"`, `operation` `"call"` or `"refresh"`,
/// `status` `None` when the request got no answer, `retry_after` the raw header.
/// See [`de1_domain::classify_sync_failure`].
#[uniffi::export]
pub fn classify_sync_failure(
    service: String,
    operation: String,
    status: Option<u16>,
    body: String,
    retry_after: Option<String>,
    now_ms: i64,
) -> String {
    de1_domain::classify_sync_failure_json(
        &service,
        &operation,
        status,
        &body,
        retry_after.as_deref(),
        now_ms,
    )
}

/// What a failed Visualizer refresh-token grant means: `"Definitive"` (sign
/// out), `"Retryable"` or `"Transient"` (keep the session). `status` is
/// `None` when the request got no answer. See
/// [`de1_domain::classify_token_refresh_failure`].
#[uniffi::export]
pub fn classify_token_refresh_failure(status: Option<u16>, body: Option<String>) -> String {
    format!(
        "{:?}",
        de1_domain::classify_token_refresh_failure(status, body.as_deref())
    )
}

/// Whether a pull from `since_ms` covered the window an upload attempted at
/// `attempted_at_ms` would have landed in. See
/// [`de1_domain::pull_covers_attempt`].
#[uniffi::export]
pub fn pull_covers_attempt(since_ms: i64, attempted_at_ms: Option<i64>) -> bool {
    de1_domain::pull_covers_attempt(since_ms, attempted_at_ms)
}

/// What a run's JSON `RunOutcome` leaves a service showing: a JSON `SyncHealth`.
/// See [`de1_domain::sync_health_after_run`].
///
/// # Errors
/// When `outcome_json` isn't a `RunOutcome`.
#[uniffi::export]
pub fn sync_health_after_run(outcome_json: String, now_ms: i64) -> Result<String, CremaError> {
    de1_domain::sync_health_after_run_json(&outcome_json, now_ms).map_err(CremaError::from)
}

/// Whether moving between two JSON `SyncHealth`s raises the one reconnect
/// notice. See [`de1_domain::reconnect_notice_due`].
#[uniffi::export]
pub fn reconnect_notice_due(previous: Option<String>, next: String) -> bool {
    de1_domain::reconnect_notice_due_json(previous.as_deref(), &next)
}

/// What a confirmed `/me` means: `"First"`, `"Same"` or `"Changed"`. See
/// [`de1_domain::account_change_action`].
#[uniffi::export]
pub fn account_change_action(stored: Option<String>, me: String) -> String {
    format!(
        "{:?}",
        de1_domain::account_change_action(stored.as_deref(), &me)
    )
}

/// What a pulled shot may change on its row: a JSON `ShotPatch` from
/// `{"local": ShotMergeInput, "remote": WireShot, "profileOffered": bool}`.
/// See [`de1_domain::merge_remote_shot`].
///
/// # Errors
/// When the input doesn't parse.
#[uniffi::export]
pub fn merge_remote_shot(payload: String) -> Result<String, CremaError> {
    de1_domain::merge_remote_shot_json(&payload).map_err(CremaError::from)
}

/// The BLE capture sessions that go under a limit: JSON
/// `{sessions, keep, pinnedMs}` in, names out. See [`de1_domain::sessions_to_drop`].
///
/// # Errors
/// When the input doesn't parse.
#[uniffi::export]
pub fn sessions_to_drop(payload: String) -> Result<String, CremaError> {
    de1_domain::sessions_to_drop_json(&payload).map_err(CremaError::from)
}

/// The pull run's rules by name (`planPage`, `recordRow`, `finishRun`,
/// `pace`, …): JSON arguments in, JSON answer out. See
/// [`de1_domain::pull_run_call`].
///
/// # Errors
/// An unknown op, or arguments that don't parse.
#[uniffi::export]
pub fn pull_run_call(op: String, payload: String) -> Result<String, CremaError> {
    de1_domain::pull_run_call(&op, &payload).map_err(CremaError::from)
}

/// A JSON tag list as Visualizer stores it. See [`de1_domain::normalize_tags`].
///
/// # Errors
/// When the input isn't a string array.
#[uniffi::export]
pub fn normalize_tags(list: String) -> Result<String, CremaError> {
    de1_domain::normalize_tags_json(&list).map_err(CremaError::from)
}

/// Record a tag edit onto JSON `TagMarks`. See [`de1_domain::mark_tag_edit`].
///
/// # Errors
/// When an input doesn't parse.
#[uniffi::export]
pub fn mark_tag_edit(marks: String, before: String, after: String) -> Result<String, CremaError> {
    de1_domain::mark_tag_edit_json(&marks, &before, &after).map_err(CremaError::from)
}

/// The JSON `tag_list` a tag push sends. See [`de1_domain::tag_push_list`].
///
/// # Errors
/// When an input doesn't parse.
#[uniffi::export]
pub fn tag_push_list(remote: String, marks: String) -> Result<String, CremaError> {
    de1_domain::tag_push_list_json(&remote, &marks).map_err(CremaError::from)
}

/// JSON `TagMarks` after a tag push, or `null` on a tier signal. See
/// [`de1_domain::settle_tag_push`].
///
/// # Errors
/// When an input doesn't parse.
#[uniffi::export]
pub fn settle_tag_push(
    current: String,
    sent: String,
    pushed: String,
    reply: String,
) -> Result<String, CremaError> {
    de1_domain::settle_tag_push_json(&current, &sent, &pushed, &reply).map_err(CremaError::from)
}

/// Whether an upload must refuse a stored row for having no telemetry. See
/// [`de1_domain::upload_refused_no_samples`].
#[uniffi::export]
pub fn upload_refused_no_samples(is_brew_log: bool, sample_count: Option<u32>) -> bool {
    de1_domain::upload_refused_no_samples(is_brew_log, sample_count)
}

/// Whether an upload must refuse a stored row: no telemetry, or a replay
/// (#488 batch 6: a replay is never uploaded). See
/// [`de1_domain::upload_refused_shot`].
#[uniffi::export]
pub fn upload_refused_shot(is_brew_log: bool, sample_count: Option<u32>, replay: bool) -> bool {
    de1_domain::upload_refused_shot(is_brew_log, sample_count, replay)
}

/// What an OAuth redirect means for a sign-in in progress — mirrors
/// [`de1_domain::CallbackOutcome`] across the FFI boundary.
#[derive(uniffi::Enum)]
pub enum CallbackOutcome {
    /// No pending handshake, or a `state` that doesn't match it: write nothing.
    NotOurs,
    /// The user declined.
    Cancelled,
    /// The provider refused the request.
    Refused {
        /// The redirect's `error` value.
        error: String,
    },
    /// The redirect carried neither a code nor an error.
    NoCode,
    /// Exchange the code.
    Exchange,
}

impl From<de1_domain::CallbackOutcome> for CallbackOutcome {
    fn from(outcome: de1_domain::CallbackOutcome) -> Self {
        match outcome {
            de1_domain::CallbackOutcome::NotOurs => Self::NotOurs,
            de1_domain::CallbackOutcome::Cancelled => Self::Cancelled,
            de1_domain::CallbackOutcome::Refused { error } => Self::Refused { error },
            de1_domain::CallbackOutcome::NoCode => Self::NoCode,
            de1_domain::CallbackOutcome::Exchange => Self::Exchange,
        }
    }
}

/// What an OAuth redirect means, from the stored handshake and the redirect's
/// own fields. See [`de1_domain::callback_outcome`].
#[uniffi::export]
pub fn callback_outcome(
    expected_state: Option<String>,
    verifier: Option<String>,
    code: Option<String>,
    returned_state: Option<String>,
    error: Option<String>,
) -> CallbackOutcome {
    de1_domain::callback_outcome(
        expected_state.as_deref(),
        verifier.as_deref(),
        code.as_deref(),
        returned_state.as_deref(),
        error.as_deref(),
    )
    .into()
}

/// The Visualizer retry queue's rule for a failed operation: a JSON
/// `QueueDecision`. `op` is `"create"`, `"update"` or `"delete"`;
/// `attempts_made` counts this attempt; `jitter_unit` is a random number in
/// `0..1`. See [`de1_domain::visualizer_queue_decision`].
#[uniffi::export]
pub fn visualizer_queue_decision(
    op: String,
    tag: String,
    status: Option<u16>,
    body: String,
    attempts_made: u32,
    jitter_unit: f64,
) -> String {
    de1_domain::visualizer_queue_decision_json(&op, &tag, status, &body, attempts_made, jitter_unit)
}

/// Human-readable name for a raw `MachineModel` MMR value (e.g. `1` → `"DE1"`),
/// falling back to `"model N"`. Mirrors the wasm `machineModelName`; see
/// [`de1_protocol::machine_model_name`].
#[uniffi::export]
pub fn machine_model_name(raw: u32) -> String {
    de1_protocol::machine_model_name(raw)
}

/// Whether the DE1 with serial `serial` (MMR `SerialNumber`) is on Decent's
/// stolen-machine list `list_json`. Mirrors the wasm `serialOnStolenList`; see
/// [`de1_domain::serial_on_stolen_list`].
#[uniffi::export]
pub fn serial_on_stolen_list(serial: u32, list_json: String) -> bool {
    de1_domain::serial_on_stolen_list(serial, &list_json)
}

/// Whether a fetched body is a usable stolen-serial list (worth caching).
#[uniffi::export]
pub fn stolen_serials_list_is_valid(list_json: String) -> bool {
    de1_domain::stolen_serials_list_is_valid(&list_json)
}

/// Whether the cached stolen-serial list is due a refetch (at most daily).
#[uniffi::export]
pub fn stolen_serials_refresh_due(last_fetch_ms: Option<u64>, now_ms: u64) -> bool {
    de1_domain::stolen_serials_refresh_due(last_fetch_ms, now_ms)
}

/// Where Decent publishes the stolen-serial list.
#[uniffi::export]
pub fn stolen_serials_url() -> String {
    de1_domain::STOLEN_SERIALS_URL.to_owned()
}

/// Whether the DE1 with raw `MachineModel` value `raw` has the cup-warmer plate
/// hardware. Mirrors the wasm `hasCupWarmer`; see [`de1_protocol::has_cup_warmer`].
#[uniffi::export]
pub fn has_cup_warmer(raw: u32) -> bool {
    de1_protocol::has_cup_warmer(raw)
}

/// Decode a raw `HeaterVoltage` MMR word to 120 / 230 V, or `None` for 0 (not
/// set) and any word outside both bands (e.g. a doubled +1000 marker). Mirrors
/// the wasm `heaterVoltageFromRaw`; see [`de1_protocol::heater_voltage_from_raw`].
#[uniffi::export]
pub fn heater_voltage_from_raw(raw: u32) -> Option<u16> {
    de1_protocol::heater_voltage_from_raw(raw)
}

// ── Visualizer bean / roaster wire converters ────────────────────────────
//
// Encode/decode the Crema bean & roaster shapes ⇄ the Visualizer coffee-bag /
// roaster wire bodies. The web shell reaches these via the wasm exports
// (`bean/visualizer-sync.ts`); Android still hand-assembles the wire today
// (`visualizer/WireShot.kt`, `VisualizerSync.kt`) and has drifted (it emits
// `roastLevel`/`roastedOn` as JsonNull). Exported here so that hand assembly
// can be deleted in favour of one shared converter — see issue 06's Comments
// for why the Android replacement is staged separately. Each mirrors the wasm
// export of the same name (native `i64` `now_unix_ms` instead of the wasm `f64`).

/// Encode a Crema `Bean` JSON → a Visualizer coffee-bag wire body JSON.
/// `roaster_remote_id` links the bag to an already-synced roaster. Mirrors the
/// wasm `beanToWire`; see [`de1_domain::bean_to_wire_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `bean_json` can't be deserialised.
#[uniffi::export]
pub fn bean_to_wire(
    bean_json: String,
    roaster_remote_id: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::bean_to_wire_json(&bean_json, roaster_remote_id.as_deref()).map_err(crema_err)
}

/// Decode a Visualizer coffee-bag wire body JSON → a Crema `Bean` JSON.
/// `local_roaster_id` binds it to a local roaster; `fallback_id` is used when
/// the wire body carries no id; `now_unix_ms` seeds timestamp defaults. Mirrors
/// the wasm `beanFromWire`; see [`de1_domain::bean_from_wire_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `wire_json` can't be deserialised.
#[uniffi::export]
pub fn bean_from_wire(
    wire_json: String,
    local_roaster_id: Option<String>,
    fallback_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::bean_from_wire_json(
        &wire_json,
        local_roaster_id.as_deref(),
        &fallback_id,
        now_unix_ms,
    )
    .map_err(crema_err)
}

/// Encode a Crema `Roaster` JSON → a Visualizer roaster wire body JSON. Mirrors
/// the wasm `roasterToWire`; see [`de1_domain::roaster_to_wire_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `roaster_json` can't be deserialised.
#[uniffi::export]
pub fn roaster_to_wire(roaster_json: String) -> Result<String, CremaError> {
    de1_domain::roaster_to_wire_json(&roaster_json).map_err(crema_err)
}

/// Decode a Visualizer roaster wire body JSON → a Crema `Roaster` JSON.
/// `fallback_id` is used when the wire body carries no id; `now_unix_ms` seeds
/// timestamp defaults. Mirrors the wasm `roasterFromWire`; see
/// [`de1_domain::roaster_from_wire_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `wire_json` can't be deserialised.
#[uniffi::export]
pub fn roaster_from_wire(
    wire_json: String,
    fallback_id: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::roaster_from_wire_json(&wire_json, &fallback_id, now_unix_ms).map_err(crema_err)
}

/// Parse a Visualizer `GET /canonical_coffee_bags` response body → a
/// `CataloguePage` JSON. Mirrors the wasm `parseCatalogueCoffeeBags`; see
/// [`de1_domain::parse_catalogue_coffee_bags_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `body_json` isn't JSON.
#[uniffi::export]
pub fn parse_catalogue_coffee_bags(body_json: String) -> Result<String, CremaError> {
    de1_domain::parse_catalogue_coffee_bags_json(&body_json).map_err(crema_err)
}

/// Apply a picked catalogue row (`CatalogueCoffeeBag` JSON) onto a `Bean`
/// JSON → a `CatalogueAutofill` JSON. Mirrors the wasm `catalogueAutofill`;
/// see [`de1_domain::catalogue_autofill_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on a malformed input.
#[uniffi::export]
pub fn catalogue_autofill(
    bean_json: String,
    entry_json: String,
    roaster_set: bool,
    replace_all: bool,
) -> Result<String, CremaError> {
    de1_domain::catalogue_autofill_json(&bean_json, &entry_json, roaster_set, replace_all)
        .map_err(crema_err)
}

/// Every clash a catalogue bag pick would raise → a `CatalogueField[]` JSON.
/// Mirrors the wasm `catalogueClashes`; see
/// [`de1_domain::catalogue_clashes_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on a malformed input.
#[uniffi::export]
pub fn catalogue_clashes(
    bean_json: String,
    entry_json: String,
    roaster_input: String,
    roasters_json: String,
    fetched_json: String,
) -> Result<String, CremaError> {
    de1_domain::catalogue_clashes_json(
        &bean_json,
        &entry_json,
        &roaster_input,
        &roasters_json,
        &fetched_json,
    )
    .map_err(crema_err)
}

/// Apply a catalogue bag pick → a `CataloguePick` JSON. Mirrors the wasm
/// `cataloguePick`; see [`de1_domain::catalogue_pick_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on a malformed input.
#[uniffi::export]
pub fn catalogue_pick(
    bean_json: String,
    entry_json: String,
    roaster_input: String,
    roasters_json: String,
    fetched_json: String,
    replace_all: bool,
) -> Result<String, CremaError> {
    de1_domain::catalogue_pick_json(
        &bean_json,
        &entry_json,
        &roaster_input,
        &roasters_json,
        &fetched_json,
        replace_all,
    )
    .map_err(crema_err)
}

/// Parse a Visualizer `GET /canonical_roasters` body → a
/// `CatalogueRoasterPage` JSON. Mirrors the wasm `parseCatalogueRoasters`.
///
/// # Errors
///
/// Returns a [`CremaError`] when `body_json` isn't JSON.
#[uniffi::export]
pub fn parse_catalogue_roasters(body_json: String) -> Result<String, CremaError> {
    de1_domain::parse_catalogue_roasters_json(&body_json).map_err(crema_err)
}

/// Roaster-form clashes for a picked catalogue roaster → a
/// `CatalogueField[]` JSON. Mirrors the wasm `catalogueRoasterClashes`.
///
/// # Errors
///
/// Returns a [`CremaError`] on a malformed input.
#[uniffi::export]
pub fn catalogue_roaster_clashes(
    roaster_json: String,
    entry_json: String,
) -> Result<String, CremaError> {
    de1_domain::catalogue_roaster_clashes_json(&roaster_json, &entry_json).map_err(crema_err)
}

/// Apply a picked catalogue roaster onto a `Roaster` JSON → a
/// `CatalogueRoasterAutofill` JSON. Mirrors the wasm `catalogueRoasterAutofill`.
///
/// # Errors
///
/// Returns a [`CremaError`] on a malformed input.
#[uniffi::export]
pub fn catalogue_roaster_autofill(
    roaster_json: String,
    entry_json: String,
    replace_all: bool,
) -> Result<String, CremaError> {
    de1_domain::catalogue_roaster_autofill_json(&roaster_json, &entry_json, replace_all)
        .map_err(crema_err)
}

// ── Bean / roaster sync + roaster duplicates (shared with the web) ──────
//
// The pure halves of the Visualizer bean sync and the roaster directory's
// duplicate merge (`de1_domain::bean_sync`). Each mirrors the wasm export of
// the same name (native `i64` timestamps instead of the wasm `f64`).

/// The `{"coffee_bag": {...}}` write body for a `Bean` JSON (catalogue link
/// omitted when empty). Mirrors the wasm `coffeeBagWriteRequest`; see
/// [`de1_domain::coffee_bag_write_request_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `bean_json` can't be deserialised.
#[uniffi::export]
pub fn coffee_bag_write_request(
    bean_json: String,
    roaster_remote_id: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::coffee_bag_write_request_json(&bean_json, roaster_remote_id.as_deref())
        .map_err(crema_err)
}

/// The `{"roaster": {...}}` write body for a `Roaster` JSON (catalogue link
/// omitted when empty; the local duplicate pointer never sent). Mirrors the
/// wasm `roasterWriteRequest`; see [`de1_domain::roaster_write_request_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `roaster_json` can't be deserialised.
#[uniffi::export]
pub fn roaster_write_request(roaster_json: String) -> Result<String, CremaError> {
    de1_domain::roaster_write_request_json(&roaster_json).map_err(crema_err)
}

/// The Visualizer id to push as a bag's `roaster_id` (`{"bean", "roasters"}`
/// JSON in, every roaster, tombstones included). See
/// [`de1_domain::bag_roaster_remote_id`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn bag_roaster_remote_id(payload: String) -> Result<Option<String>, CremaError> {
    de1_domain::bag_roaster_remote_id_json(&payload).map_err(crema_err)
}

/// A roaster's catalogue link for a write (`{"roaster", "beans"}` JSON in).
/// Mirrors the wasm `resolveRoasterCatalogueLink`; see
/// [`de1_domain::resolve_roaster_catalogue_link_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn resolve_roaster_catalogue_link(payload: String) -> Result<Option<String>, CremaError> {
    de1_domain::resolve_roaster_catalogue_link_json(&payload).map_err(crema_err)
}

/// Fold a reconciled remote roaster (`RoasterWire` JSON) into the local
/// `Roaster` JSON. Mirrors the wasm `mergePulledRoaster`; see
/// [`de1_domain::merge_pulled_roaster_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn merge_pulled_roaster(
    local_json: String,
    remote_json: String,
    refresh: bool,
    last_sync_at: Option<i64>,
) -> Result<String, CremaError> {
    de1_domain::merge_pulled_roaster_json(&local_json, &remote_json, refresh, last_sync_at)
        .map_err(crema_err)
}

/// The bean push leg's work list (`BeanPushItem[]` JSON) from
/// `{"beans", "lastSyncAt"?, "skipIds"?}`. Mirrors the wasm `planBeanPush`; see [`de1_domain::plan_bean_push_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `beans_json` can't be deserialised.
#[uniffi::export]
pub fn plan_bean_push(payload: String) -> Result<String, CremaError> {
    de1_domain::plan_bean_push_json(&payload).map_err(crema_err)
}

/// The roaster push leg's work list (`RoasterPushItem[]` JSON) from
/// `{"roasters", "lastSyncAt"?, "skipIds"?}`. Mirrors the wasm
/// `planRoasterPush`; see [`de1_domain::plan_roaster_push_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn plan_roaster_push(payload: String) -> Result<String, CremaError> {
    de1_domain::plan_roaster_push_json(&payload).map_err(crema_err)
}

/// The pulled remote ids with no locally-bound row — the ones whose full
/// detail the shell fetches (`{"local", "remote"}` JSON → `string[]`). Mirrors
/// the wasm `remoteIdsNeedingDetail`; see
/// [`de1_domain::remote_ids_needing_detail_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn remote_ids_needing_detail(payload: String) -> Result<String, CremaError> {
    de1_domain::remote_ids_needing_detail_json(&payload).map_err(crema_err)
}

/// Whether a pulled roaster row is KNOWN to have no catalogue link (key
/// present and empty). Mirrors the wasm `remoteRoasterUnlinked`; see
/// [`de1_domain::remote_roaster_unlinked`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `remote_json` isn't JSON.
#[uniffi::export]
pub fn remote_roaster_unlinked(remote_json: String) -> Result<bool, CremaError> {
    de1_domain::remote_roaster_unlinked_json(&remote_json).map_err(crema_err)
}

/// Which bean-sync legs run for the beans / roasters directions
/// (`BeanSyncScope` JSON). Mirrors the wasm `beanSyncScope`; see
/// [`de1_domain::bean_sync_scope`].
///
/// # Errors
///
/// Returns a [`CremaError`] only if serialisation fails.
#[uniffi::export]
pub fn bean_sync_scope(
    beans_direction: String,
    roasters_direction: String,
) -> Result<String, CremaError> {
    de1_domain::bean_sync_scope_json(&beans_direction, &roasters_direction).map_err(crema_err)
}

/// The catalogue link-PATCH leg's work list (`RoasterLinkPatch[]` JSON).
/// Mirrors the wasm `planRoasterLinkPatches`; see
/// [`de1_domain::plan_roaster_link_patches_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn plan_roaster_link_patches(payload: String) -> Result<String, CremaError> {
    de1_domain::plan_roaster_link_patches_json(&payload).map_err(crema_err)
}

/// Roaster merge suggestions (`RoasterDuplicate[]` JSON). Mirrors the wasm
/// `detectRoasterDuplicates`; see [`de1_domain::detect_roaster_duplicates_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when `roasters_json` can't be deserialised.
#[uniffi::export]
pub fn detect_roaster_duplicates(roasters_json: String) -> Result<String, CremaError> {
    de1_domain::detect_roaster_duplicates_json(&roasters_json).map_err(crema_err)
}

/// Plan a roaster delete (`RoasterDeletePlan` JSON, or `null`): detach or
/// cascade, plus the Visualizer ids to delete and the active-bag pointer
/// afterwards (`activeBeanId` in). Mirrors the wasm
/// `planRoasterDelete`; see [`de1_domain::plan_roaster_delete_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn plan_roaster_delete(payload: String) -> Result<String, CremaError> {
    de1_domain::plan_roaster_delete_json(&payload).map_err(crema_err)
}

/// Plan a roaster merge (`RoasterMergePlan` JSON, or `null`). Mirrors the
/// wasm `planRoasterMerge`; see [`de1_domain::plan_roaster_merge_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn plan_roaster_merge(payload: String) -> Result<String, CremaError> {
    de1_domain::plan_roaster_merge_json(&payload).map_err(crema_err)
}

/// Crema's 1..10 roast level → Visualizer's free-text band label (e.g. `"light"`),
/// or `None` when the level is unset. Mirrors the wasm `roastLevelToWire`; see
/// [`de1_domain::roast_level_to_wire`].
#[uniffi::export]
pub fn roast_level_to_wire(level: Option<f64>) -> Option<String> {
    de1_domain::roast_level_to_wire(level)
}

/// Visualizer's free-text band label → Crema's 1..10 level (in-band representative),
/// or `None` when unrecognised. Mirrors the wasm `roastLevelFromWire`; see
/// [`de1_domain::roast_level_from_wire`].
#[uniffi::export]
pub fn roast_level_from_wire(label: Option<String>) -> Option<i32> {
    de1_domain::roast_level_from_wire(label.as_deref()).map(i32::from)
}

/// Hard wire-protocol bounds for DE1 profile fields, as a single JSON
/// snapshot the Android profile editors parse once at module load so their
/// steppers / validators reach for the same firmware caps as the core (and
/// the web shell). Keys are snake_case, mirroring the constant names. Steam
/// targets can exceed brew temp — see `max_steam_temperature_c`. Mirrors the
/// wasm `profile_bounds_json`; both delegate to
/// [`de1_domain::profile_bounds::profile_bounds_json`].
#[uniffi::export]
pub fn profile_bounds_json() -> String {
    de1_domain::profile_bounds::profile_bounds_json()
}

/// The Quick Controls steppers' ranges with the grind range and unit of the
/// active grinder (a `Grinder` JSON, or `null` for the default scale) (#488).
/// See [`de1_domain::quick_control_bounds_for_grinder_json`].
#[uniffi::export]
#[must_use]
pub fn quick_control_bounds_for_grinder_json(grinder_json: String) -> String {
    de1_domain::quick_control_bounds_for_grinder_json(&grinder_json)
}

/// The Quick Controls steppers' ranges (`QuickControlBounds` JSON; hot water
/// is `hot_water_bounds_json`). See [`de1_domain::bounds`].
#[uniffi::export]
#[must_use]
pub fn quick_control_bounds_json() -> String {
    de1_domain::quick_control_bounds_json()
}

/// Settings → Brew defaults' ranges (`BrewDefaultsBounds` JSON). See
/// [`de1_domain::bounds`].
#[uniffi::export]
#[must_use]
pub fn brew_defaults_bounds_json() -> String {
    de1_domain::brew_defaults_bounds_json()
}

/// The profile editor's ranges (`ProfileEditorBounds` JSON), applied when the
/// user edits a field, never to rewrite a stored profile. See
/// [`de1_domain::bounds`].
#[uniffi::export]
#[must_use]
pub fn profile_editor_bounds_json() -> String {
    de1_domain::profile_editor_bounds_json()
}

/// The recipe editor's ranges (`RecipeEditorBounds` JSON, #1240): both
/// editors' steppers, and what an import fits a file to. Applied when the
/// user edits a field, never to rewrite a saved recipe. See
/// [`de1_domain::recipe_editor_bounds`].
#[uniffi::export]
#[must_use]
pub fn recipe_editor_bounds_json() -> String {
    de1_domain::recipe_editor_bounds_json()
}

/// How long a cup end's Undo lasts, ms (X20): a shell's Undo message for it
/// goes after this at most ([`de1_domain::CUP_UNDO_WINDOW`]).
#[uniffi::export]
#[must_use]
pub fn cup_undo_window_ms() -> u64 {
    u64::try_from(de1_domain::CUP_UNDO_WINDOW.as_millis()).unwrap_or(u64::MAX)
}

/// The settings registry (`SettingSpec` rows as JSON), for the shell's
/// registry test (#663): [`de1_domain::settings_registry`].
#[uniffi::export]
#[must_use]
pub fn settings_registry_json() -> String {
    de1_domain::settings_registry::settings_registry_json()
}

/// djb2 base-36 fingerprint of the effective profile — the library
/// `CremaProfile` JSON with the optional Quick Controls overrides JSON applied
/// — i.e. the hash of exactly the bytes `an upload of `(profile, qc)` writes. See
/// [`de1_domain::effective_profile_fingerprint`].
///
/// # Errors
///
/// Returns the JSON parse error string when either payload fails to
/// deserialise.
#[uniffi::export]
pub fn effective_profile_fingerprint(
    profile_json: String,
    qc_json: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::effective_profile_fingerprint_json(&profile_json, qc_json.as_deref())
        .map_err(crema_err)
}

/// The effective profile: the library `CremaProfile` JSON with the optional
/// Quick Controls overrides JSON applied by the core — the profile an upload
/// of `(profile, qc)` sends, and what "Save preset" saves. See
/// [`de1_domain::effective_crema_profile`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn effective_crema_profile(
    profile_json: String,
    qc_json: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::effective_crema_profile_json(&profile_json, qc_json.as_deref()).map_err(crema_err)
}

/// "Water in 4 s" at `now_ms`, for the countdown to the water after a shot
/// (#864). See `de1_domain::water_countdown_text`.
#[uniffi::export]
pub fn water_countdown_text(ends_at_ms: Option<i64>, now_ms: i64) -> String {
    de1_domain::water_countdown_text(ends_at_ms, now_ms)
}

/// Whether the app may request a maintenance cycle (descale, clean, air
/// purge, steam rinse) with the machine in `state` (its name, e.g. `"Idle"`;
/// `None` = unknown): Idle or Sleep only — the rule `request_machine_state`
/// enforces. The Settings "Run now" buttons use it.
#[uniffi::export]
pub fn maintenance_request_allowed(state: Option<String>) -> bool {
    de1_domain::maintenance_request_allowed_by_name(state.as_deref())
}

/// Read a profile file (community v2 `.json`, a `.jsonl` bundle, a de1app
/// `.tcl`, a Crema backup, or an old Android Crema export): a
/// `ProfileFileImport` JSON of fresh custom profiles plus per-item errors.
/// `library_json` (a JSON array of every library `CremaProfile`, built-ins
/// and hidden ones included) makes it skip, and count, the profiles already
/// there. See [`de1_domain::import_profile_file_into`].
///
/// # Errors
///
/// A message when `library_json` is not a JSON array (an element that is not
/// a profile is left out).
#[uniffi::export]
pub fn import_profile_file(
    text: String,
    library_json: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::import_profile_file_json(&text, library_json.as_deref()).map_err(crema_err)
}

/// Write library profiles (a JSON array of `CremaProfile`) as the profile file
/// both shells export: one profile as pretty community v2, several as JSON
/// lines. See [`de1_domain::export_profile_file`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn export_profile_file(profiles_json: String) -> Result<String, CremaError> {
    de1_domain::export_profile_file_json(&profiles_json).map_err(crema_err)
}

/// The Quick Controls overrides after the core's lifecycle rule
/// ([`de1_domain::normalize_cup_changes`]): brew temperature clamped into
/// the profile's range, values equal to the profile's own dropped. JSON
/// `CupChanges` in and out.
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn normalize_cup_changes(
    profile_json: String,
    qc_json: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::normalize_cup_changes_json(&profile_json, qc_json.as_deref()).map_err(crema_err)
}

/// The brew-temperature dial's range for a `CremaProfile` JSON, as a JSON
/// `BrewTempRange` (`{min, max, anchor}`). See [`de1_domain::brew_temp_range`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn brew_temp_range(profile_json: String) -> Result<String, CremaError> {
    de1_domain::brew_temp_range_json(&profile_json).map_err(crema_err)
}

/// A `CremaProfile` JSON with its top-level `brewTemp` derived from the first
/// step's temperature (the brew-temp dial's anchor) — applied on load and save
/// so every surface shows the same number. See
/// [`de1_domain::with_derived_brew_temp`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn with_derived_brew_temp(profile_json: String) -> Result<String, CremaError> {
    de1_domain::with_derived_brew_temp_json(&profile_json).map_err(crema_err)
}

/// The pre-infusion dial for a `CremaProfile` JSON, as a JSON
/// `PreinfusionDial` (`{min, max, seconds, adjustable}`). See
/// [`de1_domain::preinfusion_dial`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn preinfusion_dial(profile_json: String) -> Result<String, CremaError> {
    de1_domain::preinfusion_dial_json(&profile_json).map_err(crema_err)
}

/// The profile's pre-infusion time, seconds — the total of its leading
/// pre-infusion segments. See [`de1_domain::preinfusion_seconds`].
///
/// # Errors
///
/// Returns the JSON parse error string on malformed input.
#[uniffi::export]
pub fn preinfusion_seconds(profile_json: String) -> Result<f32, CremaError> {
    de1_domain::preinfusion_seconds_json(&profile_json).map_err(crema_err)
}

/// Sniff a first weight-notify packet for a known-scale signature.
/// Returns the BLE advertised-name prefix the connect path would
/// consume, or `None` when no signature matches. Used by the shell's
/// replay path for captures that pre-date the META prelude. See
/// [`de1_app::ScaleId::guess_from_first_weight_packet`].
#[uniffi::export]
pub fn guess_scale_from_first_weight_packet(bytes: Vec<u8>) -> Option<String> {
    de1_app::ScaleId::guess_from_first_weight_packet(&bytes).map(str::to_owned)
}

/// The generic pre-connect BLE scan filter — the union of every supported
/// scale's advertised-name **prefixes** and GATT **service UUIDs** — as JSON
/// `{"service_uuids":[…],"name_prefixes":[…]}`. The core owns the registry
/// ([`de1_app::ScaleId::scan_uuids`]), so the shell never hardcodes one scale:
/// Android scans every `name_prefixes` (AND6) and then resolves the *connected*
/// model's characteristics from [`scale_uuids`]. Mirrors the wasm
/// `scaleScanUuids` the web shell already consumes.
///
/// (AND6: this replaces the AND2-era, deliberately-deferred FFI mirror — the
/// removed `bookoo_gatt_uuids` accessor was the wrong, single-scale abstraction.)
#[uniffi::export]
pub fn scale_scan_uuids() -> String {
    serde_json::to_string(&de1_app::ScaleId::scan_uuids())
        .unwrap_or_else(|_| r#"{"service_uuids":[],"name_prefixes":[]}"#.to_owned())
}

/// How a stored shot's grind reads beside its grinder observation: a
/// `GrindProvenance` JSON (`Typed`, `Observed`, or `Edited` with what the
/// grinder said) for a `StoredShot` JSON. See
/// [`de1_domain::shot_grinder::grind_provenance`].
///
/// # Errors
///
/// On a malformed shot.
#[uniffi::export]
pub fn grind_provenance_json(shot_json: String) -> Result<String, CremaError> {
    de1_domain::shot_grinder::grind_provenance_json(&shot_json).map_err(crema_err)
}

/// The grind text Visualizer gets: "480 700rpm" (owner decision 6). See
/// [`de1_domain::shot_grinder::visualizer_grind_text`].
#[uniffi::export]
pub fn visualizer_grind_text(setting: Option<String>, grind_rpm: Option<u32>) -> Option<String> {
    de1_domain::shot_grinder::visualizer_grind_text(setting.as_deref(), grind_rpm)
}

/// Split "480 700rpm" back into `{"setting":"480","grindRpm":700}`; any
/// other text comes back whole with no speed. See
/// [`de1_domain::shot_grinder::split_visualizer_grind`].
#[uniffi::export]
pub fn split_visualizer_grind_json(text: String) -> String {
    de1_domain::shot_grinder::split_visualizer_grind_json(&text)
}

/// A grind text with its trailing speed set to `rpm` ("15 1200rpm" with 1100
/// is "15 1100rpm"). See [`de1_domain::shot_grinder::grind_with_rpm`].
#[uniffi::export]
pub fn grind_with_rpm(text: Option<String>, rpm: Option<u32>) -> Option<String> {
    de1_domain::shot_grinder::grind_with_rpm(text.as_deref(), rpm)
}

/// The grind a shot keeps when its speed is edited: an `RpmEditGrind` JSON.
/// See [`de1_domain::shot_grinder::rpm_edit_grind`].
#[uniffi::export]
pub fn rpm_edit_grind_json(
    own: Option<String>,
    bean_grind: Option<String>,
    rpm: Option<u32>,
) -> String {
    de1_domain::shot_grinder::rpm_edit_grind_json(own.as_deref(), bean_grind.as_deref(), rpm)
}

/// The speed a shot keeps when its grind is edited. See
/// [`de1_domain::shot_grinder::grind_edit_rpm`].
#[uniffi::export]
pub fn grind_edit_rpm(grind: Option<String>, had: Option<u32>) -> Option<u32> {
    de1_domain::shot_grinder::grind_edit_rpm(grind.as_deref(), had)
}

/// Whether a grinder's catalogue entry has a variable speed (the shot
/// editor's RPM field). See [`de1_domain::grinder_catalogue::has_variable_speed`].
#[uniffi::export]
pub fn grinder_has_variable_speed(preset_id: Option<String>) -> bool {
    de1_domain::grinder_catalogue::has_variable_speed(preset_id.as_deref())
}

/// What a grinder record's model can be set to (the bag editor's grinder
/// settings fields): a `GrinderSettable` JSON, or `null` for a grinder Crema
/// can't set. See [`de1_domain::grinder_settable_for`].
#[uniffi::export]
pub fn grinder_settable_json(preset_id: Option<String>) -> Option<String> {
    de1_domain::grinder_settable_for(preset_id.as_deref())
        .and_then(|s| serde_json::to_string(&s).ok())
}

/// The bag editor's grinder settings fields for a row (grind-by-weight
/// GW3): its settings JSON (or `null`) and the connected grinder's presets
/// JSON (or `null`) in, a `BagGrindSettingsView` JSON out. See
/// [`de1_domain::bag_grind_settings_view`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn bag_grind_settings_view_json(
    settings_json: String,
    presets_json: String,
) -> Result<String, CremaError> {
    de1_domain::bag_grind_settings_view_json(&settings_json, &presets_json).map_err(crema_err)
}

/// An edit in the bag editor's grinder settings: a
/// `BagGrindSettingsEdited` JSON. See
/// [`de1_domain::edit_bag_grind_settings`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn edit_bag_grind_settings_json(
    settings_json: String,
    edit_json: String,
    preset_id: Option<String>,
    presets_json: String,
) -> Result<String, CremaError> {
    de1_domain::edit_bag_grind_settings_json(
        &settings_json,
        &edit_json,
        preset_id.as_deref(),
        &presets_json,
    )
    .map_err(crema_err)
}

/// What the person is told of a lost command, or `None` for nothing. See
/// [`de1_app::lost_command_text`].
#[uniffi::export]
#[must_use]
pub fn lost_command_text(
    device: String,
    what: String,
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
    de1_app::lost_command_text(&device, &what, writes, stop)
}

/// What a lost machine-state request is called there, by its state byte, or
/// `None` if it isn't told of. See [`de1_app::lost_request_name`].
#[uniffi::export]
#[must_use]
pub fn lost_request_name(state: u8, asked: bool) -> Option<String> {
    de1_app::lost_request_name(state, asked).map(str::to_owned)
}

/// A grinder's advertised name as a log or the screen may show it: the
/// model prefix only. See [`de1_app::grinder_shown_name`].
#[uniffi::export]
#[must_use]
pub fn grinder_shown_name(advertised_name: String) -> String {
    de1_app::grinder_shown_name(&advertised_name)
}

/// The pre-connect scan filters for one device kind (`"Scale"`,
/// `"Grinder"`, `"Thermometer"`) or, for `None`, every kind (Android's one scanner) — as JSON
/// `{"name_prefixes":[…],"service_uuids":[…]}`. An unknown kind gets empty
/// filters. See [`de1_app::device_scan_filters`].
#[uniffi::export]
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
/// "model":"bookoo-motto-80"}`), or `None` when no kind knows it. Scales are
/// tried first. The shared scanner routes a match to its kind's manager. See
/// [`de1_app::identify_device`].
#[uniffi::export]
pub fn identify_device(advertised_name: String, service_uuids: Vec<String>) -> Option<String> {
    de1_app::identify_device(&advertised_name, &service_uuids)
        .and_then(|m| serde_json::to_string(&m).ok())
}

/// Fold a JSON array of `src:"META"` payload objects into a merged
/// `ReplayMeta` JSON. See [`de1_domain::fold_meta_jsonl_json`] for
/// the canonical implementation.
///
/// # Errors
///
/// Returns the JSON parse error string when the outer payload isn't a
/// JSON array of objects or any inner payload is malformed.
#[uniffi::export]
pub fn fold_replay_meta_jsonl(payloads_json: String) -> Result<String, CremaError> {
    de1_domain::fold_meta_jsonl_json(&payloads_json).map_err(crema_err)
}

/// The shot-context `META` capture entry (#872): `{ shot, atStart, tMs }`
/// in, the entry or `null` out. See [`de1_domain::shot_capture_context_json`].
///
/// # Errors
///
/// The parse error when the input isn't that shape.
#[uniffi::export]
pub fn shot_capture_context_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::shot_capture_context_json(&input_json).map_err(crema_err)
}

/// Build a Beanconqueror main JSON from a Crema envelope. See
/// [`de1_domain::crema_to_bc_main_json_from_envelope`].
///
/// # Errors
///
/// Returns the JSON parse error string when the envelope is malformed.
#[uniffi::export]
pub fn export_beanconqueror_main_json(
    envelope_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::crema_to_bc_main_json_from_envelope(&envelope_json, now_unix_ms).map_err(crema_err)
}

/// Build a Crema JSONL export from an envelope JSON. See
/// [`de1_domain::export_jsonl_from_json`].
///
/// # Errors
///
/// Returns the JSON parse error string when the envelope is
/// malformed.
#[uniffi::export]
pub fn export_crema_jsonl(
    envelope_json: String,
    exported_at_unix_ms: i64,
    crema_version: String,
) -> Result<String, CremaError> {
    de1_domain::export_jsonl_from_json(&envelope_json, exported_at_unix_ms, &crema_version)
        .map_err(crema_err)
}

/// Parse a Crema JSONL export into an `ImportPlan` JSON. See
/// [`de1_domain::import_jsonl_to_plan_json`].
///
/// # Errors
///
/// Currently always Ok; reserved for future schema-version errors.
#[uniffi::export]
pub fn import_crema_jsonl(text: String) -> Result<String, CremaError> {
    de1_domain::import_jsonl_to_plan_json(&text).map_err(crema_err)
}

/// Build a Crema **backup bundle** (`crema-backup/v1`) from an envelope
/// JSON `{ "profiles": [...], "beans": [...], "roasters": [...],
/// "shots": [...], "settings": {...} }` — a superset of
/// [`export_crema_jsonl`] that also carries custom profiles + a portable
/// settings subset, plus a richer header (`deviceLabel`, profile count).
/// The shell strips OAuth tokens + per-device/BLE state before building
/// the envelope. Returns the `BackupExport` as JSON: `{ jsonl, degraded,
/// omitted }`. See [`de1_domain::export_backup_jsonl_from_json`].
///
/// # Errors
///
/// Returns the JSON parse error string when the envelope is malformed.
#[uniffi::export]
pub fn export_backup_bundle(
    envelope_json: String,
    created_at_unix_ms: i64,
    app_version: String,
    device_label: String,
) -> Result<String, CremaError> {
    let built = de1_domain::export_backup_jsonl_from_json(
        &envelope_json,
        created_at_unix_ms,
        &app_version,
        &device_label,
    )
    .map_err(crema_err)?;
    serde_json::to_string(&built).map_err(crema_err)
}

/// The lines of a backup before its shots, as a `BackupPrelude` JSON
/// (`{ jsonl, omitted }`). With [`backup_shot_line`] and [`backup_tail`],
/// joined, the bytes of [`export_backup_bundle`] (#310). See
/// [`de1_domain::backup_prelude_jsonl`].
///
/// # Errors
///
/// Returns the error when the envelope is malformed.
#[uniffi::export]
pub fn backup_prelude(
    envelope_json: String,
    shot_count: u32,
    shots_omitted: u32,
    created_at_unix_ms: i64,
    app_version: String,
    device_label: String,
) -> Result<String, CremaError> {
    let built = de1_domain::backup_prelude_jsonl(
        &envelope_json,
        shot_count as usize,
        shots_omitted as usize,
        created_at_unix_ms,
        &app_version,
        &device_label,
    )
    .map_err(crema_err)?;
    serde_json::to_string(&built).map_err(crema_err)
}

/// One shot's backup line, as a `BackupShotLine` JSON. See
/// [`de1_domain::backup_shot_line`].
///
/// # Errors
///
/// Returns the error when the shot doesn't read: leave it out and count it
/// in the prelude's `shots_omitted`.
#[uniffi::export]
pub fn backup_shot_line(shot_json: String) -> Result<String, CremaError> {
    let line = de1_domain::backup_shot_line(&shot_json).map_err(crema_err)?;
    serde_json::to_string(&line).map_err(crema_err)
}

/// One raw run backup line, with opaque contents preserved.
/// # Errors
/// Invalid run identity or an oversized line.
#[uniffi::export]
pub fn backup_run_line(row_json: String) -> Result<String, CremaError> {
    de1_domain::backup_run_line(&row_json).map_err(crema_err)
}

/// The lines of a backup after its shots. See
/// [`de1_domain::backup_tail_jsonl`].
///
/// # Errors
///
/// Returns the error when the envelope is malformed.
#[uniffi::export]
pub fn backup_tail(envelope_json: String, match_marks: Vec<String>) -> Result<String, CremaError> {
    de1_domain::backup_tail_jsonl(&envelope_json, match_marks).map_err(crema_err)
}

/// One backup line, read strictly, as a `ParsedBackupLine` JSON. See
/// [`de1_domain::parse_backup_line`].
#[uniffi::export]
#[must_use]
pub fn parse_backup_line(line: Vec<u8>) -> String {
    de1_domain::parse_backup_line_json(&line)
}

/// A History row's summary of a `StoredShot`, as a `ShotSummary` JSON (#310).
/// See [`de1_domain::shot_summary`].
///
/// # Errors
///
/// Returns the parse error when the shot is malformed.
#[uniffi::export]
pub fn shot_summary(stored_shot_json: String) -> Result<String, CremaError> {
    de1_domain::shot_summary_json(&stored_shot_json).map_err(crema_err)
}

/// The curve to draw behind the graph, a `BehindPoint` list JSON, from a
/// shot's `record.samples` JSON: for a `BehindShot` whose `points` are empty
/// because its row keeps its samples elsewhere. See
/// [`de1_domain::behind_curve`].
///
/// # Errors
///
/// Returns the parse error when the samples are malformed.
#[uniffi::export]
pub fn behind_curve(samples_json: String) -> Result<String, CremaError> {
    de1_domain::behind_curve_json(&samples_json).map_err(crema_err)
}

/// What the label on the graph says of the shot behind it, a `BehindLabel`
/// JSON, from its `BehindShot` and a `BehindLabelInput`. See
/// [`de1_domain::BehindShot::label`].
///
/// # Errors
///
/// Returns the parse error when either is malformed.
#[uniffi::export]
pub fn behind_label(shot_json: String, input_json: String) -> Result<String, CremaError> {
    de1_domain::behind_label_json(&shot_json, &input_json).map_err(crema_err)
}

/// Whether "Use this" can mark the shot in this history row (its JSON) as
/// the shot to match. See [`de1_domain::can_match`].
#[uniffi::export]
#[must_use]
pub fn can_match(row_json: String) -> bool {
    de1_domain::can_match(&row_json)
}

/// How faint the shot behind the graph is drawn, as an opacity.
#[uniffi::export]
#[must_use]
pub fn behind_alpha() -> f32 {
    de1_domain::BEHIND_ALPHA
}

/// `CommonSettings.graphBehind` after "Use this" marked a shot, or took its
/// mark off. See [`de1_domain::GraphBehind::after_use`].
#[uniffi::export]
#[must_use]
pub fn graph_behind_after_use(setting: String, marked: bool) -> String {
    de1_domain::graph_behind_after_use(&setting, marked)
}

/// A backup's name as an automatic one, carrying a `BackupCounts` JSON. See
/// [`de1_domain::auto_backup_file_name`].
///
/// # Errors
///
/// Returns the parse error when `counts_json` is malformed.
#[uniffi::export]
pub fn auto_backup_file_name(
    backup_name: String,
    tag: String,
    counts_json: String,
) -> Result<String, CremaError> {
    let counts = serde_json::from_str(&counts_json).map_err(crema_err)?;
    Ok(de1_domain::auto_backup_file_name(
        &backup_name,
        &tag,
        counts,
    ))
}

/// What a backup's name says about it, as a `BackupFileInfo` JSON. See
/// [`de1_domain::describe_backup_file`].
#[uniffi::export]
#[must_use]
pub fn describe_backup_file(name: String) -> String {
    de1_domain::describe_backup_file_json(&name)
}

/// What to prune after an automatic upload, as an `AutoBackupRetention` JSON.
/// `pre_damage` is the copy the shell pinned when it saw a damage the counts
/// can't. See [`de1_domain::auto_backup_retention`].
///
/// # Errors
///
/// Returns the parse error when `files_json` is malformed.
#[uniffi::export]
pub fn auto_backup_retention(
    files_json: String,
    uploaded: String,
    keep: u32,
    pre_damage: Option<String>,
) -> Result<String, CremaError> {
    de1_domain::auto_backup_retention_json(&files_json, &uploaded, keep, pre_damage.as_deref())
        .map_err(crema_err)
}

/// The id of the newest automatic copy with `upload_name`'s label, to pin
/// before an upload once a new damage is seen. See
/// [`de1_domain::newest_auto_backup`].
///
/// # Errors
///
/// Returns the parse error when `files_json` is malformed.
#[uniffi::export]
pub fn newest_auto_backup(
    files_json: String,
    upload_name: String,
) -> Result<Option<String>, CremaError> {
    de1_domain::newest_auto_backup_json(&files_json, &upload_name).map_err(crema_err)
}

/// Scan a backup's bytes into a `BackupManifest` JSON, with the bean ids its
/// zip holds photos for. See [`de1_domain::scan_backup_bytes`].
#[uniffi::export]
#[must_use]
pub fn scan_backup_bytes(bytes: Vec<u8>, photos: Vec<String>) -> String {
    de1_domain::scan_backup_bytes_json(&bytes, &photos)
}

/// A backup's records, under the scan's line rules, as a `BackupImportPlan`
/// JSON. See [`de1_domain::import_backup_bytes`].
#[uniffi::export]
#[must_use]
pub fn import_backup_bytes(bytes: Vec<u8>) -> String {
    de1_domain::import_backup_bytes_json(&bytes)
}

/// The longest line a backup may hold, in bytes. See
/// [`de1_domain::MAX_BACKUP_LINE_BYTES`].
#[uniffi::export]
#[must_use]
pub fn backup_max_line_bytes() -> u32 {
    u32::try_from(de1_domain::MAX_BACKUP_LINE_BYTES).unwrap_or(u32::MAX)
}

/// The error a backup reader throws once its lock was poisoned by a panic.
fn reader_poisoned() -> CremaError {
    CremaError::Failed("The backup reader stopped after an error.".to_owned())
}

/// [`scan_backup_bytes`], a line at a time, for a backup read in pieces (#310
/// P2a). See [`de1_domain::BackupScan`]. Used up by [`finish`](Self::finish).
#[derive(Debug, uniffi::Object)]
pub struct BackupScanner {
    scan: Mutex<Option<de1_domain::BackupScan>>,
}

#[uniffi::export]
impl BackupScanner {
    /// A new scan.
    #[uniffi::constructor]
    #[must_use]
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            scan: Mutex::new(Some(de1_domain::BackupScan::new())),
        })
    }

    /// Read the next line, without its `0x0A`.
    ///
    /// # Errors
    ///
    /// After [`finish`](Self::finish), or once a panic poisoned it.
    pub fn push_line(&self, line: Vec<u8>) -> Result<(), CremaError> {
        self.with(|scan| scan.push_line(&line))
    }

    /// The next line was too long to read, and its bytes were skipped. A line
    /// of only whitespace is blank at any length: push an empty line instead.
    ///
    /// # Errors
    ///
    /// After [`finish`](Self::finish), or once a panic poisoned it.
    pub fn push_oversized_line(&self) -> Result<(), CremaError> {
        self.with(de1_domain::BackupScan::push_oversized_line)
    }

    /// The `BackupManifest` JSON, with the bean ids the zip holds photos for.
    ///
    /// # Errors
    ///
    /// When already finished, or the manifest won't serialise.
    pub fn finish(&self, photos: Vec<String>) -> Result<String, CremaError> {
        let scan = self
            .scan
            .lock()
            .map_err(|_| reader_poisoned())?
            .take()
            .ok_or_else(|| CremaError::Failed("The backup scan already finished.".to_owned()))?;
        let mut manifest = scan.finish();
        manifest.photos = photos;
        serde_json::to_string(&manifest).map_err(|e| CremaError::Failed(e.to_string()))
    }
}

impl BackupScanner {
    fn with(&self, f: impl FnOnce(&mut de1_domain::BackupScan)) -> Result<(), CremaError> {
        let mut scan = self.scan.lock().map_err(|_| reader_poisoned())?;
        let scan = scan
            .as_mut()
            .ok_or_else(|| CremaError::Failed("The backup scan already finished.".to_owned()))?;
        f(scan);
        Ok(())
    }
}

/// [`import_backup_bytes`], a line at a time: each line's record, so the
/// shell holds a line, not the file (#310 P2a). See
/// [`de1_domain::BackupImport`].
#[derive(Debug, uniffi::Object)]
pub struct BackupImporter {
    import: Mutex<de1_domain::BackupImport>,
}

#[uniffi::export]
impl BackupImporter {
    /// A new import.
    #[uniffi::constructor]
    #[must_use]
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            import: Mutex::new(de1_domain::BackupImport::new()),
        })
    }

    /// Read the next line, without its `0x0A`: the `BackupRecord` JSON the
    /// restore takes from it, or null.
    ///
    /// # Errors
    ///
    /// When the record won't serialise, rather than dropping it unseen, or
    /// once a panic poisoned it.
    pub fn push_line(&self, line: Vec<u8>) -> Result<Option<String>, CremaError> {
        let mut import = self.import.lock().map_err(|_| reader_poisoned())?;
        import
            .push_line(&line)
            .map(|record| {
                serde_json::to_string(&record).map_err(|e| CremaError::Failed(e.to_string()))
            })
            .transpose()
    }

    /// The next line was too long to read, and its bytes were skipped. A
    /// blank line, however long, is an empty line instead.
    ///
    /// # Errors
    ///
    /// Once a panic poisoned it.
    pub fn push_oversized_line(&self) -> Result<(), CremaError> {
        self.import
            .lock()
            .map_err(|_| reader_poisoned())?
            .push_oversized_line();
        Ok(())
    }

    /// Whether the first line that wasn't blank was a header.
    ///
    /// # Errors
    ///
    /// Once a panic poisoned it.
    pub fn has_header(&self) -> Result<bool, CremaError> {
        Ok(self
            .import
            .lock()
            .map_err(|_| reader_poisoned())?
            .has_header())
    }
}

/// One restore, planned: a manifest JSON, a `LocalState` JSON, the mode
/// (`merge` or `replace`) and a `RestoreOpts` JSON, to a `RestorePlan` JSON.
/// See [`de1_domain::plan_restore`].
///
/// # Errors
///
/// Returns the parse error when an input is malformed.
#[uniffi::export]
pub fn plan_restore(
    manifest_json: String,
    local_json: String,
    mode: String,
    opts_json: String,
) -> Result<String, CremaError> {
    let mode: de1_domain::RestoreMode =
        serde_json::from_value(serde_json::Value::String(mode)).map_err(crema_err)?;
    de1_domain::plan_restore_json(&manifest_json, &local_json, mode, &opts_json).map_err(crema_err)
}

/// Whether a `CommonSettings` JSON is as a fresh install leaves it. See
/// [`de1_domain::common_is_pristine`].
#[uniffi::export]
#[must_use]
pub fn common_is_pristine(common_json: String) -> bool {
    de1_domain::common_is_pristine_json(&common_json)
}

/// Parse a Crema backup bundle into a `BackupImportPlan` JSON — the
/// library `ImportPlan` plus `profiles` + `settings` sections, so the
/// shell's reconcile + apply path is reused. See
/// [`de1_domain::import_backup_jsonl_to_plan_json`].
///
/// # Errors
///
/// Currently always Ok; reserved for future schema-version errors.
#[uniffi::export]
pub fn import_backup_jsonl(text: String) -> Result<String, CremaError> {
    de1_domain::import_backup_jsonl_to_plan_json(&text).map_err(crema_err)
}

/// Export a Rust-shape `StoredShot` JSON (the same shape
/// `import_v2_json_shot` returns) as a pretty-printed community-v2
/// `.shot.json` document — the Visualizer upload / archive payload.
/// Mirrors the wasm export of the same name so both shells emit
/// identical wire bytes.
///
/// # Errors
///
/// Returns the JSON parse error when `shot_json` is not a valid
/// `de1_domain::StoredShot`.
#[uniffi::export]
pub fn export_v2_json_shot(shot_json: String) -> Result<String, CremaError> {
    let shot: de1_domain::StoredShot = serde_json::from_str(&shot_json).map_err(crema_err)?;
    de1_domain::export_v2_json_shot(&shot).map_err(crema_err)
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
#[uniffi::export]
pub fn export_v2_json_shot_full(shot_json: String) -> Result<String, CremaError> {
    let shot: de1_domain::StoredShot = serde_json::from_str(&shot_json).map_err(crema_err)?;
    de1_domain::export_v2_json_shot_full(&shot).map_err(crema_err)
}

/// Build the decaid `ShotRecord` (the decentespresso.com shot-upload body)
/// for a Rust-shape `StoredShot` JSON — one converter for both shells
/// (#84). `machine_json` is a `ShotMachine` (`{serialNumber,
/// firmwareVersion?, model?}`); put full-resolution telemetry into the
/// shot's `record.samples` first when the shell still has it. Mirrors the
/// wasm `decentShotRecordJson`; see [`de1_domain::decent_shot_record`].
///
/// # Errors
///
/// The JSON parse error when `shot_json` / `machine_json` do not
/// deserialise.
#[uniffi::export]
pub fn decent_shot_record_json(
    shot_json: String,
    machine_json: String,
    app_version: String,
) -> Result<String, CremaError> {
    de1_domain::decent_shot_record_json(&shot_json, &machine_json, &app_version)
        .map_err(CremaError::from)
}

/// Classify a Decent `login_test` reply (`status`, raw body text) as a
/// `DecentLoginReply` JSON. Mirrors the wasm `decentLoginTokenJson`; see
/// [`de1_domain::decent_login_token`].
///
/// # Errors
///
/// The serialise error string (effectively never).
#[uniffi::export]
pub fn decent_login_token_json(status: u16, body: String) -> Result<String, CremaError> {
    de1_domain::decent_login_token_json(status, &body).map_err(CremaError::from)
}

/// Classify a Decent `sn` (registered machines) reply as a
/// `DecentMachinesReply` JSON. Mirrors the wasm `decentMachinesJson`; see
/// [`de1_domain::decent_machines`].
///
/// # Errors
///
/// The serialise error string (effectively never).
#[uniffi::export]
pub fn decent_machines_json(status: u16, body: String) -> Result<String, CremaError> {
    de1_domain::decent_machines_json(status, &body).map_err(CremaError::from)
}

/// Classify a Decent `shot_upload` reply as a `DecentUploadReply` JSON
/// (a 2xx `0` is `Auth`, not an upload; a 403 is `NotOnAccount`; a 2xx that
/// is not the API's JSON answer is `Retry`). `replace` = the caller asked
/// for `?replace=1`, so a `"duplicate":true` answer is `NotReplaced`.
/// Mirrors the wasm `decentUploadReplyJson`; see
/// [`de1_domain::decent_upload_reply`].
///
/// # Errors
///
/// The serialise error string (effectively never).
#[uniffi::export]
pub fn decent_upload_reply_json(
    status: u16,
    body: String,
    replace: bool,
) -> Result<String, CremaError> {
    de1_domain::decent_upload_reply_json(status, &body, replace).map_err(CremaError::from)
}

/// The "Send logs to Decent support" body; mirrors the wasm
/// `decentAppLogBodyJson`. See [`de1_domain::decent_applog_body`].
///
/// # Errors
///
/// The JSON error string when the input doesn't parse.
#[uniffi::export]
pub fn decent_applog_body_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::decent_applog_body_json(&input_json).map_err(CremaError::from)
}

/// Classify an `applog_upload` reply; mirrors the wasm
/// `decentAppLogReplyJson`. See [`de1_domain::decent_applog_reply`].
///
/// # Errors
///
/// The serialise error string (effectively never).
#[uniffi::export]
pub fn decent_applog_reply_json(status: u16, body: String) -> Result<String, CremaError> {
    de1_domain::decent_applog_reply_json(status, &body).map_err(CremaError::from)
}

/// A machine serial worth sending to Decent, or `null` when it is unknown —
/// blank, or the `0` some older DE1s answer the serial read with (Decenza
/// `6c83ca06`). Mirrors the wasm `decentKnownSerial`; see
/// [`de1_domain::decent_known_serial`].
#[uniffi::export]
pub fn decent_known_serial(serial: Option<String>) -> Option<String> {
    de1_domain::decent_known_serial(serial.as_deref())
}

/// The uploaded shot's public decentespresso.com page, or `null` unless
/// both the serial and a real server id are known. Mirrors the wasm
/// `decentShotViewUrl`; see [`de1_domain::decent_shot_view_url`].
#[uniffi::export]
pub fn decent_shot_view_url(serial: Option<String>, decent_id: Option<String>) -> Option<String> {
    de1_domain::decent_shot_view_url(serial.as_deref(), decent_id.as_deref())
}

/// The core crate version as a borrowed static; [`core_version`] owns a copy
/// only at the binding boundary (uniffi can't return a borrowed `&str`).
const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The Rust core's crate version (workspace-versioned) — the Settings →
/// About "Core" identity row. Mirrors the wasm `coreVersion`.
#[uniffi::export]
#[must_use]
pub fn core_version() -> String {
    CORE_VERSION.to_owned()
}

/// Convert a water-tank DEPTH (mm — `Event::WaterLevel.level`, already
/// offset-corrected in core) to the tank's water volume in ml. Pure helper —
/// does no machine I/O. Mirrors the wasm
/// `water_tank_ml` so every shell consumes the same tank-geometry
/// calibration (see [`de1_domain::water_tank_ml`]).
#[uniffi::export]
#[must_use]
pub fn water_tank_ml(depth_mm: f32) -> u16 {
    de1_domain::water_tank_ml(depth_mm)
}

/// Convert a water-tank DEPTH (mm — `Event::WaterLevel.level`) to a whole
/// percentage of a typical full fill, clamped `0..=100`. Pure helper — see
/// [`de1_domain::water_tank_percent`].
#[uniffi::export]
#[must_use]
pub fn water_tank_percent(depth_mm: f32) -> u8 {
    de1_domain::water_tank_percent(depth_mm)
}

/// The true water depth (mm) for a RAW DE1 sensor value — the value plus
/// the 5 mm sensor offset every app in the ecosystem applies. For raw values
/// only (the refill threshold / refill point): `Event::WaterLevel.level` is
/// already a depth. Pure helper — see [`de1_domain::water_tank_depth_mm`].
#[uniffi::export]
#[must_use]
pub fn water_tank_depth_mm(sensor_mm: f32) -> f32 {
    de1_domain::water_tank_depth_mm(sensor_mm)
}

/// Whether the steam boiler is at its target (within 5 °C) — the Brew Steam
/// chip's lit/dimmed state. See [`de1_domain::steam_at_temperature`].
#[uniffi::export]
#[must_use]
pub fn steam_at_temperature(steam_temp_c: Option<f32>, target_c: f32) -> bool {
    de1_domain::steam_at_temperature(steam_temp_c, target_c)
}

/// Whether the GROUP is up to temperature, from the reported substate name —
/// the Coffee / Hot water / Flush chips' lit/dimmed state. See
/// [`de1_domain::group_at_temperature`].
#[uniffi::export]
#[must_use]
pub fn group_at_temperature(substate: Option<String>) -> bool {
    de1_domain::group_at_temperature(substate.as_deref())
}

/// What the ready line says instead of "Ready", or null. See
/// [`de1_domain::machine_not_ready`].
#[uniffi::export]
#[must_use]
pub fn machine_not_ready(substate: Option<String>) -> Option<String> {
    de1_domain::machine_not_ready(substate.as_deref()).map(str::to_owned)
}

/// The refill threshold (raw sensor mm) to write to the machine when the
/// user hasn't dialled one — see [`de1_domain::DEFAULT_REFILL_POINT_MM`].
#[uniffi::export]
#[must_use]
pub fn default_refill_point_mm() -> f32 {
    de1_domain::DEFAULT_REFILL_POINT_MM
}

/// The idle minutes before steam eco mode lowers the steam heater, for the
/// setting's text. See [`de1_domain::steam_eco_delay_minutes`].
#[uniffi::export]
#[must_use]
pub fn steam_eco_delay_minutes() -> u32 {
    de1_domain::steam_eco_delay_minutes()
}

/// The steam heater's eco-mode idle temperature, °C, for the setting's text.
/// See [`de1_domain::STEAM_ECO_TEMPERATURE_C`].
#[uniffi::export]
#[must_use]
pub fn steam_eco_temperature_c() -> f32 {
    de1_domain::STEAM_ECO_TEMPERATURE_C
}

/// The water constants the settings UI needs (`WaterConstants` JSON): the
/// tank-full ml, the low-water default, the refill-point default and range.
/// See [`de1_domain::water_constants`].
#[uniffi::export]
#[must_use]
pub fn water_constants() -> String {
    serde_json::to_string(&de1_domain::water_constants()).unwrap_or_else(|_| "{}".into())
}

/// Whether the tank is low enough for the "refill soon" cue — the level
/// DEPTH vs the machine's RAW threshold. See [`de1_domain::refill_soon`].
#[uniffi::export]
#[must_use]
pub fn refill_soon(level_depth_mm: Option<f32>, raw_threshold_mm: Option<f32>) -> bool {
    de1_domain::refill_soon(level_depth_mm, raw_threshold_mm)
}

/// A fresh install's `MaintenanceState` JSON at `now_ms` (the default
/// intervals and stamps). See [`de1_domain::MaintenanceState::default_at`].
#[uniffi::export]
#[must_use]
pub fn default_maintenance_state(now_ms: i64) -> String {
    de1_domain::default_maintenance_state_json(now_ms)
}

/// Reconcile a remote Visualizer pull against the local shot refs. Payload
/// `{"local": LocalShotRef[], "remote": WireShot[]}` → `ReconcileAction[]`
/// JSON (`kind: add | update | bind`). Mirrors the wasm `reconcileShots`
/// so both shells run the identical core planner. See
/// [`de1_domain::reconcile_shots_json`].
///
/// # Errors
///
/// The JSON error string when the payload can't be deserialised.
#[uniffi::export]
pub fn reconcile_shots(payload_json: String) -> Result<String, CremaError> {
    de1_domain::reconcile_shots_json(&payload_json).map_err(crema_err)
}

/// Convert a Visualizer `ShotSummary` + `ShotDetail` into Crema's `WireShot`
/// JSON. Payload `{"summary": {"id","clock","updated_at"}, "detail": …}`
/// (`clock` / `updated_at` unix sec — the core converts to ms). Mirrors the
/// wasm `wireShotFromDetail`.
///
/// # Errors
///
/// The JSON error string when the payload can't be deserialised.
#[uniffi::export]
pub fn wire_shot_from_detail(payload_json: String) -> Result<String, CremaError> {
    de1_domain::wire_shot_from_detail_json(&payload_json).map_err(crema_err)
}

/// Parse a community-v2 `.json` profile into the wire `Profile` JSON — the
/// free-function form of the bridge's `import_v2_json_profile`, callable from the
/// sync layer so a shot pulled from Visualizer carries its recipe (#12). Mirrors
/// the wasm `parseV2Profile`.
///
/// # Errors
///
/// [`CremaError`] when `content` is not a valid v2 profile.
#[uniffi::export]
pub fn parse_v2_profile(content: String) -> Result<String, CremaError> {
    // A shot's embedded recipe: up to 32 steps stay readable (#6 #6).
    de1_domain::import_v2_json_embedded(&content)
        .map_err(crema_err)
        .and_then(|p| serde_json::to_string(&p).map_err(crema_err))
}

/// Reconstruct per-sample telemetry (`TimedSample[]` JSON) from a Visualizer
/// `ShotDetail` JSON. Mirrors the wasm `samplesFromVisualizerDetail`.
///
/// # Errors
///
/// The JSON error string when `detail_json` can't be deserialised.
#[uniffi::export]
pub fn samples_from_visualizer_detail(detail_json: String) -> Result<String, CremaError> {
    de1_domain::samples_from_visualizer_detail_json(&detail_json).map_err(crema_err)
}

/// The shot de-dup signature — a pinned djb2 digest of
/// `(completed_at_unix_ms, duration_ms, profile_name, final_weight_g)`.
/// Mirrors the wasm `signatureForShot` so a Kotlin / JS call on the
/// same inputs emits the same hex string (Visualizer sync rides this
/// in `metadata.crema.signature` for cross-device matching).
#[uniffi::export]
pub fn signature_for_shot(
    completed_at_unix_ms: i64,
    duration_ms: i64,
    profile_name: Option<String>,
    final_weight_g: Option<f32>,
) -> String {
    de1_domain::signature_for_shot(
        completed_at_unix_ms,
        duration_ms,
        profile_name.as_deref(),
        final_weight_g,
    )
}

// ── Bean-library archives (#612, #613) ─────────────────────────────────

/// Which entries a bean-library import reads (#612, #613): `{ entries }` in, an
/// `ArchiveRead` (a plan, or a refusal) out. See [`de1_domain::archive_read_plan`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn archive_read_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::archive_read_plan_json(&input_json).map_err(crema_err)
}

/// The Crema library archive (`.crema.zip`) to write: the library, the bags
/// whose photo bytes the shell holds, `nowMs` and `cremaVersion` in, a
/// `LibraryArchivePlan` out. See [`de1_domain::library_archive_plan`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn library_archive_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::library_archive_plan_json(&input_json).map_err(crema_err)
}

/// The Beanconqueror archive to write: the library, every shot, the bags whose
/// photo bytes the shell holds and `nowMs` in, a `BcArchivePlan` out. See
/// [`de1_domain::bc_archive_plan`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn bc_archive_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::bc_archive_plan_json(&input_json).map_err(crema_err)
}

/// A Crema library's records, checked whole: `{ entry, jsonl, imageEntries }`
/// in, an `ArchiveImport` (plan and photos, or a refusal) out. See
/// [`de1_domain::library_archive_import`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn library_archive_import_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::library_archive_import_json(&input_json).map_err(crema_err)
}

/// A Beanconqueror archive's records: `{ texts, photoFiles, nowMs }` in, an
/// `ArchiveImport` out. See [`de1_domain::bc_archive_import`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn bc_archive_import_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::bc_archive_import_json(&input_json).map_err(crema_err)
}

/// Which imported shots land: `{ incoming, existing }` in, an
/// `ImportedShotPlan` out. See [`de1_domain::imported_shot_plan`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn imported_shot_plan_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::imported_shot_plan_json(&input_json).map_err(crema_err)
}

/// Which archive photo lands on which bag after the merge: an
/// `ArchivePhotoBindInput` in, `ArchivePhotoBinds` out. See
/// [`de1_domain::archive_photo_binds`].
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn archive_photo_binds_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::archive_photo_binds_json(&input_json).map_err(crema_err)
}

/// The two bean-library export formats, label, detail and file name, as an
/// `ArchiveFormatInfo[]` JSON. See [`de1_domain::archive_export_formats`].
#[uniffi::export]
#[must_use]
pub fn archive_export_formats_json() -> String {
    de1_domain::archive_export_formats_json()
}

/// The `.crema.zip` member names (the library and backup JSONL members, the
/// photos' directory) as an `ArchiveLayout` JSON (#704). See
/// [`de1_domain::archive_layout`].
#[uniffi::export]
#[must_use]
pub fn archive_layout_json() -> String {
    de1_domain::archive_layout_json()
}

/// Import a Beanconqueror main export JSON. See
/// [`de1_domain::import_beanconqueror_json`].
///
/// # Errors
///
/// Returns the JSON parse error string when the payload isn't a
/// well-formed object.
#[uniffi::export]
pub fn import_beanconqueror_json(
    merged_main_json: String,
    now_unix_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::import_beanconqueror_json(&merged_main_json, now_unix_ms).map_err(crema_err)
}

/// Derive the maintenance readout (filter capacity %, litres since
/// descale, hours since clean) from the persisted state. See
/// [`de1_domain::maintenance_readout_json`].
///
/// # Errors
///
/// Returns the JSON parse error string when `state_json` doesn't
/// deserialise into a `MaintenanceState`.
#[uniffi::export]
pub fn maintenance_readout(state_json: String, now_ms: i64) -> Result<String, CremaError> {
    de1_domain::maintenance_readout_json(&state_json, now_ms).map_err(crema_err)
}

/// Apply a `MaintenanceAction` (a recorded shot, a shower-screen clean, a
/// burr change or interval) to the persisted state. See
/// [`de1_domain::maintenance_apply_json`].
///
/// # Errors
///
/// The JSON error string when either input doesn't parse.
#[uniffi::export]
pub fn maintenance_apply(
    state_json: String,
    action_json: String,
    now_ms: i64,
) -> Result<String, CremaError> {
    de1_domain::maintenance_apply_json(&state_json, &action_json, now_ms).map_err(crema_err)
}

/// Classify a DE1 firmware build (MMR `0x800010`; `None` = not read yet)
/// against crema's known-builds table, as a JSON-encoded
/// `FirmwareBuildReport`. See [`de1_domain::classify_firmware_build_json`].
#[uniffi::export]
#[must_use]
pub fn classify_firmware_build(installed: Option<u32>) -> String {
    de1_domain::classify_firmware_build_json(installed)
}

/// Whether hot water asked for right after a shot starts at once on this DE1,
/// from its raw `GhcInfo`, firmware build and model (`None` = not read). For
/// the words on a DE1 that starts its flows at the group head. See
/// [`de1_domain::water_follow::water_starts_after_shot`].
#[uniffi::export]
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
/// `FirmwareArtifact`; the shells filter nothing themselves. See [`de1_domain::offered_firmware`].
#[uniffi::export]
#[must_use]
pub fn offered_firmware() -> String {
    de1_domain::offered_firmware_json()
}

/// The id of the manifest image the updater selects when it opens, for an
/// installed build (`None` = not read yet). See [`de1_domain::preselected_firmware`].
#[uniffi::export]
#[must_use]
pub fn preselected_firmware(installed: Option<u32>) -> Option<String> {
    de1_domain::preselected_firmware(installed).map(|a| a.id)
}

/// Validate a downloaded firmware file against the pinned manifest, as a JSON
/// `FirmwareImageCheck`. See [`de1_domain::validate_firmware_image`].
#[uniffi::export]
#[must_use]
pub fn validate_firmware_image(image: Vec<u8>) -> String {
    de1_domain::validate_firmware_image_json(&image)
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

/// Convert an editable `CremaProfile` JSON into the wire `Profile` JSON the DE1
/// upload / v2-export path speaks. The segment↔step adapter lives in the core
/// so every shell shares one mapping. See
/// [`de1_domain::crema_profile_to_wire_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the JSON is malformed.
#[uniffi::export]
pub fn crema_profile_to_wire(crema_json: String) -> Result<String, CremaError> {
    de1_domain::crema_profile_to_wire_json(&crema_json).map_err(crema_err)
}

/// Convert a wire `Profile` JSON into an editable `CremaProfile` JSON (the
/// editor / library shape), synthesising roast / tags / defaults. See
/// [`de1_domain::crema_profile_from_wire_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the JSON is malformed.
#[uniffi::export]
pub fn crema_profile_from_wire(wire_json: String) -> Result<String, CremaError> {
    de1_domain::crema_profile_from_wire_json(&wire_json).map_err(crema_err)
}

/// Build a fresh, empty custom `CremaProfile` (JSON) seeded from the user's
/// brew defaults (`{doseG, ratio, brewTempC, preinfusionS}` JSON). See
/// [`de1_domain::blank_crema_profile_json`].
///
/// # Errors
///
/// Returns a [`CremaError`] when the defaults JSON is malformed.
#[uniffi::export]
pub fn blank_crema_profile(defaults_json: String) -> Result<String, CremaError> {
    de1_domain::blank_crema_profile_json(&defaults_json).map_err(crema_err)
}

/// The out-of-box brew defaults (`{doseG, ratio, brewTempC, preinfusionS}` JSON)
/// the settings store seeds from — so the Android shell no longer hardcodes
/// `18` / `2.0` / `93` / `8`. Mirrors the wasm `defaultBrewDefaults`; see
/// [`de1_domain::default_brew_defaults_json`].
#[uniffi::export]
pub fn default_brew_defaults_json() -> String {
    de1_domain::default_brew_defaults_json()
}

/// The default segment list for a brand-new profile, as a JSON array of
/// `ProfileSegment`. See [`de1_domain::default_segments_json`].
#[uniffi::export]
pub fn default_profile_segments() -> String {
    de1_domain::default_segments_json()
}

/// Every built-in profile adapted into the editable `CremaProfile` shape, as a
/// JSON array — the library store's single read at startup. See
/// [`de1_domain::builtin_crema_profiles_json`].
#[uniffi::export]
pub fn builtin_crema_profiles() -> String {
    de1_domain::builtin_crema_profiles_json()
}

/// The DE1's fixed GATT layout (UUIDs) as JSON. The shell scans + subscribes
/// using these instead of hardcoding the map, so the web + Android shells share
/// one source. The core stays sans-IO — it only describes the layout. See
/// `de1_app::de1_uuids`.
#[uniffi::export]
pub fn de1_uuids() -> String {
    de1_app::de1_uuids_json()
}

/// The connect-time notify subscriptions (`De1Subscription[]` JSON), in
/// subscribe order, each marked required or best-effort. The shell awaits
/// every subscribe and fails the connect on a required one. See
/// `de1_app::de1_subscriptions`.
#[uniffi::export]
pub fn de1_subscriptions() -> String {
    de1_app::de1_subscriptions_json()
}

/// What to subscribe to besides `de1_subscriptions` once the DE1's model is
/// known (`De1Subscription[]` JSON): a Bengle's own sample, else nothing. See
/// `de1_app::de1_model_subscriptions`.
#[uniffi::export]
pub fn de1_model_subscriptions(model: u32) -> String {
    de1_app::de1_model_subscriptions_json(model)
}

/// The connect-time seed reads (`De1SeedRead[]` JSON), in read order. See
/// `de1_app::de1_seed_reads`.
#[uniffi::export]
pub fn de1_seed_reads() -> String {
    de1_app::de1_seed_reads_json()
}

/// The MMR registers read for the machine's identity after a connect, in read
/// order. See `de1_app::connect_identity_registers`.
#[uniffi::export]
pub fn connect_identity_registers() -> Vec<MmrReg> {
    de1_app::connect_identity_registers()
        .into_iter()
        .filter_map(mmr_reg_for)
        .collect()
}

/// The notification source a DE1 characteristic's notifications and seed-read
/// bytes feed, or `None` for one the shell doesn't dispatch. See
/// `de1_app::de1_notification_source`.
#[uniffi::export]
pub fn de1_notification_source(characteristic: String) -> Option<NotificationSource> {
    Some(match de1_app::de1_notification_source(&characteristic)? {
        Source::De1State => NotificationSource::De1State,
        Source::De1ShotSample => NotificationSource::De1ShotSample,
        Source::De1WaterLevels => NotificationSource::De1WaterLevels,
        Source::De1MmrRead => NotificationSource::De1MmrRead,
        Source::De1ShotSettings => NotificationSource::De1ShotSettings,
        Source::De1Calibration => NotificationSource::De1Calibration,
        Source::De1Version => NotificationSource::De1Version,
        Source::De1BengleSample => NotificationSource::De1BengleSample,
        _ => return None,
    })
}

/// The FFI [`MmrReg`] for a core register — the inverse of
/// `From<MmrReg> for MmrRegister`, for the registers the FFI mirrors.
fn mmr_reg_for(register: MmrRegister) -> Option<MmrReg> {
    Some(match register {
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
        #[allow(unreachable_patterns)]
        _ => return None,
    })
}

/// The DE1 characteristic UUID a `Command.WriteCharacteristic`'s `WriteTarget`
/// (passed by its serde name, e.g. `"De1ProfileFrame"`) is written to, or
/// `None` for an unknown target. The one `WriteTarget` → UUID map. See
/// `de1_app::de1_write_target_uuid`.
#[uniffi::export]
pub fn de1_write_target_uuid(target: String) -> Option<String> {
    de1_app::de1_write_target_uuid_by_name(&target)
}

/// Opaque real physical recipe capture. Keeps the original telemetry and
/// private Undo provenance in Rust; the shell never remints a row.
#[derive(uniffi::Object)]
pub struct RecipeShotHandoff {
    inner: Mutex<de1_app::RecipeShotHandoff>,
}
impl RecipeShotHandoff {
    fn lock(&self) -> Result<MutexGuard<'_, de1_app::RecipeShotHandoff>, CremaError> {
        self.inner
            .lock()
            .map_err(|_| crema_err("Recipe handoff is unavailable"))
    }
}
#[uniffi::export]
impl RecipeShotHandoff {
    /// The handle a durable capture inbox entry delivers through.
    #[uniffi::constructor]
    pub fn from_entry_json(entry_json: String) -> Result<Arc<Self>, CremaError> {
        de1_app::RecipeShotHandoff::from_entry_json(&entry_json)
            .map(|inner| {
                Arc::new(Self {
                    inner: Mutex::new(inner),
                })
            })
            .map_err(crema_err)
    }
    pub fn snapshot_json(&self) -> Result<String, CremaError> {
        self.lock()?.snapshot_json().map_err(crema_err)
    }
    pub fn prepare_capture_json(&self, facts_json: String) -> Result<String, CremaError> {
        self.lock()?
            .prepare_capture_json(&facts_json)
            .map_err(crema_err)
    }
}

/// The Crema core, exposed to the Kotlin shell.
///
/// Methods that produce a [`CoreOutput`] return it as a JSON string; the shell
/// deserializes it into types generated by `typeshare`. Other methods take and
/// return plain scalars.
#[derive(uniffi::Object)]
pub struct CremaBridge {
    inner: Mutex<CremaCore>,
    /// Lock-free mirror of the core's read-only flag. Read by [`emit`](Self::emit)
    /// to drop machine/scale writes from a [`CoreOutput`] before it crosses to
    /// the shell — an atomic (not the core mutex) so it can be consulted while
    /// the guard that produced the output is still alive. Kept in sync by
    /// [`set_read_only`](Self::set_read_only).
    read_only: AtomicBool,
}

impl CremaBridge {
    /// Lock the wrapped core. The mutex is poisoned only by a panic inside a
    /// core method; the core does not panic in practice, but if it ever does
    /// we recover the inner guard rather than aborting the host process — the
    /// Android shell would otherwise crash the app on a poisoned mutex.
    fn core(&self) -> MutexGuard<'_, CremaCore> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn local_recipe<T>(
        &self,
        f: impl FnOnce(&mut CremaCore) -> Result<T, String>,
    ) -> Result<T, CremaError> {
        if self.read_only.load(Ordering::Relaxed) {
            return Err(crema_err("Recipe capture requires the local core"));
        }
        let mut core = self.core();
        f(&mut core).map_err(crema_err)
    }

    // A mirror transition can race the core mutex, as with emit(). Never
    // leak a nested CoreOutput's physical commands across that boundary.
    fn recipe_output(&self, result: Result<String, CremaError>) -> Result<String, CremaError> {
        let result = result?;
        if !self.read_only.load(Ordering::Relaxed) {
            return Ok(result);
        }
        let mut value: serde_json::Value = serde_json::from_str(&result).map_err(crema_err)?;
        // A refusal (`{"refused": …}`) carries no output to strip.
        if value.get("refused").is_some() {
            return Ok(result);
        }
        value["output"]["commands"] = serde_json::json!([]);
        serde_json::to_string(&value).map_err(crema_err)
    }

    /// Serialize a [`CoreOutput`] to JSON, first dropping every machine/scale
    /// write when this bridge is a **read-only mirror** (a secondary). The core
    /// also self-gates its *autonomous* (notification / tick) writes; this is
    /// the comprehensive boundary that additionally suppresses shell-driven
    /// command emission (e.g. the connect-time MMR read sweep), so a mirror
    /// emits no writes from any path. Events always cross intact — the UI still
    /// updates. The flag is read via an atomic, so this is safe even while the
    /// core guard that produced `out` is still held by the caller.
    fn emit(&self, mut out: CoreOutput) -> String {
        if self.read_only.load(Ordering::Relaxed) {
            out.commands.clear();
        }
        json(out)
    }
}

impl Default for CremaBridge {
    fn default() -> CremaBridge {
        CremaBridge::new()
    }
}

#[uniffi::export]
impl CremaBridge {
    /// Create a core in the idle state.
    #[uniffi::constructor]
    pub fn new() -> CremaBridge {
        CremaBridge {
            inner: Mutex::new(CremaCore::new()),
            read_only: AtomicBool::new(false),
        }
    }

    /// Feed a raw GATT notification. Returns a JSON-encoded [`CoreOutput`].
    pub fn on_notification(
        &self,
        source: NotificationSource,
        data: Vec<u8>,
        now_ms: u64,
    ) -> String {
        self.emit(self.core().on_notification(source.into(), &data, now_ms))
    }

    /// Feed one grinder notification ([`NotificationSource::GrinderNotify`]),
    /// as [`on_notification`](Self::on_notification) does, and get back what
    /// the core recorded for it: the frames to write to the shell's capture
    /// file in place of the raw bytes. See
    /// [`CremaCore::on_grinder_notification`](de1_app::CremaCore::on_grinder_notification).
    pub fn on_grinder_notification(&self, data: Vec<u8>, now_ms: u64) -> GrinderNotified {
        let (out, capture) = self.core().on_grinder_notification(&data, now_ms);
        GrinderNotified {
            output: self.emit(out),
            capture,
        }
    }

    /// The synthesised ack for a profile write of upload `upload_id` (its
    /// `ProfileUploadStarted` number). Ignored unless that upload is still
    /// running. See
    /// [`CremaCore::on_profile_write_ack`](de1_app::CremaCore::on_profile_write_ack).
    pub fn on_profile_write_ack(
        &self,
        source: NotificationSource,
        data: Vec<u8>,
        now_ms: u64,
        upload_id: u32,
    ) -> String {
        self.emit(
            self.core()
                .on_profile_write_ack(source.into(), &data, now_ms, upload_id),
        )
    }

    /// Feed a periodic clock tick. Returns a JSON-encoded [`CoreOutput`].
    pub fn on_tick(&self, now_ms: u64) -> String {
        self.emit(self.core().on_tick(now_ms))
    }

    /// The DE1 acknowledged a `Command::Stop` write at `at_ms`, on the link it
    /// has now. Only for one that was written: not cancelled, failed or timed
    /// out. `at_ms` is taken where the platform reports the write, on the
    /// clock of the notifications' stamps. See `CremaCore::stop_written`.
    pub fn stop_written(&self, at_ms: u64) -> String {
        self.emit(
            self.core()
                .stop_written(std::time::Duration::from_millis(at_ms)),
        )
    }

    /// Report how one scale write the shell sent went (`ok` = it landed).
    /// Returns a JSON-encoded [`CoreOutput`] that may carry
    /// `Event::ScaleLinkDead`. See `CremaCore::on_scale_write_result`.
    pub fn on_scale_write_result(&self, ok: bool) -> String {
        self.emit(self.core().on_scale_write_result(ok))
    }

    /// What Brew has selected for the next shot, a `ShotSelections` JSON:
    /// call it whenever a part changes; the core freezes a copy when a shot
    /// starts, whoever started it (REVIEW-CORE H3). See
    /// `CremaCore::set_shot_selections`.
    pub fn set_shot_selections(&self, selections_json: String) -> Result<(), CremaError> {
        self.core()
            .set_shot_selections_json(&selections_json)
            .map_err(crema_err)
    }

    /// The coffee and profile of the next shot, a `ShotPair` JSON or `null`.
    /// When it changes, look its shots up (`HistoryDb::shots_behind`) and
    /// hand them in. See `CremaCore::next_shot_pair`.
    pub fn next_shot_pair(&self) -> String {
        serde_json::to_string(&self.core().next_shot_pair()).unwrap_or_else(|_| "null".into())
    }

    /// The shots the history has for that pair (`BehindShots` JSON). See
    /// `CremaCore::set_shots_behind`.
    pub fn set_shots_behind(
        &self,
        pair_json: String,
        shots_json: String,
    ) -> Result<(), CremaError> {
        self.core()
            .set_shots_behind_json(&pair_json, &shots_json)
            .map_err(crema_err)
    }

    /// The history changed (`None`: anything may have): the next shot's ones it
    /// may have made wrong go at once. `true` when one went. See
    /// `CremaCore::shots_behind_changed`.
    pub fn shots_behind_changed(&self, change: Option<history::HistoryChangeSet>) -> bool {
        self.core()
            .shots_behind_changed(change.map(Into::into).as_ref())
    }

    /// The shot to draw behind the graph, a `BehindShot` JSON or `null`:
    /// `setting` is `CommonSettings.graphBehind` (`off` when unset), and
    /// `shot_shown` says the graph still shows the last shot, not the ready
    /// state. See `CremaCore::graph_behind`.
    pub fn graph_behind(&self, setting: String, shot_shown: bool) -> String {
        let core = self.core();
        let shot = core.graph_behind(de1_domain::GraphBehind::parse(&setting), shot_shown);
        serde_json::to_string(&shot).unwrap_or_else(|_| "null".into())
    }

    /// Brew's selected recipe (`None` in Espresso) and the active grinder's
    /// catalogue id: call it whenever either changes. A recipe pick's grinder
    /// settings go out only while both are the pick's. See
    /// [`de1_app::CremaCore::set_brew_recipe`].
    pub fn set_brew_recipe(&self, recipe_id: Option<String>, grinder_model: Option<String>) {
        self.core().set_brew_recipe(recipe_id, grinder_model);
    }

    /// The last finished shot as a `StoredShot` JSON (or `null`), assembled by
    /// the core from its own record, the selections it froze at the shot's
    /// start and the shell's `ShotCaptureContext` JSON. Call it on
    /// `ShotCompleted`; one-shot. See `CremaCore::take_stored_shot`.
    pub fn take_stored_shot(&self, ctx_json: String) -> Result<String, CremaError> {
        self.core()
            .take_stored_shot_json(&ctx_json)
            .map_err(crema_err)
    }

    // ── Ordered local recipe capture (schema-3 authority only) ──

    pub fn recipe_attributed_active(&self) -> bool {
        !self.read_only.load(Ordering::Relaxed) && self.core().recipe_attributed_active()
    }
    pub fn recipe_pending_kind(&self) -> Option<String> {
        if self.read_only.load(Ordering::Relaxed) {
            None
        } else {
            self.core().recipe_pending_kind()
        }
    }
    /// The native identity of the FIFO's head: an inbox entry with it is
    /// stored but not yet released, so it is never delivered.
    pub fn recipe_pending_head_id(&self) -> Option<String> {
        if self.read_only.load(Ordering::Relaxed) {
            None
        } else {
            self.core().recipe_pending_head_id()
        }
    }
    pub fn recipe_run_view_json(&self) -> Result<String, CremaError> {
        self.core().recipe_run_view_json().map_err(crema_err)
    }
    /// The recipe picked on Brew, a `RecipeDoc` JSON, or `None` for a profile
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
        now_ms: u64,
    ) -> Result<String, CremaError> {
        let out = self
            .core()
            .set_picked_recipe_json(doc_json.as_deref(), shot_profiles.as_deref(), now_ms)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }
    /// What the run says to Home Assistant: a `RecipeStatus` JSON.
    pub fn recipe_status_json(&self) -> Result<String, CremaError> {
        self.core().recipe_status_json().map_err(crema_err)
    }
    /// The hot-water pour now running: a `WaterPourView` JSON, `null` for
    /// none. A pure read; ask after each output and on the UI's own clock.
    pub fn water_pour_view_json(&self) -> Result<String, CremaError> {
        self.core().water_pour_view_json().map_err(crema_err)
    }
    /// What the next Shot step of a recipe would start with now, its own
    /// profile and this cup, armed or only picked: `{ doc, shotProfiles?,
    /// defaults }` JSON in, a `RecipeShotPreview` JSON or `null` out.
    pub fn recipe_shot_preview_json(&self, request: String) -> Result<String, CremaError> {
        self.core()
            .recipe_shot_preview_json(&request)
            .map_err(crema_err)
    }
    /// The recipe picked on Brew before Start arms it, with this cup's dose:
    /// `{ doc, units?, shotProfiles? }` JSON in, a `RecipeRunView` JSON out.
    pub fn recipe_ready_view_json(&self, request: String) -> Result<String, CremaError> {
        self.core()
            .recipe_ready_view_json(&request)
            .map_err(crema_err)
    }
    /// The pick gate (recipes-unified §3.4): a `PickRequest` JSON in, a
    /// `PickVerdict` JSON out, from the core's own lock and run.
    pub fn pick_json(&self, request: String) -> Result<String, CremaError> {
        self.core().pick_json(&request).map_err(crema_err)
    }
    /// What selecting a bag changes, with the run this core holds (#1307): a
    /// `BagSelectInput` JSON in, a `BagSelection` JSON out.
    pub fn resolve_bag_selection_json(&self, input: String) -> Result<String, CremaError> {
        self.core()
            .resolve_bag_selection_json(&input)
            .map_err(crema_err)
    }
    /// Make a pick (X69): `{ request: PickRequest, at }` JSON in; the gate's
    /// answer and what to send out, `{ verdict, output }`. An allowed pick
    /// has ended the run it leaves; the shell makes the selection next.
    /// `{"refused": message}` when the run's End was refused: nothing changed.
    pub fn commit_pick_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.commit_pick_json(&request)))
    }
    /// The config snapshot's recipe fields for the remotes (§7.1):
    /// `{ records }` in, a `RecipeRelayFields` JSON out.
    pub fn recipe_relay_fields_json(&self, input: String) -> Result<String, CremaError> {
        self.core()
            .recipe_relay_fields_json(&input)
            .map_err(crema_err)
    }
    /// A remote's `setActiveRecipe` on this hub: `{ id, remote, hub, records }`
    /// in, a `RelayRecipePick` JSON out. It decides and changes nothing.
    pub fn relay_recipe_pick_json(&self, input: String) -> Result<String, CremaError> {
        self.core()
            .relay_recipe_pick_json(&input)
            .map_err(crema_err)
    }
    pub fn recipe_arm_local_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_arm_local_json(&request))
    }
    /// Arm, with an expected refusal (a flow on the DE1, a recipe already
    /// running) as an ordinary result, `{"refused": message}`: it changed
    /// nothing. A thrown error is a failure (#1064).
    pub fn recipe_arm_local_outcome_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_arm_local_outcome_json(&request))
    }
    pub fn recipe_checkpoint_local_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_checkpoint_local_json(&request))
    }
    pub fn recipe_resume_local_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_resume_local_json(&request))
    }
    pub fn recipe_pending_capture(&self) -> Option<u32> {
        if self.read_only.load(Ordering::Relaxed) {
            None
        } else {
            self.core().recipe_pending_capture()
        }
    }
    pub fn recipe_take_shot_json(
        &self,
        capture_id: u32,
        ctx: String,
    ) -> Result<Option<Arc<RecipeShotHandoff>>, CremaError> {
        self.local_recipe(|c| c.recipe_take_shot_json(capture_id, &ctx))
            .map(|h| {
                h.map(|inner| {
                    Arc::new(RecipeShotHandoff {
                        inner: Mutex::new(inner),
                    })
                })
            })
    }
    /// The sealed head as its durable inbox entry, without taking it.
    pub fn recipe_head_entry_json(
        &self,
        capture_id: Option<u32>,
        ctx: Option<String>,
    ) -> Result<Option<String>, CremaError> {
        self.local_recipe(|c| c.recipe_head_entry_json(capture_id, ctx.as_deref()))
    }
    /// Release the head once its entry is stored durably.
    pub fn recipe_ack_entry_json(&self, entry_json: String) -> Result<(), CremaError> {
        self.local_recipe(|c| c.recipe_ack_entry_json(&entry_json))
    }
    /// The checkpoint queued with the unowned head, stored with it in one write.
    pub fn recipe_head_companion_json(&self) -> Result<Option<String>, CremaError> {
        self.local_recipe(|c| c.recipe_head_companion_json())
    }
    /// Release the head and its companion once both are stored durably.
    pub fn recipe_ack_pair_json(
        &self,
        entry_json: String,
        companion_json: String,
    ) -> Result<(), CremaError> {
        self.local_recipe(|c| c.recipe_ack_pair_json(&entry_json, &companion_json))
    }
    pub fn recipe_take_unowned_json(
        &self,
        capture_id: u32,
        ctx: String,
    ) -> Result<Option<String>, CremaError> {
        self.local_recipe(|c| c.recipe_take_unowned_json(capture_id, &ctx))
    }
    /// The local capture route takes ownership of every recordable
    /// completion: each is queued with its own native identity.
    /// Retire the local route (attribution with it); the count of queued
    /// completions it never took in, now dropped.
    pub fn recipe_retire_route(&self) -> Result<u32, CremaError> {
        self.local_recipe(|c| Ok(c.recipe_retire_route()))
    }
    /// Open the write-behind route (X66), `{authority, checkpoint, at}`,
    /// once the inbox is fully written: from here taps take no history facts
    /// and every change is queued as a numbered entry.
    pub fn recipe_open_route_json(&self, request: String) -> Result<(), CremaError> {
        self.local_recipe(|c| c.recipe_open_route_json(&request))
    }
    /// What to tell the person when the store has set a recipe's change aside
    /// for good (#1323), or none. `request`: `{commit, plain}`.
    pub fn recipe_refused_line(&self, request: String) -> Result<Option<String>, CremaError> {
        self.local_recipe(|c| c.recipe_refused_line(&request))
    }
    /// Reopen the write-behind route after a verdict (X66 item 6), in one
    /// step and only while nothing waits in the core; false while something
    /// does.
    pub fn recipe_reopen_route_json(&self, request: String) -> Result<bool, CremaError> {
        self.local_recipe(|c| c.recipe_reopen_route_json(&request))
    }
    /// Recipe changes queued in the core, not yet taken into the inbox.
    pub fn recipe_waiting(&self) -> u32 {
        if self.read_only.load(Ordering::Relaxed) {
            0
        } else {
            self.core().recipe_waiting()
        }
    }
    /// After each consumer round: whether saves keep failing, and how many
    /// changes wait (the core's and the inbox's). While failing, no recipe
    /// arms and no recipe Start goes to the machine.
    pub fn recipe_set_saves_failing(&self, failing: bool, waiting: u32) -> Result<(), CremaError> {
        self.local_recipe(|c| {
            c.recipe_set_saves_failing(failing, waiting);
            Ok(())
        })
    }
    pub fn recipe_set_local_capture(&self, enabled: bool) -> Result<(), CremaError> {
        self.local_recipe(|c| {
            c.recipe_set_local_capture(enabled);
            Ok(())
        })
    }
    pub fn recipe_take_session_json(&self, facts: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_take_session_json(&facts))
    }
    pub fn recipe_hand_input_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_hand_input_json(&request)))
    }
    /// Hand input to the run, with an expected refusal ("Finish steaming
    /// first") as an ordinary result, `{"refused": message}`: it changed
    /// nothing. A thrown error is a failure the shell halts on (#1064).
    pub fn recipe_hand_input_outcome_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_hand_input_outcome_json(&request)))
    }
    pub fn recipe_runner_action_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_runner_action_json(&request)))
    }
    /// A run action from this app's UI, Start included (§3.7).
    pub fn recipe_action_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_action_json(&request)))
    }
    /// A remote's `recipeStep` or `endRecipe` on this hub (§7.1): the
    /// `control` frame's method and args as they came, with this cut's
    /// facts. The only way a remote's tap reaches the run.
    pub fn hub_apply_relay_command_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.hub_apply_relay_command_json(&request)))
    }
    /// Why this hub doesn't run a remote's plain Coffee, Steam or Hot water
    /// tapped at `tapped_ms` on this hub's clock (X61), asked right before
    /// it would run at `at_mono_ms`; `None` to run it.
    pub fn hub_relay_start_refusal(&self, tapped_ms: u64, at_mono_ms: u64) -> Option<String> {
        self.core()
            .hub_relay_start_refusal(tapped_ms, at_mono_ms)
            .map(str::to_owned)
    }
    /// [`Self::recipe_action_json`] with an expected refusal as an ordinary
    /// result, `{"refused": message}`: it changed nothing and sent nothing.
    pub fn recipe_action_outcome_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_action_outcome_json(&request)))
    }
    /// Set a Steam step's grams or seconds for this cup, `{facts?, at, runId,
    /// stepId, set: {"milkG": 150} | {"steamS": 25} | null}` (#1207); the
    /// answer is [`Self::recipe_action_outcome_json`]'s. An empty `runId` is
    /// the picked recipe before Start (#1494): the value waits for the arm.
    pub fn recipe_set_steam_step_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_set_steam_step_json(&request)))
    }
    /// The armed recipe with this cup's values in it (#1390), `{recipe}` as
    /// stored: a `QuickSaveRecipe` or `null`, the Save plan's `recipe`.
    pub fn recipe_quick_save_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_quick_save_json(&request))
    }
    /// The Done card's Save (#1494), `{recipe}` as stored: a
    /// `QuickSaveRecipe` with what the cup that is Done was made with, stored
    /// and told as any (`recipe_saved_json`); or `null` for nothing to save.
    pub fn recipe_done_save_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_done_save_json(&request))
    }
    /// That recipe is stored, or with `undo` the one before it is again:
    /// `{facts?, at, recipe, validation, shotProfiles, cup, undo?}`; the
    /// answer is [`Self::recipe_action_outcome_json`]'s.
    pub fn recipe_saved_json(&self, request: String) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| c.recipe_saved_json(&request)))
    }
    /// Arm from MQTT, Home Assistant or the widget: arm-only (§3.8). An
    /// expected refusal is an ordinary result, `{"refused": message}`.
    pub fn recipe_arm_headless_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_arm_headless_json(&request))
    }
    /// Take a shot out of the live run. An expected refusal is an ordinary
    /// result, `{"refused": message}`: it changed nothing.
    pub fn recipe_detach_local_outcome_json(&self, request: String) -> Result<String, CremaError> {
        self.local_recipe(|c| c.recipe_detach_local_outcome_json(&request))
    }
    pub fn recipe_keep_discard_json(
        &self,
        handle: Arc<RecipeShotHandoff>,
        request: String,
    ) -> Result<String, CremaError> {
        self.recipe_output(self.local_recipe(|c| {
            let mut h = handle.lock().map_err(|e| e.to_string())?;
            c.recipe_keep_discard_json(&mut h, &request)
        }))
    }

    /// Discard all session state — e.g. on disconnect. Returns the teardown's
    /// `CoreOutput` JSON: a scale-timer stop when the DE1 went away mid-shot.
    pub fn reset(&self) -> String {
        let out = self.core().reset();
        self.emit(out)
    }

    /// The DE1 link dropped unexpectedly (auto-reconnect starting). Keeps the
    /// session, stops the scale's timer if a shot had it running. See
    /// [`CremaCore::de1_link_lost`].
    pub fn de1_link_lost(&self) -> String {
        let out = self.core().de1_link_lost();
        self.emit(out)
    }

    /// The core's rolling BLE capture for `[from_ms, to_ms]` (the same clock
    /// the shell passes to [`Self::on_notification`]), with the connect-phase
    /// identity entries and the META prelude ahead of it: one shot's
    /// replayable capture (#645), the bytes web keeps for a shot. Empty when
    /// the recorder holds nothing.
    pub fn capture_slice_jsonl(&self, from_ms: u64, to_ms: u64) -> String {
        self.core().capture_slice_jsonl(from_ms, to_ms)
    }

    /// Identify and connect a scale from its discovered GATT `service_uuids`
    /// and BLE `advertised_name`. Returns the connected scale's display label,
    /// or `None` if nothing matched. A distinctive discovered service wins over
    /// the name (Acaia generation, rebrand, mixed-case); pass an empty list for
    /// name-only identification.
    pub fn connect_scale(
        &self,
        advertised_name: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.core().connect_scale(&advertised_name, &service_uuids)
    }

    /// Disconnect the scale: reset the core's scale slice (the identified
    /// codec + every scale-derived reading) without touching user prefs or the
    /// shot / profile config (AND4). The shell calls this when the scale's BLE
    /// link drops. See [`de1_app::CremaCore::disconnect_scale`].
    pub fn disconnect_scale(&self) {
        self.core().disconnect_scale();
    }

    /// The cup scale's link dropped and the shell will connect it anew: no
    /// water follows the shot (#864). Returns a `CoreOutput` JSON. See
    /// `CremaCore::scale_link_lost_for_water`.
    pub fn scale_link_lost_for_water(&self) -> String {
        self.emit(self.core().scale_link_lost_for_water())
    }

    /// Identify and connect a grinder from its BLE `advertised_name` and
    /// discovered GATT `service_uuids`. Returns its model id, or `None` if
    /// nothing matched. A second connect replaces the first. See
    /// [`de1_app::CremaCore::connect_grinder`].
    pub fn connect_grinder(
        &self,
        advertised_name: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.core()
            .connect_grinder(&advertised_name, &service_uuids)
    }

    /// The shell subscribed to the grinder's notify characteristic: returns a
    /// `CoreOutput` JSON whose `WriteGrinder` commands (the handshake) go out
    /// in order, with response. `max_packet` is `min(MTU - 3, 512)` after the
    /// MTU request, or 20 when unknown. See
    /// [`de1_app::CremaCore::grinder_subscribed`].
    pub fn grinder_subscribed(&self, max_packet: u32, now_ms: u64) -> String {
        let out = self.core().grinder_subscribed(max_packet, now_ms);
        self.emit(out)
    }

    /// The grinder link dropped or the user disconnected: drop its driver.
    /// Returns a `CoreOutput` JSON that may carry a `GrindCompleted` for a
    /// grind the drop cut off. See [`de1_app::CremaCore::disconnect_grinder`].
    pub fn disconnect_grinder(&self) -> String {
        let out = self.core().disconnect_grinder();
        self.emit(out)
    }

    /// The connected grinder's GATT UUIDs, a `GrinderUuids` JSON, or `None`
    /// with no grinder.
    pub fn grinder_uuids(&self) -> Option<String> {
        self.core()
            .grinder_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// What the connected grinder reports and accepts, a
    /// `GrinderCapabilities` JSON, or `None` with no grinder.
    pub fn grinder_capabilities(&self) -> Option<String> {
        self.core()
            .grinder_capabilities()
            .and_then(|caps| serde_json::to_string(&caps).ok())
    }

    /// The grinder record the connected grinder is linked to (the shell's
    /// per-device link; `None` unlinks). Returns a `CoreOutput` JSON (follow
    /// mode may change). See [`de1_app::CremaCore::set_grinder_link`].
    pub fn set_grinder_link(&self, grinder_id: Option<String>) -> String {
        let out = self.core().set_grinder_link(grinder_id);
        self.emit(out)
    }

    /// "Pause following" for this session, or resume. Returns a `CoreOutput`
    /// JSON. See [`de1_app::CremaCore::set_grinder_follow_paused`].
    pub fn set_grinder_follow_paused(&self, paused: bool) -> String {
        let out = self.core().set_grinder_follow_paused(paused);
        self.emit(out)
    }

    /// Follow mode now, a `GrinderFollowView` JSON. See
    /// [`de1_app::CremaCore::grinder_follow`].
    pub fn grinder_follow(&self) -> String {
        serde_json::to_string(&self.core().grinder_follow()).unwrap_or_default()
    }

    /// The grinder record whose grind the collar sets now (a bag pick's and a
    /// grinder switch's `followedGrinderId`), or `None`. See
    /// [`de1_app::CremaCore::followed_grinder_id`].
    pub fn followed_grinder_id(&self) -> Option<String> {
        self.core().followed_grinder_id()
    }

    /// The shell wrote one `WriteGrinder` frame at `now_ms`: a request's
    /// reply deadline runs from its last frame written. See
    /// [`de1_app::CremaCore::grinder_frame_written`].
    pub fn grinder_frame_written(&self, now_ms: u64) {
        self.core().grinder_frame_written(now_ms);
    }

    /// The Devices › Grinder Off switch for automatic grinder settings
    /// (grind-by-weight GW2, A16). The core starts off: pass the stored
    /// setting (on by default) at start. Returns a `CoreOutput` JSON. See
    /// [`de1_app::CremaCore::set_grinder_apply_enabled`].
    pub fn set_grinder_apply_enabled(&self, enabled: bool) -> String {
        let out = self.core().set_grinder_apply_enabled(enabled);
        self.emit(out)
    }

    /// A bag pick's grinder settings (`BagSelection.grinderApply`, a
    /// `GrinderApplyTarget` JSON), sent automatically once every hold has
    /// cleared. Returns a `CoreOutput` JSON. See
    /// [`de1_app::CremaCore::grinder_apply`].
    ///
    /// # Errors
    /// On a malformed target.
    pub fn grinder_apply(&self, target_json: String, now_ms: u64) -> Result<String, CremaError> {
        let out = self
            .core()
            .grinder_apply_json(&target_json, now_ms)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// A recipe pick's one submission for the grinder: the
    /// `recipe_grinder_apply` call's answer (a `RecipeGrinderPick` JSON), for
    /// every recipe pick. Returns a `CoreOutput` JSON. See
    /// [`de1_app::CremaCore::grinder_pick_recipe`].
    ///
    /// # Errors
    /// On a malformed pick.
    pub fn grinder_pick_recipe(
        &self,
        pick_json: String,
        now_ms: u64,
    ) -> Result<String, CremaError> {
        let out = self
            .core()
            .grinder_pick_recipe_json(&pick_json, now_ms)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// The grind chip's Undo of the last grinder apply. Returns a
    /// `CoreOutput` JSON. See [`de1_app::CremaCore::grinder_apply_undo`].
    pub fn grinder_apply_undo(&self, now_ms: u64) -> String {
        let out = self.core().grinder_apply_undo(now_ms);
        self.emit(out)
    }

    /// The shell held back a grinder setting write whole. Returns a
    /// `CoreOutput` JSON. See [`de1_app::CremaCore::grinder_write_withheld`].
    pub fn grinder_write_withheld(&self) -> String {
        let out = self.core().grinder_write_withheld();
        self.emit(out)
    }

    /// What the connected grinder is set to now, for Brew's Save: a
    /// `GrinderSyncSettings` JSON, or `None`. See
    /// [`de1_app::CremaCore::grinder_live_settings`].
    pub fn grinder_live_settings(&self) -> Option<String> {
        self.core()
            .grinder_live_settings()
            .and_then(|s| serde_json::to_string(&s).ok())
    }

    /// The shell discarded shot `shot_id` (an aborted pull, a cleaning run):
    /// the grind it claimed goes back for the next shot. See
    /// [`de1_app::CremaCore::release_shot_grind`].
    pub fn release_shot_grind(&self, shot_id: String) {
        self.core().release_shot_grind(&shot_id);
    }

    /// The shell kept shot `shot_id` after all (a discard's Undo): it claims
    /// its grind again. See [`de1_app::CremaCore::claim_shot_grind`].
    pub fn claim_shot_grind(&self, shot_id: String) {
        self.core().claim_shot_grind(&shot_id);
    }

    // ── The dose scale (#664) ───────────────────────────────────────────

    /// Connect the dose scale: identify it into the dose slot. Its label,
    /// or `None` for an unknown scale. See
    /// [`de1_app::CremaCore::connect_dose_scale`].
    pub fn connect_dose_scale(
        &self,
        advertised_name: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.core()
            .connect_dose_scale(&advertised_name, &service_uuids)
    }

    /// The dose scale's link dropped: the follow goes `Stale`, the capture
    /// stays. A JSON [`CoreOutput`]. See
    /// [`de1_app::CremaCore::disconnect_dose_scale`].
    pub fn disconnect_dose_scale(&self) -> String {
        self.emit(self.core().disconnect_dose_scale())
    }

    /// Tare the dose scale. A JSON [`CoreOutput`].
    pub fn tare_dose_scale(&self) -> String {
        self.emit(self.core().tare_dose_scale())
    }

    /// The container library (#669), a `Container[]` JSON: recognition
    /// matches against it. Call it whenever the library changes. A JSON
    /// [`CoreOutput`].
    pub fn set_containers(&self, containers_json: String) -> Result<String, CremaError> {
        let out = self
            .core()
            .set_containers_json(&containers_json)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// Pick the vessel on `role`'s scale (`"cup"` / `"dose"`) by hand, or
    /// none with `None` (#669). A JSON [`CoreOutput`].
    pub fn pick_container(
        &self,
        role: String,
        container_id: Option<String>,
    ) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().pick_container(role, container_id.as_deref())))
    }

    /// A remote's pick on this hub (#677), or why not. `scale_up`: that
    /// scale's link is up now. See
    /// [`de1_app::CremaCore::hub_pick_container`].
    pub fn hub_pick_container(
        &self,
        role: relay_command::RelayScaleRole,
        container_id: Option<String>,
        scale_up: bool,
    ) -> RelayedPick {
        let picked = self
            .core()
            .hub_pick_container(role.into(), container_id.as_deref(), scale_up);
        match picked {
            Ok(out) => RelayedPick::Picked {
                output: self.emit(out),
            },
            Err(reason) => RelayedPick::Refused {
                reason: reason.to_owned(),
            },
        }
    }

    /// The container active on `role`'s scale (`"cup"` / `"dose"`), or
    /// `None` (#925): read it after `disconnect_scale` or
    /// `swap_scale_roles`, which return no events.
    pub fn active_vessel(&self, role: String) -> Result<Option<String>, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.core().active_vessel(role))
    }

    /// The steady weight on `role`'s scale (`"cup"` / `"dose"`), raw grams, or
    /// `None` while it moves (#670): the Containers sheet's empty weight.
    pub fn steady_weight_g(&self, role: String) -> Result<Option<f32>, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.core().steady_weight_g(role))
    }

    /// Connect a BLE milk thermometer (#852) from its discovered GATT
    /// `service_uuids`. Returns its model id, or `None` when none is known.
    /// `device_id` is the shell's stable id for it: its learned lead is kept
    /// under it. A second connect replaces the first. See
    /// `CremaCore::connect_thermometer`.
    pub fn connect_thermometer(
        &self,
        device_id: String,
        service_uuids: Vec<String>,
    ) -> Option<String> {
        self.core().connect_thermometer(&device_id, &service_uuids)
    }

    /// The shell subscribed to the thermometer's notify characteristic: its
    /// first-reading deadline runs from here. Feed each notification as
    /// `NotificationSource::ThermometerNotify`.
    pub fn thermometer_subscribed(&self, now_ms: u64) {
        self.core().thermometer_subscribed(now_ms);
    }

    /// The thermometer link dropped or the user disconnected it. A running
    /// probe stop disarms; steam stops on its timer. A JSON [`CoreOutput`].
    pub fn disconnect_thermometer(&self) -> String {
        self.emit(self.core().disconnect_thermometer())
    }

    /// The connected thermometer's GATT UUIDs, a `ThermometerUuids` JSON, or
    /// `None` with none.
    pub fn thermometer_uuids(&self) -> Option<String> {
        self.core()
            .thermometer_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// Set the Steam card's "Stop at", °C; `None` turns the probe stop off. A
    /// JSON [`CoreOutput`]. See `CremaCore::set_milk_stop_target`.
    pub fn set_milk_stop_target(&self, target_c: Option<f32>) -> String {
        self.emit(self.core().set_milk_stop_target(target_c))
    }

    /// The milk probe now, a `MilkProbeView` JSON; changes arrive as
    /// `MilkProbe` events. A hub relays it to its remotes.
    pub fn milk_probe_view_json(&self) -> String {
        self.core().milk_probe_view_json()
    }

    /// Every thermometer's learned lead, one document to save whole on each
    /// `MilkLeadChanged` (device-local).
    pub fn milk_lead_json(&self) -> String {
        self.core().milk_lead_json()
    }

    /// Load the saved `milk_lead_json` document at start-up.
    pub fn load_milk_lead_json(&self, json: Option<String>) {
        self.core().load_milk_lead_json(json.as_deref());
    }

    /// The user typed a steam time (#847): it wins over a time set from
    /// milk weight, on the idle rule. A JSON [`CoreOutput`]. See
    /// `CremaCore::set_steam_time`.
    pub fn set_steam_time(&self, seconds: f32) -> String {
        self.emit(self.core().set_steam_time(seconds))
    }

    /// The shell's outcome for one `De1ShotSettingsWhenIdle` write (`data`
    /// as the core emitted it, `delivered` = it reached the DE1; false when
    /// its idle guard held it), #847. A JSON [`CoreOutput`].
    /// See `CremaCore::shot_settings_write_result`.
    pub fn shot_settings_write_result(&self, token: String, delivered: bool) -> String {
        self.emit(self.core().shot_settings_write_result(&token, delivered))
    }

    /// The same for a write that failed or timed out: the DE1 may hold it
    /// (#1095). A JSON [`CoreOutput`].
    /// See `CremaCore::shot_settings_write_unknown`.
    pub fn shot_settings_write_unknown(&self, token: String) -> String {
        self.emit(self.core().shot_settings_write_unknown(&token))
    }

    /// Turn "Steam from milk weight" on or off (#847; on by default, inert
    /// without a calibration). A JSON [`CoreOutput`].
    pub fn set_steam_from_milk(&self, enabled: bool) -> String {
        self.emit(self.core().set_steam_from_milk(enabled))
    }

    /// Turn "Learn from my stops" on or off (#848, A10; off by default).
    /// See `CremaCore::set_steam_learn_from_stops`.
    pub fn set_steam_learn_from_stops(&self, enabled: bool) {
        self.core().set_steam_learn_from_stops(enabled);
    }

    /// The Steam card's "from milk weight" state now, a `SteamMilkView` JSON
    /// (#847); changes arrive as `SteamFromMilk` events.
    pub fn steam_from_milk_view_json(&self) -> String {
        self.core().steam_from_milk_view_json()
    }

    /// −5 s on the running Steam card (#848): a stop request, never a timer
    /// write. Does nothing unless `running.canStopSooner`. A JSON
    /// [`CoreOutput`]. See `CremaCore::steam_stop_sooner`.
    pub fn steam_stop_sooner(&self) -> String {
        self.emit(self.core().steam_stop_sooner())
    }

    /// "Top up 5 s" (#848): the next steam runs 5 s, then the user's time is
    /// back. Does nothing unless `topUp` is `offered`. A JSON [`CoreOutput`].
    /// See `CremaCore::steam_top_up`.
    pub fn steam_top_up(&self) -> String {
        self.emit(self.core().steam_top_up())
    }

    /// The steam calibration sheet opened (`true`) or closed, whichever way
    /// (#848): the DE1's timer is at 120 s while it is open. A JSON
    /// [`CoreOutput`]. See `CremaCore::set_steam_calibrating`.
    pub fn set_steam_calibrating(&self, open: bool) -> String {
        self.emit(self.core().set_steam_calibrating(open))
    }

    /// The seconds `milk_g` grams would steam for with this `CalibrationPoint`
    /// JSON saved (#848), or none when it gives no time.
    /// See `CremaCore::steam_calibration_preview`.
    pub fn steam_calibration_preview(&self, point_json: String, milk_g: f32) -> Option<f32> {
        self.core()
            .steam_calibration_preview_json(&point_json, milk_g)
    }

    /// What a recipe's Steam step (as stored, JSON) would steam for on this
    /// DE1 with no milk weighed yet (#856): a `SteamStepTime` as JSON, or
    /// none for another kind of step. See `CremaCore::steam_step_preview`.
    pub fn steam_step_preview(&self, step_json: String) -> Option<String> {
        self.core().steam_step_preview_json(&step_json)
    }

    /// Every DE1's steam calibration and stop records (#847) as a JSON
    /// blob: the shell saves it on each `SteamCalibrationChanged`
    /// (device-local, never in a backup) and re-seeds it at startup via
    /// [`load_steam_calibration_json`](Self::load_steam_calibration_json).
    pub fn steam_calibration_json(&self) -> String {
        self.core().steam_calibration_json()
    }

    /// Seed the steam calibration from its persisted blob (`None` when
    /// nothing is stored); an unparsable blob loads empty. A JSON
    /// [`CoreOutput`].
    pub fn load_steam_calibration_json(&self, json: Option<String>) -> String {
        self.emit(self.core().load_steam_calibration_json(json.as_deref()))
    }

    /// The connected DE1's steam calibration, a `SteamCalibration` JSON
    /// (empty before its serial is read).
    pub fn steam_calibration_points_json(&self) -> String {
        self.core().steam_calibration_points_json()
    }

    /// The connected DE1's calibrated flows, each with its points and the time
    /// `milk_g` grams steam for there, and how many stops are recorded
    /// (#848): a `SteamCalibrationSummary` JSON for Settings. Read it again
    /// after a point is added or removed, and on `SteamCalibrationChanged`
    /// and `SteamStopRecorded`.
    pub fn steam_calibration_summary_json(&self, milk_g: Option<f32>) -> String {
        self.core().steam_calibration_summary_json(milk_g)
    }

    /// Add a `CalibrationPoint` JSON to the connected DE1's steam
    /// calibration (#847). A JSON [`CoreOutput`].
    pub fn add_steam_calibration_point(&self, point_json: String) -> Result<String, CremaError> {
        let out = self
            .core()
            .add_steam_calibration_point_json(&point_json)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// Remove the connected DE1's steam calibration points made at `at_ms`
    /// (#847). A JSON [`CoreOutput`].
    pub fn remove_steam_calibration_point(&self, at_ms: i64) -> String {
        self.emit(self.core().remove_steam_calibration_point(at_ms))
    }

    /// Take the cup scale's steady weight as this cup's dose (#665's
    /// one-scale offer); a no-op when the offer no longer holds. A JSON
    /// [`CoreOutput`]. See [`de1_app::CremaCore::use_cup_weight_as_dose`].
    pub fn use_cup_weight_as_dose(&self, now_ms: u64, wall_ms: u64) -> String {
        self.emit(self.core().use_cup_weight_as_dose_json(now_ms, wall_ms))
    }

    /// The dose scale's UUIDs (a `ScaleUuids` JSON), or `None`.
    pub fn dose_scale_uuids(&self) -> Option<String> {
        self.core()
            .dose_scale_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// The dose scale's capabilities (a `ScaleCapabilities` JSON), or `None`.
    pub fn dose_scale_capabilities(&self) -> Option<String> {
        self.core()
            .dose_scale_capabilities()
            .and_then(|caps| serde_json::to_string(&caps).ok())
    }

    /// Beep the dose scale. A JSON [`CoreOutput`].
    pub fn dose_scale_beep(&self) -> Result<String, CremaError> {
        self.core().dose_scale_beep().map(json).map_err(crema_err)
    }

    /// Power the dose scale off. A JSON [`CoreOutput`].
    pub fn power_off_dose_scale(&self) -> Result<String, CremaError> {
        self.core()
            .power_off_dose_scale()
            .map(json)
            .map_err(crema_err)
    }

    /// Keep the dose scale awake. A JSON [`CoreOutput`].
    pub fn dose_scale_heartbeat(&self) -> Result<String, CremaError> {
        self.core()
            .dose_scale_heartbeat()
            .map(json)
            .map_err(crema_err)
    }

    /// How a dose-scale write went. A JSON [`CoreOutput`] that may carry
    /// `DoseScaleLinkDead`.
    pub fn on_dose_scale_write_result(&self, ok: bool) -> String {
        self.emit(self.core().on_dose_scale_write_result(ok))
    }

    /// Pause (or resume) the dose follow for this session. A JSON
    /// [`CoreOutput`].
    pub fn set_dose_follow_paused(&self, paused: bool) -> String {
        self.emit(self.core().set_dose_follow_paused(paused))
    }

    /// "Fill Brew's dose" on or off. A JSON [`CoreOutput`].
    pub fn set_dose_fill_enabled(&self, enabled: bool) -> String {
        self.emit(self.core().set_dose_fill_enabled(enabled))
    }

    /// "Avoid Auto when dosing" on or off. A JSON [`CoreOutput`].
    pub fn set_dose_avoid_auto_enabled(&self, enabled: bool) -> String {
        self.emit(self.core().set_dose_avoid_auto_enabled(enabled))
    }

    /// "Tare a dosing cup" on or off.
    pub fn set_dose_cup_tare_enabled(&self, enabled: bool) {
        self.core().set_dose_cup_tare_enabled(enabled);
    }

    /// The dose follow now, a `DoseFollowView` JSON.
    pub fn dose_follow(&self) -> String {
        serde_json::to_string(&self.core().dose_follow()).unwrap_or_default()
    }

    /// Brew's one weight tile with two scales at `now_ms` (#666, display
    /// only), a `WeightChipView` JSON (`{"shows": "Dose"}`). `recipe_run`: a
    /// recipe run is active. `asks_tare`: Brew says "Lift the cup or tare to
    /// start on the pour". `relayed_dose_status`: on a remote, the hub's
    /// relayed `DoseFollowView.status` (`"Stale"`); `None` reads this core's
    /// own follow. See `CremaCore::weight_chip`.
    ///
    /// # Errors
    /// On an unknown status name.
    pub fn weight_chip(
        &self,
        now_ms: u64,
        recipe_run: bool,
        asks_tare: bool,
        relayed_dose_status: Option<String>,
    ) -> Result<String, CremaError> {
        let relayed = match relayed_dose_status {
            Some(name) => Some(
                de1_app::DoseFollowStatus::from_name(&name)
                    .ok_or_else(|| crema_err(format!("unknown dose follow status '{name}'")))?,
            ),
            None => None,
        };
        serde_json::to_string(
            &self
                .core()
                .weight_chip(now_ms, recipe_run, asks_tare, relayed),
        )
        .map_err(crema_err)
    }

    /// Swap the cup and dose roles: `false` while a shot runs; otherwise
    /// both slots disconnect for the shell to reconnect.
    pub fn swap_scale_roles(&self) -> bool {
        self.core().swap_scale_roles()
    }

    /// The shell discarded shot `shot_id` (with `release_shot_grind`): the
    /// dose capture it claimed is unused again. A JSON [`CoreOutput`].
    pub fn release_shot_dose(&self, shot_id: String, now_ms: u64) -> String {
        self.emit(self.core().release_shot_dose(&shot_id, now_ms))
    }

    /// The shell's wall clock (`wall_ms`, Unix ms) at core time `now_ms`,
    /// for a capture's time. Call it with each tick.
    pub fn set_wall_clock(&self, now_ms: u64, wall_ms: u64) {
        self.core().set_wall_clock(now_ms, wall_ms);
    }

    /// A scale's beeper volume for `role` (`"cup"` / `"dose"`). A JSON
    /// [`CoreOutput`].
    pub fn set_scale_volume_for(&self, role: String, level: u8) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_volume_for(role, level)))
    }

    /// A scale's auto-standby for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_standby_for(&self, role: String, minutes: u8) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_standby_for(role, minutes)))
    }

    /// A scale's flow smoothing for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_flow_smoothing_for(
        &self,
        role: String,
        enabled: bool,
    ) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_flow_smoothing_for(role, enabled)))
    }

    /// A scale's display mode for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_mode_for(&self, role: String, mode_id: u8) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_mode_for(role, mode_id)))
    }

    /// A scale's anti-mistouch for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_anti_mistouch_for(
        &self,
        role: String,
        enabled: bool,
    ) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_anti_mistouch_for(role, enabled)))
    }

    /// A scale's power-on press for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_power_on_for(&self, role: String, id: u8) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_power_on_for(role, id)))
    }

    /// A scale's offered mode `id`, on or off, for `role`. A JSON [`CoreOutput`].
    pub fn set_scale_mode_offered_for(
        &self,
        role: String,
        id: u8,
        offered: bool,
    ) -> Result<String, CremaError> {
        let role = scale_role(&role)?;
        Ok(self.emit(self.core().set_scale_mode_offered_for(role, id, offered)))
    }

    /// The last 20 completed grinds and purges, oldest first, as a
    /// `GrindSession[]` JSON. In memory only.
    pub fn recent_grinds(&self) -> String {
        serde_json::to_string(self.core().recent_grinds()).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Whether a user Disconnect should ask first: the machine is pouring and
    /// Crema's stops need this link (#320). See
    /// [`de1_app::CremaCore::disconnect_needs_confirm`].
    pub fn disconnect_needs_confirm(&self) -> bool {
        self.core().disconnect_needs_confirm()
    }

    /// Set the low-water warning threshold, ml (`None` = the 110 ml default,
    /// `0` = off); re-arms the warning. See `CremaCore::set_water_warn_ml`.
    pub fn set_water_warn_ml(&self, warn_ml: Option<f32>) {
        self.core().set_water_warn_ml(warn_ml);
    }

    /// Latch every settings-driven core input from a `CommonSettings` JSON
    /// (read through `sanitize_common_settings`, so a partial or bad blob
    /// still applies). See `CremaCore::apply_common_settings`.
    pub fn apply_common_settings(&self, settings_json: String) {
        let blob = serde_json::from_str(&settings_json).unwrap_or(serde_json::Value::Null);
        let settings = de1_domain::app_settings::sanitize_common_settings(&blob);
        self.core().apply_common_settings(&settings);
    }

    /// Enable or disable auto-tare on shot start.
    pub fn set_auto_tare(&self, enabled: bool) {
        self.core().set_auto_tare(enabled);
    }

    /// Whether the shot running now, or else the next one, runs behind the
    /// first-step guard: for a hub's snapshot and a session capture. See
    /// [`de1_app::CremaCore::first_step_guard`].
    pub fn first_step_guard(&self) -> bool {
        self.core().first_step_guard()
    }

    /// Say so instead for shots whose program this core didn't upload: a
    /// remote's hub's, a replayed capture's. See
    /// [`de1_app::CremaCore::set_first_step_guard`].
    pub fn set_first_step_guard(&self, on: bool) {
        self.core().set_first_step_guard(Some(on));
    }

    /// Enable or disable stop-at-weight (SAW).
    pub fn set_stop_on_weight(&self, enabled: bool) {
        self.core().set_stop_on_weight(enabled);
    }

    /// Mark the core a **read-only mirror** (a secondary mirroring a primary's
    /// DE1 over the LAN) or restore it to normal. When set, the core's
    /// autonomous machine/scale writes (SAW, frame-skip, steam-eco, watchdogs)
    /// are dropped — the mirror decodes telemetry and fires events for the UI
    /// but never drives hardware; the primary owns control and the secondary
    /// relays user intent to it. See [`de1_app::CremaCore::set_read_only`].
    pub fn set_read_only(&self, value: bool) {
        // Mirror into the atomic first (read lock-free by `emit`), then the core
        // (its own autonomous gate + the shared field web will reuse in M4).
        self.read_only.store(value, Ordering::Relaxed);
        self.core().set_read_only(value);
    }

    /// Per-shot kill switch for the weight target. Independent of
    /// `set_stop_on_weight`; either flag suppresses arming.
    /// What will end the shot — the live armed targets while one is running,
    /// otherwise what WOULD arm if a shot started now. JSON:
    /// `{"armed":bool,"weight":g,"volume":ml,"maxTime":s}`.
    ///
    /// The one source of truth for "what will stop this shot" surfaces; a
    /// shell must not re-derive it from its own copy of the inputs
    /// (geota/crema#56).
    pub fn stop_targets_projection(&self) -> String {
        self.core().stop_targets_projection_json()
    }

    pub fn set_weight_target_disabled(&self, disabled: bool) {
        self.core().set_weight_target_disabled(disabled);
    }

    /// Opt-in: arm the profile's volume limit (stop-at-volume) even while a
    /// scale is registered. Default off — volume is a no-scale fallback,
    /// never a competitor to stop-at-weight.
    pub fn set_volume_stop_with_scale(&self, enabled: bool) {
        self.core().set_volume_stop_with_scale(enabled);
    }

    /// Opt-in: with no scale connected, stop at the weight target on the cup
    /// weight estimated from the DE1's flow. Default off.
    pub fn set_flow_estimate_stop(&self, enabled: bool) {
        self.core().set_flow_estimate_stop(enabled);
    }

    /// "Hot water after the shot" (#864): a recipe's hot water right after its
    /// shot starts by itself. Default off. Only a session
    /// with a screen turns it on, never a headless window. The core decides which
    /// machines and builds may have it.
    pub fn set_water_follow(&self, on: bool) {
        self.core().set_water_follow(on);
    }

    /// The setting's row for the DE1 connected now: a JSON
    /// `WaterFollowSetting`. Read it again on `WaterFollowChanged`.
    pub fn water_follow_setting_json(&self) -> Result<String, CremaError> {
        self.core().water_follow_setting_json().map_err(crema_err)
    }

    /// This build may try that water on a class of DE1 that hasn't passed
    /// its test yet. Said once, right after the core is made, and only by the
    /// nightly build. The web has no such call.
    pub fn set_may_try_untested_water(&self, may: bool) {
        self.core().set_may_try_untested_water(may);
    }

    /// The trial's delay in seconds (2, 4, 6 or 8; `None` = the usual 4).
    /// Only a build that may try uses it.
    pub fn set_water_trial_delay(&self, seconds: Option<u32>) {
        self.core().set_water_trial_delay(seconds);
    }

    /// The learned SAW drip model as a JSON blob — the shell persists it
    /// (a private file / localStorage) and re-seeds it at startup via
    /// [`load_saw_model_json`](Self::load_saw_model_json). See
    /// `de1_domain::saw_learning`.
    pub fn saw_model_json(&self) -> String {
        self.core().saw_model_json()
    }

    /// Seed the learned SAW drip model from its persisted blob (`None` when
    /// nothing is stored) and return a JSON `SawModelLoad` —
    /// `{"type":"Absent"}`, `{"type":"Loaded"}` or
    /// `{"type":"Corrupt","content":{"raw":…,"error":…}}`. On `Corrupt`
    /// the model starts fresh and the shell must quarantine `raw` before its
    /// next save (Decenza 95146a0c). See `de1_domain::saw_learning`.
    pub fn load_saw_model_json(&self, json: Option<String>) -> String {
        let outcome = self.core().load_saw_model_json(json.as_deref());
        serde_json::to_string(&outcome).unwrap_or_else(|_| r#"{"type":"Absent"}"#.to_owned())
    }

    /// The learned warm-ups (#671) as a JSON blob, per machine — the shell
    /// saves it on each `WarmupModelChanged` (device-local, never in a
    /// backup) and re-seeds it at startup via
    /// [`load_warmup_model_json`](Self::load_warmup_model_json).
    pub fn warmup_model_json(&self) -> String {
        self.core().warmup_model_json()
    }

    /// Seed the learned warm-ups from their persisted blob (`None` when
    /// nothing is stored); an unparsable blob loads empty.
    pub fn load_warmup_model_json(&self, json: Option<String>) {
        self.core().load_warmup_model_json(json.as_deref());
    }

    /// Set (`Some`) or clear (`None`, ↺) one of this cup's values (#659):
    /// `field` is `"dose"`, `"yield"`, `"ratio"`, `"brewTemp"` or `"preinf"`.
    /// One value at a time, normalised against the desired profile; the
    /// desired profile and the stop targets follow. Returns a `CoreOutput`
    /// JSON (`CupChanged`, `CupEnded` on ↺ of the last value, an upload).
    /// `wall_ms` is the wall clock (Unix ms), persisted with the cup.
    pub fn set_cup_value(
        &self,
        field: String,
        value: Option<f32>,
        now_ms: u64,
        wall_ms: u64,
    ) -> String {
        let out = self
            .core()
            .set_cup_value_json(&field, value, now_ms, wall_ms);
        self.emit(out)
    }

    /// The `g | 1:x` toggle (#662): this cup's yield in `mode` (`"grams"`
    /// or `"ratio"`), keeping the number. `defaults_json` is a
    /// `BrewDefaults`. Returns a `CoreOutput` JSON.
    pub fn set_cup_yield_mode(
        &self,
        mode: String,
        defaults_json: String,
        now_ms: u64,
        wall_ms: u64,
    ) -> String {
        let out = self
            .core()
            .set_cup_yield_mode_json(&mode, &defaults_json, now_ms, wall_ms);
        self.emit(out)
    }

    /// A paired remote's relayed cup change (`AdjustCup`, #663): each value
    /// it carries is set as the hub's own Brew screen sets it.
    /// `changes_json` is a `CupChanges`. Returns a `CoreOutput` JSON.
    pub fn adjust_cup(&self, changes_json: String, now_ms: u64, wall_ms: u64) -> String {
        let out = self.core().adjust_cup_json(&changes_json, now_ms, wall_ms);
        self.emit(out)
    }

    /// Type this cup's dose for the picked recipe's hand brew (#1215), from
    /// this device or a remote: `{ recipeId, g?, keepWater? }` JSON in; no `g`
    /// ends it. Returns a `CoreOutput` JSON, or the words why it can't.
    pub fn set_brew_dose(
        &self,
        request: String,
        now_ms: u64,
        wall_ms: u64,
    ) -> Result<String, CremaError> {
        let out = self
            .core()
            .set_brew_dose_json(&request, now_ms, wall_ms)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// Set the dose or yield of the one Shot step of the recipe on Brew for
    /// this cup (#1494), armed or only picked: `{ recipeId, stepId, field,
    /// value }` JSON (no `value`: ↺), or `{ recipeId, stepId, keepYield }`.
    /// Returns a `CoreOutput` JSON, or the words why it can't.
    pub fn set_recipe_shot(
        &self,
        request: String,
        now_ms: u64,
        wall_ms: u64,
    ) -> Result<String, CremaError> {
        let out = self
            .core()
            .set_recipe_shot_json(&request, now_ms, wall_ms)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// Why `set_cup_value`, `reset_cup` and `undo_cup_end` leave this cup's
    /// shot as it is now (a recipe's shot was started), in words; `None` when
    /// they change it.
    pub fn cup_change_refusal(&self) -> Option<String> {
        self.core().cup_change_refusal()
    }

    /// This cup's values are a recipe's one shot's, not a profile's: its Undo
    /// is `undo_cup_end` alone, never a value set back.
    pub fn cup_is_recipes(&self) -> bool {
        self.core().cup_is_recipes()
    }

    /// Why `undo_cup_end` would bring nothing back now: a `CupUndoRefusal`
    /// JSON, or `null` when it would bring back all of it.
    pub fn cup_undo_refusal_json(&self, now_ms: u64) -> String {
        self.core().cup_undo_refusal_json(now_ms)
    }

    /// Why a remote's `adjustCup` or `resetCup` is refused now, in words:
    /// neither names the recipe whose values these are. `None` with a profile
    /// on Brew. Ask before applying one, to answer its remote.
    pub fn remote_cup_refusal(&self) -> Option<String> {
        self.core().remote_cup_refusal()
    }

    /// An editor of the recipe's values was opened (#1494): hot water that
    /// would start by itself now waits for a Start. A `CoreOutput` JSON.
    pub fn recipe_editor_opened(&self, now_ms: u64) -> String {
        let out = self
            .core()
            .recipe_editor_opened(std::time::Duration::from_millis(now_ms));
        self.emit(out)
    }

    /// The dose scale weighed `g` grams for this cup (#664 calls it).
    /// Returns a `CoreOutput` JSON.
    /// `wall_ms` is the wall clock (Unix ms), persisted with the reading.
    pub fn set_cup_dose_reading(&self, g: f32, now_ms: u64, wall_ms: u64) -> String {
        let out =
            self.core()
                .set_cup_dose_reading(g, std::time::Duration::from_millis(now_ms), wall_ms);
        self.emit(out)
    }

    /// Reset all of this cup's changes (`CupEnded`, reason `reset`).
    /// Returns a `CoreOutput` JSON.
    pub fn reset_cup(&self, now_ms: u64) -> String {
        let out = self
            .core()
            .reset_cup(std::time::Duration::from_millis(now_ms));
        self.emit(out)
    }

    /// Save wrote this cup's changes: end the cup (`CupEnded`, reason
    /// `saved`) and make `saved_profile_json` (the profile as written;
    /// `None` = the desired one) the desired profile, in one step. Call after
    /// the write, instead of re-sending the profile. Returns a `CoreOutput`
    /// JSON.
    pub fn cup_saved(&self, saved_profile_json: Option<String>, now_ms: u64) -> String {
        let out = self
            .core()
            .cup_saved_json(saved_profile_json.as_deref(), now_ms);
        self.emit(out)
    }

    /// Restore the set the last `CupEnded` cleared. Returns a `CoreOutput`
    /// JSON.
    pub fn undo_cup_end(&self, now_ms: u64) -> String {
        let out = self
            .core()
            .undo_cup_end(std::time::Duration::from_millis(now_ms));
        self.emit(out)
    }

    /// This cup as a JSON `CupState`, saved on each `CupChanged` (persisted
    /// until the cup ends).
    pub fn cup_json(&self) -> String {
        self.core().cup_json()
    }

    /// The next cup's values with their sources (#662), as a JSON
    /// `ResolvedCup`, over the desired profile, this cup and the app
    /// defaults in `defaults_json` (a `BrewDefaults`). What the shells show.
    ///
    /// # Errors
    ///
    /// Returns a [`CremaError`] on malformed defaults.
    pub fn resolved_cup_json(&self, defaults_json: String) -> Result<String, CremaError> {
        self.core()
            .resolved_cup_json(&defaults_json)
            .map_err(CremaError::from)
    }

    /// The "This cup" chip, its list and Brew's ready-card lines for the
    /// next cup (#662): a `CupViewRequest` JSON in, a `CupView` out.
    ///
    /// # Errors
    ///
    /// Returns a [`CremaError`] on a malformed request.
    pub fn cup_view(&self, request_json: String) -> Result<String, CremaError> {
        self.core()
            .cup_view_json(&request_json)
            .map_err(CremaError::from)
    }

    /// Seed this cup from its persisted blob (`None` when nothing is
    /// stored); an unparsable blob starts an empty cup. Returns a
    /// `CoreOutput` JSON (the desired profile follows).
    pub fn load_cup_json(&self, json: Option<String>, now_ms: u64) -> String {
        let out = self
            .core()
            .load_cup_json(json.as_deref(), std::time::Duration::from_millis(now_ms));
        self.emit(out)
    }

    /// Resume the session blob at startup, before connect (recipes-unified
    /// §3.14, session-holder §7.2): the cup. The old cup-only blob is
    /// accepted too, and a run in the blob is left out: runs resume from the
    /// history checkpoint. It sends nothing to the machine. Returns a
    /// `CoreOutput` JSON. See `CremaCore::session_resume`.
    ///
    /// # Errors
    ///
    /// A malformed or unsupported blob, or an attributed one (that run
    /// recovers from the history checkpoint); nothing is changed.
    pub fn session_resume(
        &self,
        json: String,
        now_mono_ms: u64,
        now_wall_ms: u64,
    ) -> Result<String, CremaError> {
        let out = self
            .core()
            .session_resume(&json, now_mono_ms, now_wall_ms)
            .map_err(crema_err)?;
        Ok(self.emit(out))
    }

    /// The time to ready last emitted, as a JSON `TimeToReadyView`: what a
    /// hub puts in its config snapshot.
    pub fn time_to_ready_json(&self) -> String {
        serde_json::to_string(&self.core().time_to_ready()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// The flow-calibration ledger (#673) as a JSON blob — the shell
    /// persists it after each `ShotCompleted`, carries it in backups and
    /// re-seeds it at startup via
    /// [`load_flow_calibration_json`](Self::load_flow_calibration_json).
    /// Never written to the DE1, synced, or exported. See
    /// `de1_domain::flow_calibration`.
    pub fn flow_calibration_json(&self) -> String {
        self.core().flow_calibration_json()
    }

    /// Seed the flow-calibration ledger from its persisted blob (`None` when
    /// nothing is stored) and return a JSON `SawModelLoad`, the same shape
    /// [`load_saw_model_json`](Self::load_saw_model_json) returns. On
    /// `Corrupt` the ledger starts fresh and the shell keeps `raw` aside.
    pub fn load_flow_calibration_json(&self, json: Option<String>) -> String {
        let outcome = self.core().load_flow_calibration_json(json.as_deref());
        serde_json::to_string(&outcome).unwrap_or_else(|_| r#"{"type":"Absent"}"#.to_owned())
    }

    /// Merge a restored backup's flow-calibration ledger into this one (a
    /// restore's merge, #697); save `flow_calibration_json` after. `false`
    /// changes nothing. See `CremaCore::merge_flow_calibration_json`.
    pub fn merge_flow_calibration_json(&self, json: String) -> bool {
        self.core().merge_flow_calibration_json(&json)
    }

    /// The flow-calibration view of the connected DE1, as a JSON
    /// `FlowCalView` (#674). Refresh it on each `FlowCalibrationChanged`.
    pub fn flow_cal_view_json(&self) -> String {
        self.core().flow_cal_view_json()
    }

    /// Turn Auto flow calibration on or off (`now_ms`: unix ms). Returns a
    /// JSON-encoded [`CoreOutput`]. See `CremaCore::flow_cal_set_switch`.
    pub fn flow_cal_set_switch(&self, on: bool, now_ms: u64) -> String {
        self.emit(self.core().flow_cal_set_switch(on, now_ms))
    }

    /// Set a profile's Fixed multiplier, or turn it off (`None`). Returns a
    /// JSON-encoded [`CoreOutput`]. See `CremaCore::flow_cal_set_fixed`.
    pub fn flow_cal_set_fixed(
        &self,
        profile_id: String,
        multiplier: Option<f32>,
        now_ms: u64,
    ) -> String {
        self.emit(
            self.core()
                .flow_cal_set_fixed(&profile_id, multiplier, now_ms),
        )
    }

    /// Set the machine default multiplier. Returns a JSON-encoded
    /// [`CoreOutput`]. See `CremaCore::flow_cal_set_machine_default`.
    pub fn flow_cal_set_machine_default(&self, multiplier: f32, now_ms: u64) -> String {
        self.emit(self.core().flow_cal_set_machine_default(multiplier, now_ms))
    }

    /// Relearn a profile's Auto value. Returns a JSON-encoded
    /// [`CoreOutput`]. See `CremaCore::flow_cal_relearn`.
    pub fn flow_cal_relearn(&self, profile_id: String, now_ms: u64) -> String {
        self.emit(self.core().flow_cal_relearn(&profile_id, now_ms))
    }

    /// Undo a profile's newest change (`None`: the machine default's).
    /// Returns a JSON-encoded [`CoreOutput`]. See `CremaCore::flow_cal_undo`.
    pub fn flow_cal_undo(&self, profile_id: Option<String>, now_ms: u64) -> String {
        self.emit(self.core().flow_cal_undo(profile_id.as_deref(), now_ms))
    }

    /// Keep the DE1's changed value (`keep`) or put Crema's back. Returns a
    /// JSON-encoded [`CoreOutput`]. See
    /// `CremaCore::flow_cal_resolve_attention`.
    pub fn flow_cal_resolve_attention(&self, keep: bool, now_ms: u64) -> String {
        self.emit(self.core().flow_cal_resolve_attention(keep, now_ms))
    }

    /// What the shot line adds for a stored shot of a profile, as a JSON
    /// `FlowCalShotLine`. Read-only. See `CremaCore::flow_cal_shot_line`.
    pub fn flow_cal_shot_line_json(&self, shot_id: String, profile_id: Option<String>) -> String {
        self.core()
            .flow_cal_shot_line_json(&shot_id, profile_id.as_deref())
    }

    /// Try again after a write and its retry didn't land. Returns a
    /// JSON-encoded [`CoreOutput`]. See `CremaCore::flow_cal_try_again`.
    pub fn flow_cal_try_again(&self) -> String {
        self.emit(self.core().flow_cal_try_again())
    }

    /// The "Weight estimate model" row of the connected DE1, as a JSON
    /// `RetentionView` (#675). Refresh it on each `FlowCalibrationChanged`.
    pub fn retention_view_json(&self) -> String {
        self.core().retention_view_json()
    }

    /// On a remote, the hub's "Weight estimate model" view (a JSON
    /// `RetentionView`, from the hub's relay snapshot; `None` when it sends
    /// none): the remote's estimate and row show the hub's (#747). See
    /// `CremaCore::set_hub_retention_json`.
    pub fn set_hub_retention_json(&self, json: Option<String>) {
        self.core().set_hub_retention_json(json.as_deref());
    }

    /// What a stored shot's estimate line adds for the model that made it
    /// (#675): " · learned from 12 weighed shots", or empty.
    pub fn retention_shot_suffix(&self, estimate_model_shots: Option<u32>) -> String {
        de1_app::retention_shot_suffix(estimate_model_shots)
    }

    /// "Use defaults" on the weight estimate's learned retention (#675).
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn retention_use_defaults(&self) -> String {
        self.emit(self.core().retention_use_defaults())
    }

    /// "Learn again", and Undo of "Use defaults" (#675). Returns a
    /// JSON-encoded [`CoreOutput`].
    pub fn retention_learn_again(&self) -> String {
        self.emit(self.core().retention_learn_again())
    }

    /// Hide a profile's suggestion card ("Not now"). Returns a JSON-encoded
    /// [`CoreOutput`]. See `CremaCore::flow_cal_dismiss_suggestion`.
    pub fn flow_cal_dismiss_suggestion(&self, profile_id: String) -> String {
        self.emit(self.core().flow_cal_dismiss_suggestion(&profile_id))
    }

    /// Run the pure shot-quality analysis (Decenza port — see
    /// `de1_domain::shot_quality`) over a stored shot's series. Takes a
    /// JSON `ShotQualityInput`, returns a JSON `ShotQualityReport`.
    /// Session-independent: recompute-on-view, nothing is persisted.
    pub fn analyze_shot_quality(&self, input_json: String) -> Result<String, CremaError> {
        let input: de1_domain::shot_quality::ShotQualityInput =
            serde_json::from_str(&input_json).map_err(crema_err)?;
        serde_json::to_string(&de1_domain::shot_quality::analyze_shot(&input)).map_err(crema_err)
    }

    /// Analyze a persisted shot end-to-end: parse the core-shape
    /// `StoredShot` JSON, build the analysis input (real per-sample frame
    /// markers — review #39, replacing both shell mappers), and run the
    /// full detector cascade. Returns the report JSON, or the string
    /// `"null"` when the shot has too few samples to analyze (the shell
    /// hides the quality card).
    pub fn analyze_stored_shot_quality(&self, shot_json: String) -> Result<String, CremaError> {
        let shot: de1_domain::StoredShot = serde_json::from_str(&shot_json).map_err(crema_err)?;
        match de1_domain::shot_quality::analyze_stored_shot(&shot) {
            Some(report) => serde_json::to_string(&report).map_err(crema_err),
            None => Ok("null".to_string()),
        }
    }

    /// What ended each step of a persisted shot: a core-shape `StoredShot`
    /// JSON and a `StepUnits` JSON in, a `ShotStep` array JSON out, empty
    /// when it can't be told. Derived on view, nothing persisted. See
    /// `de1_domain::step_endings`.
    pub fn stored_shot_steps(
        &self,
        shot_json: String,
        units_json: String,
    ) -> Result<String, CremaError> {
        de1_domain::step_endings::stored_shot_steps_json(&shot_json, &units_json)
            .map_err(CremaError::Failed)
    }

    /// The running shot's steps so far, as a `ShotStep` array JSON. See
    /// `CremaCore::running_shot_steps`.
    pub fn running_shot_steps(&self, units_json: String) -> Result<String, CremaError> {
        self.core()
            .running_shot_steps_json(&units_json)
            .map_err(CremaError::Failed)
    }

    /// The pour's averages (pressure, flow, head temperature) over a
    /// core-shape `StoredShot` JSON, as a `PourAverages` JSON, or the string
    /// `"null"` when its samples hold no pour (#299). Derived on view,
    /// nothing persisted. See `de1_domain::pour_averages`.
    pub fn pour_averages_for_shot(&self, shot_json: String) -> Result<String, CremaError> {
        de1_domain::pour_averages::pour_averages_json(&shot_json).map_err(CremaError::Failed)
    }

    /// Clear the running scale-derived peaks (peak weight + final
    /// weight). The Scale page's "Reset peak" button.
    pub fn reset_scale_peaks(&self) {
        self.core().reset_scale_peaks();
    }

    /// Set the global maximum shot duration, in seconds. `None` means
    /// "no max." Legacy default is 60 s.
    pub fn set_max_shot_duration(&self, seconds: Option<f32>) {
        self.core().set_max_shot_duration(seconds);
    }

    /// Build a [`CoreOutput`] (JSON) whose command asks the DE1 to enter
    /// `state`.
    pub fn request_machine_state(&self, state: MachineRequest) -> String {
        let out = self.core().request_machine_state(state.into());
        self.emit(out)
    }

    /// Cancel the maintenance cycle the core is following (a Descale / Clean
    /// / AirPurge held for preheat on old firmware, or one running) — see
    /// `CremaCore::cancel_maintenance`. Returns a `CoreOutput` JSON string.
    pub fn cancel_maintenance(&self) -> String {
        let out = self.core().cancel_maintenance();
        self.emit(out)
    }

    /// Run the DE1 connect sweep — every machine setting Crema owns a
    /// preference for, re-asserted once the link is ready. `settings_json` is
    /// a camelCase `ConnectSweepSettings`. Returns a `CoreOutput` JSON string.
    pub fn connect_sweep(&self, settings_json: String, now_ms: u64) -> String {
        let out = self.core().connect_sweep_json(&settings_json, now_ms);
        self.emit(out)
    }

    /// The connect sweep's writes without settling the profile sync's
    /// connection — for re-sending the settings outside the link's ready
    /// transition (a restored backup); safe while the DE1 is down. See
    /// [`CremaCore::reapply_machine_settings`](de1_app::CremaCore::reapply_machine_settings).
    pub fn reapply_machine_settings(&self, settings_json: String, now_ms: u64) -> String {
        let out = self
            .core()
            .reapply_machine_settings_json(&settings_json, now_ms);
        self.emit(out)
    }

    /// Feed the idle-sleep timer ("Sleep after") one input — a JSON
    /// `IdleSleepInput` (`{"type":"Tick"}`, `{"type":"Configure","content":
    /// {"minutes":60}}`, `{"type":"Activity","content":{"kind":"Touch"}}`,
    /// `{"type":"Link","content":{"ready":true}}`) at the shell's monotonic
    /// `now_ms` (`elapsedRealtime`). Returns a `CoreOutput` JSON string: the
    /// Sleep write when the timer fires, a throttled presence poke on
    /// activity. See `CremaCore::idle_sleep`.
    pub fn idle_sleep(&self, input_json: String, now_ms: u64) -> String {
        let out = self.core().idle_sleep_json(&input_json, now_ms);
        self.emit(out)
    }

    /// The headless window's one-way wake at the shell's monotonic `now_ms`,
    /// an ask the core holds until `until_ms` (default 60 s): a write only to
    /// a DE1 that last reported Sleep or GoingToSleep on a ready link.
    /// `unattended`: no Crema screen in front, so with "Sleep after" set to
    /// Never this wake sleeps after the 2 h cap (X36). See
    /// `CremaCore::headless_wake_until`.
    pub fn headless_wake(
        &self,
        now_ms: u64,
        unattended: bool,
        until_ms: Option<u64>,
    ) -> HeadlessResult {
        let answer = self.core().headless_wake_until(
            std::time::Duration::from_millis(now_ms),
            unattended,
            until_ms.map(std::time::Duration::from_millis),
        );
        HeadlessResult {
            outcome: answer.outcome.into(),
            intent: answer.intent,
            output: self.emit(answer.out),
        }
    }

    /// A user's Wake, from any button, screen or paired remote: written only
    /// to a DE1 still asleep at the write, never a Stop. See
    /// `CremaCore::request_wake`.
    pub fn request_wake(&self) -> HeadlessResult {
        let answer = self.core().request_wake();
        HeadlessResult {
            outcome: answer.outcome.into(),
            intent: answer.intent,
            output: self.emit(answer.out),
        }
    }

    /// The schedule's alarm hands its `ticket` to the core at local
    /// `local_ms`, UTC `utc_ms` and core clock `now_ms`: the schedule's own
    /// power intent, if the ticket still holds and something is due. See
    /// `CremaCore::schedule_alarm`.
    pub fn schedule_alarm(
        &self,
        ticket: ScheduleTicket,
        local_ms: i64,
        utc_ms: i64,
        now_ms: u64,
    ) -> HeadlessResult {
        let ticket = de1_app::ScheduleTicket {
            occurrence_ms: ticket.occurrence_ms,
            due_utc_ms: ticket.due_utc_ms,
            revision: ticket.revision,
            machine: ticket.machine,
        };
        let answer = self.core().schedule_alarm(
            &ticket,
            local_ms,
            utc_ms,
            std::time::Duration::from_millis(now_ms),
        );
        HeadlessResult {
            outcome: answer.outcome.into(),
            intent: answer.intent,
            output: self.emit(answer.out),
        }
    }

    /// The occurrence latch to keep across a restart. See
    /// `CremaCore::schedule_latch`.
    pub fn schedule_latch(&self) -> ScheduleLatch {
        let (wake, sleep) = self.core().schedule_latch();
        ScheduleLatch { wake, sleep }
    }

    /// Restore a kept latch. See `CremaCore::restore_schedule_latch`.
    pub fn restore_schedule_latch(&self, latch: ScheduleLatch) {
        self.core().restore_schedule_latch(latch.wake, latch.sleep);
    }

    /// The schedule revision the shell committed. See
    /// `CremaCore::set_schedule_revision`.
    pub fn set_schedule_revision(&self, revision: u64) {
        self.core().set_schedule_revision(revision);
    }

    /// The DE1 this link is to (its Bluetooth address). See
    /// `CremaCore::set_de1_link_id`.
    pub fn set_de1_link_id(&self, id: String) -> bool {
        self.core().set_de1_link_id(&id)
    }

    /// The DE1 this device is paired with (empty: none). See
    /// `CremaCore::set_remembered_de1`.
    pub fn set_remembered_de1(&self, id: String) -> bool {
        self.core().set_remembered_de1(&id)
    }

    /// Admit every prepared request at transport entry. See
    /// `CremaCore::set_transport_admission`.
    pub fn set_transport_admission(&self, on: bool) {
        self.core().set_transport_admission(on);
    }

    /// The final admission of a prepared request (a wake, a sleep, the water
    /// after a shot) at transport entry. `latest_state`: the state byte the
    /// link last reported, which can be ahead of the core's. `behind`: a
    /// state report or a cup-scale reading was received and hasn't reached
    /// the core. See `CremaCore::accept_request`.
    pub fn accept_request(
        &self,
        token: String,
        now_ms: u64,
        latest_state: Option<u8>,
        behind: bool,
    ) -> bool {
        self.core().accept_request(
            &token,
            std::time::Duration::from_millis(now_ms),
            latest_state,
            behind,
        )
    }

    /// What became of power intent `intent`. See `CremaCore::power_status`.
    pub fn power_status(&self, intent: u32) -> PowerStatus {
        self.core().power_status(intent).into()
    }

    /// Withdraw power intent `intent` (a headless window ending). See
    /// `CremaCore::cancel_power`.
    pub fn cancel_power(&self, intent: u32) {
        self.core().cancel_power(intent);
    }

    /// When the idle-sleep timer will next sleep the DE1, on the idle-sleep
    /// clock (`elapsedRealtime`), or `None` with nothing due. See
    /// `CremaCore::idle_sleep_due_ms`.
    pub fn idle_sleep_due_ms(&self) -> Option<u64> {
        self.core().idle_sleep_due_ms()
    }

    /// A headless sleep (widget, window, notification), guarded: an ask the
    /// core holds until `until_ms` (default 60 s), writing nothing now. It
    /// goes out only through
    /// [`admit_headless_sleep`](Self::admit_headless_sleep), where the shell
    /// authorizes it, as a command prepared for the shell to accept at
    /// transport entry ([`accept_headless_sleep`](Self::accept_headless_sleep)).
    /// See `CremaCore::ask_headless_sleep_until`.
    pub fn ask_headless_sleep(&self, now_ms: u64, until_ms: Option<u64>) -> HeadlessResult {
        let answer = self.core().ask_headless_sleep_until(
            std::time::Duration::from_millis(now_ms),
            until_ms.map(std::time::Duration::from_millis),
        );
        HeadlessResult {
            outcome: answer.outcome.into(),
            intent: answer.intent,
            output: self.emit(answer.out),
        }
    }

    /// Admit guarded sleep `intent` now under `token`, never asking anew.
    /// See `CremaCore::admit_headless_sleep`.
    pub fn admit_headless_sleep(&self, intent: u32, token: String, now_ms: u64) -> HeadlessResult {
        let (outcome, out) = self.core().admit_headless_sleep(
            intent,
            &token,
            std::time::Duration::from_millis(now_ms),
        );
        HeadlessResult {
            outcome: outcome.into(),
            intent: Some(intent),
            output: self.emit(out),
        }
    }

    /// Check and account for the current prepared notification sleep. No
    /// second command is emitted.
    pub fn accept_headless_sleep(&self, token: String, now_ms: u64) -> bool {
        self.core()
            .accept_headless_sleep(&token, std::time::Duration::from_millis(now_ms))
    }

    /// Set the wake / sleep schedule (a `MachineSchedule` JSON) at local
    /// wall-clock `local_ms` (Unix ms plus the zone's offset). A Bengle gets
    /// its firmware windows now. See `CremaCore::set_machine_schedule`.
    pub fn set_machine_schedule(&self, schedule_json: String, local_ms: i64) -> String {
        let out = self
            .core()
            .set_machine_schedule_json(&schedule_json, local_ms);
        self.emit(out)
    }

    /// The shell's answer for one DE1 MMR write it sent (`data` as the core
    /// emitted it, `ok` = delivered): a Bengle's wake-schedule push lands
    /// once all its writes did. See `CremaCore::on_mmr_write_result`.
    pub fn on_mmr_write_result(&self, data: Vec<u8>, ok: bool) -> String {
        let out = self.core().on_mmr_write_result(&data, ok);
        self.emit(out)
    }

    /// The shell's one periodic tick: the schedule at local wall-clock
    /// `local_ms`, Unix `utc_ms` (the same instant) and the core clock
    /// `now_ms` (the one `on_tick` takes) — a due wake or sleep, the Bengle
    /// push and clock re-sync — then the idle-sleep timer at its own clock
    /// `idle_now_ms` (`elapsedRealtime`, as `idle_sleep` takes), always in
    /// that order. See `CremaCore::presence_tick`.
    pub fn presence_tick(
        &self,
        local_ms: i64,
        utc_ms: i64,
        now_ms: u64,
        idle_now_ms: u64,
    ) -> String {
        let out = self.core().presence_tick(
            local_ms,
            utc_ms,
            std::time::Duration::from_millis(now_ms),
            idle_now_ms,
        );
        self.emit(out)
    }

    /// The once-a-minute USB-charger check (Decenza `BatteryManager`):
    /// `mode` is the persisted `UsbChargingMode` spelling (`"alwaysOn"` /
    /// `"smart"` / `"smartHigh"`; anything else is `"alwaysOn"`); `battery_percent` is the tablet battery,
    /// `None` when unreadable. Returns a `CoreOutput` JSON string.
    pub fn usb_charger_tick(&self, mode: String, battery_percent: Option<u8>) -> String {
        let out = self.core().usb_charger_tick(
            de1_domain::UsbChargingMode::from_str_lenient(&mode),
            battery_percent,
        );
        self.emit(out)
    }

    /// Build a [`CoreOutput`] (JSON) whose command reads one DE1 memory-mapped
    /// register. The DE1 answers with a notification on the `De1MmrRead`
    /// characteristic, which decodes to an `MmrValue` event.
    pub fn read_mmr(&self, register: MmrReg) -> String {
        self.emit(self.core().read_mmr(register.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command reads `sensor`'s current
    /// (in-use) calibration. The DE1 answers on the `De1Calibration`
    /// characteristic, which decodes to a `Calibration` event.
    pub fn read_calibration(&self, sensor: CalSensor) -> String {
        self.emit(self.core().read_calibration(sensor.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command reads `sensor`'s factory
    /// calibration — the calibration the machine shipped with.
    pub fn read_factory_calibration(&self, sensor: CalSensor) -> String {
        self.emit(self.core().read_factory_calibration(sensor.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command writes a new calibration
    /// for `sensor`: the DE1 reported `reported` while the externally-measured
    /// true value was `measured`. Both arguments are in the sensor's canonical
    /// units (°C / bar / ml·s⁻¹) — the shell converts at the I/O boundary
    /// before calling. From then on the DE1 applies `measured / reported` as
    /// a multiplier on that sensor.
    pub fn write_calibration(&self, sensor: CalSensor, reported: f32, measured: f32) -> String {
        self.emit(
            self.core()
                .write_calibration(sensor.into(), reported, measured),
        )
    }

    /// Build a [`CoreOutput`] (JSON) whose command resets `sensor` to its
    /// factory calibration. The DE1 starts using the factory values immediately;
    /// the shell should follow up with a `read_calibration` to surface the new
    /// in-use value.
    pub fn reset_calibration_to_factory(&self, sensor: CalSensor) -> String {
        self.emit(self.core().reset_calibration_to_factory(sensor.into()))
    }

    /// Build a [`CoreOutput`] (JSON) whose command tares the connected scale.
    pub fn tare_scale(&self) -> String {
        self.emit(self.core().tare_scale())
    }

    /// Build a [`CoreOutput`] (JSON) whose command starts the connected
    /// scale's built-in timer. Capability-gated to scales that support
    /// software timer commands (the Bookoo today); empty otherwise.
    pub fn start_timer(&self) -> String {
        self.emit(self.core().start_timer())
    }

    /// Build a [`CoreOutput`] (JSON) whose command stops the connected
    /// scale's built-in timer. Capability-gated like
    /// [`start_timer`](Self::start_timer).
    pub fn stop_timer(&self) -> String {
        self.emit(self.core().stop_timer())
    }

    /// Build a [`CoreOutput`] (JSON) whose command resets the connected
    /// scale's built-in timer to zero. Capability-gated like
    /// [`start_timer`](Self::start_timer).
    pub fn reset_timer(&self) -> String {
        self.emit(self.core().reset_timer())
    }

    /// Build a [`CoreOutput`] (JSON) whose command enables a connected
    /// Decent Scale's on-scale LCD in the unit the shell passes
    /// (`"grams"` / `"ounces"`, matching the [`de1_domain::WeightUnit`]
    /// serde form). Decent-Scale-only: empty for every other scale, and
    /// for an unconnected core. The shell must follow up with periodic
    /// [`decent_scale_heartbeat`](Self::decent_scale_heartbeat) writes once
    /// the LCD is enabled, since byte 5 of the enable packet arms the
    /// heartbeat requirement on the scale itself.
    ///
    /// Returns an error string (rather than a JSON `CoreOutput`) when
    /// `unit` is not one of the known wire strings — `"grams"` or
    /// `"ounces"`.
    pub fn enable_scale_lcd(&self, unit: &str) -> Result<String, CremaError> {
        let unit = de1_domain::WeightUnit::from_str_lower(unit)
            .ok_or_else(|| format!("unknown weight unit: {unit}"))?;
        self.core()
            .enable_scale_lcd(unit)
            .map(json)
            .map_err(crema_err)
    }

    /// Build a [`CoreOutput`] (JSON) whose commands disable the connected
    /// scale's on-scale LCD. Capability-driven.
    pub fn disable_scale_lcd(&self) -> Result<String, CremaError> {
        self.core().disable_scale_lcd().map(json).map_err(crema_err)
    }

    /// Build a [`CoreOutput`] (JSON) whose command emits one keep-alive
    /// heartbeat to the connected scale. The shell schedules the clock
    /// (Decent Scale's interval is ~`HEARTBEAT_INTERVAL_MS` ms).
    /// Capability-driven — returns an error when the scale doesn't need
    /// a heartbeat.
    pub fn scale_heartbeat(&self) -> Result<String, CremaError> {
        self.core().scale_heartbeat().map(json).map_err(crema_err)
    }

    /// Build a [`CoreOutput`] (JSON) whose commands power off the
    /// connected scale. Capability-driven — Decent / Eureka / Solo
    /// support it; every other scale errors with
    /// `UnsupportedOnHardware`.
    pub fn power_off_scale(&self) -> Result<String, CremaError> {
        self.core().power_off_scale().map(json).map_err(crema_err)
    }

    /// Cache the user's chosen weight unit on the core so the LCD-enable
    /// auto-policy (triggered on the DE1's Idle entry) picks the right
    /// wire packet. `unit` is the same lowercase string the shell keeps
    /// in its settings (`"grams"` / `"ounces"`).
    pub fn set_weight_unit_pref(&self, unit: &str) -> Result<(), CremaError> {
        let unit = de1_domain::WeightUnit::from_str_lower(unit)
            .ok_or_else(|| format!("unknown weight unit: {unit}"))?;
        self.core().set_weight_unit_pref(unit);
        Ok(())
    }

    /// Tell the core which profile is active (`profile_json` = the wire
    /// `Profile` JSON, the same shape `upload_profile` takes; `null` = no
    /// active profile). Latches the beverage type (the `SkipCleaning`
    /// disposition) and the per-step weight exits, so they follow the
    /// active profile even when the upload is skipped (restore at startup,
    /// fingerprint-cache hit). Call on every activation and on an edit of
    /// the active profile. Also latched by every completed upload. Errors
    /// (and changes nothing) on a JSON parse failure.
    pub fn set_active_profile(&self, profile_json: Option<String>) -> Result<(), CremaError> {
        let profile: Option<Profile> = profile_json
            .map(|j| serde_json::from_str(&j))
            .transpose()
            .map_err(|e| format!("profile JSON parse failed: {e}"))?;
        self.core().set_active_profile(profile.as_ref());
        Ok(())
    }

    /// Build a [`CoreOutput`] (JSON) whose command fires a beep on the
    /// connected scale. Capability-driven — Eureka / Solo support it.
    pub fn scale_beep(&self) -> Result<String, CremaError> {
        self.core().scale_beep().map(json).map_err(crema_err)
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the connected
    /// scale's display unit to grams. Capability-driven — Eureka / Solo
    /// / Difluid expose this. For scales whose unit lives in the
    /// LCD-enable bytes (Decent / Skale) the unit is set via
    /// `enable_scale_lcd`; for toggle-only scales (Hiroia) use
    /// `toggle_scale_unit`.
    pub fn set_scale_unit_grams(&self) -> Result<String, CremaError> {
        self.core()
            .set_scale_unit_grams()
            .map(json)
            .map_err(crema_err)
    }

    /// Build a [`CoreOutput`] (JSON) whose command toggles the connected
    /// scale's display unit. Capability-driven — Hiroia is the only
    /// scale that exposes a toggle today.
    pub fn toggle_scale_unit(&self) -> Result<String, CremaError> {
        self.core().toggle_scale_unit().map(json).map_err(crema_err)
    }

    /// "Turn the scale off when the DE1 sleeps" for `role` (`"cup"` /
    /// `"dose"`), on an edit; `apply_common_settings` carries it with the
    /// shared settings.
    pub fn set_scale_off_on_sleep(&self, role: String, enabled: bool) -> Result<(), CremaError> {
        let role = scale_role(&role)?;
        self.core().set_scale_off_on_sleep(role, enabled);
        Ok(())
    }

    /// What the currently-connected scale can do beyond reporting a bare
    /// weight, as a JSON-encoded `ScaleCapabilities` object — or `None` when no
    /// scale is connected.
    ///
    /// The shell deserializes the JSON into the `typeshare`-generated
    /// `ScaleCapabilities` type and drives capability-gated configuration UI
    /// off it: Crema is capability-driven, never device-driven. Returned as a
    /// JSON string, consistent with the rest of the bridge's JSON surface.
    pub fn scale_capabilities(&self) -> Option<String> {
        // RS1: never panic at the boundary — a panic here poisons the ffi mutex
        // (and aborts the wasm sibling). Degrade to `None` on the unreachable
        // serialize error.
        self.core()
            .scale_capabilities()
            .and_then(|caps| serde_json::to_string(&caps).ok())
    }

    /// The connected scale's BLE service and characteristic UUIDs, as a
    /// JSON-encoded `ScaleUuids` object — or `None` when no scale is connected.
    ///
    /// The shell deserializes the JSON into the `typeshare`-generated
    /// `ScaleUuids` type to know which GATT characteristics to subscribe to.
    /// Returned as a JSON string, consistent with the rest of the bridge's
    /// JSON surface; wired exactly like [`scale_capabilities`](Self::scale_capabilities).
    pub fn scale_uuids(&self) -> Option<String> {
        // RS1: degrade to `None` on the (unreachable) serialize error, never panic.
        self.core()
            .scale_uuids()
            .and_then(|uuids| serde_json::to_string(&uuids).ok())
    }

    /// What the connected DE1's firmware build means, as a JSON-encoded
    /// [`FirmwareBuildReport`](de1_domain::FirmwareBuildReport): the build
    /// classified against crema's known-builds table. Pure read — no BLE
    /// traffic. The status is `Unknown` until the DE1's FirmwareVersion MMR
    /// reply (`0x800010`) has been routed through `on_notification`.
    pub fn firmware_build_report(&self) -> String {
        serde_json::to_string(&self.core().firmware_build_report())
            .unwrap_or_else(|_| r#"{"status":"Unknown"}"#.to_string())
    }

    // ── Firmware flash ───────────────────────────────────────────
    //
    // Every call returns a JSON-encoded `FlashStep` (`actions` to perform one
    // at a time, the `status` snapshot, an optional start `error`). See
    // `de1_app::firmware_flash`.

    /// Every precondition blocking a flash now, as a JSON array of
    /// `FlashBlocker`. `conditions_json` is a `FlashShellConditions`; an
    /// unparsable one is treated as "not connected, power not ok".
    pub fn firmware_flash_blockers(&self, conditions_json: String) -> String {
        let conditions = parse_flash_conditions(&conditions_json);
        serde_json::to_string(&self.core().firmware_flash_blockers(conditions))
            .unwrap_or_else(|_| "[]".to_string())
    }

    /// Validate `image` against the pinned manifest, the id the user confirmed
    /// and the preconditions, then start the flash.
    pub fn firmware_flash_start(
        &self,
        image: Vec<u8>,
        confirmed_id: String,
        conditions_json: String,
        now_ms: u64,
    ) -> String {
        let conditions = parse_flash_conditions(&conditions_json);
        self.core()
            .firmware_flash_start(image, &confirmed_id, conditions, now_ms)
            .to_json()
    }

    /// The flash's pending write was acknowledged.
    pub fn firmware_flash_on_write_ack(&self, now_ms: u64) -> String {
        self.core().firmware_flash_on_write_ack(now_ms).to_json()
    }

    /// The flash's pending write failed.
    pub fn firmware_flash_on_write_failed(&self, message: String, now_ms: u64) -> String {
        self.core()
            .firmware_flash_on_write_failed(&message, now_ms)
            .to_json()
    }

    /// An `FWMapRequest` (A009) frame arrived.
    pub fn firmware_flash_on_fw_map(&self, data: Vec<u8>, now_ms: u64) -> String {
        self.core()
            .firmware_flash_on_fw_map(&data, now_ms)
            .to_json()
    }

    /// A `ReadFwMap` poll read failed.
    pub fn firmware_flash_on_read_failed(&self, now_ms: u64) -> String {
        self.core().firmware_flash_on_read_failed(now_ms).to_json()
    }

    /// The flash clock (~250 ms while a flash exists).
    pub fn firmware_flash_tick(&self, now_ms: u64) -> String {
        self.core().firmware_flash_tick(now_ms).to_json()
    }

    /// The DE1 link came back.
    pub fn firmware_flash_link_restored(&self, now_ms: u64, machine: String) -> String {
        self.core()
            .firmware_flash_link_restored(now_ms, &machine)
            .to_json()
    }

    /// Tie the current flash to the DE1 it is for: serial (0 = unknown) and
    /// Bluetooth address ("" = unknown).
    pub fn firmware_flash_bind_machine(&self, serial: u32, link_id: String) {
        self.core().firmware_flash_bind_machine(serial, &link_id);
    }

    /// Cancel while still harmless.
    pub fn firmware_flash_cancel(&self, now_ms: u64) -> String {
        self.core().firmware_flash_cancel(now_ms).to_json()
    }

    /// Forget a finished flash; `false` while one still holds the link.
    pub fn firmware_flash_dismiss(&self) -> bool {
        self.core().firmware_flash_dismiss()
    }

    /// The user's explicit exit from the power-cycle step; `false` while a
    /// transfer or an interrupted erase holds the link.
    pub fn firmware_flash_exit(&self) -> bool {
        self.core().firmware_flash_exit()
    }

    /// Bring back a flash that was waiting for the power-cycle before the
    /// process restarted (from what the shell persisted).
    pub fn firmware_flash_restore_awaiting(
        &self,
        build: u32,
        unconfirmed: bool,
        now_ms: u64,
    ) -> String {
        self.core()
            .firmware_flash_restore_awaiting(build, unconfirmed, now_ms)
            .to_json()
    }

    /// Bring back a flash whose verify window was still open when the
    /// process died (from the deadline the shell persisted).
    pub fn firmware_flash_restore_verifying(
        &self,
        build: u32,
        hold_ms_left: u64,
        now_ms: u64,
    ) -> String {
        self.core()
            .firmware_flash_restore_verifying(build, hold_ms_left, now_ms)
            .to_json()
    }

    /// Bring back the lock of an erase that may still be running when the
    /// process died (from the deadline the shell persisted).
    pub fn firmware_flash_restore_erase_hold(
        &self,
        build: u32,
        hold_ms_left: u64,
        now_ms: u64,
    ) -> String {
        self.core()
            .firmware_flash_restore_erase_hold(build, hold_ms_left, now_ms)
            .to_json()
    }

    /// Whether a firmware flash (or its erase / reboot window) holds the DE1
    /// link. The shells refuse takeover, handoff and proxy-mode switches
    /// while it does.
    pub fn firmware_locks_writes(&self) -> bool {
        self.core().firmware_locks_writes()
    }

    /// The current snapshot.
    pub fn firmware_flash_status(&self, now_ms: u64) -> String {
        self.core().firmware_flash_status(now_ms).to_json()
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the connected scale's
    /// beep volume to `level`.
    ///
    /// `level` is clamped to the connected scale's `ScaleCapabilities::volume`
    /// `[min, max]` bounds. Capability-gated: the command is present only when
    /// the connected scale exposes a settable volume. Empty otherwise. Wired
    /// exactly like [`tare_scale`](Self::tare_scale).
    pub fn set_scale_volume(&self, level: u8) -> String {
        self.emit(self.core().set_scale_volume(level))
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
        self.emit(self.core().set_scale_standby(minutes))
    }

    /// Build a [`CoreOutput`] (JSON) whose command enables or disables the
    /// connected scale's flow smoothing.
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// supports flow smoothing. Empty otherwise. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_flow_smoothing(&self, enabled: bool) -> String {
        self.emit(self.core().set_scale_flow_smoothing(enabled))
    }

    /// Build a [`CoreOutput`] (JSON) whose command enables or disables the
    /// connected scale's anti-mistouch.
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// supports anti-mistouch. Empty otherwise. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_anti_mistouch(&self, enabled: bool) -> String {
        self.emit(self.core().set_scale_anti_mistouch(enabled))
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
        self.emit(self.core().set_scale_mode(mode_id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command selects the connected
    /// scale's auto-stop mode (`0` = flow-stop, `1` = cup-removal).
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// supports an auto-stop-mode setting and `mode_id` is in range. An
    /// out-of-range `mode_id` yields an empty `CoreOutput`. Wired exactly like
    /// [`set_scale_volume`](Self::set_scale_volume).
    pub fn set_scale_auto_stop(&self, mode_id: u8) -> String {
        self.emit(self.core().set_scale_auto_stop(mode_id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets the auto-stop mode
    /// (`0` = flow-stop, `1` = cup-removal) for one of the scale's
    /// `ScaleCapabilities::auto_stop_targets` (`target_id`; a Bookoo Ultra on
    /// firmware 4+ has timing `1` and ratio `2`). Empty when the scale has no
    /// such target or either id is unknown.
    pub fn set_scale_auto_stop_for(&self, target_id: u8, mode_id: u8) -> String {
        self.emit(self.core().set_scale_auto_stop_for(target_id, mode_id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command sets how the scale powers
    /// on: an id of `ScaleCapabilities::power_on`. Empty when the scale has no
    /// such setting or the id is unknown.
    pub fn set_scale_power_on(&self, id: u8) -> String {
        self.emit(self.core().set_scale_power_on(id))
    }

    /// Build a [`CoreOutput`] (JSON) whose command has the scale offer one of
    /// its `ScaleCapabilities::offered_modes` or not. It selects no mode.
    /// Empty when the scale has no such setting, hasn't said which modes it
    /// offers, or would be left with none.
    pub fn set_scale_mode_offered(&self, id: u8, offered: bool) -> String {
        self.emit(self.core().set_scale_mode_offered(id, offered))
    }

    /// Build a [`CoreOutput`] (JSON) whose command queries the connected
    /// scale's settings (the scale answers with a `03 0e …` notification).
    ///
    /// Capability-gated: the command is present only when the connected scale
    /// exposes a configurable setting. Empty otherwise. Wired exactly like
    /// [`tare_scale`](Self::tare_scale).
    pub fn query_scale_settings(&self) -> String {
        self.emit(self.core().query_scale_settings())
    }

    /// Set the steam / hot-water targets and the hot-water dose from a
    /// camelCase `SteamHotWaterTargets` JSON. The core keeps the packet in
    /// step with them and its other inputs (see
    /// [`de1_app::CremaCore::set_steam_hotwater_targets`]). Returns a
    /// JSON-encoded [`CoreOutput`].
    pub fn set_steam_hotwater_targets(&self, targets_json: String) -> String {
        self.emit(self.core().set_steam_hotwater_targets_json(&targets_json))
    }

    /// The resolved hot-water target as JSON (`null` until a dose is set).
    /// Read it at start-up and after an input change of the shell's own; see
    /// [`de1_app::CremaCore::hot_water_target_json`].
    pub fn hot_water_target_json(&self) -> String {
        self.core().hot_water_target_json()
    }

    /// How long steam has flowed in the open steam session at `now_ms`
    /// (`elapsedRealtime`), ms — the live steam clock; null with no session.
    /// See [`de1_app::CremaCore::steam_steaming_elapsed_ms`].
    pub fn steam_steaming_elapsed_ms(&self, now_ms: u64) -> Option<u32> {
        self.core().steam_steaming_elapsed_ms(now_ms)
    }

    /// Enable or disable steam eco mode (the legacy `eco_steam` setting).
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn enable_steam_eco_mode(&self, enabled: bool, now_ms: u64) -> String {
        self.emit(self.core().enable_steam_eco_mode(enabled, now_ms))
    }

    /// Write the DE1's water-tank refill threshold (`cuuid_11`). `threshold_mm`
    /// is the level at or below which the DE1 should ask for a refill.
    /// Returns a JSON-encoded [`CoreOutput`].
    pub fn set_refill_threshold(&self, threshold_mm: f32) -> String {
        self.emit(self.core().set_refill_threshold(threshold_mm))
    }

    /// Write one DE1 memory-mapped register. `value` is the raw little-endian
    /// word the register expects, already scaled. `byte_len` is 1, 2, or 4 —
    /// the wire `Len` byte of the resulting `WriteToMMR` packet.
    pub fn write_mmr(&self, register: MmrReg, value: u32, byte_len: u8) -> String {
        self.emit(self.core().write_mmr(register.into(), value, byte_len))
    }

    /// Set the fan-on temperature threshold, °C. Legacy
    /// `set_fan_temperature_threshold`; MMR `0x803808`, 1-byte.
    pub fn set_fan_threshold(&self, temp_c: u8) -> String {
        self.emit(self.core().set_fan_threshold(temp_c))
    }

    /// Set the tank desired water-temperature threshold, °C. Legacy
    /// `set_tank_temperature_threshold` (immediate value only); MMR
    /// `0x80380C`, 1-byte.
    pub fn set_tank_threshold(&self, temp_c: u8) -> String {
        self.emit(self.core().set_tank_threshold(temp_c))
    }

    /// Set the steam flow rate, ml/s. Scaled `int(10 × rate)`; MMR
    /// `0x803828`, 1-byte.
    pub fn set_steam_flow(&self, ml_per_s: f32) -> String {
        self.emit(self.core().set_steam_flow(ml_per_s))
    }

    /// Set the seconds of high-flow steam at the start of a steam cycle.
    /// MMR `0x80382C`, 4-byte. Wire value is `seconds × 100`. `f32`
    /// to preserve sub-second precision (legacy default 0.7s).
    pub fn set_steam_highflow_start(&self, seconds: f32) -> String {
        self.emit(self.core().set_steam_highflow_start(seconds))
    }

    /// Set the group-head-control mode. MMR `0x803820`, 1-byte.
    pub fn set_ghc_mode(&self, mode: u8) -> String {
        self.emit(self.core().set_ghc_mode(mode))
    }

    /// Set the hot-water flow rate, ml/s. Scaled `int(10 × rate)`; MMR
    /// `0x80384C`, 2-byte.
    pub fn set_hot_water_flow_rate(&self, ml_per_s: f32) -> String {
        self.emit(self.core().set_hot_water_flow_rate(ml_per_s))
    }

    /// Set the flush flow rate, ml/s. Scaled `int(10 × rate)`; MMR
    /// `0x803840`, 2-byte.
    pub fn set_flush_flow_rate(&self, ml_per_s: f32) -> String {
        self.emit(self.core().set_flush_flow_rate(ml_per_s))
    }

    /// Set the flush water target temperature, °C. Wire value is `°C × 10`;
    /// MMR `0x803844`, 4-byte.
    pub fn set_flush_temp(&self, temp_c: f32) -> String {
        self.emit(self.core().set_flush_temp(temp_c))
    }

    /// Set the flush timeout. `ms` is milliseconds; the wire scale is
    /// `int(10 × seconds)`. MMR `0x803848`, 2-byte.
    pub fn set_flush_timeout(&self, ms: u32) -> String {
        self.emit(
            self.core()
                .set_flush_timeout(std::time::Duration::from_millis(u64::from(ms))),
        )
    }

    /// Enable / disable the tablet's USB charging output. MMR `0x803854`,
    /// 1-byte.
    pub fn set_usb_charger_on(&self, enabled: bool) -> String {
        self.emit(self.core().set_usb_charger_on(enabled))
    }

    /// Tell the firmware whether the user is currently present at the
    /// machine. **Distinct register** from `set_feature_flags`. MMR
    /// `0x803860`, 1-byte.
    pub fn set_user_present(&self, present: bool) -> String {
        self.emit(self.core().set_user_present(present))
    }

    /// Set the firmware feature-flag bitmask. **Distinct register** from
    /// `set_user_present`. MMR `0x803858`, 2-byte.
    pub fn set_feature_flags(&self, flags: u16) -> String {
        self.emit(self.core().set_feature_flags(flags))
    }

    /// Override the refill-kit presence flag (`0`/`1`/`2`). MMR `0x80385C`,
    /// 4-byte.
    pub fn set_refill_kit_present(&self, state: u8) -> String {
        self.emit(self.core().set_refill_kit_present(state))
    }

    /// Set the mains heater voltage. **Damaging if mis-set** — the shell
    /// must wrap this in a typed-to-confirm modal (`MainsConfirmModal`).
    /// MMR `0x803834`, 4-byte. Wire value is `volts + 1000`
    /// (user-committed marker).
    ///
    /// `volts` must be `120` or `230`; the core rejects any other value.
    /// Returns `Result<String, CremaError>` so UniFFI surfaces a thrown
    /// exception on bad inputs.
    ///
    /// # Errors
    ///
    /// Returns the [`AppError`](de1_app::AppError) display string when
    /// `volts` is out of `{120, 230}`.
    pub fn set_heater_voltage(&self, volts: u8) -> Result<String, CremaError> {
        self.core()
            .set_heater_voltage(volts)
            .map(json)
            .map_err(crema_err)
    }

    /// Reset 7 machine settings to factory baseline — mirrors reaprime's
    /// `DELETE /api/v1/machine/settings/reset`. Returns a [`CoreOutput`] (JSON)
    /// with 7 sequential MMR writes (fan threshold, hot-water idle temp, heater
    /// phase 1/2 flows, espresso warmup timeout, refill kit auto, steam purge
    /// mode). The flow calibration, profiles, history, and app preferences are
    /// untouched. `Result` shape mirrors [`set_heater_voltage`](Self::set_heater_voltage)
    /// for forward symmetry — the core is infallible here today.
    ///
    /// # Errors
    ///
    /// Returns the [`AppError`](de1_app::AppError) display string when the core
    /// rejects the request (none today).
    pub fn reset_machine_defaults(&self) -> Result<String, CremaError> {
        self.core()
            .reset_machine_defaults()
            .map(json)
            .map_err(crema_err)
    }

    /// Set the cup-warmer temperature, °C (Bengle models only). MMR
    /// `0x803874`, 2-byte.
    pub fn set_cup_warmer_temperature(&self, temp_c: u8) -> String {
        self.emit(self.core().set_cup_warmer_temperature(temp_c))
    }

    /// Set the flow-calibration multiplier. Scaled `int(1000 × multiplier)`;
    /// MMR `0x80383C`, 2-byte.
    pub fn set_calibration_flow_multiplier(&self, multiplier: f32) -> String {
        self.emit(self.core().set_calibration_flow_multiplier(multiplier))
    }

    /// Set the hot-water phase-1 flow rate (legacy `heater_tweaks`
    /// `phase_1_flow_rate`). Scaled `int(10 × rate)`; MMR `0x803810`,
    /// 4-byte LE.
    pub fn set_phase_1_flow_rate(&self, rate_ml_per_s: f32) -> String {
        self.emit(self.core().set_phase_1_flow_rate(rate_ml_per_s))
    }

    /// Set the hot-water phase-2 flow rate (legacy `heater_tweaks`
    /// `phase_2_flow_rate`). Scaled `int(10 × rate)`; MMR `0x803814`,
    /// 4-byte LE.
    pub fn set_phase_2_flow_rate(&self, rate_ml_per_s: f32) -> String {
        self.emit(self.core().set_phase_2_flow_rate(rate_ml_per_s))
    }

    /// Set the hot-water boiler idle target temperature, °C (legacy
    /// `heater_tweaks` `hot_water_idle_temp`). MMR `0x803818`, 4-byte LE.
    /// Wire value is `°C × 10` (scaled by reaprime's `writeScale: 10.0`).
    pub fn set_hot_water_idle_temp(&self, temp_c: f32) -> String {
        self.emit(self.core().set_hot_water_idle_temp(temp_c))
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
        self.emit(self.core().set_espresso_warmup_timeout(dur))
    }

    /// Set the steam two-tap-stop (legacy `heater_tweaks`
    /// `steam_two_tap_stop`; reaprime `steamPurgeMode`). MMR `0x803850`,
    /// 4-byte LE int. `0` disables, `1` enables.
    pub fn set_steam_two_tap_stop(&self, value: u8) -> String {
        self.emit(self.core().set_steam_two_tap_stop(value))
    }

    /// The standard DE1 profiles Crema ships built in, as a JSON array string.
    ///
    /// Each element is a `Profile`; the shell deserializes the array into its
    /// own profile type, consistent with the rest of the JSON-string surface.
    pub fn builtin_profiles_json(&self) -> String {
        self.core().builtin_profiles_json()
    }

    /// Start an espresso shot with the library `CremaProfile` JSON, run
    /// with this cup's changes (the core's own cup, #662) — the core runs the
    /// whole start (sync, guard, pre-flush, Espresso). See
    /// [`CremaCore::start_shot`](de1_app::CremaCore::start_shot). Returns a
    /// JSON `StartShotResult`. `tapped_here`: false for a remote's start,
    /// which never leads to the water after a shot (#864). `picked_json`:
    /// what an armed run that follows Brew takes first, `{recipeId,
    /// shotProfiles}` (#1488); null with no recipe picked.
    pub fn start_shot(
        &self,
        profile_json: String,
        now_ms: u64,
        tapped_here: bool,
        picked_json: Option<String>,
    ) -> String {
        let origin = StartOrigin::tapped_here(tapped_here);
        let mut result = self.core().start_shot_json(
            &profile_json,
            None,
            picked_json.as_deref(),
            now_ms,
            origin,
        );
        if self.read_only.load(Ordering::Relaxed) {
            result.output.commands.clear();
        }
        serde_json::to_string(&result).unwrap_or_else(|_| {
            r#"{"accepted":false,"refusal":null,"message":null,"output":{"events":[],"commands":[]}}"#.to_string()
        })
    }

    /// A shot start is pending. See `CremaCore::shot_starting`.
    pub fn shot_starting(&self) -> bool {
        self.core().shot_starting()
    }

    /// Whether the app may start a flow now, as a JSON `StartPolicy`
    /// (`"AppStart"`, `"GroupHeadOnly"`, `"Unknown"`; #653). See
    /// `CremaCore::start_policy`; `Event::StartPolicyChanged` reports changes.
    pub fn start_policy(&self) -> String {
        serde_json::to_string(&self.core().start_policy())
            .unwrap_or_else(|_| r#""Unknown""#.to_owned())
    }

    /// Latch the start settings: the pre-shot flush, require-scale and the
    /// post-steam auto-purge. See `CremaCore::set_start_settings`.
    pub fn set_start_settings(&self, pre_flush: bool, require_scale: bool, steam_purge: bool) {
        self.core()
            .set_start_settings(pre_flush, require_scale, steam_purge);
    }

    /// What the scale's own buttons do: a JSON array of `ButtonMapEntry`
    /// (`CommonSettings.scaleButtons`). Call at startup, on every edit and
    /// after a restore; kept across a reset. A malformed array is an error
    /// and leaves the map as it was. See
    /// [`CremaCore::set_scale_buttons`](de1_app::CremaCore::set_scale_buttons).
    pub fn set_scale_buttons(&self, entries_json: String) -> Result<(), CremaError> {
        self.core()
            .set_scale_buttons_json(&entries_json)
            .map_err(crema_err)
    }

    /// The mode with a timer a shot switches each kind of scale to: a JSON
    /// array of `ScaleTimerMode` (`CommonSettings.scaleTimerModes`). Call on
    /// every edit; `apply_common_settings` sets it too. A malformed array is
    /// an error and leaves it as it was. See
    /// [`CremaCore::set_scale_timer_modes`](de1_app::CremaCore::set_scale_timer_modes).
    pub fn set_scale_timer_modes(&self, modes_json: String) -> Result<(), CremaError> {
        self.core()
            .set_scale_timer_modes_json(&modes_json)
            .map_err(crema_err)
    }

    /// Tell the core which profile the DE1 should hold: the library
    /// `CremaProfile` in `profile_json` (`null` = no active profile), run with
    /// this cup's changes. Call on every activation, edit and restore. The core's profile sync uploads it — the only way
    /// a profile reaches the DE1 (AC-F6.6) — on every connect, on a change,
    /// with retries, never while the machine is busy and never on a read-only
    /// mirror. See [`CremaCore::set_desired_profile`](de1_app::CremaCore::set_desired_profile).
    ///
    /// Returns a JSON `ProfileSyncOutput`: `output` (an upload this started,
    /// or one `DecodeError` on malformed JSON) and `status`.
    ///
    /// `mirror_qc_json` is only for a paired remote's read-only mirror: the
    /// hub's cup changes it shows, until the relay carries the cup (#663).
    /// The device holding the machine passes `None`: its own cup is the
    /// core's (#662), set one value at a time with `set_cup_value`.
    pub fn set_desired_profile(
        &self,
        profile_json: Option<String>,
        mirror_qc_json: Option<String>,
        now_ms: u64,
    ) -> String {
        let mut sync = self.core().set_desired_profile_json(
            profile_json.as_deref(),
            mirror_qc_json.as_deref(),
            now_ms,
        );
        if self.read_only.load(Ordering::Relaxed) {
            sync.output.commands.clear();
        }
        serde_json::to_string(&sync).unwrap_or_else(|_| {
            r#"{"output":{"events":[],"commands":[]},"status":{"desired":null,"lastPushed":null,"uploading":false,"retrying":false}}"#.to_string()
        })
    }

    /// The profile sync's state as JSON `ProfileSyncStatus` (`desired`,
    /// `lastPushed`, `uploading`, `retrying`).
    pub fn profile_sync_status(&self) -> String {
        serde_json::to_string(&self.core().profile_sync_status()).unwrap_or_default()
    }

    /// Cancel an in-progress profile upload.
    pub fn cancel_profile_upload(&self) -> String {
        self.emit(self.core().cancel_profile_upload())
    }

    /// A profile write of upload `upload_id` (its `ProfileUploadStarted`
    /// number) did not reach the DE1: fail that upload now
    /// (`ProfileUploadFailure::WriteFailed`) if it is still the running one.
    /// See [`CremaCore::profile_write_failed`](de1_app::CremaCore::profile_write_failed).
    pub fn profile_write_failed(&self, now_ms: u64, upload_id: u32) -> String {
        self.emit(self.core().profile_write_failed(now_ms, upload_id))
    }

    /// `true` from `upload_profile` until the tail-ack / a failure /
    /// `cancel_profile_upload`.
    pub fn profile_upload_in_progress(&self) -> bool {
        self.core().profile_upload_in_progress()
    }

    /// Title of the profile most recently uploaded successfully.
    pub fn active_profile_title(&self) -> Option<String> {
        self.core().active_profile_title().map(str::to_owned)
    }

    /// The effective AC mains frequency the volume integrator uses, Hz.
    /// `None` until either the user pins it via
    /// [`set_line_frequency_override`](Self::set_line_frequency_override)
    /// or the auto-detector locks (1+ second of telemetry into a shot).
    pub fn line_frequency_hz(&self) -> Option<f32> {
        self.core().line_frequency_hz()
    }

    /// Pin the AC mains frequency. Accepts only `0.0` (auto), `50.0`, or
    /// `60.0`; any other value is rejected (the UniFFI surface throws).
    /// The shell gates `50` / `60` selections behind `MainsConfirmModal`
    /// for symmetric UX with the heater-voltage write, though Hz
    /// mis-calibration only mis-times the AC-period integrator (no
    /// hardware damage).
    ///
    /// # Errors
    ///
    /// Returns an error string when `hz` is not `0.0`, `50.0`, or `60.0`.
    pub fn set_line_frequency_override(&self, hz: f32) -> Result<(), CremaError> {
        // Round, don't truncate: a stray `50.9` must reject (rounds to 51), not
        // silently pass as 50 the way a bare `hz as i32` truncation would.
        let override_hz = match hz.round() as i32 {
            0 => None,
            50 => Some(50.0),
            60 => Some(60.0),
            _ => {
                return Err(CremaError::Failed(format!(
                    "invalid argument for hz: {hz} (must be 0, 50, or 60)"
                )));
            }
        };
        self.core().set_line_frequency_override(override_hz);
        Ok(())
    }

    /// Parse a legacy de1app `.shot` (Tcl-dict) history file. Returns
    /// the resulting `StoredShot` as a JSON string the Android shell
    /// can deserialize into its Room history store.
    /// Stateless — `&self` is required for the UniFFI instance-method
    /// ABI but the import does not touch the core.
    pub fn import_legacy_tcl_shot(&self, content: String) -> Result<String, CremaError> {
        de1_domain::import_legacy_tcl_shot(&content)
            .map_err(crema_err)
            .and_then(|shot| shot.to_json().map_err(crema_err))
    }

    /// Parse a modern de1app v2 `.shot.json` history file. Same return
    /// convention as `import_legacy_tcl_shot`.
    pub fn import_v2_json_shot(&self, content: String) -> Result<String, CremaError> {
        de1_domain::import_v2_json_shot(&content)
            .map_err(crema_err)
            .and_then(|shot| shot.to_json().map_err(crema_err))
    }

    /// Parse a community-v2 `.json` profile file. Returns the parsed
    /// `Profile` as JSON.
    pub fn import_v2_json_profile(&self, content: String) -> Result<String, CremaError> {
        de1_domain::import_v2_json(&content)
            .map_err(crema_err)
            .and_then(|p| serde_json::to_string(&p).map_err(crema_err))
    }

    /// Parse a legacy de1app `.tcl` profile file.
    pub fn import_legacy_tcl_profile(&self, content: String) -> Result<String, CremaError> {
        de1_domain::import_legacy_tcl(&content)
            .map_err(crema_err)
            .and_then(|p| serde_json::to_string(&p).map_err(crema_err))
    }

    /// Export a Crema `Profile` (as JSON) as a community-v2 `.json`
    /// document. Pure encoder.
    pub fn export_v2_json_profile(&self, profile_json: String) -> Result<String, CremaError> {
        let profile: de1_domain::Profile =
            serde_json::from_str(&profile_json).map_err(crema_err)?;
        de1_domain::export_v2_json(&profile).map_err(crema_err)
    }

    /// Parse a legacy de1app `settings.tdb` file. Returns the parsed
    /// settings as a JSON string.
    pub fn import_settings_tdb(&self, content: String) -> Result<String, CremaError> {
        de1_domain::import_settings_tdb(&content)
            .map_err(crema_err)
            .and_then(|s| serde_json::to_string(&s).map_err(crema_err))
    }
}

/// Serialize a [`CoreOutput`] to JSON for the shell.
///
/// `CoreOutput` is a flat structure of enums, numbers, strings and vectors, so
/// serialization is infallible in practice.
///
/// RS1: a panic here poisons the `Mutex` guarding the core — every later call
/// then fails on the poisoned lock. The only realistic failure is a non-finite
/// `f32` in a telemetry event (today's parsers never emit one, but the boundary
/// must not crash on it). Fall back to an empty `CoreOutput` so the shell sees
/// no events/commands for that tick — degraded, not dead.
fn json(output: CoreOutput) -> String {
    output
        .to_json()
        .unwrap_or_else(|_| r#"{"events":[],"commands":[]}"#.to_string())
}

// ----- MQTT (de1-mqtt, #826): JSON bridges; the shell owns the connection and the credentials -----

/// An `MqttSettings` JSON in; `null`, or the reason they aren't valid as the error.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_settings_check_json(settings_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_settings_check_json(&settings_json).map_err(CremaError::from)
}

/// An `MqttBrokerChange` in; an `MqttBrokerCarry` out: what another broker keeps.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input.
#[uniffi::export]
pub fn mqtt_broker_carry_json(request_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_broker_carry_json(&request_json).map_err(CremaError::from)
}

/// An `MqttMachineIdRequest` in; the machine id as a JSON string, or `null`.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_machine_id_json(request_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_machine_id_json(&request_json).map_err(CremaError::from)
}

/// An `MqttPublicationsRequest` in; an `MqttPublished` out: the messages to publish now, the memory for the next call, and when to call again.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_publications_json(request_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_publications_json(&request_json).map_err(CremaError::from)
}

/// An `MqttTarget` in; the retained `online` `Publication` for each connect.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_online_json(target_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_online_json(&target_json).map_err(CremaError::from)
}

/// An `MqttTarget` in; the last will `Publication` to connect with.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_will_json(target_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_will_json(&target_json).map_err(CremaError::from)
}

/// An `MqttDiscoveryRequest` in; Home Assistant's discovery `Publication`s.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn ha_discovery_json(request_json: String) -> Result<String, CremaError> {
    de1_mqtt::ha_discovery_json(&request_json).map_err(CremaError::from)
}

/// An `MqttTarget` in; the `Publication`s that remove this machine from Home Assistant.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn ha_discovery_removal_json(target_json: String) -> Result<String, CremaError> {
    de1_mqtt::ha_discovery_removal_json(&target_json).map_err(CremaError::from)
}

/// An `MqttTarget` in; the topics to subscribe to.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_subscriptions_json(target_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_subscriptions_json(&target_json).map_err(CremaError::from)
}

/// An `MqttCommandRequest` in; an `MqttInbound`: what the message asks.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn parse_mqtt_command_json(request_json: String) -> Result<String, CremaError> {
    de1_mqtt::parse_mqtt_command_json(&request_json).map_err(CremaError::from)
}

/// An `MqttRefusalRequest` in; the `command_refused` publication for a
/// command the shell's own gates refused, or `null` for a topic that isn't a
/// command topic.
///
/// # Errors
///
/// Returns a [`CremaError`] on malformed input or settings that aren't valid.
#[uniffi::export]
pub fn mqtt_command_refused_json(request_json: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_command_refused_json(&request_json).map_err(CremaError::from)
}

/// The broker password Crema makes, from 20 bytes of the platform's secure
/// random source (`SecureRandom`), as `xxxx-xxxx-xxxx-xxxx-xxxx`.
///
/// # Errors
///
/// Returns a [`CremaError`] unless there are exactly 20 bytes.
#[uniffi::export]
pub fn format_broker_password(bytes: Vec<u8>) -> Result<String, CremaError> {
    de1_mqtt::format_broker_password(&bytes).map_err(CremaError::from)
}

/// The limits, timings and refusals both shells' MQTT links keep to (an
/// `MqttLinkConstants` JSON). See [`de1_mqtt::mqtt_link_constants`].
#[uniffi::export]
#[must_use]
pub fn mqtt_link_constants_json() -> String {
    de1_mqtt::mqtt_link_constants_json()
}

/// Seconds before the next MQTT connect after `attempt` failed tries in a
/// row. See [`de1_mqtt::mqtt_retry_delay_s`].
#[uniffi::export]
#[must_use]
pub fn mqtt_retry_delay_s(attempt: u32) -> u32 {
    de1_mqtt::mqtt_retry_delay_s(attempt)
}

/// The client id every Crema connects to the broker with for this DE1. See
/// [`de1_mqtt::mqtt_client_id`].
///
/// # Errors
///
/// When the machine id isn't valid.
#[uniffi::export]
pub fn mqtt_client_id(machine_id: String) -> Result<String, CremaError> {
    de1_mqtt::mqtt_client_id(&machine_id).map_err(CremaError::from)
}

/// Seconds before the next MQTT connect after a session dropped, or `None` to
/// wait for the DE1: another Crema publishes it. See
/// [`de1_mqtt::mqtt_after_drop`].
#[uniffi::export]
#[must_use]
pub fn mqtt_after_drop(reason: Option<u8>, has_de1: bool, attempt: u32) -> Option<u32> {
    de1_mqtt::mqtt_after_drop(reason, has_de1, attempt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_identity_register_and_de1_subscription_crosses_the_ffi() {
        assert_eq!(
            connect_identity_registers().len(),
            de1_app::connect_identity_registers().len()
        );
        let subs: Vec<de1_app::De1Subscription> =
            serde_json::from_str(&de1_subscriptions()).unwrap();
        let bengle: Vec<de1_app::De1Subscription> =
            serde_json::from_str(&de1_model_subscriptions(128)).unwrap();
        assert_eq!(bengle.len(), 1);
        for s in subs.into_iter().chain(bengle) {
            assert!(de1_notification_source(s.characteristic).is_some());
        }
    }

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
        let check = validate_firmware_image(vec![0u8; 8]);
        assert!(check.contains(r#""ok":false"#) && check.contains("TooShort"));
        let bridge = CremaBridge::new();
        let blockers = bridge.firmware_flash_blockers("not json".into());
        assert!(blockers.contains("NotConnected") && blockers.contains("LowPower"));
        let step = bridge.firmware_flash_start(
            vec![0x42; 4096],
            "de1-1358".into(),
            r#"{"connected":false,"ready":false,"guidedBrewActive":false,"powerOk":true}"#.into(),
            1,
        );
        assert!(step.contains(r#""type":"Blocked""#), "{step}");
        assert!(bridge.firmware_flash_status(1).contains(r#""status":null"#));
        assert!(bridge.firmware_flash_tick(2).contains(r#""actions":[]"#));
        assert!(!bridge.firmware_flash_dismiss());
    }

    #[test]
    fn firmware_build_facades_classify_through_the_table() {
        assert!(classify_firmware_build(Some(1363)).contains(r#""status":"RolledBack""#));
        assert!(classify_firmware_build(Some(1358)).contains(r#""status":"Newest""#));
        assert!(classify_firmware_build(None).contains(r#""status":"Unknown""#));
        // The bridge's own read is Unknown until the FirmwareVersion MMR lands.
        assert!(
            CremaBridge::new()
                .firmware_build_report()
                .contains(r#""status":"Unknown""#)
        );
    }

    #[test]
    fn sleep_refill_gate_parses_wire_names() {
        assert!(sleep_request_latches_in_refill(
            "Refill".into(),
            "Ready".into(),
            Some(1352),
            Some(1)
        ));
        assert!(sleep_request_latches_in_refill(
            "Idle".into(),
            "RefillStopped".into(),
            None,
            None
        ));
        // The substate's old name still reads (decaid `ac3e433d` renamed it).
        assert!(sleep_request_latches_in_refill(
            "Idle".into(),
            "Refill".into(),
            None,
            None
        ));
        assert!(!sleep_request_latches_in_refill(
            "Idle".into(),
            "Refill".into(),
            Some(1358),
            Some(1)
        ));
        assert!(!sleep_request_latches_in_refill(
            "Idle".into(),
            "Ready".into(),
            Some(1300),
            None
        ));
        // Unknown names never block a sleep.
        assert!(!sleep_request_latches_in_refill(
            "Bogus".into(),
            "Nope".into(),
            None,
            None
        ));
    }

    #[test]
    fn on_notification_returns_core_output_json() {
        let bridge = CremaBridge::new();
        let json = bridge.on_notification(NotificationSource::De1State, vec![4, 5], 1_000);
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
    fn read_only_strips_writes_from_the_newly_gated_methods() {
        // issue 04: write_calibration / set_flush_timeout / upload_profile used to
        // bypass the read-only-mirror gate. Now that they route through `emit`, a
        // read-only secondary emits no hardware-write command from any of them.
        fn command_count(json: &str) -> usize {
            let out: serde_json::Value = serde_json::from_str(json).unwrap();
            out["commands"].as_array().map_or(0, Vec::len)
        }
        // set_flush_timeout normally emits an MMR write…
        let live = CremaBridge::new();
        assert!(command_count(&live.set_flush_timeout(5_000)) > 0);
        // …but a read-only mirror strips the command from the formerly-bypassing paths.
        let mirror = CremaBridge::new();
        mirror.set_read_only(true);
        assert_eq!(
            command_count(&mirror.write_calibration(CalSensor::Flow, 1.0, 1.1)),
            0
        );
        assert_eq!(command_count(&mirror.set_flush_timeout(5_000)), 0);
    }

    #[test]
    fn mmr_reg_mirror_covers_every_mmr_register() {
        // `MmrReg` is a hand-maintained mirror of `MmrRegister` (issue 15 / F25).
        // The exhaustive match fails to compile if a core register lacks a mirror
        // variant; the round-trip catches a transposition (e.g. a copy-paste slip).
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
        assert_eq!(mirror.len(), MmrRegister::ALL.len());
        for (mirror_reg, core_reg) in mirror {
            assert_eq!(MmrRegister::from(mirror_reg), core_reg);
        }
    }

    #[test]
    fn cal_sensor_mirror_covers_every_cal_target() {
        // As above, for `CalSensor` / `CalTarget` (issue 15 / F25).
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
    fn connect_scale_identifies_a_known_scale() {
        let bridge = CremaBridge::new();
        assert_eq!(
            bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]),
            Some("Bookoo".to_owned())
        );
        assert_eq!(bridge.connect_scale("Not A Scale".to_owned(), vec![]), None);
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
            &identify_device("BOOKOO MT80 0011aabb".to_owned(), vec![]).expect("a grinder"),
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
            serde_json::from_str(&bridge.grinder_subscribed(20, 0)).unwrap();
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
            100,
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

    /// Android's capture file gets the core's redacted grinder frames
    /// (grinder-ble §6.4): never the serial or the Wi-Fi name, and nothing
    /// on a read-only mirror. The decode is the same as `on_notification`'s.
    #[test]
    fn a_grinder_notification_exports_its_redacted_capture() {
        const SERIAL: &str = "SN0000000MT12355";
        const SSID: &str = "BK-WIFI";
        let base = format!(
            r#"{{"broadcast":{{"baseInfo":{{"releaseVer":103111020,"snCode":"{SERIAL}","wifiName":"{SSID}"}}}}}}"#
        );
        let frame_of = |message: &[u8]| {
            let mut frame = vec![0xA5, 0x01, 0x01, 0x00];
            frame.extend_from_slice(&u16::try_from(message.len()).unwrap().to_le_bytes());
            frame.extend_from_slice(&[0, 0]);
            frame.extend_from_slice(message);
            frame
        };
        let frame = frame_of(base.as_bytes());
        let connected = || {
            let bridge = CremaBridge::new();
            bridge.connect_grinder("BOOKOO MT80 0011aabb".to_owned(), vec![]);
            bridge.grinder_subscribed(20, 0);
            bridge
        };
        let contains =
            |hay: &[u8], needle: &str| hay.windows(needle.len()).any(|w| w == needle.as_bytes());

        let bridge = connected();
        let got = bridge.on_grinder_notification(frame.clone(), 100);
        assert!(!got.capture.is_empty());
        // Decoded as on_notification decodes: ready at the first reading.
        let period = br#"{"broadcast":{"periodInfo":{"bladeGap":480,"devState":"IDLE"}}}"#;
        let out: serde_json::Value =
            serde_json::from_str(&bridge.on_grinder_notification(frame_of(period), 200).output)
                .unwrap();
        assert_eq!(out["events"][0]["type"], "GrinderReady", "{out}");
        assert_eq!(
            out["events"][0]["content"]["info"]["firmware"],
            "1.3.11.1020"
        );
        let all = got.capture.concat();
        assert!(contains(&all, "REDACTED"));
        for secret in [SERIAL, SSID, "MT12355"] {
            assert!(!contains(&all, secret), "{secret} exported");
        }

        let mirror = connected();
        mirror.set_read_only(true);
        assert!(
            mirror
                .on_grinder_notification(frame, 100)
                .capture
                .is_empty()
        );
    }

    #[test]
    fn scale_capabilities_reports_a_weight_only_scale_as_having_none() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        let json = bridge.scale_capabilities().expect("a connected scale");
        let caps: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(caps["volume"].is_null());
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
    fn set_scale_volume_produces_no_command_for_a_weight_only_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        let json = bridge.set_scale_volume(3);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed["commands"].as_array().unwrap().is_empty());
    }

    #[test]
    fn scale_capabilities_reports_modes_for_a_bookoo() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        // The modes are a Mini's: its serial reply (firmware 1.4.1) first.
        let serial = vec![
            0x03, 0x0c, 0x00, 0x8d, 0x53, 0x4e, 0x32, 0x34, 0x30, 0x30, 0x64, 0x36, 0x36, 0x61,
            0x38, 0x39, 0x65, 0x37, 0x01, 0xce,
        ];
        bridge.on_notification(NotificationSource::ScaleCommand, serial, 1_000);
        let json = bridge.scale_capabilities().expect("a connected scale");
        let caps: serde_json::Value = serde_json::from_str(&json).unwrap();
        let modes = caps["modes"].as_array().expect("a modes array");
        assert_eq!(modes.len(), 3);
        assert_eq!(modes[0]["id"], 0);
        assert_eq!(modes[0]["name"], "Flow Rate");
    }

    #[test]
    fn set_scale_standby_produces_a_write_scale_command_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.set_scale_standby(15);
        assert!(json.contains("WriteScale"));
    }

    #[test]
    fn set_scale_flow_smoothing_produces_a_write_scale_command_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.set_scale_flow_smoothing(true);
        assert!(json.contains("WriteScale"));
    }

    #[test]
    fn set_scale_anti_mistouch_produces_a_write_scale_command_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.set_scale_anti_mistouch(false);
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
        bridge.on_notification(NotificationSource::ScaleCommand, serial, 1_000);
        let json = bridge.set_scale_mode(1);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        // Three mode writes plus the appended 0x0f settings query.
        assert_eq!(parsed["commands"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn set_scale_auto_stop_produces_a_write_scale_command_for_a_capable_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        // Nothing until the scale's serial reply says which 0x0B format it
        // takes; then the write goes out (a Mini on V1.4.1 here).
        assert!(!bridge.set_scale_auto_stop(1).contains("WriteScale"));
        let serial = vec![
            0x03, 0x0c, 0x00, 0x8d, 0x53, 0x4e, 0x32, 0x34, 0x30, 0x30, 0x64, 0x36, 0x36, 0x61,
            0x38, 0x39, 0x65, 0x37, 0x01, 0xce,
        ];
        bridge.on_notification(NotificationSource::ScaleCommand, serial, 1_000);
        let json = bridge.set_scale_auto_stop(1);
        assert!(json.contains("WriteScale"));
    }

    #[test]
    fn set_scale_auto_stop_produces_no_command_for_an_out_of_range_mode_id() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("BOOKOO_SC".to_owned(), vec![]);
        let json = bridge.set_scale_auto_stop(9);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed["commands"].as_array().unwrap().is_empty());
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
    fn query_scale_settings_produces_no_command_for_a_weight_only_scale() {
        // Felicita: nothing to init, no LCD, no settings query. (A Decent
        // Scale is no longer silent here — the connect hook lights its
        // LCD; see the de1-app scale_connect_* tests.)
        let bridge = CremaBridge::new();
        bridge.connect_scale("FELICITA".to_owned(), vec![]);
        let json = bridge.query_scale_settings();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed["commands"].as_array().unwrap().is_empty());
    }

    #[test]
    fn scale_config_methods_produce_no_command_for_a_weight_only_scale() {
        let bridge = CremaBridge::new();
        bridge.connect_scale("Decent Scale ABC".to_owned(), vec![]);
        for json in [
            bridge.set_scale_standby(15),
            bridge.set_scale_flow_smoothing(true),
            bridge.set_scale_anti_mistouch(true),
            bridge.set_scale_mode(0),
            bridge.set_scale_auto_stop(0),
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(parsed["commands"].as_array().unwrap().is_empty());
        }
    }

    /// `SteamHotWaterTargets` JSON with representative values.
    fn steam_targets() -> String {
        r#"{"steamTempC":150,"steamTimeoutS":120,"hotWaterTempC":85,
            "hotWater":{"mode":"volume","timeS":30,"timeNoLimit":false,"volumeMl":50,"ratio":3}}"#
            .to_owned()
    }

    #[test]
    fn set_steam_hotwater_targets_produces_a_write_command() {
        let bridge = CremaBridge::new();
        // A connected, idle DE1 after its on-ready sweep.
        bridge.on_notification(NotificationSource::De1State, vec![2, 0], 0);
        bridge.connect_sweep("{}".to_owned(), 0);
        let json = bridge.set_steam_hotwater_targets(steam_targets());
        assert!(json.contains("\"commands\""));
        assert!(json.contains("WriteCharacteristic"));
        assert!(json.contains("De1ShotSettings"));
        let bad = bridge.set_steam_hotwater_targets("{".to_owned());
        assert!(bad.contains("DecodeError"));
    }

    /// AC-HW19: the JSON faces round-trip AC-HW1's case.
    #[test]
    fn hot_water_json_round_trip() {
        let out = resolve_hot_water_json(
            r#"{"mode":"ratio","timeS":30,"timeNoLimit":false,"volumeMl":150,"ratio":3}"#
                .to_owned(),
            r#"{"targetYieldG":50,"scaleOperational":false}"#.to_owned(),
        )
        .unwrap();
        let t: de1_domain::HotWaterTarget = serde_json::from_str(&out).unwrap();
        assert_eq!(t.volume_ml, Some(150.0));
        let bridge = CremaBridge::new();
        assert_eq!(bridge.hot_water_target_json(), "null");
        let profile = de1_domain::CremaProfile {
            yield_out: 50.0,
            ..de1_domain::blank_profile(&de1_domain::BrewDefaults::default())
        };
        bridge.set_desired_profile(Some(serde_json::to_string(&profile).unwrap()), None, 0);
        bridge.set_steam_hotwater_targets(
            r#"{"steamTempC":150,"steamTimeoutS":120,"hotWaterTempC":85,
                "hotWater":{"mode":"ratio","timeS":30,"timeNoLimit":false,"volumeMl":150,"ratio":3}}"#
                .to_owned(),
        );
        let t: de1_domain::HotWaterTarget =
            serde_json::from_str(&bridge.hot_water_target_json()).unwrap();
        assert_eq!(t.volume_ml, Some(150.0));
        let b: de1_domain::HotWaterBounds = serde_json::from_str(&hot_water_bounds_json()).unwrap();
        assert_eq!(b.volume_ml.max, 250.0);
        let d: de1_domain::HotWaterDose = serde_json::from_str(
            &initial_hot_water_dose(r#"{"volumeMl":150}"#.to_owned(), None).unwrap(),
        )
        .unwrap();
        assert_eq!(d.mode, de1_domain::HotWaterMode::Ratio);
    }

    #[test]
    fn enable_steam_eco_mode_returns_core_output_json() {
        let bridge = CremaBridge::new();
        bridge.set_steam_hotwater_targets(steam_targets());
        bridge.enable_steam_eco_mode(true, 0);
        // After the idle delay a tick engages eco mode and rewrites the target.
        let json = bridge.on_tick(600_000);
        assert!(json.contains("SteamEcoModeChanged"));
    }

    #[test]
    fn builtin_profiles_json_returns_a_profile_array() {
        let bridge = CremaBridge::new();
        let json = bridge.builtin_profiles_json();
        assert!(json.starts_with('['));
        assert!(json.contains("\"steps\""));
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
        // Calibration writes need a Sleep / Idle machine (calibration_guard).
        bridge.on_notification(NotificationSource::De1State, vec![2, 0], 0);
        for json in [
            bridge.read_calibration(CalSensor::Pressure),
            bridge.read_factory_calibration(CalSensor::Flow),
            bridge.write_calibration(CalSensor::Temperature, 92.0, 93.0),
            bridge.reset_calibration_to_factory(CalSensor::Pressure),
        ] {
            assert!(json.contains("WriteCharacteristic"));
            assert!(json.contains("De1Calibration"));
        }
    }

    #[test]
    fn reset_machine_defaults_succeeds_with_write_commands() {
        let bridge = CremaBridge::new();
        let json = bridge.reset_machine_defaults().expect("infallible today");
        assert!(json.contains("WriteCharacteristic"));
    }

    /// Every `NotificationSource` the FFI enum can name — used to fuzz the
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
            let out = bridge.on_notification(source, Vec::new(), 1_000);
            // The bridge must always return a well-formed CoreOutput envelope.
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
            let out = bridge.on_notification(source, garbage.clone(), 2_000);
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
        let out = bridge.on_notification(NotificationSource::De1State, vec![0x01], 1_000);
        assert!(out.contains("DecodeError"));
    }

    #[test]
    fn on_notification_reports_a_decode_error_for_a_truncated_water_levels_packet() {
        let bridge = CremaBridge::new();
        let out = bridge.on_notification(NotificationSource::De1WaterLevels, vec![0x00], 1_000);
        assert!(out.contains("DecodeError"));
    }

    // ── Bean / roaster sync surface (issues 06 + 10), exercised with fake data ──
    //
    // Device-independent proof that the exported converters preserve a bean's
    // `roastLevel` / `roastedOn` — the exact fields the Android *shot* wire emits
    // as null today (issue 06). So that divergence is purely Android not yet
    // plumbing a full `Bean` to the wire site (the StoredShot only carries a flat
    // name), not a gap in the shared core converters.

    /// A realistic library bean, in the shell's persisted shape (the seed data).
    const FAKE_BEAN: &str = r#"{"id":"bean:test","name":"Monarch","roasterId":"roaster:test",
        "roastedOn":"2026-05-20","roastLevel":7,"decaf":false,
        "origin":{"country":"Colombia","variety":"Castillo","processing":"Washed"},
        "bagSize":340.0,"remaining":300.0,"qualityScore":"","tastingNotes":"Cocoa, cherry",
        "rating":0,"notes":"","favourite":false,"grinder":"Niche","grinderSetting":"18",
        "metadata":{},"createdAt":1779238864574,"updatedAt":1779325264574}"#;

    #[test]
    fn catalogue_search_and_autofill_bridge_round_trip() {
        let body = r#"{"data":[{"id":"cb-1","canonical_roaster_id":"cr-1",
            "canonical_roaster_name":"Onyx","name":"Hambela","country":"Ethiopia",
            "processing":"Washed","roast_level":"Light","created_at":"x","updated_at":"x"}],
            "paging":{"count":1,"page":1,"limit":10,"pages":1}}"#;
        let page: serde_json::Value =
            serde_json::from_str(&parse_catalogue_coffee_bags(body.to_owned()).unwrap()).unwrap();
        let entry = page["entries"][0].to_string();
        assert_eq!(page["entries"][0]["meta"], "Ethiopia · Washed");
        let out = catalogue_autofill(FAKE_BEAN.to_owned(), entry.clone(), true, false).unwrap();
        let r: serde_json::Value = serde_json::from_str(&out).unwrap();
        // Typed fields survive; the empty region-less origin gains nothing it
        // already had; links are set.
        assert_eq!(r["bean"]["name"], "Monarch");
        assert_eq!(r["bean"]["origin"]["country"], "Colombia");
        assert_eq!(r["bean"]["canonicalCoffeeBagId"], "cb-1");
        assert_eq!(r["bean"]["canonicalRoasterId"], "cr-1");
        assert!(r["roasterName"].is_null());
        assert!(parse_catalogue_coffee_bags("nope".to_owned()).is_err());
        // Clash list + pick (Monarch's typed Colombia vs the catalogue's Ethiopia).
        let clashes = catalogue_clashes(
            FAKE_BEAN.to_owned(),
            entry.clone(),
            String::new(),
            "[]".to_owned(),
            "null".to_owned(),
        )
        .unwrap();
        assert!(clashes.contains("\"country\""), "{clashes}");
        let pick: serde_json::Value = serde_json::from_str(
            &catalogue_pick(
                FAKE_BEAN.to_owned(),
                entry,
                String::new(),
                "[]".to_owned(),
                String::new(),
                true,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(pick["bean"]["origin"]["country"], "Ethiopia");
        assert_eq!(pick["roaster"]["isNew"], true);
        assert_eq!(pick["roaster"]["roaster"]["catalogueRoasterId"], "cr-1");
        let rpage: serde_json::Value = serde_json::from_str(
            &parse_catalogue_roasters(
                r#"{"data":[{"id":"cr-1","name":"Onyx","country":"USA"}]}"#.to_owned(),
            )
            .unwrap(),
        )
        .unwrap();
        let rentry = rpage["entries"][0].to_string();
        let local = r#"{"id":"roaster:1","name":"","website":null,"country":"Canada","notes":"",
            "visualizerId":null,"metadata":{},"createdAt":0,"updatedAt":0}"#;
        assert_eq!(
            catalogue_roaster_clashes(local.to_owned(), rentry.clone()).unwrap(),
            r#"["roasterCountry"]"#
        );
        let a: serde_json::Value = serde_json::from_str(
            &catalogue_roaster_autofill(local.to_owned(), rentry, false).unwrap(),
        )
        .unwrap();
        assert_eq!(a["roaster"]["name"], "Onyx");
        assert_eq!(a["roaster"]["catalogueRoasterId"], "cr-1");
    }

    #[test]
    fn bean_sync_and_roaster_merge_bridge_round_trip() {
        // Write bodies: envelope, no empty catalogue link, never the dup pointer.
        let bag: serde_json::Value = serde_json::from_str(
            &coffee_bag_write_request(FAKE_BEAN.to_owned(), Some("vz-r".to_owned())).unwrap(),
        )
        .unwrap();
        assert_eq!(bag["coffee_bag"]["roaster_id"], "vz-r");
        assert!(bag["coffee_bag"].get("canonical_coffee_bag_id").is_none());
        let roaster = r#"{"id":"roaster:b","name":"sey","notes":"","canonicalRoasterId":"roaster:a",
            "metadata":{},"createdAt":1,"updatedAt":5}"#;
        let body = roaster_write_request(roaster.to_owned()).unwrap();
        assert_eq!(body, r#"{"roaster":{"name":"sey","website":null}}"#);
        // Duplicates + merge plan.
        let roasters = format!(
            r#"[{{"id":"roaster:a","name":"Sey","notes":"","metadata":{{}},"createdAt":1,"updatedAt":9}},
            {{"id":"roaster:c","name":" SEY","notes":"","metadata":{{}},"createdAt":1,"updatedAt":2}},{roaster}]"#
        );
        assert_eq!(
            detect_roaster_duplicates(roasters.clone()).unwrap(),
            r#"[{"canonicalId":"roaster:a","dupeId":"roaster:c"}]"#
        );
        let plan = plan_roaster_merge(format!(
            r#"{{"roasters":{roasters},"beans":[{FAKE_BEAN}],"canonicalId":"roaster:a","dupeId":"roaster:c"}}"#
        ))
        .unwrap();
        assert_eq!(
            plan,
            r#"{"canonicalId":"roaster:a","dupeId":"roaster:c","beanIds":[]}"#
        );
        assert_eq!(
            plan_bean_push(format!(r#"{{"beans":[{FAKE_BEAN}]}}"#)).unwrap(),
            r#"[{"localId":"bean:test","create":true}]"#
        );
        assert!(detect_roaster_duplicates("nope".to_owned()).is_err());
    }

    #[test]
    fn bean_list_view_bridges_the_query_and_result() {
        let out = bean_list_view_json(format!(
            r#"{{"beans":[{FAKE_BEAN}],"query":{{"nowMs":0,"sort":"name","descending":false,"filter":{{"status":"archived"}}}}}}"#
        ))
        .unwrap();
        assert!(out.contains(r#""ids":[]"#), "{out}");
        let all = bean_list_view_json(format!(
            r#"{{"beans":[{FAKE_BEAN}],"query":{{"nowMs":0,"sort":"name","descending":false,"filter":{{}}}}}}"#
        ))
            .unwrap();
        assert!(all.contains(r#""ids":["bean:test"]"#), "{all}");
        assert!(bean_list_view_json("nope".to_owned()).is_err());
        let rows =
            roaster_list_view_json(r#"{"roasters":[],"beans":[],"query":{}}"#.to_owned()).unwrap();
        assert_eq!(rows, r#"{"rows":[],"regions":[]}"#);
        let keys = list_sort_keys_json(r#"{"list":"roasters"}"#.to_owned()).unwrap();
        assert!(keys.contains(r#""defaultKey":"bagCount""#), "{keys}");
    }

    #[test]
    fn bean_picker_bridges_the_query_and_result() {
        let out = bean_picker(
            format!("[{FAKE_BEAN}]"),
            "[]".to_owned(),
            r#"{"currentId":"bean:test"}"#.to_owned(),
        )
        .unwrap();
        assert_eq!(out, r#"{"ids":["bean:test"],"hasArchived":false}"#);
        assert!(bean_picker("nope".to_owned(), "[]".to_owned(), "{}".to_owned()).is_err());
    }

    #[test]
    fn bean_wire_round_trip_preserves_roast_level_and_date() {
        // Bean → Visualizer coffee-bag wire → Bean.
        let wire = bean_to_wire(FAKE_BEAN.to_owned(), Some("remote-roaster-9".to_owned()))
            .expect("encode to wire");
        let back = bean_from_wire(
            wire,
            Some("roaster:test".to_owned()),
            "bean:fallback".to_owned(),
            1_790_000_000_000,
        )
        .expect("decode from wire");
        let b: serde_json::Value = serde_json::from_str(&back).unwrap();
        // The roast data the Android shot wire drops survives the round-trip.
        assert_eq!(b["name"], "Monarch");
        assert_eq!(b["roastLevel"], 7);
        assert_eq!(b["roastedOn"], "2026-05-20");
    }

    #[test]
    fn roaster_wire_round_trip_preserves_name() {
        let roaster = r#"{"id":"roaster:test","name":"Onyx Coffee Lab",
            "website":"https://onyx.com","city":"Rogers","country":"USA","notes":"",
            "metadata":{},"createdAt":1770685264574,"updatedAt":1770685264574}"#;
        let wire = roaster_to_wire(roaster.to_owned()).expect("encode");
        let back = roaster_from_wire(wire, "roaster:fallback".to_owned(), 1_790_000_000_000)
            .expect("decode");
        let r: serde_json::Value = serde_json::from_str(&back).unwrap();
        assert_eq!(r["name"], "Onyx Coffee Lab");
    }

    #[test]
    fn coerce_bean_normalises_a_messy_row_and_rejects_a_keyless_one() {
        // A row with a wrong-typed field + junk still coerces, keeping id + name.
        let raw = r#"{"id":"bean:x","name":"Mystery","roastLevel":"not-a-number","junk":42}"#;
        let coerced = coerce_bean(raw.to_owned(), 1_790_000_000_000).expect("coerces");
        let c: serde_json::Value = serde_json::from_str(&coerced).unwrap();
        assert_eq!(c["id"], "bean:x");
        assert_eq!(c["name"], "Mystery");
        // A row missing a string id / name is not a bean.
        assert!(coerce_bean(r#"{"foo":1}"#.to_owned(), 1_790_000_000_000).is_none());
    }

    #[test]
    fn roast_level_wire_maps_band_labels_both_ways() {
        assert!(roast_level_to_wire(Some(7.0)).is_some());
        assert!(roast_level_to_wire(None).is_none());
        assert!(roast_level_from_wire(roast_level_to_wire(Some(2.0))).is_some());
        assert!(roast_level_from_wire(None).is_none());
    }

    #[test]
    fn custom_brew_method_facades_bridge_json() {
        let id = new_custom_method_id();
        assert!(id.starts_with("custom:") && is_custom_method_id(id.clone()));
        let orb = format!(
            r#"[{{"id":"{id}","label":"ORB","style":"pressure","createdAt":1,"updatedAt":1}}]"#
        );
        let merged = brew_method_presets_with_custom_json(orb.clone()).unwrap();
        assert!(merged.contains(r#""label":"ORB""#), "{merged}");
        let seeds = brew_method_style_seeds_json("cold".to_owned()).unwrap();
        assert!(seeds.contains(r#""seedWaterG":700"#), "{seeds}");
        assert!(brew_method_style_seeds_json("tea".to_owned()).is_err());
        let check = validate_custom_method_label_json(format!(
            r#"{{"label":" orb ","customMethods":{orb}}}"#
        ))
        .unwrap();
        assert!(check.contains(r#""error":"duplicate""#), "{check}");
        assert!(brew_method_presets_with_custom_json("nope".to_owned()).is_err());
    }

    #[test]
    fn saver_presence_crosses_by_state_name() {
        let s = |name: &str| Some(name.to_owned());
        let p = SaverPresence::new();
        assert_eq!(
            p.machine_state(None, "Sleep".into(), 1, false, false, false),
            "keep"
        );
        assert_eq!(
            p.machine_state(s("Sleep"), "Idle".into(), 2, false, false, false),
            "keep"
        );
        p.idle_sleep_sent(10);
        assert_eq!(
            p.machine_state(s("Idle"), "Sleep".into(), 20, false, false, false),
            "raise"
        );
        assert!(p.sleep_is_idle_timers());
        assert!(p.tap_wakes(true, true, s("Sleep")));
        assert!(!p.tap_wakes(true, true, s("GoingToSleep")));
        assert!(!p.tap_wakes(true, true, s("Nonsense")));
        assert_eq!(
            p.machine_state(s("Sleep"), "Idle".into(), 30, false, false, true),
            "dismiss"
        );
        assert_eq!(
            p.machine_state(s("Idle"), "Nonsense".into(), 40, false, false, false),
            "keep"
        );
        p.app_sleep_requested(50);
        assert_eq!(
            p.machine_state(s("Idle"), "GoingToSleep".into(), 60, false, false, false),
            "keep"
        );
        p.schedule_woke(70);
        assert_eq!(
            p.machine_state(s("Sleep"), "Idle".into(), 80, false, false, true),
            "keep"
        );
        assert_eq!(saver_photo_cap(), 500);
        assert_eq!(saver_cache_bytes(), 150 * 1024 * 1024);
        assert_eq!(
            saver_busy_json(r#"{"machineState":"Steam"}"#.into()).unwrap(),
            "true"
        );
        assert!(saver_frame_json("{}".into()).is_err());
    }
}

// The SQLite history's dev oracle (#310 N7): dev and test builds only. Declared
// last, so the release library's panic locations (this file's line numbers)
// don't move.
#[cfg(feature = "dev-oracle")]
mod history_oracle;

// The SQLite history store (#310 C3; see history.rs). Declared after the
// oracle for the same reason.
mod history;

/// [`de1_domain::confirm_gate`], the confirm table (#602).
///
/// # Errors
/// On malformed input.
#[uniffi::export]
pub fn confirm_gate_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::confirm_gate_json(&input_json).map_err(crema_err)
}

/// The words of a confirm (#602, X44): a `ConfirmQuestion` in, its
/// `ConfirmText` out.
///
/// # Errors
/// A malformed `input_json`.
#[uniffi::export]
pub fn confirm_text_json(input_json: String) -> Result<String, CremaError> {
    de1_domain::confirm_text_json(&input_json).map_err(crema_err)
}
