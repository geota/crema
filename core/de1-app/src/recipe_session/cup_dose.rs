//! A hand brew's dose (dual-scale.md flow E, #861): the beans weighed for
//! this cup go to the armed recipe's hand brew, and lock when its hand steps
//! begin. A dose typed for it (#1215) goes the same way; the newest of the two
//! wins. What scales with it is `resolve_steps`'s. Nothing here writes to a
//! scale or the DE1.
use std::collections::BTreeMap;
use std::time::Duration;

use de1_domain::{
    BREW_DOSE_LOCKED, BREW_DOSE_MAX_G, BREW_DOSE_MIN_G, BREW_DOSE_OTHER_RECIPE, BrewDose,
    BrewTyped, CupBrewInput, CupDoseFrom, CupEndReason, CupEvent, DoseReading, DoseWeigh,
    RecipeDoc, ResolveCup, RunPhase, StepKind, ViewUnits, brew_dose_label, cup_dose, dose_weigh,
    name_bean_profiles, recipe_armed_view, recipe_brew_dose_step, recipe_brew_step,
    typed_brew_dose,
};

use super::shot_prepare::profile_names;
use crate::CremaCore;

/// A recipe not armed yet, for [`CremaCore::recipe_ready_view_json`].
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadyRequest {
    doc: serde_json::Value,
    #[serde(default)]
    units: ViewUnits,
    /// Each Shot step's profile by step id, as an arm would take them.
    #[serde(default)]
    shot_profiles: BTreeMap<String, de1_domain::CremaProfile>,
}

/// [`CremaCore::set_brew_dose_json`]'s request.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrewDoseRequest {
    recipe_id: String,
    #[serde(default)]
    g: Option<f32>,
    #[serde(default)]
    keep_water: Option<bool>,
}

/// The recipe picked on Brew, when it has a hand brew.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PickedBrew {
    recipe_id: String,
    dose_g: f32,
    /// Beans weighed now are its: no Shot step comes first.
    pub(super) weighs: bool,
    /// Its dose can be typed ([`recipe_brew_step`]).
    types: bool,
    label: &'static str,
    shot: bool,
}

fn any_brew_of(doc: &RecipeDoc) -> Option<PickedBrew> {
    Some(PickedBrew {
        recipe_id: doc.id.clone(),
        dose_g: doc.brew.as_ref()?.dose_g,
        weighs: recipe_brew_dose_step(doc).is_some(),
        types: recipe_brew_step(doc).is_some(),
        label: brew_dose_label(doc),
        shot: has_shot(doc),
    })
}

/// The hand brew that takes the beans weighed now.
fn brew_of(doc: &RecipeDoc) -> Option<PickedBrew> {
    any_brew_of(doc).filter(|b| b.weighs)
}

fn has_shot(doc: &RecipeDoc) -> bool {
    let shot = |s: &de1_domain::RecipeStep| matches!(s.kind, StepKind::Shot(_));
    doc.steps.iter().any(shot)
}

