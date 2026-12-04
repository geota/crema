//! Flow calibration writes (#674): the multiplier each profile pours at on a
//! DE1, the per-machine state behind it, and when Crema may write it
//! (`planning/specs/auto-flow-calibration-v2.md` §2.2, §3, §4.5, §5, §6).
//!
//! - **Thousandths throughout.** Every value is the register's own unit, raw
//!   `int(1000 × m)`, so each comparison and write is an exact integer. A
//!   float is turned into thousandths once, rounded to the nearest
//!   ([`to_milli`]); de1app, Decenza and decaid truncate (`int()`,
//!   `static_cast`, `toInt`), which sends `0.29` as 289.
//! - **Hands-off vs managed** (§3.2). A machine is managed only while the
//!   switch is on or a profile has a Fixed value. A hands-off machine gets no
//!   automatic write and no outside-change check.
//! - **First arming adopts** (§3.2, §5.3): the register becomes the machine
//!   default and nothing is written.
//! - **The firmware cap** (§2.2): a write is `min(stored, cap)`, 2.0 below
//!   build 1337 or on an unknown build, 3.0 from 1337. A stored value above
//!   the cap is kept.
//! - **The write decision** ([`decide_write`]): only on a managed, checked
//!   link, with nothing waiting for the user, and only while the machine is
//!   Idle or Sleep with no session, settle, upload, start or firmware flash
//!   open ([`WriteGate`]).
//!
//! The state is persisted inside
//! [`FlowCalibrationState`](crate::flow_calibration::FlowCalibrationState):
//! a blob that doesn't parse starts fresh, which is hands-off, so a missing
//! or corrupt ledger never writes.

use std::collections::BTreeMap;

use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::BeverageType;
use crate::flow_calibration::{BATCH_SIZE, BatchUpdate, clamp_range};

/// The firmware's cap below build [`WIDE_CAP_BUILD`] or on an unknown build,
/// thousandths.
pub const CAP_NARROW_MILLI: u32 = 2000;
/// The firmware's cap from build [`WIDE_CAP_BUILD`], thousandths.
pub const CAP_WIDE_MILLI: u32 = 3000;
/// The first firmware build with the 3.0 cap (Decenza
/// `maincontroller.cpp:3663-3666`).
pub const WIDE_CAP_BUILD: u32 = 1337;
/// The lowest machine default a user sets, thousandths (Decenza
/// `settings_calibration.cpp:147`).
pub const DEFAULT_MIN_MILLI: u32 = 350;
/// The lowest Fixed value, thousandths (Decenza `settings_calibration.h:86`).
pub const FIXED_MIN_MILLI: u32 = 500;
/// The highest Fixed value, before the firmware cap, thousandths (Decenza
/// `settings_calibration.h:87`).
pub const FIXED_MAX_MILLI: u32 = 2700;
/// A value above this is shown amber, "unusually high" (Decenza
/// `maincontroller.cpp:4075-4079`).
pub const UNUSUALLY_HIGH_MILLI: u32 = 1800;
/// History entries kept per profile and per machine.
pub const HISTORY_LEN: usize = 10;
/// Suggestion cards a profile gets before "Not now" twice stops them.
pub const MAX_SUGGESTION_CARDS: u8 = 2;
/// Unverified writes remembered per machine (a run of rapid switches).
const IN_FLIGHT_MAX: usize = 8;

/// The firmware's cap on build `build`, thousandths.
#[must_use]
pub fn fw_cap_milli(build: Option<u32>) -> u32 {
    match build {
        Some(b) if b >= WIDE_CAP_BUILD => CAP_WIDE_MILLI,
        _ => CAP_NARROW_MILLI,
    }
}

/// A multiplier in thousandths, rounded to the nearest; `None` when it isn't
/// a finite value above zero or doesn't fit the register's 16 bits.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn to_milli(value: f32) -> Option<u32> {
    let milli = (f64::from(value) * 1000.0).round();
    // NaN fails both comparisons; ±∞ and anything under 0.0005 fail one.
    (milli >= 1.0 && milli <= f64::from(u16::MAX)).then_some(milli as u32)
}

/// Thousandths as a multiplier.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn from_milli(milli: u32) -> f32 {
    (f64::from(milli) / 1000.0) as f32
}

/// The range Auto learns in on build `build`, thousandths (§2.2).
#[must_use]
pub fn auto_range_milli(build: Option<u32>) -> (u32, u32) {
    let (lo, hi) = clamp_range(build);
    (
        to_milli(lo).unwrap_or(FIXED_MIN_MILLI),
        to_milli(hi).unwrap_or(FIXED_MIN_MILLI),
    )
}

/// The range a Fixed value takes on build `build`: 0.5 to `min(2.7, cap)`.
#[must_use]
pub fn fixed_range_milli(build: Option<u32>) -> (u32, u32) {
    (FIXED_MIN_MILLI, FIXED_MAX_MILLI.min(fw_cap_milli(build)))
}

/// The range a hand-set machine default takes on build `build`: 0.35 to the
/// cap.
#[must_use]
pub fn default_range_milli(build: Option<u32>) -> (u32, u32) {
    (DEFAULT_MIN_MILLI, fw_cap_milli(build))
}

/// What Crema writes for a stored value on build `build`: the value, capped.
#[must_use]
pub fn write_raw(stored: u32, build: Option<u32>) -> u32 {
    stored.min(fw_cap_milli(build))
}

/// A profile's place in flow calibration, by beverage type (§3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileClass {
    /// Learns, and feeds the seed median.
    Espresso,
    /// Learns (filter, pour-over, manual).
    Other,
    /// Never has a value (cleaning, calibration).
    Ineligible,
}

impl ProfileClass {
    /// The class of a profile of `beverage`.
    #[must_use]
    pub fn of(beverage: BeverageType) -> Self {
        match beverage {
            BeverageType::Espresso => Self::Espresso,
            BeverageType::Manual | BeverageType::Pourover => Self::Other,
            BeverageType::Calibrate | BeverageType::Cleaning => Self::Ineligible,
        }
    }
}

/// The profile the DE1 is meant to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveProfile<'a> {
    /// Its library id.
    pub id: &'a str,
    /// Its beverage type.
    pub beverage: BeverageType,
}

/// Which value a history entry changed.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowCalSlot {
    /// The profile's Auto value.
    Auto,
    /// The profile's Fixed value (`None` = Fixed off).
    Fixed,
    /// The machine default.
    Default,
}

/// Why a value changed (§6).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowCalSource {
    /// A batch Auto learned.
    Auto,
    /// The user set or cleared a Fixed value.
    Fixed,
    /// The user undid the change before.
    Undo,
    /// The user asked a profile to relearn.
    Relearn,
    /// First arming took the register as the machine default.
    Adopted,
    /// The user kept a value changed outside Crema.
    Kept,
    /// The user set the machine default.
    Default,
}

/// One change to a value.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalHistoryEntry {
    /// When, unix ms, when the caller knew.
    #[typeshare(serialized_as = "Option<I64>")]
    pub at_ms: Option<u64>,
    /// The value it changed.
    pub slot: FlowCalSlot,
    /// The value before, thousandths.
    pub old: Option<u32>,
    /// The value after, thousandths.
    pub new: Option<u32>,
    /// Why.
    pub source: FlowCalSource,
    /// Shots behind it (a batch's), else 0.
    pub shots: u32,
}

