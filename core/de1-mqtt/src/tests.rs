use de1_domain::{RecipeStatus, RecipeStatusRun, ShotDisposition, ShotEffectsInput};
use de1_protocol::{MachineState, SubState};
use serde_json::{Value, json};

use crate::*;

const ID: &str = "de1-0042";

fn settings() -> MqttSettings {
    MqttSettings {
        commands: true,
        ..MqttSettings::default()
    }
}

fn inputs() -> MqttInputs {
    MqttInputs {
        now_ms: 10_000,
        connected: true,
        state: Some(MachineState::Idle),
        substate: Some(SubState::Ready),
        readiness: MqttReadiness::Ready,
        firmware_update: false,
        group_c: Some(92.26),
        steam_c: Some(140.8),
        tank_ml: Some(1_102.4),
        tank_pct: Some(61.6),
        tank_mm: Some(31.2),
        ready_in_s: None,
        profile: Some("Example Profile".into()),
        bean: Some("Example Bean".into()),
        recipe: Some(RecipeStatus {
            name: Some("Example Drink".into()),
            step: Some("Shot · 1 of 2".into()),
            last_run: None,
        }),
        scale_connected: true,
        last_shot: Some(MqttLastShot {
            yield_g: Some(39.64),
            duration_s: Some(31.2),
            profile: Some("Example Profile".into()),
            ended_at: "2026-11-28T07:41:12Z".into(),
        }),
        shots_today: Some(2),
        shots_week: Some(9),
        shots_month: Some(30),
        espresso_count: Some(812),
        descale_due: Some(false),
        filter_due: Some(true),
        machine_error: None,
        completed_shot: None,
        live: None,
    }
}

fn pinned() -> MqttMenus {
    let pin = |id: &str, name: &str| MqttPinned {
        id: id.into(),
        name: name.into(),
        custom: true,
    };
    MqttMenus {
        profiles: pinned_profiles(),
        recipes: vec![
            pin("recipe:1", "Example Drink"),
            pin("recipe:2", "Other Drink"),
        ],
    }
}

/// Only profiles to pick.
fn profiles(profiles: &[MqttPinned]) -> MqttMenus {
    MqttMenus {
        profiles: profiles.to_vec(),
        recipes: vec![],
    }
}

fn pinned_profiles() -> Vec<MqttPinned> {
    vec![
        MqttPinned {
            id: "p-1".into(),
            name: "Example Profile".into(),
            custom: false,
        },
        MqttPinned {
            id: "p-2".into(),
            name: "Other Profile".into(),
            custom: false,
        },
    ]
}

fn machine() -> MqttMachine {
    MqttMachine {
        variant: Some("PRO".into()),
        firmware: Some("1352".into()),
        crema_version: "0.9.0".into(),
    }
}

fn topics(publications: &[Publication]) -> Vec<&str> {
    publications.iter().map(|p| p.topic.as_str()).collect()
}

// ----- settings and ids -----

#[test]
fn settings_refuse_topics_that_break_on_a_broker() {
    assert!(MqttSettings::default().check().is_ok());
    for bad in [
        "", "a/+/b", "home/#", "$SYS", "/crema", "crema/", "a//b", "a\u{0}b",
    ] {
        let s = MqttSettings {
            base_topic: bad.into(),
            ..MqttSettings::default()
        };
        assert!(s.check().is_err(), "{bad:?}");
    }
    let s = MqttSettings {
        entity_prefix: "Decent DE1".into(),
        ..MqttSettings::default()
    };
    assert!(s.check().is_err());
    assert!(mqtt_publications(&s, ID, &MqttMemory::default(), &inputs()).is_err());
}

#[test]
fn a_machine_id_is_the_serial_else_a_hash_of_the_address() {
    assert_eq!(
        machine_id(Some(" DE1 #42 "), None).as_deref(),
        Some("de1__42")
    );
    let a = machine_id(None, Some("aa:bb:cc:dd:ee:ff")).unwrap();
    assert_eq!(machine_id(Some("  "), Some("AABBCCDDEEFF")).unwrap(), a);
    assert_eq!(a.len(), 12);
    assert!(check_machine_id(&a).is_ok());
    assert_eq!(machine_id(None, None), None);
    assert_eq!(machine_id(Some("###"), Some("::")), None);
    // Older DE1s report serial 0: unknown, so the address decides and two of
    // them don't share `crema/0/…`.
    for zero in ["0", " 0 ", "000"] {
        assert_eq!(
            machine_id(Some(zero), Some("aa:bb:cc:dd:ee:ff")).unwrap(),
            a
        );
    }
    assert_ne!(
        machine_id(Some("0"), Some("aa:bb:cc:dd:ee:ff")),
        machine_id(Some("0"), Some("11:22:33:44:55:66"))
    );
    assert_eq!(machine_id(Some("0"), None), None);
    assert_eq!(machine_id(Some("100"), None).as_deref(), Some("100"));
    assert!(check_machine_id("a/b").is_err());
    assert!(check_machine_id("").is_err());
}

// ----- the plain topics -----

#[test]
fn the_state_rounds_so_idle_drift_does_not_republish() {
    let state: Value = serde_json::from_str(&state_payload(&settings(), &inputs())).unwrap();
    assert_eq!(state["group_c"], json!(92.5));
    assert_eq!(state["steam_c"], json!(141.0));
    assert_eq!(state["tank_ml"], json!(1102.0));
    assert_eq!(state["state"], json!("Idle"));
    assert_eq!(state["substate"], json!("ready"));
    assert_eq!(state["readiness"], json!("ready"));
    assert!(state.get("ready_in_s").is_none());
    assert_eq!(state["last_shot"]["yield_g"], json!(39.6));
    let mut drift = inputs();
    drift.group_c = Some(92.4);
    assert_eq!(
        state_payload(&settings(), &drift),
        state_payload(&settings(), &inputs())
    );
}

#[test]
fn a_firmware_flash_reads_updating() {
    let mut now = inputs();
    now.firmware_update = true;
    now.substate = Some(SubState::FinalHeating);
    let state: Value = serde_json::from_str(&state_payload(&settings(), &now)).unwrap();
    assert_eq!(state["state"], json!("updating"));
    assert_eq!(state["substate"], json!("final_heating"));
}

#[test]
fn names_stay_out_when_the_user_says_so() {
    let s = MqttSettings {
        include_names: false,
        ..settings()
    };
    let state = state_payload(&s, &inputs());
    assert!(!state.contains("Example"), "{state}");
}

