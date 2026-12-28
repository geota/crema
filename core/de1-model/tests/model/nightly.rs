//! What nightly runs found, as the shrinker left it (#1192).

use super::*;
use MachineState::*;

/// The scale's power goes for 1 s across first flow, so the shot is blind for
/// good (#753 step 2) and waits for its water leg. The user's 30 s max time
/// ends it sooner: past the target plus 6 g, but inside that leg's margin.
#[test]
fn a_blind_shots_max_time_stops_inside_the_water_legs_margin() {
    use Op::*;
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: true,
                unknown_pour: true,
                heating_ms: 6000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: true,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 300,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![DoseScaleConnect],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 11842354337844343086,
        retention_g: 2.0,
        dose_g: 17.0,
        shots: vec![(
            vec![DoseScaleDrop, SetMaxTime(Some(30.0))],
            RealShot {
                start: GroupHead(Espresso),
                disturbance: Some(Disturbance::PowerCycle {
                    at_ms: 6500,
                    ms: 1000,
                }),
                during: vec![],
            },
        )],
    };
    let broken = unlisted(&case);
    assert!(broken.is_empty(), "{broken:#?}");
}

/// Hot water tapped in the first 100 ms of a group-head shot, while the steam
/// time from milk is still on its way as an idle-only packet: the pour's own
/// packet goes behind it for its dose, with the old steam time. The core marks
/// the two raced and sends the wanted one on the next Idle (#1095).
#[test]
fn a_hot_water_packet_behind_an_idle_only_one_is_a_race() {
    use Op::*;
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: true,
                ending: Ending::Late,
                idle_ignored: 7,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 6000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: true,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 900,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![DoseScaleConnect],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 3640999565341303077,
        retention_g: 2.0,
        dose_g: 14.0,
        shots: vec![(
            vec![
                DoseScaleDrop,
                DoseWeigh { grams: 0.0 },
                DoseWeigh { grams: 0.0 },
                DoseWeigh { grams: 14.0 },
                DoseWeigh { grams: 14.0 },
            ],
            RealShot {
                start: GroupHead(Espresso),
                disturbance: None,
                during: vec![(100, AppRequest(HotWater))],
            },
        )],
    };
    let broken = unlisted(&case);
    assert!(broken.is_empty(), "{broken:#?}");
}

/// Milk weighed and a steam edit leave two idle-only packets queued, and hot
/// water starts at the group head: the first is refused, so the pour's own
/// packet goes for its dose, with the timeout the DE1 holds, behind the
/// second. The pour ends before the second leaves the queue, so both land,
/// and the DE1 holds the old time until the next Idle's packet, right behind
/// them, writes the wanted one (#1508).
#[test]
fn a_pours_packet_after_a_refusal_races_the_next_idle_only_one() {
    use Op::*;
    let mut world = super::milk::milk_world();
    for op in [
        LinkDown { ms: 500 },
        Load {
            grams: 0.0,
            ms: None,
        },
        Advance { ms: 1_500 },
        Load {
            grams: 320.0,
            ms: None,
        },
        Advance { ms: 3_000 },
        Load {
            grams: 397.31757,
            ms: Some(3_000),
        },
        Advance { ms: 2_000 },
        De1Reset,
        GroupHead(HotWater),
        SetSteamTarget(0.0),
        UserStop,
        Advance { ms: 5_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.coverage.idle_writes_held >= 1, "one was refused");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert_eq!(world.de1.state, Idle);
    assert_eq!(world.de1_steam_timeout(), Some(60.0), "the user's time");
}