/// One profile's flow calibration on one machine (§6).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfileControl {
    /// The Fixed value, remembered while the profile is in Auto.
    pub fixed: Option<u32>,
    /// Whether the Fixed value applies.
    pub fixed_on: bool,
    /// The Auto value.
    pub auto_value: Option<u32>,
    /// Auto completed a batch for it.
    pub learned: bool,
    /// Its beverage type is espresso (only those feed the seed).
    pub espresso: bool,
    /// The `seq` of the last batch applied or settled under Auto.
    pub applied_seq: Option<u64>,
    /// Newest last, at most [`HISTORY_LEN`].
    pub history: Vec<FlowCalHistoryEntry>,
    /// "Not now"s on its suggestion card.
    pub suggest_dismissals: u8,
    /// The shot whose detail shows its suggestion card.
    pub card: Option<String>,
}

impl ProfileControl {
    /// The Fixed value, when it applies.
    #[must_use]
    pub fn fixed_value(&self) -> Option<u32> {
        self.fixed.filter(|_| self.fixed_on)
    }
}

/// A register value changed outside Crema, waiting for the user (§5.3).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalAttention {
    /// The profile active when it was found.
    pub profile_id: Option<String>,
    /// What the DE1 reads, thousandths.
    pub reads: u32,
    /// What Crema expected, thousandths.
    pub expects: Option<u32>,
}

/// One machine's flow calibration (§6).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MachineControl {
    /// Auto flow calibration is on.
    pub switch_on: bool,
    /// The multiplier for profiles without their own value; `None` until
    /// first arming adopts the register.
    pub machine_default: Option<u32>,
    /// The register value Crema last saw confirmed, thousandths.
    pub last_verified_raw: Option<u32>,
    /// Writes sent but not yet read back, oldest first: a connect that reads
    /// one of them knows the write landed.
    pub in_flight: Vec<u32>,
    /// A register value changed outside Crema, waiting for the user.
    pub attention: Option<FlowCalAttention>,
    /// Per profile, by library id.
    pub profiles: BTreeMap<String, ProfileControl>,
    /// The machine default's changes, newest last.
    pub history: Vec<FlowCalHistoryEntry>,
    /// "Use defaults" on the weight estimate's retention (#675): the refit
    /// doesn't run until "Learn again".
    pub retention_defaults: bool,
}

/// A profile's mode on a machine.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowCalMode {
    /// Learns its value (switch on, no Fixed value).
    Auto,
    /// Its Fixed value.
    Fixed,
    /// The machine default (switch off, no Fixed value).
    Default,
    /// Never has a value (cleaning, calibration).
    Ineligible,
}

/// What a connect's register read found (§5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectCheck {
    /// The machine is hands-off: nothing checked.
    HandsOff,
    /// First arming: the read became the machine default; write nothing.
    Adopted,
    /// The read is Crema's own value: write the active profile's if it
    /// differs.
    Own,
    /// The read is a change made outside Crema: write nothing, ask the user.
    OutsideChange,
}

/// What a register read in a session found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadbackOutcome {
    /// The machine is hands-off: nothing checked.
    HandsOff,
    /// The newest write (or, with none waiting, an earlier one) landed.
    Verified,
    /// The value Crema last verified, with no write waiting.
    Unchanged,
    /// An older write's value while a newer one waits: not credited.
    Stale,
    /// A value Crema never wrote: write nothing more, ask the user.
    OutsideChange,
}

/// What a completed batch did (§3.4, §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchOutcome {
    /// Nothing: an ineligible or Fixed profile, or a change waiting for the
    /// user.
    Ignored,
    /// Auto took a new value.
    Applied {
        /// The value before.
        old: Option<u32>,
        /// The value after.
        new: u32,
    },
    /// Auto checked and kept its value.
    Settled,
    /// The switch is off and the batch suggests a change.
    Suggested,
}

/// Whether the machine is quiet enough for Crema to write the register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct WriteGate {
    /// The core is a read-only mirror (a remote).
    pub mirror: bool,
    /// A firmware flash holds the link.
    pub flashing: bool,
    /// The machine's state, `None` before this link's first report.
    pub state: Option<MachineState>,
    /// A shot, steam, hot-water or flush session is open.
    pub session_open: bool,
    /// A shot's post-stop settle is running.
    pub settling: bool,
    /// A profile upload is running.
    pub uploading: bool,
    /// A shot start is running (its sync, flush or request).
    pub starting: bool,
    /// Crema asked for a flow state (or a maintenance cycle) and no report
    /// has shown the machine leave Idle or Sleep yet.
    pub requesting: bool,
}

/// Why Crema writes nothing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A remote never writes.
    Mirror,
    /// A firmware flash holds the link.
    Flashing,
    /// The machine is not Idle or Sleep, or its state is unknown.
    NotQuiet,
    /// A session, settle, upload or start is open.
    Busy,
    /// This link's connect check hasn't run.
    NotChecked,
    /// The machine is hands-off.
    HandsOff,
    /// A change made outside Crema waits for the user.
    Attention,
    /// Nothing to write: no value yet.
    NoValue,
    /// The DE1 holds the value already (or it's on its way).
    Holds,
}

impl Hold {
    /// The hold lifts by itself once the machine is quiet; the others end
    /// the write request.
    #[must_use]
    pub fn waits(self) -> bool {
        matches!(
            self,
            Self::Flashing | Self::NotQuiet | Self::Busy | Self::NotChecked
        )
    }
}

impl WriteGate {
    /// Why the machine may not be written now, or `None` when it may.
    #[must_use]
    pub fn hold(&self) -> Option<Hold> {
        if self.mirror {
            Some(Hold::Mirror)
        } else if self.flashing {
            Some(Hold::Flashing)
        } else if !self
            .state
            .is_some_and(|s| matches!(s, MachineState::Idle | MachineState::Sleep))
        {
            Some(Hold::NotQuiet)
        } else if self.session_open
            || self.settling
            || self.uploading
            || self.starting
            || self.requesting
        {
            Some(Hold::Busy)
        } else {
            None
        }
    }
}

/// The write decision (§5.1, §5.2): the raw value to write now, or why not.
///
/// - `control`: the machine's state; `desired`: the active profile's
///   capped value ([`MachineControl::desired_raw`]);
/// - `current`: what the DE1 holds or is about to (the newest unverified
///   write, else the last verified value);
/// - `checked`: this link's connect check ran.
///
/// # Errors
/// The [`Hold`] that keeps Crema from writing.
pub fn decide_write(
    control: &MachineControl,
    desired: Option<u32>,
    current: Option<u32>,
    gate: &WriteGate,
    checked: bool,
) -> Result<u32, Hold> {
    if let Some(hold) = gate.hold() {
        return Err(hold);
    }
    if !checked {
        return Err(Hold::NotChecked);
    }
    if !control.managed() {
        return Err(Hold::HandsOff);
    }
    if control.attention.is_some() {
        return Err(Hold::Attention);
    }
    let raw = desired.ok_or(Hold::NoValue)?;
    if current == Some(raw) {
        return Err(Hold::Holds);
    }
    Ok(raw)
}

