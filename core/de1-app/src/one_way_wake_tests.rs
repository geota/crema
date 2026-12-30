//! A Wake may only ever wake (#1301): whatever button, screen or device it
//! comes from, it is written only to a DE1 still asleep at the write.
//!
//! The model runs random taps, uploads, link drops and starts by hand at the
//! machine through one core, on both shells' transports: writes that go out
//! with the output (no admission), and writes that queue and are admitted as
//! they leave the queue, where the link may know a state the core doesn't yet.

use std::collections::VecDeque;
use std::time::Duration;

use de1_domain::idle_sleep::IdleSleepInput;
use de1_domain::{
    BrewDefaults, ButtonAction, ButtonContext, ButtonMapEntry, ConnectSweepSettings, CupChanges,
    ScaleRole, blank_profile, to_wire,
};
use de1_protocol::{MachineState, requested_state};

use crate::headless::HeadlessOutcome;
use crate::power::PowerAction;
use crate::{Command, CoreOutput, CremaCore, Event, Source, WriteTarget};

const SLEEP: u8 = 0;
const GOING_TO_SLEEP: u8 = 1;
const IDLE: u8 = 2;
const ESPRESSO: u8 = 4;
const STEAM: u8 = 5;

fn ms(at: u64) -> Duration {
    Duration::from_millis(at)
}

/// A ready link to a DE1 that last reported `state`, "wake / sleep" on the
/// scale's button 2.
fn linked(state: u8) -> CremaCore {
    let mut core = CremaCore::new_app_start(1);
    core.set_stop_on_weight(false);
    core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
    core.on_notification(Source::De1State, &[state, 0], 1_000);
    core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
    core.connect_scale("Skale", &[]);
    core.set_scale_buttons(vec![ButtonMapEntry {
        model: "Skale II".to_owned(),
        role: ScaleRole::Cup,
        button: 2,
        long: false,
        context: ButtonContext::Any,
        action: ButtonAction::WakeSleep,
    }]);
    core
}

fn report(core: &mut CremaCore, state: u8, at: u64) -> CoreOutput {
    core.on_notification(Source::De1State, &[state, 0], at)
}

/// Every machine-state byte `out` writes, a `Command::Stop` as Idle.
fn requested(out: &CoreOutput) -> Vec<u8> {
    out.state_requests()
}

fn stops(out: &CoreOutput) -> bool {
    out.commands.iter().any(|c| matches!(c, Command::Stop))
}

fn upload(core: &mut CremaCore, at: u64) -> CoreOutput {
    core.upload_profile(&to_wire(&blank_profile(&BrewDefaults::default())), ms(at))
        .unwrap_or_default()
}

/// Ack every write of `upload`.
fn complete(core: &mut CremaCore, upload: &CoreOutput, at: u64) -> Vec<CoreOutput> {
    let mut outs = vec![];
    for c in &upload.commands {
        if let Command::WriteCharacteristic { target, data, .. } = c {
            let source = match target {
                WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                _ => continue,
            };
            outs.push(core.on_notification(source, data, at));
        }
    }
    outs
}

/// The ways a wake is asked.
#[derive(Debug, Clone, Copy)]
enum Ask {
    /// Every on-screen Wake, and a paired remote's on its hub.
    Button,
    Scale,
    Window,
    Mqtt,
}

const ASKS: [Ask; 4] = [Ask::Button, Ask::Scale, Ask::Window, Ask::Mqtt];

fn ask(core: &mut CremaCore, how: Ask, at: u64) -> CoreOutput {
    match how {
        Ask::Button => core.request_wake().out,
        Ask::Scale => core.on_notification(Source::ScaleButton, &[2], at),
        Ask::Window => core.headless_wake(ms(at), false).1,
        Ask::Mqtt => core.headless_wake(ms(at), true).1,
    }
}

#[test]
fn a_wake_reaches_a_sleeping_machine_whatever_asks_it() {
    for how in ASKS {
        for state in [SLEEP, GOING_TO_SLEEP] {
            let mut core = linked(state);
            let out = ask(&mut core, how, 2_000);
            assert_eq!(
                requested(&out),
                [requested_state(MachineState::Idle)],
                "{how:?}"
            );
            assert!(!stops(&out), "{how:?}");
        }
    }
}

