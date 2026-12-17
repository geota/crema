//! The grinder settings apply queue (grind-by-weight GW2, A16): a bag pick's
//! grinder settings go to the grinder automatically, with an Undo.
//!
//! **What starts an apply.** Only an explicit request:
//! [`grinder_apply`](CremaCore::grinder_apply) with a pick's
//! [`GrinderApplyTarget`] (`BagSelection::grinder_apply`), or
//! [`grinder_apply_undo`](CremaCore::grinder_apply_undo). App start, a
//! reconnect, a reading or a selection restored at boot start nothing: with
//! no request waiting, the queue sends nothing.
//!
//! **When a waiting request goes out.** On the request itself, and at every
//! grinder reading after it (so when the grinder connects, or comes back to
//! idle), once every hold has cleared ([`ApplyHold`], in the order checked):
//! 1. the Off switch is on ([`set_grinder_apply_enabled`](CremaCore::set_grinder_apply_enabled),
//!    off until the shell says otherwise); off drops the request;
//! 2. this core isn't a read-only mirror (the hub applies); a mirror drops
//!    the request;
//! 3. no earlier write is waiting for its reply;
//! 4. a live grinder (not a dead link's last reading) linked to the
//!    target's grinder record;
//! 5. Brew still has the target's bag and grinder selected;
//! 6. a reading arrived after the last reply (the grinder's state and
//!    settings are known after the last change);
//! 7. the one write gate (#687): a grinder connected, no DE1 firmware flash,
//!    and the driver's checks: confirmed firmware, a live session, nothing
//!    in flight, the grinder idle (never while grinding).
//!
//! **What goes out.** [`grinder_settings_writes`] against the reading: only
//! what differs, the preset first, one request at a time, each after the
//! previous one's echoed reply and a fresh reading. Nothing differs: nothing
//! is sent and nothing is said. A part the grinder can't take refuses the
//! whole apply before anything is written.
//!
//! **What stops it.** A new request replaces a waiting one. A selection
//! change (another bag or grinder) or the Off switch drops it. A rejected
//! write, an unanswered one (the link ends, and is never retried) or a drop
//! mid-apply ends it as failed; what was written stays, with its Undo. A
//! request waiting for the grinder to connect survives a drop.
//!
//! **Undo.** The settings the grinder had before the apply, for the parts it
//! wrote, while the grinder still holds what the apply set
//! ([`grinder_settings_undo`]), through the same queue and holds.

use std::collections::VecDeque;

use de1_domain::{
    GrinderApplyTarget, GrinderSettable, GrinderSettingWrite, GrinderSyncSettings, KnownPreset,
    LiveGrinderSettings, MANUAL_PRESET, PresetRef, SettableRange, SettingsRefusal,
    grinder_settings_undo, grinder_settings_writes, grinder_writes_summary,
};
use de1_grinder::{
    GrinderLinkDeadReason, GrinderPreset, GrinderRange, GrinderReading, GrinderWrite,
    GrinderWriteError, GrinderWriteRefused, PresetSlot,
};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::CremaCore;
use crate::event::{CoreOutput, Event};

/// Why a waiting apply doesn't go out now, in the order checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyHold {
    /// Nothing is waiting.
    NothingWaiting,
    /// The Off switch is off.
    Off,
    /// This core is a read-only mirror: the hub applies.
    ReadOnly,
    /// A write waits for its reply.
    InFlight,
    /// No live grinder, or it isn't linked to the target's grinder record.
    NotLinked,
    /// Brew doesn't have the target's bag and grinder selected (yet).
    SelectionDiffers,
    /// No reading since the last reply.
    NoFreshReading,
    /// The one write gate says no.
    Gate(GrinderWriteRefused),
}

