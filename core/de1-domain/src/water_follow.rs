//! The pure rules of the hot water that follows a shot by itself (#864,
//! `planning/specs/shot-water.md`): which machines may have it, when it may
//! go, and whether the cup stayed where it was. The state machine is
//! `de1-app`'s `water_follow`.

use std::time::Duration;

use de1_protocol::is_bengle_model;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::firmware_builds::{KnownBuildState, known_firmware_build};
use crate::start_policy::{StartPolicy, start_policy};
use crate::weight_gate::DISTURB_RATE_G_S;

/// The delays the trial may try, seconds (spec, step B2).
pub const TRIAL_DELAYS_S: [u32; 4] = [2, 4, 6, 8];

/// From the DE1's first Idle report after the shot to the request.
pub const FOLLOW_DELAY: Duration = Duration::from_secs(4);
/// How long after [`FOLLOW_DELAY`] the request may still be let out.
pub const FOLLOW_WINDOW: Duration = Duration::from_secs(1);
/// How long a request that was let out may take to start water before the
/// card says that it didn't.
pub const FOLLOW_ENTRY: Duration = Duration::from_secs(5);
/// How long after a request was let out the water that starts is still taken
/// for it: stopped at its amounts, or at once if the user ended it. Later
/// water is the user's own, from the group head. A guess: how long a DE1
/// keeps a request is to be measured (`shot-water.md`, the session at the machine).
pub const FOLLOW_LATE: Duration = Duration::from_secs(60);

/// How soon after Crema decided to stop the shot the DE1 must have reported
/// its end and acknowledged the Stop. A real DE1 did both in 48 to 60 ms.
/// Later, someone may have stopped the shot at the machine meanwhile.
pub const STOP_ANSWER_MAX: Duration = Duration::from_millis(500);

/// The first build whose group head may take the app's water. An owner's
/// decision (#864) that hardware still has to confirm.
pub const GROUP_HEAD_FOLLOW_BUILD: u32 = 1359;

/// The cup scale may be silent for this long.
pub const CUP_GAP_MAX: Duration = Duration::from_secs(1);
/// A fall from the highest reading by more than this is a cup lifted, and a
/// step up of more a load set down. The cup must also end this near the
/// shot's settled weight.
pub const CUP_MOVED_G: f32 = 3.0;

/// The kinds of DE1 that may have the water, each tested on hardware for
/// itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowClass {
    /// Crema may start its flows.
    AppStart,
    /// Its flows start at the group head.
    GroupHead,
}

/// The classes that every build offers, the stable ones too. A group head is
/// one by the owner's decision (2027-01-01, #864), after real shots with the
/// water on a DE1 with firmware 1359. The session's steps where no water may
/// start are still to be done there.
pub const FOLLOW_CLASSES_PASSED: &[FollowClass] = &[FollowClass::GroupHead];

/// What the DE1 said of itself on this connection. `None`: not read on it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MachineFacts {
    /// The raw `GhcInfo` word.
    pub ghc_info: Option<u32>,
    /// The firmware build.
    pub firmware: Option<u32>,
    /// The machine model.
    pub model: Option<u32>,
}

/// The class of the machine, or `None` for one that can't have the water:
/// any fact not read, a Bengle, or a group head on firmware older than
/// [`GROUP_HEAD_FOLLOW_BUILD`] or on a build Decent withdrew.
#[must_use]
pub fn follow_class(facts: &MachineFacts) -> Option<FollowClass> {
    let (Some(_), Some(build), Some(model)) = (facts.ghc_info, facts.firmware, facts.model) else {
        return None;
    };
    if is_bengle_model(model) {
        return None;
    }
    match start_policy(facts.ghc_info) {
        StartPolicy::AppStart => Some(FollowClass::AppStart),
        StartPolicy::GroupHeadOnly => {
            let withdrawn = known_firmware_build(build)
                .is_some_and(|row| row.state == KnownBuildState::RolledBack);
            (build >= GROUP_HEAD_FOLLOW_BUILD && !withdrawn).then_some(FollowClass::GroupHead)
        }
        StartPolicy::Unknown => None,
    }
}

