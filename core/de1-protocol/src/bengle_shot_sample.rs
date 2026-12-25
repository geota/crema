//! `BengleShotSample` telemetry packet (`A013`), Bengle machines only.
//!
//! The Bengle's high-resolution shot sample: a superset of the classic
//! [`ShotSample`](crate::ShotSample) (`A00D`) that adds the integrated scale's
//! gravimetric flow and net weight, the wired **milk probe**, and a flags
//! byte, all at higher precision. On BLE it is an extra subscription next to
//! `A00D` (de1app `bluetooth.tcl:2398`, "Additive"; decaid
//! `unified_de1_transport.dart:182-191`). The characteristic short UUID is
//! `A013` (decaid `de1.models.dart:28`, `bengleShotSample('A013', 'S')`).
//!
//! Crema consumes only the milk probe from this packet for now
//! ([`BengleShotSample::milk_c`], milk-probes spec §3.1 (b)); classic `A00D`
//! stays the espresso telemetry source. The other fields are decoded so the
//! layout is pinned in one place, but nothing reads them yet.
//!
//! Wire layout, 28 bytes, every field **big-endian** like the rest of the
//! DE1 protocol. Byte for byte from decaid `decodeBengleShotSample`
//! (`bengle_shot_sample.dart:3`, `:41-59`) and de1app
//! `bengleshotsample_parse` (`de1_de1.tcl:995-1057`, which says the layout
//! "MUST match the firmware T_BengleShotSample"):
//!
//! | Offset | Field | Type | Scale |
//! |---|---|---|---|
//! | 0 | SampleTime | U16 | half-cycles since shot start |
//! | 2 | GroupPressure | U16 | × 0.01 bar |
//! | 4 | SetGroupPressure | U16 | × 0.01 bar |
//! | 6 | GroupFlow | U16 | × 0.01 ml/s |
//! | 8 | SetGroupFlow | U16 | × 0.01 ml/s |
//! | 10 | GFlow | U16 | × 0.01 g/s (integrated scale) |
//! | 12 | MixTemp | U16 | × 0.01 °C |
//! | 14 | HeadTemp | U16 | × 0.01 °C |
//! | 16 | SetMixTemp | U16 | × 0.01 °C |
//! | 18 | SetHeadTemp | U16 | × 0.01 °C |
//! | 20 | Weight | **S16** | × 1/16 g, net of tare, may be negative |
//! | 22 | FrameNumber | U8 | |
//! | 23 | SteamTemp | U16 | × 0.01 °C |
//! | 25 | MilkTemp | U16 | × 0.01 °C, **0 = no probe** |
//! | 27 | Flags | U8 | bit 0 = firmware tared |

use crate::error::ProtocolError;

/// Wire length of a [`BengleShotSample`] packet (decaid
/// `bengleShotSampleLength = 28`, `bengle_shot_sample.dart:3`; de1app
/// rejects `< 28`, `de1_de1.tcl:1020-1022`).
pub const BENGLE_SHOT_SAMPLE_LEN: usize = 28;

/// `Flags` bit 0: the firmware tared its integrated scale (de1app
/// `de1_de1.tcl:1014`, "bit0 = firmware TAREd").
pub const BENGLE_FLAG_FIRMWARE_TARED: u8 = 0x01;

/// One decoded Bengle high-resolution shot sample (`A013`). See the module
/// docs for the layout and its sources.
///
/// Temperatures are °C, pressure is bar, flow is ml/s, gravimetric flow is
/// g/s, weight is grams. Use [`milk_c`](Self::milk_c) for the milk probe:
/// the raw [`milk_temp_raw`](Self::milk_temp_raw) is `0` when no probe is
/// plugged in.
#[derive(Debug, Clone, PartialEq)]
pub struct BengleShotSample {
    /// Half-cycles since shot start.
    pub sample_time: u16,
    /// Measured group pressure, bar.
    pub group_pressure: f32,
    /// Target group pressure, bar.
    pub set_group_pressure: f32,
    /// Measured group flow, ml/s.
    pub group_flow: f32,
    /// Target group flow, ml/s.
    pub set_group_flow: f32,
    /// Gravimetric flow from the integrated scale, g/s.
    pub gravimetric_flow: f32,
    /// Measured mix temperature, °C.
    pub mix_temp: f32,
    /// Measured group head temperature, °C.
    pub head_temp: f32,
    /// Target mix temperature, °C.
    pub set_mix_temp: f32,
    /// Target head temperature, °C.
    pub set_head_temp: f32,
    /// Net weight on the integrated scale, grams. Signed: it goes negative
    /// when a cup is lifted after a tare (decaid
    /// `bengle_telemetry_test.dart:72-100`).
    pub weight: f32,
    /// Index of the profile frame currently executing.
    pub frame_number: u8,
    /// Steam heater temperature, °C.
    pub steam_temp: f32,
    /// The milk probe's raw reading, °C × 100; `0` means no probe is
    /// attached. Read it through [`milk_c`](Self::milk_c).
    pub milk_temp_raw: u16,
    /// Flags byte; see [`BENGLE_FLAG_FIRMWARE_TARED`].
    pub flags: u8,
}

