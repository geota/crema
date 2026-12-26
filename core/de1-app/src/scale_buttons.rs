//! A press of a button on the scale itself, mapped to an action
//! (`scale-buttons.md`, #672).
//!
//! The scale's codec decodes the press (`Scale::parse_button`: the Skale II's
//! button characteristic, the Decent Scale's `0xAA` frame). The core then:
//!
//! 1. **Ignores it on a read-only mirror.** Only the hub's core dispatches;
//!    a remote shows the hub's outcome from the relayed event.
//! 2. **Debounces it**: the same `(button, long)` within
//!    [`BUTTON_DEBOUNCE`] is one press (a Skale can repeat a frame). Per
//!    button, so presses of two buttons 300 ms apart are both handled.
//! 3. **Looks it up** in the map ([`de1_domain::resolve_button_action`]),
//!    keyed by the scale's model, its role (always the cup until dual scale),
//!    the button, a long press and the context (`Manual` while a guided brew
//!    runs or is paused, else `Any`). A long press counts as a short one
//!    until the scale's layout says long presses are verified.
//! 4. **Runs it through the existing request methods**, so every gate is the
//!    one the app's own control uses: [`tare_scale`](CremaCore::tare_scale),
//!    [`start_shot`](CremaCore::start_shot) with the desired profile (the shot
//!    the Coffee button would start), [`request_machine_state`]
//!    (CremaCore::request_machine_state) and
//!    [`cancel_maintenance`](CremaCore::cancel_maintenance).
//! 5. **Reports** [`Event::ScaleButtonPressed`] (the activity log)
//!    and [`Event::ScaleButtonAction`] with the outcome and the pill's
//!    sentence.
//!
//! **Next step** (`recipes-unified.md` §3.11) is the Next of the recipe
//! running on this device, made here: on a hand step it moves the run on, as
//! the screen's own Next does. A machine step waiting for its flow refuses it
//! ("Press Steam on the machine, or Skip on screen"), so a stray press never
//! skips the milk; so does a paused step. While the DE1 runs a flow it does
//! nothing and shows nothing: that step ends itself.
//!
//! **While the DE1 sleeps** only Wake / sleep acts, and Next step on a running
//! recipe that doesn't use the DE1 (a pour-over), which leaves the LCD lit;
//! every other action is refused (`Asleep`). A Decent Scale lights its LCD on
//! a press, so the core turns it off again [`LCD_REDISABLE_DELAY`] later, as
//! de1app does (`bluetooth.tcl:3141`, `after 1000 decentscale_disable_lcd`) —
//! unless the press woke the DE1, or it woke since. Sleep is refused while anything
//! pours, during a maintenance cycle, and in Refill on firmware that would
//! latch it.
//!
//! **In a guided brew** (armed, running or paused) a press never starts a
//! shot, and while it runs or is paused it doesn't tare: the app's own
//! controls refuse both there. Nor does a press start one while a recipe is
//! only picked on Brew ([`CremaCore::set_picked_recipe_json`]): Manual shows
//! no Coffee button. A press still stops a shot in all of these.
//!
//! **Start / stop shot** starts only from Idle, awake, with no profile upload,
//! firmware flash or maintenance cycle running, under the app's start policy
//! ([`CremaCore::start_policy`] is `AppStart`: never on a machine that starts
//! shots only from its group head, nor before its `GhcInfo` is read, #653),
//! and with no [`StartRefusal`]: a press never starts a shot the app's own
//! Start couldn't. It never wakes the DE1. In Espresso, or while a start
//! is pending, it stops, as the Coffee button does; that stop is recorded as
//! [`StopReason::ScaleButton`], stored as a manual stop with
//! `stop_by_scale_button`.

use std::time::Duration;

use de1_domain::is_run_now_state;
use de1_domain::{
    ButtonAction, ButtonContext, ButtonMapEntry, RunPhase, ScaleRole, StopReason, needs_de1,
    resolve_button_action,
};
use de1_protocol::{MachineState, sleep_request_latches_in_refill};
use de1_scale::{ButtonKind, ButtonPress, TimerCommand};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::recipe_session::{RECIPE_HAS_ENDED, RecipeActionError, STILL_SAVING};
use crate::shot_start::{StartOrigin, StartRefusal};
use crate::{CoreOutput, CremaCore, Event, duration_to_ms};

/// The same `(button, long)` again within this is the same press.
pub const BUTTON_DEBOUNCE: Duration = Duration::from_millis(400);

/// How long after a press on a sleeping DE1 the scale's LCD is turned off
/// again (de1app `after 1000 decentscale_disable_lcd 0`).
pub const LCD_REDISABLE_DELAY: Duration = Duration::from_millis(1_000);

/// Why a press did nothing.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum ButtonRefusal {
    /// The DE1 sleeps: only Wake / sleep acts, and Next step on a recipe that
    /// doesn't use the DE1.
    Asleep,
    /// The DE1 isn't connected (start, wake / sleep).
    NotConnected,
    /// Tare while a shot pours (the app's `TareRefusedMidShot`).
    MidShot,
    /// Tare while hot water pours (the app's `TareRefusedHotWater`).
    HotWaterPouring,
    /// Sleep while the DE1 pours or a start is pending.
    Pouring,
    /// Start: the machine isn't Idle.
    NotIdle,
    /// Start: a profile upload is running.
    UploadingProfile,
    /// A firmware update holds the link.
    FirmwareUpdate,
    /// Start: a maintenance cycle is running.
    Maintenance,
    /// Start: no profile is selected.
    NoProfile,
    /// Start: the start itself was refused, for the Coffee button's reason.
    Start {
        /// Why.
        refusal: StartRefusal,
    },
    /// Next step outside a guided brew.
    NotInRecipe,
    /// Next step on a step that doesn't take it: a machine step waiting for
    /// its flow, or a paused one.
    Step {
        /// The recipe's own words.
        message: String,
    },
    /// Next step while the DE1 runs a flow: nothing shows.
    StepRunning,
    /// Start while a guided brew is armed, running or paused: the app hides
    /// its Coffee button there.
    InRecipe,
    /// Start while a recipe is picked on Brew but not armed: Manual shows no
    /// Coffee button (#700).
    RecipePicked,
    /// Tare while a guided brew runs or is paused: the app's own tare
    /// refuses it there, since the brew's targets would shift.
    TareInRecipe,
    /// Sleep during a maintenance cycle, or in Refill on firmware that would
    /// latch the request and sleep after the refill.
    Busy,
    /// Stop what's running with nothing running.
    NothingRunning,
    /// Scale timer on a scale without one.
    NoTimer,
}

impl ButtonRefusal {
    /// The pill's sentence.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Asleep => "The DE1 is asleep".to_owned(),
            Self::NotConnected => "The DE1 isn’t connected".to_owned(),
            Self::MidShot => "Can’t tare while a shot pours".to_owned(),
            Self::HotWaterPouring => "Can’t tare while hot water pours".to_owned(),
            Self::Pouring => "Can’t sleep while the DE1 pours".to_owned(),
            Self::NotIdle => "Can’t start shot · the DE1 isn’t ready".to_owned(),
            Self::UploadingProfile => "Can’t start shot · Uploading profile…".to_owned(),
            Self::FirmwareUpdate => "Not during a firmware update".to_owned(),
            Self::Maintenance => "Can’t start shot · a cleaning cycle is running".to_owned(),
            Self::NoProfile => "Can’t start shot · no profile selected".to_owned(),
            Self::Start { refusal } => refusal.message(),
            Self::NotInRecipe => "Next step does nothing here".to_owned(),
            Self::Step { message } => message.clone(),
            Self::StepRunning => "The machine is running this step".to_owned(),
            Self::InRecipe => "Can’t start a shot during a recipe".to_owned(),
            Self::RecipePicked => "A recipe is picked · Pick a profile to start a shot".to_owned(),
            Self::TareInRecipe => "Can’t tare mid-brew · the targets would shift".to_owned(),
            Self::Busy => "Can’t sleep while the DE1 is busy".to_owned(),
            Self::NothingRunning => "Nothing is running".to_owned(),
            Self::NoTimer => "This scale has no timer".to_owned(),
        }
    }
}

/// What a press did.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
pub enum ButtonOutcome {
    /// The action ran.
    Done,
    /// The action was refused.
    Refused {
        /// Why.
        reason: ButtonRefusal,
    },
    /// The press has no mapping and its default does nothing.
    Unmapped,
}

/// The scale-button state: the map, the debounce, the scale timer's toggle
/// and a pending LCD-off. Kept across a [`reset`](CremaCore::reset): the map
/// is the user's, the rest belongs to the scale link.
#[derive(Debug, Default)]
pub(crate) struct ScaleButtons {
    /// The stored map (`CommonSettings::scale_buttons`).
    pub(crate) map: Vec<ButtonMapEntry>,
    /// When each `(button, long)` was last handled.
    last: Vec<((u8, bool), Duration)>,
    /// The last timer command to this scale was a start: a press's, a shot's
    /// or the app's ([`CremaCore::push_timer_command`]).
    pub(crate) timer_running: bool,
    /// When to turn the scale's LCD off again.
    lcd_off_at: Option<Duration>,
}

