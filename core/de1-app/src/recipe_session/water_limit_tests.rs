//! The lower water limit behind an automatic water (#864,
//! [`crate::water_limit`]), through the real arm, shot, tick and report paths.
use de1_domain::{HotWaterDose, HotWaterMode, RunActionKind};
use de1_protocol::{MachineState, ShotSettings};
use serde_json::{Value, json};

use super::origins::tests::{act, arm_local, profile, run_id, shot_done, synced};
use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
use crate::water_limit::WaterLimitClaim;
use crate::{
    Command, CoreOutput, CremaCore, Source, SteamHotWaterTargets, StopReason, WriteTarget,
};

/// The user's own hot water: 150 ml at 80 °C.
fn users_water() -> SteamHotWaterTargets {
    SteamHotWaterTargets {
        steam_temp_c: 148.0,
        steam_timeout_s: 12.0,
        hot_water_temp_c: 80.0,
        hot_water: HotWaterDose {
            mode: HotWaterMode::Volume,
            volume_ml: 150.0,
            ..HotWaterDose::default()
        },
    }
}

fn water(id: &str, g: f32) -> Value {
    json!({"id": id, "kind": "water", "amount": {"mode": "grams", "value": g}, "tempC": 85})
}

fn shot() -> Value {
    json!({"id": "s_shot0001", "kind": "shot",
           "profile": {"type": "profile", "id": "profile:latte", "name": "Latte"},
           "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}})
}

fn state(core: &mut CremaCore, s: u8, sub: u8, at: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[s, sub], at)
}

fn weight(core: &mut CremaCore, g: f32, at: u64) -> CoreOutput {
    core.on_notification(Source::ScaleWeight, &bookoo(g), at)
}

/// The scale reads `g`, then a tick: what the two put out.
fn reading(core: &mut CremaCore, g: f32, at: u64) -> CoreOutput {
    let mut out = weight(core, g, at);
    out.commands.extend(core.on_tick(at + 1).commands);
    out
}

/// Every command of `out`, in order, as text.
fn writes(out: &CoreOutput) -> Vec<String> {
    let hex = |data: &[u8]| data.iter().map(|b| format!("{b:02x}")).collect::<String>();
    out.commands
        .iter()
        .map(|c| match c {
            Command::WriteCharacteristic { target, data, .. } => {
                format!("{target:?} {}", hex(data))
            }
            Command::WriteScale { data, .. } => format!("Scale {}", hex(data)),
            other => format!("{other:?}"),
        })
        .collect()
}

/// A shell: reports each idle-only packet delivered, and keeps the ordered
/// writes.
#[derive(Default)]
struct Shell {
    log: Vec<String>,
}

impl Shell {
    fn take(&mut self, core: &mut CremaCore, out: &CoreOutput) {
        self.log.extend(writes(out));
        for data in idle_only(out) {
            let next = core.packet_result(&data, true);
            self.take(core, &next);
        }
    }
}

/// The idle-only packets of `out`.
fn idle_only(out: &CoreOutput) -> Vec<Vec<u8>> {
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

/// How the scale behaves once the water runs.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Scale {
    /// The tare lands, then the cup fills.
    Good,
    /// The tare never lands: the coffee stays on the reading.
    NoTare,
    /// The last reading is the one before the water.
    LostAtOnce,
    /// Lost for good after 5 s of water.
    LostLater,
}

/// A core with a scale reading the 36 g shot, whose recipe has the water of
/// `waters` next, then the shell with every write so far.
fn after_the_shot(auto_tare: bool, waters: &[Value]) -> (CremaCore, Shell) {
    let mut shell = Shell::default();
    let mut core = synced(&profile("profile:daily"));
    core.set_auto_tare(auto_tare);
    let out = core.set_steam_hotwater_targets(&users_water());
    shell.take(&mut core, &out);
    core.connect_scale("BOOKOO_SC", &[]);
    let out = weight(&mut core, 0.0, 1_000);
    shell.take(&mut core, &out);
    let mut steps = vec![shot()];
    steps.extend_from_slice(waters);
    arm_local(&mut core, Value::Array(steps), &profile("profile:latte"));
    shot_done(&mut core, 1_500);
    let out = state(&mut core, 2, 0, 2_000);
    shell.take(&mut core, &out);
    let out = weight(&mut core, 36.0, 2_100);
    shell.take(&mut core, &out);
    (core, shell)
}

/// A tick at `at`, with the scale still reading `g`.
fn tick(core: &mut CremaCore, shell: &mut Shell, g: Option<f32>, at: u64) {
    if let Some(g) = g {
        let out = weight(core, g, at);
        shell.take(core, &out);
    }
    let out = core.on_tick(at + 1);
    shell.take(core, &out);
}

/// Water started at the group head at `from`, 5 ml/s for up to 60 s. Returns
/// Crema's stop, with the ml poured by then, and leaves the DE1 Idle.
fn water_runs(
    core: &mut CremaCore,
    shell: &mut Shell,
    scale: Scale,
    from: u64,
) -> Option<(StopReason, f32)> {
    if core.scale.codec.is_some() {
        tick(core, shell, Some(36.0), from - 50);
    }
    let out = state(core, 6, 5, from);
    shell.take(core, &out);
    let mut stop = None;
    let mut t = from + 100;
    while stop.is_none() && t < from + 60_000 {
        let out = core.on_notification(
            Source::De1ShotSample,
            &sample(u16::try_from(t / 8).unwrap()),
            t,
        );
        stop = stop_reasons(&out).first().copied();
        shell.take(core, &out);
        let ml = core.volume_integrator.pour_ml();
        let g = match scale {
            Scale::Good => Some(ml),
            Scale::NoTare => Some(36.0 + ml),
            Scale::LostAtOnce => None,
            Scale::LostLater => (t < from + 5_000).then_some(ml),
        };
        if stop.is_none()
            && let Some(g) = g
        {
            let out = weight(core, g, t + 1);
            stop = stop_reasons(&out).first().copied();
            shell.take(core, &out);
        }
        let out = core.on_tick(t + 2);
        stop = stop.or_else(|| stop_reasons(&out).first().copied());
        shell.take(core, &out);
        t += 100;
    }
    let ml = core.volume_integrator.pour_ml();
    let out = state(core, 2, 0, t);
    shell.take(core, &out);
    stop.map(|s| (s, ml))
}

/// An Americano made by hand: the shot, the recipe's water at the group head,
/// then the user's own, then one without a scale. Every command, in order, but the profile's frames.
fn by_hand(auto_tare: bool) -> Vec<String> {
    let (mut core, mut shell) = after_the_shot(auto_tare, &[water("s_water001", 109.0)]);
    tick(&mut core, &mut shell, Some(36.0), 3_000);
    water_runs(&mut core, &mut shell, Scale::Good, 4_000);
    tick(&mut core, &mut shell, Some(0.0), 70_000);
    water_runs(&mut core, &mut shell, Scale::Good, 71_000);
    core.disconnect_scale();
    tick(&mut core, &mut shell, None, 140_000);
    water_runs(&mut core, &mut shell, Scale::LostAtOnce, 141_000);
    for (s, at) in [(0, 210_000), (2, 211_000)] {
        let out = state(&mut core, s, 0, at);
        shell.take(&mut core, &out);
    }
    shell.log.retain(|l| !l.starts_with("De1ProfileFrame"));
    shell.log
}

/// What main sent before the limit (141725e33) for [`by_hand`],
/// with auto-tare and without: recorded from that code, not from this one.
const BEFORE_TARED: [&str; 18] = [
    "De1ShotSettings 00940c50963cc85d00",
    "Scale 030a0a000003",
    "Scale 030a0f000006",
    "De1ShotSettings 00940c50fa3cc85d00",
    "De1ShotSettings 00940c556d3cc85d00",
    "De1ShotSettings 00940c55fa3cc85d00",
    "Scale 030a01000008",
    "Stop",
    "CancelStop",
    "De1ShotSettings 00940c50fa3cc85d00",
    "De1ProfileHeader 0104010060",
    "Scale 030a01000008",
    "Stop",
    "CancelStop",
    "De1ProfileHeader 0104010060",
    "De1ShotSettings 00940c50963cc85d00",
    "CancelStop",
    "De1ProfileHeader 0104010060",
];
const BEFORE_UNTARED: [&str; 16] = [
    "De1ShotSettings 00940c50963cc85d00",
    "Scale 030a0a000003",
    "Scale 030a0f000006",
    "De1ShotSettings 00940c50fa3cc85d00",
    "De1ShotSettings 00940c556d3cc85d00",
    "De1ShotSettings 00940c55fa3cc85d00",
    "Stop",
    "CancelStop",
    "De1ShotSettings 00940c50fa3cc85d00",
    "De1ProfileHeader 0104010060",
    "Stop",
    "CancelStop",
    "De1ProfileHeader 0104010060",
    "De1ShotSettings 00940c50963cc85d00",
    "CancelStop",
    "De1ProfileHeader 0104010060",
];

/// The limit is only for a water that may start by itself. Without a claim
/// (the setting off, a machine that isn't allowed) the DE1 and the scale get
/// exactly the commands they got before it existed, in the same order.
#[test]
fn without_a_claim_every_write_is_as_before() {
    assert_eq!(by_hand(true), BEFORE_TARED);
    assert_eq!(by_hand(false), BEFORE_UNTARED);
}

const WATER: &str = "s_water001";

/// The limit claimed for the first water of the run.
fn claim(core: &mut CremaCore) {
    let run_id = run_id(core);
    core.claim_water_limit(WaterLimitClaim {
        run_id,
        step_id: WATER.into(),
    });
}

/// [`after_the_shot`] with its first water claimed and the packet written, but
/// no outcome reported. Returns the output that wrote it.
fn claimed(waters: &[Value]) -> (CremaCore, CoreOutput) {
    let (mut core, _) = after_the_shot(true, waters);
    claim(&mut core);
    let out = reading(&mut core, 36.0, 3_000);
    (core, out)
}

fn limits(packets: &[Vec<u8>]) -> Vec<f32> {
    packets
        .iter()
        .map(|b| ShotSettings::decode(b).unwrap().hot_water_volume_ml)
        .collect()
}

/// The packets written in the ordinary way in `out`.
fn ordinary(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettings,
                data,
                ..
            } => Some(data.clone()),
            _ => None,
        })
        .collect()
}