#[test]
fn a_late_wake_leaves_a_running_machine_alone() {
    // Not the scale's button, which reads the state itself: awake, it sleeps.
    for how in [Ask::Button, Ask::Window, Ask::Mqtt] {
        for state in [IDLE, ESPRESSO, STEAM, 6, 10, 15, 18] {
            let mut core = linked(SLEEP);
            report(&mut core, state, 1_500);
            let out = ask(&mut core, how, 2_000);
            assert!(out.commands.is_empty(), "{how:?} {state}: {out:?}");
            // Nor on a later tick, or once it is back at rest.
            assert!(requested(&core.on_tick(3_000)).is_empty());
            assert!(requested(&report(&mut core, IDLE, 4_000)).is_empty());
        }
    }
}

#[test]
fn a_wake_leaves_a_pending_start_alone() {
    let mut core = linked(IDLE);
    let start = core.start_shot(
        &blank_profile(&BrewDefaults::default()),
        &CupChanges::default(),
        ms(2_000),
    );
    assert!(start.accepted && core.shot_starting());
    let answer = core.request_wake();
    assert_eq!(answer.outcome, HeadlessOutcome::AlreadyThere);
    assert!(answer.out.commands.is_empty());
    assert!(core.shot_starting());
}

/// Behind a profile upload it waits, then goes out only if the DE1 still
/// sleeps.
#[test]
fn a_wake_behind_an_upload_is_checked_at_its_write() {
    for started in [false, true] {
        let mut core = linked(SLEEP);
        let up = upload(&mut core, 2_000);
        assert!(core.profile_upload_in_progress());
        assert!(requested(&core.request_wake().out).is_empty());
        if started {
            report(&mut core, IDLE, 2_100);
            report(&mut core, ESPRESSO, 2_200);
        }
        let mut wrote: Vec<u8> = complete(&mut core, &up, 2_500)
            .iter()
            .flat_map(requested)
            .collect();
        for at in [3_000, 4_000, 5_000] {
            wrote.extend(requested(&core.on_tick(at)));
        }
        assert_eq!(wrote, if started { vec![] } else { vec![IDLE] });
    }
}

#[test]
fn a_stop_a_sleep_or_a_start_drops_a_waiting_wake() {
    type Act = fn(&mut CremaCore);
    let acts: [(&str, Act); 4] = [
        ("stop", |c| {
            let _ = c.request_machine_state(MachineState::Idle);
        }),
        ("sleep", |c| {
            let _ = c.request_machine_state(MachineState::Sleep);
        }),
        ("steam", |c| {
            let _ = c.request_machine_state(MachineState::Steam);
        }),
        ("cancel", |c| {
            let _ = c.cancel_maintenance();
        }),
    ];
    for (name, act) in acts {
        let mut core = linked(IDLE);
        core.set_de1_link_id("AA:BB");
        core.de1_link_lost();
        core.idle_sleep(IdleSleepInput::Link { ready: false }, 1_500);
        assert_eq!(core.request_wake().outcome, HeadlessOutcome::NotReady);
        act(&mut core);
        core.set_de1_link_id("AA:BB");
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 3_000);
        let mut wrote = requested(&report(&mut core, SLEEP, 3_100));
        wrote.extend(requested(&core.on_tick(4_000)));
        assert!(!wrote.contains(&IDLE), "{name}: {wrote:?}");
    }
}

#[test]
fn a_start_drops_a_waiting_wake() {
    let mut core = linked(SLEEP);
    upload(&mut core, 2_000);
    let id = core.request_wake().intent.expect("it waits");
    let start = core.start_shot(
        &blank_profile(&BrewDefaults::default()),
        &CupChanges::default(),
        ms(2_100),
    );
    assert!(start.accepted, "{:?}", start.message);
    assert_eq!(
        core.power_status(id),
        crate::PowerStatus::Ended(crate::PowerEnd::Superseded)
    );
}

/// A tap right after another writes nothing more; once the first showed
/// nothing within its wait, it was lost, and a tap writes again, even after
/// the first ask ran out.
#[test]
fn a_new_tap_writes_again_once_a_wake_was_lost() {
    for (again, writes) in [(3_000, 0), (13_000, 1), (90_000, 1)] {
        let mut core = linked(SLEEP);
        core.on_tick(2_000);
        assert_eq!(requested(&core.request_wake().out), [IDLE]);
        let before = requested(&core.on_tick(again));
        assert!(before.is_empty(), "never on its own");
        assert_eq!(requested(&core.request_wake().out).len(), writes, "{again}");
    }
}

