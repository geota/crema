//! The words flow calibration shows (#674, spec
//! `auto-flow-calibration-v2.md` §9.2–9.6), made in the core so both shells
//! read the same text (the shell-rule ratchet, #652). The view carries them:
//! [`FlowCalCopy`] for the machine and [`FlowCalProfileCopy`] per profile.
//!
//! The core knows neither profile names nor the user's time zone, so a text
//! may hold two placeholders the shells fill: `{name:ID}` (profile `ID`'s
//! name) and `{date:MS}` (a day, unix ms, as the shell's short date).

use de1_domain::flow_cal_control::{
    FlowCalHistoryEntry, FlowCalMode, FlowCalSource, UNUSUALLY_HIGH_MILLI,
};
use de1_domain::flow_calibration::{FlowCalRejection, ShotNote};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::flow_cal_writes::{FlowCalMachine, FlowCalProfileView, FlowCalStatus, FlowCalView};

/// Thousandths as `×1.12` (rounded half up), or `× —` when unknown.
#[must_use]
pub fn times(milli: Option<u32>) -> String {
    milli.filter(|m| *m > 0).map_or_else(|| "× —".to_owned(), x)
}

/// Whole and hundredths of thousandths, rounded half up.
fn two(m: u32) -> (u32, u32) {
    let hundredths = (m + 5) / 10;
    (hundredths / 100, hundredths % 100)
}

/// Thousandths as `×1.12`.
fn x(m: u32) -> String {
    let (whole, frac) = two(m);
    format!("×{whole}.{frac:02}")
}

/// Thousandths as `1.12`.
fn plain(m: u32) -> String {
    let (whole, frac) = two(m);
    format!("{whole}.{frac:02}")
}

/// A change as a signed whole percent: `+12 %`, `−4 %`.
fn percent(from: u32, to: u32) -> String {
    let p = ((f64::from(to) - f64::from(from)) / f64::from(from) * 100.0).round();
    if p >= 0.0 {
        format!("+{p:.0} %")
    } else {
        format!("−{:.0} %", -p)
    }
}

/// A change's size as a whole percent, no sign.
fn percent_size(from: u32, to: u32) -> String {
    let p = ((f64::from(to) - f64::from(from)) / f64::from(from) * 100.0)
        .round()
        .abs();
    format!("{p:.0} %")
}

fn name(id: &str) -> String {
    format!("{{name:{id}}}")
}

fn date(ms: u64) -> String {
    format!("{{date:{ms}}}")
}

/// §9.5: the full reason a shot or profile couldn't be measured.
#[must_use]
pub fn rejection(reason: FlowCalRejection) -> &'static str {
    match reason {
        FlowCalRejection::NoScale => "No scale connected",
        FlowCalRejection::ScaleDisturbed => "Scale was touched or re-zeroed",
        FlowCalRejection::ScaleStale => "Scale stopped reporting",
        FlowCalRejection::CupMoved => "Cup moved before the weight settled",
        FlowCalRejection::NoSteadyWindow => "No steady stretch long enough to measure",
        FlowCalRejection::OffTarget => "Flow held back by the pressure limit",
        FlowCalRejection::MixedFrames => "Measured stretch mixed flow and pressure steps",
        FlowCalRejection::RatioOutsideGuard => "Scale and machine disagreed too much",
        FlowCalRejection::MultiplierUnknown => "Multiplier not confirmed when the shot started",
        FlowCalRejection::NotFullyRecorded => "Shot not fully recorded on this device",
    }
}

/// §9.5: the short form after "Can't learn yet · ".
fn rejection_short(reason: FlowCalRejection) -> String {
    match reason {
        FlowCalRejection::OffTarget => "pressure limit".to_owned(),
        FlowCalRejection::MixedFrames => "mixed steps".to_owned(),
        FlowCalRejection::NoSteadyWindow => "no steady stretch".to_owned(),
        FlowCalRejection::RatioOutsideGuard => "scale disagrees".to_owned(),
        other => rejection(other).to_lowercase(),
    }
}

/// A row's dot (§9.3): `●` copper or green, `○`, `▲` amber.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowCalTone {
    /// `●` copper: something is happening.
    Copper,
    /// `●` green: settled.
    Green,
    /// `○`: nothing to do.
    Plain,
    /// `▲` amber: needs the user.
    Amber,
}

