//! The shared machine and bean overlays for the screensaver (#829).
//! The shells supply already-localised clock text and the active bag; nothing
//! here depends on a wall clock, locale, connection, or renderer.

use de1_protocol::{MachineState, SubState};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::{
    BagStock, Bean, MaintenanceReadout, RoastBand, RoastFreshness, TimeToReadyView, TtrStatus,
    bag_stock, brews_remaining_estimate, days_off_roast, refill_soon, roast_freshness,
};

/// Inputs that the saver needs from the shell's machine snapshot. No reading
/// means no claim about the machine's state.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SaverSnapshot {
    /// The shell has a link (or is connecting); no link suppresses stale machine data.
    pub connected: bool,
    pub state: Option<MachineState>,
    pub substate: Option<SubState>,
    /// The core's surfaced fault, even if its state report is incomplete.
    pub machine_error: Option<String>,
    pub wake_with_saver: bool,
    /// A localised wall-clock label for the TTR receipt, e.g. "7:42".
    pub ready_time: Option<String>,
    /// True tank depth and raw firmware refill threshold, as reported together.
    pub tank_depth_mm: Option<f32>,
    pub refill_threshold_mm: Option<f32>,
    pub maintenance: Option<MaintenanceReadout>,
}

/// Machine overlay colour role, not an actual colour.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaverTone {
    Normal,
    Warm,
    Warning,
}

/// One fully written line in the machine overlay.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverLine {
    pub text: String,
    pub tone: SaverTone,
}

impl SaverLine {
    fn new(text: impl Into<String>, tone: SaverTone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

/// State line first; one additional warning at most. Use the same refill
/// and maintenance conditions as the brew page. A fault takes the primary
/// line; a waking machine remains Heating until the firmware says Ready.
#[must_use]
pub fn saver_status_lines(
    snapshot: &SaverSnapshot,
    ttr: Option<&TimeToReadyView>,
) -> Vec<SaverLine> {
    use MachineState::{FatalError, GoingToSleep, Idle, SchedIdle, Sleep};
    use SaverTone::{Normal, Warm, Warning};

    let first = if !snapshot.connected {
        SaverLine::new("Disconnected", Normal)
    } else if snapshot.machine_error.is_some()
        || snapshot.state == Some(FatalError)
        || snapshot.substate.is_some_and(SubState::is_error)
    {
        SaverLine::new("Machine error", Warning)
    } else if snapshot.substate == Some(SubState::PumpZeroing) {
        SaverLine::new("Zeroing the pumps", Warm)
    } else {
        match snapshot.state {
            None => SaverLine::new("Connecting…", Normal),
            Some(Sleep | GoingToSleep) => SaverLine::new(
                if snapshot.wake_with_saver {
                    "Asleep · tap to wake"
                } else {
                    "Asleep"
                },
                Normal,
            ),
            Some(Idle | SchedIdle) => {
                let heating = match snapshot.substate {
                    Some(SubState::Ready) => false,
                    Some(SubState::Heating | SubState::FinalHeating | SubState::Stabilising) => {
                        true
                    }
                    _ => ttr.is_some_and(|view| {
                        matches!(
                            view.status,
                            TtrStatus::Learning
                                | TtrStatus::Estimating
                                | TtrStatus::AlmostReady
                                | TtrStatus::NoEstimate
                        )
                    }),
                };
                if heating {
                    let eta = snapshot
                        .ready_time
                        .as_deref()
                        .filter(|time| !time.trim().is_empty());
                    if let Some(time) = eta.filter(|_| {
                        ttr.is_some_and(|view| {
                            matches!(view.status, TtrStatus::Estimating | TtrStatus::AlmostReady)
                                && view.secs.is_some()
                        })
                    }) {
                        SaverLine::new(format!("Heating · ready about {time}"), Warm)
                    } else {
                        SaverLine::new("Heating", Warm)
                    }
                } else {
                    SaverLine::new("Ready", Normal)
                }
            }
            Some(_) => SaverLine::new("Busy", Normal),
        }
    };

    let second = if snapshot.connected
        && refill_soon(snapshot.tank_depth_mm, snapshot.refill_threshold_mm)
    {
        Some("Water low · refill")
    } else if let Some(readout) = &snapshot.maintenance {
        if !readout.descale_ok {
            Some("Descale due")
        } else if !readout.filter_ok {
            Some("Filter due")
        } else {
            None
        }
    } else {
        None
    };
    let mut lines = vec![first];
    if let Some(text) = second {
        lines.push(SaverLine::new(text, Warning));
    }
    lines
}

/// A freshness role for the shell's existing FreshnessPalette.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaverFreshness {
    Best,
    Ok,
    Bad,
    Frozen,
    Unknown,
}

/// The text of a bean overlay; the stock line is separate so it can be
/// omitted or placed in the same row by the renderer.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverBeanLine {
    pub text: String,
    pub freshness: SaverFreshness,
    pub shots_left: Option<String>,
}

