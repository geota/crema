//! The hot water that starts by itself after a shot (#864,
//! [`crate::water_follow`]), through the real arm, shot, stop, save, packet
//! and report paths.
use std::time::Duration;

use de1_domain::idle_sleep::IdleSleepInput;
use de1_domain::{
    CremaProfile, CupChanges, HotWaterDose, HotWaterMode, RunAction, RunActionKind,
    ShotCaptureContext, WaterFollowKind, WaterFollowView,
};
use de1_protocol::{MachineState, MmrRegister, ShotSettings, requested_state};
use serde_json::{Value, json};

use super::ActionOrigin;
use super::origins::RelayToken;
use super::origins::tests::{ack, arm_local, naming, now, profile, synced};
use crate::scale_trust_tests::{bookoo, sample, stop_reasons};
use crate::shot_start::StartOrigin;
use crate::{
    Command, CoreOutput, CremaCore, Event, Source, SteamHotWaterTargets, StopReason, WriteTarget,
    mmr_reply,
};

const SLEEP: u8 = MachineState::Sleep as u8;
const IDLE: u8 = MachineState::Idle as u8;
const ESPRESSO: u8 = MachineState::Espresso as u8;
const STEAM: u8 = MachineState::Steam as u8;
const HOT_WATER: u8 = MachineState::HotWater as u8;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What the shell does.
#[derive(Clone, Copy)]
struct Shell {
    /// Packets are reported delivered.
    packets: bool,
    /// A finished shot is stored.
    saves: bool,
    /// A queued write leaves the queue at once.
    sends: bool,
    /// How long after Crema's Stop the DE1 acknowledges it, if it does.
    acks: Option<u64>,
}

/// A core with a scale on an idle DE1, and the shell around it. Time only
/// moves by [`Rig::run`], in steps of 100 ms with a reading and a tick each.
struct Rig {
    core: CremaCore,
    t: u64,
    /// What the scale reads; `None`, it is silent.
    grams: Option<f32>,
    /// What stands on the scale besides the coffee.
    cup_g: f32,
    /// Grams a second into the cup during a shot.
    rate: f32,
    shell: Shell,
    /// Tokens of the queued requests.
    queue: Vec<String>,
    /// Tokens of the packets not reported delivered.
    packets: Vec<String>,
    /// When the Stop on its way is acknowledged.
    stop_acked: Option<u64>,
    /// How often the user heard that cancelled water was stopped.
    cut: usize,
    /// How far ahead of the shot's end the stop was, as logged.
    ahead: Vec<i32>,
    /// When a HotWater was let out.
    let_out: Vec<u64>,
    /// Every command, in order, as text.
    log: Vec<String>,
    /// How many times the shells were told that the card changed.
    told: usize,
    /// Every display read is asked at every step.
    asked: bool,
    /// It starts at its group head.
    head: bool,
}

