//! Switching a Bookoo to a mode with a timer for a shot (#1513), against a
//! simulated scale that answers as the real ones did (a Mini V1.5.1 and an
//! Ultra V4.0.5, 2026-12-29). Every test looks at the whole sequence of writes
//! the scale gets.

use de1_domain::app_settings::{CommonSettings, ScaleTimerMode};
use de1_scale::bookoo;

use crate::bookoo_tare_tests::{frame, serial, ultra_event, writes};
use crate::tests::{hotwater_settings, set_packet};
use crate::{Command, CremaCore, Event, Source};

// The mode ids: a Mini's flow rate, timer, auto and single weight; an Ultra's
// weight, flow rate, ratio and ESP auto.
const FLOW_RATE: u8 = 0;
const TIMER: u8 = 1;
const AUTO: u8 = 2;
const SINGLE_WEIGHT: u8 = 5;
const WEIGHT: u8 = 0;
const ULTRA_FLOW: u8 = 1;
const RATIO: u8 = 2;
const ESP_AUTO: u8 = 3;

/// Every mode on.
const ALL: u8 = 0b1111;

/// The shot's preheat, tare, first flow and end.
const PREHEAT: u64 = 1_000;
const TARED: u64 = 1_300;
const FLOW: u64 = 5_000;
const END: u64 = 12_000;
/// When the scale answers the shot's mode question, and a mode write.
const ANSWER: u64 = PREHEAT + 60;

/// A `03 0e` reply: the active mode and the set that is on.
fn modes(mode: u8, set: u8) -> Vec<u8> {
    let mut f = vec![0u8; 20];
    f[..4].copy_from_slice(&[0x03, 0x0E, mode, set]);
    f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
    f
}

/// A simulated Bookoo.
struct Sim {
    fw: u16,
    mode: u8,
    set: u8,
    /// It answers no question, or no mode write.
    mute_query: bool,
    mute_modes: bool,
    /// It takes no mode write at all.
    stuck_modes: bool,
    /// Mode writes (their two parameters) that don't reach it, each once.
    lost: Vec<[u8; 2]>,
    /// How long a Mini takes to move, and an answer to the question to come.
    move_lag: u64,
    query_lag: u64,
    /// What it does and says next, by time.
    moves: Vec<u64>,
    replies: Vec<(u64, Vec<u8>)>,
    running_since: Option<u64>,
    timer: u64,
    /// `01` tares it; `false` as in a Mini's Auto done.
    tares: bool,
    zero: f32,
}

impl Sim {
    fn new(fw: u16, mode: u8, set: u8) -> Self {
        Self {
            fw,
            mode,
            set,
            mute_query: false,
            mute_modes: false,
            stuck_modes: false,
            lost: Vec::new(),
            move_lag: 40,
            query_lag: 60,
            moves: Vec::new(),
            replies: Vec::new(),
            running_since: None,
            timer: 0,
            tares: true,
            zero: 0.0,
        }
    }

    fn mini(&self) -> bool {
        self.fw < 200
    }

    /// A mode's bit in the set: single weight is id 5 and bit 3.
    fn bit(id: u8) -> u8 {
        if id == SINGLE_WEIGHT { 8 } else { 1 << id }
    }

    fn has_timer(&self) -> bool {
        self.mode == 1 || (self.mode == 2 && !self.mini())
    }

    fn timer_at(&self, t: u64) -> u64 {
        self.timer + self.running_since.map_or(0, |since| t - since)
    }

    /// One mode on, in the order its button walks them.
    fn step(&mut self) {
        let order: &[u8] = if self.mini() {
            &[0, 1, 2, 5]
        } else {
            &[0, 1, 2, 3]
        };
        let from = order.iter().position(|id| *id == self.mode).expect("known");
        let next = (1..=order.len()).map(|n| order[(from + n) % order.len()]);
        let next = next.into_iter().find(|id| self.set & Self::bit(*id) != 0);
        self.mode = next.expect("one mode is on");
        self.running_since = None;
        self.timer = 0;
    }

    fn say(&mut self, at: u64) {
        if !self.mute_modes {
            self.replies.push((at, modes(self.mode, self.set)));
        }
    }

    fn take(&mut self, f: &[u8], t: u64) {
        if f[2] == 0x0E
            && let Some(at) = self.lost.iter().position(|p| p[..] == f[3..5])
        {
            self.lost.remove(at);
            return;
        }
        match f[2] {
            0x01 if self.tares => self.zero = 200.0,
            0x07 => self.zero = 200.0,
            0x04 if self.has_timer() => {
                self.running_since.get_or_insert(t);
            }
            0x05 if self.has_timer() => {
                self.timer = self.timer_at(t);
                self.running_since = None;
            }
            0x06 if self.has_timer() && self.running_since.is_none() => self.timer = 0,
            0x0F if !self.mute_query => {
                let reply = modes(self.mode, self.set);
                self.replies.push((t + self.query_lag, reply));
            }
            0x0E if self.stuck_modes => {}
            0x0E if self.mini() => {
                let bit = Self::bit(f[3]);
                self.set = if f[4] == 1 {
                    self.set | bit
                } else {
                    self.set & !bit
                };
                assert_ne!(self.set, 0, "one mode stays on");
                if f[4] == 0 && f[3] == self.mode {
                    self.moves.push(t + self.move_lag);
                }
                self.say(t + 2);
            }
            0x0E => {
                assert_ne!(f[3], 0, "one mode stays on");
                self.set = f[3];
                if self.set & Self::bit(self.mode) == 0 {
                    self.step();
                }
                // The first reply comes twice.
                self.say(t + 2);
                self.say(t + 2);
            }
            _ => {}
        }
    }

