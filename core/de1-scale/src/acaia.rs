//! Acaia scale codec — gen1/IPS and Pyxis (`acaiascale` / `acaiapyxis`).
//!
//! Acaia uses a proprietary **framed protocol**: a message is delimited by an
//! `EF DD` header and a single weight frame may span several BLE
//! notifications. Decoding is therefore stateful — feed every notification to
//! an [`AcaiaDecoder`].
//!
//! gen1 and Pyxis share this protocol; they differ only in their UUIDs (and,
//! in the shell, their connection handshake).

// Raw integer weight fields are decoded into `f32` grams; precision loss past
// 2^23 is inherent to representing a wire reading as the codec's `f32` weight,
// not a defect, so the precision-loss lint is allowed module-wide here.
#![allow(clippy::cast_precision_loss)]

// --- gen1 / IPS UUIDs ---

/// gen1: GATT service UUID.
pub const GEN1_SERVICE_UUID: &str = "00001820-0000-1000-8000-00805f9b34fb";
/// gen1: characteristic used for both notifications and command writes.
pub const GEN1_NOTIFY_COMMAND_UUID: &str = "00002a80-0000-1000-8000-00805f9b34fb";

// --- Pyxis UUIDs ---

/// Pyxis: GATT service UUID.
pub const PYXIS_SERVICE_UUID: &str = "49535343-fe7d-4ae5-8fa9-9fafd205e455";
/// Pyxis: characteristic the scale notifies weight/status on.
pub const PYXIS_STATUS_UUID: &str = "49535343-1e4d-4bd9-ba61-23c647249616";
/// Pyxis: characteristic commands are written to.
pub const PYXIS_COMMAND_UUID: &str = "49535343-8841-43f4-a8d4-ecbe34729bb3";

// --- Commands (opaque framed payloads with baked-in checksums) ---

/// Command: tare — `EF DD 04` followed by 17 zero bytes.
pub const TARE: [u8; 20] = [
    0xEF, 0xDD, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
/// Handshake: identify the app to the scale (sent after connect).
pub const IDENT: [u8; 20] = [
    0xEF, 0xDD, 0x0B, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30, 0x31, 0x32,
    0x33, 0x34, 0x9A, 0x6D,
];
/// Handshake: configure which notifications the scale sends.
pub const CONFIG: [u8; 14] = [
    0xEF, 0xDD, 0x0C, 0x09, 0x00, 0x01, 0x01, 0x02, 0x02, 0x01, 0x03, 0x04, 0x11, 0x06,
];
/// Handshake: keep-alive heartbeat.
pub const HEARTBEAT: [u8; 7] = [0xEF, 0xDD, 0x00, 0x02, 0x00, 0x02, 0x00];
/// How often the shell should send [`HEARTBEAT`] — the Acaia stops
/// streaming without a periodic keep-alive (Decenza `acaiascale.cpp:264-277`
/// runs the same 3 s cadence for the whole session).
pub const HEARTBEAT_INTERVAL_MS: u64 = 3_000;

/// Command: ask for a status message, which tells the unit, in the form of
/// the Acaia protocol §5.6. decaid sends the same message with 16 zero bytes,
/// 21 in all: one more than fits in a write at the default MTU. Only for a
/// model whose weights don't tell the unit
/// ([`AcaiaDecoder::take_status_request`]).
pub const STATUS_REQUEST: [u8; 6] = [0xEF, 0xDD, 0x06, 0x00, 0x00, 0x00];
/// Most status requests on one link. decaid repeats them without end; a
/// scale that hasn't answered after these is read as grams.
pub const MAX_STATUS_REQUESTS: u8 = 10;

/// Number of metadata bytes in a frame: `EF DD <type> <length> <event_type>`.
/// A whole frame is `METADATA_LEN + length` bytes.
const METADATA_LEN: usize = 5;
/// Minimum bytes needed before a frame's metadata can be read.
const MIN_MESSAGE_LEN: usize = 6;
/// Largest declared payload length accepted. A larger length byte is a
/// corrupt or desynced header: both references resync by two bytes past it
/// rather than wait for (or skip by) a length they have just rejected
/// (Decenza `MAX_ACAIA_PAYLOAD_LEN`, `acaiascale.cpp:420-440`; decaid
/// `_maxPayloadLength`). de1app uses the same 64-byte ceiling.
const MAX_PAYLOAD_LEN: usize = 64;
/// Bytes in a weight body: 24-bit LE value, one unused byte, the decimal
/// exponent, the flags.
const WEIGHT_BODY_LEN: usize = 6;
/// Event 5: the weight body follows the metadata directly.
const EVENT_WEIGHT: u8 = 5;
/// Event 11: a heartbeat reply. Byte 7 selects its body — `5` weight, `7`
/// timer, `8` button — and only a weight body follows at byte 8.
const EVENT_HEARTBEAT: u8 = 11;
/// Payload offset of the unit in a status message, counted from the length
/// byte, on the models that need it (Acaia protocol §§6.5, 7).
const STATUS_UNIT_OFFSET: usize = 2;
/// Trailing checksum bytes of a frame.
const CHECKSUM_LEN: usize = 2;
/// Fewest decimal places of a weight in ounces; grams have fewer (Acaia
/// protocol §6.2).
const MIN_OUNCE_DECIMALS: u8 = 3;
/// Decimal places of an ounce weight on Pyxis and Cinco, whose weight frame
/// doesn't carry the right number (Acaia protocol §6.7).
const PYXIS_OUNCE_DECIMALS: u8 = 4;
/// The weight body's flag for a negative weight. Bit 0 says the weight is
/// still changing, and the others are to be ignored (Acaia protocol §6.2).
const FLAG_NEGATIVE: u8 = 0x02;
/// Grams in an avoirdupois ounce.
const GRAMS_PER_OUNCE: f32 = 28.349_524;
/// Sanity cap on the receive buffer. With [`MAX_PAYLOAD_LEN`] bounding a
/// frame at 69 bytes, a buffer past this is a hostile stream — it is dropped
/// rather than retained unboundedly.
const MAX_BUFFER_LEN: usize = 256;

/// How a model tells the unit of its weights. The scale sends the number it
/// shows, so one set to ounces sends ounces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum UnitSource {
    /// Each weight's decimal places tell it: 3 or more are ounces.
    Decimals,
    /// The last status message tells it (Pyxis, Cinco).
    Status,
    /// A model Crema can't name: ounces only when the last status message and
    /// the decimal places both say so, else grams.
    #[default]
    Both,
}

