//! The hot-water dose in the core and the packet sync (hot-water modes spec
//! AC-HW2, HW6, HW8b, HW9, HW10b, HW11–HW17, HW29–HW31). The connect-sweep
//! halves live in `sweep.rs`, the rule itself in `de1_domain::hot_water`.

use de1_domain::{HotWaterDose, HotWaterMode};
use de1_protocol::{MachineState, ShotSettings, requested_state};

use crate::{
    Command, CoreOutput, CremaCore, Event, Source, SteamHotWaterTargets, StopReason, WriteTarget,
};

fn ratio(r: f32) -> HotWaterDose {
    HotWaterDose {
        mode: HotWaterMode::Ratio,
        ratio: r,
        ..HotWaterDose::default()
    }
}

fn volume(ml: f32) -> HotWaterDose {
    HotWaterDose {
        mode: HotWaterMode::Volume,
        volume_ml: ml,
        ..HotWaterDose::default()
    }
}

fn time(s: f32) -> HotWaterDose {
    HotWaterDose {
        mode: HotWaterMode::Time,
        time_s: s,
        ..HotWaterDose::default()
    }
}

fn targets(dose: HotWaterDose) -> SteamHotWaterTargets {
    SteamHotWaterTargets {
        steam_temp_c: 148.0,
        steam_timeout_s: 12.0,
        hot_water_temp_c: 80.0,
        hot_water: dose,
    }
}

/// The DE1 reports a state: `[state, substate]`.
fn state(core: &mut CremaCore, s: u8, sub: u8, now_ms: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[s, sub], now_ms)
}

/// A connected DE1 after its on-ready sweep, Idle, holding `dose`.
fn connected(dose: HotWaterDose) -> CremaCore {
    let mut core = CremaCore::new();
    core.set_ghc_info_for_test(Some(0));
    core.link.settled = true;
    let _ = state(&mut core, 2, 0, 0);
    // The shells' seed read of the packet.
    core.steam_timeout_on_de1 = Some(12);
    let _ = core.set_steam_hotwater_targets(&targets(dose));
    core
}

fn sweep_settings_with(dose: HotWaterDose) -> de1_domain::ConnectSweepSettings {
    de1_domain::ConnectSweepSettings {
        hot_water: dose,
        ..de1_domain::ConnectSweepSettings::default()
    }
}

fn sweep_settings() -> de1_domain::ConnectSweepSettings {
    sweep_settings_with(volume(150.0))
}

/// The packets an output writes, decoded.
fn packets(out: &CoreOutput) -> Vec<ShotSettings> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettings,
                data,
                ..
            } => ShotSettings::decode(data).ok(),
            _ => None,
        })
        .collect()
}

fn target_events(out: &CoreOutput) -> Vec<de1_domain::HotWaterTarget> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::HotWaterTarget { target } => Some(*target),
            _ => None,
        })
        .collect()
}

fn ml(core: &CremaCore) -> f32 {
    core.hot_water_target()
        .and_then(|t| t.volume_ml)
        .expect("an ml target")
}

/// A Bookoo weight frame of `centigrams`.
fn bookoo(centigrams: u32) -> [u8; 20] {
    let mut packet = [0u8; 20];
    let [_, hi, mid, lo] = centigrams.to_be_bytes();
    packet[..10].copy_from_slice(&[0x03, 0x0B, 0, 0, 0, 0, b'+', hi, mid, lo]);
    packet[19] = packet[..19].iter().fold(0, |a, &b| a ^ b);
    packet
}

fn weight(core: &mut CremaCore, grams: u32, now_ms: u64) -> CoreOutput {
    core.on_notification(Source::ScaleWeight, &bookoo(grams * 100), now_ms)
}

fn stopped_by_weight(out: &CoreOutput) -> bool {
    out.events.contains(&Event::StopTriggered {
        reason: StopReason::Weight,
    })
}

fn tared(out: &CoreOutput) -> bool {
    out.commands
        .iter()
        .any(|c| matches!(c, Command::WriteScale { .. }))
}

/// AC-HW2: the basis is the effective target — the override wins, clearing
/// it falls back to the profile's.
#[test]
fn hot_water_basis_follows_effective_target() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(36.0));
    assert_eq!(ml(&core), 108.0);
    core.set_test_dial_yield(Some(40.0));
    assert_eq!(ml(&core), 120.0);
    let t = core.hot_water_target().unwrap();
    assert_eq!(t.basis_g, Some(40.0));
    core.set_test_dial_yield(None);
    assert_eq!(ml(&core), 108.0);
}

/// AC-HW2: a shot's actual output never moves the basis.
#[test]
fn hot_water_ignores_last_shot_weight() {
    let mut core = connected(ratio(3.0));
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    let _ = state(&mut core, 4, 5, 1_000);
    let _ = weight(&mut core, 42, 20_000);
    let _ = state(&mut core, 2, 0, 30_000);
    let _ = weight(&mut core, 42, 35_000);
    assert_eq!(ml(&core), 108.0);
}

/// AC-HW6: entering HotWater with an operational scale arms the weight
/// stop at the target's ml and tares when auto-tare is on.
#[test]
fn hot_water_weight_stop_from_target() {
    let mut core = connected(ratio(3.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = weight(&mut core, 0, 1);
    core.set_test_profile_yield(Some(50.0));
    let out = state(&mut core, 6, 5, 1_000);
    assert_eq!(core.hot_water_stop_target_g(), Some(150.0));
    assert!(tared(&out));
    // Auto-tare off: the stop arms, no tare.
    let mut core = connected(volume(200.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = weight(&mut core, 0, 1);
    core.set_auto_tare(false);
    let out = state(&mut core, 6, 5, 1_000);
    assert_eq!(core.hot_water_stop_target_g(), Some(200.0));
    assert!(!tared(&out));
}

/// AC-HW8b: a profile load moves a ratio's amount and never the setting; a
/// volume-mode setting doesn't move.
#[test]
fn profile_load_moves_ratio_not_setting() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(36.0));
    assert_eq!(ml(&core), 108.0);
    core.set_test_profile_yield(Some(50.0));
    assert_eq!(ml(&core), 150.0);
    assert_eq!(
        core.user_session
            .steam_hotwater_targets
            .as_ref()
            .unwrap()
            .hot_water,
        ratio(3.0)
    );
    let mut core = connected(volume(200.0));
    core.set_test_profile_yield(Some(36.0));
    core.set_test_profile_yield(Some(50.0));
    assert_eq!(ml(&core), 200.0);
    assert_eq!(
        core.user_session
            .steam_hotwater_targets
            .as_ref()
            .unwrap()
            .hot_water,
        volume(200.0)
    );
}

/// AC-HW9 (blocker B1): with the DE1 dropped, a scale or profile change
/// writes and records nothing.
#[test]
fn no_packet_write_without_settled_link() {
    let mut core = connected(volume(150.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let out = weight(&mut core, 0, 1_000);
    assert_eq!(packets(&out)[0].hot_water_volume_ml, 250.0);
    let _ = core.de1_link_lost();
    assert!(core.shot_settings_written.is_none());
    core.disconnect_scale();
    core.set_test_profile_yield(Some(50.0));
    let mut outs = vec![state(&mut core, 2, 0, 2_000), core.on_tick(3_000)];
    outs.push(core.set_steam_hotwater_targets(&targets(volume(180.0))));
    for out in &outs {
        assert!(packets(out).is_empty());
    }
    assert!(core.shot_settings_written.is_none());
}

/// AC-HW10b: `reset()` keeps the link session, one generation later.
#[test]
fn reset_carries_link_session() {
    let mut core = connected(volume(150.0));
    let before = core.link.generation;
    let _ = core.reset();
    assert!(core.link.generation > before);
    assert!(!core.link.settled);
    let _ = core.reset();
    assert_eq!(core.link.generation, before.wrapping_add(2));
}

/// AC-HW11: a target-yield change while Idle gives exactly one write, on the
/// next notification with no tick in between — or on the next tick.
#[test]
fn packet_follows_target_yield_on_notification() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(36.0));
    assert_eq!(
        packets(&state(&mut core, 2, 0, 100))[0].hot_water_volume_ml,
        108.0
    );
    core.set_test_dial_yield(Some(50.0));
    let out = core.on_notification(Source::De1WaterLevels, &[0, 0, 0, 0], 200);
    let w = packets(&out);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].hot_water_volume_ml, 150.0);
    assert!(packets(&state(&mut core, 2, 0, 300)).is_empty());
    // The tick is the backstop.
    core.set_test_dial_yield(Some(40.0));
    let w = packets(&core.on_tick(1_000));
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].hot_water_volume_ml, 120.0);
}

/// AC-HW11: the dedupe compares the encoded bytes, not the dose.
#[test]
fn packet_dedupes_on_encoded_bytes() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(40.0));
    assert_eq!(packets(&core.on_tick(100)).len(), 1);
    core.set_test_profile_yield(Some(40.0));
    assert!(packets(&core.on_tick(200)).is_empty());
    // A different dose with the same bytes (1:3 of 40 g = 120 ml) writes
    // nothing; a different amount does.
    assert!(packets(&core.set_steam_hotwater_targets(&targets(volume(120.0)))).is_empty());
    assert_eq!(
        packets(&core.set_steam_hotwater_targets(&targets(volume(160.0))))[0].hot_water_volume_ml,
        160.0
    );
}

