//! Commands from the broker: power on and off, picking a pinned profile, and
//! arming a pinned recipe. Nothing else is ever offered: no shot, steam, water, flush, tare or
//! recipe step start, which need someone at the machine.
//!
//! Three rules keep a broker from running the machine unasked:
//! - **A power ON never reaches an awake DE1.** Stop's write (Idle)
//!   also wakes a sleeping DE1, so passing ON on as that would end the
//!   shot, steam, water or flush under way. ON wakes only a DE1
//!   that reads asleep; on any other it does nothing.
//! - **Power goes through the one-way headless asks, never the
//!   user's Stop or Sleep.** The DE1 can change between this parse and
//!   the write: a shot can start. So [`MqttCommand::WakeIfAsleep`] and
//!   [`MqttCommand::SleepIfIdle`] are checked again when written, by
//!   `CremaCore::headless_wake` (writes only to a DE1 still asleep) and
//!   `CremaCore::headless_sleep` (only to one still resting). There is no
//!   plain wake or sleep here for a shell to map to the remote path.
//! - **A retained command is never run.** The broker replays a retained
//!   message to every new subscriber, so a stale `ON` left on
//!   `power/set` would wake the DE1 each time Crema connects. The shells
//!   also subscribe with MQTT 5's Retain Handling 2 where they can, so the
//!   broker doesn't send them at all. A message published with the retain
//!   flag to a live subscription arrives with it cleared (MQTT 3.1.1 and
//!   5 §3.3.1.3): it is a command sent now, and runs like any other.
//!
//! A payload is at most [`MAX_PAYLOAD`] bytes of valid UTF-8 (anything else
//! is refused, never repaired into U+FFFD), and only ASCII whitespace around
//! it is trimmed: a profile name must then match a pinned one exactly. A
//! refusal names the command and why, never the payload, so a profile name
//! never reaches the event topic. While the DE1 is busy a pick is refused
//! before the name is looked up, so the reason never tells a pinned name
//! from an unknown one. The cap runs on the bytes here; the shells check
//! the size before they call the bridge, which decodes the whole payload.
//!
//! [`parse_mqtt_command`] reads one message on a subscribed topic and says
//! what to do. It refuses what this module can tell is refused (commands
//! off, a busy or updating DE1, a profile that isn't pinned) and the shell
//! publishes the refusal. Power it lets through goes through the headless
//! asks above. A profile pick goes through `CremaCore::commit_pick`, as every
//! pick does (X69): refused while something is being made or a recipe is in
//! progress, and an armed recipe is left. It is authorised when it is made,
//! and stands then: commands turned off later don't take it back.
//!
//! A recipe pick only arms (`recipes-unified.md` §3.8, M5): it goes through
//! `CremaCore::recipe_arm_headless`, which can't name a step or a start. Its
//! first step is started at the machine.

use de1_protocol::MachineState;
use serde::{Deserialize, Serialize};
use serde_json::json;
use typeshare::typeshare;

use crate::discovery::{MqttMenus, ha_status_topic, select_options};
use crate::publish::{MqttInputs, MqttReadiness, Publication};
use crate::settings::{MqttSettings, RECIPE_EVENT, check_machine_id, topic};

/// The command topics.
const COMMANDS: [&str; 3] = ["power/set", "profile/set", "recipe/set"];

/// A command to run.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum MqttCommand {
    /// Wake the DE1 if it is still asleep when written: only through
    /// `CremaCore::headless_wake`, never Stop's Idle, which would end a
    /// shot started since the parse.
    WakeIfAsleep,
    /// Put the DE1 to sleep if it is still resting when written: only
    /// through `CremaCore::headless_sleep`, never the LAN remote's Sleep,
    /// which would end a shot started since the parse.
    SleepIfIdle,
    /// Select this pinned profile, once `CremaCore::commit_pick` allows it
    /// (`PickOrigin::Headless`). Also the one already active: Brew may show a
    /// recipe instead of it.
    SelectProfile { id: String },
    /// Arm this pinned recipe, only through `CremaCore::recipe_arm_headless`,
    /// whose gate may still refuse. Never a start.
    ArmRecipe { id: String },
}

/// What one received message asks.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum MqttInbound {
    /// Run it.
    Run { command: MqttCommand },
    /// Already so (power ON on an awake DE1, OFF on a sleeping one):
    /// nothing to do and nothing to say.
    Unchanged,
    /// Refused: publish `publications` and change nothing.
    Refused {
        reason: String,
        publications: Vec<Publication>,
    },
    /// Not run, and nothing to publish: log the reason. A retained command.
    Ignored { reason: String },
    /// Home Assistant came online: publish discovery and the state again.
    HomeAssistantOnline,
    /// Not a topic this module reads.
    NotOurs,
}

/// The longest payload read, in bytes. A longer one is refused unread.
pub const MAX_PAYLOAD: usize = 256;

/// The topics to subscribe to with these settings: the command topics only
/// while commands are on, and Home Assistant's status while discovery is.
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
        topics.extend(COMMANDS.map(|leaf| topic(settings, machine_id, leaf)));
    }
    if settings.discovery {
        topics.push(ha_status_topic(settings));
    }
    Ok(topics)
}