fn shot() -> Value {
    json!({"id": "s_shot0001", "kind": "shot",
           "profile": {"type": "profile", "id": "profile:latte", "name": "Latte"},
           "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}})
}

fn water(id: &str, g: f32) -> Value {
    json!({"id": id, "kind": "water", "amount": {"mode": "grams", "value": g}, "tempC": 85})
}

fn americano() -> Value {
    json!([shot(), water("s_water001", 109.0)])
}

/// The link is ready, and the DE1 said what it is.
fn facts(core: &mut CremaCore, ghc: u32, build: u32, model: u32) {
    let _ = core.idle_sleep(IdleSleepInput::Link { ready: true }, 40);
    for (register, value) in [
        (MmrRegister::GhcInfo, ghc),
        (MmrRegister::FirmwareVersion, build),
        (MmrRegister::MachineModel, model),
    ] {
        let _ = core.on_notification(Source::De1MmrRead, &mmr_reply(register, value), 40);
    }
}

impl Rig {
    /// The setting on, on a DE1 that Crema can start.
    fn new() -> Self {
        Self::with(&americano(), |core| facts(core, 0, 1333, 1))
    }

    /// The setting on in a stable build, on a DE1 started at its group head.
    fn at_the_group_head() -> Self {
        let mut rig = Self::with(&americano(), |core| {
            core.set_may_try_untested_water(false);
            facts(core, 3, 1359, 1);
        });
        rig.head = true;
        rig
    }

    /// A new link's DE1 says again what it is.
    fn facts_again(&mut self) {
        let (ghc, build) = if self.head { (3, 1359) } else { (0, 1333) };
        facts(&mut self.core, ghc, build, 1);
    }

    fn with(steps: &Value, set_up: impl FnOnce(&mut CremaCore)) -> Self {
        Self::with_profile(steps, &profile("profile:latte"), set_up)
    }

    fn with_profile(
        steps: &Value,
        latte: &CremaProfile,
        set_up: impl FnOnce(&mut CremaCore),
    ) -> Self {
        let mut core = synced(&profile("profile:daily"));
        core.set_transport_admission(true);
        core.set_water_follow(true);
        core.set_may_try_untested_water(true);
        let _ = core.set_steam_hotwater_targets(&SteamHotWaterTargets {
            steam_temp_c: 148.0,
            steam_timeout_s: 12.0,
            hot_water_temp_c: 80.0,
            hot_water: HotWaterDose {
                mode: HotWaterMode::Volume,
                volume_ml: 150.0,
                ..HotWaterDose::default()
            },
        });
        core.connect_scale("BOOKOO_SC", &[]);
        set_up(&mut core);
        let mut rig = Self {
            core,
            t: 1_000,
            grams: Some(0.0),
            cup_g: 0.0,
            rate: 2.5,
            shell: Shell {
                packets: true,
                saves: true,
                sends: true,
                acks: Some(100),
            },
            stop_acked: None,
            queue: Vec::new(),
            packets: Vec::new(),
            cut: 0,
            ahead: Vec::new(),
            let_out: Vec::new(),
            log: Vec::new(),
            told: 0,
            asked: false,
            head: false,
        };
        rig.run(200);
        arm_local(&mut rig.core, steps.clone(), latte);
        rig.run(2_000);
        rig
    }

    fn take(&mut self, out: &CoreOutput) {
        if self.asked {
            crate::recorded_commands_tests::read_all(&mut self.core);
        }
        self.told += out
            .events
            .iter()
            .filter(|e| matches!(e, crate::Event::WaterFollowChanged))
            .count();
        self.ahead.extend(out.events.iter().filter_map(|e| match e {
            Event::ShotStopTimed { ahead_ms } => Some(*ahead_ms),
            _ => None,
        }));
        self.cut += out
            .events
            .iter()
            .filter(|e| matches!(e, Event::CancelledWaterStopped { .. }))
            .count();
        if out.commands.contains(&Command::Stop) && self.stop_acked.is_none() {
            self.stop_acked = self.shell.acks.map(|after| self.t + after);
        }
        for c in &out.commands {
            self.log.push(match c {
                Command::WriteCharacteristic { target, data, .. } => format!("{target:?} {data:?}"),
                Command::WriteScale { data, .. } => format!("Scale {data:?}"),
                other => format!("{other:?}"),
            });
            let Command::WriteCharacteristic {
                target,
                data,
                token: Some(token),
            } = c
            else {
                continue;
            };
            match target {
                WriteTarget::De1ShotSettingsWhenIdle => {
                    self.packets.push(token.clone());
                    if self.shell.packets {
                        self.deliver();
                    }
                }
                WriteTarget::De1RequestedState => {
                    if data[0] == requested_state(MachineState::HotWater) {
                        self.queue.push(token.clone());
                    }
                    if self.shell.sends {
                        self.send();
                    }
                }
                _ => {}
            }
        }
        ack(&mut self.core, out, self.t);
        if self.shell.saves {
            self.save();
        }
    }

    /// The packets written so far are reported delivered.
    fn deliver(&mut self) {
        for token in std::mem::take(&mut self.packets) {
            let next = self.core.shot_settings_write_result(&token, true);
            self.take(&next);
        }
    }

    fn save(&mut self) {
        let at = 1_790_000_000_000 + self.t;
        loop {
            let ctx = ShotCaptureContext {
                completed_at: at,
                ..ShotCaptureContext::default()
            };
            if self.core.take_recipe_captured_shot(ctx).is_none()
                && self.core.take_recipe_session_change().is_none()
            {
                break;
            }
        }
    }

    /// The queued writes leave the queue, each asked about twice.
    fn send(&mut self) {
        for token in std::mem::take(&mut self.queue) {
            for _ in 0..2 {
                if self
                    .core
                    .accept_request(&token, ms(self.t), Some(IDLE), false)
                {
                    self.let_out.push(self.t);
                }
            }
        }
    }

    fn state(&mut self, state: u8, sub: u8) {
        let out = self
            .core
            .on_notification(Source::De1State, &[state, sub], self.t);
        self.take(&out);
    }

    fn weigh(&mut self) -> CoreOutput {
        let Some(g) = self.grams else {
            return CoreOutput::default();
        };
        let out = self
            .core
            .on_notification(Source::ScaleWeight, &bookoo(g + self.cup_g), self.t);
        self.take(&out);
        out
    }

    fn tick(&mut self) {
        let out = self.core.on_tick(self.t);
        self.take(&out);
    }

    fn run(&mut self, for_ms: u64) {
        for _ in 0..for_ms / 100 {
            self.t += 100;
            if let Some(at) = self.stop_acked.take_if(|at| *at <= self.t) {
                let out = self.core.stop_written(ms(at));
                self.take(&out);
            }
            self.weigh();
            self.tick();
        }
    }

    /// The scale reads `g` for 200 ms, then 36 g again.
    fn cup(&mut self, g: f32) {
        self.grams = Some(g);
        self.run(200);
        self.grams = Some(36.0);
        self.run(200);
    }

    /// The shot from its start to Crema's stop, 2.5 g/s to 36 g.
    fn pull(&mut self) -> Vec<StopReason> {
        self.heat();
        self.pour(20_000)
    }

    fn heat(&mut self) {
        self.state(ESPRESSO, 1);
        self.run(1_500);
    }

    /// A pour of `for_ms`, or to Crema's stop.
    fn pour(&mut self, for_ms: u64) -> Vec<StopReason> {
        self.state(ESPRESSO, 5);
        let from = self.t;
        while self.t < from + for_ms {
            self.t += 100;
            let mut out = self.core.on_notification(
                Source::De1ShotSample,
                &sample(u16::try_from(self.t / 10).unwrap()),
                self.t,
            );
            self.take(&out);
            #[allow(clippy::cast_precision_loss)]
            let g = (self.t - from) as f32 / 1_000.0 * self.rate;
            self.grams = self.grams.map(|_| g);
            out.events.extend(self.weigh().events);
            self.tick();
            let stops = stop_reasons(&out);
            if !stops.is_empty() {
                return stops;
            }
        }
        Vec::new()
    }

    /// The DE1 winds down and goes Idle, 400 ms after the stop.
    fn idle(&mut self) {
        self.run(200);
        self.state(ESPRESSO, 6);
        self.run(200);
        self.state(IDLE, 0);
    }

    /// The whole shot, to its first Idle report.
    fn shot(&mut self) -> u64 {
        assert_eq!(self.pull(), [StopReason::Weight]);
        self.idle();
        self.t
    }

    /// How many waters were let out by 20 s from now.
    fn waters(&mut self) -> usize {
        self.run(20_000);
        self.send();
        self.let_out.len()
    }

    fn act(&mut self, kind: RunActionKind) {
        let action = naming(&self.core, kind);
        let at = now(self.t);
        let _ = self
            .core
            .recipe_action(action, &ActionOrigin::LocalTap, at, None, None);
    }

    fn request(&mut self, state: MachineState) {
        let out = self.core.request_machine_state(state);
        self.take(&out);
    }

    fn step(&self) -> Option<String> {
        self.core.recipe_run_view().unwrap().current
    }

    /// The limits of the packets sent for their outcome.
    fn limits(&self) -> Vec<f32> {
        self.log
            .iter()
            .filter_map(|l| l.strip_prefix("De1ShotSettingsWhenIdle "))
            .map(|l| {
                let bytes: Vec<u8> = serde_json::from_str(l).unwrap();
                ShotSettings::decode(&bytes).unwrap().hot_water_volume_ml
            })
            .collect()
    }
}

/// The one way it does start: once, 4 to 5 s after the first Idle report,
/// with the lower limit on the DE1 by then.
#[test]
fn water_follows_a_shot_once() {
    let mut rig = Rig::new();
    let idle = rig.shot();
    rig.run(3_900);
    assert!(rig.let_out.is_empty());
    rig.run(100);
    assert_eq!(rig.let_out, [idle + 4_000]);
    assert_eq!(rig.limits().last(), Some(&164.0));
    rig.state(HOT_WATER, 5);
    rig.run(1_000);
    rig.state(IDLE, 0);
    assert_eq!(rig.waters(), 1);
}

type Then = fn(&mut Rig);
type SetUp = fn(&mut CremaCore);

/// Whatever ends it, at each time it can happen: no water, and the step
/// waits. Nothing done later brings it back.
#[test]
fn every_exit_is_final() {
    let anywhere: [(&str, Then); 21] = [
        ("an editor opened, and nothing changed", |r| {
            let out = r.core.recipe_editor_opened(ms(r.t));
            r.take(&out);
        }),
        ("Stop", |r| r.request(MachineState::Idle)),
        ("Sleep asked for", |r| {
            let _ = r.core.ask_headless_sleep_until(ms(r.t), None);
        }),
        ("the Start / stop button", |r| {
            let _ = r.core.button_start_stop(&mut CoreOutput::default());
        }),
        ("the Stop button", |r| {
            let _ = r.core.button_stop_running(&mut CoreOutput::default());
        }),
        ("the cup lifted and put back", |r| r.cup(-80.0)),
        ("the cup lifted a little", |r| r.cup(30.0)),
        ("a spoon in and out", |r| r.cup(60.0)),
        ("the scale lost", |r| {
            r.core.disconnect_scale();
            r.core.connect_scale("BOOKOO_SC", &[]);
        }),
        ("the scale's link lost and back (web)", |r| {
            r.core.scale_link_lost();
            r.core.scale_link_ready();
        }),
        ("the scale's link lost and back (Android)", |r| {
            let out = r.core.scale_link_lost_for_water();
            r.take(&out);
        }),
        ("another scale", |r| {
            r.core.connect_scale("BOOKOO_OTHER", &[]);
        }),
        ("the link lost", |r| {
            let _ = r.core.de1_link_lost();
            r.state(IDLE, 0);
            r.facts_again();
        }),
        ("a reset", |r| {
            let _ = r.core.reset();
            r.state(IDLE, 0);
            r.facts_again();
        }),
        ("the setting off and on", |r| {
            r.core.set_water_follow(false);
            r.core.set_water_follow(true);
        }),
        ("a shell that stops asking", |r| {
            r.core.set_transport_admission(false);
            r.run(100);
            r.core.set_transport_admission(true);
        }),
        ("auto-tare off", |r| {
            r.core.set_auto_tare(false);
            r.run(100);
            r.core.set_auto_tare(true);
        }),
        ("a mirror", |r| {
            r.core.set_read_only(true);
            r.core.set_read_only(false);
        }),
        ("a state it can't read", |r| {
            let _ = r.core.on_notification(Source::De1State, &[], r.t);
        }),
        ("End", |r| r.act(RunActionKind::End)),
        ("Pause and Resume", |r| {
            r.act(RunActionKind::Pause);
            r.act(RunActionKind::Resume);
        }),
    ];
    let idle_only: [(&str, Then); 10] = [
        ("Skip", |r| r.act(RunActionKind::Skip)),
        ("Back", |r| r.act(RunActionKind::Back)),
        ("Redo", |r| r.act(RunActionKind::Redo)),
        ("another recipe", |r| {
            if r.step().as_deref() == Some("s_shot0001") {
                r.run(1_500);
            }
            r.act(RunActionKind::End);
            r.save();
            arm_local(&mut r.core, americano(), &profile("profile:latte"));
        }),
        ("a tare", |r| {
            let _ = r.core.tare_scale();
        }),
        ("a steam", |r| {
            r.state(STEAM, 7);
            r.run(500);
            r.state(IDLE, 0);
        }),
        ("a sleep", |r| {
            r.state(SLEEP, 0);
            r.state(IDLE, 0);
        }),
        ("a shot by hand", |r| {
            let _ = r.core.start_shot_from(
                &profile("profile:latte"),
                &CupChanges::default(),
                ms(r.t),
                StartOrigin::Here,
            );
            r.request(MachineState::Idle);
        }),
        ("a refused Skip", |r| {
            let mut action = naming(&r.core, RunActionKind::Skip);
            action.step_id = Some("s_shot0001".into());
            let at = now(r.t);
            assert!(
                r.core
                    .recipe_action(action, &ActionOrigin::LocalTap, at, None, None)
                    .is_err()
            );
        }),
        ("a firmware flash", |r| {
            r.core.firmware_lock_override = true;
            r.run(100);
            r.core.firmware_lock_override = false;
        }),
    ];
    for rig_of in [Rig::new, Rig::at_the_group_head] {
        for (what, exit) in anywhere {
            // Between the automatic stop and Idle.
            let mut rig = rig_of();
            assert_eq!(rig.pull(), [StopReason::Weight]);
            exit(&mut rig);
            rig.idle();
            assert_eq!(rig.waters(), 0, "{what}, before Idle");
        }
        for (what, exit) in anywhere.into_iter().chain(idle_only) {
            for after in [0, 1_500, 3_900] {
                let mut rig = rig_of();
                rig.shot();
                rig.run(after);
                exit(&mut rig);
                assert_eq!(rig.waters(), 0, "{what}, {after} ms after Idle");
            }
            // Its write waits in the queue.
            let mut rig = rig_of();
            rig.shell.sends = false;
            rig.shot();
            rig.run(4_200);
            assert_eq!(rig.queue.len(), 1, "{what}");
            exit(&mut rig);
            rig.send();
            assert_eq!(rig.waters(), 0, "{what}, once queued");
        }
    }
}

/// A scale silent for over a second may have missed the cup coming off.
/// Shorter gaps are ordinary.
#[test]
fn a_silent_scale_ends_it() {
    for (silent, waters) in [(1_200, 0), (800, 1)] {
        for after in [0, 1_500, 2_700] {
            let mut rig = Rig::new();
            rig.shot();
            rig.run(after);
            let g = rig.grams.take();
            rig.run(silent);
            rig.grams = g;
            assert_eq!(rig.waters(), waters, "{silent} ms, {after} ms after Idle");
        }
    }
}

/// #1456's finding 4: both buttons end it, whatever they are refused for.
#[test]
fn a_refused_scale_button_is_a_stop_all_the_same() {
    for start_stop in [true, false] {
        let mut rig = Rig::new();
        rig.shot();
        rig.run(2_000);
        let mut out = CoreOutput::default();
        let refused = if start_stop {
            rig.core.button_start_stop(&mut out)
        } else {
            rig.core.button_stop_running(&mut out)
        };
        assert!(refused.is_err());
        assert_eq!(rig.waters(), 0, "{start_stop}");
    }
}

/// #1456's finding 5: a report or a reading the shell has and this core
/// doesn't may say that the cup is off. The refusal is final.
#[test]
fn nothing_goes_ahead_of_an_input_not_handled_yet() {
    for behind in [true, false] {
        let mut rig = Rig::new();
        rig.shell.sends = false;
        rig.shot();
        rig.run(4_100);
        let token = rig.queue.pop().expect("queued");
        let yes = rig
            .core
            .accept_request(&token, ms(rig.t), Some(IDLE), behind);
        assert_eq!(yes, !behind);
        assert!(
            !rig.core
                .accept_request(&token, ms(rig.t), Some(IDLE), false)
        );
        assert_eq!(rig.waters(), 0);
    }
}

/// Only Crema's own weight or volume stop leads to water.
#[test]
fn a_shot_that_crema_did_not_stop_on_its_target_leads_nowhere() {
    // The group head, or the profile's end.
    let mut rig = Rig::new();
    rig.heat();
    assert!(rig.pour(10_000).is_empty());
    rig.idle();
    assert_eq!(rig.waters(), 0, "no stop");

    let mut rig = Rig::new();
    rig.core.set_max_shot_duration(Some(8.0));
    assert_eq!(rig.pull(), [StopReason::MaxTime]);
    rig.idle();
    assert_eq!(rig.waters(), 0, "the maximum time");

    // The Idle that ended the shot came no later than Crema's stop.
    let mut rig = Rig::new();
    assert_eq!(rig.pull(), [StopReason::Weight]);
    rig.state(IDLE, 0);
    assert_eq!(rig.waters(), 0, "the order is unclear");
}

/// A volume stop leads on as a weight stop does. A shot too short to keep
/// isn't counted, and keeping it later brings nothing back.
#[test]
fn a_volume_stop_leads_on_but_not_from_a_discarded_shot() {
    for (ml, waters, step) in [(30, 1, "s_water001"), (3, 0, "s_shot0001")] {
        let latte = CremaProfile {
            max_total_volume_ml: ml,
            ..profile("profile:latte")
        };
        let mut rig = Rig::with_profile(&americano(), &latte, |core| {
            facts(core, 0, 1333, 1);
            core.set_volume_stop_with_scale(true);
        });
        rig.shell.saves = ml == 30;
        rig.rate = if ml == 30 { 2.5 } else { 1.0 };
        assert_eq!(rig.pull(), [StopReason::Volume]);
        rig.idle();
        rig.run(2_000);
        rig.save();
        assert_eq!(rig.waters(), waters, "{ml} ml");
        assert_eq!(rig.step().as_deref(), Some(step), "{ml} ml");
    }
}

/// A shot stopped by its volume, with a scale that saw no coffee or whose zero
/// moved, says nothing of a cup.
#[test]
fn without_coffee_on_a_zeroed_scale_there_is_no_cup() {
    let latte = CremaProfile {
        max_total_volume_ml: 30,
        ..profile("profile:latte")
    };
    let by_volume = || {
        Rig::with_profile(&americano(), &latte, |core| {
            facts(core, 0, 1333, 1);
            core.set_volume_stop_with_scale(true);
        })
    };
    for (rate, waters) in [(2.5, 1), (0.0, 0), (0.1, 0)] {
        let mut rig = by_volume();
        rig.rate = rate;
        assert_eq!(rig.pull(), [StopReason::Volume]);
        rig.idle();
        assert_eq!(rig.waters(), waters, "{rate} g/s");
        if waters == 0 {
            assert_eq!(
                title(&rig).as_deref(),
                Some("No coffee on the scale, so the water didn’t start.")
            );
        }
    }
    // Something landed on the scale and left as the water began.
    let mut rig = by_volume();
    rig.rate = 0.0;
    rig.heat();
    assert!(rig.pour(1_000).is_empty());
    rig.grams = Some(60.0);
    rig.run(500);
    rig.rate = 2.5;
    assert_eq!(rig.pour(20_000), [StopReason::Volume]);
    rig.idle();
    assert_eq!(rig.waters(), 0, "a zero that moved");
}

/// The DE1 must acknowledge Crema's Stop. When, next to its report that the
/// shot ends, doesn't matter: a real one gives the two 14 to 32 ms apart (X95).
#[test]
fn only_a_stop_the_de1_acknowledged_leads_on() {
    // The DE1 winds down 200 ms after the decision.
    for (acks, waters, ahead) in [
        (Some(100), 1, Some(100)),
        (Some(150), 1, Some(50)),
        // The owner's DE1, on three shots.
        (Some(168), 1, Some(32)),
        (Some(186), 1, Some(14)),
        (Some(200), 1, Some(0)),
        (Some(300), 1, Some(-100)),
        // A slow link: someone may have stopped it at the machine meanwhile.
        (Some(500), 1, Some(-300)),
        (Some(501), 0, Some(-301)),
        (Some(1_800), 0, Some(-1_600)),
        (None, 0, None),
    ] {
        let mut rig = Rig::new();
        rig.shell.acks = acks;
        rig.shot();
        assert_eq!(rig.waters(), waters, "{acks:?}");
        assert_eq!(rig.ahead, ahead.into_iter().collect::<Vec<_>>(), "{acks:?}");
        let words = match acks {
            _ if waters == 1 => None,
            Some(_) => Some("The shot didn’t stop at its target, so the water is waiting."),
            None => Some("The water didn’t start."),
        };
        if words.is_some() {
            assert_eq!(title(&rig).as_deref(), words, "{acks:?}");
        }
    }
    // Heard after the end, inside the window and after it.
    for (heard, waters) in [(3_000, 1), (4_500, 1), (6_000, 0)] {
        let mut rig = Rig::new();
        rig.shell.acks = None;
        assert_eq!(rig.pull(), [StopReason::Weight]);
        let decided = rig.t;
        // One from before the decision isn't this Stop's.
        let _ = rig.core.stop_written(ms(decided));
        rig.idle();
        rig.run(heard);
        for at in [decided + 150, decided + 900] {
            let out = rig.core.stop_written(ms(at));
            rig.take(&out);
        }
        assert_eq!(rig.waters(), waters, "heard {heard} ms after the end");
        assert_eq!(rig.ahead, [50], "the first counts");
    }
    // The DE1 took the Stop at once, or late, but the shot ran on.
    for (acked, after, waters) in [(40, 300, 1), (40, 400, 0), (590, 400, 0), (1_830, 1_700, 0)] {
        let mut rig = Rig::new();
        rig.shell.acks = Some(acked);
        assert_eq!(rig.pull(), [StopReason::Weight]);
        rig.run(after);
        rig.idle();
        assert_eq!(rig.waters(), waters, "ended {} ms later", after + 200);
    }
    // The end was reported no later than the decision: not its answer.
    let mut rig = Rig::new();
    assert_eq!(rig.pull(), [StopReason::Weight]);
    rig.state(ESPRESSO, 6);
    rig.idle();
    assert_eq!(rig.waters(), 0, "ended as Crema decided");
    // A person's Stop, on top of Crema's.
    let mut rig = Rig::new();
    assert_eq!(rig.pull(), [StopReason::Weight]);
    rig.request(MachineState::Idle);
    rig.idle();
    assert_eq!(rig.waters(), 0);
    assert!(rig.ahead.is_empty());
}

/// A save or the packet's confirmation may come late, inside the window. It
/// never moves it.
#[test]
fn what_is_late_is_waited_for_to_the_end_of_the_window() {
    type Part = fn(&mut Shell) -> &mut bool;
    let late: [(&str, Part); 2] = [("save", |s| &mut s.saves), ("packet", |s| &mut s.packets)];
    for (what, part) in late {
        for (after, waters) in [(4_500, 1), (5_100, 0)] {
            let mut rig = Rig::new();
            *part(&mut rig.shell) = false;
            let idle = rig.shot();
            rig.run(after);
            assert!(rig.let_out.is_empty(), "{what}");
            *part(&mut rig.shell) = true;
            if what == "save" {
                rig.save();
            } else {
                rig.deliver();
            }
            assert_eq!(rig.waters(), waters, "{what} {after}");
            assert!(rig.let_out.iter().all(|t| *t <= idle + 5_000), "{what}");
        }
    }
}

/// The queue may hold the write to the end of the window, not past it.
#[test]
fn the_queue_may_hold_it_to_the_end_of_the_window() {
    for (after, waters) in [(5_000, 1), (5_100, 0)] {
        let mut rig = Rig::new();
        rig.shell.sends = false;
        rig.shot();
        rig.run(after);
        rig.send();
        assert_eq!(rig.let_out.len(), waters, "{after}");
    }
}

/// Where the shot was started.
#[test]
fn a_shot_a_remote_started_never_leads_to_water() {
    let latte = profile("profile:latte");
    let relayed = |until| ActionOrigin::Relayed(RelayToken::mint(until));
    let recipe = |rig: &mut Rig, origin: &ActionOrigin| {
        let mut action = naming(&rig.core, RunActionKind::StartMachine);
        action.step_id = Some("s_shot0001".into());
        let at = now(rig.t);
        rig.core
            .recipe_action(action, origin, at, None, None)
            .unwrap();
    };
    let coffee = |rig: &mut Rig, origin| {
        let started = rig
            .core
            .start_shot_from(&latte, &CupChanges::default(), ms(rig.t), origin);
        assert!(started.accepted);
        rig.take(&started.output);
    };
    let water = |rig: &mut Rig| {
        rig.shot();
        rig.waters()
    };
    let mut rig = Rig::new();
    recipe(&mut rig, &ActionOrigin::LocalTap);
    assert_eq!(water(&mut rig), 1, "Start here");
    let mut rig = Rig::new();
    coffee(&mut rig, StartOrigin::Here);
    rig.run(500);
    assert_eq!(water(&mut rig), 1, "Coffee here");

    let mut rig = Rig::new();
    let (begin, at) = (naming(&rig.core, RunActionKind::Start), now(rig.t));
    rig.core
        .recipe_action(begin, &relayed(u64::MAX), at, None, None)
        .unwrap();
    rig.core.pending_recipe_handoffs.clear();
    recipe(&mut rig, &relayed(u64::MAX));
    assert_eq!(water(&mut rig), 0, "a remote's Start");
    let mut rig = Rig::new();
    coffee(&mut rig, StartOrigin::Elsewhere);
    rig.run(500);
    assert_eq!(water(&mut rig), 0, "a remote's Coffee");
    let mut rig = Rig::new();
    let started = rig
        .core
        .start_shot(&latte, &CupChanges::default(), ms(rig.t));
    rig.take(&started.output);
    rig.run(500);
    assert_eq!(water(&mut rig), 0, "nobody said");
    let mut rig = Rig::new();
    rig.request(MachineState::Espresso);
    assert_eq!(water(&mut rig), 0, "a raw request");

    // A remote's request the DE1 hasn't answered, then a tap here: the shot
    // could be either's.
    let mut rig = Rig::new();
    rig.request(MachineState::Espresso);
    coffee(&mut rig, StartOrigin::Here);
    rig.run(500);
    assert_eq!(water(&mut rig), 0, "either's");
    // One the DE1 answered with something else is over.
    let mut rig = Rig::new();
    rig.request(MachineState::Espresso);
    rig.state(MachineState::HotWaterRinse as u8, 5);
    rig.run(500);
    rig.state(IDLE, 0);
    assert_eq!(water(&mut rig), 1, "the group head's, after a flush");
}

/// Every row of the machine table, by what the DE1 said on this link.
#[test]
fn only_a_machine_read_on_this_link_and_allowed_gets_water() {
    let cases = [
        ("Crema starts it", 0, 1333, 1, 1),
        ("Crema starts it, 4", 4, 1363, 1, 1),
        ("group head, 1358", 3, 1358, 1, 0),
        ("group head, 1359", 3, 1359, 1, 1),
        ("group head, withdrawn", 3, 1363, 1, 0),
        ("a Bengle", 0, 1400, 128, 0),
    ];
    for (what, ghc, build, model, waters) in cases {
        let mut rig = Rig::with(&americano(), |core| facts(core, ghc, build, model));
        rig.shot();
        assert_eq!(rig.waters(), waters, "{what}");
    }
    // Known from before, but not read on this link.
    let mut rig = Rig::with(&americano(), |core| {
        facts(core, 0, 1333, 1);
        let _ = core.de1_link_lost();
        let _ = core.on_notification(Source::De1State, &[IDLE, 0], 60);
        let _ = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 70);
        let _ = core.idle_sleep(IdleSleepInput::Link { ready: true }, 80);
    });
    rig.shot();
    assert_eq!(rig.waters(), 0, "a new link");
    // A build that may not try a class that hasn't passed.
    let mut rig = Rig::with(&americano(), |core| {
        facts(core, 0, 1333, 1);
        core.set_may_try_untested_water(false);
    });
    rig.shot();
    assert_eq!(rig.waters(), 0, "a stable build");
}

/// Which recipes have it: a Water step right behind the shot.
#[test]
fn only_a_water_step_right_behind_the_shot_follows() {
    let hand = json!({"id": "s_stir0001", "kind": "stir"});
    let steam = json!({"id": "s_milk0001", "kind": "steam", "milkG": 130});
    let water1 = water("s_water001", 109.0);
    let water2 = water("s_water002", 60.0);
    for (steps, waters) in [
        (json!([shot(), water1, water2]), 1),
        (json!([shot(), hand, water1]), 0),
        (json!([shot(), steam, water1]), 0),
        (json!([shot()]), 0),
    ] {
        let mut rig = Rig::with(&steps, |core| facts(core, 0, 1333, 1));
        rig.shot();
        let mut poured = 0;
        for _ in 0..3 {
            let before = rig.let_out.len();
            rig.run(10_000);
            if rig.let_out.len() > before {
                poured += 1;
                rig.state(HOT_WATER, 5);
                rig.run(500);
                rig.state(IDLE, 0);
            }
        }
        assert_eq!(poured, waters, "{steps}");
    }
}

/// Let out, and the DE1 starts nothing. Another start is ignored for 5 s
/// and works after. Stop goes at once, and nothing else is written until the
/// DE1 shows that it did something.
#[test]
fn a_request_that_starts_nothing() {
    let sent = |rig: &mut Rig| {
        rig.shot();
        rig.run(4_000);
        assert_eq!(rig.let_out.len(), 1);
        rig.log.clear();
    };
    let hot_water = format!(
        "De1RequestedState {:?}",
        [requested_state(MachineState::HotWater)]
    );
    let mut rig = Rig::new();
    sent(&mut rig);
    rig.request(MachineState::HotWater);
    let started = rig.core.start_shot_from(
        &profile("profile:latte"),
        &CupChanges::default(),
        ms(rig.t),
        StartOrigin::Here,
    );
    assert!(!started.accepted);
    assert!(rig.log.is_empty(), "{:?}", rig.log);
    rig.request(MachineState::Idle);
    assert_eq!(rig.log, ["Stop"]);
    rig.log.clear();

    // The user's own packet and profile wait.
    let _ = rig.core.set_steam_time(40.0);
    rig.act(RunActionKind::End);
    let mut other = profile("profile:other");
    other.segments[0].time += 1.0;
    let out = rig
        .core
        .set_desired_profile_settled(Some(&other), &CupChanges::default(), ms(rig.t));
    rig.take(&out);
    rig.run(60_000);
    assert!(rig.log.is_empty(), "{:?}", rig.log);
    rig.state(SLEEP, 0);
    rig.state(IDLE, 0);
    rig.run(1_000);
    assert!(rig.log.iter().any(|l| l.contains("ShotSettings")));
    assert!(
        rig.log.iter().any(|l| l.contains("Profile")),
        "{:?}",
        rig.log
    );

    let mut rig = Rig::new();
    sent(&mut rig);
    rig.run(5_000);
    rig.request(MachineState::HotWater);
    assert_eq!(rig.log.last(), Some(&hot_water), "Start by hand works");
    assert_eq!(rig.waters(), 1);
}

/// The cup comes off just as the water is let out: the last look at it was
/// good, so only the next reading shows it. Water that starts within its time
/// is stopped at once. Once that time is over, a press at the group head pours:
/// another cup may stand there.
#[test]
fn a_cup_lifted_as_the_water_goes_out_stops_it() {
    for (after, g, back, cut) in [
        (100, -80.0, false, 1),
        (100, -80.0, true, 1),
        (100, 30.0, false, 1),
        (100, 36.5, false, 0),
        (6_000, -80.0, false, 0),
    ] {
        let mut rig = Rig::at_the_group_head();
        rig.shot();
        rig.run(4_000);
        assert_eq!(rig.let_out.len(), 1);
        rig.grams = Some(g);
        rig.run(after);
        if back {
            rig.grams = Some(36.0);
            rig.run(200);
        }
        rig.log.clear();
        rig.state(HOT_WATER, 5);
        assert_eq!(rig.cut, cut, "{after} {g} {back}");
        assert_eq!(
            rig.log.contains(&"Stop".to_owned()),
            cut == 1,
            "{after} {g} {back}"
        );
    }
}

/// Let out, and the DE1 starts it late, within its 5 s or after them. It stops
/// at the amounts it was let out for; or at once, if the user ended it
/// meanwhile, wherever they did it.
#[test]
fn a_late_start_is_the_water_that_was_let_out_or_is_stopped() {
    type Ends = fn(&mut Rig);
    let button = |rig: &mut Rig, start_stop: bool| {
        let mut out = CoreOutput::default();
        let pressed = if start_stop {
            rig.core.button_start_stop(&mut out)
        } else {
            rig.core.button_stop_running(&mut out)
        };
        assert!(pressed.is_ok(), "{pressed:?}");
        assert!(out.commands.contains(&Command::Stop), "a press sends Stop");
        rig.take(&out);
    };
    let ends: [(&str, Option<Ends>); 8] = [
        ("nothing", None),
        ("the scale goes", Some(|rig| rig.core.disconnect_scale())),
        (
            "Start again",
            Some(|rig| rig.act(RunActionKind::StartMachine)),
        ),
        ("Stop", Some(|rig| rig.request(MachineState::Idle))),
        ("start/stop", Some(|_| {})),
        ("stop what runs", Some(|_| {})),
        ("End", Some(|rig| rig.act(RunActionKind::End))),
        ("Skip", Some(|rig| rig.act(RunActionKind::Skip))),
    ];
    for (i, (name, end)) in ends.into_iter().enumerate() {
        for late in [500, 9_000, 57_000, 62_000] {
            // By then, Start is a new request of the user's own.
            if name == "Start again" && late > 5_000 {
                continue;
            }
            let mut rig = Rig::new();
            rig.shot();
            rig.run(4_000);
            assert_eq!(rig.let_out.len(), 1);
            if let Some(end) = end {
                end(&mut rig);
            }
            if name == "start/stop" || name == "stop what runs" {
                button(&mut rig, name == "start/stop");
            }
            rig.run(late);
            rig.log.clear();
            rig.state(HOT_WATER, 5);
            // By then it is the user's own, from the group head.
            if i < 3 || late > 60_000 {
                assert!(!rig.log.contains(&"Stop".to_owned()), "{name} {late}");
                assert_eq!(rig.cut, 0, "{name} {late}");
                if late < 60_000 {
                    assert_eq!(
                        rig.core.hot_water_stop_target_g(),
                        Some(109.0),
                        "{name} {late}"
                    );
                }
            } else {
                assert_eq!(rig.cut, 1, "{name} {late}");
                assert!(rig.log.contains(&"Stop".to_owned()), "{name} {late}");
            }
        }
    }
}

fn steam_step() -> Value {
    json!({"id": "s_milk0001", "kind": "steam", "milkG": 130})
}

/// Let out, never started, then `after` for its step.
fn let_out_then(steps: &Value, after: RunActionKind) -> Rig {
    let mut rig = Rig::with(steps, |core| facts(core, 0, 1333, 1));
    rig.shot();
    rig.run(4_000);
    assert_eq!(rig.let_out.len(), 1);
    rig.run(6_000);
    rig.act(after);
    rig
}

fn stopped_late(rig: &mut Rig) -> bool {
    rig.log.clear();
    rig.state(HOT_WATER, 5);
    rig.log.contains(&"Stop".to_owned()) && rig.cut == 1
}

/// A Start that is refused changes nothing: the skipped water is still
/// stopped if it comes. One that goes out ends that.
#[test]
fn a_refused_start_keeps_the_withdrawn_water_withdrawn() {
    let steps = json!([shot(), water("s_water001", 109.0), steam_step()]);
    for confirmed in [false, true] {
        let mut rig = let_out_then(&steps, RunActionKind::Skip);
        assert_eq!(rig.step().as_deref(), Some("s_milk0001"));
        rig.shell.packets = confirmed;
        let _ = rig.core.set_steam_time(41.0);
        for _ in 0..2 {
            let action = naming(&rig.core, RunActionKind::StartMachine);
            let at = now(rig.t);
            let started = rig
                .core
                .recipe_action(action, &ActionOrigin::LocalTap, at, None, None);
            if let Ok(crate::RecipeHandChange::Machine(out)) = started {
                rig.take(&out);
            }
            rig.run(500);
        }
        assert_eq!(stopped_late(&mut rig), !confirmed, "{confirmed}");
    }
}

/// Skipped water that still comes is stopped, and counts for no step: not
/// for the next Water step either.
#[test]
fn withdrawn_water_completes_no_step() {
    let steps = json!([
        shot(),
        water("s_water001", 109.0),
        water("s_water002", 60.0)
    ]);
    let mut rig = let_out_then(&steps, RunActionKind::Skip);
    assert_eq!(rig.step().as_deref(), Some("s_water002"));
    assert!(stopped_late(&mut rig));
    rig.run(300);
    rig.state(IDLE, 0);
    rig.run(500);
    assert_eq!(rig.step().as_deref(), Some("s_water002"), "still to pour");
    // The user's own pour then counts.
    rig.request(MachineState::HotWater);
    rig.state(HOT_WATER, 5);
    rig.run(3_000);
    rig.state(IDLE, 0);
    rig.run(500);
    assert_ne!(rig.step().as_deref(), Some("s_water002"));
}

/// Both scale buttons are a Stop for as long as the water may still come,
/// also once it was skipped.
#[test]
fn both_scale_buttons_stop_a_withdrawn_water() {
    let steps = json!([shot(), water("s_water001", 109.0), steam_step()]);
    for start_stop in [true, false] {
        let mut rig = let_out_then(&steps, RunActionKind::Skip);
        for _ in 0..2 {
            let mut out = CoreOutput::default();
            let said = if start_stop {
                rig.core.button_start_stop(&mut out)
            } else {
                rig.core.button_stop_running(&mut out)
            };
            assert_eq!(said, Ok("Hot water stopped"), "{start_stop}");
            assert!(!out.commands.is_empty(), "{start_stop}");
            rig.take(&out);
        }
        assert!(stopped_late(&mut rig), "{start_stop}");
    }
}

/// The shot winds down before Crema decides to stop it, and then flows on:
/// someone was at the machine.
#[test]
fn a_shot_that_wound_down_by_itself_leads_nowhere() {
    let mut rig = Rig::new();
    rig.heat();
    rig.state(ESPRESSO, 5);
    rig.run(300);
    rig.state(ESPRESSO, 6);
    rig.run(100);
    assert_eq!(rig.pour(30_000), [StopReason::Weight]);
    rig.idle();
    assert_eq!(rig.waters(), 0);
}

/// The start that is ignored while the DE1 has the request says so, whatever
/// it is for.
#[test]
fn a_start_ignored_for_the_water_on_its_way_says_so() {
    let mut rig = Rig::new();
    rig.shot();
    rig.run(4_000);
    for state in [
        MachineState::HotWater,
        MachineState::Steam,
        MachineState::HotWaterRinse,
    ] {
        let out = rig.core.request_machine_state(state);
        assert!(out.commands.is_empty());
        assert_eq!(
            out.events,
            [Event::MachineRequestRefused {
                state,
                reason: crate::MachineRequestRefusal::AlreadyStarting,
            }]
        );
    }
}

/// The water never came, and the user goes on to a Steam step with another
/// steam time than the DE1 has: its Start lets that packet go, and works once it
/// is confirmed.
#[test]
fn a_steam_after_a_water_that_never_came_gets_its_time() {
    let steam = json!({"id": "s_milk0001", "kind": "steam", "milkG": 130});
    let mut rig = Rig::with(
        &json!([shot(), water("s_water001", 109.0), steam]),
        |core| facts(core, 0, 1333, 1),
    );
    rig.shot();
    rig.run(4_000);
    assert_eq!(rig.let_out.len(), 1);
    rig.run(6_000);
    rig.act(RunActionKind::Skip);
    assert_eq!(rig.step().as_deref(), Some("s_milk0001"));
    rig.shell.packets = false;
    let _ = rig.core.set_steam_time(41.0);
    rig.run(3_000);
    let steams = |rig: &Rig| {
        let steam = format!(
            "De1RequestedState {:?}",
            [requested_state(MachineState::Steam)]
        );
        rig.log.iter().filter(|l| **l == steam).count()
    };
    let start = |rig: &mut Rig| {
        let action = naming(&rig.core, RunActionKind::StartMachine);
        let at = now(rig.t);
        match rig
            .core
            .recipe_action(action, &ActionOrigin::LocalTap, at, None, None)
        {
            Ok(crate::RecipeHandChange::Machine(out)) => rig.take(&out),
            other => assert!(other.is_err(), "{other:?}"),
        }
    };
    assert!(rig.packets.is_empty(), "held until then");
    start(&mut rig);
    assert_eq!(steams(&rig), 0, "not before the time is on the DE1");
    rig.run(300);
    assert_eq!(rig.packets.len(), 1, "the time goes out");
    start(&mut rig);
    assert_eq!(steams(&rig), 0, "nor before it is confirmed");
    rig.deliver();
    start(&mut rig);
    assert_eq!(steams(&rig), 1);
}

/// The pour itself is a hand-started one: the same tares and timer
/// commands, in the same order, and the same stop.
#[test]
fn the_scale_gets_what_a_hand_started_pour_sends() {
    let pour = |rig: &mut Rig| {
        rig.state(HOT_WATER, 5);
        let from = rig.t;
        let mut stops = Vec::new();
        while stops.is_empty() && rig.t < from + 70_000 {
            rig.t += 100;
            let out = rig.core.on_notification(
                Source::De1ShotSample,
                &sample(u16::try_from(rig.t / 10 % 60_000).unwrap()),
                rig.t,
            );
            rig.take(&out);
            rig.grams = Some(rig.core.volume_integrator.pour_ml());
            stops = stop_reasons(&out);
            stops.extend(stop_reasons(&rig.weigh()));
            rig.tick();
        }
        rig.run(300);
        rig.state(IDLE, 0);
        rig.run(1_000);
        let scale: Vec<String> = rig
            .log
            .iter()
            .filter(|l| l.starts_with("Scale"))
            .cloned()
            .collect();
        (stops, scale)
    };
    let mut follows = Rig::new();
    follows.shot();
    follows.run(4_000);
    assert_eq!(follows.let_out.len(), 1);
    let mut by_hand = Rig::with(&americano(), |core| {
        facts(core, 0, 1333, 1);
        core.set_water_follow(false);
    });
    by_hand.shot();
    by_hand.run(4_000);
    by_hand.request(MachineState::HotWater);
    let (a, b) = (pour(&mut follows), pour(&mut by_hand));
    assert_eq!(a, b);
    // The automatic request starts nothing, and the user starts the step.
    let mut late = Rig::new();
    late.shot();
    late.run(12_000);
    assert_eq!(late.let_out.len(), 1);
    late.request(MachineState::HotWater);
    assert_eq!(pour(&mut late), a);
    assert_eq!(a.0, [StopReason::Weight]);
    assert!(a.1.len() > 3);
}

/// With the setting off, or on a machine that may not have it, every write
/// of a whole drink is the same. (`water_limit_tests` compares them with
/// what main sent.)
#[test]
fn where_it_is_not_allowed_nothing_differs() {
    let drink = |set_up: fn(&mut CremaCore)| {
        let mut rig = Rig::with(&americano(), |core| {
            facts(core, 3, 1333, 1);
            set_up(core);
        });
        rig.shot();
        rig.run(8_000);
        rig.request(MachineState::HotWater);
        rig.state(HOT_WATER, 5);
        rig.run(2_000);
        rig.state(IDLE, 0);
        rig.run(2_000);
        rig.log
    };
    let off = drink(|core| core.set_water_follow(false));
    assert_eq!(off, drink(|_| {}));
    // On a machine that may have it, without auto-tare.
    let no_tare = drink(|core| {
        facts(core, 0, 1333, 1);
        core.set_auto_tare(false);
        core.set_water_follow(false);
    });
    let on = drink(|core| {
        facts(core, 0, 1333, 1);
        core.set_auto_tare(false);
    });
    assert_eq!(no_tare, on);
    assert!(off.iter().any(|l| l.contains("ShotSettings")));
}

/// Once the automatic start is off, the step keeps its lower limit while it
/// waits, and the user's packet comes back when it is over.
#[test]
fn a_cancelled_countdown_keeps_the_limit_while_the_step_waits() {
    let mut rig = Rig::new();
    rig.shot();
    rig.run(3_500);
    rig.request(MachineState::Idle);
    rig.run(5_000);
    assert_eq!(rig.limits().last(), Some(&164.0));
    rig.act(RunActionKind::Skip);
    rig.run(500);
    assert_eq!(rig.limits().last(), Some(&250.0));
}

/// The run left the Water step and came back to it with no tap that this
/// core saw: over all the same.
#[test]
fn a_run_that_moved_and_came_back_leads_nowhere() {
    let steps = json!([
        shot(),
        water("s_water001", 109.0),
        water("s_water002", 109.0)
    ]);
    let mut rig = Rig::with(&steps, |core| facts(core, 0, 1333, 1));
    rig.shot();
    rig.run(2_000);
    for (kind, step) in [
        (RunActionKind::Skip, "s_water001"),
        (RunActionKind::Back, "s_water002"),
    ] {
        let mut action = naming(&rig.core, kind);
        action.step_id = Some(step.into());
        let at = now(rig.t);
        let _ = rig.core.change_recipe_run(|run| run.action(&action, at));
    }
    assert_eq!(rig.step().as_deref(), Some("s_water001"));
    assert_eq!(rig.waters(), 0);
}

/// The core asks to be woken for the start of the window, its end, and the
/// end of the wait for the DE1.
#[test]
fn it_asks_for_a_tick_at_each_of_its_times() {
    let mut rig = Rig::new();
    rig.shell.saves = false;
    let idle = rig.shot();
    let next = |rig: &Rig| rig.core.follow_deadline();
    assert_eq!(next(&rig), Some(ms(idle + 4_000)));
    rig.run(4_000);
    assert_eq!(next(&rig), Some(ms(idle + 5_001)));
    rig.shell.saves = true;
    rig.save();
    rig.run(300);
    assert_eq!(rig.let_out, [idle + 4_100]);
    assert_eq!(next(&rig), Some(ms(idle + 9_100)));
    assert!(
        rig.core
            .next_deadline()
            .is_some_and(|at| at <= ms(idle + 9_100))
    );
    rig.run(5_000);
    assert_eq!(next(&rig), None);
}

/// Switched off in the countdown: no water, and the user's own limit is back
/// though the step still waits.
#[test]
fn switching_it_off_ends_it_and_gives_the_limit_back() {
    let mut rig = Rig::new();
    rig.shot();
    rig.run(3_000);
    assert_eq!(rig.limits().last(), Some(&164.0));
    rig.core.set_water_follow(false);
    assert_eq!(rig.waters(), 0);
    assert_eq!(rig.step().as_deref(), Some("s_water001"));
    assert_eq!(rig.limits().last(), Some(&250.0));
}

/// The setting, and what this build may try, outlive a reset of the core.
/// What the DE1 said doesn't.
#[test]
fn a_reset_keeps_the_setting_and_asks_the_machine_again() {
    for (read_again, waters) in [(true, 1), (false, 0)] {
        let mut rig = Rig::with(&americano(), |core| {
            facts(core, 0, 1333, 1);
            let _ = core.reset();
            let _ = core.on_notification(Source::De1State, &[IDLE, 0], 50);
            core.connect_scale("BOOKOO_SC", &[]);
            let _ = core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 60);
            if read_again {
                facts(core, 0, 1333, 1);
            } else {
                let _ = core.idle_sleep(IdleSleepInput::Link { ready: true }, 70);
            }
        });
        rig.run(1_000);
        rig.shot();
        assert_eq!(rig.waters(), waters, "{read_again}");
    }
}