/// The claimed water's packet goes idle-only, once, and counts as held only
/// when the shell says it landed.
#[test]
fn the_claimed_limit_is_written_once_and_held_once_delivered() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let sent = idle_only(&out);
    assert_eq!(limits(&sent), [164.0]);
    assert!(ordinary(&out).is_empty());
    assert!(!core.water_limit_held(), "written isn't delivered");
    let next = core.packet_result(&sent[0], true);
    assert!(writes(&next).is_empty());
    assert!(core.water_limit_held());
    for at in [3_300, 3_600] {
        let out = reading(&mut core, 36.0, at);
        assert!(writes(&out).is_empty(), "written once");
    }
    assert!(core.water_limit_held());
}

/// A write that didn't land, or may not have, proves nothing and goes again.
/// So does one that a read-back contradicts.
#[test]
fn a_limit_not_known_to_have_landed_is_not_held() {
    for delivered in [Some(false), None] {
        let (mut core, out) = claimed(&[water(WATER, 109.0)]);
        let sent = idle_only(&out);
        let mut next = match delivered {
            Some(d) => core.packet_result(&sent[0], d),
            None => core.packet_unknown(&sent[0]),
        };
        assert!(!core.water_limit_held(), "{delivered:?}");
        let tick = core.on_tick(3_200);
        next.commands.extend(tick.commands);
        assert_eq!(limits(&idle_only(&next)), [164.0], "{delivered:?}");
        let _ = core.packet_result(&idle_only(&next)[0], true);
        assert!(core.water_limit_held(), "{delivered:?}");
    }
}