    /// What it says by `t`, having moved on as it does.
    fn due(&mut self, t: u64) -> Vec<Vec<u8>> {
        while self.moves.first().is_some_and(|at| *at <= t) {
            self.moves.remove(0);
            self.step();
            self.say(t);
        }
        let (now, later) = std::mem::take(&mut self.replies)
            .into_iter()
            .partition(|(at, _)| *at <= t);
        self.replies = later;
        let now: Vec<(u64, Vec<u8>)> = now;
        now.into_iter().map(|(_, f)| f).collect()
    }
}

/// A frame as the tests write it: `query`, or a mode write's two parameters.
fn name(f: &[u8]) -> String {
    match f {
        f if f == bookoo::TARE => "tare".to_owned(),
        f if f == bookoo::TARE_AND_START => "tare+start".to_owned(),
        f if f == bookoo::TIMER_START => "start".to_owned(),
        f if f == bookoo::TIMER_STOP => "stop".to_owned(),
        f if f == bookoo::TIMER_RESET => "reset".to_owned(),
        f if f == bookoo::QUERY_SETTINGS => "query".to_owned(),
        [0x03, 0x0A, 0x0E, p1, p2, xor] => {
            assert_eq!(*xor, 0x07 ^ p1 ^ p2);
            format!("0E {p1:02X} {p2:02X}")
        }
        other => format!("{other:02X?}"),
    }
}

type Sent = Vec<(u64, String)>;

/// One shot's record: what the scale was sent, and everything else the core
/// asked for or said, but for the scale's settings and Crema's own trail.
struct Shot {
    sent: Sent,
    machine: Vec<(u64, String)>,
    timer_warnings: usize,
    /// The scale's own timer when the shot ended.
    timer: u64,
}

impl Shot {
    /// The frames that aren't mode writes.
    fn others(&self) -> Sent {
        let others = self.sent.iter().filter(|(_, f)| !f.starts_with("0E"));
        others.cloned().collect()
    }

    fn tares(&self) -> Sent {
        let tares = self.sent.iter().filter(|(_, f)| f.starts_with("tare"));
        tares.cloned().collect()
    }

    fn has_timer_commands(&self) -> bool {
        let timer = ["start", "stop", "reset"];
        self.sent.iter().any(|(_, f)| timer.contains(&f.as_str()))
    }
}

/// `list` as a [`Sent`].
fn seq(list: &[(u64, &str)]) -> Sent {
    list.iter().map(|(t, f)| (*t, (*f).to_owned())).collect()
}

/// The setting on: `mode` for the kind of scale that runs `fw`.
fn setting(fw: u16, mode: u8) -> Vec<ScaleTimerMode> {
    let scale = if fw < 200 {
        "Bookoo Mini"
    } else {
        "Bookoo Ultra"
    };
    vec![ScaleTimerMode {
        scale: scale.to_owned(),
        mode,
    }]
}

/// A core with a Bookoo on `fw` that last said mode `last`, if any.
fn core_with(fw: u16, last: Option<u8>, setting: Vec<ScaleTimerMode>) -> CremaCore {
    let mut core = CremaCore::new();
    core.connect_scale("BOOKOO_SC", &[]);
    core.set_test_profile_yield(Some(36.0));
    core.on_notification(Source::ScaleCommand, &serial(fw), 100);
    if let Some(mode) = last {
        core.on_notification(Source::ScaleCommand, &modes(mode, ALL), 200);
    }
    core.set_scale_timer_modes(setting);
    core
}

/// Runs at every step of a shot, before it.
type At = Box<dyn FnMut(&mut CremaCore, &mut Sim, u64)>;

/// How a run differs from the plain shot.
struct Run {
    flow: Option<u64>,
    end: u64,
    at: At,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            flow: Some(FLOW),
            end: END,
            at: Box::new(|_, _, _| {}),
        }
    }
}

