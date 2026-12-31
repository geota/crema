//! A shot's one try to switch a Bookoo to a mode with a timer (#1513), so
//! the scale's own screen shows the shot time. It stays in that mode.
//!
//! `0x0E` is the only mode command seen on these firmwares. A scale moves
//! when its active mode is turned off, not when another is turned on (seen on
//! a Mini V1.5.1 and an Ultra V4.0.5, 2026-12-29). So the target is left the
//! only mode on, and once the scale says it is active the others go on again:
//!
//! - **Ultra:** `0E <target> 00`, then `0E <the set it had, and the target> 00`.
//! - **Mini:** the target on and the others off, the active one last, so the
//!   scale makes one move and only the target is left to move to; then each
//!   of the others on. Its moves lag the writes, and with another mode back on
//!   it can move past the target.
//!
//! The two steps are never on their way together, so a first write that is
//! retried can't land after the second and leave the others off.
//!
//! Each `0x0E` is answered by one or two `03 0e` with the mode and the set
//! as they are then, so nothing more is asked: the switch is done when one
//! says the target and the full set. While none has said the full set, the
//! others go on once more at the shot's end.
//!
//! The dose scale's "Avoid Auto when dosing" goes the same way, from the
//! automatic mode to one that isn't ([`TimerSwitch::leaving`]).

use super::{
    BookooFirmware, BookooMode, BookooModel, UltraMode, WEIGHT_MODE, set_mode_enabled,
    set_offered_modes,
};

/// Where the try stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The shot's mode question is out.
    Asked,
    /// The other modes are off until the scale says the target is active.
    Moving,
    /// Every write is out; the scale hasn't said the target and the full set.
    Restoring,
    /// It didn't work out: this shot leaves the timer alone.
    Failed,
    /// Done, or nothing to switch: the timer commands go by the mode.
    Done,
}

/// One shot's try. It starts with the shot's mode question and only that
/// question's answer sets it off, so the set it restores is never an old one
/// or a guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerSwitch {
    firmware: BookooFirmware,
    target: u8,
    /// The one mode that is left for the target; `None`: one without a timer.
    leaves: Option<u8>,
    /// The modes that are on in the end: those the answer said, and the
    /// target.
    full_set: u8,
    step: Step,
    /// Water flowed before the switch was done: too late for the timer.
    late: bool,
}

impl TimerSwitch {
    /// A try to switch to the mode with id `target`, one of
    /// [`BookooFirmware::shot_timer_modes`]. The mode question goes out with
    /// it.
    pub(super) const fn new(firmware: BookooFirmware, target: u8) -> Self {
        Self {
            firmware,
            target,
            leaves: None,
            full_set: 0,
            step: Step::Asked,
            late: false,
        }
    }

    /// A try to leave the mode `leaves`, and no other, for `target`.
    pub(super) const fn leaving(firmware: BookooFirmware, leaves: u8, target: u8) -> Self {
        Self {
            leaves: Some(leaves),
            ..Self::new(firmware, target)
        }
    }

    /// Whether the shot sends no timer commands: the switch isn't done, or
    /// failed.
    #[must_use]
    pub const fn blocks_timer(&self) -> bool {
        matches!(self.step, Step::Moving | Step::Restoring | Step::Failed)
    }