/// The Brew chip (§9.6.2).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalChip {
    /// Wide layouts: `×1.12 auto`.
    pub full: String,
    /// Phone: `×1.12 A`.
    pub compact: String,
    /// Amber (attention).
    pub amber: bool,
    /// The accessible name ("Flow calibration ×1.12, auto · settled. Open.").
    pub description: String,
    /// A tap opens the sheet (at rest; inert during a shot).
    pub tappable: bool,
}

/// One profile's words.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalProfileCopy {
    /// Its row status (§9.3), "Suggests ×1.12 (+12 %)" included.
    pub row: String,
    /// The row's dot.
    pub tone: FlowCalTone,
    /// `●` / `○` / `▲`.
    pub dot: String,
    /// The amber line a high or capped value adds.
    pub flag: Option<String>,
    /// The sheet's state block (learning, can't learn, paused…).
    pub state_block: Option<String>,
    /// Its history, newest first.
    pub history: Vec<String>,
    /// The suggestion card on the shot that completed its batch.
    pub suggestion_card: Option<String>,
    /// "Use fixed ×2.00", while a Fixed value is remembered in Auto.
    pub use_fixed: Option<String>,
    /// The relearn confirm's title and body.
    pub relearn_title: String,
    /// See [`relearn_title`](Self::relearn_title).
    pub relearn_body: String,
    /// The toast after a Fixed value applies.
    pub fixed_toast: Option<String>,
    /// The toast after a relearn.
    pub relearn_toast: String,
    /// The toast for its newest history entry, when Auto made it.
    pub auto_toast: Option<String>,
}

/// The machine's words.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalCopy {
    /// §9.2: the line under the Auto switch.
    pub machine_line: String,
    /// "Your scale suggests changes for 2 profiles."
    pub suggestions_line: Option<String>,
    /// The Brew chip, when shown.
    pub chip: Option<FlowCalChip>,
    /// The sheet's left choice: "Auto" or "Machine default ×1.00".
    pub left_choice: String,
    /// The turn-on confirm's body (§9.6.4).
    pub turn_on_body: String,
    /// The toast after the switch goes off.
    pub switch_off_toast: String,
    /// The outside-change card's text, when one waits.
    pub attention: Option<String>,
    /// Its "Use ×1.12" button, when Crema has a value to put back.
    pub attention_use: Option<String>,
    /// Its "Keep ×2.00" (or "… as machine default") button.
    pub attention_keep: Option<String>,
    /// The "didn't take" card's text, when one waits.
    pub not_applied: Option<String>,
    /// The Brew status card's detail, when the user is needed.
    pub status_card: Option<String>,
    /// Added to a toast while a write waits for an idle machine.
    pub busy_note: String,
    /// The sheet's note during a shot.
    pub in_shot_note: String,
    /// The sheet's footnote.
    pub footnote: String,
}

/// A profile's row text and tone (§9.3).
fn row(p: &FlowCalProfileView) -> (String, FlowCalTone) {
    match &p.status {
        FlowCalStatus::MachineDefault => ("Machine default".into(), FlowCalTone::Plain),
        FlowCalStatus::Suggests { value } => (
            match p.value.filter(|v| *v > 0) {
                Some(from) => format!("Suggests {} ({})", x(*value), percent(from, *value)),
                None => format!("Suggests {}", x(*value)),
            },
            FlowCalTone::Copper,
        ),
        FlowCalStatus::Learning { shots } => (
            format!("Learning · {shots} of 5 shots"),
            FlowCalTone::Copper,
        ),
        FlowCalStatus::Settled => ("Auto · settled".into(), FlowCalTone::Green),
        FlowCalStatus::Changed { old, new, at_ms } => {
            let arrow = if old.is_some_and(|o| *new < o) {
                "↓"
            } else {
                "↑"
            };
            let size = old.map_or_else(|| x(*new), |o| percent_size(o, *new));
            let when = at_ms
                .map(|ms| format!(" on {}", date(ms)))
                .unwrap_or_default();
            (format!("Auto · {arrow} {size}{when}"), FlowCalTone::Copper)
        }
        FlowCalStatus::Applying { to, .. } => (
            format!("Applies {} when the machine is idle", x(*to)),
            FlowCalTone::Copper,
        ),
        FlowCalStatus::Fixed => ("Fixed".into(), FlowCalTone::Plain),
        FlowCalStatus::CantLearn { reason } => (
            format!("Can't learn yet · {}", rejection_short(*reason)),
            FlowCalTone::Plain,
        ),
        FlowCalStatus::PausedNoScale => ("Paused · no scale".into(), FlowCalTone::Plain),
        FlowCalStatus::MeasuringAgain => (
            "Measuring again · profile changed".into(),
            FlowCalTone::Plain,
        ),
        FlowCalStatus::NotApplied { .. } => (
            "Didn't take: the machine kept its value".into(),
            FlowCalTone::Amber,
        ),
        FlowCalStatus::Attention { .. } => {
            ("Check: changed outside Crema".into(), FlowCalTone::Amber)
        }
        FlowCalStatus::Unavailable => (
            "Not calibrated (cleaning or calibration profile)".into(),
            FlowCalTone::Plain,
        ),
    }
}

