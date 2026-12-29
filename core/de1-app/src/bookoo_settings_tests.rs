//! The settings only newer Bookoo firmware has: a Mini's power-on press (from
//! V1.5.1), an Ultra's offered modes and reported auto-stop (from V4.0.5).
//! They are asked for once a link, outside shots and pours, and written only
//! when the user changes one.

use de1_scale::{AutoStopSetting, bookoo};

use crate::bookoo_tare_tests::{serial, settings};
use crate::{Command, CoreOutput, CremaCore, Event, Source};

/// A 20-byte command reply starting with `head`, its XOR filled in.
fn reply(head: &[u8]) -> Vec<u8> {
    let mut f = vec![0u8; 20];
    f[..head.len()].copy_from_slice(head);
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    f
}

/// A weight frame of 0 g.
fn weight() -> Vec<u8> {
    reply(&[0x03, 0x0B, 0, 0, 0, 1, b'+', 0, 0, 0, b'+'])
}

fn writes(out: &CoreOutput) -> Vec<Vec<u8>> {
    out.commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteScale { data } => Some(data.clone()),
            _ => None,
        })
        .collect()
}

/// A core with a Bookoo that has had its first reading, and has said it runs
/// `fw` if given.
fn connected(fw: Option<u16>) -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    let out = core.on_notification(Source::ScaleWeight, &weight(), 100);
    assert_eq!(
        writes(&out),
        [bookoo::QUERY_SERIAL, bookoo::QUERY_SETTINGS],
        "the same connect queries as ever"
    );
    if let Some(fw) = fw {
        let out = core.on_notification(Source::ScaleCommand, &serial(fw), 200);
        assert!(writes(&out).is_empty());
    }
    core
}

/// What the scale is sent over a second of readings from `from`.
fn sent_over(core: &mut CremaCore, from: u64) -> Vec<Vec<u8>> {
    (from..from + 1_000)
        .step_by(100)
        .flat_map(|t| writes(&core.on_notification(Source::ScaleWeight, &weight(), t)))
        .collect()
}

/// `power_on`, `offered_modes` and `auto_stop_for` of the config event for
/// `frame`, if there is one.
#[allow(clippy::type_complexity)]
fn told(
    core: &mut CremaCore,
    frame: &[u8],
) -> Option<(Option<u8>, Option<Vec<u8>>, Option<Vec<AutoStopSetting>>)> {
    let out = core.on_notification(Source::ScaleCommand, frame, 900);
    out.events.into_iter().find_map(|e| match e {
        Event::ScaleConfig {
            power_on,
            offered_modes,
            auto_stop_for,
            ..
        } => Some((power_on, offered_modes, auto_stop_for)),
        _ => None,
    })
}

#[test]
fn newer_firmware_is_asked_its_extra_settings_once_a_link() {
    for (fw, query) in [
        (None, None),
        (Some(143), None),
        (Some(150), None),
        (Some(151), Some(bookoo::QUERY_POWER_ON)),
        (Some(324), None),
        (Some(404), None),
        (Some(405), Some(bookoo::QUERY_AUTO_STOP)),
    ] {
        let mut core = connected(fw);
        let expected: Vec<_> = query.iter().map(|q| q.to_vec()).collect();
        assert_eq!(sent_over(&mut core, 300), expected, "fw {fw:?}");
        assert!(sent_over(&mut core, 2_000).is_empty(), "fw {fw:?}: once");
        // The link drops and comes back with the scale kept: asked again,
        // but not while the link is down.
        core.scale_link_lost();
        assert!(sent_over(&mut core, 4_000).is_empty(), "fw {fw:?}: down");
        core.scale_link_ready();
        assert_eq!(sent_over(&mut core, 6_000), expected, "fw {fw:?}: back");
    }
}

/// The DE1 states a query waits out: heating, pouring and ending of an
/// espresso, hot water and a flush.
#[test]
fn the_extra_query_waits_for_a_shot_or_a_pour_to_end() {
    for fw in [151, 405] {
        for (state, name) in [(4, "espresso"), (6, "hot water"), (15, "flush")] {
            let mut core = connected(None);
            core.set_auto_tare(false);
            core.on_notification(Source::De1State, &[2, 0], 200);
            core.on_notification(Source::De1State, &[state, 1], 1_000);
            // The firmware is told only now, with the water on its way.
            core.on_notification(Source::ScaleCommand, &serial(fw), 1_050);
            let mut sent = sent_over(&mut core, 1_100);
            core.on_notification(Source::De1State, &[state, 5], 3_000);
            sent.extend(sent_over(&mut core, 3_100));
            for query in [bookoo::QUERY_POWER_ON, bookoo::QUERY_AUTO_STOP] {
                assert!(!sent.contains(&query.to_vec()), "{fw} {name}");
            }
            // Asking for the settings again meanwhile doesn't ask either.
            assert_eq!(writes(&core.query_scale_settings()).len(), 1);
            core.on_notification(Source::De1State, &[2, 0], 5_000);
            let after: Vec<_> = (5_100..30_000)
                .step_by(1_000)
                .flat_map(|t| sent_over(&mut core, t))
                .filter(|w| *w == bookoo::QUERY_POWER_ON || *w == bookoo::QUERY_AUTO_STOP)
                .collect();
            assert_eq!(after.len(), 1, "{fw} {name}: once it is over");
        }
    }
}

#[test]
fn asking_again_includes_what_was_asked_on_this_link() {
    let mut core = connected(Some(405));
    assert_eq!(writes(&core.query_scale_settings()).len(), 1);
    sent_over(&mut core, 300);
    assert_eq!(
        writes(&core.query_scale_settings()),
        [bookoo::QUERY_SETTINGS, bookoo::QUERY_AUTO_STOP]
    );
}

