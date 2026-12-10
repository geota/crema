//! Decent Temp, Decent Espresso's BLE thermometer.
//!
//! Byte for byte from decaid (ReaPrime) `d86e830d`,
//! `lib/src/models/device/impl/decent_temp/temperature.dart` (`DecentTemp`):
//!
//! - Found by its advertised name: decaid matches names that *contain*
//!   "decent temp", lowercased (`lib/src/services/device_matcher.dart:103-104`,
//!   `:176-177`). Crema's registry matches prefixes, so the row checks that
//!   the name starts with [`NAME_PREFIX`] (milk-probes spec §3.1).
//! - Service [`SERVICE`], notify characteristic [`NOTIFY`]
//!   (`temperature.dart:14-17`). decaid fails the connect when the service is
//!   missing (`:91-97`); so does [`ThermometerDriver::identify`](crate::ThermometerDriver::identify).
//! - A notification's first two bytes are a **signed 16-bit little-endian**
//!   value in hundredths of a degree Celsius (`:117-123`: bytes 1 and 0 go
//!   into a big-endian `ByteData` and are read with `getInt16(0) / 100`).
//!   Trailing bytes are ignored, as decaid ignores them.
//! - No writes, no battery.

/// The model id its driver is built from.
pub const MODEL: &str = "decent-temp";

/// What the Devices page calls it (decaid `SensorInfo.name`, `temperature.dart:59`).
pub const NAME: &str = "Decent Temp";

/// Advertised-name prefix, matched case-insensitively.
pub const NAME_PREFIX: &str = "Decent Temp";

/// The thermometer's GATT service (decaid `temperature.dart:14-15`).
pub const SERVICE: &str = "0001c155-5f7c-ce0b-3342-a58cf0def2d9";

/// The temperature notify characteristic (decaid `temperature.dart:16-17`).
pub const NOTIFY: &str = "0002c155-5f7c-ce0b-3342-a58cf0def2d9";

/// Bytes a notification needs: the two of the temperature.
pub const FRAME_LEN: usize = 2;

/// Decode one temperature notification to °C, or `None` when it is shorter
/// than [`FRAME_LEN`] (decaid would throw reading `data[1]`).
#[must_use]
pub fn decode(bytes: &[u8]) -> Option<f32> {
    let [lo, hi, ..] = *bytes else {
        return None;
    };
    Some(f32::from(i16::from_le_bytes([lo, hi])) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_signed_little_endian_hundredths() {
        // 60.00 °C = 6000 = 0x1770, low byte first.
        assert_eq!(decode(&[0x70, 0x17]), Some(60.0));
        // 21.37 °C = 2137 = 0x0859.
        assert_eq!(decode(&[0x59, 0x08]), Some(21.37));
        // Big-endian would read 0x7017 = 286.95: the order matters.
        assert_ne!(decode(&[0x70, 0x17]), Some(286.95));
    }

    #[test]
    fn a_negative_reading_is_signed() {
        // -5.00 °C = -500 = 0xFE0C (decaid's `getInt16`, not `getUint16`).
        assert_eq!(decode(&[0x0C, 0xFE]), Some(-5.0));
        assert_eq!(decode(&[0xFF, 0xFF]), Some(-0.01));
        assert_eq!(decode(&[0x00, 0x80]), Some(-327.68));
        assert_eq!(decode(&[0xFF, 0x7F]), Some(327.67));
        assert_eq!(decode(&[0x00, 0x00]), Some(0.0));
    }

    #[test]
    fn trailing_bytes_are_ignored() {
        assert_eq!(decode(&[0x70, 0x17, 0xAA, 0xBB]), Some(60.0));
    }

    #[test]
    fn a_short_frame_is_not_a_reading() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[0x70]), None);
    }
}
