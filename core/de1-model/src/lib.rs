//! A small simulator of the DE1, the cup, the scale, the link and the shell's
//! write lanes, for driving the real [`CremaCore`](de1_app::CremaCore) through
//! its public API. The invariants it checks are in `INVARIANTS.md`.
//!
//! The simulator is parameterised ([`De1Params`]) because the machine's
//! behaviour isn't fully known yet: whether `Ending` appears, how late, and
//! whether Preinfusion is reported all vary. [`World`] runs one simulated
//! session on a deterministic 100 ms clock and checks the invariants in
//! [`invariants`] as it goes. There are no threads and no wall clock.
//!
//! Most of the design's invariants need the session and trust types that later
//! PRs add, or don't hold yet: [`Invariant::status`] says which are enforced
//! today and which PR turns the rest on.

pub mod invariants;
pub mod sim;
pub mod world;

pub use invariants::{Invariant, Status, Violation};
pub use sim::{
    De1Params, Ending, Reading, ScaleCounts, ScaleMode, ScalePace, SimCup, SimDe1, SimLane,
    SimLink, SimScale,
};
pub use world::{Coverage, MILK_JUG_G, Op, STEP_MILK_G, STEP_STEAM_C, World};
