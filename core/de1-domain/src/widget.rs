//! The Android home-screen widget (#824): what it says, when it is stale,
//! and when the app writes it a new snapshot.
//!
//! The app stores a [`WidgetSnapshot`]; the widget is drawn from the stored
//! one, often with no app running, so everything it shows is "the last
//! snapshot plus its age". [`widget_record`] decides whether a new snapshot
//! is worth storing, [`widget_view`] the words for each size. The shell
//! draws the [`WidgetPanel`]'s fields that aren't empty, in their order, and
//! hands in clock times, which need the device's locale.

use de1_protocol::{MachineState, SubState};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::units::{bar_to_psi, celsius_to_fahrenheit, grams_to_oz, ml_to_fl_oz};
use crate::warmup::{TimeToReadyView, TtrStatus, readout, time_to_ready_copy};
use crate::{brew_ratio, ratio_label};

/// A connected snapshot older than this is stale: its live values hide.
pub const WIDGET_STALE_MS: i64 = 3 * 60_000;
/// A finished shot shows for this long while the machine idles.
pub const WIDGET_LAST_SHOT_MS: i64 = 15 * 60_000;
/// While something runs, the numbers are written at most this often…
const RUN_WRITE_MS: i64 = 1_000;
/// …and at least this often, for a bar that follows the time.
const RUN_REFRESH_MS: i64 = 5_000;
/// Otherwise a connected app writes at least this often: it keeps the
/// snapshot fresh, and moves the temperatures.
const IDLE_REFRESH_MS: i64 = 60_000;
/// Past this age the system's own half-hourly update redraws the label.
const REDRAW_MAX_AGE_MS: i64 = 30 * 60_000;
/// A run's start may wobble this much between two readings of its clock.
const START_JITTER_MS: i64 = 2_000;

/// The last finished shot, as history has it.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetShot {
    pub id: String,
    /// Unix ms.
    #[typeshare(serialized_as = "I64")]
    pub ended_at_ms: i64,
    pub dose_g: Option<f32>,
    pub yield_g: Option<f32>,
    pub duration_s: f32,
    pub peak_bar: Option<f32>,
    pub profile: Option<String>,
    pub bean: Option<String>,
    pub grind: Option<String>,
    /// 1 to 5; none or 0 when not rated yet.
    pub rating: Option<u8>,
}

/// What runs now: a shot, steam, hot water or a flush.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetRun {
    /// Unix ms.
    #[typeshare(serialized_as = "I64")]
    pub started_at_ms: i64,
    /// The scale's weight; none without a scale.
    pub weight_g: Option<f32>,
    pub volume_ml: Option<f32>,
    pub target_g: Option<f32>,
    pub target_ml: Option<f32>,
    pub target_s: Option<f32>,
    pub bar: Option<f32>,
    pub flow: Option<f32>,
}

/// The device's display units, as its settings store them.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetUnits {
    /// `"F"`, else Celsius.
    pub temp: String,
    /// `"oz"`, else grams.
    pub weight: String,
    /// `"psi"`, else bar.
    pub pressure: String,
    /// `"floz"`, else ml.
    pub volume: String,
}

/// All the widget knows of Crema.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetSnapshot {
    /// When the app wrote it, Unix ms.
    #[typeshare(serialized_as = "I64")]
    pub captured_at_ms: i64,
    /// When the DE1 was last connected, Unix ms ([`widget_record`] keeps it).
    #[typeshare(serialized_as = "Option<I64>")]
    pub seen_at_ms: Option<i64>,
    /// The DE1's link is ready, or the hub's on a remote.
    pub connected: bool,
    pub state: Option<MachineState>,
    pub substate: Option<SubState>,
    /// The fault the core surfaces.
    pub machine_error: Option<String>,
    pub firmware_update: bool,
    pub group_c: Option<f32>,
    pub steam_c: Option<f32>,
    pub tank_ml: Option<f32>,
    pub time_to_ready: Option<TimeToReadyView>,
    /// When it should be ready, Unix ms.
    #[typeshare(serialized_as = "Option<I64>")]
    pub ready_at_ms: Option<i64>,
    /// The usual warm-up from the temperature now, seconds.
    pub warmup_s: Option<u32>,
    /// The next shot.
    pub profile: Option<String>,
    pub bean: Option<String>,
    /// Days off roast.
    pub bean_days: Option<i32>,
    pub grind: Option<String>,
    pub dose_g: Option<f32>,
    pub yield_g: Option<f32>,
    pub run: Option<WidgetRun>,
    pub last_shot: Option<WidgetShot>,
    pub units: WidgetUnits,
    /// The app's theme setting: `"light"`, `"dark"`, else the system's.
    pub theme: String,
}

/// The clock times of a snapshot, in the device's locale.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetClock {
    /// The last shot's end: "8:04", "yesterday 8:04".
    pub last_shot: Option<String>,
    /// When it should be ready: "7:42".
    pub ready: Option<String>,
}

/// A colour role.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetTone {
    #[default]
    Normal,
    /// Ready.
    Good,
    /// Heating.
    Warm,
    Warning,
    /// Out of date.
    Muted,
}

/// What a button or a tap does. All of them open Crema.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetAction {
    #[default]
    OpenBrew,
    OpenHistory,
    /// The last shot, to rate it.
    RateShot,
}

/// One button.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetButton {
    pub label: String,
    pub action: WidgetAction,
    /// The filled one.
    pub primary: bool,
}

/// What one size shows, top to bottom. Empty fields aren't drawn.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetPanel {
    /// The small capitals over a readout: "Heating · ready in".
    pub eyebrow: String,
    /// The state word: "Ready".
    pub title: String,
    /// Beside the title at the right: "group 92.0 °C".
    pub corner: String,
    /// The profile, in the serif face.
    pub name: String,
    /// The running clock, from [`WidgetView::started_at_ms`].
    pub timer: bool,
    /// The big readout, and its unit: "~3" "min".
    pub value: String,
    pub unit: String,
    /// The amount in the cup, and what it is against: "31.2" "/ 40.0 g".
    pub amount: String,
    pub amount_unit: String,
    /// Whether [`WidgetView::progress`] shows.
    pub bar: bool,
    pub lines: Vec<String>,
    pub buttons: Vec<WidgetButton>,
}

