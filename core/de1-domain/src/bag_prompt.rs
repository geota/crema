//! When the empty-bag prompt shows (#620: one rule for both shells).
//!
//! A shot that debits a bag to empty ([`ShotDebit::emptied`]) leaves the
//! shell a pending question: archive the bag, then rate it. The question
//! waits while the machine runs (a shot, steam, hot water or a flush:
//! [`MachineState::is_flow_state`], or the shell's shot flag), as it would
//! cover the run's Stop, and shows once the machine is free. A run never
//! drops it. A new question ignores taps for [`PROMPT_ARM_MS`], so a finger
//! still on the screen as a shot ends can't land on Archive.
//!
//! [`ShotDebit::emptied`]: crate::shot_effects::ShotDebit::emptied

use de1_protocol::state::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// How long a new prompt ignores taps, ms.
pub const PROMPT_ARM_MS: u32 = 600;

/// [`bag_prompt_shows`]'s input. Every flag is required; `machineState` is
/// `null` (or absent) before the DE1 first reports.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BagPromptInput {
    /// A bag-empty question is waiting.
    pub pending: bool,
    /// A shot is in progress (the snapshot's `shotInProgress`).
    pub shot_running: bool,
    /// The DE1's machine state.
    pub machine_state: Option<MachineState>,
}

/// Whether the pending empty-bag prompt shows now: see the module docs.
#[must_use]
pub fn bag_prompt_shows(input: &BagPromptInput) -> bool {
    let runs = input.shot_running || input.machine_state.is_some_and(MachineState::is_flow_state);
    input.pending && !runs
}

/// JSON-bridged [`bag_prompt_shows`]: a [`BagPromptInput`] JSON in, a JSON
/// boolean out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// missing a flag.
pub fn bag_prompt_shows_json(input_json: &str) -> Result<String, String> {
    let input: BagPromptInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&bag_prompt_shows(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PENDING: BagPromptInput = BagPromptInput {
        pending: true,
        shot_running: false,
        machine_state: Some(MachineState::Idle),
    };

    #[test]
    fn a_pending_prompt_waits_for_every_run() {
        assert!(bag_prompt_shows(&PENDING));
        assert!(bag_prompt_shows(&BagPromptInput {
            machine_state: None,
            ..PENDING
        }));
        assert!(!bag_prompt_shows(&BagPromptInput {
            shot_running: true,
            ..PENDING
        }));
        for state in [
            MachineState::Espresso,
            MachineState::Steam,
            MachineState::HotWater,
            MachineState::HotWaterRinse,
        ] {
            assert!(
                !bag_prompt_shows(&BagPromptInput {
                    machine_state: Some(state),
                    ..PENDING
                }),
                "{state:?}"
            );
        }
        for state in [
            MachineState::Sleep,
            MachineState::SteamRinse,
            MachineState::Refill,
        ] {
            assert!(
                bag_prompt_shows(&BagPromptInput {
                    machine_state: Some(state),
                    ..PENDING
                }),
                "{state:?}"
            );
        }
    }

    #[test]
    fn nothing_pending_shows_nothing() {
        assert!(!bag_prompt_shows(&BagPromptInput {
            pending: false,
            ..PENDING
        }));
    }

    #[test]
    fn the_flags_are_required() {
        assert!(bag_prompt_shows_json("{}").is_err());
        assert!(bag_prompt_shows_json(r#"{"pending":true}"#).is_err());
        assert_eq!(
            bag_prompt_shows_json(r#"{"pending":true,"shotRunning":false}"#).unwrap(),
            "true"
        );
    }
}
