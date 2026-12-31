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

use crate::recipe::StepKindName;
use crate::recipe_view::RunPhase;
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
/// A Wake may wait this long for its answer: the headless window's connect
/// and answer times. Past it the app that asked is gone.
const WAKING_MAX_MS: i64 = 12 * 60_000;
/// The same for a Sleep.
const SLEEPING_MAX_MS: i64 = 4 * 60_000;
/// No link after this long: the widget says it is still trying.
const CONNECT_SLOW_MS: i64 = 20_000;
/// A Wake or Sleep that failed shows this long, or until the DE1 connects…
const POWER_FAILED_MS: i64 = 15 * 60_000;
/// …and this long over a DE1 that is connected.
const POWER_FAILED_LIVE_MS: i64 = 60_000;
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

/// A step of the recipe on Brew.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WidgetStep {
    /// None for a step of a newer Crema.
    pub kind: Option<StepKindName>,
    pub label: String,
    /// Its main value: "18 → 36 g", "to 162 g".
    pub key: Option<String>,
    /// 1-based, and how many the recipe has.
    pub number: u32,
    pub of: u32,
}

/// The recipe on Brew (#865): armed, in progress, or parked because the DE1
/// slept. Shown only: the widget arms and starts none.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetRecipe {
    pub name: String,
    pub phase: RunPhase,
    /// The current step; the first of an armed one.
    pub step: Option<WidgetStep>,
    /// When its running clock began, Unix ms.
    #[typeshare(serialized_as = "Option<I64>")]
    pub started_at_ms: Option<i64>,
}

impl WidgetRecipe {
    fn live(&self) -> bool {
        matches!(self.phase, RunPhase::Running | RunPhase::Paused)
    }

    /// Its current step, once it is in progress and the step is a hand's.
    fn hand_step(&self) -> Option<&WidgetStep> {
        let step = self.step.as_ref().filter(|_| self.live())?;
        let kind = step.kind?;
        (!matches!(
            kind,
            StepKindName::Shot | StepKindName::Steam | StepKindName::Water
        ))
        .then_some(step)
    }

    /// Its current step, once it is in progress and `state` is that step's flow.
    fn flow_step(&self, state: Option<MachineState>) -> Option<&WidgetStep> {
        let step = self.step.as_ref().filter(|_| self.live())?;
        let flow = match step.kind? {
            StepKindName::Shot => MachineState::Espresso,
            StepKindName::Steam => MachineState::Steam,
            StepKindName::Water => MachineState::HotWater,
            _ => return None,
        };
        (state == Some(flow)).then_some(step)
    }

    /// What a DE1 at rest says of it: "next: Steam · 130 g".
    fn next_line(&self) -> String {
        if self.phase == RunPhase::Parked {
            return "not armed".to_owned();
        }
        self.step
            .as_ref()
            .map(|s| format!("next: {}", s.what()))
            .unwrap_or_default()
    }
}

impl WidgetStep {
    /// "Steam · 130 g".
    fn what(&self) -> String {
        dots([self.label.as_str(), self.key.as_deref().unwrap_or_default()])
    }

    /// "step 2 of 3"; nothing for a recipe of one step.
    fn place(&self) -> String {
        if self.of > 1 {
            format!("step {} of {}", self.number, self.of)
        } else {
            String::new()
        }
    }
}

/// How the Wake or Sleep asked last stands.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetPowerStatus {
    /// Asked, and not answered yet.
    Waking,
    Sleeping,
    /// No link to the DE1 in time.
    WakeUnreachable,
    SleepUnreachable,
    /// It didn't happen; [`WidgetPower::why`] says more.
    NotWoken,
    NotAsleep,
    /// A Sleep went out, and the DE1 never said it sleeps.
    SleepUnconfirmed,
    /// A Sleep found the DE1 doing something.
    Busy,
}

/// A Wake or Sleep with no app open: the headless window's, by its own word.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetPower {
    pub status: WidgetPowerStatus,
    /// When it was asked, or failed. Unix ms.
    #[typeshare(serialized_as = "I64")]
    pub at_ms: i64,
    #[serde(default)]
    pub why: String,
}

impl WidgetPower {
    fn pending(&self) -> bool {
        matches!(
            self.status,
            WidgetPowerStatus::Waking | WidgetPowerStatus::Sleeping
        )
    }

