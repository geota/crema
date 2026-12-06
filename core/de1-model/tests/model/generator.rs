//! The generators: the multi-fault cases and their ops, the realistic model (one disturbance per shot), and the runs that drive a `World` from them.

use super::*;

pub(crate) fn params() -> impl Strategy<Value = De1Params> {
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

pub(crate) fn target() -> impl Strategy<Value = Option<f32>> {
    prop_oneof![
        Just(None),
        Just(Some(18.0f32)),
        Just(Some(36.0f32)),
        Just(Some(60.0f32))
    ]
}

pub(crate) fn scale_mode() -> impl Strategy<Value = ScaleMode> {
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
pub(crate) struct Pace {
    pub(crate) mode: ScaleMode,
    pub(crate) stall_at_g: Option<f32>,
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
pub(crate) fn scale_pace() -> impl Strategy<Value = Option<Pace>> {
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

pub(crate) fn flow_mode() -> impl Strategy<Value = MachineState> {
    prop_oneof![
        4 => Just(MachineState::Espresso),
        1 => Just(MachineState::HotWater),
        1 => Just(MachineState::HotWaterRinse),
        1 => Just(MachineState::Steam),
    ]
}

/// A ratio (the `x` of 1:x), or none: a filter's 1:16 goes past the 150 g top.
pub(crate) fn ratio() -> impl Strategy<Value = Option<f32>> {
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
pub(crate) fn user_op() -> impl Strategy<Value = Op> {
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
pub(crate) fn load_op() -> impl Strategy<Value = Op> {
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
pub(crate) fn fault_op() -> impl Strategy<Value = Op> {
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

pub(crate) fn op() -> impl Strategy<Value = Op> {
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
pub(crate) struct Case {
    pub(crate) params: De1Params,
    pub(crate) headspace_ml: f32,
    pub(crate) lane_timeout_ms: u64,
    pub(crate) read_only: bool,
    pub(crate) pre_flush: bool,
    /// The scale's pace from the start, if not 10 Hz.
    pub(crate) pace: Option<Pace>,
    /// An untared cup on the scale from the start, grams.
    pub(crate) untared_cup_g: Option<f32>,
    /// The scale's tare latency, ms: a real one lands in 50 to 500 ms, and a
    /// slow scale's up to a second (REVIEW-454 B1).
    pub(crate) tare_latency_ms: u64,
    /// The machine's `GhcInfo` word, `None` for a read that never lands
    /// (#653: the start policy).
    pub(crate) ghc_info: Option<u32>,
    /// The weighed rows the shell seeds the ledger with (#675): honest ones
    /// and adversarial ones (outliers, stalls, odd multipliers and doses).
    pub(crate) ledger: Vec<LedgerSpec>,
    pub(crate) ops: Vec<Op>,
}

/// One weighed ledger row: profile B or not, `C_shot`, the water that
/// reached the puck, the settled weight and the dose. The water is relative
/// to the machine (#753): `v_ml` is what the row adds on top of the sim's
/// headspace when [`LedgerSpec::machine`] is set, as a weighed shot on this
/// machine records it; an adversarial row's is absolute.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LedgerSpec {
    pub(crate) profile_b: bool,
    pub(crate) c_shot: f32,
    pub(crate) v_ml: f32,
    pub(crate) settled_g: f32,
    pub(crate) dose_g: f32,
    pub(crate) machine: bool,
}

impl LedgerSpec {
    /// The water the row records, ml, on a machine with `headspace_ml`.
    pub(crate) fn water_ml(&self, headspace_ml: f32) -> f32 {
        if self.machine {
            self.v_ml + headspace_ml
        } else {
            self.v_ml
        }
    }
}

/// A dose-scale op (#664): a weigh in, under or over the dose range, a lift
/// (0 g), a drop or a reconnect.
pub(crate) fn dose_op() -> impl Strategy<Value = Op> {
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

pub(crate) fn ledger_spec() -> impl Strategy<Value = LedgerSpec> {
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
pub(crate) fn ledger_strategy() -> impl Strategy<Value = Vec<LedgerSpec>> {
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
pub(crate) const LEDGER_SHIFT_MAX_ML: f32 = 10.0;

/// `rows` as a persisted ledger for the sim machine, whose headspace is
/// `headspace_ml`.
pub(crate) fn ledger_json(rows: &[LedgerSpec], headspace_ml: f32) -> String {
    ledger_state(rows, headspace_ml).to_json()
}

/// [`ledger_json`]'s ledger.
pub(crate) fn ledger_state(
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
pub(crate) const ESTIMATE_HEADSPACE_MAX_ML: f32 = 23.0;

pub(crate) fn case() -> impl Strategy<Value = Case> {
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
pub(crate) fn with_lit_presses(ops: Vec<Op>) -> Vec<Op> {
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
pub(crate) fn ghc_info() -> impl Strategy<Value = Option<u32>> {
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
pub(crate) fn without_slow_scale_disturbances(paced: bool, ops: Vec<Op>) -> Vec<Op> {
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

pub(crate) fn run(case: &Case) -> World {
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
pub(crate) enum Disturbance {
    /// The scale goes quiet for 0.3 to 1.5 s, then resumes: with the backlog
    /// it weighed meanwhile in a burst, or with nothing.
    ShortStall {
        at_ms: u64,
        ms: u64,
        /// With the backlog: the share of it that arrives, percent, and the
        /// spacing of its readings, 1 to 60 ms (Decenza's field log shows
        /// partial catch-up; widened from 20 ms at review-750's request on
        /// #781).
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
    pub(crate) fn kind_at(&self, pace: ScalePace, from_ms: Option<u64>) -> &'static str {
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

    pub(crate) fn kind(&self) -> &'static str {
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
    pub(crate) fn ops(&self, tare_latency_ms: u64) -> (Vec<Op>, Vec<(u64, Op)>, Vec<Op>) {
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
pub(crate) const SHOT_WINDOW_MS: u64 = 90_000;

/// Roughly when water reaches the group after a start: the preheat and its
/// last 500 ms, ms.
pub(crate) fn flow_from_ms(heating_ms: u64) -> u64 {
    heating_ms + 500
}

/// A disturbance for a shot whose preheat is `heating_ms`, with the
/// catalog's weights (§5.1).
pub(crate) fn disturbance(
    heating_ms: u64,
    tare_latency_ms: u64,
) -> impl Strategy<Value = Disturbance> {
    let flow = flow_from_ms(heating_ms);
    let pour = move || (0u64..=350).prop_map(move |t| flow + t * 100);
    prop_oneof![
        25 => (
            pour(),
            3u64..=15,
            prop_oneof![
                Just(None),
                ((3u8..=10).prop_map(|p| p * 10), 1u64..=60).prop_map(Some),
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
pub(crate) fn realistic_pace() -> impl Strategy<Value = ScalePace> {
    let jitter = || prop_oneof![Just(0u64), Just(40u64)];
    prop_oneof![
        12 => jitter().prop_map(|jitter_ms| ScalePace { every_ms: 100, burst_ms: 0, jitter_ms }),
        5 => jitter().prop_map(|jitter_ms| ScalePace { every_ms: 200, burst_ms: 0, jitter_ms }),
        2 => jitter().prop_map(|jitter_ms| ScalePace { every_ms: 500, burst_ms: 0, jitter_ms }),
        1 => Just(ScalePace { every_ms: 100, burst_ms: 500, jitter_ms: 0 }),
    ]
}

pub(crate) fn pace_name(pace: ScalePace) -> &'static str {
    match (pace.every_ms, pace.burst_ms) {
        (_, b) if b > 0 => "burst",
        (100, _) => "10 Hz",
        (200, _) => "5 Hz",
        _ => "2 Hz",
    }
}

/// What a user does during a shot, or between shots, that isn't a scale
/// disturbance: settings, a stop, another mode, and the DE1 link's faults.
pub(crate) fn during_op() -> impl Strategy<Value = Op> {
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
pub(crate) fn de1_fault_op() -> impl Strategy<Value = Op> {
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
pub(crate) struct RealShot {
    /// What starts it: a group-head press or an app start.
    pub(crate) start: Op,
    /// Its one scale disturbance, or none (about half the shots).
    pub(crate) disturbance: Option<Disturbance>,
    /// Other things that happen during it, at offsets from its start, ms.
    pub(crate) during: Vec<(u64, Op)>,
}

/// A realistic case: [`Case`]'s fixed setup, the scale's pace, then shots,
/// each after some ordinary use (no scale faults in it; a clean espresso
/// may start there too).
#[derive(Debug, Clone)]
pub(crate) struct RealCase {
    pub(crate) setup: Case,
    pub(crate) pace: ScalePace,
    pub(crate) jitter_seed: u64,
    /// The machine's puck retention beyond 0.95 × the dose, g: the puck
    /// holds that much of each espresso's water (Decenza's model).
    pub(crate) retention_g: f32,
    /// The dose really in the basket, g: what the puck holds water for,
    /// whatever dose the user typed or left at the profile's 18 g.
    pub(crate) dose_g: f32,
    pub(crate) shots: Vec<(Vec<Op>, RealShot)>,
}

pub(crate) fn real_shot(heating_ms: u64, tare_latency_ms: u64) -> impl Strategy<Value = RealShot> {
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
pub(crate) fn realistic_case() -> impl Strategy<Value = RealCase> {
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
pub(crate) fn realistic_ops(case: &RealCase) -> (Vec<Op>, Vec<(usize, usize)>) {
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
pub(crate) struct Window {
    pub(crate) from_ms: u64,
    pub(crate) to_ms: u64,
}

/// A qualifying ledger of 20 of this machine's weighed shots at `dose_g`, as
/// a user with a scale has, each keeping `shift_ml` less than the shot will.
pub(crate) fn machine_ledger(dose_g: f32, shift_ml: f32) -> Vec<LedgerSpec> {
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
pub(crate) fn realistic_ledger(
    case: &RealCase,
) -> Option<de1_domain::flow_calibration::FlowCalibrationState> {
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

pub(crate) fn run_realistic(case: &RealCase) -> (World, Vec<Window>) {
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

/// `count` realistic cases' value trees from a fixed seed, to run and shrink.
pub(crate) fn sample_real_trees(count: u32) -> Vec<<BoxedStrategy<RealCase> as Strategy>::Tree> {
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

/// `count` cases from a fixed seed.
pub(crate) fn sample_cases(count: u32) -> Vec<Case> {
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
pub(crate) fn sweep_cases(full: u32) -> u32 {
    std::env::var("SWEEP_CASES")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
        .map_or(full, |cap| cap.min(full))
}

/// The realistic model with #664's dose scale: weighs, drops and reconnects
/// set into the ops between shots, a weigh in the dose range being the
/// basket's dose. The enforced property draws it (#773).
pub(crate) fn realistic_case_with_dose() -> impl Strategy<Value = RealCase> {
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