/// A whole shot on `core` against `sim`, in 20 ms steps with a reading every
/// 100 ms. The cup is 200 g, tared at the start, then gains 5 g/s from first
/// flow.
fn run(core: &mut CremaCore, sim: &mut Sim, mut run: Run) -> Shot {
    let reading = |sim: &Sim, t: u64| {
        let poured = run
            .flow
            .map_or(0, |flow| t.min(run.end).saturating_sub(flow));
        #[allow(clippy::cast_precision_loss)]
        let grams = 200.0 + poured as f32 / 200.0 - sim.zero;
        frame(grams, u32::try_from(sim.timer_at(t)).expect("a test time"))
    };
    // The connect queries ride on the first two readings.
    core.on_notification(Source::ScaleWeight, &reading(sim, 700), 700);
    core.on_notification(Source::ScaleWeight, &reading(sim, 800), 800);
    core.on_notification(Source::De1State, &[2, 0], 900);
    let mut shot = Shot {
        sent: Sent::new(),
        machine: Vec::new(),
        timer_warnings: 0,
        timer: 0,
    };
    for t in (PREHEAT..run.end + 5_000).step_by(20) {
        (run.at)(core, sim, t);
        let mut outs = Vec::new();
        for (when, state) in [
            (Some(PREHEAT), [4, 1]),
            (run.flow, [4, 4]),
            (Some(run.end), [2, 0]),
        ] {
            if when == Some(t) {
                outs.push(core.on_notification(Source::De1State, &state, t));
            }
        }
        for reply in sim.due(t) {
            outs.push(core.on_notification(Source::ScaleCommand, &reply, t));
        }
        if t % 100 == 0 {
            outs.push(core.on_notification(Source::ScaleWeight, &reading(sim, t), t));
        }
        for out in outs {
            for data in writes(&out) {
                sim.take(&data, t);
                shot.sent.push((t, name(&data)));
            }
            for command in &out.commands {
                if !matches!(command, Command::WriteScale { .. }) {
                    shot.machine.push((t, format!("{command:?}")));
                }
            }
            for event in &out.events {
                match event {
                    Event::ScaleTimerUnresponsive { .. } => shot.timer_warnings += 1,
                    Event::ScaleConfig { .. } | Event::ScaleTrail { .. } => {}
                    // Its device timer runs only once switched.
                    Event::ScaleReading { weight, .. } => {
                        shot.machine.push((t, format!("{weight}")));
                    }
                    other => shot.machine.push((t, format!("{other:?}"))),
                }
            }
        }
        if t == run.end {
            shot.timer = sim.timer_at(t);
        }
    }
    shot
}

fn plain(core: &mut CremaCore, sim: &mut Sim) -> Shot {
    run(core, sim, Run::default())
}

/// The writes that take a Mini from flow rate to its timer, all modes on.
const MINI_OFF: [&str; 4] = ["0E 01 01", "0E 02 00", "0E 05 00", "0E 00 00"];
const MINI_ON: [&str; 3] = ["0E 00 01", "0E 02 01", "0E 05 01"];

fn at<'a>(t: u64, frames: &[&'a str]) -> Vec<(u64, &'a str)> {
    frames.iter().map(|f| (t, *f)).collect()
}

/// The setting off, unknown to the scale, or another kind's: the sequences
/// Crema sent before there was one, byte for byte.
#[test]
fn with_the_setting_off_every_write_is_as_before() {
    let off = |fw: u16| {
        let other = if fw < 200 { 405 } else { 151 };
        [
            vec![],
            setting(fw, 0),
            setting(fw, ESP_AUTO),
            setting(fw, SINGLE_WEIGHT),
            setting(other, 1),
        ]
    };
    let plain_shot = seq(&[
        (PREHEAT, "stop"),
        (PREHEAT, "reset"),
        (PREHEAT, "query"),
        (TARED, "tare"),
        (FLOW, "start"),
        (END, "stop"),
    ]);
    // The scale's mode ignores the timer: the old answer decides the reset.
    let no_timer = seq(&[(PREHEAT, "query"), (TARED, "tare")]);
    let old_answer = seq(&[
        (PREHEAT, "stop"),
        (PREHEAT, "reset"),
        (PREHEAT, "query"),
        (TARED, "tare"),
    ]);
    let held_to_answer = seq(&[
        (PREHEAT, "query"),
        (ANSWER, "stop"),
        (ANSWER, "reset"),
        (TARED, "tare"),
        (FLOW, "start"),
        (END, "stop"),
    ]);
    for (fw, last, now, expected) in [
        (405, Some(WEIGHT), WEIGHT, &no_timer),
        (405, Some(ULTRA_FLOW), WEIGHT, &old_answer),
        (405, None, WEIGHT, &old_answer),
        (405, Some(WEIGHT), RATIO, &held_to_answer),
        (405, Some(RATIO), RATIO, &plain_shot),
        (405, Some(ESP_AUTO), ESP_AUTO, &no_timer),
        (151, Some(FLOW_RATE), FLOW_RATE, &no_timer),
        (151, Some(SINGLE_WEIGHT), SINGLE_WEIGHT, &no_timer),
        (151, Some(TIMER), SINGLE_WEIGHT, &old_answer),
        (151, Some(SINGLE_WEIGHT), TIMER, &held_to_answer),
        (151, Some(TIMER), TIMER, &plain_shot),
        (151, None, AUTO, &plain_shot),
    ] {
        for setting in off(fw) {
            let case = format!("{fw} {last:?} {now} {setting:?}");
            let shot = plain(
                &mut core_with(fw, last, setting),
                &mut Sim::new(fw, now, ALL),
            );
            assert_eq!(&shot.sent, expected, "{case}");
        }
    }
    // Silence, with the timer known to run, and with it ignoring the start
    // (the retry a second later).
    for setting in off(405) {
        let mut sim = Sim::new(405, WEIGHT, ALL);
        sim.mute_query = true;
        let shot = plain(&mut core_with(405, Some(WEIGHT), setting.clone()), &mut sim);
        let expected = seq(&[
            (PREHEAT, "query"),
            (TARED, "tare"),
            (FLOW, "stop"),
            (FLOW, "reset"),
            (FLOW, "start"),
            (FLOW + 1_000, "stop"),
            (FLOW + 1_000, "reset"),
            (FLOW + 1_000, "start"),
            (END, "stop"),
        ]);
        assert_eq!(shot.sent, expected);
        assert_eq!(shot.timer_warnings, 1);
        // Cancelled before flow.
        let mut sim = Sim::new(405, RATIO, ALL);
        let cancelled = Run {
            flow: None,
            end: 3_000,
            ..Run::default()
        };
        let shot = run(&mut core_with(405, None, setting), &mut sim, cancelled);
        let expected = seq(&[
            (PREHEAT, "stop"),
            (PREHEAT, "reset"),
            (PREHEAT, "query"),
            (TARED, "tare"),
            (3_000, "stop"),
        ]);
        assert_eq!(shot.sent, expected);
    }
}