/// AC-HW12: scale connect, `ScaleStale`, recovery and disconnect while Idle
/// each rewrite the packet, adding or removing the backstop.
#[test]
fn packet_follows_operational_scale() {
    let mut core = connected(volume(150.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let w = packets(&weight(&mut core, 0, 1_000));
    assert_eq!(w.len(), 1, "connect");
    assert_eq!(w[0].hot_water_volume_ml, 250.0);
    let stale_ms =
        1_000 + u64::try_from(de1_domain::scale_trust::STALE_AFTER.as_millis()).unwrap() + 10;
    let out = core.on_tick(stale_ms);
    assert!(out.events.contains(&Event::ScaleStale));
    let w = packets(&out);
    assert_eq!(w.len(), 1, "stale");
    assert_eq!(w[0].hot_water_volume_ml, 150.0);
    let w = packets(&weight(&mut core, 0, stale_ms + 100));
    assert_eq!(w.len(), 1, "recovery");
    assert_eq!(w[0].hot_water_volume_ml, 250.0);
    core.disconnect_scale();
    let w = packets(&state(&mut core, 2, 0, stale_ms + 200));
    assert_eq!(w.len(), 1, "disconnect");
    assert_eq!(w[0].hot_water_volume_ml, 150.0);
}

/// AC-HW12 (validation P2-1): a scale counts as operational only once it has
/// sent a reading since it connected (de1app `is_operational`). One that
/// connects and never streams gets no backstop and arms no weight stop; the
/// first reading brings both. A stale scale carried across `reset()` needs a
/// fresh reading too.
#[test]
fn packet_waits_for_a_scale_reading() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(36.0));
    let _ = core.on_tick(50); // the new yield's packet
    core.connect_scale("BOOKOO_SC", &[]);
    assert!(!core.scale_operational(), "connected, no reading");
    assert!(packets(&core.on_tick(100)).is_empty(), "no backstop yet");
    let t = core.hot_water_target().unwrap();
    assert_eq!((t.wire_volume_ml, t.stop_weight_g), (108.0, None));
    // A pour now arms no weight stop that could never fire.
    let _ = state(&mut core, 6, 5, 200);
    assert_eq!(core.hot_water_stop_target_g(), None);
    let _ = state(&mut core, 2, 0, 300);
    // The first reading: the backstop and the weight stop.
    let w = packets(&weight(&mut core, 0, 400));
    assert_eq!(w.len(), 1, "first reading");
    assert_eq!(w[0].hot_water_volume_ml, 250.0);
    assert_eq!(core.hot_water_target().unwrap().stop_weight_g, Some(108.0));

    // Stale, then reset() keeping the scale: still not operational until a
    // fresh reading.
    let stale_ms =
        400 + u64::try_from(de1_domain::scale_trust::STALE_AFTER.as_millis()).unwrap() + 10;
    let _ = core.on_tick(stale_ms);
    assert!(!core.scale_operational(), "stale");
    core.reset();
    assert!(core.scale.codec.is_some(), "reset keeps the scale");
    assert!(!core.scale_operational(), "after reset, no reading yet");
    let _ = weight(&mut core, 0, stale_ms + 100);
    assert!(core.scale_operational(), "a fresh reading");
}

/// The packets that change the steam timeout: idle-only (#847).
fn idle_only_timeouts(out: &CoreOutput) -> Vec<f32> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettingsWhenIdle,
                data,
                ..
            } => ShotSettings::decode(data).ok().map(|p| p.steam_timeout_s),
            _ => None,
        })
        .collect()
}

/// I31 (#847): the steam timeout changes only on an idle DE1. A time typed
/// before steam starts in eco isn't in the eco flush (it keeps the DE1's
/// 12 s); asleep a packet keeps it too; the change goes out idle-only once
/// the DE1 is idle.
#[test]
fn the_steam_timeout_changes_only_on_an_idle_de1() {
    // Typed while asleep with eco engaged; then steam at the group head.
    let mut core = connected(ratio(3.0));
    let _ = core.enable_steam_eco_mode(true, 0);
    let _ = core.on_tick(600_000);
    let _ = state(&mut core, 0, 0, 600_100);
    let asleep = core.set_steam_time(40.0);
    assert!(idle_only_timeouts(&asleep).is_empty());
    assert!(packets(&asleep).iter().all(|p| p.steam_timeout_s == 12.0));
    let flush = state(&mut core, 5, 7, 600_500);
    let p = packets(&flush);
    assert_eq!(
        p.last().map(|p| (p.steam_temp_c, p.steam_timeout_s)),
        Some((148.0, 12.0)),
        "the flush restores the target, not the time"
    );
    assert!(idle_only_timeouts(&flush).is_empty());
    // Idle: the change goes out, idle-only.
    assert_eq!(idle_only_timeouts(&state(&mut core, 2, 0, 640_000)), [40.0]);
}

/// The idle-only packets' bytes, for reporting their outcome.
fn idle_only_bytes(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettingsWhenIdle,
                data,
                ..
            } => Some(data.clone()),
            _ => None,
        })
        .collect()
}

/// #1095: a time typed at Idle waits in the shell's queue, and steam starts
/// in eco before the shell reports it. The eco flush waits for that outcome
/// and then carries what the DE1 holds: the new time if it landed, the old
/// one if the guard held it. It never puts the old time back behind the new.
#[test]
fn an_eco_flush_waits_for_a_timeout_write_in_flight() {
    for (delivered, timeout) in [(true, 40.0), (false, 12.0)] {
        let mut core = connected(ratio(3.0));
        let _ = core.enable_steam_eco_mode(true, 0);
        let _ = core.on_tick(600_000);
        let typed = core.set_steam_time(40.0);
        assert_eq!(idle_only_timeouts(&typed), [40.0]);
        let flush = state(&mut core, 5, 7, 600_500);
        assert!(
            packets(&flush).is_empty(),
            "the flush waits for the outcome"
        );
        assert!(idle_only_timeouts(&flush).is_empty());
        let out = core.packet_result(&idle_only_bytes(&typed)[0], delivered);
        assert_eq!(
            packets(&out)
                .last()
                .map(|p| (p.steam_temp_c, p.steam_timeout_s)),
            Some((148.0, timeout)),
            "delivered {delivered}: the flush restores the target on what the DE1 holds"
        );
        assert!(idle_only_timeouts(&out).is_empty());
    }
}

/// #1095: the shells forget the DE1's state when the link drops, and their
/// idle-only guards read it. The first report on the next link reaches them
/// even when it repeats the state from before the drop; later repeats don't.
#[test]
fn the_first_state_on_a_link_is_reported_even_unchanged() {
    let changed = |out: &CoreOutput| {
        out.events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::MachineStateChanged {
                        state: MachineState::Idle,
                        ..
                    }
                )
            })
            .count()
    };
    let mut core = connected(ratio(3.0));
    assert_eq!(
        changed(&state(&mut core, 2, 0, 1_000)),
        0,
        "a repeat on one link"
    );
    let _ = core.de1_link_lost();
    assert_eq!(
        changed(&state(&mut core, 2, 0, 5_000)),
        1,
        "the next link hears Idle"
    );
    assert_eq!(changed(&state(&mut core, 2, 0, 5_100)), 0);
}

/// Validation P3-1: an eco change flushes the packet only in Steam (leaving
/// eco as a steam session starts). Eco turned off mid-pour writes nothing
/// until the pour ends.
#[test]
fn eco_change_flushes_only_in_steam() {
    let mut core = connected(ratio(3.0));
    let _ = core.enable_steam_eco_mode(true, 0);
    let engaged = core.on_tick(600_000);
    assert_eq!(
        packets(&engaged)[0].steam_temp_c,
        136.0,
        "eco engaged at Idle"
    );
    let _ = state(&mut core, 6, 5, 601_000);
    core.set_test_profile_yield(Some(50.0));
    let out = core.enable_steam_eco_mode(false, 602_000);
    assert!(
        out.events
            .contains(&Event::SteamEcoModeChanged { eco: false })
    );
    assert!(packets(&out).is_empty(), "nothing mid-pour");
    let w = packets(&state(&mut core, 2, 0, 603_000));
    assert_eq!(w.len(), 1, "after the pour");
    assert_eq!(
        (w[0].steam_temp_c, w[0].hot_water_volume_ml),
        (148.0, 150.0)
    );

    // In Steam it goes out at once.
    let _ = core.enable_steam_eco_mode(true, 603_000);
    let _ = core.on_tick(1_203_000);
    let out = state(&mut core, 5, 7, 1_204_000);
    assert!(
        out.events
            .contains(&Event::SteamEcoModeChanged { eco: false })
    );
    assert_eq!(
        packets(&out).last().map(|p| p.steam_temp_c),
        Some(148.0),
        "the steam session's target"
    );
}

/// AC-HW13: inputs and explicit edits in a flow state or an unknown state
/// write nothing; one write follows the first non-flow state. A running
/// pour's weight stop doesn't change.
#[test]
fn packet_deferred_in_flow_and_unknown_states() {
    // Unknown state.
    let mut core = CremaCore::new();
    core.link.settled = true;
    core.steam_timeout_on_de1 = Some(12);
    assert!(packets(&core.set_steam_hotwater_targets(&targets(volume(150.0)))).is_empty());
    assert!(packets(&core.on_tick(100)).is_empty());
    assert_eq!(packets(&state(&mut core, 2, 0, 200)).len(), 1);
    // Espresso, Steam, HotWater, HotWaterRinse, SteamRinse (water runs
    // through the wand).
    for flow in [4u8, 5, 6, 15, 16] {
        let mut core = connected(ratio(3.0));
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        let _ = weight(&mut core, 0, 50);
        let _ = state(&mut core, flow, 5, 100);
        let armed = core.hot_water_stop_target_g();
        core.set_test_profile_yield(Some(50.0));
        let mut outs = vec![core.on_tick(200), weight(&mut core, 0, 300)];
        outs.push(core.set_steam_hotwater_targets(&targets(ratio(2.0))));
        // Another profile, at another group temperature: the packet changes.
        outs.push(core.set_desired_profile(
            Some(&de1_domain::blank_profile(&de1_domain::BrewDefaults {
                brew_temp_c: 90.0,
                ..de1_domain::BrewDefaults::default()
            })),
            &de1_domain::CupChanges::default(),
            std::time::Duration::from_millis(400),
        ));
        for out in &outs {
            assert!(packets(out).is_empty(), "state {flow}");
        }
        assert_eq!(core.hot_water_stop_target_g(), armed, "state {flow}");
        let w = packets(&state(&mut core, 2, 0, 1_000));
        assert_eq!(w.len(), 1, "state {flow}");
        assert_eq!(
            w[0].hot_water_volume_ml, 250.0,
            "state {flow}: the backstop"
        );
    }
}

