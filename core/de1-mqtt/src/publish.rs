//! What Crema publishes on the plain topics, and when.
//!
//! [`mqtt_publications`] diffs the inputs against what the last call
//! published and returns the messages to send now, with the memory for the
//! next call. The shell calls it on each snapshot change and again at
//! `due_at_ms` when a change is held back by the throttle. After a
//! (re)connect it passes [`MqttMemory::default`], so everything retained goes
//! out again.

use de1_domain::visualizer_wire::format_iso_datetime_ms;
use de1_domain::{RecipeStatus, ShotEffectsInput, brew_ratio, shot_effects};
use de1_protocol::{MachineState, SubState};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use typeshare::typeshare;

use crate::settings::{MqttSettings, RECIPE_EVENT, check_machine_id, topic};

/// One message for the shell to publish.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Publication {
    pub topic: String,
    /// UTF-8; empty removes a retained message.
    pub payload: String,
    pub retain: bool,
    /// 0 or 1.
    pub qos: u8,
}

impl Publication {
    pub(crate) fn retained(topic: String, payload: String) -> Publication {
        Publication {
            topic,
            payload,
            retain: true,
            qos: 1,
        }
    }

    pub(crate) fn event(topic: String, payload: String) -> Publication {
        Publication {
            topic,
            payload,
            retain: false,
            qos: 0,
        }
    }
}

/// Crema's readiness, as the state topic and Home Assistant read it: the
/// five-way readiness the shells show, plus what the machine is making.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MqttReadiness {
    NotConnected,
    Syncing,
    Asleep,
    Heating,
    Ready,
    Brewing,
    Steaming,
    Water,
    Flushing,
    /// A Bengle zeroing its pumps or reporting one of its own errors. The
    /// core says it in place of the shell's `Ready` or `Heating`.
    NotReady,
}

impl MqttReadiness {
    /// Its value in payloads and Home Assistant's options.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            MqttReadiness::NotConnected => "not-connected",
            MqttReadiness::Syncing => "syncing",
            MqttReadiness::Asleep => "asleep",
            MqttReadiness::Heating => "heating",
            MqttReadiness::Ready => "ready",
            MqttReadiness::Brewing => "brewing",
            MqttReadiness::Steaming => "steaming",
            MqttReadiness::Water => "water",
            MqttReadiness::Flushing => "flushing",
            MqttReadiness::NotReady => "not-ready",
        }
    }

    /// Every value, for the readiness sensor's options.
    pub const ALL: [MqttReadiness; 10] = [
        MqttReadiness::NotConnected,
        MqttReadiness::Syncing,
        MqttReadiness::Asleep,
        MqttReadiness::Heating,
        MqttReadiness::Ready,
        MqttReadiness::Brewing,
        MqttReadiness::Steaming,
        MqttReadiness::Water,
        MqttReadiness::Flushing,
        MqttReadiness::NotReady,
    ];

    /// The machine is making something: a shot, steam, water or a flush.
    #[must_use]
    pub fn making(self) -> bool {
        matches!(
            self,
            MqttReadiness::Brewing
                | MqttReadiness::Steaming
                | MqttReadiness::Water
                | MqttReadiness::Flushing
        )
    }
}

/// The last shot, as the state topic carries it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttLastShot {
    pub yield_g: Option<f32>,
    pub duration_s: Option<f32>,
    pub profile: Option<String>,
    /// ISO-8601 UTC.
    pub ended_at: String,
}

/// A shot that just completed, for `…/shot`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttCompletedShot {
    /// The history row's id: one publication per shot.
    pub id: String,
    /// `ShotCompleted`'s facts: only a shot whose webhook fires publishes,
    /// so never a replay or a remote's copy.
    pub effects: ShotEffectsInput,
    /// When it finished, Unix epoch ms.
    #[typeshare(serialized_as = "U64")]
    pub completed_at_ms: u64,
    /// The recorded shot's own profile and bag, never the ones active now.
    pub profile: Option<String>,
    pub bean: Option<String>,
    pub dose_g: Option<f32>,
    /// The weighed yield; an estimate isn't one.
    pub yield_g: Option<f32>,
    pub duration_s: Option<f32>,
    /// The stored shot's `stop_reason`, as it is stored (`Weight`, …).
    pub stop_reason: Option<String>,
    /// The stored shot's `stop_estimated`.
    pub stop_estimated: bool,
    /// The stored shot's `stop_by_scale_button`.
    pub stop_by_scale_button: bool,
}

