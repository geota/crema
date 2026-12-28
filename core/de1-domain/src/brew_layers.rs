//! The levels every shot value resolves through (settings-layering §2.3,
//! #659): **this cup › profile › app defaults**, per value. The recipe level
//! sits between this cup and the profile once the recipes work adds it; bags
//! hold no shot values.
//!
//! [`resolve_cup`] is the one function both shells read the next cup's dose,
//! yield, brew temperature and pre-infusion from, each with the level it came
//! from and a note ([`Sourced`]), so neither shell computes a fallback of its
//! own. When this cup's one-off changes end is `de1-app`'s cup state
//! ([`crate::cup_end`] holds its rule).
//!
//! - **Each level stores only what it changes.** This cup's changes are
//!   normalised against the level below ([`normalize_cup_changes`]): a change
//!   equal to it is no change.
//! - **Dose.** At the cup level the newer of the typed dose and an unspent
//!   reading wins ([`cup_dose`]): a new weigh beats a typed value, and typing
//!   beats an older weigh. A reading resolves with [`SourceNote::Weighed`]; a
//!   spent one no longer wins and leaves [`SourceNote::Used`] on the dose.
//! - **Derived values are computed, never stored.** A ratio yield is
//!   dose × ratio, with [`SourceNote::Derived`]; a ratio with no usable dose
//!   falls back to the profile's grams, never 0 ([`resolve_yield_g`]).
//! - **No profile.** The dose, temperature and pre-infusion are the app
//!   defaults, and the yield is the default ratio × the dose. No hardcoded
//!   18 g, × 2 or 93 °C.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bounds::quick_control_bounds;
use crate::crema_profile::{BrewDefaults, CremaProfile, blank_profile};
use crate::effective_profile::{
    CupChanges, brew_temp_anchor, normalize_cup_changes, preinfusion_seconds,
};
use crate::yield_target::{YieldMode, YieldTarget, resolve_yield_g};

/// Where a resolved value came from (settings-layering §2.1). `Recipe`,
/// `Bag` and `Machine` are named for the levels the later work adds;
/// [`resolve_cup`] returns `Cup`, `Profile` or `Default` today.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// This cup's one-off change or reading.
    Cup,
    /// The armed recipe's step.
    Recipe,
    /// The bag (grind and grinder settings only).
    Bag,
    /// The active profile.
    Profile,
    /// The machine settings (steam, water, flush).
    Machine,
    /// The app defaults (Settings › Brew defaults).
    Default,
}

/// What a value's source line adds (settings-layering §4.1).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceNote {
    /// A scale reading ("weighed on Lunar").
    Weighed,
    /// Computed from other values ("= 1:2 × 18.3").
    Derived,
    /// A reading spent by a finished cup ("last weighed 18.2 g"): it no
    /// longer wins.
    Used,
    /// A reading too old to use (the readings window, #664).
    Stale,
}

/// A resolved value with its level and note.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sourced<T> {
    /// The value.
    pub value: T,
    /// The level it came from.
    pub from: Level,
    /// What its source line adds, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<SourceNote>,
}

/// A dose scale's reading for this cup (#664 fills it).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoseReading {
    /// The weighed dose, grams.
    pub g: f32,
    /// When it was weighed, Unix ms (wall clock), for display only.
    #[typeshare(serialized_as = "U64")]
    pub at_ms: u64,
    /// Its place in this cup's dose order ([`CupState::seq`](crate::CupState::seq)):
    /// the newer of it and a typed dose wins, whatever the wall clock did.
    #[typeshare(serialized_as = "U64")]
    #[serde(default)]
    pub seq: u64,
    /// Spent by a finished cup: shown as "last weighed", no longer used.
    #[serde(default)]
    pub spent: bool,
}

/// What [`resolve_cup`] reads.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CupInputs {
    /// This cup's one-off changes (applied only while the cup's profile is
    /// the active one; the caller passes none when the cup is set aside).
    pub changes: CupChanges,
    /// The typed dose's place in the dose order (compared with the
    /// reading's `seq`); `None` = unknown, which any reading beats.
    #[typeshare(serialized_as = "Option<U64>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_typed_seq: Option<u64>,
    /// The active profile; `None` = no profile (the app defaults apply).
    #[typeshare(serialized_as = "Json")]
    pub profile: Option<CremaProfile>,
    /// The dose scale's reading, if any.
    pub dose_reading: Option<DoseReading>,
    /// The app defaults (`CommonSettings.default_*`).
    pub defaults: BrewDefaults,
}