/// AC-HW14: a hot-water request from Espresso with a pending change writes
/// the Idle bounce, the packet, then HotWater; from Idle the packet, then
/// HotWater.
#[test]
fn hot_water_request_orders_bounce_packet_state() {
    let request = |data: &Command| -> Option<u8> {
        match data {
            Command::WriteCharacteristic {
                target: WriteTarget::De1RequestedState,
                data,
                ..
            } => Some(data[0]),
            _ => None,
        }
    };
    let order = |out: &CoreOutput| -> Vec<String> {
        out.commands
            .iter()
            .map(|c| match request(c) {
                Some(s) => format!("state {s}"),
                None => "packet".to_owned(),
            })
            .collect()
    };
    let idle = requested_state(MachineState::Idle);
    let hot_water = requested_state(MachineState::HotWater);
    // (Connected with no target yield, 1:3 poured the 150 ml volume value.)
    let mut core = connected(ratio(3.0));
    let _ = state(&mut core, 4, 5, 100);
    core.set_test_profile_yield(Some(40.0));
    let out = core.request_machine_state(MachineState::HotWater);
    assert_eq!(
        order(&out),
        vec![
            format!("state {idle}"),
            "packet".to_owned(),
            format!("state {hot_water}")
        ]
    );
    assert_eq!(packets(&out)[0].hot_water_volume_ml, 120.0);
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(40.0));
    let out = core.request_machine_state(MachineState::HotWater);
    assert_eq!(
        order(&out),
        vec!["packet".to_owned(), format!("state {hot_water}")]
    );
    // Nothing pending: just the request.
    let out = core.request_machine_state(MachineState::HotWater);
    assert_eq!(order(&out), vec![format!("state {hot_water}")]);
}

/// AC-HW15: a read-only (remote) core never writes or records a packet.
#[test]
fn remote_never_writes_or_records_packet() {
    let mut core = CremaCore::new();
    core.set_read_only(true);
    core.link.settled = true;
    let mut outs = vec![state(&mut core, 2, 0, 0)];
    outs.push(core.set_steam_hotwater_targets(&targets(ratio(3.0))));
    core.set_test_profile_yield(Some(50.0));
    core.connect_scale("BOOKOO_SC", &[]);
    outs.push(weight(&mut core, 0, 100));
    outs.push(core.on_tick(200));
    outs.push(core.request_machine_state(MachineState::HotWater));
    for out in &outs {
        assert!(packets(out).is_empty());
    }
    assert!(core.shot_settings_written.is_none());
}

/// AC-HW16: a foreign change is restored once per generation; a second is
/// reported and left alone.
#[test]
fn foreign_packet_restored_once() {
    let mut core = connected(volume(150.0));
    // The seed read's reply came first, as at every connect.
    let mine = core.desired_shot_settings().unwrap();
    let _ = core.on_notification(Source::De1ShotSettings, &mine.encode(), 10);
    let foreign = ShotSettings {
        hot_water_volume_ml: 90.0,
        ..mine.clone()
    }
    .encode();
    let out = core.on_notification(Source::De1ShotSettings, &foreign, 20);
    assert!(
        out.events
            .contains(&Event::ShotSettingsForeignChange { restored: true })
    );
    assert_eq!(packets(&out), vec![mine.clone()], "restored at once");
    let out = core.on_notification(Source::De1ShotSettings, &foreign, 30);
    assert!(
        out.events
            .contains(&Event::ShotSettingsForeignChange { restored: false })
    );
    assert!(packets(&out).is_empty());
    assert!(packets(&core.on_tick(1_000)).is_empty(), "no loop");
    // An exact echo of Crema's write is not foreign.
    let mut core = connected(volume(150.0));
    let mine = core.desired_shot_settings().unwrap();
    let _ = core.on_notification(Source::De1ShotSettings, &mine.encode(), 10);
    let out = core.on_notification(Source::De1ShotSettings, &mine.encode(), 20);
    assert!(
        !out.events
            .iter()
            .any(|e| matches!(e, Event::ShotSettingsForeignChange { .. }))
    );
}

/// AC-HW16: the reply to the connect-time seed read isn't foreign. Both
/// shells finish that read before the link is ready, so it lands before the
/// on-ready sweep; a later real foreign change is still restored.
#[test]
fn own_read_reply_is_not_foreign() {
    let mut core = connected(volume(150.0));
    // A packet written and read back this generation, then a drop: the new
    // generation's seed reply must not be compared with it.
    let mine = core.desired_shot_settings().unwrap();
    let _ = core.on_notification(Source::De1ShotSettings, &mine.encode(), 10);
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 2, 0, 100);
    let old = ShotSettings {
        steam_temp_c: 140.0,
        hot_water_volume_ml: 60.0,
        ..mine.clone()
    }
    .encode();
    let out = core.on_notification(Source::De1ShotSettings, &old, 150);
    assert!(
        !out.events
            .iter()
            .any(|e| matches!(e, Event::ShotSettingsForeignChange { .. })),
        "the new generation's seed reply"
    );
    let sweep = core.connect_sweep(&sweep_settings(), 200);
    let mine = packets(&sweep).pop().expect("the sweep writes");
    let out = core.on_notification(Source::De1ShotSettings, &old, 400);
    assert!(
        out.events
            .contains(&Event::ShotSettingsForeignChange { restored: true })
    );
    assert_eq!(packets(&out), vec![mine]);
}

/// Validation P3-3: the seed read is optional. When it fails, the first real
/// foreign change after the on-ready sweep is restored, not swallowed as the
/// "seed reply".
#[test]
fn failed_seed_read_doesnt_swallow_a_foreign_change() {
    let mut core = connected(volume(150.0));
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 2, 0, 100);
    // No seed reply this generation.
    let sweep = core.connect_sweep(&sweep_settings(), 200);
    let sent = idle_only_bytes(&sweep);
    let mine = ShotSettings::decode(&sent[0]).expect("the sweep writes");
    let _ = core.packet_result(&sent[0], true);
    let foreign = ShotSettings {
        hot_water_volume_ml: 60.0,
        ..mine.clone()
    }
    .encode();
    let out = core.on_notification(Source::De1ShotSettings, &foreign, 300);
    assert!(
        out.events
            .contains(&Event::ShotSettingsForeignChange { restored: true })
    );
    assert_eq!(packets(&out), vec![mine]);
}

/// #1095: with the seed read failed, Crema doesn't know the DE1's steam
/// timeout, so the sweep's packet may change it: it goes idle-only. Steam
/// started at the group head before it left the queue keeps the machine's
/// own timer, and the next idle DE1 gets the packet.
#[test]
fn a_failed_seed_read_changes_no_timeout_mid_steam() {
    let mut core = connected(volume(150.0));
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 2, 0, 100);
    let sweep = core.connect_sweep(&sweep_settings(), 200);
    assert!(packets(&sweep).is_empty(), "no ordinary packet");
    let sent = idle_only_bytes(&sweep);
    assert_eq!(sent.len(), 1);
    let steaming = state(&mut core, 5, 7, 300);
    assert!(packets(&steaming).is_empty());
    let held = core.packet_result(&sent[0], false);
    assert!(packets(&held).is_empty() && idle_only_bytes(&held).is_empty());
    let idle = state(&mut core, 2, 0, 30_000);
    assert_eq!(idle_only_bytes(&idle), sent, "the next idle DE1 gets it");
    let landed = core.packet_result(&sent[0], true);
    assert!(packets(&landed).is_empty() && idle_only_bytes(&landed).is_empty());
    assert!(core.on_tick(31_000).commands.is_empty(), "once");
}

/// #1095: with the seed read failed, a DE1 found asleep gets no packet: one
/// queued then could land on a steam started right after the wake. The idle
/// DE1 gets it, idle-only. Turning the heater off doesn't wait, nor does a
/// pour's dose.
#[test]
fn a_failed_seed_read_sends_a_sleeping_de1_nothing() {
    let mut core = connected(volume(150.0));
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 0, 0, 100);
    let sweep = core.connect_sweep(&sweep_settings(), 200);
    assert!(packets(&sweep).is_empty() && idle_only_bytes(&sweep).is_empty());
    let woken = state(&mut core, 2, 0, 5_000);
    assert!(packets(&woken).is_empty());
    assert_eq!(idle_only_bytes(&woken).len(), 1);

    let mut core = connected(volume(150.0));
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 0, 0, 100);
    let _ = core.connect_sweep(&sweep_settings(), 200);
    let mut off = targets(volume(150.0));
    off.steam_temp_c = 0.0;
    let off = packets(&core.set_steam_hotwater_targets(&off));
    assert_eq!(
        off.iter().map(|p| p.steam_temp_c).collect::<Vec<_>>(),
        [0.0]
    );

    let mut core = connected(volume(150.0));
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 0, 0, 100);
    let _ = core.connect_sweep(&sweep_settings(), 200);
    let pour = packets(&core.request_machine_state(MachineState::HotWater));
    assert_eq!(
        pour.iter()
            .map(|p| p.hot_water_volume_ml)
            .collect::<Vec<_>>(),
        [150.0]
    );
}

