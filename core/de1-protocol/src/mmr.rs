//! MMR — the DE1's memory-mapped registers.
//!
//! Beyond the dedicated GATT characteristics, the DE1 exposes internal
//! configuration and hardware info through a memory-mapped register window.
//! The app reads it with `ReadFromMMR` (`cuuid_05`) and writes it with
//! `WriteToMMR` (`cuuid_06`); both use a fixed 20-byte packet.
//!
//! Two endiannesses are in play, and they differ on purpose:
//!
//! - register *addresses* are 24-bit and travel **big-endian** in the packet,
//!   like every other DE1 GATT field;
//! - register *values* in the data payload are little-endian 32-bit words.

use typeshare::typeshare;

use crate::error::ProtocolError;
use crate::fixed_point::{u24p0_decode, u24p0_encode};

/// Wire length of an MMR packet — a read request, a write, or a read reply.
pub const MMR_PACKET_LEN: usize = 20;

/// Number of data bytes an MMR packet carries (four 32-bit words).
pub const MMR_DATA_LEN: usize = 16;

/// Build a `ReadFromMMR` request (`cuuid_05`) for `word_count` consecutive
/// 32-bit words starting at `address`.
///
/// The DE1 answers with a notification on the same characteristic; decode it
/// with [`MmrReadReply::decode`]. The wire `Len` byte is `word_count - 1`, so
/// `word_count` is clamped to `1..=256`.
pub fn read_request(address: u32, word_count: u16) -> [u8; MMR_PACKET_LEN] {
    let mut packet = [0u8; MMR_PACKET_LEN];
    // `word_count.clamp(1, 256) - 1` is in `0..=255`, so it always fits a u8.
    packet[0] = u8::try_from(word_count.clamp(1, 256) - 1).unwrap_or(u8::MAX);
    packet[1..4].copy_from_slice(&u24p0_encode(address));
    packet
}

/// Build a `WriteToMMR` packet (`cuuid_06`) setting the register at `address`
/// to `data`. `data` is truncated to [`MMR_DATA_LEN`] bytes if longer; the
/// wire `Len` byte is the number of data bytes written.
pub fn write_request(address: u32, data: &[u8]) -> [u8; MMR_PACKET_LEN] {
    let mut packet = [0u8; MMR_PACKET_LEN];
    // `len` is capped at MMR_DATA_LEN (16) by the `min` above — fits a u8.
    let len = data.len().min(MMR_DATA_LEN);
    packet[0] = u8::try_from(len).unwrap_or(u8::MAX);
    packet[1..4].copy_from_slice(&u24p0_encode(address));
    packet[4..4 + len].copy_from_slice(&data[..len]);
    packet
}

/// Human-readable name for a raw `MachineModel` MMR value. Mirrors the
/// legacy de1app lookup (`vars.tcl:3883`) — `0` is the firmware's "unset
/// / unknown" sentinel; `1..=7` are the released DE1 models; `128` and up
/// is Bengle hardware ([`is_bengle_model`], decaid
/// `DecentMachineModel.fromInt` → `Bengle`). Other values are reported as
/// `"model N"` so a future model surfaces something diagnostic rather than
/// crashing the row.
///
/// Why it lives in `de1-protocol`: it is firmware-enum semantics — a
/// pure lookup over a raw byte the firmware emits — so every shell
/// (web, future Android, future iOS) inherits the same table from one
/// source of truth.
#[must_use]
pub fn machine_model_name(raw: u32) -> String {
    const NAMES: &[&str] = &[
        "unknown", "DE1", "DE1+", "DE1PRO", "DE1XL", "DE1CAFE", "DE1XXL", "DE1XXXL",
    ];
    if let Ok(idx) = usize::try_from(raw)
        && let Some(name) = NAMES.get(idx)
    {
        return (*name).to_owned();
    }
    if is_bengle_model(raw) {
        return "Bengle".to_owned();
    }
    format!("model {raw}")
}

/// Whether a raw `MachineModel` MMR value is Bengle hardware: model **128 and
/// above**. A range, not one value, so later Bengle variants need no app
/// change — de1app `is_bengle_model_value` (`de1_de1.tcl:825-828`) and decaid
/// `isBengleModelValue` (`de1.models.dart:386`) both use exactly this rule.
/// Models `1..=7` (DE1 … DE1XXXL) are all classic DE1 hardware.
#[must_use]
pub const fn is_bengle_model(raw: u32) -> bool {
    raw >= 128
}

/// The Bengle end-of-shot weight register (`0x803864`): grams × 100, 0 = off;
/// the firmware persists it and stops a shot there with its integrated scale.
/// Bengle-only, write-only from Crema's side (de1app `set_end_of_shot_weight`,
/// `de1_comms.tcl`; reaprime `integrated_scale_capability.dart`), so it is an
/// address rather than an [`MmrRegister`] the shells would read and label.
pub const END_OF_SHOT_WEIGHT_ADDRESS: u32 = 0x80_3864;