/// One live sample, for `…/live`.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttLiveSample {
    /// Seconds into the shot, steam, water or flush.
    pub t: f32,
    pub pressure: Option<f32>,
    pub flow: Option<f32>,
    pub weight: Option<f32>,
    pub group_c: Option<f32>,
}

/// What the shell knows now, from its snapshot.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttInputs {
    /// The shell's monotonic clock, ms.
    #[typeshare(serialized_as = "U64")]
    pub now_ms: u64,
    /// The DE1 is connected.
    pub connected: bool,
    /// The DE1's state, `None` before the first. Published as de1app
    /// names it (`Sleep`, `Idle`, `Espresso`, `Steam`, `HotWater`, …).
    pub state: Option<MachineState>,
    /// Its substate, published in snake case (`ready`, `heating`,
    /// `final_heating`, `pouring`, …).
    pub substate: Option<SubState>,
    pub readiness: MqttReadiness,
    /// A firmware flash holds the DE1: `machine_state` reads `updating`
    /// and commands are refused.
    pub firmware_update: bool,
    pub group_c: Option<f32>,
    pub steam_c: Option<f32>,
    pub tank_ml: Option<f32>,
    pub tank_pct: Option<f32>,
    /// The water level in mm, the community card's default.
    pub tank_mm: Option<f32>,
    /// Time to ready, s.
    pub ready_in_s: Option<f32>,
    pub profile: Option<String>,
    pub bean: Option<String>,
    /// The run, from `CremaCore::recipe_status`; `None` where the app runs
    /// no recipes.
    #[serde(default)]
    pub recipe: Option<RecipeStatus>,
    pub scale_connected: bool,
    pub last_shot: Option<MqttLastShot>,
    /// From history, when the shell has it.
    pub shots_today: Option<u32>,
    pub shots_week: Option<u32>,
    pub shots_month: Option<u32>,
    pub espresso_count: Option<u32>,
    /// From maintenance tracking, when the shell has it.
    pub descale_due: Option<bool>,
    pub filter_due: Option<bool>,
    /// The machine error showing now, if any.
    pub machine_error: Option<String>,
    /// The shot that just completed. The shell passes it once, while the
    /// broker link it finished on is up: one that ended while the broker
    /// was away is dropped, never sent late.
    pub completed_shot: Option<MqttCompletedShot>,
    /// The newest live sample, while something pours.
    pub live: Option<MqttLiveSample>,
}

/// What the last call published, for the next one to diff against.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MqttMemory {
    /// The state payload last published.
    pub state: Option<String>,
    #[typeshare(serialized_as = "Option<U64>")]
    pub state_at_ms: Option<u64>,
    #[typeshare(serialized_as = "Option<U64>")]
    pub live_at_ms: Option<u64>,
    /// The id of the last shot published.
    pub shot_id: Option<String>,
    /// The machine error last published, while it shows.
    pub machine_error: Option<String>,
    /// The last recipe run that had closed.
    pub recipe_run: Option<String>,
}

/// [`mqtt_publications`]' answer.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MqttPublished {
    pub publications: Vec<Publication>,
    /// For the next call.
    pub memory: MqttMemory,
    /// When to call again for a change the throttle held back.
    #[typeshare(serialized_as = "Option<U64>")]
    pub due_at_ms: Option<u64>,
}

/// The state topic at most once in this long, ms.
pub const STATE_EVERY_MS: u64 = 1_000;
/// `…/live` at most once in this long, ms.
pub const LIVE_EVERY_MS: u64 = 1_000;

