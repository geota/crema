//! Every pick goes through one gate (recipes-unified §3.4, Core A.4).
//!
//! A pick is a change of what Brew makes next: a profile, a bag, a grinder,
//! a recipe, or a library load of a profile. [`pick_verdict`] decides it from
//! the core's own facts, never a shell's bools:
//!
//! - **While something is being made, every pick is refused**: a shot, steam,
//!   hot water or a flush is running, or the hand-step clock is running or
//!   paused. The refusal names what to finish. A library load is refused the
//!   same way (X7).
//! - **Otherwise a pick is allowed**, and says what it does to a run that is
//!   armed or between steps:
//!
//! | Pick, with a run armed or between steps | Run effect |
//! |---|---|
//! | A recipe, a profile, or a library load of a profile | `Ended` (Partial if any step is done), with Undo |
//! | The run's own recipe | `None`: it is picked already |
//! | A bag, before the first step starts | `Resolved`: a "bean's profile" Shot step follows the new bag's link |
//! | A bag, after the first step, when a pending "bean's profile" Shot step would change profile | `Ended`, with Undo |
//! | A bag, after the first step, otherwise; a grinder | `None` |
//!
//! - **A paired remote or a headless source never ends a run that has
//!   started** (X61, X69): nobody there sees its Undo. Such a pick is refused.
//!   A run only armed doesn't refuse it.
//! - **A copy a Save made never ends one either** (#1488): the drink goes on
//!   and the copy waits in the library, also when the drink started after the
//!   Save was planned (while its name was typed, say).
//!
//! The gate decides; it writes nothing. `CremaCore::commit_pick` asks it and
//! ends the run; the shell then makes the selection, or shows the refusal's
//! message. This folds S4's
//! [`profile_load_verdict`](crate::profile_load_verdict): a library load is a
//! pick with target [`PickTarget::LibraryLoad`], and a Beans "Set active" is
//! target [`PickTarget::Bag`] with origin [`PickOrigin::BeansSetActive`].
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::recipe::{ProfileChoice, RecipeDoc, StepKind};
use crate::recipe_view::{RunPhase, StepStatus};

/// What a pick changes.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickTarget {
    Profile,
    Bag,
    Grinder,
    Recipe,
    /// The library's "Load" of a profile.
    LibraryLoad,
}

/// A headless caller.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeadlessSource {
    Mqtt,
    HomeAssistant,
    Widget,
}

/// Where a pick came from. Required, with no default: a caller can't get a
/// verdict without saying who asks.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "content", rename_all = "camelCase")]
pub enum PickOrigin {
    Picker,
    Favourite,
    MakeAgain,
    SaveAsNew,
    BeansSetActive,
    ProfilesLoad,
    /// A paired remote, by its relay token.
    Relay(String),
    Headless(HeadlessSource),
}

/// One pick. `target`, `id` and `origin` are required, and no other field is
/// accepted but `bagChangesProfile`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickRequest {
    pub target: PickTarget,
    /// The picked profile, bag, grinder or recipe id.
    pub id: String,
    pub origin: PickOrigin,
    /// For a bag pick: whether the new bag links a different profile than the
    /// bag in use. The bean library is the shell's, so it says; unknown
    /// (`None`) is read as "changes", so a run is never left on the wrong
    /// profile.
    #[serde(default)]
    pub bag_changes_profile: Option<bool>,
}

/// Why a pick is refused: what is being made.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickRefusal {
    Shot,
    Steam,
    Water,
    Flush,
    /// The hand-step clock is running or paused.
    Brew,
}

impl PickRefusal {
    /// What to finish, as the refusal says it.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::Shot => "Finish the current shot first",
            Self::Steam => "Finish steaming first",
            Self::Water => "Finish the hot water first",
            Self::Flush => "Finish flushing first",
            Self::Brew => "Finish the current brew first",
        }
    }
}

/// The actual state that refuses a pick, not a lock supplied by a shell.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickLockReason {
    Shot,
    Steam,
    Water,
    Flush,
    Brew,
}

