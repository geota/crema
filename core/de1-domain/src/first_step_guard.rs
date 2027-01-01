//! The 2 s guard step in front of 16 built-in profiles, for DE1 firmware
//! that can skip a profile's first step.
//!
//! Firmware before [`FIRST_STEP_FIX_BUILD`] can judge the first step's
//! pressure exit on a stale reading and leave the step at once. de1app put a
//! 2 s copy of the first step in front of some profiles in 2024 (`4f28a45e`)
//! and took the copies out again on 2026-12-23 (`913c72d5`), once the firmware
//! was fixed (`d2b0180c`). Decent's stable channel served older builds for
//! long after that, so Crema stores those profiles without the copy and puts
//! it back only in what it sends to a DE1 that needs it (owner decision X102).
//!
//! Only the profiles de1app changed are listed. Every other profile goes out
//! as authored on any firmware.

use crate::firmware_builds::{FirmwareBuildStatus, classify_firmware_build};
use crate::profile::Profile;

/// The first DE1 firmware build that doesn't skip a profile's first step.
pub const FIRST_STEP_FIX_BUILD: u32 = 1337;

/// How long the guard step runs, seconds.
pub(crate) const GUARD_STEP_SECONDS: f32 = 2.0;

/// A built-in profile de1app shipped with a doubled first step.
struct GuardedProfile {
    id: &'static str,
    /// Its own steps, without the guard. A body with another count (one kept
    /// from before, its copy still in it) is not guarded again.
    steps: usize,
    /// The pre-infusion step count it had with the copy. Not always the
    /// present one plus one: some had it at 0, or have it there now.
    preinfuse_step_count: u8,
    /// The copy kept the first step's exit.
    copy_keeps_exit: bool,
}

const fn guarded(id: &'static str, steps: usize, preinfuse_step_count: u8) -> GuardedProfile {
    GuardedProfile {
        id,
        steps,
        preinfuse_step_count,
        copy_keeps_exit: false,
    }
}

/// The 16 profiles of de1app `913c72d5`.
const GUARDED_PROFILES: [GuardedProfile; 16] = [
    // 80's Espresso
    guarded("019e5fb5-63b5-7333-a2ac-34c516215b2c", 3, 1),
    // Advanced spring lever
    GuardedProfile {
        copy_keeps_exit: true,
        ..guarded("019e5fb5-63b5-7333-a2ac-351638801558", 4, 0)
    },
    // Blooming Allongé
    guarded("019e5fb5-63b5-7333-a2ac-3530a13a834f", 5, 0),
    // Blooming Espresso
    guarded("019e5fb5-63b5-7333-a2ac-354503e27cdf", 5, 2),
    // Cleaning/Forward Flush x5
    guarded("019e5fb5-63b5-7333-a2ac-356c9eb7de77", 9, 2),
    // Cremina lever machine
    guarded("019e5fb5-63b5-7333-a2ac-3571d61e1e01", 4, 0),
    // Damian's LM Leva
    guarded("019e5fb5-63b5-7333-a2ac-358f486b4bc7", 5, 2),
    // Damian's LRv2
    guarded("019e5fb5-63b5-7333-a2ac-3590e5f325f7", 6, 2),
    // Damian's LRv3
    guarded("019e5fb5-63b5-7333-a2ac-35a03e8e3479", 7, 2),
    // Extractamundo Dos!
    guarded("019e5fb5-63b5-7333-a2ac-35eb8eb88591", 3, 2),
    // I got your back
    guarded("019e5fb5-63b5-7333-a2ac-368622de6f80", 5, 2),
    // Londonium
    guarded("019e5fb5-63b5-7333-a2ac-36ba3d473a32", 6, 2),
    // TurboBloom
    guarded("019e5fb5-63b5-7333-a2ac-3794dd99b76f", 5, 2),
    // TurboTurbo
    guarded("019e5fb5-63b5-7333-a2ac-37a5299d19cc", 5, 2),
    // Easy blooming - active pressure decline
    guarded("019e5fb5-63b5-7333-a2ac-3881d18e2cc2", 11, 1),
    // Rao Allongé
    guarded("019e5fb5-63b5-7333-a2ac-38e4bf184ff2", 1, 0),
];

