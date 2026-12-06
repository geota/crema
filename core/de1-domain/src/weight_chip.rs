//! Brew's one weight tile with two scales (#665, #666; the owner's Option A,
//! "one dynamic chip"): which scale it follows now. Display only: nothing
//! here reaches the stop, the yield or the shot record.
//!
//! - **One scale** (no dose scale, or none connected yet this launch), or a
//!   recipe run (its runner shows its own tiles): today's tile on the cup
//!   scale, [`WeightChipShows::Scale`].
//! - **Shot running**, from its start to its completion:
//!   [`WeightChipShows::Cup`] ("↻ now the cup").
//! - **After the shot**: [`WeightChipShows::CupAfterShot`] until the cup
//!   comes off (a cup-scale reading at or below [`AT_ZERO_G`]; a cup tared on
//!   the scale and lifted reads below zero, which counts) or
//!   [`WEIGHT_CHIP_AFTER_SHOT_MS`] pass. Once over it stays over until the
//!   next shot: a cup put back doesn't bring it back.
//! - **The dose scale dropped** (its follow went Stale):
//!   [`WeightChipShows::DoseGone`], on the cup scale.
//! - **Otherwise, with a dose scale connected**: [`WeightChipShows::Dose`].
//!
//! [`WeightChip`] is sans-IO: the core feeds it its own shot start, shot
//! completion and cup-scale readings, and a shell passes what only it knows
//! (a recipe run; on a remote, the hub's relayed dose follow) at the query.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::dose_steady::AT_ZERO_G;

/// How long the tile stays on the cup after a shot when the cup stays on, ms.
pub const WEIGHT_CHIP_AFTER_SHOT_MS: u64 = 30_000;

/// Which scale Brew's weight tile follows, and why.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeightChipShows {
    /// Today's tile on the cup scale: one scale, the dose scale not
    /// connected yet this launch, or a recipe run.
    Scale,
    /// The dose scale: the dose follow (weighing, weighed, used…).
    Dose,
    /// A shot is running: the cup scale ("↻ now the cup").
    Cup,
    /// The shot ended: the cup's result, until the cup comes off or
    /// [`WEIGHT_CHIP_AFTER_SHOT_MS`] pass ("shot · then the dose").
    CupAfterShot,
    /// The dose scale dropped: the cup scale, "dose scale gone".
    DoseGone,
}

/// Brew's weight tile now. Crosses the FFI as JSON.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightChipView {
    /// Which scale it follows, and why.
    pub shows: WeightChipShows,
}

/// Whether there is a dose scale, as the dose follow says (the hub's own, or
/// on a remote the hub's relayed one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DosePresence {
    /// No dose scale, or none connected yet this launch (follow `Off`).
    #[default]
    None,
    /// It dropped or went quiet (follow `Stale`).
    Gone,
    /// It is connected (any other follow status).
    Connected,
}

/// What the shell knows at the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WeightChipContext {
    /// Whether there is a dose scale.
    pub dose: DosePresence,
    /// A recipe run is active: its runner shows its own tiles.
    pub recipe_run: bool,
}

/// The tile's shot phases, fed by the core.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeightChip {
    /// A shot started and hasn't completed.
    running: bool,
    /// When the last shot completed, ms on the core's clock, while its
    /// after-shot phase lasts (`None` once the cup came off).
    ended_at_ms: Option<u64>,
}

impl WeightChip {
    /// A shot started (Crema's or the group head's).
    pub fn shot_started(&mut self) {
        self.running = true;
        self.ended_at_ms = None;
    }

    /// The shot completed at `now_ms`: the after-shot phase starts.
    pub fn shot_ended(&mut self, now_ms: u64) {
        self.running = false;
        self.ended_at_ms = Some(now_ms);
    }

    /// Whether a shot is running, as far as the tile knows.
    #[must_use]
    pub fn running(&self) -> bool {
        self.running
    }

