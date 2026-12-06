//! The model test: generated op sequences against the real core.

use de1_domain::StopReason;
use de1_model::{De1Params, Ending, Invariant, Op, ScaleMode, ScalePace, Status, World};
use de1_protocol::{MachineState, SubState};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

fn params() -> impl Strategy<Value = De1Params> {
    (
        any::<bool>(),
        prop_oneof![
            Just(Ending::None),
            Just(Ending::Prompt),
            Just(Ending::Late),
            Just(Ending::BackToPouring)
        ],
        prop_oneof![4 => Just(0u32), 1 => 1u32..8],
        any::<bool>(),
    )
        .prop_map(
            |(preinfusion, ending, idle_ignored, two_tap_steam)| De1Params {
                preinfusion,
                ending,
                idle_ignored,
                two_tap_steam,
                unknown_pour: false,
                heating_ms: 1_000,
            },
        )
}

fn target() -> impl Strategy<Value = Option<f32>> {
    prop_oneof![
        Just(None),
        Just(Some(18.0f32)),
        Just(Some(36.0f32)),
        Just(Some(60.0f32))
    ]
}

fn scale_mode() -> impl Strategy<Value = ScaleMode> {
    prop_oneof![
        4 => Just(ScaleMode::Healthy),
        1 => Just(ScaleMode::Stall),
        1 => Just(ScaleMode::Silent),
        1 => (1u64..5).prop_map(|s| ScaleMode::Flap { period_ms: s * 1_000 }),
        1 => Just(ScaleMode::Rezero),
        1 => (1u8..20, 3u64..20).prop_map(|(g, t)| ScaleMode::Bump {
            grams: f32::from(g),
            ms: t * 100,
        }),
        1 => (1u8..250).prop_map(|g| ScaleMode::StepUp { grams: f32::from(g) }),
        1 => Just(ScaleMode::TransientZero),
        1 => (10u64..60).prop_map(|t| ScaleMode::GapRezero { ms: t * 100 }),
    ]
}

/// A case's scale pace: an honest slow or pulsing scale from the start, and
/// perhaps a point in the pour where it stalls for good.
#[derive(Debug, Clone, Copy)]
struct Pace {
    mode: ScaleMode,
    stall_at_g: Option<f32>,
}

/// The scale's own pace for a whole case, set before its first op: 10 Hz, or
/// an honest slow or pulsing scale (REVIEW-414 M1). Every reading of a scale
/// at 1 s or slower is a return, as the core sees it, and so is every
/// on-window of a pulse under about 1.1 s. A paced scale may stall for good
/// partway into the pour, before the gate or after it, which is M1's lost
/// scale. 10 Hz draws nothing more, so 16 of the 20 seeds committed before
/// it keep their cases; the other 4 are pinned as explicit cases in
/// `committed_cases_the_pace_moved`.
///
/// The slow paces are there to reproduce #414's first-head bug class (M1),
/// which needs every reading or on-window to be a return: 1 s to 1.4 s is
/// enough for that. Two readings are always under 1.5 s apart, because a
/// steady 1.5 to 2 s cadence doesn't come from a real scale, which reports at
/// 5 to 10 Hz. So `Sparse` stops at 1.4 s, and a pulse's off-window at 1.3 s:
/// the gap from one on-window to the next is the off-window plus the 100 ms
/// clock. At 1.5 s and up, one reading at a time, the weight lags or the
/// gates disagree: `Pulse 100/1500` stopped an 18 g shot at a true 24.4 g,
/// and `Sparse 1500` or `Pulse 100/1400` lost at 9 g ran to the backstop.
fn scale_pace() -> impl Strategy<Value = Option<Pace>> {
    let stall_at_g = prop_oneof![Just(None), (3u8..=45).prop_map(|g| Some(f32::from(g)))];
    prop_oneof![
        4 => Just(None),
        1 => ((10u64..=14), stall_at_g.clone()).prop_map(|(t, stall_at_g)| Some(Pace {
            mode: ScaleMode::Sparse { every_ms: t * 100 },
            stall_at_g,
        })),
        1 => ((1u64..=10, 10u64..=13), stall_at_g).prop_map(|((on, off), stall_at_g)| {
            Some(Pace {
                mode: ScaleMode::Pulse {
                    on_ms: on * 100,
                    off_ms: off * 100,
                },
                stall_at_g,
            })
        }),
    ]
}

fn flow_mode() -> impl Strategy<Value = MachineState> {
    prop_oneof![
        4 => Just(MachineState::Espresso),
        1 => Just(MachineState::HotWater),
        1 => Just(MachineState::HotWaterRinse),
        1 => Just(MachineState::Steam),
    ]
}

/// A ratio (the `x` of 1:x), or none: a filter's 1:16 goes past the 150 g top.
fn ratio() -> impl Strategy<Value = Option<f32>> {
    prop_oneof![
        Just(None),
        Just(Some(1.5f32)),
        Just(Some(2.0f32)),
        Just(Some(2.5f32)),
        Just(Some(3.0f32)),
        Just(Some(16.0f32)),
    ]
}

/// What a user does.
fn user_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => flow_mode().prop_map(Op::GroupHead),
        2 => prop_oneof![Just(18.0f32), Just(36.0f32)].prop_map(|yield_g| Op::AppStart { yield_g }),
        2 => Just(Op::UserStop),
        1 => prop_oneof![
            Just(MachineState::Steam),
            Just(MachineState::HotWater),
            Just(MachineState::HotWaterRinse)
        ]
        .prop_map(Op::AppRequest),
        1 => target().prop_map(Op::SetProfileTarget),
        1 => target().prop_map(Op::Dial),
        // A yield as a ratio, and the dose it follows, mid-shot too (#658).
        1 => ratio().prop_map(Op::DialRatio),
        1 => ratio().prop_map(Op::SetProfileRatio),
        1 => prop_oneof![
            Just(None),
            Just(Some(0.0f32)),
            Just(Some(14.0f32)),
            Just(Some(18.0f32)),
            Just(Some(22.0f32)),
            Just(Some(30.0f32)),
        ]
        .prop_map(Op::SetDose),
        1 => prop_oneof![Just(None), Just(Some(36.0f32)), Just(Some(80.0f32))]
            .prop_map(Op::SetVolumeLimit),
        1 => prop_oneof![Just(None), Just(Some(30.0f32))].prop_map(Op::SetMaxTime),
        1 => prop_oneof![Just(0.0f32), Just(148.0f32)].prop_map(Op::SetSteamTarget),
        1 => any::<bool>().prop_map(Op::SetAutoTare),
        1 => prop_oneof![Just(None), Just(Some(3.6f32))].prop_map(Op::SetStepWeight),
        // A relaunch, or Android's core reset on a DE1 disconnect: this cup
        // survives both (#659).
        1 => prop_oneof![Just(Op::Attach), Just(Op::De1Reset)],
        2 => Just(Op::SwitchProfile),
    ]
}

/// A load on the cup that leaves the scale's pace as it is: a touch lifted
/// after a while, or one left on.
fn load_op() -> impl Strategy<Value = Op> {
    (
        1u8..20,
        prop_oneof![3 => (3u64..30).prop_map(|t| Some(t * 100)), 1 => Just(None)],
    )
        .prop_map(|(g, ms)| Op::Load {
            grams: f32::from(g),
            ms,
        })
}

/// What the scale and the link do.
fn fault_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => scale_mode().prop_map(Op::Scale),
        1 => prop_oneof![Just(Op::ScaleDisconnect), Just(Op::ScaleConnect)],
        1 => (1u32..4).prop_map(Op::LoseWrites),
        1 => (1u32..3).prop_map(Op::DuplicateWrites),
        1 => (1u32..3).prop_map(Op::LoseStates),
        1 => (1u64..120).prop_map(|t| Op::MuteSamples { ms: t * 100 }),
        1 => prop_oneof![
            Just(Op::HangWrite),
            Just(Op::ReorderWrites),
            (1u64..30).prop_map(|t| Op::DelayWrite { ms: t * 100 }),
        ],
        1 => (1u64..300).prop_map(|t| Op::LinkDown { ms: t * 100 }),
        // The firmware's lit button: lit until pressed, or out at 30 s
        // (review-739); and #811's machine, which stops answering GhcInfo.
        1 => prop_oneof![
            Just(Op::FirmwareLitFor(None)),
            Just(Op::FirmwareLitFor(Some(30_000))),
            Just(Op::GhcReadSilent),
        ],
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (1u64..300).prop_map(|t| Op::Advance { ms: t * 100 }),
        2 => prop_oneof![
            8 => user_op(),
            // The button an app request lit on a group-head machine (#808):
            // here, not in `user_op`, so the realistic model's committed
            // sample keeps its cases.
            1 => Just(Op::PressLit),
        ],
        1 => fault_op(),
    ]
}

/// A world's fixed setup, then its ops.
#[derive(Debug, Clone)]
struct Case {
    params: De1Params,
    headspace_ml: f32,
    lane_timeout_ms: u64,
    read_only: bool,
    pre_flush: bool,
    /// The scale's pace from the start, if not 10 Hz.
    pace: Option<Pace>,
    /// An untared cup on the scale from the start, grams.
    untared_cup_g: Option<f32>,
    /// The scale's tare latency, ms: a real one lands in 50 to 500 ms, and a
    /// slow scale's up to a second (REVIEW-454 B1).
    tare_latency_ms: u64,
    /// The machine's `GhcInfo` word, `None` for a read that never lands
    /// (#653: the start policy).
    ghc_info: Option<u32>,
    /// The weighed rows the shell seeds the ledger with (#675): honest ones
    /// and adversarial ones (outliers, stalls, odd multipliers and doses).
    ledger: Vec<LedgerSpec>,
    ops: Vec<Op>,
}

/// One weighed ledger row: profile B or not, `C_shot`, the water that
/// reached the puck, the settled weight and the dose. The water is relative
/// to the machine (#753): `v_ml` is what the row adds on top of the sim's
/// headspace when [`LedgerSpec::machine`] is set, as a weighed shot on this
/// machine records it; an adversarial row's is absolute.
#[derive(Debug, Clone, Copy)]
struct LedgerSpec {
    profile_b: bool,
    c_shot: f32,
    v_ml: f32,
    settled_g: f32,
    dose_g: f32,
    machine: bool,
}

impl LedgerSpec {
    /// The water the row records, ml, on a machine with `headspace_ml`.
    fn water_ml(&self, headspace_ml: f32) -> f32 {
        if self.machine {
            self.v_ml + headspace_ml
        } else {
            self.v_ml
        }
    }
}

/// A dose-scale op (#664): a weigh in, under or over the dose range, a lift
/// (0 g), a drop or a reconnect.
fn dose_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => prop_oneof![
            Just(0.0f32),
            Just(10.0f32),
            Just(14.0f32),
            Just(18.0f32),
            Just(22.0f32),
            Just(26.0f32),
            Just(40.0f32),
        ]
        .prop_map(|grams| Op::DoseWeigh { grams }),
        1 => Just(Op::DoseScaleDrop),
        1 => Just(Op::DoseScaleConnect),
    ]
}

fn ledger_spec() -> impl Strategy<Value = LedgerSpec> {
    // A weighed shot on this machine: the cup, plus the headspace the sim
    // keeps out of it, with up to ±1.5 ml of meter and scale noise.
    let honest =
        (any::<bool>(), 30.0f32..45.0, -1.5f32..1.5).prop_map(|(profile_b, settled_g, noise)| {
            LedgerSpec {
                profile_b,
                c_shot: if profile_b { 1.4 } else { 1.0 },
                v_ml: settled_g + noise,
                settled_g,
                dose_g: 18.0,
                machine: true,
            }
        });
    let adversarial = (
        any::<bool>(),
        prop_oneof![Just(0.5f32), Just(1.0), Just(1.4), Just(2.0), Just(0.0)],
        0.0f32..150.0,
        prop_oneof![0.0f32..150.0, Just(0.2f32), Just(300.0f32)],
        prop_oneof![Just(18.0f32), 0.0f32..30.0],
    )
        .prop_map(|(profile_b, c_shot, v_ml, settled_g, dose_g)| LedgerSpec {
            profile_b,
            c_shot,
            v_ml,
            settled_g,
            dose_g,
            machine: false,
        });
    // A scale that read high on this machine (a saucer, a hand): rows that
    // say it keeps less out of the cup than it does, the direction that
    // would stop a shot early if a bound or the refit followed them.
    let reads_high =
        (any::<bool>(), 30.0f32..45.0, 0.0f32..30.0).prop_map(|(profile_b, settled_g, high)| {
            LedgerSpec {
                profile_b,
                c_shot: if profile_b { 1.4 } else { 1.0 },
                v_ml: settled_g,
                settled_g: settled_g + high,
                dose_g: 18.0,
                machine: true,
            }
        });
    prop_oneof![3 => honest, 1 => adversarial, 1 => reads_high]
}

/// A seeded ledger: none (a first launch); this machine's weighed shots
/// alone, which bound a blind shot (#753); or a mix of them with adversarial
/// and read-high rows, which the bound must refuse rather than trust.
fn ledger_strategy() -> impl Strategy<Value = Vec<LedgerSpec>> {
    // One profile at the multiplier the sim pours at, so each row reads as
    // poured.
    let honest = (30.0f32..45.0, -1.5f32..1.5).prop_map(|(settled_g, noise)| LedgerSpec {
        profile_b: false,
        c_shot: 1.0,
        v_ml: settled_g + noise,
        settled_g,
        dose_g: 18.0,
        machine: true,
    });
    // The same dose in a basket that keeps up to 10 ml more than the
    // weighed shots' did (#753): the margin covers it. More than that, and
    // before a weighed shot shows it, no ledger can see (`DESIGN.md` §3.5;
    // the stress report draws it).
    let shifted = (
        prop_oneof![1 => Just(0.0f32), 1 => 0.0f32..LEDGER_SHIFT_MAX_ML],
        prop::collection::vec(honest, 8..30),
    )
        .prop_map(|(shift, rows)| {
            rows.into_iter()
                .map(|r| LedgerSpec {
                    v_ml: r.v_ml - shift,
                    ..r
                })
                .collect()
        });
    prop_oneof![
        1 => Just(vec![]),
        1 => shifted,
        1 => prop::collection::vec(ledger_spec(), 1..30),
    ]
}

/// The most headspace a shot keeps past its ledger's in the enforced
/// property, ml (#753).
const LEDGER_SHIFT_MAX_ML: f32 = 10.0;

/// `rows` as a persisted ledger for the sim machine, whose headspace is
/// `headspace_ml`.
fn ledger_json(rows: &[LedgerSpec], headspace_ml: f32) -> String {
    ledger_state(rows, headspace_ml).to_json()
}

/// [`ledger_json`]'s ledger.
fn ledger_state(
    rows: &[LedgerSpec],
    headspace_ml: f32,
) -> de1_domain::flow_calibration::FlowCalibrationState {
    let mut ledger = de1_domain::flow_calibration::FlowCalibrationState::default();
    for (i, r) in rows.iter().enumerate() {
        let mut row = weighed_row(i, r.water_ml(headspace_ml), r.settled_g);
        row.c_shot = Some(r.c_shot);
        row.dose_g = Some(r.dose_g);
        if r.profile_b {
            row.profile_id = Some("model-profile-b".into());
        }
        ledger.append(SIM_SERIAL, row);
    }
    ledger
}

/// The highest headspace the flow-estimate stop runs on in generated cases:
/// above Decenza's 0.95 × 18 + 6 g, its default estimate itself reads high
/// (a known limit of the default, not the refit's), so I13 would fault it.
const ESTIMATE_HEADSPACE_MAX_ML: f32 = 23.0;

fn case() -> impl Strategy<Value = Case> {
    (
        params(),
        prop_oneof![Just(0.0f32), Just(50.0f32)],
        prop_oneof![Just(5_000u64), Just(10_000u64)],
        prop_oneof![9 => Just(false), 1 => Just(true)],
        any::<bool>(),
        prop::collection::vec(op(), 1..60),
        // Drawn last, so the committed seeds still make their cases.
        (
            prop_oneof![4 => Just(false), 1 => Just(true)],
            prop_oneof![3 => Just(1_000u64), 1 => Just(6_000u64)],
        ),
        scale_pace(),
        // Drawn after the pace, for the same reason.
        (
            prop_oneof![
                4 => Just(None),
                1 => prop_oneof![Just(10.0f32), Just(30.0), Just(200.0)].prop_map(Some),
            ],
            prop_oneof![3 => Just(200u64), 1 => (1u64..=10).prop_map(|t| t * 100)],
        ),
        // Drawn last too: loads that leave a slow scale slow, at points in
        // the ops (#721's review).
        prop_oneof![
            4 => Just(vec![]),
            1 => prop::collection::vec((any::<prop::sample::Index>(), load_op()), 1..3),
        ],
        // Drawn last as well: the machine's GhcInfo (#653). Mostly a machine
        // that takes app starts, so the starts stay exercised; the rest
        // starts only from its group head, or never answers the read.
        ghc_info(),
        // Drawn last as well (#675): a seeded ledger, and the flow-estimate
        // stop turned on at a point in the ops, mostly with the scale gone.
        (
            ledger_strategy(),
            prop_oneof![
                2 => Just(None),
                1 => (any::<prop::sample::Index>(), any::<bool>()).prop_map(Some),
            ],
            // The retention of a machine with no scale: none, or 22 g, where
            // a refit that went under the default would stop shots early.
            prop_oneof![Just(0.0f32), Just(22.0f32)],
            // Drawn last too (#664): a dose scale weighing, re-weighing (mid-
            // shot too) and dropping, at points in the ops.
            prop_oneof![
                2 => Just(vec![]),
                1 => prop::collection::vec((any::<prop::sample::Index>(), dose_op()), 1..8),
            ],
        ),
    )
        .prop_map(
            |(
                params,
                headspace_ml,
                lane_timeout_ms,
                read_only,
                pre_flush,
                ops,
                (unknown_pour, heating_ms),
                pace,
                (untared_cup_g, tare_latency_ms),
                loads,
                ghc_info,
                (ledger, estimate_stop, estimate_headspace_ml, dose_ops),
            )| {
                let mut ops =
                    with_lit_presses(without_slow_scale_disturbances(pace.is_some(), ops));
                for (at, load) in loads {
                    let at = at.index(ops.len() + 1);
                    ops.insert(at, load);
                }
                // The flow-estimate stop on: with the scale kept, at the
                // drawn retention when the default reads honest there; with
                // the scale gone from the start (and never back), at none or
                // 22 g, just under the default's 23.1 g.
                // Not with the no-scale estimate cases: the sim's puck keeps a
                // fixed 22 g whatever the dose, where the estimate's retention
                // follows the dose (0.95 × dose + 6 g), so a weighed 10 g dose
                // would read 6.5 g high there for the sim's sake, not the core's.
                let no_scale_estimate = matches!(estimate_stop, Some((_, false)));
                if !dose_ops.is_empty() && !no_scale_estimate {
                    for (at, op) in dose_ops {
                        let at = at.index(ops.len() + 1);
                        ops.insert(at, op);
                    }
                    ops.insert(0, Op::DoseScaleConnect);
                }
                let headspace_ml = match estimate_stop {
                    Some((_, false)) => {
                        ops.retain(|op| *op != Op::ScaleConnect);
                        ops.splice(0..0, [Op::FlowEstimateStop(true), Op::ScaleDisconnect]);
                        estimate_headspace_ml
                    }
                    Some((at, true)) if headspace_ml <= ESTIMATE_HEADSPACE_MAX_ML => {
                        let at = at.index(ops.len() + 1);
                        ops.insert(at, Op::FlowEstimateStop(true));
                        headspace_ml
                    }
                    _ => headspace_ml,
                };
                Case {
                    params: De1Params {
                        unknown_pour,
                        heating_ms,
                        ..params
                    },
                    headspace_ml,
                    lane_timeout_ms,
                    read_only,
                    pre_flush,
                    pace,
                    untared_cup_g,
                    tare_latency_ms,
                    ghc_info,
                    ledger,
                    ops,
                }
            },
        )
}

/// Every app request or start is followed, after the next wait, by a press
/// of the button it lit (#808): a no-op unless a group-head machine lit one
/// and it's still lit. Deterministic, so the drawn cases keep their draws.
fn with_lit_presses(ops: Vec<Op>) -> Vec<Op> {
    let mut out = Vec::with_capacity(ops.len());
    let mut pending = false;
    for op in ops {
        let advance = matches!(op, Op::Advance { .. });
        if matches!(op, Op::AppRequest(_) | Op::AppStart { .. }) {
            pending = true;
        }
        out.push(op);
        if advance && pending {
            pending = false;
            out.push(Op::PressLit);
        }
    }
    out
}

/// A `GhcInfo` word: de1app's app-start values (0, 1, 2, 4; a high byte
/// set reads as its low one), group-head-only ones, or no answer.
fn ghc_info() -> impl Strategy<Value = Option<u32>> {
    prop_oneof![
        12 => Just(Some(0u32)),
        1 => prop_oneof![Just(Some(1u32)), Just(Some(2)), Just(Some(4)), Just(Some(0x100)), Just(Some(0x8000_0002))],
        1 => prop_oneof![Just(Some(3u32)), Just(Some(5)), Just(Some(0xFF))],
        1 => Just(None),
    ]
}

/// A step or a bump while the scale is still slow is §3.5's known limit: the
/// disturbance check assumes 5 to 10 Hz. So a paced case draws neither until
/// a scale op ends its pace and the scale has read at 10 Hz at least once (an
/// `Advance`, 100 ms or more); after that, both are judged (REVIEW-451 S1 and
/// N1). A bump drawn on the very instant the pace ends lands in the slow
/// scale's last gap: its first reading is the first after up to 1.4 s of
/// silence, a load that landed while the scale wasn't reporting, the same
/// limit (the 2026-11-23 case, `a_bump_as_a_slow_scale_turns_healthy_stops_near_target`).
fn without_slow_scale_disturbances(paced: bool, ops: Vec<Op>) -> Vec<Op> {
    // Until the pace has ended and the scale has read at 10 Hz.
    let mut slow = paced;
    let mut ended = false;
    ops.into_iter()
        .filter(|op| match op {
            Op::Scale(ScaleMode::StepUp { .. } | ScaleMode::Bump { .. }) => !slow,
            Op::Scale(_) | Op::ScaleConnect => {
                ended = true;
                true
            }
            Op::Advance { .. } => {
                if ended {
                    slow = false;
                }
                true
            }
            _ => true,
        })
        .collect()
}

fn run(case: &Case) -> World {
    let ledger = (!case.ledger.is_empty()).then(|| ledger_json(&case.ledger, case.headspace_ml));
    let mut world = World::new_seeded(
        case.params,
        case.headspace_ml,
        case.lane_timeout_ms,
        case.read_only,
        case.pre_flush,
        case.ghc_info,
        ledger.as_deref(),
    );
    world.set_tare_latency(case.tare_latency_ms);
    if let Some(grams) = case.untared_cup_g {
        world.set_untared_cup(grams);
    }
    if let Some(pace) = case.pace {
        world.apply(&Op::Scale(pace.mode));
        if let Some(grams) = pace.stall_at_g {
            world.apply(&Op::StallAt { grams });
        }
    }
    for op in &case.ops {
        world.apply(op);
    }
    world.apply(&Op::Advance { ms: 90_000 });
    world
}

// ---------------------------------------------------------------------------
// The realistic model (DECISIONS X13; `planning/audits/model-realism-2026-12-04.md`
// §5): what the enforced property draws. At most one scale disturbance per
// espresso shot, from a catalog of what real scales do, on a 10, 5 or 2 Hz
// scale or a bursty 10 Hz one; DE1 link faults are drawn independently, and
// don't move weight. Multi-fault stacks run in `stress_report_multi_fault`,
// which reports and doesn't fail.
// ---------------------------------------------------------------------------

/// A shot's one scale disturbance, at times from the shot's start, ms.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Disturbance {
    /// The scale goes quiet for 0.3 to 1.5 s, then resumes: with the backlog
    /// it weighed meanwhile in a burst, or with nothing.
    ShortStall {
        at_ms: u64,
        ms: u64,
        /// With the backlog: the share of it that arrives, percent, and the
        /// spacing of its readings, ms (Decenza's field log shows partial
        /// catch-up).
        backlog: Option<(u8, u64)>,
    },
    /// Quiet for 1.5 to 6 s, then resumes with nothing from the gap.
    LongStall { at_ms: u64, ms: u64 },
    /// Lost for good once the true cup reaches `grams`.
    StallForGood { grams: f32 },
    /// The link drops for 2 to 8 s and the scale reconnects, its own zero
    /// kept.
    Reconnect { at_ms: u64, gap_ms: u64 },
    /// A hand or a knock mid-pour: 3 to 30 g for 0.3 to 2 s.
    Touch { at_ms: u64, grams: f32, ms: u64 },
    /// A touch over the shot-start tare's landing.
    TouchThroughTare { at_ms: u64, grams: f32, ms: u64 },
    /// The cup set down in preheat or the first 3 s of flow: 80 to 400 g.
    LateCup { at_ms: u64, grams: f32 },
    /// A spoon or a second cup set down mid-pour and left: 5 to 250 g.
    LoadLeftOn { at_ms: u64, grams: f32 },
    /// The user presses the scale's tare mid-shot.
    UserTare { at_ms: u64 },
    /// A Bookoo's tare episode on the shot-start tare (Decenza #341).
    BookooTare { swing_ms: u64, zero_ms: u64 },
    /// One packet of 100 to 2,000 g of garbage (Decenza #610).
    Garbage { at_ms: u64, grams: f32 },
    /// The scale reboots mid-shot: silent, then back zeroed.
    PowerCycle { at_ms: u64, ms: u64 },
    /// Connected but silent from before the shot; it starts reporting at
    /// `until_ms`.
    SilentAtConnect { until_ms: u64 },
    /// The shot-start tare reaches the scale, which ignores it.
    LostTare,
    /// The shot-start tare takes 1 to 3 s to land.
    SlowTare { ms: u64 },
}