/// The median of `values` in thousandths, rounded half up.
#[allow(clippy::cast_possible_truncation)]
fn median_milli(sorted: &[u32]) -> Option<u32> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    Some(if n.is_multiple_of(2) {
        (sorted[n / 2 - 1] + sorted[n / 2]).div_ceil(2)
    } else {
        sorted[n / 2]
    })
}

/// Push `entry` onto `history`, keeping the newest [`HISTORY_LEN`].
fn record(history: &mut Vec<FlowCalHistoryEntry>, entry: FlowCalHistoryEntry) {
    history.push(entry);
    let excess = history.len().saturating_sub(HISTORY_LEN);
    history.drain(..excess);
}

impl MachineControl {
    /// Nothing set yet: left out of the persisted blob.
    #[must_use]
    pub fn is_untouched(&self) -> bool {
        *self == Self::default()
    }

    /// Crema manages the register: the switch is on or a profile has a
    /// Fixed value (§3.2).
    #[must_use]
    pub fn managed(&self) -> bool {
        self.switch_on || self.profiles.values().any(|p| p.fixed_value().is_some())
    }

    /// `profile_id`'s state, if Crema has seen it.
    #[must_use]
    pub fn profile(&self, profile_id: &str) -> Option<&ProfileControl> {
        self.profiles.get(profile_id)
    }

    /// Note that `profile` is active, so its beverage type is known.
    pub fn note_profile(&mut self, profile: ActiveProfile<'_>) {
        let class = ProfileClass::of(profile.beverage);
        if class == ProfileClass::Ineligible {
            return;
        }
        self.profiles
            .entry(profile.id.to_owned())
            .or_default()
            .espresso = class == ProfileClass::Espresso;
    }

    /// `profile`'s mode.
    #[must_use]
    pub fn mode(&self, profile: ActiveProfile<'_>) -> FlowCalMode {
        if ProfileClass::of(profile.beverage) == ProfileClass::Ineligible {
            FlowCalMode::Ineligible
        } else if self
            .profile(profile.id)
            .is_some_and(|p| p.fixed_value().is_some())
        {
            FlowCalMode::Fixed
        } else if self.switch_on {
            FlowCalMode::Auto
        } else {
            FlowCalMode::Default
        }
    }

    /// The median of the learned espresso profiles' Auto values other than
    /// `except`, once there are two; from four, those outside a 1.5 × IQR
    /// fence are left out unless that leaves fewer than two (Decenza
    /// `maincontroller.cpp:4010-4054`, used here as a seed only).
    #[must_use]
    pub fn seed(&self, except: &str) -> Option<u32> {
        let mut values: Vec<u32> = self
            .profiles
            .iter()
            .filter(|(id, p)| id.as_str() != except && p.espresso && p.learned)
            .filter_map(|(_, p)| p.auto_value)
            .collect();
        if values.len() < 2 {
            return None;
        }
        values.sort_unstable();
        if values.len() >= 4 {
            let n = values.len();
            let q1 = f64::from(values[n / 4]);
            let q3 = f64::from(values[3 * n / 4]);
            let iqr = q3 - q1;
            let (lo, hi) = (q1 - 1.5 * iqr, q3 + 1.5 * iqr);
            let fenced: Vec<u32> = values
                .iter()
                .copied()
                .filter(|v| (lo..=hi).contains(&f64::from(*v)))
                .collect();
            if fenced.len() >= 2 {
                values = fenced;
            }
        }
        median_milli(&values)
    }

    /// The value a profile without an Auto value starts Auto at (§4.5): a
    /// new espresso profile with no learned value and no qualifying shots
    /// takes the [`seed`](Self::seed) when there is one, any other the
    /// machine default. (A profile leaving Fixed starts at its Fixed value:
    /// [`set_fixed`](Self::set_fixed).) Never a register value Crema didn't
    /// write for it.
    #[must_use]
    pub fn start_value(&self, profile: ActiveProfile<'_>, has_rows: bool) -> Option<u32> {
        let own = self.profile(profile.id);
        let new = !own.is_some_and(|p| p.learned) && !has_rows;
        if new
            && ProfileClass::of(profile.beverage) == ProfileClass::Espresso
            && let Some(seed) = self.seed(profile.id)
        {
            return Some(seed);
        }
        self.machine_default
    }

    /// The value `profile` pours at, before the cap: its Fixed value, its
    /// Auto value (or Auto start), else the machine default. `None` before
    /// first arming.
    #[must_use]
    pub fn value_for(&self, profile: Option<ActiveProfile<'_>>, has_rows: bool) -> Option<u32> {
        let Some(profile) = profile else {
            return self.machine_default;
        };
        match self.mode(profile) {
            FlowCalMode::Fixed => self
                .profile(profile.id)
                .and_then(ProfileControl::fixed_value),
            FlowCalMode::Auto => self
                .profile(profile.id)
                .and_then(|p| p.auto_value)
                .or_else(|| self.start_value(profile, has_rows)),
            FlowCalMode::Default | FlowCalMode::Ineligible => self.machine_default,
        }
    }

    /// What Crema writes for `profile` on build `build`: its value, capped;
    /// `None` on a hands-off machine or before first arming.
    #[must_use]
    pub fn desired_raw(
        &self,
        profile: Option<ActiveProfile<'_>>,
        build: Option<u32>,
        has_rows: bool,
    ) -> Option<u32> {
        if !self.managed() {
            return None;
        }
        self.value_for(profile, has_rows)
            .map(|v| write_raw(v, build))
    }

    /// Fix a profile in Auto at its start value, so it doesn't move as other
    /// profiles learn. Returns whether anything changed.
    pub fn freeze_auto_start(&mut self, profile: ActiveProfile<'_>, has_rows: bool) -> bool {
        if self.mode(profile) != FlowCalMode::Auto
            || self
                .profile(profile.id)
                .is_some_and(|p| p.auto_value.is_some())
        {
            return false;
        }
        let Some(start) = self.start_value(profile, has_rows) else {
            return false;
        };
        self.profiles
            .entry(profile.id.to_owned())
            .or_default()
            .auto_value = Some(start);
        true
    }

    /// First arming (§3.2): the register becomes the machine default. Only
    /// before any verified value; returns whether it adopted.
    pub fn adopt(&mut self, read: u32, at_ms: Option<u64>) -> bool {
        if self.last_verified_raw.is_some() || read == 0 {
            return false;
        }
        record(
            &mut self.history,
            FlowCalHistoryEntry {
                at_ms,
                slot: FlowCalSlot::Default,
                old: self.machine_default,
                new: Some(read),
                source: FlowCalSource::Adopted,
                shots: 0,
            },
        );
        self.machine_default = Some(read);
        self.last_verified_raw = Some(read);
        self.in_flight.clear();
        true
    }

    /// The connect check (§5.3) on the register's first read on a link.
    /// `active_id` and `desired` say who expected what, for the attention.
    pub fn connect_check(
        &mut self,
        read: u32,
        at_ms: Option<u64>,
        active_id: Option<&str>,
        desired: Option<u32>,
    ) -> ConnectCheck {
        if !self.managed() {
            return ConnectCheck::HandsOff;
        }
        if self.last_verified_raw.is_none() {
            return if self.adopt(read, at_ms) {
                ConnectCheck::Adopted
            } else {
                ConnectCheck::HandsOff
            };
        }
        if self.last_verified_raw == Some(read) || self.in_flight.contains(&read) {
            self.last_verified_raw = Some(read);
            self.in_flight.clear();
            return ConnectCheck::Own;
        }
        self.outside_change(read, active_id, desired);
        ConnectCheck::OutsideChange
    }

