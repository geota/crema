//! The weight estimate's learned retention (#675): the core's side of
//! [`de1_domain::retention_fit`].
//!
//! At each shot's start the estimate takes the machine's adopted model (the
//! fit from its weighed shots, when it predicts them better than Decenza's
//! default), else the default. The fit never lowers the retention below the
//! default's, so a stop on the learned estimate never fires earlier than on
//! the default's (see the domain module). Nothing is learned or used:
//!
//! - before the shell seeds the ledger, or after a blob that didn't parse;
//! - on a remote (its own ledger isn't the hub's): it shows the hub's model
//!   and row instead, from the relay snapshot (#747);
//! - on a machine Crema doesn't identify (no serial, a Bengle);
//! - while "Use defaults" is set, until "Learn again".
//!
//! The model is derived from the ledger on every use; only the "Use
//! defaults" flag is stored. Nothing here writes to the DE1.

use de1_domain::flow_cal_control::{ActiveProfile, from_milli, write_raw};
use de1_domain::flow_weight::{DECENZA_RETENTION, RetentionModel};
use de1_domain::retention_fit::{
    BASE_MAX_G, BASE_MIN_G, BlindBound, RetentionFit, RetentionSample, blind_bound, fit_retention,
    retention_samples,
};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::flow_cal_writes::FlowCalMachine;
use crate::{CoreOutput, CremaCore, Event};

/// The "Weight estimate model" row (#675).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionView {
    /// Whether the machine can learn (as flow calibration's).
    pub machine: FlowCalMachine,
    /// "Use defaults" is set.
    pub use_defaults: bool,
    /// The fit on this machine's weighed shots (the default's with none).
    pub fit: RetentionFit,
    /// The `base_g` the estimate uses now, grams.
    pub base_in_use_g: f32,
    /// The row's text.
    pub row: String,
    /// The row's button: "Use defaults", or "Learn again" after it.
    pub button: String,
    /// The button works here (not on a remote, a machine Crema doesn't
    /// identify, or with no ledger).
    pub button_enabled: bool,
    /// The toast after "Use defaults", with Undo ("Learn again").
    pub use_defaults_toast: String,
}

/// What a stored shot's estimate line adds for its model (#675, §9.6.8):
/// " · learned from 12 weighed shots" when a learned retention made it, else
/// nothing ("≈ 36 g est." as before).
#[must_use]
pub fn retention_shot_suffix(estimate_model_shots: Option<u32>) -> String {
    match estimate_model_shots {
        Some(1) => " · learned from 1 weighed shot".to_owned(),
        Some(n) if n > 0 => format!(" · learned from {n} weighed shots"),
        _ => String::new(),
    }
}

impl CremaCore {
    /// The fit on machine `serial`'s weighed shots, each read at its
    /// profile's multiplier today (`C_now`).
    fn retention_fit_for(&self, serial: u32) -> RetentionFit {
        fit_retention(&self.retention_samples_for(serial))
    }

    /// Machine `serial`'s weighed shots, each read at its profile's
    /// multiplier today (`C_now`), oldest first.
    fn retention_samples_for(&self, serial: u32) -> Vec<RetentionSample> {
        let build = self.flow_cal_build();
        let control = self.flow_cal.state.control(serial);
        // A hands-off machine pours every profile at what the register holds.
        let register = control
            .and_then(|c| c.last_verified_raw)
            .or(self.flow_cal.readback);
        let c_now = |id: &str| -> Option<f32> {
            let control = control?;
            let raw = if control.managed() {
                let beverage = self.flow_cal_beverage(serial, id)?;
                write_raw(
                    control.value_for(Some(ActiveProfile { id, beverage }), true)?,
                    build,
                )
            } else {
                register?
            };
            Some(from_milli(raw))
        };
        retention_samples(self.flow_cal.state.rows(serial), c_now)
    }

    /// The most water a `dose_g` shot on the connected DE1 keeps out of the
    /// cup, grams, when its weighed shots can say (#753,
    /// [`blind_bound`]): what a blind espresso stops on. `None` with
    /// no machine, no dose, too few or disagreeing shots, or the user's
    /// "use standard values", which keeps the ledger out of every stop.
    pub(crate) fn blind_bound_in_use(&self, dose_g: Option<f32>) -> Option<BlindBound> {
        let serial = self.flow_cal_serial()?;
        if self
            .flow_cal
            .state
            .control(serial)
            .is_some_and(|c| c.retention_defaults)
        {
            return None;
        }
        blind_bound(&self.retention_samples_for(serial), dose_g?)
    }

    /// On a remote, the hub's "Weight estimate model" view from its relay
    /// snapshot (#747; `None` before one, or from an older hub): the remote's
    /// live estimate takes the hub's model and its row shows the hub's
    /// words, so it never shows its own default while the hub stops on a
    /// learned one. A view that doesn't parse is none. Display only: a remote
    /// never stops a shot.
    pub fn set_hub_retention_json(&mut self, json: Option<&str>) {
        self.flow_cal.hub_retention =
            json.and_then(|j| serde_json::from_str::<RetentionView>(j).ok());
    }

