//! Whether Crema may write to the Visualizer account (#628: one rule for both
//! shells).
//!
//! - [`direction_pushes`] / [`direction_pulls`]: what a sync direction
//!   (`"off" | "backup" | "pull" | "two-way"`) includes.
//! - [`uploads_held`]: nothing goes up until the account is known
//!   (`accountUnconfirmed`) and any change of it is answered
//!   (`accountChangeAsk`).
//! - [`can_push_shots`]: shots go up only when signed in, the shots direction
//!   pushes and uploads aren't held.
//! - [`can_delete_remote`]: "Delete on Visualizer too" is offered only when
//!   shots can go up ([`can_push_shots`]) and the shot has a Visualizer id or
//!   a pending upload. With Shots set to Pull, or uploads held after an
//!   account change, nothing on the account is deleted.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bean_sync::{sync_direction_pulls, sync_direction_pushes};

/// Whether a sync direction pushes (`backup` / `two-way`).
#[must_use]
pub fn direction_pushes(direction: &str) -> bool {
    sync_direction_pushes(direction)
}

/// Whether a sync direction pulls (`pull` / `two-way`).
#[must_use]
pub fn direction_pulls(direction: &str) -> bool {
    sync_direction_pulls(direction)
}

/// The account's state, as far as uploads care. Both flags are required.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadHold {
    /// `/me` hasn't said whose this session is yet.
    pub account_unconfirmed: bool,
    /// The signed-in account changed and the user hasn't answered.
    pub account_change_ask: bool,
}

/// Whether uploads wait: see the module docs.
#[must_use]
pub fn uploads_held(hold: UploadHold) -> bool {
    hold.account_unconfirmed || hold.account_change_ask
}

/// [`can_push_shots`]' input. Every field is required.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotPushInput {
    /// Signed in to Visualizer (tokens held).
    pub signed_in: bool,
    /// The shots sync direction.
    pub shots_direction: String,
    /// The account's state.
    pub hold: UploadHold,
}

/// Whether shots may go up to Visualizer now: see the module docs.
#[must_use]
pub fn can_push_shots(input: &ShotPushInput) -> bool {
    input.signed_in && direction_pushes(&input.shots_direction) && !uploads_held(input.hold)
}

/// JSON-bridged [`can_push_shots`]: a [`ShotPushInput`] JSON in, a JSON
/// boolean out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// missing a field.
pub fn can_push_shots_json(input_json: &str) -> Result<String, String> {
    let input: ShotPushInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&can_push_shots(&input)).map_err(|e| e.to_string())
}

/// [`can_delete_remote`]'s input. Every field is required.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDeleteInput {
    /// Whether shots may go up, as [`can_push_shots`] reads it.
    pub push: ShotPushInput,
    /// The shot has a Visualizer id.
    pub has_remote_id: bool,
    /// The shot's upload is queued or in flight.
    pub upload_pending: bool,
}

/// Whether "Delete on Visualizer too" is offered for a shot: see the module
/// docs.
#[must_use]
pub fn can_delete_remote(input: &RemoteDeleteInput) -> bool {
    can_push_shots(&input.push) && (input.has_remote_id || input.upload_pending)
}

/// JSON-bridged [`can_delete_remote`]: a [`RemoteDeleteInput`] JSON in, a
/// JSON boolean out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// missing a field.
pub fn can_delete_remote_json(input_json: &str) -> Result<String, String> {
    let input: RemoteDeleteInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&can_delete_remote(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: UploadHold = UploadHold {
        account_unconfirmed: false,
        account_change_ask: false,
    };

    fn push(signed_in: bool, dir: &str, hold: UploadHold) -> ShotPushInput {
        ShotPushInput {
            signed_in,
            shots_direction: dir.to_owned(),
            hold,
        }
    }

    #[test]
    fn directions() {
        for (dir, pushes, pulls) in [
            ("off", false, false),
            ("backup", true, false),
            ("pull", false, true),
            ("two-way", true, true),
            ("", false, false),
        ] {
            assert_eq!(direction_pushes(dir), pushes, "{dir}");
            assert_eq!(direction_pulls(dir), pulls, "{dir}");
        }
    }

    #[test]
    fn either_flag_holds_uploads() {
        assert!(!uploads_held(FREE));
        assert!(uploads_held(UploadHold {
            account_unconfirmed: true,
            ..FREE
        }));
        assert!(uploads_held(UploadHold {
            account_change_ask: true,
            ..FREE
        }));
    }

    #[test]
    fn remote_delete_needs_every_gate_and_a_remote_copy() {
        let ok = |p: ShotPushInput, id, pending| {
            can_delete_remote(&RemoteDeleteInput {
                push: p,
                has_remote_id: id,
                upload_pending: pending,
            })
        };
        assert!(ok(push(true, "backup", FREE), true, false));
        assert!(ok(push(true, "two-way", FREE), false, true));
        assert!(!ok(push(true, "backup", FREE), false, false));
        assert!(!ok(push(true, "pull", FREE), true, false));
        assert!(!ok(push(true, "off", FREE), true, false));
        assert!(!ok(push(false, "backup", FREE), true, false));
        assert!(!ok(
            push(
                true,
                "backup",
                UploadHold {
                    account_change_ask: true,
                    ..FREE
                }
            ),
            true,
            false
        ));
    }

    #[test]
    fn the_fields_are_required() {
        assert!(can_delete_remote_json("{}").is_err());
        assert!(can_push_shots_json(r#"{"signedIn":true,"shotsDirection":"backup"}"#).is_err());
        assert_eq!(
            can_push_shots_json(
                r#"{"signedIn":true,"shotsDirection":"backup","hold":{"accountUnconfirmed":false,"accountChangeAsk":false}}"#
            )
            .unwrap(),
            "true"
        );
    }
}
