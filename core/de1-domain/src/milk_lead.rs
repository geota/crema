//! The learned per-device lead for the milk-probe stop (P5; milk-probes spec
//! §3.2; build-order row MP3, #851).
//!
//! The lead is how far ahead of the target the app-path stop fires, in
//! seconds of rise (`crate::milk_stop`). It starts at the device's default
//! (1.0 s for BLE thermometers, pyDE1's `STOP_LAG`; 0 for the Bengle wired
//! probe) and learns from each session's overshoot:
//! [`MilkStop::lead_sample_s`](crate::MilkStop::lead_sample_s) gives the lead
//! that session implies, and this model keeps a robust average of them.
//!
//! The shape is Decenza's stop-at-weight drip learning, which learns the
//! same kind of quantity (a lag in seconds, from overshoot over rate) —
//! `crate::saw_learning` ports it in full. This keeps only its gates and its
//! batch medians, per device:
//! - a sample outside `0..=`[`MAX_IMPLIED_LEAD_S`] is implausible and
//!   dropped, never clamped (Decenza's implied-lag gate,
//!   `settings_calibration.cpp:452-455`, 4 s; a negative lead has no
//!   physical meaning, so it is evidence of a bad session, not of a short
//!   lead);
//! - samples gather in batches of [`BATCH_SIZE`]; a batch whose samples
//!   spread more than [`BATCH_MAX_DEVIATION_S`] from its median is dropped,
//!   else its median is committed (`settings_calibration.cpp:23`, `:25`,
//!   `:819-837`);
//! - the newest [`MAX_HISTORY`] medians are kept (`:24`), and the lead is
//!   their median;
//! - the lead in use is always within `0..=`[`MAX_LEAD_S`], whatever was
//!   stored or sent.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Samples per batch before a median is committed. Decenza `kBatchSize = 3`
/// (`settings_calibration.cpp:23`).
pub const BATCH_SIZE: usize = 3;

/// Committed medians kept per device. Decenza `kMaxPairHistory = 10`
/// (`settings_calibration.cpp:24`).
pub const MAX_HISTORY: usize = 10;

/// A batch is dropped when any sample is further than this from its median,
/// seconds. Decenza `kBatchMaxDeviation = 1.5` (`settings_calibration.cpp:25`).
pub const BATCH_MAX_DEVIATION_S: f32 = 1.5;

/// A sample above this, seconds, is implausible and dropped. Decenza's
/// implied-lag ceiling (`settings_calibration.cpp:452-455`, 4 s).
pub const MAX_IMPLIED_LEAD_S: f32 = 4.0;

/// The most lead the stop will use, seconds. At the slowest rise worth
/// projecting (about 1 °C/s), 3 s already reaches the 3 °C projection cap
/// ([`MAX_PROJECTION_C`](crate::milk_stop::MAX_PROJECTION_C)), so a longer
/// lead could only matter on faster rises, where the cap holds it anyway
/// (spec §3.2: "kept within the 3 °C cap"; Crema's own).
pub const MAX_LEAD_S: f32 = 3.0;

/// Devices kept, so a stored model can't grow without bound (Crema's own).
/// The least recently taught device goes first.
pub const MAX_DEVICES: usize = 16;

/// What one session's sample did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LeadUpdate {
    /// Not finite, negative, or above [`MAX_IMPLIED_LEAD_S`]: ignored.
    Rejected,
    /// Kept; the batch now holds this many.
    Pending(usize),
    /// The batch spread too far; all of it was dropped.
    BatchDropped,
    /// The batch's median, seconds, was committed.
    Committed(f32),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct DeviceLead {
    #[serde(default)]
    pending: Vec<f32>,
    #[serde(default)]
    history: Vec<f32>,
    /// A counter of when it was last taught, for [`MAX_DEVICES`].
    #[serde(default)]
    taught: u64,
}

/// The learned leads, keyed by a device id the caller chooses (a BLE
/// thermometer's id, or one key for the Bengle wired probe).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MilkLeadModel {
    #[serde(default)]
    devices: BTreeMap<String, DeviceLead>,
    #[serde(default)]
    clock: u64,
}

