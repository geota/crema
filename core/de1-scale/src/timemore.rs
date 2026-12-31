//! Timemore Dot BLE codec (`scale_type` `timemore`).
//!
//! Timemore's published protocol ("Black Mirror SCALE BLE Protocol" v1.0.3,
//! <https://github.com/TIMEMORE-COFFEE/open-scale-protocol>), in which the Dot
//! is device type `01`. A frame is `A5 5A <opcode> <cmd> <len u16 BE>
//! <payload[len]> <crc u16>`; the CRC is CRC-16/IBM (init `0xFFFF`, reflected
//! polynomial `0xA001`), high byte first. The commands are the ones Decenza
//! sends (26497932), byte for byte those Sofronio/decaid-timemore-dot verified
//! on a real Dot; Beanconqueror `timemoreDotScale.ts` builds the same.
//!
//! NOT the older Black Mirror Basic — that scale speaks the standard Weight
//! Scale service (`181D`/`2A9D`, see Beanconqueror `timemoreScale.ts`) and
//! is a separate codec if ever wanted.

/// GATT service UUID (the generic `FFF0` service — scales sharing it are
/// disambiguated by advertised name during the BLE scan).
pub const SERVICE_UUID: &str = "0000fff0-0000-1000-8000-00805f9b34fb";
/// Characteristic the scale notifies weight on.
pub const STATUS_UUID: &str = "0000fff1-0000-1000-8000-00805f9b34fb";
/// Characteristic commands are written to (write-without-response, matching
/// Decenza `timemorescale.cpp:165` `WriteType::WithoutResponse`).
pub const COMMAND_UUID: &str = "0000fff2-0000-1000-8000-00805f9b34fb";

/// Command: weigh in grams. A Dot set to ounces sends ounces.
pub const SET_UNIT_GRAMS: [u8; 9] = [0xA5, 0x5A, 0x03, 0x06, 0x00, 0x01, 0x00, 0xE8, 0xA7];
/// Command: the standard weighing mode. Command `0x08` isn't in the published
/// table; Timemore's own app sends it and a real Dot accepts it.
pub const SET_MODE_STANDARD: [u8; 10] =
    [0xA5, 0x5A, 0x03, 0x08, 0x00, 0x02, 0x01, 0x00, 0xEB, 0x31];
/// Command: ask for the battery level.
pub const READ_BATTERY: [u8; 8] = [0xA5, 0x5A, 0x02, 0x05, 0x00, 0x00, 0x5A, 0x51];

/// Command: tare.
pub const TARE: [u8; 8] = [0xA5, 0x5A, 0x03, 0x0D, 0x00, 0x00, 0x64, 0xD1];
/// Command: start the on-scale timer.
pub const TIMER_START: [u8; 9] = [0xA5, 0x5A, 0x03, 0x02, 0x00, 0x01, 0x01, 0x18, 0x67];
/// Command: stop (pause) the on-scale timer.
pub const TIMER_STOP: [u8; 9] = [0xA5, 0x5A, 0x03, 0x02, 0x00, 0x01, 0x02, 0x19, 0x27];
/// Command: reset the on-scale timer.
pub const TIMER_RESET: [u8; 9] = [0xA5, 0x5A, 0x03, 0x02, 0x00, 0x01, 0x03, 0xD9, 0xE6];

/// How often the shell sends [`READ_BATTERY`], which only refreshes the level:
/// the weight streams without it (Decenza's keep-alive runs every 30 s).
pub const HEARTBEAT_INTERVAL_MS: u64 = 30_000;

/// Frame header.
const HEADER: [u8; 2] = [0xA5, 0x5A];
/// Bytes before the payload: header, opcode, command id, payload length.
const FRAME_HEAD_LEN: usize = 6;
/// Bytes after it: the CRC.
const CRC_LEN: usize = 2;
/// Longest payload accepted; the longest documented one is 16 bytes. A longer
/// length is not a frame.
const MAX_PAYLOAD_LEN: usize = 64;
/// Opcode of a write's reply. A reading comes as a report (`0x01`) or as the
/// answer to a read (`0x02`).
const OPCODE_WRITE: u8 = 0x03;
/// Command ids.
const CMD_WEIGHT: u8 = 0x01;
const CMD_BATTERY: u8 = 0x05;
const CMD_UNIT: u8 = 0x06;

/// Stateful decoder for the Dot's notifications.
///
/// The link is a UART pass-through, so a notification is not a frame: one can
/// hold several, or a part of one that the next completes. The CRC isn't
/// checked, since the Dot leaves it `00 00` on what it reports (seen on a real
/// one by Sofronio/decaid-timemore-dot).
#[derive(Debug, Default)]
pub struct TimemoreDecoder {
    buffer: Vec<u8>,
    battery_percent: Option<u8>,
    /// The scale's unit button set it to ounces.
    ounces: bool,
}

