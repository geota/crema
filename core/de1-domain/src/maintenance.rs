//! Pure derivation of the Settings → Water maintenance readouts
//! (filter capacity %, litres since descale, hours since clean, shots and
//! days since the shower screen was cleaned, kilograms through each
//! grinder's burrs).
//!
//! The DE1 has no cumulative water-volume counter; the shell integrates
//! `group_flow × Δt` into a persisted `total_litres` field. From that
//! one counter plus three user-set intervals and three "last
//! performed" timestamps, this module derives the seven readout
//! fields the UI shows. Both shells call the same fn so the maths
//! cannot drift between web and Android.
//!
//! Persistence stays shell-side (the baselines, intervals, and
//! v1→v2 migration are shell concerns); only the derivation moves, with the
//! shot counters and the shower-screen and burr edits
//! ([`maintenance_apply`]), so both shells count a shot the same way.
//!
//! **Shower screen and group gasket.** Coffee oils and fines build up behind
//! the screen and on the gasket with every shot, and between shots with time,
//! so the reminder counts both: due after [`DEFAULT_SCREEN_INTERVAL_SHOTS`]
//! espresso shots or [`DEFAULT_SCREEN_INTERVAL_DAYS`] days, whichever comes
//! first. Crema's defaults, user-set.
//!
//! **Burrs.** Each grinder in the library counts the doses of the shots
//! recorded with it ([`StoredShot::grinder_id`](crate::StoredShot::grinder_id))
//! from the day Crema starts tracking it, and a "Burrs replaced" sets its
//! baseline. Due after [`DEFAULT_BURR_INTERVAL_KG`], which follows the usual
//! maker guidance for steel burrs (Baratza: about 1,000 lb, ~450 kg);
//! user-set per grinder, since burr life differs widely by burr set and
//! coffee.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The persisted maintenance state — counters, baselines, and
/// user-set intervals. Mirrors the TS `MaintenanceState`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceState {
    /// Total litres of water dispensed, ever — the integrated flow counter.
    pub total_litres: f64,
    /// `total_litres` at the last filter clean.
    pub filter_baseline_litres: f64,
    /// `total_litres` at the last descale.
    pub descale_baseline_litres: f64,
    /// Unix epoch ms of the last clean cycle.
    #[typeshare(serialized_as = "I64")]
    pub clean_at_ms: i64,
    /// Unix epoch ms of the last filter clean.
    #[typeshare(serialized_as = "I64")]
    pub filter_at_ms: i64,
    /// Unix epoch ms of the last descale.
    #[typeshare(serialized_as = "I64")]
    pub descale_at_ms: i64,
    /// Filter clean-interval threshold, litres.
    pub filter_capacity_litres: f64,
    /// Descale interval, litres.
    pub descale_interval_litres: f64,
    /// Clean cycle interval, hours.
    pub clean_interval_hours: f64,
    /// Whether the filter reminder is armed. Additive field → optional (the
    /// persisted-state Option rule: pre-existing saves lack the key); `None`
    /// means enabled.
    #[serde(default)]
    pub filter_enabled: Option<bool>,
    /// Whether the descale reminder is armed. `None` means enabled.
    #[serde(default)]
    pub descale_enabled: Option<bool>,
    /// Whether the clean-cycle reminder is armed. `None` means enabled.
    #[serde(default)]
    pub clean_enabled: Option<bool>,
    /// Espresso shots recorded on this device, ever — the shower-screen
    /// counter. `None` (a save from before the field) reads as 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_count: Option<u32>,
    /// `shot_count` at the last shower-screen clean. `None` reads as 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_baseline_shots: Option<u32>,
    /// Unix epoch ms of the last shower-screen and gasket clean. `None` (a
    /// save from before the field) reads as the filter's last change, the
    /// nearest stamp the old save has.
    #[typeshare(serialized_as = "Option<I64>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_at_ms: Option<i64>,
    /// Shower-screen interval, shots. `None` = [`DEFAULT_SCREEN_INTERVAL_SHOTS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_interval_shots: Option<u32>,
    /// Shower-screen interval, days. `None` = [`DEFAULT_SCREEN_INTERVAL_DAYS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_interval_days: Option<u32>,
    /// Whether the shower-screen reminder is armed. `None` means enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_enabled: Option<bool>,
    /// Burr wear, one entry per grinder that has ground a shot here (or had
    /// its burrs or interval set). Empty on a save from before the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub burrs: Vec<BurrWear>,
}