impl MilkLeadModel {
    /// The lead to use for `device`: the median of its committed batches,
    /// else `default`; always within `0..=`[`MAX_LEAD_S`].
    #[must_use]
    pub fn lead(&self, device: &str, default: Duration) -> Duration {
        let learned = self.devices.get(device).and_then(|d| median(&d.history));
        let secs = learned.unwrap_or(default.as_secs_f32());
        Duration::from_secs_f32(clamp_lead(secs))
    }

    /// Teach `device` one session's implied lead, seconds
    /// ([`MilkStop::lead_sample_s`](crate::MilkStop::lead_sample_s)).
    pub fn add_sample(&mut self, device: &str, implied_lead_s: f32) -> LeadUpdate {
        if !(0.0..=MAX_IMPLIED_LEAD_S).contains(&implied_lead_s) {
            return LeadUpdate::Rejected;
        }
        self.clock = self.clock.saturating_add(1);
        let clock = self.clock;
        if !self.devices.contains_key(device) && self.devices.len() >= MAX_DEVICES {
            let oldest = self
                .devices
                .iter()
                .min_by_key(|(_, d)| d.taught)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.devices.remove(&k);
            }
        }
        let d = self.devices.entry(device.to_owned()).or_default();
        d.taught = clock;
        d.pending.push(implied_lead_s);
        if d.pending.len() < BATCH_SIZE {
            return LeadUpdate::Pending(d.pending.len());
        }
        let batch = std::mem::take(&mut d.pending);
        let Some(mid) = median(&batch) else {
            return LeadUpdate::BatchDropped;
        };
        if batch
            .iter()
            .any(|s| (s - mid).abs() > BATCH_MAX_DEVIATION_S)
        {
            return LeadUpdate::BatchDropped;
        }
        d.history.push(mid);
        if d.history.len() > MAX_HISTORY {
            let extra = d.history.len() - MAX_HISTORY;
            d.history.drain(..extra);
        }
        LeadUpdate::Committed(mid)
    }

    /// Forget what `device` learned; it goes back to its default.
    pub fn reset(&mut self, device: &str) {
        self.devices.remove(device);
    }
}

fn clamp_lead(secs: f32) -> f32 {
    if secs.is_finite() {
        secs.clamp(0.0, MAX_LEAD_S)
    } else {
        0.0
    }
}