impl BengleShotSample {
    /// Decode a `BengleShotSample` notification. Trailing bytes are ignored,
    /// as decaid does (it checks only `lengthInBytes < 28`).
    ///
    /// # Errors
    ///
    /// [`ProtocolError::PacketTooShort`] if `data` has fewer than
    /// [`BENGLE_SHOT_SAMPLE_LEN`] bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// # use de1_protocol::BengleShotSample;
    /// let mut packet = [0u8; 28];
    /// packet[25..27].copy_from_slice(&4250u16.to_be_bytes()); // MilkTemp
    /// let sample = BengleShotSample::decode(&packet).unwrap();
    /// assert_eq!(sample.milk_c(), Some(42.5));
    /// ```
    pub fn decode(data: &[u8]) -> Result<BengleShotSample, ProtocolError> {
        if data.len() < BENGLE_SHOT_SAMPLE_LEN {
            return Err(ProtocolError::PacketTooShort {
                packet: "BengleShotSample",
                expected: BENGLE_SHOT_SAMPLE_LEN,
                got: data.len(),
            });
        }
        let u16_be = |i: usize| u16::from_be_bytes([data[i], data[i + 1]]);
        // U16D2: hundredths (decaid `/ 100`, de1app `$val * 0.01`).
        let d2 = |i: usize| f32::from(u16_be(i)) / 100.0;
        Ok(BengleShotSample {
            sample_time: u16_be(0),
            group_pressure: d2(2),
            set_group_pressure: d2(4),
            group_flow: d2(6),
            set_group_flow: d2(8),
            gravimetric_flow: d2(10),
            mix_temp: d2(12),
            head_temp: d2(14),
            set_mix_temp: d2(16),
            set_head_temp: d2(18),
            // S16P4: signed sixteenths of a gram (decaid `getInt16(20) / 16`,
            // de1app `$val * 0.0625` on a signed Short).
            weight: f32::from(i16::from_be_bytes([data[20], data[21]])) / 16.0,
            frame_number: data[22],
            steam_temp: d2(23),
            milk_temp_raw: u16_be(25),
            flags: data[27],
        })
    }

    /// The milk probe's temperature in °C, or `None` when no probe is
    /// attached. Raw `0` means no probe (de1app `de1_de1.tcl:1013`, "0 = no
    /// probe"; decaid `bengle.dart:94`, `attached = milkTemperature != 0`).
    #[must_use]
    pub fn milk_c(&self) -> Option<f32> {
        (self.milk_temp_raw != 0).then(|| f32::from(self.milk_temp_raw) / 100.0)
    }