#[test]
fn the_state_goes_out_at_most_once_a_second() {
    let s = settings();
    let first = mqtt_publications(&s, ID, &MqttMemory::default(), &inputs()).unwrap();
    assert_eq!(topics(&first.publications), ["crema/de1-0042/state"]);
    assert!(first.publications[0].retain);
    assert_eq!(first.publications[0].qos, 1);

    // The same state: nothing.
    let mut now = inputs();
    now.now_ms += 100;
    let same = mqtt_publications(&s, ID, &first.memory, &now).unwrap();
    assert!(same.publications.is_empty());
    assert_eq!(same.due_at_ms, None);

    // A change 300 ms later waits for the second, and says when.
    now.now_ms = 10_300;
    now.readiness = MqttReadiness::Heating;
    let held = mqtt_publications(&s, ID, &first.memory, &now).unwrap();
    assert!(held.publications.is_empty());
    assert_eq!(held.due_at_ms, Some(11_000));
    assert_eq!(held.memory, first.memory);

    now.now_ms = 11_000;
    let sent = mqtt_publications(&s, ID, &held.memory, &now).unwrap();
    assert_eq!(topics(&sent.publications), ["crema/de1-0042/state"]);
    assert!(sent.publications[0].payload.contains("\"heating\""));
}

#[test]
fn a_reconnect_sends_the_state_again() {
    let s = settings();
    let first = mqtt_publications(&s, ID, &MqttMemory::default(), &inputs()).unwrap();
    let again = mqtt_publications(&s, ID, &MqttMemory::default(), &inputs()).unwrap();
    assert_eq!(again.publications, first.publications);
}

fn shot(replay: bool, recorded_here: bool) -> MqttCompletedShot {
    MqttCompletedShot {
        id: "shot-1".into(),
        effects: ShotEffectsInput {
            disposition: ShotDisposition::Record,
            recorded_here,
            replay,
        },
        completed_at_ms: 1_795_851_672_000,
        profile: Some("Example Profile".into()),
        bean: Some("Example Bag".into()),
        dose_g: Some(18.0),
        yield_g: Some(39.64),
        duration_s: Some(31.2),
        stop_reason: Some("Weight".into()),
        stop_estimated: false,
        stop_by_scale_button: false,
    }
}

#[test]
fn the_shot_message_is_the_specs_and_hides_names_when_asked() {
    let payload = |s: &MqttSettings, shot: MqttCompletedShot| -> Value {
        let mut now = inputs();
        now.completed_shot = Some(shot);
        let out = mqtt_publications(s, ID, &MqttMemory::default(), &now).unwrap();
        let p = out
            .publications
            .iter()
            .find(|p| p.topic.ends_with("/shot"))
            .unwrap();
        assert!(!p.retain);
        serde_json::from_str(&p.payload).unwrap()
    };
    let mut s = settings();
    s.include_names = true;
    let mut want = json!({
        "event_type": "shot_completed",
        "id": "shot-1",
        "ended_at": "2026-11-28T07:41:12.000Z",
        "profile": "Example Profile",
        "bean": "Example Bag",
        "dose_g": 18.0,
        "yield_g": 39.6,
        "duration_s": 31.2,
        "ratio": 2.2,
        "stop_reason": "weight",
    });
    assert_eq!(payload(&s, shot(false, true)), want);
    s.include_names = false;
    want["profile"] = Value::Null;
    want["bean"] = Value::Null;
    assert_eq!(payload(&s, shot(false, true)), want);

    let stop = |reason: Option<&str>, estimated, scale_button| {
        let shot = MqttCompletedShot {
            stop_reason: reason.map(Into::into),
            stop_estimated: estimated,
            stop_by_scale_button: scale_button,
            ..shot(false, true)
        };
        payload(&s, shot)["stop_reason"].clone()
    };
    assert_eq!(stop(Some("MaxTime"), false, false), "max_time");
    assert_eq!(stop(Some("Weight"), true, false), "estimated_weight");
    assert_eq!(stop(None, false, true), "scale_button");
    assert_eq!(stop(None, false, false), Value::Null);
}

#[test]
fn a_shot_publishes_once_and_never_a_replay_or_a_remotes_copy() {
    let s = settings();
    let base = mqtt_publications(&s, ID, &MqttMemory::default(), &inputs()).unwrap();
    let mut now = inputs();
    now.completed_shot = Some(shot(false, true));
    let out = mqtt_publications(&s, ID, &base.memory, &now).unwrap();
    assert_eq!(topics(&out.publications), ["crema/de1-0042/shot"]);
    assert!(!out.publications[0].retain);
    let payload: Value = serde_json::from_str(&out.publications[0].payload).unwrap();
    assert_eq!(payload["event_type"], json!("shot_completed"));
    assert_eq!(payload["yield_g"], json!(39.6));
    // The same shot again: nothing.
    let again = mqtt_publications(&s, ID, &out.memory, &now).unwrap();
    assert!(again.publications.is_empty());

    for (replay, here) in [(true, true), (false, false)] {
        now.completed_shot = Some(shot(replay, here));
        let out = mqtt_publications(&s, ID, &base.memory, &now).unwrap();
        assert!(out.publications.is_empty(), "replay {replay}, here {here}");
    }
}

#[test]
fn a_machine_error_publishes_once_per_episode() {
    let s = settings();
    let base = mqtt_publications(&s, ID, &MqttMemory::default(), &inputs()).unwrap();
    let mut now = inputs();
    now.machine_error = Some("Water tank empty".into());
    let out = mqtt_publications(&s, ID, &base.memory, &now).unwrap();
    assert_eq!(topics(&out.publications), ["crema/de1-0042/event"]);
    assert!(
        mqtt_publications(&s, ID, &out.memory, &now)
            .unwrap()
            .publications
            .is_empty()
    );
    now.machine_error = None;
    let cleared = mqtt_publications(&s, ID, &out.memory, &now).unwrap();
    now.machine_error = Some("Water tank empty".into());
    let back = mqtt_publications(&s, ID, &cleared.memory, &now).unwrap();
    assert_eq!(topics(&back.publications), ["crema/de1-0042/event"]);
}

#[test]
fn live_is_opt_in_and_at_most_once_a_second() {
    let mut now = inputs();
    now.readiness = MqttReadiness::Brewing;
    now.live = Some(MqttLiveSample {
        t: 4.04,
        pressure: Some(8.96),
        flow: Some(2.04),
        weight: Some(10.0),
        group_c: Some(92.0),
    });
    let off = mqtt_publications(&settings(), ID, &MqttMemory::default(), &now).unwrap();
    assert!(!topics(&off.publications).contains(&"crema/de1-0042/live"));
    let s = MqttSettings {
        live: true,
        ..settings()
    };
    let on = mqtt_publications(&s, ID, &MqttMemory::default(), &now).unwrap();
    assert!(topics(&on.publications).contains(&"crema/de1-0042/live"));
    now.now_ms += 500;
    let soon = mqtt_publications(&s, ID, &on.memory, &now).unwrap();
    assert!(!topics(&soon.publications).contains(&"crema/de1-0042/live"));
    now.now_ms += 500;
    let later = mqtt_publications(&s, ID, &on.memory, &now).unwrap();
    assert!(topics(&later.publications).contains(&"crema/de1-0042/live"));
    // Not while idle.
    now.readiness = MqttReadiness::Ready;
    let idle = mqtt_publications(&s, ID, &MqttMemory::default(), &now).unwrap();
    assert!(!topics(&idle.publications).contains(&"crema/de1-0042/live"));
}

