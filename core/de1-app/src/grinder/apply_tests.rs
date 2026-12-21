//! The apply queue through the core: what starts a write, every hold that
//! stops one, the order, the outcomes and Undo. A Motto 80 is simulated
//! from its JSON messages; no radio.

use de1_domain::{GrinderApplyTarget, GrinderSyncSettings, PresetRef, ShotBean, ShotSelections};
use de1_grinder::bookoo_motto80::{self, FrameReassembler, encode};

use super::*;
use crate::event::{Command, Source};

const NAME: &str = "BOOKOO MT80 00000000";
const MOTTO: &str = "grinder:motto";
const BAG: &str = "bean:placeholder";

/// An idle reading at `rpm` / `feed` on `preset` (-1 = manual).
fn reading(state: &str, rpm: u32, feed: u32, preset: i8) -> String {
    format!(
        r#"{{"broadcast":{{"periodInfo":{{"feedingRpm":{feed},"bladeGap":480,"grindRpm":{rpm},"humidity":30,"devState":"{state}","netState":"CONNECTED","totalGrinds":1,"selectPreset":{preset}}}}}}}"#
    )
}

fn idle(rpm: u32) -> String {
    reading("IDLE", rpm, 40, -1)
}

const BASE: &str = r#"{"broadcast":{"baseInfo":{"releaseVer":103111020,"snCode":"SN0000000PLACE00","wifiName":"PLACEHOLDER"}}}"#;
const PRESETS: &str = r#"{"response":{"grindPreset":{"result":"success","data":[{"uid":"0123456789abcdef0123456789abcdef","name":"Espresso","note":"","bladeGap":300,"feedingRpm":30,"grindRpm":1200,"totalGrinds":3,"index":2}]}}}"#;

fn ok_reply(key: &str, value: i64) -> String {
    format!(r#"{{"response":{{"geneSetting":{{"result":"success","data":{{"{key}":{value}}}}}}}}}"#)
}

fn feed(core: &mut CremaCore, message: &str, now: u64) -> CoreOutput {
    let mut all = CoreOutput::default();
    for f in encode(message.as_bytes(), 1, 20) {
        let out = core.on_notification(Source::GrinderNotify, &f, now);
        all.events.extend(out.events);
        all.commands.extend(out.commands);
    }
    all
}

/// The logical messages in an output's grinder writes.
fn sent(out: &CoreOutput) -> Vec<String> {
    let mut r = FrameReassembler::default();
    let mut msgs = Vec::new();
    for c in &out.commands {
        if let Command::WriteGrinder { data, .. } = c
            && let Some(done) = r.feed(data, 0).expect("valid frame")
        {
            msgs.push(String::from_utf8(done).expect("utf8"));
        }
    }
    msgs
}

/// The setting writes only (not the preset export).
fn setting_writes(out: &CoreOutput) -> Vec<String> {
    sent(out)
        .into_iter()
        .filter(|m| m.contains("geneSetting"))
        .collect()
}

fn applies(out: &CoreOutput) -> Vec<&GrinderApplyView> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::GrinderApply { apply } => Some(apply),
            _ => None,
        })
        .collect()
}

fn selections(bean: &str, grinder: &str) -> ShotSelections {
    ShotSelections {
        bean: Some(ShotBean {
            bean_id: Some(bean.into()),
            name: "Placeholder Blend".into(),
            ..ShotBean::default()
        }),
        grinder_id: Some(grinder.into()),
        ..ShotSelections::default()
    }
}

fn target(settings: GrinderSyncSettings) -> GrinderApplyTarget {
    GrinderApplyTarget {
        bean_id: BAG.into(),
        grinder_id: MOTTO.into(),
        grinder_name: "Motto 80".into(),
        family: None,
        recipe_id: None,
        model: None,
        settings,
    }
}

const RECIPE: &str = "recipe:placeholder";

/// A recipe pick's target, with nothing from the bag.
fn recipe_target(settings: GrinderSyncSettings) -> GrinderApplyTarget {
    GrinderApplyTarget {
        bean_id: String::new(),
        recipe_id: Some(RECIPE.into()),
        model: Some(MODEL.into()),
        ..target(settings)
    }
}

const MODEL: &str = "bookoo-motto-80";

/// The recipe's one submission, as the shells make it.
fn pick(core: &mut CremaCore, target: GrinderApplyTarget, now: u64) -> CoreOutput {
    core.grinder_pick_recipe(
        RecipeGrinderPick {
            target: Some(target),
            ..RecipeGrinderPick::default()
        },
        now,
    )
}

/// Brew has `recipe` selected, with a Motto 80 active.
fn select(core: &mut CremaCore, recipe: Option<&str>) {
    core.set_brew_recipe(recipe.map(str::to_owned), Some(MODEL.into()));
}

/// [`ready`], with the recipe selected on Brew.
fn recipe_ready() -> CremaCore {
    let mut core = ready();
    select(&mut core, Some(RECIPE));
    core
}

fn rpm(grind: Option<u32>, feed: Option<u32>) -> GrinderSyncSettings {
    GrinderSyncSettings {
        grind_rpm: grind,
        feed_rpm: feed,
        ..GrinderSyncSettings::default()
    }
}

/// Connected and handshaken, nothing else.
fn connected() -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_grinder(NAME, &[]).expect("a Motto");
    core.grinder_subscribed(20, 0);
    core
}

/// Switched on, linked, the bag and grinder selected, firmware confirmed,
/// idle at 900 rpm / 40 feed in manual mode, the preset export answered.
fn ready() -> CremaCore {
    let mut core = connected();
    core.set_grinder_apply_enabled(true);
    core.set_grinder_link(Some(MOTTO.into()));
    core.set_shot_selections(selections(BAG, MOTTO));
    feed(&mut core, BASE, 100);
    feed(&mut core, &idle(900), 200);
    feed(&mut core, PRESETS, 300);
    feed(&mut core, &idle(900), 400);
    core
}

// ── What starts a write ──

#[test]
fn nothing_writes_on_start_connect_or_reconnect_alone() {
    let mut core = ready();
    let mut all = Vec::new();
    for t in (500..3_000).step_by(200) {
        all.extend(setting_writes(&feed(&mut core, &idle(900), t)));
    }
    core.disconnect_grinder();
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 3_000);
    for (i, m) in [BASE.to_owned(), idle(900), PRESETS.to_owned(), idle(900)]
        .iter()
        .enumerate()
    {
        all.extend(setting_writes(&feed(&mut core, m, 3_100 + i as u64 * 100)));
    }
    assert!(all.is_empty(), "{all:?}");
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NothingWaiting));
}

#[test]
fn a_pick_sends_what_differs_and_reports_it() {
    let mut core = ready();
    let out = core.grinder_apply(target(rpm(Some(1_200), Some(40))), 500);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":1200}}}}"#],
        "the feed already matches"
    );
    let [pending] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(pending.status, GrinderApplyStatus::Pending);
    assert_eq!(pending.message, "Setting Motto 80 to 1200 rpm");
    assert!(!pending.can_undo);
    // Nothing more until the reply.
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
    let out = feed(&mut core, &ok_reply("grindRpm", 1_200), 700);
    let [done] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(done.status, GrinderApplyStatus::Applied);
    assert_eq!(done.message, "Motto 80 set to 1200 rpm");
    assert!(done.can_undo);
    assert!(!done.undo);
    assert!(setting_writes(&feed(&mut core, &idle(1_200), 800)).is_empty());
}