/// The widget, ready to draw.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetView {
    pub tone: WidgetTone,
    /// The snapshot is too old to show live values from.
    pub stale: bool,
    /// 0 to 1.
    pub progress: Option<f32>,
    /// The running clock's start, Unix ms.
    #[typeshare(serialized_as = "Option<I64>")]
    pub started_at_ms: Option<i64>,
    /// What a tap outside the buttons does.
    pub tap: WidgetAction,
    /// 2×1.
    pub small: WidgetPanel,
    /// 2×2.
    pub medium: WidgetPanel,
    /// 4×2.
    pub large: WidgetPanel,
    /// When to draw it again with no new snapshot, Unix ms.
    #[typeshare(serialized_as = "Option<I64>")]
    pub redraw_at_ms: Option<i64>,
}

/// The snapshot to store after `last`, or `None` when `next` shows nothing
/// new yet. Words and states go at once; numbers at the intervals above. A
/// disconnected app has nothing to keep fresh.
#[must_use]
pub fn widget_record(
    last: Option<&WidgetSnapshot>,
    mut next: WidgetSnapshot,
) -> Option<WidgetSnapshot> {
    next.seen_at_ms = if next.connected {
        Some(next.captured_at_ms)
    } else {
        last.and_then(|l| l.seen_at_ms)
    };
    let Some(last) = last else { return Some(next) };
    if let (Some(run), Some(before)) = (&mut next.run, &last.run)
        && last.state == next.state
        && (run.started_at_ms - before.started_at_ms).abs() <= START_JITTER_MS
    {
        run.started_at_ms = before.started_at_ms;
    }
    let age = next.captured_at_ms - last.captured_at_ms;
    let due = headline(last) != headline(&next)
        // The clock was set back.
        || age < 0
        || (next.connected
            && if next.run.is_some() {
                age >= RUN_REFRESH_MS || (age >= RUN_WRITE_MS && last.run != next.run)
            } else {
                age >= IDLE_REFRESH_MS
            });
    due.then_some(next)
}

/// The part of a snapshot whose every change is written at once: all of it
/// but the readings and the time to ready, which counts by its words.
fn headline(s: &WidgetSnapshot) -> (WidgetSnapshot, String) {
    let ttr = s
        .time_to_ready
        .as_ref()
        .map(|v| time_to_ready_copy(v).phone)
        .unwrap_or_default();
    let still = WidgetSnapshot {
        captured_at_ms: 0,
        seen_at_ms: None,
        group_c: None,
        steam_c: None,
        tank_ml: None,
        time_to_ready: None,
        ready_at_ms: None,
        warmup_s: None,
        run: s.run.as_ref().map(|r| WidgetRun {
            started_at_ms: r.started_at_ms,
            target_g: r.target_g,
            target_ml: r.target_ml,
            target_s: r.target_s,
            ..WidgetRun::default()
        }),
        ..s.clone()
    };
    (still, ttr)
}

/// "2 min", "3 h", "2 days"; "under a minute".
fn span(ms: i64) -> String {
    let min = ms.max(0) / 60_000;
    match min {
        0 => "under a minute".to_owned(),
        1..60 => format!("{min} min"),
        60..1_440 => format!("{} h", min / 60),
        1_440..2_880 => "1 day".to_owned(),
        _ => format!("{} days", min / 1_440),
    }
}

fn ago(ms: i64) -> String {
    format!("{} ago", span(ms))
}

fn present(v: Option<f32>) -> Option<f32> {
    v.filter(|v| v.is_finite())
}

impl WidgetUnits {
    fn weight_number(&self, g: f32) -> String {
        if self.weight == "oz" {
            format!("{:.2}", grams_to_oz(g))
        } else {
            format!("{g:.1}")
        }
    }

    fn weight_unit(&self) -> &'static str {
        if self.weight == "oz" { "oz" } else { "g" }
    }

    fn weight(&self, g: f32) -> String {
        format!("{} {}", self.weight_number(g), self.weight_unit())
    }

    fn temp_number(&self, c: f32) -> f32 {
        if self.temp == "F" {
            celsius_to_fahrenheit(c)
        } else {
            c
        }
    }

    fn temp_unit(&self) -> &'static str {
        if self.temp == "F" { "°F" } else { "°C" }
    }

    fn temp(&self, c: f32) -> String {
        format!("{:.1} {}", self.temp_number(c), self.temp_unit())
    }

    /// "74° → 92 °C", or "74 °C" with no target.
    fn heating(&self, from: f32, to: Option<f32>) -> String {
        let from = self.temp_number(from);
        match to {
            Some(to) => format!(
                "{from:.0}° → {:.0} {}",
                self.temp_number(to),
                self.temp_unit()
            ),
            None => format!("{from:.0} {}", self.temp_unit()),
        }
    }

    fn pressure(&self, bar: f32) -> String {
        if self.pressure == "psi" {
            format!("{:.0} psi", bar_to_psi(bar))
        } else {
            format!("{bar:.1} bar")
        }
    }

    fn volume_number(&self, ml: f32) -> String {
        if self.volume == "floz" {
            format!("{:.1}", ml_to_fl_oz(ml))
        } else {
            format!("{ml:.0}")
        }
    }

    fn volume_unit(&self) -> &'static str {
        if self.volume == "floz" { "fl oz" } else { "ml" }
    }

    fn tank(&self, ml: f32) -> String {
        if self.volume == "floz" {
            format!("{:.0} fl oz", ml_to_fl_oz(ml))
        } else {
            format!("{:.1} L", ml / 1_000.0)
        }
    }

    /// "18.0 → 39.6", without its unit; one weight alone when the other is missing.
    fn dose_yield(&self, dose: Option<f32>, yield_g: Option<f32>) -> String {
        match (present(dose), present(yield_g)) {
            (Some(d), Some(y)) => {
                format!("{} → {}", self.weight_number(d), self.weight_number(y))
            }
            (Some(w), None) | (None, Some(w)) => self.weight_number(w),
            (None, None) => String::new(),
        }
    }
}

