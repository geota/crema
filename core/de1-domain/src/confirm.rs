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

#[cfg(test)]
mod tests {
    use super::*;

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