/// A small generator, so a failing run is named by its seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

/// Whatever happens around a shot, in any order: at most one water is let
/// out for it, only 4 to 5 s after its first Idle, never after a Stop, a
/// moved cup, another state or a lost link. It counts writes let out, not
/// commands made.
#[test]
fn at_most_one_water_a_shot_and_only_when_nothing_happened() {
    let mut let_out = 0;
    for seed in 0..600 {
        let mut dice = Dice(seed);
        let mut rig = Rig::new();
        rig.shell.sends = dice.roll(2) == 0;
        let calm = dice.roll(3) == 0;
        let mut spoiled = false;
        assert_eq!(rig.pull(), [StopReason::Weight], "seed {seed}");
        rig.idle();
        let idle = rig.t;
        for _ in 0..120 {
            let before = rig.let_out.len();
            match dice.roll(if calm { 6 } else { 150 }) {
                0 => rig.send(),
                1 => rig.tick(),
                2 => rig.state(IDLE, 0),
                6 => {
                    rig.request(MachineState::Idle);
                    spoiled = true;
                }
                7 => {
                    rig.grams = Some(-50.0);
                    rig.run(100);
                    rig.grams = Some(36.0);
                    spoiled = true;
                }
                8 => {
                    rig.state(STEAM, 7);
                    rig.state(IDLE, 0);
                    spoiled = true;
                }
                9 => {
                    let _ = rig.core.de1_link_lost();
                    rig.state(IDLE, 0);
                    facts(&mut rig.core, 0, 1333, 1);
                    spoiled = true;
                }
                10 => {
                    let _ = rig.core.reset();
                    rig.state(IDLE, 0);
                    facts(&mut rig.core, 0, 1333, 1);
                    spoiled = true;
                }
                // The clock jumps.
                11 => {
                    rig.t += 1_100 + dice.roll(5_000);
                    spoiled = true;
                    rig.tick();
                }
                12 => rig.shell.saves = !rig.shell.saves,
                13 => {
                    rig.act(RunActionKind::Skip);
                    spoiled = true;
                }
                _ => rig.run(100),
            }
            assert!(
                !(spoiled && rig.let_out.len() > before),
                "seed {seed}: after something ended it"
            );
        }
        assert!(rig.let_out.len() <= 1, "seed {seed}");
        for at in &rig.let_out {
            assert!((idle + 4_000..=idle + 5_000).contains(at), "seed {seed}");
        }
        let_out += rig.let_out.len();
    }
    assert!(let_out > 50, "{let_out}: it does start");
}