    /// A register read in a session. `confirms` says how it stands to
    /// Crema's writes: `None` with none waiting; `Some(true)` when it is the
    /// read-back of the newest one, with that value; `Some(false)` when a
    /// write waits and this read doesn't confirm it.
    pub fn readback(
        &mut self,
        read: u32,
        confirms: Option<bool>,
        active_id: Option<&str>,
        desired: Option<u32>,
    ) -> ReadbackOutcome {
        if !self.managed() {
            return ReadbackOutcome::HandsOff;
        }
        let known = self.last_verified_raw == Some(read) || self.in_flight.contains(&read);
        match confirms {
            Some(true) => {
                self.last_verified_raw = Some(read);
                self.in_flight.clear();
                ReadbackOutcome::Verified
            }
            Some(false) if known => ReadbackOutcome::Stale,
            None if self.last_verified_raw == Some(read) => ReadbackOutcome::Unchanged,
            None if known => {
                self.last_verified_raw = Some(read);
                self.in_flight.clear();
                ReadbackOutcome::Verified
            }
            _ => {
                self.outside_change(read, active_id, desired);
                ReadbackOutcome::OutsideChange
            }
        }
    }

    fn outside_change(&mut self, read: u32, active_id: Option<&str>, desired: Option<u32>) {
        self.in_flight.clear();
        if self.attention.is_none() {
            self.attention = Some(FlowCalAttention {
                profile_id: active_id.map(str::to_owned),
                reads: read,
                expects: desired,
            });
        }
    }

    /// Crema sent `raw`: remember it until a read-back confirms it.
    pub fn sent(&mut self, raw: u32) {
        self.in_flight.retain(|r| *r != raw);
        self.in_flight.push(raw);
        let excess = self.in_flight.len().saturating_sub(IN_FLIGHT_MAX);
        self.in_flight.drain(..excess);
    }

    /// A completed batch for `profile` (§3.4, §4.3). `through_seq` is its
    /// newest row and `shot_id` the shot that completed it.
    pub fn batch(
        &mut self,
        profile: ActiveProfile<'_>,
        update: &BatchUpdate,
        through_seq: u64,
        shot_id: &str,
        at_ms: Option<u64>,
        build: Option<u32>,
    ) -> BatchOutcome {
        match self.mode(profile) {
            FlowCalMode::Ineligible | FlowCalMode::Fixed => BatchOutcome::Ignored,
            FlowCalMode::Auto if self.attention.is_some() => BatchOutcome::Ignored,
            FlowCalMode::Auto => self.apply_update(profile.id, update, through_seq, at_ms, build),
            FlowCalMode::Default => {
                if !update.change {
                    return BatchOutcome::Ignored;
                }
                let p = self.profiles.entry(profile.id.to_owned()).or_default();
                if p.suggest_dismissals < MAX_SUGGESTION_CARDS {
                    p.card = Some(shot_id.to_owned());
                }
                BatchOutcome::Suggested
            }
        }
    }

    /// Apply a batch's update to `profile_id`'s Auto value.
    fn apply_update(
        &mut self,
        profile_id: &str,
        update: &BatchUpdate,
        through_seq: u64,
        at_ms: Option<u64>,
        build: Option<u32>,
    ) -> BatchOutcome {
        let p = self.profiles.entry(profile_id.to_owned()).or_default();
        p.learned = true;
        p.applied_seq = Some(through_seq);
        p.card = None;
        let (lo, hi) = auto_range_milli(build);
        let new = update
            .change
            .then(|| to_milli(update.value))
            .flatten()
            .map(|v| v.clamp(lo, hi));
        match new {
            Some(new) if p.auto_value != Some(new) => {
                let old = p.auto_value;
                record(
                    &mut p.history,
                    FlowCalHistoryEntry {
                        at_ms,
                        slot: FlowCalSlot::Auto,
                        old,
                        new: Some(new),
                        source: FlowCalSource::Auto,
                        shots: u32::try_from(BATCH_SIZE).unwrap_or(u32::MAX),
                    },
                );
                p.auto_value = Some(new);
                BatchOutcome::Applied { old, new }
            }
            _ => BatchOutcome::Settled,
        }
    }

    /// Turn the switch on or off. On, each profile without a Fixed value
    /// takes the batch waiting for it (`waiting` gives a profile's last
    /// check, newer than any it applied).
    pub fn set_switch(
        &mut self,
        on: bool,
        at_ms: Option<u64>,
        build: Option<u32>,
        waiting: impl Fn(&str) -> Option<(u64, BatchUpdate)>,
    ) {
        self.switch_on = on;
        if !on {
            return;
        }
        let ids: Vec<String> = self.profiles.keys().cloned().collect();
        for id in ids {
            let p = &self.profiles[&id];
            if p.fixed_value().is_some() {
                continue;
            }
            let Some((seq, update)) = waiting(&id) else {
                continue;
            };
            if p.applied_seq.is_some_and(|s| s >= seq) || !update.change {
                continue;
            }
            self.apply_update(&id, &update, seq, at_ms, build);
        }
    }

    /// Set `profile_id`'s Fixed value (`Some`, clamped to
    /// [`fixed_range_milli`]) or turn it off (`None`). Off with the switch on,
    /// the profile enters Auto at the Fixed value it leaves (§4.5). Returns
    /// whether anything changed.
    pub fn set_fixed(
        &mut self,
        profile_id: &str,
        value: Option<u32>,
        at_ms: Option<u64>,
        build: Option<u32>,
    ) -> bool {
        let (lo, hi) = fixed_range_milli(build);
        let value = value.map(|v| v.clamp(lo, hi));
        let switch_on = self.switch_on;
        let p = self.profiles.entry(profile_id.to_owned()).or_default();
        let old = p.fixed_value();
        if old == value {
            return false;
        }
        record(
            &mut p.history,
            FlowCalHistoryEntry {
                at_ms,
                slot: FlowCalSlot::Fixed,
                old,
                new: value,
                source: FlowCalSource::Fixed,
                shots: 0,
            },
        );
        match value {
            Some(v) => {
                p.fixed = Some(v);
                p.fixed_on = true;
                p.card = None;
            }
            None => {
                p.fixed_on = false;
                if switch_on {
                    p.auto_value = old;
                }
            }
        }
        true
    }

    /// Set the machine default, clamped to [`default_range_milli`]. Returns
    /// whether it changed.
    pub fn set_default(&mut self, value: u32, at_ms: Option<u64>, build: Option<u32>) -> bool {
        let (lo, hi) = default_range_milli(build);
        let value = value.clamp(lo, hi);
        if self.machine_default == Some(value) {
            return false;
        }
        record(
            &mut self.history,
            FlowCalHistoryEntry {
                at_ms,
                slot: FlowCalSlot::Default,
                old: self.machine_default,
                new: Some(value),
                source: FlowCalSource::Default,
                shots: 0,
            },
        );
        self.machine_default = Some(value);
        true
    }