#[test]
fn an_ultra_is_switched_and_shows_the_shot_time() {
    for (target, set, alone, full) in [
        (ULTRA_FLOW, ALL, "0E 02 00", "0E 0F 00"),
        (RATIO, ALL, "0E 04 00", "0E 0F 00"),
        (ULTRA_FLOW, 0b0001, "0E 02 00", "0E 03 00"),
        (RATIO, 0b1001, "0E 04 00", "0E 0D 00"),
    ] {
        // Whatever an older answer said, the reset waits.
        for last in [Some(WEIGHT), Some(ULTRA_FLOW), Some(RATIO), None] {
            let mut sim = Sim::new(405, WEIGHT, set);
            let shot = plain(&mut core_with(405, last, setting(405, target)), &mut sim);
            let expected = seq(&[
                (PREHEAT, "query"),
                (ANSWER, alone),
                (ANSWER + 20, full),
                (ANSWER + 40, "stop"),
                (ANSWER + 40, "reset"),
                (TARED, "tare"),
                (FLOW, "start"),
                (END, "stop"),
            ]);
            assert_eq!(shot.sent, expected, "{target} {set} {last:?}");
            assert_eq!((sim.mode, sim.set), (target, set | (1 << target)));
            assert_eq!(shot.timer, END - FLOW);
            assert_eq!(shot.timer_warnings, 0);
        }
    }
}

#[test]
fn a_mini_is_switched_and_shows_the_shot_time() {
    for fw in [143, 151] {
        for last in [Some(FLOW_RATE), Some(TIMER), Some(AUTO), None] {
            let set = if fw == 151 { ALL } else { 0b0111 };
            let mut sim = Sim::new(fw, FLOW_RATE, set);
            let shot = plain(&mut core_with(fw, last, setting(fw, TIMER)), &mut sim);
            let single = |f: &&str| fw == 151 || !f.starts_with("0E 05");
            let off: Vec<_> = MINI_OFF.into_iter().filter(single).collect();
            let on: Vec<_> = MINI_ON.into_iter().filter(single).collect();
            let mut expected = at(PREHEAT, &["query"]);
            expected.extend(at(ANSWER, &off));
            expected.extend(at(ANSWER + 40, &on));
            expected.extend(at(ANSWER + 60, &["stop", "reset"]));
            expected.extend([(TARED, "tare"), (FLOW, "start"), (END, "stop")]);
            assert_eq!(shot.sent, seq(&expected), "{fw} {last:?}");
            assert_eq!((sim.mode, sim.set), (TIMER, set), "{fw} {last:?}");
            assert_eq!(shot.timer, END - FLOW);
            assert_eq!(shot.timer_warnings, 0);
        }
    }
}

/// From single weight, id 5 and bit 3 of the set; and with only some of the
/// others on, only those come back.
#[test]
fn a_mini_in_single_weight_goes_back_to_the_modes_it_had() {
    let mut sim = Sim::new(151, SINGLE_WEIGHT, 0b1001);
    let mut core = core_with(151, Some(TIMER), setting(151, TIMER));
    let shot = plain(&mut core, &mut sim);
    let mut expected = at(PREHEAT, &["query"]);
    expected.extend(at(
        ANSWER,
        &["0E 01 01", "0E 00 00", "0E 02 00", "0E 05 00"],
    ));
    expected.extend(at(ANSWER + 40, &["0E 00 01", "0E 05 01"]));
    expected.extend(at(ANSWER + 60, &["stop", "reset"]));
    expected.extend([(TARED, "tare"), (FLOW, "start"), (END, "stop")]);
    assert_eq!(shot.sent, seq(&expected));
    assert_eq!((sim.mode, sim.set), (TIMER, 0b1011));
}

