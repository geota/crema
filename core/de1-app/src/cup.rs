//! This cup (#659, settings-layering §2.4): the one-off changes for the next
//! cup, the profile they were set on, the dose reading, and when they end.
//!
//! The rule is [`de1_domain::cup_end`]'s pure state machine; this module runs
//! it on the core's own events, so both shells get one lifecycle:
//!
//! - **Set.** [`CremaCore::set_cup_value`] sets or clears one value at a
//!   time, normalised against the active profile (a change equal to the
//!   profile's own is no change). There is no all-fields setter, so a shell
//!   can't pin values it never touched (#662's Android payload).
//! - **Applied.** While the cup's profile is the desired one, its changes go
//!   over the shell's Quick Controls into the desired profile
//!   ([`CremaCore::set_desired_profile`]): the upload, the stop targets and
//!   the shot's dose lock all see them. A maintenance profile (`Cleaning`,
//!   `Calibrate`) sets the cup aside: its run applies none of them.
//! - **Ended.** A kept shot (`ShotCompleted`, disposition `Record`), Save
//!   ([`CremaCore::cup_saved`]), Reset ([`CremaCore::reset_cup`], or ↺ on the
//!   last value) and a profile change each end the cup with
//!   [`Event::CupEnded`]; [`CremaCore::undo_cup_end`] restores it. An aborted
//!   shot, a pick that keeps the profile, the DE1 sleeping (O3) and a reload
//!   leave it.
//! - **Persisted.** Every change emits [`Event::CupChanged`]; the shell saves
//!   [`CremaCore::cup_json`] and seeds it back with
//!   [`CremaCore::load_cup_json`].

use std::time::Duration;

use de1_domain::{
    BeverageType, CremaProfile, CupChanges, CupEvent, CupField, CupState, ShotDisposition,
    cup_dose, normalize_cup_changes,
};

use crate::{CoreOutput, CremaCore, Event, duration_to_ms};

/// A `Cleaning` or `Calibrate` profile: it sets the cup aside.
fn is_maintenance(profile: &CremaProfile) -> bool {
    matches!(
        profile.beverage_type,
        BeverageType::Cleaning | BeverageType::Calibrate
    )
}

/// The cup as persisted: the Undo set lives only until the next end or shot
/// start, so it isn't kept across a restart.
fn persisted(cup: &CupState) -> CupState {
    CupState {
        last_ended: None,
        ..cup.clone()
    }
}

impl CremaCore {
    /// Set (`Some`) or clear (`None`, ↺) one of this cup's values, on the
    /// profile now desired. Clearing the last value is a Reset
    /// ([`Event::CupEnded`]); a value equal to the profile's own is no change.
    /// The desired profile, its upload and the stop targets follow at once.
    pub fn set_cup_value(
        &mut self,
        field: CupField,
        value: Option<f32>,
        now: Duration,
    ) -> CoreOutput {
        let profile_id = self.desired_profile_id();
        self.cup_event(
            &CupEvent::SetValue {
                field,
                value,
                profile_id,
                now_ms: duration_to_ms(now),
            },
            now,
        )
    }

    /// The JSON face of [`set_cup_value`](Self::set_cup_value) the bridges
    /// export: `field` is a `CupField` spelling (`"dose"`, `"yield"`,
    /// `"ratio"`, `"brewTemp"`, `"preinf"`). An unknown field comes back as
    /// one [`Event::DecodeError`] and changes nothing.
    pub fn set_cup_value_json(
        &mut self,
        field: &str,
        value: Option<f32>,
        now_ms: u64,
    ) -> CoreOutput {
        match serde_json::from_value::<CupField>(serde_json::Value::String(field.to_owned())) {
            Ok(field) => self.set_cup_value(field, value, crate::ms_to_duration(now_ms)),
            Err(e) => CoreOutput {
                events: vec![Event::DecodeError {
                    message: format!("cup field {field:?}: {e}"),
                }],
                commands: Vec::new(),
            },
        }
    }