impl PickLockReason {
    /// What to finish, as the lock's note says it.
    #[must_use]
    pub fn message(self) -> &'static str {
        PickRefusal::from(self).message()
    }
}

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

/// Why every pick is refused now, and what to finish.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickLock {
    pub reason: PickLockReason,
    pub note: String,
}

/// What an allowed pick does to the run.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "content", rename_all = "camelCase")]
pub enum RunEffect {
    /// Nothing: no run, or the pick leaves it as it is.
    None,
    /// The run ends, with Undo. `partial` when any step is done.
    Ended { partial: bool },
    /// The armed run is armed again for the next cup.
    Rearmed,
    /// The armed run resolves again: a "bean's profile" Shot step follows
    /// the new bag's link.
    Resolved,
}

/// The gate's answer.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "content", rename_all = "camelCase")]
pub enum PickVerdict {
    Refused {
        reason: PickRefusal,
        message: String,
    },
    Allowed {
        // A variant's fields aren't renamed by the enum's `rename_all`.
        #[serde(rename = "runEffect")]
        run_effect: RunEffect,
        /// The shell offers Undo (the run ended).
        #[serde(rename = "offerUndo")]
        offer_undo: bool,
    },
}

/// What the core knows of a run that is armed or between steps, for the gate.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PickRunFacts {
    /// The recipe it runs.
    pub recipe_id: String,
    /// The first step has started (or any step has a result).
    pub first_step_started: bool,
    /// Any step is done (the run would end Partial).
    pub any_step_done: bool,
    /// A Shot step not yet run picks "the bean's profile".
    pub pending_bean_profile: bool,
}

impl PickRunFacts {
    /// The facts of a run of `doc`, from its phase and its steps' statuses
    /// (in the doc's order). A finished or ended run is no run; a parked
    /// one is still selected, so a pick replaces it like an armed one.
    #[must_use]
    pub fn of(doc: &RecipeDoc, phase: RunPhase, statuses: &[StepStatus]) -> Option<Self> {
        if matches!(phase, RunPhase::Done | RunPhase::Ended) {
            return None;
        }
        let started = matches!(phase, RunPhase::Running | RunPhase::Paused)
            || statuses
                .iter()
                .any(|s| !matches!(s, StepStatus::Pending | StepStatus::Current));
        let done = statuses
            .iter()
            .any(|s| matches!(s, StepStatus::Done | StepStatus::Redone));
        let pending_bean_profile = doc.steps.iter().zip(statuses).any(|(step, s)| {
            matches!(s, StepStatus::Pending | StepStatus::Current)
                && matches!(&step.kind, StepKind::Shot(shot) if matches!(shot.profile, ProfileChoice::BeanProfile { .. }))
        });
        Some(Self {
            recipe_id: doc.id.clone(),
            first_step_started: started,
            any_step_done: done,
            pending_bean_profile,
        })
    }
}

/// Everything the gate reads, all from core state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PickFacts {
    /// What is being made now, or about to be: a start on its way counts.
    pub making: Option<PickRefusal>,
    /// The run armed or between steps, if any.
    pub run: Option<PickRunFacts>,
}

fn allowed(run_effect: RunEffect) -> PickVerdict {
    PickVerdict::Allowed {
        offer_undo: matches!(run_effect, RunEffect::Ended { .. }),
        run_effect,
    }
}

