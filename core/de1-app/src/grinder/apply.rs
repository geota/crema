//! The grinder settings apply queue (grind-by-weight GW2, A16): a bag pick's
//! grinder settings go to the grinder automatically, with an Undo.
//!
//! **What starts an apply.** Only an explicit request:
//! [`grinder_apply`](CremaCore::grinder_apply) with a pick's
//! [`GrinderApplyTarget`] (`BagSelection::grinder_apply`),
//! [`grinder_pick_recipe`](CremaCore::grinder_pick_recipe) with a recipe
//! pick's ([`de1_domain::recipe_grinder`]), or
//! [`grinder_apply_undo`](CremaCore::grinder_apply_undo). App start, a
//! reconnect, a reading, a selection restored at boot or arming a recipe
//! (again) start nothing: with no request waiting, the queue sends nothing.
//!
//! **Before every write** — the first and each one after — every hold must
//! have cleared ([`ApplyHold`], in the order checked), against the state
//! now, never the state at the pick:
//! 1. the Off switch is on ([`set_grinder_apply_enabled`](CremaCore::set_grinder_apply_enabled),
//!    off until the shell says otherwise); off drops the request;
//! 2. this core isn't a read-only mirror (the hub applies); a mirror drops
//!    the request;
//! 3. no earlier write is waiting for its reply;
//! 4. the grinder is live and the shell linked it to the target's grinder
//!    record **on this connection** ([`set_grinder_link`](CremaCore::set_grinder_link)
//!    after the connect): a link left from an earlier connection names
//!    another physical grinder as easily as this one;
//! 5. Brew still brews in the target's grind family (espresso, or the
//!    method of the hand-brew recipe armed or running); another family drops
//!    the request;
//! 6. Brew still has the target's bag and grinder selected; moving off
//!    either drops the request. A recipe's target asks instead for its
//!    recipe ([`set_brew_recipe`](CremaCore::set_brew_recipe)), which also
//!    stands for the family, its grinder still of the model the settings are
//!    for, and the bag only when the bag filled something in;
//! 7. a reading arrived after the last reply;
//! 8. for a recipe's target, nothing is being made
//!    ([`pick_lock`](CremaCore::pick_lock)) and no shot is starting: no
//!    shot, steam or hand brew;
//! 9. the one write gate (#687): no DE1 firmware flash, and the driver's
//!    checks: confirmed firmware, a live session, nothing in flight, the
//!    grinder idle (never while grinding);
//!
//! A target that selects a preset slot isn't judged until this connection's
//! preset export has answered; a failed or unanswered export refuses it.
//!
//! **The steps.** [`grinder_settings_writes`] against the first fresh
//! reading: only what differs, the preset first, one request at a time.
//! Before each later step the latest reading must still show what the
//! steps so far left ([`grinder_reading_holds`]): a change made on the
//! grinder meanwhile (another preset, a turned speed) stops the steps left.
//! Nothing differs: nothing is sent and nothing is said.
//!
//! **What stops it.** A new request replaces a waiting one; the same one
//! again changes nothing, so its Undo still goes back to the start. A rejected
//! write, an unanswered one (the link ends, and is never retried), a change
//! on the grinder or a drop mid-apply ends it as failed; what was written
//! stays, with its Undo. A request waiting for the grinder to connect
//! survives a drop.
//!
//! **Undo** waits for the first reading after the apply (what the apply
//! left), then each part goes back only while the latest reading still
//! shows it ([`grinder_settings_undo`]), through the same holds and steps.

use std::collections::VecDeque;

use de1_domain::{
    GrinderApplyTarget, GrinderSettable, GrinderSettingWrite, GrinderSyncSettings, KnownPreset,
    LiveGrinderSettings, MANUAL_PRESET, PresetRef, RecipeGrinderPick, SettableRange,
    SettingsRefusal, grind_family, grinder_expected_after, grinder_reading_holds,
    grinder_settings_undo, grinder_settings_writes, grinder_writes_summary,
};
use de1_grinder::{
    GrinderLinkDeadReason, GrinderPreset, GrinderRange, GrinderReading, GrinderWrite,
    GrinderWriteError, GrinderWriteRefused, PresetSlot,
};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::CremaCore;
use crate::event::{Command, CoreOutput, Event};