    /// The dose scale weighed `g` grams for this cup (#664 calls it). The
    /// newer of it and a typed dose wins; a kept shot spends it.
    pub fn set_cup_dose_reading(&mut self, g: f32, now: Duration) -> CoreOutput {
        self.cup_event(
            &CupEvent::Weigh {
                g,
                now_ms: duration_to_ms(now),
            },
            now,
        )
    }

    /// Reset all of this cup's changes (reason `Reset`, with Undo).
    pub fn reset_cup(&mut self, now: Duration) -> CoreOutput {
        self.cup_event(&CupEvent::Reset, now)
    }

    /// Save wrote this cup's changes to their owner: end the cup (reason
    /// `Saved`). Call after the write.
    pub fn cup_saved(&mut self, now: Duration) -> CoreOutput {
        self.cup_event(&CupEvent::Saved, now)
    }

    /// Restore the set the last end cleared (kept until the next end or the
    /// next shot start). After a profile change, the shell picks the old
    /// profile back as well; the order doesn't matter.
    pub fn undo_cup_end(&mut self, now: Duration) -> CoreOutput {
        self.cup_event(&CupEvent::Undo, now)
    }

    /// This cup as a JSON `CupState`, for the shell to persist on each
    /// [`Event::CupChanged`] until the cup ends.
    pub fn cup_json(&self) -> String {
        serde_json::to_string(&persisted(&self.cup)).unwrap_or_else(|_| "{}".to_owned())
    }

    /// This cup as it is now.
    pub fn cup(&self) -> &CupState {
        &self.cup
    }

    /// Seed this cup from its persisted blob (`None` = nothing stored). An
    /// unparsable blob starts an empty cup: the changes are one-offs, so
    /// losing them loses no stored data. The desired profile follows.
    pub fn load_cup_json(&mut self, json: Option<&str>, now: Duration) -> CoreOutput {
        self.cup = json
            .and_then(|j| serde_json::from_str::<CupState>(j).ok())
            .map(|c| persisted(&c))
            .unwrap_or_default();
        let mut out = CoreOutput::default();
        self.refresh_cup_targets(now, &mut out);
        out
    }

    fn desired_profile_id(&self) -> Option<String> {
        self.profile_sync
            .desired_profile()
            .map(|(p, _)| p.id.clone())
    }

    /// Apply `event` to the cup: emit its end and [`Event::CupChanged`] when
    /// the persisted cup changed, then let the desired profile follow.
    fn cup_event(&mut self, event: &CupEvent, now: Duration) -> CoreOutput {
        self.clock = self.clock.max(now);
        let mut out = CoreOutput::default();
        let before = persisted(&self.cup);
        if let Some(ended) = self.cup.apply(event) {
            out.events.push(Event::CupEnded {
                reason: ended.reason,
                ended: ended.ended,
            });
        }
        if let Some(profile) = self.profile_sync.desired_profile().map(|(p, _)| p.clone()) {
            self.normalize_cup(&profile);
        }
        if persisted(&self.cup) != before {
            out.events.push(Event::CupChanged);
            self.refresh_cup_targets(now, &mut out);
        }
        out
    }

    /// Re-apply the desired profile with the cup's changes, so the upload
    /// and the stop targets follow the cup.
    fn refresh_cup_targets(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(profile) = self.profile_sync.desired_profile().map(|(p, _)| p.clone()) else {
            return;
        };
        let shell = self.shell_qc;
        let o = self.set_desired_profile_settling(Some(&profile), &shell, now, true);
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }

    /// Normalise the cup's changes against `profile` when they apply to it:
    /// a change equal to the profile's own is dropped, judged at the dose
    /// that will run (#735). A typed dose stays while it is older than a
    /// reading, or typed over one.
    fn normalize_cup(&mut self, profile: &CremaProfile) {
        let cup = &mut self.cup;
        if cup.changes.is_empty() || cup.profile_id.as_deref() != Some(profile.id.as_str()) {
            return;
        }
        let reading = cup.dose_reading.filter(|r| !r.spent);
        let won = cup_dose(cup.changes.dose, cup.dose_typed_at_ms, reading.as_ref());
        let mut n = normalize_cup_changes(
            profile,
            &CupChanges {
                dose: won.map(|(g, _)| g),
                ..cup.changes
            },
        );
        n.dose = match won {
            Some((_, true)) => cup.changes.dose,
            Some((g, false)) => n.dose.or(reading.map(|_| g)),
            None => None,
        };
        if n.dose.is_none() {
            cup.dose_typed_at_ms = None;
        }
        cup.changes = n;
        if cup.changes.is_empty() {
            cup.profile_id = None;
            cup.dose_typed_at_ms = None;
            cup.changed_at_ms = None;
        }
    }

