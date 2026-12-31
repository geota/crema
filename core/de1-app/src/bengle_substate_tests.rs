//! A Bengle's own substates: its pumps zeroing (21) and its pump and front
//! switch errors (218 to 222). The frames of 21 and 220 are decaid's captures
//! (`f7c967c5`); the other errors have never been captured.

use crate::{CoreOutput, CremaCore, Event, ShotPhase, Source};
use de1_protocol::SubState;

const BENGLE: u32 = 128;

fn core_of(model: Option<u32>) -> CremaCore {
    let mut core = CremaCore::new();
    core.de1_machine_model = model;
    core
}

fn report(core: &mut CremaCore, packet: [u8; 2], at_ms: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &packet, at_ms)
}

fn read_model(core: &mut CremaCore, model: u32, at_ms: u64) -> CoreOutput {
    let mut packet = [0u8; de1_protocol::MMR_PACKET_LEN];
    packet[1..4].copy_from_slice(&[0x80, 0x00, 0x0C]);
    packet[4..8].copy_from_slice(&model.to_le_bytes());
    core.on_notification(Source::De1MmrRead, &packet, at_ms)
}

/// The fault each `MachineErrorChanged` carries.
fn faults(out: &CoreOutput) -> Vec<Option<String>> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::MachineErrorChanged { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn switch_off() -> Vec<Option<String>> {
    vec![
        SubState::ErrorFrontSwitchOff
            .error_message()
            .map(str::to_owned),
    ]
}

#[test]
fn the_captured_front_switch_wake_shows_the_fault_and_clears_it() {
    let mut core = core_of(Some(BENGLE));
    report(&mut core, [0, 0], 0);
    assert_eq!(
        faults(&report(&mut core, [0x02, 0xDC], 1_000)),
        switch_off()
    );
    // The switch goes back on: 16 s of zeroing, then ready.
    assert_eq!(faults(&report(&mut core, [0x03, 0x15], 5_000)), vec![None]);
    assert!(faults(&report(&mut core, [0x02, 0x00], 21_000)).is_empty());
}

#[test]
fn every_bengle_error_reaches_the_user_at_once() {
    for byte in 218..=222 {
        let out = report(&mut core_of(Some(BENGLE)), [2, byte], 0);
        let shown = faults(&out);
        assert!(matches!(shown.as_slice(), [Some(_)]), "{byte}: {shown:?}");
    }
}

/// The state comes before the model on a new link.
#[test]
fn a_fault_from_before_the_model_shows_once_it_is_read() {
    let mut core = core_of(None);
    assert!(faults(&report(&mut core, [2, 220], 0)).is_empty());
    assert_eq!(faults(&read_model(&mut core, BENGLE, 100)), switch_off());

    let mut de1 = core_of(None);
    report(&mut de1, [2, 220], 0);
    assert!(faults(&read_model(&mut de1, 3, 100)).is_empty());
    assert_eq!(de1.last_state.unwrap().substate, SubState::Unknown);
}

#[test]
fn a_dropped_links_report_is_not_read_again() {
    let mut core = core_of(None);
    report(&mut core, [2, 220], 0);
    core.de1_link_lost();
    assert!(faults(&read_model(&mut core, BENGLE, 100)).is_empty());
}

#[test]
fn a_de1_reads_them_as_unknown_as_before() {
    for byte in [21, 218, 219, 220, 221, 222] {
        let mut core = core_of(Some(3));
        report(&mut core, [4, 5], 0);
        let out = report(&mut core, [4, byte], 1_000);
        assert_eq!(core.last_state.unwrap().substate, SubState::Unknown);
        assert!(faults(&out).is_empty());
        assert!(core.shot_started.is_some());
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::ShotPhaseChanged { .. }))
        );
    }
}

#[test]
fn a_pour_ends_on_one_and_it_starts_none() {
    for byte in [21, 218, 219, 220, 221, 222] {
        let mut core = core_of(Some(BENGLE));
        report(&mut core, [4, 5], 0);
        let out = report(&mut core, [4, byte], 1_000);
        assert!(
            out.events.iter().any(|e| matches!(
                e,
                Event::ShotPhaseChanged {
                    phase: ShotPhase::Idle,
                    ..
                }
            )),
            "{byte}: {:?}",
            out.events
        );

        // Before the flow it isn't one: heating after it is the same shot.
        let mut core = core_of(Some(BENGLE));
        report(&mut core, [2, 0], 0);
        report(&mut core, [4, byte], 1_000);
        assert!(core.flow_started.is_none(), "{byte}");
        let out = report(&mut core, [4, 1], 2_000);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::ShotStarted | Event::ShotCompleted { .. })),
            "{byte}: {:?}",
            out.events
        );
    }
}

#[test]
fn a_start_is_refused_with_the_reason() {
    let start = |model, byte| {
        let mut core = core_of(Some(model));
        report(&mut core, [2, byte], 0);
        core.start_shot(
            &de1_domain::blank_profile(&de1_domain::BrewDefaults::default()),
            &de1_domain::CupChanges::default(),
            std::time::Duration::from_secs(1),
        )
        .refusal
    };
    for byte in [21, 218, 219, 220, 221, 222] {
        assert!(
            matches!(
                start(BENGLE, byte),
                Some(crate::StartRefusal::MachineNotReady { .. })
            ),
            "{byte}"
        );
        assert_eq!(start(3, byte), None, "{byte}");
    }
    assert_eq!(start(BENGLE, 0), None);
}
