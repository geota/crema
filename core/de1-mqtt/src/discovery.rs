//! Home Assistant discovery: one retained config per entity, under
//! `<prefix>/<component>/crema_<machine id>/<object>/config`.
//!
//! Entity ids match the community card `DeastinY/decent-de1-card`: each
//! config's `default_entity_id` is `<component>.<entity prefix><object>`,
//! with the card's `decent_de1_` as the default prefix. Every entity reads
//! the one `…/state` topic through a template, so other hubs and Home
//! Assistant read the same thing.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use typeshare::typeshare;

use crate::publish::{MqttReadiness, Publication};
use crate::settings::{MqttSettings, RECIPE_EVENT, check_machine_id, topic};

/// A pinned profile or recipe, as its select lists it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttPinned {
    pub id: String,
    pub name: String,
    /// The user's own, not a built-in.
    pub custom: bool,
}

/// What a hub can pick, each in the order Brew lists it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MqttMenus {
    pub profiles: Vec<MqttPinned>,
    /// The pinned recipes that need the DE1 (`recipe_menu`).
    pub recipes: Vec<MqttPinned>,
}

/// The machine, for the device block.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MqttMachine {
    /// The model after "DE1" (`PRO`, `XL`, …), if known.
    pub variant: Option<String>,
    /// The DE1's firmware version, if known.
    pub firmware: Option<String>,
    /// Crema's own version, for each config's `origin`.
    pub crema_version: String,
}

/// The most options a select lists.
pub const MAX_SELECT_OPTIONS: usize = 20;
/// The longest name a select lists (Home Assistant's state limit).
const MAX_OPTION_LEN: usize = 255;

/// Where an entity's value comes from, which decides when it is available.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Crema: available while Crema is online.
    App,
    /// The DE1: also needs the DE1 connected, or it shows its last value.
    Machine,
}

struct Entity {
    component: &'static str,
    object: &'static str,
    name: &'static str,
    source: Source,
    config: Value,
}

/// A template on `…/state` for the field `key`, unknown when it is null.
fn field(key: &str) -> String {
    format!("{{{{ value_json.{key} | default(None) }}}}")
}

/// A template on the last shot's field `key`.
fn last_shot(key: &str) -> String {
    format!("{{{{ value_json.last_shot.{key} if value_json.last_shot else None }}}}")
}

/// A select's value: the state's `key` while it is one of `options`, else
/// none. Home Assistant refuses any other state, and would keep showing the
/// last one picked. A JSON string is a Jinja string too, escapes included.
fn selected_option(key: &str, options: &[&str]) -> String {
    format!(
        "{{% set p = (value_json.{key} or '') | trim %}}{{{{ p if p in {} else None }}}}",
        json!(options)
    )
}

/// A select's options: pinned, named, each name once, at most
/// [`MAX_SELECT_OPTIONS`]. Of a custom one and a built-in with one name,
/// the custom one, whatever order the shell lists them in.
pub(crate) fn select_options(pinned: &[MqttPinned]) -> Vec<&MqttPinned> {
    let mut options: Vec<&MqttPinned> = Vec::new();
    for p in pinned {
        let name = p.name.trim();
        if name.is_empty() || name.len() > MAX_OPTION_LEN {
            continue;
        }
        if let Some(same) = options.iter_mut().find(|o| o.name.trim() == name) {
            if p.custom && !same.custom {
                *same = p;
            }
        } else if options.len() < MAX_SELECT_OPTIONS {
            options.push(p);
        }
    }
    options
}