impl UnitSource {
    /// The rule for an advertised name, by the prefixes of the Acaia open
    /// protocol §7 (decaid f6add06b uses the same ones). The BLE service
    /// doesn't tell the model.
    fn for_name(name: &str) -> Self {
        const DECIMALS: [&str; 10] = [
            "ACAIAL", "LUNAR-", "ACAIAP", "PEARL", "INFOS", "PROCHBT", "ACAIAS", "UMBRA", "COSMO",
            "ACAIAM-O",
        ];
        const STATUS: [&str; 2] = ["PYXIS", "CINCO"];
        let name = name.to_ascii_uppercase();
        if DECIMALS.iter().any(|p| name.starts_with(p)) {
            Self::Decimals
        } else if STATUS.iter().any(|p| name.starts_with(p)) {
            Self::Status
        } else {
            Self::Both
        }
    }
}

/// Stateful decoder for the Acaia framed protocol.
///
/// Feed every notification from the scale's status characteristic to
/// [`push`](Self::push); it returns `Some(grams)` once a complete weight frame
/// has been assembled.
///
/// Each frame is bounded by its declared length: a notification often
/// carries several frames back to back (a weight frame with a settings frame
/// behind it, say), so the decoder consumes exactly one frame at a time and
/// keeps the rest — partial trailing frame included — for the next pass.
/// Clearing the whole buffer after a weight frame, as this decoder used to,
/// dropped whatever followed (Decenza 8cab2f78, `acaiascale.cpp:363-373`;
/// decaid 07fdec67 / 1330cb4f: `_buffer.sublist(frameLength)`).
///
/// Only weight-bearing frames are decoded as weight: event 5, or event 11
/// whose selector byte is 5. Crema's 3 s heartbeat makes the scale answer
/// with event-11 frames constantly, and a timer- or button-bodied one read as
/// weight fed spikes into stop-at-weight (decaid issue #509: a shot stopped
/// on a projected 356 g against a 36.5 g target; `AI_BLE_NOTES.md`
/// "selector 5 = weight, 7 = timer").
///
/// The decoder also tracks the most recently observed battery percentage from
/// `msgType == 8` (settings) frames, on the same channel that carries weight;
/// see [`battery_percent`](Self::battery_percent).
#[derive(Debug, Default)]
pub struct AcaiaDecoder {
    buffer: Vec<u8>,
    battery_percent: Option<u8>,
    /// A weight frame has decoded on this connection — the ident / config
    /// handshake landed, so it is no longer re-sent.
    weight_seen: bool,
    /// How many times the handshake has been re-sent with a heartbeat.
    handshake_resends: u8,
    unit_source: UnitSource,
    /// The last status message said ounces. `false` before the first one.
    status_ounces: bool,
    /// A weight frame has decoded on this link: the handshake is over.
    link_weight_seen: bool,
    /// A status message has told the unit on this link.
    unit_told: bool,
    /// How many times this link has been asked for its status.
    status_requests: u8,
}