/// A start tapped from Sleep during an upload is held, and carries its own
/// wake. A Wake after it, here or from a remote (the hub runs this same
/// call), adds nothing and leaves it.
#[test]
fn a_wake_leaves_a_held_start_alone() {
    for state in [MachineState::Steam, MachineState::HotWater] {
        for how in ASKS {
            // The scale's button is the shell's Wake too, once asleep.
            let mut core = linked(SLEEP);
            let up = upload(&mut core, 2_000);
            let held = core.request_machine_state(state);
            assert!(requested(&held).is_empty(), "held behind the upload");
            assert!(ask(&mut core, how, 2_100).commands.is_empty());
            let mut wrote: Vec<u8> = complete(&mut core, &up, 2_300)
                .iter()
                .flat_map(requested)
                .collect();
            wrote.extend(requested(&core.on_tick(2_900)));
            assert_eq!(
                wrote,
                [IDLE, requested_state(state)],
                "{state:?} after {how:?}"
            );
        }
    }
}

fn expiries(out: &CoreOutput) -> Vec<&str> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::WakeExpired { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

fn pending(out: &CoreOutput) -> Vec<bool> {
    out.events
        .iter()
        .filter_map(|e| match e {
            Event::WakePending { pending } => Some(*pending),
            _ => None,
        })
        .collect()
}

/// A tapped Wake is under way from the tap, a profile upload it waits out
/// included, until the DE1 is awake.
#[test]
fn a_tapped_wake_is_pending_until_the_de1_is_awake() {
    let mut core = linked(SLEEP);
    let up = upload(&mut core, 2_000);
    let tap = core.request_wake().out;
    assert!(requested(&tap).is_empty(), "held behind the upload");
    assert_eq!(pending(&tap), [true]);
    assert!(pending(&core.request_wake().out).is_empty(), "said once");
    for out in complete(&mut core, &up, 2_300) {
        assert!(pending(&out).is_empty());
    }
    let sent = core.on_tick(2_900);
    assert_eq!(requested(&sent), [IDLE]);
    assert!(pending(&sent).is_empty(), "still asleep");
    let awake = core.on_notification(Source::De1State, &[IDLE, 0], 3_500);
    assert_eq!(pending(&awake), [false]);

    // Already awake: there is nothing to wait for.
    assert!(pending(&core.request_wake().out).is_empty());
}

/// It also ends when it runs out or a Sleep replaces it.
#[test]
fn a_pending_wake_ends_with_its_ask() {
    for replaced in [false, true] {
        let mut core = linked(SLEEP);
        core.on_tick(2_000);
        assert_eq!(pending(&core.request_wake().out), [true]);
        if replaced {
            let _ = core.request_machine_state(MachineState::Sleep);
        }
        let mut said = pending(&core.on_tick(3_000));
        assert_eq!(said.len(), usize::from(replaced));
        said.extend(pending(&core.on_tick(62_001)));
        assert_eq!(said, [false]);
    }
}

/// A tapped Wake that ran out says so once, on the tick the core asks for,
/// whether it never went out or the DE1 never woke.
#[test]
fn a_tapped_wake_that_runs_out_says_so_once() {
    for sent in [false, true] {
        let mut core = linked(SLEEP);
        core.on_tick(2_000);
        if !sent {
            core.idle_sleep(IdleSleepInput::Link { ready: false }, 2_000);
        }
        let out = core.request_wake().out;
        assert_eq!(requested(&out).len(), usize::from(sent));
        assert!(expiries(&core.on_tick(61_900)).is_empty());
        // `WakeAt` asks for the tick that says it.
        let due = core.tapped_wake_deadline().expect("a deadline");
        assert_eq!(due, ms(62_001));
        let out = core.on_tick(62_001);
        assert_eq!(expiries(&out), ["The DE1 didn’t wake. Try again."]);
        assert!(expiries(&core.on_tick(63_000)).is_empty());
    }
}

/// Nothing to say of one that woke the DE1, was dropped by something newer,
/// or that nobody tapped.
#[test]
fn only_a_tapped_wake_that_runs_out_is_said() {
    type Act = fn(&mut CremaCore);
    let acts: [Act; 4] = [
        |c| {
            c.request_wake();
            report(c, IDLE, 3_000);
        },
        |c| {
            c.request_wake();
            let _ = c.request_machine_state(MachineState::Sleep);
        },
        |c| {
            c.headless_wake(ms(2_000), true);
        },
        |c| {
            c.headless_wake(ms(2_000), false);
        },
    ];
    for (n, act) in acts.iter().enumerate() {
        let mut core = linked(SLEEP);
        core.on_tick(2_000);
        act(&mut core);
        for at in [30_000, 62_500, 70_000, 130_000] {
            assert!(expiries(&core.on_tick(at)).is_empty(), "{n} at {at}");
        }
    }
}

/// Two taps while the link's queue is blocked: one write, whichever token
/// comes first.
#[test]
fn two_taps_behind_a_blocked_link_write_once() {
    let mut core = linked(SLEEP);
    core.set_transport_admission(true);
    let tokens: Vec<_> = (0..2)
        .filter_map(|_| admission(&core.request_wake().out))
        .collect();
    assert_eq!(tokens.len(), 2);
    let went = tokens
        .iter()
        .filter(|t| core.accept_request(t, ms(2_000), Some(SLEEP), false))
        .count();
    assert_eq!(went, 1);
}

/// Right after connecting the link may not know the state yet: the write is
/// refused, and goes out once it does.
#[test]
fn a_wake_refused_on_an_unknown_state_goes_out_once_it_is_known() {
    let mut core = linked(SLEEP);
    core.set_transport_admission(true);
    let token = admission(&core.request_wake().out).expect("a token");
    assert!(!core.accept_request(&token, ms(2_000), None, false));
    let token = admission(&core.on_tick(2_100)).expect("asked again");
    assert!(core.accept_request(&token, ms(2_100), Some(SLEEP), false));
}

/// Admission by the state the link knows, ahead of the core's.
#[test]
fn the_links_latest_state_refuses_a_queued_wake() {
    for (latest, goes) in [
        (Some(SLEEP), true),
        (Some(GOING_TO_SLEEP), true),
        (Some(IDLE), false),
        (Some(ESPRESSO), false),
        (None, false),
    ] {
        let mut core = linked(SLEEP);
        core.set_transport_admission(true);
        let out = core.request_wake().out;
        let token = admission(&out).expect("a token");
        assert_eq!(core.accept_request(&token, ms(2_000), latest, false), goes);
        assert!(
            !core.accept_request(&token, ms(2_000), Some(SLEEP), false),
            "once"
        );
    }
}

fn admission(out: &CoreOutput) -> Option<String> {
    out.admission()
}

#[test]
fn a_firmware_flash_refuses_a_wake() {
    let mut core = linked(SLEEP);
    core.firmware_lock_override = true;
    let answer = core.request_wake();
    assert_eq!(answer.outcome, HeadlessOutcome::FirmwareUpdate);
    assert!(
        answer
            .out
            .events
            .iter()
            .any(|e| matches!(e, Event::FirmwareLockoutHit { .. }))
    );
    assert!(answer.out.commands.is_empty());
}

/// A small deterministic generator, so a failing seed replays.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) % n
    }
    fn pick<T: Copy, const N: usize>(&mut self, of: [T; N]) -> T {
        of[usize::try_from(self.below(N as u64)).unwrap_or(0)]
    }
}