/// Every shot value of the next cup, each with its source.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCup {
    /// Dose, grams.
    pub dose: Sourced<f32>,
    /// Yield target, grams: what the shot stops at.
    pub yield_g: Sourced<f32>,
    /// The yield as the winning level stores it, grams or ratio (the
    /// `g | 1:x` toggle's state).
    pub yield_target: YieldTarget,
    /// Brew temperature, °C (the profile's anchor, or this cup's).
    pub brew_temp: Sourced<f32>,
    /// Pre-infusion, seconds.
    pub preinf: Sourced<f32>,
    /// A spent reading's grams, for "last weighed 18.2 g".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_weighed_g: Option<f32>,
}

/// What a recipe's next Shot step would start with now, for the ready card's
/// preview: its own profile, not the one picked on Brew.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeShotPreview {
    /// The Shot step.
    pub step_id: String,
    /// The profile its shot runs: the step's, with the step's values and
    /// this cup's in it.
    #[typeshare(serialized_as = "Json")]
    pub profile: CremaProfile,
    /// The shot's values, each with its source.
    pub cup: ResolvedCup,
}

/// The hub's cup as its config snapshot carries it to a paired remote
/// (#663): this cup's changes, and the next cup they resolve to with each
/// value's source. A remote shows `resolved` and lays its unanswered edits
/// over `changes`; it has no cup of its own while paired.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubCup {
    /// This cup's changes on the hub.
    pub changes: crate::CupChanges,
    /// The next cup as the hub resolves it.
    pub resolved: ResolvedCup,
}

fn usable(v: f32) -> bool {
    v.is_finite() && v > 0.0
}

/// This cup's dose: the newer of the typed dose and an unspent reading, and
/// whether the reading won. "Newer" is the order they arrived in (`seq`),
/// never the wall clock, which can step. Typing wins only when it came after
/// the weigh; a typed dose of unknown order loses to any reading.
#[must_use]
pub fn cup_dose(
    typed: Option<f32>,
    typed_seq: Option<u64>,
    reading: Option<&DoseReading>,
) -> Option<(f32, bool)> {
    let typed = typed.filter(|g| usable(*g)).map(|g| {
        let range = quick_control_bounds().dose_g;
        range.clamp_or(g, g)
    });
    let reading = reading.filter(|r| !r.spent && usable(r.g));
    match (typed, reading) {
        (Some(t), Some(r)) if typed_seq.is_some_and(|seq| seq > r.seq) => Some((t, false)),
        (_, Some(r)) => Some((r.g, true)),
        (Some(t), None) => Some((t, false)),
        (None, None) => None,
    }
}

/// The level below this cup when there is no profile: a profile built from
/// the app defaults, whose yield is the default ratio (so a typed dose moves
/// it).
fn defaults_base(defaults: &BrewDefaults) -> CremaProfile {
    CremaProfile {
        id: String::new(),
        yield_mode: YieldMode::Ratio,
        target_ratio: defaults.ratio,
        ..blank_profile(defaults)
    }
}

/// Resolve the next cup's shot values (see the module docs).
#[must_use]
pub fn resolve_cup(input: &CupInputs) -> ResolvedCup {
    let (base, base_level) = match &input.profile {
        Some(p) => (p.clone(), Level::Profile),
        None => (defaults_base(&input.defaults), Level::Default),
    };
    let reading = input.dose_reading.filter(|r| usable(r.g));
    let last_weighed_g = reading.filter(|r| r.spent).map(|r| r.g);
    let used = last_weighed_g.map(|_| SourceNote::Used);
    let won = cup_dose(input.changes.dose, input.dose_typed_seq, reading.as_ref());

    // Normalise against the level below at the dose that will run, so "the
    // profile's own" is judged in grams at the effective dose (#735).
    let changes = normalize_cup_changes(
        &base,
        &CupChanges {
            dose: won.map(|(g, _)| g),
            ..input.changes
        },
    );

    let dose = match won {
        // A reading wins as weighed, even when it equals the profile's dose.
        Some((g, true)) => Sourced {
            value: g,
            from: Level::Cup,
            note: Some(SourceNote::Weighed),
        },
        // A typed dose equal to the level below is no change, unless it was
        // typed over a reading (then it is the cup's).
        Some((g, false)) if changes.dose.is_some() || reading.is_some_and(|r| !r.spent) => {
            Sourced {
                value: g,
                from: Level::Cup,
                note: used,
            }
        }
        _ => Sourced {
            value: base.dose,
            from: base_level,
            note: used,
        },
    };

    let (yield_target, yield_from) = match changes.yield_target() {
        Some(t) => (t, Level::Cup),
        None => (base.own_yield_target(), base_level),
    };
    let grams = resolve_yield_g(yield_target, Some(dose.value), base.yield_out);
    let derived = matches!(yield_target, YieldTarget::Ratio(r) if usable(r) && usable(dose.value));
    let yield_g = match yield_target {
        YieldTarget::Ratio(_) if !derived => Sourced {
            // A ratio with nothing to multiply: the profile's grams.
            value: grams,
            from: base_level,
            note: None,
        },
        _ => Sourced {
            value: grams,
            from: yield_from,
            note: derived.then_some(SourceNote::Derived),
        },
    };

    let brew_temp = match changes.brew_temp {
        Some(t) => Sourced {
            value: t,
            from: Level::Cup,
            note: None,
        },
        None => Sourced {
            value: brew_temp_anchor(&base),
            from: base_level,
            note: None,
        },
    };
    let preinf = match changes.preinf {
        Some(s) => Sourced {
            value: s,
            from: Level::Cup,
            note: None,
        },
        None => Sourced {
            value: preinfusion_seconds(&base),
            from: base_level,
            note: None,
        },
    };

    ResolvedCup {
        dose,
        yield_g,
        yield_target,
        brew_temp,
        preinf,
        last_weighed_g,
    }
}