/// Every entity Crema can announce, with the ones these settings and pins
/// leave out as `None`.
fn entities(settings: &MqttSettings, machine_id: &str, pinned: &MqttMenus) -> Vec<(Entity, bool)> {
    let state = topic(settings, machine_id, "state");
    let names_of = |menu| -> Vec<&str> {
        select_options(menu)
            .into_iter()
            .map(|p| p.name.trim())
            .collect()
    };
    let options = names_of(&pinned.profiles);
    let recipes = names_of(&pinned.recipes);
    let commands = settings.commands;
    let names = settings.include_names;
    let readiness: Vec<&str> = MqttReadiness::ALL.iter().map(|r| r.as_str()).collect();
    let sensor = |object, name, source, extra: Value| Entity {
        component: "sensor",
        object,
        name,
        source,
        config: extra,
    };
    let on_off = |key: &str| format!("{{{{ 'ON' if value_json.{key} else 'OFF' }}}}");
    vec![
        (
            Entity {
                component: "switch",
                object: "power",
                name: "Power",
                source: Source::Machine,
                config: json!({
                    "command_topic": topic(settings, machine_id, "power/set"),
                    "state_topic": state,
                    "value_template":
                        "{{ 'OFF' if value_json.readiness == 'asleep' else 'ON' }}",
                    "payload_on": "ON",
                    "payload_off": "OFF",
                    "state_on": "ON",
                    "state_off": "OFF",
                    "icon": "mdi:power",
                }),
            },
            commands,
        ),
        (
            Entity {
                component: "select",
                object: "profile_select",
                name: "Profile select",
                source: Source::App,
                config: json!({
                    "command_topic": topic(settings, machine_id, "profile/set"),
                    "state_topic": state,
                    "value_template": selected_option("profile", &options),
                    "options": options,
                    "icon": "mdi:coffee",
                }),
            },
            // Home Assistant refuses a select with no options.
            commands && names && !options.is_empty(),
        ),
        (
            // Picking one arms it, and only that: its steps are started at
            // the machine.
            Entity {
                component: "select",
                object: "recipe",
                name: "Recipe select",
                source: Source::App,
                config: json!({
                    "command_topic": topic(settings, machine_id, "recipe/set"),
                    "state_topic": state,
                    "value_template": selected_option("recipe", &recipes),
                    "options": recipes,
                    "icon": "mdi:coffee-maker-check",
                }),
            },
            commands && names && !recipes.is_empty(),
        ),
        (
            sensor(
                "machine_state",
                "Machine state",
                Source::Machine,
                json!({"state_topic": state, "value_template": field("state"), "icon": "mdi:coffee-maker"}),
            ),
            true,
        ),
        (
            sensor(
                "machine_substate",
                "Machine substate",
                Source::Machine,
                json!({"state_topic": state, "value_template": field("substate")}),
            ),
            true,
        ),
        (
            sensor(
                "readiness",
                "Readiness",
                Source::App,
                json!({
                    "state_topic": state,
                    "value_template": field("readiness"),
                    "device_class": "enum",
                    "options": readiness,
                }),
            ),
            true,
        ),
        (
            sensor(
                "ready_in",
                "Ready in",
                Source::Machine,
                json!({
                    "state_topic": state,
                    "value_template": field("ready_in_s"),
                    "device_class": "duration",
                    "unit_of_measurement": "s",
                }),
            ),
            true,
        ),
        (
            sensor(
                "group_temperature",
                "Group temperature",
                Source::Machine,
                json!({
                    "state_topic": state,
                    "value_template": field("group_c"),
                    "device_class": "temperature",
                    "unit_of_measurement": "°C",
                    "state_class": "measurement",
                }),
            ),
            true,
        ),
        (
            sensor(
                "steam_temperature",
                "Steam temperature",
                Source::Machine,
                json!({
                    "state_topic": state,
                    "value_template": field("steam_c"),
                    "device_class": "temperature",
                    "unit_of_measurement": "°C",
                    "state_class": "measurement",
                }),
            ),
            true,
        ),
        (
            sensor(
                "water_level",
                "Water level",
                Source::Machine,
                json!({
                    "state_topic": state,
                    "value_template": field("tank_mm"),
                    "unit_of_measurement": "mm",
                    "state_class": "measurement",
                    "icon": "mdi:water",
                }),
            ),
            true,
        ),
        (
            sensor(
                "water_tank",
                "Water tank",
                Source::Machine,
                json!({
                    "state_topic": state,
                    "value_template": field("tank_ml"),
                    "device_class": "volume_storage",
                    "unit_of_measurement": "mL",
                    "state_class": "measurement",
                }),
            ),
            true,
        ),
        (
            sensor(
                "profile",
                "Profile",
                Source::App,
                json!({"state_topic": state, "value_template": field("profile"), "icon": "mdi:coffee"}),
            ),
            names,
        ),
        (
            sensor(
                "recipe",
                "Recipe",
                Source::App,
                json!({"state_topic": state, "value_template": field("recipe"), "icon": "mdi:coffee-maker-check"}),
            ),
            names,
        ),
        (
            sensor(
                "recipe_step",
                "Recipe step",
                Source::App,
                json!({"state_topic": state, "value_template": field("recipe_step"), "icon": "mdi:format-list-numbered"}),
            ),
            names,
        ),
        (
            sensor(
                "bean",
                "Bean",
                Source::App,
                json!({"state_topic": state, "value_template": field("bean"), "icon": "mdi:seed"}),
            ),
            names,
        ),
        (
            Entity {
                component: "binary_sensor",
                object: "shot_running",
                name: "Shot running",
                source: Source::Machine,
                config: json!({
                    "state_topic": state,
                    "value_template": on_off("shot_running"),
                    "device_class": "running",
                }),
            },
            true,
        ),
        (
            sensor(
                "last_shot_yield",
                "Last shot yield",
                Source::App,
                json!({
                    "state_topic": state,
                    "value_template": last_shot("yield_g"),
                    "device_class": "weight",
                    "unit_of_measurement": "g",
                }),
            ),
            true,
        ),
        (
            sensor(
                "last_shot_duration",
                "Last shot duration",
                Source::App,
                json!({
                    "state_topic": state,
                    "value_template": last_shot("duration_s"),
                    "device_class": "duration",
                    "unit_of_measurement": "s",
                }),
            ),
            true,
        ),
        (
            sensor(
                "last_shot",
                "Last shot",
                Source::App,
                json!({
                    "state_topic": state,
                    "value_template": last_shot("ended_at"),
                    "device_class": "timestamp",
                }),
            ),
            true,
        ),
        (
            sensor(
                "shots_today",
                "Shots today",
                Source::App,
                json!({"state_topic": state, "value_template": field("shots_today"), "state_class": "measurement", "icon": "mdi:counter"}),
            ),
            true,
        ),
        (
            sensor(
                "shots_week",
                "Shots this week",
                Source::App,
                json!({"state_topic": state, "value_template": field("shots_week"), "state_class": "measurement", "icon": "mdi:counter"}),
            ),
            true,
        ),
        (
            sensor(
                "shots_month",
                "Shots this month",
                Source::App,
                json!({"state_topic": state, "value_template": field("shots_month"), "state_class": "measurement", "icon": "mdi:counter"}),
            ),
            true,
        ),
        (
            sensor(
                "espresso_count",
                "Espresso count",
                Source::App,
                // A decrease (history cleared) reads as a meter reset.
                json!({"state_topic": state, "value_template": field("espresso_count"), "state_class": "total_increasing", "icon": "mdi:counter"}),
            ),
            true,
        ),
        (
            Entity {
                component: "binary_sensor",
                object: "descale_due",
                name: "Descale due",
                source: Source::App,
                config: json!({"state_topic": state, "value_template": field("descale_due"), "device_class": "problem"}),
            },
            true,
        ),
        (
            Entity {
                component: "binary_sensor",
                object: "filter_due",
                name: "Filter due",
                source: Source::App,
                config: json!({"state_topic": state, "value_template": field("filter_due"), "device_class": "problem"}),
            },
            true,
        ),
        (
            Entity {
                component: "binary_sensor",
                object: "de1_connected",
                name: "DE1 connected",
                source: Source::App,
                config: json!({"state_topic": state, "value_template": on_off("connected"), "device_class": "connectivity"}),
            },
            true,
        ),
        (
            Entity {
                component: "binary_sensor",
                object: "scale_connected",
                name: "Scale connected",
                source: Source::App,
                config: json!({"state_topic": state, "value_template": on_off("scale_connected"), "device_class": "connectivity"}),
            },
            true,
        ),
        (
            Entity {
                component: "event",
                object: "shot",
                name: "Shot",
                source: Source::App,
                config: json!({
                    "state_topic": topic(settings, machine_id, "shot"),
                    "event_types": ["shot_completed"],
                    "icon": "mdi:coffee-to-go",
                }),
            },
            true,
        ),
        (
            Entity {
                component: "event",
                object: "machine_error",
                name: "Machine event",
                source: Source::App,
                config: json!({
                    "state_topic": topic(settings, machine_id, "event"),
                    "event_types": ["machine_error", "command_refused"],
                    "icon": "mdi:alert-circle",
                }),
            },
            true,
        ),
        (
            Entity {
                component: "event",
                object: "recipe",
                name: "Recipe event",
                source: Source::App,
                config: json!({
                    "state_topic": topic(settings, machine_id, RECIPE_EVENT),
                    "event_types": ["recipe_completed", "recipe_ended", "recipe_refused"],
                    "icon": "mdi:coffee-maker-check",
                }),
            },
            true,
        ),
    ]
}

