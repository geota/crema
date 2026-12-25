//! A hand brew's dose (dual-scale.md flow E, #861): the beans weighed for
//! this cup go to the armed recipe's hand brew, and lock when its hand steps
//! begin. Only a ratio brew's water and its Bloom and Pour totals scale with
//! it (`resolve_steps`). Nothing here writes to a scale or the DE1.
use std::time::Duration;

use de1_domain::{
    CupDoseFrom, CupEvent, DoseReading, DoseWeigh, RecipeDoc, ResolveCup, RunPhase, StepKind,
    ViewUnits, cup_dose, dose_weigh, recipe_armed_view, recipe_brew_dose_step,
};

use crate::CremaCore;

/// A recipe not armed yet, for [`CremaCore::recipe_ready_view_json`].
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadyRequest {
    doc: serde_json::Value,
    #[serde(default)]
    units: ViewUnits,
}

/// The recipe picked on Brew, when it has a hand brew that takes this cup's
/// dose.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PickedBrew {
    recipe_id: String,
    dose_g: f32,
}

fn brew_of(doc: &RecipeDoc) -> Option<PickedBrew> {
    recipe_brew_dose_step(doc)?;
    Some(PickedBrew {
        recipe_id: doc.id.clone(),
        dose_g: doc.brew.as_ref()?.dose_g,
    })
}

impl CremaCore {
    /// The recipe picked on Brew, armed or not (#1216): its hand brew sets
    /// how much the dose scale takes, and while one is picked a scale button
    /// starts no shot (#700). `None`: a profile, nothing, or a recipe Brew no
    /// longer has (deleted, or gone in a restore). Beans weighed for a recipe
    /// no longer picked are let go. Shells call it when the pick or the recipe
    /// changes, and at start once both are known.
    ///
    /// # Errors
    /// On malformed input, or a recipe that needs a newer Crema.
    pub fn set_picked_recipe_json(
        &mut self,
        doc: Option<&str>,
        now_ms: u64,
    ) -> Result<crate::CoreOutput, String> {
        let doc = doc
            .map(|d| {
                let v = serde_json::from_str(d).map_err(|e| e.to_string())?;
                RecipeDoc::from_value(v).map_err(|e| e.to_string())
            })
            .transpose()?;
        self.picked_brew = doc.as_ref().and_then(brew_of);
        self.recipe_picked = doc.is_some();
        let now = crate::ms_to_duration(now_ms);
        let id = doc.as_ref().map(|d| d.id.as_str());
        let left = self
            .user_session
            .cup
            .brew_reading
            .as_ref()
            .is_some_and(|b| Some(b.recipe_id.as_str()) != id);
        let mut out = crate::CoreOutput::default();
        if left {
            out = self.cup_event(&CupEvent::BrewLeft, now);
        }
        self.dose_brew_changed(&mut out);
        Ok(out)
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
            _ => self.picked_brew.clone(),
        }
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
    /// `RecipeRunView` out with no run id.
    ///
    /// # Errors
    /// On malformed input, or a recipe that needs a newer Crema.
    pub fn recipe_ready_view_json(&self, request: &str) -> Result<String, String> {
        let r: ReadyRequest = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let doc = RecipeDoc::from_value(r.doc).map_err(|e| e.to_string())?;
        let cup = ResolveCup {
            dose_g: recipe_brew_dose_step(&doc).and_then(|_| self.cup_brew_dose(&doc)),
            dose_from: CupDoseFrom::Scale,
            ..ResolveCup::default()
        };
        serde_json::to_string(&recipe_armed_view(&doc, &cup, &r.units, None))
            .map_err(|e| e.to_string())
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
        let (typed, typed_seq) = self.cup_typed_dose_now();
        let typed_since =
            typed.is_some_and(|g| !expired(g)) && typed_seq.is_some_and(|seq| seq > weigh.seq);
        let fits = weigh.recipe_id == doc.id
            && dose_weigh(weigh.g, brew_of(doc).map(|b| b.dose_g)) == DoseWeigh::Brew;
        (fits && !typed_since).then_some((weigh.g, weigh.seq))
    }

    /// The run's hand brew's dose from the scale.
    pub(crate) fn run_brew_dose(&self) -> Option<f32> {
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

    /// The weigh as the hand brew of `doc`'s dose, grams.
    fn cup_brew_dose(&self, doc: &RecipeDoc) -> Option<f32> {
        self.brew_only_weigh(doc)
            .map(|(g, _)| g)
            .or_else(|| self.cup_weigh_dose())
    }

    /// The run's hand brew is still to take the weigh that this cup holds as
    /// its own dose. Beans over a shot's range are never that.
    pub(crate) fn brew_waits_on_cup_dose(&self) -> bool {
        self.user_session.recipe_run.as_ref().is_some_and(|run| {
            run.brew_dose_open()
                && self.brew_only_weigh(run.doc()).is_none()
                && self.cup_weigh_dose().is_some()
        })
    }

    /// The weigh in a shot's range as a hand brew's dose, grams. Past its
    /// window (30 min) the cup holds its value as a typed dose, but the scale
    /// gave that number and nobody set it: the brew's is still the weigh.
    /// Another dose typed since belongs to the profile it was typed on, so then
    /// the brew has none.
    pub(crate) fn cup_weigh_dose(&self) -> Option<f32> {
        let reading = self.unspent_reading()?;
        let (typed, typed_seq) = self.cup_typed_dose_now();
        let (g, weighed) = cup_dose(typed, typed_seq, Some(&reading))?;
        (weighed || (g - reading.g).abs() < 0.05).then_some(g)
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
    pub(crate) fn recipe_follow_brew_dose(&mut self, was: Option<f32>) {
        let is = self.run_brew_dose();
        if self.read_only || !self.user_session.recipe_attribution || is == was {
            return;
        }
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return;
        };
        let held = run.cup_dose_g();
        if !run.brew_dose_open() || (is.is_none() && held != was) {
            return;
        }
        let in_progress = run.phase() != RunPhase::Armed;
        self.change_recipe_run(|run| run.set_weighed_dose(is));
        if in_progress {
            // Weighed while a machine step before the brew ran.
            self.recipe_take_dose_reading();
        }
    }

    /// A newly armed hand brew with no dose of its own takes the cup's. Not
    /// the weigh of the run that just ended, which its end spends next.
    pub(crate) fn recipe_fill_brew_dose(&mut self) {
        let Some(dose) = self.run_brew_dose() else {
            return;
        };
        let ended = self.user_session.recipe_reading_seq;
        if self.read_only
            || !self.user_session.recipe_attribution
            || self.run_reading_seq().is_some_and(|seq| Some(seq) == ended)
        {
            return;
        }
        if let Some(run) = self.user_session.recipe_run.for_dose()
            && run.phase() == RunPhase::Armed
            && run.cup_dose_g().is_none()
            && run.brew_dose_open()
        {
            run.set_weighed_dose(Some(dose));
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
                && matches!(run.phase(), RunPhase::Running | RunPhase::Paused)
                && !run.brew_dose_open()
                && run
                    .doc()
                    .steps
                    .iter()
                    .any(|s| matches!(s.kind, StepKind::Shot(_)))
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