/// Whether hot water asked for right after a shot starts at once on this DE1,
/// though its flows otherwise wait for a press at the group head: for about 5
/// seconds after a shot, firmware 1359 or newer takes the app's request without
/// one. For the words only; it changes nothing that is sent. False while any
/// fact is unread.
#[must_use]
pub fn water_starts_after_shot(facts: &MachineFacts) -> bool {
    follow_class(facts) == Some(FollowClass::GroupHead)
}

/// Whether this build of Crema offers the water on `class`. `may_try`: the
/// build may try a class that hasn't passed yet (a nightly).
#[must_use]
pub fn follow_offered(class: FollowClass, may_try: bool) -> bool {
    may_try || FOLLOW_CLASSES_PASSED.contains(&class)
}

/// The least coffee, in grams over the shot's own zero, that shows a cup under
/// the spout. A shot that ended near 0 g ran past the cup, or past the scale.
pub const CUP_PROOF_G: f32 = 5.0;

/// The row of "Hot water after the shot" in Settings, on the DE1 connected
/// now.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaterFollowSetting {
    /// False: there is no row. This build offers the water on no such DE1.
    pub shown: bool,
    /// The switch can be tapped.
    pub enabled: bool,
    /// Grey until a DE1 is connected and has said what it is.
    pub needs_de1: bool,
    /// The line under the name.
    pub note: String,
    /// "Not tested on a real DE1 yet": only a build that may try it shows it.
    pub untested: bool,
}

const SETTING_NOTE: &str = "When a recipe goes from the shot straight to hot water, Crema starts \
     the water by itself. Needs a cup scale, and a cup under both spouts.";

/// The setting's row on the machine of `facts`, in a build that `may_try` a
/// class that hasn't passed.
#[must_use]
pub fn follow_setting(facts: &MachineFacts, may_try: bool) -> WaterFollowSetting {
    let hidden = WaterFollowSetting {
        shown: false,
        enabled: false,
        needs_de1: false,
        note: SETTING_NOTE.to_owned(),
        untested: false,
    };
    // Nothing this build could ever offer.
    if !may_try && FOLLOW_CLASSES_PASSED.is_empty() {
        return hidden;
    }
    if facts.model.is_some_and(is_bengle_model) {
        return hidden;
    }
    if let Some(class) = follow_class(facts) {
        let note = match class {
            FollowClass::AppStart => SETTING_NOTE.to_owned(),
            FollowClass::GroupHead => format!(
                "{SETTING_NOTE} You press Espresso on the group head; the water needs no press."
            ),
        };
        let shown = follow_offered(class, may_try);
        return WaterFollowSetting {
            shown,
            enabled: shown,
            note,
            untested: shown && !FOLLOW_CLASSES_PASSED.contains(&class),
            ..hidden
        };
    }
    // One that Crema can start, whatever else is still unread.
    if start_policy(facts.ghc_info) == StartPolicy::AppStart
        && !follow_offered(FollowClass::AppStart, may_try)
    {
        return hidden;
    }
    let known = facts.model.is_some() && start_policy(facts.ghc_info) != StartPolicy::Unknown;
    let Some(build) = facts.firmware.filter(|_| known) else {
        return WaterFollowSetting {
            shown: true,
            needs_de1: true,
            ..hidden
        };
    };
    // A group head whose firmware can't take it.
    WaterFollowSetting {
        shown: follow_offered(FollowClass::GroupHead, may_try),
        note: {
            let has = if build < GROUP_HEAD_FOLLOW_BUILD {
                format!("and has firmware {build}")
            } else {
                format!("and its firmware, {build}, is one that Decent withdrew")
            };
            format!(
                "This DE1 starts hot water only from its group head, {has}. This needs firmware \
                 {GROUP_HEAD_FOLLOW_BUILD} or newer: Settings › Machine › Update firmware."
            )
        },
        ..hidden
    }
}

