//! Commands from the broker: power on and off, and picking a pinned profile.
//! Nothing else is ever offered: no shot, steam, water, flush, tare or
//! recipe step start, which need someone at the machine.
//!
//! Two rules keep a broker from running the machine unasked:
//! - **A power ON never reaches an awake DE1.** A LAN remote's wake is the
//!   same write as its stop (`machineState IDLE`), so passing ON on would
//!   end the shot, steam, water or flush under way. ON wakes only a DE1
//!   that reads asleep; on any other it does nothing.
//! - **A retained command is never run.** The broker replays a retained
//!   message to every new subscriber, so a stale `ON` left on
//!   `power/set` would wake the DE1 each time Crema connects. The shells
//!   also subscribe with MQTT 5's Retain Handling 2 where they can, so the
//!   broker doesn't send them at all.
//!
//! [`parse_mqtt_command`] reads one message on a subscribed topic and says
//! what to do. It refuses what this module can tell is refused (commands
//! off, a busy or updating DE1, a profile that isn't pinned) and the shell
//! publishes the refusal. What it lets through goes into the same request
//! path as a LAN remote's, whose gates still apply.

use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use serde_json::json;
use typeshare::typeshare;

use crate::discovery::{MqttPinnedProfile, ha_status_topic, select_options};
use crate::publish::{MqttInputs, MqttReadiness, Publication};
use crate::settings::{MqttSettings, check_machine_id, topic};

/// A command to run, through the LAN remote's request path.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum MqttCommand {
    /// Wake the sleeping DE1.
    Wake,
    /// Put the idle DE1 to sleep.
    Sleep,
    /// Select this pinned profile.
    SelectProfile { id: String },
}

/// What one received message asks.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum MqttInbound {
    /// Run it.
    Run { command: MqttCommand },
    /// Already so (power ON on an awake DE1, OFF on a sleeping one, the
    /// active profile): nothing to do and nothing to say.
    Unchanged,
    /// Refused: publish `publication` and change nothing.
    Refused {
        reason: String,
        publication: Publication,
    },
    /// Not run, and nothing to publish: log the reason. A retained command.
    Ignored { reason: String },
    /// Home Assistant came online: publish discovery and the state again.
    HomeAssistantOnline,
    /// Not a topic this module reads.
    NotOurs,
}

/// The longest payload echoed back in a refusal.
const MAX_ECHO: usize = 64;

/// The topics to subscribe to with these settings: the two command topics
/// only while commands are on, and Home Assistant's status while discovery
/// is.
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn mqtt_subscriptions(
    settings: &MqttSettings,
    machine_id: &str,
) -> Result<Vec<String>, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    let mut topics = Vec::new();
    if settings.commands {
        topics.push(topic(settings, machine_id, "power/set"));
        topics.push(topic(settings, machine_id, "profile/set"));
    }
    if settings.discovery {
        topics.push(ha_status_topic(settings));
    }
    Ok(topics)
}

/// The `command_refused` event for a command the shell refused after
/// [`parse_mqtt_command`] let it through: the LAN remote's own gates (a
/// guided brew holds the profile pick, the profile is gone). The same event
/// as the module's own refusals. `None` for a topic that isn't a command
/// topic.
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn mqtt_command_refused(
    settings: &MqttSettings,
    machine_id: &str,
    topic_name: &str,
    payload: &[u8],
    reason: &str,
) -> Result<Option<Publication>, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    let leaf = ["power/set", "profile/set"]
        .into_iter()
        .find(|leaf| topic_name == topic(settings, machine_id, leaf));
    let text = String::from_utf8_lossy(payload);
    Ok(leaf.map(|leaf| refusal(settings, machine_id, leaf, text.trim(), reason)))
}

/// The `command_refused` event: the command, its payload (cut to
/// [`MAX_ECHO`] characters) and why.
fn refusal(
    settings: &MqttSettings,
    machine_id: &str,
    leaf: &str,
    text: &str,
    reason: &str,
) -> Publication {
    let echo: String = text.chars().take(MAX_ECHO).collect();
    Publication::event(
        topic(settings, machine_id, "event"),
        json!({
            "type": "command_refused",
            "event_type": "command_refused",
            "command": leaf,
            "payload": echo,
            "reason": reason,
        })
        .to_string(),
    )
}

/// What the message `payload` on `topic` asks, given the DE1's state now
/// and the pinned profiles. `retained`: the broker flagged it retained (a
/// replay of a stored message, not one sent now).
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn parse_mqtt_command(
    settings: &MqttSettings,
    machine_id: &str,
    now: &MqttInputs,
    pinned: &[MqttPinnedProfile],
    topic_name: &str,
    payload: &[u8],
    retained: bool,
) -> Result<MqttInbound, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    let text = String::from_utf8_lossy(payload);
    let text = text.trim();
    if topic_name == ha_status_topic(settings) {
        return Ok(if settings.discovery && text == "online" {
            MqttInbound::HomeAssistantOnline
        } else {
            MqttInbound::NotOurs
        });
    }
    let leaf = if topic_name == topic(settings, machine_id, "power/set") {
        "power/set"
    } else if topic_name == topic(settings, machine_id, "profile/set") {
        "profile/set"
    } else {
        return Ok(MqttInbound::NotOurs);
    };
    // Before any other check: a stored command is nobody asking now.
    if retained {
        return Ok(MqttInbound::Ignored {
            reason: format!("A retained message on {leaf} is never run"),
        });
    }
    let refuse = |reason: &str| MqttInbound::Refused {
        reason: reason.to_string(),
        publication: refusal(settings, machine_id, leaf, text, reason),
    };
    if !settings.commands {
        return Ok(refuse("Commands are off in Crema"));
    }
    if now.firmware_update {
        return Ok(refuse("The DE1 is updating its firmware"));
    }
    let state = match now.state {
        Some(state) if now.connected => state,
        _ => return Ok(refuse("The DE1 isn't connected")),
    };
    if now.readiness == MqttReadiness::Syncing {
        return Ok(refuse("Crema is still connecting to the DE1"));
    }
    let asleep = matches!(state, MachineState::Sleep | MachineState::GoingToSleep);
    let idle = matches!(state, MachineState::Idle | MachineState::SchedIdle);
    let busy = !asleep && !idle || now.readiness.making();
    if leaf == "power/set" {
        return Ok(match text.to_ascii_uppercase().as_str() {
            "ON" if asleep => MqttInbound::Run {
                command: MqttCommand::Wake,
            },
            // Awake already. A remote's wake is the same write as its
            // stop, so passing it on would end what the DE1 is making.
            "ON" => MqttInbound::Unchanged,
            "OFF" if asleep => MqttInbound::Unchanged,
            "OFF" if busy => refuse("Not while the DE1 is busy"),
            "OFF" => MqttInbound::Run {
                command: MqttCommand::Sleep,
            },
            _ => refuse("Send ON or OFF"),
        });
    }
    if text.is_empty() {
        return Ok(refuse("No profile name"));
    }
    let Some(profile) = select_options(pinned)
        .into_iter()
        .find(|p| p.name.trim() == text)
    else {
        return Ok(refuse("Unknown profile: not one of the pinned profiles"));
    };
    if busy {
        return Ok(refuse("Not while the DE1 is busy"));
    }
    if now.profile.as_deref().map(str::trim) == Some(text) {
        return Ok(MqttInbound::Unchanged);
    }
    Ok(MqttInbound::Run {
        command: MqttCommand::SelectProfile {
            id: profile.id.clone(),
        },
    })
}
