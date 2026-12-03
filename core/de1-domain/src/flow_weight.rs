//! The cup weight estimated from the DE1's own flow, for a shot with no scale.
//!
//! Decenza's `FlowScale` (`Decenza/src/ble/scales/flowscale.cpp:34-71`, GPL-3.0)
//! integrates the group flow over the flowing phases and takes off the water
//! the puck and the group keep:
//!
//! ```text
//! cup_g = max(0, Σ flow·dt − (0.95 × dose + 6 g))
//! ```
//!
//! Its empirical retention has a fixed ~6 g (group head, shower screen,
//! basket) and a dose-proportional ~0.95 × dose (the puck), validated at 22 g
//! (26.9 g predicted vs 26.6 g) and 14.5 g (19.8 g vs 19.5 g), ±0.5 g during
//! the pour. Water is counted 1 ml to 1 g, as Decenza does, through the one
//! density constant ([`CUP_DENSITY`]).
//!
//! Only the phases where water reaches the puck count, as Decenza's
//! `MachineState::isFlowing` (`machinestate.cpp:99-118`): an espresso's
//! preinfusion and pour. Preheat (FinalHeating runs 1 to 3.4 ml/s through the
//! group at 0 bar with nothing reaching the cup) and the ending don't.
//!
//! An estimate is never a scale weight: the core carries it on fields of its
//! own, it never trains the drip model (Decenza `shottimingcontroller.cpp:769`,
//! "FlowScale still SERVES SAW; it just must never train it"), and it is never
//! uploaded as the shot's weight.

use de1_protocol::{MachineState, SubState};

use crate::flow_calibration::CUP_DENSITY;
use crate::profile::BeverageType;

/// Whether a profile of `beverage` gets an estimate: an espresso one (manual
/// included). The DE1's flow is the pump's estimate, and it reads poorly at
/// the low resistance of a pour-over, a cleaning or a calibration profile.
#[must_use]
pub fn estimates_cup_weight(beverage: BeverageType) -> bool {
    matches!(beverage, BeverageType::Espresso | BeverageType::Manual)
}

/// Water kept back from the cup, grams: `per_dose × dose + base_g`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetentionModel {
    /// Grams kept per gram of dose: the puck.
    pub per_dose: f32,
    /// Grams kept whatever the dose: group head, shower screen, basket.
    pub base_g: f32,
}

/// Decenza's empirical retention (`flowscale.cpp:51-63`): `0.95 × dose + 6 g`.
pub const DECENZA_RETENTION: RetentionModel = RetentionModel {
    per_dose: 0.95,
    base_g: 6.0,
};

impl RetentionModel {
    /// The water kept back for `dose_g`, grams.
    #[must_use]
    pub fn retained_g(&self, dose_g: f32) -> f32 {
        self.per_dose * dose_g + self.base_g
    }

    /// The cup weight after `poured_ml` reached the puck, grams, clamped at 0.
    #[must_use]
    pub fn cup_g(&self, poured_ml: f32, dose_g: f32) -> f32 {
        (poured_ml * CUP_DENSITY - self.retained_g(dose_g)).max(0.0)
    }
}

/// Whether water flowing in `state`/`substate` reaches the puck: an espresso's
/// preinfusion or pour, or a substate the core doesn't know (which counts as
/// flowing everywhere else in the core).
#[must_use]
pub fn counts_toward_cup(state: MachineState, substate: SubState) -> bool {
    state == MachineState::Espresso
        && matches!(
            substate,
            SubState::Preinfusion | SubState::Pouring | SubState::Unknown
        )
}

/// One shot's flow-estimated cup weight. Sans-IO: the caller feeds each
/// sample's integrated volume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowWeightEstimator {
    dose_g: f32,
    model: RetentionModel,
    poured_ml: f32,
}

impl FlowWeightEstimator {
    /// A shot of `dose_g`, or `None` without a usable dose: the puck's share
    /// is most of the retention, so with no dose there is no estimate.
    #[must_use]
    pub fn new(dose_g: Option<f32>, model: RetentionModel) -> Option<FlowWeightEstimator> {
        let dose_g = dose_g.filter(|d| d.is_finite() && *d > 0.0)?;
        Some(FlowWeightEstimator {
            dose_g,
            model,
            poured_ml: 0.0,
        })
    }

    /// Add a sample's volume, ml, when it reached the puck.
    pub fn add(&mut self, ml: f32, reaches_puck: bool) {
        if reaches_puck && ml.is_finite() && ml > 0.0 {
            self.poured_ml += ml;
        }
    }

    /// The water that reached the puck so far, ml.
    #[must_use]
    pub fn poured_ml(&self) -> f32 {
        self.poured_ml
    }

    /// The estimated cup weight, grams.
    #[must_use]
    pub fn cup_g(&self) -> f32 {
        self.model.cup_g(self.poured_ml, self.dose_g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_matches_decenzas_validation_points() {
        // flowscale.cpp:58-60: 22 g → 26.9 g, 14.5 g → 19.8 g (rounded).
        assert!((DECENZA_RETENTION.retained_g(22.0) - 26.9).abs() < 0.01);
        assert!((DECENZA_RETENTION.retained_g(14.5) - 19.775).abs() < 0.01);
    }

    #[test]
    fn the_cup_is_what_passed_the_retention_and_never_negative() {
        let mut e = FlowWeightEstimator::new(Some(18.0), DECENZA_RETENTION).unwrap();
        e.add(10.0, true);
        assert_eq!(e.cup_g(), 0.0, "the puck takes the first 23.1 g");
        e.add(50.0, true);
        assert!((e.cup_g() - (60.0 - 23.1)).abs() < 1e-4);
    }

    #[test]
    fn water_that_misses_the_puck_does_not_count() {
        let mut e = FlowWeightEstimator::new(Some(18.0), DECENZA_RETENTION).unwrap();
        e.add(30.0, false);
        e.add(f32::NAN, true);
        e.add(-3.0, true);
        assert_eq!(e.poured_ml(), 0.0);
    }

    #[test]
    fn no_dose_no_estimate() {
        assert!(FlowWeightEstimator::new(None, DECENZA_RETENTION).is_none());
        assert!(FlowWeightEstimator::new(Some(0.0), DECENZA_RETENTION).is_none());
        assert!(FlowWeightEstimator::new(Some(f32::NAN), DECENZA_RETENTION).is_none());
    }

    #[test]
    fn only_espresso_profiles_get_an_estimate() {
        assert!(estimates_cup_weight(BeverageType::Espresso));
        assert!(estimates_cup_weight(BeverageType::Manual));
        assert!(!estimates_cup_weight(BeverageType::Pourover));
        assert!(!estimates_cup_weight(BeverageType::Cleaning));
        assert!(!estimates_cup_weight(BeverageType::Calibrate));
    }

    #[test]
    fn only_an_espressos_preinfusion_and_pour_reach_the_puck() {
        use MachineState as M;
        use SubState as S;
        assert!(counts_toward_cup(M::Espresso, S::Preinfusion));
        assert!(counts_toward_cup(M::Espresso, S::Pouring));
        assert!(counts_toward_cup(M::Espresso, S::Unknown));
        assert!(!counts_toward_cup(M::Espresso, S::FinalHeating));
        assert!(!counts_toward_cup(M::Espresso, S::Heating));
        assert!(!counts_toward_cup(M::Espresso, S::Ending));
        assert!(!counts_toward_cup(M::HotWater, S::Pouring));
    }
}
