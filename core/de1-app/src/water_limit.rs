//! The lower water limit behind a water that may start by itself (#864,
//! `planning/specs/shot-water.md`), and the proof that the DE1 holds it.
//!
//! With a scale, the packet asks the DE1 for 250 ml and Crema stops the pour
//! by weight ([`de1_domain::hot_water`]). A water nobody taps Start for gets
//! less room: [`water_limit_ml`], half as much again as the amount. Nothing
//! claims the limit yet; without a claim every write is as it was.
//!
//! - **One step's.** A claim names the run and the Water step it is for. It
//!   holds while that step is the one a hot-water press would count for, and
//!   is gone for good once it isn't (done, skipped, ended, Back, Redo,
//!   detached) and on every new link. Then the packet is the user's again.
//! - **Only behind a weight stop.** With no operational scale the packet
//!   holds the amount itself, as ever, and the DE1 stops there.
//! - **What the DE1 may hold** ([`WaterLimit`]). From the moment a lower
//!   packet goes out until the DE1 is known to hold another, it may be the
//!   one a pour runs on. All that time Crema's own volume stop works
//!   ([`CremaCore::packet_is_backstop`]): behind a packet that holds the
//!   amount it would only race the DE1's own stop. The mark is that exact
//!   packet's; another's with the same volume has none.
//! - **Proved.** An ordinary packet counts as landed once queued. While a
//!   claim holds, and until the user's packet is confirmed after a lower one,
//!   an idle DE1 is sent the packet idle-only, whose outcome the shell
//!   reports. A new link doesn't end that. [`CremaCore::water_limit_held`]
//!   is true only once the DE1 is known to hold the exact packet wanted now.

use std::collections::VecDeque;

use de1_domain::{HOT_WATER_STOP_ON_SCALE_ML, HotWaterTarget, water_limit_ml};

use crate::CremaCore;

/// From this volume up a packet is the usual 250 ml backstop.
const USUAL_BACKSTOP_ML: f32 = HOT_WATER_STOP_ON_SCALE_ML - 0.5;

/// The run and Water step the lower limit is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WaterLimitClaim {
    pub(crate) run_id: String,
    pub(crate) step_id: String,
}

/// The most outcomes waited for: a shell that never reports keeps no more,
/// and proves nothing.
const WAITING_MAX: usize = 32;

/// An idle-only packet whose outcome hasn't come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiting {
    bytes: [u8; 9],
    /// Written with no claim: the user's own packet.
    users: bool,
    /// Another packet was on its way beside it, so its outcome doesn't say
    /// what the DE1 took last.
    doubtful: bool,
    /// No ordinary packet was written since.
    newest: bool,
}

/// The ordinary packets that could still be on their way: they have no
/// outcome, but one written after them has them behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Loose {
    #[default]
    None,
    /// All of them with these bytes.
    One([u8; 9]),
    Several,
}

impl Loose {
    /// None could put anything but `bytes` on the DE1.
    fn is_only(self, bytes: [u8; 9]) -> bool {
        self == Self::None || self == Self::One(bytes)
    }
}

/// The claim, and what the DE1 is known to hold or may still hold.
///
/// Only two things say what it holds: the delivered outcome of a packet that
/// was alone on its way, or a read-back, unless a different packet could
/// still land after it. An outcome names no write, only bytes, so one that is
/// overdue keeps its place, and the next to come is taken as its.
#[derive(Debug, Default)]
pub(crate) struct WaterLimit {
    claim: Option<WaterLimitClaim>,
    /// The packet the DE1 was last known to hold ([`held`](Self::held): and
    /// still does).
    known: Option<[u8; 9]>,
    loose: Loose,
    /// The idle-only packets with no outcome yet, on this link.
    waiting: VecDeque<Waiting>,
    /// The packet last sent for its outcome, so that one another controller
    /// replaced isn't sent for ever.
    asked: Option<[u8; 9]>,
    /// The packets with the lower limit that the DE1 may still hold.
    lower: Vec<[u8; 9]>,
    /// A packet with the lower limit went out, and the user's, written
    /// after it, isn't confirmed yet.
    owed: bool,
}

impl WaterLimit {
    /// Whether an idle DE1's packets are sent for their outcome.
    pub(crate) fn proves(&self) -> bool {
        self.claim.is_some() || self.owed
    }

    /// The packet the DE1 is known to hold now: no different one can still
    /// land.
    fn held(&self) -> Option<[u8; 9]> {
        self.known.filter(|known| {
            self.loose.is_only(*known) && self.waiting.iter().all(|w| w.bytes == *known)
        })
    }

    /// Whether `bytes`, though written already, have to go again for their
    /// outcome: alone, so not while another's is still to come. The user's
    /// packet, while owed, needs one even if the DE1 already shows it: an
    /// older one could be on its way.
    pub(crate) fn unproved(&self, bytes: [u8; 9]) -> bool {
        self.proves()
            && self.waiting.is_empty()
            && self.asked != Some(bytes)
            && (self.claim.is_none() || self.held() != Some(bytes))
    }