/// The next shot finds the scale in the mode it stayed in.
#[test]
fn the_next_shot_switches_nothing() {
    for (fw, target) in [(151, TIMER), (405, ULTRA_FLOW), (405, RATIO)] {
        let mut sim = Sim::new(fw, 0, ALL);
        let mut core = core_with(fw, Some(0), setting(fw, target));
        plain(&mut core, &mut sim);
        let on_again = [
            core.on_notification(Source::De1State, &[4, 1], 30_000),
            core.on_notification(Source::ScaleCommand, &modes(sim.mode, sim.set), 30_060),
            core.on_notification(Source::De1State, &[4, 4], 33_000),
            core.on_notification(Source::De1State, &[2, 0], 40_000),
        ];
        let timer: Vec<Vec<_>> = on_again
            .iter()
            .map(|out| writes(out).iter().map(|f| name(f)).collect::<Vec<_>>())
            .map(|sent| {
                sent.into_iter()
                    .filter(|f| !f.starts_with("tare"))
                    .collect()
            })
            .collect();
        let expected = [
            vec!["query"],
            vec!["stop", "reset"],
            vec!["start"],
            vec!["stop"],
        ];
        assert_eq!(timer, expected, "{fw} {target}");
    }
}

/// A mode with a timer, automatic, ESP auto or unknown: nothing is switched.
/// The reset waits for the answer, or for first flow without one, and the
/// rest is as with the setting off.
#[test]
fn a_mode_with_a_timer_or_an_automatic_one_is_left_alone() {
    let timed = |held_until: u64| {
        let mut expected = seq(&[
            (PREHEAT, "query"),
            (held_until, "stop"),
            (held_until, "reset"),
            (TARED, "tare"),
            (FLOW, "start"),
            (END, "stop"),
        ]);
        expected.sort_by_key(|(t, _)| *t);
        expected
    };
    let none = seq(&[(PREHEAT, "query"), (TARED, "tare")]);
    for (fw, now, answers, expected) in [
        (151, TIMER, true, timed(ANSWER)),
        (151, AUTO, true, timed(ANSWER)),
        (151, TIMER, false, timed(FLOW)),
        (405, ULTRA_FLOW, true, timed(ANSWER)),
        (405, RATIO, true, timed(ANSWER)),
        (405, RATIO, false, timed(FLOW)),
        (405, ESP_AUTO, true, none),
    ] {
        for last in [Some(0), Some(1), Some(2), None] {
            let mut sim = Sim::new(fw, now, ALL);
            sim.mute_query = !answers;
            // A Mini's timer follows only in its timer mode, as before.
            let mut core = core_with(fw, last, setting(fw, 1));
            let mut shot = plain(&mut core, &mut sim);
            if fw == 151 && now == AUTO && last == Some(TIMER) {
                // The check goes by the mode read before the shot, as before.
                assert_eq!(shot.timer_warnings, 1);
                shot.sent.retain(|(t, _)| *t != FLOW + 1_000);
            }
            assert_eq!(shot.sent, expected, "{fw} {now} {last:?}");
            assert_eq!((sim.mode, sim.set), (now, ALL));
        }
    }
}

/// An Ultra before 4.0.5 and a Bookoo whose firmware is unknown get what they
/// always got, whatever is stored.
#[test]
fn older_ultras_are_left_alone() {
    for fw in [310, 324, 403, 404] {
        for last in [Some(WEIGHT), Some(RATIO), None] {
            for target in [ULTRA_FLOW, RATIO] {
                let on = plain(
                    &mut core_with(fw, last, setting(fw, target)),
                    &mut Sim::new(fw, WEIGHT, ALL),
                );
                let off = plain(
                    &mut core_with(fw, last, vec![]),
                    &mut Sim::new(fw, WEIGHT, ALL),
                );
                assert_eq!(on.sent, off.sent, "{fw} {last:?}");
                assert_eq!(on.others().len(), on.sent.len());
            }
        }
    }
}