/// One grinder's burr counter: like the filter's litres, a running total and
/// the total at the last change.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BurrWear {
    /// The grinder's library id ([`crate::grinder::Grinder::id`]).
    pub grinder_id: String,
    /// Grams of coffee ground through it, ever (since Crema started counting).
    pub ground_g: f64,
    /// `ground_g` at the last burr change.
    pub baseline_g: f64,
    /// Unix epoch ms of the last burr change, or of the first shot counted.
    #[typeshare(serialized_as = "I64")]
    pub changed_at_ms: i64,
    /// Burr life, kg. `None` = [`DEFAULT_BURR_INTERVAL_KG`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_kg: Option<f64>,
    /// Whether this grinder's reminder is armed. `None` means enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// Shower-screen default interval, shots.
pub const DEFAULT_SCREEN_INTERVAL_SHOTS: u32 = 100;
/// Shower-screen default interval, days.
pub const DEFAULT_SCREEN_INTERVAL_DAYS: u32 = 30;
/// Burr-life default, kg (steel burrs, maker guidance; see the module docs).
pub const DEFAULT_BURR_INTERVAL_KG: f64 = 450.0;

/// One grinder's burr readout.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BurrReadout {
    /// The grinder's library id.
    pub grinder_id: String,
    /// Kilograms ground since the last burr change.
    pub since_kg: f64,
    /// The resolved burr life, kg.
    pub interval_kg: f64,
    /// Burr life used, 0–100 %.
    pub used_percent: f64,
    /// Whether the burrs are still inside their life (always `true` when the
    /// reminder is off).
    pub ok: bool,
    /// The resolved enable flag.
    pub enabled: bool,
    /// Unix epoch ms of the last burr change, or of the first shot counted.
    #[typeshare(serialized_as = "I64")]
    pub changed_at_ms: i64,
}

/// A derived maintenance readout — counters, percentages, and due/ok
/// verdicts. Mirrors the TS `MaintenanceReadout`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceReadout {
    /// Litres since the last filter change.
    pub filter_used_litres: f64,
    /// Filter capacity remaining, 0–100 %.
    pub filter_percent: f64,
    /// Whether the filter still has usable capacity.
    pub filter_ok: bool,
    /// Litres dispensed since the last descale.
    pub descale_since_litres: f64,
    /// Whether the descale interval has not yet been exceeded.
    pub descale_ok: bool,
    /// Whole hours since the last clean cycle.
    #[typeshare(serialized_as = "I64")]
    pub clean_since_hours: i64,
    /// Whether the clean interval has not yet been exceeded.
    pub clean_ok: bool,
    /// The resolved (defaulted) enable flags, so Settings can render the
    /// toggles + grey the readouts without re-deriving the `None` = enabled
    /// rule. A disabled reminder also forces its `*_ok` true — the due
    /// banners key off `*_ok` on every shell, so disabling suppresses them
    /// with no shell-side special-casing.
    pub filter_enabled: bool,
    pub descale_enabled: bool,
    pub clean_enabled: bool,
    /// Espresso shots since the shower screen was last cleaned.
    pub screen_since_shots: u32,
    /// Whole days since the shower screen was last cleaned.
    pub screen_since_days: u32,
    /// The resolved shower-screen intervals.
    pub screen_interval_shots: u32,
    pub screen_interval_days: u32,
    /// Unix epoch ms of the last shower-screen clean (resolved).
    #[typeshare(serialized_as = "I64")]
    pub screen_at_ms: i64,
    /// Whether neither shower-screen interval has passed (always `true` when
    /// the reminder is off).
    pub screen_ok: bool,
    pub screen_enabled: bool,
    /// Each tracked grinder's burrs, in the order first counted.
    pub burrs: Vec<BurrReadout>,
}

/// Group flow is integrated over at most this many seconds per telemetry
/// sample for the maintenance counters, so a gap in the stream (a dropped
/// link) can't count phantom water.
pub const MAX_COUNTED_GAP_S: f32 = 2.0;

