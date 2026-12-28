//! The core-applied Shot prepare (`recipes-unified.md` §3.6, M3, M10).
//!
//! The run freezes the profile each Shot step runs at arm (§3.5). When a
//! Shot step becomes the one the next shot counts for
//! ([`RecipeRun::pending_shot`]), the core prepares it: the desired profile
//! becomes the step's **layered body**, its frozen profile with the step's
//! values applied ([`ShotStep::cup_changes`], `effective_crema_profile`),
//! and [`Event::StoreSelection`] tells the shell to store the profile key.
//! The profile sync uploads it as for any desired change.
//!
//! - **One owned layer.** The cup stack is: the saved profile, then the
//!   recipe step, then the shell's Quick Controls and this cup's one-offs
//!   (settings-layering §2.1). Because the step's values are in the body,
//!   everything above resolves through them: a one-off is normalised
//!   against the step's value, not the saved profile's; `resolved_cup`
//!   shows the step's; and a grams or ratio target above replaces the
//!   step's target whole, never field by field. The layer has one owner
//!   record, [`PreparedShot`] (the step and its profile id), kept in the
//!   session snapshot. Every arm, end and unprepare takes the layer off
//!   through it, re-adopting the saved profile: the last body the shell sent
//!   for it (an edit saved meanwhile), else the frozen one.
//! - **One-offs belong to their step.** When the prepared step changes,
//!   even on the same profile id, this cup's one-offs end (§2.14).
//! - **The frozen body is pinned.** While a step is prepared, a desired
//!   change carrying its profile id (the shell's resend, a library edit, the
//!   cup's own refresh) adopts the layered body, never the body it carries.
//! - **Only a pick leaves the recipe** ([`CremaCore::commit_pick`], X69), or
//!   its End. The pick ends or disarms the run before the shell sends the
//!   profile. So another profile, or none, sent while the run still holds a
//!   step's is an older one of the shell's: the connect push, a relaunch, a
//!   start, a deleted profile. The step's body stays, and
//!   [`Event::StoreSelection`] says so again ([`recipe_held_profile`]
//!   (CremaCore::recipe_held_profile), #1396). A parked run holds nothing.
//! - **Until it starts, a run follows Brew** (#1488). "The bean's profile" and
//!   a built-in drink's Shot are the bag's linked profile, else Brew's: while
//!   the run is only armed, for the next cup and after a restart too, a change
//!   the shell sends with the pick replaces the frozen profile
//!   ([`CremaCore::recipe_follow_picked`]), and is prepared as any other:
//!   another profile, the same one edited, or none ("No profile", no start).
//!   A start brings them too ([`StartProfiles`]), so it never runs an older
//!   pick's. From the first accepted start it stays.
//! - **Nothing is uploaded unattended (M10).** A step is prepared once. A
//!   resume restores the owner record from the snapshot (a step whose shot
//!   is done included) and puts the layered body back as state alone: the
//!   upload waits for a changed profile or a start.
use super::*;
use de1_domain::{BrewDefaults, CremaProfile, CupInputs, RecipeShotPreview, StoredBrewSelection};

/// The owner record of the recipe step layer: the Shot step prepared on the
/// DE1, and the profile id it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreparedShot {
    pub(crate) step_id: String,
    pub(crate) profile_id: String,
}

/// The recipe picked on Brew, with the profile an arm would give each of its
/// Shot steps now, by step id: a step missing has none to use. `None`: the
/// shell hasn't said, or the run has newer ones.
#[derive(Debug, Clone)]
pub(crate) struct PickedRecipe {
    pub(crate) doc: RecipeDoc,
    pub(crate) shot_profiles: Option<BTreeMap<String, CremaProfile>>,
}

/// What the shell's selection gives the Shot steps of recipe `recipe_id` as a
/// start is tapped, as [`CremaCore::set_picked_recipe_json`] takes them. The
/// pick itself may still be on its way to the core.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StartProfiles {
    recipe_id: String,
    shot_profiles: BTreeMap<String, CremaProfile>,
}

/// How long a run that follows Brew waits for the shell's word on a profile
/// the shell shows and the run doesn't hold: the bag's comes with the pick.
const FOLLOW_WAIT: Duration = Duration::from_secs(1);

/// Each profile's id and name, by step id.
pub(super) fn profile_names(
    profiles: &BTreeMap<String, CremaProfile>,
) -> BTreeMap<String, (String, String)> {
    let named =
        |(step, p): (&String, &CremaProfile)| (step.clone(), (p.id.clone(), p.name.clone()));
    profiles.iter().map(named).collect()
}