#[test]
fn nothing_differs_nothing_is_sent_or_said() {
    let mut core = ready();
    let out = core.grinder_apply(target(rpm(Some(900), Some(40))), 500);
    assert!(sent(&out).is_empty());
    assert!(applies(&out).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NothingWaiting));
}

#[test]
fn the_preset_goes_first_then_each_speed_after_a_reply_and_a_fresh_reading() {
    let mut core = ready();
    let t = target(GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 2,
            uid: Some("0123456789abcdef0123456789abcdef".into()),
            name: Some("Espresso".into()),
        }),
        grind_rpm: Some(1_100),
        feed_rpm: Some(35),
        ..GrinderSyncSettings::default()
    });
    let out = core.grinder_apply(t, 500);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"selectPreset":2}}}}"#]
    );
    assert_eq!(
        applies(&out)[0].message,
        "Setting Motto 80 to preset \u{2018}Espresso\u{2019}, 1100 rpm, feed 35 rpm"
    );
    let out = feed(&mut core, &ok_reply("selectPreset", 2), 600);
    assert!(
        setting_writes(&out).is_empty(),
        "waits for a reading after the reply"
    );
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NoFreshReading));
    let out = feed(&mut core, &reading("IDLE", 1_200, 30, 2), 700);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":1100}}}}"#]
    );
    feed(&mut core, &ok_reply("grindRpm", 1_100), 800);
    let out = feed(&mut core, &reading("IDLE", 1_100, 30, 2), 900);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"feedingRpm":35}}}}"#]
    );
    let out = feed(&mut core, &ok_reply("feedingRpm", 35), 1_000);
    assert_eq!(
        applies(&out)[0].message,
        "Motto 80 set to preset \u{2018}Espresso\u{2019}, 1100 rpm, feed 35 rpm"
    );
}

// ── Every hold, one at a time ──

/// One hold applied to a ready core, and how to lift it.
/// One hold applied to a ready core, the reading it sends while held, and
/// how to lift it.
type Hold = (
    &'static str,
    ApplyHold,
    fn(&mut CremaCore),
    &'static str,
    fn(&mut CremaCore),
);

const IDLE_900: &str = r#"{"broadcast":{"periodInfo":{"feedingRpm":40,"bladeGap":480,"grindRpm":900,"humidity":30,"devState":"IDLE","netState":"CONNECTED","totalGrinds":1,"selectPreset":-1}}}"#;
const GRINDING_900: &str = r#"{"broadcast":{"periodInfo":{"feedingRpm":40,"bladeGap":480,"grindRpm":900,"humidity":30,"devState":"GRINDING","netState":"CONNECTED","totalGrinds":1,"selectPreset":-1}}}"#;

const HOLDS: [Hold; 6] = [
    (
        "off",
        ApplyHold::NothingWaiting,
        |c| {
            c.set_grinder_apply_enabled(false);
        },
        IDLE_900,
        |c| {
            c.set_grinder_apply_enabled(true);
        },
    ),
    (
        "not linked",
        ApplyHold::NotLinked,
        |c| {
            c.set_grinder_link(None);
        },
        IDLE_900,
        |c| {
            c.set_grinder_link(Some(MOTTO.into()));
        },
    ),
    (
        "linked to another grinder record",
        ApplyHold::NotLinked,
        |c| {
            c.set_grinder_link(Some("grinder:other".into()));
        },
        IDLE_900,
        |c| {
            c.set_grinder_link(Some(MOTTO.into()));
        },
    ),
    (
        "grinding",
        ApplyHold::Gate(GrinderWriteRefused::NotIdle),
        |c| {
            feed(c, GRINDING_900, 450);
        },
        GRINDING_900,
        // The next idle reading lifts it.
        |_| {},
    ),
    (
        "firmware flash",
        ApplyHold::Gate(GrinderWriteRefused::FirmwareUpdating),
        |c| c.firmware_lock_override = true,
        IDLE_900,
        |c| c.firmware_lock_override = false,
    ),
    (
        "read-only mirror",
        ApplyHold::NothingWaiting,
        |c| c.set_read_only(true),
        IDLE_900,
        |c| c.set_read_only(false),
    ),
];

#[test]
fn every_hold_stops_the_write_until_it_lifts() {
    for (name, hold, set, held_reading, lift) in HOLDS {
        let mut core = ready();
        set(&mut core);
        let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
        assert!(setting_writes(&out).is_empty(), "{name}: sent at the pick");
        let out = feed(&mut core, held_reading, 600);
        assert!(setting_writes(&out).is_empty(), "{name}: sent at a reading");
        assert_eq!(core.grinder_apply_hold(), Some(hold), "{name}");
        lift(&mut core);
        let out = feed(&mut core, &idle(900), 700);
        let writes = setting_writes(&out);
        if matches!(hold, ApplyHold::NothingWaiting) {
            // Off and a mirror don't keep the request: nothing goes later.
            assert!(writes.is_empty(), "{name}: kept the request");
        } else {
            assert_eq!(writes.len(), 1, "{name}: not sent once lifted");
        }
    }
}

#[test]
fn the_core_starts_switched_off() {
    let mut core = connected();
    core.set_grinder_link(Some(MOTTO.into()));
    core.set_shot_selections(selections(BAG, MOTTO));
    feed(&mut core, BASE, 100);
    feed(&mut core, &idle(900), 200);
    feed(&mut core, PRESETS, 300);
    assert!(!core.grinder_apply_enabled());
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 400);
    assert!(sent(&out).is_empty());
    assert!(applies(&out).is_empty());
    assert!(setting_writes(&feed(&mut core, &idle(900), 500)).is_empty());
}

#[test]
fn nothing_goes_before_the_firmware_is_confirmed() {
    let mut core = connected();
    core.set_grinder_apply_enabled(true);
    core.set_grinder_link(Some(MOTTO.into()));
    core.set_shot_selections(selections(BAG, MOTTO));
    feed(&mut core, &idle(900), 100);
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 200);
    assert!(sent(&out).is_empty());
    assert!(applies(&out).is_empty(), "nothing judged yet");
    assert_eq!(
        core.grinder_apply_hold(),
        Some(ApplyHold::Gate(GrinderWriteRefused::FirmwareUnconfirmed))
    );
    // Confirmed: the export goes first, then the write.
    let out = feed(&mut core, BASE, 300);
    assert!(sent(&out).iter().any(|m| m.contains("grindPreset")));
    assert!(setting_writes(&out).is_empty(), "one request at a time");
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
    let out = feed(&mut core, &idle(900), 400);
    assert!(sent(&out).is_empty());
    let mut writes = setting_writes(&feed(&mut core, PRESETS, 500));
    writes.extend(setting_writes(&feed(&mut core, &idle(900), 600)));
    assert_eq!(writes.len(), 1);
}

#[test]
fn a_grinding_grinder_gets_it_when_it_comes_back_to_idle() {
    let mut core = ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(
        applies(&out)[0].status,
        GrinderApplyStatus::Pending,
        "the chip says it waits"
    );
    for t in (600..2_000).step_by(200) {
        let out = feed(&mut core, &reading("GRINDING", 900, 40, -1), t);
        assert!(setting_writes(&out).is_empty(), "never while grinding");
        assert!(applies(&out).is_empty(), "said once");
    }
    let out = feed(&mut core, &idle(900), 2_100);
    assert_eq!(setting_writes(&out).len(), 1);
}

