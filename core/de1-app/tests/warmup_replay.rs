//! Time to ready (#671, #1485) against a real cold start: the recorded
//! session `session-20260517-122732-shot-pull.jsonl` wakes into Idle +
//! Heating and reaches Ready about 33 s later. Every second a screen shows
//! must be within 10 s of when the firmware actually said Ready, and the
//! countdown never rises or jumps.
//!
//! The capture holds no `ShotSettings` read, so the test feeds one with the
//! 88 °C group target the samples' `SetHeadTemp` shows.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use de1_app::{CremaCore, Event, Source};
use de1_domain::{TimeToReadyView, TtrSource, TtrStatus, time_to_ready_tick};
use de1_protocol::{MachineState, ShotSettings, SubState};

#[derive(serde::Deserialize)]
struct CaptureLine {
    t: u64,
    dir: String,
    src: String,
    hex: String,
}

fn source_from_name(name: &str) -> Option<Source> {
    match name {
        "DE1_STATE" => Some(Source::De1State),
        "DE1_SHOT_SAMPLE" => Some(Source::De1ShotSample),
        "DE1_WATER_LEVELS" => Some(Source::De1WaterLevels),
        _ => None,
    }
}

fn decode_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect()
}

/// The DE1's serial, as an MMR read reply.
fn serial_reply(serial: u32) -> [u8; de1_protocol::MMR_PACKET_LEN] {
    let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
    let addr = de1_protocol::MmrRegister::SerialNumber.address();
    packet[1] = ((addr >> 16) & 0xff) as u8;
    packet[2] = ((addr >> 8) & 0xff) as u8;
    packet[3] = (addr & 0xff) as u8;
    packet[4..8].copy_from_slice(&serial.to_le_bytes());
    packet
}

/// One replay of the capture: when it entered Heating, when it reached
/// Ready, and every time-to-ready view with its time.
struct Replay {
    heating_at: u64,
    ready_at: u64,
    views: Vec<(u64, TimeToReadyView)>,
}

fn replay(core: &mut CremaCore, serial: Option<u32>) -> Replay {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/session-20260517-122732-shot-pull.jsonl");
    let reader = BufReader::new(File::open(&fixture).expect("fixture"));
    let lines: Vec<CaptureLine> = reader
        .lines()
        .map(|l| serde_json::from_str(&l.expect("line")).expect("capture line"))
        .collect();
    let settings = ShotSettings {
        steam_flags: 0,
        steam_temp_c: 150.0,
        steam_timeout_s: 120.0,
        hot_water_temp_c: 85.0,
        hot_water_volume_ml: 100.0,
        hot_water_timeout_s: 60.0,
        espresso_volume_ml: 200.0,
        group_temp_c: 88.0,
    };
    let t0 = lines[0].t;
    let out = core.on_notification(Source::De1ShotSettings, &settings.encode(), t0);
    assert!(
        out.events.iter().any(
            |e| matches!(e, Event::ShotSettingsRead { group_temp, .. } if *group_temp == 88.0)
        )
    );
    if let Some(serial) = serial {
        core.on_notification(Source::De1MmrRead, &serial_reply(serial), t0);
    }

    let mut heating_at = None;
    let mut ready_at = None;
    let mut views = Vec::new();
    for line in lines.iter().filter(|l| l.dir == "in") {
        let Some(source) = source_from_name(&line.src) else {
            continue;
        };
        let out = core.on_notification(source, &decode_hex(&line.hex), line.t);
        for event in out.events {
            match event {
                Event::MachineStateChanged {
                    state: MachineState::Idle,
                    substate: SubState::Heating,
                } if heating_at.is_none() => heating_at = Some(line.t),
                Event::MachineStateChanged {
                    state: MachineState::Idle,
                    substate: SubState::Ready,
                } if heating_at.is_some() && ready_at.is_none() => ready_at = Some(line.t),
                Event::TimeToReady { view } => views.push((line.t, view)),
                _ => {}
            }
        }
    }
    Replay {
        heating_at: heating_at.expect("the capture heats"),
        ready_at: ready_at.expect("the capture reaches Ready"),
        views,
    }
}

impl Replay {
    /// What a screen that counts by itself shows from Heating to Ready,
    /// looked at every 50 ms: the time, and the seconds (`None`: words only).
    fn shown(&self) -> Vec<(u64, Option<u32>)> {
        (self.heating_at..self.ready_at)
            .step_by(50)
            .filter_map(|now| {
                let (at, view) = self.views.iter().rev().find(|(at, _)| *at <= now)?;
                let age = u32::try_from(now - at).expect("a short warm-up");
                let tick = time_to_ready_tick(view, age);
                (tick.view.status != TtrStatus::Learning).then_some((now, tick.view.secs))
            })
            .collect()
    }