/// Most times [`AcaiaDecoder::take_handshake_resend`] grants a re-send before
/// giving up — reaprime retries its handshake up to 10 times
/// (`acaia_scale.dart:224-258`).
pub const MAX_HANDSHAKE_RESENDS: u8 = 10;

impl AcaiaDecoder {
    /// Create an empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty decoder for the scale advertising `name`, which tells how the
    /// model reports its unit.
    #[must_use]
    pub fn for_name(name: &str) -> Self {
        Self {
            unit_source: UnitSource::for_name(name),
            ..Self::default()
        }
    }

    /// The link dropped: the unit may be another one when it is back, so a
    /// status message has to tell it again.
    pub fn link_lost(&mut self) {
        self.buffer.clear();
        self.status_ounces = false;
        self.link_weight_seen = false;
        self.unit_told = false;
        self.status_requests = 0;
    }

    /// The most recently observed battery percentage from a `msgType == 8`
    /// settings frame (`0..=100`), or `None` if no such frame has yet been
    /// seen.
    #[must_use]
    pub fn battery_percent(&self) -> Option<u8> {
        self.battery_percent
    }

    /// Whether the next heartbeat should carry [`IDENT`] + [`CONFIG`] again:
    /// true (and counted) until the first weight frame decodes, at most
    /// [`MAX_HANDSHAKE_RESENDS`] times.
    ///
    /// The handshake used to go once, back-to-back, right after subscribing;
    /// if that ident landed before the scale was ready, or was dropped (gen-1
    /// writes go without response), the scale never streamed. de1app re-sends
    /// the ident every 400 ms until a non-type-7 frame arrives
    /// (`bluetooth.tcl:1050-1056`) and reaprime retries ident + config up to
    /// 10 times until a valid weight (`acaia_scale.dart:224-258`). The
    /// sans-IO core has no timer of its own, so the re-send rides the
    /// shell-scheduled heartbeat ([`HEARTBEAT_INTERVAL_MS`]) — cohort review
    /// 2026-10-25, scales appendix F-04.
    pub fn take_handshake_resend(&mut self) -> bool {
        if self.weight_seen || self.handshake_resends >= MAX_HANDSHAKE_RESENDS {
            return false;
        }
        self.handshake_resends += 1;
        true
    }

    /// Whether the next heartbeat should carry [`STATUS_REQUEST`]: true (and
    /// counted) from the link's first weight until a status message tells the
    /// unit, at most [`MAX_STATUS_REQUESTS`] times. Never for a model whose
    /// decimal places tell it.
    ///
    /// decaid asks at the same points (`acaia_scale.dart:312-314` once a
    /// weight has come, `:418-423` after each 3 s heartbeat), without the
    /// limit. Weights are read as grams meanwhile, never held back.
    pub fn take_status_request(&mut self) -> bool {
        if self.unit_source == UnitSource::Decimals
            || !self.link_weight_seen
            || self.unit_told
            || self.status_requests >= MAX_STATUS_REQUESTS
        {
            return false;
        }
        self.status_requests += 1;
        true
    }

    /// Feed one BLE notification. Returns `Some(grams)` when a complete weight
    /// frame has been decoded — the last one, if the notification completed
    /// several — otherwise `None` (more data may be needed).
    ///
    /// As a side-effect, a `msgType == 8` settings frame updates
    /// [`battery_percent`](Self::battery_percent).
    pub fn push(&mut self, data: &[u8]) -> Option<f32> {
        self.buffer.extend_from_slice(data);
        // A buffer past the sanity cap is a hostile or desynced stream that
        // will never assemble a frame — drop the stale partial buffer.
        if self.buffer.len() > MAX_BUFFER_LEN {
            self.buffer.clear();
            return None;
        }
        let mut weight = None;
        loop {
            let Some(start) = self.buffer.windows(2).position(|w| w == [0xEF, 0xDD]) else {
                // No header in flight. A lone trailing 0xEF may be the first
                // half of an EF DD header split at the notification boundary
                // — keep it so the next frame isn't dropped (review #32).
                if self.buffer.last() == Some(&0xEF) {
                    let keep_from = self.buffer.len() - 1;
                    self.buffer.drain(..keep_from);
                } else {
                    self.buffer.clear();
                }
                return weight;
            };
            self.buffer.drain(..start);
            if self.buffer.len() < MIN_MESSAGE_LEN {
                return weight;
            }
            let length = usize::from(self.buffer[3]);
            if length > MAX_PAYLOAD_LEN {
                // Resync past this header, not by the rejected length.
                self.buffer.drain(..2);
                continue;
            }
            let frame_len = METADATA_LEN + length;
            if self.buffer.len() < frame_len {
                // Frame not fully buffered yet — wait for the next notification.
                return weight;
            }
            let frame: Vec<u8> = self.buffer.drain(..frame_len).collect();
            if let Some(grams) = self.decode_frame(&frame) {
                self.weight_seen = true;
                self.link_weight_seen = true;
                weight = Some(grams);
            }
        }
    }