/// The DE1's own report of the packet proves it once nothing else can still
/// land. Another controller's packet ends the proof; Crema puts its own back
/// once and then leaves it.
#[test]
fn a_read_back_proves_the_limit_and_a_foreign_packet_ends_it() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let ours = idle_only(&out)[0].clone();
    let _ = core.packet_unknown(&ours);
    let _ = reading(&mut core, 36.0, 3_020);
    let _ = core.on_notification(Source::De1ShotSettings, &ours, 3_050);
    assert!(
        !core.water_limit_held(),
        "the user's older one may be coming"
    );
    let _ = core.packet_result(&ours, true);
    assert!(core.water_limit_held());
    let _ = core.on_notification(Source::De1ShotSettings, &ours, 3_070);
    assert!(core.water_limit_held());
    let mut theirs = ours.clone();
    theirs[4] = 250;
    let mut sent = Vec::new();
    for at in [3_100, 3_300, 3_500] {
        let mut out = core.on_notification(Source::De1ShotSettings, &theirs, at);
        assert!(!core.water_limit_held());
        out.commands.extend(core.on_tick(at + 1).commands);
        for data in idle_only(&out) {
            let _ = core.packet_result(&data, true);
            assert!(core.water_limit_held());
            sent.push(data);
        }
    }
    assert_eq!(sent, [ours], "restored once, not fought over");
    assert!(!core.water_limit_held());
}