/// The switch doesn't take, or nothing says it did: no timer command to the
/// shot's end, not at first flow, not as a retry, not on a cancel. One try.
#[test]
fn a_switch_that_is_not_confirmed_sends_no_timer_command() {
    for (fw, target) in [(151, TIMER), (405, ULTRA_FLOW), (405, RATIO)] {
        for last in [Some(0), Some(1), None] {
            for (mute, stuck) in [(true, false), (false, true)] {
                for cancelled in [false, true] {
                    let case = format!("{fw} {target} {last:?} {mute} {stuck} {cancelled}");
                    let mut sim = Sim::new(fw, 0, ALL);
                    sim.mute_modes = mute;
                    sim.stuck_modes = stuck;
                    let mut core = core_with(fw, last, setting(fw, target));
                    let shape = if cancelled {
                        Run {
                            flow: None,
                            end: 3_000,
                            ..Run::default()
                        }
                    } else {
                        Run::default()
                    };
                    let end = shape.end;
                    let shot = run(&mut core, &mut sim, shape);
                    let mut expected = at(PREHEAT, &["query"]);
                    if fw == 151 {
                        expected.extend(at(ANSWER, &MINI_OFF));
                        expected.push((TARED, "tare"));
                        // Never said to have moved: its others come back.
                        expected.extend(at(end, &MINI_ON));
                    } else {
                        let alone = if target == RATIO {
                            "0E 04 00"
                        } else {
                            "0E 02 00"
                        };
                        expected.push((ANSWER, alone));
                        expected.push((TARED, "tare"));
                        expected.push((end, "0E 0F 00"));
                    }
                    assert_eq!(shot.sent, seq(&expected), "{case}");
                    assert_eq!(shot.timer_warnings, 0, "{case}");
                    assert_eq!(sim.set, ALL, "{case}: nothing is left off");
                }
            }
        }
    }
}

/// The scale says another mode after the switch, or the target without the
/// whole set: neither is the confirmation.
#[test]
fn only_the_target_with_the_whole_set_lets_the_timer_go() {
    for reply in [modes(RATIO, ALL), modes(ULTRA_FLOW, 0b0010), modes(3, ALL)] {
        let mut sim = Sim::new(405, WEIGHT, ALL);
        sim.stuck_modes = true;
        let shape = Run {
            at: Box::new(move |_, sim, t| {
                if t == ANSWER + 100 || t == FLOW + 500 {
                    sim.replies.push((t, reply.clone()));
                }
            }),
            ..Run::default()
        };
        let mut core = core_with(405, None, setting(405, ULTRA_FLOW));
        let shot = run(&mut core, &mut sim, shape);
        assert!(!shot.has_timer_commands(), "{:?}", shot.sent);
        let switching = shot.sent.iter().filter(|(_, f)| f == "0E 02 00");
        assert_eq!(switching.count(), 1, "one try: {:?}", shot.sent);
    }
}

/// An Ultra's first write lands only on a retry, seconds later: the second
/// waits for it, so the full set is what the scale is left with.
#[test]
fn a_first_write_that_lands_late_is_still_followed_by_the_full_set() {
    let landed = 3_000;
    let mut sim = Sim::new(405, WEIGHT, ALL);
    sim.lost = vec![[0b0010, 0]];
    let shape = Run {
        at: Box::new(move |_, sim, t| {
            if t == landed {
                sim.take(&[0x03, 0x0A, 0x0E, 0b0010, 0, 0x05], t);
            }
        }),
        ..Run::default()
    };
    let shot = run(
        &mut core_with(405, None, setting(405, ULTRA_FLOW)),
        &mut sim,
        shape,
    );
    let expected = seq(&[
        (PREHEAT, "query"),
        (ANSWER, "0E 02 00"),
        (TARED, "tare"),
        (landed + 20, "0E 0F 00"),
        (landed + 40, "stop"),
        (landed + 40, "reset"),
        (FLOW, "start"),
        (END, "stop"),
    ]);
    assert_eq!(shot.sent, expected);
    assert_eq!((sim.mode, sim.set), (ULTRA_FLOW, ALL));
}

/// A write that turns modes back on doesn't reach the scale: no timer command
/// in the shot, and its end sends them once more.
#[test]
fn a_lost_restore_is_put_right_at_the_end() {
    for (fw, target, lost) in [(151, TIMER, [2, 1]), (405, RATIO, [ALL, 0])] {
        let mut sim = Sim::new(fw, 0, ALL);
        sim.lost = vec![lost];
        let shot = plain(&mut core_with(fw, None, setting(fw, target)), &mut sim);
        let mut expected = at(PREHEAT, &["query"]);
        if fw == 151 {
            expected.extend(at(ANSWER, &MINI_OFF));
            expected.extend(at(ANSWER + 40, &MINI_ON));
            expected.push((TARED, "tare"));
            expected.extend(at(END, &MINI_ON));
        } else {
            expected.push((ANSWER, "0E 04 00"));
            expected.push((ANSWER + 20, "0E 0F 00"));
            expected.push((TARED, "tare"));
            expected.push((END, "0E 0F 00"));
        }
        assert_eq!(shot.sent, seq(&expected), "{fw}");
        assert_eq!((sim.mode, sim.set), (target, ALL), "{fw}");
    }
}

/// Flow before the answer: as without an answer, and a late one switches
/// nothing.
#[test]
fn an_answer_after_first_flow_switches_nothing() {
    for fw in [151, 405] {
        let mut sim = Sim::new(fw, 0, ALL);
        sim.query_lag = FLOW - PREHEAT + 500;
        let shot = plain(&mut core_with(fw, None, setting(fw, 1)), &mut sim);
        let expected = seq(&[
            (PREHEAT, "query"),
            (TARED, "tare"),
            (FLOW, "stop"),
            (FLOW, "reset"),
            (FLOW, "start"),
            (END, "stop"),
        ]);
        assert_eq!(shot.sent, expected, "{fw}");
    }
}