impl Disturbance {
    /// The shape's name, for the report and the known-failure list.
    /// [`Self::kind`] on a scale at `pace`: a load left on inside the pace's
    /// step band (3 g + 12 g/s × the time between readings, and 0.5 g for
    /// jitter) is §3.5's limit, which reads it as coffee (#770).
    /// Its shape's kind on `pace`, for a shot whose window opened at
    /// `from_ms` (`None` where the run isn't known).
    fn kind_at(&self, pace: ScalePace, from_ms: Option<u64>) -> &'static str {
        #[allow(clippy::cast_precision_loss)]
        let band_g = 3.0 + 12.0 * pace.every_ms as f32 / 1000.0 + 0.5;
        // At burst pace a load is judged across the gap between bursts only
        // when its first loaded weighing opens a burst, the readings before
        // it all delivered in the last one: its band is then the burst's.
        // Landing mid-burst, its step is 1 ms from an empty reading, and the
        // pace's own band holds (audit-model-realism, #789).
        let load_band_g = match (self, from_ms) {
            (Self::LoadLeftOn { at_ms, .. }, Some(from)) if pace.burst_ms > 0 => {
                let every = pace.every_ms.max(1);
                let weighed = (from + at_ms) / every * every + every;
                if (weighed - every).is_multiple_of(pace.burst_ms) {
                    #[allow(clippy::cast_precision_loss)]
                    let gap_g = 3.0 + 12.0 * pace.burst_ms as f32 / 1000.0 + 0.5;
                    gap_g
                } else {
                    band_g
                }
            }
            _ => band_g,
        };
        match self {
            Self::LoadLeftOn { grams, .. } if *grams <= load_band_g => "load left on (in-band)",
            Self::Touch { grams, .. } if *grams <= band_g => "touch mid-pour (in-band)",
            // Drawn through the tare but landing on a pour already running
            // (an app start before the group head), it is the same touch.
            Self::TouchThroughTare { grams, .. } if *grams <= band_g => "touch mid-pour (in-band)",
            _ => self.kind(),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::ShortStall {
                backlog: Some(_), ..
            } => "short stall, backlog",
            Self::ShortStall { .. } => "short stall",
            Self::LongStall { .. } => "long stall",
            Self::StallForGood { .. } => "stall for good",
            Self::Reconnect { .. } => "reconnect",
            Self::Touch { .. } => "touch mid-pour",
            Self::TouchThroughTare { .. } => "touch through the tare",
            Self::LateCup { .. } => "late cup",
            Self::LoadLeftOn { .. } => "load left on",
            Self::UserTare { .. } => "user tare",
            Self::BookooTare { .. } => "Bookoo tare episode",
            Self::Garbage { .. } => "garbage packet",
            Self::PowerCycle { .. } => "power cycle",
            Self::SilentAtConnect { .. } => "silent at connect",
            Self::LostTare => "lost tare",
            Self::SlowTare { .. } => "slow tare",
        }
    }

    /// Its ops before the shot starts, and at offsets from the start.
    fn ops(&self, tare_latency_ms: u64) -> (Vec<Op>, Vec<(u64, Op)>, Vec<Op>) {
        let mut before = Vec::new();
        let mut during = Vec::new();
        let mut after = Vec::new();
        match *self {
            Self::ShortStall { at_ms, ms, backlog } => {
                let stall = backlog.map_or(ScaleMode::Stall, |(keep_pct, spacing_ms)| {
                    ScaleMode::StallQueued {
                        keep_pct,
                        spacing_ms,
                    }
                });
                during.push((at_ms, Op::Scale(stall)));
                during.push((at_ms + ms, Op::Scale(ScaleMode::Healthy)));
            }
            Self::LongStall { at_ms, ms } => {
                during.push((at_ms, Op::Scale(ScaleMode::Stall)));
                during.push((at_ms + ms, Op::Scale(ScaleMode::Healthy)));
            }
            Self::StallForGood { grams } => during.push((0, Op::StallAt { grams })),
            Self::Reconnect { at_ms, gap_ms } => {
                during.push((at_ms, Op::ScaleLinkDown));
                during.push((at_ms + gap_ms, Op::ScaleLinkUp));
            }
            Self::Touch { at_ms, grams, ms } | Self::TouchThroughTare { at_ms, grams, ms } => {
                during.push((
                    at_ms,
                    Op::Load {
                        grams,
                        ms: Some(ms),
                    },
                ));
            }
            Self::LateCup { at_ms, grams } | Self::LoadLeftOn { at_ms, grams } => {
                during.push((at_ms, Op::Load { grams, ms: None }));
            }
            Self::UserTare { at_ms } => during.push((at_ms, Op::Scale(ScaleMode::Rezero))),
            Self::BookooTare { swing_ms, zero_ms } => {
                before.push(Op::Scale(ScaleMode::Bookoo { swing_ms, zero_ms }));
            }
            Self::Garbage { at_ms, grams } => {
                during.push((at_ms, Op::Scale(ScaleMode::Garbage { grams })));
            }
            // The link drops while it reboots, and it comes back zeroed.
            Self::PowerCycle { at_ms, ms } => {
                during.push((at_ms, Op::ScaleLinkDown));
                during.push((at_ms + ms, Op::ScaleLinkUp));
                during.push((at_ms + ms, Op::Scale(ScaleMode::Rezero)));
            }
            Self::SilentAtConnect { until_ms } => {
                before.extend([
                    Op::ScaleLinkDown,
                    Op::ScaleLinkUp,
                    Op::Scale(ScaleMode::Silent),
                ]);
                during.push((until_ms, Op::Scale(ScaleMode::Healthy)));
            }
            Self::LostTare => before.push(Op::LoseTare),
            Self::SlowTare { ms } => {
                before.push(Op::SetTareLatency(ms));
                after.push(Op::SetTareLatency(tare_latency_ms));
            }
        }
        (before, during, after)
    }
}

/// How long after a shot's start its disturbance may still act, and when
/// the user puts the scale right for the next one, ms: past a shot's three
/// 20 s frames and a 6.5 s preheat, so no shot meets two disturbances.
const SHOT_WINDOW_MS: u64 = 90_000;

/// Roughly when water reaches the group after a start: the preheat and its
/// last 500 ms, ms.
fn flow_from_ms(heating_ms: u64) -> u64 {
    heating_ms + 500
}

/// A disturbance for a shot whose preheat is `heating_ms`, with the
/// catalog's weights (§5.1).
fn disturbance(heating_ms: u64, tare_latency_ms: u64) -> impl Strategy<Value = Disturbance> {
    let flow = flow_from_ms(heating_ms);
    let pour = move || (0u64..=350).prop_map(move |t| flow + t * 100);
    prop_oneof![
        25 => (
            pour(),
            3u64..=15,
            prop_oneof![
                Just(None),
                ((3u8..=10).prop_map(|p| p * 10), 1u64..=20).prop_map(Some),
            ],
        )
            .prop_map(|(at_ms, t, backlog)| Disturbance::ShortStall { at_ms, ms: t * 100, backlog }),
        8 => (pour(), 15u64..=60).prop_map(|(at_ms, t)| Disturbance::LongStall { at_ms, ms: t * 100 }),
        4 => (3u8..=45).prop_map(|g| Disturbance::StallForGood { grams: f32::from(g) }),
        6 => ((0u64..=(flow + 35_000) / 100), 20u64..=80)
            .prop_map(|(at, t)| Disturbance::Reconnect { at_ms: at * 100, gap_ms: t * 100 }),
        20 => (pour(), 3u8..=30, 3u64..=20).prop_map(|(at_ms, g, t)| Disturbance::Touch {
            at_ms,
            grams: f32::from(g),
            ms: t * 100,
        }),
        8 => ((0..=tare_latency_ms / 100), 3u8..=30, 2u64..=20).prop_map(move |(at, g, t)| {
            let at_ms = at * 100;
            Disturbance::TouchThroughTare {
                at_ms,
                grams: f32::from(g),
                ms: tare_latency_ms - at_ms + t * 100,
            }
        }),
        10 => ((0u64..=(flow + 3_000) / 100), 80u16..=400)
            .prop_map(|(at, g)| Disturbance::LateCup { at_ms: at * 100, grams: f32::from(g) }),
        3 => (pour(), 5u8..=250).prop_map(|(at_ms, g)| Disturbance::LoadLeftOn { at_ms, grams: f32::from(g) }),
        4 => pour().prop_map(|at_ms| Disturbance::UserTare { at_ms }),
        6 => (20u64..=30, 0u64..=150)
            .prop_map(|(s, z)| Disturbance::BookooTare { swing_ms: s * 100, zero_ms: z * 100 }),
        3 => ((0u64..=(flow + 35_000) / 100), 100u16..=2_000)
            .prop_map(|(at, g)| Disturbance::Garbage { at_ms: at * 100, grams: f32::from(g) }),
        1 => (pour(), 10u64..=60).prop_map(|(at_ms, t)| Disturbance::PowerCycle { at_ms, ms: t * 100 }),
        2 => (0u64..=(flow + 20_000) / 100).prop_map(|t| Disturbance::SilentAtConnect { until_ms: t * 100 }),
        2 => Just(Disturbance::LostTare),
        2 => (10u64..=30).prop_map(|t| Disturbance::SlowTare { ms: t * 100 }),
    ]
}

/// The scale's pace for a whole case (§5.1): 10 Hz, 5 Hz, 2 Hz, or 10 Hz
/// delivered in 5-reading bursts every 500 ms; each but the bursts with up
/// to 40 ms of delivery jitter half the time, ±20 ms around its mean.
fn realistic_pace() -> impl Strategy<Value = ScalePace> {
    let jitter = || prop_oneof![Just(0u64), Just(40u64)];
    prop_oneof![
        12 => jitter().prop_map(|jitter_ms| ScalePace { every_ms: 100, burst_ms: 0, jitter_ms }),
        5 => jitter().prop_map(|jitter_ms| ScalePace { every_ms: 200, burst_ms: 0, jitter_ms }),
        2 => jitter().prop_map(|jitter_ms| ScalePace { every_ms: 500, burst_ms: 0, jitter_ms }),
        1 => Just(ScalePace { every_ms: 100, burst_ms: 500, jitter_ms: 0 }),
    ]
}

fn pace_name(pace: ScalePace) -> &'static str {
    match (pace.every_ms, pace.burst_ms) {
        (_, b) if b > 0 => "burst",
        (100, _) => "10 Hz",
        (200, _) => "5 Hz",
        _ => "2 Hz",
    }
}

/// What a user does during a shot, or between shots, that isn't a scale
/// disturbance: settings, a stop, another mode, and the DE1 link's faults.
fn during_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => user_op().prop_map(|op| match op {
            // No new espresso mid-shot: a press there is another mode's.
            Op::GroupHead(MachineState::Espresso) => Op::GroupHead(MachineState::HotWater),
            Op::AppStart { .. } => Op::UserStop,
            op => op,
        }),
        2 => de1_fault_op(),
    ]
}

/// The DE1 link's faults, as [`fault_op`] draws them, with no scale in them.
fn de1_fault_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        1 => (1u32..4).prop_map(Op::LoseWrites),
        1 => (1u32..3).prop_map(Op::DuplicateWrites),
        1 => (1u32..3).prop_map(Op::LoseStates),
        1 => (1u64..120).prop_map(|t| Op::MuteSamples { ms: t * 100 }),
        1 => prop_oneof![
            Just(Op::HangWrite),
            Just(Op::ReorderWrites),
            (1u64..30).prop_map(|t| Op::DelayWrite { ms: t * 100 }),
        ],
        1 => (1u64..300).prop_map(|t| Op::LinkDown { ms: t * 100 }),
    ]
}

/// One espresso shot of a realistic case.
#[derive(Debug, Clone)]
struct RealShot {
    /// What starts it: a group-head press or an app start.
    start: Op,
    /// Its one scale disturbance, or none (about half the shots).
    disturbance: Option<Disturbance>,
    /// Other things that happen during it, at offsets from its start, ms.
    during: Vec<(u64, Op)>,
}

/// A realistic case: [`Case`]'s fixed setup, the scale's pace, then shots,
/// each after some ordinary use (no scale faults in it; a clean espresso
/// may start there too).
#[derive(Debug, Clone)]
struct RealCase {
    setup: Case,
    pace: ScalePace,
    jitter_seed: u64,
    /// The machine's puck retention beyond 0.95 × the dose, g: the puck
    /// holds that much of each espresso's water (Decenza's model).
    retention_g: f32,
    /// The dose really in the basket, g: what the puck holds water for,
    /// whatever dose the user typed or left at the profile's 18 g.
    dose_g: f32,
    shots: Vec<(Vec<Op>, RealShot)>,
}

fn real_shot(heating_ms: u64, tare_latency_ms: u64) -> impl Strategy<Value = RealShot> {
    (
        prop_oneof![
            3 => Just(Op::GroupHead(MachineState::Espresso)),
            1 => prop_oneof![Just(18.0f32), Just(36.0f32)].prop_map(|yield_g| Op::AppStart { yield_g }),
        ],
        prop_oneof![1 => Just(None), 1 => disturbance(heating_ms, tare_latency_ms).prop_map(Some)],
        prop_oneof![
            2 => Just(vec![]),
            1 => prop::collection::vec(((0u64..=600).prop_map(|t| t * 100), during_op()), 1..4),
        ],
    )
        .prop_map(|(start, disturbance, during)| RealShot { start, disturbance, during })
}

/// The realistic case without a dose scale; [`realistic_case_with_dose`]
/// adds one, which the enforced property draws (#773).
fn realistic_case() -> impl Strategy<Value = RealCase> {
    (
        params(),
        prop_oneof![Just(0.0f32), Just(50.0f32)],
        prop_oneof![Just(5_000u64), Just(10_000u64)],
        prop_oneof![9 => Just(false), 1 => Just(true)],
        any::<bool>(),
        (
            prop_oneof![4 => Just(false), 1 => Just(true)],
            prop_oneof![3 => Just(1_000u64), 1 => Just(6_000u64)],
        ),
        (
            prop_oneof![
                4 => Just(None),
                1 => prop_oneof![Just(10.0f32), Just(30.0), Just(200.0)].prop_map(Some),
            ],
            // A tare lands in 50 to 500 ms, and up to a second at times.
            prop_oneof![3 => (1u64..=5).prop_map(|t| t * 100), 1 => (6u64..=10).prop_map(|t| t * 100)],
        ),
        ghc_info(),
        (
            ledger_strategy(),
            prop_oneof![
                3 => Just(None),
                1 => (any::<prop::sample::Index>(), any::<bool>()).prop_map(Some),
            ],
            // Unused since the puck holds its own retention, and kept so the
            // committed seeds still make their cases.
            prop_oneof![Just(0.0f32), Just(22.0f32)],
        ),
        (realistic_pace(), any::<u64>()),
    )
        .prop_flat_map(
            |(
                params,
                headspace_ml,
                lane_timeout_ms,
                read_only,
                pre_flush,
                (unknown_pour, heating_ms),
                (untared_cup_g, tare_latency_ms),
                ghc_info,
                (ledger, estimate_stop, _),
                (pace, jitter_seed),
            )| {
                let between = prop::collection::vec(
                    prop_oneof![
                        3 => (1u64..300).prop_map(|t| Op::Advance { ms: t * 100 }),
                        2 => user_op(),
                        1 => de1_fault_op(),
                    ],
                    0..12,
                );
                let shots = prop::collection::vec(
                    (between, real_shot(heating_ms, tare_latency_ms)),
                    1..4,
                );
                // Drawn after the shots, so the committed seeds still make
                // their cases.
                let puck = (
                    // A machine's puck retention past 0.95 × the dose, 2 to
                    // 10 g around Decenza's 6 g: the shower screen and the
                    // basket are never dry.
                    (4u8..=20).prop_map(|h| f32::from(h) / 2.0),
                    // The dose in the basket, 14 to 22 g, and how far a dose
                    // the user types is off it.
                    (28u8..=44).prop_map(|h| f32::from(h) / 2.0),
                    (-2i8..=2).prop_map(|e| f32::from(e) / 2.0),
                );
                (shots, puck).prop_map(move |(mut shots, (retention_g, dose_g, dose_error_g))| {
                    let mut ops = Vec::new();
                    // A dose the user types is the one in the basket, give or
                    // take a gram.
                    let typed = move |op: &mut Op| {
                        if let Op::SetDose(Some(g)) = op
                            && *g > 0.0
                        {
                            *g = dose_g + dose_error_g;
                        }
                    };
                    for (between, shot) in &mut shots {
                        between.iter_mut().for_each(typed);
                        shot.during.iter_mut().for_each(|(_, op)| typed(op));
                    }
                    // The flow-estimate stop (#588, #675): on with the scale
                    // gone for the whole case, and no headspace past the
                    // puck's, or turned on at a point.
                    let headspace_ml = match estimate_stop {
                        Some((_, false)) => {
                            ops.extend([Op::FlowEstimateStop(true), Op::ScaleDisconnect]);
                            0.0
                        }
                        Some((_, true)) if headspace_ml <= ESTIMATE_HEADSPACE_MAX_ML => {
                            ops.push(Op::FlowEstimateStop(true));
                            headspace_ml
                        }
                        _ => headspace_ml,
                    };
                    RealCase {
                        setup: Case {
                            params: De1Params {
                                unknown_pour,
                                heating_ms,
                                ..params
                            },
                            headspace_ml,
                            lane_timeout_ms,
                            read_only,
                            pre_flush,
                            pace: None,
                            untared_cup_g,
                            tare_latency_ms,
                            ghc_info,
                            ledger: ledger.clone(),
                            ops,
                        },
                        pace,
                        jitter_seed,
                        retention_g,
                        dose_g,
                        shots,
                    }
                })
            },
        )
}

/// A realistic case's ops, and each shot's window: the op indices it runs
/// between.
fn realistic_ops(case: &RealCase) -> (Vec<Op>, Vec<(usize, usize)>) {
    let mut ops = case.setup.ops.clone();
    let mut windows = Vec::new();
    for (between, shot) in &case.shots {
        ops.extend(between.iter().cloned());
        let (before, during, after) = shot
            .disturbance
            .map(|d| d.ops(case.setup.tare_latency_ms))
            .unwrap_or_default();
        let start = ops.len();
        ops.extend(before);
        ops.push(shot.start.clone());
        let mut timeline: Vec<(u64, Op)> = during;
        timeline.extend(shot.during.iter().cloned());
        timeline.sort_by_key(|(at, _)| *at);
        let mut now = 0;
        for (at, op) in timeline {
            let at = at.min(SHOT_WINDOW_MS);
            if at > now {
                ops.push(Op::Advance { ms: at - now });
                now = at;
            }
            ops.push(op);
        }
        ops.push(Op::Advance {
            ms: SHOT_WINDOW_MS - now,
        });
        ops.push(Op::ScaleHeal);
        ops.extend(after);
        windows.push((start, ops.len()));
    }
    (ops, windows)
}

/// A shot's window in simulated time, ms: from its start to the user
/// putting the scale right after it.
struct Window {
    from_ms: u64,
    to_ms: u64,
}

/// A qualifying ledger of 20 of this machine's weighed shots at `dose_g`, as
/// a user with a scale has, each keeping `shift_ml` less than the shot will.
fn machine_ledger(dose_g: f32, shift_ml: f32) -> Vec<LedgerSpec> {
    (0..20_u16)
        .map(|i| {
            let settled_g = 30.0 + f32::from(i % 16);
            LedgerSpec {
                profile_b: false,
                c_shot: 1.0,
                v_ml: settled_g + [0.4_f32, -0.6, 1.1, -1.3, 0.0][usize::from(i % 5)] - shift_ml,
                settled_g,
                dose_g,
                machine: true,
            }
        })
        .collect()
}

/// The ledger a realistic case's machine starts with, if any rows.
/// `REAL_LEDGER=machine` (the reports only) gives every case
/// [`machine_ledger`], to measure what the blind water leg (#753) does with
/// one; `REAL_LEDGER_SHIFT` shifts it (the stress report).
fn realistic_ledger(case: &RealCase) -> Option<de1_domain::flow_calibration::FlowCalibrationState> {
    let setup = &case.setup;
    let machine;
    // A case already given a machine ledger (the no-water-leg rerun's, at
    // the dose it tries) keeps it.
    let given = setup.ledger.len() == 20
        && setup
            .ledger
            .iter()
            .all(|r| r.machine && !r.profile_b && r.c_shot == 1.0);
    let rows = if std::env::var("REAL_LEDGER").as_deref() == Ok("machine") && !given {
        let shift = std::env::var("REAL_LEDGER_SHIFT")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(0.0);
        // At the dose the case's shots lock, or the dose guard turns the bound
        // off: the last one typed, or weighed inside the dose range, else the
        // profile's 18 g.
        machine = machine_ledger(last_dose(case), shift);
        &machine
    } else {
        &setup.ledger
    };
    // A weighed espresso on this machine kept its puck's water out of the
    // cup, or the headspace where that held more ([`World::set_puck_retention`]).
    let kept_ml = setup
        .headspace_ml
        .max(0.95 * case.dose_g + case.retention_g);
    (!rows.is_empty()).then(|| ledger_state(rows, kept_ml))
}

fn run_realistic(case: &RealCase) -> (World, Vec<Window>) {
    let setup = &case.setup;
    let ledger = realistic_ledger(case).map(|state| state.to_json());
    let mut world = World::new_seeded(
        setup.params,
        setup.headspace_ml,
        setup.lane_timeout_ms,
        setup.read_only,
        setup.pre_flush,
        setup.ghc_info,
        ledger.as_deref(),
    );
    world.set_strict();
    world.set_tare_latency(setup.tare_latency_ms);
    world.set_scale_pace(case.pace, case.jitter_seed);
    world.set_puck_retention(
        case.retention_g,
        case.dose_g,
        case.jitter_seed.rotate_left(17),
    );
    if let Some(grams) = setup.untared_cup_g {
        world.set_untared_cup(grams);
    }
    let (ops, marks) = realistic_ops(case);
    let mut windows = Vec::new();
    let mut marks = marks.into_iter().peekable();
    let mut from_ms = 0;
    for (i, op) in ops.iter().enumerate() {
        if marks.peek().is_some_and(|(from, _)| *from == i) {
            from_ms = world.now_ms();
        }
        world.apply(op);
        if marks.next_if(|(_, to)| *to == i + 1).is_some() {
            windows.push(Window {
                from_ms,
                to_ms: world.now_ms(),
            });
        }
    }
    world.apply(&Op::Advance { ms: 90_000 });
    (world, windows)
}

/// An enforced violation of a realistic run, and what's to blame for it.
struct Blame {
    violation: de1_model::Violation,
    /// `"kind @ pace"`, or `"clean @ pace"`.
    shape: String,
}

/// Each enforced violation of a realistic run with the shape to blame: the
/// disturbance whose removal clears it from its shot. Its own shot's first;
/// then an earlier shot's, latest first, whose effect carried over (the shape
/// then reads "kind, a shot before"). If none clears it, a clean shot's, so a
/// failure no disturbance causes is never excused by the known list.
fn blamed(case: &RealCase) -> Vec<Blame> {
    let (world, windows) = run_realistic(case);
    // Per (window, shot whose disturbance is removed): the window's
    // invariants still broken.
    let mut without: std::collections::HashMap<(usize, usize), Vec<Invariant>> =
        std::collections::HashMap::new();
    let pace = pace_name(case.pace);
    world
        .violations
        .iter()
        .filter(|v| v.invariant.status() == Status::Enforced)
        .map(|v| {
            let clean = Blame {
                violation: v.clone(),
                shape: format!("clean @ {pace}"),
            };
            let Some(k) = windows
                .iter()
                .position(|w| (w.from_ms..w.to_ms).contains(&v.at_ms))
            else {
                return clean;
            };
            for j in (0..=k).rev() {
                let Some(d) = case.shots[j].1.disturbance else {
                    continue;
                };
                let rest = without.entry((k, j)).or_insert_with(|| {
                    let mut quiet = case.clone();
                    quiet.shots[j].1.disturbance = None;
                    let (world, windows) = run_realistic(&quiet);
                    let w = &windows[k];
                    world
                        .violations
                        .into_iter()
                        .filter(|v| (w.from_ms..w.to_ms).contains(&v.at_ms))
                        .map(|v| v.invariant)
                        .collect()
                });
                if !rest.contains(&v.invariant) {
                    let kind = if j == k {
                        d.kind_at(case.pace, Some(windows[j].from_ms)).to_string()
                    } else {
                        format!(
                            "{}, a shot before",
                            d.kind_at(case.pace, Some(windows[j].from_ms))
                        )
                    };
                    return Blame {
                        violation: v.clone(),
                        shape: format!("{kind} @ {pace}"),
                    };
                }
            }
            // Two disturbances that each break it: with all of them up to
            // this shot removed it holds, and the shot's own (else the
            // latest before it) takes the blame.
            let rest = without.entry((k, usize::MAX)).or_insert_with(|| {
                let mut quiet = case.clone();
                for (_, shot) in quiet.shots.iter_mut().take(k + 1) {
                    shot.disturbance = None;
                }
                let (world, windows) = run_realistic(&quiet);
                let w = &windows[k];
                world
                    .violations
                    .into_iter()
                    .filter(|v| (w.from_ms..w.to_ms).contains(&v.at_ms))
                    .map(|v| v.invariant)
                    .collect()
            });
            if rest.contains(&v.invariant) {
                return clean;
            }
            let kind = match case.shots[k].1.disturbance {
                Some(d) => d.kind_at(case.pace, Some(windows[k].from_ms)).to_string(),
                None => (0..k)
                    .rev()
                    .find_map(|j| case.shots[j].1.disturbance.map(|d| (j, d)))
                    .map_or(String::new(), |(j, d)| {
                        format!(
                            "{}, a shot before",
                            d.kind_at(case.pace, Some(windows[j].from_ms))
                        )
                    }),
            };
            Blame {
                violation: v.clone(),
                shape: format!("{kind} @ {pace}"),
            }
        })
        .collect()
}

/// Single-fault shapes main fails today, by invariant: the realistic
/// model's known failures until the stop logic's simplification (DECISIONS
/// X13, step 2) fixes them, one issue each. The enforced property excuses a
/// violation only on its listed shape and only where the shot's disturbance
/// causes it ([`blamed`]); `report_realistic_failures` counts each, and
/// `REAL_SHRINK=1` shrinks an example of each. `known_failures_stay_under_
/// their_ceilings` holds each entry's count on the committed sample to its
/// recorded ceiling, so a listed shape that gets worse fails too.
///
/// A realistic case worth keeping is pinned by hand as a [`RealCase`], not
/// as a seed in `model.proptest-regressions`: a seed replays only while
/// [`realistic_case`] draws the same cases, and any change to the generator
/// turns it into another case (#784 did, to all three committed then).
struct Known {
    invariant: Invariant,
    /// `"kind @ pace"`: the pace may be `any`, and the kind `*` for any
    /// disturbance. A clean shot only with a [`Cause`] other than the
    /// disturbance.
    shape: &'static str,
    /// What must cause it for the entry to excuse it.
    cause: Cause,
    /// The most cases breaking it on the committed sample
    /// (`known_failures_stay_under_their_ceilings`).
    ceiling: u32,
}

/// What a known failure must be caused by, checked by removing it and
/// running again: without it, the violation must be gone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    /// The shot's scale disturbance ([`blamed`] already checks this).
    Disturbance,
    /// The disturbance together with lost state reports anywhere before it:
    /// without the lost reports, it holds.
    LostStates,
    /// A blind shot (#753 step 2) with no water leg: its ledger gives no blind
    /// bound for the dose the core knows, or the core has no flow estimate to
    /// count the water (no dose, a profile that isn't an espresso's). The
    /// backstop ends it, the owner-accepted cost (X29). With a qualifying
    /// ledger of this machine's weighed shots instead, the water leg ends it
    /// and it holds, unless there's no estimate for one to count.
    NoWaterLeg,
}

const fn known(invariant: Invariant, shape: &'static str, ceiling: u32) -> Known {
    Known {
        invariant,
        shape,
        cause: Cause::Disturbance,
        ceiling,
    }
}

const KNOWN_FAILURES: &[Known] = &[
    // Early, at burst pace only: the Bookoo's truth after its zeros. Not the
    // backlog's flow, which the flow estimator's same-reading rule fixed
    // (#763's burst rows): this fails as often with the rule as without, and
    // goes with the truth-return work.
    known(Invariant::I13, "Bookoo tare episode @ burst", 0),
    // Early, rarely, and only with two faults (a documented limit): a touch
    // on a shot whose pre-flow state reports were lost. Its shot-start tare
    // goes out at first flow, the touch lands before the weight is trusted,
    // and the scale estimate that takes over counts water that hasn't
    // reached the cup (the committed sample's 16,191st, at burst pace; on
    // main too). Excused only
    // where removing the lost reports clears it: a touch alone must hold.
    Known {
        invariant: Invariant::I13,
        shape: "touch mid-pour @ any",
        cause: Cause::LostStates,
        ceiling: 0,
    },
    // Early: §3.5's limit, a load under 10 g set down on a 2 Hz scale is
    // inside its step band (3 g + 12 g/s × 0.5 s) and reads as coffee (#770,
    // closed as a documented limit). Too rare at the catalog's rates to show
    // in the committed sample; a grid of live loads and touches before and
    // after the gate (8,184 shapes) found 258 early stops, nearly all 6 to
    // 9 g at 2 Hz.
    known(Invariant::I13, "load left on (in-band) @ 2 Hz", 0),
    known(Invariant::I13, "load left on (in-band) @ 5 Hz", 0),
    // Early: the same limit for a live touch inside the band, a 5 g touch at
    // 5 Hz (band 5.4 g) reading as coffee, stopping at a true 28 to 30 g of
    // 36 (CP's and review-stop2's runs; main too). The shape names a touch
    // in-band only when its weight is at or under its pace's band, so a
    // heavier touch must still hold.
    known(Invariant::I13, "touch mid-pour (in-band) @ 2 Hz", 0),
    known(Invariant::I13, "touch mid-pour (in-band) @ 5 Hz", 0),
    // The same at burst pace, whose readings land 500 ms apart: its band is
    // 2 Hz's (9.5 g), and an 8 g load reads as coffee (the committed
    // sample's 7,299th, pinned by hand).
    known(Invariant::I13, "load left on (in-band) @ burst", 0),
    // Late, on purpose: an anomaly before the gate made the shot blind
    // (#753 step 2), and with no water leg (no ledger to bound the water, or
    // no estimate to count it) the backstop ends it (X29's cost). Excused
    // only where a qualifying ledger clears it, or there's no estimate;
    // first, so the shapes below count only the rest. 38 since a stall that
    // outlasts a tare's wait is blind too (#802): one more sample case ends
    // on the backstop.
    Known {
        invariant: Invariant::I13Late,
        shape: "* @ any",
        cause: Cause::NoWaterLeg,
        ceiling: 38,
    },
    // Late. The disturbance takes the weight stop for the rest of the shot,
    // though the scale reads the truth again, and the shot runs on to the
    // blind water leg (#753), which lands past the target by its margin, or
    // to the volume backstop. #780 and #753 step 1 each passed alone;
    // together one sample case (2 Hz, a 9.7 s zero) passes target + 6 g with
    // no stop yet. (#795 had it at 3 while #762's too-slow latch held the
    // refusal through a Bookoo episode's return; #793's slow-then-recovered
    // rule lifts it there.)
    known(Invariant::I13Late, "Bookoo tare episode @ any", 1),
    known(Invariant::I13Late, "garbage packet @ any", 0),
    known(Invariant::I13Late, "late cup @ any", 0),
    known(Invariant::I13Late, "long stall @ burst", 0),
    // The burst-gap defect again, run late (#781 fixes the burst).
    known(Invariant::I13Late, "short stall @ burst", 0),
    known(Invariant::I13Late, "reconnect @ any", 0),
    known(Invariant::I13Late, "slow tare @ any", 0),
    known(Invariant::I13Late, "touch mid-pour @ any", 6),
    known(Invariant::I13Late, "touch mid-pour (in-band) @ any", 0),
    known(Invariant::I13Late, "touch through the tare @ any", 0),
    // Not a row: a slow, late or lost tare, landing from either side of 0,
    // then a stall, then a load set down in it, inside the step band, is
    // three faults, the §3.5 limit for a load inside the band and
    // stress-only (X13; #780's review measured 303, and 288 more from below
    // 0, such early stops that main reached the backstop on only by
    // accident). #753 step 2 makes a stall before the gate blind, so they
    // end late then. Likewise a Bookoo tare episode with a load set down in
    // its zero phase, two faults: its readings 2 s apart widen the band to
    // about 27 g, so at 5 Hz an 8 g load at 5 s stops at a true 27.0 g of 36,
    // and a 14 g load at 6 s at 21.0 (review-stop2, after #780).
    // Not a row, not an early stop: the preheat re-tare's command churn
    // (X31, accepted with no backoff). At the landing band's 0.3 g a scale
    // resting at 0.25–0.3 g with jitter re-tares every second (16 to 18 in
    // 20 s); on the noisy scale (`SimScale::set_noise`) about a third of shots
    // with nothing set down send 2 to 6 tares; a slow scale over 0.3 g
    // re-tares every 1.6 s (`report_preheat_grid` counts them).
    // Late, on I22's honest session: a tare landing seconds into the flow;
    // and a 2 Hz scale lost for good after the gate, where the estimate
    // doesn't take over (`a_2_hz_scale_lost_for_good_is_the_known_i22_limit`,
    // with puck retention off as when it was found; with a puck the generator
    // draws today, that case no longer shows).
    known(Invariant::I22, "slow tare @ any", 0),
    known(Invariant::I22, "stall for good @ 2 Hz", 0),
];

