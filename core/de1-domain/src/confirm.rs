//! How much a shell must ask before an action runs (#602).
//!
//! The core decides the gate; the shells only render it. [`confirm_gate`] is
//! the table: every action that is destructive, typed or undoable has a
//! [`ConfirmAction`], and its [`ConfirmGate`] says the level, whether the
//! confirm shows as destructive, and how a typed word matches. Each shell has
//! one confirm adapter that takes a [`ConfirmAction`] and reads its gate here,
//! so no call site picks its own (#680). The words around the gate (title,
//! body, button) are shared where copy has been agreed. The restore plan
//! carries its level in [`RestorePlan::confirm`](crate::RestorePlan::confirm),
//! from this table.

use de1_protocol::CalTarget;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::calibration_confirm_word;

/// The word a Replace restore asks the user to type: it wipes this device's
/// library and history.
pub const REPLACE_TYPED_WORD: &str = "ERASE";

/// The gate an action needs before it runs.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum ConfirmLevel {
    /// Runs at once.
    None,
    /// Runs at once, and the shell offers an Undo.
    Undo,
    /// A yes in a dialog.
    Ask,
    /// A danger dialog whose confirm stays disabled until the user types this
    /// word.
    Typed(String),
}

/// The word Erase all data asks the user to type: it wipes the device.
pub const ERASE_ALL_TYPED_WORD: &str = "ERASE";

/// The word a firmware update asks the user to type before it flashes.
pub const FIRMWARE_UPDATE_TYPED_WORD: &str = "UPDATE";

/// An action with a gate of its own: destructive, typed or undoable. A plain
/// question (rate this bag, apply these settings) isn't one; the shells ask
/// it without a gate.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum ConfirmAction {
    /// Settings › Erase all data (web: Reset app).
    EraseAll,
    /// A restore that replaces this device's library and history.
    RestoreReplace,
    /// A restore that merges into this device, when its plan asks.
    RestoreMerge,
    /// Reset the DE1's machine settings to factory defaults.
    ResetMachineSettings,
    /// Start with an empty history after the stored one couldn't open.
    StartEmptyHistory,
    /// Put Crema's own settings back to their defaults; the library and
    /// history stay.
    ResetPreferences,
    DeleteBag,
    DeleteRoaster,
    DeleteShot,
    DeleteProfile,
    /// Hide a built-in profile: nothing is lost, and Undo brings it back.
    HideBuiltinProfile,
    DeleteRecipe,
    DeleteBrewMethod,
    RemoveGrinder,
    /// Delete the shots older than a day.
    FreeUpSpace,
    /// Delete raw Bluetooth captures past the kept limit.
    DeleteCaptures,
    /// Keep fewer automatic Google Drive copies, deleting the older ones.
    DeleteDriveCopies,
    /// Leave an editor with unsaved changes.
    DiscardChanges,
    /// Disconnect the DE1 while it pours, so Crema's stops won't run.
    DisconnectWhilePouring,
    /// Forget a remembered DE1 or scale.
    ForgetDevice,
    /// Forget a paired remote, on the hub.
    ForgetRelayRemote,
    /// Forget the hub, on a remote.
    ForgetRelayHub,
    /// Make a new relay key, unpairing every device.
    ResetRelayKey,
    /// Start a descale, clean or steam-rinse cycle.
    StartMaintenance,
    /// Flash new DE1 firmware.
    FirmwareUpdate,
    /// Set the heater's mains voltage to this many volts: typed back.
    SetMainsVoltage(u16),
    /// Set the AC mains frequency to this many Hz: typed back.
    SetMainsFrequency(u16),
    /// Write a sensor calibration.
    CalibrateSensor(CalTarget),
    /// Put a sensor's calibration back to its factory value.
    ResetSensorCalibration(CalTarget),
    /// Set the machine-wide flow multiplier.
    SetFlowDefault,
    /// Put the machine-wide flow multiplier back to its default.
    ResetFlowDefault,
}

/// What an action's confirm needs: the gate, whether it shows as
/// destructive, and how a typed word matches.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmGate {
    pub level: ConfirmLevel,
    /// The confirm button shows as destructive.
    pub danger: bool,
    /// A [`ConfirmLevel::Typed`] word matches in any case. Always false for
    /// the other levels.
    pub ignore_case: bool,
}