/// #1130 review: with the seed read failed, the user turns the steam heater
/// off just before steam starts at the group head. The guard holds the
/// packets, the sweep's and the edit's; the heater still goes off during that
/// steam, whatever its timer. Any other target waits for the next idle DE1.
#[test]
fn steam_off_reaches_a_steaming_de1_whose_timeout_is_unknown() {
    for (target_c, sent_mid_steam) in [(0.0, true), (100.0, true), (140.0, false)] {
        let mut core = connected(volume(150.0));
        let _ = core.de1_link_lost();
        let _ = state(&mut core, 2, 0, 100);
        let sweep = core.connect_sweep(&sweep_settings(), 200);
        let mut edit = targets(volume(150.0));
        edit.steam_temp_c = target_c;
        let queued = core.set_steam_hotwater_targets(&edit);
        let _ = state(&mut core, 5, 7, 300);
        let mut mid_steam = Vec::new();
        for data in [idle_only_bytes(&sweep), idle_only_bytes(&queued)].concat() {
            let out = core.packet_result(&data, false);
            assert!(idle_only_bytes(&out).is_empty());
            mid_steam.extend(packets(&out).iter().map(|p| p.steam_temp_c));
        }
        let expected = if sent_mid_steam { vec![0.0] } else { vec![] };
        assert_eq!(mid_steam, expected, "target {target_c} °C");
        let idle = state(&mut core, 2, 0, 30_000);
        assert_eq!(
            idle_only_bytes(&idle).is_empty() && packets(&idle).is_empty(),
            sent_mid_steam,
            "target {target_c} °C: what waited goes on the idle DE1"
        );
    }
}

/// Validation P3-4: during a firmware flash the packet is neither written
/// nor recorded, so it goes out once the flash is over.
#[test]
fn flash_gate_neither_writes_nor_records() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(36.0));
    let _ = core.on_tick(10);
    core.firmware_lock_override = true;
    core.set_test_profile_yield(Some(50.0));
    assert!(
        packets(&core.on_tick(100)).is_empty(),
        "nothing during the flash"
    );
    core.firmware_lock_override = false;
    // Not recorded as written, so it goes out now.
    let w = packets(&core.on_tick(200));
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].hot_water_volume_ml, 150.0);
}

/// Validation P3-4: each generation gets its own foreign restore.
#[test]
fn next_generation_can_restore_again() {
    let mut core = connected(volume(150.0));
    let mine = core.desired_shot_settings().unwrap();
    let _ = core.on_notification(Source::De1ShotSettings, &mine.encode(), 10);
    let foreign = ShotSettings {
        hot_water_volume_ml: 90.0,
        ..mine.clone()
    }
    .encode();
    let out = core.on_notification(Source::De1ShotSettings, &foreign, 20);
    assert!(
        out.events
            .contains(&Event::ShotSettingsForeignChange { restored: true })
    );
    let _ = core.de1_link_lost();
    let _ = state(&mut core, 2, 0, 100);
    let _ = core.connect_sweep(&sweep_settings(), 200);
    let out = core.on_notification(Source::De1ShotSettings, &foreign, 300);
    assert!(
        out.events
            .contains(&Event::ShotSettingsForeignChange { restored: true }),
        "the new generation's restore"
    );
}

/// Validation P3-4: a reconnect tells the target again, even unchanged.
#[test]
fn reconnect_retells_the_target() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(50.0));
    let _ = core.on_tick(10);
    assert!(
        target_events(&core.on_tick(20)).is_empty(),
        "unchanged: no event"
    );
    let _ = core.de1_link_lost();
    let mut events = target_events(&state(&mut core, 2, 0, 100));
    events.extend(target_events(
        &core.connect_sweep(&sweep_settings_with(ratio(3.0)), 200),
    ));
    assert_eq!(events.len(), 1, "the new generation re-tells it");
    assert_eq!(events[0].volume_ml, Some(150.0));
}

/// AC-HW17: `HotWaterTarget` comes exactly when the target changes, and its
/// wire fields and stop equal the packet written and the stop armed.
#[test]
fn hot_water_target_event_matches_packet() {
    let mut core = CremaCore::new();
    core.link.settled = true;
    core.steam_timeout_on_de1 = Some(12);
    let _ = state(&mut core, 2, 0, 0);
    core.set_test_profile_yield(Some(50.0));
    let out = core.set_steam_hotwater_targets(&targets(ratio(3.0)));
    let events = target_events(&out);
    assert_eq!(events.len(), 1);
    let w = packets(&out);
    assert_eq!(events[0].wire_volume_ml, w[0].hot_water_volume_ml);
    assert_eq!(events[0].wire_timeout_s, w[0].hot_water_timeout_s);
    assert!(target_events(&core.on_tick(100)).is_empty(), "unchanged");
    core.connect_scale("BOOKOO_SC", &[]);
    let out = weight(&mut core, 0, 200);
    let events = target_events(&out);
    assert_eq!(events.len(), 1);
    let w = packets(&out);
    assert_eq!(events[0].wire_volume_ml, w[0].hot_water_volume_ml);
    assert_eq!(events[0].stop_weight_g, Some(150.0));
    let _ = state(&mut core, 6, 5, 300);
    assert_eq!(core.hot_water_stop_target_g(), events[0].stop_weight_g);
    assert_eq!(
        core.hot_water_target_json(),
        serde_json::to_string(&events[0]).unwrap()
    );
    assert_eq!(CremaCore::new().hot_water_target_json(), "null");
}

