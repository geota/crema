//! "Start from this shot" (#610): one plan, from the core, for what a stored
//! shot sets up on Brew.
//!
//! [`dial_in_from_shot`] reads the fields the shot recorded ([`DialInShot`])
//! against what is live ([`DialInContext`]) and returns a [`DialInPlan`]:
//!
//! - the **bag**, **grinder** and **profile** to pick, each only when the shot
//!   recorded one and it still exists (a bag not archived; a grinder not
//!   archived or deleted; a profile by id, else by name, case-insensitive).
//!   One that is gone becomes a notice and the current pick stays;
//! - the **grind**, as the shot recorded it (text);
//! - the next-shot (Quick Controls) **overrides**: dose, yield, brew
//!   temperature and pre-infusion, each only when the shot recorded it;
//! - **notices** for what it left alone, and the one **message** the shell
//!   shows.
//!
//! It never changes a global setting. A shot whose stop-on-weight or auto-tare
//! differs from the setting gets a notice, and the setting stays.
//!
//! The load goes through [`profile_load_verdict`] with Brew's lock facts:
//! while a shot (or its start) or a guided brew runs, nothing is applied and
//! the message is the lock's note.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::brew_selection::BrewPickLockInput;
use crate::effective_profile::BrewOverrides;
use crate::load_verdict::profile_load_verdict;

/// The fields of a stored shot the plan reads. Each is `None` when the shot
/// didn't record it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialInShot {
    /// The shell's date for the message ("Dec 2"): the core has no locale.
    /// Required; empty gives a headline without a date.
    pub date_label: String,
    /// The bag snapshot's id (`StoredShot.bean.bean_id`).
    pub bean_id: Option<String>,
    /// The grinder record's id at shot start.
    pub grinder_id: Option<String>,
    /// The profile's library id.
    pub profile_id: Option<String>,
    /// The profile's name at completion: the match when the id isn't live.
    pub profile_name: Option<String>,
    /// The grind the shot was pulled at, as text (the shot's own, else its
    /// bag snapshot's reference setting).
    pub grind: Option<String>,
    /// Dose, grams.
    pub dose: Option<f32>,
    /// Yield target, grams.
    pub yield_target: Option<f32>,
    /// Brew temperature, °C.
    pub brew_temp: Option<f32>,
    /// Pre-infusion, seconds.
    pub preinf: Option<f32>,
    /// Whether stop-on-weight was armed.
    pub stop_on_weight: Option<bool>,
    /// Whether auto-tare was armed.
    pub auto_tare: Option<bool>,
}

/// A live bag or grinder.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialInTarget {
    pub id: String,
    /// Archived (a grinder: archived or deleted). Required.
    pub archived: bool,
}

/// A live profile.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialInProfile {
    pub id: String,
    pub name: String,
}

/// What is live: the library, the current picks, the two settings the plan
/// compares, and the lock's facts. The lists, the settings and the lock are
/// required, so a caller can't get a plan by leaving them out.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialInContext {
    pub beans: Vec<DialInTarget>,
    pub grinders: Vec<DialInTarget>,
    pub profiles: Vec<DialInProfile>,
    #[serde(default)]
    pub active_bean_id: Option<String>,
    #[serde(default)]
    pub active_grinder_id: Option<String>,
    /// Settings › stop-on-weight.
    pub stop_on_weight: bool,
    /// Settings › auto-tare.
    pub auto_tare: bool,
    /// What runs now, as Brew's pick lock reads it.
    pub lock: BrewPickLockInput,
}