/// The listed entry that excuses `blame`, if one does.
fn known_failure(blame: &Blame, case: &RealCase) -> Option<&'static Known> {
    let (kind, pace) = blame.shape.split_once(" @ ")?;
    KNOWN_FAILURES.iter().find(|entry| {
        let (k, p) = entry.shape.split_once(" @ ").expect("kind @ pace");
        let shape = if kind == "clean" {
            // A clean shot is excused only for a cause other than a
            // disturbance.
            k == "clean" && entry.cause != Cause::Disturbance
        } else {
            k == "*" || k == kind
        };
        entry.invariant == blame.violation.invariant
            && shape
            && (p == "any" || p == pace)
            && caused_by(entry.cause, blame, case)
    })
}

/// The last dose the case types, or weighs inside the model's dose range
/// (12 to 30 g), else the profile's 18 g.
fn last_dose(case: &RealCase) -> f32 {
    let ops = case.setup.ops.iter().chain(
        case.shots
            .iter()
            .flat_map(|(between, run)| between.iter().chain(run.during.iter().map(|(_, op)| op))),
    );
    ops.fold(18.0, |dose, op| match op {
        Op::SetDose(Some(g)) if *g > 0.0 => *g,
        Op::DoseWeigh { grams } if (12.0..=30.0).contains(grams) => *grams,
        _ => dose,
    })
}

/// Every dose a shot of the case could lock: the profile's 18 g, each one
/// typed, and each one weighed on the dose scale (#664).
fn case_doses(case: &RealCase) -> Vec<f32> {
    let mut doses = vec![18.0];
    let ops = case.setup.ops.iter().chain(
        case.shots
            .iter()
            .flat_map(|(between, run)| between.iter().chain(run.during.iter().map(|(_, op)| op))),
    );
    for op in ops {
        let g = match op {
            Op::SetDose(Some(g)) | Op::DoseWeigh { grams: g } => *g,
            _ => continue,
        };
        if g > 0.0 && !doses.contains(&g) {
            doses.push(g);
        }
    }
    doses
}

/// Whether `cause` causes `blame`: with it removed from the case, the same
/// invariant isn't broken within 5 s of it.
fn caused_by(cause: Cause, blame: &Blame, case: &RealCase) -> bool {
    match cause {
        Cause::Disturbance => true,
        Cause::LostStates => {
            let lost = |op: &Op| matches!(op, Op::LoseStates(_));
            let mut quiet = case.clone();
            let mut removed = false;
            for (between, shot) in &mut quiet.shots {
                let before = between.len() + shot.during.len();
                between.retain(|op| !lost(op));
                shot.during.retain(|(_, op)| !lost(op));
                removed |= between.len() + shot.during.len() < before;
            }
            removed && cleared(&quiet, blame)
        }
        Cause::NoWaterLeg => {
            let world = run_realistic(case).0;
            let at = blame.violation.at_ms;
            // Blind before the gate (or within the 2 s the core's gate can lag
            // the oracle's): after it the estimate owns the stop.
            if !world.late_blind_due.contains(&at) {
                return false;
            }
            // No flow estimate: no water leg can stand.
            if world.late_without_water.contains(&at) {
                return true;
            }
            // With a qualifying ledger of this machine's shots, the water leg
            // ends it within I13-late's margin. At the dose that shot locked,
            // which the oracle doesn't re-derive (a cup's typed dose can end
            // with a kept shot, #659): any the case could have.
            case_doses(case).into_iter().any(|dose_g| {
                let mut quiet = case.clone();
                quiet.setup.ledger = machine_ledger(dose_g, 0.0);
                cleared(&quiet, blame)
            })
        }
    }
}

/// Whether `quiet` runs without `blame`'s invariant broken within 5 s of it.
fn cleared(quiet: &RealCase, blame: &Blame) -> bool {
    let at = blame.violation.at_ms;
    !run_realistic(quiet)
        .0
        .violations
        .iter()
        .any(|v| v.invariant == blame.violation.invariant && v.at_ms.abs_diff(at) <= 5_000)
}

/// The enforced violations of a realistic run that aren't listed as known.
fn unlisted(case: &RealCase) -> Vec<String> {
    blamed(case)
        .into_iter()
        .filter(|blame| known_failure(blame, case).is_none())
        .map(|blame| format!("{} [{}]", blame.violation, blame.shape))
        .collect()
}

proptest! {
    /// Every enforced invariant, on every step, on the realistic model: at
    /// most one scale disturbance per espresso shot. A panic in the core
    /// fails this too, which is I12's first half.
    #[test]
    fn enforced_invariants_hold(case in realistic_case_with_dose()) {
        let broken = unlisted(&case);
        prop_assert!(broken.is_empty(), "{broken:#?}");
    }

    /// The multi-fault generator, enforced for what doesn't weigh: the
    /// session, stop and write invariants hold however many faults stack.
    /// I13, I13-late and I22 are the realistic model's, and the stress
    /// report counts them here.
    #[test]
    fn multi_fault_cases_keep_the_non_weight_invariants(case in case()) {
        let world = run(&case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .filter(|v| !WEIGHT_INVARIANTS.contains(&v.invariant))
            .map(ToString::to_string)
            .collect();
        prop_assert!(broken.is_empty(), "{broken:#?}");
    }
}

/// What the multi-fault property leaves to the realistic model and the
/// stress report.
const WEIGHT_INVARIANTS: [Invariant; 3] = [Invariant::I13, Invariant::I13Late, Invariant::I22];

/// The cases each known failure breaks on the committed sample, which its
/// ceiling bounds: a listed shape may get better, never worse.
#[test]
fn known_failures_stay_under_their_ceilings() {
    let mut counts = vec![0u32; KNOWN_FAILURES.len()];
    for tree in sample_real_trees(CEILING_CASES) {
        let case = tree.current();
        let mut seen = std::collections::HashSet::new();
        for blame in blamed(&case) {
            if let Some(entry) = known_failure(&blame, &case) {
                let i = KNOWN_FAILURES
                    .iter()
                    .position(|k| std::ptr::eq(k, entry))
                    .expect("an entry");
                if seen.insert(i) {
                    counts[i] += 1;
                }
            }
        }
    }
    let over: Vec<String> = KNOWN_FAILURES
        .iter()
        .zip(&counts)
        .filter(|(k, n)| **n > k.ceiling)
        .map(|(k, n)| format!("{:?} {}: {n} > {}", k.invariant, k.shape, k.ceiling))
        .collect();
    println!("{counts:?}");
    assert!(over.is_empty(), "{over:#?}");
}

/// The committed sample [`known_failures_stay_under_their_ceilings`] counts.
const CEILING_CASES: u32 = 500;

/// `count` realistic cases' value trees from a fixed seed, to run and shrink.
fn sample_real_trees(count: u32) -> Vec<<BoxedStrategy<RealCase> as Strategy>::Tree> {
    // `REAL_SEED` (a byte) for another sample than the committed one.
    let seed = std::env::var("REAL_SEED")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(11u8);
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[seed; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    let strategy = realistic_case().boxed();
    (0..count)
        .map(|_| strategy.new_tree(&mut runner).expect("a case"))
        .collect()
}

/// Whether `case` breaks `invariant` on a shot of `kind` (any pace).
fn fails_as(case: &RealCase, invariant: Invariant, shape: &str) -> bool {
    blamed(case)
        .iter()
        .any(|b| b.violation.invariant == invariant && b.shape == shape)
}

/// The simplest case the tree shrinks to that still breaks `invariant` on a
/// shot of `shape`.
fn shrink_to(
    mut tree: <BoxedStrategy<RealCase> as Strategy>::Tree,
    invariant: Invariant,
    shape: &str,
) -> RealCase {
    let mut best = tree.current();
    // Bounded: a long case runs in tens of milliseconds.
    for _ in 0..400 {
        if fails_as(&tree.current(), invariant, shape) {
            best = tree.current();
            if !tree.simplify() {
                break;
            }
        } else if !tree.complicate() {
            break;
        }
    }
    best
}

/// What the realistic model's single-fault shots break, by invariant and
/// shape, with a count and a shrunk example each: `REAL_CASES` cases (5,000
/// if unset) from a fixed seed. Run with `--ignored --nocapture`; its output
/// is the known-failure list's evidence.
#[test]
#[ignore = "a report, not a gate"]
fn report_realistic_failures() {
    use std::collections::{BTreeMap, HashSet};
    let count = std::env::var("REAL_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(5_000);
    // (invariant, kind) -> pace -> cases; and the first case of each, with
    // its shape.
    let mut hits: BTreeMap<(String, String), BTreeMap<String, u32>> = BTreeMap::new();
    let mut first: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();
    let mut shots: BTreeMap<String, u32> = BTreeMap::new();
    let mut trees: Vec<_> = sample_real_trees(count).into_iter().map(Some).collect();
    for (i, tree) in trees.iter().enumerate() {
        let case = tree.as_ref().expect("a tree").current();
        let (_, windows) = run_realistic(&case);
        for (j, (_, shot)) in case.shots.iter().enumerate() {
            let shape = format!(
                "{} @ {}",
                shot.disturbance
                    .map_or("clean", |d| d.kind_at(case.pace, Some(windows[j].from_ms))),
                pace_name(case.pace)
            );
            *shots.entry(shape).or_default() += 1;
        }
        let mut seen = HashSet::new();
        for Blame {
            violation: v,
            shape,
            ..
        } in blamed(&case)
        {
            if !seen.insert((v.invariant, shape.clone())) {
                continue;
            }
            let (kind, pace) = shape.split_once(" @ ").expect("kind @ pace");
            let key = (format!("{:?}", v.invariant), kind.to_string());
            *hits
                .entry(key.clone())
                .or_default()
                .entry(pace.to_string())
                .or_default() += 1;
            first.entry(key).or_insert((i, shape.clone()));
        }
    }
    println!("{count} cases. Shots per shape:");
    for (shape, n) in &shots {
        println!("  {shape}: {n}");
    }
    println!("Failures, by invariant and shape: cases failing / shots of that shape, per pace");
    for (key, paces) in &hits {
        let (invariant, kind) = key;
        let listed = paces
            .iter()
            .map(|(pace, n)| {
                let of = shots.get(&format!("{kind} @ {pace}")).copied().unwrap_or(0);
                format!("{pace} {n}/{of}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        println!("{invariant} | {kind} | {listed}");
        let (i, shape) = &first[key];
        if std::env::var_os("REAL_SHRINK").is_some()
            && let Some(tree) = trees[*i].take()
        {
            let inv = Invariant::ALL
                .into_iter()
                .find(|x| format!("{x:?}") == *invariant)
                .expect("an invariant");
            let case = shrink_to(tree, inv, shape);
            let v = blamed(&case)
                .into_iter()
                .find(|b| b.violation.invariant == inv && b.shape == *shape)
                .map(|b| b.violation.to_string())
                .unwrap_or_default();
            println!("    e.g. {v}\n    {}", brief(&case));
        }
    }
}

/// Where blind espresso shots stop (#753), and no-scale ones (#778): every
/// judged blind volume stop's and no-scale stop's pour into the cup since
/// its session opened, less its target, as median, 95th percentile and buckets,
/// over `REAL_CASES` cases (5,000 if unset), apart for pours the core heard
/// whole and the rest (a DE1 reset or outage mid-pour, or a shot that began
/// unseen, where it counts from a full puck and lands late by what the puck
/// holds). `REAL_LEDGER=machine` gives every case a qualifying ledger. Run
/// with `--ignored --nocapture`.
#[test]
#[ignore = "a report, not a gate"]
fn report_blind_stops() {
    let count = std::env::var("REAL_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(5_000);
    let mut groups: [(&str, Vec<f32>); 4] = [
        ("blind, whole pour heard", Vec::new()),
        ("blind, part of the pour heard", Vec::new()),
        ("no scale, whole pour heard", Vec::new()),
        ("no scale, part of the pour heard", Vec::new()),
    ];
    for tree in sample_real_trees(count) {
        let (world, _) = run_realistic(&tree.current());
        for (over, heard_whole) in world.blind_overs {
            groups[usize::from(!heard_whole)].1.push(over);
        }
        for (over, heard_whole) in world.no_scale_overs {
            groups[2 + usize::from(!heard_whole)].1.push(over);
        }
    }
    println!("{count} cases");
    for (what, mut over) in groups {
        over.sort_by(f32::total_cmp);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let q = |p: f32| {
            over.get(((over.len().max(1) - 1) as f32 * p).round() as usize)
                .copied()
                .unwrap_or(f32::NAN)
        };
        let bucket = |lo: f32, hi: f32| over.iter().filter(|g| **g >= lo && **g < hi).count();
        println!(
            "{what}: {} stops, grams over target median {:.1}, p95 {:.1}; \
             under -6: {}, -6..6: {}, 6..12: {}, 12..30: {}, 30..: {}",
            over.len(),
            q(0.5),
            q(0.95),
            bucket(f32::NEG_INFINITY, -6.0),
            bucket(-6.0, 6.0),
            bucket(6.0, 12.0),
            bucket(12.0, 30.0),
            bucket(30.0, f32::INFINITY),
        );
    }
}

/// A realistic case in a line: what a reader needs to replay it by hand.
fn brief(case: &RealCase) -> String {
    let setup = &case.setup;
    let shots = case
        .shots
        .iter()
        .map(|(between, shot)| {
            format!(
                "{} ops, then {:?} with {:?}{}",
                between.len(),
                shot.start,
                shot.disturbance,
                if shot.during.is_empty() {
                    String::new()
                } else {
                    format!(", during {:?}", shot.during)
                }
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "{} (jitter {} ms), retention {} g, preheat {} ms, headspace {} ml, tare {} ms, untared cup {:?}, \
         ledger rows {}, setup {:?}; {shots}",
        pace_name(case.pace),
        case.pace.jitter_ms,
        case.retention_g,
        setup.params.heating_ms,
        setup.headspace_ml,
        setup.tare_latency_ms,
        setup.untared_cup_g,
        setup.ledger.len(),
        setup.ops,
    )
}

/// The multi-fault stress run: the generator the property used before the
/// realistic model, which stacks two or three scale disturbances in a shot
/// and paces a scale at a second or slower. It reports and doesn't fail: a
/// counterexample here becomes an issue only when a reviewer can say how it
/// happens (DECISIONS X13). `STRESS_CASES` cases (2,000 if unset), from a
/// fixed seed; run with `--ignored --nocapture`.
#[test]
#[ignore = "a report, not a gate"]
fn stress_report_multi_fault() {
    let count = std::env::var("STRESS_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(2_000);
    let mut by_invariant: std::collections::BTreeMap<String, (u32, Vec<String>)> =
        std::collections::BTreeMap::new();
    for case in sample_cases(count) {
        let world = run(&case);
        let mut seen = std::collections::HashSet::new();
        for v in &world.violations {
            if v.invariant.status() != Status::Enforced || !seen.insert(v.invariant) {
                continue;
            }
            let entry = by_invariant
                .entry(format!("{:?}", v.invariant))
                .or_default();
            entry.0 += 1;
            if entry.1.len() < 3 {
                entry.1.push(format!("{v}\n      {case:?}"));
            }
        }
    }
    println!("{count} multi-fault cases. Cases breaking each invariant:");
    for (invariant, (n, examples)) in &by_invariant {
        println!("{invariant}: {n}");
        for e in examples {
            println!("    {e}");
        }
    }
}

/// The seeds the multi-fault property committed before the realistic model,
/// replayed through its generator and oracle: each was a bug once, and each
/// still holds.
#[test]
fn the_multi_fault_seeds_still_hold() {
    let seeds = include_str!("model-multi-fault.seeds");
    let mut replayed = 0;
    for line in seeds.lines().filter(|l| l.starts_with("cc ")) {
        let hex = &line[3..67];
        let seed: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("hex"))
            .collect();
        let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &seed);
        let mut runner = TestRunner::new_with_rng(Config::default(), rng);
        let case = case().new_tree(&mut runner).expect("a case").current();
        let world = run(&case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        assert!(broken.is_empty(), "seed {hex}: {broken:#?}");
        replayed += 1;
    }
    assert!(replayed >= 30, "replayed {replayed} seeds");
}

/// `count` cases from a fixed seed.
fn sample_cases(count: u32) -> Vec<Case> {
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    let strategy = case();
    (0..count)
        .map(|_| strategy.new_tree(&mut runner).expect("a case").current())
        .collect()
}

/// A fixed-count sweep's size: `full`, or fewer when `SWEEP_CASES` caps it.
/// CI's PR gate caps the sweeps at 2,000 so it stays short; pushes to main and
/// the nightly run the full counts. Each sweep draws from a fixed seed, so a
/// capped run checks the first cases of the full one.
fn sweep_cases(full: u32) -> u32 {
    std::env::var("SWEEP_CASES")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
        .map_or(full, |cap| cap.min(full))
}

/// A model test that never reaches a stop proves nothing, so this pins that
/// the generator gets to everything the invariants watch.
#[test]
fn the_generator_reaches_what_the_invariants_watch() {
    let mut total = de1_model::Coverage::default();
    // The realistic model, and the multi-fault generator for what it doesn't
    // draw: the dose scale (#664), left out of the realistic model while a
    // dose weigh can move a clean shot's ratio target (#773).
    let worlds = sample_real_trees(1_500)
        .into_iter()
        .map(|tree| run_realistic(&tree.current()).0)
        .chain(sample_cases(200).iter().map(run).collect::<Vec<_>>());
    for world in worlds {
        let c = world.coverage;
        total.shots += c.shots;
        total.water += c.water;
        total.steam += c.steam;
        total.stops += c.stops;
        total.weight_stops += c.weight_stops;
        total.estimated_stops += c.estimated_stops;
        total.unseen_loads += c.unseen_loads;
        total.volume_stops += c.volume_stops;
        total.lost_judged += c.lost_judged;
        total.retries += c.retries;
        total.not_honoured += c.not_honoured;
        total.read_states += c.read_states;
        total.skips += c.skips;
        total.unseen += c.unseen;
        total.unknown_flows += c.unknown_flows;
        total.stop_commands += c.stop_commands;
        total.starts_over_a_flow += c.starts_over_a_flow;
        total.tares += c.tares;
        total.stale += c.stale;
        total.dead += c.dead;
        total.drops += c.drops;
        total.starts += c.starts;
        total.started += c.started;
        total.flow_writes += c.flow_writes;
        total.flow_writes_in_shot += c.flow_writes_in_shot;
        total.ratio_weight_stops += c.ratio_weight_stops;
        total.mid_shot_doses += c.mid_shot_doses;
        total.flow_estimate_stops += c.flow_estimate_stops;
        total.dose_captures += c.dose_captures;
        total.held_weighs += c.held_weighs;
        total.weighed_shots += c.weighed_shots;
        total.late_judged += c.late_judged;
        total.unblind_judged += c.unblind_judged;
        total.blind_late_judged += c.blind_late_judged;
        total.bookoo_episodes += c.bookoo_episodes;
        total.garbage_readings += c.garbage_readings;
        total.lost_tares += c.lost_tares;
        total.group_head_arms += c.group_head_arms;
        total.lit_presses += c.lit_presses;
        total.cups_ended += c.cups_ended;
    }
    println!("{total:#?}");
    for (name, count) in [
        ("shots", total.shots),
        ("water", total.water),
        ("steam", total.steam),
        ("stops", total.stops),
        ("weight stops", total.weight_stops),
        ("estimated stops", total.estimated_stops),
        ("volume stops", total.volume_stops),
        ("lost scales judged", total.lost_judged),
        ("retries", total.retries),
        ("not honoured", total.not_honoured),
        ("read states", total.read_states),
        ("skips", total.skips),
        ("unseen", total.unseen),
        ("unknown flows", total.unknown_flows),
        ("stop commands", total.stop_commands),
        ("starts over a flow", total.starts_over_a_flow),
        ("tares", total.tares),
        ("stale", total.stale),
        ("dead", total.dead),
        ("drops", total.drops),
        ("starts", total.starts),
        ("started", total.started),
        ("flow writes", total.flow_writes),
        ("ratio weight stops", total.ratio_weight_stops),
        ("mid-shot doses", total.mid_shot_doses),
        ("flow-estimate stops", total.flow_estimate_stops),
        ("dose captures", total.dose_captures),
        ("held weighs", total.held_weighs),
        ("weighed shots", total.weighed_shots),
        ("shots I13-late judges", total.late_judged),
        ("shots I30 judges", total.unblind_judged),
        ("blind stops I13-late judges", total.blind_late_judged),
        ("Bookoo episodes", total.bookoo_episodes),
        ("garbage readings", total.garbage_readings),
        ("lost tares", total.lost_tares),
        ("group-head arms", total.group_head_arms),
        ("lit presses", total.lit_presses),
        ("cups ended by a kept shot", total.cups_ended),
    ] {
        assert!(count >= 5, "{name} reached only {count} times: {total:#?}");
    }
}

/// The pending invariants: run with `--ignored --nocapture` to see what each
/// still breaks, and move one to `Enforced` once its count is 0.
#[test]
#[ignore = "a report, not a gate: these don't hold yet"]
fn report_pending_invariants() {
    let cases = sample_cases(500);
    let runs: Vec<_> = cases.iter().map(|case| run(case).violations).collect();
    for invariant in Invariant::ALL {
        let hits: Vec<_> = runs
            .iter()
            .filter_map(|v| v.iter().find(|v| v.invariant == invariant))
            .collect();
        let first = hits.first().map(ToString::to_string);
        println!(
            "{invariant:?} {:?}: {}/500 {first:?}",
            invariant.status(),
            hits.len()
        );
    }
}

/// One line of a capture.
#[derive(serde::Deserialize)]
struct CaptureLine {
    t: u64,
    src: String,
    hex: String,
}

fn capture() -> Vec<(u64, String, Vec<u8>)> {
    include_str!("fixtures/20260524T105452.jsonl")
        .lines()
        .map(|line| {
            let line: CaptureLine = serde_json::from_str(line).expect("a capture line");
            let bytes = (0..line.hex.len() / 2)
                .map(|i| u8::from_str_radix(&line.hex[i * 2..i * 2 + 2], 16).expect("hex"))
                .collect();
            (line.t, line.src, bytes)
        })
        .collect()
}

/// Conformance: the sim's no-Preinfusion firmware matches the one real shot
/// with a scale on disk, so the parameter set covers what the machine did.
#[test]
fn the_capture_reports_no_preinfusion_and_water_reaches_the_cup_late() {
    let lines = capture();
    let states: Vec<&[u8]> = lines
        .iter()
        .filter(|(_, src, _)| src == "DE1_STATE")
        .map(|(_, _, data)| data.as_slice())
        .collect();
    assert_eq!(states, [&[4, 2], &[4, 5], &[4, 6], &[2, 0]]);
    let start = lines
        .iter()
        .find(|(_, src, data)| src == "DE1_STATE" && data.as_slice() == [4, 5])
        .map_or(0, |line| line.0);
    let empty_at_8_s = lines
        .iter()
        .filter(|(t, src, _)| src == "SCALE_WEIGHT" && (start..start + 8_000).contains(t))
        .all(|(_, _, data)| u32::from(data[8]) << 8 | u32::from(data[9]) < 500);
    assert!(empty_at_8_s, "under 5 g in the cup, 8 s into the pour");
}

/// The sim's `Ending::Prompt` over the same shape: two states on the way in,
/// one on the way out.
#[test]
fn the_sim_can_reproduce_the_captures_substates() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ..De1Params::default()
        },
        50.0,
        5_000,
        false,
        false,
    );
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 2_000 });
    assert_eq!(world.de1.state_bytes(), [4, 5]);
    world.apply(&Op::Advance { ms: 8_000 });
    assert!(world.cup.grams < 1.0, "the headspace is still filling");
    world.apply(&Op::Advance { ms: 30_000 });
    assert!(world.cup.grams > 5.0);
}

fn plain_world() -> World {
    World::new(De1Params::default(), 0.0, 5_000, false, false)
}

#[test]
fn a_lost_state_report_leaves_the_core_behind_the_machine() {
    let mut world = plain_world();
    world.apply(&Op::LoseStates(1));
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 100 });
    assert_eq!(world.de1.state, MachineState::HotWater);
    assert_eq!(world.heard(), Some(MachineState::Idle));
}

#[test]
fn muted_samples_leave_the_scale_running() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::MuteSamples { ms: 2_000 });
    let (samples, weights) = world.heard_counts();
    world.apply(&Op::Advance { ms: 1_500 });
    let (samples_after, weights_after) = world.heard_counts();
    assert_eq!(samples_after, samples);
    assert_eq!(weights_after, weights + 15);
}

/// `group_flow` from a capture line.
fn flow_of(hex: &str) -> f32 {
    f32::from(u16::from_str_radix(&hex[8..12], 16).expect("hex")) / 4096.0
}

/// When `group_flow` first falls under 0.3 after Idle, ms.
fn capture_tail_ms() -> u64 {
    let lines: Vec<CaptureLine> =
        include_str!("../../de1-app/tests/fixtures/session-20260517-122732-shot-pull.jsonl")
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
    let ending = lines
        .iter()
        .position(|l| l.src == "DE1_STATE" && l.hex == "0406")
        .expect("Ending");
    let idle = lines[ending..]
        .iter()
        .find(|l| l.src == "DE1_STATE" && l.hex == "0200")
        .expect("Idle")
        .t;
    let peak_in_ending = lines[ending..]
        .iter()
        .filter(|l| l.src == "DE1_SHOT_SAMPLE" && l.t < idle)
        .map(|l| flow_of(&l.hex))
        .fold(0.0, f32::max);
    assert!(peak_in_ending > 3.9, "the reported flow in Ending");
    lines[ending..]
        .iter()
        .find(|l| l.src == "DE1_SHOT_SAMPLE" && l.t >= idle && flow_of(&l.hex) < 0.3)
        .expect("the tail")
        .t
        - idle
}