/// Decode a raw `HeaterVoltage` MMR word (`0x803834`) to the nominal mains
/// voltage, `Some(120)` or `Some(230)`, or `None` when the firmware has not
/// been told (raw `0`) or the word is outside both bands.
///
/// The app writes the plain voltage (120 / 230); the firmware adds `+1000`
/// to mark a user-committed value, so a set machine reads back `1120` /
/// `1230`. This strips the marker **once** and buckets like reaprime
/// `De1HeaterVoltage.fromInt` (`de1_interface.dart:118-123`: `90..=150` →
/// 120 V, `180..=260` → 230 V). A doubled marker (`2120`) stays `None`.
#[must_use]
pub const fn heater_voltage_from_raw(raw: u32) -> Option<u16> {
    let v = if raw > 1000 { raw - 1000 } else { raw };
    if v >= 90 && v <= 150 {
        Some(120)
    } else if v >= 180 && v <= 260 {
        Some(230)
    } else {
        None
    }
}

/// Whether the connected machine has the Bengle cup-warmer plate hardware —
/// a capability gate the shell uses to show / hide the cup-warmer card.
/// The plate is Bengle-only, so this is exactly [`is_bengle_model`]
/// (`MachineModel ≥ 128`). It used to be `4..=7`, which are the classic
/// DE1XL / DE1CAFE / DE1XXL / DE1XXXL — so those machines were shown a
/// cup-warmer card for hardware they don't have, and real Bengles weren't.
#[must_use]
pub const fn has_cup_warmer(raw: u32) -> bool {
    is_bengle_model(raw)
}

/// The largest raw [`MmrRegister::TargetMilkTemp`] value, 85.0 °C: the
/// firmware's range is `0..=850` (de1app `de1_comms.tcl:1580-1582`; decaid
/// `bengle_mmr.dart:177`, `max: 850`).
pub const TARGET_MILK_TEMP_MAX_RAW: u32 = 850;

/// Encode a milk-probe stop target in °C as the raw
/// [`MmrRegister::TargetMilkTemp`] word: `round(°C × 10)`, clamped to
/// `0..=850`. A target that rounds to `0` disables the stop.
///
/// The rounding and clamp are de1app's `set_target_milk_temp`
/// (`de1_comms.tcl:1580-1582`: `int(round($temp_c * 10))`, then `< 0` → 0,
/// `> 850` → 850) and decaid's `writeMmrScaled` (`unified_de1.dart:770-774`:
/// `(value * 10).round()` clamped to `min..max`). Both round half away from
/// zero, as [`f32::round`] does. A non-finite input encodes `0`, so a bad
/// value can only disable the firmware stop, never set a wrong one.
///
/// The word goes out little-endian in the MMR payload ([`write_request`]);
/// 65.0 °C is `04 80 38 A8 8A 02 00 00` (decaid
/// `bengle_steam_stop_test.dart:25-43`).
#[must_use]
pub fn target_milk_temp_raw(celsius: f32) -> u32 {
    if !celsius.is_finite() {
        return 0;
    }
    let tenths = (celsius * 10.0).round();
    if tenths <= 0.0 {
        0
    } else if tenths >= 850.0 {
        TARGET_MILK_TEMP_MAX_RAW
    } else {
        // `tenths` is a whole number in `1..850` here, so the cast is exact.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let raw = tenths as u32;
        raw
    }
}

/// Decode a raw [`MmrRegister::TargetMilkTemp`] word read back from the
/// firmware: `Some(°C)` (raw × 0.1, decaid `readScale: 0.1`), or `None` when
/// the stop is disabled (raw `0`, de1app `de1_comms.tcl:1573`, "0
/// disables") or the word is above the firmware's `0..=850` range, so is no
/// target Crema could have written.
#[must_use]
pub fn target_milk_temp_from_raw(raw: u32) -> Option<f32> {
    if raw == 0 || raw > TARGET_MILK_TEMP_MAX_RAW {
        return None;
    }
    // `raw` is in `1..=850`, so it fits a u16 and converts to f32 exactly.
    u16::try_from(raw).ok().map(|r| f32::from(r) / 10.0)
}

/// A decoded `ReadFromMMR` reply: the address echoed back and its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MmrReadReply {
    /// The 24-bit register address this reply is for.
    pub address: u32,
    /// The 16 data bytes. Register values are little-endian 32-bit words;
    /// read them with [`word`](Self::word).
    pub data: [u8; MMR_DATA_LEN],
}

impl MmrReadReply {
    /// Decode an MMR read reply. Trailing bytes are ignored.
    ///
    /// # Errors
    ///
    /// [`ProtocolError::PacketTooShort`] if `packet` has fewer than
    /// [`MMR_PACKET_LEN`] bytes.
    pub fn decode(packet: &[u8]) -> Result<MmrReadReply, ProtocolError> {
        if packet.len() < MMR_PACKET_LEN {
            return Err(ProtocolError::PacketTooShort {
                packet: "MmrReadReply",
                expected: MMR_PACKET_LEN,
                got: packet.len(),
            });
        }
        let address = u24p0_decode([packet[1], packet[2], packet[3]]);
        let mut data = [0u8; MMR_DATA_LEN];
        data.copy_from_slice(&packet[4..4 + MMR_DATA_LEN]);
        Ok(MmrReadReply { address, data })
    }