/// Whether water the DE1 pours in `state` counts toward the filter and
/// descale counters: an espresso shot and the two hot-water modes. Steam
/// draws no water through the group; descale, clean, steam rinse and air
/// purge are maintenance cycles, not drinking water (de1app likewise counts
/// only espresso and hot water). The one rule both shells used to carry —
/// and disagree on.
#[must_use]
pub fn counts_toward_water(state: de1_protocol::MachineState) -> bool {
    use de1_protocol::MachineState as S;
    matches!(state, S::Espresso | S::HotWater | S::HotWaterRinse)
}

impl MaintenanceState {
    /// A fresh install at `now_ms`: no water counted, every "last performed"
    /// stamp at now, and the default intervals — a 50 L inline filter, a
    /// 120 L descale interval, a 48 h clean cycle.
    #[must_use]
    pub fn default_at(now_ms: i64) -> Self {
        Self {
            total_litres: 0.0,
            filter_baseline_litres: 0.0,
            descale_baseline_litres: 0.0,
            clean_at_ms: now_ms,
            filter_at_ms: now_ms,
            descale_at_ms: now_ms,
            filter_capacity_litres: 50.0,
            descale_interval_litres: 120.0,
            clean_interval_hours: 48.0,
            filter_enabled: None,
            descale_enabled: None,
            clean_enabled: None,
            shot_count: None,
            screen_baseline_shots: None,
            screen_at_ms: Some(now_ms),
            screen_interval_shots: None,
            screen_interval_days: None,
            screen_enabled: None,
            burrs: Vec::new(),
        }
    }

    /// The burr counter for `grinder_id`, created at `now_ms` if new.
    fn burrs_mut(&mut self, grinder_id: &str, now_ms: i64) -> &mut BurrWear {
        let i = match self.burrs.iter().position(|b| b.grinder_id == grinder_id) {
            Some(i) => i,
            None => {
                self.burrs.push(BurrWear {
                    grinder_id: grinder_id.to_owned(),
                    ground_g: 0.0,
                    baseline_g: 0.0,
                    changed_at_ms: now_ms,
                    interval_kg: None,
                    enabled: None,
                });
                self.burrs.len() - 1
            }
        };
        &mut self.burrs[i]
    }
}

/// An edit to the maintenance state that both shells make the same way.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum MaintenanceAction {
    /// An espresso shot was recorded here and its dose ground
    /// ([`ShotEffects::debit`](crate::ShotEffects::debit)): one more shot for
    /// the shower screen, and the dose to its grinder's burrs.
    #[serde(rename_all = "camelCase")]
    ShotRecorded {
        /// The shot's grinder ([`crate::StoredShot::grinder_id`]), if any.
        grinder_id: Option<String>,
        /// The shot's dose, grams, if known.
        dose_g: Option<f64>,
    },
    /// The shower screen and gasket were cleaned now.
    ScreenCleaned,
    /// Set the shower-screen intervals.
    ScreenInterval {
        /// Shots.
        shots: u32,
        /// Days.
        days: u32,
    },
    /// Arm or disarm the shower-screen reminder.
    ScreenReminder {
        /// Armed.
        enabled: bool,
    },
    /// The grinder's burrs were replaced now.
    #[serde(rename_all = "camelCase")]
    BurrsReplaced {
        /// The grinder.
        grinder_id: String,
    },
    /// Set the grinder's burr life, kg.
    #[serde(rename_all = "camelCase")]
    BurrInterval {
        /// The grinder.
        grinder_id: String,
        /// Burr life, kg.
        kg: f64,
    },
    /// Arm or disarm the grinder's burr reminder.
    #[serde(rename_all = "camelCase")]
    BurrReminder {
        /// The grinder.
        grinder_id: String,
        /// Armed.
        enabled: bool,
    },
}

/// The shower-screen interval bounds: shots, days.
pub const SCREEN_INTERVAL_SHOTS_RANGE: (u32, u32) = (5, 2000);
/// See [`SCREEN_INTERVAL_SHOTS_RANGE`].
pub const SCREEN_INTERVAL_DAYS_RANGE: (u32, u32) = (1, 365);
/// The burr-life bounds, kg.
pub const BURR_INTERVAL_KG_RANGE: (f64, f64) = (10.0, 5000.0);