/// What the card says of the water now.
fn card(rig: &Rig) -> Option<WaterFollowView> {
    rig.core.recipe_run_view().unwrap().water_follow
}

fn title(rig: &Rig) -> Option<String> {
    card(rig).and_then(|v| v.title)
}

fn kind(rig: &Rig) -> Option<WaterFollowKind> {
    card(rig).map(|v| v.kind)
}

/// The card from before the start to the pour, and that the shells are told
/// of each change.
#[test]
fn the_card_follows_the_water() {
    let mut rig = Rig::new();
    rig.core.set_wall_clock(rig.t, 1_790_000_000_000 + rig.t);
    let ready = card(&rig).unwrap();
    assert_eq!(ready.kind, WaterFollowKind::Ready);
    assert_eq!(ready.step_id, "s_water001");
    assert_eq!(
        ready.body.as_deref(),
        Some("Hot water follows by itself. Leave the cup on the scale, under both spouts.")
    );
    let told = rig.told;
    rig.pull();
    assert_eq!(kind(&rig), Some(WaterFollowKind::Follows));
    assert_eq!(rig.told, told + 1);
    rig.idle();
    let idle = rig.t;
    rig.run(1_000);
    let counting = card(&rig).unwrap();
    assert_eq!(counting.kind, WaterFollowKind::Countdown);
    assert_eq!(
        counting.ends_at_ms,
        Some(rig.core.wall_ms_at(ms(idle + 4_000)))
    );
    assert_eq!(
        counting.body.as_deref(),
        Some("109 g at 85 °C. Leave the cup where it is.")
    );
    assert_eq!(rig.told, told + 2);
    // Let out, and not started yet.
    rig.run(3_500);
    assert_eq!(rig.let_out.len(), 1);
    assert_eq!(kind(&rig), Some(WaterFollowKind::Countdown));
    rig.state(HOT_WATER, 5);
    assert_eq!(card(&rig), None);
    assert_eq!(rig.told, told + 3);
}