#[test]
fn availability_is_retained_with_a_will() {
    let online = mqtt_online(&settings(), ID).unwrap();
    let will = mqtt_will(&settings(), ID).unwrap();
    assert_eq!(online.topic, "crema/de1-0042/availability");
    assert_eq!(will.topic, online.topic);
    assert_eq!(
        (online.payload.as_str(), will.payload.as_str()),
        ("online", "offline")
    );
    assert!(online.retain && will.retain);
}

// ----- discovery -----

/// The golden file: every discovery config, as Home Assistant reads it.
/// `UPDATE_GOLDEN=1 cargo test -p de1-mqtt` rewrites it after a deliberate
/// change.
#[test]
fn discovery_matches_its_golden_file() {
    let publications = ha_discovery(&settings(), ID, &machine(), &pinned()).unwrap();
    let got: Vec<Value> = publications
        .iter()
        .map(|p| {
            json!({
                "topic": p.topic,
                "retain": p.retain,
                "qos": p.qos,
                "config": if p.payload.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_str::<Value>(&p.payload).unwrap()
                },
            })
        })
        .collect();
    let got = serde_json::to_string_pretty(&got).unwrap() + "\n";
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/discovery.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(path, &got).unwrap();
    }
    let want = std::fs::read_to_string(path).unwrap();
    assert_eq!(
        got, want,
        "run with UPDATE_GOLDEN=1 after a deliberate change"
    );
}

#[test]
fn discovery_names_entities_as_the_community_card_reads_them() {
    let publications = ha_discovery(&settings(), ID, &machine(), &pinned()).unwrap();
    let ids: Vec<String> = publications
        .iter()
        .filter(|p| !p.payload.is_empty())
        .map(|p| {
            let config: Value = serde_json::from_str(&p.payload).unwrap();
            config["default_entity_id"].as_str().unwrap().to_string()
        })
        .collect();
    for card in [
        "sensor.decent_de1_machine_state",
        "sensor.decent_de1_machine_substate",
        "sensor.decent_de1_group_temperature",
        "sensor.decent_de1_water_level",
        "sensor.decent_de1_profile",
        "binary_sensor.decent_de1_shot_running",
    ] {
        assert!(
            ids.iter().any(|id| id == card),
            "{card} missing from {ids:?}"
        );
    }
    assert!(publications.iter().all(|p| p.retain && p.qos == 1));
    assert!(
        publications
            .iter()
            .all(|p| p.topic.starts_with("homeassistant/") && p.topic.contains("/crema_de1-0042/"))
    );
}

#[test]
fn discovery_off_removes_every_config_and_keeps_the_plain_topics() {
    let off = MqttSettings {
        discovery: false,
        ..settings()
    };
    let on = ha_discovery(&settings(), ID, &machine(), &pinned()).unwrap();
    let removal = ha_discovery(&off, ID, &machine(), &pinned()).unwrap();
    assert_eq!(removal, ha_discovery_removal(&settings(), ID).unwrap());
    assert_eq!(topics(&removal), topics(&on));
    assert!(removal.iter().all(|p| p.payload.is_empty() && p.retain));
    // The plain topics don't change.
    let state = mqtt_publications(&off, ID, &MqttMemory::default(), &inputs()).unwrap();
    assert_eq!(topics(&state.publications), ["crema/de1-0042/state"]);
    assert_eq!(
        state.publications,
        mqtt_publications(&settings(), ID, &MqttMemory::default(), &inputs())
            .unwrap()
            .publications
    );
    assert!(
        !mqtt_subscriptions(&off, ID)
            .unwrap()
            .contains(&"homeassistant/status".to_string())
    );
}

fn config(publications: &[Publication], object: &str) -> Option<Value> {
    let p = publications
        .iter()
        .find(|p| p.topic.ends_with(&format!("/{object}/config")))
        .unwrap();
    (!p.payload.is_empty()).then(|| serde_json::from_str(&p.payload).unwrap())
}

#[test]
fn with_commands_off_no_control_is_announced() {
    let off = MqttSettings {
        commands: false,
        ..settings()
    };
    let publications = ha_discovery(&off, ID, &machine(), &pinned()).unwrap();
    assert_eq!(config(&publications, "power"), None);
    assert_eq!(config(&publications, "profile_select"), None);
    let on = ha_discovery(&settings(), ID, &machine(), &pinned()).unwrap();
    assert!(config(&on, "power").is_some());
}

/// The select shows the active profile only while it is an option: any other
/// state is an error to Home Assistant. Names go in as Jinja strings.
#[test]
fn the_profile_select_shows_only_its_own_options() {
    let pins = [MqttPinned {
        id: "p-q".into(),
        name: "Say \"hi\" }} {% raw %} \\ \u{2615}".into(),
        custom: false,
    }];
    let publications = ha_discovery(&settings(), ID, &machine(), &profiles(&pins)).unwrap();
    assert_eq!(
        config(&publications, "profile_select").unwrap()["value_template"],
        json!(
            "{% set p = (value_json.profile or '') | trim %}\
             {{ p if p in [\"Say \\\"hi\\\" }} {% raw %} \\\\ \u{2615}\"] else None }}"
        )
    );
}

/// A custom copy and the built-in of one name: the custom one, whichever
/// the shell lists first, and past the last option too.
#[test]
fn a_custom_profile_wins_its_name_over_a_built_in() {
    let pin = |id: &str, name: &str, custom| MqttPinned {
        id: id.into(),
        name: name.into(),
        custom,
    };
    let builtin = pin("builtin", "Same Name", false);
    let own = pin("own", " Same Name ", true);
    let mut many = vec![builtin.clone()];
    many.extend((0..30).map(|n| pin(&format!("p-{n}"), &format!("Profile {n}"), false)));
    many.push(own.clone());
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    let topic = format!("crema/{ID}/profile/set");
    for pins in [
        vec![builtin.clone(), own.clone()],
        vec![own.clone(), builtin],
        many,
    ] {
        assert_eq!(
            parse_mqtt_command(
                &settings(),
                ID,
                &idle,
                &profiles(&pins),
                &topic,
                b"Same Name",
                false
            )
            .unwrap(),
            MqttInbound::Run {
                command: MqttCommand::SelectProfile { id: "own".into() }
            }
        );
    }
}

#[test]
fn the_profile_select_lists_each_pinned_name_once_up_to_twenty() {
    let many: Vec<MqttPinned> = (0..30)
        .map(|n| MqttPinned {
            id: format!("p-{n}"),
            name: format!("Profile {}", n % 25),
            custom: false,
        })
        .chain([MqttPinned {
            id: "blank".into(),
            name: "  ".into(),
            custom: false,
        }])
        .collect();
    let publications = ha_discovery(&settings(), ID, &machine(), &profiles(&many)).unwrap();
    let options = config(&publications, "profile_select").unwrap()["options"].clone();
    let options = options.as_array().unwrap();
    assert_eq!(options.len(), MAX_SELECT_OPTIONS);
    assert_eq!(options[0], json!("Profile 0"));
    // No pins: Home Assistant refuses an empty select, so it goes.
    let none = ha_discovery(&settings(), ID, &machine(), &MqttMenus::default()).unwrap();
    assert_eq!(config(&none, "profile_select"), None);
    // Names off: no names to list.
    let unnamed = MqttSettings {
        include_names: false,
        ..settings()
    };
    let publications = ha_discovery(&unnamed, ID, &machine(), &pinned()).unwrap();
    assert_eq!(config(&publications, "profile_select"), None);
    assert_eq!(config(&publications, "bean"), None);
}