/// The events ([`refusal`]) for a command the shell refused after
/// [`parse_mqtt_command`] let it through (a recipe in progress holds the
/// pick, the profile is gone). The same ones
/// as the module's own refusals. None for a topic that isn't a command
/// topic. Like those, it never carries the payload.
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn mqtt_command_refused(
    settings: &MqttSettings,
    machine_id: &str,
    topic_name: &str,
    reason: &str,
) -> Result<Vec<Publication>, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    Ok(command_leaf(settings, machine_id, topic_name)
        .map(|leaf| refusal(settings, machine_id, leaf, reason))
        .unwrap_or_default())
}

/// Which command topic `topic_name` is.
fn command_leaf(
    settings: &MqttSettings,
    machine_id: &str,
    topic_name: &str,
) -> Option<&'static str> {
    COMMANDS
        .into_iter()
        .find(|leaf| topic_name == topic(settings, machine_id, leaf))
}

/// What the message `payload` on `topic` asks, given the DE1's state now
/// and the pinned profiles and recipes. `retained`: the broker flagged it retained (a
/// replay of a stored message, not one sent now).
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn parse_mqtt_command(
    settings: &MqttSettings,
    machine_id: &str,
    now: &MqttInputs,
    pinned: &MqttMenus,
    topic_name: &str,
    payload: &[u8],
    retained: bool,
) -> Result<MqttInbound, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    if topic_name == ha_status_topic(settings) {
        let text = (payload.len() <= MAX_PAYLOAD)
            .then(|| ascii_trimmed(payload))
            .flatten();
        return Ok(if settings.discovery && text == Some("online") {
            MqttInbound::HomeAssistantOnline
        } else {
            MqttInbound::NotOurs
        });
    }
    let Some(leaf) = command_leaf(settings, machine_id, topic_name) else {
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
        publications: refusal(settings, machine_id, leaf, reason),
    };
    if payload.len() > MAX_PAYLOAD {
        return Ok(refuse("The message is too long"));
    }
    let Some(text) = ascii_trimmed(payload) else {
        return Ok(refuse("The message isn't valid UTF-8"));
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
                command: MqttCommand::WakeIfAsleep,
            },
            // Awake already. A remote's wake is the same write as its
            // stop, so passing it on would end what the DE1 is making.
            "ON" => MqttInbound::Unchanged,
            "OFF" if asleep => MqttInbound::Unchanged,
            "OFF" if busy => refuse("Not while the DE1 is busy"),
            "OFF" => MqttInbound::Run {
                command: MqttCommand::SleepIfIdle,
            },
            _ => refuse("Send ON or OFF"),
        });
    }
    let recipe = leaf == "recipe/set";
    if text.is_empty() {
        return Ok(refuse(if recipe {
            "No recipe name"
        } else {
            "No profile name"
        }));
    }
    // Before the lookup: a pinned and an unknown name get the same answer
    // mid-shot, so a broker client can't probe which names are pinned.
    if busy {
        return Ok(refuse("Not while the DE1 is busy"));
    }
    let menu = if recipe {
        &pinned.recipes
    } else {
        &pinned.profiles
    };
    let Some(picked) = select_options(menu)
        .into_iter()
        // Exactly the option the select advertises (the trimmed name).
        .find(|p| p.name.trim() == text)
    else {
        return Ok(refuse(if recipe {
            "Unknown recipe: not one of the favorite recipes that use the DE1"
        } else {
            "Unknown profile: not one of the favorite profiles"
        }));
    };
    let id = picked.id.clone();
    Ok(MqttInbound::Run {
        command: if recipe {
            MqttCommand::ArmRecipe { id }
        } else {
            MqttCommand::SelectProfile { id }
        },
    })
}

/// `payload` as text, with only ASCII whitespace trimmed around it: a
/// lookalike space (U+00A0) stays, so the name doesn't match. `None` for
/// invalid UTF-8, which is never repaired: a U+FFFD could match a name.
fn ascii_trimmed(payload: &[u8]) -> Option<&str> {
    std::str::from_utf8(payload)
        .ok()
        .map(|text| text.trim_matches(|c: char| c.is_ascii_whitespace()))
}

/// The `command_refused` event: the command and why; for a recipe also
/// `recipe_refused` on the recipe events' topic (Q8). Never the payload, so
/// a name never reaches an event topic.
fn refusal(
    settings: &MqttSettings,
    machine_id: &str,
    leaf: &str,
    reason: &str,
) -> Vec<Publication> {
    let event = |to: &str, kind: &str| {
        Publication::event(
            topic(settings, machine_id, to),
            json!({
                "type": kind,
                "event_type": kind,
                "command": leaf,
                "reason": reason,
            })
            .to_string(),
        )
    };
    let mut events = vec![event("event", "command_refused")];
    if leaf == "recipe/set" {
        events.push(event(RECIPE_EVENT, "recipe_refused"));
    }
    events
}