/// Apply `action` at `now_ms`. Bad inputs (a blank grinder id, a
/// non-finite or non-positive dose) change nothing; intervals are clamped to
/// their ranges.
#[must_use]
pub fn maintenance_apply(
    mut state: MaintenanceState,
    action: &MaintenanceAction,
    now_ms: i64,
) -> MaintenanceState {
    let grinder = |id: &str| {
        Some(id.trim())
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    };
    match action {
        MaintenanceAction::ShotRecorded { grinder_id, dose_g } => {
            state.shot_count = Some(state.shot_count.unwrap_or(0).saturating_add(1));
            let dose = dose_g.filter(|d| d.is_finite() && *d > 0.0);
            if let (Some(id), Some(dose)) = (grinder_id.as_deref().and_then(grinder), dose) {
                state.burrs_mut(&id, now_ms).ground_g += dose;
            }
        }
        MaintenanceAction::ScreenCleaned => {
            state.screen_baseline_shots = state.shot_count;
            state.screen_at_ms = Some(now_ms);
        }
        MaintenanceAction::ScreenInterval { shots, days } => {
            let (s_lo, s_hi) = SCREEN_INTERVAL_SHOTS_RANGE;
            let (d_lo, d_hi) = SCREEN_INTERVAL_DAYS_RANGE;
            state.screen_interval_shots = Some((*shots).clamp(s_lo, s_hi));
            state.screen_interval_days = Some((*days).clamp(d_lo, d_hi));
        }
        MaintenanceAction::ScreenReminder { enabled } => state.screen_enabled = Some(*enabled),
        MaintenanceAction::BurrsReplaced { grinder_id } => {
            if let Some(id) = grinder(grinder_id) {
                let b = state.burrs_mut(&id, now_ms);
                b.baseline_g = b.ground_g;
                b.changed_at_ms = now_ms;
            }
        }
        MaintenanceAction::BurrInterval { grinder_id, kg } => {
            if let (Some(id), true) = (grinder(grinder_id), kg.is_finite()) {
                let (lo, hi) = BURR_INTERVAL_KG_RANGE;
                state.burrs_mut(&id, now_ms).interval_kg = Some(kg.clamp(lo, hi));
            }
        }
        MaintenanceAction::BurrReminder {
            grinder_id,
            enabled,
        } => {
            if let Some(id) = grinder(grinder_id) {
                state.burrs_mut(&id, now_ms).enabled = Some(*enabled);
            }
        }
    }
    state
}

/// [`maintenance_apply`] as JSON in and out — the FFI / wasm boundary.
///
/// # Errors
///
/// The JSON error string when either input doesn't parse.
pub fn maintenance_apply_json(
    state_json: &str,
    action_json: &str,
    now_ms: i64,
) -> Result<String, String> {
    let state: MaintenanceState = serde_json::from_str(state_json).map_err(|e| e.to_string())?;
    let action: MaintenanceAction = serde_json::from_str(action_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&maintenance_apply(state, &action, now_ms)).map_err(|e| e.to_string())
}

/// [`MaintenanceState::default_at`] as JSON — the FFI / wasm boundary shape.
#[must_use]
pub fn default_maintenance_state_json(now_ms: i64) -> String {
    serde_json::to_string(&MaintenanceState::default_at(now_ms)).unwrap_or_else(|_| "{}".into())
}