    /// The scale said `mode` is active and `set` is on. Returns the writes to
    /// send now, in order.
    pub fn reported(&mut self, mode: u8, set: u8) -> Vec<[u8; 6]> {
        match self.step {
            Step::Asked => self.start(mode, set),
            Step::Moving if mode == self.target => {
                self.step = Step::Restoring;
                self.others_on()
            }
            // All its modes are back on. In another one than the target it was
            // moved since, and the timer is left alone.
            Step::Restoring if set == self.full_set => {
                self.step = if mode == self.target && !self.late {
                    Step::Done
                } else {
                    Step::Failed
                };
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// The answer to the shot's question: the writes that leave only the
    /// target on, for a mode without a timer (or the one the switch
    /// [`leaves`](Self::leaves)). None for any other mode, or a set the active
    /// mode isn't in.
    fn start(&mut self, mode: u8, set: u8) -> Vec<[u8; 6]> {
        self.step = Step::Done;
        let (Some(active), Some(target)) = (self.bit(mode), self.bit(self.target)) else {
            return Vec::new();
        };
        let leave = match self.leaves {
            Some(leaves) => mode == leaves,
            None => self.lacks_timer(mode),
        };
        if !leave || set & active == 0 {
            return Vec::new();
        }
        self.full_set = set | target;
        if self.firmware.model() == Some(BookooModel::Ultra) {
            self.step = Step::Moving;
            return vec![set_offered_modes(target)];
        }
        let Some(mut writes) = self.firmware.select_mode_writes(self.target) else {
            return Vec::new();
        };
        writes.sort_by_key(|write| write[3] == mode);
        self.step = Step::Moving;
        writes
    }

    /// First flow: an answer from here on switches nothing, and a switch not
    /// done by now is too late for the timer, which would run behind.
    pub fn first_flow(&mut self) {
        match self.step {
            Step::Asked => self.step = Step::Done,
            Step::Moving | Step::Restoring => self.late = true,
            Step::Failed | Step::Done => {}
        }
    }

    /// The scale's link dropped. What was sent on it may not have arrived,
    /// and the next link's replies answer nothing of this.
    pub fn link_lost(&mut self) {
        self.step = match self.step {
            Step::Asked | Step::Done => Step::Done,
            Step::Moving | Step::Restoring | Step::Failed => Step::Failed,
        };
    }

    /// The shot is over. Returns the writes still owed: a scale that hasn't
    /// said the full set is on gets its other modes back, once.
    #[must_use]
    pub fn end(self) -> Vec<[u8; 6]> {
        if matches!(self.step, Step::Moving | Step::Restoring) {
            self.others_on()
        } else {
            Vec::new()
        }
    }

    /// The writes that turn the other modes on again, those that were.
    fn others_on(&self) -> Vec<[u8; 6]> {
        if self.firmware.model() == Some(BookooModel::Ultra) {
            return vec![set_offered_modes(self.full_set)];
        }
        self.firmware
            .modes()
            .iter()
            .filter(|mode| mode.index() != self.target && self.full_set & mode.bit() != 0)
            .map(|mode| set_mode_enabled(*mode, true))
            .collect()
    }

    /// The bit of the mode with id `mode` in the reported set.
    fn bit(&self, mode: u8) -> Option<u8> {
        let mini = self.firmware.modes().iter();
        let ultra = self.firmware.offered_mode_choices().iter();
        mini.map(|m| (m.index(), m.bit()))
            .chain(ultra.map(|m| (m.id(), m.bit())))
            .find_map(|(id, bit)| (id == mode).then_some(bit))
    }

    /// Whether the mode has no timer: weight mode (a Mini's flow rate) and a
    /// Mini's single weight. An Ultra's ESP auto runs its own.
    fn lacks_timer(&self, mode: u8) -> bool {
        mode == WEIGHT_MODE
            || (self.firmware.model() == Some(BookooModel::Mini)
                && mode == BookooMode::SingleWeight.index())
    }
}

impl BookooFirmware {
    /// The modes a shot can switch this firmware to for its timer, each with
    /// its id and name: a Mini's timer mode; an Ultra's flow rate or ratio,
    /// from V4.0.5. None elsewhere.
    #[must_use]
    pub fn shot_timer_modes(self) -> Vec<(u8, &'static str)> {
        match self.model() {
            Some(BookooModel::Mini) => vec![(BookooMode::Timer.index(), BookooMode::Timer.name())],
            Some(BookooModel::Ultra) if !self.offered_mode_choices().is_empty() => {
                [UltraMode::FlowRate, UltraMode::Ratio]
                    .map(|mode| (mode.id(), mode.name()))
                    .to_vec()
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: BookooFirmware = BookooFirmware(151);
    const ULTRA: BookooFirmware = BookooFirmware(405);

    /// `0E` with its two parameters.
    fn w(p1: u8, p2: u8) -> [u8; 6] {
        [0x03, 0x0A, 0x0E, p1, p2, 0x07 ^ p1 ^ p2]
    }

    #[test]
    fn the_modes_follow_the_firmware() {
        for fw in [101, 141, 143, 150, 151] {
            assert_eq!(BookooFirmware(fw).shot_timer_modes(), [(1, "Timer")]);
        }
        for fw in [405, 410, 500] {
            assert_eq!(
                BookooFirmware(fw).shot_timer_modes(),
                [(1, "Flow rate"), (2, "Ratio")]
            );
        }
        for fw in [0, 200, 310, 324, 403, 404, 1500] {
            assert!(BookooFirmware(fw).shot_timer_modes().is_empty(), "{fw}");
        }
    }

    #[test]
    fn an_ultra_gets_the_target_alone_then_the_whole_set() {
        for (target, set, alone, full) in [
            (1, 0b1111, 0b0010, 0b1111),
            (2, 0b1111, 0b0100, 0b1111),
            // The target wasn't offered: now it is.
            (1, 0b0001, 0b0010, 0b0011),
            (2, 0b1001, 0b0100, 0b1101),
        ] {
            let mut switch = TimerSwitch::new(ULTRA, target);
            assert!(!switch.blocks_timer());
            assert_eq!(switch.reported(0, set), [w(alone, 0)]);
            assert!(switch.blocks_timer());
            assert_eq!(switch.end(), [w(full, 0)], "owed at the shot's end");
            // The first write's reply, which the scale repeats.
            assert_eq!(switch.reported(target, alone), [w(full, 0)]);
            assert!(switch.reported(target, alone).is_empty(), "once");
            assert!(switch.blocks_timer(), "the set isn't full");
            assert_eq!(switch.end(), [w(full, 0)], "not said to have taken");
            assert!(switch.reported(target, full).is_empty());
            assert!(!switch.blocks_timer());
            assert!(switch.end().is_empty());
        }
    }

    /// The active mode goes off last, and only the modes that were on come
    /// back. Single weight is id 5 and bit 3.
    #[test]
    fn a_mini_gets_its_others_back_once_it_has_moved() {
        for (fw, active, set, off, on, full) in [
            (151, 0, 0b1111, &[2, 5, 0][..], &[0, 2, 5][..], 0b1111),
            (151, 5, 0b1111, &[0, 2, 5], &[0, 2, 5], 0b1111),
            (151, 5, 0b1001, &[0, 2, 5], &[0, 5], 0b1011),
            (143, 0, 0b0101, &[2, 0], &[0, 2], 0b0111),
        ] {
            let mut switch = TimerSwitch::new(BookooFirmware(fw), 1);
            let mut expected = vec![w(1, 1)];
            expected.extend(off.iter().map(|id| w(*id, 0)));
            assert_eq!(switch.reported(active, set), expected);
            // It hasn't moved yet.
            assert!(switch.reported(active, set).is_empty());
            let expected: Vec<_> = on.iter().map(|id| w(*id, 1)).collect();
            assert_eq!(switch.end(), expected, "owed at the shot's end");
            assert_eq!(switch.reported(1, 0b0010), expected);
            assert!(switch.reported(1, 0b0010).is_empty(), "once");
            assert!(switch.blocks_timer());
            assert_eq!(switch.end(), expected, "not said to have taken");
            assert!(switch.reported(1, full).is_empty());
            assert!(!switch.blocks_timer());
            assert!(switch.end().is_empty());
        }
    }

    /// "Avoid Auto when dosing": from that mode only, and the set the scale
    /// had comes back.
    #[test]
    fn a_switch_that_leaves_one_mode_leaves_no_other() {
        let mut switch = TimerSwitch::leaving(MINI, 2, 5);
        assert_eq!(
            switch.reported(2, 0b1111),
            [w(5, 1), w(0, 0), w(1, 0), w(2, 0)],
            "the active one last"
        );
        assert_eq!(switch.reported(5, 0b1000), [w(0, 1), w(1, 1), w(2, 1)]);
        assert!(switch.reported(5, 0b1111).is_empty());
        assert!(switch.end().is_empty());
        let mut switch = TimerSwitch::leaving(ULTRA, 3, 0);
        assert_eq!(switch.reported(3, 0b1111), [w(1, 0)]);
        assert_eq!(switch.reported(0, 1), [w(0b1111, 0)]);
        for (fw, leaves, target, modes) in [(MINI, 2, 5, [0, 1, 5]), (ULTRA, 3, 0, [0, 1, 2])] {
            for mode in modes {
                let mut switch = TimerSwitch::leaving(fw, leaves, target);
                assert!(switch.reported(mode, 0b1111).is_empty(), "{mode}");
                assert!(switch.end().is_empty());
            }
        }
    }

    #[test]
    fn any_other_answer_switches_nothing() {
        for (fw, mode, set) in [
            // A timer already, automatic, ESP auto, ids with no meaning.
            (MINI, 1, 0b1111),
            (MINI, 2, 0b1111),
            (MINI, 3, 0b1111),
            (MINI, 0xFF, 0b1111),
            (BookooFirmware(143), 5, 0b1111),
            (ULTRA, 1, 0b1111),
            (ULTRA, 2, 0b1111),
            (ULTRA, 3, 0b1111),
            (ULTRA, 5, 0b1111),
            // A set without the active mode is no set to restore.
            (MINI, 0, 0b0110),
            (ULTRA, 0, 0),
        ] {
            let mut switch = TimerSwitch::new(fw, 1);
            assert!(switch.reported(mode, set).is_empty(), "{fw:?} {mode}");
            assert!(!switch.blocks_timer());
            // One try: a later reply doesn't start it.
            assert!(switch.reported(0, 0b1111).is_empty(), "{fw:?} {mode}");
        }
    }

    #[test]
    fn first_flow_is_the_deadline() {
        // No answer yet: none counts from here on.
        let mut switch = TimerSwitch::new(ULTRA, 1);
        switch.first_flow();
        assert!(switch.reported(0, 0b1111).is_empty());
        assert!(!switch.blocks_timer());
        // Under way: it finishes, too late for the timer.
        let mut switch = TimerSwitch::new(MINI, 1);
        switch.reported(0, 0b1111);
        switch.first_flow();
        assert_eq!(switch.reported(1, 0b0010).len(), 3);
        switch.reported(1, 0b1111);
        assert!(switch.blocks_timer());
        assert!(switch.end().is_empty());
        // Done before it: nothing changes.
        let mut switch = TimerSwitch::new(ULTRA, 1);
        switch.reported(0, 0b1111);
        switch.reported(1, 0b0010);
        switch.reported(1, 0b1111);
        switch.first_flow();
        assert!(!switch.blocks_timer());
    }

    /// Someone moved the scale on after its modes were back: they are all on,
    /// so nothing is owed, and the timer is left alone.
    #[test]
    fn the_full_set_in_another_mode_owes_nothing() {
        for fw in [MINI, ULTRA] {
            let mut switch = TimerSwitch::new(fw, 1);
            switch.reported(0, 0b1111);
            switch.reported(1, 0b0010);
            assert!(switch.reported(2, 0b1111).is_empty());
            assert!(switch.blocks_timer());
            assert!(switch.end().is_empty());
        }
    }

    #[test]
    fn a_lost_link_ends_it() {
        let mut switch = TimerSwitch::new(MINI, 1);
        switch.link_lost();
        assert!(!switch.blocks_timer(), "not answered");
        let mut switch = TimerSwitch::new(MINI, 1);
        switch.reported(0, 0b1111);
        switch.link_lost();
        assert!(switch.reported(1, 0b0010).is_empty());
        assert!(switch.reported(1, 0b1111).is_empty());
        assert!(switch.blocks_timer(), "under way");
        assert!(switch.end().is_empty(), "nothing goes to the next link");
    }
}
