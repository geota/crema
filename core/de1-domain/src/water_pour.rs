//! What a hot-water pour shows while it runs (`planning/specs/water-pour-display.md`):
//! how much was asked for, how much was added, and how far that number can be
//! trusted. Display only. Words, units and progress are the shells'.
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// What [`WaterPourView::added_g`] was read from.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterPourSource {
    /// The scale, zeroed for this water.
    Scale,
    /// The DE1's measured flow, or the last trusted reading plus the flow
    /// since: shown as "about".
    Estimate,
}

/// What stands in for the weight stop. It says nothing of where the DE1
/// itself would stop, which Crema can't promise.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterPourStatus {
    /// Crema stops on its estimate, or at the measured volume: "Using
    /// estimated water. The scale's weight can't be used."
    EstimatedStop,
    /// Crema has no stop of its own at the target: "Check the cup. Stop by
    /// hand if needed."
    CheckCup,
}

/// The hot-water pour now running. There is none unless the DE1 reports hot
/// water. It sits beside the recipe run, so plain hot water has it too.
///
/// [`source`](Self::source) and [`status`](Self::status) are separate facts:
/// the amount can be an estimate while the weight stop works, and the reverse.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WaterPourView {
    /// The grams asked for, fixed when the pour began. `None` in time mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_g: Option<f32>,
    /// The seconds asked for in time mode, fixed when the pour began. With
    /// neither target the pour has no limit, or none is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_s: Option<f32>,
    /// Water added by this pour, grams: never what else is in the cup.
    /// `None` before any is known, and for a pour first seen midway.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_g: Option<f32>,
    /// Where [`Self::added_g`] comes from; `None` without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<WaterPourSource>,
    /// The line under the amount, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<WaterPourStatus>,
}
