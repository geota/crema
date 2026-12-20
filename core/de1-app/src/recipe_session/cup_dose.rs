//! A hand brew's dose (dual-scale.md flow E, #861): the beans weighed for
//! this cup go to the armed recipe's hand brew, and lock when its hand steps
//! begin. Only a ratio brew's water and its Bloom and Pour totals scale with
//! it (`resolve_steps`). Nothing here writes to a scale or the DE1.
use de1_domain::{CupDoseFrom, DoseReading, RunPhase, StepKind, cup_dose};

use crate::CremaCore;

/// This cup's dose for a hand brew.
pub(crate) type BrewDose = (f32, CupDoseFrom);

impl CremaCore {
    fn unspent_reading(&self) -> Option<DoseReading> {
        self.user_session.cup.dose_reading.filter(|r| !r.spent)
    }

    /// The weigh as a hand brew's dose. Past its window (30 min) its value
    /// stays, as a typed dose. Another dose typed since belongs to the
    /// profile it was typed on, so then the brew has none.
    pub(crate) fn cup_brew_dose(&self) -> Option<BrewDose> {
        let reading = self.unspent_reading()?;
        let cup = &self.user_session.cup;
        let (g, weighed) = cup_dose(cup.changes.dose, cup.dose_typed_seq, Some(&reading))?;
        if weighed && !self.dose_expired(reading.seq) {
            return Some((g, CupDoseFrom::Scale));
        }
        ((g - reading.g).abs() < 0.05).then_some((g, CupDoseFrom::Typed))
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
        let is = self.cup_brew_dose();
        if self.read_only || !self.user_session.recipe_attribution || is == was {
            return;
        }
        let Some(run) = self.user_session.recipe_run.as_ref() else {
            return;
        };
        let held = run.cup_dose_g();
        if !run.brew_dose_open() || (is.is_none() && held != was.map(|(g, _)| g)) {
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
            run.set_brew_dose(Some(dose));
        }
    }

    /// The hand brew began with the cup's weigh. With Shot steps after it,
    /// the weigh is used up now, so none of them runs the brew's dose.
    pub(crate) fn recipe_brew_began(&mut self, out: &mut crate::CoreOutput) {
        let uses_it = self.user_session.recipe_run.as_ref().is_some_and(|run| {
            run.brew_dose_step().is_some()
                && run
                    .doc()
                    .steps
                    .iter()
                    .any(|s| matches!(s.kind, StepKind::Shot(_)))
        });
        if uses_it && let Some(seq) = self.user_session.recipe_reading_seq {
            let now = self.clock;
            let o = self.cup_spend_reading(seq, now);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
        }
    }
}