/// Conformance: I17's 0.3 ml/s rule depends on how long the tail lasts, so the
/// sim's must match the capture's.
#[test]
fn the_sim_tail_matches_the_capture() {
    let mut de1 = de1_model::SimDe1::new(De1Params::default());
    de1.enter(MachineState::HotWater);
    for _ in 0..50 {
        de1.step(100);
    }
    de1.on_request(MachineState::Idle as u8);
    while de1.state != MachineState::Idle {
        de1.step(100);
    }
    // From the 4 ml/s the capture holds at the end of a 4 s `Ending`.
    let from = de1.group_flow();
    let mut sim_ms = 0;
    while de1.group_flow() >= 0.3 {
        de1.step(100);
        sim_ms += 100;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let scaled = (sim_ms as f32 * (4.0f32 / 0.3).ln() / (from / 0.3).ln()) as u64;
    let capture = capture_tail_ms();
    assert!(
        scaled.abs_diff(capture) <= 500,
        "sim {scaled} ms, capture {capture} ms"
    );
}

/// A world whose core opens on a shot already pouring, with a heavy cup.
fn unseen_shot() -> World {
    let mut world = plain_world();
    world.cup.grams = 60.0;
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::Attach);
    world.apply(&Op::SetStepWeight(Some(3.6)));
    // Past the 5 s arming delay, so a weight leg or a skip could fire.
    world.apply(&Op::Advance { ms: 8_000 });
    world
}

/// I6 on the plainest case: the app opens mid-pour over a cup past target.
#[test]
fn an_attach_mid_pour_leaves_the_cup_alone() {
    let world = unseen_shot();
    assert_eq!(world.coverage.unseen, 1, "the core attached mid-pour");
    let broken: Vec<_> = world
        .violations
        .iter()
        .filter(|v| v.invariant == Invariant::I6)
        .collect();
    assert!(broken.is_empty(), "{broken:?}");
}

/// §7, "Start tapped during hot water": Idle and Espresso, as plain writes,
/// with the pour stopped. Whether a DE1 takes an Espresso that lands while the
/// pour winds down is H22's question; the sim's doesn't.
#[test]
fn a_start_tapped_during_hot_water_stops_it_and_pulls_the_shot() {
    let mut world = plain_world();
    // A first shot loads the profile, so the second start needs no upload,
    // which would wait for the pour to end.
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::UserStop);
    world.apply(&Op::Advance { ms: 10_000 });
    assert_eq!(world.de1.state, MachineState::Idle);
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 2_000 });
    let before = world.requests.len();
    world.apply(&Op::AppStart { yield_g: 36.0 });
    let idle = MachineState::Idle as u8;
    let espresso = MachineState::Espresso as u8;
    assert_eq!(world.requests[before..], [(idle, false), (espresso, false)]);
    world.apply(&Op::Advance { ms: 3_000 });
    assert_ne!(world.de1.state, MachineState::HotWater);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// A flow begun after the tap is never bounced: the start stands down and
/// steam carries on.
#[test]
fn a_flow_begun_after_the_tap_stands_the_start_down() {
    let mut world = World::new(De1Params::default(), 0.0, 5_000, false, true);
    world.apply(&Op::LoseWrites(1));
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 40_000 });
    assert_eq!(world.coverage.started, 0);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Review of #364, departure 4: Steam tapped while hot water pours and a
/// profile uploads waits out the guard, then goes out as the user's tap.
#[test]
fn a_users_held_tap_goes_out_once_the_guard_clears() {
    let mut world = plain_world();
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 100 });
    world.apply(&Op::AppRequest(MachineState::Steam));
    world.apply(&Op::Advance { ms: 3_000 });
    assert_eq!(world.coverage.held_releases, 1, "{:?}", world.requests);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Review of #373, must-fix 1: the machine honours a stop but its `Ending`
/// and `Idle` reports are lost, and the user starts a new shot soon after. The
/// new shot's pre-flow report is a new session, so the old owed stop never
/// fires at it.
#[test]
fn a_lost_idle_report_never_lets_an_old_stop_end_the_next_shot() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    while world.coverage.weight_stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a weight stop");
    }
    world.apply(&Op::LoseStates(2));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    // Back within the read-back's reach: attempt 5 would read the new
    // shot's state, which is Espresso too.
    world.apply(&Op::Advance { ms: 1_500 });
    let before = world.requests.len();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 15_000 });
    let stops = world.requests[before..]
        .iter()
        .filter(|(_, stop)| *stop)
        .count();
    assert_eq!(stops, 0, "{:?}", &world.requests[before..]);
    assert_eq!(world.de1.state, MachineState::Espresso, "the new shot runs");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Review of #373, must-fix 2: the shrunk case where the core and the oracle
/// settled the 1 s outage-evidence boundary differently. A sample at or past
/// the wait is late for both.
#[test]
fn the_outage_evidence_boundary_is_settled_the_same_way() {
    for read_only in [false, true] {
        let mut world = World::new(
            De1Params {
                preinfusion: false,
                ending: Ending::None,
                ..De1Params::default()
            },
            0.0,
            5_000,
            read_only,
            false,
        );
        world.apply(&Op::Scale(ScaleMode::Stall));
        world.apply(&Op::GroupHead(MachineState::Espresso));
        world.apply(&Op::Advance { ms: 1_200 });
        world.apply(&Op::MuteSamples { ms: 7_400 });
        world.apply(&Op::LinkDown { ms: 6_500 });
        world.apply(&Op::Advance { ms: 20_000 });
        assert!(world.violations.is_empty(), "{:?}", world.violations);
    }
}

/// Review of #369, with auto-tare off: a hot-water pour that starts while the
/// scale's last reading is stale gets no weight target. When readings come
/// back, the weight is trusted but no weight stop is armed, so the app's `V`
/// leg must stay live. Without it, only the machine's 250 ml packet would
/// end the pour.
#[test]
fn hot_water_started_on_a_stale_scale_still_stops_at_its_volume() {
    let mut world = plain_world();
    // A dose the sim pours well inside the packet's 60 s timeout.
    world.set_hot_water_ml(60.0);
    world.apply(&Op::SetAutoTare(false));
    world.apply(&Op::SetSteamTarget(148.0));
    world.apply(&Op::Advance { ms: 2_000 });
    // The scale goes quiet right after a tick, and the pour's first report
    // lands a second later, before a tick can rewrite the packet to V: the
    // gap a connection-priority change or an HDS wake makes at a flow's start.
    while !world.now_ms().is_multiple_of(1_000) {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::Scale(ScaleMode::Stall));
    world.apply(&Op::Advance { ms: 900 });
    let before = world.requests.len();
    world.apply(&Op::GroupHead(MachineState::HotWater));
    world.apply(&Op::Advance { ms: 300 });
    world.apply(&Op::Scale(ScaleMode::Healthy));
    world.apply(&Op::Advance { ms: 120_000 });
    let stops = world.requests[before..]
        .iter()
        .filter(|(_, stop)| *stop)
        .count();
    assert!(stops >= 1, "an app stop: {:?}", &world.requests[before..]);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #316.1: a newer firmware's pour substate is a byte the app doesn't know, so
/// the core hears Heating, then `Unknown`. That is first flow (`DESIGN.md`
/// §3.3): the shot stops by weight at its 36 g target. Before, it never
/// armed a stop and ran to the end of its frames.
#[test]
fn a_pour_heard_only_as_unknown_stops_at_its_target() {
    for preinfusion in [false, true] {
        let mut world = World::new(
            De1Params {
                preinfusion,
                unknown_pour: true,
                ..De1Params::default()
            },
            0.0,
            5_000,
            false,
            false,
        );
        world.apply(&Op::GroupHead(MachineState::Espresso));
        world.apply(&Op::Advance { ms: 90_000 });
        assert_eq!(world.coverage.weight_stops, 1, "a weight stop");
        assert!(
            (34.0..40.0).contains(&world.cup.grams),
            "stopped at {} g",
            world.cup.grams
        );
        assert!(world.violations.is_empty(), "{:?}", world.violations);
    }
}

/// I20 after a lost Idle report: the next shot's pre-flow report opens a new
/// session, which counts its volume from zero and gets a fresh auto-stop, so
/// it too stops at its target.
#[test]
fn a_shot_after_a_lost_idle_report_gets_its_own_stop() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::Espresso));
    while world.coverage.weight_stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a weight stop");
    }
    world.apply(&Op::LoseStates(2));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::Advance { ms: 1_500 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 60_000 });
    assert_eq!(world.coverage.replaced, 1, "a new session in espresso");
    assert_eq!(world.coverage.weight_stops, 2, "the new shot's own stop");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #769: a short espresso, stopped and its stop honoured, whose Idle report
/// is lost; then, after a while idle, an espresso whose pre-flow reports are
/// lost too. Both end and begin on frame 0, so no lower frame splits them.
/// Rebuilt by hand from #769's seeds d16b8fae and a36f1fb6, which replay
/// other cases since #784 moved the generator.
/// Returns the world, and whether the core had heard Idle before the second.
fn lost_end_then_another_shot(no_scale: bool) -> (World, bool) {
    let mut world = plain_world();
    if no_scale {
        world.apply(&Op::FlowEstimateStop(true));
        world.apply(&Op::ScaleDisconnect);
    }
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 12_000 });
    assert!(world.de1.group_flow() > 0.3, "pouring");
    world.apply(&Op::UserStop);
    while world.de1.sub != SubState::Ending {
        world.apply(&Op::Advance { ms: 100 });
    }
    // Ending is heard, which honours the stop; the Idle report is lost.
    world.apply(&Op::Advance { ms: 200 });
    world.apply(&Op::LoseStates(1));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    assert_eq!(world.de1.frame, 0, "the short shot ended on frame 0");
    assert_ne!(world.heard(), Some(MachineState::Idle), "its end unheard");
    world.apply(&Op::Advance { ms: 20_000 });
    let heard_idle = world.heard() == Some(MachineState::Idle);
    world.apply(&Op::LoseStates(2));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    (world, heard_idle)
}

/// The DE1 streams samples in Idle at no flow: 5 s of them after a flowing
/// espresso make the core ask the machine its state, and the Idle answer
/// closes the first session. The second shot opens its own, and stops on
/// its weight; before, it ran on in the first one's session with no stop.
#[test]
fn a_lost_end_is_read_back_and_the_next_shot_stops_on_its_weight() {
    let (world, heard_idle) = lost_end_then_another_shot(false);
    assert!(heard_idle, "the quiet samples asked, and Idle answered");
    assert_eq!(world.coverage.replaced, 0, "nothing left to replace");
    assert_eq!(world.stops.len(), 1, "{:?}", world.stops);
    assert!(world.stops[0].1 > 34.0, "on its weight: {:?}", world.stops);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The same with no scale: the second shot, its start unheard, runs blind
/// and stops on the late-only water bound (#753); before, it had no stop.
#[test]
fn a_lost_end_is_read_back_and_the_next_no_scale_shot_gets_a_stop() {
    let (world, heard_idle) = lost_end_then_another_shot(true);
    assert!(heard_idle, "the quiet samples asked, and Idle answered");
    assert_eq!(world.stops.len(), 1, "{:?}", world.stops);
    assert!(world.stops[0].1 >= 36.0, "never early: {:?}", world.stops);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #769: the DE1's link drops after the shot-start tare landed, and the pour
/// begins during the outage. The coffee reaching the scale is no cup put
/// down in preheat: nothing tares it while the core can't tell the machine
/// is pre-flow, and the shot stops on a weight counted from the cup's zero.
/// Before, each settled reading of the pour re-tared it, and the stop came
/// on a weight counted from the last of those zeros. Rebuilt by hand from
/// #769's third case, the committed sample's 10,267th before #784.
#[test]
fn an_outage_over_the_pours_start_never_tares_the_coffee() {
    // review-750's 30 s case comes back with 61 g in the cup, inside the
    // untared-cup guard's window: still bounded, by the water leg or the
    // backstop, never by the profile's end alone.
    for outage_ms in [25_000, 30_000] {
        let params = De1Params {
            heating_ms: 6_000,
            preinfusion: false,
            ..De1Params::default()
        };
        let mut world = World::new(params, 0.0, 5_000, false, false);
        // The realistic oracle: I13-late's outer bound judges a shot no leg
        // ends (an untared cup had none before #753 step 2).
        world.set_strict();
        world.apply(&Op::GroupHead(MachineState::Espresso));
        while world.coverage.tares == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 10_000, "a shot-start tare");
        }
        world.apply(&Op::Advance { ms: 600 });
        assert!(!world.de1.flowing(), "landed, and still pre-flow");
        world.apply(&Op::LinkDown { ms: outage_ms });
        world.apply(&Op::Advance { ms: 60_000 });
        assert_eq!(world.coverage.tares, 1, "the shot-start tare alone");
        assert!(world.violations.is_empty(), "{:?}", world.violations);
        assert_eq!(world.stops.len(), 1, "{outage_ms} ms: {:?}", world.stops);
    }
}

/// I20 on the sample path: a shot ends and another starts during an outage.
/// The link comes back on the new one's first frame, a lower frame than the
/// last sample before the drop, so the core splits on that sample.
#[test]
fn a_shot_begun_during_an_outage_starts_from_zero() {
    let mut world = plain_world();
    world.apply(&Op::SetProfileTarget(None));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    // Frame 2, 45 s into the mode.
    world.apply(&Op::Advance { ms: 45_000 });
    world.apply(&Op::LinkDown { ms: 32_000 });
    world.apply(&Op::Advance { ms: 24_000 });
    assert_eq!(world.de1.state, MachineState::Idle, "the first shot ended");
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 20_000 });
    assert_eq!(world.coverage.replaced, 1, "split on the frame");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// §7's model case, `[AppStart, Advance 4 s, Bump 18]`, on the capture's
/// shape, where water reaches the cup late: a hand on the cup, or a spoon left
/// on the scale, lands in the pour before the gate on a still cup. A step past
/// the band there makes the shot blind (#753 step 2): the backstop ends it.
/// (Before step 2 a settle moved the zero and it stopped at a true 36 g.)
#[test]
fn a_hand_or_a_spoon_on_a_still_cup_before_the_gate_ends_on_the_backstop() {
    for load in [
        ScaleMode::Bump {
            grams: 18.0,
            ms: 3_000,
        },
        ScaleMode::StepUp { grams: 18.0 },
    ] {
        let mut world = World::new(De1Params::default(), 50.0, 5_000, false, false);
        world.apply(&Op::AppStart { yield_g: 36.0 });
        world.apply(&Op::Advance { ms: 4_000 });
        world.apply(&Op::Scale(load));
        while world.coverage.stops == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 120_000, "{load:?}: a stop");
        }
        ended_on_the_backstop(&world, &format!("{load:?}"));
    }
}

/// The same load landing before the gate while the cup is already filling
/// can't hold still to the settle's 1 g band, so after 2 s the scale is
/// refused as disturbed: `Blind`, and the backstop ends the shot at 114 ml.
/// Never an early weight stop.
#[test]
fn a_load_on_a_filling_cup_before_the_gate_leaves_the_shot_to_the_backstop() {
    let mut world = plain_world();
    world.apply(&Op::AppStart { yield_g: 36.0 });
    world.apply(&Op::Advance { ms: 4_000 });
    world.apply(&Op::Scale(ScaleMode::StepUp { grams: 18.0 }));
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a stop");
    }
    assert_eq!(world.coverage.volume_stops, 1, "the backstop");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Rule (b)'s shrunk repro: the scale stalls before the shot pours into the
/// cup and comes back with a 7 g hand on it. Since #753 step 2 the stall makes
/// the shot blind, so neither the hand nor its lifting can move a stop: the
/// backstop ends it. (Rule (b) kept the zero when the hand lifted; kept wrong,
/// the shot stopped 7 g early.)
#[test]
fn a_stall_and_a_hand_before_the_gate_end_on_the_backstop() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        50.0,
        5_000,
        false,
        false,
    );
    for op in [
        Op::Advance { ms: 200 },
        Op::AppStart { yield_g: 36.0 },
        Op::Advance { ms: 500 },
        Op::Scale(ScaleMode::Stall),
        Op::Advance { ms: 5_900 },
        Op::Scale(ScaleMode::Bump {
            grams: 7.0,
            ms: 300,
        }),
    ] {
        world.apply(&op);
    }
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a stop");
    }
    ended_on_the_backstop(&world, "a stall, then a hand");
}

/// §3.5's band, 3 g + 12 g/s × dt, after the gate: a 5 g or 7 g load is a
/// disturbance and the estimate finishes near target. A 4 g one sits on the
/// band's edge at 10 Hz (4.2 g with the pour's own gain): read as coffee, it
/// costs at most I13's 6 g.
#[test]
fn a_load_after_the_gate_stays_within_tolerance() {
    // 7 g is the band's own check: under a band widened to 8 g it would read
    // as coffee and stop the shot about 8 g early, which I13 catches.
    for grams in [7.0, 4.0, 5.0] {
        let mut world = plain_world();
        world.apply(&Op::GroupHead(MachineState::Espresso));
        while world.true_cup_g() < 25.0 {
            world.apply(&Op::Advance { ms: 100 });
        }
        world.apply(&Op::Scale(ScaleMode::Bump { grams, ms: 2_000 }));
        while world.coverage.stops == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 120_000, "{grams} g: a stop");
        }
        // I13 first: the oracle's exemption doesn't cover a load seen
        // arriving on a live reading.
        assert!(
            world.violations.is_empty(),
            "{grams} g: {:?}",
            world.violations
        );
        let cup = world.true_cup_g();
        assert!(cup >= 30.0, "{grams} g: stopped at a true {cup} g");
        if grams >= 5.0 {
            assert_eq!(world.coverage.estimated_stops, 1, "{grams} g: on estimate");
        }
    }
}

/// The known limit (`DESIGN.md` §3.5): a scale back from a gap before the gate
/// already carrying a load reads it as coffee and can stop early. The oracle
/// skips I13 for exactly this shape, while the load stays.
#[test]
fn a_scale_back_loaded_before_the_gate_is_the_known_limit() {
    let mut world = World::new(De1Params::default(), 50.0, 5_000, false, false);
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::Scale(ScaleMode::Silent));
    world.apply(&Op::Advance { ms: 5_000 });
    world.apply(&Op::Scale(ScaleMode::StepUp { grams: 23.0 }));
    world.apply(&Op::Advance { ms: 90_000 });
    assert_eq!(world.coverage.unseen_loads, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// Drip learning skips a stop that needed a retry. Three shots lose their
/// stop's first writes, so each overshoots while the core retries; that
/// overshoot is not drip. The next, clean shot still stops on target.
#[test]
fn a_clean_shot_after_ignored_stops_stops_on_target() {
    let mut world = plain_world();
    for shot in 0..4 {
        world.apply(&Op::GroupHead(MachineState::Espresso));
        if shot < 3 {
            // Lost before the stop goes out: two writes per shot, retried.
            world.apply(&Op::Advance { ms: 15_000 });
            world.apply(&Op::LoseWrites(2));
        }
        let stops = world.coverage.stops;
        while world.coverage.stops == stops {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 600_000, "shot {shot} stops");
        }
        if shot == 3 {
            let cup = world.true_cup_g();
            assert!((33.0..40.0).contains(&cup), "stopped at a true {cup} g");
        }
        while world.de1.state != MachineState::Idle {
            world.apply(&Op::Advance { ms: 100 });
        }
        world.apply(&Op::Advance { ms: 15_000 });
    }
    assert!(world.coverage.retries >= 3, "the first stops were retried");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The oracle's I13 exemption, as a count per run: `PROPTEST_CASES` cases
/// (3000 if unset) from a fixed seed. Run with `--ignored --nocapture`.
#[test]
#[ignore = "a report, not a gate"]
fn report_exempted_sessions() {
    let count = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(3_000);
    let (mut exempt, mut shots, mut broken) = (0, 0, 0);
    for case in sample_cases(count) {
        let world = run(&case);
        exempt += world.coverage.unseen_loads;
        shots += world.coverage.shots;
        broken += world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .count();
    }
    println!("{count} cases: {shots} shots, {exempt} exempted from I13, {broken} violations");
}

/// The returning check's bounds, each in the model: after the gate the scale
/// stalls for 2 s and comes back 20 g heavier than the cup could be (the
/// upper bound), or zeroed (the lower bound). Both are refused, and the
/// estimate stops the shot near target. Without the upper bound the 20 g is
/// adopted and I13 fails; without the lower bound the re-zero is adopted and
/// the shot runs on past target, which only this case's bound sees (I13 is an
/// early-stop invariant).
#[test]
fn a_returning_scale_outside_the_band_is_refused() {
    for back in [
        ScaleMode::StepUp { grams: 20.0 },
        ScaleMode::GapRezero { ms: 2_000 },
    ] {
        let mut world = plain_world();
        world.apply(&Op::GroupHead(MachineState::Espresso));
        while world.true_cup_g() < 20.0 {
            world.apply(&Op::Advance { ms: 100 });
        }
        if back == (ScaleMode::StepUp { grams: 20.0 }) {
            world.apply(&Op::Scale(ScaleMode::Stall));
            world.apply(&Op::Advance { ms: 2_000 });
        }
        world.apply(&Op::Scale(back));
        while world.coverage.stops == 0 {
            world.apply(&Op::Advance { ms: 100 });
            assert!(world.now_ms() < 120_000, "{back:?}: a stop");
        }
        assert!(
            world.violations.is_empty(),
            "{back:?}: {:?}",
            world.violations
        );
        assert_eq!(world.coverage.estimated_stops, 1, "{back:?}: on estimate");
        let cup = world.true_cup_g();
        assert!(
            (33.0..40.0).contains(&cup),
            "{back:?}: stopped at a true {cup} g"
        );
    }
}

/// Run an espresso to its stop, the ops after `GroupHead` applied at their
/// times (ms after it); the shot must stop near target with nothing broken.
/// Never early, and only late for a reason: near a 36 g target, or blind
/// before the gate (#753 step 2) and ended on the backstop, with no weight
/// stop at all.
fn near_target_or_blind(world: &World, name: &str) {
    let cup = world.true_cup_g();
    assert!(cup >= 33.0, "{name}: stopped at a true {cup} g");
    if cup >= 40.0 {
        assert_eq!(world.coverage.weight_stops, 0, "{name}: a true {cup} g");
        assert_eq!(world.coverage.volume_stops, 1, "{name}: the backstop");
    }
}

/// The backstop ended a shot that was blind before the gate (#753 step 2):
/// no weight stop, nothing early, nothing broken.
fn ended_on_the_backstop(world: &World, name: &str) {
    assert_eq!(world.coverage.weight_stops, 0, "{name}: no weight stop");
    assert_eq!(world.coverage.volume_stops, 1, "{name}: the backstop");
    assert!(
        world.true_cup_g() >= 36.0,
        "{name}: a true {} g",
        world.true_cup_g()
    );
    assert!(
        world.violations.is_empty(),
        "{name}: {:?}",
        world.violations
    );
}

fn preheat_case(name: &str, auto_tare: bool, heating_ms: u64, at: &[(u64, Op)]) -> World {
    let params = De1Params {
        heating_ms,
        ..De1Params::default()
    };
    let mut world = World::new(params, 50.0, 5_000, false, false);
    world.apply(&Op::SetAutoTare(auto_tare));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    let start = world.now_ms();
    for (when, op) in at {
        while world.now_ms() < start + when {
            world.apply(&Op::Advance { ms: 100 });
        }
        world.apply(op);
    }
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "{name}: a stop");
    }
    world.apply(&Op::Advance { ms: 5_000 });
    assert_eq!(world.coverage.unseen_loads, 0, "{name}: judged by I13");
    assert!(
        world.violations.is_empty(),
        "{name}: {:?}",
        world.violations
    );
    world
}

/// #389: a load set down during preheat, after the tare, too late for the
/// late-cup re-tare (the reading hasn't settled, or it's inside the hold-off)
/// and too light for the untared-cup guard. The step detector watches the
/// session from the tare onward, so the load settles and moves the zero, and
/// the shot stops at a true 36 g. The sim's preheat is 1.5 s, the tare lands
/// at about 0.6 s, and its hold-off runs to about 1.4 s, so this sweeps every
/// path: a load inside the hold-off, one the re-tare catches, one landing at
/// first flow, and the untared-cup guard's 60 g, with auto-tare on and off.
/// One still settling at first flow makes the shot blind (#753 step 2).
/// A long preheat lets the late-cup re-tare fire over a settle in flight or a
/// virtual zero already latched: the tare outranks it. With preheat
/// unwatched, the loads from 6 g to 40 g stop early, past I13's 6 g.
#[test]
fn a_load_set_down_in_preheat_moves_the_zero() {
    let times = [
        (1_000, &[700, 900, 1_100, 1_300, 1_400, 1_500][..]),
        (6_000, &[2_000, 5_000, 6_100, 6_400][..]),
    ];
    for auto_tare in [true, false] {
        for grams in [4.5, 5.0, 6.0, 20.0, 40.0, 60.0] {
            for (heating_ms, ats) in times {
                for &at in ats {
                    let name = format!(
                        "{grams} g at {at} ms of {heating_ms} ms heating, auto-tare {auto_tare}"
                    );
                    let world = preheat_case(
                        &name,
                        auto_tare,
                        heating_ms,
                        &[(at, Op::Scale(ScaleMode::StepUp { grams }))],
                    );
                    // A load whose settle is still in flight at first flow
                    // makes the shot blind (#753 step 2): late, never early.
                    near_target_or_blind(&world, &name);
                }
            }
        }
    }
}

/// A hand on the cup for 3 s of a long preheat, moving, then lifted before
/// flow. Before flow there's no coffee to lose, so the settle doesn't
/// give up after 2 s: the hand lifts, the reading settles back at the empty
/// cup, and the zero stays (rule (b)). Giving up at 2 s from the step would
/// refuse the weight stop for a harmless hand.
#[test]
fn a_hand_in_preheat_keeps_the_weight_stop() {
    let mut ops = Vec::new();
    for i in 0..30u64 {
        let grams = if i % 2 == 0 { 8.0 } else { 14.0 };
        ops.push((1_000 + 100 * i, Op::Scale(ScaleMode::StepUp { grams })));
    }
    ops.push((4_000, Op::Scale(ScaleMode::Healthy)));
    let world = preheat_case("a hand", true, 6_000, &ops);
    assert_eq!(world.coverage.weight_stops, 1, "on weight");
    let cup = world.true_cup_g();
    assert!((33.0..40.0).contains(&cup), "stopped at a true {cup} g");
}

/// A gap in preheat is judged: nothing pours before flow, so the step band is
/// 3 g however long the gap, and the first reading back is judged too (in a
/// flowing session it's the returning check's). Auto-tare is off, so no
/// late-cup re-tare steps in. A spoon that lands while the scale is silent,
/// back on a reading 1.2 s later (a return) or 0.5 s later (not one), moves
/// the zero; with the flow's 12 g/s allowance, the band would take both as
/// coffee and stop the shot 7 to 10 g early. A sim re-zero during a gap,
/// after a 20 g load had moved the zero: the scale comes back reading 0 with
/// the load gone, and the zero moves back; taken as it reads, the shot would
/// run 20 g over.
#[test]
fn a_gap_in_preheat_is_judged() {
    let cases = [
        (
            "a spoon back on a return",
            1_000,
            vec![
                (200, Op::Scale(ScaleMode::Stall)),
                (1_300, Op::Scale(ScaleMode::StepUp { grams: 10.0 })),
            ],
        ),
        (
            "a spoon back inside the stale window",
            1_000,
            vec![
                (900, Op::Scale(ScaleMode::Stall)),
                (1_300, Op::Scale(ScaleMode::StepUp { grams: 7.0 })),
            ],
        ),
        (
            "a re-zero in a gap",
            6_000,
            vec![
                (700, Op::Scale(ScaleMode::StepUp { grams: 20.0 })),
                (3_000, Op::Scale(ScaleMode::GapRezero { ms: 1_500 })),
            ],
        ),
    ];
    for (name, heating_ms, ops) in cases {
        let world = preheat_case(name, false, heating_ms, &ops);
        // A gap across first flow (the first case's) is blind (#753 step 2).
        near_target_or_blind(&world, name);
    }
}