impl ConfirmGate {
    const fn ask(danger: bool) -> Self {
        Self {
            level: ConfirmLevel::Ask,
            danger,
            ignore_case: false,
        }
    }

    fn typed(word: impl Into<String>, danger: bool, ignore_case: bool) -> Self {
        Self {
            level: ConfirmLevel::Typed(word.into()),
            danger,
            ignore_case,
        }
    }
}

/// The gate `action` needs (#602), as both shells show it today.
///
/// A typed word that guards data (ERASE) is exact and destructive. A word
/// typed as a deliberate input (UPDATE, a sensor's name, "flow") matches in
/// any case. A mains value is typed back exactly; the voltage is
/// destructive (a wrong one can damage the heater), the frequency isn't.
#[must_use]
pub fn confirm_gate(action: &ConfirmAction) -> ConfirmGate {
    use ConfirmAction as A;
    match action {
        A::EraseAll => ConfirmGate::typed(ERASE_ALL_TYPED_WORD, true, false),
        A::RestoreReplace => ConfirmGate::typed(REPLACE_TYPED_WORD, true, false),
        // Discarding edits loses nothing saved: a plain yes (owner, #602).
        // Resetting preferences keeps every bag, profile and shot (X44).
        A::RestoreMerge
        | A::ForgetDevice
        | A::StartMaintenance
        | A::DiscardChanges
        | A::ResetPreferences => ConfirmGate::ask(false),
        A::ResetMachineSettings
        | A::StartEmptyHistory
        | A::DeleteBag
        | A::DeleteRoaster
        | A::DeleteShot
        | A::DeleteProfile
        | A::DeleteRecipe
        | A::DeleteBrewMethod
        | A::RemoveGrinder
        | A::FreeUpSpace
        | A::DeleteCaptures
        | A::DeleteDriveCopies
        | A::DisconnectWhilePouring
        | A::ForgetRelayRemote
        | A::ForgetRelayHub
        | A::ResetRelayKey => ConfirmGate::ask(true),
        A::HideBuiltinProfile => ConfirmGate {
            level: ConfirmLevel::Undo,
            danger: false,
            ignore_case: false,
        },
        A::FirmwareUpdate => ConfirmGate::typed(FIRMWARE_UPDATE_TYPED_WORD, false, true),
        // A wrong voltage can damage the heater: destructive. A wrong
        // frequency only skews shot volumes: typed back, not destructive
        // (owner, #602).
        A::SetMainsVoltage(v) => ConfirmGate::typed(v.to_string(), true, false),
        A::SetMainsFrequency(v) => ConfirmGate::typed(v.to_string(), false, false),
        A::CalibrateSensor(t) => ConfirmGate::typed(calibration_confirm_word(*t), false, true),
        A::ResetSensorCalibration(t) => {
            ConfirmGate::typed(calibration_confirm_word(*t), true, true)
        }
        A::SetFlowDefault => {
            ConfirmGate::typed(calibration_confirm_word(CalTarget::Flow), false, true)
        }
        A::ResetFlowDefault => {
            ConfirmGate::typed(calibration_confirm_word(CalTarget::Flow), true, true)
        }
    }
}

/// [`confirm_gate`] over JSON: a [`ConfirmAction`] in, its [`ConfirmGate`]
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn confirm_gate_json(input_json: &str) -> Result<String, String> {
    let action: ConfirmAction = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&confirm_gate(&action)).map_err(|e| e.to_string())
}

/// The words for leaving a dirty editor, independent of the gate or shell.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardChangesText {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
}

/// The discard question every guarded editor shows (#602). The dismiss
/// reads "Keep editing" so it can't be taken for the editor's own Cancel
/// (X44).
#[must_use]
pub fn discard_changes_text() -> DiscardChangesText {
    DiscardChangesText {
        title: "Discard unsaved changes?".to_owned(),
        body: "Your edits haven’t been saved.".to_owned(),
        confirm_label: "Discard".to_owned(),
        cancel_label: "Keep editing".to_owned(),
    }
}

/// [`discard_changes_text`] over JSON: null in, the four labels out.
///
/// # Errors
/// On malformed input.
pub fn discard_changes_text_json(input_json: &str) -> Result<String, String> {
    serde_json::from_str::<()>(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&discard_changes_text()).map_err(|e| e.to_string())
}