/// The gate: see the module docs.
#[must_use]
pub fn pick_verdict(request: &PickRequest, facts: &PickFacts) -> PickVerdict {
    if let Some(reason) = facts.making {
        return PickVerdict::Refused {
            reason,
            message: reason.message().to_owned(),
        };
    }
    let Some(run) = &facts.run else {
        return allowed(RunEffect::None);
    };
    let ended = RunEffect::Ended {
        partial: run.any_step_done,
    };
    let effect = match request.target {
        PickTarget::Recipe if request.id == run.recipe_id => RunEffect::None,
        PickTarget::Recipe | PickTarget::Profile | PickTarget::LibraryLoad => ended,
        PickTarget::Bag if !run.first_step_started => RunEffect::Resolved,
        PickTarget::Bag
            if run.pending_bean_profile && request.bag_changes_profile != Some(false) =>
        {
            ended
        }
        PickTarget::Bag | PickTarget::Grinder => RunEffect::None,
    };
    if request.target == PickTarget::Recipe
        && request.origin == PickOrigin::SaveAsNew
        && run.first_step_started
        && matches!(effect, RunEffect::Ended { .. })
    {
        return PickVerdict::Refused {
            reason: PickRefusal::Brew,
            message: crate::quick_save::COPY_KEEPS_RUN.to_owned(),
        };
    }
    let remote = matches!(
        request.origin,
        PickOrigin::Relay(_) | PickOrigin::Headless(_)
    );
    if remote && run.first_step_started && matches!(effect, RunEffect::Ended { .. }) {
        return PickVerdict::Refused {
            reason: PickRefusal::Brew,
            message: PickRefusal::Brew.message().to_owned(),
        };
    }
    allowed(effect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(target: PickTarget) -> PickRequest {
        PickRequest {
            target,
            id: "x".into(),
            origin: PickOrigin::Picker,
            bag_changes_profile: None,
        }
    }

    const ALL: [PickTarget; 5] = [
        PickTarget::Profile,
        PickTarget::Bag,
        PickTarget::Grinder,
        PickTarget::Recipe,
        PickTarget::LibraryLoad,
    ];

    fn run(first_step_started: bool, any_step_done: bool, pending_bean_profile: bool) -> PickFacts {
        PickFacts {
            making: None,
            run: Some(PickRunFacts {
                recipe_id: "recipe:t".into(),
                first_step_started,
                any_step_done,
                pending_bean_profile,
            }),
        }
    }

    fn effect(v: &PickVerdict) -> RunEffect {
        match v {
            PickVerdict::Allowed { run_effect, .. } => *run_effect,
            PickVerdict::Refused { .. } => panic!("refused: {v:?}"),
        }
    }

    #[test]
    fn a_saved_copy_never_ends_a_started_run() {
        let copy = PickRequest {
            origin: PickOrigin::SaveAsNew,
            ..req(PickTarget::Recipe)
        };
        assert_eq!(
            pick_verdict(&copy, &run(true, false, false)),
            PickVerdict::Refused {
                reason: PickRefusal::Brew,
                message: "This drink goes on as it was".into(),
            }
        );
        // One only armed is left for it, as by any pick.
        assert!(matches!(
            effect(&pick_verdict(&copy, &run(false, false, false))),
            RunEffect::Ended { .. }
        ));
    }

    #[test]
    fn anything_being_made_refuses_every_pick_with_what_to_finish() {
        for reason in [
            PickRefusal::Shot,
            PickRefusal::Steam,
            PickRefusal::Water,
            PickRefusal::Flush,
            PickRefusal::Brew,
        ] {
            for target in ALL {
                let facts = PickFacts {
                    making: Some(reason),
                    run: Some(PickRunFacts::default()),
                };
                assert_eq!(
                    pick_verdict(&req(target), &facts),
                    PickVerdict::Refused {
                        reason,
                        message: reason.message().to_owned()
                    },
                    "{reason:?} {target:?}"
                );
            }
        }
        assert_eq!(PickRefusal::Shot.message(), "Finish the current shot first");
        assert_eq!(PickRefusal::Brew.message(), "Finish the current brew first");
        assert_eq!(PickRefusal::Steam.message(), "Finish steaming first");
        assert_eq!(PickRefusal::Water.message(), "Finish the hot water first");
        assert_eq!(PickRefusal::Flush.message(), "Finish flushing first");
    }

    #[test]
    fn with_no_run_every_pick_is_allowed_and_changes_nothing() {
        for target in ALL {
            assert_eq!(
                pick_verdict(&req(target), &PickFacts::default()),
                PickVerdict::Allowed {
                    run_effect: RunEffect::None,
                    offer_undo: false
                }
            );
        }
    }

    #[test]
    fn a_recipe_profile_or_library_load_ends_the_run_with_undo_partial_when_a_step_is_done() {
        for target in [
            PickTarget::Recipe,
            PickTarget::Profile,
            PickTarget::LibraryLoad,
        ] {
            for done in [false, true] {
                assert_eq!(
                    pick_verdict(&req(target), &run(true, done, false)),
                    PickVerdict::Allowed {
                        run_effect: RunEffect::Ended { partial: done },
                        offer_undo: true
                    },
                    "{target:?} done={done}"
                );
            }
            // Armed, nothing started: still ended, not partial.
            assert_eq!(
                effect(&pick_verdict(&req(target), &run(false, false, true))),
                RunEffect::Ended { partial: false }
            );
        }
    }

    #[test]
    fn a_bag_resolves_before_the_first_step_and_ends_only_a_pending_bean_profile_change() {
        let bag = |changes| PickRequest {
            bag_changes_profile: changes,
            ..req(PickTarget::Bag)
        };
        // Before the first step: resolved, whatever the link.
        for changes in [None, Some(true), Some(false)] {
            assert_eq!(
                effect(&pick_verdict(&bag(changes), &run(false, false, true))),
                RunEffect::Resolved
            );
        }
        // After it, a pending "bean's profile" Shot step that would change: ended.
        assert_eq!(
            pick_verdict(&bag(Some(true)), &run(true, true, true)),
            PickVerdict::Allowed {
                run_effect: RunEffect::Ended { partial: true },
                offer_undo: true
            }
        );
        // Unknown reads as a change (fail closed).
        assert_eq!(
            effect(&pick_verdict(&bag(None), &run(true, false, true))),
            RunEffect::Ended { partial: false }
        );
        // Same profile, or no such step: nothing.
        assert_eq!(
            effect(&pick_verdict(&bag(Some(false)), &run(true, true, true))),
            RunEffect::None
        );
        assert_eq!(
            effect(&pick_verdict(&bag(Some(true)), &run(true, true, false))),
            RunEffect::None
        );
    }

    #[test]
    fn the_runs_own_recipe_changes_nothing() {
        let own = PickRequest {
            id: "recipe:t".into(),
            ..req(PickTarget::Recipe)
        };
        for (started, done) in [(false, false), (true, false), (true, true)] {
            assert_eq!(
                pick_verdict(&own, &run(started, done, false)),
                PickVerdict::Allowed {
                    run_effect: RunEffect::None,
                    offer_undo: false
                }
            );
        }
    }

    #[test]
    fn a_remote_or_headless_pick_never_ends_a_started_run_but_leaves_an_armed_one() {
        for origin in [
            PickOrigin::Relay("remote".into()),
            PickOrigin::Headless(HeadlessSource::Mqtt),
            PickOrigin::Headless(HeadlessSource::HomeAssistant),
        ] {
            let by = |target| PickRequest {
                origin: origin.clone(),
                ..req(target)
            };
            for target in [
                PickTarget::Recipe,
                PickTarget::Profile,
                PickTarget::LibraryLoad,
            ] {
                for done in [false, true] {
                    assert_eq!(
                        pick_verdict(&by(target), &run(true, done, false)),
                        PickVerdict::Refused {
                            reason: PickRefusal::Brew,
                            message: "Finish the current brew first".into()
                        },
                        "{target:?} done={done}"
                    );
                }
                assert_eq!(
                    effect(&pick_verdict(&by(target), &run(false, false, false))),
                    RunEffect::Ended { partial: false }
                );
            }
            // Only a pick that would end the run is refused.
            assert_eq!(
                effect(&pick_verdict(&by(PickTarget::Bag), &run(true, true, false))),
                RunEffect::None
            );
        }
    }

    #[test]
    fn a_grinder_never_touches_the_run() {
        for (started, done, bean) in [
            (false, false, false),
            (true, true, true),
            (true, false, true),
        ] {
            assert_eq!(
                pick_verdict(&req(PickTarget::Grinder), &run(started, done, bean)),
                PickVerdict::Allowed {
                    run_effect: RunEffect::None,
                    offer_undo: false
                }
            );
        }
    }

    #[test]
    fn run_facts_come_from_the_phase_and_the_steps() {
        use crate::recipe_view::{RunPhase as P, StepStatus as S};
        let doc = RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
            "steps": [
                {"id": "s_flush001", "group": "machine", "kind": "flush", "label": "Flush"},
                {"id": "s_shot0001", "kind": "shot", "profile": {"type": "beanProfile", "fallbackId": "p", "fallbackName": "Sample"}},
                {"id": "s_shot0002", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Sample"}}
            ]
        }))
        .unwrap();
        let facts = |phase, st: [S; 3]| PickRunFacts::of(&doc, phase, &st);
        for phase in [P::Done, P::Ended] {
            assert_eq!(facts(phase, [S::Done; 3]), None, "{phase:?}");
        }
        assert_eq!(
            facts(P::Armed, [S::Current, S::Pending, S::Pending]),
            Some(PickRunFacts {
                recipe_id: "recipe:t".into(),
                first_step_started: false,
                any_step_done: false,
                pending_bean_profile: true
            })
        );
        assert_eq!(
            facts(P::Parked, [S::Pending; 3]),
            Some(PickRunFacts {
                recipe_id: "recipe:t".into(),
                first_step_started: false,
                any_step_done: false,
                pending_bean_profile: true
            })
        );
        assert_eq!(
            facts(P::Running, [S::Current, S::Pending, S::Pending]),
            Some(PickRunFacts {
                recipe_id: "recipe:t".into(),
                first_step_started: true,
                any_step_done: false,
                pending_bean_profile: true
            })
        );
        assert_eq!(
            facts(P::Running, [S::Done, S::Current, S::Pending]),
            Some(PickRunFacts {
                recipe_id: "recipe:t".into(),
                first_step_started: true,
                any_step_done: true,
                pending_bean_profile: true
            })
        );
        // The bean's-profile shot is behind: nothing pending follows a bag.
        assert_eq!(
            facts(P::Running, [S::Skipped, S::Redone, S::Current]),
            Some(PickRunFacts {
                recipe_id: "recipe:t".into(),
                first_step_started: true,
                any_step_done: true,
                pending_bean_profile: false
            })
        );
        assert_eq!(
            facts(P::Armed, [S::Pending, S::NotRun, S::Pending])
                .map(|f| (f.first_step_started, f.pending_bean_profile)),
            Some((true, false))
        );
    }

    #[test]
    fn a_verdict_is_camel_case_on_the_wire() {
        let json = serde_json::to_value(pick_verdict(
            &req(PickTarget::Recipe),
            &run(true, true, false),
        ))
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "allowed", "content": {"runEffect": {"kind": "ended", "content": {"partial": true}}, "offerUndo": true}})
        );
    }

    #[test]
    fn a_request_names_its_origin_and_nothing_unknown() {
        let ok: PickRequest = serde_json::from_str(
            r#"{"target":"bag","id":"bean:a","origin":{"kind":"headless","content":"homeAssistant"}}"#,
        )
        .unwrap();
        assert_eq!(
            ok.origin,
            PickOrigin::Headless(HeadlessSource::HomeAssistant)
        );
        let relay: PickRequest = serde_json::from_str(
            r#"{"target":"recipe","id":"r","origin":{"kind":"relay","content":"tok"}}"#,
        )
        .unwrap();
        assert_eq!(relay.origin, PickOrigin::Relay("tok".into()));
        assert!(serde_json::from_str::<PickRequest>(r#"{"target":"bag","id":"b"}"#).is_err());
        assert!(
            serde_json::from_str::<PickRequest>(
                r#"{"target":"bag","id":"b","origin":{"kind":"picker"},"lock":false}"#
            )
            .is_err()
        );
    }
}
