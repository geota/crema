//! The dose scale's lines, through real readings and replies. Every weight
//! here is made up.

use crate::bookoo_tare_tests::{serial, settings};
use crate::scale_trust_tests::bookoo;
use crate::{Command, CoreOutput, CremaCore, Event, Source};
use de1_domain::{Container, ContainerShape, UsualScale};

const CUP_G: f32 = 90.0;

/// A dose scale read every 100 ms, with "Tare a dosing cup" on.
struct Bench {
    core: CremaCore,
    t: u64,
    lines: Vec<String>,
    tares: usize,
}

impl Bench {
    fn new() -> Self {
        let mut core = CremaCore::new();
        core.connect_dose_scale("BOOKOO_SC", &[]);
        core.set_containers(vec![Container {
            id: "container:cup".to_owned(),
            name: "Placeholder cup".to_owned(),
            empty_g: CUP_G,
            shape: ContainerShape::DoseCup,
            usual_scale: UsualScale::Any,
            ..Container::default()
        }]);
        core.set_dose_cup_tare_enabled(true);
        let mut bench = Self {
            core,
            t: 0,
            lines: Vec::new(),
            tares: 0,
        };
        bench.shows(0.0, 1_500);
        bench
    }

    fn take(&mut self, out: CoreOutput) {
        for c in &out.commands {
            self.tares += usize::from(matches!(
                c,
                Command::WriteDoseScale { data } if data[..] == de1_scale::bookoo::TARE
            ));
        }
        for e in out.events {
            if let Event::ScaleTrail { line } = e {
                self.lines.push(line);
            }
        }
    }

    /// The scale shows `g` for `ms`.
    fn shows(&mut self, g: f32, ms: u64) {
        for _ in 0..ms / 100 {
            self.t += 100;
            let out = self
                .core
                .on_notification(Source::DoseScaleWeight, &bookoo(g), self.t);
            self.take(out);
        }
    }

    fn says(&mut self, frame: &[u8]) {
        let out = self
            .core
            .on_notification(Source::DoseScaleCommand, frame, self.t);
        self.take(out);
    }

    fn lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }
}

/// An automatic-timer event, with its checksum.
fn timer(event: u8) -> Vec<u8> {
    let mut frame = vec![0_u8; 20];
    frame[..3].copy_from_slice(&[0x03, 0x0d, event]);
    frame[19] = frame[..19].iter().fold(0, |a, b| a ^ b);
    frame
}

/// A Mini in Auto (as recorded on 1.5.1): Crema tares the cup once, and the
/// scale zeroes the beans by itself. The lines tell the two apart.
#[test]
fn a_zero_the_scale_took_itself_reads_unlike_a_tare_from_crema() {
    let mut bench = Bench::new();
    bench.says(&serial(151));
    bench.says(&settings(2));
    bench.says(&settings(2));
    bench.shows(CUP_G, 1_000);
    while bench.tares == 0 {
        bench.shows(CUP_G, 100);
    }
    bench.shows(0.0, 2_000);
    let lines = bench.lines();
    assert_eq!(lines.len(), 4, "{lines:#?}");
    assert_eq!(lines[0], "Dose scale: Mode: Auto");
    assert_eq!(
        lines[1],
        "Dose scale: Recognized the container of 90.0 g empty at 90.0 g"
    );
    assert!(lines[2].starts_with("Dose scale: Tare sent: a dosing cup (scale 90.0 g"));
    assert_eq!(
        lines[3],
        "Dose scale: Tare landed after 100 ms (scale 0.0 g)"
    );

    bench.shows(6.0, 100);
    bench.shows(12.0, 1_500);
    bench.shows(0.0, 1_000);
    assert_eq!(bench.tares, 1);
    let lines = bench.lines();
    assert!(
        lines.last().is_some_and(|l| l.starts_with(
            "Dose scale: Went from a steady 12.0 g to 0.0 g at once with no tare from Crema"
        )),
        "{lines:#?}"
    );

    bench.says(&timer(1));
    assert_eq!(
        bench.lines(),
        ["Dose scale: Its own automatic timer: started"]
    );
}

/// In a mode that leaves the beans alone nothing more is said, but for a
/// cup that comes back.
#[test]
fn beans_that_stay_say_nothing() {
    let mut bench = Bench::new();
    while bench.tares == 0 {
        bench.shows(CUP_G, 100);
    }
    bench.shows(0.0, 2_000);
    bench.lines();
    for g in 1..=18_u8 {
        bench.shows(f32::from(g), 100);
    }
    bench.shows(18.0, 20_000);
    assert_eq!(bench.lines(), [""; 0]);
}

/// A tare by hand, one a busy scale ignores, and a link that goes.
#[test]
fn a_tare_by_hand_that_does_not_land_is_told_of() {
    let mut bench = Bench::new();
    bench.shows(30.0, 2_000);
    bench.lines();
    let out = bench.core.tare_dose_scale();
    bench.take(out);
    bench.shows(30.5, 11_000);
    let lines = bench.lines();
    assert!(
        lines[0].starts_with("Dose scale: Tare sent: by hand"),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Dose scale: Tare not seen landing within 10 s")),
        "{lines:#?}"
    );
}