/// AC-HW29: a pour started at the group head — a bare state notification —
/// gets the app's weight stop, with the tare.
#[test]
fn ghc_hot_water_ratio_stops_at_target_weight() {
    let mut core = connected(ratio(3.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = weight(&mut core, 0, 0);
    core.set_test_profile_yield(Some(50.0));
    let out = state(&mut core, 6, 5, 0);
    assert!(tared(&out), "auto-tare on the group-head start");
    assert_eq!(core.hot_water_stop_target_g(), Some(150.0));
    // The tare lands, then 10 Hz at a brisk 24.5 g/s, up to 149 g: the
    // sensor-lag lead crosses 150, about 0.5 s × 24.5 g/s early.
    let stop = (100..=7_000).step_by(100).find_map(|t| {
        let centigrams = (t - 100) * 49 / 20;
        stopped_by_weight(&core.on_notification(
            Source::ScaleWeight,
            &bookoo(centigrams),
            u64::from(t),
        ))
        .then_some(centigrams)
    });
    assert!(
        stop.is_some_and(|cg| (10_000..14_100).contains(&cg)),
        "stopped at {stop:?} cg"
    );
}

/// AC-HW29: time mode arms no weight stop, whoever starts it.
#[test]
fn ghc_hot_water_time_mode_arms_nothing() {
    let mut core = connected(time(45.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = weight(&mut core, 0, 0);
    core.set_test_profile_yield(Some(50.0));
    let _ = state(&mut core, 6, 5, 0);
    assert_eq!(core.hot_water_stop_target_g(), None);
    assert!(!stopped_by_weight(&weight(&mut core, 300, 2_000)));
}

/// AC-HW30: the dose survives a reset, so a group-head pour after one and
/// before the sweep still arms its weight stop.
#[test]
fn hot_water_dose_survives_reset_for_ghc_pour() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(50.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = core.reset();
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = weight(&mut core, 0, 500);
    // The connect-time state read: Idle. (A first state already HotWater is
    // a pour that began before the link, see reset_mid_pour_does_not_rearm.)
    let _ = state(&mut core, 2, 0, 600);
    let _ = state(&mut core, 6, 5, 1_000);
    assert_eq!(core.hot_water_stop_target_g(), Some(150.0));
}

/// Validation P3-2: `reset()` mid-pour, then the same HotWater state, is a
/// pour this core didn't see start: no tare (the cup holds water already) and
/// no re-armed full target. The next pour arms as usual.
#[test]
fn reset_mid_pour_does_not_rearm() {
    let mut core = connected(ratio(3.0));
    core.set_test_profile_yield(Some(50.0));
    core.connect_scale("BOOKOO_SC", &[]);
    let _ = weight(&mut core, 0, 0);
    let _ = state(&mut core, 6, 5, 100);
    assert_eq!(core.hot_water_stop_target_g(), Some(150.0));
    let _ = core.reset();
    let _ = weight(&mut core, 80, 200);
    let out = state(&mut core, 6, 5, 300);
    assert!(!tared(&out), "no tare mid-pour");
    assert_eq!(core.hot_water_stop_target_g(), None, "not re-armed");
    let _ = state(&mut core, 2, 0, 400);
    let out = state(&mut core, 6, 5, 500);
    assert!(tared(&out));
    assert_eq!(
        core.hot_water_stop_target_g(),
        Some(150.0),
        "the next pour arms"
    );
}

/// AC-HW31: an espresso shot started at the group head arms the same rules
/// as one Crema starts — the auto-tare, stop-at-weight, max time and the
/// volume limit — before and after a reset.
#[test]
fn ghc_espresso_arms_same_rules_as_app_start() {
    let setup = || {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        core.set_test_profile_yield(Some(36.0));
        core.set_max_shot_duration(Some(80.0));
        core.set_test_volume_limit(Some(60.0));
        core.set_volume_stop_with_scale(true);
        let _ = state(&mut core, 2, 0, 0);
        core
    };
    let start = |core: &mut CremaCore, app: bool| -> (bool, crate::StopTargets) {
        let mut out = CoreOutput::default();
        if app {
            out = core.request_machine_state(MachineState::Espresso);
        }
        let started = state(core, 4, 5, 1_000);
        out.commands.extend(started.commands);
        // Weight goes live once the start's tare lands.
        let _ = weight(core, 0, 1_100);
        let targets = core
            .auto_stop
            .as_ref()
            .expect("an auto-stop is armed")
            .stop
            .targets();
        (tared(&out), targets)
    };
    let (app_tare, app_targets) = start(&mut setup(), true);
    let (ghc_tare, ghc_targets) = start(&mut setup(), false);
    assert!(app_tare && ghc_tare);
    assert_eq!(ghc_targets, app_targets);
    assert_eq!(ghc_targets.weight, Some(36.0));
    assert_eq!(ghc_targets.max_time, Some(80.0));
    assert_eq!(ghc_targets.volume, Some(60.0));
    let mut after_reset = setup();
    let _ = after_reset.reset();
    let _ = state(&mut after_reset, 2, 0, 500);
    let (reset_tare, reset_targets) = start(&mut after_reset, false);
    assert!(reset_tare);
    assert_eq!(reset_targets, app_targets);
}

/// The steam target Crema wants on the machine once eco has engaged, for a
/// user target of `steam_temp_c`.
fn eco_steam_target(steam_temp_c: f32) -> f32 {
    let mut core = connected(ratio(3.0));
    let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
        steam_temp_c,
        ..targets(ratio(3.0))
    });
    let _ = core.enable_steam_eco_mode(true, 0);
    let _ = core.on_tick(600_000);
    assert!(core.steam.is_eco_mode());
    core.desired_shot_settings().expect("targets").steam_temp_c
}

/// #318: 0 °C is the user's "off". Eco may lower a heater, never raise one.
#[test]
fn eco_leaves_a_steam_heater_set_to_off() {
    assert_eq!(eco_steam_target(0.0), 0.0);
}

#[test]
fn eco_never_raises_a_steam_target_below_the_eco_temperature() {
    assert_eq!(eco_steam_target(135.0), 135.0);
}

#[test]
fn eco_lowers_a_steam_target_above_the_eco_temperature() {
    assert_eq!(eco_steam_target(148.0), 136.0);
}

/// REVIEW-462 B1: the weight leg's lead on a scale that reads, or moves its
/// value, every 500 ms. A fast pour's steps there are 3 g off any trend that
/// starts at 0, so a rule that took each one off the lead's window kept its
/// trend at 0, and the lead with it: the stop came late by the whole lead.
/// The lead now takes off at most one load, and only between readings under
/// 300 ms apart, so these stop where main does. The scale shows the cup
/// 500 ms late, as a Bookoo does, which the lead covers.
mod lead_at_two_hz {
    use super::*;
    use crate::scale_estimate_tests::espresso;
    use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
    use de1_domain::stop::StopReason;

    /// A DE1 sample reporting `flow_ml_s`.
    fn sample_flow(t: u16, flow_ml_s: f32) -> [u8; 19] {
        let mut s = sample(t);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            s[4] = (flow_ml_s * 16.0).round() as u8;
        }
        s
    }

    /// A pour at `flow` ml/s from `onset` ms, a DE1 sample every 200 ms, and
    /// a scale reading every `every` ms whose value moves only every `hold`
    /// ms, 500 ms behind the cup. The first stop: its reason and the cup.
    fn drive(
        core: &mut CremaCore,
        t0: u64,
        flow: f32,
        onset: u64,
        every: u64,
        hold: u64,
    ) -> Option<(StopReason, f32)> {
        let mut t = t0;
        let mut poured = 0.0f32;
        let (mut held, mut held_at) = (0.0f32, 0u64);
        let mut seen_at = vec![0.0f32; usize::try_from(t0 / 50 + 1).unwrap_or(0)];
        while t < 120_000 {
            t += 50;
            let f = if t >= onset { flow } else { 0.0 };
            let mut reasons = vec![];
            if t.is_multiple_of(200) {
                let packet = sample_flow(u16::try_from(t / 8).unwrap_or(u16::MAX), f.max(0.3));
                reasons.extend(stop_reasons(&core.on_notification(
                    Source::De1ShotSample,
                    &packet,
                    t,
                )));
            }
            poured += f * 0.05;
            seen_at.push(poured);
            let seen = seen_at[usize::try_from(t.saturating_sub(500) / 50).unwrap_or(0)];
            if t >= held_at + hold || t == t0 + 50 {
                held = seen;
                held_at = t / hold * hold;
            }
            if t.is_multiple_of(every) {
                reasons.extend(stop_reasons(&core.on_notification(
                    Source::ScaleWeight,
                    &bookoo(held),
                    t + 1,
                )));
            }
            if t.is_multiple_of(100) {
                reasons.extend(stop_reasons(&core.on_tick(t + 2)));
            }
            if let Some(reason) = reasons.first() {
                return Some((*reason, poured));
            }
        }
        None
    }

    /// Hot water at 10 ml/s on a scale reading every 500 ms: main stops it
    /// at 150.0 g of 150, and REVIEW-462's head at 155.0 g.
    #[test]
    fn a_fast_hot_water_pour_on_a_2_hz_scale_keeps_its_lead() {
        let mut core = connected(ratio(3.0));
        core.connect_scale("BOOKOO_SC", &[]);
        let _ = weight(&mut core, 0, 0);
        core.set_test_profile_yield(Some(50.0));
        let _ = state(&mut core, 6, 5, 0);
        let _ = weight(&mut core, 0, 50);
        assert_eq!(core.hot_water_stop_target_g(), Some(150.0));
        let (reason, cup) = drive(&mut core, 0, 10.0, 0, 500, 500).expect("a stop");
        assert_eq!(reason, StopReason::Weight);
        assert!(cup <= 150.05, "stopped at {cup} g of 150");
    }

    /// H6a's scale: it notifies at 10 Hz, but its value moves every 0.5 s.
    /// An espresso at 8 g/s from 6.2 s: main stops it at 37.2 g of 36, and
    /// REVIEW-462's head at 42.8 g.
    #[test]
    fn an_8_g_s_espresso_on_a_scale_whose_value_moves_every_half_second_keeps_its_lead() {
        let mut core = espresso(36.0);
        let (reason, cup) = drive(&mut core, 100, 8.0, 6_200, 100, 500).expect("a stop");
        assert_eq!(reason, StopReason::Weight);
        assert!(cup <= 37.25, "stopped at {cup} g of 36");
    }
}

/// `recipe_overlay` (recipes-unified §3.6, M1): a recipe's pending Water step
/// writes its amount and temperature, and the user's come back after it.
mod recipe_overlay {
    use de1_domain::{
        FlowEnd, MachineSession, RecipeDoc, RecipeRun, RunArm, RunEvent, RunNow, StepStatus,
    };
    use serde_json::{Value, json};
    use std::time::Duration;

    use super::*;

    const WALL0: u64 = 1_790_000_000_000;

    fn now(ms: u64) -> RunNow {
        RunNow {
            mono_ms: ms,
            wall_ms: WALL0 + ms,
        }
    }

    fn doc(steps: Value) -> RecipeDoc {
        RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
            "steps": steps
        }))
        .unwrap()
    }

    fn water(id: &str, grams: f32, temp_c: Option<f32>) -> Value {
        json!({"id": id, "kind": "water", "amount": {"mode": "grams", "value": grams}, "tempC": temp_c})
    }

    fn shot() -> Value {
        json!({"id": "s_shot0001", "kind": "shot",
               "profile": {"type": "profile", "id": "p", "name": "Adaptive"},
               "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}})
    }

    /// Arm `steps` as the attributed run, the one whose flows count.
    fn arm(core: &mut CremaCore, steps: Value) {
        core.user_session.recipe_attribution = true;
        *core.user_session.recipe_run.for_test() = Some(RecipeRun::arm(
            doc(steps),
            RunArm::default(),
            "run:1".into(),
            now(0),
        ));
    }

    fn run(core: &mut CremaCore) -> &mut RecipeRun {
        core.user_session
            .recipe_run
            .for_test()
            .as_mut()
            .expect("a run")
    }

    /// A shot counted from start to end, with what the cup scale weighed:
    /// the run's own flow claim, standing in for a real shot's telemetry.
    fn counted(core: &mut CremaCore, kind: MachineSession, weighed_g: Option<f32>, at: u64) {
        let (claim, _) = run(core).flow_started(kind, now(at));
        assert!(claim.is_some(), "{kind:?} counts for a step");
        let end = FlowEnd {
            kind,
            id: format!("{kind:?}:{at}"),
            kept: true,
            ran_s: Some(10.0),
            weighed_g,
            finish_measured_c: None,
            steam_ran: None,
            previous_profile: false,
            started_ms: now(at).wall_ms,
        };
        let _ = run(core).flow_ended(&end, now(at + 1_000));
    }

    fn statuses(core: &CremaCore) -> Vec<StepStatus> {
        let run = core.user_session.recipe_run.as_ref().expect("a run");
        run.view(now(0)).steps.iter().map(|s| s.status).collect()
    }

    fn hot_water(p: &ShotSettings) -> (f32, f32) {
        (p.hot_water_volume_ml, p.hot_water_temp_c)
    }

    fn projected(out: &CoreOutput) -> Vec<(f32, f32)> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::ShotSettingsRead {
                    hot_water_volume,
                    hot_water_temp,
                    ..
                } => Some((*hot_water_volume, *hot_water_temp)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_water_step_writes_its_values_and_the_users_come_back_after_it() {
        let mut core = connected(volume(150.0));
        // A long black: the water, then the shot.
        arm(
            &mut core,
            json!([water("s_water001", 200.0, Some(85.0)), shot()]),
        );
        let out = core.on_tick(1_000);
        let w = packets(&out);
        assert_eq!(
            w.iter().map(hot_water).collect::<Vec<_>>(),
            vec![(200.0, 85.0)]
        );
        // Only the hot-water fields: steam stays the user's.
        assert_eq!((w[0].steam_temp_c, w[0].steam_timeout_s), (148.0, 12.0));
        assert_eq!(projected(&out), vec![(200.0, 85.0)]);
        assert_eq!(target_events(&out)[0].volume_ml, Some(200.0));
        // The machine's echo is Crema's own write, not a foreign change.
        let echo = core.on_notification(Source::De1ShotSettings, &w[0].encode(), 1_100);
        assert!(
            !echo
                .events
                .iter()
                .any(|e| matches!(e, Event::ShotSettingsForeignChange { .. }))
        );
        // The press and pour, through the DE1's own states: nothing is
        // written while it flows; its completion counts it for the step,
        // and the user's packet goes back at Idle.
        let _ = state(&mut core, 6, 5, 2_000);
        assert!(packets(&core.on_tick(2_500)).is_empty(), "held in HotWater");
        let out = state(&mut core, 2, 0, 3_000);
        assert_eq!(
            packets(&out).iter().map(hot_water).collect::<Vec<_>>(),
            vec![(150.0, 80.0)]
        );
        assert_eq!(projected(&out), vec![(150.0, 80.0)]);
        assert_eq!(ml(&core), 150.0);
        assert!(packets(&core.on_tick(4_000)).is_empty(), "written once");
        assert_eq!(statuses(&core), [StepStatus::Done, StepStatus::Current]);
        // The step's transition is queued for the shell as a checkpoint.
        let change = core.take_recipe_session_change().expect("a checkpoint");
        assert!(change.session_only && change.summary_row.is_none());
        assert!(change.events.iter().any(|e| matches!(e,
            RunEvent::FlowCounted { run_ref, .. } if run_ref.step_id == "s_water001")));
        // A second press pours the user's own dose and counts for nothing.
        let _ = state(&mut core, 6, 5, 5_000);
        assert_eq!(ml(&core), 150.0);
        let out = state(&mut core, 2, 0, 6_000);
        assert!(packets(&out).is_empty());
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(statuses(&core), [StepStatus::Done, StepStatus::Current]);
    }

    /// The spec's projection test: the overlay's values reach the packet and
    /// the projection the shells show, never the user's settings the shells
    /// persist as `qc_*` prefs and relay.
    #[test]
    fn the_overlay_never_becomes_the_users_settings() {
        let mut core = connected(volume(150.0));
        let users = core.user_session.steam_hotwater_targets.clone();
        arm(&mut core, json!([water("s_water001", 120.0, Some(92.0))]));
        let out = core.on_tick(1_000);
        assert_eq!(projected(&out), vec![(120.0, 92.0)]);
        let written = packets(&out)[0].encode();
        let _ = core.on_notification(Source::De1ShotSettings, &written, 1_100);
        assert_eq!(core.user_session.steam_hotwater_targets, users);
        // The shells' input, re-sent unchanged mid-step (a settings screen
        // saved), keeps the overlay; their own values stay theirs.
        let out = core.set_steam_hotwater_targets(&targets(volume(150.0)));
        assert!(
            packets(&out).is_empty(),
            "the overlay is already on the DE1"
        );
        assert_eq!(core.user_session.steam_hotwater_targets, users);
    }

    #[test]
    fn skip_and_end_drop_the_overlay() {
        for action in [
            de1_domain::RunActionKind::Skip,
            de1_domain::RunActionKind::End,
        ] {
            let mut core = connected(volume(150.0));
            arm(
                &mut core,
                json!([water("s_water001", 200.0, Some(85.0)), shot()]),
            );
            assert_eq!(hot_water(&packets(&core.on_tick(1_000))[0]), (200.0, 85.0));
            let run = run(&mut core);
            let _ = run.action(
                &de1_domain::RunAction {
                    run_id: "run:1".into(),
                    step_id: None,
                    action: de1_domain::RunActionKind::Start,
                },
                now(1_500),
            );
            let _ = run.action(
                &de1_domain::RunAction {
                    run_id: "run:1".into(),
                    step_id: Some("s_water001".into()),
                    action,
                },
                now(2_000),
            );
            assert_eq!(
                packets(&core.on_tick(2_500))
                    .iter()
                    .map(hot_water)
                    .collect::<Vec<_>>(),
                vec![(150.0, 80.0)],
                "{action:?}"
            );
        }
    }

    /// An Americano: the user's water until the shot is done, then × 3 the
    /// shot as the cup scale weighed it, stopped by the scale.
    #[test]
    fn times_shot_water_follows_the_poured_shot_and_stops_by_weight() {
        let mut core = connected(volume(150.0));
        core.connect_scale("BOOKOO_SC", &[]);
        let _ = weight(&mut core, 0, 1);
        arm(
            &mut core,
            json!([shot(), {"id": "s_water001", "kind": "water",
                            "amount": {"mode": "timesShot", "value": 3}}]),
        );
        assert!(
            packets(&core.on_tick(1_000)).is_empty(),
            "the shot comes first"
        );
        assert_eq!(ml(&core), 150.0);
        counted(&mut core, MachineSession::Shot, Some(40.0), 2_000);
        let out = weight(&mut core, 0, 40_000);
        // The scale stops it, so the DE1 still holds the backstop, and the
        // step has no temperature: the packet is the same bytes and isn't
        // written again. The target, its weight stop and the projection the
        // shells show move to 120.
        assert!(packets(&out).is_empty());
        assert_eq!(
            hot_water(&core.desired_shot_settings().unwrap()),
            (250.0, 80.0)
        );
        assert_eq!(target_events(&out)[0].volume_ml, Some(120.0));
        assert_eq!(ml(&core), 120.0);
        let _ = state(&mut core, 6, 5, 40_000);
        assert_eq!(core.hot_water_stop_target_g(), Some(120.0));
    }

    /// A step with no amount to pour (× a shot with no target and none
    /// weighed) keeps the user's dose; a DE1 asleep parks the run and drops
    /// the overlay.
    #[test]
    fn no_amount_keeps_the_users_and_parking_drops_it() {
        let mut core = connected(time(30.0));
        let users = core.hot_water_target();
        arm(
            &mut core,
            json!([{"id": "s_shot0001", "kind": "shot",
                    "profile": {"type": "profile", "id": "p", "name": "Adaptive"}},
                   {"id": "s_water001", "kind": "water", "tempC": 70,
                    "amount": {"mode": "timesShot", "value": 3}}]),
        );
        counted(&mut core, MachineSession::Shot, None, 1_000);
        let w = packets(&core.on_tick(40_000));
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].hot_water_temp_c, 70.0);
        assert_eq!(core.hot_water_target(), users);

        let mut core = connected(volume(150.0));
        arm(&mut core, json!([water("s_water001", 200.0, None)]));
        assert_eq!(hot_water(&packets(&core.on_tick(1_000))[0]), (200.0, 80.0));
        let _ = run(&mut core).de1_slept();
        assert_eq!(hot_water(&packets(&core.on_tick(2_000))[0]), (150.0, 80.0));
    }

    /// The step pours a volume whatever the user's mode; a 0 amount or
    /// temperature is no value, so the user's stands.
    #[test]
    fn the_step_pours_its_grams_as_a_volume_and_ignores_zeros() {
        for users in [time(30.0), ratio(3.0)] {
            let mut core = connected(users);
            arm(&mut core, json!([water("s_water001", 200.0, Some(85.0))]));
            let w = packets(&core.on_tick(1_000));
            assert_eq!(
                w.iter().map(hot_water).collect::<Vec<_>>(),
                vec![(200.0, 85.0)]
            );
            assert_eq!(w[0].hot_water_timeout_s, 60.0, "the volume backstop");
            let target = core.hot_water_target().unwrap();
            assert_eq!(target.mode, HotWaterMode::Volume);
            assert_eq!(
                core.user_session.steam_hotwater_targets,
                Some(targets(users))
            );
        }
        let mut core = connected(volume(150.0));
        arm(&mut core, json!([water("s_water001", 0.0, Some(0.0))]));
        assert!(
            packets(&core.on_tick(1_000)).is_empty(),
            "the user's packet"
        );
        assert_eq!(
            hot_water(&core.desired_shot_settings().unwrap()),
            (150.0, 80.0)
        );
    }

    /// Done re-arms the recipe for the next cup (§3.12). A recipe that
    /// starts with its Water step has that step pending again, so a press
    /// pours the next cup's water: the overlay stays for as long as that is
    /// true.
    #[test]
    fn a_recipe_rearmed_after_done_overlays_its_next_cups_water() {
        let mut core = connected(volume(150.0));
        arm(&mut core, json!([water("s_water001", 200.0, None)]));
        assert_eq!(hot_water(&packets(&core.on_tick(1_000))[0]), (200.0, 80.0));
        let _ = state(&mut core, 6, 5, 2_000);
        let _ = state(&mut core, 2, 0, 3_000);
        let run_id = run(&mut core).run_id().to_owned();
        assert_ne!(run_id, "run:1", "a new run for the next cup");
        // The pour closed the run: a recipe with no shot steps records its
        // run-only row with the closed run.
        let change = core.take_recipe_session_change().expect("the close");
        assert_eq!(change.run_id, "run:1");
        assert!(!change.session_only);
        let row = change.summary_row.expect("the run-only row");
        assert!(row.run_only);
        assert!(
            change
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::Closed(_)))
        );
        assert_eq!(
            hot_water(&core.desired_shot_settings().unwrap()),
            (200.0, 80.0)
        );
    }

    /// A closing pour always counts: after a kept shot the close has no row
    /// of its own (the shot owns the group); with the shot skipped, no shot
    /// ran, so the close carries the run-only row. A close only the shell
    /// can prove (here a step this build doesn't know, with no run-only
    /// row) waits for Mark done: the pour still counted, the overlay is off
    /// and no later pour counts for the step.
    #[test]
    fn a_closing_pour_always_counts() {
        let americano = || {
            json!([shot(), {"id": "s_water001", "kind": "water",
                            "amount": {"mode": "timesShot", "value": 3}}])
        };
        let mut core = connected(volume(150.0));
        arm(&mut core, americano());
        counted(&mut core, MachineSession::Shot, Some(40.0), 1_000);
        let _ = state(&mut core, 6, 5, 40_000);
        let _ = state(&mut core, 2, 0, 50_000);
        let change = core.take_recipe_session_change().expect("the close");
        assert!(!change.session_only && change.summary_row.is_none());
        assert!(
            change
                .events
                .iter()
                .any(|e| matches!(e, RunEvent::Closed(_)))
        );

        let mut core = connected(volume(150.0));
        arm(&mut core, americano());
        let run = run(&mut core);
        for (action, step) in [
            (de1_domain::RunActionKind::Start, None),
            (de1_domain::RunActionKind::Skip, Some("s_shot0001")),
        ] {
            let _ = run.action(
                &de1_domain::RunAction {
                    run_id: "run:1".into(),
                    step_id: step.map(str::to_owned),
                    action,
                },
                now(1_000),
            );
        }
        let _ = state(&mut core, 6, 5, 40_000);
        let _ = state(&mut core, 2, 0, 50_000);
        let change = core.take_recipe_session_change().expect("the close");
        assert!(!change.session_only);
        assert!(change.summary_row.as_ref().is_some_and(|row| row.run_only));
        let closed = change.events.iter().find_map(|e| match e {
            RunEvent::Closed(closed) => Some(closed),
            _ => None,
        });
        assert_eq!(
            closed.unwrap().record.status,
            de1_domain::RunStatus::Complete
        );

        // A recipe with a step this build doesn't know has no run-only row.
        let mut core = connected(volume(150.0));
        arm(
            &mut core,
            json!([{"id": "s_future01", "kind": "futureMachine", "group": "machine"},
                   water("s_water001", 200.0, Some(85.0))]),
        );
        assert_eq!(packets(&core.on_tick(1_000)).len(), 1);
        let _ = state(&mut core, 6, 5, 40_000);
        let out = state(&mut core, 2, 0, 50_000);
        let saved = core.take_recipe_session_change().expect("its checkpoint");
        assert!(saved.session_only, "close-pending is saved, nothing closed");
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_ne!(statuses(&core)[1], StepStatus::Unconfirmed);
        assert_eq!(
            packets(&out).iter().map(hot_water).collect::<Vec<_>>(),
            vec![(150.0, 80.0)],
            "the overlay is off"
        );
        // A second press pours the user's own dose and counts for nothing.
        let _ = state(&mut core, 6, 5, 60_000);
        let _ = state(&mut core, 2, 0, 70_000);
        assert!(core.pending_recipe_handoffs.is_empty());
        assert!(core.recipe_rowless_claim.is_none());
        assert_eq!(ml(&core), 150.0);
    }

    /// The no-scale Americano: × 3 the profile's target yield, never the
    /// user's own dose.
    #[test]
    fn times_shot_with_no_weight_follows_the_profiles_target_yield() {
        let mut core = connected(volume(150.0));
        let profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
        core.adopt_desired_profile(Some(&profile), &de1_domain::CupChanges::default());
        assert_eq!(core.desired_target_yield(), Some(36.0));
        arm(
            &mut core,
            json!([{"id": "s_shot0001", "kind": "shot",
                    "profile": {"type": "profile", "id": "p", "name": "Adaptive"}},
                   {"id": "s_water001", "kind": "water",
                    "amount": {"mode": "timesShot", "value": 3}}]),
        );
        counted(&mut core, MachineSession::Shot, None, 1_000);
        let out = core.on_tick(40_000);
        assert_eq!(
            packets(&out).iter().map(hot_water).collect::<Vec<_>>(),
            vec![(108.0, 80.0)]
        );
        assert_eq!(ml(&core), 108.0);
    }

    /// The DE1 sleeping parks an armed recipe, through its state reports:
    /// after the wake the user's hot water is back, and a pour counts for
    /// nothing.
    #[test]
    fn the_de1_sleeping_parks_the_recipe() {
        let mut core = connected(volume(150.0));
        arm(
            &mut core,
            json!([water("s_water001", 100.0, Some(85.0)), shot()]),
        );
        assert_eq!(
            packets(&core.on_tick(1_000))
                .iter()
                .map(hot_water)
                .collect::<Vec<_>>(),
            vec![(100.0, 85.0)]
        );
        // The user's packet goes back as it sleeps, and stays at the wake.
        let out = state(&mut core, 0, 0, 2_000);
        assert_eq!(
            packets(&out).iter().map(hot_water).collect::<Vec<_>>(),
            vec![(150.0, 80.0)]
        );
        let parked = core.take_recipe_session_change().expect("checkpointed");
        assert!(parked.session_only);
        assert!(parked.events.contains(&RunEvent::Parked));
        assert!(packets(&state(&mut core, 2, 0, 3_000)).is_empty());
        let _ = state(&mut core, 6, 5, 4_000);
        let _ = state(&mut core, 2, 0, 5_000);
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(statuses(&core), [StepStatus::Pending, StepStatus::Pending]);
        assert_eq!(ml(&core), 150.0);
        // Sleeping again changes nothing to checkpoint.
        let _ = state(&mut core, 0, 0, 6_000);
        assert!(core.pending_recipe_handoffs.is_empty());
        // An unattributed run parks with no checkpoint of its own.
        let mut core = connected(volume(150.0));
        arm(&mut core, json!([water("s_water001", 100.0, None), shot()]));
        core.user_session.recipe_attribution = false;
        let _ = state(&mut core, 0, 0, 2_000);
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(run(&mut core).phase(), de1_domain::RunPhase::Parked);
    }

    /// A reset mid-pour loses the claim: the step is Unconfirmed, still the
    /// one a press counts for, so the overlay is back after the reconnect.
    #[test]
    fn a_reset_mid_pour_leaves_the_step_unconfirmed() {
        let mut core = connected(volume(150.0));
        arm(&mut core, json!([water("s_water001", 200.0, None), shot()]));
        let _ = core.on_tick(1_000);
        let _ = state(&mut core, 6, 5, 2_000);
        let _ = core.reset();
        assert_eq!(statuses(&core)[0], StepStatus::Unconfirmed);
        core.link.settled = true;
        core.steam_timeout_on_de1 = Some(12);
        // The rest of that pour, first seen mid-flow, claims nothing.
        let _ = state(&mut core, 6, 5, 2_500);
        let out = state(&mut core, 2, 0, 3_000);
        assert_eq!(
            packets(&out).iter().map(hot_water).collect::<Vec<_>>(),
            vec![(200.0, 80.0)]
        );
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(statuses(&core)[0], StepStatus::Unconfirmed);
        // The next pour settles it.
        let _ = state(&mut core, 6, 5, 4_000);
        let _ = state(&mut core, 2, 0, 5_000);
        assert_eq!(statuses(&core), [StepStatus::Done, StepStatus::Current]);
    }

    /// A press that starts the armed run takes the cup's dose reading as the
    /// run's, as a shot that starts it does; a press once it runs, or one
    /// that counts for nothing, doesn't.
    #[test]
    fn a_press_that_starts_the_run_takes_the_cups_reading() {
        let long_black = || json!([water("s_water001", 200.0, None), shot()]);
        let mut core = connected(volume(150.0));
        arm(&mut core, long_black());
        let _ = core.set_cup_dose_reading(18.0, Duration::from_millis(500), WALL0 + 500);
        let seq = core.user_session.cup.dose_reading.map(|r| r.seq);
        assert!(seq.is_some());
        let _ = state(&mut core, 6, 5, 1_000);
        assert_eq!(core.user_session.recipe_reading_seq, seq);

        let mut core = connected(volume(150.0));
        arm(&mut core, long_black());
        let _ = run(&mut core).action(
            &de1_domain::RunAction {
                run_id: "run:1".into(),
                step_id: None,
                action: de1_domain::RunActionKind::Start,
            },
            now(500),
        );
        let _ = core.set_cup_dose_reading(18.0, Duration::from_millis(600), WALL0 + 600);
        let _ = state(&mut core, 6, 5, 1_000);
        assert_eq!(
            core.user_session.recipe_reading_seq, None,
            "already running"
        );

        // An Americano's water press before its shot counts for nothing.
        let mut core = connected(volume(150.0));
        arm(&mut core, json!([shot(), water("s_water001", 100.0, None)]));
        let _ = core.set_cup_dose_reading(18.0, Duration::from_millis(500), WALL0 + 500);
        let _ = state(&mut core, 6, 5, 1_000);
        assert_eq!(core.user_session.recipe_reading_seq, None);
        assert_eq!(run(&mut core).phase(), de1_domain::RunPhase::Armed);
    }

    /// The legacy guided-brew facade counts no flows, so it has no overlay.
    #[test]
    fn an_unattributed_run_has_no_overlay() {
        let mut core = connected(volume(150.0));
        arm(&mut core, json!([water("s_water001", 200.0, Some(85.0))]));
        core.user_session.recipe_attribution = false;
        assert!(packets(&core.on_tick(1_000)).is_empty());
        assert_eq!(ml(&core), 150.0);
        // Nor does a pour count for its step.
        let _ = state(&mut core, 6, 5, 2_000);
        let _ = state(&mut core, 2, 0, 3_000);
        assert!(core.pending_recipe_handoffs.is_empty());
        assert_eq!(run(&mut core).phase(), de1_domain::RunPhase::Armed);
    }
}