#[test]
fn a_pick_waiting_for_the_grinder_goes_when_it_connects() {
    let mut core = CremaCore::new();
    core.set_grinder_apply_enabled(true);
    core.set_shot_selections(selections(BAG, MOTTO));
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 100);
    assert!(sent(&out).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NotLinked));
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 200);
    core.set_grinder_link(Some(MOTTO.into()));
    feed(&mut core, BASE, 300);
    feed(&mut core, &idle(900), 400);
    let mut writes = setting_writes(&feed(&mut core, PRESETS, 500));
    writes.extend(setting_writes(&feed(&mut core, &idle(900), 600)));
    assert_eq!(writes.len(), 1);
}

// ── The selection ──

#[test]
fn a_selection_change_drops_it_and_a_pick_landing_part_by_part_keeps_it() {
    // The pick lands a part at a time: the bag, then the grinder.
    let mut core = ready();
    core.set_shot_selections(selections("bean:previous", "grinder:other"));
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::SelectionDiffers));
    core.set_shot_selections(selections(BAG, "grinder:other"));
    // A stale push of the same parts again changes nothing.
    core.set_shot_selections(selections(BAG, "grinder:other"));
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::SelectionDiffers));
    core.set_shot_selections(selections(BAG, MOTTO));
    assert_eq!(setting_writes(&feed(&mut core, &idle(900), 600)).len(), 1);

    // The bag alone differs.
    let mut core = ready();
    core.set_shot_selections(selections("bean:previous", MOTTO));
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::SelectionDiffers));
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());

    // Another bag picked before it went: dropped, and the chip cleared.
    let mut core = ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
    core.set_shot_selections(selections("bean:another", MOTTO));
    let out = feed(&mut core, &idle(900), 600);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    core.set_shot_selections(selections(BAG, MOTTO));
    assert!(
        setting_writes(&feed(&mut core, &idle(900), 700)).is_empty(),
        "gone for good"
    );

    // Another grinder: dropped too.
    let mut core = ready();
    core.set_grinder_link(None);
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    core.set_shot_selections(selections(BAG, "grinder:other"));
    core.set_shot_selections(selections(BAG, MOTTO));
    core.set_grinder_link(Some(MOTTO.into()));
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
}

#[test]
fn a_new_pick_replaces_a_waiting_one() {
    let mut core = ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    let out = core.grinder_apply(target(rpm(None, Some(30))), 550);
    assert_eq!(
        applies(&out)
            .iter()
            .map(|a| a.status.clone())
            .collect::<Vec<_>>(),
        [GrinderApplyStatus::Dropped, GrinderApplyStatus::Pending]
    );
    let out = feed(&mut core, &idle(900), 600);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"feedingRpm":30}}}}"#]
    );
}

#[test]
fn a_pick_replacing_one_mid_write_waits_for_its_reply_and_a_fresh_reading() {
    let mut core = ready();
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(setting_writes(&out).len(), 1);
    let out = core.grinder_apply(target(rpm(Some(1_200), Some(30))), 550);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::InFlight));
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    // The reading after the reply shows 1200: only the feed is left.
    let out = feed(&mut core, &reading("IDLE", 1_200, 40, -1), 700);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"feedingRpm":30}}}}"#]
    );
}

// ── Outcomes ──

#[test]
fn a_rejected_write_ends_it_and_shows_the_grinders_reason() {
    let mut core = ready();
    core.grinder_apply(target(rpm(Some(1_200), Some(30))), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    feed(&mut core, &idle(1_200), 700);
    let out = feed(
        &mut core,
        r#"{"response":{"geneSetting":{"result":"fail","error":{"code":"INVALID_STATE"}}}}"#,
        800,
    );
    let [failed] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(
        failed.status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::Rejected {
                error: de1_grinder::GrinderWriteError::InvalidState
            }
        }
    );
    assert_eq!(
        failed.message,
        "Couldn't set Motto 80: it can't take a change right now"
    );
    assert!(failed.can_undo, "the speed it did set can be undone");
    assert!(setting_writes(&feed(&mut core, &idle(1_200), 900)).is_empty());
}

#[test]
fn a_speed_out_of_range_is_clamped_and_the_valid_parts_still_go() {
    let mut core = ready();
    let out = core.grinder_apply(target(rpm(Some(1_600), Some(30))), 500);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":1500}}}}"#]
    );
    assert_eq!(
        applies(&out)[0].message,
        "Setting Motto 80 to 1500 rpm, feed 30 rpm"
    );
    feed(&mut core, &ok_reply("grindRpm", 1_500), 600);
    let out = feed(&mut core, &idle(1_500), 700);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"feedingRpm":30}}}}"#]
    );
}

#[test]
fn an_unanswered_write_ends_the_link_and_is_never_retried() {
    let mut core = ready();
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(setting_writes(&out).len(), 1);
    core.grinder_frame_written(500);
    let mut events = Vec::new();
    for t in (600..7_200).step_by(200) {
        events.extend(feed(&mut core, &idle(900), t).events);
        events.extend(core.on_tick(t + 50).events);
    }
    let failed: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::GrinderApply { apply } => Some(apply),
            _ => None,
        })
        .collect();
    assert_eq!(failed.len(), 1, "{events:?}");
    assert_eq!(
        failed[0].status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::Unanswered
        }
    );
    assert_eq!(failed[0].message, "Couldn't set Motto 80: it didn't answer");
    // The shell drops the link and reconnects: nothing is sent again.
    core.disconnect_grinder();
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 8_000);
    let mut all = Vec::new();
    for (i, m) in [
        BASE.to_owned(),
        idle(900),
        PRESETS.to_owned(),
        idle(900),
        idle(900),
    ]
    .iter()
    .enumerate()
    {
        all.extend(setting_writes(&feed(&mut core, m, 8_100 + i as u64 * 100)));
    }
    assert!(all.is_empty(), "{all:?}");
}

#[test]
fn a_drop_mid_apply_fails_it_and_a_waiting_one_survives() {
    let mut core = ready();
    core.grinder_apply(target(rpm(Some(1_200), Some(30))), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    let out = core.disconnect_grinder();
    let [failed] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(
        failed.status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::Disconnected
        }
    );
    assert!(failed.can_undo);
}

// ── Undo ──

fn applied_1200() -> CremaCore {
    let mut core = ready();
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    feed(&mut core, &idle(1_200), 700);
    core
}

#[test]
fn undo_puts_back_what_the_apply_changed() {
    let mut core = applied_1200();
    let out = core.grinder_apply_undo(800);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#]
    );
    assert_eq!(applies(&out)[0].message, "Putting Motto 80 back to 900 rpm");
    let out = feed(&mut core, &ok_reply("grindRpm", 900), 900);
    let [done] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(done.message, "Motto 80 back to 900 rpm");
    assert!(done.undo);
    assert!(!done.can_undo, "no Undo of the Undo");
    // Used up.
    assert!(core.grinder_apply_undo(1_000).events.is_empty());
}