impl CremaCore {
    /// The recipe picked on Brew, armed or not (#1216): its hand brew sets
    /// how much the dose scale takes, and while one is picked a scale button
    /// starts no shot (#700). `None`: a profile, nothing, or a recipe Brew no
    /// longer has (deleted, or gone in a restore). Beans weighed for a recipe
    /// no longer picked are let go, and a dose typed for it ends, with Undo.
    /// Shells call it when the pick or the recipe changes, and at start once
    /// both are known.
    ///
    /// `shot_profiles` is each Shot step's profile by step id, as an arm of
    /// the recipe now would take them. Shells send it again when one changes
    /// (the bag, its link, Brew's profile, an edit of one): a run that hasn't
    /// started follows ([`CremaCore::recipe_follow_picked`]). A step missing
    /// from it has none to use. `None` (not known yet) changes no run.
    /// With them a recipe of one Shot takes this cup's dose and yield before it
    /// is armed (#1494); values set for another recipe or a profile end then,
    /// with Undo.
    ///
    /// # Errors
    /// On malformed input, or a recipe that needs a newer Crema.
    pub fn set_picked_recipe_json(
        &mut self,
        doc: Option<&str>,
        shot_profiles: Option<&str>,
        now_ms: u64,
    ) -> Result<crate::CoreOutput, String> {
        let doc = doc
            .map(|d| {
                let v = serde_json::from_str(d).map_err(|e| e.to_string())?;
                RecipeDoc::from_value(v).map_err(|e| e.to_string())
            })
            .transpose()?;
        let shot_profiles: Option<BTreeMap<_, _>> = shot_profiles
            .map(|p| serde_json::from_str(p).map_err(|e| e.to_string()))
            .transpose()?;
        self.drop_replaced_brew_dose();
        self.picked_brew = doc.as_ref().and_then(any_brew_of);
        let same = self.recipe_picked.as_ref().map(|p| &p.doc.id) == doc.as_ref().map(|d| &d.id);
        let was = self.picked_shot.take();
        self.picked_shot = doc
            .as_ref()
            .zip(shot_profiles.as_ref())
            .and_then(|(d, profiles)| Self::picked_shot_of(d, profiles));
        self.recipe_picked = doc
            .clone()
            .map(|doc| Box::new(super::PickedRecipe { doc, shot_profiles }));
        let now = crate::ms_to_duration(now_ms);
        let id = doc.as_ref().map(|d| d.id.as_str());
        let cup = &self.user_session.cup;
        let weighed = cup.brew_reading.as_ref().map(|b| &b.recipe_id);
        let typed = cup.brew_typed.as_ref().map(|b| &b.recipe_id);
        let left = [weighed, typed]
            .into_iter()
            .flatten()
            .any(|b| Some(b.as_str()) != id);
        let step = doc.as_ref().and_then(de1_domain::one_shot_step);
        let theirs = |s: &de1_domain::RecipeShotCup| {
            Some(s.recipe_id.as_str()) != id || step.is_none_or(|step| step.id != s.step_id)
        };
        let to_shot = self.picked_shot.is_some();
        let shot_left = match &cup.recipe_shot {
            Some(shot) => theirs(shot),
            None => to_shot && !cup.changes.is_empty(),
        };
        let mut out = crate::CoreOutput::default();
        if shot_left {
            let ends = CupEvent::RecipeShotLeft {
                to_shot,
                brew_left: left,
            };
            out = self.cup_left(&ends, now);
        } else if left {
            out = self.cup_event(&CupEvent::BrewLeft, now);
        } else if let Some(brew) = &self.picked_brew {
            let stored = CupEvent::BrewRecipeDose {
                recipe_id: brew.recipe_id.clone(),
                recipe_g: brew.dose_g,
            };
            out = self.cup_event(&stored, now);
        }
        if same {
            self.picked_shot_stored(was, &mut out);
        } else {
            self.picked_shot_saved = None;
            let run = self.user_session.recipe_run.as_ref();
            if run.map(|run| run.doc().id.as_str()) != id {
                self.change_recipe_run(de1_domain::RecipeRun::forget_done_cup);
                let milk = self.take_left_steam();
                self.cup_steam_ended(de1_domain::CupEndReason::ProfileChanged, milk, &mut out);
            }
        }
        self.dose_brew_changed(&mut out);
        self.recipe_picked_changed(&mut out);
        Ok(self.gate_read_only(out))
    }

    /// The hand brew the dose scale weighs beans for: the run's, else the
    /// picked recipe's.
    fn weighed_brew(&self) -> Option<PickedBrew> {
        match self.user_session.recipe_run.as_ref() {
            Some(run)
                if self.user_session.recipe_attribution
                    && matches!(
                        run.phase(),
                        RunPhase::Armed | RunPhase::Running | RunPhase::Paused
                    ) =>
            {
                brew_of(run.doc())
            }
            _ => self.picked_brew.clone().filter(|b| b.weighs),
        }
    }

    /// The hand brew on Brew, and whether its dose can still change: the
    /// run's, else the picked recipe's.
    fn brew_on_brew(&self) -> Option<(PickedBrew, bool)> {
        let run = (self.user_session.recipe_run.as_ref())
            .filter(|_| self.user_session.recipe_attribution)
            .filter(|run| {
                let armed = run.phase() == RunPhase::Armed;
                let picked = self.picked_brew.as_ref().map(|b| b.recipe_id.as_str());
                (armed && picked.is_none_or(|id| id == run.doc().id))
                    || matches!(run.phase(), RunPhase::Running | RunPhase::Paused)
            });
        match run {
            Some(run) => any_brew_of(run.doc()).map(|b| (b, run.brew_open())),
            None => self.picked_brew.clone().map(|b| (b, true)),
        }
    }