impl ScaleButtons {
    /// A press of `(button, long)` at `now` repeats one handled within
    /// [`BUTTON_DEBOUNCE`]; otherwise it is recorded as handled.
    pub(crate) fn debounced(&mut self, button: u8, long: bool, now: Duration) -> bool {
        let key = (button, long);
        if let Some((_, at)) = self.last.iter_mut().find(|(k, _)| *k == key) {
            if now.saturating_sub(*at) < BUTTON_DEBOUNCE {
                return true;
            }
            *at = now;
        } else {
            self.last.push((key, now));
        }
        false
    }

    /// A new scale link: its presses, timer and LCD start fresh.
    pub(crate) fn scale_changed(&mut self) {
        self.last.clear();
        self.timer_running = false;
        self.lcd_off_at = None;
    }

    /// The pending LCD-off, for the core's next deadline.
    pub(crate) fn deadline(&self) -> Option<Duration> {
        self.lcd_off_at
    }
}

/// A button's name for the pill: "Circle", "Square", "O", "[]".
fn button_name(kind: Option<ButtonKind>, button: u8) -> &'static str {
    match (kind, button) {
        (Some(ButtonKind::OSquare), 1) => "O",
        (Some(ButtonKind::OSquare), _) => "[]",
        (_, 1) => "Circle",
        _ => "Square",
    }
}

impl CremaCore {
    /// Replace the scale-button map (`CommonSettings::scale_buttons`). Call
    /// it at startup, on every edit and after a restore. Kept across a
    /// [`reset`](Self::reset).
    pub fn set_scale_buttons(&mut self, entries: Vec<ButtonMapEntry>) {
        self.scale_buttons.map = entries;
    }

    /// [`set_scale_buttons`](Self::set_scale_buttons) from a JSON array of
    /// `ButtonMapEntry`, for the bridges.
    ///
    /// # Errors
    ///
    /// A message when the JSON doesn't parse; the map is left as it was.
    pub fn set_scale_buttons_json(&mut self, json: &str) -> Result<(), String> {
        let entries = serde_json::from_str::<Vec<ButtonMapEntry>>(json)
            .map_err(|e| format!("scale buttons JSON parse failed: {e}"))?;
        self.set_scale_buttons(entries);
        Ok(())
    }

    /// A decoded press — see the module docs.
    pub(crate) fn on_scale_button(
        &mut self,
        press: ButtonPress,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        if self.read_only {
            return;
        }
        let Some(scale) = self.scale.codec.as_ref() else {
            return;
        };
        let layout = scale.capabilities().buttons;
        let long = press.long && layout.is_some_and(|l| l.long_press);
        if self.scale_buttons.debounced(press.button, long, now) {
            return;
        }
        out.events.push(Event::ScaleButtonPressed {
            button: press.button,
        });
        let redisables_lcd = scale.redisables_lcd_after_press();
        let model = scale.label();
        let context = if self.brew_session_live() {
            ButtonContext::Manual
        } else {
            ButtonContext::Any
        };
        let resolved = resolve_button_action(
            &self.scale_buttons.map,
            model,
            ScaleRole::Cup,
            press.button,
            long,
            context,
        );
        let asleep = self.de1_asleep();
        let hands_free = resolved.action == ButtonAction::NextStep && self.recipe_without_de1();
        let (outcome, message) = match resolved.action {
            ButtonAction::Nothing if resolved.stored => (ButtonOutcome::Done, None),
            ButtonAction::Nothing => (
                ButtonOutcome::Unmapped,
                Some(format!(
                    "{} does nothing yet",
                    button_name(layout.map(|l| l.kind), press.button)
                )),
            ),
            ButtonAction::WakeSleep => self.button_wake_sleep(asleep, out),
            ButtonAction::NextStep if hands_free => self.button_next_step(out),
            _ if asleep => (
                ButtonOutcome::Refused {
                    reason: ButtonRefusal::Asleep,
                },
                Some(ButtonRefusal::Asleep.message()),
            ),
            ButtonAction::NextStep => self.button_next_step(out),
            action => self.run_button_action(action, out),
        };
        // A press that woke the DE1 leaves the LCD to the Idle transition.
        let woke = resolved.action == ButtonAction::WakeSleep && outcome == ButtonOutcome::Done;
        // One for a hand brew leaves it lit: the scale is being read.
        if asleep && redisables_lcd && !woke && !hands_free {
            self.scale_buttons.lcd_off_at = Some(now + LCD_REDISABLE_DELAY);
            self.emit_wake(out);
        }
        out.events.push(Event::ScaleButtonAction {
            role: ScaleRole::Cup,
            button: press.button,
            long,
            action: resolved.action,
            outcome,
            message,
        });
    }

    /// The pending LCD-off falls due (from [`on_tick`](Self::on_tick)).
    pub(crate) fn drive_scale_buttons(&mut self, now: Duration, out: &mut CoreOutput) {
        if self.scale_buttons.lcd_off_at.is_some_and(|at| now >= at) {
            self.scale_buttons.lcd_off_at = None;
            // Only while the DE1 still sleeps: woken since, its Idle
            // transition turned the LCD on for use.
            if !self.read_only
                && self.de1_asleep()
                && let Ok(off) = self.disable_scale_lcd()
            {
                out.commands.extend(off.commands);
            }
        }
    }

    /// A guided brew session is running or paused.
    pub(crate) fn brew_session_live(&self) -> bool {
        self.user_session
            .recipe_run
            .as_ref()
            .is_some_and(|s| matches!(s.phase(), RunPhase::Running | RunPhase::Paused))
    }

    /// The recipe running (or paused) on this device doesn't use the DE1, so
    /// its Next step has nothing to do with the DE1's sleep.
    fn recipe_without_de1(&self) -> bool {
        self.brew_session_live()
            && self
                .user_session
                .recipe_run
                .as_ref()
                .is_some_and(|run| !needs_de1(run.doc()))
    }

    /// Sleep would interrupt a maintenance cycle, or be latched by older
    /// firmware in Refill and sent after it (the idle-sleep timer's rule,
    /// `sleep_request_latches_in_refill`).
    pub(crate) fn sleep_blocked(&self) -> bool {
        let Some(info) = self.last_state else {
            return false;
        };
        self.maintenance_in_progress()
            || is_run_now_state(info.state)
            || sleep_request_latches_in_refill(
                info.state,
                info.substate,
                self.de1_firmware_build,
                self.de1_machine_model,
            )
    }

    /// The DE1 is connected and asleep.
    pub(crate) fn de1_asleep(&self) -> bool {
        matches!(
            self.last_state.map(|info| info.state),
            Some(MachineState::Sleep | MachineState::GoingToSleep)
        )
    }

    /// Run an action on an awake (or absent) DE1.
    fn run_button_action(
        &mut self,
        action: ButtonAction,
        out: &mut CoreOutput,
    ) -> (ButtonOutcome, Option<String>) {
        let done = match action {
            ButtonAction::Tare => self.button_tare(out),
            ButtonAction::StartStopShot => self.button_start_stop(out),
            ButtonAction::StopRunning => self.button_stop_running(out),
            ButtonAction::ScaleTimer => self.button_scale_timer(out),
            // Handled by the caller.
            ButtonAction::WakeSleep | ButtonAction::NextStep | ButtonAction::Nothing => Ok(""),
        };
        Self::outcome(done)
    }

    pub(crate) fn outcome(
        done: Result<&'static str, ButtonRefusal>,
    ) -> (ButtonOutcome, Option<String>) {
        match done {
            Ok(message) => (ButtonOutcome::Done, Some(message.to_owned())),
            Err(reason) => {
                let message = reason.message();
                (ButtonOutcome::Refused { reason }, Some(message))
            }
        }
    }

    /// Next step on the recipe this device runs (see the module docs).
    fn button_next_step(&mut self, out: &mut CoreOutput) -> (ButtonOutcome, Option<String>) {
        if self.brew_session_live() && self.flow_lock().is_some() {
            let reason = ButtonRefusal::StepRunning;
            return (ButtonOutcome::Refused { reason }, None);
        }
        Self::outcome(self.recipe_next_by_button(out))
    }

