//! What sets a recipe's Steam step's time in this cup (settings-layering
//! §2.4 and §2.8, #1207), and what its steam then ran to.
//!
//! One record per step ([`SteamInput`]), kept on the step of the run: the
//! value the person set, the milk weighed, and which of the two is newer. The
//! recipe and the person's own steam time are never written.
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bounds::recipe_editor_bounds;
use crate::hot_water::StepRange;
use crate::recipe::{MilkKind, SteamStep};

/// Milk that moved by this much is a new weigh, grams.
pub const NEW_WEIGH_G: f32 = 1.0;

/// What gave a recipe's Steam step its time (#856).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamTimeSource {
    /// The calibration, for the milk weighed for the step.
    Weighed,
    /// The calibration, for the grams the step names, or the ones the person
    /// set for this cup.
    Planned,
    /// The seconds the person set for this cup.
    Typed,
    /// The step's own seconds.
    Step,
    /// The machine's steam time: the step names none, or the user typed one.
    Machine,
}

impl SteamTimeSource {
    /// How the run record names it.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Weighed => "weighed",
            Self::Planned => "planned",
            Self::Typed => Self::TYPED,
            Self::Step => "step",
            Self::Machine => "machine",
        }
    }

    pub(crate) const TYPED: &'static str = "typed";
}

/// What the person set a Steam step to for this cup.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamSetTo {
    /// Grams of milk, on a step by milk.
    MilkG(f32),
    /// Seconds.
    SteamS(f32),
}

impl SteamSetTo {
    /// In whole grams or seconds, as the DE1 and the scales hold them.
    ///
    /// # Errors
    /// The message a refusal shows: `step` doesn't take it.
    pub(crate) fn held_to_bounds(self, step: &SteamStep) -> Result<Self, String> {
        let bounds = recipe_editor_bounds();
        let held = |v: f32, r: &StepRange, unit: &str| {
            if (r.min..=r.max).contains(&v) {
                Ok(v.round())
            } else {
                Err(format!("Set {} to {} {unit}", r.min, r.max))
            }
        };
        match self {
            Self::MilkG(_) if step.milk_g.is_none() => {
                Err("This step steams for a time, not by milk".to_owned())
            }
            Self::MilkG(g) => held(g, &bounds.milk_g, "g").map(Self::MilkG),
            Self::SteamS(s) => held(s, &bounds.steam_s, "s").map(Self::SteamS),
        }
    }
}

/// The person's newest value for a step.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SetBy {
    /// For this cup, on the step.
    Cup(SteamSetTo),
    /// The machine's steam time, typed while the step was pending: the step
    /// runs for that until milk is weighed again.
    Machine,
}

/// Milk weighed for a step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamWeigh {
    pub milk_g: f32,
    /// The jug it was weighed in.
    pub container_id: String,
    /// What that jug holds, grams, when it says.
    #[serde(default)]
    pub capacity_g: Option<f32>,
}

/// A value the person set, once Save made it the recipe's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedInput {
    to: SteamSetTo,
    /// The weigh is newer than it.
    weighed_since: bool,
}

/// What sets a Steam step's time, in order: the person's newest value and the
/// last weigh, whichever came later. Parking, an aborted steam, a Redo and a
/// restart keep it; the cup's end drops it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SteamInput {
    set: Option<SetBy>,
    weigh: Option<SteamWeigh>,
    /// The weigh is newer than `set`.
    weighed_since: bool,
    /// What Save made the recipe's, under what is set since.
    #[serde(skip_serializing_if = "Option::is_none")]
    saved: Option<SavedInput>,
    /// The milk on the scale at the last change here, grams, while it stands
    /// there untouched. The same jug found standing there again (a restart, a
    /// scale's new link) is no newer weigh.
    standing_g: Option<f32>,
    /// The person set the step for this cup, so its record is saved and stays
    /// with a cup armed again. A weigh alone never was (#856).
    kept: bool,
}

impl SteamInput {
    /// What the person set, unless a weigh ended it.
    #[must_use]
    pub fn set_to(&self) -> Option<SteamSetTo> {
        match self.set {
            Some(SetBy::Cup(to)) => Some(to),
            _ => None,
        }
    }

    /// The person typed the machine's steam time over the step's.
    #[must_use]
    pub fn typed_over(&self) -> bool {
        self.set == Some(SetBy::Machine)
    }

    /// The weigh that counts: the last one, unless a value is newer.
    #[must_use]
    pub fn weigh(&self) -> Option<&SteamWeigh> {
        self.weigh
            .as_ref()
            .filter(|_| match (&self.set, &self.saved) {
                (None, None) => true,
                (None, Some(saved)) => saved.weighed_since,
                (Some(_), _) => self.weighed_since,
            })
    }

    /// `milk_g` found on the scale is the milk that stood there already.
    #[must_use]
    pub fn stands(&self, milk_g: f32) -> bool {
        self.standing_g
            .is_some_and(|g| (milk_g - g).abs() < NEW_WEIGH_G)
    }

    /// Nothing here is worth a place in the snapshot.
    pub(crate) fn unsaved(&self) -> bool {
        !self.kept
    }

    /// `change` it, and whether what is saved of it changed.
    pub(crate) fn change(&mut self, change: impl FnOnce(&mut Self)) -> bool {
        let before = self.clone();
        change(self);
        self.kept && *self != before
    }

    /// The person set the step, or took that off: the weigh stays (§2.4).
    /// `standing_g` is the milk on the scale now, `None` when no scale has
    /// told.
    pub(crate) fn person_sets(&mut self, to: Option<SteamSetTo>, standing_g: Option<f32>) {
        self.set = to.map(SetBy::Cup);
        self.weighed_since = false;
        self.standing_g = standing_g.or(self.standing_g);
        self.kept |= to.is_some();
    }