    /// Decode one complete frame. Every read is bounded by `frame`, never by
    /// the buffer behind it: a frame whose length byte is too short for the
    /// body it claims must not borrow its neighbour's bytes as weight.
    fn decode_frame(&mut self, frame: &[u8]) -> Option<f32> {
        let msg_type = frame[2];
        let event_type = frame[4];
        match msg_type {
            12 if event_type == EVENT_WEIGHT => self.decode_weight(frame, METADATA_LEN),
            12 if event_type == EVENT_HEARTBEAT && frame.get(7) == Some(&EVENT_WEIGHT) => {
                self.decode_weight(frame, METADATA_LEN + 3)
            }
            8 => {
                // Settings frame: byte 4 is the battery, the top bit a
                // charging flag (Decenza `acaiascale.cpp:466-497` after
                // #1670, decaid `_processFrame`, pyacaia `payload[1] & 0x7F`
                // all read byte 4). A value above 100 means the byte isn't a
                // battery on this model — ignored, as both references do.
                let battery = frame[4] & 0x7F;
                if battery <= 100 {
                    self.battery_percent = Some(battery);
                }
                // A short status carries no unit; don't read its checksum.
                let payload = &frame[3..frame.len().saturating_sub(CHECKSUM_LEN).max(3)];
                if let Some(unit) = payload.get(STATUS_UNIT_OFFSET) {
                    // `01` and `05` are ounces, anything else grams (§6.5).
                    self.status_ounces = matches!(unit & 0x7F, 1 | 5);
                    self.unit_told = true;
                }
                None
            }
            _ => None,
        }
    }

    /// Decode the weight body at `offset` within one `frame` into grams.
    /// Returns `None` if the frame ends before the six-byte body does
    /// (mirroring the references, which silently ignore it).
    fn decode_weight(&self, frame: &[u8], offset: usize) -> Option<f32> {
        let body = frame.get(offset..offset + WEIGHT_BODY_LEN)?;
        // Weight is a little-endian 24-bit value; byte 4 is the decimal exponent.
        let value = (u32::from(body[2]) << 16) | (u32::from(body[1]) << 8) | u32::from(body[0]);
        let mut decimals = body[4];
        // Real frames carry exponent 1..=4, and 5 for ounces on a model whose
        // decimals tell the unit (Acaia protocol §6.2). Exponent 0 would read
        // 10x heavy and a large one near zero — one bad sample into
        // stop-at-weight (cohort review 2026-10-25, scales appendix F-09).
        let max = if self.unit_source == UnitSource::Decimals {
            5
        } else {
            4
        };
        if !(1..=max).contains(&decimals) {
            return None;
        }
        let ounces = match self.unit_source {
            UnitSource::Decimals => decimals >= MIN_OUNCE_DECIMALS,
            UnitSource::Status => self.status_ounces,
            UnitSource::Both => self.status_ounces && decimals >= MIN_OUNCE_DECIMALS,
        };
        if ounces && self.unit_source == UnitSource::Status {
            decimals = PYXIS_OUNCE_DECIMALS;
        }
        let mut grams = value as f32 / 10f32.powi(i32::from(decimals));
        if ounces {
            grams *= GRAMS_PER_OUNCE;
        }
        let negative = body[5] & FLAG_NEGATIVE != 0;
        Some(if negative { -grams } else { grams })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A complete event-type-5 weight frame: value 180, unit 1 -> 18.0 g.
    /// Layout: `EF DD <type=12> <length=6> <event=5>` + 6 payload bytes.
    fn weight_frame(value_lsb: u8, sign: u8) -> [u8; 11] {
        [0xEF, 0xDD, 12, 6, 5, value_lsb, 0, 0, 0, 1, sign]
    }

    #[test]
    fn decodes_a_complete_weight_frame() {
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.push(&weight_frame(180, 0)), Some(18.0));
    }