/// What an apply's outcome is.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum GrinderApplyStatus {
    /// Writes are needed and on their way (or wait for the grinder to be
    /// idle).
    Pending,
    /// Every write was accepted.
    Applied,
    /// It stopped. What was written before stays.
    Failed {
        /// Why.
        reason: GrinderApplyFailure,
    },
    /// It was dropped (another pick, the selection changed, the Off switch)
    /// or had nothing left to do: clear the chip.
    Dropped,
}

/// Why an apply stopped.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum GrinderApplyFailure {
    /// The settings can't go to this grinder: nothing was written.
    Settings {
        /// Which part, and why.
        refusal: SettingsRefusal,
    },
    /// The grinder rejected a write (`OUT_OF_RANGE`, `INVALID_STATE`,
    /// `GENE_SETTING_KEY_UNSUPPORTED`, …).
    Rejected {
        /// The grinder's reason.
        error: GrinderWriteError,
    },
    /// A write got no reply: the link ended, and the apply isn't retried.
    Unanswered,
    /// The grinder disconnected mid-apply.
    Disconnected,
    /// The driver wouldn't build a write.
    NotSent {
        /// Why, as a person reads it.
        reason: String,
    },
}

/// One apply's state, for Brew's grind chip.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrinderApplyView {
    /// The outcome.
    pub status: GrinderApplyStatus,
    /// What to show, verbatim ("Motto 80 set to 1200 rpm"); empty when
    /// `Dropped`.
    pub message: String,
    /// This is an Undo's run.
    pub undo: bool,
    /// Undo is offered (something was written, and this isn't an Undo).
    pub can_undo: bool,
}

/// The settings a finished apply wrote, for Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Written {
    target: GrinderApplyTarget,
    before: LiveGrinderSettings,
    wrote: Vec<GrinderSettingWrite>,
}

/// The writes of an apply that has started.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    before: LiveGrinderSettings,
    left: VecDeque<GrinderSettingWrite>,
    done: Vec<GrinderSettingWrite>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    target: GrinderApplyTarget,
    undo: bool,
    /// `Pending` was reported.
    announced: bool,
    /// Frozen at the first write.
    plan: Option<Plan>,
}

/// The queue on the grinder slot.
#[derive(Debug, Clone, Default)]
pub(crate) struct ApplyQueue {
    /// The Off switch: off until the shell passes its setting (on by
    /// default, A16), so a shell that never wires it writes nothing.
    enabled: bool,
    job: Option<Job>,
    /// The write sent and not answered yet (it may belong to a job since
    /// replaced: its reply is still waited for).
    in_flight: Option<GrinderSettingWrite>,
    /// The last reply's time: the next step waits for a reading after it.
    replied_at: Option<u64>,
    /// The last apply that wrote something, for Undo.
    last: Option<Written>,
    /// A job was dropped where no output could say so: the next pump does.
    dropped_unsaid: bool,
    /// The grinder's presets from its export this connection.
    pub(crate) presets: Option<Vec<GrinderPreset>>,
}

impl ApplyQueue {
    /// A job ended where no output could say so: the next pump clears the
    /// chip.
    pub(crate) fn note_unsaid(&mut self, unsaid: bool) {
        self.dropped_unsaid |= unsaid;
    }
}

fn to_device(w: &GrinderSettingWrite) -> Option<GrinderWrite> {
    Some(match w {
        GrinderSettingWrite::Preset { index, .. } if *index == MANUAL_PRESET => {
            GrinderWrite::Preset {
                slot: PresetSlot::Manual,
            }
        }
        GrinderSettingWrite::Preset { index, .. } => GrinderWrite::Preset {
            slot: PresetSlot::Slot {
                index: u8::try_from(*index).ok()?,
            },
        },
        GrinderSettingWrite::GrindRpm { rpm } => GrinderWrite::GrindRpm { rpm: *rpm },
        GrinderSettingWrite::FeedRpm { rpm } => GrinderWrite::FeedRpm { rpm: *rpm },
    })
}