/// §3.5's known limit, from the model: a hand on the cup when the tare lands
/// is zeroed in; it lifts in preheat, and the step detector moves the zero
/// back by 6 g. Then, before the gate, the scale goes silent and comes back
/// re-zeroed. `Tared` has no returning check, so the core keeps the virtual
/// zero, which no longer applies, and the shot stops 6 g early. The oracle
/// skips I13 for exactly that: a re-zero during a gap before the gate, with
/// the load moved since the old zero.
#[test]
fn a_rezero_in_a_gap_before_the_gate_is_the_known_limit() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        50.0,
        5_000,
        false,
        false,
    );
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Scale(ScaleMode::Bump {
        grams: 6.0,
        ms: 1_400,
    }));
    world.apply(&Op::Advance { ms: 2_500 });
    world.apply(&Op::Scale(ScaleMode::GapRezero { ms: 1_000 }));
    world.apply(&Op::Advance { ms: 90_000 });
    assert_eq!(world.coverage.unseen_loads, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// A scale that stalls across first flow and comes back in its first 3 s with
/// a 60 g cup on it: the stall makes the shot blind (#753 step 2), so the cup
/// can't be read as coffee and the backstop ends it. (Before step 2 the
/// untared-cup guard latched a virtual zero and the shot stopped at 36 g; the
/// guard keeps that part for a cup set down on a live scale.)
#[test]
fn a_heavy_cup_on_a_scale_back_in_early_flow_is_blind() {
    let mut world = World::new(De1Params::default(), 50.0, 5_000, false, false);
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::Scale(ScaleMode::Stall));
    world.apply(&Op::Advance { ms: 1_600 });
    world.apply(&Op::Scale(ScaleMode::StepUp { grams: 60.0 }));
    while world.coverage.stops == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 120_000, "a stop");
    }
    ended_on_the_backstop(&world, "a 60 g cup");
}

/// Two drops with no state heard between them are one outage, measured from
/// the first, as the core measures it. Six lost reports hide everything after
/// the first drop: shot 1's pour, Idle, a steam session and a new shot's
/// pre-flow. The core next hears the new shot pouring 60.1 s after the first
/// drop, past the 60 s limit, so it can't tell the shot and refuses its weight
/// as unseen. A new shot did begin unseen; the oracle had counted the outage
/// from the second drop and called it the same shot (I6).
#[test]
fn two_drops_with_nothing_heard_between_are_one_outage() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        0.0,
        5_000,
        false,
        false,
    );
    for op in [
        Op::Scale(ScaleMode::TransientZero),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 200 },
        Op::LoseStates(6),
        Op::LinkDown { ms: 1_300 },
        Op::Advance { ms: 1_200 },
        Op::AppRequest(MachineState::Steam),
        Op::Advance { ms: 3_500 },
        Op::LinkDown { ms: 8_800 },
        Op::Advance { ms: 53_900 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 5_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// I20's oracle compares frames within one shot, as the core does (`DESIGN.md`
/// §3.3, outage evidence). Two lost reports hide shot 1's end; the core next
/// hears shot 2 from Heating, a new session since flow can't go backwards.
/// Its samples are muted, then the link drops before the core hears one. The
/// first sample back is on frame 0 of shot 2, lower than shot 1's last, but
/// shot 2 was seen from its start: the core keeps its session and the
/// auto-stop it built at first flow. The oracle had kept shot 1's frame across
/// the replacement and called shot 2 one begun during the outage.
#[test]
fn a_replaced_shot_forgets_the_old_shots_frame() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::Prompt,
            ..De1Params::default()
        },
        0.0,
        5_000,
        true,
        false,
    );
    for op in [
        Op::Advance { ms: 8_700 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 7_100 },
        Op::LoseStates(2),
        Op::Advance { ms: 3_300 },
        Op::Advance { ms: 13_200 },
        Op::Advance { ms: 12_700 },
        Op::Advance { ms: 28_400 },
        Op::Advance { ms: 2_900 },
        Op::GroupHead(MachineState::Espresso),
        Op::MuteSamples { ms: 3_400 },
        Op::Advance { ms: 2_000 },
        Op::LinkDown { ms: 5_600 },
        Op::Advance { ms: 100 },
    ] {
        world.apply(&op);
    }
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(world.coverage.replaced >= 1, "shot 2 replaced shot 1");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// §3.5's known limit, a scale back loaded before the gate, where the gap is
/// a reconnect: mid-shot, before water reaches the cup, the scale drops and a
/// new connection comes back with a hand on the cup. Its first reading has
/// nothing before it to compare with, so the hand reads as coffee; when it
/// lifts, the step detector moves the zero by the step alone, keeping the
/// hand in, and the shot stops 6 g early. The oracle counts a connect as a
/// gap and skips I13 for it, as for a scale back from a gap.
#[test]
fn a_scale_connected_mid_shot_with_a_hand_on_it_is_the_known_limit() {
    let mut world = World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        50.0,
        5_000,
        false,
        false,
    );
    for op in [
        Op::AppStart { yield_g: 18.0 },
        Op::Advance { ms: 5_600 },
        Op::Advance { ms: 27_700 },
        Op::Advance { ms: 8_900 },
        Op::Advance { ms: 100 },
        Op::AppStart { yield_g: 36.0 },
        Op::Advance { ms: 8_200 },
        Op::ScaleDisconnect,
        Op::ScaleConnect,
        Op::Scale(ScaleMode::Bump {
            grams: 6.0,
            ms: 300,
        }),
        Op::Advance { ms: 100 },
    ] {
        world.apply(&op);
    }
    world.apply(&Op::Advance { ms: 90_000 });
    assert_eq!(world.coverage.unseen_loads, 1);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// The 4 committed seeds whose cases the scale pace moved, as the shrunk cases
/// their lines record: each still runs the shape it was added for.
#[test]
fn committed_cases_the_pace_moved() {
    let base = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 0.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: Vec::new(),
    };
    let cases = [
        // 4a044bc1, #373: a new shot is never stopped by the last one's owed
        // stop.
        Case {
            ops: vec![
                Op::GroupHead(MachineState::Espresso),
                Op::LinkDown { ms: 5_100 },
                Op::Advance { ms: 9_900 },
                Op::LoseStates(1),
                Op::Advance { ms: 24_800 },
                Op::Advance { ms: 26_800 },
                Op::GroupHead(MachineState::Espresso),
            ],
            ..base.clone()
        },
        // 2d86449a, #388: a 7 g hand on a scale back from a stall, before
        // water reaches the cup.
        Case {
            headspace_ml: 50.0,
            ops: vec![
                Op::Advance { ms: 100 },
                Op::Advance { ms: 100 },
                Op::AppStart { yield_g: 18.0 },
                Op::Advance { ms: 500 },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: 5_900 },
                Op::Scale(ScaleMode::Bump {
                    grams: 7.0,
                    ms: 300,
                }),
                Op::Advance { ms: 100 },
            ],
            ..base.clone()
        },
        // 09fe8463, #388: a re-zero in a second shot after a dialled 60 g.
        Case {
            ops: vec![
                Op::UserStop,
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: 3_000 },
                Op::Dial(Some(60.0)),
                Op::Advance { ms: 10_500 },
                Op::Advance { ms: 3_100 },
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: 5_000 },
                Op::Scale(ScaleMode::Rezero),
                Op::Advance { ms: 100 },
            ],
            ..base.clone()
        },
        // 76e298a3, #388: a re-zero as a flush follows lost states.
        Case {
            pre_flush: true,
            ops: vec![
                Op::AppStart { yield_g: 18.0 },
                Op::Advance { ms: 21_000 },
                Op::LoseStates(2),
                Op::AppRequest(MachineState::HotWaterRinse),
                Op::Scale(ScaleMode::Rezero),
            ],
            ..base
        },
    ];
    for case in &cases {
        let world = run(case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        assert!(broken.is_empty(), "{:?}: {broken:#?}", case.ops);
    }
}

/// An espresso of `target_g` on a scale at `pace`, lost for good at a true
/// `lost_at_g` if given, run to its end.
fn paced_shot(pace: ScaleMode, target_g: f32, headspace_ml: f32, lost_at_g: Option<f32>) -> World {
    let mut world = World::new(De1Params::default(), headspace_ml, 5_000, false, false);
    world.apply(&Op::Scale(pace));
    world.apply(&Op::SetProfileTarget(Some(target_g)));
    if let Some(grams) = lost_at_g {
        world.apply(&Op::StallAt { grams });
    }
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 120_000 });
    world
}

/// REVIEW-414 M1: on a pulsing scale, every on-window is a return. A core
/// that restarted its own flow estimate on each one never opened the gate, so
/// a scale lost later left the session `Blind`, and a 36 g shot ran to the
/// 114 ml backstop (on 034f33d5). I22 judges that session: an honest scale
/// lost for good after the gate must be stopped near target by the estimate,
/// and with no stop at all a 60 g shot runs on to its frames' end, which I22
/// judges too. The sparse paces M1 also named are refused since X13
/// ([`a_too_slow_scale_is_refused_and_ends_late`]). A flap or pulse whose off
/// windows are gaps of 1 s or more before the gate is blind since #753 step 2,
/// and ends late instead.
#[test]
fn a_slow_scale_lost_after_the_gate_stops_on_the_estimate() {
    let paces = [
        ScaleMode::Healthy,
        ScaleMode::Flap { period_ms: 2_000 },
        ScaleMode::Pulse {
            on_ms: 500,
            off_ms: 1_100,
        },
        ScaleMode::Pulse {
            on_ms: 1_000,
            off_ms: 1_100,
        },
        ScaleMode::Pulse {
            on_ms: 200,
            off_ms: 1_100,
        },
    ];
    for pace in paces {
        for (target, lost_at) in [(36.0, 25.0), (60.0, 40.0)] {
            for headspace in [0.0, 50.0] {
                let world = paced_shot(pace, target, headspace, Some(lost_at));
                let what = format!("{pace:?}, {target} g, {headspace} ml, lost at {lost_at} g");
                if world.coverage.estimated_stops == 0 {
                    assert!(pace != ScaleMode::Healthy, "{what}: on estimate");
                    assert!(world.true_cup_g() >= target, "{what}: late, never early");
                } else {
                    assert_eq!(world.coverage.lost_judged, 1, "{what}: judged");
                }
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
            }
        }
    }
}

/// A pulsing scale, honest to the end: each stops within I22's 6 g, or, its
/// 1.1 s off-windows being gaps before the gate, is blind (#753 step 2) and
/// ends late on the backstop. Never early.
#[test]
fn a_slow_scale_stops_near_target() {
    for pace in [
        ScaleMode::Pulse {
            on_ms: 200,
            off_ms: 1_100,
        },
        ScaleMode::Pulse {
            on_ms: 500,
            off_ms: 1_100,
        },
    ] {
        for target in [18.0, 36.0, 60.0] {
            for headspace in [0.0, 50.0] {
                let world = paced_shot(pace, target, headspace, None);
                let what = format!("{pace:?}, {target} g, {headspace} ml");
                let blind = world.coverage.weight_stops == 0;
                if blind {
                    assert!(world.true_cup_g() >= target, "{what}: late, never early");
                }
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
            }
        }
    }
}

/// DECISIONS X13: a scale whose readings are mostly over 600 ms apart is
/// refused for stop-on-weight once the core has judged its pace (5
/// intervals). At 1 s and 1.1 s that is before the gate can open, so the shot
/// never stops on weight: the volume backstop ends it, or with a 60 g target
/// the profile's own end, late either way and never early. At 1.5 s the gate
/// can open on the first readings, before the pace is judged; the core then
/// keeps the trusted reading as the estimate's base (`Lost`), and the shot
/// stops near target on the estimate. Lost for good partway changes nothing.
/// I22 doesn't judge a refused scale ([`SimScale::too_slow`]).
#[test]
fn a_too_slow_scale_is_refused_and_ends_late() {
    for every_ms in [1_000, 1_100, 1_500] {
        let pace = ScaleMode::Sparse { every_ms };
        for (target, lost_at) in [
            (18.0, None),
            (36.0, None),
            (60.0, None),
            (36.0, Some(25.0)),
            (60.0, Some(40.0)),
        ] {
            for headspace in [0.0, 50.0] {
                let world = paced_shot(pace, target, headspace, lost_at);
                let what = format!("{pace:?}, {target} g, {headspace} ml, lost at {lost_at:?}");
                assert!(
                    world.violations.is_empty(),
                    "{what}: {:?}",
                    world.violations
                );
                assert_eq!(world.coverage.lost_judged, 0, "{what}: not judged");
                for &(reason, poured) in &world.stops {
                    match reason {
                        StopReason::Volume => assert!(poured >= target, "{what}: late, {poured} g"),
                        StopReason::EstimatedWeight => {
                            assert_eq!(
                                every_ms, 1_500,
                                "{what}: only a scale trusted before its pace was judged"
                            );
                            assert!(
                                (target - 2.0..=target).contains(&poured),
                                "{what}: near target, {poured} g"
                            );
                        }
                        other => panic!("{what}: {other:?} at {poured} g"),
                    }
                }
                if every_ms < 1_500 {
                    assert_eq!(world.coverage.weight_stops, 0, "{what}: never on weight");
                }
            }
        }
    }
}

/// REVIEW-451 S1: a 10 Hz scale silent for 2 to 3 s over the shot-start tare
/// comes back with coffee on it, so the tare's wait never sees a reading near
/// 0 and holds readings back until it times out. A hand on the cup 0.2 to 1 s
/// after the return used to land inside that wait: the reading that ended it
/// was judged as the scale's return, with no disturbance band, and the hand
/// read as coffee. An 18 g shot stopped at a true 11 g. The hand is a
/// disturbance at any rate, and the shot stops within 6 g of its target.
#[test]
fn a_bump_just_after_a_dropout_over_the_tare_is_a_disturbance() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        ..De1Params::default()
    };
    let mut runs = 0;
    for silence_ms in [2_000u64, 3_000] {
        for gap_ms in [200u64, 500, 1_000] {
            for grams in [6.0f32, 10.0] {
                for start_at in (100_000u64..=106_000).step_by(600) {
                    runs += 1;
                    let ops = [
                        Op::Advance { ms: start_at },
                        Op::AppStart { yield_g: 18.0 },
                        Op::Advance {
                            ms: 4_700 - gap_ms - silence_ms,
                        },
                        Op::Scale(ScaleMode::Stall),
                        Op::Advance { ms: silence_ms },
                        Op::Scale(ScaleMode::Healthy),
                        Op::Advance { ms: gap_ms },
                        Op::Scale(ScaleMode::Bump { grams, ms: 1_300 }),
                        Op::Advance { ms: 90_000 },
                    ];
                    let mut world = World::new(params, 0.0, 5_000, false, false);
                    for op in &ops {
                        world.apply(op);
                    }
                    let broken: Vec<_> = world
                        .violations
                        .iter()
                        .filter(|v| v.invariant.status() == Status::Enforced)
                        .collect();
                    assert!(
                        broken.is_empty(),
                        "silent {silence_ms} ms, bump {grams} g {gap_ms} ms after, \
                         start at {start_at}: {broken:?}"
                    );
                }
            }
        }
    }
    assert_eq!(runs, 132);
}

/// REVIEW-454 B1: the scale wakes too late to settle in preheat, so the
/// shot-start tare goes out at first flow, on an untared cup, and a hand
/// steadies the cup while that tare is still in flight. The readings held
/// before the landing are the cup before the tare, so the touch proves
/// nothing about it. The wait sees the landing, which zeroes the cup and the
/// hand, and the shot stops by weight at its target, as on main. A first
/// fix for S1 ended the wait at the touch, and the landing then read as a
/// load leaving: no stop at 119 g, or the backstop at 113 g, of 36.
#[test]
fn a_touch_before_the_first_flow_tare_lands_keeps_the_weight_stop() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        ..De1Params::default()
    };
    let mut runs = 0;
    for cup_g in [10.0f32, 30.0, 200.0] {
        for latency_ms in [300u64, 500, 1_000] {
            for grams in [5.0f32, 20.0] {
                for touch_at in (0..latency_ms).step_by(100) {
                    runs += 1;
                    // The shot starts at 101 s; flow, and the tare, at 102.7 s.
                    let ops = [
                        Op::Advance { ms: 100_000 },
                        Op::Scale(ScaleMode::Stall),
                        Op::AppStart { yield_g: 36.0 },
                        Op::Advance { ms: 1_400 },
                        Op::Scale(ScaleMode::Healthy),
                        Op::Advance { ms: 300 + touch_at },
                        Op::Scale(ScaleMode::Bump { grams, ms: 60_000 }),
                        Op::Advance { ms: 90_000 },
                    ];
                    let mut world = World::new(params, 0.0, 5_000, false, false);
                    world.set_tare_latency(latency_ms);
                    world.set_untared_cup(cup_g);
                    for op in &ops {
                        world.apply(op);
                    }
                    let what = format!(
                        "{cup_g} g cup, {latency_ms} ms tare, {grams} g touch {touch_at} ms after it"
                    );
                    assert_eq!(world.coverage.weight_stops, 1, "{what}: a weight stop");
                    let cup = world.true_cup_g();
                    assert!(cup < 42.0, "{what}: stopped at a true {cup} g of 36");
                }
            }
        }
    }
    assert_eq!(runs, 108);
}

/// REVIEW-454 Q2: a scale silent for 3 to 8 s from the start of a shot
/// comes back to a cup already filling, and a 3 to 5 g touch lands 0.2 to 2 s
/// later. The step is inside the 10 Hz band, so it reads as coffee, but no
/// more than the band's known limit allows. The lead's flow doesn't count it:
/// on the few readings since the return it read as 8 g/s, and the lead
/// stopped an 18 g shot at a true 10.6 g.
#[test]
fn a_touch_inside_the_band_after_a_return_doesnt_stop_early() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        ..De1Params::default()
    };
    let mut runs = 0;
    for silence_ms in [3_000u64, 5_000, 8_000] {
        for gap_ms in [200u64, 500, 1_000, 2_000] {
            for (grams, ms) in [(3.0f32, 1_300u64), (4.0, 1_300), (4.0, 500), (5.0, 1_300)] {
                for target in [18.0f32, 36.0] {
                    runs += 1;
                    let ops = [
                        Op::Advance { ms: 100_000 },
                        Op::AppStart { yield_g: target },
                        Op::Scale(ScaleMode::Stall),
                        Op::Advance { ms: silence_ms },
                        Op::Scale(ScaleMode::Healthy),
                        Op::Advance { ms: gap_ms },
                        Op::Scale(ScaleMode::Bump { grams, ms }),
                        Op::Advance { ms: 90_000 },
                    ];
                    let mut world = World::new(params, 0.0, 5_000, false, false);
                    for op in &ops {
                        world.apply(op);
                    }
                    let broken: Vec<_> = world
                        .violations
                        .iter()
                        .filter(|v| v.invariant.status() == Status::Enforced)
                        .collect();
                    assert!(
                        broken.is_empty(),
                        "silent {silence_ms} ms, {grams} g for {ms} ms {gap_ms} ms after, \
                         {target} g: {broken:?}"
                    );
                }
            }
        }
    }
    assert_eq!(runs, 96);
}

/// REVIEW-451 N2: the user's Stop, owed after a live split while the core
/// last heard the old flow's `Ending`, is retried into what the split found.
/// The split is a new flow to the core, so the old flow's wind-down doesn't
/// make the retry a stop while winding down (I2).
#[test]
fn a_stop_retried_after_a_split_is_not_one_while_winding_down() {
    let case = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::Prompt,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 0.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: vec![
            Op::GroupHead(MachineState::Espresso),
            Op::LoseWrites(5),
            Op::Advance { ms: 24_200 },
            Op::LoseStates(1),
            Op::Advance { ms: 1_000 },
            Op::LoseStates(2),
            Op::GroupHead(MachineState::Espresso),
            Op::LoseStates(2),
            Op::Advance { ms: 1_600 },
            Op::UserStop,
            Op::Advance { ms: 100 },
        ],
    };
    let world = run(&case);
    assert!(world.coverage.replaced >= 1, "the split");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// No preinfusion and no `Ending`: the reviews' probe machine.
fn bare_world() -> World {
    World::new(
        De1Params {
            preinfusion: false,
            ending: Ending::None,
            ..De1Params::default()
        },
        0.0,
        5_000,
        false,
        false,
    )
}

/// REVIEW-433 R1, the converse of #427: shot A's samples, heard before the
/// reconnected link's first state, carry it from frame 0 to frame 1. The user
/// stops it, its end is lost, the link drops again and shot B begins on
/// frame 0. A sample before the first state still raises the frame, so B is
/// a new session, with no poured volume and its own auto-stop (I20).
#[test]
fn samples_before_the_first_state_still_raise_the_frame() {
    let mut world = bare_world();
    for op in [
        Op::SetProfileTarget(None),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 10_000 },
        Op::LinkDown { ms: 1_000 },
        Op::LoseStates(2),
        Op::Advance { ms: 1_500 },
        Op::Advance { ms: 20_000 },
        Op::UserStop,
        Op::Advance { ms: 2_000 },
        Op::LinkDown { ms: 5_000 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 6_000 },
        Op::Advance { ms: 10_000 },
    ] {
        world.apply(&op);
    }
    assert_eq!(world.coverage.replaced, 1, "B is a new session");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// REVIEW-433 R4 (B1): shot A's samples, then shot B's, all heard on a link
/// whose states are lost. The user stops B, the write is lost, and the link
/// drops and comes back with B still pouring on frame 0, lower than A's. The
/// core can't tell B from a shot begun during the outage, so the owed Stop
/// carries into the new session and goes out (I1).
#[test]
fn a_stop_owed_on_samples_with_no_state_survives_a_lower_frame() {
    let mut world = bare_world();
    for op in [
        Op::SetProfileTarget(None),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 25_000 },
        Op::LinkDown { ms: 1_000 },
        Op::LoseStates(5),
        Op::Advance { ms: 1_500 },
        Op::Advance { ms: 40_000 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 3_000 },
        Op::LoseWrites(1),
        Op::UserStop,
        Op::Advance { ms: 500 },
        Op::LinkDown { ms: 1_000 },
        Op::Advance { ms: 2_000 },
    ] {
        world.apply(&op);
    }
    assert_ne!(world.de1.state, MachineState::Espresso, "B was stopped");
    world.apply(&Op::Advance { ms: 5_000 });
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// REVIEW-433 R2, #427 on a live link: espresso A's end and a hot-water
/// pour's states are lost with no drop between, so the hot water is heard as
/// A's samples, on frame 0, on a link that's up. The user's Stop lands on it.
/// Then a drop, and a new espresso: it starts with no poured volume and its
/// own auto-stop (I20).
#[test]
fn a_flow_heard_on_a_lower_frame_on_a_live_link_is_a_new_session() {
    let mut world = bare_world();
    for op in [
        Op::SetProfileTarget(None),
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 40_000 },
        Op::LoseStates(3),
        Op::Advance { ms: 25_000 },
        Op::GroupHead(MachineState::HotWater),
        Op::UserStop,
        Op::Advance { ms: 2_700 },
        Op::LinkDown { ms: 6_500 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 10_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// REVIEW-433 gap (2): shot A's Idle and shot B's two heating reports are
/// lost on a link that stays up, so B is first heard pouring, as A's session.
/// B's first sample, on a lower frame than A's, opens B's own session: no
/// pour, auto-stop clock or tare from A (I20).
#[test]
fn a_shot_whose_start_was_lost_on_a_live_link_is_its_own_session() {
    let mut world = bare_world();
    world.apply(&Op::SetProfileTarget(None));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    while world.de1.frame < 2 {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::LoseStates(3));
    while world.de1.state != MachineState::Idle {
        world.apply(&Op::Advance { ms: 100 });
    }
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 60_000 });
    assert_eq!(world.coverage.replaced, 1, "B is a new session");
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// 2026-11-23 (CI run 45181334811): a 6 g bump drawn on the instant a slow
/// scale (one reading every 1.2 s) turned healthy. Its first reading is the
/// first after the pace's last gap, so the load landed while the scale wasn't
/// reporting: §3.5's known limit for a bump on a slow scale. The 6 g read as
/// coffee, the gate opened on it, the bump's lift refused weight, and the
/// estimate, counting from a `last` that carried the 6 g, stopped the 36 g
/// shot at a true 28.8 g, the top of the limit's documented 24.8 to 28.8 g.
///
/// The generator no longer draws that shape
/// ([`without_slow_scale_disturbances`]). This pins what each gap of 10 Hz
/// readings before the bump does, since some of it no invariant judges
/// (REVIEW-553 S1). Since X13 the core refuses a 1.2 s scale for
/// stop-on-weight, so the gate never opens on the slow pace:
/// - 0 ms to 1.1 s: the gate is still shut when the bump lands, so the bump
///   refuses weight before the gate, the session goes `Blind`, and the 114 ml
///   backstop ends the shot at a true 63.6 g. Not early, so I13 holds; late,
///   but I22 skips a bumped scale and a refused one, so nothing else judges
///   it. (Before X13 the gate opened on the slow readings at about 16 g,
///   §3.5's F1, and up to 1 s of 10 Hz readings stopped near target.)
/// - 2 s: the same since REVIEW-762 MF1. The refusal holds for the session
///   once coffee was read while the scale was slow, so the 10 Hz readings
///   never open the gate (it used to open and stop on the estimate at 34.8 g).
///
/// A core change that moves any of these shows here. The generator rule stays
/// for now; whether the slow pace stays in the model at all is the slow-scale
/// audit's to decide.
#[test]
fn a_bump_as_a_slow_scale_turns_healthy_stops_near_target() {
    let case = |gap_ms: Option<u64>, grams: f32| Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::Prompt,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 50.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: Some(Pace {
            mode: ScaleMode::Sparse { every_ms: 1_200 },
            stall_at_g: None,
        }),
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: [
            Op::UserStop,
            Op::Advance { ms: 100 },
            Op::Advance { ms: 200 },
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 8_900 },
            Op::Advance { ms: 24_300 },
            Op::Scale(ScaleMode::Healthy),
        ]
        .into_iter()
        .chain(gap_ms.map(|ms| Op::Advance { ms }))
        .chain([
            Op::Scale(ScaleMode::Bump { grams, ms: 1_200 }),
            Op::Advance { ms: 100 },
        ])
        .collect(),
    };
    let one_stop = |world: &World| -> (StopReason, f32) {
        assert_eq!(world.stops.len(), 1, "{:?}", world.stops);
        world.stops[0]
    };

    // Refused while slow (X13), and the refusal holds once the pace is back
    // (REVIEW-762 MF1: coffee was read while it was slow), so whatever the gap
    // before the bump, the backstop ends the shot, late.
    for (gap_ms, grams) in [
        (None, 6.0),
        (None, 8.0),
        (Some(100), 6.0),
        (Some(500), 6.0),
        (Some(1_000), 6.0),
        (Some(1_100), 6.0),
        (Some(2_000), 6.0),
    ] {
        let world = run(&case(gap_ms, grams));
        let (reason, poured) = one_stop(&world);
        let what = format!("{gap_ms:?} ms, {grams} g");
        assert_eq!(
            reason,
            StopReason::Volume,
            "{what}: the backstop, the gate still shut"
        );
        assert!((63.0..=64.5).contains(&poured), "{what}: {poured} g");
        assert!(
            world.violations.is_empty(),
            "{what}: {:?}",
            world.violations
        );
    }
    // The generator draws the bump only once the scale has read at 10 Hz.
    let drawn = without_slow_scale_disturbances(true, case(None, 6.0).ops);
    assert!(
        !drawn
            .iter()
            .any(|op| matches!(op, Op::Scale(ScaleMode::Bump { .. })))
    );
    let drawn = without_slow_scale_disturbances(true, case(Some(100), 6.0).ops);
    assert!(
        drawn
            .iter()
            .any(|op| matches!(op, Op::Scale(ScaleMode::Bump { .. })))
    );
}

/// REVIEW-553 F2: on a 10 Hz scale, a stall of 1.6 s or 1.8 s and then a 7 g
/// bump returns a reading on the core's band edge (17.4 g on a band of 17.4 g).
/// The core accepted it as coffee, and the estimate stopped the 36 g shot at a
/// true 27.6 g; the oracle, rebuilding the band from the true cup, had called
/// the reading refused and so judged the stop: I13, in 58 of 2,196 such cases
/// (stall start 30.0 to 36.0 s, 1 to 2 s, 5 to 10 g). Inside the oracle's
/// `BAND_AMBIGUITY_G` the load counts as unseen, §3.5's limit for a load that
/// lands while the scale isn't reporting. Since #748 the bump's lift, seen on
/// a live reading, comes out of `last`, so the estimate stops near target, and
/// the oracle judges the session again once the load is off.
#[test]
fn a_bump_on_the_return_bands_edge_comes_out_of_last_when_it_lifts() {
    for (start_ms, stall_ms) in [(30_300, 1_600), (30_300, 1_800), (30_700, 1_600)] {
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops: vec![
                Op::UserStop,
                Op::Advance { ms: 100 },
                Op::Advance { ms: 200 },
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: start_ms - 300 },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: stall_ms },
                Op::Scale(ScaleMode::Bump {
                    grams: 7.0,
                    ms: 1_200,
                }),
                Op::Advance { ms: 100 },
            ],
        };
        let world = run(&case);
        assert_eq!(
            world.coverage.unseen_loads, 1,
            "{start_ms}/{stall_ms}: counted unseen"
        );
        assert!(
            world.violations.is_empty(),
            "{start_ms}/{stall_ms}: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, StopReason::EstimatedWeight, "{start_ms}/{stall_ms}");
        assert!(
            (33.0..=40.0).contains(&grams),
            "{start_ms}/{stall_ms}: a true {grams} g"
        );
    }
}