    /// How long the warm-up took, seconds.
    fn actual_s(&self) -> u64 {
        (self.ready_at - self.heating_at) / 1000
    }

    /// The most a shown value was off the real time left, seconds.
    fn worst_s(&self) -> f64 {
        self.shown()
            .iter()
            .filter_map(|&(now, secs)| {
                #[allow(clippy::cast_precision_loss)]
                let left = (self.ready_at - now) as f64 / 1000.0;
                Some((f64::from(secs?) - left).abs())
            })
            .fold(0.0, f64::max)
    }

    /// The countdown shows every second in turn, each for at least the
    /// 0.66 s of its fastest rate (less one look), and no number comes back.
    fn assert_smooth(&self) {
        let mut since = None;
        for pair in self.shown().windows(2) {
            let ((_, was), (now, is)) = (pair[0], pair[1]);
            if was == is {
                continue;
            }
            let was = was.expect("a number came back");
            if let Some(is) = is {
                assert_eq!(is + 1, was, "at {now}");
            }
            if let Some(since) = since {
                assert!(now - since >= 600, "{was} stood {} ms", now - since);
            }
            since = Some(now);
        }
    }
}

#[test]
fn with_nothing_learned_the_countdown_is_within_10_s_and_smooth() {
    let mut core = CremaCore::new();
    let run = replay(&mut core, None);
    let shown = run.shown();
    let (first_at, first) = shown[0];
    assert!(first_at - run.heating_at <= 1_000, "a number at once");
    assert!(first.is_some());
    assert!(run.worst_s() <= 10.0, "{} s off", run.worst_s());
    run.assert_smooth();
    // It aims at the ready point, 10 °C under the 88 °C target, and so does
    // the bar: nearly full when the firmware says Ready.
    let (_, last) = run
        .views
        .iter()
        .rfind(|(at, _)| *at < run.ready_at)
        .expect("a view");
    assert_eq!(last.ready_c, Some(78.0));
    assert!(last.progress.expect("a bar") > 0.6, "{last:?}");
    // Few events: remotes, the widget and MQTT hear each one.
    let events = run
        .views
        .iter()
        .filter(|(at, _)| (run.heating_at..run.ready_at).contains(at))
        .count();
    assert!(events <= 8, "{events} events");
    // Ready is the firmware's, with how long the warm-up took.
    let (_, ready) = run
        .views
        .iter()
        .find(|(_, v)| v.status == TtrStatus::Ready)
        .expect("a Ready view");
    let warmed = ready.warmed_up_in_s.expect("warmed up in");
    assert!(u64::from(warmed).abs_diff(run.actual_s()) <= 2);
    // The group is at 77.7 of 88 °C then, and still warming when the shot
    // starts 14 s later: a few events, a degree apart, then none.
    let after: Vec<&TimeToReadyView> = run
        .views
        .iter()
        .filter(|(at, _)| *at >= run.ready_at)
        .map(|(_, v)| v)
        .collect();
    let (last, line) = after.split_last().expect("views after Ready");
    assert_eq!(last.status, TtrStatus::Inactive);
    assert!((3..=6).contains(&line.len()), "{} events", line.len());
    assert!(line.iter().all(|v| v.still_warming == Some(true)));
    // No serial: nothing learned.
    assert_eq!(core.warmup_model_json(), r#"{"v":1,"machines":{}}"#);
}

#[test]
fn learned_cold_starts_start_the_countdown_closer() {
    let mut core = CremaCore::new();
    let unlearned = replay(&mut core, Some(42));
    let mut model = core.warmup_model_json();
    for _ in 0..2 {
        let mut core = CremaCore::new();
        core.load_warmup_model_json(Some(&model));
        replay(&mut core, Some(42));
        model = core.warmup_model_json();
    }
    let mut core = CremaCore::new();
    core.load_warmup_model_json(Some(&model));
    let run = replay(&mut core, Some(42));
    let first = |run: &Replay| {
        run.views
            .iter()
            .find(|(_, v)| v.status == TtrStatus::Estimating)
            .map(|(at, v)| (*at, v.clone()))
            .expect("an estimate")
    };
    let off = |run: &Replay| {
        let (at, view) = first(run);
        (u64::from(view.secs.expect("seconds")) * 1000).abs_diff(run.ready_at - at)
    };
    let (_, view) = first(&run);
    assert_eq!(
        (view.source, view.prior_rows),
        (Some(TtrSource::Learned), 3)
    );
    assert!(off(&run) <= 1_500 && off(&run) < off(&unlearned));
    assert!(run.worst_s() <= 10.0, "{} s off", run.worst_s());
    run.assert_smooth();
}