/// The median of the finite values; the upper middle for an even count.
fn median(values: &[f32]) -> Option<f32> {
    let mut v: Vec<f32> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pull_run::tests_support::Rng;

    const BLE: Duration = Duration::from_secs(1);

    fn secs(d: Duration) -> f32 {
        d.as_secs_f32()
    }

    #[test]
    fn starts_at_the_default() {
        let m = MilkLeadModel::default();
        assert!((secs(m.lead("decent", BLE)) - 1.0).abs() < 1e-6);
        assert_eq!(m.lead("bengle", Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn a_batch_of_three_commits_its_median() {
        let mut m = MilkLeadModel::default();
        assert_eq!(m.add_sample("a", 1.4), LeadUpdate::Pending(1));
        assert_eq!(m.add_sample("a", 1.6), LeadUpdate::Pending(2));
        // Not learned until the batch commits.
        assert!((secs(m.lead("a", BLE)) - 1.0).abs() < 1e-6);
        assert_eq!(m.add_sample("a", 1.5), LeadUpdate::Committed(1.5));
        assert!((secs(m.lead("a", BLE)) - 1.5).abs() < 1e-6);
        // Per device: another device keeps its default.
        assert!((secs(m.lead("b", BLE)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_spread_batch_is_dropped() {
        let mut m = MilkLeadModel::default();
        m.add_sample("a", 0.5);
        m.add_sample("a", 1.0);
        assert_eq!(m.add_sample("a", 2.6), LeadUpdate::BatchDropped);
        assert!((secs(m.lead("a", BLE)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn implausible_samples_are_rejected_not_clamped() {
        let mut m = MilkLeadModel::default();
        assert_eq!(m.add_sample("a", f32::NAN), LeadUpdate::Rejected);
        assert_eq!(m.add_sample("a", f32::INFINITY), LeadUpdate::Rejected);
        assert_eq!(m.add_sample("a", 4.01), LeadUpdate::Rejected);
        for _ in 0..3 {
            assert_eq!(m.add_sample("a", -2.0), LeadUpdate::Rejected);
        }
        // Nothing learned: the default stands.
        assert!((secs(m.lead("a", BLE)) - 1.0).abs() < 1e-6);
        assert_eq!(m.add_sample("a", 0.0), LeadUpdate::Pending(1));
        assert_eq!(m.add_sample("a", 4.0), LeadUpdate::Pending(2));
    }

    #[test]
    fn the_lead_in_use_never_passes_the_cap() {
        let mut m = MilkLeadModel::default();
        for _ in 0..3 {
            m.add_sample("a", 3.9);
        }
        assert!((secs(m.lead("a", BLE)) - MAX_LEAD_S).abs() < 1e-6);
        // A default above the cap is held to it too.
        assert!((secs(m.lead("z", Duration::from_secs(9))) - MAX_LEAD_S).abs() < 1e-6);
    }

    #[test]
    fn a_stored_model_with_wild_values_still_gives_a_bounded_lead() {
        let json = r#"{"devices":{"a":{"history":[-50.0, 1e30, 99.0]}}}"#;
        let m: MilkLeadModel = serde_json::from_str(json).unwrap();
        let lead = secs(m.lead("a", BLE));
        assert!((0.0..=MAX_LEAD_S).contains(&lead), "{lead}");
    }

    #[test]
    fn history_keeps_the_newest_ten() {
        let mut m = MilkLeadModel::default();
        for i in 0..12_u8 {
            let s = f32::from(i) * 0.1;
            for _ in 0..3 {
                m.add_sample("a", s);
            }
        }
        let d = m.devices.get("a").unwrap();
        assert_eq!(d.history.len(), MAX_HISTORY);
        assert!((d.history[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn devices_are_capped_least_recently_taught_first() {
        let mut m = MilkLeadModel::default();
        for i in 0..=MAX_DEVICES {
            m.add_sample(&format!("d{i}"), 1.0);
        }
        assert_eq!(m.devices.len(), MAX_DEVICES);
        assert!(!m.devices.contains_key("d0"));
    }

    /// Property: whatever samples arrive, in any order, for any devices, the
    /// lead in use is finite and within `0..=MAX_LEAD_S`.
    #[test]
    fn property_the_learned_lead_stays_within_bounds() {
        let specials = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1e9,
            1e9,
            4.0,
            0.0,
        ];
        for seed in 0..400 {
            let mut rng = Rng::new(seed);
            let mut m = MilkLeadModel::default();
            for _ in 0..rng.below(80) {
                let dev = format!("d{}", rng.below(4));
                #[allow(clippy::cast_precision_loss, reason = "a small test draw")]
                let s = if rng.below(5) == 0 {
                    specials[rng.index(specials.len())]
                } else {
                    rng.below(10_000) as f32 / 1000.0 - 3.0
                };
                m.add_sample(&dev, s);
                for d in 0..4 {
                    let lead = secs(m.lead(&format!("d{d}"), BLE));
                    assert!(
                        lead.is_finite() && (0.0..=MAX_LEAD_S).contains(&lead),
                        "seed {seed}: {lead}"
                    );
                }
            }
        }
    }

    /// Property: a device whose sessions all imply the same lead learns that
    /// lead (within bounds) after one batch, and noise inside the batch gate
    /// keeps it within the noise.
    #[test]
    fn property_a_steady_device_converges() {
        for seed in 0..200 {
            let mut rng = Rng::new(seed);
            #[allow(clippy::cast_precision_loss, reason = "a small test draw")]
            let truth = rng.below(3_000) as f32 / 1000.0;
            let mut m = MilkLeadModel::default();
            for _ in 0..(BATCH_SIZE * 4) {
                #[allow(clippy::cast_precision_loss, reason = "a small test draw")]
                let noise = (rng.below(1_000) as f32 / 1000.0 - 0.5) * 0.4;
                m.add_sample("a", truth + noise);
            }
            let lead = secs(m.lead("a", BLE));
            assert!(
                (lead - truth).abs() <= 0.21,
                "seed {seed}: {lead} vs {truth}"
            );
        }
    }
}