    fn recipe_next_by_button(
        &mut self,
        out: &mut CoreOutput,
    ) -> Result<&'static str, ButtonRefusal> {
        let step = |message: String| ButtonRefusal::Step { message };
        let Some(run) = self
            .user_session
            .recipe_run
            .as_ref()
            .filter(|_| self.brew_session_live())
        else {
            return Err(ButtonRefusal::NotInRecipe);
        };
        let (next, refusal) = run.next_here();
        if self.recipe_close_waits() {
            return Err(step(RECIPE_HAS_ENDED.to_owned()));
        }
        if let Some(message) = refusal {
            return Err(step(message));
        }
        let moved = if self.user_session.recipe_attribution {
            let at = self.recipe_now(self.clock);
            self.recipe_action_queued(next, at).map_err(|e| match e {
                RecipeActionError::Refused(message) => step(message),
                RecipeActionError::Failed(_) => step(STILL_SAVING.to_owned()),
            })?
        } else {
            self.brew_session_skip(duration_to_ms(self.clock))
        };
        out.events.extend(moved.events);
        out.commands.extend(moved.commands);
        Ok("Next step")
    }

    fn button_tare(&mut self, out: &mut CoreOutput) -> Result<&'static str, ButtonRefusal> {
        // The app's own tare in a guided brew only before it runs.
        if self.brew_session_live() {
            return Err(ButtonRefusal::TareInRecipe);
        }
        // `tare_scale` refuses it mid-shot and while hot water pours, with
        // its own event.
        let tare = self.tare_scale();
        let refusal = tare.events.iter().find_map(|e| match e {
            Event::TareRefusedMidShot => Some(ButtonRefusal::MidShot),
            Event::TareRefusedHotWater => Some(ButtonRefusal::HotWaterPouring),
            _ => None,
        });
        out.events.extend(tare.events);
        out.commands.extend(tare.commands);
        refusal.map_or(Ok("Tared"), Err)
    }

    pub(crate) fn button_start_stop(
        &mut self,
        out: &mut CoreOutput,
    ) -> Result<&'static str, ButtonRefusal> {
        // Before any refusal: a press is a Stop for the water to come (#864).
        if self.follow_may_start() {
            self.stop_by_button(out);
            return Ok("Hot water stopped");
        }
        self.cancel_water_follow();
        if self.firmware_locks_writes() {
            return Err(ButtonRefusal::FirmwareUpdate);
        }
        let state = self.last_state.map(|info| info.state);
        if state == Some(MachineState::Espresso) || self.shot_starting() {
            let starting = state != Some(MachineState::Espresso);
            self.stop_by_button(out);
            return Ok(if starting {
                "Shot start cancelled"
            } else {
                "Shot stopped"
            });
        }
        if self.user_session.recipe_run.as_ref().is_some_and(|s| {
            matches!(
                s.phase(),
                RunPhase::Armed | RunPhase::Running | RunPhase::Paused
            )
        }) {
            return Err(ButtonRefusal::InRecipe);
        }
        if self.recipe_picked {
            return Err(ButtonRefusal::RecipePicked);
        }
        if self.maintenance_in_progress() {
            return Err(ButtonRefusal::Maintenance);
        }
        match state {
            None => return Err(ButtonRefusal::NotConnected),
            Some(MachineState::Idle) => {}
            Some(_) => return Err(ButtonRefusal::NotIdle),
        }
        if self.profile_upload_in_progress() {
            return Err(ButtonRefusal::UploadingProfile);
        }
        let Some(profile) = self.profile_sync.desired_profile().map(|(p, _)| p.clone()) else {
            return Err(ButtonRefusal::NoProfile);
        };
        // Sends like any tap, on every machine (#808). decaid's device notes
        // suggest checking the GHC before a scale-button start; the owner
        // chose one behaviour for every start (2026-12-05).
        let result = self.start_shot_for(&profile, None, self.clock, None, StartOrigin::Here);
        out.events.extend(result.output.events);
        out.commands.extend(result.output.commands);
        match result.refusal {
            None if result.accepted => Ok("Shot started"),
            Some(refusal) => Err(ButtonRefusal::Start { refusal }),
            None => Err(ButtonRefusal::NotIdle),
        }
    }

    pub(crate) fn button_stop_running(
        &mut self,
        out: &mut CoreOutput,
    ) -> Result<&'static str, ButtonRefusal> {
        // Before any refusal, as above.
        if self.follow_may_start() {
            self.stop_by_button(out);
            return Ok("Hot water stopped");
        }
        self.cancel_water_follow();
        if self.firmware_locks_writes() {
            return Err(ButtonRefusal::FirmwareUpdate);
        }
        if self.maintenance_in_progress() {
            let cancel = self.cancel_maintenance();
            out.events.extend(cancel.events);
            out.commands.extend(cancel.commands);
            return Ok("Cycle stopped");
        }
        let state = self.last_state.map(|info| info.state);
        let message = match state {
            Some(MachineState::Espresso) => "Shot stopped",
            Some(MachineState::Steam) => "Steam stopped",
            Some(MachineState::HotWater) => "Hot water stopped",
            Some(MachineState::HotWaterRinse) => "Flush stopped",
            _ if self.shot_starting() => "Shot start cancelled",
            _ => return Err(ButtonRefusal::NothingRunning),
        };
        self.stop_by_button(out);
        Ok(message)
    }

    /// The app's Stop, recorded as the scale button's on a running shot.
    fn stop_by_button(&mut self, out: &mut CoreOutput) {
        if self.last_state.map(|info| info.state) == Some(MachineState::Espresso)
            && self.shot_started.is_some()
            && !self.stop_in_hand()
        {
            self.shot_stop_reason.get_or_insert(StopReason::ScaleButton);
        }
        let stop = self.request_machine_state(MachineState::Idle);
        out.events.extend(stop.events);
        out.commands.extend(stop.commands);
    }

    fn button_scale_timer(&mut self, out: &mut CoreOutput) -> Result<&'static str, ButtonRefusal> {
        let Some(scale) = self.scale.codec.as_ref() else {
            return Err(ButtonRefusal::NoTimer);
        };
        if scale.timer(TimerCommand::Start).is_none() {
            return Err(ButtonRefusal::NoTimer);
        }
        // de1app's [] button: stop a running timer, else reset and start it
        // (`bluetooth.tcl:3149-3156`). A shot's start and stop count too.
        let running = self.scale_buttons.timer_running;
        if running {
            self.push_timer_command(TimerCommand::Stop, out);
        } else {
            self.push_timer_command(TimerCommand::Reset, out);
            self.push_timer_command(TimerCommand::Start, out);
        }
        Ok(if running {
            "Scale timer stopped"
        } else {
            "Scale timer started"
        })
    }

    /// Wake / sleep, as the power button: the one-way wake to a sleeping
    /// DE1, Sleep puts an awake one to sleep — not while anything pours or a
    /// start is pending.
    pub(crate) fn button_wake_sleep(
        &mut self,
        asleep: bool,
        out: &mut CoreOutput,
    ) -> (ButtonOutcome, Option<String>) {
        let done = if self.firmware_locks_writes() {
            Err(ButtonRefusal::FirmwareUpdate)
        } else if self.last_state.is_none() {
            Err(ButtonRefusal::NotConnected)
        } else if asleep {
            let wake = self.request_wake().out;
            out.events.extend(wake.events);
            out.commands.extend(wake.commands);
            Ok("Waking the DE1")
        } else if self.shot_starting()
            || self
                .last_state
                .is_some_and(|info| info.state.is_flow_state())
        {
            Err(ButtonRefusal::Pouring)
        } else if self.sleep_blocked() {
            Err(ButtonRefusal::Busy)
        } else {
            let sleep = self.request_machine_state(MachineState::Sleep);
            out.events.extend(sleep.events);
            out.commands.extend(sleep.commands);
            Ok("The DE1 is going to sleep")
        };
        Self::outcome(done)
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::idle_sleep::IdleSleepInput;
    use de1_domain::{
        BrewDefaults, ConnectSweepSettings, CremaProfile, CupChanges, ShotCaptureContext,
        blank_profile,
    };
    use de1_protocol::requested_state;

    use super::*;
    use crate::{Command, Source, WriteTarget};

    const IDLE: [u8; 2] = [2, 0];
    const SLEEP: [u8; 2] = [0, 0];

    const ESPRESSO: [u8; 2] = [4, 5];
    const STEAM: [u8; 2] = [5, 7];
    const DESCALE: [u8; 2] = [10, 0];
    const SAMPLE: [u8; 19] = [
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, 0x03, 0x96,
    ];

    /// A connected, idle, settled core (model known, the connect sweep run)
    /// with a Skale II, stop-on-weight off.
    fn core() -> CremaCore {
        let mut core = CremaCore::new_app_start(1);
        core.set_stop_on_weight(false);
        core.idle_sleep(IdleSleepInput::Link { ready: true }, 1_000);
        let _ = core.on_notification(Source::De1State, &IDLE, 1_000);
        let _ = core.connect_sweep(&ConnectSweepSettings::default(), 1_000);
        core.connect_scale("Skale", &[]);
        core
    }

    fn report(core: &mut CremaCore, packet: [u8; 2], at_ms: u64) -> CoreOutput {
        core.on_notification(Source::De1State, &packet, at_ms)
    }

    fn press(core: &mut CremaCore, button: u8, at_ms: u64) -> CoreOutput {
        core.on_notification(Source::ScaleButton, &[button], at_ms)
    }

    fn map(core: &mut CremaCore, button: u8, context: ButtonContext, action: ButtonAction) {
        let mut entries = core.scale_buttons.map.clone();
        entries.push(ButtonMapEntry {
            model: "Skale II".to_owned(),
            role: ScaleRole::Cup,
            button,
            long: false,
            context,
            action,
        });
        core.set_scale_buttons(entries);
    }

    /// The `(action, outcome)` of each `ScaleButtonAction` in `out`.
    fn actions(out: &CoreOutput) -> Vec<(ButtonAction, ButtonOutcome)> {
        out.events
            .iter()
            .filter_map(|e| match e {
                Event::ScaleButtonAction {
                    action, outcome, ..
                } => Some((*action, outcome.clone())),
                _ => None,
            })
            .collect()
    }

    fn refused(action: ButtonAction, reason: ButtonRefusal) -> Vec<(ButtonAction, ButtonOutcome)> {
        vec![(action, ButtonOutcome::Refused { reason })]
    }

    fn done(action: ButtonAction) -> Vec<(ButtonAction, ButtonOutcome)> {
        vec![(action, ButtonOutcome::Done)]
    }

    fn message(out: &CoreOutput) -> Option<String> {
        out.events.iter().find_map(|e| match e {
            Event::ScaleButtonAction { message, .. } => message.clone(),
            _ => None,
        })
    }

    fn scale_writes(out: &CoreOutput) -> Vec<Vec<u8>> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteScale { data } => Some(data.clone()),
                _ => None,
            })
            .collect()
    }

    fn profile(yield_out: f32) -> CremaProfile {
        let mut p = blank_profile(&BrewDefaults::default());
        p.yield_out = yield_out;
        p
    }

    /// Ack every profile write in `writes` at `at_ms`.
    fn ack(core: &mut CremaCore, writes: &CoreOutput, at_ms: u64) {
        for c in &writes.commands {
            if let Command::WriteCharacteristic { target, data, .. } = c {
                let source = match target {
                    WriteTarget::De1ProfileHeader => Source::De1HeaderAck,
                    WriteTarget::De1ProfileFrame => Source::De1FrameAck,
                    _ => continue,
                };
                let _ = core.on_notification(source, data, at_ms);
            }
        }
    }

    /// `core()` whose DE1 already holds a desired profile, with square mapped
    /// to Start / stop shot.
    fn ready_to_start() -> CremaCore {
        let mut core = core();
        let _ = core.set_desired_profile(
            Some(&profile(36.0)),
            &CupChanges::default(),
            Duration::from_millis(1_000),
        );
        // The upload waits out the dial's settle.
        let up = core.on_tick(1_600);
        ack(&mut core, &up, 1_700);
        assert!(!core.profile_upload_in_progress(), "the profile is in");
        map(
            &mut core,
            2,
            ButtonContext::Any,
            ButtonAction::StartStopShot,
        );
        core
    }

    fn brew_recipe_json() -> String {
        r#"{
            "id": "recipe:test", "name": "Test V60", "method": "pourover",
            "doseG": 15.0, "waterG": 250.0,
            "steps": [
                {"kind": "pour", "targetWaterG": 50.0, "advance": "auto"},
                {"kind": "wait", "durationS": 30, "advance": "auto"}
            ],
            "favourite": false, "createdAt": 0, "updatedAt": 0
        }"#
        .to_owned()
    }

    #[test]
    fn same_button_within_400_ms_debounced() {
        let mut core = core();
        assert_eq!(
            actions(&press(&mut core, 1, 2_000)),
            done(ButtonAction::Tare)
        );
        let repeat = press(&mut core, 1, 2_399);
        assert!(repeat.events.is_empty(), "a repeat is the same press");
        assert!(repeat.commands.is_empty());
        // 400 ms after the last handled press it counts again.
        assert_eq!(
            actions(&press(&mut core, 1, 2_400)),
            done(ButtonAction::Tare)
        );
    }

    #[test]
    fn different_buttons_300_ms_apart_both_handled() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::ScaleTimer);
        assert_eq!(
            actions(&press(&mut core, 1, 2_000)),
            done(ButtonAction::Tare)
        );
        assert_eq!(
            actions(&press(&mut core, 2, 2_300)),
            done(ButtonAction::ScaleTimer)
        );
    }

    #[test]
    fn defaults_tare_and_nothing() {
        let mut core = core();
        let circle = press(&mut core, 1, 2_000);
        assert_eq!(actions(&circle), done(ButtonAction::Tare));
        assert_eq!(
            scale_writes(&circle),
            vec![vec![de1_scale::skale::CMD_TARE]]
        );
        assert_eq!(message(&circle).as_deref(), Some("Tared"));
        // The press is logged too.
        assert!(
            circle
                .events
                .contains(&Event::ScaleButtonPressed { button: 1 })
        );
        let square = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&square),
            vec![(ButtonAction::Nothing, ButtonOutcome::Unmapped)]
        );
        assert_eq!(message(&square).as_deref(), Some("Square does nothing yet"));
        assert!(square.commands.is_empty());
        // A stored Nothing is the user's choice: done, and nothing to show.
        map(&mut core, 2, ButtonContext::Any, ButtonAction::Nothing);
        let chosen = press(&mut core, 2, 4_000);
        assert_eq!(actions(&chosen), done(ButtonAction::Nothing));
        assert_eq!(message(&chosen), None);
    }

    #[test]
    fn manual_context_overrides_any() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::ScaleTimer);
        map(&mut core, 2, ButtonContext::Manual, ButtonAction::NextStep);
        assert_eq!(
            actions(&press(&mut core, 2, 2_000)),
            done(ButtonAction::ScaleTimer)
        );
        let _ = core.brew_session_arm(&brew_recipe_json(), false);
        // Armed is not running yet: still Any.
        assert_eq!(
            actions(&press(&mut core, 2, 3_000)),
            done(ButtonAction::ScaleTimer)
        );
        let _ = core.brew_session_begin(3_500);
        let next = press(&mut core, 2, 4_000);
        assert_eq!(actions(&next), done(ButtonAction::NextStep));
        // Paused still counts as during the recipe, but moves nothing on.
        let _ = core.brew_session_pause(4_100);
        let paused = press(&mut core, 2, 5_000);
        assert_eq!(
            message(&paused).as_deref(),
            Some("It's paused \u{b7} Resume first")
        );
        let [(ButtonAction::NextStep, ButtonOutcome::Refused { .. })] = actions(&paused)[..] else {
            panic!("refused: {paused:?}");
        };
    }

    #[test]
    fn next_step_outside_a_recipe_does_nothing() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::NextStep);
        let out = press(&mut core, 2, 2_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::NextStep, ButtonRefusal::NotInRecipe)
        );
    }

    #[test]
    fn start_starts_the_desired_profile_from_idle() {
        let mut core = ready_to_start();
        let out = press(&mut core, 2, 3_000);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
        assert_eq!(message(&out).as_deref(), Some("Shot started"));
        assert!(core.shot_starting());
        assert_eq!(
            out.state_requests(),
            vec![requested_state(MachineState::Espresso)]
        );
    }

    /// X82: a press while the DE1 is away starts nothing, then or once it's
    /// back with the profile in; the next press does.
    #[test]
    fn a_press_while_the_de1_is_away_starts_nothing_once_it_is_back() {
        let mut core = ready_to_start();
        let _ = core.de1_link_lost();
        let out = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&out),
            refused(
                ButtonAction::StartStopShot,
                ButtonRefusal::Start {
                    refusal: crate::StartRefusal::NotConnected
                }
            )
        );
        assert!(!core.shot_starting());
        let start = requested_state(MachineState::Espresso);
        let mut outs = vec![report(&mut core, [2, 0], 5_000)];
        outs.push(core.connect_sweep(&de1_domain::ConnectSweepSettings::default(), 5_010));
        for t in (5_100..20_000).step_by(100) {
            let up = core.on_tick(t);
            ack(&mut core, &up, t + 10);
            outs.push(up);
        }
        assert!(!core.profile_upload_in_progress(), "the profile is in");
        assert!(outs.iter().all(|o| !o.state_requests().contains(&start)));
        let out = press(&mut core, 2, 21_000);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
    }

    /// A press while the DE1 is away mid-shot is still a Stop.
    #[test]
    fn a_press_while_the_de1_is_away_still_stops_the_shot() {
        let mut core = ready_to_start();
        let _ = report(&mut core, [4, 5], 2_000);
        let _ = core.de1_link_lost();
        let out = press(&mut core, 2, 3_000);
        assert_eq!(message(&out).as_deref(), Some("Shot stopped"));
        let mut stops = 0;
        let _ = report(&mut core, [4, 5], 5_000);
        for t in (5_100..9_000).step_by(100) {
            let stop = requested_state(MachineState::Idle);
            stops += usize::from(core.on_tick(t).state_requests().contains(&stop));
        }
        assert!(stops > 0, "sent once it's back");
    }

    #[test]
    fn start_refused_asleep_never_wakes() {
        let mut core = ready_to_start();
        let _ = report(&mut core, SLEEP, 2_000);
        let out = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::StartStopShot, ButtonRefusal::Asleep)
        );
        assert!(out.state_requests().is_empty(), "never wakes the DE1");
        assert!(!core.shot_starting());
    }

    #[test]
    fn start_refused_during_upload() {
        let mut core = core();
        map(
            &mut core,
            2,
            ButtonContext::Any,
            ButtonAction::StartStopShot,
        );
        let _ = core.set_desired_profile(
            Some(&profile(36.0)),
            &CupChanges::default(),
            Duration::from_millis(1_000),
        );
        let _ = core.on_tick(1_600);
        assert!(core.profile_upload_in_progress());
        let out = press(&mut core, 2, 1_700);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::StartStopShot, ButtonRefusal::UploadingProfile)
        );
        assert_eq!(
            message(&out).as_deref(),
            Some("Can’t start shot · Uploading profile…")
        );
        assert!(!core.shot_starting());
    }

    #[test]
    fn start_obeys_the_coffee_buttons_start_policy() {
        // Require-scale on, a weight stop, and no fresh scale reading: the
        // start's own refusal, word for word.
        let mut core = ready_to_start();
        core.set_stop_on_weight(true);
        core.set_start_settings(false, true, false);
        let out = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&out),
            refused(
                ButtonAction::StartStopShot,
                ButtonRefusal::Start {
                    refusal: StartRefusal::ScaleRequired
                }
            )
        );
        assert_eq!(message(&out), Some(StartRefusal::ScaleRequired.message()));
        assert!(out.state_requests().is_empty());
    }

    /// #808: a press starts on a GHC-required machine and before the GhcInfo
    /// read, as the Coffee button does: the request lights Espresso on the
    /// group head, or starts the shot on a machine that takes the app's start.
    #[test]
    fn a_press_starts_under_every_policy() {
        for ghc in [Some(3), None, Some(4)] {
            let mut core = ready_to_start();
            core.de1_ghc_info = ghc;
            assert_eq!(
                actions(&press(&mut core, 2, 3_000)),
                done(ButtonAction::StartStopShot),
                "GhcInfo {ghc:?}"
            );
            assert!(core.shot_starting(), "GhcInfo {ghc:?}");
        }
    }

    /// A press starts a shot exactly when the app's own Start would, over
    /// every GhcInfo value in the policy table: always (#808).
    #[test]
    fn a_press_starts_only_what_the_coffee_button_could() {
        for ghc in [
            None,
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(8),
            Some(u32::MAX),
        ] {
            let mut by_button = ready_to_start();
            by_button.de1_ghc_info = ghc;
            let mut by_app = ready_to_start();
            by_app.de1_ghc_info = ghc;
            let pressed = press(&mut by_button, 2, 3_000);
            // The Coffee button's start: the same desired profile.
            let (desired, qc) = by_app
                .profile_sync
                .desired_profile()
                .map(|(p, qc)| (p.clone(), *qc))
                .expect("a desired profile");
            let started = by_app.start_shot(&desired, &qc, Duration::from_millis(3_000));
            let button_started = actions(&pressed) == done(ButtonAction::StartStopShot);
            assert_eq!(button_started, started.accepted, "GhcInfo {ghc:?}");
            assert_eq!(
                by_button.shot_starting(),
                by_app.shot_starting(),
                "GhcInfo {ghc:?}"
            );
            assert_eq!(
                pressed.state_requests(),
                started.output.state_requests(),
                "GhcInfo {ghc:?}: the same writes"
            );
            assert!(
                button_started,
                "GhcInfo {ghc:?}: every policy starts (#808)"
            );
        }
    }

    /// The policy never blocks a stop: a shot started at the group head of a
    /// GHC-required machine still stops from the scale.
    #[test]
    fn a_ghc_required_machine_still_stops_from_the_scale() {
        let mut core = ready_to_start();
        core.de1_ghc_info = Some(3);
        let _ = report(&mut core, ESPRESSO, 3_000);
        let out = press(&mut core, 2, 3_500);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
        assert_eq!(message(&out).as_deref(), Some("Shot stopped"));
        assert!(
            out.commands.iter().any(|c| matches!(c, Command::Stop)),
            "the stop goes out"
        );
    }

    #[test]
    fn start_refused_during_a_firmware_flash_maintenance_or_away_from_idle() {
        let mut core = ready_to_start();
        core.firmware_lock_override = true;
        assert_eq!(
            actions(&press(&mut core, 2, 3_000)),
            refused(ButtonAction::StartStopShot, ButtonRefusal::FirmwareUpdate)
        );
        core.firmware_lock_override = false;
        let _ = report(&mut core, DESCALE, 3_500);
        assert!(core.maintenance_in_progress());
        assert_eq!(
            actions(&press(&mut core, 2, 4_000)),
            refused(ButtonAction::StartStopShot, ButtonRefusal::Maintenance)
        );
        let _ = report(&mut core, STEAM, 4_500);
        assert_eq!(
            actions(&press(&mut core, 2, 5_000)),
            refused(ButtonAction::StartStopShot, ButtonRefusal::NotIdle)
        );
        assert!(!core.shot_starting());
    }

    #[test]
    fn start_refused_with_no_profile() {
        let mut core = core();
        map(
            &mut core,
            2,
            ButtonContext::Any,
            ButtonAction::StartStopShot,
        );
        assert_eq!(
            actions(&press(&mut core, 2, 2_000)),
            refused(ButtonAction::StartStopShot, ButtonRefusal::NoProfile)
        );
    }

    #[test]
    fn a_press_while_starting_cancels_the_start() {
        // The shot lock: a second press doesn't start a second shot; like the
        // Coffee button reading Stop, it stops the pending start.
        let mut core = ready_to_start();
        assert_eq!(
            actions(&press(&mut core, 2, 3_000)),
            done(ButtonAction::StartStopShot)
        );
        assert!(core.shot_starting());
        let out = press(&mut core, 2, 4_000);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
        assert_eq!(message(&out).as_deref(), Some("Shot start cancelled"));
        assert!(!core.shot_starting());
    }

    #[test]
    fn stop_records_scale_button_reason() {
        let mut core = ready_to_start();
        let _ = report(&mut core, ESPRESSO, 3_000);
        for (i, frame) in (1u64..).zip([0u8, 2, 2, 3]) {
            let mut s = SAMPLE;
            s[17] = frame;
            let _ = core.on_notification(Source::De1ShotSample, &s, 3_000 + 250 * i);
        }
        let out = press(&mut core, 2, 4_200);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
        assert_eq!(message(&out).as_deref(), Some("Shot stopped"));
        assert!(
            out.commands.iter().any(|c| matches!(c, Command::Stop)),
            "the app's Stop goes out"
        );
        let _ = report(&mut core, IDLE, 5_000);
        let shot = core
            .take_stored_shot(ShotCaptureContext {
                completed_at: 1_700_000_000_000,
                ..ShotCaptureContext::default()
            })
            .expect("a shot");
        // Stored as the manual stop older builds parse, plus the flag.
        assert_eq!(shot.stop_reason, None);
        assert!(shot.stop_by_scale_button);
        let json = serde_json::to_value(&shot).unwrap();
        assert_eq!(json["stopByScaleButton"], serde_json::json!(true));
        assert!(
            json.get("stopReason")
                .is_none_or(serde_json::Value::is_null),
            "no value an older build can't parse: {:?}",
            json.get("stopReason")
        );
        let back: de1_domain::StoredShot = serde_json::from_value(json).unwrap();
        assert!(back.stop_by_scale_button);
        assert_eq!(back.stop_reason, None);
    }

    #[test]
    fn start_refused_during_a_recipe_but_stop_still_works() {
        // Armed: the Manual tab hides the Coffee button already.
        let mut core = ready_to_start();
        let _ = core.brew_session_arm(&brew_recipe_json(), false);
        let out = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::StartStopShot, ButtonRefusal::InRecipe)
        );
        assert!(out.state_requests().is_empty());
        assert!(!core.shot_starting());
        // Running.
        let _ = core.brew_session_begin(3_500);
        let out = press(&mut core, 2, 4_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::StartStopShot, ButtonRefusal::InRecipe)
        );
        assert!(out.state_requests().is_empty());
        // A shot the group head started is still stopped by a press.
        let _ = report(&mut core, ESPRESSO, 4_500);
        let out = press(&mut core, 2, 5_000);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
        assert!(out.commands.iter().any(|c| matches!(c, Command::Stop)));
    }

    /// #700: a recipe picked on Brew, not armed, shows no Coffee button, so a
    /// press starts no shot; it still stops one. A profile pick, or a pick
    /// whose recipe is gone, frees the button.
    #[test]
    fn start_refused_while_a_recipe_is_picked_but_stop_still_works() {
        // A hand brew with a dose, and one whose dose the scale never takes.
        let mut undosed: serde_json::Value = serde_json::from_str(&picked_json()).unwrap();
        undosed.as_object_mut().unwrap().remove("brew");
        for doc in [picked_json(), undosed.to_string()] {
            let mut core = ready_to_start();
            let _ = core.set_picked_recipe_json(Some(&doc), 2_500).unwrap();
            let out = press(&mut core, 2, 3_000);
            assert_eq!(
                actions(&out),
                refused(ButtonAction::StartStopShot, ButtonRefusal::RecipePicked)
            );
            assert!(out.state_requests().is_empty());
            assert!(!core.shot_starting());
            // A shot the group head started is still stopped by a press.
            let _ = report(&mut core, ESPRESSO, 3_500);
            let out = press(&mut core, 2, 4_000);
            assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
            assert!(out.commands.iter().any(|c| matches!(c, Command::Stop)));
        }
        let mut core = ready_to_start();
        let _ = core
            .set_picked_recipe_json(Some(&picked_json()), 2_500)
            .unwrap();
        let _ = core.set_picked_recipe_json(None, 2_600).unwrap();
        let out = press(&mut core, 2, 3_000);
        assert_eq!(actions(&out), done(ButtonAction::StartStopShot));
        assert!(core.shot_starting());
    }

    /// The pick is the user's, not the link's: a reconnect keeps it.
    #[test]
    fn a_reset_keeps_the_pick_that_refuses_a_start() {
        let mut core = ready_to_start();
        let _ = core
            .set_picked_recipe_json(Some(&picked_json()), 2_500)
            .unwrap();
        let _ = core.reset();
        let _ = report(&mut core, IDLE, 3_000);
        let out = press(&mut core, 2, 4_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::StartStopShot, ButtonRefusal::RecipePicked)
        );
    }

    fn picked_json() -> String {
        serde_json::json!({
            "v": 1, "id": "recipe:two", "name": "Example two",
            "steps": [{"id": "s_pour0000", "kind": "pour", "advance": "manual",
                       "target": {"mode": "total", "g": 240, "on": "cupScale"}}],
            "brew": {"method": "pourover", "doseG": 15, "water": {"mode": "ratio", "value": 16}},
            "createdAt": 1, "updatedAt": 1
        })
        .to_string()
    }

    #[test]
    fn tare_refused_mid_guided_brew() {
        let mut core = core();
        let _ = core.brew_session_arm(&brew_recipe_json(), false);
        // Armed: tare before the brew, as the app's own tare allows.
        assert_eq!(
            actions(&press(&mut core, 1, 2_000)),
            done(ButtonAction::Tare)
        );
        let _ = core.brew_session_begin(2_500);
        for (at, pause) in [(3_000, false), (4_000, true)] {
            if pause {
                let _ = core.brew_session_pause(3_500);
            }
            let out = press(&mut core, 1, at);
            assert_eq!(
                actions(&out),
                refused(ButtonAction::Tare, ButtonRefusal::TareInRecipe),
                "paused {pause}"
            );
            assert!(scale_writes(&out).is_empty(), "paused {pause}");
        }
    }

    #[test]
    fn sleep_refused_during_maintenance() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::WakeSleep);
        for (i, packet) in [DESCALE, [18, 0], [20, 0], [16, 0]].into_iter().enumerate() {
            let at = 2_000 + 1_000 * i as u64;
            let _ = report(&mut core, packet, at);
            let out = press(&mut core, 2, at + 500);
            assert_eq!(
                actions(&out),
                refused(ButtonAction::WakeSleep, ButtonRefusal::Busy),
                "{packet:?}"
            );
            assert!(out.state_requests().is_empty(), "{packet:?}");
        }
        // A cycle held for preheat in Idle (the cold workaround: unread
        // firmware and GhcInfo, heating) blocks it too.
        core.set_ghc_info_for_test(None);
        let _ = report(&mut core, [2, 1], 7_000);
        let _ = core.request_machine_state(MachineState::Descale);
        assert!(core.maintenance_in_progress(), "held for preheat");
        assert_eq!(
            actions(&press(&mut core, 2, 8_000)),
            refused(ButtonAction::WakeSleep, ButtonRefusal::Busy)
        );
    }

    #[test]
    fn sleep_refused_where_the_refill_latches_it() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::WakeSleep);
        core.de1_firmware_build = Some(1300);
        let _ = report(&mut core, [17, 0], 2_000);
        let out = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::WakeSleep, ButtonRefusal::Busy)
        );
        assert!(out.state_requests().is_empty());
        // Newer firmware sleeps from Refill.
        core.de1_firmware_build = Some(1400);
        let out = press(&mut core, 2, 4_000);
        assert_eq!(actions(&out), done(ButtonAction::WakeSleep));
        assert_eq!(
            out.state_requests(),
            vec![requested_state(MachineState::Sleep)]
        );
    }

    #[test]
    fn decent_lcd_left_on_after_a_wake() {
        let frame = |button: u8| {
            let mut f = [0x03, 0xAA, button, 0x01, 0x00, 0x00, 0x00];
            f[6] = f[..6].iter().fold(0, |a, b| a ^ b);
            f
        };
        // A press that wakes the DE1 schedules no LCD-off.
        let mut core = core();
        core.connect_scale("Decent Scale", &[]);
        core.set_scale_buttons(vec![ButtonMapEntry {
            model: "Decent Scale".to_owned(),
            role: ScaleRole::Cup,
            button: 2,
            long: false,
            context: ButtonContext::Any,
            action: ButtonAction::WakeSleep,
        }]);
        let _ = report(&mut core, SLEEP, 2_000);
        let wake = core.on_notification(Source::ScaleWeight, &frame(2), 3_000);
        assert_eq!(actions(&wake), done(ButtonAction::WakeSleep));
        assert!(core.scale_buttons.deadline().is_none());
        let _ = report(&mut core, IDLE, 3_300);
        assert!(scale_writes(&core.on_tick(4_500)).is_empty());
        // A refused press while asleep schedules one, but a wake before it
        // falls due cancels the write.
        let _ = report(&mut core, SLEEP, 5_000);
        let _ = core.on_notification(Source::ScaleWeight, &frame(1), 6_000);
        assert!(core.scale_buttons.deadline().is_some());
        let _ = report(&mut core, IDLE, 6_500);
        assert!(
            !scale_writes(&core.on_tick(7_000))
                .contains(&de1_scale::decent_scale::LCD_DISABLE.to_vec()),
            "never turns off the LCD of an awake DE1"
        );
    }

    #[test]
    fn stop_whats_running_stops_flows_and_never_starts() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::StopRunning);
        assert_eq!(
            actions(&press(&mut core, 2, 2_000)),
            refused(ButtonAction::StopRunning, ButtonRefusal::NothingRunning)
        );
        let _ = report(&mut core, STEAM, 2_500);
        let out = press(&mut core, 2, 3_000);
        assert_eq!(actions(&out), done(ButtonAction::StopRunning));
        assert_eq!(message(&out).as_deref(), Some("Steam stopped"));
        assert!(!out.commands.is_empty(), "the stop goes out");
        assert!(
            !out.state_requests()
                .contains(&requested_state(MachineState::Espresso))
        );
    }

    #[test]
    fn stop_whats_running_cancels_maintenance() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::StopRunning);
        let _ = report(&mut core, DESCALE, 3_500);
        assert!(core.maintenance_in_progress());
        let out = press(&mut core, 2, 3_000);
        assert_eq!(actions(&out), done(ButtonAction::StopRunning));
        assert_eq!(message(&out).as_deref(), Some("Cycle stopped"));
        // cancel_maintenance's Idle request; the cycle ends when the machine
        // leaves it.
        assert_eq!(
            out.state_requests(),
            vec![requested_state(MachineState::Idle)]
        );
        let _ = report(&mut core, IDLE, 4_000);
        assert!(!core.maintenance_in_progress());
    }

    #[test]
    fn sleep_refused_mid_shot() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::WakeSleep);
        let _ = report(&mut core, ESPRESSO, 2_000);
        let out = press(&mut core, 2, 3_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::WakeSleep, ButtonRefusal::Pouring)
        );
        assert!(out.state_requests().is_empty());
        // From Idle it sleeps.
        let _ = report(&mut core, IDLE, 4_000);
        let out = press(&mut core, 2, 5_000);
        assert_eq!(actions(&out), done(ButtonAction::WakeSleep));
        assert_eq!(
            out.state_requests(),
            vec![requested_state(MachineState::Sleep)]
        );
    }

    #[test]
    fn asleep_only_wake_acts() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::WakeSleep);
        let _ = report(&mut core, SLEEP, 2_000);
        // Tare (circle's default) is refused while the DE1 sleeps.
        let tare = press(&mut core, 1, 3_000);
        assert_eq!(
            actions(&tare),
            refused(ButtonAction::Tare, ButtonRefusal::Asleep)
        );
        assert!(tare.commands.is_empty());
        for (action, at) in [
            (ButtonAction::StartStopShot, 4_000),
            (ButtonAction::StopRunning, 5_000),
            (ButtonAction::NextStep, 6_000),
            (ButtonAction::ScaleTimer, 7_000),
        ] {
            map(&mut core, 1, ButtonContext::Any, action);
            let out = press(&mut core, 1, at);
            assert_eq!(
                actions(&out),
                refused(action, ButtonRefusal::Asleep),
                "{action:?}"
            );
            assert!(out.commands.is_empty(), "{action:?}");
        }
        let wake = press(&mut core, 2, 20_000);
        assert_eq!(actions(&wake), done(ButtonAction::WakeSleep));
        assert_eq!(message(&wake).as_deref(), Some("Waking the DE1"));
        assert_eq!(
            wake.state_requests(),
            vec![requested_state(MachineState::Idle)]
        );
    }

    #[test]
    fn decent_lcd_redisabled_after_press_while_asleep() {
        let mut core = core();
        core.connect_scale("Decent Scale", &[]);
        let frame = |button: u8| {
            let mut f = [0x03, 0xAA, button, 0x01, 0x00, 0x00, 0x00];
            f[6] = f[..6].iter().fold(0, |a, b| a ^ b);
            f
        };
        // Awake: a press doesn't touch the LCD.
        let awake = core.on_notification(Source::ScaleWeight, &frame(1), 2_000);
        assert_eq!(actions(&awake), done(ButtonAction::Tare));
        assert!(core.scale_buttons.deadline().is_none());
        let _ = report(&mut core, SLEEP, 3_000);
        let out = core.on_notification(Source::ScaleWeight, &frame(1), 4_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::Tare, ButtonRefusal::Asleep)
        );
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::WakeAt { at_ms } if (*at_ms - 5_000.0).abs() < 1.0)),
            "a tick is asked for at the LCD-off"
        );
        assert!(scale_writes(&core.on_tick(4_900)).is_empty(), "not yet");
        assert_eq!(
            scale_writes(&core.on_tick(5_000)),
            vec![de1_scale::decent_scale::LCD_DISABLE.to_vec()]
        );
        assert!(scale_writes(&core.on_tick(6_000)).is_empty(), "once");
    }

    #[test]
    fn decent_button_frame_never_reaches_the_weight_parse() {
        let mut core = core();
        core.connect_scale("Decent Scale", &[]);
        // Bytes 2-3 would read as 25.7 g.
        let mut f = [0x03, 0xAA, 0x01, 0x01, 0x00, 0x00, 0x00];
        f[6] = f[..6].iter().fold(0, |a, b| a ^ b);
        let out = core.on_notification(Source::ScaleWeight, &f, 2_000);
        assert_eq!(actions(&out), done(ButtonAction::Tare));
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, Event::ScaleReading { .. })),
            "no weight from a button frame"
        );
        assert_eq!(core.scale.last_reading_g, None);
    }

    #[test]
    fn a_long_press_acts_as_short_until_verified() {
        let mut core = core();
        core.connect_scale("Decent Scale", &[]);
        let mut f = [0x03, 0xAA, 0x01, 0x02, 0x00, 0x00, 0x00];
        f[6] = f[..6].iter().fold(0, |a, b| a ^ b);
        let out = core.on_notification(Source::ScaleWeight, &f, 2_000);
        assert_eq!(actions(&out), done(ButtonAction::Tare));
        assert!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::ScaleButtonAction { long: false, .. }))
        );
    }

    #[test]
    fn read_only_core_never_dispatches() {
        let mut core = ready_to_start();
        core.set_read_only(true);
        for (button, at) in [(1, 3_000), (2, 4_000)] {
            let out = press(&mut core, button, at);
            assert!(out.events.is_empty(), "button {button}: {:?}", out.events);
            assert!(out.commands.is_empty(), "button {button}");
        }
        assert!(!core.shot_starting());
    }

    #[test]
    fn tare_refused_while_hot_water_pours() {
        let mut core = core();
        let _ = report(&mut core, [6, 5], 2_000);
        let out = press(&mut core, 1, 3_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::Tare, ButtonRefusal::HotWaterPouring)
        );
        assert!(out.events.contains(&Event::TareRefusedHotWater));
        assert!(scale_writes(&out).is_empty(), "never reaches the scale");
        assert_eq!(
            message(&out).as_deref(),
            Some("Can’t tare while hot water pours")
        );
        let _ = report(&mut core, [2, 0], 4_000);
        assert_eq!(
            actions(&press(&mut core, 1, 5_000)),
            done(ButtonAction::Tare)
        );
    }

    #[test]
    fn tare_refused_mid_shot() {
        let mut core = core();
        let _ = report(&mut core, ESPRESSO, 2_000);
        let out = press(&mut core, 1, 3_000);
        assert_eq!(
            actions(&out),
            refused(ButtonAction::Tare, ButtonRefusal::MidShot)
        );
        assert!(out.events.contains(&Event::TareRefusedMidShot));
        assert!(scale_writes(&out).is_empty(), "never reaches the scale");
        assert_eq!(
            message(&out).as_deref(),
            Some("Can’t tare while a shot pours")
        );
    }

    #[test]
    fn scale_timer_toggles_start_and_stop() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::ScaleTimer);
        let start = press(&mut core, 2, 2_000);
        assert_eq!(message(&start).as_deref(), Some("Scale timer started"));
        assert_eq!(
            scale_writes(&start),
            vec![
                vec![de1_scale::skale::CMD_TIMER_RESET],
                vec![de1_scale::skale::CMD_TIMER_START]
            ]
        );
        let stop = press(&mut core, 2, 3_000);
        assert_eq!(message(&stop).as_deref(), Some("Scale timer stopped"));
        assert_eq!(
            scale_writes(&stop),
            vec![vec![de1_scale::skale::CMD_TIMER_STOP]]
        );
    }

    const T_RESET: u8 = de1_scale::skale::CMD_TIMER_RESET;
    const T_START: u8 = de1_scale::skale::CMD_TIMER_START;
    const T_STOP: u8 = de1_scale::skale::CMD_TIMER_STOP;
    const HEATING: [u8; 2] = [4, 1];

    /// `core()` with square mapped to the scale timer.
    fn timer_core() -> CremaCore {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::ScaleTimer);
        core
    }

    /// The timer button's press at `at_ms`: what the scale is sent, and the pill.
    fn timer_press(core: &mut CremaCore, at_ms: u64) -> (Vec<u8>, String) {
        let out = press(core, 2, at_ms);
        let sent = scale_writes(&out).concat();
        (sent, message(&out).expect("a message"))
    }

    fn starts() -> (Vec<u8>, String) {
        (vec![T_RESET, T_START], "Scale timer started".to_owned())
    }

    fn stops() -> (Vec<u8>, String) {
        (vec![T_STOP], "Scale timer stopped".to_owned())
    }

    /// #700: a shot's own start and stop count for the timer button.
    #[test]
    fn the_timer_button_follows_the_shot() {
        for auto_tare in [true, false] {
            let mut core = timer_core();
            core.set_auto_tare(auto_tare);
            let _ = report(&mut core, ESPRESSO, 3_000);
            assert_eq!(timer_press(&mut core, 5_000), stops(), "{auto_tare}");
            assert_eq!(timer_press(&mut core, 6_000), starts(), "{auto_tare}");
            let _ = report(&mut core, IDLE, 30_000);
            assert_eq!(timer_press(&mut core, 31_000), starts(), "{auto_tare}");
            // Started by the button, then a shot: its end stopped it.
            let _ = report(&mut core, ESPRESSO, 40_000);
            let _ = report(&mut core, IDLE, 70_000);
            assert_eq!(timer_press(&mut core, 71_000), starts(), "{auto_tare}");
            assert_eq!(timer_press(&mut core, 72_000), stops(), "{auto_tare}");
        }
    }

    /// The shot's reset, before first flow, leaves the timer at 0: a press starts it.
    #[test]
    fn the_timer_button_starts_while_a_shot_heats() {
        let mut core = timer_core();
        assert_eq!(timer_press(&mut core, 2_000), starts());
        let _ = report(&mut core, HEATING, 3_000);
        assert_eq!(timer_press(&mut core, 4_000), starts());
    }

    /// The DE1's link drops mid-shot: Crema stops the timer, so a press starts it.
    #[test]
    fn the_timer_button_starts_after_a_drop_mid_shot() {
        for reset in [false, true] {
            let mut core = timer_core();
            assert_eq!(timer_press(&mut core, 2_000), starts());
            let _ = report(&mut core, ESPRESSO, 3_000);
            let out = core.de1_link_lost();
            assert_eq!(scale_writes(&out), [[T_STOP]]);
            if reset {
                assert!(scale_writes(&core.reset()).is_empty());
            }
            assert_eq!(timer_press(&mut core, 5_000), starts());
            assert_eq!(timer_press(&mut core, 6_000), stops());
        }
    }

    /// Crema can't know a timer that kept running over a reconnect: start afresh.
    #[test]
    fn the_timer_button_starts_afresh_after_the_scale_reconnects() {
        for in_shot in [false, true] {
            let mut core = timer_core();
            if in_shot {
                let _ = report(&mut core, ESPRESSO, 3_000);
            } else {
                assert_eq!(timer_press(&mut core, 3_000), starts());
            }
            core.disconnect_scale();
            core.connect_scale("Skale", &[]);
            assert_eq!(timer_press(&mut core, 5_000), starts(), "{in_shot}");
        }
    }

    /// The app's timer buttons count too.
    #[test]
    fn the_timer_button_follows_the_apps_timer_commands() {
        let mut core = timer_core();
        let _ = core.start_timer();
        assert_eq!(timer_press(&mut core, 2_000), stops());
        let _ = core.start_timer();
        let _ = core.stop_timer();
        assert_eq!(timer_press(&mut core, 3_000), starts());
        let _ = core.reset_timer();
        assert_eq!(timer_press(&mut core, 4_000), starts());
    }

    /// The dose scale has no timer action, and its link and presses leave the
    /// cup scale's timer alone.
    #[test]
    fn the_dose_scale_never_touches_the_cup_timer() {
        let mut core = timer_core();
        let mut entries = core.scale_buttons.map.clone();
        entries.push(ButtonMapEntry {
            role: ScaleRole::Dose,
            ..entries[0].clone()
        });
        core.set_scale_buttons(entries);
        core.connect_dose_scale("Skale", &[]);
        assert_eq!(timer_press(&mut core, 2_000), starts());
        let out = core.on_notification(Source::DoseScaleButton, &[2], 3_000);
        assert!(out.commands.is_empty(), "{:?}", out.commands);
        core.disconnect_dose_scale();
        core.connect_dose_scale("Skale", &[]);
        assert_eq!(timer_press(&mut core, 4_000), stops(), "still running");
        // A shot's timer goes to the cup scale only.
        for (packet, at) in [(HEATING, 5_000), (ESPRESSO, 9_000), (IDLE, 40_000)] {
            let out = report(&mut core, packet, at);
            assert!(
                !out.commands
                    .iter()
                    .any(|c| matches!(c, Command::WriteDoseScale { .. })),
                "{:?}",
                out.commands
            );
        }
    }

    /// A Decent Scale frame: `body` and its XOR.
    fn decent(body: &[u8]) -> Vec<u8> {
        let mut frame = body.to_vec();
        frame.push(body.iter().fold(0, |x, b| x ^ b));
        frame
    }

    /// A press of the Decent Scale's [] as it arrives, with the weights.
    fn decent_press(core: &mut CremaCore, at_ms: u64) -> CoreOutput {
        let frame = decent(&[0x03, 0xAA, 0x02, 0x01, 0x00, 0x00]);
        core.on_notification(Source::ScaleWeight, &frame, at_ms)
    }

    /// `timer_core()` with a Decent Scale.
    fn decent_core() -> CremaCore {
        let mut core = timer_core();
        core.connect_scale("Decent Scale", &[]);
        let mut entries = core.scale_buttons.map.clone();
        entries[0].model = "Decent Scale".to_owned();
        core.set_scale_buttons(entries);
        core
    }

    /// 0.0 g from a Decent Scale of unknown firmware, which gets each command
    /// twice, or, `proven`, in v1.2's timestamped frame, which gets it once.
    fn decent_zero(proven: bool) -> Vec<u8> {
        if proven {
            decent(&[0x03, 0xCE, 0, 0, 1, 2, 3, 0, 0])
        } else {
            decent(&[0x03, 0xCE, 0, 0, 0, 0])
        }
    }

    /// Everything a whole shot sends the scale, each write with its time:
    /// `press` during it, if any, but without what the presses send.
    fn shot_writes(
        core: &mut CremaCore,
        zero_g: &[u8],
        press: Option<fn(&mut CremaCore, u64) -> CoreOutput>,
    ) -> Vec<(u64, Vec<u8>)> {
        let mut sent = Vec::new();
        let mut say = |at: u64, out: &CoreOutput| {
            sent.extend(scale_writes(out).into_iter().map(|w| (at, w)));
        };
        for at in (2_000..45_000).step_by(100) {
            let state = match at {
                3_000 => Some(HEATING),
                8_000 => Some([4, 4]),
                15_000 => Some(ESPRESSO),
                40_000 => Some(IDLE),
                _ => None,
            };
            if let Some(packet) = state {
                say(at, &report(core, packet, at));
            }
            let weight = core.on_notification(Source::ScaleWeight, zero_g, at + 10);
            say(at + 10, &weight);
            if let Some(press) = press
                && at % 5_000 == 1_000
            {
                let out = press(core, at + 20);
                assert!(!scale_writes(&out).is_empty(), "a press at {at} acts");
            }
        }
        sent
    }

    /// The button never changes the shot's own commands: the same list, with
    /// and without presses, as before the button followed the shot (#700).
    #[test]
    fn a_press_changes_none_of_the_shots_scale_commands() {
        for press in [
            None,
            Some((|core, at| press(core, 2, at)) as fn(&mut _, _) -> _),
        ] {
            for auto_tare in [true, false] {
                let mut core = timer_core();
                core.set_auto_tare(auto_tare);
                let sent = shot_writes(&mut core, &[1, 0, 0, 0, 0], press);
                let mut expected = vec![
                    (3_000, vec![0xD0]),
                    (3_310, vec![0x10]),
                    (8_000, vec![0xDD]),
                    // The LCD back on, then the timer's stop.
                    (40_000, vec![0xED]),
                    (40_000, vec![0xEC]),
                    (40_000, vec![0x03]),
                    (40_000, vec![0xD1]),
                ];
                if !auto_tare {
                    expected.remove(1);
                }
                assert_eq!(sent, expected, "auto-tare {auto_tare}");
            }
        }
    }

    /// The same on a Decent Scale, whether it gets each command twice or once.
    #[test]
    fn a_press_changes_none_of_the_shots_decent_scale_commands() {
        for press in [None, Some(decent_press as fn(&mut _, _) -> _)] {
            for (proven, copies) in [(false, 2), (true, 1)] {
                for auto_tare in [true, false] {
                    let mut core = decent_core();
                    core.set_auto_tare(auto_tare);
                    let sent = shot_writes(&mut core, &decent_zero(proven), press);
                    let mut expected = Vec::new();
                    let mut sends = |at: u64, frame: [u8; 7], times: usize| {
                        expected.extend(vec![(at, frame.to_vec()); times]);
                    };
                    sends(3_000, [0x03, 0x0B, 0x02, 0, 0, 0, 0x0A], copies);
                    if auto_tare {
                        sends(3_310, [0x03, 0x0F, 0xFD, 0, 0, 0, 0xF1], copies);
                    }
                    sends(8_000, [0x03, 0x0B, 0x03, 0, 0, 0, 0x0B], copies);
                    // The LCD back on, always once, then the timer's stop.
                    sends(40_000, [0x03, 0x0A, 0x01, 0x01, 0, 0x01, 0x08], 1);
                    sends(40_000, [0x03, 0x0B, 0, 0, 0, 0, 0x08], copies);
                    assert_eq!(sent, expected, "{copies} {auto_tare}");
                }
            }
        }
    }

    /// The Decent Scale's button follows the shot too, with its own frames.
    #[test]
    fn the_decent_timer_button_follows_the_shot() {
        for (proven, copies) in [(false, 2), (true, 1)] {
            let mut core = decent_core();
            let _ = core.on_notification(Source::ScaleWeight, &decent_zero(proven), 2_000);
            let stop = vec![vec![0x03, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x08]; copies];
            let mut start = vec![vec![0x03, 0x0B, 0x02, 0x00, 0x00, 0x00, 0x0A]; copies];
            start.extend(vec![vec![0x03, 0x0B, 0x03, 0x00, 0x00, 0x00, 0x0B]; copies]);
            let _ = report(&mut core, ESPRESSO, 3_000);
            assert_eq!(scale_writes(&decent_press(&mut core, 5_000)), stop);
            let _ = report(&mut core, IDLE, 30_000);
            assert_eq!(scale_writes(&decent_press(&mut core, 31_000)), start);
        }
    }

    #[test]
    fn the_map_survives_a_reset() {
        let mut core = core();
        map(&mut core, 2, ButtonContext::Any, ButtonAction::ScaleTimer);
        let _ = core.reset();
        assert_eq!(
            actions(&press(&mut core, 2, 2_000)),
            done(ButtonAction::ScaleTimer)
        );
    }

    #[test]
    fn the_map_json_is_validated() {
        let mut core = core();
        assert!(
            core.set_scale_buttons_json("[{\"model\":\"Skale II\"}]")
                .is_err()
        );
        assert!(
            core.set_scale_buttons_json(
                r#"[{"model":"Skale II","button":2,"action":"scaleTimer"}]"#
            )
            .is_ok()
        );
        assert_eq!(
            actions(&press(&mut core, 2, 2_000)),
            done(ButtonAction::ScaleTimer)
        );
    }
}