#[test]
fn machine_entities_need_the_de1_connected_too() {
    let publications = ha_discovery(&settings(), ID, &machine(), &pinned()).unwrap();
    let temp = config(&publications, "group_temperature").unwrap();
    assert_eq!(temp["availability_mode"], json!("all"));
    assert_eq!(temp["availability"].as_array().unwrap().len(), 2);
    let connected = config(&publications, "de1_connected").unwrap();
    assert_eq!(
        connected["availability_topic"],
        json!("crema/de1-0042/availability")
    );
}

// ----- commands -----

fn command(now: &MqttInputs, leaf: &str, payload: &str) -> MqttInbound {
    parse_mqtt_command(
        &settings(),
        ID,
        now,
        &pinned(),
        &format!("crema/{ID}/{leaf}"),
        payload.as_bytes(),
        false,
    )
    .unwrap()
}

fn refused(inbound: &MqttInbound) -> Option<&str> {
    match inbound {
        MqttInbound::Refused {
            reason,
            publications,
        } => {
            let publication = &publications[0];
            assert_eq!(publication.topic, "crema/de1-0042/event");
            assert!(!publication.retain);
            let payload: Value = serde_json::from_str(&publication.payload).unwrap();
            assert_eq!(payload["type"], json!("command_refused"));
            assert_eq!(payload["reason"], json!(reason));
            Some(reason)
        }
        _ => None,
    }
}

fn at(state: MachineState, readiness: MqttReadiness) -> MqttInputs {
    MqttInputs {
        state: Some(state),
        readiness,
        ..inputs()
    }
}

#[test]
fn power_wakes_a_sleeping_de1_and_sleeps_an_idle_one() {
    let asleep = at(MachineState::Sleep, MqttReadiness::Asleep);
    assert_eq!(
        command(&asleep, "power/set", "ON"),
        MqttInbound::Run {
            command: MqttCommand::WakeIfAsleep
        }
    );
    assert_eq!(command(&asleep, "power/set", "OFF"), MqttInbound::Unchanged);
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    assert_eq!(
        command(&idle, "power/set", " off\n"),
        MqttInbound::Run {
            command: MqttCommand::SleepIfIdle
        }
    );
    assert_eq!(command(&idle, "power/set", "ON"), MqttInbound::Unchanged);
    assert_eq!(
        refused(&command(&idle, "power/set", "TOGGLE")),
        Some("Send ON or OFF")
    );
}

/// ON on an awake DE1 never goes out: a remote's wake is the same write
/// as its stop, and it would end what the DE1 is making.
#[test]
fn power_on_never_stops_what_the_de1_is_making() {
    for (state, readiness) in [
        (MachineState::Espresso, MqttReadiness::Brewing),
        (MachineState::Steam, MqttReadiness::Steaming),
        (MachineState::HotWater, MqttReadiness::Water),
        (MachineState::HotWaterRinse, MqttReadiness::Flushing),
        (MachineState::Descale, MqttReadiness::Ready),
        (MachineState::Clean, MqttReadiness::Ready),
    ] {
        let now = at(state, readiness);
        assert_eq!(
            command(&now, "power/set", "ON"),
            MqttInbound::Unchanged,
            "{state:?}"
        );
        assert_eq!(
            refused(&command(&now, "power/set", "OFF")),
            Some("Not while the DE1 is busy"),
            "{state:?}"
        );
        assert_eq!(
            refused(&command(&now, "profile/set", "Other Profile")),
            Some("Not while the DE1 is busy"),
            "{state:?}"
        );
    }
}

/// Every state, readiness, connection, switch and payload: a command runs
/// only when commands are on, the DE1 is connected, not updating or
/// syncing, and then only a wake on a sleeping DE1, a sleep on an idle one
/// making nothing, or a pinned profile or recipe while it makes nothing.
#[test]
fn nothing_runs_past_the_gates() {
    let payloads: [&[u8]; 10] = [
        b"ON",
        b"OFF",
        b"on",
        b"",
        b"\xff\xfe",
        b"Other Profile",
        b"Example Profile",
        b"Other Drink",
        b"ON\0",
        b"stop",
    ];
    let mut runs = 0;
    for code in 0..=22_u8 {
        let Ok(state) = MachineState::try_from(code) else {
            continue;
        };
        for readiness in MqttReadiness::ALL {
            for (connected, firmware_update, commands) in
                (0..8).map(|n| (n & 1 == 1, n & 2 == 2, n & 4 == 4))
            {
                let now = MqttInputs {
                    connected,
                    firmware_update,
                    readiness,
                    ..at(state, readiness)
                };
                let s = MqttSettings {
                    commands,
                    ..settings()
                };
                for (leaf, payload, retained) in ["power/set", "profile/set", "recipe/set"]
                    .into_iter()
                    .flat_map(|leaf| payloads.map(|p| (leaf, p)))
                    .flat_map(|(leaf, p)| [(leaf, p, false), (leaf, p, true)])
                {
                    let topic = format!("crema/{ID}/{leaf}");
                    let inbound =
                        parse_mqtt_command(&s, ID, &now, &pinned(), &topic, payload, retained)
                            .unwrap();
                    let MqttInbound::Run { command } = inbound else {
                        continue;
                    };
                    runs += 1;
                    let case = format!("{state:?} {readiness:?} {leaf} {payload:?}");
                    assert_eq!(
                        leaf == "recipe/set",
                        matches!(command, MqttCommand::ArmRecipe { .. }),
                        "{case}"
                    );
                    assert!(!retained, "a retained message ran: {case}");
                    assert!(commands && connected && !firmware_update, "{case}");
                    assert_ne!(readiness, MqttReadiness::Syncing, "{case}");
                    let asleep = matches!(state, MachineState::Sleep | MachineState::GoingToSleep);
                    let idle = matches!(state, MachineState::Idle | MachineState::SchedIdle);
                    match command {
                        MqttCommand::WakeIfAsleep => assert!(asleep, "{case}"),
                        MqttCommand::SleepIfIdle => {
                            assert!(idle && !readiness.making(), "{case}");
                        }
                        MqttCommand::SelectProfile { id } => {
                            assert!(["p-1", "p-2"].contains(&id.as_str()), "{case}");
                            assert!((asleep || idle) && !readiness.making(), "{case}");
                        }
                        MqttCommand::ArmRecipe { id } => {
                            assert!(["recipe:1", "recipe:2"].contains(&id.as_str()), "{case}");
                            assert!((asleep || idle) && !readiness.making(), "{case}");
                        }
                    }
                }
            }
        }
    }
    assert!(runs > 20, "{runs}");
}