    /// A packet went out: idle-only, or an ordinary one with no outcome.
    /// `lower`: with the lower limit.
    pub(crate) fn wrote(&mut self, bytes: [u8; 9], lower: bool, idle_only: bool) {
        self.lower.retain(|l| *l != bytes);
        if lower {
            self.lower.push(bytes);
            self.owed = true;
        }
        let beside = !self.waiting.is_empty();
        for w in &mut self.waiting {
            w.doubtful = true;
        }
        self.asked = idle_only.then_some(bytes);
        if !idle_only {
            self.known = None;
            self.loose = match self.loose {
                Loose::None => Loose::One(bytes),
                Loose::One(one) if one == bytes => self.loose,
                _ => Loose::Several,
            };
            for w in &mut self.waiting {
                w.newest = false;
            }
        } else if self.waiting.len() < WAITING_MAX {
            self.waiting.push_back(Waiting {
                bytes,
                users: self.claim.is_none(),
                doubtful: beside,
                newest: true,
            });
        }
    }

    /// The outcome of an idle-only packet with these `bytes`: delivered,
    /// surely not (`Some(false)`), or not known.
    pub(crate) fn outcome(&mut self, bytes: [u8; 9], delivered: Option<bool>) {
        let Some(w) = self
            .waiting
            .iter()
            .position(|w| w.bytes == bytes)
            .and_then(|i| self.waiting.remove(i))
        else {
            return;
        };
        // It had its turn, so what was written before it had too, perhaps
        // after what was known.
        if w.newest {
            let known = self.known.filter(|known| self.loose.is_only(*known));
            self.known = known;
            self.loose = Loose::None;
        }
        let proved = delivered == Some(true) && !w.doubtful;
        if proved {
            self.known = Some(bytes);
            self.owed &= !w.users;
        } else {
            // One that surely wasn't written changed nothing.
            if delivered != Some(false) {
                self.known = None;
            }
            self.asked = None;
        }
        self.settle();
    }

    /// The DE1 shows that it holds `bytes`. A different packet on its way
    /// may still land, and its outcome no longer says when it did.
    pub(crate) fn read_back(&mut self, bytes: [u8; 9]) {
        for w in self.waiting.iter_mut().filter(|w| w.bytes != bytes) {
            w.doubtful = true;
        }
        self.known = Some(bytes);
        self.settle();
    }

    /// Once it is known what the DE1 holds, no other packet is there.
    fn settle(&mut self) {
        if let Some(held) = self.held() {
            self.lower.retain(|l| *l == held);
        }
    }

    /// A new link: the claim, the outcomes and what was known were the old
    /// one's. The DE1 keeps its packet, so the lower limit may still be
    /// there, and the user's is still owed.
    pub(crate) fn new_link(&mut self) {
        *self = Self {
            lower: std::mem::take(&mut self.lower),
            owed: self.owed,
            ..Self::default()
        };
    }
}

impl CremaCore {
    /// Claim the lower limit for the run's pending Water step: the next drive
    /// writes it. A claim for any other step is dropped.
    #[cfg_attr(not(test), expect(dead_code, reason = "claimed by #864's PR 3"))]
    pub(crate) fn claim_water_limit(&mut self, claim: WaterLimitClaim) {
        self.water_limit.claim = Some(claim);
    }

    /// Give the claim up: the next drive writes the user's packet back.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by #864's PR 3"))]
    pub(crate) fn release_water_limit(&mut self) {
        self.water_limit.claim = None;
    }

    /// Whether the claimed step is still the one a hot-water press counts for.
    fn water_limit_claimed(&self) -> bool {
        self.water_limit
            .claim
            .as_ref()
            .is_some_and(|c| self.water_pending_for(&c.run_id, &c.step_id))
    }

    /// Drop a claim whose step is over, before a packet is built on it.
    pub(crate) fn expire_water_limit(&mut self) {
        if self.water_limit.claim.is_some() && !self.water_limit_claimed() {
            self.water_limit.claim = None;
        }
    }

    /// `target` with the claimed step's lower limit for its backstop.
    pub(crate) fn with_water_limit(&self, target: HotWaterTarget) -> HotWaterTarget {
        match (target.volume_ml, target.stop_weight_g) {
            (Some(ml), Some(_)) if self.water_limit_claimed() => HotWaterTarget {
                wire_volume_ml: water_limit_ml(ml),
                ..target
            },
            _ => target,
        }
    }

    /// Whether `target`'s packet carries the lower limit: the claimed step's,
    /// under the usual 250 ml.
    pub(crate) fn is_lower_limit(&self, target: &HotWaterTarget) -> bool {
        self.water_limit_claimed()
            && target.stop_weight_g.is_some()
            && target.wire_volume_ml < USUAL_BACKSTOP_ML
    }