    /// How long it shows over `s`, or `None` when `s` has outrun it.
    fn shows_for(&self, s: &WidgetSnapshot) -> Option<i64> {
        let asleep = matches!(
            s.state,
            Some(MachineState::Sleep | MachineState::GoingToSleep)
        );
        match self.status {
            WidgetPowerStatus::Waking => {
                (!s.connected || s.state.is_none() || asleep).then_some(WAKING_MAX_MS)
            }
            WidgetPowerStatus::Sleeping => (!s.connected || !asleep).then_some(SLEEPING_MAX_MS),
            _ if s.connected => Some(POWER_FAILED_LIVE_MS),
            _ => Some(POWER_FAILED_MS),
        }
    }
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
    /// This device wakes and sleeps the DE1 with no app open: one is paired,
    /// and no hub drives it.
    pub can_power: bool,
    pub power: Option<WidgetPower>,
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
    pub recipe: Option<WidgetRecipe>,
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

/// What a button or a tap does. Wake and Sleep happen in place; the others
/// open Crema.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetAction {
    #[default]
    OpenBrew,
    OpenHistory,
    /// The last shot, to rate it.
    RateShot,
    /// Only ever wakes the DE1.
    Wake,
    /// Only ever puts it to sleep.
    Sleep,
}

/// One button.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetButton {
    pub label: String,
    /// What a screen reader says, when the label isn't enough.
    pub description: String,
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
    // A failure outlives the session that had it, until the DE1 connects or
    // does something else. Its time while connected runs out for good.
    let kept_ms = if last.connected {
        POWER_FAILED_LIVE_MS
    } else {
        POWER_FAILED_MS
    };
    if next.power.is_none() && !(next.connected && (!last.connected || last.state != next.state)) {
        next.power = last
            .power
            .clone()
            .filter(|p| !p.pending() && (0..kept_ms).contains(&(next.captured_at_ms - p.at_ms)));
    }
    if let (Some(run), Some(before)) = (&mut next.run, &last.run)
        && last.state == next.state
        && (run.started_at_ms - before.started_at_ms).abs() <= START_JITTER_MS
    {
        run.started_at_ms = before.started_at_ms;
    }
    if let (Some(recipe), Some(before)) = (&mut next.recipe, &last.recipe)
        && let (Some(at), Some(was)) = (recipe.started_at_ms, before.started_at_ms)
        && (at - was).abs() <= START_JITTER_MS
    {
        recipe.started_at_ms = Some(was);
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
        .map(|v| time_to_ready_copy(v).foot)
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

/// "2 h ago".
pub(crate) fn ago(ms: i64) -> String {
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
        description: match action {
            WidgetAction::Wake => "Wake the DE1",
            WidgetAction::Sleep => "Put the DE1 to sleep",
            _ => "",
        }
        .to_owned(),
        action,
        primary,
    }
}

/// Wake, when this device may.
fn wake(s: &WidgetSnapshot) -> Option<WidgetButton> {
    s.can_power
        .then(|| button("Wake", WidgetAction::Wake, true))
}

/// Sleep, when this device may.
fn sleep(s: &WidgetSnapshot) -> Option<WidgetButton> {
    s.can_power
        .then(|| button("Sleep", WidgetAction::Sleep, false))
}

/// `first`, if there is one, then `rest`.
fn buttons(first: Option<WidgetButton>, rest: WidgetButton) -> Vec<WidgetButton> {
    first.into_iter().chain([rest]).collect()
}