#[test]
fn undo_leaves_a_change_made_on_the_grinder_since() {
    let mut core = applied_1200();
    feed(&mut core, &idle(1_000), 750);
    let out = core.grinder_apply_undo(800);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
}

#[test]
fn undo_waits_for_idle_and_goes_through_every_hold() {
    let mut core = applied_1200();
    feed(&mut core, &reading("GRINDING", 1_200, 40, -1), 750);
    let out = core.grinder_apply_undo(800);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
    assert_eq!(setting_writes(&feed(&mut core, &idle(1_200), 900)).len(), 1);
    // Off: no Undo at all.
    let mut core = applied_1200();
    core.set_grinder_apply_enabled(false);
    core.set_grinder_apply_enabled(true);
    assert!(core.grinder_apply_undo(800).events.is_empty());
    // A mirror never writes.
    let mut core = applied_1200();
    core.set_read_only(true);
    assert!(sent(&core.grinder_apply_undo(800)).is_empty());
}

#[test]
fn undo_with_the_grinder_gone_says_so_and_stays() {
    let mut core = applied_1200();
    core.disconnect_grinder();
    let out = core.grinder_apply_undo(800);
    assert!(matches!(
        applies(&out)[0].status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::Disconnected
        }
    ));
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 900);
    core.set_grinder_link(Some(MOTTO.into()));
    feed(&mut core, BASE, 1_000);
    feed(&mut core, &idle(1_200), 1_100);
    feed(&mut core, PRESETS, 1_200);
    feed(&mut core, &idle(1_200), 1_300);
    assert_eq!(setting_writes(&core.grinder_apply_undo(1_400)).len(), 1);
}

/// #1099 review: an apply's frames say so, so a shell with a write queue can
/// recheck the switch and the bag when they reach its head. One it held back
/// whole frees the grinder's request slot and drops the apply: the next pick
/// goes, and no reply deadline ends the link.
#[test]
fn an_apply_write_the_shell_withholds_frees_the_slot_and_drops_the_apply() {
    let mut core = ready();
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    let tags: Vec<bool> = out
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteGrinder { apply, .. } => Some(*apply),
            _ => None,
        })
        .collect();
    assert!(!tags.is_empty() && tags.iter().all(|a| *a), "{tags:?}");
    // The handshake and the preset export aren't an apply's.
    let mut fresh = CremaCore::new();
    fresh.connect_grinder(NAME, &[]);
    let handshake = fresh.grinder_subscribed(20, 0);
    assert!(
        handshake
            .commands
            .iter()
            .all(|c| !matches!(c, Command::WriteGrinder { apply: true, .. }))
    );
    let out = core.grinder_write_withheld();
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NothingWaiting));
    assert_eq!(core.grinder_writes_allowed(), Ok(()), "the slot is free");
    // Nothing more to withhold.
    assert!(core.grinder_write_withheld().events.is_empty());
    // The next pick goes at once, and no deadline kills the link.
    let out = core.grinder_apply(target(rpm(Some(1_100), None)), 600);
    assert_eq!(setting_writes(&out).len(), 1);
    assert!(core.grinder.live);
}

const OTHER_BASE: &str = r#"{"broadcast":{"baseInfo":{"releaseVer":103111020,"snCode":"SN0000000OTHER00","wifiName":"PLACEHOLDER"}}}"#;
const NO_SERIAL_BASE: &str =
    r#"{"broadcast":{"baseInfo":{"releaseVer":103111020,"wifiName":"PLACEHOLDER"}}}"#;

/// Disconnect, then connect a Motto that reports `base`, linked to the same
/// record, idle at 1200 rpm with its presets read. What it sent.
fn reconnect(core: &mut CremaCore, base: &str, t0: u64) -> Vec<String> {
    core.disconnect_grinder();
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, t0);
    core.set_grinder_link(Some(MOTTO.into()));
    let idle_1200 = idle(1_200);
    run(
        core,
        &[base, idle_1200.as_str(), PRESETS, idle_1200.as_str()],
        t0 + 100,
    )
}

/// #1099 review: Undo survives a disconnect, but a second Motto linked to
/// the same record is another physical grinder: Undo never writes the first
/// one's old speeds to it. It stays for the grinder it wrote to.
#[test]
fn undo_goes_only_to_the_grinder_the_apply_wrote_to() {
    let mut core = applied_1200();
    let _ = reconnect(&mut core, OTHER_BASE, 1_000);
    let out = core.grinder_apply_undo(2_000);
    assert!(setting_writes(&out).is_empty(), "{out:?}");
    assert_eq!(
        applies(&out)[0].status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::AnotherGrinder
        }
    );
    assert_eq!(
        applies(&out)[0].message,
        "Couldn't put Motto 80 back: another grinder is connected"
    );
    // Nor to one that never says who it is: the last grinder's serial ended
    // with its link.
    let mut core = applied_1200();
    let _ = reconnect(&mut core, NO_SERIAL_BASE, 1_000);
    let out = core.grinder_apply_undo(2_000);
    assert!(setting_writes(&out).is_empty(), "{out:?}");
    assert_eq!(
        applies(&out)[0].status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::AnotherGrinder
        }
    );
    // An Undo already waiting when the grinders change waits for its own.
    let mut core = applied_1200();
    feed(&mut core, &reading("GRINDING", 1_200, 40, -1), 750);
    core.grinder_apply_undo(800);
    let other = reconnect(&mut core, OTHER_BASE, 1_000);
    assert!(
        other.iter().all(|m| !m.contains("geneSetting")),
        "{other:?}"
    );
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NotLinked));
    assert!(setting_writes(&feed(&mut core, &idle(1_200), 1_900)).is_empty());
    // Its own grinder back: the Undo goes.
    let own = reconnect(&mut core, BASE, 2_000);
    let writes: Vec<&String> = own.iter().filter(|m| m.contains("geneSetting")).collect();
    assert_eq!(
        writes,
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#]
    );
}

/// A grinder that never reported a serial can't be told from another one:
/// its Undo ends with the connection (and a waiting one is dropped).
#[test]
fn undo_for_a_grinder_without_a_serial_ends_with_the_connection() {
    let start = |core: &mut CremaCore| {
        core.set_grinder_apply_enabled(true);
        core.set_grinder_link(Some(MOTTO.into()));
        core.set_shot_selections(selections(BAG, MOTTO));
        let idle_900 = idle(900);
        run(
            core,
            &[
                NO_SERIAL_BASE,
                idle_900.as_str(),
                PRESETS,
                idle_900.as_str(),
            ],
            100,
        );
        core.grinder_apply(target(rpm(Some(1_200), None)), 500);
        feed(core, &ok_reply("grindRpm", 1_200), 600);
        feed(core, &idle(1_200), 700);
    };
    let mut core = connected();
    start(&mut core);
    // On the same connection it still works.
    assert_eq!(setting_writes(&core.grinder_apply_undo(800)).len(), 1);
    let mut core = connected();
    start(&mut core);
    let _ = reconnect(&mut core, NO_SERIAL_BASE, 1_000);
    assert!(
        core.grinder_apply_undo(2_000).events.is_empty(),
        "no Undo left"
    );
    // One tapped while it was grinding is dropped with the link.
    let mut core = connected();
    start(&mut core);
    feed(&mut core, &reading("GRINDING", 1_200, 40, -1), 750);
    core.grinder_apply_undo(800);
    let after = reconnect(&mut core, NO_SERIAL_BASE, 1_000);
    assert!(
        after.iter().all(|m| !m.contains("geneSetting")),
        "{after:?}"
    );
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NothingWaiting));
}

