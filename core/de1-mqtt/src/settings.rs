//! What the user sets, the machine's id, and the topics built from them.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use typeshare::typeshare;

/// The MQTT settings the core reads. No credentials: the shells keep the
/// broker address, the username and the password, and the core never sees
/// them.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MqttSettings {
    /// The root of every plain topic: `<base>/<machine id>/…`.
    pub base_topic: String,
    /// Home Assistant discovery, on by default.
    pub discovery: bool,
    /// Where Home Assistant reads discovery configs, and its status topic.
    pub discovery_prefix: String,
    /// The start of each entity's id, the `prefix` of the community card
    /// (`DeastinY/decent-de1-card`), so it finds them with no YAML.
    pub entity_prefix: String,
    /// `…/live` during a shot, steam, water and flush: opt-in.
    pub live: bool,
    /// Commands from the broker (power, and profile picks where the shell
    /// offers them): off until the user turns them on (B5).
    pub commands: bool,
    /// Whether this shell offers profile picks from the broker: the select
    /// and its `profile/set` topic. Not a user's choice. Off until a shell can
    /// keep a pick's authority up to the profile's write, so a deferred or
    /// retried upload can't outlive the commands switch (#828).
    pub profile_picks: bool,
    /// Bean and profile names in what Crema publishes.
    pub include_names: bool,
}

impl Default for MqttSettings {
    fn default() -> Self {
        MqttSettings {
            base_topic: "crema".into(),
            discovery: true,
            discovery_prefix: "homeassistant".into(),
            entity_prefix: "decent_de1_".into(),
            live: false,
            commands: false,
            profile_picks: false,
            include_names: true,
        }
    }
}

/// The longest topic root or entity prefix the settings take.
const MAX_ROOT_LEN: usize = 64;

impl MqttSettings {
    /// Whether these settings make valid topics and entity ids; the reason
    /// to show when they don't.
    ///
    /// # Errors
    ///
    /// The first problem, as a line for the settings field.
    pub fn check(&self) -> Result<(), String> {
        check_root("Base topic", &self.base_topic)?;
        check_root("Discovery prefix", &self.discovery_prefix)?;
        if self.entity_prefix.len() > MAX_ROOT_LEN
            || !self
                .entity_prefix
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(
                "Entity prefix: lowercase letters, digits and _ only, up to 64".to_string(),
            );
        }
        Ok(())
    }
}

/// A topic root: one or more levels, none empty, none a wildcard, not a
/// broker's own `$` topic.
fn check_root(field: &str, root: &str) -> Result<(), String> {
    if root.is_empty() || root.len() > MAX_ROOT_LEN {
        return Err(format!("{field}: 1 to 64 characters"));
    }
    if root.starts_with('$') {
        return Err(format!("{field}: can't start with $"));
    }
    if root.contains(['+', '#']) {
        return Err(format!("{field}: no + or #"));
    }
    if root.chars().any(char::is_control) {
        return Err(format!("{field}: no control characters"));
    }
    if root.split('/').any(str::is_empty) {
        return Err(format!(
            "{field}: no empty level (a leading, trailing or double /)"
        ));
    }
    Ok(())
}

/// The machine's id in topics and entity ids: the DE1's serial when known,
/// else a hash of its BLE address. A serial of zeros is unknown (older DE1s
/// report 0), so two of them never share `crema/0/…`. Lowercase letters, digits, `_` and `-`
/// only, as Home Assistant's discovery topics allow. `None` with neither.
#[must_use]
pub fn machine_id(serial: Option<&str>, ble_address: Option<&str>) -> Option<String> {
    let serial: String = serial
        .unwrap_or_default()
        .trim()
        .chars()
        .take(32)
        .map(|c| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9' | '_' | '-') => c,
            _ => '_',
        })
        .collect();
    if serial
        .bytes()
        .any(|b| b.is_ascii_alphanumeric() && b != b'0')
    {
        return Some(serial);
    }
    let address = ble_address?;
    // Nothing to tell one DE1 from another by.
    if !address.bytes().any(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // Only a real MAC (Android's) is normalised, so `aa:bb:…` and
    // `AABB…` are one DE1. Anything else, such as Chromium's opaque Base64
    // device id, is hashed verbatim: case and every character count, so two
    // DE1s never share an id (#1295 review).
    let key = mac_hex(address).unwrap_or_else(|| address.to_owned());
    let digest = Sha256::digest(key.as_bytes());
    Some(digest.iter().take(6).map(|b| format!("{b:02x}")).collect())
}

/// `address` as 12 uppercase hex digits when it is a MAC address
/// (`AA:BB:CC:DD:EE:FF`, `-` separators, or the 12 digits alone).
fn mac_hex(address: &str) -> Option<String> {
    let b = address.as_bytes();
    let hex: Vec<u8> = match b.len() {
        12 => b.to_vec(),
        17 => {
            let sep = b[2];
            if !matches!(sep, b':' | b'-') || (2..17).step_by(3).any(|i| b[i] != sep) {
                return None;
            }
            b.iter()
                .enumerate()
                .filter(|(i, _)| i % 3 != 2)
                .map(|(_, c)| *c)
                .collect()
        }
        _ => return None,
    };
    if !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    Some(
        hex.iter()
            .map(|c| char::from(c.to_ascii_uppercase()))
            .collect(),
    )
}

/// The plain topic `leaf` of this machine: `<base>/<id>/<leaf>`.
#[must_use]
pub fn topic(settings: &MqttSettings, machine_id: &str, leaf: &str) -> String {
    format!("{}/{machine_id}/{leaf}", settings.base_topic)
}

/// Whether `id` is a machine id [`machine_id`] can make.
///
/// # Errors
///
/// When it isn't: a shell passed something else.
pub fn check_machine_id(id: &str) -> Result<(), String> {
    let ok = (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(format!("Not a machine id: {id:?}"))
    }
}