/// `only`, else `other`: where there is room for one.
fn one_button(only: Option<WidgetButton>, other: WidgetButton) -> Vec<WidgetButton> {
    vec![only.unwrap_or(other)]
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

/// A Bengle's pumps are zeroing.
fn zeroing(s: &WidgetSnapshot) -> bool {
    s.substate == Some(SubState::PumpZeroing)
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

    let power = s.power.as_ref().filter(|p| {
        !s.firmware_update
            && p.shows_for(s)
                .is_some_and(|ms| (0..ms).contains(&(now_ms - p.at_ms)))
    });
    let shot = s.last_shot.as_ref().filter(|shot| {
        s.connected
            && power.is_none()
            && matches!(s.state, Some(MachineState::Idle | MachineState::SchedIdle))
            && s.machine_error.is_none()
            // A recipe in progress says what is next instead.
            && !s.recipe.as_ref().is_some_and(WidgetRecipe::live)
            && !s.substate.is_some_and(SubState::is_error)
            && !zeroing(s)
            && (0..WIDGET_LAST_SHOT_MS).contains(&(now_ms - shot.ended_at_ms))
    });

    let mut view = if s.firmware_update {
        simple("Updating firmware", "don't unplug", WidgetTone::Warm)
    } else if let Some(power) = power {
        powering(s, power, now_ms)
    } else if !s.connected {
        not_connected(s, clock, now_ms)
    } else if s.machine_error.is_some()
        || s.state == Some(MachineState::FatalError)
        || s.substate.is_some_and(SubState::is_error)
    {
        let why = s.machine_error.as_deref().unwrap_or_default();
        simple("Machine error", why, WidgetTone::Warning)
    } else if zeroing(s) {
        simple("Please wait", "zeroing the pumps", WidgetTone::Warm)
    } else if let Some(shot) = shot {
        last_shot(s, shot, now_ms)
    } else if let Some((recipe, step)) = by_hand(s) {
        hand_step(recipe, step)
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
    if stale && shot.is_none() && power.is_none() {
        view = out_of_date(s, age);
    }
    view.stale = stale;
    view.redraw_at_ms = match power {
        Some(p) => {
            let slow = p.at_ms + CONNECT_SLOW_MS;
            let over = p.at_ms + p.shows_for(s).unwrap_or_default();
            Some(if p.pending() && slow > now_ms {
                slow
            } else {
                over
            })
        }
        None => redraw_at(s, shot, live && !stale, live, now_ms),
    };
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

/// A Wake or Sleep on its way, or how it failed.
fn powering(s: &WidgetSnapshot, power: &WidgetPower, now_ms: i64) -> WidgetView {
    let trying = if s.connected {
        "waiting for the DE1"
    } else if now_ms - power.at_ms < CONNECT_SLOW_MS {
        "connecting"
    } else {
        "still trying"
    };
    let far = "out of range or off";
    let why = power.why.as_str();
    let (title, line, again) = match power.status {
        WidgetPowerStatus::Waking => ("Waking…", trying, None),
        WidgetPowerStatus::Sleeping => ("Going to sleep…", trying, None),
        WidgetPowerStatus::WakeUnreachable => ("Couldn't reach the DE1", far, wake(s)),
        WidgetPowerStatus::SleepUnreachable => ("Couldn't reach the DE1", far, sleep(s)),
        WidgetPowerStatus::NotWoken => ("Couldn't wake the DE1", why, wake(s)),
        WidgetPowerStatus::NotAsleep => ("The DE1 didn't sleep", why, sleep(s)),
        WidgetPowerStatus::SleepUnconfirmed => {
            ("Sleep not confirmed", "the DE1 may still be on", sleep(s))
        }
        WidgetPowerStatus::Busy => ("The DE1 is busy", "it wasn't put to sleep", None),
    };
    let mut view = simple(title, line, WidgetTone::Normal);
    if !power.pending() {
        view.tone = WidgetTone::Warning;
        let open = button("Open Crema", WidgetAction::OpenBrew, false);
        view.medium.buttons = one_button(again.clone(), open.clone());
        view.large.buttons = buttons(again, open);
    }
    view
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
    let open = button("Open Crema", WidgetAction::OpenBrew, false);
    WidgetView {
        small: WidgetPanel {
            title: title.clone(),
            lines: if s.can_power {
                Vec::new()
            } else {
                vec!["tap to open".to_owned()]
            },
            buttons: wake(s).into_iter().collect(),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            lines: lines([seen.clone()]),
            buttons: one_button(wake(s), open.clone()),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            lines: lines([dots([seen, shot])]),
            buttons: buttons(wake(s), open),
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
    } else if zeroing(s) {
        "Busy"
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
    let refresh = button("Refresh", WidgetAction::OpenBrew, false);
    // Waking is safe however old the word is; Sleep waits for a fresh one.
    let wake = wake(s).filter(|_| title == "Asleep");
    WidgetView {
        tone: WidgetTone::Muted,
        small: WidgetPanel {
            title: title.clone(),
            lines: vec![when.clone()],
            buttons: wake.clone().into_iter().collect(),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            lines: vec![format!("as of {when}")],
            buttons: one_button(wake.clone(), refresh.clone()),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            corner: format!("as of {when}"),
            lines: vec!["Crema isn't running, so this can be out of date.".to_owned()],
            buttons: buttons(wake, refresh),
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
            buttons: wake(s).into_iter().collect(),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            lines: lines([at.map(|at| format!("last shot {at}")).unwrap_or_default()]),
            buttons: wake(s).into_iter().collect(),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            corner: group
                .map(|c| format!("group {}", u.heating(c, None)))
                .unwrap_or_default(),
            lines: lines([warmup, last]),
            buttons: buttons(wake(s), button("Open", WidgetAction::OpenBrew, false)),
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
    // The widget doesn't count: it moves with the coarse words.
    let coarse = ttr
        .and_then(|v| v.secs)
        .filter(|_| copy.has_eta)
        .map(|secs| readout(secs).text())
        .unwrap_or_default();
    let (value, unit) = match coarse.split_once(' ') {
        Some((value, unit)) => (value.to_owned(), unit.to_owned()),
        None => (coarse, String::new()),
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
            buttons: buttons(sleep(s), button("Open", WidgetAction::OpenBrew, false)),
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
    // A recipe has its own profile and amounts, so its step stands for them.
    let on_brew = s.recipe.as_ref();
    let name = on_brew.map_or(name, |r| r.name.clone());
    let (medium, large) = match on_brew {
        Some(r) => {
            let next = r.next_line();
            (
                [next.clone(), String::new()],
                [next, dots([bean, day, grind])],
            )
        }
        None => (
            [bean.clone(), recipe.clone()],
            [dots([bean, day]), dots([recipe, grind])],
        ),
    };
    WidgetView {
        tone: WidgetTone::Good,
        small: WidgetPanel {
            title: title.clone(),
            lines: lines([group.clone()]),
            buttons: sleep(s).into_iter().collect(),
            ..WidgetPanel::default()
        },
        medium: WidgetPanel {
            title: title.clone(),
            name: name.clone(),
            lines: lines(medium.into_iter().chain([group])),
            ..WidgetPanel::default()
        },
        large: WidgetPanel {
            title,
            corner: dots([on_group, tank]),
            name,
            lines: lines(large),
            buttons: buttons(sleep(s), button("Open Brew", WidgetAction::OpenBrew, true)),
            ..WidgetPanel::default()
        },
        ..WidgetView::default()
    }
}

/// The hand step a recipe in progress is on, while the DE1 rests.
fn by_hand(s: &WidgetSnapshot) -> Option<(&WidgetRecipe, &WidgetStep)> {
    let recipe = s.recipe.as_ref()?;
    matches!(s.state, Some(MachineState::Idle | MachineState::SchedIdle))
        .then(|| recipe.hand_step().map(|step| (recipe, step)))?
}

/// A step done by hand: the recipe's clock, its name and the step.
fn hand_step(recipe: &WidgetRecipe, step: &WidgetStep) -> WidgetView {
    let word = if recipe.phase == RunPhase::Paused {
        "Paused"
    } else {
        "By hand"
    };
    let panel = WidgetPanel {
        eyebrow: dots([word.to_owned(), step.place()]),
        name: recipe.name.clone(),
        timer: recipe.started_at_ms.is_some(),
        lines: lines([step.what()]),
        ..WidgetPanel::default()
    };
    WidgetView {
        started_at_ms: recipe.started_at_ms,
        small: WidgetPanel {
            eyebrow: word.to_owned(),
            name: String::new(),
            ..panel.clone()
        },
        medium: panel.clone(),
        large: WidgetPanel {
            buttons: vec![button("Open Brew", WidgetAction::OpenBrew, true)],
            ..panel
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
    // The recipe whose step this is, else a shot's profile.
    let on_step = s
        .recipe
        .as_ref()
        .and_then(|r| r.flow_step(s.state).map(|step| (r, step)));
    let name = match on_step {
        Some((recipe, _)) => recipe.name.clone(),
        None => s.profile.clone().filter(|_| shot).unwrap_or_default(),
    };
    let step = on_step
        .map(|(_, step)| dots([step.place(), step.key.clone().unwrap_or_default()]))
        .unwrap_or_default();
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
            lines: lines([name.clone(), step.clone()]),
            ..panel.clone()
        },
        large: WidgetPanel {
            eyebrow: dots([word.to_owned(), name]),
            lines: lines([step, readings]),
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

    /// decaid's capture has it with Busy; Idle must not read as ready either.
    #[test]
    fn a_bengle_zeroing_its_pumps_is_not_ready() {
        for state in [MachineState::Busy, MachineState::Idle] {
            let mut s = idle();
            s.state = Some(state);
            s.substate = Some(SubState::PumpZeroing);
            assert_eq!(view(&s, NOW).small.title, "Please wait");
        }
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

    fn on_recipe(phase: RunPhase, kind: StepKindName, number: u32) -> WidgetSnapshot {
        let (label, key) = match kind {
            StepKindName::Steam => ("Steam", "130 g"),
            StepKindName::Pour => ("Pour", "to 162 g"),
            _ => ("Shot", "18 → 36 g"),
        };
        WidgetSnapshot {
            recipe: Some(WidgetRecipe {
                name: "Example drink".into(),
                phase,
                step: Some(WidgetStep {
                    kind: Some(kind),
                    label: label.into(),
                    key: Some(key.into()),
                    number,
                    of: 2,
                }),
                started_at_ms: (phase == RunPhase::Running).then_some(NOW - 57_000),
            }),
            ..idle()
        }
    }

    #[test]
    fn ready_shows_the_recipe_on_brew_and_its_next_step() {
        let s = on_recipe(RunPhase::Armed, StepKindName::Shot, 1);
        let v = view(&s, NOW);
        assert_eq!(v.medium.title, "Ready");
        assert_eq!(v.medium.name, "Example drink");
        assert_eq!(v.medium.lines, ["next: Shot · 18 → 36 g", "92.0 °C"]);
        assert_eq!(
            v.large.lines,
            ["next: Shot · 18 → 36 g", "Example bag · day 12 · grind 1.8"]
        );
        // No button of its own: the widget arms and starts nothing.
        assert_eq!(labels(&v.large), labels(&view(&idle(), NOW).large));
        let parked = on_recipe(RunPhase::Parked, StepKindName::Shot, 1);
        assert_eq!(view(&parked, NOW).medium.lines[0], "not armed");
    }

    #[test]
    fn between_steps_the_next_one_shows_and_not_the_last_shot() {
        let mut s = on_recipe(RunPhase::Running, StepKindName::Steam, 2);
        s.last_shot = Some(shot(NOW - 20_000));
        let v = view(&s, NOW);
        assert_eq!(v.medium.name, "Example drink");
        assert_eq!(v.medium.lines[0], "next: Steam · 130 g");
        assert!(!v.medium.timer);
        // Done, the next cup armed: the shot's quarter of an hour.
        s.recipe.as_mut().unwrap().phase = RunPhase::Armed;
        assert_eq!(view(&s, NOW).tap, WidgetAction::OpenHistory);
    }

    #[test]
    fn a_flow_shows_the_recipes_step_only_when_it_is_that_step() {
        let mut s = on_recipe(RunPhase::Running, StepKindName::Steam, 2);
        s.state = Some(MachineState::Steam);
        let v = view(&s, NOW);
        assert_eq!(v.medium.lines, ["Example drink", "step 2 of 2 · 130 g"]);
        assert_eq!(v.large.eyebrow, "Steam · Example drink");
        // A flush between the steps is none of them.
        s.state = Some(MachineState::HotWaterRinse);
        assert!(view(&s, NOW).medium.lines.is_empty());
        // Nor is a shot over an armed recipe that hasn't taken it.
        let mut armed = on_recipe(RunPhase::Armed, StepKindName::Shot, 1);
        armed.state = Some(MachineState::Espresso);
        assert_eq!(view(&armed, NOW).medium.lines, ["Example profile"]);
    }

    #[test]
    fn a_hand_step_shows_the_recipes_clock() {
        let s = on_recipe(RunPhase::Running, StepKindName::Pour, 1);
        let v = view(&s, NOW);
        assert_eq!(v.medium.eyebrow, "By hand · step 1 of 2");
        assert_eq!(v.medium.name, "Example drink");
        assert_eq!(v.medium.lines, ["Pour · to 162 g"]);
        assert_eq!(
            (v.medium.timer, v.started_at_ms),
            (true, Some(NOW - 57_000))
        );
        assert_eq!(labels(&v.large), ["Open Brew"]);
        let paused = view(&on_recipe(RunPhase::Paused, StepKindName::Pour, 1), NOW);
        assert_eq!(paused.small.eyebrow, "Paused");
        assert!(!paused.medium.timer);
        // Out of date, it says so and stops the clock.
        let old = view(&s, NOW + WIDGET_STALE_MS);
        assert!(old.stale && !old.medium.timer && old.medium.name.is_empty());
        // Its clock may wobble; a new step is written at once.
        let mut next = s.clone();
        next.captured_at_ms += 200;
        next.recipe.as_mut().unwrap().started_at_ms = Some(NOW - 56_900);
        assert!(widget_record(Some(&s), next.clone()).is_none());
        next.recipe.as_mut().unwrap().step.as_mut().unwrap().number = 2;
        assert!(widget_record(Some(&s), next).is_some());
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
        // After Ready the group warms on, a degree at a time (#1486): the
        // widget says Ready, and isn't written for it.
        let warming = |head_c| TimeToReadyView {
            status: TtrStatus::Ready,
            still_warming: Some(true),
            head_c: Some(head_c),
            ..TimeToReadyView::default()
        };
        let mut last = idle();
        last.time_to_ready = Some(warming(78.0));
        let mut s = last.clone();
        s.captured_at_ms += 5_000;
        s.time_to_ready = Some(warming(79.0));
        assert!(widget_record(Some(&last), s).is_none());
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

    fn acts(panel: &WidgetPanel) -> Vec<(&str, WidgetAction)> {
        panel
            .buttons
            .iter()
            .map(|b| (b.label.as_str(), b.action))
            .collect()
    }

    fn asked(status: WidgetPowerStatus, at_ms: i64) -> WidgetPower {
        WidgetPower {
            status,
            at_ms,
            why: String::new(),
        }
    }

    #[test]
    fn wake_and_sleep_show_only_where_this_device_may() {
        let mut s = idle();
        let mut off = WidgetSnapshot {
            connected: false,
            ..idle()
        };
        let powers = |v: &WidgetView| {
            [&v.small, &v.medium, &v.large].map(|p| {
                p.buttons
                    .iter()
                    .any(|b| matches!(b.action, WidgetAction::Wake | WidgetAction::Sleep))
            })
        };
        assert_eq!(powers(&view(&s, NOW)), [false; 3]);
        assert_eq!(powers(&view(&off, NOW)), [false; 3]);
        s.can_power = true;
        off.can_power = true;
        let ready = view(&s, NOW);
        assert_eq!(acts(&ready.small), [("Sleep", WidgetAction::Sleep)]);
        assert_eq!(acts(&ready.medium), vec![]);
        assert_eq!(acts(&ready.large)[0], ("Sleep", WidgetAction::Sleep));
        for v in [view(&off, NOW), {
            s.state = Some(MachineState::Sleep);
            view(&s, NOW)
        }] {
            for panel in [&v.small, &v.medium, &v.large] {
                assert_eq!(acts(panel)[0], ("Wake", WidgetAction::Wake));
            }
        }
        // A stale word may offer Wake, never Sleep.
        assert_eq!(
            acts(&view(&s, NOW + WIDGET_STALE_MS).medium),
            [("Wake", WidgetAction::Wake)]
        );
        s.state = Some(MachineState::Idle);
        assert_eq!(powers(&view(&s, NOW + WIDGET_STALE_MS)), [false; 3]);
        s.firmware_update = true;
        assert_eq!(powers(&view(&s, NOW)), [false; 3]);
        off.firmware_update = true;
        off.power = Some(asked(WidgetPowerStatus::NotWoken, NOW));
        assert_eq!(powers(&view(&off, NOW)), [false; 3]);
    }

    #[test]
    fn a_wake_shows_until_the_de1_answers() {
        let mut s = WidgetSnapshot {
            connected: false,
            can_power: true,
            power: Some(asked(WidgetPowerStatus::Waking, NOW)),
            ..idle()
        };
        let v = view(&s, NOW + 1_000);
        assert_eq!(
            (v.medium.title.as_str(), v.medium.lines[0].as_str()),
            ("Waking…", "connecting")
        );
        assert_eq!(acts(&v.large), vec![]);
        assert_eq!(v.redraw_at_ms, Some(NOW + CONNECT_SLOW_MS));
        let v = view(&s, NOW + CONNECT_SLOW_MS);
        assert_eq!(v.medium.lines, ["still trying"]);
        // The app that asked died: no "Waking…" for good.
        assert_eq!(v.redraw_at_ms, Some(NOW + WAKING_MAX_MS));
        assert_eq!(view(&s, NOW + WAKING_MAX_MS).medium.title, "Not connected");
        s.connected = true;
        s.state = Some(MachineState::Sleep);
        assert_eq!(view(&s, NOW).medium.lines, ["waiting for the DE1"]);
        s.state = Some(MachineState::Idle);
        assert_eq!(view(&s, NOW).medium.title, "Ready");
        s.power = Some(asked(WidgetPowerStatus::Sleeping, NOW));
        assert_eq!(view(&s, NOW).medium.title, "Going to sleep…");
        s.state = Some(MachineState::Sleep);
        assert_eq!(view(&s, NOW).medium.title, "Asleep");
    }

    #[test]
    fn a_failure_outlives_its_session_until_the_de1_connects() {
        let failed = WidgetSnapshot {
            connected: false,
            can_power: true,
            power: Some(asked(WidgetPowerStatus::WakeUnreachable, NOW)),
            ..idle()
        };
        let v = view(&failed, NOW);
        assert_eq!(v.medium.title, "Couldn't reach the DE1");
        assert_eq!(acts(&v.medium), [("Wake", WidgetAction::Wake)]);
        // Each names what its tap does.
        for (status, title, button) in [
            (
                WidgetPowerStatus::SleepUnreachable,
                "Couldn't reach the DE1",
                ("Sleep", WidgetAction::Sleep),
            ),
            (
                WidgetPowerStatus::NotWoken,
                "Couldn't wake the DE1",
                ("Wake", WidgetAction::Wake),
            ),
            (
                WidgetPowerStatus::NotAsleep,
                "The DE1 didn't sleep",
                ("Sleep", WidgetAction::Sleep),
            ),
            (
                WidgetPowerStatus::SleepUnconfirmed,
                "Sleep not confirmed",
                ("Sleep", WidgetAction::Sleep),
            ),
        ] {
            let s = WidgetSnapshot {
                power: Some(asked(status, NOW)),
                ..failed.clone()
            };
            let v = view(&s, NOW);
            assert_eq!(v.medium.title, title);
            assert_eq!(acts(&v.medium), [button], "{title}");
            assert_eq!(acts(&v.large)[0], button, "{title}");
        }
        assert_eq!(
            view(&failed, NOW + POWER_FAILED_MS).medium.title,
            "Not connected"
        );
        let next = WidgetSnapshot {
            captured_at_ms: NOW + 5_000,
            power: None,
            ..failed.clone()
        };
        assert_eq!(widget_record(Some(&failed), next.clone()), None);
        let changed = WidgetSnapshot {
            theme: "dark".into(),
            ..next.clone()
        };
        assert_eq!(
            widget_record(Some(&failed), changed).unwrap().power,
            failed.power
        );
        let linked = WidgetSnapshot {
            connected: true,
            ..next.clone()
        };
        assert_eq!(widget_record(Some(&failed), linked).unwrap().power, None);
        // A wake on its way isn't kept: only the app that asks says so.
        let asking = WidgetSnapshot {
            power: Some(asked(WidgetPowerStatus::Waking, NOW)),
            ..failed
        };
        assert_eq!(widget_record(Some(&asking), next).unwrap().power, None);
    }

    /// Its minute passed while connected: a disconnect doesn't bring it back.
    #[test]
    fn a_failure_that_ran_out_while_connected_is_gone() {
        let failed = WidgetSnapshot {
            can_power: true,
            power: Some(asked(WidgetPowerStatus::NotAsleep, NOW)),
            ..idle()
        };
        for (after_ms, kept) in [
            (POWER_FAILED_LIVE_MS - 1, true),
            (POWER_FAILED_LIVE_MS, false),
        ] {
            let off = WidgetSnapshot {
                captured_at_ms: NOW + after_ms,
                connected: false,
                state: None,
                power: None,
                ..failed.clone()
            };
            let off = widget_record(Some(&failed), off).expect("disconnected");
            assert_eq!(off.power.is_some(), kept, "after {after_ms} ms");
        }
    }

    #[test]
    fn a_refused_sleep_shows_briefly_over_a_running_shot() {
        let mut s = idle();
        s.can_power = true;
        s.state = Some(MachineState::Espresso);
        s.power = Some(asked(WidgetPowerStatus::Busy, NOW));
        assert_eq!(view(&s, NOW).medium.title, "The DE1 is busy");
        assert_ne!(
            view(&s, NOW + POWER_FAILED_LIVE_MS).medium.title,
            "The DE1 is busy"
        );
    }
}