    pub(crate) fn machine_typed(&mut self) {
        self.set = Some(SetBy::Machine);
        self.weighed_since = false;
    }

    /// Milk weighed after everything before it.
    pub(crate) fn weighed(&mut self, weigh: SteamWeigh) {
        self.standing_g = Some(weigh.milk_g);
        self.weigh = Some(weigh);
        self.weighed_since = true;
        if let Some(saved) = &mut self.saved {
            saved.weighed_since = true;
        }
        if self.typed_over() {
            self.set = None;
        }
    }

    /// The weigh gave a time: the seconds before it are over for good.
    pub(crate) fn weigh_timed(&mut self) {
        if self.weighed_since && matches!(self.set, Some(SetBy::Cup(SteamSetTo::SteamS(_)))) {
            self.set = None;
        }
    }

    /// The scale holds `milk_g`, or the jug was lifted off (`None`).
    pub(crate) fn scale_holds(&mut self, milk_g: Option<f32>) {
        if !milk_g.is_some_and(|g| self.stands(g)) {
            self.standing_g = None;
        }
    }

    /// What Save made the recipe's on this step.
    pub(crate) fn saved_to(&self) -> Option<SteamSetTo> {
        self.saved.map(|s| s.to)
    }

    /// Save made what is set the recipe's (settings-layering §2.9): the step
    /// runs on for it, after or before the weigh as it was, and nothing is
    /// set here now.
    pub(crate) fn saved(&mut self) {
        if let Some(to) = self.set_to() {
            self.saved = Some(SavedInput {
                to,
                weighed_since: self.weighed_since,
            });
            self.set = None;
        }
    }

    /// That Save was undone, on a step that was `was` before it: the value is
    /// this cup's again, unless the person set the step since.
    pub(crate) fn save_undone(&mut self, was: &Self) {
        let mut after = was.clone();
        after.saved();
        if self.set.is_none()
            && let (Some(now), Some(then)) = (self.saved, after.saved)
            && now.to == then.to
        {
            self.set = was.set;
            self.weighed_since = now.weighed_since;
            self.saved = was.saved;
        }
    }

    /// The same cup's step armed again as `step`: what of it still counts.
    pub(crate) fn armed_again(&self, step: &SteamStep) -> Option<Self> {
        let valid = self
            .set_to()
            .is_none_or(|to| to.held_to_bounds(step).is_ok());
        (self.kept && valid).then(|| {
            let mut kept = self.clone();
            // The recipe armed now has its own value in the saved one's place.
            if kept.saved.take().is_some_and(|s| !s.weighed_since) {
                kept.weigh = None;
            }
            kept
        })
    }
}

/// Why no steam time is set from the milk on the scale.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SteamNotSet {
    /// The steam heater is off.
    SteamOff,
    /// Under [`MILK_MIN_G`](crate::MILK_MIN_G).
    TooLittle,
    /// More milk than the jug holds.
    OverCapacity,
    /// No calibration on this DE1.
    NotCalibrated,
    /// The steam flow set is outside the calibrated ones (or not known).
    FlowNotCalibrated,
}

/// A recipe's Steam step's time, and why its milk sets none.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamStepTime {
    /// What it steams for, whole seconds; `None` when that is the machine's
    /// and Crema has no steam time yet.
    pub seconds: Option<f32>,
    pub source: SteamTimeSource,
    /// Why the milk of a step by milk sets no time. `None` too while no DE1
    /// has said which one it is.
    pub not_set: Option<SteamNotSet>,
    /// What the milk needs, whole seconds, when that is over the 120 s set.
    pub needed_s: Option<f32>,
    /// The finish the milk is timed for, °C: the step's, else its milk's.
    pub finish_c: f32,
    /// In a recipe's editor: the connected milk probe would stop this step at
    /// `finish_c`, with the DE1's timer behind it at these whole seconds. A
    /// pending step's is the probe view's `timerS`.
    #[serde(default)]
    pub backstop_s: Option<f32>,
}

/// The run's pending Steam step, for its card: the first one still to do,
/// even before the shot. For a recipe that is only picked, on its ready view,
/// the one its Start would give.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamStepView {
    pub step_id: String,
    /// The milk weighed for it, grams. It stays when the jug is lifted.
    pub milk_g: Option<f32>,
    /// The jug it was weighed in.
    pub container_id: Option<String>,
    /// The grams the person set for this cup, in the step's place. They stay
    /// the target once milk is weighed.
    #[serde(default)]
    pub set_milk_g: Option<f32>,
    /// The seconds the person set for this cup, while they are the time.
    #[serde(default)]
    pub set_s: Option<f32>,
    pub time: SteamStepTime,
    /// The DE1 holds that time.
    pub on_de1: bool,
}

impl SteamStepView {
    /// What the person set for this cup.
    #[must_use]
    pub fn set_to(&self) -> Option<SteamSetTo> {
        let seconds = self.set_s.map(SteamSetTo::SteamS);
        seconds.or(self.set_milk_g.map(SteamSetTo::MilkG))
    }
}

/// What a step's steam ran to, taken as it began: nothing set, weighed or
/// edited later changes it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SteamRan {
    /// The grams the step asked for in this cup, by milk.
    pub target_g: Option<f32>,
    /// The milk weighed for it.
    pub weighed_g: Option<f32>,
    /// The DE1's steam timeout, seconds.
    pub set_s: Option<f32>,
    /// What gave that; `None` when the step's time wasn't on the DE1 yet.
    pub source: Option<SteamTimeSource>,
    pub milk: Option<MilkKind>,
    /// The finish, °C, by milk.
    pub finish_c: Option<f32>,
    pub vessel_id: Option<String>,
}
