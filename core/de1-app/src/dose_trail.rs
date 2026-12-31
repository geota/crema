//! What the diagnostics say of the dose scale: every tare Crema sends it and
//! what became of it (a second [`ScaleTrail`]), a zero that came without one,
//! the scale's own mode and timer, and the containers recognised on it.
//!
//! It only watches, as [`crate::scale_trail`] does. A Bookoo in Auto zeroes
//! whatever stands still on it, beans too: without these lines that can't be
//! told from a second tare of Crema's (owner, 2026-12-30).

use std::time::Duration;

use de1_domain::scale_trust::STALE_AFTER;

use crate::scale_trail::{ScaleTrail, TareReason, grams};
use crate::vessel::VesselSource;
use crate::{CoreOutput, CremaCore, Event};

/// A load at least this heavy, g, whose zero is worth a line.
const LOAD_G: f32 = 1.0;
/// How far the last readings may lie apart, g, for a load that stands.
const STANDS_G: f32 = 0.5;
/// At zero, g.
const ZERO_G: f32 = 0.3;

/// See the module docs.
#[derive(Debug, Clone, Default)]
pub(crate) struct DoseTrail {
    trail: ScaleTrail,
    /// The mode last told of.
    mode: Option<u8>,
}

fn push(lines: impl IntoIterator<Item = String>, events: &mut Vec<Event>) {
    events.extend(lines.into_iter().map(|line| Event::ScaleTrail {
        line: format!("Dose scale: {line}"),
    }));
}

impl DoseTrail {
    /// The line of a standing load that reads 0 from one reading to the next,
    /// with no tare of Crema's under way.
    fn zeroed_itself(&self, g: f32, at: Duration) -> Option<String> {
        if g.abs() > ZERO_G || self.trail.tare_open() {
            return None;
        }
        let (last, from) = self.trail.stood(STANDS_G)?;
        (from.abs() >= LOAD_G && at.saturating_sub(last) <= STALE_AFTER).then(|| {
            format!(
                "Went from a steady {} to {} at once with no tare from Crema \
                 (its own tare or button, or the load changed)",
                grams(from),
                grams(g)
            )
        })
    }

    pub(crate) fn link_lost(&mut self) {
        self.trail.link_lost();
        self.mode = None;
    }
}

impl CremaCore {
    /// A tare went out to the dose scale. A mirror's go nowhere.
    pub(crate) fn dose_trail_tare_sent(&mut self, why: TareReason, events: &mut Vec<Event>) {
        if self.read_only {
            return;
        }
        let Some(scale) = &self.dose_scale.codec else {
            return;
        };
        let (label, last_g) = (scale.log_label(), self.dose_scale.last_reading_g);
        let line = self
            .dose_follow
            .trail
            .trail
            .sent(why, last_g, Some(label), self.clock);
        push([line], events);
    }

    /// The dose scale read `raw_g`; call it before the core acts on it.
    pub(crate) fn dose_trail_reading(&mut self, raw_g: f32, events: &mut Vec<Event>) {
        if self.read_only {
            return;
        }
        let at = self.clock;
        let dose = &mut self.dose_follow.trail;
        let mut lines: Vec<String> = dose.zeroed_itself(raw_g, at).into_iter().collect();
        dose.trail.reading_at_rest(raw_g, at, &mut lines);
        push(lines, events);
    }

    /// A command notification of the dose scale's: its mode, once per change,
    /// and its own timer.
    pub(crate) fn dose_trail_command(&mut self, data: &[u8], events: &mut Vec<Event>) {
        if self.read_only {
            return;
        }
        let Some(scale) = &self.dose_scale.codec else {
            return;
        };
        if let Some(what) = scale.own_timer_event(data) {
            push([format!("Its own automatic timer: {what}")], events);
        }
        if let Some(de1_scale::ScaleConfigUpdate::Settings { active_mode, .. }) =
            scale.parse_command_response(data)
            && self.dose_follow.trail.mode.replace(active_mode) != Some(active_mode)
        {
            let name = scale
                .capabilities()
                .modes
                .iter()
                .find(|m| m.id == active_mode)
                .map_or_else(|| format!("number {active_mode}"), |m| m.name.clone());
            push([format!("Mode: {name}")], events);
        }
    }

    /// The container `seen` names on the dose scale, and why "Tare a dosing
    /// cup" sends nothing for one it recognised.
    pub(crate) fn dose_trail_vessel(
        &self,
        seen: &[Event],
        raw_g: f32,
        tares: bool,
        events: &mut Vec<Event>,
    ) {
        for e in seen {
            let Event::VesselChanged {
                container_id,
                source,
                others,
                ..
            } = e
            else {
                continue;
            };
            let container = container_id
                .as_ref()
                .and_then(|id| self.containers.iter().find(|c| c.id == *id));
            // Not its name, which the user chose.
            let which = container.map_or_else(
                || "a container".to_owned(),
                |c| format!("the container of {} empty", grams(c.empty_g)),
            );
            let line = match source {
                VesselSource::Recognised => {
                    let why = if tares || !self.dose_follow.tare_cup {
                        ""
                    } else if !others.is_empty() {
                        ", not tared: another one fits too"
                    } else if !container.is_some_and(de1_domain::Container::is_for_dosing) {
                        ", not tared: it isn't for dosing"
                    } else if self.run_on_dose_scale() {
                        ", not tared: a recipe is weighing"
                    } else {
                        ", not tared: the scale is at 0"
                    };
                    format!("Recognized {which} at {}{why}", grams(raw_g))
                }
                VesselSource::Returned => format!("Back on: {which}"),
                VesselSource::Unrecognised => format!("No container fits {}", grams(raw_g)),
                VesselSource::Picked | VesselSource::Cleared => continue,
            };
            push([line], events);
        }
    }

    /// The clock moved on, with or without readings.
    pub(crate) fn dose_trail_tick(&mut self, out: &mut CoreOutput) {
        push(
            self.dose_follow.trail.trail.give_up(self.clock),
            &mut out.events,
        );
    }
}

#[cfg(test)]
#[path = "dose_trail_tests.rs"]
mod tests;