/// What "Start from this shot" does. The shell applies it in order: the bag,
/// the grinder, the profile, then the grind and the overrides on top.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialInPlan {
    /// Apply it. `false` while the lock holds the pick: every target below is
    /// empty and the message is the lock's note.
    pub apply: bool,
    /// The bag to make active; `None` when the shot has none, it's gone or
    /// archived, or it is already active.
    pub bean_id: Option<String>,
    /// The grinder to make active; `None` likewise.
    pub grinder_id: Option<String>,
    /// The profile to load; `None` when the shot has none or it's gone.
    pub profile_id: Option<String>,
    /// Brew's grind, as text.
    pub grind: Option<String>,
    /// The next-shot overrides, each only when the shot recorded it.
    pub overrides: BrewOverrides,
    /// What it left alone, one sentence each.
    pub notices: Vec<String>,
    /// The one message to show: the headline and the notices.
    pub message: String,
}

/// The plan for "Start from this shot" (#610): see the module docs.
#[must_use]
pub fn dial_in_from_shot(shot: &DialInShot, live: &DialInContext) -> DialInPlan {
    let verdict = profile_load_verdict(live.lock);
    if !verdict.load {
        return DialInPlan {
            message: verdict.message.unwrap_or_default(),
            ..DialInPlan::default()
        };
    }
    let mut notices = Vec::new();

    let bean_id =
        shot.bean_id
            .as_deref()
            .and_then(|id| match live.beans.iter().find(|b| b.id == id) {
                None => {
                    notices.push("The shot's bag was deleted; kept the current bag.".to_owned());
                    None
                }
                Some(b) if b.archived => {
                    notices.push("The shot's bag is archived; kept the current bag.".to_owned());
                    None
                }
                Some(b) if live.active_bean_id.as_deref() == Some(b.id.as_str()) => None,
                Some(b) => Some(b.id.clone()),
            });

    let grinder_id =
        shot.grinder_id
            .as_deref()
            .and_then(|id| match live.grinders.iter().find(|g| g.id == id) {
                None | Some(DialInTarget { archived: true, .. }) => {
                    notices.push(
                        "The shot's grinder is no longer on Devices; kept the current grinder."
                            .to_owned(),
                    );
                    None
                }
                Some(g) if live.active_grinder_id.as_deref() == Some(g.id.as_str()) => None,
                Some(g) => Some(g.id.clone()),
            });

    let profile_id = shot_profile(shot, &live.profiles).map(|p| p.id.clone());
    if profile_id.is_none() {
        if let Some(name) = shot
            .profile_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
        {
            notices.push(format!(
                "Profile “{name}” was renamed or deleted since this shot; kept the current profile."
            ));
        } else if shot.profile_id.is_some() {
            notices.push("The shot's profile was deleted; kept the current profile.".to_owned());
        }
    }

    if let Some(saw) = shot.stop_on_weight.filter(|&s| s != live.stop_on_weight) {
        notices.push(setting_notice("Stop-on-weight", saw));
    }
    if let Some(tare) = shot.auto_tare.filter(|&t| t != live.auto_tare) {
        notices.push(setting_notice("Auto-tare", tare));
    }

    let grind = shot
        .grind
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .map(str::to_owned);
    let overrides = BrewOverrides {
        ratio: None,
        dose: shot.dose.filter(|v| v.is_finite() && *v > 0.0),
        yield_g: shot.yield_target.filter(|v| v.is_finite() && *v > 0.0),
        brew_temp: shot.brew_temp.filter(|v| v.is_finite() && *v > 0.0),
        preinf: shot.preinf.filter(|v| v.is_finite() && *v >= 0.0),
    };

    let date = shot.date_label.trim();
    let mut message = if date.is_empty() {
        "Dialed in from this shot".to_owned()
    } else {
        format!("Dialed in from the {date} shot")
    };
    message.push('.');
    for notice in &notices {
        message.push(' ');
        message.push_str(notice);
    }

    DialInPlan {
        apply: true,
        bean_id,
        grinder_id,
        profile_id,
        grind,
        overrides,
        notices,
        message,
    }
}