    /// The packet on the DE1 may be a backstop behind Crema's own stop, not
    /// the amount the DE1 is to stop at: the usual 250 ml one, or a lower one
    /// that isn't known to be gone.
    pub(crate) fn packet_is_backstop(&self) -> bool {
        !self.water_limit.lower.is_empty()
            || self
                .steam_hotwater_settings
                .as_ref()
                .is_some_and(|p| p.hot_water_volume_ml >= USUAL_BACKSTOP_ML)
    }

    /// The DE1 is known to hold the claimed step's exact packet, on this
    /// link, with nothing else on its way.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by #864's PR 3"))]
    pub(crate) fn water_limit_held(&self) -> bool {
        self.water_limit_claimed()
            && self.link.settled
            && self.scale_operational()
            && self
                .desired_shot_settings()
                .is_some_and(|p| self.water_limit.held() == Some(p.encode()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small generator, so a failing run is named by its seed.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % sides
        }
    }

    /// The link's queue and the DE1 behind it. Writes land in order; their
    /// outcomes come later, in any order, and some are not known.
    #[derive(Default)]
    struct World {
        limit: WaterLimit,
        /// Bytes, and whether idle-only.
        queue: VecDeque<([u8; 9], bool)>,
        outcomes: Vec<([u8; 9], Option<bool>)>,
        de1: [u8; 9],
        /// Whether the packet on the DE1 is one Crema wrote as a lower limit.
        lower_there: bool,
    }

    const USERS: [u8; 9] = [250; 9];
    const LOWER: [[u8; 9]; 2] = [[164; 9], [165; 9]];
    const THEIRS: [u8; 9] = [99; 9];

    impl World {
        fn step(&mut self, dice: &mut Dice) {
            match dice.roll(12) {
                0 => {
                    self.limit.claim = Some(WaterLimitClaim {
                        run_id: String::new(),
                        step_id: String::new(),
                    });
                }
                1 => self.limit.claim = None,
                2..=4 => {
                    let lower = self.limit.claim.is_some() && dice.roll(4) > 0;
                    let bytes = if lower {
                        LOWER[usize::from(dice.roll(2) == 0)]
                    } else {
                        USERS
                    };
                    let idle_only = dice.roll(4) > 0;
                    self.limit.wrote(bytes, lower, idle_only);
                    self.queue.push_back((bytes, idle_only));
                }
                5..=7 => self.land(dice),
                8 | 9 if !self.outcomes.is_empty() => {
                    let n = self.outcomes.len() as u64;
                    let i = usize::try_from(dice.roll(n)).unwrap();
                    let (bytes, delivered) = self.outcomes.swap_remove(i);
                    self.limit.outcome(bytes, delivered);
                }
                // The DE1 is told something else, and says so.
                10 => {
                    self.de1 = THEIRS;
                    self.lower_there = false;
                    self.limit.read_back(THEIRS);
                }
                // A link lost, or a plain read.
                11 if dice.roll(3) == 0 => {
                    self.queue.clear();
                    self.outcomes.clear();
                    self.limit.new_link();
                }
                _ => self.limit.read_back(self.de1),
            }
        }

        /// The first write in the queue reaches the DE1, or doesn't.
        fn land(&mut self, dice: &mut Dice) {
            let Some((bytes, idle_only)) = self.queue.pop_front() else {
                return;
            };
            let (landed, delivered) = [
                (true, Some(true)),
                (true, Some(true)),
                (true, None),
                (false, None),
                (false, Some(false)),
            ][usize::try_from(dice.roll(5)).unwrap()];
            if landed {
                self.de1 = bytes;
                self.lower_there = LOWER.contains(&bytes);
            }
            if idle_only {
                self.outcomes.push((bytes, delivered));
            }
        }
    }

    /// Whatever the queue, the outcomes and another controller do: what is
    /// held is on the DE1 with nothing else coming, and while a lower limit
    /// is there Crema's volume stop works and the user's packet is owed.
    #[test]
    fn what_is_claimed_of_the_de1_is_always_so() {
        let (mut held, mut lower) = (0, 0);
        for seed in 0..20_000 {
            let mut dice = Dice(seed);
            let mut world = World::default();
            for step in 0..60 {
                world.step(&mut dice);
                let limit = &world.limit;
                let at = format!("seed {seed}, step {step}: {limit:?}");
                if let Some(bytes) = limit.held() {
                    held += 1;
                    assert_eq!(bytes, world.de1, "{at}");
                    let coming = world.queue.iter().any(|(b, _)| *b != bytes);
                    assert!(!coming, "{at}");
                }
                if world.lower_there {
                    lower += 1;
                    assert!(limit.lower.contains(&world.de1), "{at}");
                    assert!(limit.owed, "{at}");
                }
            }
        }
        assert!(held > 10_000 && lower > 10_000, "{held}, {lower}");
    }
}