/// Whether `doc`'s Shot step `step` runs the bag's linked profile, else
/// Brew's: it is "the bean's profile", or a built-in drink's.
pub(super) fn takes_brews_profile(doc: &RecipeDoc, step: &de1_domain::ShotStep) -> bool {
    matches!(step.profile, ProfileChoice::BeanProfile { .. })
        || de1_domain::is_builtin_drink(&doc.id)
}

/// Every frozen profile is for a Shot step of `doc`, and the one it names.
pub(super) fn check_shot_profiles(
    doc: &RecipeDoc,
    profiles: &BTreeMap<String, CremaProfile>,
) -> Result<(), String> {
    for (step_id, profile) in profiles {
        let Some(StepKind::Shot(shot)) =
            doc.steps.iter().find(|s| &s.id == step_id).map(|s| &s.kind)
        else {
            return Err("A profile for no Shot step of this recipe".into());
        };
        if let ProfileChoice::Profile { id, .. } = &shot.profile
            && *id != profile.id
        {
            return Err("A Shot step's profile is not the one it names".into());
        }
    }
    Ok(())
}

/// Shot step `step_id` of `doc`'s layered body: its profile in `profiles`
/// with the step's values applied.
pub(super) fn step_profile(
    doc: &RecipeDoc,
    profiles: &BTreeMap<String, CremaProfile>,
    step_id: &str,
) -> Option<CremaProfile> {
    let StepKind::Shot(step) = &doc.steps.iter().find(|s| s.id == step_id)?.kind else {
        return None;
    };
    let body = profiles.get(step_id)?;
    Some(de1_domain::effective_crema_profile(
        body,
        &step.cup_changes(body),
    ))
}

/// [`CremaCore::recipe_shot_preview`]'s request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotPreviewRequest {
    /// The recipe on the ready card.
    pub doc: Value,
    /// The profile of each of its Shot steps by step id, as an arm takes
    /// them. Not read while the recipe is armed.
    #[serde(default)]
    pub shot_profiles: BTreeMap<String, CremaProfile>,
    /// The app's brew defaults, as [`CremaCore::resolved_cup`] takes them.
    pub defaults: BrewDefaults,
}

impl CremaCore {
    /// The attributed run, while it is selected: armed, in progress, parked
    /// or on its Done card; not ended, and not waiting for its close.
    pub(crate) fn recipe_selected_run(&self) -> Option<&RecipeRun> {
        self.user_session.recipe_run.as_ref().filter(|run| {
            self.user_session.recipe_attribution
                && run.phase() != RunPhase::Ended
                && !self.recipe_close_waits()
        })
    }

    /// Whether the run's Shot step `step` still follows Brew: it is "the
    /// bean's profile" or a built-in drink's, and the run hasn't started
    /// (armed, or parked by the DE1's sleep).
    pub(crate) fn recipe_shot_follows(&self, step: &de1_domain::ShotStep) -> bool {
        self.recipe_selected_run().is_some_and(|run| {
            matches!(run.phase(), RunPhase::Armed | RunPhase::Parked)
                && takes_brews_profile(run.doc(), step)
        })
    }

    /// The run takes the profiles the picked recipe's Shot steps have now,
    /// where it follows them, an edited body too. A step with none to use is
    /// left without. Not while anything runs or starts on the DE1: the next
    /// drive does it then. State alone; what the DE1 hears follows on the
    /// drive.
    pub(super) fn recipe_follow_picked(&mut self) {
        let (Some(picked), Some(run)) = (&self.recipe_picked, self.recipe_selected_run()) else {
            return;
        };
        if self.read_only || picked.doc.id != run.doc().id {
            return;
        }
        let Some(to) = &picked.shot_profiles else {
            return;
        };
        let changed = self.recipe_follow_changes(run, to);
        self.recipe_follow(changed);
    }

    /// A start came with what the shell's selection gives the run now: it is
    /// the newest word, so the run follows it before the start is judged.
    pub(crate) fn recipe_follow_start(&mut self, now: StartProfiles) {
        let Some(run) = self.recipe_selected_run().filter(|_| !self.read_only) else {
            return;
        };
        if run.doc().id != now.recipe_id {
            return;
        }
        let changed = self.recipe_follow_changes(run, &now.shot_profiles);
        if let Some(picked) = &mut self.recipe_picked
            && picked.doc.id == now.recipe_id
        {
            self.picked_shot = Self::picked_shot_of(&picked.doc, &now.shot_profiles);
            picked.shot_profiles = Some(now.shot_profiles);
        }
        self.recipe_follow(changed);
    }