/// `FinalHeating` as `final_heating`.
fn snake(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// To the nearest 0.5, so an idle machine's drift doesn't republish.
fn half(c: f32) -> f64 {
    (f64::from(c) * 2.0).round() / 2.0
}

/// To one decimal, for weights, flows and pressures.
fn tenth(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

/// A whole number, for ml, %, mm and seconds.
fn whole(v: f32) -> f64 {
    f64::from(v).round()
}

fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// The state topic's JSON.
#[must_use]
pub fn state_payload(settings: &MqttSettings, now: &MqttInputs) -> String {
    let name = |n: &Option<String>| {
        if settings.include_names {
            n.clone().map_or(Value::Null, Value::from)
        } else {
            Value::Null
        }
    };
    let mut state = Map::new();
    state.insert("connected".into(), now.connected.into());
    let machine = if now.firmware_update {
        Some("updating".to_string())
    } else {
        now.state.map(|s| format!("{s:?}"))
    };
    state.insert("state".into(), machine.map_or(Value::Null, Value::from));
    state.insert(
        "substate".into(),
        now.substate
            .map_or(Value::Null, |s| snake(&format!("{s:?}")).into()),
    );
    let readiness = match now.readiness {
        MqttReadiness::Ready | MqttReadiness::Heating
            if now.substate.is_some_and(SubState::is_bengle_only) =>
        {
            MqttReadiness::NotReady
        }
        readiness => readiness,
    };
    state.insert("readiness".into(), readiness.as_str().into());
    state.insert("group_c".into(), opt(now.group_c.map(half)));
    state.insert("steam_c".into(), opt(now.steam_c.map(half)));
    state.insert("tank_ml".into(), opt(now.tank_ml.map(whole)));
    state.insert("tank_pct".into(), opt(now.tank_pct.map(whole)));
    state.insert("tank_mm".into(), opt(now.tank_mm.map(whole)));
    if let Some(s) = now.ready_in_s {
        state.insert("ready_in_s".into(), whole(s).into());
    }
    state.insert("profile".into(), name(&now.profile));
    state.insert("bean".into(), name(&now.bean));
    let recipe = now.recipe.as_ref();
    let recipe_name = recipe.and_then(|r| r.name.clone());
    // A step's label is the user's own words too.
    let recipe_step = recipe.and_then(|r| r.step.clone());
    state.insert("recipe".into(), name(&recipe_name));
    state.insert("recipe_step".into(), name(&recipe_step));
    state.insert("scale_connected".into(), now.scale_connected.into());
    state.insert(
        "shot_running".into(),
        (now.readiness == MqttReadiness::Brewing).into(),
    );
    state.insert(
        "last_shot".into(),
        now.last_shot.as_ref().map_or(Value::Null, |s| {
            json!({
                "yield_g": opt(s.yield_g.map(tenth)),
                "duration_s": opt(s.duration_s.map(whole)),
                "profile": name(&s.profile),
                "ended_at": s.ended_at,
            })
        }),
    );
    let count = |n: Option<u32>| n.map_or(Value::Null, Value::from);
    state.insert("shots_today".into(), count(now.shots_today));
    state.insert("shots_week".into(), count(now.shots_week));
    state.insert("shots_month".into(), count(now.shots_month));
    state.insert("espresso_count".into(), count(now.espresso_count));
    let due = |d: Option<bool>| d.map_or(Value::Null, |d| if d { "ON" } else { "OFF" }.into());
    state.insert("descale_due".into(), due(now.descale_due));
    state.insert("filter_due".into(), due(now.filter_due));
    Value::Object(state).to_string()
}

/// The messages to publish now, given what the last call published.
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn mqtt_publications(
    settings: &MqttSettings,
    machine_id: &str,
    prev: &MqttMemory,
    now: &MqttInputs,
) -> Result<MqttPublished, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    let mut publications = Vec::new();
    let mut memory = prev.clone();
    let mut due_at_ms = None;

    let state = state_payload(settings, now);
    if prev.state.as_deref() != Some(state.as_str()) {
        let at = prev.state_at_ms.map(|at| at.saturating_add(STATE_EVERY_MS));
        match at.filter(|at| *at > now.now_ms) {
            Some(at) => due_at_ms = Some(at),
            None => {
                publications.push(Publication::retained(
                    topic(settings, machine_id, "state"),
                    state.clone(),
                ));
                memory.state = Some(state);
                memory.state_at_ms = Some(now.now_ms);
            }
        }
    }

    if settings.live
        && now.readiness.making()
        && let Some(live) = now.live
        && prev
            .live_at_ms
            .is_none_or(|at| now.now_ms >= at.saturating_add(LIVE_EVERY_MS))
    {
        let payload = json!({
            "t": tenth(live.t),
            "pressure": opt(live.pressure.map(tenth)),
            "flow": opt(live.flow.map(tenth)),
            "weight": opt(live.weight.map(tenth)),
            "group_c": opt(live.group_c.map(tenth)),
        });
        publications.push(Publication::event(
            topic(settings, machine_id, "live"),
            payload.to_string(),
        ));
        memory.live_at_ms = Some(now.now_ms);
    }

    if let Some(shot) = &now.completed_shot
        && prev.shot_id.as_deref() != Some(shot.id.as_str())
    {
        memory.shot_id = Some(shot.id.clone());
        if shot_effects(&shot.effects).webhook {
            publications.push(Publication::event(
                topic(settings, machine_id, "shot"),
                shot_payload(settings, shot),
            ));
        }
    }

    let closed = now.recipe.as_ref().and_then(|r| r.last_run.as_ref());
    memory.recipe_run = closed.map(|run| run.run_id.clone());
    // On the first call of a connection it is only noted: one that closed
    // while the broker was away is dropped, never told late.
    if let Some(run) = closed
        && prev.state.is_some()
        && memory.recipe_run != prev.recipe_run
    {
        let event = if run.completed {
            "recipe_completed"
        } else {
            "recipe_ended"
        };
        publications.push(Publication::event(
            topic(settings, machine_id, RECIPE_EVENT),
            json!({
                "type": event,
                "event_type": event,
                "id": run.run_id,
                "recipe": settings.include_names.then_some(&run.name),
            })
            .to_string(),
        ));
    }

    match &now.machine_error {
        Some(message) if prev.machine_error.as_ref() != Some(message) => {
            publications.push(Publication::event(
                topic(settings, machine_id, "event"),
                json!({"type": "machine_error", "event_type": "machine_error", "message": message})
                    .to_string(),
            ));
            memory.machine_error = Some(message.clone());
        }
        None => memory.machine_error = None,
        Some(_) => {}
    }

    Ok(MqttPublished {
        publications,
        memory,
        due_at_ms,
    })
}

fn shot_payload(settings: &MqttSettings, shot: &MqttCompletedShot) -> String {
    let name = |n: &Option<String>| {
        if settings.include_names {
            n.clone().map_or(Value::Null, Value::from)
        } else {
            Value::Null
        }
    };
    let stop = if shot.stop_by_scale_button {
        Some("scale_button".to_string())
    } else {
        shot.stop_reason.as_deref().map(|r| {
            if shot.stop_estimated {
                "estimated_weight".to_string()
            } else {
                snake(r)
            }
        })
    };
    let ratio = shot
        .dose_g
        .zip(shot.yield_g)
        .and_then(|(dose, yield_g)| brew_ratio(dose, yield_g));
    json!({
        // Home Assistant's event entity reads its type from here.
        "event_type": "shot_completed",
        "id": shot.id,
        "ended_at": format_iso_datetime_ms(i64::try_from(shot.completed_at_ms).unwrap_or(i64::MAX)),
        "profile": name(&shot.profile),
        "bean": name(&shot.bean),
        "dose_g": opt(shot.dose_g.map(tenth)),
        "yield_g": opt(shot.yield_g.map(tenth)),
        "duration_s": opt(shot.duration_s.map(tenth)),
        "ratio": opt(ratio.map(tenth)),
        "stop_reason": stop,
    })
    .to_string()
}

/// The message that says Crema is online, retained, QoS 1: publish it on
/// each connect, before [`mqtt_publications`].
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn mqtt_online(settings: &MqttSettings, machine_id: &str) -> Result<Publication, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    Ok(Publication::retained(
        topic(settings, machine_id, "availability"),
        "online".into(),
    ))
}

/// The last will to connect with: the broker publishes it when Crema drops,
/// and the shell publishes it itself on a clean disconnect.
///
/// # Errors
///
/// When the settings or the machine id aren't valid.
pub fn mqtt_will(settings: &MqttSettings, machine_id: &str) -> Result<Publication, String> {
    settings.check()?;
    check_machine_id(machine_id)?;
    Ok(Publication::retained(
        topic(settings, machine_id, "availability"),
        "offline".into(),
    ))
}