/// The 2026-11-25 scheduled run (seed 21b31f38): auto-tare off, the scale
/// stalls as an espresso opens on its 0 g, and comes back 6 g heavier in
/// preheat. The core's shot-start reset forgot the user's zero, so that
/// reading started the step detector afresh and the 6 g read as coffee: a
/// weight stop at a true 29 g of 36, which I13 caught. Not a regression: the
/// same at v0.11.0. The detector now judges it from the zero, so the load
/// settles into the zero and the shot stops on target. On a slow scale that
/// never read before the open (the seed's other shrink) the first reading is
/// the user's zero: 6 g refuses the weight stop.
#[test]
fn a_load_in_a_stall_across_an_auto_tare_off_open_is_judged() {
    let case = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 2,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1_000,
        },
        headspace_ml: 50.0,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops: vec![
            Op::Advance { ms: 100 },
            Op::Advance { ms: 100 },
            Op::Scale(ScaleMode::Stall),
            Op::Advance { ms: 100 },
            Op::GroupHead(MachineState::Espresso),
            Op::SetAutoTare(false),
            Op::Advance { ms: 100 },
            Op::LinkDown { ms: 19_100 },
            Op::Advance { ms: 100 },
            Op::Scale(ScaleMode::StepUp { grams: 6.0 }),
            Op::Advance { ms: 100 },
        ],
    };
    let slow = Case {
        pace: Some(Pace {
            mode: ScaleMode::Sparse { every_ms: 1_300 },
            stall_at_g: None,
        }),
        ops: [&case.ops[..3], &[Op::Advance { ms: 100 }], &case.ops[3..]].concat(),
        ..case.clone()
    };
    for (name, case, stop) in [("10 Hz", &case, true), ("slow", &slow, false)] {
        let world = run(case);
        let broken: Vec<String> = world
            .violations
            .iter()
            .filter(|v| v.invariant.status() == Status::Enforced)
            .map(ToString::to_string)
            .collect();
        assert!(broken.is_empty(), "{name}: {broken:#?}");
        let weight = world
            .stops
            .iter()
            .find(|(reason, _)| *reason == StopReason::Weight);
        if stop {
            let (_, cup) = weight.expect("a weight stop");
            assert!((33.0..39.0).contains(cup), "{name}: a true {cup} g");
        } else {
            assert!(weight.is_none(), "{name}: {:?}", world.stops);
        }
    }
}

/// CI's model job on #698 (a new seed, 2026-12-03; not a regression: the
/// same at v0.11.0). A 5 g load set down on the still-empty cup 9.2 s into a
/// 36 g espresso with 50 ml of headspace, then a re-zero once coffee reaches
/// the cup. The load settled at 5 g, inside the empty cup's range, so rule (b)
/// took it for a load leaving and kept the zero: the 5 g read as coffee. The
/// gate opened on it, the re-zero refused weight, and the estimate, counting
/// from a `last` 5 g heavy and short by its lead, stopped the shot at a true
/// 29.8 g (I13). With no re-zero the weight leg stopped at a true 30.0 g, on
/// I13's edge. Since #753 step 2 the load is a step in the pour before the
/// gate, so the shot is blind from it, and the backstop ends it whatever the
/// re-zero does.
#[test]
fn a_light_load_on_the_empty_cup_before_the_gate_ends_on_the_backstop() {
    // (re-zero this long after the load, the stop it gets)
    let runs = [
        (Some(18_900), StopReason::Volume),
        (None, StopReason::Volume),
        (Some(21_000), StopReason::Volume),
    ];
    for (rezero, expected) in runs {
        let mut ops = vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 9_200 },
            Op::Scale(ScaleMode::StepUp { grams: 5.0 }),
            Op::Advance {
                ms: rezero.unwrap_or(18_900),
            },
        ];
        if rezero.is_some() {
            ops.push(Op::Scale(ScaleMode::Rezero));
        }
        ops.push(Op::Advance { ms: 100 });
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops,
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{rezero:?}: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, expected, "{rezero:?}");
        if reason != StopReason::Volume {
            assert!(
                (33.0..40.0).contains(&grams),
                "{rezero:?}: stopped at a true {grams} g"
            );
        }
    }
}

/// A case for #711's regressions: no preinfusion, no ending, 200 ms tares.
fn case_711(
    heating_ms: u64,
    headspace_ml: f32,
    pace: Option<Pace>,
    untared_cup_g: Option<f32>,
    ops: Vec<Op>,
) -> Case {
    Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms,
        },
        headspace_ml,
        lane_timeout_ms: 5_000,
        read_only: false,
        pre_flush: false,
        pace,
        untared_cup_g,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: Vec::new(),
        ops,
    }
}

/// #711 (b), from the model (seed `cc 4d1c11e4…`; on main too). Auto-tare
/// off, and the core attaches while the espresso heats: the session opens
/// before the scale connects, and with no scale the user's zero stood. The
/// scale's first reading was an 8 g bump, which was never checked against
/// that zero; the step detector then took the bump's lift and a 6 g load set
/// down for coffee, and the weight stop fired at a true 27.0 g of 36. A scale
/// that connects after the open now has its first reading checked as at the
/// open: over 5 g, weight is off for the session, and the backstop ends it.
#[test]
fn a_scale_connected_after_an_auto_tare_off_open_is_checked() {
    let world = run(&case_711(
        1_000,
        50.0,
        None,
        None,
        vec![
            Op::SetAutoTare(false),
            Op::GroupHead(MachineState::Espresso),
            Op::Attach,
            Op::Scale(ScaleMode::Bump {
                grams: 8.0,
                ms: 1_800,
            }),
            Op::Advance { ms: 2_400 },
            Op::Scale(ScaleMode::StepUp { grams: 6.0 }),
            Op::Advance { ms: 100 },
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
}

/// #711 (c), from the model (seed `cc 5672a23f…`; on main too, shrunk by
/// hand). DE1 samples stop for 8.6 s from 3 s into the pour, so the gate can't
/// pair a `last` and the session stays `Tared`. The scale stalls at a true
/// 14 g and comes back 1.3 s later with 87 g on the cup, which read as coffee:
/// the weight stop fired at a true 15.8 g of 36. A return the returning check
/// can't judge now gets the step band across the gap, and one past both it
/// and what the poured water can put in the cup is a disturbance: `Blind`,
/// and the backstop ends the shot.
#[test]
fn a_return_no_pour_could_make_is_a_disturbance_before_the_gate() {
    let world = run(&case_711(
        1_000,
        0.0,
        None,
        None,
        vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 3_000 },
            Op::MuteSamples { ms: 8_600 },
            Op::Advance { ms: 5_000 },
            Op::Scale(ScaleMode::Stall),
            Op::Advance { ms: 1_300 },
            Op::Scale(ScaleMode::StepUp { grams: 87.0 }),
            Op::Advance { ms: 100 },
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
}

/// #711 (d), from the model (seed `cc c8793f63…`; on main too, shrunk by
/// hand). A pulsing scale reads 0 g while the cup fills, so the session stays
/// `Tared`, then comes back with 165 g on the cup. The spike gate let the
/// plateau through on its third reading, unjudged, and the weight stop fired
/// at a true 23.4 g of 36. Now the plateau is a step past the band and past
/// what the pour can put in the cup: `Blind`, and the backstop.
#[test]
fn a_plateau_after_a_scale_that_read_zero_is_a_disturbance() {
    let pace = Pace {
        mode: ScaleMode::Pulse {
            on_ms: 900,
            off_ms: 1_100,
        },
        stall_at_g: Some(14.0),
    };
    let world = run(&case_711(
        6_000,
        50.0,
        Some(pace),
        Some(30.0),
        vec![
            Op::GroupHead(MachineState::Espresso),
            Op::AppStart { yield_g: 36.0 },
            Op::Scale(ScaleMode::TransientZero),
            Op::Advance { ms: 42_900 },
            Op::Scale(ScaleMode::Healthy),
            Op::Scale(ScaleMode::StepUp { grams: 165.0 }),
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
}

/// #711 (e), from #715's review (seed `cc f1ddce4b…`; on main too). A scale
/// connects and stalls before the shot, so the shot-start tare never reaches
/// it, and its wait times out with no readings. The scale's first reading
/// comes 3.5 s into the flow with 31 g on the cup, just after the untared
/// guard's 3 s window closed, and read as coffee: a weight stop at a true
/// 9.6 g of 36. A scale's first reading since it connected now meets the
/// guard as one arriving mid-shot does, so a reading over the target settles
/// or turns the weight stop off. The same with the link dead by then.
#[test]
fn a_scales_first_reading_mid_shot_meets_the_untared_guard() {
    for silent_ms in [4_400, 8_400] {
        let world = run(&case_711(
            1_000,
            0.0,
            None,
            None,
            vec![
                Op::ScaleDisconnect,
                Op::ScaleConnect,
                Op::Scale(ScaleMode::Stall),
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: silent_ms },
                Op::Scale(ScaleMode::StepUp { grams: 31.0 }),
                Op::Advance { ms: 100 },
            ],
        ));
        assert!(
            world.violations.is_empty(),
            "{silent_ms} ms: {:?}",
            world.violations
        );
        assert!(
            world.stops.iter().all(|&(reason, grams)| {
                !matches!(reason, StopReason::Weight | StopReason::EstimatedWeight) || grams >= 33.0
            }),
            "{silent_ms} ms: {:?}",
            world.stops
        );
    }
}

/// #706, from the model while reviewing #703 (I4; on main too). A shot runs
/// with no scale, showing "no scale". At 21.3 s a scale connects and never
/// sends a reading, and the DE1 link drops for 6.8 s at the same moment. The
/// session is `Unknown` and the link `Silent`, which is `Pending`: no leg and
/// no reason, as a blip shows nothing. The link turns `Dead` 6 s after the
/// connect, but with no DE1 samples only a tick could see it, and the 1 s tick
/// saw it at 27.9 s: 6.6 s unguarded, past I4's 6.5 s. The core now asks for a
/// tick at the dead timeout. Each connect time puts it at another point
/// between two regular ticks. #716's review: the link may also drop later,
/// after the tick that asked for the wake and before the deadline (5.8 s
/// after the connect), and the wake must still land: the shells no longer
/// cancel it on a drop.
#[test]
fn a_silent_scale_connected_mid_flow_is_judged_dead_on_time() {
    let cases = [
        (20_000, 0),
        (20_200, 0),
        (20_500, 0),
        (20_900, 0),
        (20_200, 5_800),
    ];
    for (at, drop_after) in cases {
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 50.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops: vec![
                Op::ScaleDisconnect,
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: at },
                Op::ScaleConnect,
                Op::Scale(ScaleMode::Silent),
                Op::Advance { ms: drop_after },
                Op::LinkDown { ms: 6_800 },
                Op::Advance { ms: 10_000 },
            ],
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{at} {drop_after}: {:?}",
            world.violations
        );
    }
}

/// #705, from the model while reviewing #703 (seed `cc 9f49d029…`; on main
/// too). A 6 g bump is on the cup when the shot-start tare lands, so the tare
/// zeroes it in; it lifts, and the step detector moves the zero back by 6 g.
/// Then, in early flow, before the gate, the scale reconnects reading from
/// another zero, the empty cup's. The core kept the old virtual zero, so 6 g
/// of nothing read as coffee and the weight stop fired at a true 29.0 g of
/// 36. A connect before the gate with a virtual zero in force now refuses
/// weight for the session: the backstop ends the shot, late but not early.
#[test]
fn a_scale_reconnected_before_the_gate_drops_a_virtual_zero() {
    for (preinfusion, ending) in [(false, Ending::None), (true, Ending::Prompt)] {
        let case = Case {
            params: De1Params {
                preinfusion,
                ending,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 6_000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops: vec![
                Op::SetAutoTare(false),
                Op::GroupHead(MachineState::Espresso),
                Op::Scale(ScaleMode::Bump {
                    grams: 6.0,
                    ms: 600,
                }),
                Op::Advance { ms: 6_400 },
                Op::ScaleDisconnect,
                Op::ScaleConnect,
            ],
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{preinfusion}: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(
            reason,
            StopReason::Volume,
            "{preinfusion}: a true {grams} g"
        );
        assert!(grams >= 36.0, "{preinfusion}: stopped at a true {grams} g");
    }
}

/// #705 after the gate, from #715's review (on main too). A virtual zero, a
/// gate opened at 9.0 s so the session has a `last`, then a reconnect: with a
/// 1.5 s gap the returning check's band (`last + 1.5 × poured + 5 g`) took
/// 9.6 g to 18.8 g, the old zero's 6 g included, and the weight stop fired at
/// a true 29.2 g of 36. A connect with a software zero in force refuses
/// weight, and after the gate the estimate finishes from `last`. Since X30
/// only auto-tare off makes a preheat virtual zero (a cup set down after
/// start); with auto-tare on, the same bump lifted below its tare's zero is
/// blind at first flow, before the reconnect matters.
#[test]
fn a_scale_reconnected_after_the_gate_drops_a_virtual_zero() {
    for gap_ms in [1_500, 0] {
        let mut ops = vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Scale(ScaleMode::Bump {
                grams: 6.0,
                ms: 600,
            }),
            Op::Advance { ms: 8_400 },
            Op::ScaleDisconnect,
        ];
        if gap_ms > 0 {
            ops.push(Op::Advance { ms: gap_ms });
        }
        ops.push(Op::ScaleConnect);
        let case = Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 3_000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 200,
            ghc_info: Some(0),
            ledger: Vec::new(),
            ops,
        };
        let world = run(&case);
        assert!(
            world.violations.is_empty(),
            "{gap_ms} ms: {:?}",
            world.violations
        );
        // X30: the bump lifts in preheat, below the zero its shot-start tare
        // took, and no re-tare fixes that: blind at first flow, before the
        // reconnect matters. Late, never early.
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, StopReason::Volume, "{gap_ms} ms: a true {grams} g");
        assert!(grams >= 36.0, "{gap_ms} ms: a true {grams} g");
    }
}

/// The same #705 reconnect after the gate on the path that still makes a
/// preheat virtual zero (X31): auto-tare off, a 6 g load set down in preheat
/// settles into it, the gate opens, and the scale reconnects. Weight is
/// refused as re-zeroed, and the estimate finishes from `last` near 36 g.
#[test]
fn an_auto_tare_off_reconnect_after_the_gate_drops_a_virtual_zero() {
    for gap_ms in [1_500, 0] {
        let mut ops = vec![
            Op::SetAutoTare(false),
            Op::GroupHead(MachineState::Espresso),
            Op::Advance { ms: 500 },
            Op::Load {
                grams: 6.0,
                ms: None,
            },
            Op::Advance { ms: 8_400 },
            Op::ScaleDisconnect,
        ];
        if gap_ms > 0 {
            ops.push(Op::Advance { ms: gap_ms });
        }
        ops.push(Op::ScaleConnect);
        let world = run(&case_711(3_000, 0.0, None, None, ops));
        assert!(
            world.violations.is_empty(),
            "{gap_ms} ms: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(
            reason,
            StopReason::EstimatedWeight,
            "{gap_ms} ms: a true {grams} g"
        );
        assert!(
            (33.0..40.0).contains(&grams),
            "{gap_ms} ms: a true {grams} g"
        );
    }
}

/// #717, from #715's review (on main too). In preheat a 12 g bump comes and
/// goes, the scale reconnects, and a 6 g bump follows. The step detector
/// judged the new link's first reading against the old link's last, so the
/// second bump's settle measured from a stale level and the zero latched at
/// -18 g instead of -6: the weight stop fired at a true 23.0 g of 36 (27.0 g
/// and 29.0 g after an 8 g and a 6 g first bump). A disconnect now drops the
/// detector's last reading, and a tare that lands drops a settle in flight.
#[test]
fn a_preheat_reconnect_judges_the_new_link_on_its_own() {
    for first in [12.0, 8.0, 6.0] {
        let world = run(&case_711(
            6_000,
            0.0,
            None,
            None,
            vec![
                Op::SetAutoTare(false),
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: 1_000 },
                Op::Scale(ScaleMode::Bump {
                    grams: first,
                    ms: 300,
                }),
                Op::Advance { ms: 500 },
                Op::ScaleDisconnect,
                Op::ScaleConnect,
                Op::Advance { ms: 500 },
                Op::Scale(ScaleMode::Bump {
                    grams: 6.0,
                    ms: 600,
                }),
            ],
        ));
        assert!(
            world.violations.is_empty(),
            "{first} g: {:?}",
            world.violations
        );
        let (reason, grams) = world.stops[0];
        assert_eq!(reason, StopReason::Weight, "{first} g: a true {grams} g");
        assert!((33.0..40.0).contains(&grams), "{first} g: a true {grams} g");
    }
}

/// #726's review: the stale zero #715 re-judges in preheat. A 6 g bump is on
/// the cup when the shot-start tare lands; it lifts, and the scale reconnects
/// before flow, on the empty cup's zero. Resetting the step detector on every
/// disconnect once left the stale zero standing, and the shot stopped at a
/// true 29.0 g. Since X30 the lift is an anomaly no re-tare resolves (the
/// scale reads below its zero), and a preheat reconnect is blind anyway: the
/// shot ends late, on volume.
#[test]
fn a_preheat_reconnect_re_judges_a_stale_zero() {
    let world = run(&case_711(
        6_000,
        0.0,
        None,
        None,
        vec![
            Op::GroupHead(MachineState::Espresso),
            Op::Scale(ScaleMode::Bump {
                grams: 6.0,
                ms: 600,
            }),
            Op::Advance { ms: 3_000 },
            Op::ScaleDisconnect,
            Op::ScaleConnect,
        ],
    ));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    // X30: the lift leaves the scale below its zero, which no re-tare fixes,
    // and the reconnect is in preheat: blind at first flow, late.
    let (reason, grams) = world.stops[0];
    assert_eq!(reason, StopReason::Volume, "a true {grams} g");
    assert!(grams >= 36.0, "a true {grams} g");
}

/// #674: a flow-multiplier write held in the shell's lane lands after a
/// group-head shot began: that shot has no `C_shot` (I25), and no write went
/// out of the core while it ran or before the machine was heard Idle (I24).
#[test]
fn a_flow_write_landing_in_a_shot_leaves_its_multiplier_unknown() {
    let mut world = plain_world();
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::SwitchProfile);
    // The write goes out after the profile's upload; catch it in the lane.
    while world.coverage.flow_writes == 0 {
        world.apply(&Op::Advance { ms: 100 });
        assert!(world.now_ms() < 20_000, "a flow write");
    }
    world.apply(&Op::DelayWrite { ms: 2_500 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 4_000 });
    assert_eq!(
        world.coverage.flow_writes_in_shot, 1,
        "{:?}",
        world.coverage
    );
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #674: a profile switch during a flow and across a link drop: no write
/// until the machine is heard Idle on a live link (I24).
#[test]
fn a_profile_switch_mid_flow_or_offline_waits_for_a_quiet_link() {
    let mut world = plain_world();
    world.apply(&Op::GroupHead(MachineState::Steam));
    world.apply(&Op::Advance { ms: 500 });
    world.apply(&Op::SwitchProfile);
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::LinkDown { ms: 2_000 });
    world.apply(&Op::SwitchProfile);
    world.apply(&Op::Advance { ms: 60_000 });
    world.apply(&Op::AppRequest(MachineState::HotWater));
    world.apply(&Op::SwitchProfile);
    world.apply(&Op::Advance { ms: 60_000 });
    // b's write never went (a flow, then no link); back on a, the DE1 holds
    // a's ×1.00 already; then b's goes out once the hot water is over.
    assert_eq!(world.coverage.flow_writes, 1, "{:?}", world.coverage);
    assert_eq!(world.flow_cal_view().read_back, Some(1400));
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #659 / #740: an aborted shot keeps this cup, and the next, kept shot runs
/// it. Pinned so the PR gate (256 cases) catches a core that ends the cup on
/// any `ShotCompleted`, not only a kept one: that core stops the second shot
/// at the profile's 36 g instead of the dialled 60 g (I13). The aborted shot
/// runs with no scale, so the oracle knows it was aborted (the core weighed
/// nothing) without calling its weight.
#[test]
fn an_aborted_shot_keeps_the_cup_for_the_kept_shot_after_it() {
    let mut world = plain_world();
    world.apply(&Op::ScaleDisconnect);
    world.apply(&Op::Dial(Some(60.0)));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 3_000 });
    world.apply(&Op::UserStop);
    world.apply(&Op::Advance { ms: 5_000 });
    world.apply(&Op::ScaleConnect);
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(world.coverage.weight_stops >= 1, "{:?}", world.coverage);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

// ---- #675: the weight estimate's learned retention -------------------------

/// The sim machine's serial (`World::reconnect_identity`).
const SIM_SERIAL: u32 = 1790;

/// A weighed 18 g shot in the ledger: `v_ml` reached the puck, the scale
/// settled at `settled_g`.
fn weighed_row(i: usize, v_ml: f32, settled_g: f32) -> de1_domain::flow_calibration::LedgerRow {
    use de1_domain::flow_calibration::{LedgerRow, RULE_VERSION, RowOutcome};
    LedgerRow {
        shot_id: format!("bad-{i}"),
        seq: 0,
        profile_id: Some("model-profile".into()),
        profile_fingerprint: Some("fp".into()),
        beverage_type: de1_domain::BeverageType::Espresso,
        fw_build: Some(1352),
        scale_model: Some("Bookoo".into()),
        c_shot: Some(1.0),
        rule_version: RULE_VERSION,
        outcome: RowOutcome::Ideal(1.0),
        window: None,
        v_cup_ml: v_ml,
        settled_g: Some(settled_g),
        dose_g: Some(18.0),
        scale_trusted_whole_shot: true,
    }
}

/// A no-scale shot on a machine whose puck and group keep 22 g (Decenza's
/// default says 23.1 g at 18 g: its estimate is honest to a gram), stopping
/// on the estimate, after the ledger gets `rows`. Returns the world after.
fn no_scale_shot_after(rows: &[de1_domain::flow_calibration::LedgerRow]) -> World {
    no_scale_shot_keeping(22.0, rows)
}

/// [`no_scale_shot_after`] on a machine whose puck and group keep
/// `headspace_ml`.
fn no_scale_shot_keeping(
    headspace_ml: f32,
    rows: &[de1_domain::flow_calibration::LedgerRow],
) -> World {
    let mut world = World::new(De1Params::default(), headspace_ml, 5_000, false, false);
    let (mut ledger, _) =
        de1_domain::flow_calibration::FlowCalibrationState::load_json(Some(&world.ledger_json()));
    for row in rows {
        ledger.append(SIM_SERIAL, row.clone());
    }
    world.load_ledger(&ledger.to_json());
    world.apply(&Op::Advance { ms: 2_000 });
    world.apply(&Op::ScaleDisconnect);
    world.set_flow_estimate_stop(true);
    world.apply(&Op::Advance { ms: 1_000 });
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    world
}

/// The true cup at the shot's flow-estimate stop.
fn estimate_stop_g(world: &World) -> f32 {
    assert_eq!(world.coverage.flow_estimate_stops, 1, "{:?}", world.stops);
    world
        .stops
        .iter()
        .find(|(r, _)| *r == StopReason::FlowEstimate)
        .map(|(_, g)| *g)
        .expect("a flow-estimate stop")
}

/// #675, #778: bad weighings never stop a no-scale shot early. With no
/// ledger that can say, the water leg takes the top of the range (0.95 ×
/// dose + 15 g); a ledger that disagrees with itself bounds nothing, and one
/// that agrees bounds what its shots kept, never under Decenza's. I13 judges
/// the stop on the sim's true cup.
#[test]
fn a_refit_on_bad_weighings_never_stops_a_no_scale_shot_early() {
    let default = no_scale_shot_after(&[]);
    let default_g = estimate_stop_g(&default);
    assert!(default.violations.is_empty(), "{:?}", default.violations);
    assert!(
        (36.0..50.0).contains(&default_g),
        "the default stops past 36 g, not before: {default_g}"
    );
    // Outliers: a scale that read the cup and its saucer, settling far above
    // what poured (each says the group keeps under nothing), and a few
    // stalled scales that settled at a few grams.
    let mut outliers: Vec<_> = (0..17).map(|i| weighed_row(i, 50.0, 60.0)).collect();
    outliers.extend((17..20).map(|i| weighed_row(i, 60.0, 4.0)));
    // A scale that stalled on every shot: each settled at 10 g, so the fit
    // reads a group that keeps a lot.
    let stalls: Vec<_> = (0..20).map(|i| weighed_row(i, 60.0, 10.0)).collect();
    // One wild row amid honest ones (the machine keeps its 22 g).
    let mut one_wild: Vec<_> = (0..19)
        .map(|i| {
            let settled = 36.0 + (i % 3) as f32;
            weighed_row(i, settled + 22.0, settled)
        })
        .collect();
    one_wild.push(weighed_row(19, 40.0, 300.0));
    for (name, rows) in [
        ("outliers", outliers),
        ("stalls", stalls),
        ("one wild", one_wild),
    ] {
        let world = no_scale_shot_after(&rows);
        let grams = estimate_stop_g(&world);
        assert!(
            world.violations.is_empty(),
            "{name}: {:?}",
            world.violations
        );
        // #675's guarantee, kept: never earlier than Decenza's default would
        // have stopped. That one stopped once the water less 0.95 × 18 + 6 g
        // reached 36 g, less its look-ahead (under 1 g at the sim's flow);
        // on this 22 ml machine, a true 37.1 g less that. The bound's floor
        // and the estimate's own keep (the max guard) are both at least
        // Decenza's, so no ledger path skips it.
        let decenza_g = 36.0 + 0.95 * 18.0 + 6.0 - 22.0 - 1.0;
        assert!(
            grams >= decenza_g,
            "{name}: stopped at a true {grams} g, Decenza's default at {decenza_g} g ({:?})",
            world.retention_view()
        );
        let view = world.retention_view();
        assert!(view.base_in_use_g >= 6.0, "{name}: {view:?}");
    }
}

/// #675, #778: honest weighings of a machine that keeps more than Decenza's
/// default (28 g at 18 g: a 10.9 g base) teach the refit, and the water leg
/// stops on what they kept plus the margin: past the target by about the
/// margin, never before it. The default (0.95 × 18 + 15 = 32.1 g) covers
/// the 28 g too.
#[test]
fn an_honest_refit_moves_the_stop_to_the_true_cup() {
    let honest: Vec<_> = (0..20)
        .map(|i| {
            let settled = 36.0 + (i % 3) as f32;
            weighed_row(i, settled + 28.0, settled)
        })
        .collect();
    let default = no_scale_shot_keeping(28.0, &[]);
    let learned = no_scale_shot_keeping(28.0, &honest);
    let (default_g, learned_g) = (estimate_stop_g(&default), estimate_stop_g(&learned));
    let view = learned.retention_view();
    assert!(view.fit.adopted, "{view:?}");
    assert!((view.base_in_use_g - 10.9).abs() < 0.3, "{view:?}");
    assert!(
        (36.0..43.0).contains(&learned_g),
        "learned {learned_g} g, default {default_g} g"
    );
    assert!((36.0..43.0).contains(&default_g), "default {default_g} g");
    // Decenza's 6 g default stopped this 28 g machine early, at a true
    // 36 + 23.1 - 28 = 31.1 g: the bug #778 fixes. Both stops are past it,
    // and past the target.
    assert!(learned.violations.is_empty(), "{:?}", learned.violations);
    assert!(default.violations.is_empty(), "{:?}", default.violations);
}

/// #808, review-739: on a group-head machine whose firmware keeps the button
/// lit, Coffee's request lights Espresso; nobody presses within the core's
/// 60 s, so the start ends quietly. A press after that opens an ordinary
/// group-head shot on the synced profile, with no stale start. A firmware
/// whose light went out at 30 s leaves the user's plain Espresso press, to
/// the same end. Nothing the core starts by itself goes out (I23), and no
/// flow-calibration write lands while the button may be lit (I24).
#[test]
fn a_press_after_the_cores_wait_is_an_ordinary_group_head_shot() {
    for lit_for in [None, Some(30_000)] {
        let mut world = World::new_with_ghc(De1Params::default(), 0.0, 5_000, false, true, Some(3));
        world.set_tare_latency(200);
        let mut ops = vec![
            Op::FirmwareLitFor(lit_for),
            Op::AppStart { yield_g: 36.0 },
            Op::Advance { ms: 70_000 },
            Op::PressLit,
        ];
        if lit_for.is_some() {
            ops.push(Op::GroupHead(MachineState::Espresso));
        }
        ops.push(Op::Advance { ms: 90_000 });
        for op in &ops {
            world.apply(op);
        }
        assert!(
            world.violations.is_empty(),
            "{lit_for:?}: {:?}",
            world.violations
        );
        let c = world.coverage;
        assert!(
            c.group_head_arms >= 1,
            "{lit_for:?}: the request lit the button"
        );
        assert_eq!(
            c.late_lit_presses,
            u32::from(lit_for.is_none()),
            "{lit_for:?}"
        );
        assert_eq!(c.started, 0, "{lit_for:?}: the app's start had ended");
        assert_eq!(c.shots, 1, "{lit_for:?}: one ordinary group-head shot");
    }
}

/// #743: a profile switch mid-shot holds that shot's target; when the shot
/// ends during a link drop and another starts from the group head before the
/// link returns, the core splits it on its lower frame as a new, unseen shot
/// on the profile desired now (here none with a target). The held target
/// ends with the old shot, as de1app (`device_scale.tcl` `on_espresso_start`)
/// and Decenza (`MainController::onEspressoCycleStarted`) take each shot's
/// target from the profile active at its start: the oracle mustn't judge the
/// new shot against it (I6 would then fault a core with no weight leg to
/// block).
#[test]
fn a_held_target_ends_with_the_shot_a_drop_split() {
    let params = De1Params {
        preinfusion: false,
        ending: de1_model::Ending::Late,
        ..De1Params::default()
    };
    let mut world = World::new_with_ghc(params, 0.0, 5_000, false, false, Some(0));
    world.set_tare_latency(200);
    for op in [
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 20_000 },
        Op::SwitchProfile,
        Op::LinkDown { ms: 6_300 },
        Op::Advance { ms: 1_700 },
        Op::GroupHead(MachineState::Espresso),
        Op::SetProfileTarget(None),
        Op::Advance { ms: 100 },
        Op::Advance { ms: 90_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #664: a dose scale weighs 14 g for a 1:2 shot (28 g), the next dose is
/// weighed at 22 g mid-shot and the dose scale drops before the shot ends.
/// The shot stops at its own locked dose's target; the held weigh is the next
/// shot's (44 g). I13 judges both on the sim's true cup.
#[test]
fn a_mid_shot_weigh_is_the_next_shots_and_a_drop_changes_nothing() {
    let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
    for op in [
        // The profile's own 1:2 (a dialled ratio would end with the cup).
        Op::SetProfileRatio(Some(2.0)),
        Op::DoseScaleConnect,
        Op::DoseWeigh { grams: 14.0 },
        Op::Advance { ms: 1_500 },
        Op::DoseWeigh { grams: 0.0 },
        Op::Advance { ms: 1_500 },
        Op::GroupHead(MachineState::Espresso),
        Op::Advance { ms: 8_000 },
        Op::DoseWeigh { grams: 22.0 },
        Op::Advance { ms: 1_500 },
        Op::DoseScaleDrop,
        Op::Advance { ms: 60_000 },
    ] {
        world.apply(&op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let first = world.stops.first().copied().expect("a weight stop");
    assert_eq!(first.0, StopReason::Weight);
    assert!(
        (26.0..30.0).contains(&first.1),
        "the 14 g dose's 28 g: {first:?}"
    );
    assert_eq!(world.coverage.held_weighs, 1);
    // The next shot runs on the held 22 g: 44 g.
    world.apply(&Op::GroupHead(MachineState::Espresso));
    world.apply(&Op::Advance { ms: 90_000 });
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    let second = world.stops.last().copied().expect("a second stop");
    assert!(
        (42.0..46.0).contains(&second.1),
        "the held 22 g's 44 g: {second:?}"
    );
    assert_eq!(world.coverage.weighed_shots, 2);
}

/// #748, from the slow-scale audit (on main too). The scale reads 0 g while
/// the cup fills, stalls 1.3 s, just past de1app's 1 s and the core's stale
/// window, and comes back with a 7 g touch on the cup for 1.5 s. On main:
/// - from 10 s, the step was inside the step band and read as coffee, the
///   gate opened with the touch in `last`, and when it lifted the estimate
///   counted it: a true 28.2 g of 36. The oracle skipped I13 for the unseen
///   load, and now judges again once the load is off.
/// - from 15 and 20 s, the step was past the band, but the water dispensed
///   could have put it in the cup, so it was adopted: the estimate stopped at
///   a true 28.2 g, and from 20 s the weight stop fired at 29.8 g.
///
/// A live fall now comes out of `last`, and a return past the step band is a
/// disturbance before the gate, whatever the pour.
#[test]
fn a_touch_after_a_stall_of_a_scale_that_read_zero_is_never_coffee() {
    for t in [10_000, 15_000, 20_000] {
        let world = run(&case_711(
            6_000,
            0.0,
            None,
            None,
            vec![
                Op::GroupHead(MachineState::Espresso),
                Op::Scale(ScaleMode::TransientZero),
                Op::Advance { ms: t },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: 1_300 },
                Op::Scale(ScaleMode::Bump {
                    grams: 7.0,
                    ms: 1_500,
                }),
                Op::Advance { ms: 100 },
            ],
        ));
        assert!(world.violations.is_empty(), "{t}: {:?}", world.violations);
        let (reason, grams) = world.stops[0];
        let weight = matches!(reason, StopReason::Weight | StopReason::EstimatedWeight);
        assert!(
            !weight || grams >= 33.0,
            "{t}: {reason:?} at a true {grams} g"
        );
    }
}

/// #748, model seed `cc bc333960…` as it shrank (on main too): last shot's
/// cup on the scale, a flapping link, and a 12 g load set down in a gap while
/// the next shot's tare lands unseen. The wait timed out short of 0.3 g and
/// the 12 g read as coffee: an 18 g shot stopped by weight at a true 10.0 g.
/// The untared settle now decides the zero, and the shot ends late.
#[test]
fn a_load_set_down_while_a_flapping_scale_tares_is_never_coffee() {
    use Op::{Advance, GroupHead, Load, Scale};
    let a = |ms| Advance { ms };
    let ops = vec![
        Load {
            grams: 6.0,
            ms: Some(1_900),
        },
        a(4_300),
        a(17_000),
        Op::SetProfileTarget(Some(36.0)),
        Op::SetVolumeLimit(None),
        a(22_500),
        Op::SetMaxTime(None),
        Load {
            grams: 15.0,
            ms: Some(300),
        },
        GroupHead(MachineState::HotWater),
        Op::UserStop,
        Scale(ScaleMode::Healthy),
        Op::SetProfileTarget(Some(60.0)),
        Op::SetVolumeLimit(None),
        a(7_900),
        Op::ScaleConnect,
        a(19_100),
        Op::LinkDown { ms: 20_900 },
        a(23_500),
        a(5_500),
        a(7_300),
        a(10_400),
        a(28_200),
        Op::SetMaxTime(Some(30.0)),
        Op::LoseWrites(3),
        Op::SetStepWeight(Some(3.6)),
        a(7_100),
        a(4_600),
        a(4_500),
        a(16_100),
        GroupHead(MachineState::Espresso),
        a(1_400),
        Op::MuteSamples { ms: 100 },
        a(16_600),
        a(14_500),
        a(1_100),
        Op::AppStart { yield_g: 18.0 },
        Op::LinkDown { ms: 11_300 },
        a(16_300),
        a(28_300),
        GroupHead(MachineState::Espresso),
        Scale(ScaleMode::Flap { period_ms: 3_000 }),
        Op::SetStepWeight(None),
        GroupHead(MachineState::Espresso),
        a(1_400),
        Scale(ScaleMode::StepUp { grams: 12.0 }),
        a(23_900),
    ];
    let mut case = case_711(1_000, 0.0, None, None, ops);
    case.tare_latency_ms = 500;
    let world = run(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert!(
        !world
            .stops
            .iter()
            .any(|&(reason, grams)| reason == StopReason::Weight && grams < 12.0),
        "{:?}",
        world.stops
    );
}

/// The realistic model with #664's dose scale: weighs, drops and reconnects
/// set into the ops between shots, a weigh in the dose range being the
/// basket's dose. The enforced property draws it (#773).
fn realistic_case_with_dose() -> impl Strategy<Value = RealCase> {
    (
        realistic_case(),
        prop::collection::vec(
            (
                any::<prop::sample::Index>(),
                any::<prop::sample::Index>(),
                dose_op(),
            ),
            1..8,
        ),
    )
        .prop_map(|(mut case, doses)| {
            if case.setup.ops.contains(&Op::ScaleDisconnect) {
                return case;
            }
            case.setup.ops.insert(0, Op::DoseScaleConnect);
            for (shot, at, mut op) in doses {
                // A weigh in the dose range is the basket's dose: what the
                // user weighed is what the puck holds (#779's retention reads
                // it). An empty pan or a cup on it stays as drawn.
                if let Op::DoseWeigh { grams } = &mut op
                    && (5.0..=30.0).contains(grams)
                {
                    *grams = case.dose_g;
                }
                let n = case.shots.len();
                let between = &mut case.shots[shot.index(n)].0;
                let at = at.index(between.len() + 1);
                between.insert(at, op);
            }
            case
        })
}

/// §3.5's in-band limit at burst pace. A load whose first loaded weighing
/// opens a burst is judged across the 500 ms between bursts, where the step
/// band is 2 Hz's 9.5 g: an 8 g load there reads as coffee, stopping at a
/// true 26.9 g of 36 (shrunk by hand from the committed sample's 7,299th
/// case). Landing mid-burst, its step is 1 ms from an empty reading, and the
/// core catches it. The known list excuses only the first, as "load left on
/// (in-band)": swept over the burst cycle, each landing is either that or
/// caught, and a 10 g load is caught anywhere.
#[test]
fn a_load_in_the_burst_band_is_the_known_limit() {
    let case = |at_ms: u64, grams: f32| RealCase {
        setup: Case {
            params: De1Params::default(),
            headspace_ml: 0.0,
            lane_timeout_ms: 10_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 400,
            ghc_info: Some(0),
            ledger: vec![],
            ops: vec![],
        },
        pace: ScalePace {
            every_ms: 100,
            burst_ms: 500,
            jitter_ms: 0,
        },
        jitter_seed: 16_154_953_673_104_702_078,
        retention_g: 4.5,
        dose_g: 15.0,
        shots: vec![(
            vec![Op::Advance { ms: 28_300 }],
            RealShot {
                start: Op::GroupHead(MachineState::Espresso),
                disturbance: Some(Disturbance::LoadLeftOn { at_ms, grams }),
                during: vec![],
            },
        )],
    };
    let mut excused = 0;
    for at_ms in (7_200..=7_700).step_by(100) {
        let in_band = case(at_ms, 8.0);
        let blames = blamed(&in_band);
        for blame in &blames {
            assert_eq!(blame.shape, "load left on (in-band) @ burst", "at {at_ms}");
            assert!(known_failure(blame, &in_band).is_some(), "at {at_ms}");
        }
        excused += usize::from(!blames.is_empty());
        assert!(blamed(&case(at_ms, 10.0)).is_empty(), "10 g at {at_ms}");
    }
    assert_eq!(excused, 2, "the two landings that open a burst");
    assert!(blamed(&case(7_400, 8.0)).is_empty(), "mid-burst is caught");
}

/// I22's known 2 Hz limit, before #753 step 2: a 2 Hz scale lost for good
/// after the oracle's gate, where the estimate didn't take over, so the
/// honest session ran late. Rebuilt by hand from seed a0eb8d12
/// (`model.proptest-regressions` until #784's generator change made it
/// replay another case), puck retention off as it was then. The core's gate
/// hadn't opened when the scale went quiet, so since step 2 the shot is
/// blind: the backstop ends it, late, and I22 (the estimate's invariant)
/// doesn't judge it.
#[test]
fn a_2_hz_scale_lost_for_good_before_the_cores_gate_is_blind() {
    let row = |c_shot: f32, v_ml: f32, settled_g: f32, dose_g: f32| LedgerSpec {
        profile_b: false,
        c_shot,
        v_ml,
        settled_g,
        dose_g,
        machine: false,
    };
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::None,
                idle_ignored: 0,
                two_tap_steam: false,
                unknown_pour: false,
                heating_ms: 1_000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 5_000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![
                row(1.0, 37.137_264, 33.804_75, 18.0),
                row(1.0, 55.417_126, 35.570_66, 18.0),
                row(0.0, 21.163_048, 300.0, 11.153_749),
            ],
            ops: vec![],
        },
        pace: ScalePace {
            every_ms: 500,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 3_563_269_107_153_852_579,
        retention_g: 0.0,
        dose_g: 0.0,
        shots: vec![
            (
                vec![],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![Op::Advance { ms: 10_300 }],
                RealShot {
                    start: Op::AppStart { yield_g: 18.0 },
                    disturbance: Some(Disturbance::StallForGood { grams: 8.0 }),
                    during: vec![],
                },
            ),
        ],
    };
    let (world, _) = run_realistic(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert_eq!(
        world.stops.last().map(|s| s.0),
        Some(StopReason::Volume),
        "the backstop"
    );
    assert!(blamed(&case).is_empty(), "the limit is gone");
    // With a puck the generator draws today (18 g, a 6 g base) it doesn't
    // show. Should it show again, it's the same limit.
    let today = RealCase {
        retention_g: 6.0,
        dose_g: 18.0,
        ..case
    };
    let blames = blamed(&today);
    for blame in &blames {
        assert_eq!(blame.shape, "stall for good @ 2 Hz");
        assert!(
            known_failure(blame, &today).is_some(),
            "{}",
            blame.violation
        );
    }
}

/// §3.5's in-band limit for a touch: a live 5 g touch on a 5 Hz scale is
/// inside its step band (3 g + 12 g/s × 0.2 s), reads as coffee, and stops
/// the shot early. No rule can tell it from coffee, and prior art stops
/// early too. Two shrunk cases (CP's unseeded run, a 5 g touch for 1.7 s at
/// a true 29.8 g of 36; and review-stop2's, for 1.4 s at 28.2 g): the known
/// list excuses them as "touch mid-pour (in-band)", and only that.
#[test]
fn an_in_band_touch_at_5_hz_is_the_known_limit() {
    let cases = [
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::Prompt,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 0.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 800,
                ghc_info: Some(0),
                ledger: vec![
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.0,
                        v_ml: 54.14024,
                        settled_g: 0.2,
                        dose_g: 5.211856,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 37.14105,
                        settled_g: 36.48088,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 38.92321,
                        settled_g: 37.48382,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.0,
                        v_ml: 85.65433,
                        settled_g: 0.2,
                        dose_g: 12.619105,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 40.226322,
                        settled_g: 40.59656,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 16.346214,
                        settled_g: 0.2,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 44.957214,
                        settled_g: 74.0986,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 42.09101,
                        settled_g: 41.70063,
                        dose_g: 18.0,
                        machine: true,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 36.4838,
                        settled_g: 47.836536,
                        dose_g: 18.0,
                        machine: true,
                    },
                ],
                ops: vec![],
            },
            pace: ScalePace {
                every_ms: 200,
                burst_ms: 0,
                jitter_ms: 0,
            },
            jitter_seed: 10217181799687354886,
            retention_g: 7.0,
            dose_g: 14.5,
            shots: vec![
                (
                    vec![
                        Op::Advance { ms: 1500 },
                        Op::Advance { ms: 11100 },
                        Op::Advance { ms: 2100 },
                        Op::Advance { ms: 3700 },
                    ],
                    RealShot {
                        start: Op::GroupHead(MachineState::Espresso),
                        disturbance: None,
                        during: vec![],
                    },
                ),
                (
                    vec![
                        Op::Advance { ms: 6900 },
                        Op::Advance { ms: 19900 },
                        Op::Advance { ms: 4900 },
                        Op::Advance { ms: 1500 },
                    ],
                    RealShot {
                        start: Op::GroupHead(MachineState::Espresso),
                        disturbance: Some(Disturbance::Touch {
                            at_ms: 25400,
                            grams: 5.0,
                            ms: 1700,
                        }),
                        during: vec![],
                    },
                ),
            ],
        },
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 6,
                    two_tap_steam: true,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 50.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(0),
                ledger: vec![],
                ops: vec![],
            },
            pace: ScalePace {
                every_ms: 200,
                burst_ms: 0,
                jitter_ms: 0,
            },
            jitter_seed: 17425259859004553538,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![(
                vec![
                    Op::GroupHead(MachineState::Espresso),
                    Op::Advance { ms: 17400 },
                    Op::Advance { ms: 2400 },
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::Touch {
                        at_ms: 19500,
                        grams: 5.0,
                        ms: 1400,
                    }),
                    during: vec![],
                },
            )],
        },
    ];
    for case in cases {
        let blames = blamed(&case);
        assert!(!blames.is_empty(), "the limit still shows");
        for blame in &blames {
            assert_eq!(
                blame.violation.invariant,
                Invariant::I13,
                "{}",
                blame.violation
            );
            assert_eq!(blame.shape, "touch mid-pour (in-band) @ 5 Hz");
            assert!(known_failure(blame, &case).is_some(), "{}", blame.violation);
        }
    }
}