    /// The Shot steps of `run` that follow Brew and have another profile, or
    /// another body of it, in `to` than their frozen one; `None` for a step
    /// with none there.
    fn recipe_follow_changes(
        &self,
        run: &RecipeRun,
        to: &BTreeMap<String, CremaProfile>,
    ) -> BTreeMap<String, Option<CremaProfile>> {
        let frozen = &self.user_session.recipe_shot_profiles;
        let steps = run.doc().steps.iter();
        steps
            .filter_map(|step| {
                let StepKind::Shot(shot) = &step.kind else {
                    return None;
                };
                let to = to.get(&step.id);
                (to != frozen.get(&step.id) && self.recipe_shot_follows(shot))
                    .then(|| (step.id.clone(), to.cloned()))
            })
            .collect()
    }

    fn recipe_follow(&mut self, changed: BTreeMap<String, Option<CremaProfile>>) {
        if changed.is_empty() || self.pick_facts().making.is_some() {
            return;
        }
        let mut profiles = self.user_session.recipe_shot_profiles.clone();
        let mut names = BTreeMap::new();
        let mut other = false;
        for (step, to) in changed {
            other |= profiles.get(&step).map(|p| &p.id) != to.as_ref().map(|p| &p.id);
            let name = match &to {
                Some(p) => (p.id.clone(), p.name.clone()),
                None => de1_domain::no_profile(),
            };
            names.insert(step.clone(), name);
            match to {
                Some(p) => profiles.insert(step, p),
                None => profiles.remove(&step),
            };
        }
        if let Some(run) = self.user_session.recipe_run.following() {
            run.name_shot_profiles(&names);
            if other {
                run.forget_done_cup();
            }
        }
        if self.profile_sync.is_quiet() {
            // Nobody has acted since the resume (M10): as it puts back its own.
            self.set_recipe_shot_profiles(profiles);
            self.recipe_resumed_prepared(None);
        } else {
            self.recipe_took_profiles(profiles);
        }
    }

    /// `profiles` are the ones the run's Shot steps run from now on, and this
    /// cup's values for its Shot (#1494) go by the new one.
    pub(super) fn set_recipe_shot_profiles(&mut self, profiles: BTreeMap<String, CremaProfile>) {
        self.user_session.recipe_shot_profiles = profiles;
        self.settle_recipe_cup();
    }

    /// The shell sent the picked recipe as it is now: the run follows it, and
    /// what changed is prepared at once.
    pub(super) fn recipe_picked_changed(&mut self, out: &mut CoreOutput) {
        self.recipe_follow_picked();
        if self.user_session.recipe_other_shown.take().is_some() {
            self.user_session.recipe_selection_due = true;
        }
        self.drive_recipe_prepare(out);
        self.emit_wake(out);
    }

    /// Step `step_id`'s layered body: its frozen profile with the step's
    /// values applied. `None` for a step with no frozen profile.
    pub(super) fn recipe_step_profile(&self, step_id: &str) -> Option<CremaProfile> {
        let run = self.user_session.recipe_run.as_ref()?;
        step_profile(run.doc(), &self.user_session.recipe_shot_profiles, step_id)
    }

    /// What the next Shot step of the recipe `request.doc` would start with
    /// now, for the ready card's preview: armed or in progress, the run's own
    /// frozen profile and this cup; only picked, what an arm would freeze
    /// from `request.shot_profiles`. A pure read.
    ///
    /// `None` when no Shot step is left, or its profile isn't known: its
    /// Start is refused too. Always `None` on a mirror, which has neither the
    /// hub's frozen profile nor its cup: it draws no curve.
    ///
    /// # Errors
    /// A recipe that needs a newer Crema, or profiles that aren't its steps'.
    pub fn recipe_shot_preview(
        &self,
        request: ShotPreviewRequest,
    ) -> Result<Option<RecipeShotPreview>, String> {
        let doc = RecipeDoc::from_value(request.doc).map_err(|e| e.to_string())?;
        if self.read_only {
            return Ok(None);
        }
        let own = self.recipe_selected_run().filter(|run| {
            run.doc().id == doc.id
                && matches!(
                    run.phase(),
                    RunPhase::Armed | RunPhase::Running | RunPhase::Paused
                )
        });
        if let Some(run) = own {
            let profiles = &self.user_session.recipe_shot_profiles;
            return Ok(self.shot_preview(run, profiles, &request.defaults));
        }
        check_shot_profiles(&doc, &request.shot_profiles)?;
        let run = RecipeRun::arm(
            doc,
            RunArm::default(),
            String::new(),
            self.recipe_now(self.clock),
        );
        Ok(self.shot_preview(&run, &request.shot_profiles, &request.defaults))
    }