fn preset_index(slot: PresetSlot) -> i8 {
    match slot {
        PresetSlot::Manual => MANUAL_PRESET,
        PresetSlot::Slot { index } => i8::try_from(index).unwrap_or(i8::MAX),
    }
}

fn live_of(r: &GrinderReading) -> LiveGrinderSettings {
    LiveGrinderSettings {
        preset: r.preset.map(preset_index),
        grind_rpm: r.grind_rpm,
        feed_rpm: r.feed_rpm,
    }
}

/// `live` with the echoed writes on it.
fn echoed(mut live: LiveGrinderSettings, wrote: &[GrinderSettingWrite]) -> LiveGrinderSettings {
    for w in wrote {
        match w {
            GrinderSettingWrite::Preset { index, .. } => live.preset = Some(*index),
            GrinderSettingWrite::GrindRpm { rpm } => live.grind_rpm = Some(*rpm),
            GrinderSettingWrite::FeedRpm { rpm } => live.feed_rpm = Some(*rpm),
        }
    }
    live
}

fn range(r: Option<GrinderRange>) -> Option<SettableRange> {
    r.map(|r| SettableRange {
        min: r.min,
        max: r.max,
    })
}

fn known(presets: &[GrinderPreset]) -> Vec<KnownPreset> {
    presets
        .iter()
        .map(|p| KnownPreset {
            uid: p.uid.clone(),
            index: p.index,
            name: p.name.clone(),
        })
        .collect()
}

fn grinder_name(target: &GrinderApplyTarget) -> &str {
    let name = target.grinder_name.trim();
    if name.is_empty() { "the grinder" } else { name }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

impl std::fmt::Display for GrinderApplyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GrinderApplyFailure::Settings { refusal } => refusal.fmt(f),
            GrinderApplyFailure::Rejected { error } => error.fmt(f),
            GrinderApplyFailure::Unanswered => f.write_str("it didn't answer"),
            GrinderApplyFailure::Disconnected => f.write_str("it disconnected"),
            GrinderApplyFailure::NotSent { reason } => f.write_str(reason),
        }
    }
}

impl CremaCore {
    /// The Devices › Grinder Off switch (A16): `false` stops automatic
    /// grinder settings, dropping a waiting apply and the Undo. The core
    /// starts with it off; the shell passes its stored setting (on by
    /// default) at start.
    pub fn set_grinder_apply_enabled(&mut self, enabled: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.grinder.apply.enabled = enabled;
        if !enabled {
            self.grinder.apply.last = None;
            self.drop_apply(&mut out);
        }
        out
    }

    /// Whether automatic grinder settings are on.
    #[must_use]
    pub fn grinder_apply_enabled(&self) -> bool {
        self.grinder.apply.enabled
    }

    /// A bag pick's grinder settings (`BagSelection::grinder_apply`), to send
    /// automatically: they replace any apply waiting, and go out when every
    /// hold has cleared (see the module docs). With the Off switch off or on
    /// a read-only mirror the first check drops it: nothing is sent, now or
    /// later.
    pub fn grinder_apply(&mut self, target: GrinderApplyTarget, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        self.replace_apply(target, false, &mut out);
        self.pump_grinder_apply(now_ms, &mut out);
        out
    }

    /// [`grinder_apply`](Self::grinder_apply) over JSON (a
    /// `GrinderApplyTarget`).
    ///
    /// # Errors
    ///
    /// The JSON error string on a malformed target.
    pub fn grinder_apply_json(
        &mut self,
        target_json: &str,
        now_ms: u64,
    ) -> Result<CoreOutput, String> {
        let target: GrinderApplyTarget =
            serde_json::from_str(target_json).map_err(|e| e.to_string())?;
        Ok(self.grinder_apply(target, now_ms))
    }

