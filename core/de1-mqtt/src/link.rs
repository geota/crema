//! What both shells' MQTT links keep to (#652: one copy, here): the limits
//! the client asks for, the keep-alive and connect timeout, how often a
//! running link checks which DE1 is connected, the retry back-off, and the
//! words for a command a shell turns away itself.
//!
//! # One publisher per DE1
//!
//! Two devices with MQTT on may share a DE1, which takes one connection at a
//! time. The broker lets one of them publish (#1351): both use
//! [`mqtt_client_id`], and a broker keeps one session per client id, so the
//! device that connects to the DE1 takes the session over from the one that
//! lost it. That one stays off the broker until it has the DE1 again
//! ([`mqtt_after_drop`]).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::{MAX_PAYLOAD, PASSWORD_CHARS, check_machine_id};

/// MQTT 5 Maximum Packet Size the client asks for: the broker drops a
/// bigger message rather than send it. Commands are tiny.
pub const MAX_PACKET: u32 = 4096;
/// Keep-alive (s): a dead link shows within about a minute and a half.
pub const KEEP_ALIVE_S: u32 = 30;
/// How long a connect may take (s), the TCP or WebSocket open and the CONNACK each.
pub const CONNECT_TIMEOUT_S: u32 = 10;
/// How often a running link checks which DE1 is connected (ms).
pub const ID_POLL_MS: u32 = 3_000;
/// The first wait before connecting again (s); it doubles with each failed try.
pub const FIRST_RETRY_S: u32 = 2;
/// The longest wait before connecting again (s).
pub const MAX_RETRY_S: u32 = 60;
/// How long a session must last (s) before a drop starts the waits over at
/// [`FIRST_RETRY_S`]: a broker that keeps dropping Crema isn't asked every 2 s.
pub const STABLE_SESSION_S: u32 = 60;
/// The refusal when commands went off, or the link a command came on
/// ended, before the command ran.
pub const COMMANDS_OFF: &str = "Commands are off in Crema";
/// The refusal when the DE1 is too busy for a sleep.
pub const BUSY: &str = "Not while the DE1 is busy";
/// MQTT 5's reason for a DISCONNECT when another client connected with this
/// one's id.
pub const SESSION_TAKEN_OVER: u8 = 0x8E;
/// The status of a link that waits after a takeover.
pub const ANOTHER_PUBLISHES: &str = "Another Crema publishes this DE1";
/// How to publish from this device again.
pub const ANOTHER_PUBLISHES_HINT: &str = "Connect this device to the DE1 to publish from here.";

/// [`mqtt_link_constants`]' answer.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttLinkConstants {
    /// The longest command payload the core reads ([`MAX_PAYLOAD`]): a
    /// shell passes at most one byte more, and longer is refused unread.
    pub max_payload: u32,
    /// [`MAX_PACKET`].
    pub max_packet: u32,
    /// [`KEEP_ALIVE_S`].
    pub keep_alive_s: u32,
    /// [`CONNECT_TIMEOUT_S`].
    pub connect_timeout_s: u32,
    /// [`ID_POLL_MS`].
    pub id_poll_ms: u32,
    /// [`STABLE_SESSION_S`].
    pub stable_session_s: u32,
    /// Random bytes a shell draws for a password Crema makes ([`PASSWORD_CHARS`]).
    pub password_bytes: u32,
    /// [`COMMANDS_OFF`].
    pub commands_off: String,
    /// [`BUSY`].
    pub busy: String,
    /// [`ANOTHER_PUBLISHES`].
    pub another_publishes: String,
    /// [`ANOTHER_PUBLISHES_HINT`].
    pub another_publishes_hint: String,
}

/// The constants above, for the shells.
#[must_use]
pub fn mqtt_link_constants() -> MqttLinkConstants {
    MqttLinkConstants {
        max_payload: u32::try_from(MAX_PAYLOAD).unwrap_or(u32::MAX),
        max_packet: MAX_PACKET,
        keep_alive_s: KEEP_ALIVE_S,
        connect_timeout_s: CONNECT_TIMEOUT_S,
        id_poll_ms: ID_POLL_MS,
        stable_session_s: STABLE_SESSION_S,
        password_bytes: u32::try_from(PASSWORD_CHARS).unwrap_or(u32::MAX),
        commands_off: COMMANDS_OFF.to_owned(),
        busy: BUSY.to_owned(),
        another_publishes: ANOTHER_PUBLISHES.to_owned(),
        another_publishes_hint: ANOTHER_PUBLISHES_HINT.to_owned(),
    }
}

/// The wait before the next connect after `attempt` failed tries in a row
/// (0: the first retry), seconds: [`FIRST_RETRY_S`], doubling, at most
/// [`MAX_RETRY_S`].
#[must_use]
pub fn mqtt_retry_delay_s(attempt: u32) -> u32 {
    FIRST_RETRY_S
        .saturating_mul(1 << attempt.min(10))
        .min(MAX_RETRY_S)
}

/// The client id every Crema connects with for this DE1. One for all of them,
/// so the broker holds a single session: the newest one's (see the module
/// docs). A reconnect also takes over this device's own half-open session,
/// instead of leaving it to publish "offline" later.
///
/// # Errors
///
/// When the machine id isn't valid.
pub fn mqtt_client_id(machine_id: &str) -> Result<String, String> {
    check_machine_id(machine_id)?;
    Ok(format!("crema-{machine_id}"))
}

/// What a link whose session dropped does next: the wait before it connects
/// again (s), as [`mqtt_retry_delay_s`], or `None` to stay off the broker until
/// this device has the DE1.
///
/// `reason` is the reason code of the broker's DISCONNECT, if it sent one.
/// `has_de1`: this device is connected to the DE1 the topics name. Only a
/// session taken over from a device without it waits, so a lone device comes
/// back after any drop, as ever.
#[must_use]
pub fn mqtt_after_drop(reason: Option<u8>, has_de1: bool, attempt: u32) -> Option<u32> {
    (has_de1 || reason != Some(SESSION_TAKEN_OVER)).then(|| mqtt_retry_delay_s(attempt))
}
