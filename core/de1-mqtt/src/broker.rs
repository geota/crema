//! What a change of broker carries over: the password and the commands
//! switch were given to one broker, so another starts without them. The
//! core sees the address only, never the password.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Where a broker is.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttBrokerAddress {
    pub host: String,
    pub port: u32,
    /// Whether the connection is encrypted.
    pub tls: bool,
    /// The WebSocket path, on web.
    pub path: Option<String>,
}

/// [`mqtt_broker_carry`]'s request: the broker and sign-in before and after.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttBrokerChange {
    /// The broker confirmed before; `None` with none.
    pub from: Option<MqttBrokerAddress>,
    pub to: MqttBrokerAddress,
    /// Whether Crema signed in (with a password) before.
    pub signed_in: bool,
    /// Whether it signs in now.
    pub signs_in: bool,
}

/// What the new broker keeps from the old one.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttBrokerCarry {
    /// The kept password may go to it; else it is typed again, or a new one made.
    pub password: bool,
    /// The commands switch stays as it is; else it goes off.
    pub commands: bool,
}

/// What `change` carries over. The password stays with its host and path: at
/// the same port with the same encryption, or moving from plain to TLS. Commands stay
/// with that broker too, unless Crema stops signing in to it.
#[must_use]
pub fn mqtt_broker_carry(change: &MqttBrokerChange) -> MqttBrokerCarry {
    let to = &change.to;
    let password = change.from.as_ref().is_some_and(|from| {
        let same_host = from.host.trim().eq_ignore_ascii_case(to.host.trim());
        // Another path is another broker behind the same proxy, encrypted or not.
        let same_path = from.path == to.path;
        let same_port = (from.port, from.tls) == (to.port, to.tls);
        same_host && same_path && (same_port || (!from.tls && to.tls))
    });
    MqttBrokerCarry {
        password,
        commands: password && (change.signs_in || !change.signed_in),
    }
}
