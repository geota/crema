//! Brew's one weight tile with two scales (#665, #666; the owner's Option A,
//! "one dynamic chip"): which scale it follows now. Display only: nothing
//! here reaches the stop, the yield or the shot record.
//!
//! - **One scale** (no dose scale, or none connected yet this launch): today's
//!   tile on the cup scale, [`WeightChipShows::Scale`]. The same for a live
//!   recipe run between shots: the tile is then the run's own, on the scale
//!   it weighs on. The same too while the next cup's recipe asks for a tare
//!   ("Lift the cup or tare to start on the pour"): that is the cup scale's.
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
//!
//! [`weight_tile_tap`] is what a tap on that tile does, in profile and recipe
//! mode alike (`planning/specs/shared-brew-tiles.md`): the shells ask it for
//! every tap on a Brew weight, so neither mode can lose or gain one by itself.
//! It sends nothing.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::container::DeviceRole;
use crate::dose_steady::AT_ZERO_G;
use crate::recipe_rules::MachineSession;
use crate::scale_buttons::ScaleRole;

/// How long the tile stays on the cup after a shot when the cup stays on, ms.
pub const WEIGHT_CHIP_AFTER_SHOT_MS: u64 = 30_000;

/// Which scale Brew's weight tile follows, and why.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeightChipShows {
    /// Today's tile on the cup scale: one scale, the dose scale not
    /// connected yet this launch, a live recipe run between shots, or a
    /// recipe that asks for its tare.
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
    /// A recipe run is live (running or paused).
    pub recipe_run: bool,
    /// Brew says "Lift the cup or tare to start on the pour": the picked
    /// recipe waits for the cup scale to be cleared.
    pub asks_tare: bool,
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
        if ctx.dose == DosePresence::None {
            return WeightChipShows::Scale;
        }
        if self.running {
            return WeightChipShows::Cup;
        }
        if ctx.recipe_run || ctx.asks_tare {
            return WeightChipShows::Scale;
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
/// nowMs, context?: { dose: "none" | "gone" | "connected", recipeRun,
/// asksTare } }`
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

/// Where Brew is with a recipe.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightTileRecipe {
    /// A profile is picked.
    #[default]
    Profile,
    /// A recipe, before Start or after Done.
    Before,
    /// A recipe's run, running or paused.
    Live,
}

/// What [`weight_tile_tap`] reads. On a remote, the hub's.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WeightTileInput {
    /// The scale the tile shows.
    pub scale: ScaleRole,
    /// That scale is connected.
    pub connected: bool,
    /// The DE1 pulls a shot.
    pub shot: bool,
    /// The DE1 pours hot water.
    pub hot_water: bool,
    pub recipe: WeightTileRecipe,
    /// The scale the live run weighs on.
    pub weighs_on: DeviceRole,
    /// The flow asked for that the DE1 hasn't begun.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starting: Option<MachineSession>,
    /// The hot water after the shot counts down.
    pub water_counting: bool,
    /// The live run is on a step made by hand.
    pub hand_step: bool,
}

/// What a tap on the weight tile does.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeightTileAct {
    /// Tares the scale the tile shows, with today's command.
    Tare,
    /// Sends nothing and says that a shot is running.
    Shot,
    /// Sends nothing and says that hot water is pouring.
    HotWater,
    /// Sends nothing and says [`WeightTileTap::message`].
    Recipe,
    /// Not a button.
    Nothing,
}

/// [`weight_tile_tap`]'s answer. Crosses the FFI as JSON.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightTileTap {
    pub act: WeightTileAct,
    /// Why not, for [`WeightTileAct::Recipe`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// As a scale's own button says it (`ButtonRefusal::TareInRecipe`).
pub const TARGETS_WOULD_SHIFT: &str = "Can’t tare mid-brew · the targets would shift";