#[test]
fn each_reply_is_told_only_from_firmware_that_has_it() {
    let power_on = reply(&[0x03, 0x27, 1]);
    // Flow rate: everything removed. Ratio: the filter removed.
    let auto_stop = reply(&[0x03, 0x10, 0, 2, 2, 1, 0, 0x05, 0xDC]);
    for fw in [None, Some(143), Some(150), Some(404)] {
        let mut core = connected(fw);
        assert_eq!(told(&mut core, &power_on), None, "{fw:?}");
        assert_eq!(told(&mut core, &auto_stop), None, "{fw:?}");
        assert_eq!(
            told(&mut core, &settings(0)),
            Some((None, None, None)),
            "{fw:?}"
        );
    }
    let mut mini = connected(Some(151));
    assert_eq!(told(&mut mini, &power_on), Some((Some(1), None, None)));
    assert_eq!(told(&mut mini, &auto_stop), None);
    assert_eq!(told(&mut mini, &settings(0)), Some((None, None, None)));

    let mut ultra = connected(Some(405));
    assert_eq!(told(&mut ultra, &power_on), None);
    let both = [(1, 1), (2, 2)].map(|(target, mode)| AutoStopSetting { target, mode });
    assert_eq!(
        told(&mut ultra, &auto_stop),
        Some((None, None, Some(both.to_vec())))
    );
    // A condition Crema doesn't know leaves its row alone.
    assert_eq!(
        told(&mut ultra, &reply(&[0x03, 0x10, 0, 2, 9, 0])),
        Some((
            None,
            None,
            Some(vec![AutoStopSetting { target: 2, mode: 0 }])
        ))
    );
    assert_eq!(
        told(&mut ultra, &settings(0)),
        Some((None, Some(vec![0, 1, 2]), None))
    );
}

#[test]
fn power_on_is_written_only_to_a_mini_that_has_it() {
    let core = connected(Some(151));
    assert_eq!(
        writes(&core.set_scale_power_on(0)),
        [[0x03, 0x0A, 0x27, 0, 0, 0x2E]]
    );
    assert_eq!(
        writes(&core.set_scale_power_on(1)),
        [[0x03, 0x0A, 0x27, 1, 0, 0x2F]]
    );
    assert!(core.set_scale_power_on(2).commands.is_empty());
    for fw in [None, Some(143), Some(150), Some(405)] {
        assert!(connected(fw).set_scale_power_on(1).commands.is_empty());
    }
}

/// `0x0E` with the whole set, as the Ultra takes it.
fn offer(set: u8) -> Vec<u8> {
    vec![0x03, 0x0A, 0x0E, set, 0, 0x07 ^ set]
}

#[test]
fn the_offered_modes_are_written_as_a_whole_from_the_last_reply() {
    let mut core = connected(Some(405));
    // No reply yet: no guess.
    assert!(core.set_scale_mode_offered(3, true).commands.is_empty());
    // Weight, flow rate and ratio are on.
    core.on_notification(Source::ScaleCommand, &settings(0), 900);
    let query = bookoo::QUERY_SETTINGS.to_vec();
    let sent = writes(&core.set_scale_mode_offered(3, true));
    assert_eq!(sent, [offer(0b1111), query.clone()]);
    // A second change before the first one's answer keeps the first.
    let sent = writes(&core.set_scale_mode_offered(1, false));
    assert_eq!(sent, [offer(0b1101), query.clone()]);
    // The scale's answer is what counts: here it kept the old set.
    core.on_notification(Source::ScaleCommand, &settings(0), 1_000);
    let sent = writes(&core.set_scale_mode_offered(0, false));
    assert_eq!(sent, [offer(0b0110), query.clone()]);
    let sent = writes(&core.set_scale_mode_offered(1, false));
    assert_eq!(sent, [offer(0b0100), query]);
    // The last one stays, no change is no write, and no other id counts.
    assert!(core.set_scale_mode_offered(2, false).commands.is_empty());
    assert!(core.set_scale_mode_offered(2, true).commands.is_empty());
    assert!(core.set_scale_mode_offered(4, true).commands.is_empty());
    // A dropped link forgets the set: it may change meanwhile.
    core.scale_link_lost();
    core.scale_link_ready();
    assert!(core.set_scale_mode_offered(1, true).commands.is_empty());
}

#[test]
fn the_offered_modes_are_written_to_no_other_firmware() {
    for fw in [None, Some(143), Some(151), Some(324), Some(404)] {
        let mut core = connected(fw);
        core.on_notification(Source::ScaleCommand, &settings(0), 900);
        let out = core.set_scale_mode_offered(1, false);
        assert!(out.commands.is_empty(), "{fw:?}");
    }
}

/// What each firmware's capabilities offer, and which get the update line.
#[test]
fn the_capabilities_follow_the_firmware() {
    for (fw, power_on, offered, hint) in [
        (None, false, false, None),
        (Some(141), false, false, Some("1.5.1")),
        (Some(143), false, false, Some("1.5.1")),
        (Some(151), true, false, None),
        (Some(324), false, false, Some("4.0.5")),
        (Some(404), false, false, Some("4.0.5")),
        (Some(405), false, true, None),
    ] {
        let caps = connected(fw).scale_capabilities().expect("a scale");
        assert_eq!(caps.power_on.is_some(), power_on, "{fw:?}");
        assert_eq!(caps.offered_modes.is_some(), offered, "{fw:?}");
        match (caps.update_hint, hint) {
            (Some(line), Some(version)) => {
                assert!(line.contains(version), "{line}");
                assert!(line.contains("BOOKOO N app"), "{line}");
            }
            (None, None) => {}
            (line, _) => panic!("{fw:?}: {line:?}"),
        }
    }
}