    /// The hub's model on a remote, and its weighed shots when learned.
    fn hub_retention_in_use(&self) -> Option<(RetentionModel, Option<u32>)> {
        let hub = self
            .flow_cal
            .hub_retention
            .as_ref()
            .filter(|_| self.read_only)?;
        if !hub.base_in_use_g.is_finite() {
            return None;
        }
        let model = RetentionModel {
            per_dose: DECENZA_RETENTION.per_dose,
            base_g: hub.base_in_use_g.clamp(BASE_MIN_G, BASE_MAX_G),
        };
        let learned = hub.fit.adopted && !hub.use_defaults;
        Some((model, learned.then_some(hub.fit.shots)))
    }

    /// The model a shot starting now takes, and the weighed shots behind it
    /// when it is a learned one.
    pub(crate) fn retention_in_use(&self) -> (RetentionModel, Option<u32>) {
        if self.read_only {
            return self
                .hub_retention_in_use()
                .unwrap_or((DECENZA_RETENTION, None));
        }
        let Some(serial) = self.flow_cal_serial() else {
            return (DECENZA_RETENTION, None);
        };
        if self
            .flow_cal
            .state
            .control(serial)
            .is_some_and(|c| c.retention_defaults)
        {
            return (DECENZA_RETENTION, None);
        }
        let fit = self.retention_fit_for(serial);
        if fit.adopted {
            (fit.model(), Some(fit.shots))
        } else {
            (DECENZA_RETENTION, None)
        }
    }

    /// The "Weight estimate model" row for the connected DE1. On a remote,
    /// the hub's row, its button off (#747).
    #[must_use]
    pub fn retention_view(&self) -> RetentionView {
        if let Some(hub) = self
            .flow_cal
            .hub_retention
            .as_ref()
            .filter(|_| self.read_only)
        {
            return RetentionView {
                machine: FlowCalMachine::Remote,
                button_enabled: false,
                ..hub.clone()
            };
        }
        let machine = match self.flow_cal_machine() {
            _ if self.read_only => FlowCalMachine::Remote,
            Ok(_) if !self.flow_cal.ledger_ok => FlowCalMachine::NoLedger,
            Ok(_) => FlowCalMachine::Ready,
            Err(m) => m,
        };
        let serial = self.flow_cal_serial();
        let use_defaults = serial
            .and_then(|s| self.flow_cal.state.control(s))
            .is_some_and(|c| c.retention_defaults);
        let fit = serial.map_or(
            RetentionFit {
                base_g: DECENZA_RETENTION.base_g,
                shots: 0,
                mae_fit: None,
                mae_default: None,
                adopted: false,
            },
            |s| self.retention_fit_for(s),
        );
        let (model, _) = self.retention_in_use();
        let row = if machine == FlowCalMachine::Remote {
            "Change on the hub.".to_owned()
        } else if use_defaults {
            "Using standard values: the puck and group hold 0.95 g per g of dose + 6 g.".to_owned()
        } else if fit.adopted {
            format!(
                "Learned from {} weighed shots: the puck and group hold 0.95 g per g of dose + {:.1} g.",
                fit.shots, model.base_g
            )
        } else if (fit.shots as usize) < de1_domain::retention_fit::MIN_RETENTION_SHOTS {
            "Using standard values. Weigh 8 or more shots with a scale to learn this machine's."
                .to_owned()
        } else if fit.base_g <= BASE_MIN_G {
            // The fit sits on its 6 g floor: the machine keeps back less than
            // the standard values say, and Crema won't stop shots earlier.
            "This machine keeps back less than the standard values. Crema keeps them, so shots never stop early."
                .to_owned()
        } else {
            "Standard values are still more accurate on your shots.".to_owned()
        };
        RetentionView {
            machine,
            use_defaults,
            fit,
            base_in_use_g: model.base_g,
            row,
            button: if use_defaults {
                "Learn again"
            } else {
                "Use defaults"
            }
            .to_owned(),
            button_enabled: serial.is_some(),
            use_defaults_toast: "The weight estimate uses standard values again.".to_owned(),
        }
    }

    /// [`retention_view`](Self::retention_view) as JSON.
    #[must_use]
    pub fn retention_view_json(&self) -> String {
        serde_json::to_string(&self.retention_view()).unwrap_or_else(|_| "{}".to_owned())
    }

    fn retention_set_defaults(&mut self, on: bool) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        let control = self.flow_cal.state.control_mut(serial);
        if control.retention_defaults != on {
            control.retention_defaults = on;
            out.events.push(Event::FlowCalibrationChanged);
        }
        out
    }

    /// "Use defaults": the estimate takes Decenza's retention and the refit
    /// stops until [`retention_learn_again`](Self::retention_learn_again).
    /// Nothing on a remote, an unidentified machine or with no ledger.
    pub fn retention_use_defaults(&mut self) -> CoreOutput {
        self.retention_set_defaults(true)
    }

    /// "Learn again" (and Undo of "Use defaults"): the refit runs again.
    pub fn retention_learn_again(&mut self) -> CoreOutput {
        self.retention_set_defaults(false)
    }
}