impl TimemoreDecoder {
    /// The last battery level reported, percent.
    #[must_use]
    pub fn battery_percent(&self) -> Option<u8> {
        self.battery_percent
    }

    /// Whether the scale weighs in ounces, as it last said. Its weights are
    /// dropped until it confirms grams.
    #[must_use]
    pub fn in_ounces(&self) -> bool {
        self.ounces
    }

    /// The link dropped: a frame half received is lost, and the connect
    /// commands set grams again.
    pub fn link_lost(&mut self) {
        self.buffer.clear();
        self.ounces = false;
    }

    /// Feed one notification. Returns the last weight in it, grams, if it
    /// completed one.
    pub fn push(&mut self, data: &[u8]) -> Option<f32> {
        self.buffer.extend_from_slice(data);
        let mut weight = None;
        let mut at = 0;
        while let Some(head) = self.buffer.get(at..at + FRAME_HEAD_LEN) {
            let payload_len = usize::from(u16::from_be_bytes([head[4], head[5]]));
            if head[..2] != HEADER || payload_len > MAX_PAYLOAD_LEN {
                // Not a frame: look for the next header.
                at += 1;
                continue;
            }
            let (opcode, cmd) = (head[2], head[3]);
            let payload_at = at + FRAME_HEAD_LEN;
            let end = payload_at + payload_len + CRC_LEN;
            if self.buffer.len() < end {
                break;
            }
            let payload = &self.buffer[payload_at..payload_at + payload_len];
            match (cmd, payload) {
                (CMD_WEIGHT, &[a, b, c, d, ..]) if opcode != OPCODE_WRITE => {
                    if !self.ounces {
                        weight = Some(grams(i32::from_be_bytes([a, b, c, d])));
                    }
                }
                // The number of bars, then the percentage.
                (CMD_BATTERY, &[_, percent, ..]) if opcode != OPCODE_WRITE && percent <= 100 => {
                    self.battery_percent = Some(percent);
                }
                // A write is answered with 1 for done, and the only unit Crema
                // writes is grams.
                (CMD_UNIT, &[done, ..]) if opcode == OPCODE_WRITE => self.ounces &= done != 1,
                (CMD_UNIT, &[unit, ..]) => self.ounces = unit != 0,
                _ => {}
            }
            at = end;
        }
        self.buffer.drain(..at);
        weight
    }
}

