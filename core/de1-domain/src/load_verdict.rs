//! Whether an action loads a profile (#607: one load-intent rule).
//!
//! "Loads" means the profile becomes the active one, which the shells push
//! to the core and on to the DE1. Two rules, both read by every shell, so no
//! entry point picks its own default:
//!
//! - [`profile_load_verdict`]: an explicit load (Profiles "Load", History
//!   "Load profile only", a library "Load now") goes ahead, or is refused
//!   with the pick lock's note while a shot or a guided brew runs, the same
//!   as Brew's picker and the hub's answer to a remote (#650).
//! - [`save_load_plan`]: whether a save loads what it saved, from where it
//!   was saved (#646) and the same lock (#611). A save from Brew or Quick
//!   Controls loads unless the lock holds it back; a save from the library
//!   never loads and offers "Load now"; an import never loads.
//!
//! The origin and the lock's facts are required fields: a caller can't get
//! "load" by leaving them out. The shells keep the wording around the note
//! ("Saved · Load now") and the store writes.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::brew_selection::{BrewPickLockInput, brew_pick_lock};

/// Where a save came from.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveOrigin {
    /// The profile editor opened from Brew (its Edit).
    Brew,
    /// Quick Controls' Save that writes a copy ("Save as new…", or Save on a
    /// built-in).
    QuickControls,
    /// The Profiles library: New, Duplicate, or an edit opened there.
    Library,
    /// An import (a file, a link, a backup).
    Import,
}

/// [`save_load_plan`]'s input. Both fields are required, and no other is
/// accepted (#692).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveLoadInput {
    pub origin: SaveOrigin,
    /// What runs now, as [`brew_pick_lock`] reads it.
    pub lock: BrewPickLockInput,
}

/// What a save does about loading what it saved.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveLoadPlan {
    /// Make the saved profile the active one.
    pub load: bool,
    /// The message offers "Load now" (it runs [`profile_load_verdict`]).
    pub offer_load_now: bool,
    /// The lock's note when the lock held the load back, for the message;
    /// else `None`.
    pub note: Option<String>,
}

/// Whether a save loads what it saved (#646, #611): see the module docs.
#[must_use]
pub fn save_load_plan(input: SaveLoadInput) -> SaveLoadPlan {
    match input.origin {
        SaveOrigin::Brew | SaveOrigin::QuickControls => {
            let verdict = profile_load_verdict(input.lock);
            SaveLoadPlan {
                load: verdict.load,
                offer_load_now: !verdict.load,
                note: verdict.message,
            }
        }
        SaveOrigin::Library => SaveLoadPlan {
            load: false,
            offer_load_now: true,
            note: None,
        },
        SaveOrigin::Import => SaveLoadPlan::default(),
    }
}

/// JSON-bridged [`save_load_plan`]: a [`SaveLoadInput`] JSON in, a
/// [`SaveLoadPlan`] JSON out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// without `origin` or `lock`.
pub fn save_load_plan_json(input_json: &str) -> Result<String, String> {
    let input: SaveLoadInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&save_load_plan(input)).map_err(|e| e.to_string())
}

/// [`profile_load_verdict`]'s input. `lock` is required, and no other field
/// is accepted (#692).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileLoadInput {
    /// What runs now, as [`brew_pick_lock`] reads it.
    pub lock: BrewPickLockInput,
}

/// Whether an explicit profile load goes ahead.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLoadVerdict {
    /// Load it.
    pub load: bool,
    /// Why not (the lock's note), when refused; else `None`.
    pub message: Option<String>,
}

/// Whether a profile load from any screen goes ahead (#650): refused with the
/// pick lock's note while the lock holds the profile rows (a shot, or a
/// guided brew on this device), as Brew's picker is. Any lock refuses, since
/// every lock disables the profile rows.
#[must_use]
pub fn profile_load_verdict(lock: BrewPickLockInput) -> ProfileLoadVerdict {
    match brew_pick_lock(lock) {
        Some(lock) => ProfileLoadVerdict {
            load: false,
            message: Some(lock.note),
        },
        None => ProfileLoadVerdict {
            load: true,
            message: None,
        },
    }
}