fn config_topic(settings: &MqttSettings, machine_id: &str, entity: &Entity) -> String {
    format!(
        "{}/{}/crema_{machine_id}/{}/config",
        settings.discovery_prefix, entity.component, entity.object
    )
}

fn device(machine_id: &str, machine: &MqttMachine) -> Value {
    let mut device = Map::new();
    device.insert("identifiers".into(), json!([format!("crema_{machine_id}")]));
    device.insert("name".into(), "DE1".into());
    device.insert("manufacturer".into(), "Decent Espresso".into());
    device.insert(
        "model".into(),
        format!("DE1{}", machine.variant.as_deref().unwrap_or_default()).into(),
    );
    if let Some(firmware) = &machine.firmware {
        device.insert("sw_version".into(), firmware.clone().into());
    }
    Value::Object(device)
}

/// Home Assistant's discovery configs for this machine: one retained
/// message per entity, and an empty one for each entity these settings
/// leave out (no commands, no picks, no names, no pins), so it goes away. With
/// discovery off, [`ha_discovery_removal`].
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn ha_discovery(
    settings: &MqttSettings,
    machine_id: &str,
    machine: &MqttMachine,
    pinned: &MqttMenus,
) -> Result<Vec<Publication>, String> {
    if !settings.discovery {
        return ha_discovery_removal(settings, machine_id);
    }
    settings.check()?;
    check_machine_id(machine_id)?;
    let availability = topic(settings, machine_id, "availability");
    let state = topic(settings, machine_id, "state");
    let origin = json!({
        "name": "Crema",
        "sw_version": machine.crema_version,
        "support_url": "https://github.com/geota/crema",
    });
    Ok(entities(settings, machine_id, pinned)
        .into_iter()
        .map(|(entity, shown)| {
            let at = config_topic(settings, machine_id, &entity);
            if !shown {
                return Publication::retained(at, String::new());
            }
            let Value::Object(mut config) = entity.config else {
                unreachable!("every entity's config is an object");
            };
            config.insert("name".into(), entity.name.into());
            config.insert(
                "unique_id".into(),
                format!("crema_{machine_id}_{}", entity.object).into(),
            );
            config.insert(
                "default_entity_id".into(),
                format!(
                    "{}.{}{}",
                    entity.component, settings.entity_prefix, entity.object
                )
                .into(),
            );
            config.insert("device".into(), device(machine_id, machine));
            config.insert("origin".into(), origin.clone());
            match entity.source {
                Source::App => {
                    config.insert("availability_topic".into(), availability.clone().into());
                }
                // Crema online AND the DE1 connected: a DE1 that went away
                // reads unavailable, not its last value.
                Source::Machine => {
                    config.insert(
                        "availability".into(),
                        json!([
                            {"topic": availability},
                            {
                                "topic": state,
                                "value_template":
                                    "{{ 'online' if value_json.connected else 'offline' }}",
                            },
                        ]),
                    );
                    config.insert("availability_mode".into(), "all".into());
                }
            }
            Publication::retained(at, Value::Object(config).to_string())
        })
        .collect())
}

/// An empty retained message on every discovery topic Crema can use, which
/// removes this machine's entities from Home Assistant: for discovery
/// turned off.
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn ha_discovery_removal(
    settings: &MqttSettings,
    machine_id: &str,
) -> Result<Vec<Publication>, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    Ok(entities(settings, machine_id, &MqttMenus::default())
        .into_iter()
        .map(|(entity, _)| {
            Publication::retained(config_topic(settings, machine_id, &entity), String::new())
        })
        .collect())
}

/// Home Assistant's status topic: an `online` there means it restarted, and
/// the shell publishes discovery and the state again.
#[must_use]
pub fn ha_status_topic(settings: &MqttSettings) -> String {
    format!("{}/status", settings.discovery_prefix)
}