/// Why the water waits for a tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowWait {
    /// The user stopped the shot.
    StoppedShot,
    /// The user tapped Stop between the shot and the water.
    Stopped,
    /// Crema's weight or volume stop didn't end the shot.
    ShotEnded,
    /// The shot put no coffee on the scale, so nothing shows that a cup is
    /// there.
    NoCoffee,
    CupMoved,
    Tared,
    /// An editor of the cup's values was opened (#1494).
    Edited,
    ScaleLost,
    LinkLost,
    /// It was asked for, and the DE1 didn't start it.
    NotStarted,
    /// Anything else: the DE1 was busy, or the time to ask for it passed.
    Missed,
}

impl FollowWait {
    /// The card's words: why, then what to do on a DE1 of `class`.
    #[must_use]
    pub const fn words(self, class: FollowClass) -> (&'static str, &'static str) {
        let title = match self {
            Self::StoppedShot => "You stopped the shot, so the water is waiting.",
            Self::Stopped => "Stopped before the water.",
            Self::ShotEnded => "The shot didn’t stop at its target, so the water is waiting.",
            Self::NoCoffee => "No coffee on the scale, so the water didn’t start.",
            Self::CupMoved => "The cup moved, so the water didn’t start.",
            Self::Tared => "The scale was tared, so the water didn’t start.",
            Self::Edited => "You opened a value to change, so the water is waiting.",
            Self::ScaleLost => "The scale dropped out, so the water didn’t start.",
            Self::LinkLost => "Lost the DE1 before the water started.",
            Self::NotStarted | Self::Missed => "The water didn’t start.",
        };
        let what = match (class, self) {
            (FollowClass::AppStart, Self::StoppedShot) => "Tap Start for it.",
            (FollowClass::AppStart, Self::CupMoved) => "Put it back, then tap Start.",
            (FollowClass::AppStart, Self::LinkLost) => "Once it’s back, tap Start.",
            (FollowClass::AppStart, _) => "Tap Start when you want it.",
            (FollowClass::GroupHead, Self::CupMoved) => {
                "Put it back, then press Water on the group head."
            }
            (FollowClass::GroupHead, Self::LinkLost) => {
                "Once it’s back, press Water on the group head."
            }
            (FollowClass::GroupHead, _) => "Press Water on the group head.",
        };
        (title, what)
    }
}

/// Whether the cup stayed on the scale from the automatic stop on. It reads
/// the scale's own weight: the weight filter hides lifts on purpose.
///
/// A scale can't see a cup slide sideways.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CupWatch {
    last: Option<(f32, Duration)>,
    watch: Option<Watch>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Watch {
    highest_g: f32,
    /// What the shot's own weight leaves out of the scale's.
    offset_g: f32,
    moved: bool,
}

impl CupWatch {
    /// The scale read `g` at `at`.
    pub fn reading(&mut self, g: f32, at: Duration) {
        let before = self.last.replace((g, at));
        let Some(watch) = self.watch.as_mut() else {
            return;
        };
        let still = before.is_some_and(|(was, then)| {
            let gap = at.saturating_sub(then);
            let step = CUP_MOVED_G.max(DISTURB_RATE_G_S * gap.as_secs_f32());
            gap <= CUP_GAP_MAX && g - was <= step && watch.highest_g - g <= CUP_MOVED_G
        });
        // Not a number is no answer either.
        watch.moved |= !still;
        watch.highest_g = watch.highest_g.max(g);
    }

    /// The automatic stop was decided: from here on the cup may not move.
    /// `offset_g`: what the scale reads over the shot's own weight.
    pub fn start(&mut self, offset_g: f32) {
        self.watch = Some(Watch {
            highest_g: self.last.map_or(f32::NEG_INFINITY, |(g, _)| g),
            offset_g,
            moved: self.last.is_none(),
        });
    }

    /// Whether the watch has begun.
    #[must_use]
    pub const fn started(&self) -> bool {
        self.watch.is_some()
    }

    /// The cup hasn't moved, as far as a reading no older than
    /// [`CUP_GAP_MAX`] at `now` shows.
    #[must_use]
    pub fn still(&self, now: Duration) -> bool {
        self.watch.is_some_and(|w| !w.moved)
            && self
                .last
                .is_some_and(|(_, at)| now.saturating_sub(at) <= CUP_GAP_MAX)
    }

