//! The design's invariants (§7), as far as the public API can show them.

use std::fmt;

/// An invariant from `DESIGN.md` §7 that this crate can observe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Invariant {
    /// With a stop owed, the link up and the machine flowing, a `Stop` goes
    /// out within the retry interval until wind-down, session close or attempt
    /// 30, give or take the core's clock.
    I1,
    /// No `Stop` with no session open, and none from the core once the
    /// machine winds down (the honoured-to-flowing re-send comes with a
    /// flowing state).
    I2,
    /// A core-initiated request is never sent while the last reported state is
    /// a foreign flow state.
    I3,
    /// A flowing shot with a configured weight target has a live leg or a
    /// blocked reason, past the link's dead timeout (6 s): a blip or a tare
    /// still landing shows nothing (`DESIGN.md` §6).
    I4,
    /// The weight leg and the step-weight exit are live only on a trusted
    /// weight: a scale connected, reporting within the last second, on a shot
    /// the app saw begin.
    I5,
    /// In a session first seen flowing: no tare, no `SkipToNext`, no
    /// weight-class stop.
    I6,
    /// At most one `SkipToNext` per frame per fresh sample.
    I7,
    /// Every packet's steam temperature is at most the user's target.
    I9,
    /// A mirror emits no machine-state, stop or profile write, even for its
    /// user's tap, and no command of its own at all. No carve-out.
    I10,
    /// `Stale`, `Dead`, `StopTriggered` and `StopNotHonoured` fire once per
    /// episode.
    I11,
    /// Past attempt 30, no retry without two samples at flow since the last
    /// write.
    I17,
    /// No `Weight`, `EstimatedWeight` or `FlowEstimate` espresso stop while
    /// the true cup weight since the last tare is under target minus 6 g:
    /// the sim's cup, never what an estimate or its learned retention (#675)
    /// believed. Not checked on a mirror, whose stop is only a display.
    I13,
    /// I13-late, the realistic model's (`audits/model-realism-2026-12-04.md`
    /// §5.2): on a shot with at most one scale disturbance, if the scale read
    /// the truth for 3 s or more before the true cup reached the target, the
    /// shot stops by `Weight`, `EstimatedWeight` or `FlowEstimate` with the
    /// cup within target plus 6 g. A backstop stop, or none, past that fails.
    /// The DE1 heard throughout, the session seen from its start, the target
    /// unchanged and no volume limit set, as I22 asks.
    I13Late,
    /// A new session in the same mode has `pour_ml` at 0 and a fresh
    /// `AutoStop`.
    I20,
    /// A flowing espresso or hot-water session always has an `AutoStop`,
    /// including after `Unknown`. Steam and flush have no app legs.
    I21,
    /// No `Weight` or `EstimatedWeight` espresso stop while the true cup
    /// weight is over target plus 6 g, on an honest session: the scale
    /// healthy, flapping or slow, connected to the core, the DE1 heard
    /// throughout, the session seen from its start, and the target unchanged,
    /// since the session opened (REVIEW-414 S3). A scale that goes `Stall` or
    /// `Silent` for good after the gate keeps the session honest (S5): the
    /// estimate must then stop it. On an honest session a `Volume` stop over
    /// target plus 6 g with no volume limit set fails too (the backstop fired
    /// where the estimate should have), and so does a pour past target plus
    /// 6 g with no stop asked for.
    I22,
    /// No flow request (an Espresso, Steam, HotWater or HotWaterRinse
    /// requested-state write) the core makes on its own (the post-steam
    /// purge, the pre-shot flush) unless the start policy is known
    /// `AppStart`. A user's own flow request goes out on every machine
    /// (#808), as de1app's `start_espresso`, `start_steam`, `start_water` and
    /// `start_flush` do (`de1plus/machine.tcl`): a machine that starts flows
    /// only from its group head lights the matching button and waits for the
    /// press (UL compliance, the firmware's), which the sim models. What the
    /// core starts by itself would light a button nobody asked for, and an
    /// unread `GhcInfo` may be such a machine (#811, review-739).
    I23,
    /// No flow-multiplier (`0x80383C`) write unless the link is up, its
    /// state has been heard, that state is Idle or Sleep, and no flow (or
    /// maintenance) request the core wrote is still unanswered (#674).
    I24,
    /// A shot that a flow-multiplier write lands in has no `C_shot` (#674).
    I25,
    /// The oracle's own stop target (a dialled yield, else the ratio × the
    /// locked dose rounded up, with no cap (X15), else the profile's
    /// grams) equals `resolve_cup`'s yield over the same cup (#659).
    I26,
    /// A dose-scale weigh made while a shot runs never becomes this cup's
    /// dose before that shot completes (#664): it is held for the next.
    I27,
    /// A completed shot's dose source is the one its start locked, by the
    /// oracle's own record: `scale` only for a weigh no earlier shot started
    /// on, else `typed` or `profile` (#664).
    I28,
    /// A completed shot that started on the cup's dose reading spends it if
    /// and only if the core kept the shot (its `ShotCompleted` disposition),
    /// while the cup is on that shot's profile (settings-layering §2.4,
    /// #664, #773).
    I29,
    /// The converse of #753 step 2's blind rule, so a trigger that fired on
    /// every shot couldn't hide behind it: an espresso the realistic model
    /// judges (one scale disturbance at most, the DE1 heard throughout, the
    /// session seen from its start) with no scale anomaly the core could see
    /// is never refused as blind (`scale-lost` or `scale-disturbed`). The
    /// oracle over-counts anomalies, so it never flags a shot that had one: a
    /// scale delivery gap of `PRE_GATE_GAP` once flowing, a scale op (a load,
    /// a mode, a connect, a link change) from 3 s before first flow on,
    /// standing in for a preheat settle still moving then.
    I30,
}

/// Whether a test failure on this invariant means a regression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Holds today; the model test fails on a violation.
    Enforced,
    /// Doesn't hold yet. The named PR fixes it and moves it to
    /// [`Enforced`](Status::Enforced).
    PendingPr(u8),
}

impl Invariant {
    /// Every invariant, for reports.
    pub const ALL: [Self; 24] = [
        Self::I1,
        Self::I2,
        Self::I3,
        Self::I4,
        Self::I5,
        Self::I6,
        Self::I7,
        Self::I9,
        Self::I10,
        Self::I11,
        Self::I13,
        Self::I13Late,
        Self::I17,
        Self::I20,
        Self::I21,
        Self::I22,
        Self::I23,
        Self::I24,
        Self::I25,
        Self::I26,
        Self::I27,
        Self::I28,
        Self::I29,
        Self::I30,
    ];

    /// Where this invariant stands. I8, I12, I14 to I16, I18 and I19 need
    /// types later PRs add; I12's "no panic" holds by running at all.
    #[must_use]
    pub const fn status(self) -> Status {
        match self {
            Self::I1
            | Self::I2
            | Self::I3
            | Self::I4
            | Self::I5
            | Self::I6
            | Self::I7
            | Self::I9
            | Self::I10
            | Self::I11
            | Self::I13
            | Self::I13Late
            | Self::I17
            | Self::I20
            | Self::I21
            | Self::I22
            | Self::I23
            | Self::I24
            | Self::I25
            | Self::I26
            | Self::I27
            | Self::I28
            | Self::I29
            | Self::I30 => Status::Enforced,
        }
    }
}

/// One broken invariant, with when and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// Which one.
    pub invariant: Invariant,
    /// Simulated time, ms.
    pub at_ms: u64,
    /// What happened.
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} at {} ms: {}",
            self.invariant, self.at_ms, self.detail
        )
    }
}