/// A changed packet needs its own proof: the older one's outcome is not it.
#[test]
fn a_replaced_packet_needs_its_own_outcome() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let first = idle_only(&out)[0].clone();
    let out = core.set_steam_time(40.0);
    let second = idle_only(&out)[0].clone();
    assert_eq!(limits(std::slice::from_ref(&second)), [164.0]);
    let _ = core.packet_result(&first, true);
    assert!(!core.water_limit_held());
    let _ = core.packet_result(&second, true);
    assert!(core.water_limit_held());
}

/// From 167 g up the limit is the usual 250 ml, so the packet may already
/// have gone out in the ordinary way. It is sent again for its outcome, until
/// it has one.
#[test]
fn a_limit_equal_to_the_usual_one_is_still_proved() {
    let (mut core, _) = after_the_shot(true, &[water(WATER, 200.0)]);
    let _ = weight(&mut core, 36.0, 2_500);
    let _ = core.on_tick(2_501);
    claim(&mut core);
    let refused = idle_only(&core.on_tick(2_600));
    assert_eq!(limits(&refused), [250.0]);
    let mut out = core.packet_result(&refused[0], false);
    assert!(!core.water_limit_held());
    out.commands.extend(core.on_tick(2_650).commands);
    assert_eq!(idle_only(&out), refused, "asked again");
    let _ = core.packet_result(&refused[0], true);
    assert!(core.water_limit_held());
    assert!(writes(&core.on_tick(2_700)).is_empty());
}

/// Without a working scale nothing of Crema's stops the pour by weight, so
/// the DE1 holds the amount itself, as ever.
#[test]
fn without_a_scale_the_de1_holds_the_amount() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    core.disconnect_scale();
    let out = core.on_tick(3_300);
    assert_eq!(limits(&idle_only(&out)), [109.0]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    assert!(!core.water_limit_held());
}

/// The same water, claimed or not, whatever the scale does: Crema stops it at
/// the amount, not at the DE1's 164 ml, and the scale gets the same commands.
#[test]
fn crema_stops_at_the_amount_behind_the_lower_limit() {
    let run = |claims: bool, auto_tare: bool, scale: Scale| {
        let (mut core, mut shell) = after_the_shot(auto_tare, &[water(WATER, 109.0)]);
        if claims {
            claim(&mut core);
        }
        tick(&mut core, &mut shell, Some(36.0), 3_000);
        assert_eq!(core.water_limit_held(), claims);
        let stop = water_runs(&mut core, &mut shell, scale, 4_000);
        shell.log.retain(|l| l.starts_with("Scale") || l == "Stop");
        (stop, shell.log)
    };
    for auto_tare in [true, false] {
        for scale in [
            Scale::Good,
            Scale::NoTare,
            Scale::LostAtOnce,
            Scale::LostLater,
        ] {
            let (stop, log) = run(true, auto_tare, scale);
            let at = format!("auto-tare {auto_tare}, {scale:?}");
            let (_, ml) = stop.unwrap_or_else(|| panic!("no stop: {at}"));
            assert!((100.0..112.0).contains(&ml), "{ml} ml: {at}");
            assert_eq!((stop, log), run(false, auto_tare, scale), "{at}");
        }
    }
}

/// A packet Crema didn't write: 250 ml is a backstop, as ever, and any less
/// is the amount the DE1 stops at, even the limited packet's own bytes once
/// that one is known to be gone.
#[test]
fn only_250_ml_is_a_backstop_unless_crema_wrote_it_as_one() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let mut packet = idle_only(&out)[0].clone();
    let _ = core.packet_result(&packet, true);
    assert!(core.packet_is_backstop());
    // Crema has had its one restore, so it leaves these.
    core.foreign_restore_used = true;
    for (ml, backstop) in [(250, true), (249, false), (165, false), (164, false)] {
        packet[4] = ml;
        let _ = core.on_notification(Source::De1ShotSettings, &packet, 3_100);
        assert_eq!(core.packet_is_backstop(), backstop, "{ml} ml");
    }
}