    /// [`Self::recipe_shot_preview`] over JSON: `{ doc, shotProfiles?,
    /// defaults }` in, a [`RecipeShotPreview`] or `null` out.
    ///
    /// # Errors
    /// As [`Self::recipe_shot_preview`], or malformed input.
    pub fn recipe_shot_preview_json(&self, request: &str) -> Result<String, String> {
        let request = serde_json::from_str(request).map_err(|e| e.to_string())?;
        serde_json::to_string(&self.recipe_shot_preview(request)?).map_err(|e| e.to_string())
    }

    fn shot_preview(
        &self,
        run: &RecipeRun,
        profiles: &BTreeMap<String, CremaProfile>,
        defaults: &BrewDefaults,
    ) -> Option<RecipeShotPreview> {
        let step_id = run.pending_shot()?.step_id;
        let session = &self.user_session;
        if let Some(shot) = self
            .effective_shot()
            .filter(|s| s.is(&run.doc().id, &step_id))
        {
            return Some(RecipeShotPreview {
                step_id,
                profile: de1_domain::effective_crema_profile(
                    &shot.scope.body,
                    &shot.changes(&session.shell_qc),
                ),
                cup: shot.resolved(defaults),
            });
        }
        let body = step_profile(run.doc(), profiles, &step_id)?;
        let armed = session.recipe_run.as_ref().map(RecipeRun::run_id);
        let prepared = armed == Some(run.run_id())
            && session
                .recipe_prepared
                .as_ref()
                .is_some_and(|p| p.step_id == step_id);
        let saved = run.saved_shot(&step_id).unwrap_or_default();
        let mut inputs = if prepared {
            self.cup_inputs(Some(body.clone()), defaults)
        } else {
            // Its prepare ends the one-offs (§2.14) and keeps the weigh.
            CupInputs {
                changes: CupChanges::default(),
                dose_typed_seq: None,
                dose_reading: session
                    .cup
                    .dose_reading
                    .filter(|r| saved.dose_seq < Some(r.seq)),
                profile: Some(de1_domain::effective_crema_profile(&body, &saved.changes)),
                defaults: *defaults,
            }
        };
        if self.brew_takes_cup_dose(run) {
            // The cup's dose is the hand brew's: the shot won't run it.
            inputs.changes.dose = None;
            inputs.dose_typed_seq = None;
            inputs.dose_reading = None;
        }
        // As its Start does: all the changes at once, over the step's body.
        let changes = crate::cup::shot_changes(
            &inputs.changes,
            inputs.dose_typed_seq,
            &saved,
            inputs.dose_reading.as_ref(),
            &session.shell_qc,
        );
        Some(RecipeShotPreview {
            step_id,
            profile: de1_domain::effective_crema_profile(&body, &changes),
            cup: de1_domain::resolve_cup(&inputs),
        })
    }

    /// What the prepared Shot step's shot runs to, grams: the desired
    /// profile's target. While the hand brew's weigh waits for the brew, the
    /// cup holds it as its dose, and the shot won't run it.
    fn recipe_shot_yield(&self) -> Option<f32> {
        if !self.brew_waits_on_cup_dose() {
            return self.desired_target_yield();
        }
        let (profile, qc) = self.profile_sync.desired_profile()?;
        let qc = CupChanges { dose: None, ..*qc };
        crate::target_yield(profile, &qc, None)
    }

    /// The target the running shot stops at now, given to the run, whose step
    /// keeps the last one: called at the shot's start, and on every change of
    /// the desired profile, which a yield changed for this cup is.
    pub(crate) fn recipe_note_shot_target(&mut self) {
        if self.recipe_shot_claim.is_none() || self.shot_started.is_none() {
            return;
        }
        let g = self.effective_target_weight().unwrap_or(0.0);
        let held = self
            .user_session
            .recipe_run
            .as_ref()
            .and_then(RecipeRun::shot_target_g);
        if held.is_none() {
            // Its dose is the one it began with, whatever is typed since.
            let dose = self.recipe_shot_dose();
            let made = self.recipe_shot_begins();
            self.change_recipe_run(|run| run.set_shot_made(dose, made));
        }
        if held != Some(g) {
            self.change_recipe_run(|run| run.set_shot_target(g));
        }
    }