    /// Type this cup's dose for the hand brew of `recipe_id` (#1215), from
    /// this device or a remote; `None` ends it ("Back to", ↺). `keep_water`
    /// keeps the recipe's water, or scales it with the dose; `None` leaves
    /// that as it is.
    ///
    /// # Errors
    /// The words for the person: another recipe is on Brew, its hand steps
    /// have begun, or the dose is out of range. Nothing changes then.
    pub fn set_brew_dose(
        &mut self,
        recipe_id: &str,
        g: Option<f32>,
        keep_water: Option<bool>,
        now: Duration,
        wall_ms: u64,
    ) -> Result<crate::CoreOutput, String> {
        let (brew, open) = self
            .brew_on_brew()
            .filter(|(b, _)| b.recipe_id == recipe_id && b.types && !self.read_only)
            .ok_or(BREW_DOSE_OTHER_RECIPE)?;
        if !open {
            return Err(BREW_DOSE_LOCKED.to_owned());
        }
        let g = g
            .map(|g| {
                typed_brew_dose(g).ok_or_else(|| {
                    format!("The coffee can be {BREW_DOSE_MIN_G} to {BREW_DOSE_MAX_G} g")
                })
            })
            .transpose()?;
        let held = (self.user_session.cup.brew_typed.as_ref())
            .filter(|b| b.recipe_id == recipe_id && !b.saved);
        let keep_water = keep_water.unwrap_or_else(|| held.is_some_and(|b| b.keep_water));
        // The recipe's own dose is no change, unless a weigh is under it.
        let own = |g: f32| (g - brew.dose_g).abs() < 0.05;
        let g = g.filter(|g| !own(*g) || self.brew_weigh_over(&brew).is_some());
        self.note_wall_clock(now, wall_ms);
        let typed = CupEvent::TypeBrew {
            g,
            recipe_id: brew.recipe_id,
            recipe_g: brew.dose_g,
            keep_water,
            now_ms: wall_ms,
        };
        Ok(self.cup_event(&typed, now))
    }

    /// The JSON face of [`Self::set_brew_dose`]: `{ recipeId, g?, keepWater? }`
    /// in, a `CoreOutput` out.
    ///
    /// # Errors
    /// On malformed input, and as [`Self::set_brew_dose`].
    pub fn set_brew_dose_json(
        &mut self,
        request: &str,
        now_ms: u64,
        wall_ms: u64,
    ) -> Result<crate::CoreOutput, String> {
        let r: BrewDoseRequest = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let now = crate::ms_to_duration(now_ms);
        self.set_brew_dose(&r.recipe_id, r.g, r.keep_water, now, wall_ms)
    }

    /// The dose typed for the hand brew of `doc`, unless a newer weigh is its.
    fn brew_typed(&self, doc: &RecipeDoc) -> Option<&BrewTyped> {
        recipe_brew_step(doc)?;
        self.typed_for(&any_brew_of(doc)?)
    }

    /// The dose typed for `brew`, unless a newer weigh is its.
    pub(super) fn typed_for(&self, brew: &PickedBrew) -> Option<&BrewTyped> {
        let cup = &self.user_session.cup;
        let weighs = [
            cup.dose_reading.map(|r| r.seq),
            cup.brew_reading.as_ref().map(|r| r.seq),
        ];
        let newest = weighs.into_iter().flatten().max();
        cup.brew_typed
            .as_ref()
            .filter(|b| b.recipe_id == brew.recipe_id && !(brew.weighs && newest > Some(b.seq)))
    }

    /// A typed dose that a newer weigh replaced goes, once it can't come back:
    /// the brew begins, or its recipe is left.
    pub(crate) fn drop_replaced_brew_dose(&mut self) {
        let Some((brew, _)) = self.brew_on_brew() else {
            return;
        };
        if self.typed_for(&brew).is_none() {
            let cup = &mut self.user_session.cup;
            cup.brew_typed.take_if(|b| b.recipe_id == brew.recipe_id);
        }
    }