// ── Brew's Save ──

#[test]
fn the_live_settings_name_the_preset_and_only_what_it_can_set() {
    let mut core = ready();
    feed(&mut core, &reading("IDLE", 1_200, 30, 2), 500);
    let s = core.grinder_live_settings().expect("live");
    assert_eq!(
        s.preset,
        Some(PresetRef {
            index: 2,
            uid: Some("0123456789abcdef0123456789abcdef".into()),
            name: Some("Espresso".into())
        })
    );
    assert_eq!(s.grind_rpm, Some(1_200));
    assert_eq!(s.feed_rpm, Some(30));
    // Before the firmware is confirmed it can set nothing: nothing to save.
    let mut core = connected();
    feed(&mut core, &idle(900), 100);
    assert_eq!(core.grinder_live_settings(), None);
    core.disconnect_grinder();
    assert_eq!(core.grinder_live_settings(), None);
    let _ = bookoo_motto80::MODEL;
}

#[test]
fn undo_tapped_before_a_reading_shows_the_change_still_works() {
    let mut core = ready();
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    let out = feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    assert!(applies(&out)[0].can_undo);
    // The last reading still says 900: the echo is what holds.
    let out = core.grinder_apply_undo(650);
    assert!(sent(&out).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NoFreshReading));
    let out = feed(&mut core, &idle(1_200), 700);
    assert_eq!(
        setting_writes(&out),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#]
    );
}

#[test]
fn nothing_is_judged_against_a_dead_links_last_reading() {
    let mut core = ready();
    // Silence: the link is dead, the last reading (900) stale.
    let mut dead = false;
    for t in (1_000..7_000).step_by(500) {
        dead |= core
            .on_tick(t)
            .events
            .iter()
            .any(|e| matches!(e, Event::GrinderLinkDead { .. }));
    }
    assert!(dead);
    // Already 900 by the stale reading: judged now, it would be dropped.
    let out = core.grinder_apply(target(rpm(Some(900), Some(30))), 7_000);
    assert!(sent(&out).is_empty());
    assert!(applies(&out).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NotLinked));
    // The reconnect finds the grinder elsewhere: the pick still goes.
    core.disconnect_grinder();
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 7_100);
    core.set_grinder_link(Some(MOTTO.into()));
    feed(&mut core, BASE, 7_200);
    feed(&mut core, &idle(1_000), 7_300);
    let mut writes = setting_writes(&feed(&mut core, PRESETS, 7_400));
    writes.extend(setting_writes(&feed(&mut core, &idle(1_000), 7_500)));
    assert_eq!(
        writes,
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#]
    );
}

#[test]
fn a_mirror_that_takes_over_drops_a_waiting_apply() {
    let mut core = ready();
    feed(&mut core, GRINDING_900, 450);
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
    core.set_read_only(true);
    let out = feed(&mut core, IDLE_900, 600);
    assert!(sent(&out).is_empty());
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    core.set_read_only(false);
    assert!(setting_writes(&feed(&mut core, IDLE_900, 700)).is_empty());
}

// ── Revalidated before every write (review round 1) ──

const ESPRESSO_UID: &str = "0123456789abcdef0123456789abcdef";

fn espresso(grind: Option<u32>, feed: Option<u32>) -> GrinderSyncSettings {
    GrinderSyncSettings {
        preset: Some(PresetRef {
            index: 2,
            uid: Some(ESPRESSO_UID.into()),
            name: Some("Espresso".into()),
        }),
        grind_rpm: grind,
        feed_rpm: feed,
        ..GrinderSyncSettings::default()
    }
}

/// Feed `msgs` from `t0`, 100 ms apart, collecting the setting writes.
fn run(core: &mut CremaCore, msgs: &[&str], t0: u64) -> Vec<String> {
    let mut writes = Vec::new();
    for (i, m) in msgs.iter().enumerate() {
        writes.extend(setting_writes(&feed(core, m, t0 + i as u64 * 100)));
    }
    writes
}

#[test]
fn a_link_from_an_earlier_connection_isnt_this_grinders() {
    // Linked on the first connection; the pick waits while it's away.
    let mut core = ready();
    core.disconnect_grinder();
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert!(sent(&out).is_empty());
    // Another Motto connects: the old link doesn't vouch for it.
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 600);
    let idle_900 = idle(900);
    let msgs = [BASE, idle_900.as_str(), PRESETS, idle_900.as_str()];
    assert!(run(&mut core, &msgs, 700).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NotLinked));
    // A link set while nothing is connected doesn't count either.
    let mut away = ready();
    away.disconnect_grinder();
    away.set_grinder_link(Some(MOTTO.into()));
    away.grinder_apply(target(rpm(Some(1_200), None)), 500);
    away.connect_grinder(NAME, &[]);
    away.grinder_subscribed(20, 600);
    assert!(run(&mut away, &msgs, 700).is_empty());
    // The shell links this connection's grinder: now it goes.
    core.set_grinder_link(Some(MOTTO.into()));
    assert_eq!(
        setting_writes(&feed(&mut core, &idle(900), 1_200)),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":1200}}}}"#]
    );
}

#[test]
fn undo_checks_the_latest_reading_not_the_echo() {
    let mut core = ready();
    core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    // Undo tapped right after the acknowledgment ...
    assert!(sent(&core.grinder_apply_undo(650)).is_empty());
    // ... and the next reading shows 1300, set on the grinder: it stands.
    let out = feed(&mut core, &idle(1_300), 700);
    assert!(setting_writes(&out).is_empty(), "{out:?}");
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
}

#[test]
fn a_preset_undo_never_carries_a_speed_onto_the_old_preset() {
    let mut core = ready();
    core.grinder_apply(target(espresso(Some(1_100), None)), 500);
    feed(&mut core, &ok_reply("selectPreset", 2), 600);
    let writes = run(&mut core, &[&reading("IDLE", 1_200, 30, 2)], 700);
    assert_eq!(
        writes,
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":1100}}}}"#]
    );
    feed(&mut core, &ok_reply("grindRpm", 1_100), 800);
    feed(&mut core, &reading("IDLE", 1_100, 30, 2), 900);
    // The feed turned to 50 on Espresso since.
    feed(&mut core, &reading("IDLE", 1_100, 50, 2), 1_000);
    let mut writes = setting_writes(&core.grinder_apply_undo(1_050));
    writes.extend(run(
        &mut core,
        &[
            &ok_reply("selectPreset", -1),
            &reading("IDLE", 1_000, 45, -1),
            &ok_reply("grindRpm", 900),
            &reading("IDLE", 900, 45, -1),
        ],
        1_100,
    ));
    assert_eq!(
        writes,
        [
            r#"{"request":{"geneSetting":{"op":"set","data":{"selectPreset":-1}}}}"#,
            r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#,
        ],
        "the grind goes back; Espresso's turned feed (50) isn't written onto manual mode"
    );
}