    /// The desired profile changed (or was re-sent): a different profile
    /// ends the cup, a maintenance one sets it aside, the same one
    /// re-normalises it (an edit of the active profile). Called by
    /// [`set_desired_profile`](Self::set_desired_profile) before it adopts.
    pub(crate) fn cup_profile_picked(
        &mut self,
        profile: Option<&CremaProfile>,
        out: &mut CoreOutput,
    ) {
        let before = persisted(&self.cup);
        if let Some(ended) = self.cup.apply(&CupEvent::ProfilePicked {
            profile_id: profile.map(|p| p.id.clone()),
            maintenance: profile.is_some_and(is_maintenance),
        }) {
            out.events.push(Event::CupEnded {
                reason: ended.reason,
                ended: ended.ended,
            });
        }
        if let Some(p) = profile {
            self.normalize_cup(p);
        }
        if persisted(&self.cup) != before {
            out.events.push(Event::CupChanged);
        }
    }

    /// The Quick Controls the desired `profile` runs with: this cup's
    /// changes over the shell's, while the cup applies to it. The yield
    /// and ratio move as one (one target at a time). A maintenance profile
    /// takes none of the cup's, not even its reading.
    pub(crate) fn cup_qc(&self, profile: Option<&CremaProfile>) -> CupChanges {
        self.cup_qc_over(profile, &self.shell_qc)
    }

    /// [`cup_qc`](Self::cup_qc) over the shell's Quick Controls `shell`
    /// (a start's, before they become the desired profile's).
    pub(crate) fn cup_qc_over(
        &self,
        profile: Option<&CremaProfile>,
        shell: &CupChanges,
    ) -> CupChanges {
        let shell = *shell;
        let Some(profile) = profile.filter(|p| !is_maintenance(p)) else {
            return shell;
        };
        let changes = if self.cup.applies_to(Some(profile.id.as_str())) {
            self.cup.changes
        } else {
            CupChanges::default()
        };
        let typed_at = self.cup.dose_typed_at_ms.filter(|_| changes.dose.is_some());
        let dose = cup_dose(changes.dose, typed_at, self.cup.dose_reading.as_ref())
            .map(|(g, _)| g)
            .or(shell.dose);
        let (yield_g, ratio) = if changes.yield_target().is_some() {
            (changes.yield_g, changes.ratio)
        } else {
            (shell.yield_g, shell.ratio)
        };
        CupChanges {
            dose,
            yield_g,
            ratio,
            brew_temp: changes.brew_temp.or(shell.brew_temp),
            preinf: changes.preinf.or(shell.preinf),
        }
    }

    /// A shot started: remember the profile it runs, for its end, and close
    /// the Undo window.
    pub(crate) fn cup_shot_started(&mut self) {
        self.shot_cup = Some(
            self.target_source()
                .map(|(p, _)| (Some(p.id.clone()), is_maintenance(p)))
                .unwrap_or((None, false)),
        );
        self.cup.apply(&CupEvent::ShotStarted);
    }

    /// A shot completed with `disposition`: a kept shot on the cup's profile
    /// ends the cup (reason `Done`) and spends the reading.
    pub(crate) fn cup_shot_completed(
        &mut self,
        disposition: ShotDisposition,
        now: Duration,
        out: &mut CoreOutput,
    ) {
        let (profile_id, maintenance) = self.shot_cup.take().unwrap_or((None, false));
        let o = self.cup_event(
            &CupEvent::ShotCompleted {
                disposition,
                profile_id,
                maintenance,
            },
            now,
        );
        out.events.extend(o.events);
        out.commands.extend(o.commands);
    }
}