struct Rig {
    core: CremaCore,
    admission: bool,
    now: u64,
    /// Where the machine really is; the core hears of it by `report`.
    machine: u8,
    /// Its last change is not reported yet.
    unreported: bool,
    /// Power writes waiting in the shell's queue.
    queue: VecDeque<(String, u8)>,
    upload: Option<CoreOutput>,
    /// A wake was asked and no Stop, sleep or start came after it.
    asked: bool,
    woke: u32,
    refused: u32,
}

impl Rig {
    fn new(admission: bool) -> Self {
        let mut core = linked(SLEEP);
        core.set_transport_admission(admission);
        core.set_de1_link_id("AA:BB");
        Self {
            core,
            admission,
            now: 1_000,
            machine: SLEEP,
            unreported: false,
            queue: VecDeque::new(),
            upload: None,
            asked: false,
            woke: 0,
            refused: 0,
        }
    }

    fn asleep(&self) -> bool {
        matches!(self.machine, SLEEP | GOING_TO_SLEEP)
    }

    /// Carry out an output of anything but a user's Stop, sleep or start.
    fn carry(&mut self, out: &CoreOutput, trace: &str) {
        let bytes = requested(out);
        if bytes.is_empty() {
            return;
        }
        if let Some(token) = admission(out) {
            self.queue.push_back((token, bytes[0]));
            return;
        }
        // A held steam going out brings its own Idle: a start, not a wake.
        if bytes == [IDLE] && !stops(out) {
            assert!(
                !self.admission,
                "every wake is admitted at its write: {trace}"
            );
            self.wrote_wake(trace);
        }
    }