/// `parts` that say something, joined with " · ".
fn dots<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    parts
        .into_iter()
        .filter(|p| !p.as_ref().trim().is_empty())
        .map(|p| p.as_ref().to_owned())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn lines(all: impl IntoIterator<Item = String>) -> Vec<String> {
    all.into_iter().filter(|l| !l.is_empty()).collect()
}

fn button(label: &str, action: WidgetAction, primary: bool) -> WidgetButton {
    WidgetButton {
        label: label.to_owned(),
        action,
        primary,
    }
}

/// What a running state is called, `None` for a state that isn't one of
/// the four flows.
fn run_word(state: MachineState, substate: Option<SubState>) -> Option<&'static str> {
    Some(match state {
        MachineState::Espresso => match substate {
            Some(SubState::Preinfusion) => "Pre-infusion",
            Some(SubState::Pouring) => "Pouring",
            Some(SubState::Ending) => "Finishing",
            _ => "Shot",
        },
        MachineState::Steam => "Steam",
        MachineState::HotWater => "Hot water",
        MachineState::HotWaterRinse => "Flush",
        _ => return None,
    })
}

/// The machine is heating to brew: the firmware's word, or a warm-up the
/// core is timing (the saver's rule).
fn heating(s: &WidgetSnapshot) -> bool {
    match s.substate {
        Some(SubState::Ready) => false,
        Some(SubState::Heating | SubState::FinalHeating | SubState::Stabilising) => true,
        _ => s.time_to_ready.as_ref().is_some_and(|v| {
            matches!(
                v.status,
                TtrStatus::Learning
                    | TtrStatus::Estimating
                    | TtrStatus::AlmostReady
                    | TtrStatus::NoEstimate
            )
        }),
    }
}

/// What the widget shows at `now_ms`. No snapshot reads as Not connected.
#[must_use]
pub fn widget_view(
    snapshot: Option<&WidgetSnapshot>,
    clock: &WidgetClock,
    now_ms: i64,
) -> WidgetView {
    let none = WidgetSnapshot::default();
    let s = snapshot.unwrap_or(&none);
    let age = now_ms - s.captured_at_ms;
    let live = s.connected || s.firmware_update;
    // One from the future (the clock was set back) has no age to trust.
    let stale = live && !(-60_000..WIDGET_STALE_MS).contains(&age);

    let shot = s.last_shot.as_ref().filter(|shot| {
        s.connected
            && matches!(s.state, Some(MachineState::Idle | MachineState::SchedIdle))
            && s.machine_error.is_none()
            && !s.substate.is_some_and(SubState::is_error)
            && (0..WIDGET_LAST_SHOT_MS).contains(&(now_ms - shot.ended_at_ms))
    });

    let mut view = if s.firmware_update {
        simple("Updating firmware", "don't unplug", WidgetTone::Warm)
    } else if !s.connected {
        not_connected(s, clock, now_ms)
    } else if s.machine_error.is_some()
        || s.state == Some(MachineState::FatalError)
        || s.substate.is_some_and(SubState::is_error)
    {
        let why = s.machine_error.as_deref().unwrap_or_default();
        simple("Machine error", why, WidgetTone::Warning)
    } else if let Some(shot) = shot {
        last_shot(s, shot, now_ms)
    } else {
        match s.state {
            None => simple("Connecting…", "", WidgetTone::Normal),
            Some(MachineState::Sleep | MachineState::GoingToSleep) => asleep(s, clock),
            Some(MachineState::Idle | MachineState::SchedIdle) if heating(s) => warming(s, clock),
            Some(MachineState::Idle | MachineState::SchedIdle) => ready(s),
            Some(MachineState::Descale) => simple("Descaling", "", WidgetTone::Normal),
            Some(MachineState::Clean) => simple("Cleaning", "", WidgetTone::Normal),
            Some(MachineState::Refill) => simple("Refill the tank", "", WidgetTone::Warning),
            Some(state) => match run_word(state, s.substate) {
                Some(word) => running(s, word, now_ms),
                None => simple("Busy", "", WidgetTone::Normal),
            },
        }
    };
    // A finished shot's facts don't age, and its panel says how old it is.
    if stale && shot.is_none() {
        view = out_of_date(s, age);
    }
    view.stale = stale;
    view.redraw_at_ms = redraw_at(s, shot, live && !stale, live, now_ms);
    view
}

/// The next time the words change on their own: the snapshot goes stale,
/// the last shot's 15 min end, or an "N min ago" is a quarter out.
fn redraw_at(
    s: &WidgetSnapshot,
    shot: Option<&WidgetShot>,
    fresh: bool,
    live: bool,
    now_ms: i64,
) -> Option<i64> {
    let label = |since: i64| {
        let age = (now_ms - since).max(0);
        (age < REDRAW_MAX_AGE_MS).then(|| now_ms + (age / 4).max(60_000))
    };
    let stale_at = fresh.then_some(s.captured_at_ms + WIDGET_STALE_MS);
    let aged = if live {
        (!fresh && shot.is_none()).then(|| label(s.captured_at_ms))
    } else {
        s.seen_at_ms.map(label)
    }
    .flatten();
    let shown = shot.map(|shot| shot.ended_at_ms + WIDGET_LAST_SHOT_MS);
    let shot_label = shot.and_then(|shot| label(shot.ended_at_ms));
    [stale_at, aged, shown, shot_label]
        .into_iter()
        .flatten()
        .min()
}

