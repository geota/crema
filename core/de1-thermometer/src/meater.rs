//! MEATER, Apption Labs' wireless meat probe.
//!
//! Byte for byte from despresso `cd3f6a2`,
//! `lib/devices/meater_thermometer.dart` (`MeaterThermometer`):
//!
//! - Found by an advertised name starting with `MEATER`
//!   (`lib/model/services/ble/ble_service.dart:212-215`).
//! - Service [`SERVICE`], temperature notify characteristic [`NOTIFY`]
//!   (`meater_thermometer.dart:17-19`).
//! - A temperature notification carries the tip as an **unsigned 16-bit
//!   little-endian** value, `bytesToInt(b0, b1) = b1 * 256 + b0` (`:45-47`,
//!   `:54`), converted by `(raw + 8) / 16` °C (`toCelsius`, `:49-51`, `:67`).
//!   Bytes 2–5 feed despresso's ambient estimate (`:55-57`), which Crema
//!   doesn't use; despresso reads all six bytes, so a shorter notification
//!   would throw there, and here it is malformed ([`FRAME_LEN`]).
//! - Battery: characteristic [`BATTERY`] on the same service (`:21-23`),
//!   `bytesToInt(b0, b1) * 10` percent, read once on connect and then
//!   notified (`:93-107`).
//! - No writes.

/// The model id its driver is built from.
pub const MODEL: &str = "meater";

/// What the Devices page calls it.
pub const NAME: &str = "MEATER";

/// Advertised-name prefix, matched case-insensitively (despresso
/// `ble_service.dart:212`, `device.name.startsWith('MEATER')`).
pub const NAME_PREFIX: &str = "MEATER";

/// The probe's GATT service (despresso `meater_thermometer.dart:17`).
pub const SERVICE: &str = "a75cc7fc-c956-488f-ac2a-2dbc08b63a04";

/// The temperature notify characteristic (despresso
/// `meater_thermometer.dart:19`).
pub const NOTIFY: &str = "7edda774-045e-4bbf-909b-45d1991a2876";

/// The battery characteristic, on [`SERVICE`]: read once, then notified
/// (despresso `meater_thermometer.dart:21-23`, `:93-107`).
pub const BATTERY: &str = "2adb4877-68d8-4884-bd3c-d83853bf27b8";

/// Bytes a temperature notification needs: despresso reads bytes 0–5
/// (`meater_thermometer.dart:54-56`).
pub const FRAME_LEN: usize = 6;

/// Bytes a battery value needs (despresso `meater_thermometer.dart:99`, `:106`).
pub const BATTERY_LEN: usize = 2;

/// Decode one temperature notification to the tip's °C, or `None` when it
/// is shorter than [`FRAME_LEN`].
#[must_use]
pub fn decode_tip(bytes: &[u8]) -> Option<f32> {
    if bytes.len() < FRAME_LEN {
        return None;
    }
    let raw = u16::from_le_bytes([bytes[0], bytes[1]]);
    Some((f32::from(raw) + 8.0) / 16.0)
}

/// Decode a battery read or notification to percent: `u16le × 10`
/// (despresso `meater_thermometer.dart:99`, `:106`). `None` when shorter
/// than [`BATTERY_LEN`]. The value is not clamped here; the driver drops
/// one above 100.
#[must_use]
pub fn decode_battery(bytes: &[u8]) -> Option<u32> {
    let [lo, hi, ..] = *bytes else {
        return None;
    };
    Some(u32::from(u16::from_le_bytes([lo, hi])) * 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_is_unsigned_little_endian_plus_eight_over_sixteen() {
        // 912 = 0x0390 -> (912 + 8) / 16 = 57.5 °C.
        assert_eq!(decode_tip(&[0x90, 0x03, 0, 0, 0, 0]), Some(57.5));
        // 952 = 0x03B8 -> 960 / 16 = 60.0 °C.
        assert_eq!(decode_tip(&[0xB8, 0x03, 0, 0, 0, 0]), Some(60.0));
        // 0 -> 0.5 °C: the +8 is a rounding offset, so raw 0 is not 0 °C.
        assert_eq!(decode_tip(&[0, 0, 0, 0, 0, 0]), Some(0.5));
        // Unsigned: 0xFFFF is 65535, not -1.
        assert_eq!(decode_tip(&[0xFF, 0xFF, 0, 0, 0, 0]), Some(4096.4375));
    }

    #[test]
    fn the_ambient_bytes_do_not_change_the_tip() {
        let a = decode_tip(&[0xB8, 0x03, 0x00, 0x00, 0x00, 0x00]);
        let b = decode_tip(&[0xB8, 0x03, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC]);
        assert_eq!(a, b);
    }

    #[test]
    fn a_frame_shorter_than_six_bytes_is_not_a_reading() {
        assert_eq!(decode_tip(&[]), None);
        assert_eq!(decode_tip(&[0xB8, 0x03]), None);
        assert_eq!(decode_tip(&[0xB8, 0x03, 0, 0, 0]), None);
    }

    #[test]
    fn battery_is_little_endian_times_ten() {
        assert_eq!(decode_battery(&[0x08, 0x00]), Some(80));
        assert_eq!(decode_battery(&[0x0A, 0x00]), Some(100));
        assert_eq!(decode_battery(&[0x00, 0x00]), Some(0));
        assert_eq!(decode_battery(&[0x05, 0x00, 0xFF]), Some(50));
        assert_eq!(decode_battery(&[0xFF, 0xFF]), Some(655_350));
        assert_eq!(decode_battery(&[0x08]), None);
        assert_eq!(decode_battery(&[]), None);
    }
}