    /// The dose this cup gives the prepared Shot step, grams; `None` = the
    /// step's own. A weigh the hand brew is still to take is no shot's.
    fn recipe_shot_dose(&self) -> Option<f32> {
        let (profile, qc) = self.profile_sync.desired_profile()?;
        if let Some(shot) = self.effective_shot_prepared(Some(&profile.id)) {
            return shot.changes(&self.user_session.shell_qc).dose;
        }
        qc.dose.filter(|_| !self.brew_waits_on_cup_dose())
    }

    /// The one Shot of `run`'s recipe, as this cup has it.
    fn effective_shot_of(&self, run: &RecipeRun) -> Option<EffectiveShot> {
        self.effective_shot()
            .filter(|s| s.scope.recipe_id == run.doc().id)
    }

    /// That, while the DE1 is to hold it: prepared, on `profile_id`.
    pub(crate) fn effective_shot_prepared(
        &self,
        profile_id: Option<&str>,
    ) -> Option<EffectiveShot> {
        let session = &self.user_session;
        let prepared = (session.recipe_prepared.as_ref())
            .filter(|p| Some(p.profile_id.as_str()) == profile_id)?;
        self.effective_shot_of(session.recipe_run.as_ref()?)
            .filter(|s| s.in_run() && s.scope.step_id == prepared.step_id)
    }

