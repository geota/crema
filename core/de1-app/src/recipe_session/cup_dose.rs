//! A hand brew's dose (dual-scale.md flow E, #861): the beans weighed for
//! this cup go to the armed recipe's hand brew, and lock when its hand steps
//! begin. Only a ratio brew's water and its Bloom and Pour totals scale with
//! it (`resolve_steps`). Nothing here writes to a scale or the DE1.
use de1_domain::{
    CupDoseFrom, DoseReading, RecipeDoc, ResolveCup, RunPhase, StepKind, ViewUnits, cup_dose,
    recipe_armed_view, recipe_brew_dose_step,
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

impl CremaCore {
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
            dose_g: recipe_brew_dose_step(&doc).and_then(|_| self.cup_brew_dose()),
            dose_from: CupDoseFrom::Scale,
            ..ResolveCup::default()
        };
        serde_json::to_string(&recipe_armed_view(&doc, &cup, &r.units, None))
            .map_err(|e| e.to_string())
    }

    fn unspent_reading(&self) -> Option<DoseReading> {
        self.user_session.cup.dose_reading.filter(|r| !r.spent)
    }

    /// The weigh as a hand brew's dose, grams. Past its window (30 min) the
    /// cup holds its value as a typed dose, but the scale gave that number and
    /// nobody set it: the brew's is still the weigh. Another dose typed since
    /// belongs to the profile it was typed on, so then the brew has none.
    pub(crate) fn cup_brew_dose(&self) -> Option<f32> {
        let reading = self.unspent_reading()?;
        let cup = &self.user_session.cup;
        let (g, weighed) = cup_dose(cup.changes.dose, cup.dose_typed_seq, Some(&reading))?;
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
        let is = self.cup_brew_dose();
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
        let Some(dose) = self.cup_brew_dose() else {
            return;
        };
        let ended = self.user_session.recipe_reading_seq;
        if self.read_only
            || !self.user_session.recipe_attribution
            || self.unspent_reading().is_some_and(|r| Some(r.seq) == ended)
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