/// #1098 review 1: the shell never reports an idle-only packet. A packet
/// held behind it (here the time typed back) goes once the outcome is
/// overdue, idle-only since the DE1's timeout is in doubt; a read-back
/// showing the packet ends the wait at once.
#[test]
fn a_lost_outcome_holds_other_packets_only_until_its_deadline() {
    let mut core = connected(ratio(3.0));
    let typed = core.set_steam_time(40.0);
    assert_eq!(idle_only_timeouts(&typed), [40.0]);
    let back = core.set_steam_time(12.0);
    assert!(packets(&back).is_empty() && idle_only_bytes(&back).is_empty());
    assert!(idle_only_bytes(&core.on_tick(29_000)).is_empty());
    let late = core.on_tick(31_000);
    assert_eq!(idle_only_timeouts(&late), [12.0], "sent, idle-only");
    assert!(packets(&late).is_empty());

    // Steaming, a read-back of the packet: it landed, and the held edit
    // goes as an ordinary packet once the flow ends.
    let mut core = connected(ratio(3.0));
    let typed = core.set_steam_time(40.0);
    let _ = state(&mut core, 5, 7, 500);
    let mut edit = targets(ratio(3.0));
    edit.steam_timeout_s = 40.0;
    edit.hot_water_temp_c = 85.0;
    let held = core.set_steam_hotwater_targets(&edit);
    assert!(packets(&held).is_empty());
    let _ = core.on_notification(Source::De1ShotSettings, &idle_only_bytes(&typed)[0], 1_000);
    let idle = state(&mut core, 2, 0, 9_000);
    assert!(idle_only_bytes(&idle).is_empty());
    assert_eq!(
        packets(&idle)
            .last()
            .map(|p| (p.steam_timeout_s, p.hot_water_temp_c)),
        Some((40.0, 85.0))
    );
}