/// Derive a [`MaintenanceReadout`] from the persisted state. `now_ms`
/// is the wall-clock unix-epoch ms used to compute "hours since clean".
#[must_use]
pub fn maintenance_readout(state: &MaintenanceState, now_ms: i64) -> MaintenanceReadout {
    let filter_used_litres = (state.total_litres - state.filter_baseline_litres).max(0.0);
    let filter_percent = if state.filter_capacity_litres > 0.0 {
        (100.0 - (filter_used_litres / state.filter_capacity_litres) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let descale_since_litres = (state.total_litres - state.descale_baseline_litres).max(0.0);
    // 3_600_000 ms per hour — saturating sub keeps a clock skewed into the
    // past from producing a negative count.
    let clean_since_hours = ((now_ms.saturating_sub(state.clean_at_ms)).max(0) / 3_600_000).max(0);
    // Compare hours-against-hours in f64 — the i64 → f64 cast costs no
    // precision at the magnitudes involved (~ten-thousand hours = a
    // career of espresso) and avoids inventing a parallel i64 interval
    // path. Sentinel: a non-finite interval lands as `false` for
    // `clean_ok` via NaN-poisoning the comparison.
    #[allow(clippy::cast_precision_loss)]
    let clean_since_hours_f = clean_since_hours as f64;
    let filter_enabled = state.filter_enabled.unwrap_or(true);
    let descale_enabled = state.descale_enabled.unwrap_or(true);
    let clean_enabled = state.clean_enabled.unwrap_or(true);
    let shots = state.shot_count.unwrap_or(0);
    let screen_since_shots = shots.saturating_sub(state.screen_baseline_shots.unwrap_or(0));
    let screen_at_ms = state.screen_at_ms.unwrap_or(state.filter_at_ms);
    let screen_since_days =
        u32::try_from(now_ms.saturating_sub(screen_at_ms).max(0) / 86_400_000).unwrap_or(u32::MAX);
    let screen_interval_shots = state
        .screen_interval_shots
        .unwrap_or(DEFAULT_SCREEN_INTERVAL_SHOTS);
    let screen_interval_days = state
        .screen_interval_days
        .unwrap_or(DEFAULT_SCREEN_INTERVAL_DAYS);
    let screen_enabled = state.screen_enabled.unwrap_or(true);
    let burrs = state
        .burrs
        .iter()
        .map(|b| {
            let since_kg = (b.ground_g - b.baseline_g).max(0.0) / 1000.0;
            let interval_kg = b
                .interval_kg
                .filter(|kg| kg.is_finite() && *kg > 0.0)
                .unwrap_or(DEFAULT_BURR_INTERVAL_KG);
            let enabled = b.enabled.unwrap_or(true);
            BurrReadout {
                grinder_id: b.grinder_id.clone(),
                since_kg,
                interval_kg,
                used_percent: (since_kg / interval_kg * 100.0).clamp(0.0, 100.0),
                ok: !enabled || since_kg < interval_kg,
                enabled,
                changed_at_ms: b.changed_at_ms,
            }
        })
        .collect();
    MaintenanceReadout {
        filter_used_litres,
        filter_percent,
        filter_ok: !filter_enabled || filter_used_litres < state.filter_capacity_litres,
        descale_since_litres,
        descale_ok: !descale_enabled || descale_since_litres < state.descale_interval_litres,
        clean_since_hours,
        clean_ok: !clean_enabled || clean_since_hours_f < state.clean_interval_hours,
        filter_enabled,
        descale_enabled,
        clean_enabled,
        screen_since_shots,
        screen_since_days,
        screen_interval_shots,
        screen_interval_days,
        screen_at_ms,
        screen_ok: !screen_enabled
            || (screen_since_shots < screen_interval_shots
                && screen_since_days < screen_interval_days),
        screen_enabled,
        burrs,
    }
}

/// JSON-in / JSON-out adapter for the wasm + uniffi bridges.
///
/// # Errors
///
/// Returns the JSON parse error string when `state_json` doesn't
/// deserialise into a `MaintenanceState`.
pub fn maintenance_readout_json(state_json: &str, now_ms: i64) -> Result<String, String> {
    let state: MaintenanceState = serde_json::from_str(state_json).map_err(|e| e.to_string())?;
    let out = maintenance_readout(&state, now_ms);
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_espresso_and_hot_water_count_toward_the_water_counters() {
        use de1_protocol::MachineState as S;
        for (state, counts) in [
            (S::Espresso, true),
            (S::HotWater, true),
            (S::HotWaterRinse, true),
            (S::Steam, false),
            (S::Descale, false),
            (S::Clean, false),
            (S::SteamRinse, false),
            (S::AirPurge, false),
            (S::Idle, false),
            (S::Sleep, false),
        ] {
            assert_eq!(counts_toward_water(state), counts, "{state:?}");
        }
    }

    #[test]
    fn a_fresh_install_has_the_default_intervals() {
        let s = MaintenanceState::default_at(1_000);
        assert!((s.filter_capacity_litres - 50.0).abs() < f64::EPSILON);
        assert!((s.descale_interval_litres - 120.0).abs() < f64::EPSILON);
        assert!((s.clean_interval_hours - 48.0).abs() < f64::EPSILON);
        assert_eq!(s.clean_at_ms, 1_000);
        assert!(default_maintenance_state_json(1_000).contains("\"filterCapacityLitres\":50"));
    }

    fn fresh_state() -> MaintenanceState {
        MaintenanceState {
            total_litres: 0.0,
            filter_baseline_litres: 0.0,
            descale_baseline_litres: 0.0,
            clean_at_ms: 1_700_000_000_000,
            filter_at_ms: 1_700_000_000_000,
            descale_at_ms: 1_700_000_000_000,
            filter_capacity_litres: 50.0,
            descale_interval_litres: 120.0,
            clean_interval_hours: 48.0,
            filter_enabled: None,
            descale_enabled: None,
            clean_enabled: None,
            shot_count: None,
            screen_baseline_shots: None,
            screen_at_ms: Some(1_700_000_000_000),
            screen_interval_shots: None,
            screen_interval_days: None,
            screen_enabled: None,
            burrs: Vec::new(),
        }
    }

    const NOW: i64 = 1_700_000_000_000;
    const DAY: i64 = 86_400_000;

    fn shot(grinder: Option<&str>, dose: Option<f64>) -> MaintenanceAction {
        MaintenanceAction::ShotRecorded {
            grinder_id: grinder.map(str::to_owned),
            dose_g: dose,
        }
    }

    #[test]
    fn the_screen_is_due_after_its_shots_or_its_days_whichever_first() {
        let mut s = fresh_state();
        for _ in 0..99 {
            s = maintenance_apply(s, &shot(None, None), NOW);
        }
        let r = maintenance_readout(&s, NOW);
        assert_eq!(r.screen_since_shots, 99);
        assert!(r.screen_ok);
        s = maintenance_apply(s, &shot(None, None), NOW);
        assert!(!maintenance_readout(&s, NOW).screen_ok, "100 shots");
        s = maintenance_apply(s, &MaintenanceAction::ScreenCleaned, NOW + DAY);
        let r = maintenance_readout(&s, NOW + DAY);
        assert_eq!((r.screen_since_shots, r.screen_since_days), (0, 0));
        assert!(r.screen_ok);
        let r = maintenance_readout(&s, NOW + 31 * DAY);
        assert_eq!(r.screen_since_days, 30);
        assert!(!r.screen_ok, "30 days");
        s = maintenance_apply(
            s,
            &MaintenanceAction::ScreenReminder { enabled: false },
            NOW,
        );
        assert!(maintenance_readout(&s, NOW + 31 * DAY).screen_ok, "off");
    }

    #[test]
    fn screen_intervals_are_clamped() {
        let s = maintenance_apply(
            fresh_state(),
            &MaintenanceAction::ScreenInterval {
                shots: 0,
                days: 999,
            },
            NOW,
        );
        assert_eq!(s.screen_interval_shots, Some(5));
        assert_eq!(s.screen_interval_days, Some(365));
    }

    #[test]
    fn each_grinder_counts_its_own_doses_until_its_burrs_are_replaced() {
        let mut s = fresh_state();
        s = maintenance_apply(s, &shot(Some("grinder:niche"), Some(18.0)), NOW);
        s = maintenance_apply(s, &shot(Some("grinder:niche"), Some(20.0)), NOW);
        s = maintenance_apply(s, &shot(Some("grinder:df64"), Some(15.0)), NOW);
        // No grinder, no dose, a bad dose: counted for the screen only.
        s = maintenance_apply(s, &shot(None, Some(18.0)), NOW);
        s = maintenance_apply(s, &shot(Some("grinder:niche"), None), NOW);
        s = maintenance_apply(s, &shot(Some("grinder:niche"), Some(f64::NAN)), NOW);
        s = maintenance_apply(s, &shot(Some("  "), Some(18.0)), NOW);
        assert_eq!(s.shot_count, Some(7));
        let r = maintenance_readout(&s, NOW);
        assert_eq!(r.burrs.len(), 2);
        assert_eq!(r.burrs[0].grinder_id, "grinder:niche");
        assert!((r.burrs[0].since_kg - 0.038).abs() < 1e-9);
        assert!((r.burrs[1].since_kg - 0.015).abs() < 1e-9);
        assert!((r.burrs[0].interval_kg - DEFAULT_BURR_INTERVAL_KG).abs() < f64::EPSILON);
        assert!(r.burrs[0].ok);
        s = maintenance_apply(
            s,
            &MaintenanceAction::BurrsReplaced {
                grinder_id: "grinder:niche".into(),
            },
            NOW + DAY,
        );
        let r = maintenance_readout(&s, NOW + DAY);
        assert_eq!(r.burrs[0].since_kg, 0.0);
        assert_eq!(r.burrs[0].changed_at_ms, NOW + DAY);
        assert!(
            (r.burrs[1].since_kg - 0.015).abs() < 1e-9,
            "the other's own"
        );
    }

    #[test]
    fn burrs_are_due_past_their_life_unless_off() {
        let mut s = maintenance_apply(
            fresh_state(),
            &MaintenanceAction::BurrInterval {
                grinder_id: "g".into(),
                kg: 0.0,
            },
            NOW,
        );
        assert_eq!(s.burrs[0].interval_kg, Some(10.0), "clamped");
        for _ in 0..500 {
            s = maintenance_apply(s, &shot(Some("g"), Some(20.0)), NOW);
        }
        let r = maintenance_readout(&s, NOW);
        assert!((r.burrs[0].since_kg - 10.0).abs() < 1e-9);
        assert_eq!(r.burrs[0].used_percent, 100.0);
        assert!(!r.burrs[0].ok);
        s = maintenance_apply(
            s,
            &MaintenanceAction::BurrReminder {
                grinder_id: "g".into(),
                enabled: false,
            },
            NOW,
        );
        assert!(maintenance_readout(&s, NOW).burrs[0].ok);
    }

    #[test]
    fn a_save_from_before_the_screen_and_burrs_reads_as_never_counted() {
        let legacy = r#"{"totalLitres":10.0,"filterBaselineLitres":0.0,
            "descaleBaselineLitres":0.0,"cleanAtMs":0,"filterAtMs":5,
            "descaleAtMs":0,"filterCapacityLitres":50.0,
            "descaleIntervalLitres":120.0,"cleanIntervalHours":48.0}"#;
        let s: MaintenanceState = serde_json::from_str(legacy).unwrap();
        let r = maintenance_readout(&s, 5);
        assert_eq!(r.screen_since_shots, 0);
        assert_eq!(r.screen_at_ms, 5, "the filter's stamp");
        assert!(r.burrs.is_empty());
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            !json.contains("burrs") && !json.contains("screen"),
            "{json}"
        );
    }

    #[test]
    fn the_apply_adapter_reads_the_shells_json() {
        let state = serde_json::to_string(&fresh_state()).unwrap();
        let action = r#"{"type":"shotRecorded","content":{"grinderId":"g","doseG":18}}"#;
        let out = maintenance_apply_json(&state, action, NOW).unwrap();
        let s: MaintenanceState = serde_json::from_str(&out).unwrap();
        assert_eq!(s.shot_count, Some(1));
        assert!((s.burrs[0].ground_g - 18.0).abs() < f64::EPSILON);
        assert!(maintenance_apply_json(&state, r#"{"type":"screenCleaned"}"#, NOW).is_ok());
        assert!(maintenance_apply_json(&state, "{}", NOW).is_err());
    }

    #[test]
    fn fresh_state_at_baseline_is_all_ok() {
        let r = maintenance_readout(&fresh_state(), 1_700_000_000_000);
        assert_eq!(r.filter_used_litres, 0.0);
        assert_eq!(r.filter_percent, 100.0);
        assert!(r.filter_ok);
        assert_eq!(r.descale_since_litres, 0.0);
        assert!(r.descale_ok);
        assert_eq!(r.clean_since_hours, 0);
        assert!(r.clean_ok);
    }

    #[test]
    fn filter_percent_drops_linearly_with_usage() {
        let mut s = fresh_state();
        s.total_litres = 25.0;
        let r = maintenance_readout(&s, 1_700_000_000_000);
        assert_eq!(r.filter_used_litres, 25.0);
        assert_eq!(r.filter_percent, 50.0);
        assert!(r.filter_ok);
    }

    #[test]
    fn filter_clamps_at_zero_percent_when_over_capacity() {
        let mut s = fresh_state();
        s.total_litres = 75.0; // 1.5× capacity
        let r = maintenance_readout(&s, 1_700_000_000_000);
        assert_eq!(r.filter_percent, 0.0);
        assert!(!r.filter_ok);
    }

    #[test]
    fn clean_since_hours_is_whole_hours() {
        let now = 1_700_000_000_000_i64;
        let mut s = fresh_state();
        // 5h30m → 5 hours floor.
        s.clean_at_ms = now - 5 * 3_600_000 - 1_800_000;
        let r = maintenance_readout(&s, now);
        assert_eq!(r.clean_since_hours, 5);
        assert!(r.clean_ok);
    }

    #[test]
    fn clean_due_once_interval_exceeded() {
        let now = 1_700_000_000_000_i64;
        let mut s = fresh_state();
        s.clean_at_ms = now - 49 * 3_600_000;
        let r = maintenance_readout(&s, now);
        assert_eq!(r.clean_since_hours, 49);
        assert!(!r.clean_ok);
    }

    #[test]
    fn descale_due_once_interval_litres_exceeded() {
        let mut s = fresh_state();
        s.total_litres = 121.0;
        let r = maintenance_readout(&s, 1_700_000_000_000);
        assert_eq!(r.descale_since_litres, 121.0);
        assert!(!r.descale_ok);
    }

    #[test]
    fn descale_baseline_offsets_descale_counter() {
        // A descale at 80 L baseline + 30 L since → 30 L counted, well
        // inside the 120 L interval.
        let mut s = fresh_state();
        s.total_litres = 110.0;
        s.descale_baseline_litres = 80.0;
        let r = maintenance_readout(&s, 1_700_000_000_000);
        assert_eq!(r.descale_since_litres, 30.0);
        assert!(r.descale_ok);
    }

    #[test]
    fn negative_clock_skew_does_not_panic() {
        let mut s = fresh_state();
        s.clean_at_ms = 2_000_000_000_000;
        // `now` is earlier than `clean_at_ms` — clamp the count to 0.
        let r = maintenance_readout(&s, 1_700_000_000_000);
        assert_eq!(r.clean_since_hours, 0);
        assert!(r.clean_ok);
    }

    #[test]
    fn json_adapter_round_trips() {
        let s = fresh_state();
        let json = serde_json::to_string(&s).unwrap();
        let out = maintenance_readout_json(&json, 1_700_000_000_000).unwrap();
        let parsed: MaintenanceReadout = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed.filter_percent, 100.0);
    }

    #[test]
    fn json_adapter_rejects_malformed_input() {
        assert!(maintenance_readout_json("not json", 0).is_err());
    }

    #[test]
    fn absent_enable_flags_mean_enabled() {
        // Pre-existing persisted state has no enable keys — it must parse
        // and behave exactly as before (the additive-Option rule).
        let legacy = r#"{"totalLitres":75.0,"filterBaselineLitres":0.0,
            "descaleBaselineLitres":0.0,"cleanAtMs":0,"filterAtMs":0,
            "descaleAtMs":0,"filterCapacityLitres":50.0,
            "descaleIntervalLitres":120.0,"cleanIntervalHours":48.0}"#;
        let s: MaintenanceState = serde_json::from_str(legacy).unwrap();
        let r = maintenance_readout(&s, 1_700_000_000_000);
        assert!(r.filter_enabled && r.descale_enabled && r.clean_enabled);
        assert!(!r.filter_ok); // 75 L over the 50 L capacity — still due
    }

    #[test]
    fn disabled_reminder_is_never_due() {
        let mut s = fresh_state();
        s.total_litres = 500.0; // way past filter capacity AND descale interval
        s.filter_enabled = Some(false);
        s.descale_enabled = Some(false);
        s.clean_enabled = Some(false);
        let r = maintenance_readout(&s, 1_700_000_000_000 + 100 * 3_600_000);
        // Counters still derive (the UI greys them, not hides the truth) …
        assert_eq!(r.filter_used_litres, 500.0);
        assert_eq!(r.filter_percent, 0.0);
        // … but nothing is ever due, so the shells' banners stay silent.
        assert!(r.filter_ok && r.descale_ok && r.clean_ok);
        assert!(!r.filter_enabled && !r.descale_enabled && !r.clean_enabled);
    }
}