    /// Relearn `profile` from its start value. Only in Auto; returns the new
    /// start value. The caller empties its batch.
    pub fn relearn(&mut self, profile: ActiveProfile<'_>, at_ms: Option<u64>) -> Option<u32> {
        if self.mode(profile) != FlowCalMode::Auto {
            return None;
        }
        let p = self.profiles.entry(profile.id.to_owned()).or_default();
        let old = p.auto_value;
        p.auto_value = None;
        p.learned = false;
        p.card = None;
        let start = self.start_value(profile, false);
        let p = self.profiles.entry(profile.id.to_owned()).or_default();
        p.auto_value = start;
        record(
            &mut p.history,
            FlowCalHistoryEntry {
                at_ms,
                slot: FlowCalSlot::Auto,
                old,
                new: start,
                source: FlowCalSource::Relearn,
                shots: 0,
            },
        );
        start
    }

    /// Undo the newest change in `profile_id`'s history (`None`: the machine
    /// default's). An adoption has nothing to go back to. Returns the entry
    /// undone.
    pub fn undo(
        &mut self,
        profile_id: Option<&str>,
        at_ms: Option<u64>,
    ) -> Option<FlowCalHistoryEntry> {
        let last = match profile_id {
            Some(id) => self.profile(id)?.history.last()?.clone(),
            None => self.history.last()?.clone(),
        };
        if last.source == FlowCalSource::Adopted {
            return None;
        }
        let back = FlowCalHistoryEntry {
            at_ms,
            slot: last.slot,
            old: last.new,
            new: last.old,
            source: FlowCalSource::Undo,
            shots: 0,
        };
        match (profile_id, last.slot) {
            (None, FlowCalSlot::Default) => {
                let old = last.old?;
                self.machine_default = Some(old);
                record(&mut self.history, back);
            }
            (Some(id), slot) => {
                let p = self.profiles.get_mut(id)?;
                match slot {
                    FlowCalSlot::Auto => p.auto_value = last.old,
                    FlowCalSlot::Fixed => match last.old {
                        Some(v) => {
                            p.fixed = Some(v);
                            p.fixed_on = true;
                        }
                        None => p.fixed_on = false,
                    },
                    FlowCalSlot::Default => return None,
                }
                record(&mut p.history, back);
            }
            (None, _) => return None,
        }
        Some(last)
    }

    /// Settle a change made outside Crema: `keep` takes the DE1's value as
    /// the attention profile's own (its Auto or Fixed value, else the machine
    /// default); otherwise Crema's value goes back. Either way the register's
    /// value is now known, so later reads compare with it. Returns whether
    /// there was one.
    pub fn resolve_attention(
        &mut self,
        keep: bool,
        beverage: Option<BeverageType>,
        at_ms: Option<u64>,
    ) -> bool {
        let Some(att) = self.attention.take() else {
            return false;
        };
        self.last_verified_raw = Some(att.reads);
        self.in_flight.clear();
        if !keep {
            return true;
        }
        let entry = |slot, old| FlowCalHistoryEntry {
            at_ms,
            slot,
            old,
            new: Some(att.reads),
            source: FlowCalSource::Kept,
            shots: 0,
        };
        let profile = att
            .profile_id
            .as_deref()
            .zip(beverage)
            .map(|(id, beverage)| ActiveProfile { id, beverage });
        match profile.map(|p| (p, self.mode(p))) {
            Some((p, FlowCalMode::Fixed)) => {
                let c = self.profiles.entry(p.id.to_owned()).or_default();
                let old = c.fixed_value();
                record(&mut c.history, entry(FlowCalSlot::Fixed, old));
                c.fixed = Some(att.reads);
            }
            Some((p, FlowCalMode::Auto)) => {
                let c = self.profiles.entry(p.id.to_owned()).or_default();
                let old = c.auto_value;
                record(&mut c.history, entry(FlowCalSlot::Auto, old));
                c.auto_value = Some(att.reads);
            }
            _ => {
                let old = self.machine_default;
                record(&mut self.history, entry(FlowCalSlot::Default, old));
                self.machine_default = Some(att.reads);
            }
        }
        true
    }

    /// Hide `profile_id`'s suggestion card ("Not now"). Returns whether one
    /// showed.
    pub fn dismiss_suggestion(&mut self, profile_id: &str) -> bool {
        let Some(p) = self.profiles.get_mut(profile_id) else {
            return false;
        };
        if p.card.take().is_none() {
            return false;
        }
        p.suggest_dismissals = p.suggest_dismissals.saturating_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESPRESSO: BeverageType = BeverageType::Espresso;

    fn active(id: &str) -> ActiveProfile<'_> {
        ActiveProfile {
            id,
            beverage: ESPRESSO,
        }
    }

    fn quiet() -> WriteGate {
        WriteGate {
            mirror: false,
            flashing: false,
            state: Some(MachineState::Idle),
            session_open: false,
            settling: false,
            uploading: false,
            starting: false,
            requesting: false,
        }
    }

    fn armed(default: u32) -> MachineControl {
        let mut c = MachineControl {
            switch_on: true,
            ..MachineControl::default()
        };
        assert!(c.adopt(default, None));
        c
    }

    fn update(value: f32, c: f32) -> BatchUpdate {
        BatchUpdate {
            median: value,
            c,
            value,
            change: (value - c).abs() > 0.03 * c,
        }
    }

    #[test]
    fn writes_clamp_to_2_0_below_1337_and_3_0_from_1337() {
        assert_eq!(fw_cap_milli(None), 2000);
        assert_eq!(fw_cap_milli(Some(1336)), 2000);
        assert_eq!(fw_cap_milli(Some(1337)), 3000);
        assert_eq!(write_raw(2500, Some(1336)), 2000);
        assert_eq!(write_raw(2500, Some(1337)), 2500);
        assert_eq!(write_raw(3200, Some(1400)), 3000);
        assert_eq!(write_raw(1999, None), 1999);
        assert_eq!(fixed_range_milli(None), (500, 2000));
        assert_eq!(fixed_range_milli(Some(1337)), (500, 2700));
        assert_eq!(default_range_milli(Some(1336)), (350, 2000));
        assert_eq!(default_range_milli(Some(1337)), (350, 3000));
        assert_eq!(auto_range_milli(None), (500, 1800));
        assert_eq!(auto_range_milli(Some(1337)), (500, 2700));
    }

    #[test]
    fn thousandths_round_to_the_nearest_with_no_float_surprise() {
        // `int(1000 * 0.29)` is 289 in de1app; Crema sends 290.
        assert_eq!(to_milli(0.29), Some(290));
        assert_eq!(to_milli(1.12), Some(1120));
        assert_eq!(to_milli(1.1199999), Some(1120));
        assert_eq!(to_milli(2.7), Some(2700));
        assert_eq!(to_milli(0.0), None);
        assert_eq!(to_milli(-1.0), None);
        assert_eq!(to_milli(f32::NAN), None);
        assert_eq!(to_milli(f32::INFINITY), None);
        assert_eq!(to_milli(70.0), None);
        for m in 1..=3000 {
            assert_eq!(to_milli(from_milli(m)), Some(m), "{m}");
        }
    }

