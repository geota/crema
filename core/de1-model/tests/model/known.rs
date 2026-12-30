//! The known-failure list: what a broken invariant is blamed on, the shapes that may still break (each with its cause and ceiling), and the reports that are its evidence.

use super::*;

/// An enforced violation of a realistic run, and what's to blame for it.
pub(crate) struct Blame {
    pub(crate) violation: de1_model::Violation,
    /// `"kind @ pace"`, or `"clean @ pace"`.
    pub(crate) shape: String,
}

/// Each enforced violation of a realistic run with the shape to blame: the
/// disturbance whose removal clears it from its shot. Its own shot's first;
/// then an earlier shot's, latest first, whose effect carried over (the shape
/// then reads "kind, a shot before"). If none clears it, a clean shot's, so a
/// failure no disturbance causes is never excused by the known list.
pub(crate) fn blamed(case: &RealCase) -> Vec<Blame> {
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
/// as a seed in `proptest-regressions/properties.txt`: a seed replays only while
/// [`realistic_case`] draws the same cases, and any change to the generator
/// turns it into another case (#784 did, to all three committed then).
pub(crate) struct Known {
    pub(crate) invariant: Invariant,
    /// `"kind @ pace"`: the pace may be `any`, and the kind `*` for any
    /// disturbance. A clean shot only with a [`Cause`] other than the
    /// disturbance.
    pub(crate) shape: &'static str,
    /// What must cause it for the entry to excuse it.
    pub(crate) cause: Cause,
    /// The most cases breaking it on the committed sample
    /// (`known_failures_stay_under_their_ceilings`).
    pub(crate) ceiling: u32,
}

/// What a known failure must be caused by, checked by removing it and
/// running again: without it, the violation must be gone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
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

pub(crate) const fn known(invariant: Invariant, shape: &'static str, ceiling: u32) -> Known {
    Known {
        invariant,
        shape,
        cause: Cause::Disturbance,
        ceiling,
    }
}

pub(crate) const KNOWN_FAILURES: &[Known] = &[
    // Early, at burst pace only: the Bookoo's truth after its zeros. Not the
    // backlog's flow, which the flow estimator's same-reading rule fixed
    // (#763's burst rows): this fails as often with the rule as without, and
    // goes with the truth-return work.
    known(Invariant::NoEarlyStop, "Bookoo tare episode @ burst", 0),
    // Early, rarely, and only with two faults (a documented limit): a touch
    // on a shot whose pre-flow state reports were lost. Its shot-start tare
    // goes out at first flow, the touch lands before the weight is trusted,
    // and the scale estimate that takes over counts water that hasn't
    // reached the cup (the committed sample's 16,191st, at burst pace; on
    // main too). Excused only
    // where removing the lost reports clears it: a touch alone must hold.
    Known {
        invariant: Invariant::NoEarlyStop,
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
    known(Invariant::NoEarlyStop, "load left on (in-band) @ 2 Hz", 0),
    known(Invariant::NoEarlyStop, "load left on (in-band) @ 5 Hz", 0),
    // Early: the same limit for a live touch inside the band, a 5 g touch at
    // 5 Hz (band 5.4 g) reading as coffee, stopping at a true 28 to 30 g of
    // 36 (CP's and review-stop2's runs; main too). The shape names a touch
    // in-band only when its weight is at or under its pace's band, so a
    // heavier touch must still hold.
    known(Invariant::NoEarlyStop, "touch mid-pour (in-band) @ 2 Hz", 0),
    known(Invariant::NoEarlyStop, "touch mid-pour (in-band) @ 5 Hz", 0),
    // The same at burst pace, whose readings land 500 ms apart: its band is
    // 2 Hz's (9.5 g), and an 8 g load reads as coffee (the committed
    // sample's 7,299th, pinned by hand).
    known(Invariant::NoEarlyStop, "load left on (in-band) @ burst", 0),
    // Late, on purpose: an anomaly before the gate made the shot blind
    // (#753 step 2), and with no water leg (no ledger to bound the water, or
    // no estimate to count it) the backstop ends it (X29's cost). Excused
    // only where a qualifying ledger clears it, or there's no estimate;
    // first, so the shapes below count only the rest. 38 since a stall that
    // outlasts a tare's wait is blind too (#802): one more sample case ends
    // on the backstop.
    // 39 since a dose change uploads nothing (#1530): in one sample case that
    // upload failed on a hung write and the shot was refused; now it runs.
    Known {
        invariant: Invariant::StopsNearTargetWhenScaleRecovers,
        shape: "* @ any",
        cause: Cause::NoWaterLeg,
        ceiling: 39,
    },
    // Late. The disturbance takes the weight stop for the rest of the shot,
    // though the scale reads the truth again, and the shot runs on to the
    // blind water leg (#753), which lands past the target by its margin, or
    // to the volume backstop. #780 and #753 step 1 each passed alone;
    // together one sample case (2 Hz, a 9.7 s zero) passes target + 6 g with
    // no stop yet. (#795 had it at 3 while #762's too-slow latch held the
    // refusal through a Bookoo episode's return; #793's slow-then-recovered
    // rule lifts it there.)
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "Bookoo tare episode @ any",
        1,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "garbage packet @ any",
        0,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "late cup @ any",
        0,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "long stall @ burst",
        0,
    ),
    // The burst-gap defect again, run late (#781 fixes the burst).
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "short stall @ burst",
        0,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "reconnect @ any",
        0,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "slow tare @ any",
        0,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "touch mid-pour @ any",
        6,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "touch mid-pour (in-band) @ any",
        0,
    ),
    known(
        Invariant::StopsNearTargetWhenScaleRecovers,
        "touch through the tare @ any",
        0,
    ),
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
    known(Invariant::NoLateStopOnHonestShot, "slow tare @ any", 0),
    known(
        Invariant::NoLateStopOnHonestShot,
        "stall for good @ 2 Hz",
        0,
    ),
];

/// The listed entry that excuses `blame`, if one does.
pub(crate) fn known_failure(blame: &Blame, case: &RealCase) -> Option<&'static Known> {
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
pub(crate) fn last_dose(case: &RealCase) -> f32 {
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
pub(crate) fn case_doses(case: &RealCase) -> Vec<f32> {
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
pub(crate) fn caused_by(cause: Cause, blame: &Blame, case: &RealCase) -> bool {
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
pub(crate) fn cleared(quiet: &RealCase, blame: &Blame) -> bool {
    let at = blame.violation.at_ms;
    !run_realistic(quiet)
        .0
        .violations
        .iter()
        .any(|v| v.invariant == blame.violation.invariant && v.at_ms.abs_diff(at) <= 5_000)
}

/// The enforced violations of a realistic run that aren't listed as known.
pub(crate) fn unlisted(case: &RealCase) -> Vec<String> {
    blamed(case)
        .into_iter()
        .filter(|blame| known_failure(blame, case).is_none())
        .map(|blame| format!("{} [{}]", blame.violation, blame.shape))
        .collect()
}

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
pub(crate) const CEILING_CASES: u32 = 500;

/// Whether `case` breaks `invariant` on a shot of `kind` (any pace).
pub(crate) fn fails_as(case: &RealCase, invariant: Invariant, shape: &str) -> bool {
    blamed(case)
        .iter()
        .any(|b| b.violation.invariant == invariant && b.shape == shape)
}

/// The simplest case the tree shrinks to that still breaks `invariant` on a
/// shot of `shape`.
pub(crate) fn shrink_to(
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
pub(crate) fn brief(case: &RealCase) -> String {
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