    /// The chip's Undo: put back what the last apply wrote, for the parts the
    /// grinder still holds as it set them, through the same queue and holds
    /// (the Off switch clears the Undo; a mirror's is dropped unsent). A
    /// `Dropped` view when there is nothing to put back; nothing with no
    /// apply to undo.
    pub fn grinder_apply_undo(&mut self, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(last) = self.grinder.apply.last.clone() else {
            return out;
        };
        let live = self
            .grinder
            .last_reading
            .as_ref()
            .filter(|_| self.grinder.live)
            .map(live_of);
        let Some(live) = live else {
            // Can't tell what still holds: the Undo stays for when it's back.
            let job = Job {
                target: last.target,
                undo: true,
                announced: false,
                plan: None,
            };
            out.events.push(Event::GrinderApply {
                apply: Self::apply_view(
                    &job,
                    GrinderApplyStatus::Failed {
                        reason: GrinderApplyFailure::Disconnected,
                    },
                    &[],
                ),
            });
            return out;
        };
        // A tap right after the last reply, before a reading shows it: the
        // grinder holds what it echoed.
        let fresh = self
            .grinder
            .last_reading
            .as_ref()
            .is_some_and(|r| self.grinder.apply.replied_at.is_none_or(|at| r.at_ms > at));
        let live = if fresh {
            live
        } else {
            echoed(live, &last.wrote)
        };
        let settings = grinder_settings_undo(&last.before, &last.wrote, &live);
        if settings.is_empty() {
            self.grinder.apply.last = None;
            out.events.push(Event::GrinderApply {
                apply: GrinderApplyView {
                    status: GrinderApplyStatus::Dropped,
                    message: String::new(),
                    undo: true,
                    can_undo: false,
                },
            });
            return out;
        }
        let target = GrinderApplyTarget {
            settings,
            ..last.target
        };
        self.replace_apply(target, true, &mut out);
        self.pump_grinder_apply(now_ms, &mut out);
        out
    }

    /// What the connected grinder is set to now, for Brew's Save and the bag
    /// editor's "Use the grinder's current settings": only the parts it
    /// accepts writes for, the preset named from its export. `None` with no
    /// live grinder, or nothing settable reported.
    #[must_use]
    pub fn grinder_live_settings(&self) -> Option<GrinderSyncSettings> {
        let g = &self.grinder;
        if !g.live {
            return None;
        }
        let reading = g.last_reading.as_ref()?;
        let commands = g.driver.as_ref()?.capabilities().commands;
        let preset = reading
            .preset
            .filter(|_| commands.select_preset.is_some())
            .map(|slot| {
                let index = preset_index(slot);
                let found = match slot {
                    PresetSlot::Slot { index } => g
                        .apply
                        .presets
                        .as_deref()
                        .and_then(|ps| ps.iter().find(|p| p.index == index)),
                    PresetSlot::Manual => None,
                };
                PresetRef {
                    index,
                    uid: found.map(|p| p.uid.clone()),
                    name: found.map(|p| p.name.clone()),
                }
            });
        let settings = GrinderSyncSettings {
            preset,
            grind_rpm: reading
                .grind_rpm
                .filter(|_| commands.set_grind_rpm.is_some()),
            feed_rpm: reading.feed_rpm.filter(|_| commands.set_feed_rpm.is_some()),
            ..GrinderSyncSettings::default()
        };
        (!settings.is_empty()).then_some(settings)
    }