/// #1098 review 2: a dose changed while a steam-time outcome is pending
/// still reaches the pour; the steam time goes again on the next idle DE1
/// if the two packets raced.
#[test]
fn a_pour_gets_its_dose_behind_an_unreported_steam_time() {
    let mut core = connected(volume(150.0));
    let typed = core.set_steam_time(40.0);
    let _ = state(&mut core, 5, 7, 1_000);
    let mut edit = targets(volume(200.0));
    edit.steam_timeout_s = 40.0;
    let _ = core.set_steam_hotwater_targets(&edit);
    let pour = core.request_machine_state(MachineState::HotWater);
    let p = packets(&pour);
    assert_eq!(
        p.last().map(|p| (p.hot_water_volume_ml, p.steam_timeout_s)),
        Some((200.0, 12.0)),
        "the dose, on the timeout the DE1 is known to hold"
    );
    assert!(pour.commands.iter().any(|c| matches!(
        c,
        Command::WriteCharacteristic { target: WriteTarget::De1RequestedState, data, .. }
            if data == &[requested_state(MachineState::HotWater)]
    )));
    // The steam time landed too: which packet the DE1 took last is unknown.
    let _ = core.packet_result(&idle_only_bytes(&typed)[0], true);
    let _ = state(&mut core, 3, 0, 9_000);
    let idle = state(&mut core, 2, 0, 20_000);
    assert_eq!(idle_only_timeouts(&idle), [40.0], "sent again on Idle");
}