fn dot(tone: FlowCalTone) -> &'static str {
    match tone {
        FlowCalTone::Amber => "▲",
        FlowCalTone::Plain => "○",
        FlowCalTone::Copper | FlowCalTone::Green => "●",
    }
}

/// A history entry: "{date} · Auto ×1.06 → ×1.12 (5 shots)".
fn history_line(e: &FlowCalHistoryEntry) -> String {
    let what = match e.source {
        FlowCalSource::Auto => "Auto",
        FlowCalSource::Fixed => "Fixed",
        FlowCalSource::Undo => "Undo",
        FlowCalSource::Relearn => "Relearn",
        FlowCalSource::Adopted => "Adopted from the machine",
        FlowCalSource::Kept => "Kept the machine’s value",
        FlowCalSource::Default => "Machine default",
    };
    let when = e
        .at_ms
        .map(|ms| format!("{} · ", date(ms)))
        .unwrap_or_default();
    let from = e.old.map_or_else(|| "none".to_owned(), x);
    let to = e.new.map_or_else(|| "none".to_owned(), x);
    let shots = if e.shots > 0 {
        format!(" ({} shots)", e.shots)
    } else {
        String::new()
    };
    format!("{when}{what} {from} → {to}{shots}")
}

fn cant_learn_help(reason: FlowCalRejection) -> String {
    if reason == FlowCalRejection::NoSteadyWindow {
        return "This profile changes too often to measure. Set a fixed value if you know the right one."
            .into();
    }
    let lead = format!(
        "The last 5 shots couldn't be measured: {}.",
        rejection(reason).to_lowercase()
    );
    if reason == FlowCalRejection::OffTarget {
        format!(
            "{lead} This is common on profiles that limit pressure. Set a fixed value if you know the right one."
        )
    } else {
        format!("{lead} Set a fixed value if you know the right one.")
    }
}

fn state_block(p: &FlowCalProfileView, view: &FlowCalView) -> Option<String> {
    match &p.status {
        FlowCalStatus::Learning { shots } => Some(format!(
            "{shots} of 5 shots measured. After 5 shots Crema sets this profile's own value."
        )),
        FlowCalStatus::CantLearn { reason } => Some(cant_learn_help(*reason)),
        FlowCalStatus::PausedNoScale => {
            Some("Paused: no scale connected. Learned value stays in use.".into())
        }
        FlowCalStatus::MeasuringAgain => Some(
            "Measuring again: the profile's steps changed. The value stays in use.".into(),
        ),
        _ if p.mode == FlowCalMode::Default && !view.switch_on => Some(
            "Turn on Auto flow calibration in Settings to learn this profile's value from your scale, or set a fixed value."
                .into(),
        ),
        _ => None,
    }
}

