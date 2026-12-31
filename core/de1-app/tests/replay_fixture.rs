//! Regression test: replay a recorded real-hardware DE1 BLE session through
//! [`CremaCore`] and pin the decoded events.
//!
//! The fixture `captures/session-20260517-122732-shot-pull.jsonl` (at the repo
//! root) is a genuine session captured on an Android device by
//! `BleSessionRecorder`: a
//! cold-start heat-up, one full espresso shot, and a return to sleep. Replaying
//! it offline exercises the core's whole decode path — `MachineState` /
//! `SubState` parsing, the [`ShotMonitor`] state machine, phase and frame
//! classification, and the shot summary — with no DE1 and no Bluetooth.
//!
//! A decoder regression (a wrong state, phase, frame, event count, or a wrong
//! `ShotCompleted` duration / sample count) makes this test fail.
//!
//! The ~30-line parse loop below is deliberately close to the one in
//! `examples/replay.rs`: both consume the same capture schema. Keeping the test
//! self-contained — rather than reaching into the example or hoisting its logic
//! into the library — means this mild duplication is intentional and accepted.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use de1_app::{CremaCore, Event, Source};
use de1_domain::{ShotDisposition, ShotPhase};
use de1_protocol::{MachineState, SubState};

/// One parsed capture line — mirrors the JSON Lines schema (see `replay.rs`).
#[derive(serde::Deserialize)]
struct CaptureLine {
    /// Millisecond timestamp.
    t: u64,
    /// `"in"` or `"out"`.
    dir: String,
    /// `NotificationSource` name (inbound) or characteristic label (outbound).
    src: String,
    /// Lowercase hex payload, no separators.
    hex: String,
}

/// Map a capture `src` string — the Kotlin `NotificationSource` enum name — to
/// the core's [`Source`]. Returns `None` for an unrecognised name.
fn source_from_name(name: &str) -> Option<Source> {
    match name {
        "DE1_STATE" => Some(Source::De1State),
        "DE1_SHOT_SAMPLE" => Some(Source::De1ShotSample),
        "DE1_WATER_LEVELS" => Some(Source::De1WaterLevels),
        _ => None,
    }
}

/// Decode a lowercase-hex string with no separators into bytes.
fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) {
        return Err(format!("odd-length hex string ({} chars)", hex.len()));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&hex[i..i + 2], 16)
                .map_err(|_| format!("invalid hex digit pair \"{}\"", &hex[i..i + 2]))
        })
        .collect()
}