/// #1095: a new steam time's write timed out, and Hot Water is tapped in that
/// steam. The pour's packet carries the new time, not the old one the write
/// may have replaced, and the next idle DE1 settles it.
#[test]
fn a_pour_with_the_timeout_in_doubt_carries_the_wanted_time() {
    let mut core = connected(volume(150.0));
    let typed = core.set_steam_time(40.0);
    let _ = state(&mut core, 5, 7, 1_000);
    let _ = core.packet_unknown(&idle_only_bytes(&typed)[0]);
    let pour = core.request_machine_state(MachineState::HotWater);
    assert!(idle_only_bytes(&pour).is_empty());
    let sent: Vec<_> = packets(&pour)
        .iter()
        .map(|p| (p.hot_water_volume_ml, p.steam_timeout_s))
        .collect();
    assert_eq!(sent, [(150.0, 40.0)]);
    let _ = state(&mut core, 6, 5, 2_000);
    let idle = state(&mut core, 2, 0, 20_000);
    assert_eq!(idle_only_timeouts(&idle), [40.0]);
    let settled = core.packet_result(&idle_only_bytes(&idle)[0], true);
    assert!(idle_only_bytes(&settled).is_empty());
    assert!(core.on_tick(21_000).commands.is_empty(), "once");
}

/// #1095: with the timeout in doubt, the pour's packet goes idle-only, and
/// the shell drops it as the DE1 already pours. The dose still goes.
#[test]
fn a_dose_the_guard_held_still_reaches_the_pour() {
    let mut core = connected(volume(150.0));
    let typed = core.set_steam_time(40.0);
    let _ = core.packet_unknown(&idle_only_bytes(&typed)[0]);
    let pour = {
        let mut edit = targets(volume(200.0));
        edit.steam_timeout_s = 40.0;
        let mut out = core.set_steam_hotwater_targets(&edit);
        out.commands
            .extend(core.request_machine_state(MachineState::HotWater).commands);
        out
    };
    assert!(packets(&pour).is_empty());
    let queued = idle_only_bytes(&pour);
    assert!(!queued.is_empty());
    let _ = state(&mut core, 6, 5, 1_000);
    let mut sent = Vec::new();
    for data in &queued {
        sent.extend(packets(&core.packet_result(data, false)));
    }
    assert_eq!(
        sent.iter()
            .map(|p| p.hot_water_volume_ml)
            .collect::<Vec<_>>(),
        [200.0]
    );
    let idle = state(&mut core, 2, 0, 20_000);
    assert_eq!(idle_only_timeouts(&idle), [40.0], "and the steam time");
}

/// From Idle, the pour's packet behind an unreported steam time goes
/// idle-only: the DE1 takes both in order, and no ordinary packet moves
/// its timeout (I31).
#[test]
fn a_pour_from_idle_sends_its_packet_idle_only() {
    let mut core = connected(volume(150.0));
    let _ = core.set_steam_time(40.0);
    let mut edit = targets(volume(200.0));
    edit.steam_timeout_s = 12.0;
    let _ = core.set_steam_time(12.0);
    let _ = core.set_steam_hotwater_targets(&edit);
    let pour = core.request_machine_state(MachineState::HotWater);
    assert!(packets(&pour).is_empty(), "no ordinary packet");
    let sent: Vec<_> = idle_only_bytes(&pour)
        .iter()
        .filter_map(|b| ShotSettings::decode(b).ok())
        .map(|p| (p.hot_water_volume_ml, p.steam_timeout_s))
        .collect();
    assert_eq!(sent, [(200.0, 12.0)]);
    let last = pour.commands.last();
    assert!(matches!(
        last,
        Some(Command::WriteCharacteristic { target: WriteTarget::De1RequestedState, data, .. })
            if data == &[requested_state(MachineState::HotWater)]
    ));
}

/// #1098 review 3: a timed-out write may have landed. Steaming, no packet
/// is built on the old timeout; the next idle DE1 is sent the new one.
#[test]
fn an_unknown_outcome_builds_nothing_on_the_old_timeout() {
    let mut core = connected(ratio(3.0));
    let _ = core.enable_steam_eco_mode(true, 0);
    let _ = core.on_tick(600_000);
    let typed = core.set_steam_time(40.0);
    let _ = state(&mut core, 5, 7, 600_500);
    let out = core.packet_unknown(&idle_only_bytes(&typed)[0]);
    assert!(packets(&out).is_empty(), "no flush on a timeout in doubt");
    assert!(idle_only_bytes(&out).is_empty());
    let idle = state(&mut core, 2, 0, 640_000);
    assert_eq!(idle_only_timeouts(&idle), [40.0]);
    let settled = core.packet_result(&idle_only_bytes(&idle)[0], true);
    assert!(idle_only_bytes(&settled).is_empty());
}

/// #1098 review 2: a write times out, and its retry on Idle lands. That
/// confirmation ends the doubt: nothing is sent again on later Idle ticks.
#[test]
fn a_confirmed_retry_ends_the_doubt() {
    let mut core = connected(ratio(3.0));
    let typed = core.set_steam_time(40.0);
    let _ = core.packet_unknown(&idle_only_bytes(&typed)[0]);
    let retry = core.on_tick(1_000);
    assert_eq!(idle_only_timeouts(&retry), [40.0]);
    let _ = core.packet_result(&idle_only_bytes(&retry)[0], true);
    for t in [2_000, 3_000, 60_000] {
        let tick = core.on_tick(t);
        assert!(idle_only_bytes(&tick).is_empty(), "nothing again at {t} ms");
        assert!(packets(&tick).is_empty());
    }
}

/// #1098 review 4, #864: two idle-only packets on their way. The shells never
/// let an older one land on a newer one, so the newer one's delivery retires
/// the older: its late outcome, whatever it says, changes nothing, neither the
/// steam time on the DE1 nor what the water's limit knows of it.
#[test]
fn a_delivered_packet_retires_the_older_ones() {
    for late in [Some(true), Some(false), None] {
        let mut core = connected(ratio(3.0));
        let sweep = core.set_steam_time(30.0);
        let stepper = core.set_steam_time(45.0);
        let old = core.packet_token_of(&idle_only_bytes(&sweep)[0]);
        let first = core.packet_result(&idle_only_bytes(&stepper)[0], true);
        assert!(idle_only_bytes(&first).is_empty());
        assert_eq!(core.known_steam_timeout(), Some(45.0), "known at once");
        let last = match late {
            Some(delivered) => core.shot_settings_write_result(&old, delivered),
            None => core.shot_settings_write_unknown(&old),
        };
        assert_eq!(core.known_steam_timeout(), Some(45.0), "{late:?}");
        assert!(idle_only_bytes(&last).is_empty(), "{late:?}");
        assert!(
            idle_only_bytes(&core.on_tick(1_000)).is_empty(),
            "nothing goes again: {late:?}"
        );
    }
    // In order, nothing more.
    let mut core = connected(ratio(3.0));
    let sweep = core.set_steam_time(30.0);
    let stepper = core.set_steam_time(45.0);
    let a = core.packet_result(&idle_only_bytes(&sweep)[0], true);
    let b = core.packet_result(&idle_only_bytes(&stepper)[0], true);
    assert!(idle_only_bytes(&a).is_empty() && idle_only_bytes(&b).is_empty());
}

/// Which of two idle-only packets is newer is read from their tokens: a shell
/// may apply their outputs the other way round. Across a new link too.
#[test]
fn packet_tokens_count_up() {
    let mut core = connected(ratio(3.0));
    let token = |out: &CoreOutput| -> u32 {
        out.commands
            .iter()
            .find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettingsWhenIdle,
                    token: Some(token),
                    ..
                } => token.strip_prefix("packet-")?.parse().ok(),
                _ => None,
            })
            .expect("an idle-only packet with its number")
    };
    let a = token(&core.set_steam_time(30.0));
    let b = token(&core.set_steam_time(45.0));
    let _ = core.reset();
    assert!(a < b && b < core.next_token_number(), "{a} {b}");
}