/// One profile's words in `view`.
#[must_use]
pub fn profile_copy(p: &FlowCalProfileView, view: &FlowCalView) -> FlowCalProfileCopy {
    let (row_text, tone) = row(p);
    let id = &p.profile_id;
    let flag = if p.above_cap {
        Some(format!("Machine limit {}", x(view.cap)))
    } else if p.value.is_some_and(|v| v > UNUSUALLY_HIGH_MILLI) {
        Some("Unusually high, check your scale".into())
    } else {
        None
    };
    let suggestion_card = p
        .card_shot_id
        .as_ref()
        .and(p.suggestion.zip(p.value.filter(|v| *v > 0)))
        .map(|(s, v)| {
            format!(
                "Your scale measured {} {} water than the machine reported (5 shots). Suggested {}.",
                percent_size(v, s),
                if s >= v { "more" } else { "less" },
                x(s)
            )
        });
    let auto_toast = p
        .history
        .last()
        .filter(|e| e.source == FlowCalSource::Auto)
        .and_then(|e| {
            Some(format!(
                "{} flow calibration {} → {}",
                name(id),
                times(e.old),
                x(e.new?)
            ))
        });
    FlowCalProfileCopy {
        row: row_text,
        tone,
        dot: dot(tone).into(),
        flag,
        state_block: state_block(p, view),
        history: p.history.iter().rev().map(history_line).collect(),
        suggestion_card,
        use_fixed: p
            .fixed
            .filter(|_| p.mode != FlowCalMode::Fixed)
            .map(|f| format!("Use fixed {}", x(f))),
        relearn_title: format!("Relearn {}?", name(id)),
        relearn_body: format!(
            "Its learned {} is set aside and it starts again from {}. You can undo this.",
            times(p.value),
            times(view.machine_default)
        ),
        fixed_toast: p
            .fixed
            .filter(|_| p.mode == FlowCalMode::Fixed)
            .map(|f| format!("{} fixed at {}", name(id), x(f))),
        relearn_toast: format!("{} will relearn from {}", name(id), times(p.value)),
        auto_toast,
    }
}

fn chip(view: &FlowCalView, active: Option<&FlowCalProfileView>) -> Option<FlowCalChip> {
    if view.machine != FlowCalMachine::Ready {
        return None;
    }
    let p = active?;
    if view.in_shot {
        let v = times(view.shot_multiplier);
        return Some(FlowCalChip {
            full: v.clone(),
            compact: v.clone(),
            amber: false,
            description: format!("Flow calibration {v} for this shot."),
            tappable: false,
        });
    }
    let read = times(view.read_back);
    let state = row(p).0;
    let make = |full: String, compact: String, amber: bool| FlowCalChip {
        description: format!("Flow calibration {full}, {state}. Open."),
        full,
        compact,
        amber,
        tappable: true,
    };
    Some(match &p.status {
        FlowCalStatus::MachineDefault | FlowCalStatus::Unavailable => return None,
        FlowCalStatus::Suggests { .. } => {
            make(format!("{read} · suggestion"), format!("{read} •"), false)
        }
        FlowCalStatus::Learning { shots } => make(
            format!("{read} · {shots}/5"),
            format!("{read} {shots}/5"),
            false,
        ),
        FlowCalStatus::Applying { to, .. } => {
            let to = plain(*to);
            make(format!("{read} → {to}"), format!("{read} → {to}"), false)
        }
        FlowCalStatus::Attention { .. } | FlowCalStatus::NotApplied { .. } => {
            make(format!("▲ {read} check"), format!("▲ {read}"), true)
        }
        FlowCalStatus::Fixed => make(format!("{read} fixed"), format!("{read} F"), false),
        _ => make(format!("{read} auto"), format!("{read} A"), false),
    })
}