#[test]
fn recorded_session_decodes_to_pinned_event_sequence() {
    // The fixture lives alongside this test. `CARGO_MANIFEST_DIR` is `core/de1-app`.
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/session-20260517-122732-shot-pull.jsonl");

    let file = File::open(&fixture)
        .unwrap_or_else(|e| panic!("opening fixture {}: {e}", fixture.display()));
    let reader = BufReader::new(file);

    let mut core = CremaCore::new();
    let mut events = Vec::new();
    let mut decode_errors = 0_usize;

    // Parse + replay loop — mirrors `examples/replay.rs` (intentional, see the
    // module comment): feed every inbound notification through `CremaCore`
    // exactly the way the `de1-ffi` bridge does.
    for (index, line) in reader.lines().enumerate() {
        let line = line.unwrap_or_else(|e| panic!("reading line {}: {e}", index + 1));
        if line.trim().is_empty() {
            continue;
        }

        let entry: CaptureLine = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("line {}: unparseable capture line: {e}", index + 1));

        // Only inbound notifications drive the core; outbound writes are context.
        if entry.dir != "in" {
            continue;
        }

        let source = source_from_name(&entry.src)
            .unwrap_or_else(|| panic!("line {}: unknown src \"{}\"", index + 1, entry.src));
        let data =
            decode_hex(&entry.hex).unwrap_or_else(|e| panic!("line {}: bad hex: {e}", index + 1));

        let output = core.on_notification(source, &data, entry.t);
        for event in output.events {
            if let Event::DecodeError { message } = &event {
                eprintln!("line {}: decode error: {message}", index + 1);
                decode_errors += 1;
            }
            // The time to ready (#671) is pinned by `warmup_replay.rs`; its
            // views follow the estimate's maths, not the decode path. So is
            // the boiler before a descale, by its own tests.
            if matches!(
                event,
                Event::TimeToReady { .. } | Event::DescaleBoilerChanged { .. }
            ) {
                continue;
            }
            events.push(event);
        }
    }

    assert_eq!(decode_errors, 0, "the recorded session must decode cleanly");
    // 1172 since the stop-target projection is emitted between shots too,
    // not only at arming: this capture gains a "nothing will stop this
    // shot" report before the shot and the disarm report after it
    // (geota/crema#56 follow-up).
    assert_eq!(events.len(), 1172, "total decoded event count");

    // The per-sample telemetry events are pinned only by count; the
    // non-telemetry events are pinned exactly, in order.
    let non_telemetry: Vec<Event> = events
        .iter()
        .filter(|e| !matches!(e, Event::Telemetry { .. }))
        .cloned()
        .collect();

    // `Event::ShotCompleted` carries derived metrics (peak pressure /
    // temperature; weights are `None` because the capture has no scale
    // source). The peak numerics depend on the smoothed telemetry float
    // values, so the test pins `ShotCompleted` separately by destructuring
    // for `duration` + `sample_count` and asserting the metrics' presence
    // shape, rather than baking specific f32 maxima into the expected vec.
    let stripped: Vec<Event> = non_telemetry
        .iter()
        .cloned()
        .map(|e| match e {
            Event::ShotCompleted {
                duration,
                sample_count,
                disposition,
                ended_without_triggering_stop,
                recipe_capture,
                ..
            } => Event::ShotCompleted {
                duration,
                sample_count,
                peak_pressure: None,
                peak_temp: None,
                peak_weight: None,
                final_weight: None,
                estimated_weight: None,
                // Passed through un-stripped: the expected vec pins the
                // classification (a 71 s espresso pull → `Record`) and
                // whether an armed target went unstopped (this capture has
                // no scale / no configured targets, so it's always `false`).
                disposition,
                ended_without_triggering_stop,
                recipe_capture,
            },
            other => other,
        })
        .collect();

    let expected: Vec<Event> = vec![
        // The core's stop-target projection: this capture has no scale and
        // no configured targets, so it correctly reports "nothing will stop
        // this shot" - once before the shot, once on disarm after it.
        Event::StopTargetsArmed {
            weight: None,
            volume: None,
            max_time: None,
            armed: false,
            weight_configured: None,
            weight_blocked: None,
            weight_blocked_note: None,
        },
        Event::MachineStateChanged {
            state: MachineState::Idle,
            substate: SubState::Heating,
        },
        Event::MachineStateChanged {
            state: MachineState::Idle,
            substate: SubState::Ready,
        },
        Event::MachineStateChanged {
            state: MachineState::Espresso,
            substate: SubState::FinalHeating,
        },
        Event::ShotStarted,
        Event::ShotPhaseChanged {
            phase: ShotPhase::Heating,
        },
        Event::ShotFrameChanged { frame: 3 },
        Event::MachineStateChanged {
            state: MachineState::Espresso,
            substate: SubState::Preinfusion,
        },
        Event::ShotPhaseChanged {
            phase: ShotPhase::Preinfusion,
        },
        Event::ShotFrameChanged { frame: 0 },
        Event::MachineStateChanged {
            state: MachineState::Espresso,
            substate: SubState::Pouring,
        },
        Event::ShotPhaseChanged {
            phase: ShotPhase::Pouring,
        },
        Event::ShotFrameChanged { frame: 1 },
        Event::ShotFrameChanged { frame: 2 },
        Event::ShotFrameChanged { frame: 3 },
        Event::MachineStateChanged {
            state: MachineState::Espresso,
            substate: SubState::Ending,
        },
        Event::ShotPhaseChanged {
            phase: ShotPhase::Ending,
        },
        Event::MachineStateChanged {
            state: MachineState::Idle,
            substate: SubState::Ready,
        },
        Event::ShotPhaseChanged {
            phase: ShotPhase::Idle,
        },
        // Duration + sample_count cover the FLOW window only (preinfusion +
        // pouring): the ~9.6 s pre-pour heating phase and the trailing ending
        // phase are excluded, matching de1app. (Pre-fix this read 81_074 ms /
        // 389 samples — the heating phase was wrongly counted.)
        Event::ShotCompleted {
            duration: 71_472,
            sample_count: 343,
            peak_pressure: None,
            peak_temp: None,
            peak_weight: None,
            final_weight: None,
            estimated_weight: None,
            disposition: ShotDisposition::Record,
            // No scale / no configured targets in this capture — nothing was
            // armed, so nothing could have gone unstopped.
            ended_without_triggering_stop: false,
            // No local recipe attribution: the ordinary take applies.
            recipe_capture: None,
        },
        // The core's stop-target projection: this capture has no scale and
        // no configured targets, so it correctly reports "nothing will stop
        // this shot" - once before the shot, once on disarm after it.
        Event::StopTargetsArmed {
            weight: None,
            volume: None,
            max_time: None,
            armed: false,
            weight_configured: None,
            weight_blocked: None,
            weight_blocked_note: None,
        },
        Event::MachineStateChanged {
            state: MachineState::Sleep,
            substate: SubState::Ready,
        },
    ];

    assert_eq!(
        stripped, expected,
        "non-telemetry event sequence must match the recorded session",
    );

    // Pin the derived-metrics shape on `ShotCompleted`: the replay carries
    // no scale source so both weight fields are `None`; the DE1 telemetry
    // arrived (343 flow samples) so both pressure / temperature peaks must be
    // `Some` and within plausible espresso-shot bands. Specific maxima are
    // intentionally not pinned — they're floats produced by the smoothed
    // telemetry path and need not be byte-identical across smoothing
    // tweaks.
    let shot_completed = non_telemetry
        .iter()
        .find(|e| matches!(e, Event::ShotCompleted { .. }))
        .expect("a ShotCompleted event");
    let Event::ShotCompleted {
        peak_pressure,
        peak_temp,
        peak_weight,
        final_weight,
        ..
    } = shot_completed
    else {
        unreachable!("filtered for ShotCompleted");
    };
    let pressure = peak_pressure.expect("telemetry arrived → peak_pressure is Some");
    let temp = peak_temp.expect("telemetry arrived → peak_temp is Some");
    assert!(
        (0.0..=15.0).contains(&pressure),
        "peak_pressure {pressure} bar should be in a plausible espresso range",
    );
    assert!(
        (50.0..=120.0).contains(&temp),
        "peak_temp {temp} °C should be in a plausible espresso range",
    );
    assert!(
        peak_weight.is_none(),
        "no scale source in the capture → peak_weight stays None",
    );
    assert!(
        final_weight.is_none(),
        "no scale source in the capture → final_weight stays None",
    );

    // Cross-check the telemetry split: 1150 telemetry + 20 non-telemetry = 1170.
    assert_eq!(
        events.len() - non_telemetry.len(),
        1150,
        "telemetry event count",
    );
}

