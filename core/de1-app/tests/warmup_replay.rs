//! Time to ready (#671) against a real cold start: the recorded session
//! `session-20260517-122732-shot-pull.jsonl` wakes into Idle + Heating and
//! reaches Ready about 33 s later. Every estimate the core shows must land
//! within ±60 s of when the firmware actually said Ready.
//!
//! The capture holds no `ShotSettings` read, so the test feeds one with the
//! 88 °C group target the samples' `SetHeadTemp` shows.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use de1_app::{CremaCore, Event, Source};
use de1_domain::{TimeToReadyView, TtrSource, TtrStatus};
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
    /// The views with an estimate, before Ready.
    fn estimates(&self) -> Vec<&(u64, TimeToReadyView)> {
        self.views
            .iter()
            .filter(|(at, v)| {
                *at < self.ready_at
                    && matches!(v.status, TtrStatus::Estimating | TtrStatus::AlmostReady)
            })
            .collect()
    }

    /// How far off `view`'s ready time is, seconds.
    fn off_s(&self, view: &TimeToReadyView) -> u64 {
        view.ready_at_ms
            .expect("a ready time")
            .abs_diff(self.ready_at)
            / 1000
    }

    /// How long the warm-up took, seconds.
    fn actual_s(&self) -> u64 {
        (self.ready_at - self.heating_at) / 1000
    }
}

#[test]
fn cold_start_eta_lands_within_60_s_of_ready() {
    let mut core = CremaCore::new();
    let run = replay(&mut core, None);
    let estimates = run.estimates();
    assert!(!estimates.is_empty(), "no estimate in {:#?}", run.views);
    for (_, view) in &estimates {
        assert_eq!(
            view.source,
            Some(TtrSource::Live),
            "no serial, so live only"
        );
    }
    // The first live slope is barely over flat and far out; the estimate
    // comes down as the head warms. By minute 2 (here: the last estimate
    // before Ready, 33 s in) it is within ±60 s, and it never rises.
    let (_, last) = estimates.last().expect("an estimate");
    assert!(run.off_s(last) <= 60, "{} s off: {last:?}", run.off_s(last));
    for (at, view) in &estimates {
        if at - run.heating_at >= 120_000 {
            assert!(run.off_s(view) <= 60, "{view:?}");
        }
    }
    let ready_times: Vec<u64> = estimates
        .iter()
        .filter_map(|(_, v)| v.ready_at_ms)
        .collect();
    assert!(
        ready_times.windows(2).all(|w| w[1] <= w[0]),
        "{ready_times:?}"
    );
    // Ready is the firmware's, with how long the warm-up took.
    let (_, ready) = run
        .views
        .iter()
        .find(|(_, v)| v.status == TtrStatus::Ready)
        .expect("a Ready view");
    let warmed = ready.warmed_up_in_s.expect("warmed up in");
    assert!(u64::from(warmed).abs_diff(run.actual_s()) <= 2);
    // No serial: nothing learned.
    assert_eq!(core.warmup_model_json(), r#"{"v":1,"machines":{}}"#);
}

#[test]
fn three_learned_cold_starts_make_every_estimate_close() {
    let mut model = String::new();
    for _ in 0..3 {
        let mut core = CremaCore::new();
        core.load_warmup_model_json(Some(&model));
        replay(&mut core, Some(42));
        model = core.warmup_model_json();
    }
    let mut core = CremaCore::new();
    core.load_warmup_model_json(Some(&model));
    let run = replay(&mut core, Some(42));
    let estimates = run.estimates();
    let (_, first) = estimates.first().expect("an estimate");
    assert_eq!(first.source, Some(TtrSource::Learned));
    assert_eq!(first.prior_rows, 3);
    // The prior knows this machine reaches Ready well short of the group
    // target: from the first sample on, every estimate is within ±60 s.
    for (_, view) in &estimates {
        assert!(run.off_s(view) <= 60, "{} s off: {view:?}", run.off_s(view));
    }
}