/// The machine's words for `view`, with a scale connected or not.
#[must_use]
pub fn machine_copy(view: &FlowCalView, scale_connected: bool) -> FlowCalCopy {
    let machine_line = match view.machine {
        FlowCalMachine::Bengle => "Not available for this machine yet.".to_owned(),
        FlowCalMachine::NoSerial => {
            "Crema can't identify this machine, so it won't calibrate it.".to_owned()
        }
        FlowCalMachine::NoLedger => {
            "Flow calibration couldn't load its data, so it changes nothing.".to_owned()
        }
        FlowCalMachine::Remote => "Change on the hub.".to_owned(),
        _ if !view.switch_on => "Adjust each profile's flow from what your scale measures. Needs a Bluetooth scale. Never changes during a shot.".to_owned(),
        _ if scale_connected => {
            "Learning from your scale. Profiles with a fixed value keep it.".to_owned()
        }
        _ => "Connect a scale to keep learning. Learned values stay in use.".to_owned(),
    };
    let suggesting = view
        .profiles
        .iter()
        .filter(|p| p.suggestion.is_some())
        .count();
    let suggestions_line = (!view.switch_on && suggesting > 0).then(|| {
        format!(
            "Your scale suggests changes for {suggesting} profile{}.",
            if suggesting == 1 { "" } else { "s" }
        )
    });
    let active = view
        .active_profile_id
        .as_ref()
        .and_then(|id| view.profiles.iter().find(|p| &p.profile_id == id));
    let ready: Vec<String> = view
        .profiles
        .iter()
        .filter(|p| p.mode == FlowCalMode::Default)
        .filter_map(|p| {
            Some(format!(
                "{}  {} → {}",
                name(&p.profile_id),
                times(p.value),
                x(p.suggestion?)
            ))
        })
        .collect();
    let mut turn_on_body = "Crema will adjust the DE1's flow multiplier between shots, separately for each profile, from what your scale measures. It never changes during a shot. Profiles with a fixed value keep it.".to_owned();
    if !ready.is_empty() {
        turn_on_body.push_str("\n\nReady now (from shots you've already pulled):\n");
        turn_on_body.push_str(&ready.join("\n"));
    }
    if !scale_connected {
        turn_on_body.push_str("\n\nYou'll need a Bluetooth scale connected for Crema to learn.");
    }
    turn_on_body.push_str("\n\nYou can undo each change, or turn it off.");
    let attention = view.attention.as_ref();
    let attention_profile = attention.and_then(|a| {
        a.profile_id
            .as_ref()
            .and_then(|id| view.profiles.iter().find(|p| &p.profile_id == id))
    });
    let who = attention
        .and_then(|a| a.profile_id.as_deref())
        .map_or_else(|| "Crema".to_owned(), name);
    FlowCalCopy {
        machine_line,
        suggestions_line,
        chip: chip(view, active),
        left_choice: if view.switch_on {
            "Auto".into()
        } else {
            format!("Machine default {}", times(view.machine_default))
        },
        turn_on_body,
        switch_off_toast: format!(
            "Auto flow calibration off. Profiles without a fixed value use {}.",
            times(view.machine_default)
        ),
        attention: attention.map(|a| {
            format!(
                "The DE1 reads {}. {who} expects {}. Another app, a firmware update or a failed write can do this. Crema changes nothing on this machine until you choose.",
                x(a.reads),
                times(a.expects)
            )
        }),
        attention_use: attention.and_then(|a| a.expects).map(|e| format!("Use {}", x(e))),
        attention_keep: attention.map(|a| {
            match attention_profile.map(|p| p.mode) {
                Some(FlowCalMode::Auto | FlowCalMode::Fixed) => format!("Keep {}", x(a.reads)),
                _ => format!("Keep {} as machine default", x(a.reads)),
            }
        }),
        not_applied: view.not_applied.as_ref().map(|n| {
            format!(
                "Crema couldn't get {} onto the machine. It still reads {}.",
                x(n.wanted),
                x(n.reads)
            )
        }),
        status_card: if view.active_profile_id.is_none() || view.machine != FlowCalMachine::Ready {
            None
        } else if view.not_applied.is_some() {
            Some("The value didn't take".into())
        } else if view.attention.is_some() {
            Some("Changed outside Crema".into())
        } else {
            None
        },
        busy_note: "Undo will apply when the machine is idle.".into(),
        in_shot_note: "Can't change during a shot.".into(),
        footnote: "Belongs to this DE1. Not part of the profile.".into(),
    }
}