    fn wrote_wake(&mut self, trace: &str) {
        assert!(
            self.asleep(),
            "a wake to a DE1 in {}: {trace}",
            self.machine
        );
        assert!(self.asked, "a wake dropped before its write: {trace}");
        self.woke += 1;
    }

    fn deliver(&mut self, trace: &str) {
        let Some((token, byte)) = self.queue.pop_front() else {
            return;
        };
        if self
            .core
            .accept_request(&token, ms(self.now), Some(self.machine), false)
        {
            if byte == IDLE {
                self.wrote_wake(trace);
            }
        } else {
            self.refused += 1;
        }
    }

    fn report(&mut self, trace: &str) {
        self.unreported = false;
        let out = report(&mut self.core, self.machine, self.now);
        self.carry(&out, trace);
    }

    /// Move the machine by hand (its button, its group head).
    fn moved(&mut self, state: u8, lag: bool, trace: &str) {
        self.machine = state;
        self.unreported = true;
        // With no admission the core's report is all there is to go by.
        if !(lag && self.admission) {
            self.report(trace);
        }
    }

    fn step(&mut self, rng: &mut Rng, trace: &str) {
        self.now += rng.below(700);
        match rng.below(16) {
            0..=3 => {
                let how = rng.pick(ASKS);
                // The scale's button sleeps a DE1 the core sees awake.
                if matches!(how, Ask::Scale) && !self.core.de1_asleep() {
                    return;
                }
                let starting = self.core.shot_starting();
                // A held start; a held Sleep yields to a wake.
                let held = self.core.request_held()
                    && self
                        .core
                        .power_intent()
                        .is_none_or(|i| i.action == PowerAction::Wake);
                self.now += 600;
                let out = ask(&mut self.core, how, self.now);
                self.asked = true;
                assert!(!stops(&out), "a wake sent Stop: {trace}");
                assert_eq!(self.core.shot_starting(), starting, "{trace}");
                assert!(self.core.request_held() || !held, "a start lost: {trace}");
                self.carry(&out, trace);
            }
            4 => {
                let state = rng.pick([SLEEP, IDLE, ESPRESSO, STEAM]);
                self.moved(state, rng.below(2) == 0, trace);
            }
            5 => self.moved(SLEEP, false, trace),
            6 if self.unreported => self.report(trace),
            7 if self.upload.is_none() => {
                let out = upload(&mut self.core, self.now);
                self.upload = Some(out);
            }
            8 => {
                if let Some(up) = self.upload.take() {
                    for out in complete(&mut self.core, &up, self.now) {
                        self.carry(&out, trace);
                    }
                }
            }
            9 => {
                let state =
                    rng.pick([MachineState::Idle, MachineState::Sleep, MachineState::Steam]);
                // To a sleeping DE1 a Stop or a start carries a wake of its own.
                self.asked = state != MachineState::Sleep && self.core.de1_asleep();
                let _ = self.core.request_machine_state(state);
            }
            10 => {
                self.core.de1_link_lost();
                self.queue.clear();
                self.upload = None;
                self.core
                    .idle_sleep(IdleSleepInput::Link { ready: false }, self.now);
                self.now += rng.below(20_000);
                self.core.set_de1_link_id("AA:BB");
                self.core
                    .idle_sleep(IdleSleepInput::Link { ready: true }, self.now);
                self.report(trace);
            }
            11..=13 => self.deliver(trace),
            _ => {
                self.now += 1_000;
                let out = self.core.on_tick(self.now);
                self.carry(&out, trace);
            }
        }
    }
}

#[test]
fn a_wake_never_ends_a_flow() {
    for admission in [false, true] {
        let (mut woke, mut refused) = (0, 0);
        for seed in 1..=400u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut rig = Rig::new(admission);
            for step in 0..120 {
                let trace = format!("admission {admission}, seed {seed}, step {step}");
                rig.step(&mut rng, &trace);
            }
            woke += rig.woke;
            refused += rig.refused;
        }
        assert!(woke > 400, "the model wakes a sleeping DE1: {woke}");
        assert!(
            !admission || refused > 50,
            "and refuses late ones: {refused}"
        );
    }
}