    /// Whether the firmware has tared its integrated scale (`Flags` bit 0).
    #[must_use]
    pub fn firmware_tared(&self) -> bool {
        self.flags & BENGLE_FLAG_FIRMWARE_TARED != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// decaid's golden frame, byte for byte (`test/unit/models/device/impl/
    /// de1/unified_de1/bengle_telemetry_test.dart:14-43`), with its expected
    /// values (`:50-69`).
    const DECAID_GOLDEN: [u8; BENGLE_SHOT_SAMPLE_LEN] = [
        0x12, 0x34, // SampleTime       0x1234
        0x03, 0x84, // GroupPressure    900  -> 9.00 bar
        0x02, 0x8A, // SetGroupPressure 650  -> 6.50 bar
        0x00, 0xFA, // GroupFlow        250  -> 2.50 ml/s
        0x00, 0xAF, // SetGroupFlow     175  -> 1.75 ml/s
        0x00, 0xB4, // GFlow            180  -> 1.80 g/s
        0x24, 0x22, // MixTemp          9250 -> 92.50 °C
        0x22, 0x60, // HeadTemp         8800 -> 88.00 °C
        0x24, 0x54, // SetMixTemp       9300 -> 93.00 °C
        0x23, 0x28, // SetHeadTemp      9000 -> 90.00 °C
        0x02, 0x48, // Weight           584  -> 36.5 g
        0x07, // FrameNumber      7
        0x34, 0xEE, // SteamTemp        13550 -> 135.50 °C
        0x10, 0x9A, // MilkTemp         4250 -> 42.50 °C
        0x01, // Flags            tared
    ];

    fn with_weight(raw: i16) -> [u8; BENGLE_SHOT_SAMPLE_LEN] {
        let mut frame = DECAID_GOLDEN;
        frame[20..22].copy_from_slice(&raw.to_be_bytes());
        frame
    }

    fn with_milk(raw: u16) -> [u8; BENGLE_SHOT_SAMPLE_LEN] {
        let mut frame = DECAID_GOLDEN;
        frame[25..27].copy_from_slice(&raw.to_be_bytes());
        frame
    }

    #[test]
    fn decodes_decaids_golden_frame() {
        let s = BengleShotSample::decode(&DECAID_GOLDEN).unwrap();
        assert_eq!(s.sample_time, 0x1234);
        assert_eq!(s.group_pressure, 9.0);
        assert_eq!(s.set_group_pressure, 6.5);
        assert_eq!(s.group_flow, 2.5);
        assert_eq!(s.set_group_flow, 1.75);
        assert_eq!(s.gravimetric_flow, 1.8);
        assert_eq!(s.mix_temp, 92.5);
        assert_eq!(s.head_temp, 88.0);
        assert_eq!(s.set_mix_temp, 93.0);
        assert_eq!(s.set_head_temp, 90.0);
        assert_eq!(s.weight, 36.5);
        assert_eq!(s.frame_number, 7);
        assert_eq!(s.steam_temp, 135.5);
        assert_eq!(s.milk_temp_raw, 4250);
        assert_eq!(s.milk_c(), Some(42.5));
        assert_eq!(s.flags, 1);
        assert!(s.firmware_tared());
    }

    #[test]
    fn milk_raw_zero_means_no_probe() {
        // de1app `de1_de1.tcl:1013`; decaid `bengle.dart:94`.
        let s = BengleShotSample::decode(&with_milk(0)).unwrap();
        assert_eq!(s.milk_c(), None);
        // The smallest non-zero reading is a probe, not "absent".
        let s = BengleShotSample::decode(&with_milk(1)).unwrap();
        assert_eq!(s.milk_c(), Some(0.01));
    }

    #[test]
    fn milk_reads_the_bytes_at_offset_25_big_endian() {
        // 60.00 °C = 6000 = 0x1770. Little-endian would read 0x7017 = 286.95.
        let s = BengleShotSample::decode(&with_milk(6000)).unwrap();
        assert_eq!(s.milk_c(), Some(60.0));
        assert_eq!(&with_milk(6000)[25..27], &[0x17, 0x70]);
        // The full U16 range decodes without wrapping.
        let s = BengleShotSample::decode(&with_milk(u16::MAX)).unwrap();
        assert_eq!(s.milk_c(), Some(655.35));
    }

    #[test]
    fn weight_is_signed_sixteenths() {
        // decaid `bengle_telemetry_test.dart:72-100`.
        let w = |raw| BengleShotSample::decode(&with_weight(raw)).unwrap().weight;
        assert_eq!(w(-196), -12.25);
        assert_eq!(w(-1), -0.0625);
        assert_eq!(w(32000), 2000.0);
        assert_eq!(w(-32000), -2000.0);
        // /16, not /32: 584 -> 36.5 (18.25 at /32).
        assert_eq!(w(584), 36.5);
    }

    #[test]
    fn flags_bit_zero_is_firmware_tared() {
        let mut frame = DECAID_GOLDEN;
        frame[27] = 0xFE;
        let s = BengleShotSample::decode(&frame).unwrap();
        assert!(!s.firmware_tared());
        assert_eq!(s.flags, 0xFE);
    }

    #[test]
    fn ignores_trailing_bytes() {
        let mut buf = DECAID_GOLDEN.to_vec();
        buf.extend_from_slice(&[0xFF, 0xFF]);
        assert_eq!(
            BengleShotSample::decode(&buf).unwrap(),
            BengleShotSample::decode(&DECAID_GOLDEN).unwrap()
        );
    }

    #[test]
    fn rejects_a_frame_shorter_than_28_bytes() {
        // decaid: `decodeBengleShotSample(ByteData(27))` is null.
        assert_eq!(
            BengleShotSample::decode(&DECAID_GOLDEN[..27]),
            Err(ProtocolError::PacketTooShort {
                packet: "BengleShotSample",
                expected: 28,
                got: 27,
            })
        );
        // A classic 19-byte A00D sample is not a Bengle sample.
        assert!(BengleShotSample::decode(&[0u8; 19]).is_err());
        assert!(BengleShotSample::decode(&[]).is_err());
    }

    #[test]
    fn decode_never_panics_on_any_length() {
        // Every prefix of a byte pattern decodes or errs; none panics.
        let buf: Vec<u8> = (0..=255u8).collect();
        for len in 0..buf.len() {
            let r = BengleShotSample::decode(&buf[..len]);
            assert_eq!(r.is_ok(), len >= BENGLE_SHOT_SAMPLE_LEN);
        }
    }
}