/// JSON-bridged [`resolve_cup`]: a [`CupInputs`] JSON in, a [`ResolvedCup`]
/// JSON out. The shared conformance suite replays it on every shell.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn resolve_cup_json(input_json: &str) -> Result<String, String> {
    let input: CupInputs = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&resolve_cup(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grams_profile(dose: f32, yield_g: f32) -> CremaProfile {
        CremaProfile {
            id: "grams".to_owned(),
            dose,
            yield_out: yield_g,
            ..blank_profile(&BrewDefaults::default())
        }
    }

    fn ratio_profile(dose: f32, ratio: f32) -> CremaProfile {
        CremaProfile {
            id: "ratio".to_owned(),
            dose,
            yield_mode: YieldMode::Ratio,
            target_ratio: ratio,
            ..blank_profile(&BrewDefaults::default())
        }
        .with_ratio_yield()
    }

    fn on(profile: CremaProfile) -> CupInputs {
        CupInputs {
            profile: Some(profile),
            ..CupInputs::default()
        }
    }

    /// A reading at wall-clock `at_ms`, `at_ms / 1000` in the dose order.
    fn weigh(g: f32, at_ms: u64) -> Option<DoseReading> {
        Some(DoseReading {
            g,
            at_ms,
            seq: at_ms / 1000,
            spent: false,
        })
    }

    #[test]
    fn typed_dose_beats_older_weigh() {
        let cup = resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(18.0),
                ..CupChanges::default()
            },
            dose_typed_seq: Some(2),
            dose_reading: weigh(18.3, 1_000),
            ..on(ratio_profile(18.5, 2.0))
        });
        assert_eq!(cup.dose.value, 18.0);
        assert_eq!(cup.dose.from, Level::Cup);
        assert_eq!(cup.dose.note, None);
        assert_eq!(cup.yield_g.value, 36.0);
    }

    #[test]
    fn newer_weigh_beats_typed_dose() {
        let cup = resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(18.0),
                ..CupChanges::default()
            },
            dose_typed_seq: Some(2),
            dose_reading: weigh(18.2, 3_000),
            ..on(ratio_profile(18.5, 2.0))
        });
        assert_eq!(cup.dose.value, 18.2);
        assert_eq!(cup.dose.note, Some(SourceNote::Weighed));
        assert_eq!(cup.yield_g.value, 36.4);
        assert_eq!(cup.yield_g.note, Some(SourceNote::Derived));
        assert_eq!(cup.yield_g.from, Level::Profile);
    }

    #[test]
    fn a_weigh_equal_to_the_profiles_dose_is_still_weighed() {
        let cup = resolve_cup(&CupInputs {
            dose_reading: weigh(18.0, 1),
            ..on(grams_profile(18.0, 36.0))
        });
        assert_eq!(cup.dose.from, Level::Cup);
        assert_eq!(cup.dose.note, Some(SourceNote::Weighed));
    }

    #[test]
    fn a_spent_reading_no_longer_wins_and_is_used() {
        let cup = resolve_cup(&CupInputs {
            dose_reading: Some(DoseReading {
                g: 18.2,
                at_ms: 1,
                seq: 1,
                spent: true,
            }),
            ..on(ratio_profile(18.0, 2.0))
        });
        assert_eq!(cup.dose.value, 18.0);
        assert_eq!(cup.dose.from, Level::Profile);
        assert_eq!(cup.dose.note, Some(SourceNote::Used));
        assert_eq!(cup.last_weighed_g, Some(18.2));
        assert_eq!(cup.yield_g.value, 36.0);
    }

    #[test]
    fn ratio_yield_follows_dose() {
        let p = ratio_profile(18.0, 2.0);
        for (dose, want) in [(18.3, 36.6), (18.0, 36.0), (20.0, 40.0)] {
            let cup = resolve_cup(&CupInputs {
                changes: CupChanges {
                    dose: Some(dose),
                    ..CupChanges::default()
                },
                ..on(p.clone())
            });
            assert_eq!(cup.yield_g.value, want, "{dose}");
            assert_eq!(cup.yield_target, YieldTarget::Ratio(2.0));
        }
    }

    #[test]
    fn ratio_without_dose_falls_back_to_profile_grams() {
        let mut p = ratio_profile(18.0, 2.0);
        p.dose = 0.0;
        p.yield_out = 36.0;
        let cup = resolve_cup(&on(p));
        assert_eq!(cup.yield_g.value, 36.0);
        assert_eq!(cup.yield_g.from, Level::Profile);
        assert_eq!(cup.yield_g.note, None);
    }

    #[test]
    fn no_profile_uses_app_defaults() {
        let defaults = BrewDefaults {
            dose_g: 17.0,
            ratio: 2.5,
            brew_temp_c: 91.0,
            preinfusion_s: 6.0,
        };
        let cup = resolve_cup(&CupInputs {
            defaults,
            ..CupInputs::default()
        });
        assert_eq!(cup.dose.value, 17.0);
        assert_eq!(cup.dose.from, Level::Default);
        assert_eq!(cup.yield_g.value, 42.5);
        assert_eq!(cup.yield_g.from, Level::Default);
        assert_eq!(cup.brew_temp.value, 91.0);
        assert_eq!(cup.brew_temp.from, Level::Default);
        assert_eq!(cup.preinf.value, 6.0);
        assert_eq!(cup.preinf.from, Level::Default);
        // A typed dose moves the default ratio's yield.
        let cup = resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(20.0),
                ..CupChanges::default()
            },
            defaults,
            ..CupInputs::default()
        });
        assert_eq!(cup.dose.from, Level::Cup);
        assert_eq!(cup.yield_g.value, 50.0);
    }

    #[test]
    fn change_equal_to_profile_is_dropped() {
        let p = grams_profile(18.0, 36.0);
        let anchor = brew_temp_anchor(&p);
        let cup = resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(18.0),
                yield_g: Some(36.0),
                brew_temp: Some(anchor),
                preinf: Some(preinfusion_seconds(&p)),
                ratio: None,
            },
            ..on(p)
        });
        for (name, from) in [
            ("dose", cup.dose.from),
            ("yield", cup.yield_g.from),
            ("temp", cup.brew_temp.from),
            ("preinf", cup.preinf.from),
        ] {
            assert_eq!(from, Level::Profile, "{name}");
        }
    }

    #[test]
    fn a_grams_change_on_a_ratio_profile_is_kept() {
        // #735: a fixed yield on a ratio profile is a change, even when it
        // equals the ratio's grams at the profile's dose.
        let cup = resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(20.0),
                yield_g: Some(36.0),
                ..CupChanges::default()
            },
            ..on(ratio_profile(18.0, 2.0))
        });
        assert_eq!(cup.yield_g.value, 36.0);
        assert_eq!(cup.yield_g.from, Level::Cup);
        assert_eq!(cup.yield_target, YieldTarget::Grams(36.0));
    }

    #[test]
    fn a_ratio_target_rounds_up() {
        let cup = resolve_cup(&CupInputs {
            changes: CupChanges {
                dose: Some(18.32),
                ..CupChanges::default()
            },
            ..on(ratio_profile(18.0, 2.0))
        });
        assert_eq!(cup.yield_g.value, 36.7);
    }

    #[test]
    fn the_bridge_round_trips() {
        let out = resolve_cup_json("{}").unwrap();
        let cup: ResolvedCup = serde_json::from_str(&out).unwrap();
        assert_eq!(cup.dose.from, Level::Default);
        assert!(resolve_cup_json("7").is_err());
    }
}