/// #1100: the link drops after the preset's write and before the speeds'.
/// What the apply left is the preset's own speeds, from the export of the
/// connection that ended, so the Undo gives the old ones back too.
#[test]
fn a_drop_after_the_preset_write_still_undoes_the_speeds() {
    let mut core = ready();
    core.grinder_apply(target(espresso(Some(1_100), None)), 500);
    feed(&mut core, BASE, 550);
    feed(&mut core, &ok_reply("selectPreset", 2), 600);
    core.disconnect_grinder();
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 1_000);
    core.set_grinder_link(Some(MOTTO.into()));
    let on_espresso = reading("IDLE", 1_200, 30, 2);
    run(
        &mut core,
        &[BASE, &on_espresso, PRESETS, &on_espresso],
        1_100,
    );
    let mut writes = setting_writes(&core.grinder_apply_undo(1_600));
    writes.extend(run(
        &mut core,
        &[
            &ok_reply("selectPreset", -1),
            &reading("IDLE", 1_000, 45, -1),
            &ok_reply("grindRpm", 900),
            &reading("IDLE", 900, 45, -1),
            &ok_reply("feedingRpm", 40),
        ],
        1_700,
    ));
    assert_eq!(
        writes,
        [
            r#"{"request":{"geneSetting":{"op":"set","data":{"selectPreset":-1}}}}"#,
            r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#,
            r#"{"request":{"geneSetting":{"op":"set","data":{"feedingRpm":40}}}}"#,
        ]
    );
}

#[test]
fn a_change_on_the_grinder_mid_apply_drops_the_steps_left() {
    let mut core = ready();
    core.grinder_apply(target(espresso(None, Some(30))), 500);
    feed(&mut core, &ok_reply("selectPreset", 2), 600);
    // The next reading shows preset 4: the feed would land on it.
    let out = feed(&mut core, &reading("IDLE", 1_000, 40, 4), 700);
    assert!(setting_writes(&out).is_empty(), "{out:?}");
    let [failed] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(
        failed.status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::ChangedOnGrinder
        }
    );
    assert_eq!(
        failed.message,
        "Couldn't set Motto 80: it was changed on the grinder"
    );
    assert!(failed.can_undo);
    // A speed turned between two speed writes stops it the same way.
    let mut core = ready();
    core.grinder_apply(target(rpm(Some(1_200), Some(30))), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    let out = feed(&mut core, &idle(1_250), 700);
    assert!(setting_writes(&out).is_empty());
    assert!(matches!(
        applies(&out)[0].status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::ChangedOnGrinder
        }
    ));
}

#[test]
fn a_preset_slot_waits_for_this_connections_export_and_a_failed_one_refuses_it() {
    // Before the export answers, the pick waits.
    let mut core = connected();
    core.set_grinder_apply_enabled(true);
    core.set_grinder_link(Some(MOTTO.into()));
    core.set_shot_selections(selections(BAG, MOTTO));
    feed(&mut core, BASE, 100);
    feed(&mut core, &idle(900), 200);
    let out = core.grinder_apply(target(espresso(Some(1_100), None)), 250);
    assert!(setting_writes(&out).is_empty());
    assert!(applies(&out).is_empty(), "not judged yet: {out:?}");
    assert_eq!(
        core.grinder_apply_hold(),
        Some(ApplyHold::Gate(GrinderWriteRefused::Busy)),
        "the export holds the request slot"
    );
    // The export fails: nothing goes, the speed included.
    let fail = r#"{"response":{"grindPreset":{"result":"fail","data":"INVALID_STATE"}}}"#;
    let mut out = feed(&mut core, fail, 300);
    let more = feed(&mut core, &idle(900), 400);
    out.events.extend(more.events);
    out.commands.extend(more.commands);
    assert!(setting_writes(&out).is_empty(), "{out:?}");
    let [failed] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(
        failed.message,
        "Couldn't set Motto 80: its presets couldn't be read to find preset \u{2018}Espresso\u{2019}"
    );
    // A speed-only pick still goes without the export.
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(setting_writes(&out).len(), 1);
    // An export from an earlier connection doesn't count: the reconnect
    // waits for its own.
    let mut core = ready();
    core.disconnect_grinder();
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 600);
    core.set_grinder_link(Some(MOTTO.into()));
    feed(&mut core, BASE, 700);
    core.grinder_apply(target(espresso(None, None)), 750);
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 800);
    assert!(run(&mut core, &[&reading("GRINDING", 900, 40, -1)], 900).is_empty());
    assert_eq!(
        run(&mut core, &[&idle(900), PRESETS, &idle(900)], 1_000),
        [r#"{"request":{"geneSetting":{"op":"set","data":{"selectPreset":2}}}}"#]
    );
}

#[test]
fn a_stored_preset_without_an_index_sends_nothing() {
    let mut core = ready();
    let out = core
        .grinder_apply_json(
            r#"{"beanId":"bean:placeholder","grinderId":"grinder:motto","grinderName":"Motto 80","settings":{"preset":{"name":"French Press"},"grindRpm":1200}}"#,
            500,
        )
        .expect("a target");
    assert!(
        setting_writes(&out).is_empty(),
        "no slot-0 write, and no speed onto whatever preset is selected: {out:?}"
    );
}

#[test]
fn undos_baseline_is_what_the_apply_set_not_the_next_reading() {
    // A preset-only apply: manual 900/40 to Espresso (stored 1200/30).
    let mut core = ready();
    core.grinder_apply(target(espresso(None, None)), 500);
    feed(&mut core, &ok_reply("selectPreset", 2), 600);
    // The feed turned to 50 before the first reading after the apply.
    feed(&mut core, &reading("IDLE", 1_200, 50, 2), 700);
    let mut writes = setting_writes(&core.grinder_apply_undo(750));
    writes.extend(run(
        &mut core,
        &[
            &ok_reply("selectPreset", -1),
            &reading("IDLE", 1_000, 45, -1),
            &ok_reply("grindRpm", 900),
            &reading("IDLE", 900, 45, -1),
        ],
        800,
    ));
    assert_eq!(
        writes,
        [
            r#"{"request":{"geneSetting":{"op":"set","data":{"selectPreset":-1}}}}"#,
            r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#,
        ],
        "the turned feed isn't overwritten with the old 40"
    );
}

const POUR_OVER: &str = r#"{
    "id": "recipe:placeholder", "name": "Placeholder Pour", "method": "pourover",
    "doseG": 15, "waterG": 250,
    "steps": [{"kind": "pour", "targetWaterG": 250, "advance": "auto"}],
    "favourite": false, "createdAt": 0, "updatedAt": 0
}"#;

#[test]
fn a_pick_for_another_grind_family_is_dropped() {
    // Picked for espresso while grinding; then a pour-over is armed.
    let mut core = ready();
    feed(&mut core, GRINDING_900, 450);
    let out = core.grinder_apply(target(rpm(Some(1_200), None)), 500);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
    core.brew_session_arm(POUR_OVER, false);
    let out = feed(&mut core, IDLE_900, 600);
    assert!(setting_writes(&out).is_empty(), "{out:?}");
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NothingWaiting));
    // A pick for the pour-over family goes while it is armed.
    let mut hand = target(rpm(Some(1_200), None));
    hand.family = Some("pourover".into());
    assert_eq!(setting_writes(&core.grinder_apply(hand, 700)).len(), 1);
}