/// A link lost mid-pour doesn't take the volume stop with it: the packet the
/// pour runs on is still a backstop.
#[test]
fn the_volume_stop_outlives_a_lost_link() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    assert!(core.packet_is_backstop());
    let _ = state(&mut core, 6, 5, 4_000);
    let _ = core.reset();
    let ours = idle_only(&out)[0].clone();
    let _ = core.on_notification(Source::De1ShotSettings, &ours, 5_000);
    assert!(core.packet_is_backstop());
    assert!(!core.water_limit_held());
}

/// Readings of 36 g every 200 ms, so the scale stays fresh, with a tick each.
fn readings(core: &mut CremaCore, from: u64, to: u64) -> CoreOutput {
    let mut out = CoreOutput::default();
    for at in (from..to).step_by(200) {
        out.commands.extend(reading(core, 36.0, at).commands);
    }
    out
}

/// The packets an idle DE1 is sent after `end` (from 5 s to 8 s) on a claimed
/// water, each delivered; with whether the limit still counts as held.
fn after(waters: &[Value], end: impl FnOnce(&mut CremaCore) -> CoreOutput) -> (Vec<f32>, bool) {
    let (mut core, out) = claimed(waters);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    let quiet = readings(&mut core, 3_200, 5_000);
    assert!(writes(&quiet).is_empty() && core.water_limit_held());
    let mut sent = Vec::new();
    let mut out = end(&mut core);
    for at in (8_000..9_000).step_by(200) {
        out.commands.extend(reading(&mut core, 36.0, at).commands);
        assert_eq!(limits(&ordinary(&out)), [0.0; 0], "each for its outcome");
        for data in idle_only(&out) {
            let _ = core.packet_result(&data, true);
            sent.push(data);
        }
        out = CoreOutput::default();
    }
    (limits(&sent), core.water_limit_held())
}

/// However the step ends, the DE1 gets the usual packet back, once, for its
/// outcome. The next water of the same recipe doesn't inherit the limit.
#[test]
fn the_usual_packet_comes_back_when_the_step_is_over() {
    let one = [water(WATER, 109.0)];
    let two = [water(WATER, 109.0), water("s_water002", 60.0)];
    let tap = |action, step: Option<&'static str>| {
        move |core: &mut CremaCore| {
            let _ = act(core, action, step, 5_000);
            readings(core, 5_100, 8_000)
        }
    };
    let pour = |core: &mut CremaCore| {
        let _ = state(core, 6, 5, 5_000);
        let mut out = readings(core, 5_100, 7_900);
        out.commands.extend(state(core, 2, 0, 7_900).commands);
        out
    };
    assert_eq!(
        after(&two, tap(RunActionKind::Skip, Some(WATER))),
        (vec![250.0], false)
    );
    assert_eq!(
        after(&two, tap(RunActionKind::Back, Some(WATER))),
        (vec![250.0], false)
    );
    assert_eq!(
        after(&two, tap(RunActionKind::Redo, Some("s_shot0001"))),
        (vec![250.0], false)
    );
    assert_eq!(
        after(&one, tap(RunActionKind::End, Some(WATER))),
        (vec![250.0], false)
    );
    assert_eq!(after(&two, pour), (vec![250.0], false));
    assert_eq!(after(&one, pour), (vec![250.0], false));
    let released = |core: &mut CremaCore| {
        core.release_water_limit();
        readings(core, 5_100, 8_000)
    };
    assert_eq!(after(&one, released), (vec![250.0], false));
}

/// The DE1 still shows the lower limit after the claim is gone: only the
/// user's packet, confirmed, ends the restore. After it, packets go out in
/// the ordinary way again.
#[test]
fn the_restore_ends_only_with_the_usual_packet() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let limited = idle_only(&out)[0].clone();
    let _ = core.packet_result(&limited, true);
    core.release_water_limit();
    let mut out = core.on_notification(Source::De1ShotSettings, &limited, 3_100);
    out.commands.extend(core.on_tick(3_101).commands);
    let restore = idle_only(&out);
    assert_eq!(limits(&restore), [250.0]);
    let _ = core.packet_result(&restore[0], true);
    let hotter = SteamHotWaterTargets {
        steam_temp_c: 150.0,
        ..users_water()
    };
    let out = core.set_steam_hotwater_targets(&hotter);
    assert!(idle_only(&out).is_empty());
    assert_eq!(limits(&ordinary(&out)), [250.0]);
}