    /// The typed dose Save writes to `stored`. The last cup's comes back
    /// first, by the Undo of its end.
    pub(crate) fn brew_dose_to_save(&self, stored: &RecipeDoc) -> Option<BrewDose> {
        let typed = self.brew_typed(stored).filter(|b| !b.saved)?;
        Some(BrewDose {
            g: typed.g,
            from: CupDoseFrom::Typed,
            keep_water: typed.keep_water,
            weighed_g: None,
            saved: false,
        })
    }

    /// The typed dose that ended with the last cup, while its Undo is open.
    fn brew_ended(&self, now_ms: u64) -> Option<&BrewTyped> {
        let ended = self.user_session.cup.last_ended.as_ref()?;
        let shown = ended.reason == Some(CupEndReason::Done) && self.cup_undo_open_at_wall(now_ms);
        ended.brew.as_ref().filter(|_| shown)
    }

    /// The hand brew's part of the "This cup" chip and lines.
    pub(crate) fn cup_brew_input(&self, now_ms: u64) -> Option<CupBrewInput> {
        let (brew, open) = self.brew_on_brew()?;
        let run = self.user_session.recipe_run.as_ref();
        let typed = self.typed_for(&brew).filter(|b| open && !b.saved);
        let idle = run.is_none_or(|r| !matches!(r.phase(), RunPhase::Running | RunPhase::Paused));
        let ended = self.brew_ended(now_ms);
        let back = ended.is_some_and(|b| b.recipe_id == brew.recipe_id)
            || self.cup_done(now_ms).is_some_and(|done| {
                done.brew.is_some_and(|b| !b.saved) && done.doc.id == brew.recipe_id
            });
        Some(CupBrewInput {
            label: brew.label.to_owned(),
            typed_g: typed.map(|b| b.g),
            typed_at_ms: typed.map(|b| b.at_ms),
            back_g: (idle && back).then_some(brew.dose_g),
            shot: brew.shot,
        })
    }

    /// What `g` grams on the dose scale is now.
    pub(crate) fn dose_weigh_now(&self, g: f32) -> DoseWeigh {
        dose_weigh(g, self.weighed_brew().map(|b| b.dose_g))
    }

    /// The beans for the hand brew, more than a shot's dose; `replaces` as
    /// [`CupEvent::WeighBrew`].
    pub(crate) fn set_cup_brew_reading(
        &mut self,
        g: f32,
        replaces: Option<u64>,
        now: Duration,
    ) -> crate::CoreOutput {
        let Some(brew) = self.weighed_brew() else {
            return crate::CoreOutput::default();
        };
        let recipe_id = brew.recipe_id;
        let weighed = CupEvent::WeighBrew {
            g,
            recipe_id,
            replaces,
        };
        self.cup_event(&weighed, now)
    }

    /// The recipe picked on Brew, before Start arms it: its armed view with
    /// the dose this cup would give it. `{ doc, units? }` in, a
    /// `RecipeRunView` out with no run id. With `shotProfiles`, what an arm
    /// would take, a Shot on "the bean's profile" says which one that is.
    ///
    /// # Errors
    /// On malformed input, or a recipe that needs a newer Crema.
    pub fn recipe_ready_view_json(&self, request: &str) -> Result<String, String> {
        let r: ReadyRequest = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let doc = RecipeDoc::from_value(r.doc).map_err(|e| e.to_string())?;
        let mut cup = ResolveCup::default();
        BrewDose::put(self.cup_brew_dose(&doc), &mut cup);
        self.put_picked_shot(&doc, &mut cup);
        // Milk that waits for the arm shows as it will be then.
        let mut shown = doc.clone();
        for was in self.steam_left_on_brew() {
            let step = shown.steps.iter_mut().find(|s| s.id == was.step_id);
            if let Some(de1_domain::StepKind::Steam(step)) = step.map(|s| &mut s.kind) {
                match was.set {
                    de1_domain::SteamSetTo::MilkG(g) => step.milk_g = Some(g),
                    de1_domain::SteamSetTo::SteamS(s) => step.steam_s = Some(s),
                }
            }
        }
        let mut view = recipe_armed_view(&shown, &cup, &r.units, None);
        view.shot = self.recipe_shot_card(&doc, &de1_domain::resolve_steps(&doc, &cup), &r.units);
        name_bean_profiles(&mut view.steps, &profile_names(&r.shot_profiles));
        view.steam = self.ready_steam_view(&doc);
        view.water_follow = self.water_follow_view(&view, &doc, &r.units);
        serde_json::to_string(&view).map_err(|e| e.to_string())
    }