#[test]
fn a_profile_is_picked_by_its_pinned_name_exactly() {
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    assert_eq!(
        command(&idle, "profile/set", "Other Profile"),
        MqttInbound::Run {
            command: MqttCommand::SelectProfile { id: "p-2".into() }
        }
    );
    // The active one too: Brew may show a recipe over it.
    assert_eq!(
        command(&idle, "profile/set", "Example Profile"),
        MqttInbound::Run {
            command: MqttCommand::SelectProfile { id: "p-1".into() }
        }
    );
    assert!(refused(&command(&idle, "profile/set", "other profile")).is_some());
    assert!(refused(&command(&idle, "profile/set", "Unpinned")).is_some());
    assert_eq!(
        refused(&command(&idle, "profile/set", "")),
        Some("No profile name")
    );
    // Asleep: a pick is fine, as from a remote.
    let asleep = at(MachineState::Sleep, MqttReadiness::Asleep);
    assert!(matches!(
        command(&asleep, "profile/set", "Other Profile"),
        MqttInbound::Run { .. }
    ));
}

#[test]
fn commands_are_refused_while_off_disconnected_updating_or_syncing() {
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    let off = MqttSettings {
        commands: false,
        ..settings()
    };
    let inbound = parse_mqtt_command(
        &off,
        ID,
        &idle,
        &pinned(),
        "crema/de1-0042/power/set",
        b"OFF",
        false,
    )
    .unwrap();
    assert_eq!(refused(&inbound), Some("Commands are off in Crema"));
    assert!(
        mqtt_subscriptions(&off, ID)
            .unwrap()
            .iter()
            .all(|t| !t.ends_with("/set"))
    );

    let mut updating = idle.clone();
    updating.firmware_update = true;
    let mut gone = idle.clone();
    gone.connected = false;
    let mut unknown = idle.clone();
    unknown.state = None;
    let mut syncing = idle.clone();
    syncing.readiness = MqttReadiness::Syncing;
    for (now, reason) in [
        (&updating, "The DE1 is updating its firmware"),
        (&gone, "The DE1 isn't connected"),
        (&unknown, "The DE1 isn't connected"),
        (&syncing, "Crema is still connecting to the DE1"),
    ] {
        for (leaf, payload) in [
            ("power/set", "ON"),
            ("power/set", "OFF"),
            ("profile/set", "Other Profile"),
        ] {
            assert_eq!(
                refused(&command(now, leaf, payload)),
                Some(reason),
                "{leaf} {payload}"
            );
        }
    }
}

#[test]
fn other_topics_are_not_commands() {
    let idle = inputs();
    for topic in [
        "crema/de1-0042/state",
        "crema/other/power/set",
        "crema/de1-0042/command",
        "crema/de1-0042/shot/set",
    ] {
        let inbound =
            parse_mqtt_command(&settings(), ID, &idle, &pinned(), topic, b"ON", false).unwrap();
        assert_eq!(inbound, MqttInbound::NotOurs, "{topic}");
    }
    let birth = parse_mqtt_command(
        &settings(),
        ID,
        &idle,
        &pinned(),
        "homeassistant/status",
        b"online",
        true,
    )
    .unwrap();
    // Retained on Home Assistant's status topic is how it says so.
    assert_eq!(birth, MqttInbound::HomeAssistantOnline);
}

/// A retained `ON` left on the broker is replayed on every connect: it
/// would wake the DE1 each time with nobody asking. Never run, whatever
/// the state, and nothing published.
#[test]
fn a_retained_command_never_runs() {
    let asleep = at(MachineState::Sleep, MqttReadiness::Asleep);
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    for (now, leaf, payload) in [
        (&asleep, "power/set", "ON"),
        (&idle, "power/set", "OFF"),
        (&idle, "profile/set", "Other Profile"),
        (&idle, "recipe/set", "Other Drink"),
        (&asleep, "power/set", "garbage"),
    ] {
        let topic = format!("crema/{ID}/{leaf}");
        let inbound = parse_mqtt_command(
            &settings(),
            ID,
            now,
            &pinned(),
            &topic,
            payload.as_bytes(),
            true,
        )
        .unwrap();
        assert!(
            matches!(inbound, MqttInbound::Ignored { .. }),
            "{leaf} {payload}: {inbound:?}"
        );
    }
}

#[test]
fn a_refusal_never_echoes_the_payload() {
    // A pinned name refused mid-shot, with names off: the event says which
    // command and why, and nothing of what was sent.
    let s = MqttSettings {
        include_names: false,
        ..settings()
    };
    let brewing = at(MachineState::Espresso, MqttReadiness::Brewing);
    for (leaf, payload) in [
        ("profile/set", "Other Profile"),
        ("profile/set", "Secret blend"),
        ("power/set", "Secret blend"),
        ("recipe/set", "Other Drink"),
        ("recipe/set", "Secret blend"),
    ] {
        let topic = format!("crema/{ID}/{leaf}");
        let inbound = parse_mqtt_command(
            &s,
            ID,
            &brewing,
            &pinned(),
            &topic,
            payload.as_bytes(),
            false,
        )
        .unwrap();
        let MqttInbound::Refused {
            reason,
            publications,
        } = inbound
        else {
            panic!("{leaf} {payload}: not refused");
        };
        assert!(!reason.contains(payload), "{reason}");
        for publication in publications {
            assert!(
                !publication.payload.contains(payload),
                "{}",
                publication.payload
            );
            let event: Value = serde_json::from_str(&publication.payload).unwrap();
            let mut keys: Vec<&str> = event
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            keys.sort_unstable();
            assert_eq!(keys, ["command", "event_type", "reason", "type"]);
        }
    }
}

#[test]
fn a_payload_over_256_bytes_is_refused_unread() {
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    let padded = format!("{}OFF", " ".repeat(MAX_PAYLOAD));
    assert_eq!(
        refused(&command(&idle, "power/set", &padded)),
        Some("The message is too long")
    );
    let exact = format!("{}OFF", " ".repeat(MAX_PAYLOAD - 3));
    assert_eq!(
        command(&idle, "power/set", &exact),
        MqttInbound::Run {
            command: MqttCommand::SleepIfIdle
        }
    );
    // Home Assistant's status: too long is not "online".
    let status = format!("online{}", " ".repeat(MAX_PAYLOAD));
    let inbound = parse_mqtt_command(
        &settings(),
        ID,
        &idle,
        &pinned(),
        "homeassistant/status",
        status.as_bytes(),
        false,
    )
    .unwrap();
    assert_eq!(inbound, MqttInbound::NotOurs);
}