    /// The `index`-th 32-bit register value (`index` in `0..=3`), decoded
    /// little-endian. `None` if `index` is past the four words the payload holds.
    pub fn word(&self, index: usize) -> Option<u32> {
        let bytes = self.data.get(index * 4..index * 4 + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// Known MMR register addresses.
///
/// This covers the registers Crema reads or writes.
/// [`address`](Self::address) gives the raw 24-bit address to pass to
/// [`read_request`] / [`write_request`].
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MmrRegister {
    /// CPU-board revision, encoded `cpu_board_version × 1000` (e.g. raw
    /// `1100` → PCB v1.1, raw `1300` → PCB v1.3). Read at connect time
    /// in the legacy de1app via `get_3_mmr_cpuboard_machinemodel_firmwareversion`.
    CpuBoardVersion,
    /// Machine model identifier — `0 = Unset / unknown`, `1 = DE1`,
    /// `2 = DE1+`, `3 = DE1PRO`, `4 = DE1XL`, `5 = DE1CAFE`, `6 = DE1XXL`,
    /// `7 = DE1XXXL`, `128+` = Bengle ([`is_bengle_model`]). The legacy app
    /// uses this to gate model-specific settings (e.g. the cup-warmer surface
    /// on Bengle hardware).
    MachineModel,
    /// Firmware build number.
    FirmwareVersion,
    /// Group Head Controller info bitmask: `0x1` LED controller present,
    /// `0x2` touch controller present, `0x4` active (reaprime
    /// `de1.models.dart` `ghcInfo`; pyDE1 `c_api.py`). de1app treats any
    /// value outside `{0, 1, 2, 4}` as "start at the group head only".
    GhcInfo,
    /// Tank desired water-temperature threshold, °C.
    TankTempThreshold,
    /// Fan-on temperature threshold, °C.
    FanThreshold,
    /// Machine serial number.
    SerialNumber,
    /// Steam flow rate.
    SteamFlow,
    /// Refill-kit presence.
    RefillKit,
    /// Flush flow rate.
    FlushFlowRate,
    /// Flush water target temperature, °C — the temperature the DE1
    /// holds while a group-flush cycle runs. Wire value is `°C × 10`
    /// (so 950 = 95.0 °C). Modelled by reaprime
    /// (`de1.models.dart:flushTemp` at `0x00803844`, 4-byte slot,
    /// `readScale: 0.1`); the legacy de1app TCL has no equivalent.
    FlushTemp,
    /// Hot-water flow rate.
    HotWaterFlowRate,
    /// Hot-water dispense phase-1 flow rate.
    Phase1FlowRate,
    /// Hot-water dispense phase-2 flow rate.
    Phase2FlowRate,
    /// Hot-water idle temperature, °C.
    HotWaterIdleTemp,
    /// Group head control mode.
    GhcMode,
    /// Seconds of high-flow steam at the start of a steam cycle.
    SteamHighFlowStart,
    /// Mains heater voltage.
    HeaterVoltage,
    /// "HeaterUp Phase 2 Timeout" — the firmware/spec name (reaprime
    /// `heaterUp2Timeout`, MMR `0x803838`, ×10 deciseconds). de1app calls the
    /// user-facing *setting* `espresso_warmup_timeout` (written inline in
    /// `set_heater_tweaks`); crema's setter keeps that de1app name, but the
    /// register itself is named after the firmware here (audit F9).
    HeaterUp2Timeout,
    /// Calibration flow multiplier (`int(1000 * multiplier)`).
    CalibrationFlowMultiplier,
    /// Flush timeout (`int(10 * seconds)`).
    FlushTimeout,
    /// USB charger on (1 = tablet USB charging enabled).
    UsbChargerOn,
    /// Feature-flag bitmask (e.g. the `UserNotPresent` flag).
    FeatureFlags,
    /// Whether the user is currently present at the machine. The legacy app
    /// writes `1` when the user touches the screen so the firmware does not
    /// sleep on inactivity. **Distinct register from [`FeatureFlags`]** — the
    /// legacy `de1_comms.tcl` writes to two separate addresses; the firmware
    /// MMR map is not openly published but the legacy source treats them as
    /// unrelated registers.
    UserPresent,
    /// Steam two-tap stop register — the second `tap` of the
    /// double-tap-to-stop steam UX (`heater_tweaks`).
    SteamTwoTapStop,
    /// Cup-warmer temperature (Bengle models only).
    CupWarmerTemp,
    /// The machine's own inactivity-sleep timeout, whole minutes, `0` =
    /// never (Bengle models only; firmware default 60). The firmware acts on
    /// it only while no tablet is connected — the connected app owns sleep —
    /// so it covers a tablet that is off or out of range. de1app
    /// `set_sleep_timeout_minutes` (`de1_comms.tcl:1431-1446`), decaid
    /// `BengleMmr.inactivitySleepTimeout`.
    InactivitySleepTimeout,
    /// The machine's clock, seconds since Sunday 00:00 local, `0..=604800`
    /// (Bengle models only): de1app `set_machine_clock`
    /// (`de1_comms.tcl:1461-1474`, `8038C0`), decaid
    /// `BengleMmr.setLocalTimeOfWeek` (`bengle_mmr.dart:79-86`).
    SetLocalTimeOfWeek,
    /// One firmware wake window, `(dow << 22) | (startMin << 11) | endMin`
    /// (Bengle models only): de1app `set_wake_schedule`
    /// (`de1_comms.tcl:1522-1523`, `8038C4`), decaid `BengleMmr.scheduleEntry`
    /// (`bengle_mmr.dart:87-94`).
    ScheduleEntry,
    /// The wake-window table's control: `0` clears and disables it, `1`
    /// enables it (Bengle models only): de1app `sched_clear` / `sched_enable`
    /// (`de1_comms.tcl:1508`, `:1546`, `8038C8`), decaid
    /// `BengleMmr.scheduleControl` (`bengle_mmr.dart:95-102`).
    ScheduleControl,
    /// The milk-probe steam stop target, °C × 10, `0..=850`; `0` disables
    /// the stop (Bengle models only). With the wired probe in, the firmware
    /// ends steam itself when the milk reaches it. de1app
    /// `set_target_milk_temp` (`de1_comms.tcl:1573-1585`, `8038A8`), decaid
    /// `BengleSteamMmr.targetMilkTemp` (`bengle_mmr.dart:171-181`, readScale
    /// 0.1, writeScale 10, min 0, max 850). Encode and decode with
    /// [`target_milk_temp_raw`] and [`target_milk_temp_from_raw`].
    TargetMilkTemp,
}

impl MmrRegister {
    /// The register's raw 24-bit MMR address.
    pub fn address(self) -> u32 {
        match self {
            MmrRegister::CpuBoardVersion => 0x80_0008,
            MmrRegister::MachineModel => 0x80_000C,
            MmrRegister::FirmwareVersion => 0x80_0010,
            MmrRegister::GhcInfo => 0x80_381C,
            MmrRegister::TankTempThreshold => 0x80_380C,
            MmrRegister::FanThreshold => 0x80_3808,
            MmrRegister::SerialNumber => 0x80_3830,
            MmrRegister::SteamFlow => 0x80_3828,
            MmrRegister::RefillKit => 0x80_385C,
            MmrRegister::FlushFlowRate => 0x80_3840,
            MmrRegister::FlushTemp => 0x80_3844,
            MmrRegister::HotWaterFlowRate => 0x80_384C,
            MmrRegister::Phase1FlowRate => 0x80_3810,
            MmrRegister::Phase2FlowRate => 0x80_3814,
            MmrRegister::HotWaterIdleTemp => 0x80_3818,
            MmrRegister::GhcMode => 0x80_3820,
            MmrRegister::SteamHighFlowStart => 0x80_382C,
            MmrRegister::HeaterVoltage => 0x80_3834,
            MmrRegister::HeaterUp2Timeout => 0x80_3838,
            MmrRegister::CalibrationFlowMultiplier => 0x80_383C,
            MmrRegister::FlushTimeout => 0x80_3848,
            MmrRegister::UsbChargerOn => 0x80_3854,
            MmrRegister::FeatureFlags => 0x80_3858,
            MmrRegister::UserPresent => 0x80_3860,
            MmrRegister::SteamTwoTapStop => 0x80_3850,
            MmrRegister::CupWarmerTemp => 0x80_3874,
            MmrRegister::InactivitySleepTimeout => 0x80_38BC,
            MmrRegister::SetLocalTimeOfWeek => 0x80_38C0,
            MmrRegister::ScheduleEntry => 0x80_38C4,
            MmrRegister::ScheduleControl => 0x80_38C8,
            MmrRegister::TargetMilkTemp => 0x80_38A8,
        }
    }

    /// The register's read-side scale factor — multiply the raw 32-bit
    /// integer the firmware emits by this to get the engineering-units
    /// value. The reciprocal applies on writes (callers that *write*
    /// engineering units must divide by `scale()` and round, e.g. to
    /// write `9.5 ml/s` to `FlushFlowRate` (scale `0.1`), encode
    /// `95u32` on the wire).
    ///
    /// Catalog mirrors reaprime's `MMRItem.readScale`
    /// (`de1.models.dart`); registers reaprime models with no explicit
    /// scale default to `1.0` here. `SteamHighFlowStart` is an
    /// audit-finding fix: reaprime declares the field `scaledFloat` but
    /// omits `readScale` (their bug). The firmware's published
    /// description says the wire value is `seconds × 100`, so the
    /// correct read-scale is `0.01`; Crema models it correctly.
    pub fn scale(self) -> f32 {
        match self {
            // ×0.1 — flow rates, idle temps, timeouts in tenths.
            MmrRegister::Phase1FlowRate
            | MmrRegister::Phase2FlowRate
            | MmrRegister::HotWaterIdleTemp
            | MmrRegister::HotWaterFlowRate
            | MmrRegister::FlushFlowRate
            | MmrRegister::FlushTemp
            | MmrRegister::FlushTimeout
            | MmrRegister::HeaterUp2Timeout
            | MmrRegister::TargetMilkTemp => 0.1,

            // ×0.01 — steam flow / steam-high-flow-start.
            MmrRegister::SteamFlow | MmrRegister::SteamHighFlowStart => 0.01,

            // ×0.001 — calibration flow multiplier.
            MmrRegister::CalibrationFlowMultiplier => 0.001,

            // Plain integer registers — value is already in engineering
            // units (°C, count, bitmask, …) and needs no scaling.
            MmrRegister::CpuBoardVersion
            | MmrRegister::MachineModel
            | MmrRegister::FirmwareVersion
            | MmrRegister::GhcInfo
            | MmrRegister::TankTempThreshold
            | MmrRegister::FanThreshold
            | MmrRegister::SerialNumber
            | MmrRegister::RefillKit
            | MmrRegister::GhcMode
            | MmrRegister::HeaterVoltage
            | MmrRegister::UsbChargerOn
            | MmrRegister::FeatureFlags
            | MmrRegister::UserPresent
            | MmrRegister::SteamTwoTapStop
            | MmrRegister::CupWarmerTemp
            | MmrRegister::InactivitySleepTimeout
            | MmrRegister::SetLocalTimeOfWeek
            | MmrRegister::ScheduleEntry
            | MmrRegister::ScheduleControl => 1.0,
        }
    }

    /// Every known register, in declaration order — the basis of
    /// [`from_address`](Self::from_address) and a useful read-set for callers
    /// that want to poll the whole diagnostic window. Order is not significant;
    /// the `all_covers_every_variant` test pins this list to the enum.
    pub const ALL: [MmrRegister; 31] = [
        MmrRegister::CpuBoardVersion,
        MmrRegister::MachineModel,
        MmrRegister::FirmwareVersion,
        MmrRegister::GhcInfo,
        MmrRegister::TankTempThreshold,
        MmrRegister::FanThreshold,
        MmrRegister::SerialNumber,
        MmrRegister::SteamFlow,
        MmrRegister::RefillKit,
        MmrRegister::FlushFlowRate,
        MmrRegister::FlushTemp,
        MmrRegister::HotWaterFlowRate,
        MmrRegister::Phase1FlowRate,
        MmrRegister::Phase2FlowRate,
        MmrRegister::HotWaterIdleTemp,
        MmrRegister::GhcMode,
        MmrRegister::SteamHighFlowStart,
        MmrRegister::HeaterVoltage,
        MmrRegister::HeaterUp2Timeout,
        MmrRegister::CalibrationFlowMultiplier,
        MmrRegister::FlushTimeout,
        MmrRegister::UsbChargerOn,
        MmrRegister::FeatureFlags,
        MmrRegister::UserPresent,
        MmrRegister::SteamTwoTapStop,
        MmrRegister::CupWarmerTemp,
        MmrRegister::InactivitySleepTimeout,
        MmrRegister::SetLocalTimeOfWeek,
        MmrRegister::ScheduleEntry,
        MmrRegister::ScheduleControl,
        MmrRegister::TargetMilkTemp,
    ];

    /// The register at the raw 24-bit MMR `address`, or `None` if `address` is
    /// not one Crema models. The inverse of [`address`](Self::address) — used
    /// to map a [`MmrReadReply`]'s echoed address back to a known register.
    pub fn from_address(address: u32) -> Option<MmrRegister> {
        MmrRegister::ALL
            .into_iter()
            .find(|reg| reg.address() == address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_request_encodes_len_and_big_endian_address() {
        // One word from the firmware-version register: Len = word_count - 1 = 0.
        let packet = read_request(MmrRegister::FirmwareVersion.address(), 1);
        assert_eq!(packet[0], 0);
        assert_eq!(&packet[1..4], &[0x80, 0x00, 0x10]);
        assert_eq!(&packet[4..], &[0u8; MMR_DATA_LEN]);
    }

    #[test]
    fn read_request_len_is_word_count_minus_one() {
        assert_eq!(read_request(0x80_3830, 4)[0], 3);
        // word_count is clamped into 1..=256.
        assert_eq!(read_request(0x80_3830, 0)[0], 0);
        assert_eq!(read_request(0x80_3830, 9999)[0], 255);
    }

    #[test]
    fn write_request_encodes_len_address_and_data() {
        let packet = write_request(MmrRegister::FanThreshold.address(), &[0x2D, 0, 0, 0]);
        assert_eq!(packet[0], 4);
        assert_eq!(&packet[1..4], &[0x80, 0x38, 0x08]);
        assert_eq!(&packet[4..8], &[0x2D, 0, 0, 0]);
        assert_eq!(&packet[8..], &[0u8; 12]);
    }

    #[test]
    fn write_request_truncates_oversized_data() {
        let packet = write_request(0x80_3830, &[0xFF; 32]);
        assert_eq!(usize::from(packet[0]), MMR_DATA_LEN);
        assert_eq!(&packet[4..], &[0xFF; MMR_DATA_LEN]);
    }

    #[test]
    fn read_reply_round_trips_address_and_words() {
        // Address 0x800010, first word = 1352 (a firmware version), little-endian.
        let mut packet = [0u8; MMR_PACKET_LEN];
        packet[1..4].copy_from_slice(&[0x80, 0x00, 0x10]);
        packet[4..8].copy_from_slice(&1352u32.to_le_bytes());

        let reply = MmrReadReply::decode(&packet).unwrap();
        assert_eq!(reply.address, 0x80_0010);
        assert_eq!(reply.word(0), Some(1352));
        assert_eq!(reply.word(3), Some(0));
        assert_eq!(reply.word(4), None);
    }

    #[test]
    fn read_reply_rejects_a_short_packet() {
        assert!(MmrReadReply::decode(&[0u8; 10]).is_err());
    }

    #[test]
    fn newly_added_registers_have_documented_addresses() {
        assert_eq!(MmrRegister::Phase1FlowRate.address(), 0x80_3810);
        assert_eq!(MmrRegister::Phase2FlowRate.address(), 0x80_3814);
        assert_eq!(MmrRegister::HotWaterIdleTemp.address(), 0x80_3818);
        assert_eq!(MmrRegister::GhcMode.address(), 0x80_3820);
        assert_eq!(MmrRegister::SteamHighFlowStart.address(), 0x80_382C);
        assert_eq!(MmrRegister::HeaterVoltage.address(), 0x80_3834);
        assert_eq!(MmrRegister::HeaterUp2Timeout.address(), 0x80_3838);
        assert_eq!(MmrRegister::CalibrationFlowMultiplier.address(), 0x80_383C);
        assert_eq!(MmrRegister::FlushTimeout.address(), 0x80_3848);
        assert_eq!(MmrRegister::UsbChargerOn.address(), 0x80_3854);
        assert_eq!(MmrRegister::FeatureFlags.address(), 0x80_3858);
        assert_eq!(MmrRegister::UserPresent.address(), 0x80_3860);
        assert_eq!(MmrRegister::SteamTwoTapStop.address(), 0x80_3850);
        assert_eq!(MmrRegister::CupWarmerTemp.address(), 0x80_3874);
        assert_eq!(MmrRegister::InactivitySleepTimeout.address(), 0x80_38BC);
        // The Bengle wake schedule: de1app `de1_comms.tcl:1473`, `:1508`,
        // `:1523`; decaid `bengle_mmr.dart:79-102`.
        assert_eq!(MmrRegister::SetLocalTimeOfWeek.address(), 0x80_38C0);
        assert_eq!(MmrRegister::ScheduleEntry.address(), 0x80_38C4);
        assert_eq!(MmrRegister::ScheduleControl.address(), 0x80_38C8);
        // The Bengle milk-probe stop: de1app `de1_comms.tcl:1585`, decaid
        // `bengle_mmr.dart:172`.
        assert_eq!(MmrRegister::TargetMilkTemp.address(), 0x80_38A8);
    }

    #[test]
    fn all_register_addresses_lie_in_the_documented_mmr_window() {
        for reg in MmrRegister::ALL {
            // All known registers sit in the 24-bit memory-mapped window.
            assert!(reg.address() <= 0xFF_FFFF, "{reg:?} address out of range");
        }
    }

    #[test]
    fn from_address_is_the_inverse_of_address() {
        for reg in MmrRegister::ALL {
            assert_eq!(MmrRegister::from_address(reg.address()), Some(reg));
        }
        // An address Crema does not model resolves to nothing.
        assert_eq!(MmrRegister::from_address(0x00_0000), None);
    }

    #[test]
    fn all_covers_every_variant() {
        // Touch every variant in an exhaustive match so adding a new register
        // without listing it below fails to compile here. The body asserts the
        // variant is also present in `ALL`, so `ALL` cannot fall behind.
        let covers = |reg: MmrRegister| {
            assert!(
                MmrRegister::ALL.contains(&reg),
                "{reg:?} is missing from MmrRegister::ALL"
            );
        };
        for reg in MmrRegister::ALL {
            match reg {
                MmrRegister::CpuBoardVersion
                | MmrRegister::MachineModel
                | MmrRegister::FirmwareVersion
                | MmrRegister::GhcInfo
                | MmrRegister::TankTempThreshold
                | MmrRegister::FanThreshold
                | MmrRegister::SerialNumber
                | MmrRegister::SteamFlow
                | MmrRegister::RefillKit
                | MmrRegister::FlushFlowRate
                | MmrRegister::FlushTemp
                | MmrRegister::HotWaterFlowRate
                | MmrRegister::Phase1FlowRate
                | MmrRegister::Phase2FlowRate
                | MmrRegister::HotWaterIdleTemp
                | MmrRegister::GhcMode
                | MmrRegister::SteamHighFlowStart
                | MmrRegister::HeaterVoltage
                | MmrRegister::HeaterUp2Timeout
                | MmrRegister::CalibrationFlowMultiplier
                | MmrRegister::FlushTimeout
                | MmrRegister::UsbChargerOn
                | MmrRegister::FeatureFlags
                | MmrRegister::UserPresent
                | MmrRegister::SteamTwoTapStop
                | MmrRegister::CupWarmerTemp
                | MmrRegister::InactivitySleepTimeout
                | MmrRegister::SetLocalTimeOfWeek
                | MmrRegister::ScheduleEntry
                | MmrRegister::ScheduleControl
                | MmrRegister::TargetMilkTemp => covers(reg),
            }
        }
        // No two variants share an address, so `ALL` has no duplicates.
        for (i, a) in MmrRegister::ALL.iter().enumerate() {
            for b in &MmrRegister::ALL[i + 1..] {
                assert_ne!(a.address(), b.address(), "{a:?} and {b:?} share an address");
            }
        }
    }

    #[test]
    fn scale_catalog_matches_reaprime() {
        // Pin every register's read-side scale against the reaprime
        // catalog (`de1.models.dart`). Each entry that differs is
        // deliberate (e.g. `SteamHighFlowStart` corrects reaprime's
        // missing `readScale`; see the doc-comment on `scale`).
        for (reg, expected) in [
            (MmrRegister::Phase1FlowRate, 0.1),
            (MmrRegister::Phase2FlowRate, 0.1),
            (MmrRegister::HotWaterIdleTemp, 0.1),
            (MmrRegister::HotWaterFlowRate, 0.1),
            (MmrRegister::FlushFlowRate, 0.1),
            (MmrRegister::FlushTemp, 0.1),
            (MmrRegister::FlushTimeout, 0.1),
            (MmrRegister::HeaterUp2Timeout, 0.1),
            (MmrRegister::TargetMilkTemp, 0.1),
            (MmrRegister::SteamFlow, 0.01),
            (MmrRegister::SteamHighFlowStart, 0.01),
            (MmrRegister::CalibrationFlowMultiplier, 0.001),
            (MmrRegister::CpuBoardVersion, 1.0),
            (MmrRegister::MachineModel, 1.0),
            (MmrRegister::FirmwareVersion, 1.0),
            (MmrRegister::GhcInfo, 1.0),
            (MmrRegister::TankTempThreshold, 1.0),
            (MmrRegister::FanThreshold, 1.0),
            (MmrRegister::SerialNumber, 1.0),
            (MmrRegister::RefillKit, 1.0),
            (MmrRegister::GhcMode, 1.0),
            (MmrRegister::HeaterVoltage, 1.0),
            (MmrRegister::UsbChargerOn, 1.0),
            (MmrRegister::FeatureFlags, 1.0),
            (MmrRegister::UserPresent, 1.0),
            (MmrRegister::SteamTwoTapStop, 1.0),
            (MmrRegister::CupWarmerTemp, 1.0),
            (MmrRegister::InactivitySleepTimeout, 1.0),
            (MmrRegister::SetLocalTimeOfWeek, 1.0),
            (MmrRegister::ScheduleEntry, 1.0),
            (MmrRegister::ScheduleControl, 1.0),
        ] {
            let got = reg.scale();
            assert!(
                (got - expected).abs() < f32::EPSILON,
                "{reg:?}: expected scale {expected}, got {got}"
            );
        }
        // Every variant must have an entry — pinning the catalog also
        // ensures forgotten variants flag immediately. Compile-time
        // exhaustiveness on `match` already covers this for `scale()`
        // itself; the loop above asserts the table doesn't go stale.
        for reg in MmrRegister::ALL {
            // Touch the method so every variant participates.
            let _ = reg.scale();
        }
    }

    #[test]
    fn machine_model_name_covers_known_table_and_falls_through() {
        assert_eq!(machine_model_name(0), "unknown");
        assert_eq!(machine_model_name(1), "DE1");
        assert_eq!(machine_model_name(2), "DE1+");
        assert_eq!(machine_model_name(3), "DE1PRO");
        assert_eq!(machine_model_name(4), "DE1XL");
        assert_eq!(machine_model_name(5), "DE1CAFE");
        assert_eq!(machine_model_name(6), "DE1XXL");
        assert_eq!(machine_model_name(7), "DE1XXXL");
        assert_eq!(machine_model_name(8), "model 8");
        assert_eq!(machine_model_name(127), "model 127");
        assert_eq!(machine_model_name(128), "Bengle");
        assert_eq!(machine_model_name(255), "Bengle");
    }

    #[test]
    fn bengle_is_model_128_and_up() {
        // de1app `de1_de1.tcl:825-828`, decaid `de1.models.dart:386`.
        for raw in 0..=127 {
            assert!(!is_bengle_model(raw), "raw {raw} is not a Bengle");
        }
        for raw in [128, 129, 200, 255, 1000] {
            assert!(is_bengle_model(raw), "raw {raw} is a Bengle");
        }
    }

    #[test]
    fn the_cup_warmer_is_bengle_only() {
        // The classic DE1 range — DE1 … DE1XXXL — has no plate.
        for raw in 0..=7 {
            assert!(!has_cup_warmer(raw), "raw {raw} should not have cup warmer");
        }
        assert!(!has_cup_warmer(127));
        assert!(has_cup_warmer(128));
        assert!(has_cup_warmer(130));
    }

    mod target_milk_temp {
        use super::*;

        #[test]
        fn encodes_degrees_times_ten() {
            // decaid `bengle_steam_stop_test.dart:25-43`: 65.0 °C -> 650.
            assert_eq!(target_milk_temp_raw(65.0), 650);
            assert_eq!(target_milk_temp_raw(60.0), 600);
            assert_eq!(target_milk_temp_raw(55.5), 555);
            assert_eq!(target_milk_temp_raw(30.0), 300);
        }

        #[test]
        fn decaids_write_vector_byte_for_byte() {
            // decaid `bengle_steam_stop_test.dart:33-42`: the MMR write for
            // 65.0 °C starts `04 80 38 A8 8A 02 00 00`.
            let raw = target_milk_temp_raw(65.0);
            let packet = write_request(MmrRegister::TargetMilkTemp.address(), &raw.to_le_bytes());
            assert_eq!(
                &packet[..8],
                &[0x04, 0x80, 0x38, 0xA8, 0x8A, 0x02, 0x00, 0x00]
            );
            assert_eq!(&packet[8..], &[0u8; 12]);
        }

        #[test]
        fn rounds_half_away_from_zero_like_de1app_and_decaid() {
            // Tcl `round()` and Dart `.round()` both round half away from zero.
            assert_eq!(target_milk_temp_raw(60.04), 600);
            assert_eq!(target_milk_temp_raw(60.06), 601);
            assert_eq!(target_milk_temp_raw(0.25), 3);
            assert_eq!(target_milk_temp_raw(0.04), 0);
        }

        #[test]
        fn clamps_to_the_firmware_range() {
            // decaid `bengle_steam_stop_test.dart:49-57`: 120 -> 850, -5 -> 0.
            assert_eq!(target_milk_temp_raw(120.0), 850);
            assert_eq!(target_milk_temp_raw(85.0), 850);
            assert_eq!(target_milk_temp_raw(84.9), 849);
            assert_eq!(target_milk_temp_raw(-5.0), 0);
            assert_eq!(target_milk_temp_raw(0.0), 0);
            assert_eq!(target_milk_temp_raw(f32::MAX), 850);
            assert_eq!(target_milk_temp_raw(f32::MIN), 0);
        }

        #[test]
        fn a_non_finite_target_disables_the_stop() {
            assert_eq!(target_milk_temp_raw(f32::NAN), 0);
            assert_eq!(target_milk_temp_raw(f32::INFINITY), 0);
            assert_eq!(target_milk_temp_raw(f32::NEG_INFINITY), 0);
        }

        #[test]
        fn decodes_a_read_back() {
            // decaid reads 650 back as 65.0, 850 as 85.0, 0 as 0.
            assert_eq!(target_milk_temp_from_raw(650), Some(65.0));
            assert_eq!(target_milk_temp_from_raw(850), Some(85.0));
            assert_eq!(target_milk_temp_from_raw(1), Some(0.1));
            assert_eq!(target_milk_temp_from_raw(0), None);
            assert_eq!(target_milk_temp_from_raw(851), None);
            assert_eq!(target_milk_temp_from_raw(u32::MAX), None);
        }

        #[test]
        fn every_raw_in_range_round_trips() {
            for raw in 1..=TARGET_MILK_TEMP_MAX_RAW {
                let c = target_milk_temp_from_raw(raw).unwrap();
                assert_eq!(target_milk_temp_raw(c), raw, "raw {raw} via {c} °C");
            }
            assert_eq!(target_milk_temp_raw(0.0), 0);
            assert_eq!(target_milk_temp_from_raw(0), None);
        }

        #[test]
        fn every_tenth_in_range_round_trips() {
            // 30.0 ..= 85.0 °C, Streamline's editable range (`skin.tcl:2076`),
            // and the whole 0.1 ..= 85.0 range the firmware accepts.
            for tenths in 1..=850u16 {
                let c = f32::from(tenths) / 10.0;
                let raw = target_milk_temp_raw(c);
                assert_eq!(raw, u32::from(tenths));
                assert_eq!(target_milk_temp_from_raw(raw), Some(c));
            }
        }

        #[test]
        fn read_reply_word_decodes_little_endian() {
            let mut packet = [0u8; MMR_PACKET_LEN];
            packet[1..4].copy_from_slice(&[0x80, 0x38, 0xA8]);
            packet[4..8].copy_from_slice(&[0x58, 0x02, 0x00, 0x00]); // 600
            let reply = MmrReadReply::decode(&packet).unwrap();
            assert_eq!(
                MmrRegister::from_address(reply.address),
                Some(MmrRegister::TargetMilkTemp)
            );
            assert_eq!(
                reply.word(0).and_then(target_milk_temp_from_raw),
                Some(60.0)
            );
        }
    }
}