    /// Why a waiting apply doesn't go out now; `None` when its next step may.
    pub(crate) fn grinder_apply_hold(&self) -> Option<ApplyHold> {
        let q = &self.grinder.apply;
        let Some(job) = &q.job else {
            return Some(ApplyHold::NothingWaiting);
        };
        if !q.enabled {
            return Some(ApplyHold::Off);
        }
        if self.is_read_only() {
            return Some(ApplyHold::ReadOnly);
        }
        if q.in_flight.is_some() {
            return Some(ApplyHold::InFlight);
        }
        // Not live: between a dead link and the reconnect the last reading
        // is stale, so nothing may be judged against it.
        if !self.grinder.live
            || self.grinder.linked.as_deref() != Some(job.target.grinder_id.as_str())
        {
            return Some(ApplyHold::NotLinked);
        }
        let sel = &self.user_session.shot_selections;
        let bean = sel.bean.as_ref().and_then(|b| b.bean_id.as_deref());
        if bean != Some(job.target.bean_id.as_str())
            || sel.grinder_id.as_deref() != Some(job.target.grinder_id.as_str())
        {
            return Some(ApplyHold::SelectionDiffers);
        }
        let fresh = self
            .grinder
            .last_reading
            .as_ref()
            .is_some_and(|r| q.replied_at.is_none_or(|at| r.at_ms > at));
        if !fresh {
            return Some(ApplyHold::NoFreshReading);
        }
        self.grinder_writes_allowed().err().map(ApplyHold::Gate)
    }

    fn apply_view(
        job: &Job,
        status: GrinderApplyStatus,
        writes: &[GrinderSettingWrite],
    ) -> GrinderApplyView {
        let name = grinder_name(&job.target);
        let summary = grinder_writes_summary(writes);
        let message = match (&status, job.undo) {
            (GrinderApplyStatus::Pending, false) => format!("Setting {name} to {summary}"),
            (GrinderApplyStatus::Pending, true) => format!("Putting {name} back to {summary}"),
            (GrinderApplyStatus::Applied, false) => {
                capitalised(&format!("{name} set to {summary}"))
            }
            (GrinderApplyStatus::Applied, true) => {
                capitalised(&format!("{name} back to {summary}"))
            }
            (GrinderApplyStatus::Failed { reason }, false) => {
                format!("Couldn't set {name}: {reason}")
            }
            (GrinderApplyStatus::Failed { reason }, true) => {
                format!("Couldn't put {name} back: {reason}")
            }
            (GrinderApplyStatus::Dropped, _) => String::new(),
        };
        let wrote = matches!(
            status,
            GrinderApplyStatus::Applied | GrinderApplyStatus::Failed { .. }
        ) && !writes.is_empty();
        GrinderApplyView {
            status,
            message,
            undo: job.undo,
            can_undo: wrote && !job.undo,
        }
    }

    fn replace_apply(&mut self, target: GrinderApplyTarget, undo: bool, out: &mut CoreOutput) {
        self.drop_apply(out);
        self.grinder.apply.last = None;
        self.grinder.apply.job = Some(Job {
            target,
            undo,
            announced: false,
            plan: None,
        });
    }

    /// Drop the job (another request, the Off switch, the selection). Its
    /// written part stays on the grinder; a reported job is cleared.
    fn drop_apply(&mut self, out: &mut CoreOutput) {
        let said = std::mem::take(&mut self.grinder.apply.dropped_unsaid);
        if let Some(job) = self.grinder.apply.job.take()
            && (job.announced || said)
        {
            out.events.push(Event::GrinderApply {
                apply: Self::apply_view(&job, GrinderApplyStatus::Dropped, &[]),
            });
        } else if said {
            out.events.push(Event::GrinderApply {
                apply: GrinderApplyView {
                    status: GrinderApplyStatus::Dropped,
                    message: String::new(),
                    undo: false,
                    can_undo: false,
                },
            });
        }
    }

    /// Brew's selection changed (`set_shot_selections`): a job for a bag or
    /// grinder no longer selected is dropped. A part that changes onto the
    /// target's value (the pick landing a part at a time) keeps it.
    pub(crate) fn grinder_apply_selection_changed(&mut self, before: &de1_domain::ShotSelections) {
        let Some(job) = &self.grinder.apply.job else {
            return;
        };
        let now = &self.user_session.shot_selections;
        let bean_of =
            |s: &de1_domain::ShotSelections| s.bean.as_ref().and_then(|b| b.bean_id.clone());
        let (bean_before, bean_now) = (bean_of(before), bean_of(now));
        let bean_moved_away =
            bean_now != bean_before && bean_now.as_deref() != Some(job.target.bean_id.as_str());
        let grinder_moved_away = now.grinder_id != before.grinder_id
            && now.grinder_id.as_deref() != Some(job.target.grinder_id.as_str());
        if bean_moved_away || grinder_moved_away {
            let announced = job.announced;
            self.grinder.apply.job = None;
            self.grinder.apply.last = None;
            self.grinder.apply.dropped_unsaid |= announced;
        }
    }