#[test]
fn only_ascii_whitespace_is_trimmed_and_a_name_matches_exactly() {
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    assert_eq!(
        command(&idle, "profile/set", "\tOther Profile\r\n"),
        MqttInbound::Run {
            command: MqttCommand::SelectProfile { id: "p-2".into() }
        }
    );
    for lookalike in [
        "Other Profile\u{00A0}",
        "\u{2003}Other Profile",
        "Other  Profile",
        "other profile",
    ] {
        assert_eq!(
            refused(&command(&idle, "profile/set", lookalike)),
            Some("Unknown profile: not one of the favorite profiles"),
            "{lookalike:?}"
        );
    }
    assert_eq!(
        refused(&command(&idle, "power/set", "OFF\u{00A0}")),
        Some("Send ON or OFF")
    );
}

/// Raw bytes on a command topic, otherwise as `command`.
fn command_bytes(now: &MqttInputs, leaf: &str, payload: &[u8]) -> MqttInbound {
    parse_mqtt_command(
        &settings(),
        ID,
        now,
        &pinned(),
        &format!("crema/{ID}/{leaf}"),
        payload,
        false,
    )
    .unwrap()
}

#[test]
fn invalid_utf8_is_refused_never_repaired() {
    // A pinned name with U+FFFD in it: lossy decoding would turn the broken
    // bytes into that character and pick it.
    let pins = vec![MqttPinned {
        id: "p-r".into(),
        name: "Blend \u{FFFD}".into(),
        custom: false,
    }];
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    let topic = format!("crema/{ID}/profile/set");
    let inbound = parse_mqtt_command(
        &settings(),
        ID,
        &idle,
        &profiles(&pins),
        &topic,
        b"Blend \xff",
        false,
    )
    .unwrap();
    assert_eq!(refused(&inbound), Some("The message isn't valid UTF-8"));
    // Its valid spelling is the pin.
    let valid = "Blend \u{FFFD}".as_bytes();
    assert!(matches!(
        parse_mqtt_command(
            &settings(),
            ID,
            &idle,
            &profiles(&pins),
            &topic,
            valid,
            false
        )
        .unwrap(),
        MqttInbound::Run { .. }
    ));
    let asleep = at(MachineState::Sleep, MqttReadiness::Asleep);
    assert_eq!(
        refused(&command_bytes(&asleep, "power/set", b"O\xffN")),
        Some("The message isn't valid UTF-8")
    );
    // Home Assistant's status: broken bytes are not "online".
    let status = parse_mqtt_command(
        &settings(),
        ID,
        &idle,
        &pinned(),
        "homeassistant/status",
        b"online\xff",
        false,
    )
    .unwrap();
    assert_eq!(status, MqttInbound::NotOurs);
}

#[test]
fn mid_shot_a_pinned_and_an_unknown_name_get_the_same_answer() {
    let brewing = at(MachineState::Espresso, MqttReadiness::Brewing);
    let pinned_name = command(&brewing, "profile/set", "Other Profile");
    let unknown = command(&brewing, "profile/set", "Not A Pinned Name");
    assert_eq!(refused(&pinned_name), Some("Not while the DE1 is busy"));
    assert_eq!(pinned_name, unknown);
}

#[test]
fn power_never_maps_to_the_remotes_plain_wake_or_sleep() {
    // The remote path's Wake is Stop's write; MQTT's power commands carry
    // their write-time check in their names and their wire form.
    let asleep = at(MachineState::Sleep, MqttReadiness::Asleep);
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    for (now, payload, want) in [
        (&asleep, "ON", "WakeIfAsleep"),
        (&idle, "OFF", "SleepIfIdle"),
    ] {
        let MqttInbound::Run { command: c } = command(now, "power/set", payload) else {
            panic!("{payload}: not run");
        };
        let wire = serde_json::to_value(&c).unwrap();
        assert_eq!(wire["type"], want);
        assert!(serde_json::from_value::<MqttCommand>(json!({"type": "Wake"})).is_err());
        assert!(serde_json::from_value::<MqttCommand>(json!({"type": "Sleep"})).is_err());
    }
}

#[test]
fn a_shell_refusal_is_the_same_event_as_the_cores() {
    let idle = inputs();
    let topic = format!("crema/{ID}/profile/set");
    let MqttInbound::Refused {
        publications: core, ..
    } = command(&idle, "profile/set", "")
    else {
        panic!("not refused");
    };
    let shell = mqtt_command_refused(&settings(), ID, &topic, "No profile name").unwrap();
    assert_eq!(shell, core);
    let event: Value = serde_json::from_str(
        &mqtt_command_refused(&settings(), ID, &topic, "Finish the brew").unwrap()[0].payload,
    )
    .unwrap();
    assert_eq!(
        event,
        json!({"type": "command_refused", "event_type": "command_refused", "command": "profile/set", "reason": "Finish the brew"})
    );
    // Not a command topic: nothing to publish.
    let state = format!("crema/{ID}/state");
    assert_eq!(
        mqtt_command_refused(&settings(), ID, &state, "x").unwrap(),
        vec![]
    );
    assert!(mqtt_command_refused(&settings(), "BAD ID", &topic, "x").is_err());
}

// ----- password -----

#[test]
fn a_password_is_twenty_unambiguous_characters_in_groups_of_four() {
    let bytes: Vec<u8> = (0..20).map(|n| n * 13).collect();
    let password = format_broker_password(&bytes).unwrap();
    assert_eq!(password.len(), 24);
    let groups: Vec<&str> = password.split('-').collect();
    assert_eq!(groups.len(), 5);
    assert!(groups.iter().all(|g| g.len() == 4));
    assert!(
        password
            .chars()
            .all(|c| c == '-' || PASSWORD_ALPHABET.contains(&(c as u8)))
    );
    for lookalike in ['0', '1', 'l', 'o'] {
        assert!(!PASSWORD_ALPHABET.contains(&(lookalike as u8)));
    }
    assert_eq!(
        format_broker_password(&[0; 20]).unwrap(),
        "2222-2222-2222-2222-2222"
    );
    assert_eq!(
        format_broker_password(&[255; 20]).unwrap(),
        "zzzz-zzzz-zzzz-zzzz-zzzz"
    );
    assert!(format_broker_password(&[0; 19]).is_err());
    assert!(format_broker_password(&[0; 21]).is_err());
    let mut distinct = PASSWORD_ALPHABET.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 32);
}

// ----- JSON bridges -----