/// #773: with dose-scale ops in the realistic model, a shot whose end the
/// oracle saw blurred (an unnamed pour, a link down, states lost, a relaunch)
/// had started on a weighed dose. The core kept it and spent the reading, so
/// the next ratio shot ran at the profile's (or the typed) dose, and the
/// oracle, unable to call kept, judged it at the reading: an "early" Weight
/// stop at a true 26 g of 33, or a "late" one. The oracle now takes the
/// core's own verdict for that shot (I29 holds the core's spend to it) and
/// judges the next one strictly. 20,000 dose cases ([`sweep_cases`]), every
/// unlisted violation.
#[test]
fn dose_weighs_keep_a_clean_shots_target_773() {
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[11; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    let strategy = realistic_case_with_dose();
    let broken: Vec<String> = (0..sweep_cases(20_000))
        .map(|_| strategy.new_tree(&mut runner).expect("a case").current())
        .flat_map(|case| unlisted(&case))
        .take(3)
        .collect();
    assert!(broken.is_empty(), "{broken:#?}");
}

/// #773's shrunk cases, as the original oracle failed them on main: a Weight
/// stop at a true 25.9 g of 33 and at 26.8 g of 39, and no stop at 21 g of
/// 15. Each now holds, with every ratio stop judged at one dose.
#[test]
fn the_shrunk_dose_cases_hold_773() {
    use MachineState::*;
    use Op::*;
    let cases = [
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: true,
                    ending: Ending::None,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 0.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(4),
                ledger: vec![
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 52.412827,
                        settled_g: 34.28946,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 67.86775,
                        settled_g: 300.0,
                        dose_g: 8.259639,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 52.230762,
                        settled_g: 34.986553,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 53.03301,
                        settled_g: 38.86099,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.0,
                        v_ml: 3.3196836,
                        settled_g: 33.129047,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 56.496555,
                        settled_g: 31.716135,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 52.26395,
                        settled_g: 31.32166,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 66.07754,
                        settled_g: 35.02947,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 2.0,
                        v_ml: 130.85358,
                        settled_g: 300.0,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 60.87286,
                        settled_g: 0.2,
                        dose_g: 4.986407,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 1.4,
                        v_ml: 33.295193,
                        settled_g: 0.2,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 49.266674,
                        settled_g: 42.358868,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 48.784565,
                        settled_g: 38.15855,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 47.827763,
                        settled_g: 39.546196,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.0,
                        v_ml: 68.49223,
                        settled_g: 87.01487,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 65.273575,
                        settled_g: 39.1571,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: false,
                        c_shot: 1.0,
                        v_ml: 44.51968,
                        settled_g: 32.192867,
                        dose_g: 18.0,
                        machine: false,
                    },
                    LedgerSpec {
                        profile_b: true,
                        c_shot: 0.5,
                        v_ml: 91.47535,
                        settled_g: 0.2,
                        dose_g: 9.920428,
                        machine: false,
                    },
                ],
                ops: vec![DoseScaleConnect],
            },
            pace: ScalePace {
                every_ms: 100,
                burst_ms: 0,
                jitter_ms: 40,
            },
            jitter_seed: 727309591274442741,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![
                (
                    vec![
                        Advance { ms: 100 },
                        Advance { ms: 100 },
                        DoseWeigh { grams: 18.0 },
                        DoseWeigh { grams: 22.0 },
                        Advance { ms: 100 },
                        Advance { ms: 100 },
                        Advance { ms: 900 },
                    ],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![(100, LinkDown { ms: 1400 })],
                    },
                ),
                (
                    vec![DialRatio(Some(1.5))],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![],
                    },
                ),
            ],
        },
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: true,
                    heating_ms: 1000,
                },
                headspace_ml: 0.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: false,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(0),
                ledger: vec![LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 54.96639,
                    settled_g: 30.0,
                    dose_g: 18.0,
                    machine: false,
                }],
                ops: vec![DoseScaleConnect],
            },
            pace: ScalePace {
                every_ms: 500,
                burst_ms: 0,
                jitter_ms: 40,
            },
            jitter_seed: 9599686971475646855,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![(
                vec![
                    DoseWeigh { grams: 26.0 },
                    AppStart { yield_g: 18.0 },
                    SetProfileRatio(Some(1.5)),
                    Advance { ms: 100 },
                    Advance { ms: 900 },
                    DoseScaleDrop,
                    DoseWeigh { grams: 22.0 },
                    DoseScaleDrop,
                    Advance { ms: 3800 },
                    Advance { ms: 27900 },
                ],
                RealShot {
                    start: GroupHead(Espresso),
                    disturbance: None,
                    during: vec![],
                },
            )],
        },
        RealCase {
            setup: Case {
                params: De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 1000,
                },
                headspace_ml: 50.0,
                lane_timeout_ms: 5000,
                read_only: false,
                pre_flush: true,
                pace: None,
                untared_cup_g: None,
                tare_latency_ms: 100,
                ghc_info: Some(0),
                ledger: vec![],
                ops: vec![DoseScaleConnect],
            },
            pace: ScalePace {
                every_ms: 100,
                burst_ms: 0,
                jitter_ms: 40,
            },
            jitter_seed: 7003653776602433455,
            retention_g: 2.0,
            dose_g: 14.0,
            shots: vec![
                (
                    vec![DoseWeigh { grams: 10.0 }, LoseStates(2)],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![(1500, LinkDown { ms: 100 })],
                    },
                ),
                (
                    vec![DialRatio(Some(1.5))],
                    RealShot {
                        start: GroupHead(Espresso),
                        disturbance: None,
                        during: vec![],
                    },
                ),
            ],
        },
    ];
    for (i, case) in cases.iter().enumerate() {
        let broken = unlisted(case);
        assert!(broken.is_empty(), "case {i}: {broken:#?}");
        let (world, _) = run_realistic(case);
        assert_eq!(
            world.coverage.ratio_i13_doubted, 0,
            "case {i}: judged at one dose"
        );
    }
}

/// #774: a typed dose, a shot the oracle can't call kept (an abort at
/// once), and a profile switch during the next shot. That next shot opened
/// while the oracle didn't know which cup applied, and the switch cleared the
/// doubt before it completed, so I28 judged a source recorded under it
/// ("typed", the oracle's "profile"). A shot that opens under a doubt now
/// records none. The realistic sample and the multi-fault one, with I28
/// ([`sweep_cases`]).
#[test]
fn a_typed_dose_and_a_profile_switch_keep_the_dose_source_774() {
    let broken: Vec<String> = sample_real_trees(sweep_cases(20_000))
        .into_iter()
        .map(|tree| run_realistic(&tree.current()).0)
        .chain(
            sample_cases(sweep_cases(5_000))
                .iter()
                .map(run)
                .collect::<Vec<_>>(),
        )
        .flat_map(|world| world.violations)
        .filter(|v| v.invariant == Invariant::I28)
        .map(|v| v.to_string())
        .take(3)
        .collect();
    assert!(broken.is_empty(), "{broken:#?}");
}

/// #780's review: an untared 200 g cup, a tare 1 s slow, 50 ml of
/// headspace, and the scale stalls 0.8 s after the press through the tare
/// for 4.4 to 6 s, back with a hand of 52 or 120 g on the cup. The return isn't the landing, so weight is refused, and
/// the hand's readings still reached the weight stop's estimate; when the
/// hand lifted, the 0 g reading showed the landing, weight came back, and
/// the stop fired on the hand's history at a true 0 g. Weight coming back
/// starts its estimate again.
#[test]
fn weight_back_after_a_late_landing_forgets_the_refusals_readings() {
    for stall in [4_400, 6_000] {
        for grams in [52.0, 120.0] {
            let case = Case {
                tare_latency_ms: 1_000,
                ..case_711(
                    1_000,
                    50.0,
                    None,
                    Some(200.0),
                    vec![
                        Op::Advance { ms: 100 },
                        Op::GroupHead(MachineState::Espresso),
                        Op::Advance { ms: 800 },
                        Op::Scale(ScaleMode::Stall),
                        Op::Advance { ms: stall },
                        Op::Scale(ScaleMode::Bump { grams, ms: 1_500 }),
                        Op::Advance { ms: 100 },
                    ],
                )
            };
            let world = run(&case);
            let what = format!("{stall} ms, {grams} g");
            assert!(
                world.violations.is_empty(),
                "{what}: {:?}",
                world.violations
            );
            let (reason, cup) = world.stops[0];
            let weight = matches!(reason, StopReason::Weight | StopReason::EstimatedWeight);
            assert!(
                !weight || cup >= 30.0,
                "{what}: {reason:?} at a true {cup} g"
            );
        }
    }
}

/// #780's review: a lost tare on a scale already reading 7 or 12 g, 50 ml of
/// headspace, then a 4.4 s stall 3 to 9 s in. The late-landing allowance
/// grows with the water across the stall, so the return, the old zero's
/// offset with the pour on top, passed as the landing and the offset read as
/// coffee: a weight stop at a true 24 to 28 g of 36. A late landing is a
/// fall from the reading before it. (A stall over the wait itself is the
/// in-wait limit, #756's.)
#[test]
fn a_return_after_a_lost_tare_and_a_stall_is_no_landing() {
    for pre in [7.0, 12.0] {
        for at in [3_000, 5_000, 9_000] {
            let world = run(&case_711(
                1_000,
                50.0,
                None,
                Some(pre),
                vec![
                    Op::Advance { ms: 100 },
                    Op::LoseTare,
                    Op::GroupHead(MachineState::Espresso),
                    Op::Advance { ms: at },
                    Op::Scale(ScaleMode::Stall),
                    Op::Advance { ms: 4_400 },
                    Op::Scale(ScaleMode::Healthy),
                    Op::Advance { ms: 100 },
                ],
            ));
            let what = format!("{pre} g, at {at} ms");
            let (reason, cup) = world.stops[0];
            let weight = matches!(reason, StopReason::Weight | StopReason::EstimatedWeight);
            assert!(
                !weight || cup >= 30.0,
                "{what}: {reason:?} at a true {cup} g"
            );
        }
    }
}