    /// The grinder link ended (a drop, a dead link, a new connect): a job
    /// that had started ends as failed, its written part kept for Undo; one
    /// still waiting to start waits for the next connection.
    pub(crate) fn grinder_apply_link_ended(
        &mut self,
        reason: Option<GrinderLinkDeadReason>,
        out: &mut CoreOutput,
    ) {
        let q = &mut self.grinder.apply;
        let unanswered = q.in_flight.take().is_some()
            && matches!(reason, Some(GrinderLinkDeadReason::WriteUnanswered));
        q.replied_at = None;
        q.presets = None;
        if q.job.as_ref().is_some_and(|j| j.plan.is_some()) {
            let failure = if unanswered {
                GrinderApplyFailure::Unanswered
            } else {
                GrinderApplyFailure::Disconnected
            };
            self.fail_apply(failure, out);
        }
    }

    /// The grinder answered a write: the next step waits for a reading
    /// after it; a rejection ends the apply.
    pub(crate) fn grinder_apply_reply(
        &mut self,
        write: &GrinderWrite,
        error: Option<&GrinderWriteError>,
        now_ms: u64,
        out: &mut CoreOutput,
    ) {
        let q = &mut self.grinder.apply;
        let Some(sent) = q.in_flight.clone() else {
            return;
        };
        if to_device(&sent).as_ref() != Some(write) {
            return;
        }
        q.in_flight = None;
        q.replied_at = Some(now_ms);
        // A job replaced while its write was out never started: the reply
        // was only waited for.
        let Some(plan) = q.job.as_mut().and_then(|j| j.plan.as_mut()) else {
            return;
        };
        if let Some(error) = error {
            self.fail_apply(
                GrinderApplyFailure::Rejected {
                    error: error.clone(),
                },
                out,
            );
            return;
        }
        plan.done.push(sent);
        if plan.left.is_empty() {
            self.finish_apply(out);
        }
    }

    fn finish_apply(&mut self, out: &mut CoreOutput) {
        let Some(job) = self.grinder.apply.job.take() else {
            return;
        };
        let Some(plan) = &job.plan else { return };
        out.events.push(Event::GrinderApply {
            apply: Self::apply_view(&job, GrinderApplyStatus::Applied, &plan.done),
        });
        if !job.undo && !plan.done.is_empty() {
            self.grinder.apply.last = Some(Written {
                target: job.target.clone(),
                before: plan.before,
                wrote: plan.done.clone(),
            });
        }
    }

    fn fail_apply(&mut self, reason: GrinderApplyFailure, out: &mut CoreOutput) {
        let Some(job) = self.grinder.apply.job.take() else {
            return;
        };
        let done = job
            .plan
            .as_ref()
            .map(|p| p.done.clone())
            .unwrap_or_default();
        out.events.push(Event::GrinderApply {
            apply: Self::apply_view(&job, GrinderApplyStatus::Failed { reason }, &done),
        });
        if !job.undo
            && !done.is_empty()
            && let Some(plan) = &job.plan
        {
            self.grinder.apply.last = Some(Written {
                target: job.target.clone(),
                before: plan.before,
                wrote: done,
            });
        }
    }