#[test]
fn the_json_bridges_round_trip() {
    let request = json!({
        "settings": settings(),
        "machineId": ID,
        "inputs": inputs(),
    });
    let out: MqttPublished =
        serde_json::from_str(&mqtt_publications_json(&request.to_string()).unwrap()).unwrap();
    assert_eq!(topics(&out.publications), ["crema/de1-0042/state"]);
    let command = json!({
        "settings": settings(),
        "machineId": ID,
        "inputs": at(MachineState::Sleep, MqttReadiness::Asleep),
        "pinned": pinned(),
        "topic": "crema/de1-0042/power/set",
        "payload": b"ON",
        "retained": false,
    });
    let inbound = parse_mqtt_command_json(&command.to_string()).unwrap();
    assert_eq!(
        inbound,
        r#"{"type":"Run","content":{"command":{"type":"WakeIfAsleep"}}}"#
    );
    // Bytes cross undecoded, so broken UTF-8 reaches the core's strict check.
    let mut broken = command.clone();
    broken["payload"] = json!([b'O', 0xff, b'N']);
    let inbound: MqttInbound =
        serde_json::from_str(&parse_mqtt_command_json(&broken.to_string()).unwrap()).unwrap();
    assert_eq!(refused(&inbound), Some("The message isn't valid UTF-8"));
    // A byte that isn't one is malformed.
    broken["payload"] = json!([256]);
    assert!(parse_mqtt_command_json(&broken.to_string()).is_err());
    assert_eq!(
        mqtt_machine_id_json(r#"{"serial":"DE1-7"}"#).unwrap(),
        r#""de1-7""#
    );
    assert_eq!(mqtt_settings_check_json("{}").unwrap(), "null");
    assert!(mqtt_settings_check_json(r##"{"baseTopic":"#"}"##).is_err());
    assert!(mqtt_publications_json("{").is_err());
}

#[test]
fn only_a_mac_is_normalised_anything_else_is_hashed_verbatim() {
    let mac = machine_id(None, Some("aa:bb:cc:dd:ee:ff")).unwrap();
    assert_eq!(machine_id(None, Some("AA-BB-CC-DD-EE-FF")).unwrap(), mac);
    assert_eq!(machine_id(None, Some("aabbccddeeff")).unwrap(), mac);
    // Chromium's opaque ids: case and non-hex characters count.
    let a = machine_id(None, Some("qQ3+aB/cDeF0GhIjKlMnOp==")).unwrap();
    assert_ne!(
        machine_id(None, Some("Qq3+Ab/CdEf0gHiJkLmNoP==")).unwrap(),
        a
    );
    assert_ne!(
        machine_id(None, Some("qQ3/aB+cDeF0GhIjKlMnOp==")).unwrap(),
        a
    );
    assert_ne!(
        machine_id(None, Some("xQ3+aB/cDeF0GhIjKlMnOp==")).unwrap(),
        a
    );
    assert!(check_machine_id(&a).is_ok());
    // Not a MAC, though only its hex digits would be.
    assert_ne!(machine_id(None, Some("aa:bb:cc:dd:ee:ff:00")).unwrap(), mac);
    assert_eq!(machine_id(None, Some("")), None);
}

#[test]
fn the_link_constants_are_the_crate_limits_and_the_spec_timings() {
    let c = mqtt_link_constants();
    assert_eq!(c.max_payload as usize, MAX_PAYLOAD);
    assert_eq!(c.password_bytes as usize, PASSWORD_CHARS);
    assert_eq!(
        (
            c.max_packet,
            c.keep_alive_s,
            c.connect_timeout_s,
            c.id_poll_ms
        ),
        (4096, 30, 10, 3_000)
    );
    assert_eq!(c.commands_off, "Commands are off in Crema");
    assert_eq!(c.busy, "Not while the DE1 is busy");
    let json: serde_json::Value = serde_json::from_str(&mqtt_link_constants_json()).unwrap();
    assert_eq!(json["maxPayload"], 256);
    assert_eq!(json["stableSessionS"], 60);
    assert_eq!(json["commandsOff"], "Commands are off in Crema");
}

#[test]
fn a_retry_waits_two_seconds_doubling_to_a_minute() {
    let waits: Vec<u32> = (0..8).map(mqtt_retry_delay_s).collect();
    assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(mqtt_retry_delay_s(u32::MAX), 60);
}

#[test]
fn a_password_and_commands_stay_with_their_broker() {
    let at = |host: &str, port, tls| MqttBrokerAddress {
        host: host.into(),
        port,
        tls,
        path: None,
    };
    let carry = |from: Option<MqttBrokerAddress>, to| {
        let c = mqtt_broker_carry(&MqttBrokerChange {
            from,
            to,
            signed_in: true,
            signs_in: true,
        });
        assert_eq!(c.password, c.commands);
        c.password
    };
    let plain = at("broker.local", 1883, false);
    let tls = at("broker.local", 8883, true);
    assert!(carry(Some(plain.clone()), plain.clone()));
    assert!(carry(Some(plain.clone()), at(" Broker.LOCAL", 1883, false)));
    // Encrypted from now on, on whichever port.
    assert!(carry(Some(plain.clone()), tls.clone()));
    assert!(carry(Some(plain.clone()), at("broker.local", 1883, true)));
    // In the clear after TLS, another port, another host, or none before.
    assert!(!carry(Some(tls.clone()), plain.clone()));
    assert!(!carry(Some(tls.clone()), at("broker.local", 1883, false)));
    assert!(!carry(Some(tls.clone()), at("broker.local", 8884, true)));
    assert!(!carry(Some(plain.clone()), at("broker.local", 1884, false)));
    assert!(!carry(Some(plain.clone()), at("other.local", 1883, false)));
    assert!(!carry(Some(plain.clone()), at("other.local", 8883, true)));
    assert!(!carry(None, plain.clone()));
    // Another path is another broker behind the same proxy.
    let path = MqttBrokerAddress {
        path: Some("/other".into()),
        ..plain.clone()
    };
    assert!(!carry(Some(plain.clone()), path.clone()));
    // Moving to TLS too.
    let path_tls = MqttBrokerAddress {
        port: 8883,
        tls: true,
        ..path.clone()
    };
    assert!(!carry(Some(plain), path_tls.clone()));
    assert!(carry(Some(path), path_tls));
}

#[test]
fn commands_go_off_when_crema_stops_signing_in() {
    let at = r#"{"host":"broker.local","port":1883,"tls":false}"#;
    let carry = |signed_in: bool, signs_in: bool| {
        let json =
            format!(r#"{{"from":{at},"to":{at},"signedIn":{signed_in},"signsIn":{signs_in}}}"#);
        mqtt_broker_carry_json(&json).unwrap()
    };
    assert_eq!(carry(true, false), r#"{"password":true,"commands":false}"#);
    assert_eq!(carry(false, false), r#"{"password":true,"commands":true}"#);
    assert_eq!(carry(false, true), r#"{"password":true,"commands":true}"#);
}

/// #1351: only a device without the DE1 whose session was taken over stays
/// off the broker. Any other drop comes back on the usual back-off, so nothing
/// changes for a lone device.
#[test]
fn a_session_taken_over_comes_back_only_with_the_de1() {
    for attempt in [0, 3, u32::MAX] {
        let retry = Some(mqtt_retry_delay_s(attempt));
        assert_eq!(mqtt_after_drop(Some(0x8E), false, attempt), None);
        assert_eq!(mqtt_after_drop(Some(0x8E), true, attempt), retry);
        // No reason (the link just dropped), the broker shutting down, a
        // keep-alive timeout, the server moved.
        for reason in [None, Some(0x8B), Some(0x8D), Some(0x9D)] {
            for has_de1 in [false, true] {
                assert_eq!(mqtt_after_drop(reason, has_de1, attempt), retry);
            }
        }
    }
}

#[test]
fn every_crema_has_one_client_id_per_de1() {
    assert_eq!(mqtt_client_id("1234").unwrap(), "crema-1234");
    for bad in ["", "a/b", "a#", "+"] {
        assert!(mqtt_client_id(bad).is_err(), "{bad}");
    }
}

// ----- recipes -----

fn with_recipe(recipe: RecipeStatus) -> MqttInputs {
    MqttInputs {
        recipe: Some(recipe),
        ..inputs()
    }
}

fn closed(run_id: &str, completed: bool) -> RecipeStatus {
    RecipeStatus {
        last_run: Some(RecipeStatusRun {
            run_id: run_id.into(),
            name: "Example Drink".into(),
            completed,
        }),
        ..RecipeStatus::default()
    }
}

#[test]
fn a_recipe_is_armed_by_its_pinned_name_exactly() {
    for state in [MachineState::Idle, MachineState::Sleep] {
        let readiness = MqttReadiness::Ready;
        assert_eq!(
            command(&at(state, readiness), "recipe/set", " Other Drink\n"),
            MqttInbound::Run {
                command: MqttCommand::ArmRecipe {
                    id: "recipe:2".into()
                }
            }
        );
    }
    let idle = at(MachineState::Idle, MqttReadiness::Ready);
    // A profile's name isn't a recipe's, nor the other way round.
    for name in ["other drink", "Example Profile", ""] {
        assert!(
            refused(&command(&idle, "recipe/set", name)).is_some(),
            "{name:?}"
        );
    }
    assert!(refused(&command(&idle, "profile/set", "Other Drink")).is_some());
}

/// The recipe's own event has the reason too (Q8), from the core's refusals
/// and the shell's.
#[test]
fn a_refused_recipe_says_why_in_its_own_event() {
    let brewing = at(MachineState::Espresso, MqttReadiness::Brewing);
    let MqttInbound::Refused { publications, .. } = command(&brewing, "recipe/set", "Other Drink")
    else {
        panic!("not refused");
    };
    assert_eq!(
        topics(&publications),
        ["crema/de1-0042/event", "crema/de1-0042/event/recipe"]
    );
    let topic = format!("crema/{ID}/recipe/set");
    let shell = mqtt_command_refused(&settings(), ID, &topic, "Finish steaming first").unwrap();
    assert_eq!(shell.len(), 2);
    assert!(shell.iter().all(|p| !p.retain));
    let event: Value = serde_json::from_str(&shell[1].payload).unwrap();
    assert_eq!(event["event_type"], json!("recipe_refused"));
    assert_eq!(event["reason"], json!("Finish steaming first"));
}

/// Told once, as it closes; never one that closed before this connection,
/// as with a shot.
#[test]
fn a_closed_recipe_is_told_once_and_never_late() {
    let events = |prev: &MqttMemory, now: &MqttInputs| {
        let out = mqtt_publications(&settings(), ID, prev, now).unwrap();
        let told: Vec<Value> = out
            .publications
            .iter()
            .filter(|p| p.topic.ends_with("/event/recipe"))
            .map(|p| serde_json::from_str(&p.payload).unwrap())
            .collect();
        (told, out.memory)
    };
    let (told, memory) = events(&MqttMemory::default(), &with_recipe(closed("run:1", true)));
    assert!(told.is_empty(), "closed before the connection");
    let (told, memory) = events(&memory, &with_recipe(closed("run:2", true)));
    assert_eq!(
        told,
        [
            json!({"type": "recipe_completed", "event_type": "recipe_completed", "id": "run:2", "recipe": "Example Drink"})
        ]
    );
    let (told, memory) = events(&memory, &with_recipe(closed("run:2", true)));
    assert!(told.is_empty(), "once");
    let (told, _) = events(&memory, &with_recipe(closed("run:3", false)));
    assert_eq!(told[0]["type"], json!("recipe_ended"));
}

/// The broker keeps the state from before a restart or a lost connection:
/// the first publish of the next one says what is armed now, or nothing, and
/// the select shows no recipe that isn't.
#[test]
fn a_new_connection_says_what_is_really_armed() {
    let gone = MqttInputs {
        recipe: Some(RecipeStatus::default()),
        ..inputs()
    };
    for (now, armed) in [(inputs(), json!("Example Drink")), (gone, Value::Null)] {
        let out = mqtt_publications(&settings(), ID, &MqttMemory::default(), &now).unwrap();
        let state = out
            .publications
            .iter()
            .find(|p| p.topic.ends_with("/state"))
            .expect("the state goes out at once");
        assert!(state.retain);
        let state: Value = serde_json::from_str(&state.payload).unwrap();
        assert_eq!(state["recipe"], armed);
    }
}

#[test]
fn the_state_carries_the_recipe_and_its_step_unless_names_are_off() {
    let state = |s: &MqttSettings, now: &MqttInputs| -> Value {
        serde_json::from_str(&state_payload(s, now)).unwrap()
    };
    let on = state(&settings(), &inputs());
    assert_eq!(on["recipe"], json!("Example Drink"));
    assert_eq!(on["recipe_step"], json!("Shot · 1 of 2"));
    let unnamed = MqttSettings {
        include_names: false,
        ..settings()
    };
    let off = state(&unnamed, &inputs());
    assert_eq!(
        (&off["recipe"], &off["recipe_step"]),
        (&Value::Null, &Value::Null)
    );
    let none = MqttInputs {
        recipe: None,
        ..inputs()
    };
    assert_eq!(state(&settings(), &none)["recipe"], Value::Null);
    // The select goes with the names, the commands, or the last pin.
    let select = |s: &MqttSettings, menus: &MqttMenus| {
        ha_discovery(s, ID, &machine(), menus)
            .unwrap()
            .into_iter()
            .find(|p| p.topic.contains("/select/") && p.topic.ends_with("/recipe/config"))
            .is_some_and(|p| !p.payload.is_empty())
    };
    let no_commands = MqttSettings {
        commands: false,
        ..settings()
    };
    assert!(select(&settings(), &pinned()));
    assert!(!select(&unnamed, &pinned()));
    assert!(!select(&no_commands, &pinned()));
    assert!(!select(&settings(), &MqttMenus::default()));
}

/// A Bengle zeroing its pumps or in one of its own errors isn't ready, and
/// a DE1's errors read as before.
#[test]
fn a_bengle_that_cant_brew_isnt_ready() {
    let readiness = |now: &MqttInputs| {
        let state: Value = serde_json::from_str(&state_payload(&settings(), now)).unwrap();
        state["readiness"].clone()
    };
    let mut now = at(MachineState::Busy, MqttReadiness::Ready);
    now.substate = Some(SubState::PumpZeroing);
    assert_eq!(readiness(&now), "not-ready");
    now.substate = Some(SubState::ErrorPumpSilent);
    assert_eq!(readiness(&now), "not-ready");
    now.substate = Some(SubState::ErrorNoAc);
    assert_eq!(readiness(&now), "ready");
}
