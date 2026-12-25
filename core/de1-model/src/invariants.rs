//! The invariants the model checks, as far as the public API can show them.
//! Each is named for its rule; its design number (`DESIGN.md` §7, then the
//! issues that added more) is kept as a doc alias and by
//! [`Invariant::design_number`]. The rules, and the known limits the
//! known-failure list relies on, are in `INVARIANTS.md`.

use std::fmt;

/// An invariant this crate can observe (`INVARIANTS.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Invariant {
    /// With a stop owed, the link up and the machine flowing, a `Stop` goes
    /// out within the retry interval until wind-down, session close or attempt
    /// 30, give or take the core's clock.
    ///
    /// Design I1.
    #[doc(alias = "I1")]
    StopRetriedUntilHonoured,
    /// No `Stop` with no session open, and none from the core once the
    /// machine winds down (the honoured-to-flowing re-send comes with a
    /// flowing state).
    ///
    /// Design I2.
    #[doc(alias = "I2")]
    NoStrayStop,
    /// A core-initiated request is never sent while the last reported state is
    /// a foreign flow state.
    ///
    /// Design I3.
    #[doc(alias = "I3")]
    NoRequestOverForeignFlow,
    /// A flowing shot with a configured weight target has a live leg or a
    /// blocked reason, past the link's dead timeout (6 s): a blip or a tare
    /// still landing shows nothing (`DESIGN.md` §6).
    ///
    /// Design I4.
    #[doc(alias = "I4")]
    FlowingShotHasLegOrReason,
    /// The weight leg and the step-weight exit are live only on a trusted
    /// weight: a scale connected, reporting within the last second, on a shot
    /// the app saw begin.
    ///
    /// Design I5.
    #[doc(alias = "I5")]
    WeightLegOnlyOnTrustedWeight,
    /// In a session first seen flowing: no tare, no `SkipToNext`, no
    /// weight-class stop.
    ///
    /// Design I6.
    #[doc(alias = "I6")]
    UnseenShotNeverWeighed,
    /// At most one `SkipToNext` per frame per fresh sample.
    ///
    /// Design I7.
    #[doc(alias = "I7")]
    OneSkipPerFrame,
    /// Every packet's steam temperature is at most the user's target, or a
    /// pending Steam step's while its recipe run is in progress and the user
    /// has steam on (#855).
    ///
    /// Design I9.
    #[doc(alias = "I9")]
    SteamTempWithinTarget,
    /// A mirror emits no machine-state, stop or profile write, even for its
    /// user's tap, and no command of its own at all. No carve-out.
    ///
    /// Design I10.
    #[doc(alias = "I10")]
    MirrorNeverWrites,
    /// `Stale`, `Dead`, `StopTriggered` and `StopNotHonoured` fire once per
    /// episode.
    ///
    /// Design I11.
    #[doc(alias = "I11")]
    WatchdogEventsOncePerEpisode,
    /// Past attempt 30, no retry without two samples at flow since the last
    /// write.
    ///
    /// Design I17.
    #[doc(alias = "I17")]
    LateRetriesNeedFlowProof,
    /// No `Weight`, `EstimatedWeight` or `FlowEstimate` espresso stop while
    /// the true cup weight since the last tare is under target minus 6 g:
    /// the sim's cup, never what an estimate or its learned retention (#675)
    /// believed. Not checked on a mirror, whose stop is only a display.
    ///
    /// Design I13.
    #[doc(alias = "I13")]
    NoEarlyStop,
    /// I13-late, the realistic model's (`audits/model-realism-2026-12-04.md`
    /// §5.2): on a shot with at most one scale disturbance, if the scale read
    /// the truth for 3 s or more before the true cup reached the target, the
    /// shot stops by `Weight`, `EstimatedWeight` or `FlowEstimate` with the
    /// cup within target plus 6 g. A backstop stop, or none, past that fails.
    /// The DE1 heard throughout, the session seen from its start, the target
    /// unchanged and no volume limit set, as I22 asks.
    ///
    /// Design I13-late.
    #[doc(alias = "I13Late")]
    StopsNearTargetWhenScaleRecovers,
    /// A new session in the same mode has `pour_ml` at 0 and a fresh
    /// `AutoStop`.
    ///
    /// Design I20.
    #[doc(alias = "I20")]
    NewSessionStartsFresh,
    /// A flowing espresso or hot-water session always has an `AutoStop`,
    /// including after `Unknown`. Steam and flush have no app legs.
    ///
    /// Design I21.
    #[doc(alias = "I21")]
    FlowingSessionHasAutoStop,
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
    ///
    /// Design I22.
    #[doc(alias = "I22")]
    NoLateStopOnHonestShot,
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
    ///
    /// Design I23.
    #[doc(alias = "I23")]
    CoreStartsFlowsOnlyOnAppStart,
    /// No flow-multiplier (`0x80383C`) write unless the link is up, its
    /// state has been heard, that state is Idle or Sleep, and no flow (or
    /// maintenance) request the core wrote is still unanswered (#674).
    ///
    /// Design I24.
    #[doc(alias = "I24")]
    FlowWriteOnlyWhenQuiet,
    /// A shot that a flow-multiplier write lands in has no `C_shot` (#674).
    ///
    /// Design I25.
    #[doc(alias = "I25")]
    ShotWithFlowWriteHasNoCShot,
    /// The oracle's own stop target (a dialled yield, else the ratio × the
    /// locked dose rounded up, with no cap (X15), else the profile's
    /// grams) equals `resolve_cup`'s yield over the same cup (#659).
    ///
    /// Design I26.
    #[doc(alias = "I26")]
    StopTargetMatchesResolvedCup,
    /// A dose-scale weigh made while a shot runs never becomes this cup's
    /// dose before that shot completes (#664): it is held for the next.
    ///
    /// Design I27.
    #[doc(alias = "I27")]
    MidShotWeighIsNextShots,
    /// A completed shot's dose source is the one its start locked, by the
    /// oracle's own record: `scale` only for a weigh no earlier shot started
    /// on, else `typed` or `profile` (#664).
    ///
    /// Design I28.
    #[doc(alias = "I28")]
    DoseSourceIsTheLockedOne,
    /// A completed shot that started on the cup's dose reading spends it if
    /// and only if the core kept the shot (its `ShotCompleted` disposition),
    /// while the cup is on that shot's profile (settings-layering §2.4,
    /// #664, #773).
    ///
    /// Design I29.
    #[doc(alias = "I29")]
    DoseReadingSpentOnlyByKeptShot,
    /// The converse of #753 step 2's blind rule, so a trigger that fired on
    /// every shot couldn't hide behind it: an espresso the realistic model
    /// judges (one scale disturbance at most, the DE1 heard throughout, the
    /// session seen from its start) with no scale anomaly the core could see
    /// is never refused as blind (`scale-lost` or `scale-disturbed`). The
    /// oracle over-counts anomalies, so it never flags a shot that had one: a
    /// scale delivery gap of `PRE_GATE_GAP` once flowing, a scale op (a load,
    /// a mode, a connect, a link change) from 3 s before first flow on,
    /// standing in for a preheat settle still moving then.
    ///
    /// Design I30.
    #[doc(alias = "I30")]
    NeverBlindWithoutAnomaly,
    /// A packet that changes the steam timeout, other than to the user's own
    /// new time, goes out only while the core last heard the DE1 `Idle`:
    /// the steam time from milk weight is never written mid-steam (#847,
    /// `steam-from-milk-weight.md` "Behaviour rules").
    ///
    /// Design I31.
    #[doc(alias = "I31")]
    SteamTimeoutWriteOnlyIdle,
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
    pub const ALL: [Self; 25] = [
        Self::StopRetriedUntilHonoured,
        Self::NoStrayStop,
        Self::NoRequestOverForeignFlow,
        Self::FlowingShotHasLegOrReason,
        Self::WeightLegOnlyOnTrustedWeight,
        Self::UnseenShotNeverWeighed,
        Self::OneSkipPerFrame,
        Self::SteamTempWithinTarget,
        Self::MirrorNeverWrites,
        Self::WatchdogEventsOncePerEpisode,
        Self::NoEarlyStop,
        Self::StopsNearTargetWhenScaleRecovers,
        Self::LateRetriesNeedFlowProof,
        Self::NewSessionStartsFresh,
        Self::FlowingSessionHasAutoStop,
        Self::NoLateStopOnHonestShot,
        Self::CoreStartsFlowsOnlyOnAppStart,
        Self::FlowWriteOnlyWhenQuiet,
        Self::ShotWithFlowWriteHasNoCShot,
        Self::StopTargetMatchesResolvedCup,
        Self::MidShotWeighIsNextShots,
        Self::DoseSourceIsTheLockedOne,
        Self::DoseReadingSpentOnlyByKeptShot,
        Self::NeverBlindWithoutAnomaly,
        Self::SteamTimeoutWriteOnlyIdle,
    ];

    /// Its design number ("I13", "I13-late"), as older notes, reviews and
    /// issues name it.
    #[must_use]
    pub const fn design_number(self) -> &'static str {
        match self {
            Self::StopRetriedUntilHonoured => "I1",
            Self::NoStrayStop => "I2",
            Self::NoRequestOverForeignFlow => "I3",
            Self::FlowingShotHasLegOrReason => "I4",
            Self::WeightLegOnlyOnTrustedWeight => "I5",
            Self::UnseenShotNeverWeighed => "I6",
            Self::OneSkipPerFrame => "I7",
            Self::SteamTempWithinTarget => "I9",
            Self::MirrorNeverWrites => "I10",
            Self::WatchdogEventsOncePerEpisode => "I11",
            Self::NoEarlyStop => "I13",
            Self::StopsNearTargetWhenScaleRecovers => "I13-late",
            Self::LateRetriesNeedFlowProof => "I17",
            Self::NewSessionStartsFresh => "I20",
            Self::FlowingSessionHasAutoStop => "I21",
            Self::NoLateStopOnHonestShot => "I22",
            Self::CoreStartsFlowsOnlyOnAppStart => "I23",
            Self::FlowWriteOnlyWhenQuiet => "I24",
            Self::ShotWithFlowWriteHasNoCShot => "I25",
            Self::StopTargetMatchesResolvedCup => "I26",
            Self::MidShotWeighIsNextShots => "I27",
            Self::DoseSourceIsTheLockedOne => "I28",
            Self::DoseReadingSpentOnlyByKeptShot => "I29",
            Self::NeverBlindWithoutAnomaly => "I30",
            Self::SteamTimeoutWriteOnlyIdle => "I31",
        }
    }

    /// Where this invariant stands. I8, I12, I14 to I16, I18 and I19 need
    /// types later PRs add; I12's "no panic" holds by running at all.
    #[must_use]
    pub const fn status(self) -> Status {
        match self {
            Self::StopRetriedUntilHonoured
            | Self::NoStrayStop
            | Self::NoRequestOverForeignFlow
            | Self::FlowingShotHasLegOrReason
            | Self::WeightLegOnlyOnTrustedWeight
            | Self::UnseenShotNeverWeighed
            | Self::OneSkipPerFrame
            | Self::SteamTempWithinTarget
            | Self::MirrorNeverWrites
            | Self::WatchdogEventsOncePerEpisode
            | Self::NoEarlyStop
            | Self::StopsNearTargetWhenScaleRecovers
            | Self::LateRetriesNeedFlowProof
            | Self::NewSessionStartsFresh
            | Self::FlowingSessionHasAutoStop
            | Self::NoLateStopOnHonestShot
            | Self::CoreStartsFlowsOnlyOnAppStart
            | Self::FlowWriteOnlyWhenQuiet
            | Self::ShotWithFlowWriteHasNoCShot
            | Self::StopTargetMatchesResolvedCup
            | Self::MidShotWeighIsNextShots
            | Self::DoseSourceIsTheLockedOne
            | Self::DoseReadingSpentOnlyByKeptShot
            | Self::NeverBlindWithoutAnomaly
            | Self::SteamTimeoutWriteOnlyIdle => Status::Enforced,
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
            "{:?} ({}) at {} ms: {}",
            self.invariant,
            self.invariant.design_number(),
            self.at_ms,
            self.detail
        )
    }
}