    /// F-09: an exponent outside 1..=4 is a malformed frame, not a weight.
    #[test]
    fn rejects_an_out_of_range_exponent() {
        for unit in [0u8, 5, 9, 0xFF] {
            let mut frame = weight_frame(180, 0);
            frame[9] = unit;
            assert_eq!(AcaiaDecoder::new().push(&frame), None, "unit {unit}");
        }
        let mut frame = weight_frame(180, 0);
        frame[9] = 2;
        assert_eq!(AcaiaDecoder::new().push(&frame), Some(1.8));
    }

    /// F-04: the handshake re-send is granted until a weight decodes, at
    /// most ten times.
    #[test]
    fn handshake_resend_stops_at_the_first_weight_or_after_ten() {
        let mut d = AcaiaDecoder::new();
        assert!(d.take_handshake_resend());
        assert!(d.take_handshake_resend());
        assert_eq!(d.push(&weight_frame(180, 0)), Some(18.0));
        assert!(!d.take_handshake_resend());

        let mut d = AcaiaDecoder::new();
        assert_eq!((0..20).filter(|_| d.take_handshake_resend()).count(), 10);
    }

    #[test]
    fn decodes_a_negative_weight() {
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.push(&weight_frame(180, 2)), Some(-18.0));
    }

    /// The examples of the Acaia protocol §6.2. The reserved bits are set in
    /// every one of them.
    #[test]
    fn only_bit_1_of_the_flags_is_the_sign() {
        for (item, grams) in [
            ([0x1A, 0, 0, 0, 1, 0x0C], 2.6),
            ([0x1B, 0, 0, 0, 1, 0x0D], 2.7),
            ([0x01, 0, 0, 0, 1, 0x0E], -0.1),
            ([0xEF, 0x04, 0, 0, 1, 0x0D], 126.3),
        ] {
            let mut frame = vec![0xEF, 0xDD, 12, 6, 5];
            frame.extend(item);
            assert_eq!(AcaiaDecoder::new().push(&frame), Some(grams), "{item:02X?}");
        }
    }

    #[test]
    fn reassembles_a_frame_split_across_notifications() {
        let frame = weight_frame(180, 0);
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.push(&frame[..4]), None); // partial — need more
        assert_eq!(d.push(&frame[4..]), Some(18.0)); // completed
    }

    #[test]
    fn a_header_split_after_an_unknown_message_is_not_dropped() {
        // Review #32: an unknown message followed by the next frame's
        // header splitting exactly at the notification boundary (…EF | DD…)
        // used to lose the trailing 0xEF — and with it the weight frame.
        let mut d = AcaiaDecoder::new();
        // A complete unknown-type message (msgType 5) then a lone 0xEF.
        let mut first = vec![0xEF, 0xDD, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        first.push(0xEF);
        assert_eq!(d.push(&first), None);
        // The rest of a real weight frame follows in the next notification.
        let frame = weight_frame(180, 0);
        assert_eq!(d.push(&frame[1..]), Some(18.0));
    }

    #[test]
    fn ignores_a_buffer_with_no_header() {
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.push(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06]), None);
    }

    #[test]
    fn decodes_a_battery_notification() {
        // Reaprime parses `msgType == 8` battery notifications and stores
        // byte `[4]` as the battery percentage (`acaia_scale.dart:355-357`).
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.battery_percent(), None);
        // EF DD <type=8> <length=1> <battery=78> <payload byte>
        assert_eq!(d.push(&[0xEF, 0xDD, 8, 1, 78, 0]), None);
        assert_eq!(d.battery_percent(), Some(78));
    }

    #[test]
    fn battery_notification_does_not_block_a_following_weight_frame() {
        // The decoder must consume the battery message in place and then keep
        // scanning the remainder for a weight frame.
        let mut d = AcaiaDecoder::new();
        // A 6-byte battery frame (metadata + 1 payload byte) followed by an
        // 11-byte weight frame. The decoder consumes the battery message and
        // re-scans the remainder for weight.
        let battery = [0xEF, 0xDD, 8, 1, 91, 0];
        let weight = weight_frame(180, 0);
        let mut combined = Vec::new();
        combined.extend_from_slice(&battery);
        combined.extend_from_slice(&weight);
        assert_eq!(d.push(&combined), Some(18.0));
        assert_eq!(d.battery_percent(), Some(91));
    }

    /// decaid's captured weight frame (`acaia_scale_test.dart`
    /// `_realWeightFrame`): event 5, 0x06DF = 1759, exponent 1 → 175.9 g.
    const REAL_WEIGHT_FRAME: [u8; 17] = [
        0xEF, 0xDD, 0x0C, 0x0C, 0x05, 0xDF, 0x06, 0x00, 0x00, 0x01, 0x00, 0x07, 0x00, 0x00, 0x02,
        0xF3, 0x0D,
    ];
    /// decaid's captured settings frame (`_realSettingsFrame`): battery
    /// 0x5D = 93 %.
    const REAL_SETTINGS_FRAME: [u8; 14] = [
        0xEF, 0xDD, 0x08, 0x09, 0x5D, 0x02, 0x02, 0x01, 0x00, 0x01, 0x01, 0x00, 0x0D, 0x60,
    ];
    const WEIGHT_BODY: [u8; 6] = [0xDF, 0x06, 0x00, 0x00, 0x01, 0x00];

    /// decaid's `_frame` builder: `EF DD <cmd> <len> <payload> <even> <odd>`.
    fn frame(command: u8, payload: &[u8]) -> Vec<u8> {
        let mut body = vec![u8::try_from(payload.len() + 1).unwrap()];
        body.extend_from_slice(payload);
        let (mut even, mut odd) = (0u8, 0u8);
        for (i, b) in body.iter().enumerate() {
            if i % 2 == 0 {
                even = even.wrapping_add(*b);
            } else {
                odd = odd.wrapping_add(*b);
            }
        }
        let mut out = vec![0xEF, 0xDD, command];
        out.extend(body);
        out.extend([even, odd]);
        out
    }

    fn event_frame(event: u8, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![event];
        p.extend_from_slice(payload);
        frame(0x0C, &p)
    }

    fn heartbeat_weight_frame() -> Vec<u8> {
        let mut p = vec![0, 0, 5];
        p.extend_from_slice(&WEIGHT_BODY);
        event_frame(11, &p)
    }

    fn heartbeat_timer_frame() -> Vec<u8> {
        event_frame(11, &[0, 0, 7, 0x01, 0x1E, 0x05])
    }

    fn heartbeat_button_frame() -> Vec<u8> {
        event_frame(11, &[0, 0, 8, 0])
    }

    #[test]
    fn decodes_captured_weight_and_settings_frames() {
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.push(&REAL_WEIGHT_FRAME), Some(175.9));
        assert_eq!(d.push(&REAL_SETTINGS_FRAME), None);
        assert_eq!(d.battery_percent(), Some(93));
    }

    #[test]
    fn heartbeat_frames_yield_weight_only_for_selector_5() {
        let mut d = AcaiaDecoder::new();
        assert_eq!(d.push(&heartbeat_weight_frame()), Some(175.9));
        // A timer body (01 1E 05 …) used to decode as weight — the spike
        // decaid #509 stopped a shot on. A button body is not weight either.
        assert_eq!(d.push(&heartbeat_timer_frame()), None);
        assert_eq!(d.push(&heartbeat_button_frame()), None);
        assert!(d.buffer.is_empty());
    }

    #[test]
    fn coalesced_frames_are_each_decoded_and_nothing_is_dropped() {
        // weight | timer | settings | weight in one notification, then a
        // partial weight frame split across the next two.
        let mut d = AcaiaDecoder::new();
        let second = {
            let mut p = vec![5];
            p.extend_from_slice(&[0xA4, 0x01, 0x00, 0x00, 0x01, 0x00]);
            frame(0x0C, &p)
        };
        let mut combined = REAL_WEIGHT_FRAME.to_vec();
        combined.extend(heartbeat_timer_frame());
        combined.extend(frame(0x08, &[61, 0]));
        combined.extend(&second);
        // The last weight in the notification wins; the timer frame between
        // them contributes nothing.
        assert_eq!(d.push(&combined), Some(42.0));
        assert_eq!(d.battery_percent(), Some(61));
        assert!(d.buffer.is_empty());
        // A weight frame followed by the first half of the next: the first
        // decodes, the tail is kept and completed by the next notification.
        let mut split = REAL_WEIGHT_FRAME.to_vec();
        split.extend(&second[..7]);
        assert_eq!(d.push(&split), Some(175.9));
        assert_eq!(d.push(&second[7..]), Some(42.0));
    }

    #[test]
    fn a_frame_too_short_for_its_body_does_not_read_its_neighbour() {
        // decaid "rejected frames": a weight event whose declared length
        // ends inside the body. Followed by a real frame whose bytes must
        // not be borrowed as weight.
        let mut d = AcaiaDecoder::new();
        let mut stream = vec![0xEF, 0xDD, 0x0C, 0x02, 0x05, 0xAA, 0xBB];
        stream.extend(heartbeat_timer_frame());
        assert_eq!(d.push(&stream), None);
        // And the stream is still in step: a good frame decodes next.
        assert_eq!(d.push(&REAL_WEIGHT_FRAME), Some(175.9));
    }

    #[test]
    fn an_oversized_length_resyncs_by_two_bytes() {
        // A corrupt length byte (> 64) must not park the buffer or skip a
        // real frame that starts inside the bogus "payload".
        let mut d = AcaiaDecoder::new();
        let mut stream = vec![0xEF, 0xDD, 0x0C, 0xFF, 0x05, 0x00];
        stream.extend(REAL_WEIGHT_FRAME);
        assert_eq!(d.push(&stream), Some(175.9));
    }

    #[test]
    fn an_out_of_range_battery_byte_is_ignored() {
        let mut d = AcaiaDecoder::new();
        d.push(&frame(0x08, &[0x5D, 0]));
        assert_eq!(d.battery_percent(), Some(93));
        // 0x80 is the charging bit: 0xDD & 0x7F = 93 again.
        d.push(&frame(0x08, &[0xDD, 0]));
        assert_eq!(d.battery_percent(), Some(93));
        // 0x7F = 127: not a battery byte, keep the last good value.
        d.push(&frame(0x08, &[0x7F, 0]));
        assert_eq!(d.battery_percent(), Some(93));
    }

    #[test]
    fn a_hostile_oversized_stream_is_dropped_not_retained() {
        let mut d = AcaiaDecoder::new();
        // A header followed by a length claiming far more than will ever
        // arrive keeps the decoder waiting; a hostile peer then floods bytes.
        // The buffer must not grow without bound — it is cleared past the cap.
        d.push(&[0xEF, 0xDD, 12, 0xFF, 5]); // Weight metadata, length 255
        for _ in 0..20 {
            assert_eq!(d.push(&[0u8; 64]), None);
        }
        assert!(d.buffer.len() <= MAX_BUFFER_LEN);
        // After the drop the decoder still works for a fresh, valid frame.
        assert_eq!(d.push(&weight_frame(180, 0)), Some(18.0));
    }

    /// A weight event (the Acaia protocol's data layout) with `decimals`.
    fn weight(value: u32, decimals: u8) -> Vec<u8> {
        let v = value.to_le_bytes();
        event_frame(5, &[v[0], v[1], v[2], v[3], decimals, 0])
    }

    /// A status message with `unit` at offset 2, as Lunar, Pearl and Pyxis
    /// send it.
    fn status(unit: u8) -> Vec<u8> {
        frame(0x08, &[0x5A, unit])
    }

    fn assert_grams(got: Option<f32>, want: f32) {
        let got = got.expect("a weight");
        assert!((got - want).abs() < 0.02, "{got} g, not {want} g");
    }

    #[test]
    fn a_lunar_or_pearl_tells_ounces_by_its_decimals() {
        for name in [
            "LUNAR-0001",
            "ACAIAL10001",
            "PEARLS-0001",
            "Pearl-0001",
            "PROCHBT001",
            "ACAIAP0001",
            "ACAIAS-P01",
            "ACAIAM-O01",
        ] {
            let mut d = AcaiaDecoder::for_name(name);
            // The Pearl's 0.005 oz steps carry three decimals (decaid's notes
            // from a real one): 1.270 oz.
            assert_grams(d.push(&weight(1270, 3)), 36.0);
            assert_grams(d.push(&weight(12_699, 4)), 36.0);
            assert_grams(d.push(&weight(126_986, 5)), 36.0);
            // Switching the unit leaves no step, whatever the status says.
            assert_grams(d.push(&weight(360, 1)), 36.0);
            assert_eq!(d.push(&status(5)), None);
            assert_grams(d.push(&weight(3600, 2)), 36.0);
            assert_grams(d.push(&weight(1270, 3)), 36.0);
        }
    }

    #[test]
    fn an_ounce_weight_in_a_heartbeat_reply_and_a_negative_one_convert() {
        let mut d = AcaiaDecoder::for_name("LUNAR-0001");
        let mut p = vec![0, 0, 5];
        p.extend([0xF6, 0x04, 0, 0, 3, 2]);
        assert_grams(d.push(&event_frame(11, &p)), -36.0);
    }

    /// The protocol's §6.7 examples: value 1234 is 12.34 g, and 0.1234 oz
    /// once the status says ounces, whatever decimals the frame carries.
    #[test]
    fn a_pyxis_tells_ounces_by_its_status() {
        let mut d = AcaiaDecoder::for_name("PYXIS-0001");
        // Before a status: grams, as the frame has it.
        assert_grams(d.push(&weight(1234, 2)), 12.34);
        d.push(&status(5));
        for decimals in [1, 2, 4] {
            assert_grams(d.push(&weight(1234, decimals)), 0.1234 * 28.349_524);
        }
        d.push(&status(2));
        assert_grams(d.push(&weight(1234, 2)), 12.34);
    }

    #[test]
    fn a_new_link_has_to_tell_the_unit_again() {
        let mut d = AcaiaDecoder::for_name("PYXIS-0001");
        d.push(&status(5));
        assert_grams(d.push(&weight(12_699, 4)), 36.0);
        d.link_lost();
        assert_grams(d.push(&weight(3600, 2)), 36.0);
    }

    #[test]
    fn an_unnamed_acaia_reads_as_before_unless_both_signs_say_ounces() {
        for name in ["", "ACAIA-X", "Some Scale"] {
            let mut d = AcaiaDecoder::for_name(name);
            assert_eq!(d.push(&weight(1270, 3)), Some(1.27), "no status");
            d.push(&status(5));
            assert_eq!(d.push(&weight(360, 1)), Some(36.0), "gram decimals");
            assert_grams(d.push(&weight(1270, 3)), 36.0);
            // decaid's captured settings frame says grams.
            d.push(&REAL_SETTINGS_FRAME);
            assert_eq!(d.push(&REAL_WEIGHT_FRAME), Some(175.9));
            assert_eq!(d.push(&weight(1270, 3)), Some(1.27));
        }
    }

    #[test]
    fn a_status_too_short_for_a_unit_changes_nothing() {
        let mut d = AcaiaDecoder::for_name("PYXIS-0001");
        d.push(&status(5));
        // Battery only: the byte at the unit's place is the checksum.
        assert_eq!(d.push(&[0xEF, 0xDD, 0x08, 0x02, 0x5A, 0x02, 0x5A]), None);
        assert_grams(d.push(&weight(12_699, 4)), 36.0);
        d.push(&status(2));
        assert_eq!(d.push(&[0xEF, 0xDD, 0x08, 0x02, 0x5A, 0x05, 0x5A]), None);
        assert_grams(d.push(&weight(3600, 2)), 36.0);
    }

    /// Acaia protocol §5.6: the payload is one zero byte. Two checksum bytes
    /// follow, as in every frame.
    #[test]
    fn the_status_request_is_acaias() {
        assert_eq!(STATUS_REQUEST, [0xEF, 0xDD, 0x06, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn only_a_model_that_needs_its_status_is_asked() {
        let asked = |name: &str| {
            let mut d = AcaiaDecoder::for_name(name);
            d.push(&weight_frame(180, 0));
            d.take_status_request()
        };
        for name in ["PYXIS-1", "pyxis", "CINCO-1", "ACAIA-1", "PROCH-1", ""] {
            assert!(asked(name), "{name}");
        }
        for name in [
            "LUNAR-1",
            "ACAIAL1",
            "PEARLS-1",
            "ACAIAP1",
            "PROCHBT001",
            "INFOS-1",
            "ACAIAS-P1",
            "ACAIAS-1",
            "UMBRA-1",
            "COSMO-1",
            "ACAIAM-O1",
        ] {
            assert!(!asked(name), "{name}");
        }
    }

    #[test]
    fn the_status_is_asked_after_the_first_weight_until_it_comes() {
        let mut d = AcaiaDecoder::for_name("PYXIS-1");
        assert!(!d.take_status_request(), "the handshake isn't over");
        assert_eq!(d.push(&weight_frame(180, 0)), Some(18.0));
        assert!(d.take_status_request());
        // Not held back while it waits.
        assert_eq!(d.push(&weight_frame(181, 0)), Some(18.1));
        assert!(d.take_status_request());
        // A status with the battery only doesn't tell the unit.
        d.push(&frame(8, &[90]));
        assert!(d.take_status_request());
        d.push(&frame(8, &[90, 5]));
        assert!(!d.take_status_request());
        // The answer was ounces: 1.2700 oz, whatever its frame says.
        let grams = d.push(&frame(12, &[5, 0x9C, 0x31, 0, 0, 2, 0])).unwrap();
        assert!((grams - 36.0).abs() < 0.01, "{grams}");
    }

    #[test]
    fn a_scale_that_never_answers_is_asked_ten_times_a_link_and_stays_in_grams() {
        let mut d = AcaiaDecoder::for_name("PYXIS-1");
        for link in 0..2 {
            assert!(!d.take_status_request(), "link {link}: no weight yet");
            d.push(&weight_frame(180, 0));
            assert_eq!((0..50).filter(|_| d.take_status_request()).count(), 10);
            assert_eq!(d.push(&weight_frame(180, 0)), Some(18.0));
            d.link_lost();
        }
    }
}