/// Flow while the Mini still moves: the switch finishes, with no timer
/// command, since the time would run behind.
#[test]
fn a_switch_done_after_first_flow_is_too_late_for_the_timer() {
    let mut sim = Sim::new(151, FLOW_RATE, ALL);
    sim.move_lag = FLOW - ANSWER + 300;
    let shot = plain(&mut core_with(151, None, setting(151, TIMER)), &mut sim);
    let mut expected = at(PREHEAT, &["query"]);
    expected.extend(at(ANSWER, &MINI_OFF));
    expected.push((TARED, "tare"));
    expected.extend(at(FLOW + 300, &MINI_ON));
    assert_eq!(shot.sent, seq(&expected));
    assert_eq!((sim.mode, sim.set), (TIMER, ALL));
}

/// The link drops: nothing of the switch goes to the next one, whose replies
/// don't count for it. Before the answer the mode is unknown, as ever.
#[test]
fn a_lost_link_ends_the_switch() {
    for identified_again in [true, false] {
        for (sent, timer) in [(false, 1), (true, 0)] {
            let mut core = core_with(151, None, setting(151, TIMER));
            core.set_auto_tare(false);
            core.on_notification(Source::De1State, &[2, 0], 900);
            core.on_notification(Source::De1State, &[4, 1], 1_000);
            if sent {
                let out = core.on_notification(Source::ScaleCommand, &modes(0, ALL), 1_060);
                assert_eq!(writes(&out).len(), 4);
            }
            if identified_again {
                core.disconnect_scale();
                core.connect_scale("BOOKOO_SC", &[]);
                core.on_notification(Source::ScaleCommand, &serial(151), 2_000);
            } else {
                core.scale_link_lost();
                core.scale_link_ready();
            }
            let case = format!("again {identified_again}, sent {sent}");
            for (set, t) in [(0b0010, 2_100), (ALL, 2_200)] {
                let out = core.on_notification(Source::ScaleCommand, &modes(TIMER, set), t);
                assert!(writes(&out).is_empty(), "{case}");
            }
            for state in [[4, 4], [2, 0]] {
                let out = core.on_notification(Source::De1State, &state, 3_000);
                assert_eq!(writes(&out).len(), timer, "{case}");
            }
        }
    }
}

/// The DE1 drops and the shell resets the core before the Mini has moved: its
/// other modes come back, and the scale's replies count as ever.
#[test]
fn a_reset_gives_a_mini_its_modes_back() {
    let mut core = core_with(151, Some(TIMER), setting(151, TIMER));
    core.on_notification(Source::De1State, &[2, 0], 900);
    core.on_notification(Source::De1State, &[4, 1], 1_000);
    core.on_notification(Source::ScaleCommand, &modes(FLOW_RATE, ALL), 1_060);
    let sent: Vec<_> = writes(&core.reset()).iter().map(|f| name(f)).collect();
    assert_eq!(sent, MINI_ON);
    // In Auto now: a tare that doesn't land gets its fallback.
    core.on_notification(Source::ScaleCommand, &modes(AUTO, ALL), 2_000);
    core.on_notification(Source::ScaleWeight, &frame(250.0, 0), 2_100);
    let _ = core.tare_scale();
    let out = core.on_notification(Source::ScaleWeight, &frame(250.0, 0), 4_000);
    assert!(writes(&out).contains(&bookoo::TARE_AND_START.to_vec()));
    // The setting is the user's: it outlives the reset.
    core.on_notification(Source::De1State, &[2, 0], 9_000);
    core.on_notification(Source::De1State, &[4, 1], 10_000);
    let out = core.on_notification(Source::ScaleCommand, &modes(FLOW_RATE, ALL), 10_060);
    assert_eq!(writes(&out).len(), 4);
}