/// Which remembered device a Forget is for.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForgetKind {
    De1,
    Scale,
}

/// The Forget dialog both shells show (#618): one source for its words.
/// Each shell does its own platform step (web revokes the site's Bluetooth
/// permission, Android drops the "nearby" association) and may add a
/// sentence saying so.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetDeviceText {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    /// The gate: Forget always asks (it disconnects a live device).
    pub level: ConfirmLevel,
}

/// The Forget dialog for `kind`: it asks, then Crema disconnects the device
/// and stops reconnecting it.
#[must_use]
pub fn forget_device_text(kind: ForgetKind) -> ForgetDeviceText {
    let what = match kind {
        ForgetKind::De1 => "DE1",
        ForgetKind::Scale => "scale",
    };
    ForgetDeviceText {
        title: format!("Forget this {what}?"),
        body: "Crema disconnects it and stops reconnecting it. To use it again, connect it from the device list."
            .to_owned(),
        confirm_label: format!("Forget {what}"),
        level: confirm_gate(&ConfirmAction::ForgetDevice).level,
    }
}

/// [`forget_device_text`]'s input over JSON.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgetDeviceInput {
    pub kind: ForgetKind,
}

/// [`forget_device_text`] over JSON: a [`ForgetDeviceInput`] in, a
/// [`ForgetDeviceText`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn forget_device_text_json(input_json: &str) -> Result<String, String> {
    let input: ForgetDeviceInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&forget_device_text(input.kind)).map_err(|e| e.to_string())
}

/// Where a Replace restore's "Back up first" sends the backup: Google Drive
/// when it's connected, else a file.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupDestination {
    Drive,
    File,
}

/// The "Back up first" choice's label for `to` (#680, X44): one source, so
/// the choice always says where the backup goes. It sits beside "Don't back
/// up" under a "Back up first" heading in the confirm.
#[must_use]
pub fn back_up_first_label(to: BackupDestination) -> &'static str {
    match to {
        BackupDestination::Drive => "To Drive",
        BackupDestination::File => "To a file",
    }
}

/// [`back_up_first_label`] over JSON: a [`BackupDestination`] in (`"drive"`
/// or `"file"`), the label out as a JSON string.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn back_up_first_label_json(input_json: &str) -> Result<String, String> {
    let to: BackupDestination = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(back_up_first_label(to)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_up_first_says_where_it_goes() {
        assert_eq!(
            back_up_first_label_json("\"drive\"").unwrap(),
            "\"To Drive\""
        );
        assert_eq!(
            back_up_first_label_json("\"file\"").unwrap(),
            "\"To a file\""
        );
    }

    /// Over an editor the dismiss can't read "Cancel": the editor has its
    /// own Cancel just above the dialog (X44).
    #[test]
    fn discard_dismiss_reads_keep_editing() {
        let text = discard_changes_text();
        assert_eq!(text.cancel_label, "Keep editing");
        assert_eq!(text.confirm_label, "Discard");
        let json: serde_json::Value =
            serde_json::from_str(&discard_changes_text_json("null").unwrap()).unwrap();
        assert_eq!(json["cancelLabel"], "Keep editing");
    }

    /// Reset preferences keeps the library and history: a plain yes, not a
    /// destructive one (X44).
    #[test]
    fn reset_preferences_asks_without_danger() {
        let gate = confirm_gate(&ConfirmAction::ResetPreferences);
        assert_eq!(gate.level, ConfirmLevel::Ask);
        assert!(!gate.danger);
        assert_eq!(
            confirm_gate_json(r#"{"type":"resetPreferences"}"#).unwrap(),
            r#"{"level":{"type":"ask"},"danger":false,"ignoreCase":false}"#
        );
    }

    /// The shells match on this shape: `{"type":"typed","content":"ERASE"}`.
    #[test]
    fn a_level_crosses_as_type_and_content() {
        assert_eq!(
            serde_json::to_value(confirm_gate(&ConfirmAction::RestoreReplace).level).unwrap(),
            serde_json::json!({ "type": "typed", "content": "ERASE" })
        );
        assert_eq!(
            serde_json::to_value(ConfirmLevel::None).unwrap(),
            serde_json::json!({ "type": "none" })
        );
        assert_eq!(
            serde_json::to_value(ConfirmLevel::Ask).unwrap(),
            serde_json::json!({ "type": "ask" })
        );
    }
}
