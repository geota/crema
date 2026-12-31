//! "Avoid Auto when dosing": a Bookoo in its automatic mode zeroes what stands
//! still on it, beans too. So the dose scale is switched to another mode when
//! it connects, or when the user turns the setting on. Any mode but the
//! automatic one is left alone.
//!
//! One try a link, on what the scale itself said its mode and its modes are.
//! It starts only while the scale is in the first mode it reported: another
//! one is somebody's pick, and stays. The writes are a shot's
//! [`TimerSwitch`]'s, mode commands only.

use std::time::Duration;

use de1_scale::ScaleConfigUpdate;
use de1_scale::bookoo::TimerSwitch;

use crate::{CoreOutput, CremaCore, dose_follow::push_dose_writes};

/// How long the scale has to say all its modes are on again before they are
/// turned on once more.
const SWITCH_WITHIN: Duration = Duration::from_secs(3);

/// The setting, and where its try on this link stands.
#[derive(Debug, Clone, Default)]
pub(crate) struct AvoidAuto {
    enabled: bool,
    link: Link,
}

/// What belongs to one link of the dose scale.
#[derive(Debug, Clone)]
struct Link {
    /// The try is still to come.
    due: bool,
    /// The mode and the set of modes the scale last said.
    said: Option<(u8, u8)>,
    /// The try under way, and when it began.
    switch: Option<(TimerSwitch, Duration)>,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            due: true,
            said: None,
            switch: None,
        }
    }
}

impl AvoidAuto {
    /// The dose scale connected, or its link dropped.
    pub(crate) fn new_link(&mut self) {
        self.link = Link::default();
    }
}

impl CremaCore {
    /// "Avoid Auto when dosing" on or off. Turned on with the dose scale
    /// connected, the scale is asked for its mode, and the answer has it
    /// switched.
    pub fn set_dose_avoid_auto_enabled(&mut self, enabled: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        let state = &mut self.dose_follow.avoid_auto;
        let turned_on = enabled && !state.enabled;
        state.enabled = enabled;
        if !turned_on {
            return out;
        }
        state.link.due = true;
        // Before the connect queries, theirs brings the answer.
        if self.dose_scale.config_queried
            && self.dose_scale_takes_writes()
            && let Some(query) = self
                .dose_scale
                .codec
                .as_ref()
                .filter(|scale| scale.capabilities().avoid_auto.is_some())
                .and_then(de1_scale::Scale::query_settings_command)
        {
            self.dose_follow.avoid_auto.link.said = None;
            push_dose_writes(&mut out, [query]);
        }
        out
    }

    /// What the dose scale said of its settings: its mode takes the try on.
    pub(crate) fn avoid_auto_reported(
        &mut self,
        response: &ScaleConfigUpdate,
        out: &mut CoreOutput,
    ) {
        if let ScaleConfigUpdate::Settings {
            active_mode,
            enabled_modes,
            ..
        } = *response
        {
            let link = &mut self.dose_follow.avoid_auto.link;
            if let Some((switch, _)) = &mut link.switch {
                let writes = switch.reported(active_mode, enabled_modes);
                push_dose_writes(out, writes.into_iter().map(Vec::from));
            }
            if link.said.is_some_and(|(mode, _)| mode != active_mode) {
                link.due = false;
            }
            link.said = Some((active_mode, enabled_modes));
        }
        self.avoid_auto_step(out);
    }

    /// Begin the try once the firmware and the mode are known and no recipe
    /// run weighs on the dose scale; end one the scale left unanswered.
    pub(crate) fn avoid_auto_step(&mut self, out: &mut CoreOutput) {
        if !self.dose_scale_takes_writes() {
            return;
        }
        let now = self.clock;
        let held = self.run_on_dose_scale();
        let state = &mut self.dose_follow.avoid_auto;
        let link = &mut state.link;
        if let Some((switch, _)) = link
            .switch
            .take_if(|(_, at)| now.saturating_sub(*at) >= SWITCH_WITHIN)
        {
            push_dose_writes(out, switch.end().into_iter().map(Vec::from));
        }
        if !state.enabled || !link.due || held {
            return;
        }
        if let Some((mode, set)) = link.said
            && let Some(mut switch) = self
                .dose_scale
                .codec
                .as_ref()
                .and_then(|scale| scale.leave_auto(set))
        {
            link.due = false;
            let writes = switch.reported(mode, set);
            if !writes.is_empty() {
                link.switch = Some((switch, now));
                push_dose_writes(out, writes.into_iter().map(Vec::from));
            }
        }
    }

    /// Whether a write to the dose scale goes out now: its link is up, and
    /// this isn't a mirror or a firmware flash, which hold writes.
    pub(crate) fn dose_scale_takes_writes(&self) -> bool {
        !self.dose_scale.link_down && !self.read_only && !self.firmware_locks_writes()
    }
}