/// Whether the machine runs a profile's first step in full: a Bengle, or a
/// DE1 on [`FIRST_STEP_FIX_BUILD`] or newer. Not a build Decent withdrew,
/// whatever its number, nor one that isn't known (`None`, or 0).
#[must_use]
pub fn runs_first_step(bengle: bool, build: Option<u32>) -> bool {
    bengle
        || build.is_some_and(|b| {
            b >= FIRST_STEP_FIX_BUILD
                && classify_firmware_build(Some(b)).status != FirmwareBuildStatus::RolledBack
        })
}

/// `profile` with the guard step in front, for a machine that doesn't
/// [run its first step](runs_first_step) in full. `None` for a profile that
/// takes none.
#[must_use]
pub fn with_first_step_guard(profile: &Profile) -> Option<Profile> {
    let entry = GUARDED_PROFILES
        .iter()
        .find(|g| g.id == profile.id && g.steps == profile.steps.len())?;
    let mut guard = profile.steps.first()?.clone();
    guard.duration_seconds = GUARD_STEP_SECONDS;
    guard.weight = None;
    if !entry.copy_keeps_exit {
        guard.exit = None;
    }
    let mut with_guard = profile.clone();
    with_guard.steps.insert(0, guard);
    with_guard.preinfuse_step_count = entry.preinfuse_step_count;
    Some(with_guard)
}

#[cfg(test)]
mod tests {
    use de1_protocol::FrameEncoding;

    use super::*;
    use crate::builtin_profiles;

    /// The 16 as `builtin.json` had them before de1app `913c72d5`.
    fn doubled() -> Vec<Profile> {
        serde_json::from_str(include_str!(
            "../tests/fixtures/doubled-first-step-profiles.json"
        ))
        .unwrap()
    }

    fn builtin(id: &str) -> &'static Profile {
        builtin_profiles().iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn the_guarded_bytes_are_the_doubled_profiles() {
        let doubled = doubled();
        assert_eq!(doubled.len(), GUARDED_PROFILES.len());
        for old in &doubled {
            let sent = with_first_step_guard(builtin(&old.id)).expect(&old.title);
            for encoding in [FrameEncoding::V1, FrameEncoding::V2] {
                let (sent, old_bytes) = (
                    sent.assemble_for(encoding).unwrap(),
                    old.assemble_for(encoding).unwrap(),
                );
                assert_eq!(
                    sent.header_packet(),
                    old_bytes.header_packet(),
                    "{}: header",
                    old.title
                );
                assert_eq!(
                    sent.frame_packets(),
                    old_bytes.frame_packets(),
                    "{}: frames",
                    old.title
                );
            }
        }
    }

    /// The stored profile is the old one less its first step, and nothing else.
    #[test]
    fn the_stored_profiles_only_lost_the_copy() {
        for old in doubled() {
            let new = builtin(&old.id);
            assert_eq!(old.steps[1..], new.steps[..], "{}", old.title);
            let mut rest = new.clone();
            rest.steps.clone_from(&old.steps);
            rest.preinfuse_step_count = old.preinfuse_step_count;
            assert_eq!(rest, old, "{}", old.title);
        }
    }

    #[test]
    fn only_the_sixteen_are_guarded() {
        let guarded: Vec<_> = builtin_profiles()
            .iter()
            .filter(|p| with_first_step_guard(p).is_some())
            .map(|p| &p.id)
            .collect();
        let mut listed: Vec<_> = GUARDED_PROFILES.iter().map(|g| g.id).collect();
        listed.sort_unstable();
        let mut found = guarded.clone();
        found.sort_unstable();
        assert_eq!(found, listed);
    }

    /// A body kept from before the change has its copy in it.
    #[test]
    fn an_old_body_is_not_guarded_twice() {
        for old in doubled() {
            assert_eq!(with_first_step_guard(&old), None, "{}", old.title);
        }
    }

    #[test]
    fn a_copy_under_its_own_id_is_left_alone() {
        let mut copy = builtin(GUARDED_PROFILES[0].id).clone();
        copy.id = "copy".to_owned();
        assert_eq!(with_first_step_guard(&copy), None);
    }

    #[test]
    fn which_machines_run_the_first_step() {
        for (bengle, build, runs) in [
            (false, None, false),
            (false, Some(0), false),
            (false, Some(1333), false),
            (false, Some(1336), false),
            (false, Some(1337), true),
            (false, Some(1358), true),
            (false, Some(1359), true),
            (false, Some(1363), false),
            (false, Some(1400), true),
            (true, None, true),
            (true, Some(1333), true),
        ] {
            assert_eq!(runs_first_step(bengle, build), runs, "{bengle} {build:?}");
        }
    }
}
