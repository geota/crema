//! About how long a profile's shot takes: the phone Ready card's "Est. time"
//! (#1132).
//!
//! The card used to add up the steps' times. Many steps end sooner, on a
//! pressure, a flow or a weight, so their time is only a limit: Gagné's
//! Adaptive Allongé added up to 2305 s. [`estimated_shot_seconds`] works from
//! the profile alone:
//!
//! - A flow step with a volume limit takes at most volume ÷ flow.
//! - In an espresso profile a flow step takes at most the yield ÷ flow, plus
//!   3 s, and never less than 10 s by this rule. Decenza's profile graph has
//!   the same rule and numbers (`estimateFrameDuration`), and decaid's Decent
//!   profile tool also divides the target weight by the flow. The other
//!   beverages are left out because a profile without a yield reaches the
//!   shells as 36 g ([`crate::crema_profile::from_wire`]).
//! - Some steps' time is still only a limit: one with an exit or an exit
//!   weight, and an espresso's last step when it holds a pressure for a minute
//!   or more (the yield ends it). When they are more than half of the total,
//!   the total says little, and there is no estimate.

use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::profile::{BeverageType, Pump};

/// Added to yield ÷ flow, seconds (Decenza's number).
const YIELD_LAG_S: f32 = 3.0;
/// Yield ÷ flow never cuts a step below this, seconds (Decenza's number).
const YIELD_CAP_MIN_S: f32 = 10.0;
/// A last pressure step this long is a limit, seconds (Decenza's long pour).
const LONG_POUR_S: f32 = 60.0;

/// What [`estimated_shot_seconds`] reads of a
/// [`CremaProfile`](crate::crema_profile::CremaProfile). Each shell passes its
/// own profile JSON; the fields not named here are ignored. The yield is
/// required: a shell that leaves out default values must not read as "no yield".
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotTimeProfile {
    #[serde(default)]
    segments: Vec<ShotTimeSegment>,
    yield_out: f32,
    #[serde(default)]
    beverage_type: BeverageType,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ShotTimeSegment {
    mode: Option<Pump>,
    target: f32,
    time: f32,
    exit: Option<IgnoredAny>,
    volume_limit_ml: Option<f32>,
    weight: Option<f32>,
}

/// About how many seconds `profile`'s shot takes, or `None` when the step
/// times don't say (see the module docs).
#[must_use]
pub fn estimated_shot_seconds(profile: &ShotTimeProfile) -> Option<u32> {
    let espresso = profile.beverage_type == BeverageType::Espresso;
    let last = profile.segments.iter().rposition(|s| s.time > 0.0)?;
    let (mut total, mut limits) = (0.0_f32, 0.0_f32);
    for (i, s) in profile.segments.iter().enumerate().take(last + 1) {
        let flow = (s.mode == Some(Pump::Flow) && s.target > 0.0).then_some(s.target);
        let mut time = s.time.max(0.0);
        if let Some(flow) = flow {
            if let Some(ml) = s.volume_limit_ml.filter(|ml| *ml > 0.0) {
                time = time.min(ml / flow);
            }
            if espresso && profile.yield_out > 0.0 {
                time = time.min((profile.yield_out / flow + YIELD_LAG_S).max(YIELD_CAP_MIN_S));
            }
        }
        let held_to_the_yield = espresso && i == last && flow.is_none() && time >= LONG_POUR_S;
        if s.exit.is_some() || s.weight.is_some_and(|w| w > 0.0) || held_to_the_yield {
            limits += time;
        }
        total += time;
    }
    // A `u32` cast saturates, and the total is never negative.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (limits <= total / 2.0).then_some(total.round() as u32)
}

/// JSON-bridged [`estimated_shot_seconds`]: a profile's JSON in, whole seconds
/// or `null` out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn estimated_shot_seconds_json(input_json: &str) -> Result<String, String> {
    let profile: ShotTimeProfile = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&estimated_shot_seconds(&profile)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::builtin_profiles;
    use crate::crema_profile::from_wire;

    /// The estimate of the built-in titled `title`, as a shell asks for it.
    fn builtin(title: &str) -> Option<u32> {
        let wire = builtin_profiles()
            .iter()
            .find(|p| p.title == title)
            .unwrap_or_else(|| panic!("no built-in {title}"));
        let json = serde_json::to_string(&from_wire(wire)).unwrap();
        serde_json::from_str(&estimated_shot_seconds_json(&json).unwrap()).unwrap()
    }

    #[test]
    fn step_limits_alone_give_no_estimate() {
        for title in [
            "Gagné/Adaptive Allongé 94C v1.0",
            "Gagné/Adaptive Shot 92C v1.0",
            "Londonium",
            "Damian's LRv2",
            "TurboTurbo",
            "A-Flow / default-like-dflow",
        ] {
            assert_eq!(builtin(title), None, "{title}");
        }
    }

    #[test]
    fn profiles_with_set_times_keep_an_estimate() {
        for (title, seconds) in [
            ("Default", 51),
            ("E61 espresso machine", 37),
            ("Blooming Espresso", 76),
            ("Flow profile for straight espresso", 33),
            ("Rao Allongé", 35),
            // No yield of its own: the 36 g it reaches the shells with must
            // not cut its pours.
            ("Pour over basket/V60 20g in, 340g out", 150),
            ("Tea/in a basket", 167),
        ] {
            assert_eq!(builtin(title), Some(seconds), "{title}");
        }
    }

    #[test]
    fn a_profile_without_its_yield_is_refused() {
        assert!(estimated_shot_seconds_json(r#"{"segments":[]}"#).is_err());
    }

    /// No built-in coffee shows a shot of more than two and a half minutes.
    #[test]
    fn no_builtin_espresso_is_far_too_long() {
        for p in builtin_profiles() {
            if p.beverage_type == BeverageType::Espresso {
                let s = builtin(&p.title);
                assert!(s.is_none_or(|s| s <= 150), "{}: {s:?}", p.title);
            }
        }
    }
}