/// Nothing was armed since the app started: Start arms the recipe, so its
/// ready card says already then that the water follows.
#[test]
fn the_first_recipe_after_a_restart_says_that_the_water_follows() {
    let mut core = CremaCore::new();
    core.set_water_follow(true);
    core.set_may_try_untested_water(true);
    core.connect_scale("BOOKOO_SC", &[]);
    facts(&mut core, 0, 1333, 1);
    let request = json!({"doc": {
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "steps": americano(),
    }});
    let view = core.recipe_ready_view_json(&request.to_string()).unwrap();
    let view: Value = serde_json::from_str(&view).unwrap();
    assert!(
        ["ready", "willWait"].contains(&view["waterFollow"]["kind"].as_str().unwrap_or("none")),
        "{view}"
    );
}

/// Times the shot: the line says what is in the cup.
#[test]
fn the_countdown_says_what_the_water_is_worked_out_from() {
    let mut water = water("s_water001", 0.0);
    water["amount"] = json!({"mode": "timesShot", "value": 3});
    let mut rig = Rig::with(&json!([shot(), water]), |core| facts(core, 0, 1333, 1));
    rig.shot();
    rig.run(3_000);
    let body = card(&rig).unwrap().body.unwrap();
    assert!(
        body.contains(" g at 85 °C, 3 × the ") && body.contains(" g in the cup. Leave"),
        "{body}"
    );
}

