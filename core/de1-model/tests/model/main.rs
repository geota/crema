//! The model test: generated op sequences against the real core.
//!
//! One test binary, in modules: the generators, the known-failure list, the
//! property tests, and the hand-built pins by topic.

use de1_domain::StopReason;
use de1_model::{De1Params, Ending, Invariant, Op, ScaleMode, ScalePace, Status, World};
use de1_protocol::{MachineState, SubState};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

mod capture;
mod dose;
mod generator;
mod known;
mod milk;
mod nightly;
mod pins;
mod preheat;
mod properties;
mod retention;

use capture::*;
use generator::*;
use known::*;
use pins::*;
use retention::*;