/// The limited packet delivered, and the claim given up: the output that
/// asks for the usual packet back.
fn restoring() -> (CremaCore, Vec<u8>, CoreOutput) {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let limited = idle_only(&out)[0].clone();
    let _ = core.packet_result(&limited, true);
    core.release_water_limit();
    let out = reading(&mut core, 36.0, 3_200);
    assert_eq!(limits(&idle_only(&out)), [250.0]);
    (core, limited, out)
}

/// #1448 review 1: a refused restore, then the DE1 shows the lower limit it
/// still holds. The usual packet is still owed, for its outcome.
#[test]
fn a_refused_restore_is_still_owed_after_a_read_back() {
    let (mut core, limited, out) = restoring();
    let mut next = core.packet_result(&idle_only(&out)[0], false);
    let read = core.on_notification(Source::De1ShotSettings, &limited, 3_250);
    next.commands.extend(read.commands);
    next.commands
        .extend(reading(&mut core, 36.0, 3_400).commands);
    assert_eq!(limits(&ordinary(&next)), [0.0; 0]);
    assert_eq!(limits(&idle_only(&next)), [250.0]);
}

/// The claimed packet, and the retry sent once its outcome was 30 s overdue:
/// the two tokens.
fn overdue() -> (CremaCore, String, String) {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let first = packet_token(&out);
    let out = readings(&mut core, 3_200, 34_000);
    let retry = packet_token(&out);
    assert_ne!(first, retry);
    (core, first, retry)
}

/// The token of the one idle-only packet in `out`.
fn packet_token(out: &CoreOutput) -> String {
    let tokens: Vec<_> = out
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1ShotSettingsWhenIdle,
                token,
                ..
            } => token.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(tokens.len(), 1, "{tokens:?}");
    tokens[0].clone()
}

/// #1448 second review 1: an outcome that never comes. The retry's delivery
/// says the first can't land any more, so the limit is proved, and after it
/// the user's packet.
#[test]
fn an_outcome_that_never_comes_ends_with_a_later_delivery() {
    let (mut core, _, retry) = overdue();
    let _ = core.shot_settings_write_result(&retry, true);
    assert!(core.water_limit_held());
    core.release_water_limit();
    let restore = reading(&mut core, 36.0, 34_200);
    assert_eq!(limits(&idle_only(&restore)), [250.0]);
    let _ = core.shot_settings_write_result(&packet_token(&restore), true);
    let hotter = SteamHotWaterTargets {
        steam_temp_c: 150.0,
        ..users_water()
    };
    let out = core.set_steam_hotwater_targets(&hotter);
    assert!(idle_only(&out).is_empty(), "nothing owed any more");
}

/// #1448 review 2: a late outcome is its own write's. A late failure doesn't
/// speak for the retry, nor a late success for a retry that then failed.
#[test]
fn a_late_outcome_is_not_the_retrys() {
    let (mut core, first, retry) = overdue();
    let _ = core.shot_settings_write_unknown(&first);
    assert!(!core.water_limit_held());
    let _ = core.shot_settings_write_result(&retry, true);
    assert!(core.water_limit_held());

    let (mut core, first, retry) = overdue();
    let _ = core.shot_settings_write_result(&first, true);
    let _ = core.shot_settings_write_unknown(&retry);
    assert!(!core.water_limit_held());
}

/// #1448 second review 3: an outcome told twice, or on the next link, is no
/// news about a later write of the same packet.
#[test]
fn an_outcome_told_again_proves_nothing() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let first = packet_token(&out);
    let limited = idle_only(&out)[0].clone();
    let _ = core.shot_settings_write_result(&first, true);
    let mut theirs = limited.clone();
    theirs[4] = 200;
    let mut out = core.on_notification(Source::De1ShotSettings, &theirs, 3_100);
    out.commands
        .extend(reading(&mut core, 36.0, 3_200).commands);
    assert_eq!(idle_only(&out), [limited], "put back once");
    let _ = core.shot_settings_write_result(&first, true);
    assert!(!core.water_limit_held());
    let _ = core.shot_settings_write_result(&packet_token(&out), true);
    assert!(core.water_limit_held());

    let (mut core, first, retry) = overdue();
    let _ = core.reset();
    let _ = state(&mut core, 2, 0, 40_000);
    let _ = weight(&mut core, 36.0, 40_100);
    let _ = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 40_200);
    claim(&mut core);
    let _ = reading(&mut core, 36.0, 40_300);
    for old in [first, retry] {
        let _ = core.shot_settings_write_result(&old, true);
        assert!(!core.water_limit_held());
    }
}