    #[test]
    fn the_gate_opens_only_when_idle_or_asleep_with_nothing_running() {
        assert_eq!(quiet().hold(), None);
        let sleep = WriteGate {
            state: Some(MachineState::Sleep),
            ..quiet()
        };
        assert_eq!(sleep.hold(), None);
        for state in [
            None,
            Some(MachineState::Espresso),
            Some(MachineState::Steam),
            Some(MachineState::HotWater),
            Some(MachineState::HotWaterRinse),
            Some(MachineState::Descale),
            Some(MachineState::Clean),
            Some(MachineState::Refill),
            Some(MachineState::Busy),
        ] {
            let g = WriteGate { state, ..quiet() };
            assert_eq!(g.hold(), Some(Hold::NotQuiet), "{state:?}");
        }
        let cases = [
            (
                WriteGate {
                    mirror: true,
                    ..quiet()
                },
                Hold::Mirror,
            ),
            (
                WriteGate {
                    flashing: true,
                    ..quiet()
                },
                Hold::Flashing,
            ),
            (
                WriteGate {
                    session_open: true,
                    ..quiet()
                },
                Hold::Busy,
            ),
            (
                WriteGate {
                    settling: true,
                    ..quiet()
                },
                Hold::Busy,
            ),
            (
                WriteGate {
                    uploading: true,
                    ..quiet()
                },
                Hold::Busy,
            ),
            (
                WriteGate {
                    starting: true,
                    ..quiet()
                },
                Hold::Busy,
            ),
            (
                WriteGate {
                    requesting: true,
                    ..quiet()
                },
                Hold::Busy,
            ),
        ];
        for (gate, hold) in cases {
            assert_eq!(gate.hold(), Some(hold), "{gate:?}");
        }
        assert!(Hold::NotQuiet.waits() && Hold::Busy.waits() && Hold::Flashing.waits());
        assert!(Hold::NotChecked.waits());
        for h in [
            Hold::Mirror,
            Hold::HandsOff,
            Hold::Attention,
            Hold::NoValue,
            Hold::Holds,
        ] {
            assert!(!h.waits(), "{h:?}");
        }
    }

    #[test]
    fn the_write_decision() {
        let c = armed(1000);
        let g = quiet();
        assert_eq!(decide_write(&c, Some(1120), Some(1000), &g, true), Ok(1120));
        assert_eq!(decide_write(&c, Some(1120), None, &g, true), Ok(1120));
        assert_eq!(
            decide_write(&c, Some(1000), Some(1000), &g, true),
            Err(Hold::Holds)
        );
        assert_eq!(
            decide_write(&c, None, Some(1000), &g, true),
            Err(Hold::NoValue)
        );
        assert_eq!(
            decide_write(&c, Some(1120), Some(1000), &g, false),
            Err(Hold::NotChecked)
        );
        let busy = WriteGate {
            session_open: true,
            ..g
        };
        assert_eq!(
            decide_write(&c, Some(1120), Some(1000), &busy, true),
            Err(Hold::Busy)
        );
        let hands_off = MachineControl::default();
        assert_eq!(
            decide_write(&hands_off, Some(1120), Some(1000), &g, true),
            Err(Hold::HandsOff)
        );
        let mut att = armed(1000);
        att.attention = Some(FlowCalAttention {
            profile_id: None,
            reads: 2000,
            expects: Some(1000),
        });
        assert_eq!(
            decide_write(&att, Some(1120), Some(1000), &g, true),
            Err(Hold::Attention)
        );
    }

    #[test]
    fn managed_only_with_the_switch_or_a_fixed_value() {
        let mut c = MachineControl::default();
        assert!(!c.managed());
        c.note_profile(active("a"));
        assert!(!c.managed());
        c.set_fixed("a", Some(1500), None, None);
        assert!(c.managed());
        c.set_fixed("a", None, None, None);
        assert!(!c.managed(), "a remembered Fixed value doesn't manage");
        assert_eq!(c.profile("a").unwrap().fixed, Some(1500));
        c.switch_on = true;
        assert!(c.managed());
    }

    #[test]
    fn hands_off_desires_nothing_and_checks_nothing() {
        let mut c = MachineControl {
            machine_default: Some(1000),
            last_verified_raw: Some(1000),
            ..MachineControl::default()
        };
        assert_eq!(c.desired_raw(Some(active("a")), None, false), None);
        assert_eq!(
            c.connect_check(2000, None, Some("a"), None),
            ConnectCheck::HandsOff
        );
        assert_eq!(
            c.readback(2000, None, None, None),
            ReadbackOutcome::HandsOff
        );
        assert_eq!(c.attention, None);
    }

    #[test]
    fn first_arming_adopts_and_writes_nothing() {
        let mut c = MachineControl {
            switch_on: true,
            ..MachineControl::default()
        };
        assert_eq!(c.desired_raw(Some(active("a")), None, false), None);
        assert_eq!(
            c.connect_check(1280, Some(5), Some("a"), None),
            ConnectCheck::Adopted
        );
        assert_eq!(c.machine_default, Some(1280));
        assert_eq!(c.last_verified_raw, Some(1280));
        assert_eq!(c.history.last().unwrap().source, FlowCalSource::Adopted);
        // Auto starts at the adopted value: nothing to write.
        let desired = c.desired_raw(Some(active("a")), None, false);
        assert_eq!(desired, Some(1280));
        assert_eq!(
            decide_write(&c, desired, c.last_verified_raw, &quiet(), true),
            Err(Hold::Holds)
        );
        // A zero read adopts nothing.
        let mut z = MachineControl {
            switch_on: true,
            ..MachineControl::default()
        };
        assert_eq!(z.connect_check(0, None, None, None), ConnectCheck::HandsOff);
        assert_eq!(z.machine_default, None);
        // Undo has nothing to go back to.
        assert_eq!(c.undo(None, None), None);
    }

    #[test]
    fn outside_change_on_connect_is_not_overwritten() {
        let mut c = armed(1000);
        let out = c.connect_check(2000, None, Some("a"), Some(1000));
        assert_eq!(out, ConnectCheck::OutsideChange);
        assert_eq!(
            c.attention,
            Some(FlowCalAttention {
                profile_id: Some("a".into()),
                reads: 2000,
                expects: Some(1000),
            })
        );
        assert_eq!(c.last_verified_raw, Some(1000), "not adopted");
        assert_eq!(
            decide_write(&c, Some(1000), Some(1000), &quiet(), true),
            Err(Hold::Attention)
        );
    }

    #[test]
    fn disconnect_mid_write_resolves_on_connect() {
        // Sent 1120, never read back: a connect that reads it knows it landed.
        let mut c = armed(1000);
        c.sent(1120);
        assert_eq!(c.connect_check(1120, None, None, None), ConnectCheck::Own);
        assert_eq!(c.last_verified_raw, Some(1120));
        assert!(c.in_flight.is_empty());
        // It didn't land: the old value is Crema's own too.
        let mut d = armed(1000);
        d.sent(1120);
        assert_eq!(d.connect_check(1000, None, None, None), ConnectCheck::Own);
        assert_eq!(d.last_verified_raw, Some(1000));
    }

