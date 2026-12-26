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

/// The most packets kept: past it the oldest are only counted as there
/// ([`WaterLimit::older`]).
const ON_THE_WAY_MAX: usize = 32;

/// A packet written on this link that may still land, as far as Crema knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OnTheWay {
    /// Its token's number. `None`: an ordinary packet, whose outcome the
    /// shell doesn't report.
    id: Option<u32>,
    bytes: [u8; 9],
    /// Written with no claim: the user's own packet.
    users: bool,
    /// The DE1 may have taken another packet after this one, so that this
    /// one was delivered doesn't say what the DE1 holds.
    crossed: bool,
}

/// The claim, and what the DE1 is known to hold or may still hold.
///
/// Two things say what it holds: a delivered packet, or a read-back, unless
/// a different packet could still land after it. Each outcome names its own
/// write. Once a packet was delivered, no older one can land any more: web
/// writes in order, and Android drops an older packet for a delivered one
/// (`SettingWriteOrder`). A packet that failed or was refused says nothing
/// about the older ones.
#[derive(Debug, Default)]
pub(crate) struct WaterLimit {
    claim: Option<WaterLimitClaim>,
    /// The packet the DE1 was last known to hold ([`held`](Self::held): and
    /// still does).
    known: Option<[u8; 9]>,
    /// In the order they were written.
    on_the_way: VecDeque<OnTheWay>,
    /// Packets older than all of those may be on their way too.
    older: bool,
    /// The packet last sent for its outcome, so that one another controller
    /// replaced isn't sent for ever.
    asked: Option<(u32, [u8; 9])>,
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
        self.known
            .filter(|known| !self.older && self.on_the_way.iter().all(|w| w.bytes == *known))
    }

    /// Whether `bytes`, though written already, have to go again for their
    /// outcome: not while another's is still to come. The user's packet,
    /// while owed, needs one even if the DE1 already shows it: an older one
    /// could be on its way.
    pub(crate) fn unproved(&self, bytes: [u8; 9]) -> bool {
        self.proves()
            && self.on_the_way.iter().all(|w| w.id.is_none())
            && self.asked.is_none_or(|(_, asked)| asked != bytes)
            && (self.claim.is_none() || self.held() != Some(bytes))
    }

    /// A packet went out: idle-only, with its token's number, or an ordinary
    /// one. `lower`: with the lower limit.
    pub(crate) fn wrote(&mut self, bytes: [u8; 9], lower: bool, id: Option<u32>) {
        self.lower.retain(|l| *l != bytes);
        if lower {
            self.lower.push(bytes);
            self.owed = true;
        }
        self.asked = id.map(|id| (id, bytes));
        if id.is_none() {
            // The same one again: the later of the two stands for both.
            self.on_the_way
                .retain(|w| w.id.is_some() || w.bytes != bytes);
        }
        self.on_the_way.push_back(OnTheWay {
            id,
            bytes,
            users: self.claim.is_none(),
            crossed: false,
        });
        if self.on_the_way.len() > ON_THE_WAY_MAX {
            self.on_the_way.pop_front();
            self.older = true;
        }
    }

    /// The outcome of the idle-only packet numbered `id`: delivered, surely
    /// not (`Some(false)`), or not known. One no longer on its way says
    /// nothing new.
    pub(crate) fn outcome(&mut self, id: u32, delivered: Option<bool>) {
        let Some(i) = self.on_the_way.iter().position(|w| w.id == Some(id)) else {
            return;
        };
        let w = self.on_the_way[i];
        if delivered == Some(true) {
            self.on_the_way.drain(..=i);
            self.older = false;
            self.known = (!w.crossed).then_some(w.bytes);
            if w.users && self.held() == Some(w.bytes) {
                self.owed = false;
            }
        } else {
            self.on_the_way.remove(i);
            if delivered.is_none() {
                // It may have landed, and after an older one that did.
                self.known = None;
                for older in self.on_the_way.iter_mut().take(i) {
                    older.crossed = true;
                }
            }
            if self.asked.is_some_and(|(asked, _)| asked == id) {
                self.asked = None;
            }
        }
        self.settle();
    }

    #[cfg(test)]
    pub(crate) fn oldest_with(&self, bytes: &[u8]) -> Option<u32> {
        self.on_the_way
            .iter()
            .filter(|w| w.bytes == bytes)
            .find_map(|w| w.id)
    }

    /// The DE1 shows that it holds `bytes`. A different packet on its way
    /// may have landed before that or may still land, and its outcome won't
    /// say which. It isn't sent again for that: another controller could be
    /// answering each one.
    pub(crate) fn read_back(&mut self, bytes: [u8; 9]) {
        for w in self.on_the_way.iter_mut().filter(|w| w.bytes != bytes) {
            w.crossed = true;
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

    /// A packet in the shell's queue.
    #[derive(Clone, Copy)]
    struct Queued {
        number: u32,
        bytes: [u8; 9],
        idle_only: bool,
    }

    /// The shell and the DE1 behind it. A write may overtake an older one,
    /// which is then dropped once the newer was delivered. Outcomes come
    /// later, in any order, twice, or never, also on the next link.
    #[derive(Default)]
    struct World {
        limit: WaterLimit,
        queue: Vec<Queued>,
        numbers: u32,
        /// The newest delivered: no older one lands.
        delivered: u32,
        outcomes: Vec<(u32, Option<bool>)>,
        de1: [u8; 9],
        /// Whether the packet on the DE1 is one Crema wrote as a lower limit.
        lower_there: bool,
    }

    const USERS: [[u8; 9]; 2] = [[250; 9], [251; 9]];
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
                    let of = if lower { LOWER } else { USERS };
                    let bytes = of[usize::from(dice.roll(4) == 0)];
                    let idle_only = dice.roll(4) > 0;
                    self.numbers += 1;
                    let number = self.numbers;
                    self.limit.wrote(bytes, lower, idle_only.then_some(number));
                    self.queue.push(Queued {
                        number,
                        bytes,
                        idle_only,
                    });
                }
                5..=7 => self.turn(dice),
                8 | 9 if !self.outcomes.is_empty() => {
                    let i = usize::try_from(dice.roll(self.outcomes.len() as u64)).unwrap();
                    let (id, delivered) = self.outcomes[i];
                    let (told, kept) = [(true, false), (true, false), (true, true), (false, false)]
                        [usize::try_from(dice.roll(4)).unwrap()];
                    if !kept {
                        self.outcomes.swap_remove(i);
                    }
                    if told {
                        self.limit.outcome(id, delivered);
                    }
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
                    self.limit.new_link();
                }
                _ => self.limit.read_back(self.de1),
            }
        }

        /// A write takes its turn: mostly the first, now and then a later one.
        fn turn(&mut self, dice: &mut Dice) {
            if self.queue.is_empty() {
                return;
            }
            let at = if dice.roll(4) == 0 {
                usize::try_from(dice.roll(self.queue.len() as u64)).unwrap()
            } else {
                0
            };
            let w = self.queue.remove(at);
            let (landed, delivered) = if w.number < self.delivered {
                (false, None)
            } else {
                [
                    (true, Some(true)),
                    (true, Some(true)),
                    (true, None),
                    (false, None),
                    (false, Some(false)),
                ][usize::try_from(dice.roll(5)).unwrap()]
            };
            if landed {
                self.de1 = w.bytes;
                self.lower_there = LOWER.contains(&w.bytes);
            }
            if delivered == Some(true) {
                self.delivered = w.number;
            }
            if w.idle_only {
                self.outcomes.push((w.number, delivered));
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
                    let coming = world
                        .queue
                        .iter()
                        .any(|w| w.bytes != bytes && w.number > world.delivered);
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
