//! The calibration screen's shared words and switches (#631): the refusal
//! sentences, the typed-confirm word and the factory-reset flag, so web and
//! Android can't drift. The guard that decides a refusal is de1-app's
//! `calibration_guard`.

use de1_protocol::{CalTarget, MachineState};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Allowed flow calibration values, ml/s (de1app clamps entry to 0–8).
pub const FLOW_RANGE: (f32, f32) = (0.1, 8.0);
/// Allowed pressure calibration values, bar (de1app clamps entry to 0–12).
pub const PRESSURE_RANGE: (f32, f32) = (2.0, 10.0);
/// Allowed temperature calibration values, °C (de1app clamps entry to 0–105).
pub const TEMPERATURE_RANGE: (f32, f32) = (80.0, 100.0);

/// The `(min, max)` band both calibration values must lie in for `target`.
#[must_use]
pub const fn calibration_range(target: CalTarget) -> (f32, f32) {
    match target {
        CalTarget::Flow => FLOW_RANGE,
        CalTarget::Pressure => PRESSURE_RANGE,
        CalTarget::Temperature => TEMPERATURE_RANGE,
    }
}

/// Whether the temperature / pressure "Reset to factory" buttons show. Off:
/// DE1 calibration command 2 is unverified (Decent doesn't document it, no
/// reference app sends it: Decenza asserts it never does, decaid has no
/// reset, de1app's buttons are commented out). The core command stays.
pub const CALIBRATION_SHOW_FACTORY_RESET: bool = false;

/// Why a calibration write or reset was refused.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum CalibrationRefusal {
    /// A value was NaN or infinite.
    NonFinite,
    /// The reported value encodes as zero on a ratio sensor (flow, pressure).
    ZeroReported,
    /// A value fell outside the sensor's band.
    OutOfRange {
        /// The rejected value.
        value: f32,
        /// Band minimum.
        min: f32,
        /// Band maximum.
        max: f32,
    },
    /// The machine is not in Sleep or Idle.
    MachineNotIdle {
        /// The state the machine last reported.
        state: MachineState,
    },
    /// No machine state has been reported yet (fail closed).
    MachineStateUnknown,
    /// The DE1 answered the request with its calibration error reply
    /// (target byte 255).
    FirmwareRejected,
    /// A state request, a shot start or a maintenance cycle is still
    /// outstanding: a write behind it would land as that flow starts, while
    /// the firmware re-reads calibration on every sample.
    MachineBusy,
}

/// The word the Apply / Reset dialog asks the user to type for `target`.
#[must_use]
pub const fn calibration_confirm_word(target: CalTarget) -> &'static str {
    match target {
        CalTarget::Temperature => "temperature",
        CalTarget::Pressure => "pressure",
        CalTarget::Flow => "flow",
    }
}

/// One sentence the user can act on. Values are canonical (°C / bar / ml/s).
#[must_use]
pub fn calibration_refusal_message(reason: &CalibrationRefusal) -> String {
    match reason {
        CalibrationRefusal::NonFinite => "Enter a number for both values.".to_owned(),
        CalibrationRefusal::ZeroReported => {
            "The reported value cannot be zero: the DE1 divides by it.".to_owned()
        }
        CalibrationRefusal::OutOfRange { value, min, max } => {
            format!("{value} is outside the allowed range {min}\u{2013}{max}. Check the units.")
        }
        CalibrationRefusal::MachineNotIdle { state } => {
            let name = serde_json::to_value(state)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("{state:?}"));
            format!("Calibrate only while the DE1 is idle or asleep (it is in {name}).")
        }
        CalibrationRefusal::MachineStateUnknown => {
            "Wait for the DE1 to report its state, then try again.".to_owned()
        }
        CalibrationRefusal::FirmwareRejected => {
            "The DE1 rejected the calibration request.".to_owned()
        }
        CalibrationRefusal::MachineBusy => {
            "Wait for the DE1 to finish what it is starting, then try again.".to_owned()
        }
    }
}

/// [`calibration_refusal_message`]'s input over JSON.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationRefusalInput {
    pub reason: CalibrationRefusal,
}

/// [`calibration_refusal_message`] over JSON: the sentence as a JSON string.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn calibration_refusal_message_json(input_json: &str) -> Result<String, String> {
    let i: CalibrationRefusalInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&calibration_refusal_message(&i.reason)).map_err(|e| e.to_string())
}

/// What a calibration row needs from the core for `target`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationRowText {
    pub confirm_word: String,
    pub show_factory_reset: bool,
    /// The band both values must lie in, canonical units: a shell clamps
    /// its stepper to it (converted to display units), so the guard never
    /// refuses a value the stepper offered.
    pub min: f32,
    pub max: f32,
}

/// [`CalibrationRowText`]'s input over JSON.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationRowInput {
    pub target: CalTarget,
}

/// The confirm word and the reset flag for `target`, over JSON.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn calibration_row_text_json(input_json: &str) -> Result<String, String> {
    let i: CalibrationRowInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let (min, max) = calibration_range(i.target);
    serde_json::to_string(&CalibrationRowText {
        confirm_word: calibration_confirm_word(i.target).to_owned(),
        show_factory_reset: CALIBRATION_SHOW_FACTORY_RESET,
        min,
        max,
    })
    .map_err(|e| e.to_string())
}