    fn unspent_reading(&self) -> Option<DoseReading> {
        self.user_session.cup.dose_reading.filter(|r| !r.spent)
    }

    /// The beans weighed for the hand brew of `doc` over a shot's range
    /// (#1216), while they still fit its dose: `(grams, seq)`. A dose typed
    /// since wins, but not the one an older weigh became after its window.
    fn brew_only_weigh(&self, doc: &RecipeDoc) -> Option<(f32, u64)> {
        let cup = &self.user_session.cup;
        let weigh = cup.brew_reading.as_ref()?;
        let expired = |g: f32| {
            cup.dose_reading
                .is_some_and(|r| !r.spent && (g - r.g).abs() < 0.05)
        };
        let (typed, typed_seq) = self.typed_over_brew();
        let typed_since =
            typed.is_some_and(|g| !expired(g)) && typed_seq.is_some_and(|seq| seq > weigh.seq);
        let fits = weigh.recipe_id == doc.id
            && dose_weigh(weigh.g, brew_of(doc).map(|b| b.dose_g)) == DoseWeigh::Brew;
        (fits && !typed_since).then_some((weigh.g, weigh.seq))
    }

    /// The run's hand brew's dose, typed or from the scale.
    pub(crate) fn run_brew_dose(&self) -> Option<BrewDose> {
        let run = self.user_session.recipe_run.as_ref()?;
        self.cup_brew_dose(run.doc())
    }

    /// The weigh a run of the recipe now armed would use, by its `seq`.
    pub(crate) fn run_reading_seq(&self) -> Option<u64> {
        self.user_session
            .recipe_run
            .as_ref()
            .and_then(|run| self.brew_only_weigh(run.doc()))
            .map(|(_, seq)| seq)
            .or_else(|| self.unspent_reading().map(|r| r.seq))
    }

    /// The dose this cup gives the hand brew of `doc`: the newest of the typed
    /// one and the weigh.
    fn cup_brew_dose(&self, doc: &RecipeDoc) -> Option<BrewDose> {
        let weighed = brew_of(doc).and_then(|_| {
            self.brew_only_weigh(doc)
                .map(|(g, _)| g)
                .or_else(|| self.cup_weigh_dose())
        });
        let Some(typed) = self.brew_typed(doc) else {
            return weighed.map(BrewDose::weighed);
        };
        // Saved, the stored recipe has it: only a run on its older copy still
        // needs it.
        let own = doc.brew.as_ref().map(|b| b.dose_g);
        if typed.saved && own.is_some_and(|g| (g - typed.g).abs() < 0.05) {
            return None;
        }
        Some(BrewDose {
            g: typed.g,
            from: CupDoseFrom::Typed,
            keep_water: typed.keep_water,
            weighed_g: weighed,
            saved: typed.saved,
        })
    }

    /// The weigh under a dose typed for `brew`.
    fn brew_weigh_over(&self, brew: &PickedBrew) -> Option<f32> {
        if !brew.weighs {
            return None;
        }
        let cup = &self.user_session.cup;
        let own = cup.brew_reading.as_ref();
        own.filter(|r| r.recipe_id == brew.recipe_id)
            .map(|r| r.g)
            .or_else(|| self.cup_weigh_dose())
    }

    /// The run's hand brew is still to take the weigh that this cup holds as
    /// its own dose. Beans over a shot's range are never that.
    pub(crate) fn brew_waits_on_cup_dose(&self) -> bool {
        self.user_session
            .recipe_run
            .as_ref()
            .is_some_and(|run| self.brew_takes_cup_dose(run))
    }

    /// The same of `run`, which need not be the one armed.
    pub(super) fn brew_takes_cup_dose(&self, run: &de1_domain::RecipeRun) -> bool {
        run.brew_dose_open()
            && self.brew_typed(run.doc()).is_none()
            && self.brew_only_weigh(run.doc()).is_none()
            && self.cup_weigh_dose().is_some()
    }