/// Why it waits, for each way that it ends, on both kinds of DE1. The words
/// go once the user does something else.
#[test]
fn the_card_says_why_the_water_waits() {
    let stop: Then = |r| r.request(MachineState::Idle);
    let button: Then = |r| {
        let _ = r.core.button_stop_running(&mut CoreOutput::default());
    };
    let cases: [(&str, Then, &str, &str); 11] = [
        (
            "an editor",
            |r| {
                let out = r.core.recipe_editor_opened(ms(r.t));
                r.take(&out);
            },
            "You opened a value to change, so the water is waiting.",
            "Tap Start when you want it.",
        ),
        (
            "Stop",
            stop,
            "Stopped before the water.",
            "Tap Start when you want it.",
        ),
        (
            "a scale button",
            button,
            "Stopped before the water.",
            "Tap Start when you want it.",
        ),
        (
            "the cup",
            |r| r.cup(-80.0),
            "The cup moved, so the water didn’t start.",
            "Put it back, then tap Start.",
        ),
        (
            "the scale",
            |r| r.core.disconnect_scale(),
            "The scale dropped out, so the water didn’t start.",
            "Tap Start when you want it.",
        ),
        (
            "the scale's link",
            |r| r.core.scale_link_lost(),
            "The scale dropped out, so the water didn’t start.",
            "Tap Start when you want it.",
        ),
        (
            "silence",
            |r| {
                r.grams = None;
                r.run(1_500);
            },
            "The scale dropped out, so the water didn’t start.",
            "Tap Start when you want it.",
        ),
        (
            "a tare",
            |r| {
                let _ = r.core.tare_scale();
            },
            "The scale was tared, so the water didn’t start.",
            "Tap Start when you want it.",
        ),
        (
            "the link",
            |r| {
                let out = r.core.de1_link_lost();
                r.take(&out);
                r.state(IDLE, 0);
            },
            "Lost the DE1 before the water started.",
            "Once it’s back, tap Start.",
        ),
        (
            "a reset",
            |r| {
                let out = r.core.reset();
                r.take(&out);
                r.state(IDLE, 0);
            },
            "Lost the DE1 before the water started.",
            "Once it’s back, tap Start.",
        ),
        (
            "the DE1",
            |r| r.run(12_000),
            "The water didn’t start.",
            "Tap Start when you want it.",
        ),
    ];
    for (what, then, title, body) in cases {
        let mut rig = Rig::new();
        rig.shot();
        rig.run(3_000);
        let told = rig.told;
        then(&mut rig);
        rig.run(200);
        let card = card(&rig).unwrap_or_else(|| panic!("{what}"));
        assert_eq!(card.kind, WaterFollowKind::Waiting, "{what}");
        assert_eq!(card.title.as_deref(), Some(title), "{what}");
        assert_eq!(card.body.as_deref(), Some(body), "{what}");
        assert!(rig.told > told, "{what}");
        rig.act(RunActionKind::Skip);
        assert_ne!(kind(&rig), Some(WaterFollowKind::Waiting), "{what}");
    }
    // At a group head there is no Start to tap.
    let mut head = Rig::with(&americano(), |core| facts(core, 3, 1359, 1));
    assert!(
        card(&head)
            .unwrap()
            .body
            .unwrap()
            .starts_with("Press Espresso on the group head. ")
    );
    head.shot();
    head.run(12_000);
    assert_eq!(
        card(&head).unwrap().body.as_deref(),
        Some("Press Water on the group head.")
    );
}