/// The tares, their fallback and the stop by weight are the same, at the same
/// times, with the switch and without it. Here a Mini last read in Auto whose
/// tare doesn't land (`07` follows), and an Ultra heard finishing its
/// automatic brew (`07` then `01`).
#[test]
fn a_switch_changes_no_tare_and_no_stop() {
    for (fw, target, last) in [
        (151, TIMER, AUTO),
        (151, TIMER, FLOW_RATE),
        (143, TIMER, AUTO),
        (405, ULTRA_FLOW, RATIO),
        (405, RATIO, ULTRA_FLOW),
        (405, RATIO, WEIGHT),
    ] {
        for tares in [true, false] {
            let shot = |setting| {
                let mut core = core_with(fw, Some(last), setting);
                if fw == 405 {
                    core.on_notification(Source::ScaleCommand, &ultra_event(0), 400);
                }
                let mut sim = Sim::new(fw, 0, if fw == 143 { 0b0111 } else { ALL });
                sim.tares = tares;
                let shot = plain(&mut core, &mut sim);
                (shot, sim.mode)
            };
            let (off, stayed) = shot(vec![]);
            let (on, moved) = shot(setting(fw, target));
            let case = format!("{fw} {target} {last} lands {tares}");
            assert_eq!((stayed, moved), (0, target), "{case}");
            assert_eq!(on.tares(), off.tares(), "{case}");
            assert_eq!(on.machine, off.machine, "{case}");
            let fallback = (TARED + 1_500, "tare+start");
            let expected = match (fw, tares) {
                (405, _) => seq(&[(TARED, "tare+start"), (TARED, "tare")]),
                (_, true) => seq(&[(TARED, "tare")]),
                (_, false) if last == AUTO && fw == 151 => seq(&[(TARED, "tare"), fallback]),
                // Its plain retries.
                (_, false) => on.tares(),
            };
            assert_eq!(on.tares(), expected, "{case}");
            // 36 g at 5 g/s from first flow: it stops itself, where it can.
            let stops = on
                .machine
                .iter()
                .filter(|(_, c)| c.starts_with("StopTriggered"));
            let weighs = tares || expected.iter().any(|(_, f)| f == "tare+start");
            assert_eq!(stops.count(), usize::from(weighs), "{case}");
        }
    }
}

/// A reply between shots counts for the tares again.
#[test]
fn the_replies_count_again_after_the_shot() {
    let mut core = core_with(151, Some(TIMER), setting(151, TIMER));
    plain(&mut core, &mut Sim::new(151, FLOW_RATE, ALL));
    core.on_notification(Source::ScaleCommand, &modes(AUTO, ALL), 30_000);
    core.on_notification(Source::ScaleWeight, &frame(250.0, 0), 30_100);
    let _ = core.tare_scale();
    let out = core.on_notification(Source::ScaleWeight, &frame(250.0, 0), 32_000);
    assert!(writes(&out).contains(&bookoo::TARE_AND_START.to_vec()));
}

/// Steam, hot water and a flush switch nothing, and a shot first seen mid-pour
/// neither.
#[test]
fn only_a_shot_seen_from_its_start_switches() {
    for (fw, target) in [(151, TIMER), (405, RATIO)] {
        for (state, substate) in [(5, 1), (6, 1), (15, 1), (4, 5)] {
            let mut core = core_with(fw, None, setting(fw, target));
            if state != 4 {
                set_packet(&mut core, hotwater_settings(150.0));
            }
            core.on_notification(Source::ScaleWeight, &frame(20.0, 0), 300);
            let mut outs = Vec::new();
            for (s, t) in [
                ([state, substate], 1_000),
                ([state, 5], 2_000),
                ([2, 0], 5_000),
            ] {
                outs.push(core.on_notification(Source::De1State, &s, t));
                let reply = modes(0, ALL);
                outs.push(core.on_notification(Source::ScaleCommand, &reply, t + 60));
            }
            let sent: Vec<_> = outs.iter().flat_map(writes).map(|f| name(&f)).collect();
            assert!(
                !sent.iter().any(|f| f.starts_with("0E")),
                "{state} {substate}: {sent:?}"
            );
            assert!(
                !sent.contains(&"query".to_owned()),
                "{state} {substate}: {sent:?}"
            );
        }
    }
}

/// The row and its options follow the firmware, and the whole settings bundle
/// carries the choice.
#[test]
fn the_capabilities_offer_the_choice() {
    for (fw, expected) in [
        (Some(141), Some(("Bookoo Mini", vec![0, 1]))),
        (Some(151), Some(("Bookoo Mini", vec![0, 1]))),
        (Some(324), None),
        (Some(404), None),
        (Some(405), Some(("Bookoo Ultra", vec![0, 1, 2]))),
        (None, None),
    ] {
        let mut core = CremaCore::new();
        core.connect_scale("BOOKOO_SC", &[]);
        if let Some(fw) = fw {
            core.on_notification(Source::ScaleCommand, &serial(fw), 100);
        }
        let info = core.scale_capabilities().expect("a scale").shot_timer;
        let got = info.as_ref().map(|info| {
            let ids: Vec<u8> = info.setting.options.iter().map(|o| o.id).collect();
            (info.scale.as_str(), ids)
        });
        assert_eq!(got, expected, "{fw:?}");
    }
    let mut core = core_with(405, None, vec![]);
    core.apply_common_settings(&CommonSettings {
        scale_timer_modes: Some(setting(405, RATIO)),
        ..CommonSettings::default()
    });
    let shot = plain(&mut core, &mut Sim::new(405, WEIGHT, ALL));
    assert!(shot.sent.contains(&(ANSWER, "0E 04 00".to_owned())));
    core.set_scale_timer_modes_json(r#"[{"scale":"Bookoo Ultra","mode":1}]"#)
        .expect("parses");
    assert!(core.set_scale_timer_modes_json("[{}]").is_err());
    assert_eq!(
        core.user_session.scale_timer_modes,
        setting(405, ULTRA_FLOW)
    );
}