/// What a tap on Brew's weight tile does: one rule for a profile and a
/// recipe.
///
/// - **The dose scale** is tared whatever the DE1 does, except under a live
///   run that weighs on it.
/// - **The brew scale** is never tared in a live recipe, nor while a recipe's
///   shot or water is about to start: it would shift the targets or call off
///   the water.
#[must_use]
pub fn weight_tile_tap(i: &WeightTileInput) -> WeightTileTap {
    let act = |act| WeightTileTap { act, message: None };
    let refused = |why: &str| WeightTileTap {
        act: WeightTileAct::Recipe,
        message: Some(why.to_owned()),
    };
    let live = i.recipe == WeightTileRecipe::Live;
    if !i.connected {
        return act(WeightTileAct::Nothing);
    }
    if i.scale == ScaleRole::Dose {
        return if live && i.weighs_on == DeviceRole::DoseScale {
            refused(TARGETS_WOULD_SHIFT)
        } else {
            act(WeightTileAct::Tare)
        };
    }
    if i.shot {
        return act(WeightTileAct::Shot);
    }
    if i.recipe == WeightTileRecipe::Profile {
        // The core itself refuses it while hot water pours.
        return act(WeightTileAct::Tare);
    }
    if live && i.hot_water {
        return act(WeightTileAct::HotWater);
    }
    if i.water_counting || i.starting == Some(MachineSession::Water) {
        return refused("Can’t tare now · the water is about to start");
    }
    if i.starting == Some(MachineSession::Shot) {
        return refused("Can’t tare now · the shot is about to start");
    }
    if live {
        return refused(if i.hand_step {
            TARGETS_WOULD_SHIFT
        } else {
            "Can’t tare now · the recipe uses this scale"
        });
    }
    // Before Start and after Done, as in a profile: the core refuses it while
    // hot water pours.
    act(WeightTileAct::Tare)
}

/// [`weight_tile_tap`] over JSON: a [`WeightTileInput`] in, a
/// [`WeightTileTap`] out.
///
/// # Errors
/// On malformed input.
pub fn weight_tile_tap_json(input_json: &str) -> Result<String, String> {
    let input: WeightTileInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&weight_tile_tap(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOSE: WeightChipContext = WeightChipContext {
        dose: DosePresence::Connected,
        recipe_run: false,
        asks_tare: false,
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

    /// Every input: the brew scale is never tared in a live recipe, nor with a
    /// recipe's shot or water about to start; the dose scale is, unless the
    /// live run weighs on it.
    #[test]
    fn no_live_recipe_tares_the_brew_scale() {
        use WeightTileRecipe::{Before, Live, Profile};
        let bools = [false, true];
        let starts = [
            None,
            Some(MachineSession::Shot),
            Some(MachineSession::Steam),
            Some(MachineSession::Water),
        ];
        for scale in [ScaleRole::Cup, ScaleRole::Dose] {
            for recipe in [Profile, Before, Live] {
                for weighs_on in [DeviceRole::CupScale, DeviceRole::DoseScale] {
                    for starting in starts {
                        for bits in 0..32_u8 {
                            let bit = |n: u8| bools[usize::from(bits >> n & 1)];
                            let i = WeightTileInput {
                                scale,
                                connected: bit(0),
                                shot: bit(1),
                                hot_water: bit(2),
                                water_counting: bit(3),
                                hand_step: bit(4),
                                recipe,
                                weighs_on,
                                starting,
                            };
                            let tap = weight_tile_tap(&i);
                            let may = match scale {
                                ScaleRole::Cup => {
                                    let begins = i.water_counting
                                        || matches!(
                                            starting,
                                            Some(MachineSession::Shot | MachineSession::Water)
                                        );
                                    !i.shot && (recipe == Profile || (recipe == Before && !begins))
                                }
                                ScaleRole::Dose => {
                                    recipe != Live || weighs_on != DeviceRole::DoseScale
                                }
                            };
                            assert_eq!(tap.act == WeightTileAct::Tare, may && i.connected, "{i:?}");
                            assert_eq!(
                                tap.message.is_some(),
                                tap.act == WeightTileAct::Recipe,
                                "{i:?}"
                            );
                            assert_eq!(tap.act == WeightTileAct::Nothing, !i.connected, "{i:?}");
                        }
                    }
                }
            }
        }
    }
}
