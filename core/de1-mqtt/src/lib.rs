//! # de1-mqtt
//!
//! Sans-IO MQTT for Crema (`planning/specs/mqtt-home-assistant.md`): what to
//! publish on the plain topics and when, Home Assistant discovery, and the
//! commands Crema takes from a broker. The shells own the connection and
//! the credentials; the core never sees them.
//!
//! - [`mqtt_publications`]: the `…/state`, `…/live`, `…/shot` and
//!   `…/event` messages, diffed against the last call and throttled.
//! - [`mqtt_online`] and [`mqtt_will`]: `…/availability`.
//! - [`ha_discovery`] and [`ha_discovery_removal`]: Home Assistant's
//!   configs, with entity ids the community card reads.
//! - [`mqtt_subscriptions`] and [`parse_mqtt_command`]: power, a
//!   pinned profile and arming a pinned recipe, off until the user turns commands on (B5).
//! - [`format_broker_password`]: the password Crema makes (B4).
//! - [`mqtt_broker_carry`]: what another broker keeps of the password and the
//!   commands switch.
//! - [`mqtt_link_constants`] and [`mqtt_retry_delay_s`]: the limits,
//!   timings and refusals both shells' links keep to.
//! - [`mqtt_client_id`] and [`mqtt_after_drop`]: one publisher per DE1.
//!
//! Each has a `_json` twin for the FFI and wasm bridges.

mod broker;
mod command;
mod discovery;
mod link;
mod password;
mod publish;
mod settings;

pub use broker::{MqttBrokerAddress, MqttBrokerCarry, MqttBrokerChange, mqtt_broker_carry};
pub use command::{
    MAX_PAYLOAD, MqttCommand, MqttInbound, mqtt_command_refused, mqtt_subscriptions,
    parse_mqtt_command,
};
pub use discovery::{
    MAX_SELECT_OPTIONS, MqttMachine, MqttMenus, MqttPinned, ha_discovery, ha_discovery_removal,
    ha_status_topic,
};
pub use link::{
    ANOTHER_PUBLISHES, ANOTHER_PUBLISHES_HINT, BUSY, COMMANDS_OFF, CONNECT_TIMEOUT_S,
    FIRST_RETRY_S, ID_POLL_MS, KEEP_ALIVE_S, MAX_PACKET, MAX_RETRY_S, MqttLinkConstants,
    SESSION_TAKEN_OVER, mqtt_after_drop, mqtt_client_id, mqtt_link_constants, mqtt_retry_delay_s,
};
pub use password::{
    PASSWORD_ALPHABET, PASSWORD_CHARS, USERNAME_ANDROID, USERNAME_WEB, format_broker_password,
};
pub use publish::{
    LIVE_EVERY_MS, MqttCompletedShot, MqttInputs, MqttLastShot, MqttLiveSample, MqttMemory,
    MqttPublished, MqttReadiness, Publication, STATE_EVERY_MS, mqtt_online, mqtt_publications,
    mqtt_will, state_payload,
};
pub use settings::{MqttSettings, check_machine_id, machine_id, topic};

mod json;
pub use json::*;

#[cfg(test)]
mod tests;