/// Flow calibration (#673) over the recorded session: the report the issue
/// asks for. The capture read no DE1 serial and had no scale, so the machine
/// isn't eligible (no ledger row), and the estimator, run on the shot anyway,
/// finds no steady window: no sample carries a weight flow.
#[test]
fn recorded_session_flow_calibration_report() {
    use de1_domain::flow_calibration::{
        FlowCalRejection, FlowCalSample, FrameSpec, estimate, find_steady_window,
    };

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/session-20260517-122732-shot-pull.jsonl");
    let reader = BufReader::new(File::open(&fixture).expect("the fixture"));
    let mut core = CremaCore::new();
    for line in reader.lines() {
        let line = line.expect("a line");
        if line.trim().is_empty() {
            continue;
        }
        let entry: CaptureLine = serde_json::from_str(&line).expect("a capture line");
        if entry.dir != "in" {
            continue;
        }
        let source = source_from_name(&entry.src).expect("a known source");
        core.on_notification(source, &decode_hex(&entry.hex).expect("hex"), entry.t);
    }
    let stored = core
        .take_stored_shot(serde_json::from_str(r#"{"completedAt":1}"#).unwrap())
        .expect("the shot");
    assert_eq!(
        core.flow_calibration_json(),
        r#"{"machines":{}}"#,
        "no serial was read: no row"
    );
    assert_eq!(stored.flow_multiplier, None, "no multiplier was read");

    let samples: Vec<FlowCalSample> = stored
        .record
        .samples
        .iter()
        .map(FlowCalSample::from_timed)
        .collect();
    assert_eq!(find_steady_window(&samples, None), None);
    let frames = vec![
        FrameSpec {
            pump: de1_domain::Pump::Pressure,
            target: 9.0,
        };
        32
    ];
    let est = estimate(&samples, &frames, 1.0, 1.0, None);
    assert_eq!(est.result, Err(FlowCalRejection::NoSteadyWindow));
    eprintln!(
        "flow calibration report: 1 shot, 0 accepted (0%); reasons: noSteadyWindow 1 \
         (no scale), ledger rows 0 (no serial)"
    );
}

/// The weight estimate's refit (#675) over the recorded session: the report
/// the issue asks for. The capture had no scale and read no serial, so no
/// shot qualifies (none in the repo's shot fixtures does either: no scale
/// weight with a dose and the flow behind it). The default stays, and the
/// stop error is the default's. The learned model's stop error is measured
/// in the de1-model cases instead (`an_honest_refit_moves_the_stop_to_the_true_cup`,
/// `a_refit_on_bad_weighings_never_stops_a_no_scale_shot_early`).
#[test]
fn recorded_session_retention_report() {
    use de1_domain::flow_weight::DECENZA_RETENTION;
    use de1_domain::retention_fit::{fit_retention, retention_samples};

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/session-20260517-122732-shot-pull.jsonl");
    let reader = BufReader::new(File::open(&fixture).expect("the fixture"));
    let mut core = CremaCore::new();
    core.load_flow_calibration_json(None);
    for line in reader.lines() {
        let line = line.expect("a line");
        if line.trim().is_empty() {
            continue;
        }
        let entry: CaptureLine = serde_json::from_str(&line).expect("a capture line");
        if entry.dir != "in" {
            continue;
        }
        let source = source_from_name(&entry.src).expect("a known source");
        core.on_notification(source, &decode_hex(&entry.hex).expect("hex"), entry.t);
    }
    assert_eq!(
        core.flow_calibration_json(),
        r#"{"machines":{}}"#,
        "no rows"
    );
    let fit = fit_retention(&retention_samples(&[], |_| None));
    assert_eq!(fit.shots, 0);
    assert!(!fit.adopted);
    assert_eq!(fit.model(), DECENZA_RETENTION);
    let view = core.retention_view();
    assert!((view.base_in_use_g - DECENZA_RETENTION.base_g).abs() < 1e-6);
    eprintln!(
        "retention report: 0 qualifying shots (no scale, no serial); prequential MAE \
         n/a; default kept (0.95 × dose + 6 g); stop error unchanged"
    );
}