    #[test]
    fn read_backs_compare_only_with_the_newest_write() {
        let mut c = armed(1000);
        c.sent(1120);
        c.sent(1500);
        // A's read-back while B's write waits is stale, not a verification.
        assert_eq!(
            c.readback(1120, Some(false), Some("b"), Some(1500)),
            ReadbackOutcome::Stale
        );
        assert_eq!(c.last_verified_raw, Some(1000));
        assert_eq!(
            c.readback(1500, Some(true), Some("b"), Some(1500)),
            ReadbackOutcome::Verified
        );
        assert_eq!(c.last_verified_raw, Some(1500));
        assert!(c.in_flight.is_empty());
        assert_eq!(
            c.readback(1500, None, Some("b"), Some(1500)),
            ReadbackOutcome::Unchanged
        );
        // A value nobody wrote.
        assert_eq!(
            c.readback(1300, None, Some("b"), Some(1500)),
            ReadbackOutcome::OutsideChange
        );
        assert!(c.attention.is_some());
        // A value nobody wrote while a write waits is one too.
        let mut d = armed(1000);
        d.sent(1120);
        assert_eq!(
            d.readback(1700, Some(false), None, Some(1120)),
            ReadbackOutcome::OutsideChange
        );
        // An earlier write confirmed late, with none waiting.
        let mut e = armed(1000);
        e.sent(1120);
        assert_eq!(
            e.readback(1120, None, None, None),
            ReadbackOutcome::Verified
        );
        assert_eq!(e.last_verified_raw, Some(1120));
    }

    #[test]
    fn a_stored_2_3_is_written_as_2000_with_no_pause() {
        let mut c = armed(1000);
        c.set_default(2300, None, Some(1400));
        // Firmware downgraded: unknown build.
        let raw = c.desired_raw(None, None, false);
        assert_eq!(raw, Some(2000));
        assert_eq!(c.machine_default, Some(2300), "kept as stored");
        c.sent(2000);
        assert_eq!(
            c.readback(2000, Some(true), None, raw),
            ReadbackOutcome::Verified
        );
        assert_eq!(c.attention, None);
    }

    #[test]
    fn modes_and_values() {
        let mut c = armed(1000);
        let a = active("a");
        c.note_profile(a);
        assert_eq!(c.mode(a), FlowCalMode::Auto);
        assert_eq!(c.value_for(Some(a), false), Some(1000));
        c.set_fixed("a", Some(2000), None, Some(1337));
        assert_eq!(c.mode(a), FlowCalMode::Fixed);
        assert_eq!(c.value_for(Some(a), false), Some(2000));
        c.switch_on = false;
        assert_eq!(c.mode(a), FlowCalMode::Fixed, "Fixed applies switch off");
        c.set_fixed("a", None, None, None);
        assert_eq!(c.mode(a), FlowCalMode::Default);
        assert_eq!(c.value_for(Some(a), false), Some(1000));
        let clean = ActiveProfile {
            id: "c",
            beverage: BeverageType::Cleaning,
        };
        assert_eq!(c.mode(clean), FlowCalMode::Ineligible);
        assert_eq!(c.value_for(Some(clean), false), Some(1000));
        c.note_profile(clean);
        assert!(c.profile("c").is_none(), "never tracked");
        // Fixed values clamp to the firmware's range.
        c.set_fixed("a", Some(2900), None, None);
        assert_eq!(c.profile("a").unwrap().fixed, Some(2000));
        c.set_fixed("a", Some(2900), None, Some(1337));
        assert_eq!(c.profile("a").unwrap().fixed, Some(2700));
        c.set_fixed("a", Some(100), None, Some(1337));
        assert_eq!(c.profile("a").unwrap().fixed, Some(500));
        // The machine default clamps too.
        c.set_default(100, None, None);
        assert_eq!(c.machine_default, Some(350));
        c.set_default(3500, None, Some(1337));
        assert_eq!(c.machine_default, Some(3000));
    }

    #[test]
    fn leaving_fixed_with_the_switch_on_starts_auto_at_the_fixed_value() {
        let mut c = armed(1000);
        c.set_fixed("a", Some(1300), None, None);
        c.set_fixed("a", None, None, None);
        assert_eq!(c.profile("a").unwrap().auto_value, Some(1300));
        assert_eq!(c.value_for(Some(active("a")), false), Some(1300));
    }

    fn learned(c: &mut MachineControl, id: &str, v: u32) {
        let p = c.profiles.entry(id.to_owned()).or_default();
        p.espresso = true;
        p.learned = true;
        p.auto_value = Some(v);
    }

    #[test]
    fn seed_is_the_median_of_two_learned_espresso_profiles() {
        let mut c = armed(1000);
        learned(&mut c, "x", 1100);
        assert_eq!(
            c.start_value(active("new"), false),
            Some(1000),
            "one isn't enough"
        );
        learned(&mut c, "y", 1301);
        assert_eq!(c.seed("new"), Some(1201), "half up");
        assert_eq!(c.start_value(active("new"), false), Some(1201));
        // Not with qualifying shots, nor for a filter profile.
        assert_eq!(c.start_value(active("new"), true), Some(1000));
        let filter = ActiveProfile {
            id: "f",
            beverage: BeverageType::Pourover,
        };
        assert_eq!(c.start_value(filter, false), Some(1000));
        // A filter profile's value is no seed.
        let p = c.profiles.entry("z".into()).or_default();
        p.learned = true;
        p.auto_value = Some(2500);
        assert_eq!(c.seed("new"), Some(1201));
        // An unlearned espresso value is no seed.
        let p = c.profiles.entry("w".into()).or_default();
        p.espresso = true;
        p.auto_value = Some(2500);
        assert_eq!(c.seed("new"), Some(1201));
        // Its own value is never its seed.
        assert_eq!(c.seed("x"), None);
    }

    #[test]
    fn iqr_fence_from_four() {
        let mut c = armed(1000);
        for (id, v) in [("a", 1000), ("b", 1100), ("c", 1200)] {
            learned(&mut c, id, v);
        }
        learned(&mut c, "d", 1800);
        // Four values: q1 = 1100, q3 = 1800 (Decenza's indexing), no outlier.
        assert_eq!(c.seed("new"), Some(1150));
        learned(&mut c, "e", 1150);
        learned(&mut c, "f", 1120);
        learned(&mut c, "g", 1180);
        learned(&mut c, "h", 5000);
        // Sorted: 1000 1100 1120 1150 1180 1200 1800 5000; q1 = 1120,
        // q3 = 1800, fence ..2820: 5000 is out.
        assert_eq!(c.seed("new"), Some(1150));
        // Three: no fence.
        let mut t = armed(1000);
        for (id, v) in [("a", 1000), ("b", 1100), ("c", 9000)] {
            learned(&mut t, id, v);
        }
        assert_eq!(t.seed("new"), Some(1100));
    }

    #[test]
    fn freezing_keeps_the_start_as_others_learn() {
        let mut c = armed(1000);
        learned(&mut c, "x", 1100);
        learned(&mut c, "y", 1300);
        assert!(c.freeze_auto_start(active("new"), false));
        assert_eq!(c.profile("new").unwrap().auto_value, Some(1200));
        learned(&mut c, "z", 2000);
        assert_eq!(c.value_for(Some(active("new")), false), Some(1200));
        assert!(!c.freeze_auto_start(active("new"), false));
    }