#[test]
fn the_editors_fields_are_the_drivers_commands() {
    let core = ready();
    let commands = core
        .grinder
        .driver
        .as_ref()
        .expect("a driver")
        .capabilities()
        .commands;
    let range = |r: Option<de1_grinder::GrinderRange>| {
        r.map(|r| de1_domain::SettableRange {
            min: r.min,
            max: r.max,
        })
    };
    assert_eq!(
        de1_domain::grinder_settable_for(Some("bookoo-motto-80")),
        Some(de1_domain::GrinderSettable {
            grind_rpm: range(commands.set_grind_rpm),
            feed_rpm: range(commands.set_feed_rpm),
            presets: commands.select_preset,
        })
    );
    assert_eq!(de1_domain::grinder_settable_for(Some("niche-zero")), None);
    assert_eq!(de1_domain::grinder_settable_for(None), None);
}

// ── A recipe's settings (#861) ──

#[test]
fn a_recipe_pick_sends_one_set_and_undo_puts_it_back_once() {
    let mut core = recipe_ready();
    let mut hand = recipe_target(rpm(Some(1_200), None));
    // Picked, not armed: its family needs no armed run.
    hand.family = Some("pourover".into());
    let mut writes = setting_writes(&pick(&mut core, hand, 500));
    let out = feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    assert_eq!(applies(&out)[0].message, "Motto 80 set to 1200 rpm");
    assert!(applies(&out)[0].can_undo);
    // Armed, given up and armed again: nothing more.
    for t in [700, 900] {
        core.brew_session_arm(POUR_OVER, false);
        writes.extend(setting_writes(&feed(&mut core, &idle(1_200), t)));
        core.brew_session_cancel();
        writes.extend(setting_writes(&feed(&mut core, &idle(1_200), t + 100)));
    }
    assert_eq!(writes.len(), 1, "{writes:?}");

    let mut back = setting_writes(&core.grinder_apply_undo(1_100));
    back.extend(setting_writes(&core.grinder_apply_undo(1_110)));
    back.extend(setting_writes(&feed(
        &mut core,
        &ok_reply("grindRpm", 900),
        1_200,
    )));
    core.brew_session_arm(POUR_OVER, false);
    back.extend(setting_writes(&feed(&mut core, &idle(900), 1_300)));
    assert_eq!(
        back,
        [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#]
    );
}

#[test]
fn a_recipe_set_goes_only_while_the_recipe_is_selected() {
    // Never told of a selected recipe: nothing goes.
    let mut core = ready();
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::SelectionDiffers));
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
    // The selection lands after the pick.
    select(&mut core, Some(RECIPE));
    assert_eq!(setting_writes(&feed(&mut core, &idle(900), 700)).len(), 1);

    // Another recipe, or a profile, before it went: gone for good.
    for next in [Some("recipe:another"), None] {
        let mut core = recipe_ready();
        feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
        let out = pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
        assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
        select(&mut core, next);
        select(&mut core, Some(RECIPE));
        let out = feed(&mut core, &idle(900), 600);
        assert!(setting_writes(&out).is_empty());
        assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    }
}

#[test]
fn leaving_the_recipe_ends_its_undo_and_selecting_it_sends_nothing() {
    let mut core = recipe_ready();
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    feed(&mut core, &idle(1_200), 700);
    select(&mut core, None);
    select(&mut core, Some(RECIPE));
    assert_eq!(core.grinder_apply_undo(800), CoreOutput::default());
    assert!(setting_writes(&feed(&mut core, &idle(1_200), 900)).is_empty());
}

#[test]
fn a_bag_pick_with_a_recipe_waiting_leaves_one_set() {
    let mut core = recipe_ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    // A bag with no settings of its own leaves the recipe's waiting.
    core.set_shot_selections(selections("bean:plain", MOTTO));
    assert!(core.grinder.apply.job.is_some());
    // One with settings replaces them.
    core.set_shot_selections(selections(BAG, MOTTO));
    core.grinder_apply(target(rpm(None, Some(30))), 550);
    let mut writes = setting_writes(&feed(&mut core, &idle(900), 600));
    writes.extend(setting_writes(&feed(
        &mut core,
        &ok_reply("feedingRpm", 30),
        700,
    )));
    writes.extend(setting_writes(&feed(
        &mut core,
        &reading("IDLE", 900, 30, -1),
        800,
    )));
    assert_eq!(
        writes,
        [r#"{"request":{"geneSetting":{"op":"set","data":{"feedingRpm":30}}}}"#]
    );

    // Filled in by a bag: another bag drops it.
    let mut core = recipe_ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    let filled = GrinderApplyTarget {
        bean_id: BAG.into(),
        ..recipe_target(rpm(Some(1_200), Some(30)))
    };
    pick(&mut core, filled, 500);
    core.set_shot_selections(selections("bean:plain", MOTTO));
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::NothingWaiting));
}

#[test]
fn a_recipe_set_and_its_undo_wait_for_the_shot() {
    let shot = |core: &mut CremaCore, state: u8, t: u64| {
        core.on_notification(Source::De1State, &[state, 5], t);
    };
    let mut core = recipe_ready();
    shot(&mut core, 4, 450);
    let out = pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::Making));
    assert!(setting_writes(&out).is_empty());
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Pending);
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
    // A bag pick for the next cup isn't held by the shot.
    let mut other = ready();
    shot(&mut other, 4, 450);
    assert_eq!(
        setting_writes(&other.grinder_apply(target(rpm(Some(1_200), None)), 500)).len(),
        1
    );
    // The shot over (and settled): it goes, once.
    shot(&mut core, 2, 700);
    let mut writes = Vec::new();
    for t in (800..30_000).step_by(500) {
        core.on_tick(t);
        writes.extend(setting_writes(&feed(&mut core, &idle(900), t)));
    }
    assert_eq!(writes.len(), 1, "{:?}", core.grinder_apply_hold());
}

#[test]
fn a_recipe_set_for_a_grinder_that_isnt_connected_says_so_once() {
    let mut core = CremaCore::new();
    core.set_grinder_apply_enabled(true);
    core.set_shot_selections(selections(BAG, MOTTO));
    select(&mut core, Some(RECIPE));
    let out = pick(&mut core, recipe_target(rpm(Some(1_200), None)), 100);
    let [view] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert_eq!(view.status, GrinderApplyStatus::Pending);
    assert_eq!(
        view.message,
        "Motto 80 isn't connected. It's set when it connects."
    );
    assert!(!view.can_undo);
    assert_eq!(view.reason, Some(GrinderApplyReason::NotConnected));
    // It connects, grinding: then what it waits to write.
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 200);
    core.set_grinder_link(Some(MOTTO.into()));
    feed(&mut core, BASE, 300);
    let out = feed(&mut core, &reading("GRINDING", 900, 40, -1), 400);
    assert_eq!(
        applies(&out)[0].message,
        "Motto 80 is busy. It's set to 1200 rpm when it's idle."
    );
    assert_eq!(
        applies(&out)[0].reason,
        Some(GrinderApplyReason::GrinderBusy)
    );
    // Idle: the preset export is asked for first, then the settings go.
    let mut writes = Vec::new();
    for (t, message) in [
        (500, idle(900)),
        (600, PRESETS.to_owned()),
        (700, idle(900)),
    ] {
        writes.extend(setting_writes(&feed(&mut core, &message, t)));
    }
    assert_eq!(writes.len(), 1);

    // Already set that way when it connects: the message clears.
    let mut core = CremaCore::new();
    core.set_grinder_apply_enabled(true);
    core.set_shot_selections(selections(BAG, MOTTO));
    select(&mut core, Some(RECIPE));
    pick(&mut core, recipe_target(rpm(Some(900), None)), 100);
    core.connect_grinder(NAME, &[]);
    core.grinder_subscribed(20, 200);
    core.set_grinder_link(Some(MOTTO.into()));
    feed(&mut core, BASE, 300);
    let out = feed(&mut core, &idle(900), 400);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
}