/// Why a waiting apply doesn't take its next step now, in the order checked.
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
    /// No live grinder, or it isn't linked to the target's grinder record on
    /// this connection.
    NotLinked,
    /// Brew brews in another grind family than the target's: dropped.
    FamilyDiffers,
    /// Brew doesn't have the target's bag and grinder selected (yet).
    SelectionDiffers,
    /// No reading since the last reply.
    NoFreshReading,
    /// A recipe's target, and a shot or another part of a cup is under way.
    Making,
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
    /// A recipe pick's settings aren't sent, now or later (`reason` says
    /// why).
    Skipped,
}

/// Why a recipe pick's settings wait, or aren't sent.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrinderApplyReason {
    /// Skipped: they are for another grinder model than the active one.
    OtherModel,
    /// Skipped: one of them has a value Crema can't read (an imported
    /// file), so none is sent.
    Unreadable,
    /// Skipped: the Off switch is off.
    SwitchedOff,
    /// Waiting: the grinder isn't connected.
    NotConnected,
    /// Waiting: it is grinding, or not idle for another reason.
    GrinderBusy,
    /// Waiting: a shot or another part of a cup is under way.
    Brewing,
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
    /// Undo: the grinder connected isn't the one the apply wrote to (its
    /// serial differs). The Undo stays for that grinder.
    AnotherGrinder,
    /// The grinder's reading changed mid-apply (another preset, a turned
    /// speed): the steps left were dropped.
    ChangedOnGrinder,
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
    /// Why a recipe pick's settings wait or aren't sent; the message says it
    /// too. Never set for a bag pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<GrinderApplyReason>,
}

/// What an apply changed, for its Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Written {
    target: GrinderApplyTarget,
    /// The reading the apply started from.
    before: LiveGrinderSettings,
    /// The preset selected then, with its id from that connection's export.
    before_preset: Option<PresetRef>,
    /// What the apply left: the values it wrote, and a speed a preset
    /// brought as that preset's stored speed in the export (`None`: not
    /// known, so Undo treats it as changed).
    after: LiveGrinderSettings,
    /// The physical grinder written to: its serial, as it reported it. An
    /// Undo goes only to that grinder. `None` (it never reported one): the
    /// Undo ends with the connection.
    device: Option<String>,
}

/// An apply that has started.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    /// The connected grinder's serial when the plan started.
    device: Option<String>,
    before: LiveGrinderSettings,
    before_preset: Option<PresetRef>,
    /// What the grinder should show once the steps so far landed.
    expected: LiveGrinderSettings,
    left: VecDeque<GrinderSettingWrite>,
    done: Vec<GrinderSettingWrite>,
}

/// What a job sets.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Goal {
    /// A pick's settings.
    Apply,
    /// Put back what an apply changed, judged at the Undo's first step.
    Undo(Box<Written>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    target: GrinderApplyTarget,
    goal: Goal,
    /// What was reported so far.
    said: Said,
    plan: Option<Plan>,
}

/// What a job reported before it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Nothing,
    /// `Pending`, with what it waits for.
    Pending(Option<GrinderApplyReason>),
}

impl Job {
    fn announced(&self) -> bool {
        self.said != Said::Nothing
    }

    fn is_undo(&self) -> bool {
        matches!(self.goal, Goal::Undo(_))
    }
}

/// This connection's preset export, as far as an apply needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum PresetExport {
    /// Not asked yet on this connection.
    #[default]
    NotYet,
    /// Asked; no answer yet.
    Asked,
    /// Answered: the presets, by id and slot.
    Known(Vec<GrinderPreset>),
    /// It failed or went unanswered (the driver freed the slot with no
    /// presets): no slot can be confirmed on this connection.
    Failed,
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
    /// The shell set the link on this connection: cleared whenever the
    /// link ends (a drop, a dead link, a new connect).
    linked_here: bool,
    /// The serial the grinder on this connection reported (cleared with the
    /// link): binds an Undo to the physical grinder its apply wrote to.
    device: Option<String>,
    /// This connection's preset export.
    pub(crate) export: PresetExport,
    /// The recipe Brew has selected ([`CremaCore::set_brew_recipe`]).
    recipe: Option<String>,
    /// The active grinder's catalogue model, said with it.
    model: Option<String>,
}