    /// The scale said nothing for [`CUP_GAP_MAX`] up to `now`.
    #[must_use]
    pub fn silent(&self, now: Duration) -> bool {
        self.last
            .is_none_or(|(_, at)| now.saturating_sub(at) > CUP_GAP_MAX)
    }

    /// The last reading is near the shot's `settled_g`.
    #[must_use]
    pub fn near(&self, settled_g: f32) -> bool {
        self.watch
            .zip(self.last)
            .is_some_and(|(w, (g, _))| (g - w.offset_g - settled_g).abs() <= CUP_MOVED_G)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn facts(ghc: u32, build: u32, model: u32) -> MachineFacts {
        MachineFacts {
            ghc_info: Some(ghc),
            firmware: Some(build),
            model: Some(model),
        }
    }

    /// Every row of the spec's machine table.
    #[test]
    fn the_machine_table() {
        for ghc in [0, 1, 2, 4] {
            for build in [1, 1333, 1359, 1363] {
                assert_eq!(
                    follow_class(&facts(ghc, build, 1)),
                    Some(FollowClass::AppStart),
                    "{ghc} {build}"
                );
            }
        }
        for ghc in [3, 5, 255] {
            for (build, may) in [
                (0, false),
                (1333, false),
                (1358, false),
                (1359, true),
                (1360, true),
                (1363, false),
                (1400, true),
            ] {
                assert_eq!(
                    follow_class(&facts(ghc, build, 1)),
                    may.then_some(FollowClass::GroupHead),
                    "{ghc} {build}"
                );
            }
        }
        for ghc in [0, 3] {
            assert_eq!(follow_class(&facts(ghc, 1400, 128)), None, "a Bengle");
            let all = facts(ghc, 1400, 1);
            for unread in [
                MachineFacts {
                    ghc_info: None,
                    ..all
                },
                MachineFacts {
                    firmware: None,
                    ..all
                },
                MachineFacts { model: None, ..all },
            ] {
                assert_eq!(follow_class(&unread), None, "{unread:?}");
            }
        }
    }

    #[test]
    fn only_a_group_head_with_the_window_starts_water_after_a_shot() {
        for (f, starts) in [
            (facts(3, 1358, 1), false),
            (facts(3, 1359, 1), true),
            (facts(3, 1360, 1), true),
            (facts(3, 1363, 1), false),
            (facts(0, 1359, 1), false),
            (facts(3, 1359, 128), false),
            (MachineFacts::default(), false),
        ] {
            assert_eq!(water_starts_after_shot(&f), starts, "{f:?}");
        }
    }

    /// A DE1 that Crema can start hasn't passed: only a build that may try it
    /// offers it there.
    #[test]
    fn only_a_build_that_may_try_offers_a_class_that_has_not_passed() {
        for (class, stable) in [
            (FollowClass::AppStart, false),
            (FollowClass::GroupHead, true),
        ] {
            assert_eq!(follow_offered(class, false), stable, "{class:?}");
            assert!(follow_offered(class, true));
        }
    }

    /// The setting's row, for every kind of DE1 and both kinds of build. A
    /// stable build shows none on a DE1 whose class hasn't passed.
    #[test]
    fn the_setting_s_row() {
        let unread = MachineFacts::default();
        for (f, shown, enabled) in [
            (facts(0, 1333, 1), false, false),
            (facts(0, 1359, 1), false, false),
            (facts(3, 1359, 1), true, true),
            (facts(3, 1333, 1), true, false),
            (facts(3, 1363, 1), true, false),
            (facts(3, 1400, 128), false, false),
            (unread, true, false),
            (
                MachineFacts {
                    firmware: None,
                    ..facts(0, 0, 1)
                },
                false,
                false,
            ),
            (
                MachineFacts {
                    model: None,
                    ..facts(0, 1359, 0)
                },
                false,
                false,
            ),
            (
                MachineFacts {
                    firmware: None,
                    ..facts(3, 0, 1)
                },
                true,
                false,
            ),
        ] {
            let row = follow_setting(&f, false);
            assert_eq!((row.shown, row.enabled), (shown, enabled), "{f:?}");
            assert!(!row.untested, "{f:?}");
        }
        let app = follow_setting(&facts(0, 1333, 1), true);
        assert!(app.shown && app.enabled && app.untested && !app.needs_de1);
        assert_eq!(app.note, SETTING_NOTE);
        let head = follow_setting(&facts(3, 1359, 1), true);
        assert!(head.enabled && !head.untested);
        assert!(head.note.ends_with("the water needs no press."));
        for (build, has) in [
            (1333, "and has firmware 1333."),
            (1358, "and has firmware 1358."),
            (1363, "and its firmware, 1363, is one that Decent withdrew."),
        ] {
            let old = follow_setting(&facts(3, build, 1), true);
            assert!(old.shown && !old.enabled && !old.untested && !old.needs_de1);
            assert_eq!(
                old.note,
                format!(
                    "This DE1 starts hot water only from its group head, {has} This needs \
                     firmware 1359 or newer: Settings › Machine › Update firmware."
                )
            );
        }
        assert!(
            !follow_setting(&facts(0, 1400, 128), true).shown,
            "a Bengle"
        );
        for f in [
            unread,
            MachineFacts {
                firmware: None,
                ..facts(3, 0, 1)
            },
        ] {
            let none = follow_setting(&f, true);
            assert!(none.shown && none.needs_de1 && !none.enabled, "{f:?}");
        }
    }

    fn watch(readings: &[(f32, u64)]) -> CupWatch {
        let mut cup = CupWatch::default();
        cup.reading(34.0, Duration::ZERO);
        cup.start(0.0);
        for (g, at) in readings {
            cup.reading(*g, Duration::from_millis(*at));
        }
        cup
    }

    #[test]
    fn a_cup_that_moved_never_counts_as_still_again() {
        let at = Duration::from_millis;
        assert!(watch(&[(35.0, 200), (36.5, 400), (36.2, 1_400)]).still(at(2_400)));
        // The last of the pour, at 10 g/s between two slow readings.
        assert!(watch(&[(34.0, 200), (42.0, 1_000)]).still(at(1_000)));
        for (what, readings) in [
            ("lifted", &[(36.0, 200), (-80.0, 400), (36.0, 600)][..]),
            ("lifted a little", &[(36.0, 200), (32.9, 400), (36.0, 600)]),
            ("in small steps", &[(36.0, 200), (34.0, 400), (32.9, 600)]),
            ("set down", &[(36.0, 200), (60.0, 400), (36.0, 600)]),
            ("set down and left", &[(36.0, 200), (60.0, 400)]),
            ("more than a drip in 0.8 s", &[(36.0, 200), (46.0, 1_000)]),
            ("silent", &[(36.0, 200), (36.0, 1_201)]),
            ("nonsense", &[(f32::NAN, 200), (36.0, 400)]),
        ] {
            assert!(
                !watch(readings).still(at(readings[readings.len() - 1].1)),
                "{what}"
            );
        }
    }

    #[test]
    fn a_scale_silent_for_over_a_second_proves_nothing() {
        let cup = watch(&[(36.0, 200)]);
        assert!(cup.still(Duration::from_millis(1_200)));
        assert!(!cup.still(Duration::from_millis(1_201)));
        let mut unread = CupWatch::default();
        unread.start(0.0);
        unread.reading(36.0, Duration::ZERO);
        assert!(!unread.still(Duration::ZERO));
        let mut unwatched = CupWatch::default();
        unwatched.reading(36.0, Duration::ZERO);
        assert!(!unwatched.still(Duration::ZERO));
    }

    #[test]
    fn the_last_reading_is_near_the_settled_weight() {
        let cup = watch(&[(36.0, 200)]);
        for (settled, near) in [
            (36.0, true),
            (33.0, true),
            (39.0, true),
            (32.9, false),
            (39.1, false),
        ] {
            assert_eq!(cup.near(settled), near, "{settled}");
        }
        assert!(!cup.near(f32::NAN));
        let mut offset = CupWatch::default();
        offset.reading(238.0, Duration::ZERO);
        offset.start(202.0);
        assert!(offset.near(36.0));
        assert!(!offset.near(238.0));
    }
}