/// Tenths of a gram to grams.
#[allow(clippy::cast_precision_loss)] // a scale's weight fits an `f32`
fn grams(tenths: i32) -> f32 {
    tenths as f32 / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CRC-16/IBM as the protocol gives it, so the commands are checked
    /// against the algorithm and not against themselves.
    fn crc16(bytes: &[u8]) -> u16 {
        bytes.iter().fold(0xFFFF, |crc, b| {
            (0..8).fold(crc ^ u16::from(*b), |crc, _| {
                if crc & 1 == 1 {
                    (crc >> 1) ^ 0xA001
                } else {
                    crc >> 1
                }
            })
        })
    }

    /// A frame as the Dot reports it, with `00 00` for the CRC.
    fn frame(opcode: u8, cmd: u8, payload: &[u8]) -> Vec<u8> {
        let mut f = vec![
            0xA5,
            0x5A,
            opcode,
            cmd,
            0,
            u8::try_from(payload.len()).unwrap(),
        ];
        f.extend_from_slice(payload);
        f.extend_from_slice(&[0, 0]);
        f
    }

    /// A weight report: weight, flow, timer, overload.
    fn weight_frame(tenths: i32) -> Vec<u8> {
        let mut payload = tenths.to_be_bytes().to_vec();
        payload.extend_from_slice(&[0; 5]);
        frame(1, 1, &payload)
    }

    fn weigh(data: &[u8]) -> Option<f32> {
        TimemoreDecoder::default().push(data)
    }

    /// Every command: its opcode, command id and payload, and a CRC and a
    /// length that hold. The bytes are the ones a real Dot took.
    #[test]
    fn every_command_is_a_well_formed_frame() {
        let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02X}")).collect() };
        let commands = [
            (&SET_UNIT_GRAMS[..], 3, 0x06, &[0][..], "A55A0306000100E8A7"),
            (&SET_MODE_STANDARD, 3, 0x08, &[1, 0], "A55A030800020100EB31"),
            (&READ_BATTERY, 2, 0x05, &[], "A55A020500005A51"),
            (&TARE, 3, 0x0D, &[], "A55A030D000064D1"),
            (&TIMER_START, 3, 0x02, &[1], "A55A03020001011867"),
            (&TIMER_STOP, 3, 0x02, &[2], "A55A03020001021927"),
            (&TIMER_RESET, 3, 0x02, &[3], "A55A0302000103D9E6"),
        ];
        for (bytes, opcode, cmd, payload, wire) in commands {
            let mut want = frame(opcode, cmd, payload);
            want.truncate(want.len() - CRC_LEN);
            want.extend_from_slice(&crc16(&want).to_be_bytes());
            assert_eq!(hex(bytes), hex(&want));
            assert_eq!(hex(bytes), wire);
        }
    }

    #[test]
    fn decodes_big_endian_tenths_to_grams() {
        assert_eq!(weigh(&weight_frame(180)), Some(18.0));
        assert_eq!(weigh(&weight_frame(0)), Some(0.0));
        // A lifted cup after a tare.
        assert_eq!(weigh(&weight_frame(-180)), Some(-18.0));
        // Past 16 bits, which used to read as -3053.6 g.
        assert_eq!(weigh(&weight_frame(35_000)), Some(3500.0));
    }

    /// Decenza, Beanconqueror and the plugin tried on a real Dot take a weight
    /// under opcode 2 too.
    #[test]
    fn reads_a_weight_under_either_reading_opcode() {
        let mut f = weight_frame(180);
        f[2] = 2;
        assert_eq!(weigh(&f), Some(18.0));
        f[2] = 3;
        assert_eq!(weigh(&f), None);
    }

    #[test]
    fn rejects_what_is_no_weight() {
        let mut bad_header = weight_frame(180);
        bad_header[..2].copy_from_slice(&[0x5A, 0xA5]);
        assert_eq!(weigh(&bad_header), None);
        // A timer report, a tare's reply, and a weight too short to be one.
        assert_eq!(weigh(&frame(1, 2, &[1, 0, 0, 0])), None);
        assert_eq!(weigh(&frame(3, 0x0D, &[1])), None);
        let mut short = frame(1, 1, &[]);
        short.extend(frame(1, 5, &[3, 80]));
        assert_eq!(weigh(&short), None);
    }

    #[test]
    fn battery_is_the_percentage_and_not_the_bars() {
        let mut d = TimemoreDecoder::default();
        assert_eq!(d.battery_percent(), None);
        assert_eq!(d.push(&frame(2, 5, &[3, 64])), None);
        assert_eq!(d.battery_percent(), Some(64));
        d.push(&frame(1, 5, &[4, 88]));
        assert_eq!(d.battery_percent(), Some(88));
        d.push(&frame(1, 5, &[4, 120]));
        assert_eq!(d.battery_percent(), Some(88), "120 is no percentage");
    }

    #[test]
    fn ounces_are_dropped_until_the_scale_confirms_grams() {
        let mut d = TimemoreDecoder::default();
        assert_eq!(d.push(&weight_frame(360)), Some(36.0));
        d.push(&frame(1, 6, &[1]));
        assert!(d.in_ounces());
        assert_eq!(d.push(&weight_frame(13)), None);
        // The write for grams failed, then worked.
        d.push(&frame(3, 6, &[0]));
        assert_eq!(d.push(&weight_frame(13)), None);
        d.push(&frame(3, 6, &[1]));
        assert!(!d.in_ounces());
        assert_eq!(d.push(&weight_frame(364)), Some(36.4));
        // Or the button put it back.
        d.push(&frame(1, 6, &[1]));
        d.push(&frame(1, 6, &[0]));
        assert_eq!(d.push(&weight_frame(364)), Some(36.4));
    }

    #[test]
    fn frames_are_found_across_notifications() {
        // Several in one: the last weight counts.
        let mut combined = frame(1, 5, &[3, 80]);
        combined.extend(weight_frame(180));
        combined.extend(weight_frame(185));
        assert_eq!(weigh(&combined), Some(18.5));
        // One in every two parts it can be cut in, after a stray byte.
        let whole = weight_frame(213);
        for cut in 1..whole.len() {
            let mut d = TimemoreDecoder::default();
            let mut first = vec![0x5A];
            first.extend_from_slice(&whole[..cut]);
            assert_eq!(d.push(&first), None, "cut at {cut}");
            assert_eq!(d.push(&whole[cut..]), Some(21.3), "cut at {cut}");
            assert!(d.buffer.is_empty());
        }
        // Half a frame doesn't outlive its link.
        let mut d = TimemoreDecoder::default();
        d.push(&whole[..9]);
        d.link_lost();
        assert_eq!(d.push(&whole), Some(21.3));
    }

    #[test]
    fn noise_is_dropped_not_kept() {
        let mut d = TimemoreDecoder::default();
        for _ in 0..50 {
            // A header with an impossible length, and noise.
            assert_eq!(d.push(&[0xA5, 0x5A, 1, 1, 0xFF, 0xFF, 7, 7, 7]), None);
            assert!(d.buffer.len() < FRAME_HEAD_LEN + MAX_PAYLOAD_LEN + CRC_LEN);
        }
        d.push(&[0; 80]);
        assert_eq!(d.push(&weight_frame(180)), Some(18.0));
    }
}