/// JSON-bridged [`profile_load_verdict`]: a [`ProfileLoadInput`] JSON in, a
/// [`ProfileLoadVerdict`] JSON out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// without `lock`.
pub fn profile_load_verdict_json(input_json: &str) -> Result<String, String> {
    let input: ProfileLoadInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&profile_load_verdict(input.lock)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brew_selection::{LOCK_NOTE_BREW, LOCK_NOTE_SHOT};

    const IDLE: BrewPickLockInput = BrewPickLockInput {
        shot_running: false,
        guided_brew_running: false,
    };
    const SHOT: BrewPickLockInput = BrewPickLockInput {
        shot_running: true,
        guided_brew_running: false,
    };
    const BREW: BrewPickLockInput = BrewPickLockInput {
        shot_running: false,
        guided_brew_running: true,
    };
    const BOTH: BrewPickLockInput = BrewPickLockInput {
        shot_running: true,
        guided_brew_running: true,
    };

    fn plan(origin: SaveOrigin, lock: BrewPickLockInput) -> SaveLoadPlan {
        save_load_plan(SaveLoadInput { origin, lock })
    }

    #[test]
    fn a_load_is_refused_under_every_lock_with_its_note() {
        assert_eq!(
            profile_load_verdict(IDLE),
            ProfileLoadVerdict {
                load: true,
                message: None
            }
        );
        for (lock, note) in [
            (SHOT, LOCK_NOTE_SHOT),
            (BREW, LOCK_NOTE_BREW),
            (BOTH, LOCK_NOTE_BREW),
        ] {
            assert_eq!(
                profile_load_verdict(lock),
                ProfileLoadVerdict {
                    load: false,
                    message: Some(note.to_owned())
                },
                "{lock:?}"
            );
        }
    }

    #[test]
    fn every_origin_by_every_lock() {
        for lock in [IDLE, SHOT, BREW, BOTH] {
            let locked = lock != IDLE;
            let note = brew_pick_lock(lock).map(|l| l.note);
            for origin in [SaveOrigin::Brew, SaveOrigin::QuickControls] {
                assert_eq!(
                    plan(origin, lock),
                    SaveLoadPlan {
                        load: !locked,
                        offer_load_now: locked,
                        note: note.clone(),
                    },
                    "{origin:?} {lock:?}"
                );
            }
            assert_eq!(
                plan(SaveOrigin::Library, lock),
                SaveLoadPlan {
                    load: false,
                    offer_load_now: true,
                    note: None
                },
                "library {lock:?}"
            );
            assert_eq!(
                plan(SaveOrigin::Import, lock),
                SaveLoadPlan::default(),
                "import {lock:?}"
            );
        }
    }

    #[test]
    fn the_origin_and_the_lock_are_required() {
        assert!(save_load_plan_json(r#"{"lock":{}}"#).is_err());
        assert!(save_load_plan_json(r#"{"origin":"brew"}"#).is_err());
        assert!(profile_load_verdict_json("{}").is_err());
        assert_eq!(
            save_load_plan_json(
                r#"{"origin":"brew","lock":{"shotRunning":true,"guidedBrewRunning":false}}"#
            )
            .unwrap(),
            r#"{"load":false,"offerLoadNow":true,"note":"Finish the current shot first"}"#
        );
    }

    /// #692: a lock missing a field, or with one this build doesn't know (a
    /// misspelling), is an error, never "idle", so a verdict never says
    /// load because a field went missing. The same for the inputs around it.
    #[test]
    fn a_missing_or_unknown_field_is_an_error_not_load() {
        for lock in [
            r#"{}"#,
            r#"{"shotRunning":true}"#,
            r#"{"guidedBrewRunning":true}"#,
            r#"{"shotRunning":false,"guidedBrewRuning":true}"#,
            r#"{"shotRunning":false,"guidedBrewRunning":false,"shot":true}"#,
        ] {
            assert!(
                profile_load_verdict_json(&format!(r#"{{"lock":{lock}}}"#)).is_err(),
                "profile load with {lock}"
            );
            assert!(
                save_load_plan_json(&format!(r#"{{"origin":"brew","lock":{lock}}}"#)).is_err(),
                "save with {lock}"
            );
            assert!(
                crate::brew_selection::brew_pick_lock_json(lock).is_err(),
                "pick lock with {lock}"
            );
        }
        let idle = r#"{"shotRunning":false,"guidedBrewRunning":false}"#;
        assert!(profile_load_verdict_json(&format!(r#"{{"lock":{idle},"extra":1}}"#)).is_err());
        assert!(
            save_load_plan_json(&format!(r#"{{"origin":"brew","lock":{idle},"extra":1}}"#))
                .is_err()
        );
        assert_eq!(
            profile_load_verdict_json(&format!(r#"{{"lock":{idle}}}"#)).unwrap(),
            r#"{"load":true,"message":null}"#
        );
    }
}