/// Stopped while the shot runs, it says so once the step is reached. A shot
/// that ended by itself says that.
#[test]
fn the_card_says_that_the_shot_was_stopped() {
    let mut rig = Rig::new();
    rig.heat();
    rig.pour(10_000);
    rig.request(MachineState::Idle);
    rig.idle();
    rig.run(6_000);
    let mut rig = Rig::new();
    rig.heat();
    rig.pour(10_000);
    rig.idle();
    rig.run(6_000);
    assert_eq!(
        card(&rig).unwrap().title.as_deref(),
        Some("The shot didn’t stop at its target, so the water is waiting.")
    );
}

/// A Stop after the request went out: the card counts it as on its way until
/// that is settled, then says that it was stopped, not that the DE1 failed.
#[test]
fn a_stop_too_late_to_cancel_is_still_a_stop() {
    let mut rig = Rig::new();
    rig.shot();
    rig.run(4_000);
    assert_eq!(rig.let_out.len(), 1);
    rig.request(MachineState::Idle);
    assert_eq!(kind(&rig), Some(WaterFollowKind::Countdown));
    rig.run(6_000);
    assert_eq!(
        card(&rig).unwrap().title.as_deref(),
        Some("Stopped before the water.")
    );
}

/// Nothing is promised where nothing will follow.
#[test]
fn before_the_start_the_card_promises_only_what_will_happen() {
    let no_scale = Rig::with(&americano(), |core| {
        facts(core, 0, 1333, 1);
        core.disconnect_scale();
    });
    let view = card(&no_scale).unwrap();
    assert_eq!(view.kind, WaterFollowKind::WillWait);
    assert_eq!(
        view.body.as_deref(),
        Some("No cup scale, so the hot water will wait for your tap.")
    );
    let quiet: [(&str, SetUp); 5] = [
        ("off", |core| core.set_water_follow(false)),
        ("a stable build", |core| {
            core.set_may_try_untested_water(false)
        }),
        ("no auto-tare", |core| core.set_auto_tare(false)),
        ("old firmware", |core| facts(core, 3, 1333, 1)),
        ("a Bengle", |core| facts(core, 0, 1400, 128)),
    ];
    for (what, set_up) in quiet {
        let rig = Rig::with(&americano(), |core| {
            facts(core, 0, 1333, 1);
            set_up(core);
        });
        assert_eq!(card(&rig), None, "{what}");
    }
    let alone = Rig::with(&json!([shot()]), |core| facts(core, 0, 1333, 1));
    assert_eq!(card(&alone), None);
}

