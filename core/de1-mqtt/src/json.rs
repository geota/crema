//! JSON twins of the crate's functions, for the FFI and wasm bridges: a
//! camelCase request in, the answer as JSON out, a line of text on error.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use typeshare::typeshare;

use crate::{
    MqttBrokerChange, MqttInputs, MqttMachine, MqttMemory, MqttPinnedProfile, MqttSettings,
    ha_discovery, ha_discovery_removal, machine_id, mqtt_broker_carry, mqtt_command_refused,
    mqtt_link_constants, mqtt_online, mqtt_publications, mqtt_subscriptions, mqtt_will,
    parse_mqtt_command,
};

fn read<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

fn write<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// The settings and the machine they publish for.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttTarget {
    pub settings: MqttSettings,
    pub machine_id: String,
}

/// [`mqtt_publications_json`]'s request.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttPublicationsRequest {
    pub settings: MqttSettings,
    pub machine_id: String,
    /// The last answer's memory; the default after a (re)connect.
    #[serde(default)]
    pub memory: MqttMemory,
    pub inputs: MqttInputs,
}

/// [`ha_discovery_json`]'s request.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttDiscoveryRequest {
    pub settings: MqttSettings,
    pub machine_id: String,
    pub machine: MqttMachine,
    pub pinned: Vec<MqttPinnedProfile>,
}

/// [`parse_mqtt_command_json`]'s request.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttCommandRequest {
    pub settings: MqttSettings,
    pub machine_id: String,
    pub inputs: MqttInputs,
    pub pinned: Vec<MqttPinnedProfile>,
    pub topic: String,
    /// The message's bytes as received, undecoded: the core alone decodes
    /// them, strictly. A shell passes at most the first `MAX_PAYLOAD + 1`
    /// bytes, so a longer message is refused without the bridge reading
    /// it all.
    pub payload: Vec<u8>,
    /// The broker flagged it retained.
    pub retained: bool,
}

/// A command the shell refused after [`parse_mqtt_command`] let it through.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttRefusalRequest {
    pub settings: MqttSettings,
    pub machine_id: String,
    pub topic: String,
    pub reason: String,
}

/// [`mqtt_machine_id_json`]'s request.
#[typeshare]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MqttMachineIdRequest {
    pub serial: Option<String>,
    pub ble_address: Option<String>,
}

/// Whether the settings are valid: `null`, or the reason as the error.
///
/// # Errors
///
/// Malformed JSON, or the settings' first problem.
pub fn mqtt_settings_check_json(settings_json: &str) -> Result<String, String> {
    read::<MqttSettings>(settings_json)?.check()?;
    Ok("null".into())
}

/// [`machine_id`]: a JSON string, or `null` with neither a serial nor an
/// address.
///
/// # Errors
///
/// Malformed JSON.
pub fn mqtt_machine_id_json(request_json: &str) -> Result<String, String> {
    let r: MqttMachineIdRequest = read(request_json)?;
    write(&machine_id(r.serial.as_deref(), r.ble_address.as_deref()))
}

/// [`mqtt_broker_carry`]: an `MqttBrokerCarry`.
///
/// # Errors
///
/// Malformed JSON.
pub fn mqtt_broker_carry_json(request_json: &str) -> Result<String, String> {
    write(&mqtt_broker_carry(&read::<MqttBrokerChange>(request_json)?))
}

/// [`mqtt_publications`]: an `MqttPublished`.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn mqtt_publications_json(request_json: &str) -> Result<String, String> {
    let r: MqttPublicationsRequest = read(request_json)?;
    write(&mqtt_publications(
        &r.settings,
        &r.machine_id,
        &r.memory,
        &r.inputs,
    )?)
}

/// [`mqtt_online`]: a `Publication`.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn mqtt_online_json(target_json: &str) -> Result<String, String> {
    let t: MqttTarget = read(target_json)?;
    write(&mqtt_online(&t.settings, &t.machine_id)?)
}

/// [`mqtt_will`]: a `Publication`.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn mqtt_will_json(target_json: &str) -> Result<String, String> {
    let t: MqttTarget = read(target_json)?;
    write(&mqtt_will(&t.settings, &t.machine_id)?)
}

/// [`ha_discovery`]: a list of `Publication`s.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn ha_discovery_json(request_json: &str) -> Result<String, String> {
    let r: MqttDiscoveryRequest = read(request_json)?;
    write(&ha_discovery(
        &r.settings,
        &r.machine_id,
        &r.machine,
        &r.pinned,
    )?)
}

/// [`ha_discovery_removal`]: a list of `Publication`s.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn ha_discovery_removal_json(target_json: &str) -> Result<String, String> {
    let t: MqttTarget = read(target_json)?;
    write(&ha_discovery_removal(&t.settings, &t.machine_id)?)
}

/// [`mqtt_subscriptions`]: a list of topics.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn mqtt_subscriptions_json(target_json: &str) -> Result<String, String> {
    let t: MqttTarget = read(target_json)?;
    write(&mqtt_subscriptions(&t.settings, &t.machine_id)?)
}

/// [`parse_mqtt_command`]: an `MqttInbound`.
///
/// # Errors
///
/// Malformed JSON, or settings or a machine id that aren't valid.
pub fn parse_mqtt_command_json(request_json: &str) -> Result<String, String> {
    let r: MqttCommandRequest = read(request_json)?;
    write(&parse_mqtt_command(
        &r.settings,
        &r.machine_id,
        &r.inputs,
        &r.pinned,
        &r.topic,
        &r.payload,
        r.retained,
    )?)
}

/// JSON twin of [`mqtt_command_refused`]: an [`MqttRefusalRequest`] in, the
/// publication or `null` out.
///
/// # Errors
///
/// A malformed request, or invalid settings or machine id.
pub fn mqtt_command_refused_json(request_json: &str) -> Result<String, String> {
    let r: MqttRefusalRequest = read(request_json)?;
    write(&mqtt_command_refused(
        &r.settings,
        &r.machine_id,
        &r.topic,
        &r.reason,
    )?)
}

/// [`mqtt_link_constants`] as JSON (an `MqttLinkConstants`).
#[must_use]
pub fn mqtt_link_constants_json() -> String {
    write(&mqtt_link_constants()).unwrap_or_else(|_| "{}".into())
}