impl ApplyQueue {
    /// A job ended where no output could say so: the next pump clears the
    /// chip.
    pub(crate) fn note_unsaid(&mut self, unsaid: bool) {
        self.dropped_unsaid |= unsaid;
    }

    /// The shell set (or cleared) the link on this connection.
    pub(crate) fn linked(&mut self, linked: bool) {
        self.linked_here = linked;
    }

    /// The grinder on this connection reported its serial.
    pub(crate) fn device_reported(&mut self, serial: Option<&str>) {
        if let Some(serial) = serial.filter(|s| !s.is_empty()) {
            self.device = Some(serial.to_owned());
        }
    }

    /// An Undo of `written` would go to another physical grinder than the
    /// one connected (or to one not known to be it yet).
    fn other_grinder(&self, written: &Written) -> bool {
        written.device.is_some() && written.device != self.device
    }

    fn presets(&self) -> Option<&[GrinderPreset]> {
        match &self.export {
            PresetExport::Known(p) => Some(p),
            _ => None,
        }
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

/// The selected preset as a stored one: manual mode, or the slot with its
/// id and name from the export (none when the export doesn't list it).
fn preset_ref(index: i8, presets: Option<&[GrinderPreset]>) -> PresetRef {
    let found = u8::try_from(index)
        .ok()
        .and_then(|i| presets.and_then(|ps| ps.iter().find(|p| p.index == i)));
    PresetRef {
        index,
        uid: found.map(|p| p.uid.clone()),
        name: found.map(|p| p.name.clone()),
    }
}

/// The target selects a user preset slot (not manual mode): it needs the
/// export.
fn needs_presets(settings: &GrinderSyncSettings) -> bool {
    settings
        .preset
        .as_ref()
        .is_some_and(|p| p.index != MANUAL_PRESET)
}

/// The target goes only with its bag: always for a bag pick, for a recipe's
/// when the bag filled something in.
fn bound_to_bag(target: &GrinderApplyTarget) -> bool {
    target.recipe_id.is_none() || !target.bean_id.is_empty()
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
            GrinderApplyFailure::AnotherGrinder => f.write_str("another grinder is connected"),
            GrinderApplyFailure::ChangedOnGrinder => f.write_str("it was changed on the grinder"),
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
        let q = &mut self.grinder.apply;
        // The same pick again while it is under way changes nothing: its
        // Undo keeps the reading it started from.
        if q.job
            .as_ref()
            .is_some_and(|j| j.goal == Goal::Apply && j.target == target)
        {
            return out;
        }
        // Nor does it end the Undo of what it already wrote.
        if q.last.as_ref().is_some_and(|w| w.target != target) {
            q.last = None;
        }
        self.replace_apply(target, Goal::Apply, &mut out);
        self.pump_grinder_apply(now_ms, &mut out);
        self.say_not_connected(&mut out);
        out
    }

    /// A recipe pick's grinder settings ([`de1_domain::recipe_grinder_apply`]):
    /// the pick's one submission, made for every recipe pick. It cancels
    /// what the pick before left waiting, also when this one sends nothing,
    /// and says why when it has settings that aren't sent. A read-only
    /// mirror sends and says nothing.
    pub fn grinder_pick_recipe(&mut self, pick: RecipeGrinderPick, now_ms: u64) -> CoreOutput {
        let skipped = match (&pick.target, &pick.other_model) {
            _ if self.is_read_only() => None,
            (Some(_), _) if !self.grinder.apply.enabled => Some((
                GrinderApplyReason::SwitchedOff,
                "Grinder settings not sent: they're switched off in Devices \u{203a} Grinder"
                    .to_owned(),
            )),
            (None, Some(model)) => Some((
                GrinderApplyReason::OtherModel,
                format!("Grinder settings not sent: they're for {model}"),
            )),
            (None, None) if pick.unreadable.is_some() => Some((
                GrinderApplyReason::Unreadable,
                "Grinder settings not sent: the recipe has a value Crema can't read".to_owned(),
            )),
            _ => None,
        };
        if let Some(target) = pick.target
            && skipped.is_none()
        {
            return self.grinder_apply(target, now_ms);
        }
        let mut out = CoreOutput::default();
        // A note with an Undo may still show: it ends with this pick.
        self.grinder.apply.dropped_unsaid |= self.grinder.apply.last.take().is_some();
        self.drop_apply(&mut out);
        if let Some((reason, message)) = skipped {
            out.events.push(Event::GrinderApply {
                apply: GrinderApplyView {
                    status: GrinderApplyStatus::Skipped,
                    message,
                    undo: false,
                    can_undo: false,
                    reason: Some(reason),
                },
            });
        }
        out
    }

    /// [`grinder_pick_recipe`](Self::grinder_pick_recipe) over JSON (a
    /// [`RecipeGrinderPick`]).
    ///
    /// # Errors
    ///
    /// The JSON error string on a malformed pick.
    pub fn grinder_pick_recipe_json(
        &mut self,
        pick_json: &str,
        now_ms: u64,
    ) -> Result<CoreOutput, String> {
        let pick: RecipeGrinderPick = serde_json::from_str(pick_json).map_err(|e| e.to_string())?;
        Ok(self.grinder_pick_recipe(pick, now_ms))
    }

    /// Brew's selected recipe (`None` in Espresso) and the active grinder's
    /// catalogue model, whenever either changes. A recipe pick's grinder
    /// settings go out only while both are still the pick's, so a shell that
    /// never calls this sends none. Selecting a recipe (a restore at start
    /// too) sends nothing: only
    /// [`grinder_pick_recipe`](Self::grinder_pick_recipe) does. Moving off
    /// the recipe, or the model, drops its waiting settings and their Undo.
    pub fn set_brew_recipe(&mut self, recipe_id: Option<String>, grinder_model: Option<String>) {
        let q = &mut self.grinder.apply;
        let recipe_moved = q.recipe != recipe_id;
        let model_moved = q.model != grinder_model;
        q.recipe = recipe_id;
        q.model = grinder_model;
        let left = |t: &GrinderApplyTarget| {
            t.recipe_id.is_some()
                && ((recipe_moved && t.recipe_id != q.recipe)
                    || (model_moved && t.model != q.model))
        };
        if q.last.as_ref().is_some_and(|w| left(&w.target)) {
            q.last = None;
        }
        if let Some(job) = q.job.take_if(|j| left(&j.target)) {
            q.dropped_unsaid |= job.announced();
        }
    }

    /// A recipe's settings that wait for the grinder to connect say so:
    /// nothing else tells the person why the grinder doesn't change.
    fn say_not_connected(&mut self, out: &mut CoreOutput) {
        if self.grinder_apply_hold() != Some(ApplyHold::NotLinked) {
            return;
        }
        if let Some(job) = self.grinder.apply.job.as_mut()
            && job.goal == Goal::Apply
            && job.target.recipe_id.is_some()
        {
            Self::say_pending(job, Some(GrinderApplyReason::NotConnected), &[], out);
        }
    }

    /// Report that the job waits, or goes out (`reason` `None`), once per
    /// change. A bag pick's never names a reason, and so says it once.
    fn say_pending(
        job: &mut Job,
        reason: Option<GrinderApplyReason>,
        writes: &[GrinderSettingWrite],
        out: &mut CoreOutput,
    ) {
        let reason = reason.filter(|_| job.target.recipe_id.is_some());
        if job.said == Said::Pending(reason) {
            return;
        }
        job.said = Said::Pending(reason);
        let mut view = Self::apply_view(job, GrinderApplyStatus::Pending, writes);
        view.reason = reason;
        let name = grinder_name(&job.target);
        let to = format!(
            "{} to {}",
            if job.is_undo() { "put back" } else { "set" },
            grinder_writes_summary(writes)
        );
        match reason {
            Some(GrinderApplyReason::NotConnected) => {
                view.message = format!("{name} isn't connected. It's set when it connects.");
            }
            Some(GrinderApplyReason::GrinderBusy) => {
                view.message = format!("{name} is busy. It's {to} when it's idle.");
            }
            Some(GrinderApplyReason::Brewing) => {
                view.message = format!("{name} is {to} after this brew.");
            }
            _ => {}
        }
        view.message = capitalised(&view.message);
        out.events.push(Event::GrinderApply { apply: view });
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

    /// The chip's Undo: put back what the last apply changed, through the
    /// same holds and steps. It is judged at its first step against the
    /// latest reading (each part only while the grinder still shows what the
    /// apply left), so it waits for a reading first. A `Dropped` view when
    /// there turns out to be nothing to put back; nothing with no apply to
    /// undo. With no grinder connected it says so and the Undo stays.
    pub fn grinder_apply_undo(&mut self, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(last) = &self.grinder.apply.last else {
            return out;
        };
        let other = self.grinder.live && self.grinder.apply.other_grinder(last);
        if !self.grinder.live || other {
            let reason = if other {
                GrinderApplyFailure::AnotherGrinder
            } else {
                GrinderApplyFailure::Disconnected
            };
            let job = Job {
                target: last.target.clone(),
                goal: Goal::Undo(Box::new(last.clone())),
                said: Said::Nothing,
                plan: None,
            };
            out.events.push(Event::GrinderApply {
                apply: Self::apply_view(&job, GrinderApplyStatus::Failed { reason }, &[]),
            });
            return out;
        }
        let Some(last) = self.grinder.apply.last.take() else {
            return out;
        };
        let target = GrinderApplyTarget {
            settings: GrinderSyncSettings::default(),
            ..last.target.clone()
        };
        self.replace_apply(target, Goal::Undo(Box::new(last)), &mut out);
        self.pump_grinder_apply(now_ms, &mut out);
        out
    }

    /// The shell held back the in-flight setting write whole (the switch
    /// went off, or Brew left the pick's bag, while it waited in the
    /// shell's queue): nothing reached the grinder. The request slot is
    /// freed and the apply dropped; what it wrote before stays (#1099
    /// review).
    pub fn grinder_write_withheld(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.grinder.apply.in_flight.take().is_none() {
            return out;
        }
        if let Some(driver) = &mut self.grinder.driver {
            driver.withdraw_write();
        }
        self.drop_apply(&mut out);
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
            .map(|slot| preset_ref(preset_index(slot), g.apply.presets()));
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

    /// The latest reading, when one arrived after the last reply.
    fn fresh_live(&self) -> Option<LiveGrinderSettings> {
        let replied_at = self.grinder.apply.replied_at;
        self.grinder
            .last_reading
            .as_ref()
            .filter(|r| replied_at.is_none_or(|at| r.at_ms > at))
            .map(live_of)
    }

    /// Why a waiting apply doesn't take its next step now; `None` when it
    /// may.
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
        // Only a link set on this connection: one from an earlier connection
        // may name another physical grinder. (It ends with the link, so it
        // also covers a dead link's stale last reading.)
        if !q.linked_here || self.grinder.linked.as_deref() != Some(job.target.grinder_id.as_str())
        {
            return Some(ApplyHold::NotLinked);
        }
        // An Undo goes only to the physical grinder its apply wrote to.
        if let Goal::Undo(w) = &job.goal
            && q.other_grinder(w)
        {
            return Some(ApplyHold::NotLinked);
        }
        // The selected recipe stands for its family: it needn't be armed.
        if job.target.recipe_id.is_none()
            && self.brew_family() != grind_family(job.target.family.as_deref())
        {
            return Some(ApplyHold::FamilyDiffers);
        }
        if !self.selection_is(&job.target) {
            return Some(ApplyHold::SelectionDiffers);
        }
        if self.fresh_live().is_none() {
            return Some(ApplyHold::NoFreshReading);
        }
        if job.target.recipe_id.is_some() && (self.pick_lock().is_some() || self.shot_starting()) {
            return Some(ApplyHold::Making);
        }
        if let Err(e) = self.grinder_writes_allowed() {
            return Some(ApplyHold::Gate(e));
        }
        None
    }

    /// The job hasn't started, may select a preset slot, and this
    /// connection's export hasn't answered yet: it can't be judged (it
    /// waits; the export holds the request slot meanwhile).
    fn waits_for_presets(&self, job: &Job) -> bool {
        let wants = match &job.goal {
            Goal::Apply => needs_presets(&job.target.settings),
            Goal::Undo(w) => w.before_preset.is_some(),
        };
        job.plan.is_none()
            && wants
            && matches!(
                self.grinder.apply.export,
                PresetExport::NotYet | PresetExport::Asked
            )
    }

    /// Brew has the target's bag (or recipe) and grinder selected now.
    fn selection_is(&self, target: &GrinderApplyTarget) -> bool {
        let q = &self.grinder.apply;
        if target.recipe_id.is_some() && (target.recipe_id != q.recipe || target.model != q.model) {
            return false;
        }
        let sel = &self.user_session.shot_selections;
        let bean = sel.bean.as_ref().and_then(|b| b.bean_id.as_deref());
        (!bound_to_bag(target) || bean == Some(target.bean_id.as_str()))
            && sel.grinder_id.as_deref() == Some(target.grinder_id.as_str())
    }

    /// The grind family Brew brews in now ([`grind_family`]): the method of
    /// the hand-brew recipe armed or running, else espresso (`None`).
    pub(crate) fn brew_family(&self) -> Option<String> {
        self.user_session
            .recipe_run
            .as_ref()
            .and_then(|run| run.doc().brew.as_ref())
            .and_then(|brew| grind_family(Some(&brew.method)))
    }

    fn apply_view(
        job: &Job,
        status: GrinderApplyStatus,
        writes: &[GrinderSettingWrite],
    ) -> GrinderApplyView {
        let name = grinder_name(&job.target);
        let summary = grinder_writes_summary(writes);
        let undo = job.is_undo();
        let message = match (&status, undo) {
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
            (GrinderApplyStatus::Dropped | GrinderApplyStatus::Skipped, _) => String::new(),
        };
        let wrote = matches!(
            status,
            GrinderApplyStatus::Applied | GrinderApplyStatus::Failed { .. }
        ) && !writes.is_empty();
        GrinderApplyView {
            status,
            message,
            undo,
            can_undo: wrote && !undo,
            reason: None,
        }
    }

    fn replace_apply(&mut self, target: GrinderApplyTarget, goal: Goal, out: &mut CoreOutput) {
        self.drop_apply(out);
        self.grinder.apply.job = Some(Job {
            target,
            goal,
            said: Said::Nothing,
            plan: None,
        });
    }

    /// Drop the job (another request, the Off switch, the selection). Its
    /// written part stays on the grinder; a reported job is cleared.
    fn drop_apply(&mut self, out: &mut CoreOutput) {
        let said = std::mem::take(&mut self.grinder.apply.dropped_unsaid);
        if let Some(job) = self.grinder.apply.job.take()
            && (job.announced() || said)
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
                    reason: None,
                },
            });
        }
    }

    /// Brew's selection changed (`set_shot_selections`): a job for a bag or
    /// grinder no longer selected is dropped. A part that
    /// changes onto the target's value (the pick landing a part at a time)
    /// keeps it.
    pub(crate) fn grinder_apply_selection_changed(&mut self, before: &de1_domain::ShotSelections) {
        let Some(job) = &self.grinder.apply.job else {
            return;
        };
        let now = &self.user_session.shot_selections;
        let bean_of =
            |s: &de1_domain::ShotSelections| s.bean.as_ref().and_then(|b| b.bean_id.clone());
        let (bean_before, bean_now) = (bean_of(before), bean_of(now));
        let bean_moved_away = bound_to_bag(&job.target)
            && bean_now != bean_before
            && bean_now.as_deref() != Some(job.target.bean_id.as_str());
        let grinder_moved_away = now.grinder_id != before.grinder_id
            && now.grinder_id.as_deref() != Some(job.target.grinder_id.as_str());
        if bean_moved_away || grinder_moved_away {
            let announced = job.announced();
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
        // A new connection may be another grinder: the shell links it
        // again; its presets are unread.
        q.linked_here = false;
        q.device = None;
        if q.job.as_ref().is_some_and(|j| j.plan.is_some()) {
            let failure = if unanswered {
                GrinderApplyFailure::Unanswered
            } else {
                GrinderApplyFailure::Disconnected
            };
            self.fail_apply(failure, out);
        }
        // After the failed job: its Undo reads the speeds the preset it
        // selected brought from this connection's export (#1100).
        self.grinder.apply.export = PresetExport::NotYet;
        // An Undo for a grinder that never said who it is can't be told
        // from another one on the next connection: it ends here.
        let q = &mut self.grinder.apply;
        if q.last.as_ref().is_some_and(|w| w.device.is_none()) {
            q.last = None;
        }
        if q.job
            .as_ref()
            .is_some_and(|j| matches!(&j.goal, Goal::Undo(w) if w.device.is_none()))
        {
            self.drop_apply(out);
        }
        self.say_not_connected(out);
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
        plan.expected = grinder_expected_after(plan.expected, &sent);
        plan.done.push(sent);
        if plan.left.is_empty() {
            self.finish_apply(out);
        }
    }

    /// What an apply left (`expected`: the values it wrote): a speed a
    /// preset brought is that preset's stored speed in this connection's
    /// export, never a reading (a change made on the grinder before the next
    /// reading would pass for the apply's).
    fn left_by(
        mut expected: LiveGrinderSettings,
        presets: Option<&[GrinderPreset]>,
    ) -> LiveGrinderSettings {
        let stored = expected
            .preset
            .and_then(|i| u8::try_from(i).ok())
            .and_then(|i| presets?.iter().find(|p| p.index == i));
        if let Some(p) = stored {
            expected.grind_rpm = expected.grind_rpm.or(Some(p.grind_rpm));
            expected.feed_rpm = expected.feed_rpm.or(Some(p.feed_rpm));
        }
        expected
    }

    /// Keep what an apply changed for its Undo (nothing for an Undo, or when
    /// nothing was written).
    fn keep_for_undo(&mut self, job: &Job) {
        let Some(plan) = job.plan.as_ref().filter(|p| !p.done.is_empty()) else {
            return;
        };
        if !job.is_undo() {
            self.grinder.apply.last = Some(Written {
                target: job.target.clone(),
                before: plan.before,
                before_preset: plan.before_preset.clone(),
                after: Self::left_by(plan.expected, self.grinder.apply.presets()),
                device: plan.device.clone(),
            });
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
        self.keep_for_undo(&job);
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
        self.keep_for_undo(&job);
    }

    /// The next step of the waiting apply, when every hold has cleared:
    /// plan it against the fresh reading the first time (refusing, or
    /// finishing quietly when nothing differs), check the reading still
    /// shows what the steps so far left, and send the next write.
    pub(crate) fn pump_grinder_apply(&mut self, now_ms: u64, out: &mut CoreOutput) {
        if self.grinder.apply.dropped_unsaid {
            self.drop_apply(out);
        }
        self.grinder_apply_check_export();
        match self.grinder_apply_hold() {
            None => {}
            Some(ApplyHold::Off | ApplyHold::ReadOnly | ApplyHold::FamilyDiffers) => {
                self.drop_apply(out);
                return;
            }
            Some(hold @ (ApplyHold::Gate(_) | ApplyHold::Making)) => {
                // Held by the gate (grinding, a request in flight, the
                // firmware) or by the cup under way: say what waits.
                let reason = match hold {
                    ApplyHold::Making => Some(GrinderApplyReason::Brewing),
                    ApplyHold::Gate(GrinderWriteRefused::NotIdle) => {
                        Some(GrinderApplyReason::GrinderBusy)
                    }
                    _ => None,
                };
                self.plan_apply(out, Err(reason));
                return;
            }
            Some(_) => return,
        }
        if !self.plan_apply(out, Ok(())) {
            return;
        }
        let Some(live) = self.fresh_live() else {
            return;
        };
        let holds = self
            .grinder
            .apply
            .job
            .as_ref()
            .and_then(|j| j.plan.as_ref())
            .is_some_and(|p| grinder_reading_holds(&p.expected, &live));
        if !holds {
            self.fail_apply(GrinderApplyFailure::ChangedOnGrinder, out);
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
                out.commands
                    .extend(frames.commands.into_iter().map(|c| match c {
                        Command::WriteGrinder { data, .. } => {
                            Command::WriteGrinder { data, apply: true }
                        }
                        other => other,
                    }));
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

    /// The waiting job's settings, judged against `live`: a pick's as
    /// picked; an Undo's from what the apply left and what the grinder shows
    /// now.
    fn job_settings(job: &Job, live: &LiveGrinderSettings) -> GrinderSyncSettings {
        match &job.goal {
            Goal::Apply => job.target.settings.clone(),
            Goal::Undo(w) => {
                grinder_settings_undo(&w.before, w.before_preset.as_ref(), &w.after, live)
            }
        }
    }

    /// Plan the waiting job against the fresh reading if it hasn't started:
    /// a refusal fails it, nothing to write drops it quietly, else `Pending`
    /// is reported. With `start` `Ok`, the plan is fixed (its first write
    /// goes next, each later one checked against the reading); `Err` is what
    /// it waits for. Returns whether a started plan has a write left.
    fn plan_apply(
        &mut self,
        out: &mut CoreOutput,
        start: Result<(), Option<GrinderApplyReason>>,
    ) -> bool {
        let reason = start.err().flatten();
        if let Some(job) = self.grinder.apply.job.as_mut()
            && let Some(plan) = &job.plan
        {
            let left: Vec<_> = plan.left.iter().cloned().collect();
            if !left.is_empty() {
                Self::say_pending(job, reason, &left, out);
            }
            return !left.is_empty();
        }
        let Some(job) = &self.grinder.apply.job else {
            return false;
        };
        if self.waits_for_presets(job) {
            return false;
        }
        let (Some(live), Some(driver)) = (self.fresh_live(), &self.grinder.driver) else {
            return false;
        };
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
        let presets = self.grinder.apply.presets();
        let known = presets.map(known);
        let settings = Self::job_settings(job, &live);
        let writes = match grinder_settings_writes(&settings, &live, &settable, known.as_deref()) {
            Ok(w) => w,
            Err(refusal) => {
                self.fail_apply(GrinderApplyFailure::Settings { refusal }, out);
                return false;
            }
        };
        if writes.is_empty() {
            let job = self.grinder.apply.job.take();
            if let Some(job) = job.filter(|j| j.announced() || j.is_undo()) {
                out.events.push(Event::GrinderApply {
                    apply: Self::apply_view(&job, GrinderApplyStatus::Dropped, &[]),
                });
            }
            return false;
        }
        let before_preset = live.preset.map(|i| preset_ref(i, presets));
        let device = self.grinder.apply.device.clone();
        let Some(job) = self.grinder.apply.job.as_mut() else {
            return false;
        };
        Self::say_pending(job, reason, &writes, out);
        let start = start.is_ok();
        if start {
            job.plan = Some(Plan {
                device,
                before: live,
                before_preset,
                expected: live,
                left: writes.into(),
                done: Vec::new(),
            });
        }
        start
    }

    /// The preset export went out on this connection.
    pub(crate) fn grinder_apply_export_asked(&mut self) {
        self.grinder.apply.export = PresetExport::Asked;
    }

    /// The export answered with the grinder's presets.
    pub(crate) fn grinder_apply_presets(&mut self, presets: Vec<GrinderPreset>) {
        self.grinder.apply.export = PresetExport::Known(presets);
    }

    /// An export asked for whose slot is free again with no presets came
    /// back failed (unreadable, rejected or unanswered): the driver doesn't
    /// retry it.
    fn grinder_apply_check_export(&mut self) {
        if self.grinder.apply.export == PresetExport::Asked
            && let Some(driver) = &self.grinder.driver
            && driver.may_write() != Err(GrinderWriteRefused::Busy)
        {
            self.grinder.apply.export = PresetExport::Failed;
        }
    }
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;