/// However the switch came to be on in a stable build (a nightly's backup,
/// a remote's or another device's settings, an update that left it on), on a
/// DE1 that Crema can start the core arms nothing, shows nothing and says
/// nothing.
#[test]
fn no_setting_reaches_an_untested_class_in_a_stable_build() {
    let on = de1_domain::app_settings::CommonSettings {
        water_after_shot: Some(true),
        ..Default::default()
    };
    let mut rig = Rig::with(&americano(), |core| {
        core.set_may_try_untested_water(false);
        core.set_water_follow(false);
        core.apply_common_settings(&on);
        facts(core, 0, 1359, 1);
    });
    assert!(!rig.core.water_follow_setting().shown);
    rig.shot();
    assert_eq!(rig.waters(), 0);
    assert!(rig.limits().iter().all(|ml| *ml == 250.0));
    assert_eq!((rig.told, card(&rig)), (0, None));
}

/// A stable build, on a DE1 started at its group head: the water follows only
/// with the setting on and firmware that takes it, after the usual delay. The
/// trial's delay does nothing there.
#[test]
fn a_stable_build_has_it_at_a_group_head_with_the_setting_on() {
    for (on, build, waters) in [(true, 1359, 1), (false, 1359, 0), (true, 1358, 0)] {
        let mut rig = Rig::with(&americano(), |core| {
            core.set_may_try_untested_water(false);
            core.set_water_follow(on);
            core.set_water_trial_delay(Some(2));
            facts(core, 3, build, 1);
        });
        let idle = rig.shot();
        rig.run(3_900);
        assert!(rig.let_out.is_empty(), "{on} {build}");
        rig.run(1_100);
        assert_eq!(rig.let_out.len(), waters, "{on} {build}");
        assert!(rig.let_out.iter().all(|at| *at == idle + 4_000));
    }
}

/// The trial's delay moves the whole window, in a build that may try.
#[test]
fn the_trial_can_try_another_delay() {
    for (asked, delay) in [(2, 2_000), (6, 6_000), (8, 8_000), (3, 4_000), (60, 4_000)] {
        let mut rig = Rig::new();
        rig.core.set_water_trial_delay(Some(asked));
        let idle = rig.shot();
        rig.run(delay - 100);
        assert!(rig.let_out.is_empty(), "{asked}");
        rig.run(1_100);
        assert_eq!(rig.let_out, [idle + delay], "{asked}");
    }
}

/// A cup set down after the tare, whose weight Crema takes off by itself, is
/// compared with its own zero after the shot, though that zero is dropped
/// once the shot's final weight is taken (#1473).
#[test]
fn an_untared_cup_is_compared_with_its_own_zero() {
    for (moved_g, waters) in [(0.0, 1), (-30.0, 0), (30.0, 0)] {
        let mut rig = Rig::new();
        rig.heat();
        rig.rate = 0.0;
        assert!(rig.pour(1_000).is_empty());
        rig.cup_g = 200.0;
        assert!(rig.pour(4_000).is_empty());
        rig.rate = 2.5;
        assert_eq!(rig.pour(20_000), [StopReason::Weight]);
        rig.idle();
        rig.run(3_000);
        rig.cup_g += moved_g;
        assert_eq!(rig.waters(), waters, "{moved_g} g");
    }
}

/// The water that starts late shows the amount it was let out for, whatever
/// is asked for by then, and counts from its own tare.
#[test]
fn a_late_water_shows_what_it_was_let_out_for() {
    let mut rig = Rig::new();
    rig.shot();
    rig.run(4_000);
    assert_eq!(rig.let_out.len(), 1);
    assert_eq!(rig.core.water_pour_view(), None, "asked for, not pouring");
    // The scale goes: a new pour would be the DE1's to stop.
    rig.core.disconnect_scale();
    rig.run(9_000);
    rig.state(HOT_WATER, 5);
    let view = rig.core.water_pour_view().unwrap();
    assert_eq!((view.target_g, view.added_g), (Some(109.0), None));
}

/// Asked for and not begun, the card says what starts; then it runs.
#[test]
fn a_start_on_its_way_is_told_until_it_runs() {
    let mut rig = Rig::new();
    let run = |rig: &Rig| {
        let view = rig.core.recipe_run_view().unwrap();
        (view.starting, view.flow_running, view.lead)
    };
    rig.shot();
    let shot = Some(de1_domain::RunLead::Shot);
    assert_eq!(run(&rig), (None, true, shot), "it settles");
    rig.run(2_000);
    let water = Some(de1_domain::RunLead::Water);
    assert_eq!(run(&rig), (None, false, water), "it waits");
    rig.run(2_000);
    assert_eq!(rig.let_out.len(), 1);
    let asked = Some(de1_domain::MachineSession::Water);
    assert_eq!(run(&rig), (asked, false, water));
    rig.state(HOT_WATER, 5);
    assert_eq!(run(&rig), (None, true, water));
}

/// A recipe through its hand step, its shot and the water that follows, with
/// steam from the group head during the hand step: every command, as recorded
/// before the display reads existed (`recorded_commands_tests`).
#[test]
fn a_recipes_commands_are_as_recorded() {
    let steps = json!([
        {"id": "s_add00001", "kind": "add", "advance": "manual",
         "target": {"mode": "add", "g": 50, "on": "cupScale"}},
        shot(),
        {"id": "s_water001", "kind": "water",
         "amount": {"mode": "timesShot", "value": 3}, "tempC": 85}
    ]);
    let mut rig = Rig::with(&steps, |core| facts(core, 0, 1333, 1));
    rig.asked = true;
    for kind in [RunActionKind::Start, RunActionKind::Next] {
        let run = rig.core.user_session.recipe_run.as_ref().unwrap();
        let action = RunAction {
            run_id: run.run_id().to_owned(),
            step_id: (kind == RunActionKind::Next).then(|| "s_add00001".to_owned()),
            action: kind,
        };
        let now = rig.core.recipe_now(ms(rig.t));
        let _ = rig.core.change_recipe_run(|run| run.action(&action, now));
        rig.run(1_000);
        if kind == RunActionKind::Start {
            rig.state(STEAM, 5);
            rig.run(8_000);
            rig.state(IDLE, 0);
            rig.run(2_000);
        }
    }
    rig.shot();
    rig.run(4_000);
    rig.state(HOT_WATER, 5);
    rig.run(3_000);
    rig.state(IDLE, 0);
    rig.run(5_000);
    assert_eq!(rig.let_out.len(), 1);
    let log: String = rig.log.iter().flat_map(|line| [line, "\n"]).collect();
    crate::recorded_commands_tests::assert_recorded("recipe-commands.txt", &log);
}