    /// The dose this cup gives each Shot step, by step id, where it isn't the
    /// step's own.
    pub(crate) fn recipe_shot_doses(&self) -> BTreeMap<String, f32> {
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return BTreeMap::new();
        };
        if let Some(shot) = self.effective_shot_of(run) {
            let dose = shot.changes(&self.user_session.shell_qc).dose;
            return dose.map(|g| (shot.scope.step_id, g)).into_iter().collect();
        }
        let prepared = self.user_session.recipe_prepared.as_ref();
        (run.doc().steps.iter())
            .filter(|s| matches!(s.kind, StepKind::Shot(_)))
            .filter_map(|s| {
                let g = if prepared.is_some_and(|p| p.step_id == s.id) {
                    self.recipe_shot_dose()
                } else {
                    run.saved_shot(&s.id).unwrap_or_default().changes.dose
                };
                Some((s.id.clone(), g?))
            })
            .collect()
    }

    /// What each Shot step would run to: a recipe's one Shot as this cup has
    /// it, else the desired profile's target for the prepared step and the
    /// step's own body's for the others. The run reads it for the steps still
    /// to do, and those whose shot left no target.
    pub(crate) fn recipe_shot_previews(&self) -> BTreeMap<String, f32> {
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return BTreeMap::new();
        };
        if let Some(shot) = self.effective_shot_of(run) {
            let changes = shot.changes(&self.user_session.shell_qc);
            return crate::target_yield(&shot.scope.body, &changes, None)
                .map(|g| (shot.scope.step_id, g))
                .into_iter()
                .collect();
        }
        let prepared = self.user_session.recipe_prepared.as_ref();
        run.doc()
            .steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::Shot(_)))
            .filter_map(|s| {
                let body = self
                    .recipe_step_profile(&s.id)
                    .filter(|_| prepared.is_none_or(|p| p.step_id != s.id));
                // A step with no frozen profile runs what the DE1 holds.
                let g = match body {
                    Some(body) => {
                        let changes = run.saved_shot(&s.id).unwrap_or_default().changes;
                        crate::target_yield(&body, &changes, None)
                    }
                    None => self.recipe_shot_yield(),
                }?;
                Some((s.id.clone(), g))
            })
            .collect()
    }

    /// `profile` as a desired change adopts it: the prepared step's layered
    /// body when it carries the step's profile id (the pin), else itself.
    pub(crate) fn recipe_pinned(&self, profile: &CremaProfile) -> CremaProfile {
        self.user_session
            .recipe_prepared
            .as_ref()
            .filter(|p| p.profile_id == profile.id)
            .and_then(|p| self.recipe_step_profile(&p.step_id))
            .unwrap_or_else(|| profile.clone())
    }

    /// The body of the profile the recipe holds: the prepared step's, while
    /// its run is armed or in progress, on the device that runs it.
    pub(crate) fn recipe_held_profile(&self) -> Option<CremaProfile> {
        let run = self.recipe_selected_run().filter(|_| !self.read_only)?;
        let holds = matches!(
            run.phase(),
            RunPhase::Armed | RunPhase::Running | RunPhase::Paused
        );
        let prepared = self.user_session.recipe_prepared.as_ref();
        prepared
            .filter(|_| holds)
            .and_then(|p| self.recipe_step_profile(&p.step_id))
    }

    /// The effective profile the next shot on `profile` runs: the pending
    /// Shot step's layered body, else the one the recipe holds, else
    /// `profile`. Every start check reads it (the missing-scale warning,
    /// Require Scale), as the start's adopt does. A start before the tick
    /// that prepares the pending step runs its body all the same.
    pub(crate) fn next_shot_profile(&self, profile: &CremaProfile) -> CremaProfile {
        self.recipe_selected_run()
            .and_then(RecipeRun::pending_shot)
            .and_then(|pending| self.recipe_step_profile(&pending.step_id))
            .or_else(|| self.recipe_held_profile())
            .unwrap_or_else(|| self.recipe_pinned(profile))
    }

    /// The next shot on `profile` with `shell`'s Quick Controls: what it runs
    /// and this cup's changes on it, for every check of a start. The pending
    /// step's own, whether a tick has prepared it yet or not.
    pub(crate) fn next_shot(
        &self,
        profile: &CremaProfile,
        shell: &CupChanges,
    ) -> (CremaProfile, CupChanges) {
        let pending = (self.recipe_selected_run()).and_then(RecipeRun::pending_shot);
        if let Some(shot) = self.effective_shot().filter(|s| {
            s.in_run() && pending.is_some_and(|pending| pending.step_id == s.scope.step_id)
        }) {
            let changes = shot.changes(shell);
            return (shot.scope.body, changes);
        }
        let profile = self.next_shot_profile(profile);
        let changes = self.cup_qc_over(Some(&profile), shell);
        (profile, changes)
    }

    /// What a sent `profile` makes the desired one: what the recipe holds,
    /// whatever was sent (see the module docs), else `profile`. `saved`, the
    /// body the shell sent for the step's own, is kept for when the layer
    /// comes off.
    pub(crate) fn recipe_desired(
        &mut self,
        profile: Option<&CremaProfile>,
        saved: Option<&CremaProfile>,
    ) -> Option<CremaProfile> {
        let Some(id) = self
            .user_session
            .recipe_prepared
            .as_ref()
            .map(|p| p.profile_id.clone())
        else {
            return profile.cloned();
        };
        if let Some(saved) = saved.filter(|saved| saved.id == id) {
            self.user_session.recipe_sent_profile = Some(saved.clone());
        }
        let held = self.recipe_held_profile();
        if held.is_some() {
            // The shell shows another one: it stores the recipe's again.
            let shown = saved.or(profile).map(|p| &p.id);
            let other = shown != Some(&id);
            let run_id = self.recipe_selected_run().map(|run| &run.doc().id);
            let picked = self.recipe_picked.as_ref().map(|p| &p.doc.id);
            // Before the shell's first word, at start, it may still say.
            let follows = picked.is_none_or(|id| Some(id) == run_id)
                && self
                    .recipe_selected_run()
                    .and_then(RecipeRun::pending_shot)
                    .is_some_and(|shot| self.recipe_shot_follows(&shot.step));
            if follows {
                // The bag's, say: what the recipe takes now is on its way.
                let since = self.user_session.recipe_other_shown.unwrap_or(self.clock);
                self.user_session.recipe_other_shown = other.then_some(since);
            } else {
                self.user_session.recipe_selection_due |= other;
            }
            return held;
        }
        if profile.is_some_and(|p| p.id == id) {
            return profile.map(|p| self.recipe_pinned(p));
        }
        if !self.read_only {
            // A run that holds nothing: the layer's record goes.
            self.user_session.recipe_prepared = None;
            self.user_session.recipe_sent_profile = None;
        }
        profile.cloned()
    }

    /// The owner record, for the session snapshot.
    pub(crate) fn recipe_prepared_record(&self) -> Option<PreparedShot> {
        self.user_session.recipe_prepared.clone()
    }

    /// A resume: the owner record is the pending Shot step's, which the
    /// tick before the snapshot may have prepared after it was written, or
    /// when every Shot step is done, the snapshot's (`saved`). The layered
    /// body goes back on a desired profile with its id as state alone
    /// (M10).
    pub(crate) fn recipe_resumed_prepared(&mut self, saved: Option<PreparedShot>) {
        let pending = self.recipe_selected_run().map(RecipeRun::pending_shot);
        let record = match pending {
            None => None,
            Some(Some(pending)) => self
                .user_session
                .recipe_shot_profiles
                .get(&pending.step_id)
                .map(|profile| PreparedShot {
                    profile_id: profile.id.clone(),
                    step_id: pending.step_id,
                }),
            Some(None) => saved,
        }
        .filter(|p| self.recipe_step_profile(&p.step_id).is_some());
        self.user_session.recipe_prepared = record;
        let Some(body) = self.recipe_held_profile() else {
            return;
        };
        // The shell's send may have come first, with the profile it showed
        // before: it stores the recipe's again.
        let sent = self.profile_sync.desired_profile().map(|(p, _)| &p.id);
        self.user_session.recipe_selection_due = sent.is_some_and(|id| *id != body.id);
        self.latch_active_profile(Some(&de1_domain::to_wire(&body)));
        let qc = self.cup_qc(Some(&body));
        self.restore_desired_profile(&body, &qc);
    }

    /// Prepare the pending Shot step — see the module docs — and say what
    /// changed. Run before anything uploads: on every tick and on every
    /// desired-profile change.
    pub(crate) fn drive_recipe_prepare(&mut self, out: &mut CoreOutput) {
        self.recipe_follow_picked();
        let waited = self.user_session.recipe_other_shown;
        if waited.is_some_and(|since| self.clock >= since + FOLLOW_WAIT) {
            self.user_session.recipe_other_shown = None;
            self.user_session.recipe_selection_due = true;
        }
        self.prepare_recipe_shot(out);
        if std::mem::take(&mut self.user_session.recipe_layer_left) {
            // The next cup has the profile's own values again.
            out.events.push(Event::CupChanged);
        }
        if std::mem::take(&mut self.user_session.recipe_selection_due)
            && self.recipe_held_profile().is_some()
            && let Some(prepared) = &self.user_session.recipe_prepared
        {
            let run = self.user_session.recipe_run.as_ref();
            out.events.push(Event::StoreSelection {
                stored: StoredBrewSelection {
                    active_profile_id: Some(prepared.profile_id.clone()),
                    active_recipe_id: run.map(|run| run.doc().id.clone()),
                },
            });
        }
    }

    pub(crate) fn prepare_recipe_shot(&mut self, out: &mut CoreOutput) {
        self.recipe_note_shot_target();
        if self.read_only {
            return;
        }
        if std::mem::take(&mut self.user_session.recipe_step_stale) {
            self.push_scale_dose(out);
            self.drive_shot_settings(out, false);
            self.emit_wake(out);
        }
        let Some(run) = self.recipe_selected_run() else {
            self.recipe_unprepare();
            return;
        };
        let Some(pending) = run.pending_shot() else {
            // The last Shot step is done: its values stay until the run ends.
            return;
        };
        let Some(body) = self.recipe_step_profile(&pending.step_id) else {
            // A step with no frozen profile runs what the DE1 holds.
            self.recipe_unprepare();
            return;
        };
        if self
            .user_session
            .recipe_prepared
            .as_ref()
            .is_some_and(|p| p.step_id == pending.step_id)
        {
            return;
        }
        self.user_session.recipe_prepared = Some(PreparedShot {
            step_id: pending.step_id,
            profile_id: body.id.clone(),
        });
        // Another profile's: an edit made from now on wouldn't reach it.
        self.user_session
            .recipe_sent_profile
            .take_if(|sent| sent.id != body.id);
        // This cup's one-offs were the last step's (§2.14); the ones set for
        // this very step before it was armed are its own.
        if !self.cup_is_for_prepared(Some(body.id.as_str())) {
            self.cup_recipe_step_changed(out);
        }
        let qc = self.cup_qc(Some(&body));
        let fingerprint = de1_domain::effective_profile_fingerprint(
            &body,
            &de1_domain::normalize_cup_changes(&body, &qc),
        )
        .unwrap_or_default();
        let held = self
            .profile_sync
            .desired_profile()
            .map(|(p, _)| p.id.clone());
        let same = held.as_deref() == Some(body.id.as_str())
            && self.profile_sync.desired_fingerprint() == Some(fingerprint.as_str());
        // The step's layered body is always adopted: it is what this cup's
        // changes go over from now on. The fingerprint only says whether
        // anything is to upload.
        self.adopt_desired_profile(Some(&body), &qc);
        // Its step exits too: with nothing to upload, no upload latches them.
        self.latch_active_profile(Some(&de1_domain::to_wire(&body)));
        if same {
            // Already what the DE1 is to hold: nothing to upload (M10).
            return;
        }
        self.user_session.recipe_selection_due = true;
        // As `set_desired_profile` does: the scale's dose and the packet's
        // group target follow before the upload; the settle needs a wake.
        self.push_scale_dose(out);
        self.drive_shot_settings(out, false);
        self.emit_wake(out);
    }

    /// The run was armed for its next cup with the recipe Brew's Save stored:
    /// `profiles` are its Shot steps' frozen ones, and the prepared step's
    /// body is its. State alone: what the DE1 and the scale hear follows on
    /// the next drive.
    pub(super) fn recipe_took_profiles(&mut self, profiles: BTreeMap<String, CremaProfile>) {
        let prepared = self.user_session.recipe_prepared.as_ref();
        self.user_session.recipe_step_stale |= prepared.is_some();
        if let Some(prepared) = prepared
            && profiles.get(&prepared.step_id).map(|p| &p.id) != Some(&prepared.profile_id)
        {
            // The step is gone, or another profile's: its layer comes off
            // with the profiles it went on with, and the next drive prepares
            // the step as any other.
            self.recipe_unprepare();
        }
        self.set_recipe_shot_profiles(profiles);
        if let Some(body) = self.recipe_held_profile() {
            let qc = self.cup_qc(Some(&body));
            self.adopt_desired_profile(Some(&body), &qc);
            self.latch_active_profile(Some(&de1_domain::to_wire(&body)));
        }
    }

    /// Take the recipe step layer off through its owner record: a desired
    /// profile still the step's goes back to the saved one, as last sent
    /// (else its frozen body), with this cup's changes. The upload follows
    /// on the next drive.
    pub(crate) fn recipe_unprepare(&mut self) {
        let sent = self.user_session.recipe_sent_profile.take();
        let Some(prepared) = self.user_session.recipe_prepared.take() else {
            return;
        };
        if self
            .profile_sync
            .desired_profile()
            .is_none_or(|(p, _)| p.id != prepared.profile_id)
        {
            return;
        }
        let frozen = self
            .user_session
            .recipe_shot_profiles
            .get(&prepared.step_id);
        if let Some(body) = sent
            .filter(|sent| sent.id == prepared.profile_id)
            .or_else(|| frozen.cloned())
        {
            let qc = self.cup_qc(Some(&body));
            self.adopt_desired_profile(Some(&body), &qc);
            // Its step exits too: an edit sent meanwhile latched nothing.
            self.latch_active_profile(Some(&de1_domain::to_wire(&body)));
            self.user_session.recipe_layer_left = true;
        }
    }

    /// Leave an armed run for another pick (X69): it ends with nothing made,
    /// its waiting Start and its values on the DE1 go, and an entry of its
    /// own keeps a relaunch from arming it again. Whether there was one.
    pub(crate) fn recipe_disarm(&mut self, out: &mut CoreOutput) -> bool {
        let Some((run_id, true)) =
            self.change_recipe_run(|run| (run.run_id().to_owned(), run.disarm()))
        else {
            return false;
        };
        self.user_session.recipe_close_pending = None;
        self.report_left_start(out);
        if self.user_session.recipe_prepared.is_some()
            && self.user_session.cup.recipe_shot.is_none()
        {
            // This cup's one-offs were that step's (§2.14). A recipe's own end
            // when the pick leaves it.
            self.cup_recipe_step_changed(out);
        }
        self.recipe_unprepare();
        self.queue_session_handoff(RecipeSessionChange {
            run_id,
            events: Vec::new(),
            open_run: None,
            session_json: String::new(),
            released_shots: Vec::new(),
            summary_row: None,
            brew_debit: None,
            session_only: true,
            brew_draft: None,
            run_only_if_no_rows: false,
            note: None,
        });
        self.seal_recipe_handoff(self.clock);
        true
    }
}

#[cfg(test)]
#[path = "shot_prepare_tests.rs"]
mod tests;