/// A state with one line under it, the same at every size.
fn simple(title: &str, line: &str, tone: WidgetTone) -> WidgetView {
    let panel = WidgetPanel {
        title: title.to_owned(),
        lines: lines([line.to_owned()]),
        ..WidgetPanel::default()
    };
    WidgetView {
        tone,
        small: panel.clone(),
        medium: panel.clone(),
        large: panel,
        ..WidgetView::default()
    }
}

fn not_connected(s: &WidgetSnapshot, clock: &WidgetClock, now_ms: i64) -> WidgetView {
    let title = "Not connected".to_owned();
    let seen = s
        .seen_at_ms
        .map(|at| format!("last seen {}", ago(now_ms - at)))
        .unwrap_or_default();
    let shot = clock
        .last_shot
        .as_ref()
        .filter(|_| s.last_shot.is_some())
        .map(|at| format!("last shot {at}"))
        .unwrap_or_default();
    let buttons = vec![button("Open Crema", WidgetAction::OpenBrew, false)];
    WidgetView {
        small: WidgetPanel {
            title: title.clone(),
            lines: vec!["tap to open".to_owned()],
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            lines: lines([seen.clone()]),
            buttons: buttons.clone(),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            lines: lines([dots([seen, shot])]),
            buttons,
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

/// A stale snapshot: the state it had, how old it is, and nothing live.
fn out_of_date(s: &WidgetSnapshot, age: i64) -> WidgetView {
    let title = if s.firmware_update {
        "Updating firmware"
    } else if s.machine_error.is_some() || s.substate.is_some_and(SubState::is_error) {
        "Machine error"
    } else {
        match s.state {
            None => "Connecting…",
            Some(MachineState::Sleep | MachineState::GoingToSleep) => "Asleep",
            Some(MachineState::Idle | MachineState::SchedIdle) if heating(s) => "Heating",
            Some(MachineState::Idle | MachineState::SchedIdle) => "Ready",
            Some(MachineState::FatalError) => "Machine error",
            Some(state) => run_word(state, s.substate).unwrap_or("Busy"),
        }
    }
    .to_owned();
    let when = if age < 0 {
        "a while ago".to_owned()
    } else {
        ago(age)
    };
    let buttons = vec![button("Refresh", WidgetAction::OpenBrew, false)];
    WidgetView {
        tone: WidgetTone::Muted,
        small: WidgetPanel {
            title: title.clone(),
            lines: vec![when.clone()],
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            lines: vec![format!("as of {when}")],
            buttons: buttons.clone(),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            corner: format!("as of {when}"),
            lines: vec!["Crema isn't running, so this can be out of date.".to_owned()],
            buttons,
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

/// "18.0 → 39.6 g · 31 s" for a finished shot.
fn shot_line(u: &WidgetUnits, shot: &WidgetShot) -> String {
    let weights = u.dose_yield(shot.dose_g, shot.yield_g);
    let weights = if weights.is_empty() {
        weights
    } else {
        format!("{weights} {}", u.weight_unit())
    };
    dots([weights, format!("{:.0} s", shot.duration_s)])
}

fn asleep(s: &WidgetSnapshot, clock: &WidgetClock) -> WidgetView {
    let u = &s.units;
    let title = "Asleep".to_owned();
    let group = present(s.group_c);
    let at = clock.last_shot.as_deref().filter(|_| s.last_shot.is_some());
    let warmup = s
        .warmup_s
        .map(|secs| format!("Warm-up usually takes {}", readout(secs).text()))
        .unwrap_or_default();
    let last = match (at, &s.last_shot) {
        (Some(at), Some(shot)) => dots([format!("Last shot {at}"), shot_line(u, shot)]),
        _ => String::new(),
    };
    WidgetView {
        small: WidgetPanel {
            title: title.clone(),
            lines: lines([group.map(|c| u.heating(c, None)).unwrap_or_default()]),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            lines: lines([at.map(|at| format!("last shot {at}")).unwrap_or_default()]),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            corner: group
                .map(|c| format!("group {}", u.heating(c, None)))
                .unwrap_or_default(),
            lines: lines([warmup, last]),
            buttons: vec![button("Open", WidgetAction::OpenBrew, false)],
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

fn warming(s: &WidgetSnapshot, clock: &WidgetClock) -> WidgetView {
    let u = &s.units;
    let ttr = s.time_to_ready.as_ref();
    let copy = ttr.map(time_to_ready_copy).unwrap_or_default();
    let eyebrow = if copy.eyebrow.is_empty() {
        "Heating".to_owned()
    } else {
        copy.eyebrow
    };
    let (value, unit) = match copy.value.split_once(' ') {
        Some((value, unit)) => (value.to_owned(), unit.to_owned()),
        None => (copy.value, String::new()),
    };
    // With no estimate the state is the headline.
    let (eyebrow, title) = if value.is_empty() {
        (String::new(), eyebrow)
    } else {
        (eyebrow, String::new())
    };
    let group = present(s.group_c)
        .or_else(|| ttr.and_then(|v| v.head_c))
        .map(|c| u.heating(c, ttr.and_then(|v| v.target_c)));
    let steam = present(s.steam_c)
        .map(|c| format!("steam {:.0}°", u.temp_number(c)))
        .unwrap_or_default();
    let progress = ttr.and_then(|v| v.progress).map(|p| p.clamp(0.0, 1.0));
    let eta = dots([&value, &unit]).replace(" · ", " ");
    WidgetView {
        tone: WidgetTone::Warm,
        progress,
        small: WidgetPanel {
            title: if eta.is_empty() { title.clone() } else { eta },
            lines: lines([if value.is_empty() {
                group.clone().unwrap_or_default()
            } else {
                "heating".to_owned()
            }]),
            bar: progress.is_some(),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            eyebrow: eyebrow.clone(),
            title: title.clone(),
            value: value.clone(),
            unit: unit.clone(),
            bar: progress.is_some(),
            lines: lines([group.clone().unwrap_or_default()]),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            eyebrow: match clock.ready.as_ref().filter(|_| copy.has_eta) {
                Some(at) => format!("Heating · ready ≈ {at}"),
                None => eyebrow,
            },
            title,
            value,
            unit,
            bar: progress.is_some(),
            lines: lines([dots([
                group.map(|g| format!("group {g}")).unwrap_or_default(),
                steam,
            ])]),
            buttons: vec![button("Open", WidgetAction::OpenBrew, false)],
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

fn ready(s: &WidgetSnapshot) -> WidgetView {
    let u = &s.units;
    let title = "Ready".to_owned();
    let group = present(s.group_c).map(|c| u.temp(c)).unwrap_or_default();
    let recipe = u.dose_yield(s.dose_g, s.yield_g);
    let recipe = if recipe.is_empty() {
        recipe
    } else {
        format!("{recipe} {}", u.weight_unit())
    };
    let bean = s.bean.clone().unwrap_or_default();
    let name = s.profile.clone().unwrap_or_default();
    let day = s
        .bean_days
        .filter(|d| *d >= 0)
        .map(|d| format!("day {d}"))
        .unwrap_or_default();
    let grind = s
        .grind
        .as_deref()
        .filter(|g| !g.trim().is_empty())
        .map(|g| format!("grind {g}"))
        .unwrap_or_default();
    let tank = present(s.tank_ml)
        .map(|ml| format!("tank {}", u.tank(ml)))
        .unwrap_or_default();
    let on_group = if group.is_empty() {
        String::new()
    } else {
        format!("group {group}")
    };
    WidgetView {
        tone: WidgetTone::Good,
        small: WidgetPanel {
            title: title.clone(),
            lines: lines([group.clone()]),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            name: name.clone(),
            lines: lines([bean.clone(), recipe.clone(), group]),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            corner: dots([on_group, tank]),
            name,
            lines: lines([dots([bean, day]), dots([recipe, grind])]),
            buttons: vec![button("Open Brew", WidgetAction::OpenBrew, true)],
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

fn running(s: &WidgetSnapshot, word: &str, now_ms: i64) -> WidgetView {
    let u = &s.units;
    let none = WidgetRun::default();
    let run = s.run.as_ref().unwrap_or(&none);
    let shot = s.state == Some(MachineState::Espresso);
    let against =
        |target: Option<f32>, number: &dyn Fn(f32) -> String, unit: &str| match present(target)
            .filter(|t| *t > 0.0)
        {
            Some(t) => format!("/ {} {unit}", number(t)),
            None => unit.to_owned(),
        };
    let filled = |now: f32, target: Option<f32>| {
        present(target)
            .filter(|t| *t > 0.0)
            .map(|t| (now / t).clamp(0.0, 1.0))
    };
    let weight = present(run.weight_g).filter(|_| shot);
    // The scale's weight, else the water's volume, else the time.
    let (amount, amount_unit, progress) = if let Some(g) = weight {
        (
            u.weight_number(g),
            against(run.target_g, &|g| u.weight_number(g), u.weight_unit()),
            filled(g, run.target_g),
        )
    } else if let Some(ml) = present(run.volume_ml) {
        (
            u.volume_number(ml),
            against(run.target_ml, &|ml| u.volume_number(ml), u.volume_unit()),
            filled(ml, run.target_ml),
        )
    } else {
        let limit = present(run.target_s).filter(|t| *t > 0.0);
        #[allow(clippy::cast_precision_loss)] // a run's own length
        let elapsed = (now_ms - run.started_at_ms).max(0) as f32 / 1_000.0;
        (
            String::new(),
            limit.map(|t| format!("/ {t:.0} s")).unwrap_or_default(),
            limit.map(|t| (elapsed / t).clamp(0.0, 1.0)),
        )
    };
    let small_unit = if weight.is_some() {
        u.weight_unit()
    } else {
        u.volume_unit()
    };
    let timer = run.started_at_ms > 0;
    let name = s.profile.clone().filter(|_| shot).unwrap_or_default();
    let readings = if shot {
        dots([
            present(run.bar).map(|b| u.pressure(b)).unwrap_or_default(),
            present(run.flow)
                .map(|f| format!("{f:.1} ml/s"))
                .unwrap_or_default(),
            present(s.group_c).map(|c| u.temp(c)).unwrap_or_default(),
        ])
    } else {
        String::new()
    };
    let panel = WidgetPanel {
        eyebrow: word.to_owned(),
        timer,
        amount,
        amount_unit,
        bar: progress.is_some(),
        ..WidgetPanel::default()
    };
    WidgetView {
        progress,
        started_at_ms: timer.then_some(run.started_at_ms),
        small: WidgetPanel {
            bar: false,
            // No room for the target beside an amount.
            amount_unit: if panel.amount.is_empty() {
                panel.amount_unit.clone()
            } else {
                small_unit.to_owned()
            },
            ..panel.clone()
        },
        medium: WidgetPanel {
            lines: lines([name.clone()]),
            ..panel.clone()
        },
        large: WidgetPanel {
            eyebrow: dots([word.to_owned(), name]),
            lines: lines([readings]),
            ..panel
        },
        ..WidgetView::default()
    }
}

fn last_shot(s: &WidgetSnapshot, shot: &WidgetShot, now_ms: i64) -> WidgetView {
    let u = &s.units;
    let since = now_ms - shot.ended_at_ms;
    let time = format!("{:.0} s", shot.duration_s);
    let ratio = match (present(shot.dose_g), present(shot.yield_g)) {
        (Some(d), Some(y)) => brew_ratio(d, y).map(|r| ratio_label(Some(r))),
        _ => None,
    }
    .unwrap_or_default();
    let peak = present(shot.peak_bar)
        .map(|b| format!("peak {}", u.pressure(b)))
        .unwrap_or_default();
    let grind = shot
        .grind
        .as_deref()
        .filter(|g| !g.trim().is_empty())
        .map(|g| format!("grind {g}"))
        .unwrap_or_default();
    let weights = u.dose_yield(shot.dose_g, shot.yield_g);
    // A shot with no weight at all has its time as the readout.
    let (value, unit, facts) = if weights.is_empty() {
        (format!("{:.0}", shot.duration_s), "s", String::new())
    } else {
        (weights, u.weight_unit(), dots([time.clone(), ratio]))
    };
    let eyebrow = format!("Last shot · {}", ago(since));
    let stars = shot
        .rating
        .filter(|r| (1..=5).contains(r))
        .map(|r| "★".repeat(r.into()) + &"☆".repeat((5 - r).into()));
    let rate = |primary| {
        stars
            .is_none()
            .then(|| button("Rate it", WidgetAction::RateShot, primary))
    };
    let rated = stars.clone().unwrap_or_default();
    let what = dots([
        shot.profile.clone().unwrap_or_default(),
        shot.bean.clone().unwrap_or_default(),
        grind,
    ]);
    WidgetView {
        tap: WidgetAction::OpenHistory,
        small: WidgetPanel {
            title: dots([
                present(shot.yield_g)
                    .map(|g| u.weight(g))
                    .unwrap_or_default(),
                time,
            ]),
            lines: vec![format!("last shot · {}", span(since))],
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            eyebrow: eyebrow.clone(),
            value: value.clone(),
            unit: unit.to_owned(),
            lines: lines([facts.clone(), rated.clone()]),
            buttons: rate(false).into_iter().collect(),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            eyebrow,
            value,
            unit: unit.to_owned(),
            lines: lines([dots([facts, peak]), what, rated]),
            buttons: rate(true)
                .into_iter()
                .chain([button("Open History", WidgetAction::OpenHistory, false)])
                .collect(),
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordInput {
    last: Option<WidgetSnapshot>,
    next: WidgetSnapshot,
}

/// JSON bridge for [`widget_record`]: `{last, next}` in, the snapshot to
/// store or `null` out.
///
/// # Errors
/// Invalid input JSON.
pub fn widget_record_json(input_json: &str) -> Result<String, String> {
    let input: RecordInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&widget_record(input.last.as_ref(), input.next))
        .map_err(|e| e.to_string())
}

/// JSON bridge for [`widget_view`]. `snapshot_json` is the stored snapshot;
/// a missing or unreadable one reads as Not connected.
///
/// # Errors
/// Invalid `clock_json`.
pub fn widget_view_json(
    snapshot_json: Option<&str>,
    clock_json: &str,
    now_ms: i64,
) -> Result<String, String> {
    let snapshot = snapshot_json.and_then(|raw| serde_json::from_str::<WidgetSnapshot>(raw).ok());
    let clock: WidgetClock = serde_json::from_str(clock_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&widget_view(snapshot.as_ref(), &clock, now_ms))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warmup::TtrSource;

    const NOW: i64 = 1_700_000_000_000;

    fn idle() -> WidgetSnapshot {
        WidgetSnapshot {
            captured_at_ms: NOW,
            connected: true,
            state: Some(MachineState::Idle),
            substate: Some(SubState::Ready),
            group_c: Some(92.04),
            steam_c: Some(131.0),
            tank_ml: Some(1_100.0),
            profile: Some("Example profile".into()),
            bean: Some("Example bag".into()),
            bean_days: Some(12),
            grind: Some("1.8".into()),
            dose_g: Some(18.0),
            yield_g: Some(40.0),
            ..WidgetSnapshot::default()
        }
    }

    fn shot(ended_at_ms: i64) -> WidgetShot {
        WidgetShot {
            id: "shot:example".into(),
            ended_at_ms,
            dose_g: Some(18.0),
            yield_g: Some(39.6),
            duration_s: 31.2,
            peak_bar: Some(9.1),
            profile: Some("Example profile".into()),
            bean: Some("Example bag".into()),
            grind: Some("1.8".into()),
            rating: None,
        }
    }

    fn warming_up(secs: u32) -> TimeToReadyView {
        TimeToReadyView {
            status: TtrStatus::Estimating,
            secs: Some(secs),
            head_c: Some(74.0),
            target_c: Some(92.0),
            progress: Some(0.62),
            source: Some(TtrSource::Live),
            ..TimeToReadyView::default()
        }
    }

    fn view(s: &WidgetSnapshot, now: i64) -> WidgetView {
        let clock = WidgetClock {
            last_shot: Some("8:04".into()),
            ready: Some("7:42".into()),
        };
        widget_view(Some(s), &clock, now)
    }

    fn labels(p: &WidgetPanel) -> Vec<&str> {
        p.buttons.iter().map(|b| b.label.as_str()).collect()
    }

    #[test]
    fn ready_shows_the_next_shot() {
        let v = view(&idle(), NOW);
        assert_eq!(v.tone, WidgetTone::Good);
        assert_eq!(
            (v.small.title.as_str(), &v.small.lines),
            ("Ready", &vec!["92.0 °C".to_owned()])
        );
        assert_eq!(v.medium.name, "Example profile");
        assert_eq!(v.medium.lines, ["Example bag", "18.0 → 40.0 g", "92.0 °C"]);
        assert_eq!(v.large.corner, "group 92.0 °C · tank 1.1 L");
        assert_eq!(
            v.large.lines,
            ["Example bag · day 12", "18.0 → 40.0 g · grind 1.8"]
        );
        assert_eq!(v.redraw_at_ms, Some(NOW + WIDGET_STALE_MS));
    }

    #[test]
    fn units_follow_the_settings() {
        let mut s = idle();
        s.units = WidgetUnits {
            temp: "F".into(),
            weight: "oz".into(),
            pressure: "psi".into(),
            volume: "floz".into(),
        };
        let v = view(&s, NOW);
        assert_eq!(v.large.corner, "group 197.7 °F · tank 37 fl oz");
        assert_eq!(v.medium.lines[1], "0.63 → 1.41 oz");
    }

    #[test]
    fn heating_shows_the_time_to_ready_and_the_temperatures() {
        let mut s = idle();
        s.substate = Some(SubState::Heating);
        s.group_c = Some(74.0);
        s.time_to_ready = Some(warming_up(185));
        let v = view(&s, NOW);
        assert_eq!(
            (v.small.title.as_str(), v.small.lines[0].as_str()),
            ("~3 min", "heating")
        );
        assert_eq!(
            (v.medium.value.as_str(), v.medium.unit.as_str()),
            ("~3", "min")
        );
        assert_eq!(v.medium.eyebrow, "Heating · ready in");
        assert_eq!(v.medium.lines, ["74° → 92 °C"]);
        assert_eq!(v.large.eyebrow, "Heating · ready ≈ 7:42");
        assert_eq!(v.large.lines, ["group 74° → 92 °C · steam 131°"]);
        assert_eq!(v.progress, Some(0.62));
        // No estimate: the word and the temperatures.
        s.time_to_ready = None;
        let v = view(&s, NOW);
        assert_eq!(
            (v.small.title.as_str(), v.small.lines[0].as_str()),
            ("Heating", "74 °C")
        );
        assert_eq!(
            (v.medium.title.as_str(), v.medium.value.as_str()),
            ("Heating", "")
        );
    }

    #[test]
    fn an_old_snapshot_says_so_and_hides_every_live_value() {
        let mut s = idle();
        assert!(!view(&s, NOW + WIDGET_STALE_MS - 1).stale);
        let v = view(&s, NOW + WIDGET_STALE_MS);
        assert!(v.stale);
        assert_eq!(v.tone, WidgetTone::Muted);
        assert_eq!(
            (v.small.title.as_str(), v.small.lines[0].as_str()),
            ("Ready", "3 min ago")
        );
        assert_eq!(v.medium.lines, ["as of 3 min ago"]);
        assert_eq!(v.large.corner, "as of 3 min ago");
        s.substate = Some(SubState::Heating);
        s.time_to_ready = Some(warming_up(185));
        s.run = Some(WidgetRun::default());
        for state in [
            MachineState::Idle,
            MachineState::Sleep,
            MachineState::Espresso,
        ] {
            s.state = Some(state);
            let v = view(&s, NOW + 14 * 60_000);
            assert_eq!((v.progress, v.started_at_ms), (None, None));
            for p in [&v.small, &v.medium, &v.large] {
                assert!(
                    p.value.is_empty() && p.amount.is_empty() && !p.timer,
                    "{p:?}"
                );
                assert!(!format!("{p:?}").contains('°'), "{p:?}");
            }
        }
        // The clock was set back: the age means nothing.
        let v = view(&s, NOW - 3_600_000);
        assert!(v.stale);
        assert_eq!(v.medium.lines, ["as of a while ago"]);
    }

    #[test]
    fn a_stale_label_is_redrawn_less_and_less() {
        let s = idle();
        let next = |min: i64| {
            let now = NOW + min * 60_000;
            view(&s, now).redraw_at_ms.map(|at| (at - now) / 1_000)
        };
        assert_eq!(next(3), Some(60));
        assert_eq!(next(20), Some(300));
        assert_eq!(next(30), None);
    }

    #[test]
    fn a_shot_shows_for_a_quarter_of_an_hour() {
        let mut s = idle();
        s.last_shot = Some(shot(NOW - 120_000));
        let v = view(&s, NOW);
        assert_eq!(v.tap, WidgetAction::OpenHistory);
        assert_eq!(
            (v.small.title.as_str(), v.small.lines[0].as_str()),
            ("39.6 g · 31 s", "last shot · 2 min")
        );
        assert_eq!(v.medium.eyebrow, "Last shot · 2 min ago");
        assert_eq!(
            (v.medium.value.as_str(), v.medium.unit.as_str()),
            ("18.0 → 39.6", "g")
        );
        assert_eq!(v.medium.lines, ["31 s · 1:2.2"]);
        assert_eq!(
            v.large.lines,
            [
                "31 s · 1:2.2 · peak 9.1 bar",
                "Example profile · Example bag · grind 1.8"
            ]
        );
        assert_eq!(labels(&v.large), ["Rate it", "Open History"]);
        // The app gone, the shot's facts still hold.
        let v = view(&s, NOW + 10 * 60_000);
        assert_eq!(v.medium.eyebrow, "Last shot · 12 min ago");
        // Rated: the stars instead of the button.
        s.last_shot.as_mut().unwrap().rating = Some(4);
        let v = view(&s, NOW);
        assert_eq!(v.medium.lines.last().unwrap(), "★★★★☆");
        assert_eq!(labels(&v.large), ["Open History"]);
        // Then, or once the machine sleeps, the state again.
        s.captured_at_ms = NOW + 13 * 60_000;
        assert_eq!(view(&s, s.captured_at_ms).medium.title, "Ready");
        s.captured_at_ms = NOW;
        s.state = Some(MachineState::Sleep);
        let v = view(&s, NOW);
        assert_eq!(
            (v.medium.title.as_str(), v.medium.lines[0].as_str()),
            ("Asleep", "last shot 8:04")
        );
        assert_eq!(v.large.lines, ["Last shot 8:04 · 18.0 → 39.6 g · 31 s"]);
    }

    #[test]
    fn a_running_shot_counts_by_weight_then_volume_then_time() {
        let mut s = idle();
        s.state = Some(MachineState::Espresso);
        s.substate = Some(SubState::Pouring);
        s.run = Some(WidgetRun {
            started_at_ms: NOW - 24_000,
            weight_g: Some(31.2),
            target_g: Some(40.0),
            volume_ml: Some(50.0),
            bar: Some(8.6),
            flow: Some(2.1),
            ..WidgetRun::default()
        });
        let v = view(&s, NOW);
        assert_eq!(v.started_at_ms, Some(NOW - 24_000));
        assert_eq!(
            (v.medium.amount.as_str(), v.medium.amount_unit.as_str()),
            ("31.2", "/ 40.0 g")
        );
        assert_eq!(v.small.amount_unit, "g", "2×1 has no room for the target");
        assert!((v.progress.unwrap() - 0.78).abs() < 0.001);
        assert_eq!(v.large.eyebrow, "Pouring · Example profile");
        assert_eq!(v.large.lines, ["8.6 bar · 2.1 ml/s · 92.0 °C"]);
        s.run.as_mut().unwrap().weight_g = None;
        let v = view(&s, NOW);
        assert_eq!(
            (v.medium.amount.as_str(), v.medium.amount_unit.as_str()),
            ("50", "ml")
        );
        assert_eq!(v.progress, None);
        s.state = Some(MachineState::Steam);
        s.run = Some(WidgetRun {
            started_at_ms: NOW - 18_000,
            target_s: Some(60.0),
            ..WidgetRun::default()
        });
        let v = view(&s, NOW);
        assert_eq!(
            (v.medium.eyebrow.as_str(), v.medium.amount_unit.as_str()),
            ("Steam", "/ 60 s")
        );
        assert!((v.progress.unwrap() - 0.3).abs() < 0.001);
    }

    #[test]
    fn no_link_never_shows_a_temperature() {
        let v = widget_view(None, &WidgetClock::default(), NOW);
        assert_eq!(
            (v.small.title.as_str(), v.small.lines[0].as_str()),
            ("Not connected", "tap to open")
        );
        assert!(v.medium.lines.is_empty() && v.redraw_at_ms.is_none());
        let mut s = idle();
        s.connected = false;
        s.seen_at_ms = Some(NOW - 2 * 3_600_000);
        s.last_shot = Some(shot(NOW - 60_000));
        let v = view(&s, NOW);
        assert!(!v.stale);
        assert_eq!(v.large.lines, ["last seen 2 h ago · last shot 8:04"]);
        assert!(!format!("{v:?}").contains('°'));
        // Unreadable: the same, never an error.
        let v = widget_view_json(Some("{\"connected\":"), "{}", NOW).unwrap();
        assert!(v.contains("Not connected"), "{v}");
    }

    #[test]
    fn a_fault_and_a_firmware_update_come_first() {
        let mut s = idle();
        s.last_shot = Some(shot(NOW - 60_000));
        s.machine_error = Some("Example fault".into());
        let v = view(&s, NOW);
        assert_eq!(
            (v.medium.title.as_str(), v.medium.lines[0].as_str()),
            ("Machine error", "Example fault")
        );
        s.firmware_update = true;
        s.connected = false;
        let v = view(&s, NOW);
        assert_eq!(
            (v.small.title.as_str(), v.small.lines[0].as_str()),
            ("Updating firmware", "don't unplug")
        );
    }

    #[test]
    fn words_are_written_at_once_and_readings_slowly() {
        let last = widget_record(None, idle()).unwrap();
        assert_eq!(last.seen_at_ms, Some(NOW));
        let at = |ms: i64, edit: &dyn Fn(&mut WidgetSnapshot)| {
            let mut next = idle();
            next.captured_at_ms = NOW + ms;
            edit(&mut next);
            widget_record(Some(&last), next).is_some()
        };
        assert!(!at(200, &|_| ()));
        assert!(!at(59_000, &|s| s.group_c = Some(88.0)));
        assert!(at(60_000, &|_| ()));
        assert!(at(200, &|s| s.state = Some(MachineState::Sleep)));
        assert!(at(200, &|s| s.substate = Some(SubState::Heating)));
        assert!(at(200, &|s| s.last_shot = Some(shot(NOW))));
        assert!(at(200, &|s| s.connected = false));
        assert!(at(200, &|s| s.units.temp = "F".into()));
        assert!(at(-5_000, &|_| ()));
    }

    #[test]
    fn the_estimate_is_written_when_its_words_change() {
        let mut last = idle();
        last.substate = Some(SubState::Heating);
        last.time_to_ready = Some(warming_up(200));
        let next = |secs| {
            let mut s = last.clone();
            s.captured_at_ms += 5_000;
            s.group_c = Some(75.0);
            s.time_to_ready = Some(warming_up(secs));
            widget_record(Some(&last), s).is_some()
        };
        assert!(!next(195));
        assert!(next(140));
        assert!(next(100));
    }

    #[test]
    fn a_run_is_written_once_a_second_at_most() {
        let mut last = idle();
        last.state = Some(MachineState::Espresso);
        last.run = Some(WidgetRun {
            started_at_ms: NOW - 5_000,
            weight_g: Some(1.0),
            ..WidgetRun::default()
        });
        let next = |ms: i64, g: f32| {
            let mut s = last.clone();
            s.captured_at_ms += ms;
            let run = s.run.as_mut().unwrap();
            run.weight_g = Some(g);
            run.started_at_ms += 40;
            widget_record(Some(&last), s)
        };
        assert!(next(900, 2.0).is_none());
        // The clock's start holds still, so its drawing doesn't jump.
        assert_eq!(
            next(1_000, 2.0).unwrap().run.unwrap().started_at_ms,
            NOW - 5_000
        );
        assert!(next(1_000, 1.0).is_none());
        assert!(next(5_000, 1.0).is_some());
    }

    #[test]
    fn a_disconnected_app_writes_once_and_keeps_when_it_last_saw_the_machine() {
        let last = widget_record(None, idle()).unwrap();
        let mut off = idle();
        off.connected = false;
        off.captured_at_ms = NOW + 5_000;
        let off = widget_record(Some(&last), off).unwrap();
        assert_eq!(off.seen_at_ms, Some(NOW));
        let mut later = off.clone();
        later.captured_at_ms = NOW + 3_600_000;
        assert!(widget_record(Some(&off), later).is_none());
    }
}