#[test]
fn a_recipe_whose_preset_is_gone_changes_nothing_and_says_why() {
    let mut core = recipe_ready();
    let mut settings = espresso(Some(1_100), None);
    if let Some(p) = settings.preset.as_mut() {
        p.uid = Some("ffffffffffffffffffffffffffffffff".into());
    }
    let out = pick(&mut core, recipe_target(settings), 500);
    assert!(setting_writes(&out).is_empty());
    let [view] = applies(&out)[..] else {
        panic!("{out:?}")
    };
    assert!(matches!(
        view.status,
        GrinderApplyStatus::Failed {
            reason: GrinderApplyFailure::Settings { .. }
        }
    ));
    assert!(view.message.starts_with("Couldn't set Motto 80: "));
    assert!(!view.can_undo);
}

#[test]
fn a_recipe_set_that_isnt_sent_says_why() {
    let skipped = |out: &CoreOutput| {
        let [view] = applies(out)[..] else {
            panic!("{out:?}")
        };
        assert_eq!(view.status, GrinderApplyStatus::Skipped);
        assert!(!view.can_undo);
        (view.reason, view.message.clone())
    };
    // The switch is off.
    let mut core = recipe_ready();
    core.set_grinder_apply_enabled(false);
    let out = pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    assert_eq!(
        skipped(&out),
        (
            Some(GrinderApplyReason::SwitchedOff),
            "Grinder settings not sent: they're switched off in Devices \u{203a} Grinder".into()
        )
    );
    core.set_grinder_apply_enabled(true);
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());

    // For another model.
    let mut core = recipe_ready();
    let other = RecipeGrinderPick {
        other_model: Some("BOOKOO Motto 80".into()),
        ..RecipeGrinderPick::default()
    };
    let out = core.grinder_pick_recipe(other.clone(), 500);
    assert_eq!(
        skipped(&out),
        (
            Some(GrinderApplyReason::OtherModel),
            "Grinder settings not sent: they're for BOOKOO Motto 80".into()
        )
    );
    // A value it can't read: none sent, and the one waiting before is dropped.
    let mut core = recipe_ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 460);
    let unreadable = RecipeGrinderPick {
        unreadable: Some("BOOKOO Motto 80".into()),
        ..RecipeGrinderPick::default()
    };
    let mut out = core.grinder_pick_recipe(unreadable, 500);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    out.events.remove(0);
    assert_eq!(
        skipped(&out),
        (
            Some(GrinderApplyReason::Unreadable),
            "Grinder settings not sent: the recipe has a value Crema can't read".into()
        )
    );
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
    // No grinder settings: silent. A mirror: silent too.
    let out = core.grinder_pick_recipe(RecipeGrinderPick::default(), 600);
    assert_eq!(out, CoreOutput::default());
    core.set_read_only(true);
    assert_eq!(core.grinder_pick_recipe(other, 700), CoreOutput::default());
    let out = pick(&mut core, recipe_target(rpm(Some(1_200), None)), 800);
    assert_eq!(out, CoreOutput::default());
}

#[test]
fn every_recipe_pick_cancels_the_one_before() {
    // The same recipe again, its settings gone in the meantime.
    let mut core = recipe_ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    let out = core.grinder_pick_recipe(RecipeGrinderPick::default(), 550);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());

    // After it went out: the note and its Undo end.
    let mut core = recipe_ready();
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    feed(&mut core, &ok_reply("grindRpm", 1_200), 600);
    let out = core.grinder_pick_recipe(RecipeGrinderPick::default(), 700);
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    assert_eq!(core.grinder_apply_undo(800), CoreOutput::default());
}

#[test]
fn the_same_pick_twice_keeps_the_first_undo() {
    for again in [550, 650, 750] {
        let mut core = recipe_ready();
        let target = recipe_target(rpm(Some(1_200), None));
        let mut writes = setting_writes(&pick(&mut core, target.clone(), 500));
        // While the write is in flight, after its reply, after a reading.
        for (t, message) in [(600, ok_reply("grindRpm", 1_200)), (700, idle(1_200))] {
            if again < t && again > t - 100 {
                writes.extend(setting_writes(&pick(&mut core, target.clone(), again)));
            }
            writes.extend(setting_writes(&feed(&mut core, &message, t)));
        }
        if again == 750 {
            writes.extend(setting_writes(&pick(&mut core, target, again)));
        }
        assert_eq!(writes.len(), 1, "again at {again}: {writes:?}");
        let mut back = setting_writes(&core.grinder_apply_undo(800));
        back.extend(setting_writes(&feed(&mut core, &idle(1_200), 900)));
        assert_eq!(
            back,
            [r#"{"request":{"geneSetting":{"op":"set","data":{"grindRpm":900}}}}"#],
            "again at {again}"
        );
    }
}

#[test]
fn a_recipe_set_needs_the_grinder_to_stay_its_model() {
    // The record's model was changed while it waited.
    let mut core = recipe_ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    core.set_brew_recipe(Some(RECIPE.into()), Some("niche-zero".into()));
    let out = feed(&mut core, &idle(900), 600);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(applies(&out)[0].status, GrinderApplyStatus::Dropped);
    select(&mut core, Some(RECIPE));
    assert!(setting_writes(&feed(&mut core, &idle(900), 700)).is_empty());

    // It was never that model as far as the core was told: nothing goes.
    let mut core = ready();
    core.set_brew_recipe(Some(RECIPE.into()), None);
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    assert!(setting_writes(&feed(&mut core, &idle(900), 600)).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::SelectionDiffers));
}

#[test]
fn a_shot_that_is_starting_holds_a_recipe_set() {
    let mut core = recipe_ready();
    feed(&mut core, &reading("GRINDING", 900, 40, -1), 450);
    pick(&mut core, recipe_target(rpm(Some(1_200), None)), 500);
    // The app's start is accepted; the DE1 hasn't reported the shot.
    core.on_notification(Source::De1State, &[2, 0], 510);
    let profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
    let started = core.start_shot(
        &profile,
        &de1_domain::CupChanges::default(),
        std::time::Duration::from_millis(520),
    );
    assert!(started.accepted, "{:?}", started.refusal);
    assert!(core.shot_starting());
    assert_eq!(core.pick_lock(), None);
    let out = feed(&mut core, &idle(900), 600);
    assert!(setting_writes(&out).is_empty());
    assert_eq!(core.grinder_apply_hold(), Some(ApplyHold::Making));
    assert_eq!(
        applies(&out)[0].message,
        "Motto 80 is set to 1200 rpm after this brew."
    );
    assert_eq!(applies(&out)[0].reason, Some(GrinderApplyReason::Brewing));
}
