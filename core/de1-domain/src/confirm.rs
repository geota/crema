//! How much a shell must ask before an action runs (#602).
//!
//! The core decides the gate; the shells only render it. Each shell has one
//! confirm adapter that turns a [`ConfirmLevel`] into its dialog, and a CI
//! grep (`scripts/check-confirm-gates.sh`) keeps typed words out of every
//! other call site. The restore plan carries its level in
//! [`RestorePlan::confirm`](crate::RestorePlan::confirm).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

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
    /// A yes in a dialog.
    Ask,
    /// A danger dialog whose confirm stays disabled until the user types this
    /// word.
    Typed(String),
}

impl ConfirmLevel {
    /// The level that asks for [`REPLACE_TYPED_WORD`].
    #[must_use]
    pub fn replace() -> Self {
        Self::Typed(REPLACE_TYPED_WORD.to_owned())
    }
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
        level: ConfirmLevel::Ask,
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

/// The "Back up first" button's label for `to` (#680): one source, so the
/// label always says where the backup goes.
#[must_use]
pub fn back_up_first_label(to: BackupDestination) -> &'static str {
    match to {
        BackupDestination::Drive => "Back up to Drive first",
        BackupDestination::File => "Back up to a file first",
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
            "\"Back up to Drive first\""
        );
        assert_eq!(
            back_up_first_label_json("\"file\"").unwrap(),
            "\"Back up to a file first\""
        );
    }

    /// The shells match on this shape: `{"type":"typed","content":"ERASE"}`.
    #[test]
    fn a_level_crosses_as_type_and_content() {
        assert_eq!(
            serde_json::to_value(ConfirmLevel::replace()).unwrap(),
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