/// The active bag, with its freeze-aware age, current freshness verdict and
/// estimated whole shots left at today's dose. Omit unknown parts; do not
/// substitute an invented dose. No active bag means no overlay.
#[must_use]
pub fn saver_bean_line(
    bag: Option<&Bean>,
    dose: Option<f32>,
    now_unix_ms: i64,
) -> Option<SaverBeanLine> {
    let bag = bag?;
    let days = bag.roasted_on.as_deref().and_then(|date| {
        days_off_roast(
            date,
            bag.frozen_on.as_deref(),
            bag.defrosted_on.as_deref(),
            now_unix_ms,
        )
    });
    let freshness = if bag.frozen_on.is_some() && bag.defrosted_on.is_none() {
        SaverFreshness::Frozen
    } else if let Some(days) = days {
        match roast_freshness(bag.freshness_band().unwrap_or(RoastBand::Medium), days) {
            RoastFreshness::Best => SaverFreshness::Best,
            RoastFreshness::Ok => SaverFreshness::Ok,
            RoastFreshness::Bad => SaverFreshness::Bad,
        }
    } else {
        SaverFreshness::Unknown
    };
    let verdict = match freshness {
        SaverFreshness::Best => Some("in its best window"),
        SaverFreshness::Ok => Some("outside its best window"),
        SaverFreshness::Bad => Some("stale"),
        SaverFreshness::Frozen => Some("frozen"),
        SaverFreshness::Unknown => None,
    };
    let mut parts = Vec::with_capacity(3);
    if !bag.name.trim().is_empty() {
        parts.push(bag.name.trim().to_owned());
    } else if let Some(country) = bag
        .origin
        .country
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(country.to_owned());
    }
    if let Some(days) = days {
        parts.push(format!("day {days}"));
    }
    if let Some(verdict) = verdict {
        parts.push(verdict.to_owned());
    }
    let text = parts.join(" · ");
    let shots_left = dose
        .filter(|dose| dose.is_finite() && *dose > 0.0)
        .and_then(|dose| {
            let doses = [dose];
            if bag_stock(bag.remaining, bag.bag_size, &doses) == BagStock::Untracked {
                return None;
            }
            let n = brews_remaining_estimate(bag.remaining, &doses);
            Some(format!(
                "≈ {n} {} left",
                if n == 1 { "shot" } else { "shots" }
            ))
        });
    Some(SaverBeanLine {
        text,
        freshness,
        shots_left,
    })
}

#[derive(Deserialize)]
struct StatusInput {
    snapshot: SaverSnapshot,
    ttr: Option<TimeToReadyView>,
}

/// JSON bridge for `saver_status_lines`.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_status_lines_json(input_json: &str) -> Result<String, String> {
    let input: StatusInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&saver_status_lines(&input.snapshot, input.ttr.as_ref()))
        .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeanInput {
    bag: Option<Bean>,
    dose: Option<f32>,
    now_unix_ms: i64,
}

/// JSON bridge for `saver_bean_line`.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_bean_line_json(input_json: &str) -> Result<String, String> {
    let input: BeanInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&saver_bean_line(
        input.bag.as_ref(),
        input.dose,
        input.now_unix_ms,
    ))
    .map_err(|e| e.to_string())
}