    /// The weigh in a shot's range as a hand brew's dose, grams. Past its
    /// window (30 min) the cup holds its value as a typed dose, but the scale
    /// gave that number and nobody set it: the brew's is still the weigh.
    /// Another dose typed since belongs to the profile it was typed on, so then
    /// the brew has none.
    pub(crate) fn cup_weigh_dose(&self) -> Option<f32> {
        let reading = self.unspent_reading()?;
        let (typed, typed_seq) = self.typed_over_brew();
        let (g, weighed) = cup_dose(typed, typed_seq, Some(&reading))?;
        (weighed || (g - reading.g).abs() < 0.05).then_some(g)
    }

    /// The typed dose a brew's weigh is judged against. One typed for the
    /// recipe's shot (#1494) is the shot's only.
    pub(crate) fn typed_over_brew(&self) -> (Option<f32>, Option<u64>) {
        if self.recipe_shot_scope().is_some() {
            return (None, None);
        }
        self.cup_typed_dose_now()
    }

    /// A recipe run under way holds the reading `seq` until its Done (O3).
    pub(crate) fn recipe_run_holds_reading(&self, seq: u64) -> bool {
        self.user_session.recipe_reading_seq == Some(seq)
            && self
                .user_session
                .recipe_run
                .as_ref()
                .is_some_and(|r| matches!(r.phase(), RunPhase::Running | RunPhase::Paused))
    }

    /// The cup's dose was `was`: an open hand brew follows a change. A weigh
    /// that another shot spent leaves it with the recipe's dose.
    pub(crate) fn recipe_follow_brew_dose(&mut self, was: Option<BrewDose>) {
        let is = self.run_brew_dose();
        if self.read_only || !self.user_session.recipe_attribution || is == was {
            return;
        }
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return;
        };
        let held = run.cup_dose_g();
        if !run.brew_open() || (is.is_none() && held != was.map(|d| d.g)) {
            return;
        }
        let in_progress = run.phase() != RunPhase::Armed;
        self.change_recipe_run(|run| run.set_brew_dose(is));
        if in_progress {
            // Weighed while a machine step before the brew ran.
            self.recipe_take_dose_reading();
        }
    }

    /// A newly armed hand brew with no dose of its own takes the cup's. Not
    /// the weigh of the run that just ended, which its end spends next; a dose
    /// typed for that run goes with its end too, and the run follows.
    pub(crate) fn recipe_fill_brew_dose(&mut self) {
        let Some(dose) = self.run_brew_dose() else {
            return;
        };
        let ended = self.user_session.recipe_reading_seq;
        if self.read_only
            || !self.user_session.recipe_attribution
            || (dose.from == CupDoseFrom::Scale
                && self.run_reading_seq().is_some_and(|seq| Some(seq) == ended))
        {
            return;
        }
        if let Some(run) = self.user_session.recipe_run.for_dose()
            && run.phase() == RunPhase::Armed
            && run.cup_dose_g().is_none()
            && run.brew_open()
        {
            run.set_brew_dose(Some(dose));
        }
    }

    /// Once the hand brew has begun with the cup's weigh, or a flow passed it
    /// over: with Shot steps in the recipe the weigh is used up, so none of
    /// them runs the brew's dose. Whatever can move the run on calls it (an
    /// input, a flow's start, a flow's end); it reads the run, not what moved
    /// it, and a weigh used up already stays as it is.
    pub(crate) fn recipe_brew_began(&mut self, out: &mut crate::CoreOutput) {
        let uses_it = self.user_session.recipe_run.as_ref().is_some_and(|run| {
            run.brew_dose_step().is_some()
                // A typed dose used no weigh: that one is the shot's.
                && run.cup_dose_from() != CupDoseFrom::Typed
                && matches!(run.phase(), RunPhase::Running | RunPhase::Paused)
                && !run.brew_dose_open()
                && has_shot(run.doc())
        });
        if uses_it && let Some(seq) = self.user_session.recipe_reading_seq {
            let now = self.clock;
            self.cup_drop_expired_weigh(seq);
            let o = self.cup_spend_reading(seq, now);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
        }
    }
}