/// §9.6.6: what the shot line adds after "Flow ×1.06" for a shot of profile
/// `profile_id` (in `mode` now): " auto · Counted toward calibration (3 of
/// 5)", " auto · 5th of 5. Set {name} to ×1.12", " auto · Not counted:
/// ‹reason›", or " fixed".
#[must_use]
pub fn shot_line_suffix(
    note: Option<&ShotNote>,
    mode: Option<FlowCalMode>,
    profile_id: &str,
) -> String {
    match (mode, note) {
        (Some(FlowCalMode::Fixed), _) => " fixed".into(),
        (Some(FlowCalMode::Auto), Some(n)) if !n.counted => n.reason.map_or_else(
            || " auto".into(),
            |r| format!(" auto · Not counted: {}", rejection(r).to_lowercase()),
        ),
        (Some(FlowCalMode::Auto), Some(n)) => match (n.position, n.check) {
            (Some(5), Some(check)) => {
                let v = de1_domain::flow_cal_control::to_milli(check.value);
                if check.change {
                    format!(" auto · 5th of 5. Set {} to {}", name(profile_id), times(v))
                } else {
                    " auto · 5th of 5. No change needed.".into()
                }
            }
            (Some(pos), _) => format!(" auto · Counted toward calibration ({pos} of 5)"),
            (None, _) => " auto".into(),
        },
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use de1_domain::flow_cal_control::FlowCalSlot;
    use de1_domain::flow_calibration::BatchUpdate;

    fn p(status: FlowCalStatus) -> FlowCalProfileView {
        FlowCalProfileView {
            profile_id: "a".into(),
            mode: FlowCalMode::Auto,
            value: Some(1120),
            write: Some(1120),
            status,
            pending_shots: 0,
            suggestion: None,
            card_shot_id: None,
            fixed: None,
            unusually_high: false,
            above_cap: false,
            history: vec![],
            copy: None,
        }
    }

    fn view(profiles: Vec<FlowCalProfileView>) -> FlowCalView {
        FlowCalView {
            machine: FlowCalMachine::Ready,
            remote: false,
            switch_on: true,
            managed: true,
            machine_default: Some(1000),
            machine_history: vec![],
            cap: 2000,
            fixed_min: 500,
            fixed_max: 2000,
            default_min: 350,
            read_back: Some(1120),
            applying: None,
            attention: None,
            not_applied: None,
            shot_multiplier: None,
            in_shot: false,
            active_profile_id: Some("a".into()),
            profiles,
            copy: None,
        }
    }

    #[test]
    fn multipliers_read_to_two_places_rounded_half_up() {
        assert_eq!(times(Some(1120)), "×1.12");
        assert_eq!(times(Some(1005)), "×1.01");
        assert_eq!(times(Some(999)), "×1.00");
        assert_eq!(times(Some(2000)), "×2.00");
        assert_eq!(times(None), "× —");
        assert_eq!(times(Some(0)), "× —");
        assert_eq!(percent(1000, 1120), "+12 %");
        assert_eq!(percent(1000, 960), "−4 %");
    }

    #[test]
    fn each_state_has_its_row_text() {
        let cases = [
            (FlowCalStatus::MachineDefault, "Machine default"),
            (
                FlowCalStatus::Learning { shots: 3 },
                "Learning · 3 of 5 shots",
            ),
            (FlowCalStatus::Settled, "Auto · settled"),
            (
                FlowCalStatus::Applying {
                    from: Some(1060),
                    to: 1120,
                },
                "Applies ×1.12 when the machine is idle",
            ),
            (FlowCalStatus::Fixed, "Fixed"),
            (
                FlowCalStatus::CantLearn {
                    reason: FlowCalRejection::OffTarget,
                },
                "Can't learn yet · pressure limit",
            ),
            (FlowCalStatus::PausedNoScale, "Paused · no scale"),
            (
                FlowCalStatus::MeasuringAgain,
                "Measuring again · profile changed",
            ),
            (
                FlowCalStatus::Attention {
                    reads: 2000,
                    expects: Some(1120),
                },
                "Check: changed outside Crema",
            ),
        ];
        for (status, text) in cases {
            assert_eq!(row(&p(status)).0, text);
        }
        assert_eq!(
            row(&p(FlowCalStatus::Changed {
                old: Some(1060),
                new: 1124,
                at_ms: Some(5),
            })),
            ("Auto · ↑ 6 % on {date:5}".into(), FlowCalTone::Copper)
        );
        let mut s = p(FlowCalStatus::Suggests { value: 1120 });
        s.value = Some(1000);
        assert_eq!(row(&s).0, "Suggests ×1.12 (+12 %)");
        assert_eq!(
            rejection_short(FlowCalRejection::NoScale),
            "no scale connected"
        );
    }

    #[test]
    fn the_chip_labels_each_state_from_the_read_back() {
        let cases = [
            (FlowCalStatus::Settled, "×1.12 auto", "×1.12 A", false),
            (FlowCalStatus::Fixed, "×1.12 fixed", "×1.12 F", false),
            (
                FlowCalStatus::Learning { shots: 3 },
                "×1.12 · 3/5",
                "×1.12 3/5",
                false,
            ),
            (
                FlowCalStatus::Suggests { value: 1200 },
                "×1.12 · suggestion",
                "×1.12 •",
                false,
            ),
            (
                FlowCalStatus::Applying {
                    from: Some(1120),
                    to: 1200,
                },
                "×1.12 → 1.20",
                "×1.12 → 1.20",
                false,
            ),
            (
                FlowCalStatus::Attention {
                    reads: 1120,
                    expects: None,
                },
                "▲ ×1.12 check",
                "▲ ×1.12",
                true,
            ),
        ];
        for (status, full, compact, amber) in cases {
            let c = machine_copy(&view(vec![p(status)]), true)
                .chip
                .expect("a chip");
            assert_eq!(
                (c.full.as_str(), c.compact.as_str(), c.amber),
                (full, compact, amber)
            );
            assert!(c.tappable);
        }
        let c = machine_copy(&view(vec![p(FlowCalStatus::Settled)]), true)
            .chip
            .unwrap();
        assert_eq!(
            c.description,
            "Flow calibration ×1.12 auto, Auto · settled. Open."
        );
        assert!(
            machine_copy(&view(vec![p(FlowCalStatus::MachineDefault)]), true)
                .chip
                .is_none()
        );
        let mut shot = view(vec![p(FlowCalStatus::Settled)]);
        shot.in_shot = true;
        shot.shot_multiplier = Some(1060);
        let c = machine_copy(&shot, true).chip.unwrap();
        assert_eq!((c.full.as_str(), c.tappable), ("×1.06", false));
        let mut bengle = view(vec![p(FlowCalStatus::Settled)]);
        bengle.machine = FlowCalMachine::Bengle;
        assert!(machine_copy(&bengle, true).chip.is_none());
    }

    #[test]
    fn machine_lines_follow_the_switch_and_the_scale() {
        let mut v = view(vec![]);
        assert_eq!(
            machine_copy(&v, true).machine_line,
            "Learning from your scale. Profiles with a fixed value keep it."
        );
        assert_eq!(
            machine_copy(&v, false).machine_line,
            "Connect a scale to keep learning. Learned values stay in use."
        );
        v.switch_on = false;
        assert!(
            machine_copy(&v, false)
                .machine_line
                .starts_with("Adjust each profile's flow")
        );
        let mut s = p(FlowCalStatus::Suggests { value: 1120 });
        s.mode = FlowCalMode::Default;
        s.value = Some(1000);
        s.suggestion = Some(1120);
        v.profiles = vec![s];
        let c = machine_copy(&v, false);
        assert_eq!(
            c.suggestions_line.as_deref(),
            Some("Your scale suggests changes for 1 profile.")
        );
        assert!(c.turn_on_body.contains("{name:a}  ×1.00 → ×1.12"));
        assert!(c.turn_on_body.contains("You'll need a Bluetooth scale"));
        assert_eq!(c.left_choice, "Machine default ×1.00");
        v.machine = FlowCalMachine::NoSerial;
        assert_eq!(
            machine_copy(&v, true).machine_line,
            "Crema can't identify this machine, so it won't calibrate it."
        );
    }

    #[test]
    fn attention_and_not_applied_cards() {
        let mut v = view(vec![p(FlowCalStatus::Attention {
            reads: 2000,
            expects: Some(1120),
        })]);
        v.attention = Some(de1_domain::flow_cal_control::FlowCalAttention {
            profile_id: Some("a".into()),
            reads: 2000,
            expects: Some(1120),
        });
        let c = machine_copy(&v, true);
        assert!(
            c.attention
                .unwrap()
                .starts_with("The DE1 reads ×2.00. {name:a} expects ×1.12.")
        );
        assert_eq!(c.attention_use.as_deref(), Some("Use ×1.12"));
        assert_eq!(c.attention_keep.as_deref(), Some("Keep ×2.00"));
        assert_eq!(c.status_card.as_deref(), Some("Changed outside Crema"));
        v.profiles[0].mode = FlowCalMode::Default;
        assert_eq!(
            machine_copy(&v, true).attention_keep.as_deref(),
            Some("Keep ×2.00 as machine default")
        );
        v.not_applied = Some(crate::flow_cal_writes::NotApplied {
            profile_id: Some("a".into()),
            wanted: 1400,
            reads: 1000,
        });
        let c = machine_copy(&v, true);
        assert_eq!(
            c.not_applied.as_deref(),
            Some("Crema couldn't get ×1.40 onto the machine. It still reads ×1.00.")
        );
        assert_eq!(c.status_card.as_deref(), Some("The value didn't take"));
    }

    #[test]
    fn profile_words() {
        let mut a = p(FlowCalStatus::Settled);
        a.history = vec![
            FlowCalHistoryEntry {
                at_ms: Some(7),
                slot: FlowCalSlot::Auto,
                old: Some(1000),
                new: Some(1060),
                source: FlowCalSource::Auto,
                shots: 5,
            },
            FlowCalHistoryEntry {
                at_ms: None,
                slot: FlowCalSlot::Fixed,
                old: None,
                new: Some(2000),
                source: FlowCalSource::Fixed,
                shots: 0,
            },
        ];
        a.fixed = Some(2000);
        a.value = Some(1900);
        let v = view(vec![a.clone()]);
        let c = profile_copy(&a, &v);
        assert_eq!(
            c.history,
            [
                "Fixed none → ×2.00",
                "{date:7} · Auto ×1.00 → ×1.06 (5 shots)"
            ]
        );
        assert_eq!(c.flag.as_deref(), Some("Unusually high, check your scale"));
        assert_eq!(c.use_fixed.as_deref(), Some("Use fixed ×2.00"));
        assert!(c.auto_toast.is_none(), "the newest entry is the user's");
        assert_eq!(c.relearn_title, "Relearn {name:a}?");
        a.history.pop();
        assert_eq!(
            profile_copy(&a, &v).auto_toast.as_deref(),
            Some("{name:a} flow calibration ×1.00 → ×1.06")
        );
        a.above_cap = true;
        assert_eq!(
            profile_copy(&a, &v).flag.as_deref(),
            Some("Machine limit ×2.00")
        );
        let mut f = p(FlowCalStatus::Fixed);
        f.mode = FlowCalMode::Fixed;
        f.fixed = Some(1400);
        assert_eq!(
            profile_copy(&f, &v).fixed_toast.as_deref(),
            Some("{name:a} fixed at ×1.40")
        );
        let mut s = p(FlowCalStatus::MachineDefault);
        s.mode = FlowCalMode::Default;
        s.value = Some(1000);
        s.suggestion = Some(1120);
        s.card_shot_id = Some("s4".into());
        assert_eq!(
            profile_copy(&s, &v).suggestion_card.as_deref(),
            Some(
                "Your scale measured 12 % more water than the machine reported (5 shots). Suggested ×1.12."
            )
        );
        let learning = p(FlowCalStatus::Learning { shots: 3 });
        assert!(
            profile_copy(&learning, &v)
                .state_block
                .unwrap()
                .starts_with("3 of 5 shots measured")
        );
    }

    #[test]
    fn the_shot_line_suffix() {
        let counted = ShotNote {
            counted: true,
            reason: None,
            position: Some(3),
            check: None,
        };
        assert_eq!(
            shot_line_suffix(Some(&counted), Some(FlowCalMode::Auto), "a"),
            " auto · Counted toward calibration (3 of 5)"
        );
        let done = ShotNote {
            counted: true,
            reason: None,
            position: Some(5),
            check: Some(BatchUpdate {
                median: 1.12,
                c: 1.0,
                value: 1.12,
                change: true,
            }),
        };
        assert_eq!(
            shot_line_suffix(Some(&done), Some(FlowCalMode::Auto), "a"),
            " auto · 5th of 5. Set {name:a} to ×1.12"
        );
        let missed = ShotNote {
            counted: false,
            reason: Some(FlowCalRejection::OffTarget),
            position: None,
            check: None,
        };
        assert_eq!(
            shot_line_suffix(Some(&missed), Some(FlowCalMode::Auto), "a"),
            " auto · Not counted: flow held back by the pressure limit"
        );
        assert_eq!(
            shot_line_suffix(None, Some(FlowCalMode::Fixed), "a"),
            " fixed"
        );
        assert_eq!(
            shot_line_suffix(Some(&counted), Some(FlowCalMode::Default), "a"),
            ""
        );
    }
}

/// What the shot line adds for one stored shot (§9.6.6).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalShotLine {
    /// Added after "Flow ×1.06"; may hold `{name:ID}`.
    pub suffix: String,
}
