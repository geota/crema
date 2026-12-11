//! [`CremaCore::pick`]: the pick gate (recipes-unified §3.4) over the core's
//! own state. The rule is [`de1_domain::recipe_pick::pick_verdict`]; this
//! reads its facts from the core, never from the caller: the lock from
//! [`CremaCore::pick_lock`], the run from the session's recipe run.
//!
//! The gate decides and writes nothing. The shells apply an allowed pick as
//! they do today and show a refusal's message.
use de1_domain::recipe_pick::{
    PickFacts, PickRefusal, PickRequest, PickRunFacts, PickVerdict, pick_verdict,
};

use crate::CremaCore;
use crate::recipe_session::PickLockReason;

impl From<PickLockReason> for PickRefusal {
    fn from(reason: PickLockReason) -> Self {
        match reason {
            PickLockReason::Shot => Self::Shot,
            PickLockReason::Steam => Self::Steam,
            PickLockReason::Water => Self::Water,
            PickLockReason::Flush => Self::Flush,
            PickLockReason::Brew => Self::Brew,
        }
    }
}

impl CremaCore {
    /// What the gate reads now.
    #[must_use]
    pub fn pick_facts(&self) -> PickFacts {
        let run = self.user_session.recipe_run.as_ref().and_then(|run| {
            let view = run.view(self.recipe_now(self.clock));
            let statuses: Vec<_> = view.steps.iter().map(|s| s.status).collect();
            PickRunFacts::of(run.doc(), view.phase, &statuses)
        });
        PickFacts {
            making: self.pick_lock().map(|lock| lock.reason.into()),
            run,
        }
    }

    /// Every pick's gate: refused while something is being made, else
    /// allowed with what it does to the run (§3.4).
    #[must_use]
    pub fn pick(&self, request: &PickRequest) -> PickVerdict {
        pick_verdict(request, &self.pick_facts())
    }

    /// [`Self::pick`] over JSON: a [`PickRequest`] in, a [`PickVerdict`] out.
    ///
    /// # Errors
    /// The JSON parse error string on a malformed request, including one
    /// without `origin`.
    pub fn pick_json(&self, request_json: &str) -> Result<String, String> {
        let request: PickRequest = serde_json::from_str(request_json).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.pick(&request)).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::recipe_pick::{PickOrigin, PickTarget, RunEffect};

    use super::*;

    const RECIPE: &str = r#"{
        "id": "recipe:test", "name": "Test Pour", "method": "pourover",
        "doseG": 15, "waterG": 250,
        "steps": [{"kind": "pour", "targetWaterG": 250, "advance": "manual"},
                  {"kind": "wait", "durationS": 30}],
        "favourite": false, "createdAt": 0, "updatedAt": 0
    }"#;

    fn pick(core: &CremaCore, target: PickTarget) -> PickVerdict {
        core.pick(&PickRequest {
            target,
            id: "x".into(),
            origin: PickOrigin::Picker,
            bag_changes_profile: None,
        })
    }

    #[test]
    fn the_gate_reads_the_cores_run_and_lock() {
        let mut core = CremaCore::new();
        assert_eq!(
            pick(&core, PickTarget::Recipe),
            PickVerdict::Allowed {
                run_effect: RunEffect::None,
                offer_undo: false
            }
        );
        core.brew_session_arm(RECIPE, false);
        // Armed: allowed; a recipe pick ends it, a bag resolves it.
        assert_eq!(
            pick(&core, PickTarget::Recipe),
            PickVerdict::Allowed {
                run_effect: RunEffect::Ended { partial: false },
                offer_undo: true
            }
        );
        assert_eq!(
            pick(&core, PickTarget::Bag),
            PickVerdict::Allowed {
                run_effect: RunEffect::Resolved,
                offer_undo: false
            }
        );
        // The hand clock running: every pick refused.
        core.set_wall_clock(0, 100_000);
        core.brew_session_begin(1_000);
        for target in [
            PickTarget::Recipe,
            PickTarget::LibraryLoad,
            PickTarget::Grinder,
            PickTarget::Bag,
        ] {
            assert_eq!(
                core.pick_json(&format!(
                    r#"{{"target":{},"id":"x","origin":{{"kind":"beansSetActive"}}}}"#,
                    serde_json::to_string(&target).unwrap()
                ))
                .unwrap(),
                r#"{"kind":"refused","content":{"reason":"brew","message":"Finish the current brew first"}}"#
            );
        }
        core.brew_session_cancel();
        assert_eq!(core.pick_facts(), PickFacts::default());
    }

    #[test]
    fn a_running_shot_refuses_a_library_load() {
        let mut core = CremaCore::new();
        core.on_notification(crate::Source::De1State, &[4, 5], 1_000);
        assert_eq!(
            pick(&core, PickTarget::LibraryLoad),
            PickVerdict::Refused {
                reason: PickRefusal::Shot,
                message: "Finish the current shot first".into()
            }
        );
        assert!(
            core.pick_json(r#"{"target":"profile","id":"p"}"#).is_err(),
            "origin is required"
        );
    }
}