    #[test]
    fn batches_apply_in_auto_and_suggest_when_off() {
        let mut c = armed(1000);
        let a = active("a");
        c.note_profile(a);
        c.freeze_auto_start(a, false);
        let out = c.batch(a, &update(1.12, 1.0), 4, "s5", Some(9), None);
        assert_eq!(
            out,
            BatchOutcome::Applied {
                old: Some(1000),
                new: 1120
            }
        );
        let p = c.profile("a").unwrap();
        assert!(p.learned);
        assert_eq!(p.auto_value, Some(1120));
        let h = p.history.last().unwrap();
        assert_eq!(
            (h.source, h.shots, h.at_ms),
            (FlowCalSource::Auto, 5, Some(9))
        );
        // Inside the deadband: settled.
        let out = c.batch(a, &update(1.13, 1.12), 9, "s10", None, None);
        assert_eq!(out, BatchOutcome::Settled);
        assert_eq!(c.profile("a").unwrap().auto_value, Some(1120));
        // A change from the multiplier the batch ran with that lands on the
        // value Auto already has: no new entry.
        let before = c.profile("a").unwrap().history.len();
        let out = c.batch(a, &update(1.12, 1.0), 12, "s13", None, None);
        assert_eq!(out, BatchOutcome::Settled);
        assert_eq!(c.profile("a").unwrap().history.len(), before);
        // Beyond the Auto range: clamped.
        let out = c.batch(a, &update(2.6, 1.12), 14, "s15", None, None);
        assert_eq!(
            out,
            BatchOutcome::Applied {
                old: Some(1120),
                new: 1800
            }
        );
        // Off: a suggestion card, at most two.
        c.switch_on = false;
        let b = active("b");
        c.note_profile(b);
        assert_eq!(
            c.batch(b, &update(1.12, 1.0), 20, "t1", None, None),
            BatchOutcome::Suggested
        );
        assert_eq!(c.profile("b").unwrap().auto_value, None, "nothing applied");
        assert_eq!(c.profile("b").unwrap().card.as_deref(), Some("t1"));
        // Fixed: nothing.
        c.set_fixed("b", Some(1500), None, None);
        assert_eq!(
            c.batch(b, &update(1.12, 1.0), 25, "t2", None, None),
            BatchOutcome::Ignored
        );
    }

    #[test]
    fn at_most_two_cards_per_profile() {
        let mut c = armed(1000);
        c.switch_on = false;
        let b = active("b");
        for (i, shot) in ["t1", "t2"].iter().enumerate() {
            c.batch(b, &update(1.12, 1.0), i as u64, shot, None, None);
            assert_eq!(c.profile("b").unwrap().card.as_deref(), Some(*shot));
            assert!(c.dismiss_suggestion("b"));
            assert!(!c.dismiss_suggestion("b"), "already hidden");
        }
        assert_eq!(
            c.batch(b, &update(1.12, 1.0), 9, "t3", None, None),
            BatchOutcome::Suggested
        );
        assert_eq!(c.profile("b").unwrap().card, None, "no third card");
    }

    #[test]
    fn turning_on_applies_the_waiting_batch() {
        let mut c = armed(1000);
        c.switch_on = false;
        c.note_profile(active("a"));
        c.note_profile(active("f"));
        c.set_fixed("f", Some(1500), None, None);
        let waiting = |_: &str| Some((7, update(1.12, 1.0)));
        c.set_switch(true, None, None, waiting);
        let a = c.profile("a").unwrap();
        assert_eq!(a.auto_value, Some(1120));
        assert_eq!(a.applied_seq, Some(7));
        assert_eq!(c.profile("f").unwrap().auto_value, None, "Fixed untouched");
        // Off and on again: an applied batch isn't applied twice.
        c.set_switch(false, None, None, waiting);
        c.profiles.get_mut("a").unwrap().auto_value = Some(1300);
        c.set_switch(true, None, None, waiting);
        assert_eq!(c.profile("a").unwrap().auto_value, Some(1300));
    }

    #[test]
    fn undo_and_relearn() {
        let mut c = armed(1000);
        let a = active("a");
        c.note_profile(a);
        c.set_fixed("a", Some(2000), Some(1), None);
        assert_eq!(
            c.undo(Some("a"), Some(2)).map(|e| e.source),
            Some(FlowCalSource::Fixed)
        );
        assert_eq!(c.mode(a), FlowCalMode::Auto);
        // Undoing the undo redoes.
        c.undo(Some("a"), Some(3));
        assert_eq!(c.mode(a), FlowCalMode::Fixed);
        assert_eq!(c.value_for(Some(a), false), Some(2000));
        c.set_fixed("a", None, None, None);
        c.profiles.get_mut("a").unwrap().auto_value = Some(1400);
        c.profiles.get_mut("a").unwrap().learned = true;
        assert_eq!(c.relearn(a, None), Some(1000));
        let p = c.profile("a").unwrap();
        assert_eq!((p.auto_value, p.learned), (Some(1000), false));
        assert_eq!(p.history.last().unwrap().source, FlowCalSource::Relearn);
        c.undo(Some("a"), None);
        assert_eq!(c.profile("a").unwrap().auto_value, Some(1400));
        // Relearn is Auto only.
        c.set_fixed("a", Some(1500), None, None);
        assert_eq!(c.relearn(a, None), None);
        // The machine default's own history.
        c.set_default(1100, None, None);
        c.undo(None, None);
        assert_eq!(c.machine_default, Some(1000));
        // History keeps ten.
        for v in 0..15 {
            c.set_fixed("a", Some(600 + v), None, None);
        }
        assert_eq!(c.profile("a").unwrap().history.len(), HISTORY_LEN);
    }

    #[test]
    fn attention_keep_or_use() {
        let mut c = armed(1000);
        c.note_profile(active("a"));
        c.connect_check(2000, None, Some("a"), Some(1000));
        assert!(c.resolve_attention(true, Some(ESPRESSO), None));
        assert_eq!(c.profile("a").unwrap().auto_value, Some(2000));
        assert_eq!(c.last_verified_raw, Some(2000));
        assert!(!c.resolve_attention(true, Some(ESPRESSO), None));
        // Use: Crema's value stands; the DE1's is what it holds now.
        c.readback(1500, None, Some("a"), Some(2000));
        assert!(c.resolve_attention(false, Some(ESPRESSO), None));
        assert_eq!(c.profile("a").unwrap().auto_value, Some(2000));
        assert_eq!(c.last_verified_raw, Some(1500));
        // Keep with the switch off and no Fixed value: the machine default.
        c.switch_on = false;
        c.set_fixed("b", Some(1200), None, None);
        c.readback(1700, None, Some("a"), Some(1000));
        c.resolve_attention(true, Some(ESPRESSO), None);
        assert_eq!(c.machine_default, Some(1700));
        // A Fixed profile's Fixed value.
        c.readback(1900, None, Some("b"), Some(1200));
        c.resolve_attention(true, Some(ESPRESSO), None);
        assert_eq!(c.profile("b").unwrap().fixed, Some(1900));
    }

    #[test]
    fn in_flight_is_bounded_and_deduplicated() {
        let mut c = armed(1000);
        for v in 0..20 {
            c.sent(1100 + v % 10);
        }
        assert_eq!(c.in_flight.len(), IN_FLIGHT_MAX);
        c.sent(1101);
        assert_eq!(c.in_flight.iter().filter(|v| **v == 1101).count(), 1);
        assert_eq!(c.in_flight.last(), Some(&1101));
    }
}