/// #780: a Bookoo's tare episode (a 100 ms tare) goes quiet for seconds and
/// swings under 0 before the zeros, so the wait gives up and weight is
/// refused. Its quiet spells after the wait are gaps in the pour before the
/// gate, so the shot is blind (#753 step 2): with this machine's weighed
/// shots, the water leg ends it, late by its margin, never early.
#[test]
fn a_bookoo_tare_episode_is_blind_and_ends_on_the_water_leg() {
    for zero_ms in [0, 4_000, 8_000] {
        let case = RealCase {
            setup: Case {
                tare_latency_ms: 100,
                ledger: machine_ledger(18.0, 0.0),
                ..case_711(1_000, 0.0, None, None, vec![])
            },
            pace: ScalePace::default(),
            jitter_seed: 1,
            retention_g: 6.0,
            dose_g: 18.0,
            shots: vec![(
                vec![],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::BookooTare {
                        swing_ms: 3_000,
                        zero_ms,
                    }),
                    during: vec![],
                },
            )],
        };
        let (world, _) = run_realistic(&case);
        assert!(
            world.violations.is_empty(),
            "{zero_ms} ms: {:?}",
            world.violations
        );
        let (reason, cup) = world.stops[0];
        assert_eq!(reason, StopReason::Volume, "{zero_ms} ms: a true {cup} g");
        assert!((36.0..47.0).contains(&cup), "{zero_ms} ms: a true {cup} g");
    }
}

/// REVIEW-762 MF1: a scale slow from before the shot, a 10 g load set on the
/// cup while it was slow, then the scale healthy from 12 s. While slow, the
/// gate was shut and only the step band judged the load; once the pace
/// recovered the session used to trust the cup with the load in it and stop
/// at a true 25 to 30 g of 36. The too-slow refusal now holds for the
/// session: the shot ends on the backstop, late, never early.
#[test]
fn a_load_while_too_slow_never_counts_once_the_scale_recovers() {
    for (load_at_ms, healthy_at_ms) in [(6_000, 12_000), (6_000, 20_000)] {
        for grams in [5.0, 10.0] {
            let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
            world.apply(&Op::Scale(ScaleMode::Sparse { every_ms: 1_000 }));
            world.apply(&Op::SetProfileTarget(Some(36.0)));
            world.apply(&Op::GroupHead(MachineState::Espresso));
            world.apply(&Op::Advance { ms: load_at_ms });
            world.apply(&Op::Load { grams, ms: None });
            world.apply(&Op::Advance {
                ms: healthy_at_ms - load_at_ms,
            });
            world.apply(&Op::Scale(ScaleMode::Healthy));
            world.apply(&Op::Advance { ms: 120_000 });
            let what = format!("load {grams} g at {load_at_ms} ms, healthy at {healthy_at_ms} ms");
            assert!(
                world.violations.is_empty(),
                "{what}: {:?}",
                world.violations
            );
            for &(reason, poured) in &world.stops {
                assert!(
                    poured >= 36.0 - 6.0,
                    "{what}: {reason:?} at a true {poured} g"
                );
            }
        }
    }
}

/// REVIEW-762 MF2: a 1.5 s scale from the start of the shot, and a touch
/// held 1.5 s at 6 s, before the pace is judged (5 intervals). Without the
/// gap rule's 3 × median interval every reading restarted the weight leg's
/// window, so the one reading carrying the touch fired the weight stop: a
/// true 9.6 g of 18 with 10 g, 0 g with 20 g and 50 ml headspace. With the
/// window kept, no weight stop fires on the touch. (The 10 g case then ends
/// on the estimate at a true 11.8 g, as on main: the touch lands in the
/// trusted `last` before the pace is judged, §3.5's known limit.)
#[test]
fn a_touch_on_a_slow_scale_before_its_pace_is_judged_never_fires_the_weight_stop() {
    for (grams, headspace) in [(10.0, 0.0), (20.0, 50.0)] {
        let mut world = World::new(De1Params::default(), headspace, 5_000, false, false);
        world.apply(&Op::SetProfileTarget(Some(18.0)));
        world.apply(&Op::Scale(ScaleMode::Sparse { every_ms: 1_500 }));
        world.apply(&Op::GroupHead(MachineState::Espresso));
        world.apply(&Op::Advance { ms: 6_000 });
        world.apply(&Op::Load {
            grams,
            ms: Some(1_500),
        });
        world.apply(&Op::Advance { ms: 120_000 });
        let what = format!("touch {grams} g, {headspace} ml");
        assert!(
            !world
                .stops
                .iter()
                .any(|&(reason, _)| reason == StopReason::Weight),
            "{what}: {:?}",
            world.stops
        );
        if headspace > 0.0 {
            // Refused once judged, the gate never opened: the backstop.
            assert_eq!(world.stops.len(), 1, "{what}: {:?}", world.stops);
            assert_eq!(world.stops[0].0, StopReason::Volume, "{what}");
        }
    }
}

/// #774's shrunk case, from the multi-fault generator on main: a typed 22 g,
/// a 60 g dial, a group-head shot stopped at once, then another with a
/// profile switch in it.
#[test]
fn the_shrunk_profile_switch_case_holds_774() {
    use MachineState::*;
    use Op::*;
    let case = Case {
        params: De1Params {
            preinfusion: false,
            ending: Ending::None,
            idle_ignored: 0,
            two_tap_steam: false,
            unknown_pour: false,
            heating_ms: 1000,
        },
        headspace_ml: 0.0,
        lane_timeout_ms: 5000,
        read_only: false,
        pre_flush: false,
        pace: None,
        untared_cup_g: None,
        tare_latency_ms: 200,
        ghc_info: Some(0),
        ledger: vec![],
        ops: vec![
            SetDose(Some(22.0)),
            Dial(Some(60.0)),
            GroupHead(Espresso),
            Advance { ms: 100 },
            Advance { ms: 100 },
            Advance { ms: 100 },
            Advance { ms: 100 },
            UserStop,
            Advance { ms: 200 },
            GroupHead(Espresso),
            Advance { ms: 100 },
            SwitchProfile,
        ],
    };
    let world = run(&case);
    assert!(world.violations.is_empty(), "{:?}", world.violations);
}

/// #773's guard on the doubts: the oracle's doubt over a reading's spend,
/// or over a shot's dose source, must not quietly swallow the checks. On
/// 2,000 dose cases, nearly every I13 judgement of a ratio stop is at one
/// dose (the core's verdict decides it), most completed shots have their
/// source judged, and the verdicts decide spends.
#[test]
fn dose_doubts_leave_the_checks_strict_773() {
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[13; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    let strategy = realistic_case_with_dose();
    let (mut strict, mut doubted, mut judged, mut skipped, mut adopted) = (0, 0, 0, 0, 0);
    let (mut in_doubt, mut blurred, mut since) = (0, 0, 0);
    for _ in 0..2_000 {
        let case = strategy.new_tree(&mut runner).expect("a case").current();
        let c = run_realistic(&case).0.coverage;
        strict += c.ratio_i13_strict;
        doubted += c.ratio_i13_doubted;
        judged += c.i28_judged;
        skipped += c.i28_skipped;
        adopted += c.verdicts_adopted;
        in_doubt += c.i28_skipped_opened_in_doubt;
        blurred += c.i28_skipped_blurred;
        since += c.i28_skipped_doubt_since;
    }
    println!(
        "ratio I13 strict {strict}, doubted {doubted}; I28 judged {judged}, skipped {skipped} \
         (opened in doubt {in_doubt}, blurred {blurred}, doubt since {since}); verdicts {adopted}"
    );
    assert_eq!(
        in_doubt + blurred + since,
        skipped,
        "every skip has its reason"
    );
    assert!(
        strict >= FLOOR_RATIO_I13_STRICT,
        "{strict} ratio stops judged at one dose"
    );
    assert!(
        doubted * 20 <= strict,
        "{doubted} judged at two candidates, of {strict}"
    );
    assert!(judged >= FLOOR_I28_JUDGED, "{judged} sources judged");
    assert!(
        judged >= skipped,
        "{judged} sources judged, {skipped} skipped"
    );
    assert!(
        adopted >= FLOOR_VERDICTS,
        "{adopted} spends the core's verdict decided"
    );
}

// Floors for `dose_doubts_leave_the_checks_strict_773`, about half of what the
// 2,000 cases reach today, so a looser doubt fails it.
const FLOOR_RATIO_I13_STRICT: u32 = 130;
const FLOOR_I28_JUDGED: u32 = 640;
const FLOOR_VERDICTS: u32 = 140;

/// review-750's I28 at seed 61 (multi-fault, main e3d28b74), shrunk: two
/// dose weighs before the shell told the core the wall clock, lost states,
/// then a relaunch (`Attach`) and a group-head shot. The first capture's
/// unknown time set a made-up wall offset, so the relaunched core read the
/// second weigh as decades old and turned it typed: the shot said `typed`
/// for a dose the scale weighed. Fixed in the core (`note_wall_clock`).
#[test]
fn weighs_before_the_wall_clock_and_a_relaunch_keep_the_scale_source() {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        idle_ignored: 0,
        two_tap_steam: false,
        unknown_pour: false,
        heating_ms: 1_000,
    };
    let mut world = World::new_with_ghc(params, 0.0, 5_000, false, false, Some(0));
    world.set_tare_latency(200);
    let step = |ms| Op::Advance { ms };
    let mut ops = vec![Op::DoseScaleConnect, Op::DoseWeigh { grams: 10.0 }];
    ops.extend((0..5).map(|_| step(100)));
    ops.push(Op::LoseStates(2));
    ops.extend([
        step(100),
        step(100),
        step(100),
        step(200),
        Op::DoseWeigh { grams: 18.0 },
    ]);
    ops.extend((0..5).map(|_| step(100)));
    ops.extend([
        step(900),
        Op::Attach,
        Op::Dial(Some(36.0)),
        Op::GroupHead(MachineState::Espresso),
    ]);
    ops.extend((0..7).map(|_| step(100)));
    ops.push(step(3_200));
    ops.extend((0..6).map(|_| step(100)));
    ops.extend([step(200), step(15_600), step(100), step(100), step(90_000)]);
    for op in &ops {
        world.apply(op);
    }
    assert!(world.violations.is_empty(), "{:?}", world.violations);
    assert_eq!(
        world.coverage.weighed_shots, 1,
        "the shot opened on the weigh"
    );
}

/// REVIEW-793 nit (review-stop2): a live 10 Hz pace before the shot, the
/// scale slow from a point in it, judged too slow, then a load 50 ms before
/// it turns healthy again: the first slow reading off the zero, so the
/// Bookoo-return allowance is what is tested. The load must not count as
/// coffee: the shot ends on the backstop or near target, never early.
#[test]
fn a_load_after_a_live_pace_turns_slow_never_passes_as_a_return() {
    // (every_ms, slow from, load at, healthy at, grams), shot offsets in ms.
    for (every_ms, slow_at, load_at, healthy_at, grams) in [
        (1_000, 0, 8_950, 9_000, 12.0),
        (1_000, 2_000, 8_950, 9_000, 12.0),
        (700, 1_000, 7_950, 8_000, 15.0),
        (1_500, 0, 11_950, 12_000, 20.0),
        (1_000, 0, 14_950, 15_000, 12.0),
    ] {
        let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
        world.apply(&Op::SetProfileTarget(Some(36.0)));
        world.apply(&Op::Advance { ms: 5_000 });
        world.apply(&Op::GroupHead(MachineState::Espresso));
        let mut at = 0;
        for (when, op) in [
            (slow_at, Op::Scale(ScaleMode::Sparse { every_ms })),
            (load_at, Op::Load { grams, ms: None }),
            (healthy_at, Op::Scale(ScaleMode::Healthy)),
        ] {
            if when > at {
                world.apply(&Op::Advance { ms: when - at });
                at = when;
            }
            world.apply(&op);
        }
        world.apply(&Op::Advance { ms: 120_000 });
        let what = format!("{every_ms} ms from {slow_at} ms, {grams} g at {load_at} ms");
        assert!(
            world.violations.is_empty(),
            "{what}: {:?}",
            world.violations
        );
        for &(reason, poured) in &world.stops {
            assert!(
                poured >= 36.0 - 6.0,
                "{what}: {reason:?} at a true {poured} g"
            );
        }
    }
}
/// REVIEW-793 MF (review-stop2): a load set down in the last slow interval
/// before the pace recovers. #793's first exception let one slow reading off
/// the zero lift the refusal, so the load counted as coffee: an 8 g load at
/// 4.95 s on a 1 s scale, healthy at 5 s, stopped at a true 27 g of 36. Only
/// the slow-then-recovered rule lifts it now (the slow readings at the zero,
/// then a first reading back within the pour allowance since the last live
/// reading); the load is heavier, so the shot ends late, never early.
#[test]
fn a_load_in_the_last_slow_interval_never_counts_as_coffee() {
    for every_ms in [700, 1_000, 1_500] {
        for grams in [5.0, 8.0, 15.0] {
            let mut world = World::new(De1Params::default(), 0.0, 5_000, false, false);
            world.apply(&Op::Scale(ScaleMode::Sparse { every_ms }));
            world.apply(&Op::SetProfileTarget(Some(36.0)));
            world.apply(&Op::GroupHead(MachineState::Espresso));
            world.apply(&Op::Advance { ms: 4_950 });
            world.apply(&Op::Load { grams, ms: None });
            world.apply(&Op::Advance { ms: 50 });
            world.apply(&Op::Scale(ScaleMode::Healthy));
            world.apply(&Op::Advance { ms: 120_000 });
            let what = format!("{every_ms} ms scale, {grams} g at 4.95 s");
            assert!(
                world.violations.is_empty(),
                "{what}: {:?}",
                world.violations
            );
            for &(reason, poured) in &world.stops {
                assert!(
                    poured >= 36.0 - 6.0,
                    "{what}: {reason:?} at a true {poured} g"
                );
            }
        }
    }
}

/// One preheat shape for [`preheat_grid`]: a 6 s preheat, then a 36 g shot.
#[derive(Debug, Clone, Copy)]
struct PreheatShape {
    /// The scale's pace: (`every_ms`, `burst_ms`).
    pace: (u64, u64),
    auto_tare: bool,
    /// What happens to the scale in preheat, at `at_ms` after the start.
    event: PreheatEvent,
    at_ms: u64,
    /// The tare's latency, ms, and whether the next tare is lost.
    tare: (u64, bool),
    /// A real scale's imperfect zero: a tare landing 0.05–0.3 g over the
    /// load, and ±0.1 g of noise at rest (X31).
    noisy: bool,
}

#[derive(Debug, Clone, Copy)]
enum PreheatEvent {
    /// A load of so many grams, on for so long (`None` for good, past first
    /// flow included).
    Load(f32, Option<u64>),
    /// The scale disconnects and reconnects.
    Reconnect,
    /// The scale stalls for 1.5 s.
    Stall,
}

/// The world after `shape`'s shot.
fn run_preheat(shape: PreheatShape, seed: u64) -> World {
    let params = De1Params {
        preinfusion: false,
        ending: Ending::None,
        idle_ignored: 0,
        two_tap_steam: false,
        unknown_pour: false,
        heating_ms: 6_000,
    };
    let mut world = World::new(params, 0.0, 5_000, false, false);
    world.set_tare_latency(shape.tare.0);
    world.set_scale_pace(
        ScalePace {
            every_ms: shape.pace.0,
            burst_ms: shape.pace.1,
            jitter_ms: 0,
        },
        seed,
    );
    if shape.noisy {
        world.set_scale_noise((0.05, 0.3), 0.1, seed);
    }
    world.apply(&Op::SetAutoTare(shape.auto_tare));
    world.apply(&Op::GroupHead(MachineState::Espresso));
    if shape.tare.1 {
        // After the shot-start tare: it's the re-tare that's lost.
        world.apply(&Op::Advance { ms: 1_000 });
        world.apply(&Op::LoseTare);
        world.apply(&Op::Advance {
            ms: shape.at_ms.saturating_sub(1_000),
        });
    } else {
        world.apply(&Op::Advance { ms: shape.at_ms });
    }
    match shape.event {
        PreheatEvent::Load(grams, ms) => world.apply(&Op::Load { grams, ms }),
        PreheatEvent::Reconnect => {
            world.apply(&Op::ScaleDisconnect);
            world.apply(&Op::Advance { ms: 500 });
            world.apply(&Op::ScaleConnect);
        }
        PreheatEvent::Stall => {
            world.apply(&Op::Scale(ScaleMode::Stall));
            world.apply(&Op::Advance { ms: 1_500 });
            world.apply(&Op::Scale(ScaleMode::Healthy));
        }
    }
    world.apply(&Op::Advance { ms: 90_000 });
    world
}

/// Every preheat shape: loads of 1 to 30 g and touches of 0.3 to 3 s, set
/// down 0.2 to 5 s into a 6 s preheat, lifted before flow, after it or never;
/// reconnects and stalls; at 10, 5 and 2 Hz and burst; auto-tare on and off;
/// a re-tare on time, 1.5 or 3 s late, or lost; an exact or a noisy scale.
fn preheat_grid(stride: usize) -> Vec<PreheatShape> {
    let mut events = vec![PreheatEvent::Reconnect, PreheatEvent::Stall];
    for grams in [1.0, 3.0, 6.0, 12.0, 30.0] {
        for ms in [Some(300), Some(1_000), Some(3_000), Some(9_000), None] {
            events.push(PreheatEvent::Load(grams, ms));
        }
    }
    let mut shapes = Vec::new();
    for pace in [(100, 0), (200, 0), (500, 0), (100, 500)] {
        for auto_tare in [true, false] {
            for &event in &events {
                for at_ms in [200, 1_500, 3_500, 5_000] {
                    for tare in [(200, false), (1_500, false), (3_000, false), (200, true)] {
                        for noisy in [false, true] {
                            shapes.push(PreheatShape {
                                pace,
                                auto_tare,
                                event,
                                at_ms,
                                tare,
                                noisy,
                            });
                        }
                    }
                }
            }
        }
    }
    shapes.into_iter().step_by(stride).collect()
}

/// X30/X31: no preheat shape stops a shot early (I13), on either auto-tare
/// path. Every eleventh shape of the grid; `report_preheat_grid` runs all.
#[test]
fn no_preheat_shape_stops_early() {
    let early: Vec<String> = preheat_grid(11)
        .into_iter()
        .enumerate()
        .flat_map(|(i, shape)| {
            run_preheat(shape, i as u64)
                .violations
                .into_iter()
                .filter(|v| v.invariant == Invariant::I13)
                .map(move |v| format!("{shape:?}: {v}"))
        })
        .take(5)
        .collect();
    assert!(early.is_empty(), "{early:#?}");
}

/// A tare not seen landing before the gate leaves the zero unknown, whether
/// or not one was known before it: weight waits for a landing, late, never
/// early. From the preheat grid, all with a tare landing 3 s after it's sent:
/// a 3 g load at 5 Hz (early on main too: the scale's zero, not the load, was
/// the problem), and two loads set down while a re-tare at the landing band's
/// edge was in flight on a noisy scale (early with X31's 0.3 g until this).
#[test]
fn a_tare_not_seen_landing_never_lets_a_load_count_as_coffee() {
    let slow = |pace, event, at_ms, noisy| PreheatShape {
        pace,
        auto_tare: true,
        event,
        at_ms,
        tare: (3_000, false),
        noisy,
    };
    for shape in [
        slow((200, 0), PreheatEvent::Load(3.0, None), 1_500, false),
        slow((100, 0), PreheatEvent::Load(12.0, Some(3_000)), 5_000, true),
        slow((100, 500), PreheatEvent::Load(6.0, None), 5_000, true),
    ] {
        for seed in 0..20 {
            let world = run_preheat(shape, seed);
            let early: Vec<_> = world
                .violations
                .iter()
                .filter(|v| v.invariant == Invariant::I13)
                .collect();
            assert!(early.is_empty(), "{shape:?}, seed {seed}: {early:?}");
        }
    }
}

/// review-750's #802 grid shape: a slow scale (tares land 2.5 s after they're
/// sent) reading 1.5 g in preheat re-tares every 1.6 s at 0.3 g (at 1.5, 3.1
/// and 4.7 s), and a 4.4 s stall begins with the last one's wait open, a load
/// set down in it. The wait ends only on a reading: kept open through the
/// stall, it hid the gap, and the stall's return, coffee and the load, landed
/// as the tare, a weight stop at a true 28.0 g of 36. The wait now hides a
/// gap only for as long as it can last, so the shot is blind: late, never
/// early.
#[test]
fn a_stall_over_an_open_tare_wait_is_still_a_gap() {
    for stall_from in [5_000, 5_500] {
        for grams in [7.0, 9.5, 12.0] {
            let mut world = World::new_with_ghc(
                De1Params {
                    preinfusion: false,
                    ending: Ending::None,
                    idle_ignored: 0,
                    two_tap_steam: false,
                    unknown_pour: false,
                    heating_ms: 6_000,
                },
                0.0,
                5_000,
                false,
                false,
                Some(0),
            );
            world.set_tare_latency(2_500);
            world.set_untared_cup(1.5);
            for op in [
                Op::Advance { ms: 100 },
                Op::GroupHead(MachineState::Espresso),
                Op::Advance { ms: stall_from },
                Op::Scale(ScaleMode::Stall),
                Op::Advance { ms: 2_200 },
                Op::Load { grams, ms: None },
                Op::Advance { ms: 2_200 },
                Op::Scale(ScaleMode::Healthy),
                Op::Advance { ms: 60_000 },
            ] {
                world.apply(&op);
            }
            assert!(
                world.violations.is_empty(),
                "{stall_from} ms, {grams} g: {:?}",
                world.violations
            );
            assert!(
                world.stops.first().is_some_and(|(_, g)| *g >= 36.0),
                "{stall_from} ms, {grams} g: {:?}",
                world.stops
            );
        }
    }
}

/// The whole preheat grid: early stops (none expected), and the tares each
/// shot sent, by auto-tare and scale (X31's measurement). Run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a report, not a gate"]
fn report_preheat_grid() {
    use std::collections::BTreeMap;
    let mut tares: BTreeMap<(bool, bool), BTreeMap<u32, u32>> = BTreeMap::new();
    let mut early = Vec::new();
    let mut late = 0u32;
    let shapes = preheat_grid(1);
    for (i, shape) in shapes.iter().enumerate() {
        let world = run_preheat(*shape, i as u64);
        early.extend(
            world
                .violations
                .iter()
                .filter(|v| v.invariant == Invariant::I13)
                .map(|v| format!("{shape:?}: {v}")),
        );
        late += u32::from(world.stops.first().is_some_and(|(_, g)| *g > 42.0));
        *tares
            .entry((shape.auto_tare, shape.noisy))
            .or_default()
            .entry(world.coverage.tares)
            .or_default() += 1;
    }
    println!(
        "{} shapes; early: {}; stopped past 42 g: {late}",
        shapes.len(),
        early.len()
    );
    for e in early.iter().take(40) {
        println!("  EARLY {e}");
    }
    for ((auto_tare, noisy), counts) in &tares {
        println!("auto-tare {auto_tare}, noisy {noisy}: tares per shot {counts:?}");
    }
}

/// Seed 20261203 at 5,000 cases on main after #792, shrunk: a 5 g touch on
/// a 5 Hz scale, drawn "through the tare" but landing on a shot an app start
/// had already poured into (the group head starts nothing), so no tare goes
/// through it. Inside the step band it reads as coffee: §3.5's in-band limit,
/// the same touch as "touch mid-pour (in-band)" and excused as that. On main
/// before #792 too.
#[test]
fn an_in_band_touch_on_a_pour_already_running_is_the_known_limit() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: true,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 38.060257,
                    settled_g: 38.29625,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 34.596992,
                    settled_g: 60.334656,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 31.448683,
                    settled_g: 31.66892,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 40.639038,
                    settled_g: 41.913963,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 34.753563,
                    settled_g: 33.450077,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 35.370983,
                    settled_g: 35.946613,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 40.55705,
                    settled_g: 41.532482,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 33.76563,
                    settled_g: 49.673073,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 30.860563,
                    settled_g: 31.029245,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.438065,
                    settled_g: 31.123783,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.779236,
                    settled_g: 32.120216,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.118053,
                    settled_g: 30.095621,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 44.97254,
                    settled_g: 44.457165,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 32.02412,
                    settled_g: 32.243725,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 43.98022,
                    settled_g: 44.43768,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 44.352894,
                    settled_g: 44.564087,
                    dose_g: 18.0,
                    machine: true,
                },
            ],
            ops: vec![Op::DoseScaleConnect, Op::FlowEstimateStop(true)],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 17749268278310140778,
        retention_g: 4.0,
        dose_g: 17.0,
        shots: vec![(
            vec![
                Op::AppStart { yield_g: 18.0 },
                Op::DoseWeigh { grams: 0.0 },
                Op::DoseScaleConnect,
                Op::Advance { ms: 18200 },
            ],
            RealShot {
                start: Op::GroupHead(MachineState::Espresso),
                disturbance: Some(Disturbance::TouchThroughTare {
                    at_ms: 0,
                    grams: 5.0,
                    ms: 1500,
                }),
                during: vec![],
            },
        )],
    };
    let blames = blamed(&case);
    assert!(!blames.is_empty(), "the limit still shows");
    for blame in &blames {
        assert_eq!(blame.shape, "touch mid-pour (in-band) @ 5 Hz");
        assert!(known_failure(blame, &case).is_some(), "{}", blame.violation);
    }
}

/// The same seed's case unshrunk: three shots, the last with its target moved
/// to 60 g and a ratio dialled before it. I13-late's outer bound took the
/// oracle's 18 g for the backstop and failed a shot the core had bounded. It
/// now reads the core's own legs.
#[test]
fn the_outer_bound_reads_the_cores_own_legs() {
    let case = RealCase {
        setup: Case {
            params: De1Params {
                preinfusion: false,
                ending: Ending::Prompt,
                idle_ignored: 0,
                two_tap_steam: true,
                unknown_pour: false,
                heating_ms: 1000,
            },
            headspace_ml: 0.0,
            lane_timeout_ms: 10000,
            read_only: false,
            pre_flush: false,
            pace: None,
            untared_cup_g: None,
            tare_latency_ms: 100,
            ghc_info: Some(0),
            ledger: vec![
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 38.060257,
                    settled_g: 38.29625,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 34.596992,
                    settled_g: 60.334656,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 31.448683,
                    settled_g: 31.66892,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 40.639038,
                    settled_g: 41.913963,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 34.753563,
                    settled_g: 33.450077,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 35.370983,
                    settled_g: 35.946613,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 40.55705,
                    settled_g: 41.532482,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 33.76563,
                    settled_g: 49.673073,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 30.860563,
                    settled_g: 31.029245,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.438065,
                    settled_g: 31.123783,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 30.779236,
                    settled_g: 32.120216,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 31.118053,
                    settled_g: 30.095621,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 44.97254,
                    settled_g: 44.457165,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 32.02412,
                    settled_g: 32.243725,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: false,
                    c_shot: 1.0,
                    v_ml: 43.98022,
                    settled_g: 44.43768,
                    dose_g: 18.0,
                    machine: true,
                },
                LedgerSpec {
                    profile_b: true,
                    c_shot: 1.4,
                    v_ml: 44.352894,
                    settled_g: 44.564087,
                    dose_g: 18.0,
                    machine: true,
                },
            ],
            ops: vec![Op::DoseScaleConnect, Op::FlowEstimateStop(true)],
        },
        pace: ScalePace {
            every_ms: 200,
            burst_ms: 0,
            jitter_ms: 40,
        },
        jitter_seed: 17749268278310140778,
        retention_g: 10.0,
        dose_g: 17.5,
        shots: vec![
            (
                vec![
                    Op::Advance { ms: 16800 },
                    Op::DoseWeigh { grams: 0.0 },
                    Op::DuplicateWrites(1),
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: None,
                    during: vec![],
                },
            ),
            (
                vec![],
                RealShot {
                    start: Op::AppStart { yield_g: 18.0 },
                    disturbance: Some(Disturbance::LoadLeftOn {
                        at_ms: 33700,
                        grams: 249.0,
                    }),
                    during: vec![
                        (32200, Op::SetVolumeLimit(None)),
                        (59600, Op::DialRatio(None)),
                        (12100, Op::DialRatio(Some(16.0))),
                    ],
                },
            ),
            (
                vec![
                    Op::LinkDown { ms: 9700 },
                    Op::Advance { ms: 23500 },
                    Op::Advance { ms: 16900 },
                    Op::DoseScaleConnect,
                    Op::MuteSamples { ms: 200 },
                    Op::Advance { ms: 24400 },
                    Op::LinkDown { ms: 27500 },
                    Op::GroupHead(MachineState::Espresso),
                    Op::SetProfileTarget(Some(60.0)),
                ],
                RealShot {
                    start: Op::GroupHead(MachineState::Espresso),
                    disturbance: Some(Disturbance::ShortStall {
                        at_ms: 33000,
                        ms: 500,
                        backlog: Some((50, 14)),
                    }),
                    during: vec![],
                },
            ),
        ],
    };
    let broken = unlisted(&case);
    assert!(broken.is_empty(), "{broken:#?}");
}