    /// A cup-scale reading of `g` grams: at or below zero after a shot, the
    /// cup came off and the after-shot phase is over until the next shot.
    pub fn cup_reading(&mut self, g: f32) {
        if !self.running && g.is_finite() && g <= AT_ZERO_G {
            self.ended_at_ms = None;
        }
    }

    /// What the tile shows at `now_ms`.
    #[must_use]
    pub fn shows(&self, now_ms: u64, ctx: WeightChipContext) -> WeightChipShows {
        if ctx.dose == DosePresence::None || ctx.recipe_run {
            return WeightChipShows::Scale;
        }
        if self.running {
            return WeightChipShows::Cup;
        }
        if self
            .ended_at_ms
            .is_some_and(|end| now_ms.saturating_sub(end) < WEIGHT_CHIP_AFTER_SHOT_MS)
        {
            return WeightChipShows::CupAfterShot;
        }
        match ctx.dose {
            DosePresence::Gone => WeightChipShows::DoseGone,
            _ => WeightChipShows::Dose,
        }
    }
}

/// One step of a [`weight_chip_json`] replay.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
enum ChipStep {
    /// A shot started.
    ShotStarted,
    /// The shot completed at `atMs`.
    ShotEnded { at_ms: u64 },
    /// A cup-scale reading.
    Cup { g: f32 },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChipReplay {
    #[serde(default)]
    steps: Vec<ChipStep>,
    now_ms: u64,
    #[serde(default)]
    context: WeightChipContext,
}

/// [`WeightChip`] over JSON, for the conformance suite: `{ steps: [
/// {kind: "shotStarted"} | {kind: "shotEnded", atMs} | {kind: "cup", g} ],
/// nowMs, context?: { dose: "none" | "gone" | "connected", recipeRun } }`
/// in, `{ shows }` out.
///
/// # Errors
/// On malformed input.
pub fn weight_chip_json(input_json: &str) -> Result<String, String> {
    let replay: ChipReplay = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let mut chip = WeightChip::default();
    for step in replay.steps {
        match step {
            ChipStep::ShotStarted => chip.shot_started(),
            ChipStep::ShotEnded { at_ms } => chip.shot_ended(at_ms),
            ChipStep::Cup { g } => chip.cup_reading(g),
        }
    }
    serde_json::to_string(&WeightChipView {
        shows: chip.shows(replay.now_ms, replay.context),
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOSE: WeightChipContext = WeightChipContext {
        dose: DosePresence::Connected,
        recipe_run: false,
    };

    fn after_shot(end: u64) -> WeightChip {
        let mut c = WeightChip::default();
        c.shot_started();
        c.shot_ended(end);
        c
    }

    #[test]
    fn the_after_shot_phase_ends_at_30_s() {
        let c = after_shot(1_000);
        assert_eq!(c.shows(30_999, DOSE), WeightChipShows::CupAfterShot);
        assert_eq!(c.shows(31_000, DOSE), WeightChipShows::Dose);
    }

    #[test]
    fn the_cup_off_edge_is_at_zero_inclusive() {
        let mut c = after_shot(0);
        c.cup_reading(AT_ZERO_G + 0.01);
        assert_eq!(c.shows(1, DOSE), WeightChipShows::CupAfterShot);
        c.cup_reading(AT_ZERO_G);
        assert_eq!(c.shows(1, DOSE), WeightChipShows::Dose);
    }

    #[test]
    fn readings_during_the_shot_never_end_it() {
        let mut c = WeightChip::default();
        c.shot_started();
        c.cup_reading(-50.0);
        assert_eq!(c.shows(0, DOSE), WeightChipShows::Cup);
    }

    #[test]
    fn a_non_finite_reading_is_no_cup_off() {
        let mut c = after_shot(0);
        c.cup_reading(f32::NAN);
        assert_eq!(c.shows(1, DOSE), WeightChipShows::CupAfterShot);
    }
}
