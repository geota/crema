//! A two-scale capture (#664) replays through [`CremaCore`]: the dose scale's
//! frames are recorded as `DOSE_SCALE_WEIGHT` beside the cup scale's
//! `SCALE_WEIGHT`, and a replay captures the weighed dose, holds the weigh
//! made mid-shot, and applies it once the shot completes.
//!
//! The fixture `tests/fixtures/two-scale-capture.jsonl` was recorded by the
//! core's own capture (`capture_slice_jsonl`) from a synthetic session: a
//! Bookoo cup scale and a Bookoo dose scale, 18.4 g weighed, a group-head
//! shot with 19.0 g weighed during it. Its META names only the cup scale; a
//! replay identifies the dose scale from its first frame, as it does the cup
//! scale's.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use de1_app::{CremaCore, DoseFollowStatus, Event, Source};
use de1_scale::Scale;

#[derive(serde::Deserialize)]
struct CaptureLine {
    t: u64,
    src: String,
    hex: String,
}

fn source_from_name(name: &str) -> Option<Source> {
    match name {
        "DE1_STATE" => Some(Source::De1State),
        "DE1_SHOT_SAMPLE" => Some(Source::De1ShotSample),
        "SCALE_WEIGHT" => Some(Source::ScaleWeight),
        "DOSE_SCALE_WEIGHT" => Some(Source::DoseScaleWeight),
        "DOSE_SCALE_COMMAND" => Some(Source::DoseScaleCommand),
        "DOSE_SCALE_BUTTON" => Some(Source::DoseScaleButton),
        _ => None,
    }
}

fn decode_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn replay_two_scale_capture() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/two-scale-capture.jsonl");
    let lines: Vec<CaptureLine> = BufReader::new(File::open(&path).expect("the fixture"))
        .lines()
        .map(|l| serde_json::from_str(&l.expect("a line")).expect("a capture line"))
        .collect();
    let first = |src: &str| {
        lines
            .iter()
            .find(|l| l.src == src)
            .and_then(|l| Scale::guess_from_first_weight_packet(&decode_hex(&l.hex)))
            .expect("a recognisable first frame")
    };
    let mut core = CremaCore::new();
    core.connect_scale(first("SCALE_WEIGHT"), &[]);
    core.connect_dose_scale(first("DOSE_SCALE_WEIGHT"), &[]);

    let mut follows = Vec::new();
    let mut completed_at = None;
    let mut held_seen = false;
    for line in &lines {
        let Some(source) = source_from_name(&line.src) else {
            continue;
        };
        let out = core.on_notification(source, &decode_hex(&line.hex), line.t);
        for e in &out.events {
            match e {
                Event::FollowDose { dose_g } => follows.push((line.t, *dose_g)),
                Event::ShotCompleted { .. } => completed_at = Some(line.t),
                Event::DoseFollowChanged { follow } if follow.status == DoseFollowStatus::Held => {
                    held_seen = true;
                }
                _ => {}
            }
        }
    }
    let done = completed_at.expect("the shot completed");
    assert_eq!(follows.len(), 2, "{follows:?}");
    assert!(
        (follows[0].1 - 18.4).abs() < 1e-4 && follows[0].0 < 4_000,
        "{follows:?}"
    );
    // The mid-shot weigh was held, and applied once the shot completed.
    assert!(held_seen);
    assert!((follows[1].1 - 19.0).abs() < 1e-4, "{follows:?}");
    assert!(
        follows[1].0 >= done,
        "after ShotCompleted: {follows:?} vs {done}"
    );
    let reading = core.cup().dose_reading.expect("the cup's reading");
    assert!((reading.g - 19.0).abs() < 1e-4 && !reading.spent);
}