/// #1448 second review 2: another controller answers each of Crema's packets
/// with its own, before Crema hears the outcome. Crema puts its packet back
/// once and then leaves it, unproved; the same while the user's is owed.
#[test]
fn a_controller_that_keeps_answering_is_not_fought() {
    for owed in [false, true] {
        let (mut core, out) = claimed(&[water(WATER, 109.0)]);
        let mut theirs = idle_only(&out)[0].clone();
        theirs[4] = 200;
        let mut out = out;
        if owed {
            let _ = core.packet_result(&idle_only(&out)[0], true);
            core.release_water_limit();
            out = reading(&mut core, 36.0, 3_100);
        }
        let mut sent = 0;
        for round in 0..20 {
            let at = 3_200 + round * 500;
            let mut next = CoreOutput::default();
            for token in idle_only(&out).iter().map(|_| packet_token(&out)) {
                sent += 1;
                let read = core.on_notification(Source::De1ShotSettings, &theirs, at);
                next.commands.extend(read.commands);
                let told = core.shot_settings_write_result(&token, true);
                next.commands.extend(told.commands);
            }
            next.commands
                .extend(reading(&mut core, 36.0, at + 200).commands);
            assert!(!core.water_limit_held());
            out = next;
        }
        assert_eq!(sent, 2, "owed: {owed}");
    }
}

/// #1448 review 2: another controller's packet shows while an outcome is on
/// its way. Which came last isn't known, so that outcome proves nothing.
#[test]
fn an_outcome_after_a_foreign_packet_proves_nothing() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let limited = idle_only(&out)[0].clone();
    let mut theirs = limited.clone();
    theirs[4] = 200;
    core.foreign_restore_used = true;
    let _ = core.on_notification(Source::De1ShotSettings, &theirs, 3_050);
    let _ = core.packet_result(&limited, true);
    assert!(!core.water_limit_held());
}

/// #1448 review 3: the scale goes, and it isn't known whether the DE1 took
/// the packet with the amount. It may still hold 164 ml, so Crema's own
/// volume stop ends a water started at the group head.
#[test]
fn the_volume_stop_stays_while_the_lower_limit_may_be_there() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    core.disconnect_scale();
    let exact = idle_only(&core.on_tick(3_300));
    assert_eq!(limits(&exact), [109.0]);
    assert!(core.packet_is_backstop(), "on its way");
    let _ = core.packet_unknown(&exact[0]);
    assert!(core.packet_is_backstop());
    let mut shell = Shell::default();
    let (reason, ml) = water_runs(&mut core, &mut shell, Scale::LostAtOnce, 4_000).expect("a stop");
    assert_eq!(reason, StopReason::Volume);
    assert!((100.0..112.0).contains(&ml), "{ml} ml");
}

/// #1448 review 3: once the DE1 is known to hold the amount, it stops there
/// itself, as ever.
#[test]
fn the_volume_stop_ends_with_the_lower_limit() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    core.disconnect_scale();
    let exact = idle_only(&core.on_tick(3_300));
    let _ = core.packet_result(&exact[0], true);
    assert!(!core.packet_is_backstop());
}

/// #1448 review 4: after a new link the DE1 shows another packet with the same
/// 164 ml. That is somebody's amount, and the DE1 stops there.
#[test]
fn another_packet_with_the_same_volume_is_no_backstop() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let limited = idle_only(&out)[0].clone();
    let _ = core.packet_result(&limited, true);
    let _ = core.reset();
    let mut theirs = limited.clone();
    theirs[3] -= 5; // another temperature
    let _ = state(&mut core, 6, 5, 5_000);
    let _ = core.on_notification(Source::De1ShotSettings, &theirs, 5_100);
    assert!(!core.packet_is_backstop());
}