    /// The next step of the waiting apply, when every hold has cleared:
    /// plan it against the reading (refusing, or finishing silently when
    /// nothing differs), report it once, and send its next write.
    pub(crate) fn pump_grinder_apply(&mut self, now_ms: u64, out: &mut CoreOutput) {
        if self.grinder.apply.dropped_unsaid {
            self.drop_apply(out);
        }
        match self.grinder_apply_hold() {
            None => {}
            Some(ApplyHold::Off | ApplyHold::ReadOnly) => {
                self.drop_apply(out);
                return;
            }
            Some(ApplyHold::Gate(_)) => {
                // Held by the gate (grinding, a request in flight, the
                // firmware): plan now, so the chip can say what waits.
                self.plan_apply(out, false);
                return;
            }
            Some(_) => return,
        }
        if !self.plan_apply(out, true) {
            return;
        }
        let Some(next) = self
            .grinder
            .apply
            .job
            .as_mut()
            .and_then(|j| j.plan.as_mut())
            .and_then(|p| p.left.pop_front())
        else {
            return;
        };
        let Some(write) = to_device(&next) else {
            self.fail_apply(
                GrinderApplyFailure::NotSent {
                    reason: "the preset slot is out of range".to_owned(),
                },
                out,
            );
            return;
        };
        let sent = match write {
            GrinderWrite::GrindRpm { rpm } => self.set_grinder_grind_rpm(rpm, now_ms),
            GrinderWrite::FeedRpm { rpm } => self.set_grinder_feed_rpm(rpm, now_ms),
            GrinderWrite::Preset { slot } => self.select_grinder_preset(slot, now_ms),
        };
        match sent {
            Ok(frames) => {
                out.commands.extend(frames.commands);
                self.grinder.apply.in_flight = Some(next);
            }
            Err(refused) => self.fail_apply(
                GrinderApplyFailure::NotSent {
                    reason: refused.to_string(),
                },
                out,
            ),
        }
    }

    /// Plan the waiting job against the latest reading if it hasn't started:
    /// a refusal fails it, nothing to write drops it quietly, else `Pending`
    /// is reported once. With `start`, the plan is frozen (its first write
    /// goes next). Returns whether a started plan has a write left.
    fn plan_apply(&mut self, out: &mut CoreOutput, start: bool) -> bool {
        let Some(job) = &self.grinder.apply.job else {
            return false;
        };
        if let Some(plan) = &job.plan {
            return !plan.left.is_empty();
        }
        let (Some(reading), Some(driver)) = (&self.grinder.last_reading, &self.grinder.driver)
        else {
            return false;
        };
        let live = live_of(reading);
        let commands = driver.capabilities().commands;
        let settable = GrinderSettable {
            grind_rpm: range(commands.set_grind_rpm),
            feed_rpm: range(commands.set_feed_rpm),
            presets: commands.select_preset,
        };
        if settable == GrinderSettable::default() {
            // Its firmware isn't confirmed yet: it can't take any write, so
            // nothing can be judged.
            return false;
        }
        let known = self.grinder.apply.presets.as_deref().map(known);
        let writes =
            match grinder_settings_writes(&job.target.settings, &live, &settable, known.as_deref())
            {
                Ok(w) => w,
                Err(refusal) => {
                    self.fail_apply(GrinderApplyFailure::Settings { refusal }, out);
                    return false;
                }
            };
        if writes.is_empty() {
            let job = self.grinder.apply.job.take();
            if let Some(job) = job.filter(|j| j.announced) {
                out.events.push(Event::GrinderApply {
                    apply: Self::apply_view(&job, GrinderApplyStatus::Dropped, &[]),
                });
            }
            return false;
        }
        let Some(job) = self.grinder.apply.job.as_mut() else {
            return false;
        };
        if !job.announced {
            job.announced = true;
            out.events.push(Event::GrinderApply {
                apply: Self::apply_view(job, GrinderApplyStatus::Pending, &writes),
            });
        }
        if start {
            job.plan = Some(Plan {
                before: live,
                left: writes.into(),
                done: Vec::new(),
            });
        }
        start
    }
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;