/// The shot's profile in the library: by id, else by name (case-insensitive).
fn shot_profile<'a>(shot: &DialInShot, profiles: &'a [DialInProfile]) -> Option<&'a DialInProfile> {
    let by_id = shot
        .profile_id
        .as_deref()
        .and_then(|id| profiles.iter().find(|p| p.id == id));
    by_id.or_else(|| {
        let wanted = shot.profile_name.as_deref()?.to_lowercase();
        if wanted.trim().is_empty() {
            return None;
        }
        profiles.iter().find(|p| p.name.to_lowercase() == wanted)
    })
}

/// "Stop-on-weight was off for that shot; Settings keeps it on."
fn setting_notice(name: &str, shot_value: bool) -> String {
    let (was, is) = if shot_value {
        ("on", "off")
    } else {
        ("off", "on")
    };
    format!("{name} was {was} for that shot; Settings keeps it {is}.")
}

/// JSON-bridged [`dial_in_from_shot`]: `{ "shot": DialInShot, "live":
/// DialInContext }` in, a [`DialInPlan`] JSON out.
///
/// # Errors
/// The JSON parse error string on a malformed input, including one without
/// `shot` or its `dateLabel`, or without `live`, its lists, its settings or
/// its lock.
pub fn dial_in_from_shot_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        shot: DialInShot,
        live: DialInContext,
    }
    let input: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&dial_in_from_shot(&input.shot, &input.live)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> DialInContext {
        DialInContext {
            beans: vec![DialInTarget {
                id: "bean:a".into(),
                archived: false,
            }],
            grinders: vec![DialInTarget {
                id: "grinder:a".into(),
                archived: false,
            }],
            profiles: vec![DialInProfile {
                id: "p:a".into(),
                name: "Blooming".into(),
            }],
            active_bean_id: None,
            active_grinder_id: None,
            stop_on_weight: true,
            auto_tare: true,
            lock: BrewPickLockInput::default(),
        }
    }

    #[test]
    fn a_profile_matches_by_id_before_name() {
        let shot = DialInShot {
            profile_id: Some("p:a".into()),
            profile_name: Some("Old name".into()),
            ..DialInShot::default()
        };
        let plan = dial_in_from_shot(&shot, &live());
        assert_eq!(plan.profile_id.as_deref(), Some("p:a"));
        assert!(plan.notices.is_empty(), "{plan:?}");
    }

    #[test]
    fn the_active_bag_and_grinder_are_not_picked_again() {
        let shot = DialInShot {
            bean_id: Some("bean:a".into()),
            grinder_id: Some("grinder:a".into()),
            ..DialInShot::default()
        };
        let mut l = live();
        l.active_bean_id = Some("bean:a".into());
        l.active_grinder_id = Some("grinder:a".into());
        let plan = dial_in_from_shot(&shot, &l);
        assert_eq!((plan.bean_id, plan.grinder_id), (None, None));
        assert!(plan.notices.is_empty());
    }

    #[test]
    fn non_finite_or_non_positive_values_are_not_overrides() {
        let shot = DialInShot {
            dose: Some(f32::NAN),
            yield_target: Some(0.0),
            brew_temp: Some(-1.0),
            preinf: Some(0.0),
            grind: Some("   ".into()),
            ..DialInShot::default()
        };
        let plan = dial_in_from_shot(&shot, &live());
        assert_eq!(
            plan.overrides,
            BrewOverrides {
                preinf: Some(0.0),
                ..BrewOverrides::default()
            }
        );
        assert_eq!(plan.grind, None);
    }

    #[test]
    fn the_shot_live_and_its_lock_are_required() {
        assert!(dial_in_from_shot_json(r#"{"shot":{"dateLabel":""}}"#).is_err());
        assert!(
            dial_in_from_shot_json(
                r#"{"shot":{"dateLabel":""},"live":{"beans":[],"grinders":[],"profiles":[],"stopOnWeight":true,"autoTare":true}}"#
            )
            .is_err()
        );
        assert!(
            dial_in_from_shot_json(
                r#"{"shot":{"dateLabel":""},"live":{"beans":[],"grinders":[],"profiles":[],"lock":{}}}"#
            )
            .is_err()
        );
    }
}