/// #1448 review 5: the link goes before the usual packet is back. The new
/// one sends it for its outcome, until it has one.
#[test]
fn a_new_link_still_owes_the_usual_packet() {
    let (mut core, limited, _) = restoring();
    let _ = core.reset();
    let _ = core.on_notification(Source::De1ShotSettings, &limited, 5_000);
    let _ = state(&mut core, 2, 0, 5_050);
    let _ = weight(&mut core, 36.0, 5_100);
    let out = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 5_200);
    assert_eq!(limits(&ordinary(&out)), [0.0; 0]);
    let sent = idle_only(&out);
    assert_eq!(limits(&sent), [250.0]);
    let mut out = core.packet_unknown(&sent[0]);
    out.commands
        .extend(reading(&mut core, 36.0, 5_300).commands);
    assert_eq!(idle_only(&out), sent, "asked again");
    let _ = core.packet_result(&sent[0], true);
    let hotter = SteamHotWaterTargets {
        steam_temp_c: 150.0,
        ..users_water()
    };
    let out = core.set_steam_hotwater_targets(&hotter);
    assert!(idle_only(&out).is_empty(), "nothing owed any more");
}

/// Pausing leaves the step next, so its limit stays.
#[test]
fn a_paused_run_keeps_its_steps_limit() {
    let pause = |core: &mut CremaCore| {
        let _ = act(core, RunActionKind::Pause, None, 5_000);
        readings(core, 5_100, 8_000)
    };
    assert_eq!(after(&[water(WATER, 109.0)], pause), (vec![], true));
}

/// Leaving the step gives the claim up for good, also with no tick between.
#[test]
fn coming_back_to_the_step_does_not_bring_the_limit_back() {
    let there_and_back = |core: &mut CremaCore| {
        let _ = act(core, RunActionKind::Skip, Some(WATER), 5_000);
        let _ = act(core, RunActionKind::Back, Some("s_water002"), 5_050);
        readings(core, 5_100, 8_000)
    };
    let two = [water(WATER, 109.0), water("s_water002", 60.0)];
    let (sent, held) = after(&two, there_and_back);
    assert_eq!((sent, held), (vec![250.0], false));
}

/// An ordinary water right after a Skip pours the user's amount with the
/// usual limit: its packet is queued before the request.
#[test]
fn a_water_right_after_a_skip_has_the_usual_limit() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    let _ = act(&mut core, RunActionKind::Skip, Some(WATER), 3_300);
    let out = core.request_machine_state(MachineState::HotWater);
    let packets = [ordinary(&out), idle_only(&out)].concat();
    assert_eq!(limits(&packets), [250.0]);
    assert!(matches!(
        out.commands.last(),
        Some(Command::WriteCharacteristic {
            target: WriteTarget::De1RequestedState,
            ..
        })
    ));
    let _ = state(&mut core, 6, 5, 3_600);
    assert_eq!(core.hot_water_stop_target_g(), Some(150.0));
}

/// The restore can meet a press at the group head: the shell's guard holds
/// it, and the pour gets the user's packet at once.
#[test]
fn a_restore_held_by_a_pour_still_reaches_it() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    core.release_water_limit();
    let restore = idle_only(&core.on_tick(3_100));
    assert_eq!(limits(&restore), [250.0]);
    let _ = state(&mut core, 6, 5, 3_200);
    let out = core.packet_result(&restore[0], false);
    assert_eq!(limits(&ordinary(&out)), [250.0]);
}

/// A new link starts without the claim and with the usual packet, and a claim
/// for another run or step never holds.
#[test]
fn a_new_link_or_another_step_has_no_limit() {
    let (mut core, out) = claimed(&[water(WATER, 109.0)]);
    let _ = core.packet_result(&idle_only(&out)[0], true);
    let _ = core.reset();
    let _ = state(&mut core, 2, 0, 5_000);
    let _ = weight(&mut core, 36.0, 5_100);
    let out = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 5_200);
    let packets = [ordinary(&out), idle_only(&out)].concat();
    assert_eq!(limits(&packets), [250.0]);

    let (mut core, _) = after_the_shot(true, &[water(WATER, 109.0)]);
    let run_id = run_id(&core);
    for (run_id, step_id) in [("another", WATER), (run_id.as_str(), "s_shot0001")] {
        core.claim_water_limit(WaterLimitClaim {
            run_id: run_id.into(),
            step_id: step_id.into(),
        });
        let out = reading(&mut core, 36.0, 3_000);
        let packets = [ordinary(&out), idle_only(&out)].concat();
        assert!(limits(&packets).iter().all(|&ml| ml == 250.0));
        assert!(!core.water_limit_held());
    }
}
